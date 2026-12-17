//! A look into a repository's `locks/` for a lock restic holds (#2173).
//!
//! Only a local repository can be looked into: a lock is a file named by
//! 64 hex digits that restic rewrites every 5 minutes and counts as stale
//! 30 minutes after it last did (restic's `internal/repository/lock_file.go`),
//! so its modification time tells whether restic still holds it, and
//! nothing in it is read.

use std::fs;
use std::io;
use std::path::Path;
use std::time::{Duration, SystemTime};

use domain::repository_activity::LockCheck;

/// How long after restic last refreshed a lock it counts as stale.
const STALE_AFTER: Duration = Duration::from_secs(30 * 60);

/// What the `locks/` of the repository `repository`, rustic's repository
/// string, shows at `now`. A backend other than a local folder, or a folder
/// that can't be read, is [`LockCheck::Unchecked`]; a repository with no
/// `locks/` holds none.
pub(super) fn restic_locks(repository: &str, now: SystemTime) -> LockCheck {
    let Some(folder) = local_folder(repository) else {
        return LockCheck::Unchecked;
    };
    let entries = match fs::read_dir(Path::new(folder).join("locks")) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return LockCheck::Absent,
        Err(_) => return LockCheck::Unchecked,
    };
    for entry in entries {
        let Ok(entry) = entry else {
            return LockCheck::Unchecked;
        };
        if !is_lock_name(&entry.file_name().to_string_lossy()) {
            continue;
        }
        let Ok(metadata) = entry.metadata() else {
            return LockCheck::Unchecked;
        };
        if !metadata.is_file() {
            continue;
        }
        let Ok(modified) = metadata.modified() else {
            return LockCheck::Unchecked;
        };
        // A time ahead of `now` is a clock that differs: still fresh.
        if now
            .duration_since(modified)
            .map_or(true, |age| age <= STALE_AFTER)
        {
            return LockCheck::Fresh;
        }
    }
    LockCheck::Absent
}

/// The folder of a local repository: a path, or one after `local:`. Any
/// other `<backend>:` prefix is not a folder; a one-letter one is a Windows
/// drive.
fn local_folder(repository: &str) -> Option<&str> {
    if let Some(folder) = repository.strip_prefix("local:") {
        return Some(folder);
    }
    match repository.split_once(':') {
        Some((backend, _))
            if backend.len() > 1 && backend.chars().all(|c| c.is_ascii_alphanumeric()) =>
        {
            None
        }
        _ => Some(repository),
    }
}

/// Whether `name` is a lock's: 64 hex digits, the lock's ID.
fn is_lock_name(name: &str) -> bool {
    name.len() == 64 && name.bytes().all(|b| b.is_ascii_hexdigit())
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOCK: &str = "5f0e3d1c9b8a7f6e5d4c3b2a1f0e9d8c7b6a5f4e3d2c1b0a9f8e7d6c5b4a3f2e";

    fn repository() -> tempfile::TempDir {
        tempfile::tempdir().expect("a test folder")
    }

    fn lock(folder: &Path, name: &str, age: Duration) -> SystemTime {
        let locks = folder.join("locks");
        fs::create_dir_all(&locks).expect("locks/");
        let file = fs::File::create(locks.join(name)).expect("a lock");
        let now = SystemTime::now();
        file.set_modified(now - age).expect("its time");
        now
    }

    fn checked(folder: &Path, now: SystemTime) -> LockCheck {
        restic_locks(folder.to_str().expect("a UTF-8 path"), now)
    }

    #[test]
    fn a_lock_restic_refreshed_lately_is_fresh() {
        let folder = repository();
        let now = lock(folder.path(), LOCK, Duration::from_secs(29 * 60));
        assert_eq!(checked(folder.path(), now), LockCheck::Fresh);
    }

    #[test]
    fn a_lock_older_than_30_minutes_is_stale() {
        let folder = repository();
        let now = lock(folder.path(), LOCK, Duration::from_secs(31 * 60));
        assert_eq!(checked(folder.path(), now), LockCheck::Absent);
    }

    #[test]
    fn a_file_not_named_as_a_lock_is_ignored() {
        let folder = repository();
        let now = lock(folder.path(), ".DS_Store", Duration::ZERO);
        lock(folder.path(), LOCK.get(1..).expect("ASCII"), Duration::ZERO);
        lock(folder.path(), &LOCK.replace('f', "g"), Duration::ZERO);
        assert_eq!(checked(folder.path(), now), LockCheck::Absent);
    }

    #[test]
    fn a_folder_named_as_a_lock_is_ignored() {
        let folder = repository();
        fs::create_dir_all(folder.path().join("locks").join(LOCK)).expect("a folder");
        assert_eq!(checked(folder.path(), SystemTime::now()), LockCheck::Absent);
    }

    #[test]
    fn a_repository_without_locks_holds_none() {
        let folder = repository();
        assert_eq!(checked(folder.path(), SystemTime::now()), LockCheck::Absent);
    }

    #[test]
    fn a_local_prefixed_repository_is_looked_into() {
        let folder = repository();
        let now = lock(folder.path(), LOCK, Duration::ZERO);
        let path = format!("local:{}", folder.path().display());
        assert_eq!(restic_locks(&path, now), LockCheck::Fresh);
    }

    #[test]
    fn a_remote_backend_cant_be_looked_into() {
        for repository in [
            "sftp:user@host:/srv/repo",
            "rclone:remote:repo",
            "rest:https://host/repo",
            "opendal:s3",
            "s3:s3.amazonaws.com/bucket",
        ] {
            assert_eq!(
                restic_locks(repository, SystemTime::now()),
                LockCheck::Unchecked,
                "{repository}"
            );
        }
    }

    #[test]
    fn a_windows_drive_is_a_local_folder() {
        assert_eq!(local_folder(r"C:\repo"), Some(r"C:\repo"));
    }

    #[cfg(unix)]
    #[test]
    fn locks_that_cant_be_read_are_unchecked() {
        use std::os::unix::fs::PermissionsExt as _;
        let folder = repository();
        let locks = folder.path().join("locks");
        fs::create_dir_all(&locks).expect("locks/");
        fs::set_permissions(&locks, fs::Permissions::from_mode(0o000)).expect("unreadable");
        let unreadable = fs::read_dir(&locks).is_err();
        let checked = checked(folder.path(), SystemTime::now());
        fs::set_permissions(&locks, fs::Permissions::from_mode(0o755)).expect("readable");
        if !unreadable {
            testkit::skip!("running as root: permissions don't stop reading a folder");
        }
        assert_eq!(checked, LockCheck::Unchecked);
    }
}
