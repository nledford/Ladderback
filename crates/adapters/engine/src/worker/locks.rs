//! A look into a repository's `locks/` for a lock restic holds (#2173,
//! #2397).
//!
//! A lock is a file named by 64 hex digits that restic rewrites every 5
//! minutes and counts as stale 30 minutes after it last did (restic's
//! `internal/repository/lock_file.go`), so its modification time tells
//! whether restic still holds it, and nothing in it is read: the time
//! inside it is encrypted with the repository's key, which rustic keeps to
//! itself.
//!
//! A local folder is read through the file system, and a repository on
//! OpenDAL (SFTP, S3, WebDAV and its other services) through an OpenDAL
//! operator set up from the options rustic gives the repository's cold
//! half: rustic's backends list only the files rustic itself writes, never
//! `locks/`. A REST server, rclone's included, lists no modification times,
//! so its locks are unchecked.

use std::fs;
use std::future;
use std::io;
use std::path::Path;
use std::time::{Duration, SystemTime};

use domain::repository_activity::LockCheck;
use futures::{StreamExt as _, TryStreamExt as _};
use opendal::layers::TimeoutLayer;
use rustic_backend::SupportedBackend;
use rustic_backend::util::location_to_type_and_path;

use super::repository::missing_fs_root;
use crate::job::RepositorySpec;

/// How long after restic last refreshed a lock it counts as stale.
const STALE_AFTER: Duration = Duration::from_secs(30 * 60);

/// How many entries of `locks/` one look reads at most.
const MAX_ENTRIES: usize = 1_024;

/// What the `locks/` of the repository `spec` names shows at `now`: a
/// local folder's, or one on OpenDAL's. Any other backend, a `locks/` that
/// can't be read or holds more than [`MAX_ENTRIES`] entries, or a lock with
/// no modification time, is [`LockCheck::Unchecked`]; a repository with no
/// `locks/` holds none.
pub(super) fn restic_locks(spec: &RepositorySpec, now: SystemTime) -> LockCheck {
    if let Some(folder) = local_folder(&spec.repository) {
        return in_folder(Path::new(folder), now);
    }
    match location_to_type_and_path(&spec.repository) {
        Ok((SupportedBackend::OpenDAL, service)) => on_opendal(&service, spec, now),
        _ => LockCheck::Unchecked,
    }
}

/// One entry of `locks/`, as a look sees it.
struct Seen {
    /// Its name within `locks/`.
    name: String,
    modified: Modified,
}

/// When an entry of `locks/` was last written, as far as a look can tell.
enum Modified {
    /// A folder, or anything else that is no file.
    NotAFile,
    At(SystemTime),
    /// A file whose time the listing doesn't give, or that can't be read.
    Unknown,
}

/// An entry of `locks/` that couldn't be listed, or that the listing gave
/// in a form no look can trust.
#[derive(Debug)]
struct Doubt;

/// An entry OpenDAL listed at `path`, named `name`: a file or not, with
/// the modification time the listing gave, if any.
fn listed(
    _path: &str,
    _name: &str,
    _is_file: bool,
    _modified: Option<SystemTime>,
) -> Result<Seen, Doubt> {
    todo!()
}

/// Reads the entries of `locks/` from `listing`.
async fn gather(
    _listing: impl futures::Stream<Item = Result<Seen, Doubt>>,
    _within: Duration,
) -> Vec<Result<Seen, Doubt>> {
    todo!()
}

/// What the entries of `locks/` show at `now`: [`LockCheck::Fresh`] at the
/// first lock restic refreshed in the last [`STALE_AFTER`], and
/// [`LockCheck::Unchecked`] at the first entry that can't be read, the
/// first lock with no time, or an entry past the first [`MAX_ENTRIES`].
fn judge(entries: impl IntoIterator<Item = Result<Seen, Doubt>>, now: SystemTime) -> LockCheck {
    for (count, entry) in entries.into_iter().enumerate() {
        if count == MAX_ENTRIES {
            return LockCheck::Unchecked;
        }
        let Ok(seen) = entry else {
            return LockCheck::Unchecked;
        };
        if !is_lock_name(&seen.name) {
            continue;
        }
        match seen.modified {
            Modified::NotAFile => {}
            Modified::Unknown => return LockCheck::Unchecked,
            // A time ahead of `now` is a clock that differs: still fresh.
            Modified::At(modified) => {
                if now
                    .duration_since(modified)
                    .map_or(true, |age| age <= STALE_AFTER)
                {
                    return LockCheck::Fresh;
                }
            }
        }
    }
    LockCheck::Absent
}

/// The look into the `locks/` of the local repository in `folder`.
fn in_folder(folder: &Path, now: SystemTime) -> LockCheck {
    let entries = match fs::read_dir(folder.join("locks")) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return LockCheck::Absent,
        Err(_) => return LockCheck::Unchecked,
    };
    judge(
        entries.map(|entry| {
            let entry = entry.map_err(|_| Doubt)?;
            let modified = match entry.metadata() {
                Ok(metadata) if !metadata.is_file() => Modified::NotAFile,
                Ok(metadata) => metadata.modified().map_or(Modified::Unknown, Modified::At),
                Err(_) => Modified::Unknown,
            };
            Ok(Seen {
                name: entry.file_name().to_string_lossy().into_owned(),
                modified,
            })
        }),
        now,
    )
}

/// The look into `locks/` of the repository on the OpenDAL `service` (the
/// part of its location after `opendal:`), with the options rustic gives
/// the cold half: `options_cold` over `options`. The operator is set up as
/// rustic's backend sets its own up, with OpenDAL's timeouts and without
/// retries, so a server that doesn't answer leaves the locks unchecked. A
/// root of OpenDAL's `fs` that isn't there is left so (decision 53): the
/// operator would make it.
fn on_opendal(service: &str, spec: &RepositorySpec, now: SystemTime) -> LockCheck {
    if missing_fs_root(spec).is_some() {
        return LockCheck::Unchecked;
    }
    let scheme = service.split(':').next().unwrap_or(service);
    let mut options = spec.options.clone();
    options.extend(spec.options_cold.clone());
    let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    else {
        return LockCheck::Unchecked;
    };
    let listed = runtime.block_on(async {
        let operator = opendal::Operator::via_iter(scheme, options)?.layer(TimeoutLayer::default());
        operator
            .lister("locks/")
            .await?
            // The listing names the folder itself too.
            .try_filter(|entry| future::ready(entry.path() != "locks/"))
            .take(MAX_ENTRIES.saturating_add(1))
            .map_ok(|entry| {
                let metadata = entry.metadata();
                let modified = if !metadata.is_file() {
                    Modified::NotAFile
                } else {
                    metadata
                        .last_modified()
                        .map_or(Modified::Unknown, |time| Modified::At(time.into()))
                };
                let path = entry.path();
                Seen {
                    name: path.strip_prefix("locks/").unwrap_or(path).to_owned(),
                    modified,
                }
            })
            .try_collect::<Vec<_>>()
            .await
    });
    match listed {
        Ok(entries) => judge(entries.into_iter().map(Ok), now),
        Err(_) => LockCheck::Unchecked,
    }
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
    use std::collections::BTreeMap;

    use domain::secrets::SecretValue;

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

    fn spec(repository: &str, options: &[(&str, &Path)]) -> RepositorySpec {
        RepositorySpec {
            repository: repository.to_owned(),
            repo_hot: None,
            password: SecretValue::new("correct horse battery staple"),
            options: options
                .iter()
                .map(|(name, path)| ((*name).to_owned(), path.display().to_string()))
                .collect(),
            options_hot: BTreeMap::new(),
            options_cold: BTreeMap::new(),
            secrets: Vec::new(),
            id: None,
        }
    }

    /// The repository in `folder` as a local folder and on OpenDAL's `fs`.
    fn both(folder: &Path) -> [RepositorySpec; 2] {
        [
            spec(folder.to_str().expect("a UTF-8 path"), &[]),
            spec("opendal:fs", &[("root", folder)]),
        ]
    }

    /// What each way to the repository in `folder` shows at `now`.
    fn checked(folder: &Path, now: SystemTime) -> Vec<LockCheck> {
        both(folder)
            .iter()
            .map(|spec| restic_locks(spec, now))
            .collect()
    }

    fn each(check: LockCheck) -> Vec<LockCheck> {
        vec![check; 2]
    }

    #[test]
    fn a_lock_restic_refreshed_lately_is_fresh() {
        let folder = repository();
        let now = lock(folder.path(), LOCK, Duration::from_secs(29 * 60));
        assert_eq!(checked(folder.path(), now), each(LockCheck::Fresh));
    }

    #[test]
    fn a_lock_older_than_30_minutes_is_stale() {
        let folder = repository();
        let now = lock(folder.path(), LOCK, Duration::from_secs(31 * 60));
        assert_eq!(checked(folder.path(), now), each(LockCheck::Absent));
    }

    #[test]
    fn a_file_not_named_as_a_lock_is_ignored() {
        let folder = repository();
        let now = lock(folder.path(), ".DS_Store", Duration::ZERO);
        lock(folder.path(), LOCK.get(1..).expect("ASCII"), Duration::ZERO);
        lock(folder.path(), &LOCK.replace('f', "g"), Duration::ZERO);
        assert_eq!(checked(folder.path(), now), each(LockCheck::Absent));
    }

    #[test]
    fn a_folder_named_as_a_lock_is_ignored() {
        let folder = repository();
        fs::create_dir_all(folder.path().join("locks").join(LOCK)).expect("a folder");
        assert_eq!(
            checked(folder.path(), SystemTime::now()),
            each(LockCheck::Absent)
        );
    }

    #[test]
    fn a_lock_outside_locks_is_ignored() {
        let folder = repository();
        fs::create_dir_all(folder.path().join("locks")).expect("locks/");
        for path in [
            folder.path().join("locks").join("sub").join(LOCK),
            folder.path().join("snapshots").join(LOCK),
            folder.path().join(LOCK),
        ] {
            fs::create_dir_all(path.parent().expect("a folder")).expect("its folder");
            fs::File::create(path).expect("a file named as a lock");
        }
        assert_eq!(
            checked(folder.path(), SystemTime::now()),
            each(LockCheck::Absent)
        );
    }

    #[test]
    fn a_repository_without_locks_holds_none() {
        let folder = repository();
        assert_eq!(
            checked(folder.path(), SystemTime::now()),
            each(LockCheck::Absent)
        );
    }

    /// A look reads at most `MAX_ENTRIES` entries of `locks/`, which no
    /// restic repository fills: one that holds more is unchecked, not taken
    /// for one holding no lock.
    #[test]
    fn a_look_reads_at_most_max_entries() {
        let folder = repository();
        let locks = folder.path().join("locks");
        fs::create_dir_all(&locks).expect("locks/");
        for n in 0..MAX_ENTRIES {
            fs::File::create(locks.join(format!("not-a-lock-{n}"))).expect("a file");
        }
        assert_eq!(
            checked(folder.path(), SystemTime::now()),
            each(LockCheck::Absent)
        );
        fs::File::create(locks.join("one-more")).expect("a file");
        assert_eq!(
            checked(folder.path(), SystemTime::now()),
            each(LockCheck::Unchecked)
        );
    }

    #[test]
    fn a_local_prefixed_repository_is_looked_into() {
        let folder = repository();
        let now = lock(folder.path(), LOCK, Duration::ZERO);
        let path = format!("local:{}", folder.path().display());
        assert_eq!(restic_locks(&spec(&path, &[]), now), LockCheck::Fresh);
    }

    /// rustic gives the cold half `options_cold` over `options`, and restic
    /// writes its locks where rustic's cold half is.
    #[test]
    fn the_cold_options_say_where_opendal_looks() {
        let folder = repository();
        let elsewhere = repository();
        let now = lock(folder.path(), LOCK, Duration::ZERO);
        let mut spec = spec("opendal:fs", &[("root", elsewhere.path())]);
        spec.options_cold
            .insert("root".to_owned(), folder.path().display().to_string());
        assert_eq!(restic_locks(&spec, now), LockCheck::Fresh);
    }

    #[test]
    fn a_rest_server_or_a_backend_that_cant_be_set_up_cant_be_looked_into() {
        for repository in [
            "sftp:user@host:/srv/repo",
            "rclone:remote:repo",
            "rest:https://host/repo",
            "opendal:s3",
            "opendal:no-such-service",
            "s3:s3.amazonaws.com/bucket",
        ] {
            assert_eq!(
                restic_locks(&spec(repository, &[]), SystemTime::now()),
                LockCheck::Unchecked,
                "{repository}"
            );
        }
    }

    /// OpenDAL's `fs` makes a root folder that isn't there, and on an
    /// unplugged drive that is a folder on the system disk (decision 53):
    /// the look leaves it unmade and the locks unchecked.
    #[test]
    fn a_missing_root_of_opendals_fs_is_unchecked_and_left_unmade() {
        let folder = repository();
        let root = folder.path().join("unplugged");
        let spec = spec("opendal:fs", &[("root", &root)]);
        assert_eq!(restic_locks(&spec, SystemTime::now()), LockCheck::Unchecked);
        assert!(!root.exists());
    }

    /// A lock written at `now` less `age`, as a look sees it.
    fn a_lock(now: SystemTime, age: Duration) -> Result<Seen, Doubt> {
        Ok(Seen {
            name: LOCK.to_owned(),
            modified: Modified::At(now - age),
        })
    }

    fn a_lock_without_a_time() -> Result<Seen, Doubt> {
        Ok(Seen {
            name: LOCK.to_owned(),
            modified: Modified::Unknown,
        })
    }

    #[test]
    fn a_lock_refreshed_exactly_30_minutes_ago_is_still_fresh() {
        let folder = repository();
        let now = lock(folder.path(), LOCK, STALE_AFTER);
        assert_eq!(checked(folder.path(), now), each(LockCheck::Fresh));
    }

    /// A lock written after `now` is a clock that differs from this
    /// machine's, not a lock restic gave up.
    #[test]
    fn a_lock_written_in_the_future_is_fresh() {
        let folder = repository();
        let now = SystemTime::now();
        let locks = folder.path().join("locks");
        fs::create_dir_all(&locks).expect("locks/");
        let file = fs::File::create(locks.join(LOCK)).expect("a lock");
        file.set_modified(now + Duration::from_secs(3_600))
            .expect("its time");
        assert_eq!(checked(folder.path(), now), each(LockCheck::Fresh));
    }

    /// OpenDAL names an entry by its whole path, and a lock by the last part
    /// of it, as rustic's backend does.
    #[test]
    fn a_lock_opendal_lists_is_judged_by_its_name() {
        let now = SystemTime::now();
        let entry = listed(&format!("locks/{LOCK}"), LOCK, true, Some(now));
        assert_eq!(judge([entry], now), LockCheck::Fresh);
    }

    /// A listing of `locks/` gives nothing outside it: an entry it gives
    /// at another path is a service that maps paths in a way the look can't
    /// follow, so the look can't say restic holds no lock.
    #[test]
    fn an_entry_opendal_lists_outside_locks_makes_the_look_unchecked() {
        let now = SystemTime::now();
        for path in [
            format!("snapshots/{LOCK}"),
            LOCK.to_owned(),
            format!("/srv/repo/locks/{LOCK}"),
        ] {
            let entry = listed(&path, LOCK, true, Some(now));
            assert_eq!(judge([entry], now), LockCheck::Unchecked, "{path}");
        }
    }

    #[test]
    fn a_folder_opendal_lists_in_locks_is_no_lock() {
        let now = SystemTime::now();
        let entry = listed(&format!("locks/{LOCK}"), LOCK, false, Some(now));
        assert_eq!(judge([entry], now), LockCheck::Absent);
    }

    #[test]
    fn a_lock_opendal_lists_without_a_time_is_unchecked() {
        let now = SystemTime::now();
        let entry = listed(&format!("locks/{LOCK}"), LOCK, true, None);
        assert_eq!(judge([entry], now), LockCheck::Unchecked);
    }

    /// A fresh lock refuses the prune whatever else the look found, as
    /// `LockCheck::together` ranks the two looks.
    #[test]
    fn a_fresh_lock_after_an_entry_in_doubt_is_fresh() {
        let now = SystemTime::now();
        let fresh = || a_lock(now, Duration::ZERO);
        assert_eq!(judge([Err(Doubt), fresh()], now), LockCheck::Fresh);
        assert_eq!(
            judge([a_lock_without_a_time(), fresh()], now),
            LockCheck::Fresh
        );
        assert_eq!(judge([Err(Doubt)], now), LockCheck::Unchecked);
        assert_eq!(judge([a_lock_without_a_time()], now), LockCheck::Unchecked);
        assert_eq!(
            judge([a_lock_without_a_time(), a_lock(now, STALE_AFTER * 2)], now),
            LockCheck::Unchecked
        );
    }

    /// A listing that fails partway, or outlasts its time, still tells of
    /// the fresh lock it gave before.
    #[tokio::test]
    async fn a_listing_that_breaks_off_keeps_the_fresh_lock_it_gave() {
        let now = SystemTime::now();
        let within = Duration::from_secs(60);
        let failing = futures::stream::iter([a_lock(now, Duration::ZERO), Err(Doubt)]);
        assert_eq!(judge(gather(failing, within).await, now), LockCheck::Fresh);
        let failing = futures::stream::iter([Err(Doubt), a_lock(now, STALE_AFTER * 2)]);
        assert_eq!(
            judge(gather(failing, within).await, now),
            LockCheck::Unchecked
        );

        // A server that stops answering: the look ends once its time is up.
        let within = Duration::from_millis(20);
        let stalling =
            futures::stream::iter([a_lock(now, Duration::ZERO)]).chain(futures::stream::pending());
        assert_eq!(judge(gather(stalling, within).await, now), LockCheck::Fresh);
        let stalling =
            futures::stream::iter([a_lock(now, STALE_AFTER * 2)]).chain(futures::stream::pending());
        assert_eq!(
            judge(gather(stalling, within).await, now),
            LockCheck::Unchecked
        );
    }

    #[tokio::test]
    async fn a_listing_is_read_up_to_one_entry_past_the_cap() {
        let now = SystemTime::now();
        let endless = futures::stream::repeat_with(|| {
            Ok(Seen {
                name: "not-a-lock".to_owned(),
                modified: Modified::At(now),
            })
        });
        let read = gather(endless, Duration::from_secs(60)).await;
        assert_eq!(read.len(), MAX_ENTRIES + 1);
        assert_eq!(judge(read, now), LockCheck::Unchecked);
    }

    /// Only a service whose listing gives each file's time as an instant
    /// is trusted: FTP's gives the server's local time read as UTC, so a
    /// lock restic just refreshed can look hours old; B2's and OBS's give
    /// none; and an in-memory store holds no repository restic writes to.
    #[test]
    fn a_service_whose_listing_times_cant_be_trusted_is_unchecked() {
        let folder = repository();
        for service in ["memory", "ftp", "b2", "obs", "swift"] {
            let spec = spec(&format!("opendal:{service}"), &[("root", folder.path())]);
            assert_eq!(
                restic_locks(&spec, SystemTime::now()),
                LockCheck::Unchecked,
                "{service}"
            );
        }
    }

    /// OpenDAL's `fs` makes its `atomic_write_dir` too when it isn't there.
    #[test]
    fn a_missing_atomic_write_folder_of_opendals_fs_is_unchecked_and_left_unmade() {
        let folder = repository();
        let atomic = folder.path().join("unplugged");
        let spec = spec(
            "opendal:fs",
            &[
                ("root", folder.path()),
                ("atomic_write_dir", atomic.as_path()),
            ],
        );
        assert_eq!(restic_locks(&spec, SystemTime::now()), LockCheck::Unchecked);
        assert!(!atomic.exists());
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
        assert_eq!(checked, each(LockCheck::Unchecked));
    }
}
