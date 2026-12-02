//! A new file only its owner can read, for a secret a person asked to have
//! written out, as `ladderback recovery-kit --out` writes the Recovery Kit
//! (§16, decision 121, "The Recovery Kit").

use std::fs::{File, OpenOptions};
use std::io;
use std::path::Path;

/// Makes the file at `path`, readable and writable by its owner alone
/// (mode 0600 on Unix), and opens it for writing. A file already there,
/// a link among them, is never opened or changed: the error's kind is
/// [`io::ErrorKind::AlreadyExists`].
///
/// # Errors
///
/// The file is there already, or the operating system refused to make it.
pub fn create_new(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    // `create_new` refuses whatever is at the path, a link to elsewhere too.
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)
}

#[cfg(test)]
mod tests;
