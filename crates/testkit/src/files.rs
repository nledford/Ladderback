//! The files under a folder a running daemon writes to, read as it runs, for
//! a test that looks through them for what must not be there (a secret, a
//! seed). The daemon removes short-lived files of its own (a database
//! journal, a write staged for a rename) between a listing and a read: a file
//! gone by then holds nothing any longer, so it is left out (#2056, #2413).
//! Any other failure to read a file fails the test, naming the file: a file
//! the test can't read is one it can't say holds nothing.

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

/// Every file under `folder`, at any depth, with its bytes. The files are
/// listed now, and each is read as the iterator reaches it. A folder that
/// can't be listed lists nothing; only regular files are listed, never a
/// link, a socket or a pipe.
///
/// # Panics
///
/// As it reaches a listed file that is still there but can't be read.
pub fn kept_files(folder: &Path) -> impl Iterator<Item = (PathBuf, Vec<u8>)> + use<> {
    every_file(folder).into_iter().filter_map(|file| {
        let bytes = still_there(&file)?;
        Some((file, bytes))
    })
}

fn every_file(folder: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let mut folders = vec![folder.to_owned()];
    while let Some(folder) = folders.pop() {
        let Ok(entries) = fs::read_dir(&folder) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() {
                folders.push(entry.path());
            } else if kind.is_file() {
                files.push(entry.path());
            }
        }
    }
    files
}

/// The bytes of `file`, or `None` when it is gone.
fn still_there(file: &Path) -> Option<Vec<u8>> {
    match fs::read(file) {
        Ok(bytes) => Some(bytes),
        Err(error) if error.kind() == ErrorKind::NotFound => None,
        Err(error) => panic!("{} reads: {error}", file.display()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder of its own for each test, gone when dropped.
    struct Folder(PathBuf);

    impl Folder {
        fn new(test: &str) -> Folder {
            let path = std::env::temp_dir().join(format!(
                "ladderback-testkit-files-{}-{test}",
                std::process::id()
            ));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(path.join("nested")).unwrap();
            Folder(path)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// The race a running daemon makes, made here on purpose: a file listed
    /// and removed before it is read is left out, and the others are read,
    /// at any depth.
    #[test]
    fn a_file_removed_between_its_listing_and_its_reading_is_left_out() {
        let folder = Folder::new("removed");
        fs::write(folder.0.join("kept.db"), "kept").unwrap();
        fs::write(folder.0.join("nested").join("kept.log"), "nested").unwrap();
        fs::write(folder.0.join("kept.db-journal"), "journal").unwrap();

        let files = kept_files(&folder.0);
        fs::remove_file(folder.0.join("kept.db-journal")).unwrap();
        let mut read: Vec<(PathBuf, Vec<u8>)> = files.collect();
        read.sort();

        assert_eq!(
            read,
            [
                (folder.0.join("kept.db"), b"kept".to_vec()),
                (folder.0.join("nested").join("kept.log"), b"nested".to_vec()),
            ]
        );
    }

    /// A file that is there but can't be read fails the test: leaving it out
    /// would pass a look for a secret that never read it.
    #[cfg(unix)]
    #[test]
    fn a_file_that_is_there_but_cant_be_read_fails() {
        use std::os::unix::fs::PermissionsExt;

        let folder = Folder::new("unreadable");
        let file = folder.0.join("locked");
        fs::write(&file, "locked").unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o000)).unwrap();
        if fs::read(&file).is_ok() {
            crate::skip!("a file with no permissions is still readable here (root?)");
        }

        let read = std::panic::catch_unwind(|| kept_files(&folder.0).count());

        assert!(read.is_err(), "a file that couldn't be read was left out");
    }
}
