//! Tidying the workers' cache folder when the daemon starts (technical
//! design §4.1, §16 decision 61).
//!
//! Nothing in the cache is needed, but nothing else removes it: a repository
//! no entry records any more keeps its folder, a moment of many workers at
//! once leaves as many cache slots behind, and a worker killed in the middle
//! of a write leaves rustic's unfinished file. Tidying removes those, and
//! only those: a folder named exactly as a repository ID, a cache slot in it
//! named by its number, and in a slot whatever it holds. Anything else in the
//! cache folder is left alone, a link is never followed, and a slot is only
//! touched while this process holds its lock, so a running worker's slot
//! never is.

use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use domain::RepositoryId;

use crate::cache_lock::CacheLock;
use crate::cache_owner::{CLAIMS, CacheOwner, KEPT_FOR, renewed_before};
use crate::client::MAX_CACHE_SLOTS;
use crate::worker::tmp_files::{STALE_AFTER, is_id_temporary};

/// What tidying the cache folder removed, and what it couldn't.
#[derive(Debug, Default)]
pub struct CacheTidying {
    /// What was removed, by repository, in the order of their IDs.
    pub removed: Vec<Removed>,
    /// What was to be removed and couldn't be, with the OS's reason.
    pub failed: Vec<NotRemoved>,
}

/// Something removed from one repository's folder of the cache.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Removed {
    pub repository: RepositoryId,
    pub what: RemovedKind,
    /// How many cache slots or files.
    pub count: u64,
    /// The size of the files removed, links not followed.
    pub bytes: u64,
}

/// Why something was removed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RemovedKind {
    /// The cache slots of a repository no entry records, and its folder
    /// once nothing else is left in it.
    Unrecorded,
    /// Cache slots above the highest one in use.
    SpareSlots,
    /// Files rustic was writing when its worker died.
    UnfinishedFiles,
    /// The cache slots of a repository no data folder has claimed in the 30
    /// days since a tidying first found it unclaimed, and its folder once
    /// nothing else is left in it.
    Unclaimed,
}

/// A file or folder tidying couldn't remove, or a folder it couldn't read.
#[derive(Debug)]
pub struct NotRemoved {
    pub path: PathBuf,
    pub error: io::Error,
}

/// The repositories the configuration's entries record, as far as tidying
/// can tell which folders of the cache are theirs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Recorded {
    /// Every entry records its repository's ID, and these are those IDs.
    Exactly(BTreeSet<RepositoryId>),
    /// An entry records no ID yet: any repository's folder may be its
    /// repository's, until its next job records the ID. These are the IDs
    /// the other entries record.
    NotAllKnown(BTreeSet<RepositoryId>),
}

/// Tidies the cache folder `root` for the data folder `owner`, where
/// `recorded` are the repositories its configuration's entries record and
/// `now` is the time it is:
///
/// - the cache of a repository an entry records is claimed for `owner`;
/// - a repository no entry records loses every cache slot no worker holds,
///   and then its folder if that is empty, once no data folder that still
///   exists claims its cache but `owner`; while an entry records no ID, no
///   repository counts as one no entry records;
/// - a repository no data folder claims at all loses them the same way 30
///   days after a tidying first found it so;
/// - every other repository loses the slots above the highest one in use:
///   a slot another process's worker holds, or one whose lock can't be
///   looked at, and slot 0, which a lone job always uses;
/// - every slot a repository keeps loses the unfinished files rustic left
///   (`<id>-tmp-`) more than a day old.
pub fn tidy_cache(
    root: &Path,
    owner: &CacheOwner,
    recorded: &Recorded,
    now: SystemTime,
) -> CacheTidying {
    tidy_cache_between(root, owner, recorded, now, &mut |_| {})
}

/// [`tidy_cache`], with `locked` run on each repository's folder once its
/// free slots are locked and before any is removed.
fn tidy_cache_between(
    root: &Path,
    owner: &CacheOwner,
    recorded: &Recorded,
    now: SystemTime,
    locked: &mut dyn FnMut(&Path),
) -> CacheTidying {
    let mut tidying = CacheTidying::default();
    let mut repositories: Vec<(RepositoryId, PathBuf)> = entries(root, &mut tidying)
        .into_iter()
        .filter(is_folder)
        .filter_map(|entry| {
            let name = entry.file_name();
            let name = name.to_str()?;
            let id = RepositoryId::parse(name).ok()?;
            // Only rustic's own form, the one slots are made under.
            (id.as_str() == name).then(|| (id, entry.path()))
        })
        .collect();
    repositories.sort();
    for (id, dir) in repositories {
        let removal = removal(&mut tidying, owner, recorded, &id, &dir, now);
        tidy_repository(&mut tidying, id, &dir, removal, now, locked);
    }
    tidying
}

/// The file in a repository's folder of the cache that says since when no
/// data folder claims it: it was last written then.
const UNCLAIMED: &str = "unclaimed";

/// Why a repository's cache goes, and the files that say whose it is,
/// which go with its last slot.
struct Removal {
    why: RemovedKind,
    claims: Vec<PathBuf>,
    /// The claims of data folders that were gone for 30 days: each goes
    /// only if it is still not renewed when the last slot has gone.
    gone: Vec<PathBuf>,
}

/// Whether the cache of the repository `id`, in its folder `dir`, goes
/// (§16 decisions 61 and 250). Claims the caches of the repositories an
/// entry records, and lets go of `owner`'s claim on one another data folder
/// still claims.
fn removal(
    tidying: &mut CacheTidying,
    owner: &CacheOwner,
    recorded: &Recorded,
    id: &RepositoryId,
    dir: &Path,
    now: SystemTime,
) -> Option<Removal> {
    let unclaimed = dir.join(UNCLAIMED);
    let (ids, all_known) = match recorded {
        Recorded::Exactly(ids) => (ids, true),
        Recorded::NotAllKnown(ids) => (ids, false),
    };
    if ids.contains(id) {
        match owner.claim(dir) {
            Ok(()) => remove_file(tidying, &unclaimed),
            Err(error) => tidying.failed.push(NotRemoved {
                path: dir.join(CLAIMS),
                error,
            }),
        }
        return None;
    }
    // An entry with no ID may be any repository's: keep its folder.
    if !all_known {
        return None;
    }
    let claims = match owner.claims(dir, now) {
        Ok(claims) => claims,
        Err(error) => {
            tidying.failed.push(NotRemoved {
                path: dir.join(CLAIMS),
                error,
            });
            return None;
        }
    };
    if claims.others {
        for mine in &claims.mine {
            remove_file(tidying, mine);
        }
        return None;
    }
    if !claims.mine.is_empty() || !claims.gone.is_empty() {
        let mut files = claims.mine;
        files.push(unclaimed);
        return Some(Removal {
            why: RemovedKind::Unrecorded,
            claims: files,
            gone: claims.gone,
        });
    }
    unclaimed_for_long(tidying, &unclaimed, now).then(|| Removal {
        why: RemovedKind::Unclaimed,
        claims: vec![unclaimed],
        gone: Vec::new(),
    })
}

/// Renews `owner`'s claims on the caches in `root` of the repositories
/// `recorded` names, which a daemon does while it runs (§16 decision 250):
/// a cache that isn't there isn't made. Returns what couldn't be renewed.
pub fn renew_claims(root: &Path, owner: &CacheOwner, recorded: &Recorded) -> Vec<NotRemoved> {
    let (Recorded::Exactly(ids) | Recorded::NotAllKnown(ids)) = recorded;
    let mut failed = Vec::new();
    for id in ids {
        let dir = root.join(id.as_str());
        if !fs::symlink_metadata(&dir).is_ok_and(|found| found.is_dir()) {
            continue;
        }
        if let Err(error) = owner.claim(&dir) {
            failed.push(NotRemoved {
                path: dir.join(CLAIMS),
                error,
            });
        }
    }
    failed
}

/// Whether the cache whose file `unclaimed` says since when no data folder
/// claims it has been so for longer than [`KEPT_FOR`] at `now`. A cache
/// found so for the first time gets that file, dated `now`.
fn unclaimed_for_long(tidying: &mut CacheTidying, unclaimed: &Path, now: SystemTime) -> bool {
    match fs::symlink_metadata(unclaimed) {
        Ok(found) if found.is_file() => found
            .modified()
            .ok()
            .and_then(|since| now.duration_since(since).ok())
            .is_some_and(|unclaimed_for| unclaimed_for > KEPT_FOR),
        Ok(_) => {
            // Something else of that name, a link included, dates nothing:
            // the cache is kept, and that is said.
            tidying.failed.push(NotRemoved {
                path: unclaimed.to_owned(),
                error: io::Error::other("not a regular file"),
            });
            false
        }
        // Not there yet, or it can't be looked at, which making it then says.
        Err(_) => {
            // `create_new` follows no link.
            let dated = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(unclaimed)
                .and_then(|file| file.set_modified(now));
            if let Err(error) = dated {
                tidying.failed.push(NotRemoved {
                    path: unclaimed.to_owned(),
                    error,
                });
            }
            false
        }
    }
}

/// Removes the file `path`, which may not be there; a link is removed
/// itself.
fn remove_file(tidying: &mut CacheTidying, path: &Path) {
    match fs::remove_file(path) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => tidying.failed.push(NotRemoved {
            path: path.to_owned(),
            error,
        }),
    }
}

/// A slot whose lock this process holds while it decides about the slot.
struct FreeSlot {
    number: u32,
    dir: PathBuf,
    _lock: CacheLock,
}

/// Tidies the folder `dir` of the repository `id`, whose cache goes with
/// `removal`.
fn tidy_repository(
    tidying: &mut CacheTidying,
    id: RepositoryId,
    dir: &Path,
    removal: Option<Removal>,
    now: SystemTime,
    locked: &mut dyn FnMut(&Path),
) {
    let mut free = Vec::new();
    // Slot 0 is the one a lone job always takes.
    let mut highest_in_use = 0;
    let (slots, listed) = slots(dir, tidying);
    // A slot that wasn't listed may be in use, or slot 0: the cache stays
    // claimed.
    let mut held = listed == Listed::InPart;
    for (number, slot) in slots {
        match CacheLock::hold(&slot) {
            Ok(lock) => free.push(FreeSlot {
                number,
                dir: slot,
                _lock: lock,
            }),
            // A running worker's slot, or one that may be.
            Err(error) => {
                if error.kind() != io::ErrorKind::WouldBlock {
                    tidying.failed.push(NotRemoved { path: slot, error });
                }
                held = true;
                highest_in_use = highest_in_use.max(number);
            }
        }
    }
    locked(dir);
    // A gone data folder's claim renewed since it was found keeps its data
    // folder's word: nothing of the cache goes but its spare slots.
    let removal =
        removal.filter(|removal| removal.gone.iter().all(|claim| renewed_before(claim, now)));
    if let Some(Removal { why, claims, gone }) = removal {
        let to_remove = free.len();
        let (count, bytes) = remove_slots(free, tidying);
        // Who uses the cache is said until every slot is gone: a slot kept
        // goes at the next start.
        let every_slot_gone = !held && u64::try_from(to_remove).is_ok_and(|all| all == count);
        if every_slot_gone {
            for claim in claims.iter().chain(&gone) {
                remove_file(tidying, claim);
            }
            match fs::remove_dir(dir.join(CLAIMS)) {
                // Another data folder's claim, made meanwhile, keeps it.
                Err(error)
                    if !matches!(
                        error.kind(),
                        io::ErrorKind::NotFound | io::ErrorKind::DirectoryNotEmpty
                    ) =>
                {
                    tidying.failed.push(NotRemoved {
                        path: dir.join(CLAIMS),
                        error,
                    });
                }
                _ => {}
            }
        }
        let folder_removed = match fs::remove_dir(dir) {
            Ok(()) => true,
            // A slot that is kept, or something that isn't Ladderback's.
            Err(error) if error.kind() == io::ErrorKind::DirectoryNotEmpty => false,
            Err(error) => {
                tidying.failed.push(NotRemoved {
                    path: dir.to_owned(),
                    error,
                });
                false
            }
        };
        if count > 0 || folder_removed {
            tidying.removed.push(Removed {
                repository: id,
                what: why,
                count,
                bytes,
            });
        }
        return;
    }
    let (spare, kept): (Vec<_>, Vec<_>) = free
        .into_iter()
        .partition(|slot| slot.number > highest_in_use);
    let (count, bytes) = remove_slots(spare, tidying);
    if count > 0 {
        tidying.removed.push(Removed {
            repository: id.clone(),
            what: RemovedKind::SpareSlots,
            count,
            bytes,
        });
    }
    let (mut count, mut bytes) = (0_u64, 0_u64);
    for slot in kept {
        let (removed, size) = remove_unfinished(&slot.dir, now, tidying);
        count = count.saturating_add(removed);
        bytes = bytes.saturating_add(size);
    }
    if count > 0 {
        tidying.removed.push(Removed {
            repository: id,
            what: RemovedKind::UnfinishedFiles,
            count,
            bytes,
        });
    }
}

/// The cache slots in a repository's folder `dir`: real folders, not links,
/// named by their number as slots are made (`0` to `63`, no leading zero).
fn slots(dir: &Path, tidying: &mut CacheTidying) -> (Vec<(u32, PathBuf)>, Listed) {
    let (entries, listed) = entries_listed(dir, tidying);
    let mut slots: Vec<(u32, PathBuf)> = entries
        .into_iter()
        .filter(is_folder)
        .filter_map(|entry| {
            let name = entry.file_name();
            let name = name.to_str()?;
            let number = name.parse::<u32>().ok()?;
            (number < MAX_CACHE_SLOTS && number.to_string() == name).then(|| (number, entry.path()))
        })
        .collect();
    slots.sort();
    (slots, listed)
}

/// Removes `slots`, each while its lock is held, and returns how many were
/// removed and the size of their files.
fn remove_slots(slots: Vec<FreeSlot>, tidying: &mut CacheTidying) -> (u64, u64) {
    let (mut count, mut bytes) = (0_u64, 0_u64);
    for slot in slots {
        let size = size_of(&slot.dir);
        // `remove_dir_all` removes a link it meets, never what it points to.
        match fs::remove_dir_all(&slot.dir) {
            Ok(()) => {
                count = count.saturating_add(1);
                bytes = bytes.saturating_add(size);
            }
            Err(error) => tidying.failed.push(NotRemoved {
                path: slot.dir.clone(),
                error,
            }),
        }
    }
    (count, bytes)
}

/// Removes the unfinished files rustic left in the slot `dir` more than
/// [`STALE_AFTER`] before `now`, and returns how many and their size.
fn remove_unfinished(dir: &Path, now: SystemTime, tidying: &mut CacheTidying) -> (u64, u64) {
    let (mut count, mut bytes) = (0_u64, 0_u64);
    let mut folders = vec![dir.to_owned()];
    while let Some(folder) = folders.pop() {
        for entry in entries(&folder, tidying) {
            if is_folder(&entry) {
                folders.push(entry.path());
                continue;
            }
            // A link named as an unfinished file is not one.
            let is_file = entry.file_type().is_ok_and(|kind| kind.is_file());
            if !is_file || !entry.file_name().to_str().is_some_and(is_id_temporary) {
                continue;
            }
            let Ok(metadata) = entry.metadata() else {
                continue;
            };
            let age = metadata
                .modified()
                .ok()
                .and_then(|modified| now.duration_since(modified).ok());
            if !age.is_some_and(|age| age > STALE_AFTER) {
                continue;
            }
            let path = entry.path();
            match fs::remove_file(&path) {
                Ok(()) => {
                    count = count.saturating_add(1);
                    bytes = bytes.saturating_add(metadata.len());
                }
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => tidying.failed.push(NotRemoved { path, error }),
            }
        }
    }
    (count, bytes)
}

/// The size of the regular files under `dir`, links not followed. What
/// can't be read counts as nothing: the size is only for the log.
fn size_of(dir: &Path) -> u64 {
    let mut bytes = 0_u64;
    let mut folders = vec![dir.to_owned()];
    while let Some(folder) = folders.pop() {
        let Ok(reader) = fs::read_dir(&folder) else {
            continue;
        };
        for entry in reader.flatten() {
            if is_folder(&entry) {
                folders.push(entry.path());
            } else if entry.file_type().is_ok_and(|kind| kind.is_file()) {
                let size = entry.metadata().map_or(0, |metadata| metadata.len());
                bytes = bytes.saturating_add(size);
            }
        }
    }
    bytes
}

/// Whether `entry` is a folder. `DirEntry::file_type` doesn't follow a
/// link, so a link to a folder is not one.
fn is_folder(entry: &fs::DirEntry) -> bool {
    entry.file_type().is_ok_and(|kind| kind.is_dir())
}

/// The entries of `dir`. A folder that can't be read, or an entry that
/// can't, is noted in `tidying`.
fn entries(dir: &Path, tidying: &mut CacheTidying) -> Vec<fs::DirEntry> {
    entries_listed(dir, tidying).0
}

/// Whether a folder's entries were all listed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Listed {
    Whole,
    /// The folder, or one of its entries, couldn't be read: what wasn't
    /// listed may be anything.
    InPart,
}

/// [`entries`], and whether they are all of them.
fn entries_listed(dir: &Path, tidying: &mut CacheTidying) -> (Vec<fs::DirEntry>, Listed) {
    let reader = match fs::read_dir(dir) {
        Ok(reader) => reader,
        Err(error) => {
            tidying.failed.push(NotRemoved {
                path: dir.to_owned(),
                error,
            });
            return (Vec::new(), Listed::InPart);
        }
    };
    let (mut entries, mut listed) = (Vec::new(), Listed::Whole);
    for entry in reader {
        match entry {
            Ok(entry) => entries.push(entry),
            Err(error) => {
                listed = Listed::InPart;
                tidying.failed.push(NotRemoved {
                    path: dir.to_owned(),
                    error,
                });
            }
        }
    }
    (entries, listed)
}

#[cfg(test)]
mod tests {
    use std::fs::{self, File, FileTimes};
    use std::time::Duration;

    use super::*;

    const DAY: Duration = STALE_AFTER;

    /// How long a cache no data folder claims is kept (§16 decision 250).
    const THIRTY_DAYS: Duration = Duration::from_secs(30 * 24 * 60 * 60);

    fn id(byte: &str) -> RepositoryId {
        RepositoryId::parse(&byte.repeat(32)).unwrap()
    }

    fn recorded(ids: &[&RepositoryId]) -> Recorded {
        Recorded::Exactly(ids.iter().map(|id| (*id).clone()).collect())
    }

    fn slot(root: &Path, id: &RepositoryId, number: u32) -> PathBuf {
        root.join(id.as_str()).join(number.to_string())
    }

    /// The data folder `name` under `parent`, made, and the owner it is,
    /// with an agent ID of its own.
    fn data_folder(parent: &Path, name: &str) -> CacheOwner {
        let dir = parent.join(name);
        fs::create_dir_all(&dir).unwrap();
        CacheOwner::of_data_folder(&dir, &format!("agent-{name}"))
    }

    /// Dates every claim on the cache in `dir` `ago` before now.
    fn backdate_claim(dir: &Path, ago: Duration) {
        for entry in fs::read_dir(dir.join(CLAIMS)).unwrap() {
            fs::File::options()
                .write(true)
                .open(entry.unwrap().path())
                .unwrap()
                .set_modified(SystemTime::now() - ago)
                .unwrap();
        }
    }

    /// The data folder of the daemon that tidies, apart from its cache
    /// folder, and the owner it is.
    fn own_data_folder() -> (tempfile::TempDir, CacheOwner) {
        let home = tempfile::tempdir().unwrap();
        let owner = data_folder(home.path(), "data");
        (home, owner)
    }

    /// Writes `bytes` bytes at `path`, making the folders above it.
    fn file(path: &Path, bytes: usize) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, vec![7_u8; bytes]).unwrap();
    }

    /// Fills `dir` as rustic fills a slot: its tag, and an index file of
    /// `bytes` bytes under the repository's ID. Returns the bytes written.
    fn cache(dir: &Path, bytes: usize) -> u64 {
        file(&dir.join("CACHEDIR.TAG"), 43);
        file(
            &dir.join("ab".repeat(32))
                .join("index")
                .join("cd")
                .join("cd".repeat(32)),
            bytes,
        );
        u64::try_from(43 + bytes).unwrap()
    }

    /// An unfinished file rustic left in the slot `dir`, last written `age`
    /// before `now`, of `bytes` bytes.
    fn unfinished(dir: &Path, name: &str, bytes: usize, now: SystemTime, age: Duration) -> PathBuf {
        let path = dir
            .join("ab".repeat(32))
            .join("snapshots")
            .join(format!("{}-tmp-", name.repeat(32)));
        file(&path, bytes);
        fs::set_times(&path, FileTimes::new().set_modified(now - age)).unwrap();
        path
    }

    /// Holds `dir`'s lock as another daemon's worker would. The lock belongs
    /// to the open file, so tidying's own open of the folder finds it held.
    fn other_worker_holds(dir: &Path) -> File {
        let folder = File::open(dir).unwrap();
        folder.try_lock().unwrap();
        folder
    }

    #[test]
    fn the_cache_of_a_repository_no_entry_records_is_removed_with_its_size() {
        let scratch = tempfile::tempdir().unwrap();
        let root = scratch.path();
        let (_home, this) = own_data_folder();
        let gone = id("0f");
        let bytes = cache(&slot(root, &gone, 0), 1000) + cache(&slot(root, &gone, 1), 500);
        // Its workers used it when an entry still recorded it.
        this.claim(&root.join(gone.as_str())).unwrap();
        let kept = id("1e");
        cache(&slot(root, &kept, 0), 10);

        let tidying = tidy_cache(root, &this, &recorded(&[&kept]), SystemTime::now());

        assert!(!root.join(gone.as_str()).exists(), "the folder is gone");
        assert!(slot(root, &kept, 0).join("CACHEDIR.TAG").exists());
        assert_eq!(
            tidying.removed,
            [Removed {
                repository: gone,
                what: RemovedKind::Unrecorded,
                count: 2,
                bytes,
            }]
        );
        assert!(tidying.failed.is_empty(), "{:?}", tidying.failed);
    }

    #[test]
    fn while_an_entry_records_no_id_every_repository_keeps_its_folder() {
        let scratch = tempfile::tempdir().unwrap();
        let root = scratch.path();
        let (_home, this) = own_data_folder();
        let now = SystemTime::now();
        let unknown = id("0f");
        cache(&slot(root, &unknown, 0), 1000);
        // Its workers used it: it may be the entry's repository.
        this.claim(&root.join(unknown.as_str())).unwrap();
        let old = unfinished(&slot(root, &unknown, 0), "aa", 70, now, DAY * 2);
        let spare = cache(&slot(root, &unknown, 1), 500);

        let tidying = tidy_cache(root, &this, &Recorded::NotAllKnown(BTreeSet::new()), now);

        assert!(slot(root, &unknown, 0).join("CACHEDIR.TAG").exists());
        assert!(!slot(root, &unknown, 1).exists(), "a spare slot still goes");
        assert!(!old.exists(), "an old unfinished file still goes");
        assert_eq!(
            tidying.removed,
            [
                Removed {
                    repository: unknown.clone(),
                    what: RemovedKind::SpareSlots,
                    count: 1,
                    bytes: spare,
                },
                Removed {
                    repository: unknown,
                    what: RemovedKind::UnfinishedFiles,
                    count: 1,
                    bytes: 70,
                },
            ]
        );
        assert!(tidying.failed.is_empty(), "{:?}", tidying.failed);
    }

    #[test]
    fn slots_above_slot_0_are_spare_when_no_worker_holds_one() {
        let scratch = tempfile::tempdir().unwrap();
        let root = scratch.path();
        let (_home, this) = own_data_folder();
        let repository = id("2d");
        cache(&slot(root, &repository, 0), 10);
        let bytes = cache(&slot(root, &repository, 1), 20) + cache(&slot(root, &repository, 7), 30);

        let tidying = tidy_cache(root, &this, &recorded(&[&repository]), SystemTime::now());

        assert!(slot(root, &repository, 0).join("CACHEDIR.TAG").exists());
        assert!(!slot(root, &repository, 1).exists());
        assert!(!slot(root, &repository, 7).exists());
        assert_eq!(
            tidying.removed,
            [Removed {
                repository,
                what: RemovedKind::SpareSlots,
                count: 2,
                bytes,
            }]
        );
    }

    #[test]
    fn a_recorded_repository_with_one_slot_loses_nothing() {
        let scratch = tempfile::tempdir().unwrap();
        let root = scratch.path();
        let (_home, this) = own_data_folder();
        let repository = id("3c");
        cache(&slot(root, &repository, 0), 10);

        let tidying = tidy_cache(root, &this, &recorded(&[&repository]), SystemTime::now());

        assert!(slot(root, &repository, 0).join("CACHEDIR.TAG").exists());
        assert!(tidying.removed.is_empty(), "{:?}", tidying.removed);
    }

    /// A worker that outlived a restarted daemon, or one of another daemon
    /// sharing the cache folder, holds its slot: that slot and every one
    /// below it are in use, and only those above are spare.
    #[test]
    fn a_slot_another_worker_holds_is_kept_with_every_slot_below_it() {
        let scratch = tempfile::tempdir().unwrap();
        let root = scratch.path();
        let (_home, this) = own_data_folder();
        let now = SystemTime::now();
        let repository = id("4b");
        for number in 0..=3 {
            cache(&slot(root, &repository, number), 10);
        }
        let left = unfinished(&slot(root, &repository, 2), "ee", 5, now, 2 * DAY);
        let _worker = other_worker_holds(&slot(root, &repository, 2));

        let tidying = tidy_cache(root, &this, &recorded(&[&repository]), now);

        for number in 0..=2 {
            assert!(
                slot(root, &repository, number)
                    .join("CACHEDIR.TAG")
                    .exists(),
                "slot {number} is kept"
            );
        }
        assert!(left.exists(), "the held slot is not touched");
        assert!(!slot(root, &repository, 3).exists(), "slot 3 is spare");
        assert_eq!(
            tidying
                .removed
                .iter()
                .map(|removed| (removed.what, removed.count))
                .collect::<Vec<_>>(),
            [(RemovedKind::SpareSlots, 1)]
        );
    }

    /// The claim stays until every slot is gone: the next start removes the
    /// slot the worker held, though nothing else then says whose it was.
    #[test]
    fn a_slot_another_worker_holds_keeps_the_folder_of_a_repository_no_entry_records() {
        let scratch = tempfile::tempdir().unwrap();
        let root = scratch.path();
        let (_home, this) = own_data_folder();
        let gone = id("5a");
        let bytes = cache(&slot(root, &gone, 0), 10);
        let held = cache(&slot(root, &gone, 1), 10);
        this.claim(&root.join(gone.as_str())).unwrap();
        let worker = other_worker_holds(&slot(root, &gone, 1));

        let tidying = tidy_cache(root, &this, &recorded(&[]), SystemTime::now());

        assert!(!slot(root, &gone, 0).exists());
        assert!(slot(root, &gone, 1).join("CACHEDIR.TAG").exists());
        assert_eq!(
            tidying.removed,
            [Removed {
                repository: gone.clone(),
                what: RemovedKind::Unrecorded,
                count: 1,
                bytes,
            }]
        );
        assert!(tidying.failed.is_empty(), "{:?}", tidying.failed);

        drop(worker);
        let tidying = tidy_cache(root, &this, &recorded(&[]), SystemTime::now());

        assert!(!root.join(gone.as_str()).exists(), "the folder is gone");
        assert_eq!(
            tidying.removed,
            [Removed {
                repository: gone,
                what: RemovedKind::Unrecorded,
                count: 1,
                bytes: held,
            }]
        );
    }

    /// Two Ladderbacks of one user, each on a data folder of its own, can
    /// share one cache folder (#2535): what one's workers use and the other
    /// doesn't record is the first's, and the second leaves it in place
    /// but for the slots no worker will use again.
    #[test]
    fn the_cache_another_data_folder_uses_is_kept_though_no_entry_here_records_it() {
        let scratch = tempfile::tempdir().unwrap();
        let root = scratch.path();
        let (home, this) = own_data_folder();
        let other = data_folder(home.path(), "other");
        let theirs = id("6d");
        cache(&slot(root, &theirs, 0), 1000);
        let spare = cache(&slot(root, &theirs, 1), 500);
        other.claim(&root.join(theirs.as_str())).unwrap();

        let tidying = tidy_cache(root, &this, &recorded(&[]), SystemTime::now());

        assert!(slot(root, &theirs, 0).join("CACHEDIR.TAG").exists());
        assert!(!slot(root, &theirs, 1).exists(), "a spare slot still goes");
        assert_eq!(
            tidying.removed,
            [Removed {
                repository: theirs,
                what: RemovedKind::SpareSlots,
                count: 1,
                bytes: spare,
            }]
        );
        assert!(tidying.failed.is_empty(), "{:?}", tidying.failed);
    }

    /// Two data folders that back up to one repository share its cache:
    /// each that stops recording it lets go of its claim, and the last one
    /// removes it.
    #[test]
    fn a_shared_cache_goes_once_no_data_folder_that_used_it_records_it() {
        let scratch = tempfile::tempdir().unwrap();
        let root = scratch.path();
        let (home, this) = own_data_folder();
        let other = data_folder(home.path(), "other");
        let shared = id("7c");
        let bytes = cache(&slot(root, &shared, 0), 1000);
        this.claim(&root.join(shared.as_str())).unwrap();
        other.claim(&root.join(shared.as_str())).unwrap();

        let first = tidy_cache(root, &this, &recorded(&[]), SystemTime::now());

        assert!(slot(root, &shared, 0).join("CACHEDIR.TAG").exists());
        assert!(first.removed.is_empty(), "{:?}", first.removed);

        let last = tidy_cache(root, &other, &recorded(&[]), SystemTime::now());

        assert!(!root.join(shared.as_str()).exists(), "the folder is gone");
        assert_eq!(
            last.removed,
            [Removed {
                repository: shared,
                what: RemovedKind::Unrecorded,
                count: 1,
                bytes,
            }]
        );
        assert!(last.failed.is_empty(), "{:?}", last.failed);
    }

    /// A data folder that was removed or moved runs no daemon there again:
    /// its claim keeps nothing.
    #[test]
    fn the_claim_of_a_data_folder_that_is_gone_keeps_nothing() {
        let scratch = tempfile::tempdir().unwrap();
        let root = scratch.path();
        let (home, this) = own_data_folder();
        let gone_folder = data_folder(home.path(), "moved");
        let shared = id("8b");
        let bytes = cache(&slot(root, &shared, 0), 1000);
        gone_folder.claim(&root.join(shared.as_str())).unwrap();
        this.claim(&root.join(shared.as_str())).unwrap();
        fs::remove_dir(home.path().join("moved")).unwrap();

        let tidying = tidy_cache(
            root,
            &this,
            &recorded(&[]),
            SystemTime::now() + THIRTY_DAYS + DAY,
        );

        assert!(!root.join(shared.as_str()).exists(), "the folder is gone");
        assert_eq!(
            tidying.removed,
            [Removed {
                repository: shared,
                what: RemovedKind::Unrecorded,
                count: 1,
                bytes,
            }]
        );
    }

    /// A data folder this one can't see, as a container's is to its host
    /// sharing the cache folder, still claims what it claimed in the last
    /// 30 days: each start and each slot its workers take renew its claim.
    #[test]
    fn a_claim_renewed_in_the_last_30_days_keeps_the_cache_though_its_folder_is_not_seen() {
        let scratch = tempfile::tempdir().unwrap();
        let root = scratch.path();
        let (home, this) = own_data_folder();
        let unseen = data_folder(home.path(), "unseen");
        let theirs = id("8c");
        let dir = root.join(theirs.as_str());
        cache(&slot(root, &theirs, 0), 1000);
        unseen.claim(&dir).unwrap();
        backdate_claim(&dir, THIRTY_DAYS + DAY);
        unseen.claim(&dir).unwrap();
        fs::remove_dir(home.path().join("unseen")).unwrap();

        let tidying = tidy_cache(root, &this, &recorded(&[]), SystemTime::now());

        assert!(slot(root, &theirs, 0).join("CACHEDIR.TAG").exists());
        assert!(tidying.removed.is_empty(), "{:?}", tidying.removed);
    }

    /// A claim renewed exactly 30 days before still keeps its cache; one
    /// second later it doesn't.
    #[test]
    fn a_claim_whose_folder_is_not_seen_keeps_the_cache_30_days_to_the_second() {
        let scratch = tempfile::tempdir().unwrap();
        let root = scratch.path();
        let (home, this) = own_data_folder();
        let unseen = data_folder(home.path(), "unseen");
        let theirs = id("8b");
        let dir = root.join(theirs.as_str());
        cache(&slot(root, &theirs, 0), 1000);
        unseen.claim(&dir).unwrap();
        fs::remove_dir(home.path().join("unseen")).unwrap();
        // A whole second, which every file system dates exactly.
        let renewed = SystemTime::UNIX_EPOCH
            + Duration::from_secs(
                SystemTime::now()
                    .duration_since(SystemTime::UNIX_EPOCH)
                    .unwrap()
                    .as_secs(),
            );
        for entry in fs::read_dir(dir.join(CLAIMS)).unwrap() {
            fs::File::options()
                .write(true)
                .open(entry.unwrap().path())
                .unwrap()
                .set_modified(renewed)
                .unwrap();
        }

        let within = tidy_cache(root, &this, &recorded(&[]), renewed + THIRTY_DAYS);

        assert!(within.removed.is_empty(), "{:?}", within.removed);

        let after = tidy_cache(
            root,
            &this,
            &recorded(&[]),
            renewed + THIRTY_DAYS + Duration::from_secs(1),
        );

        assert!(!dir.exists(), "the folder is gone");
        assert_eq!(after.removed.len(), 1, "{:?}", after.removed);
    }

    /// A data folder's device number can change across a reboot or a
    /// remount (a btrfs subvolume, a network mount, an external disk): its
    /// own claim, with its agent ID, inode and path, is still its own.
    #[cfg(unix)]
    #[test]
    fn a_claim_from_before_the_data_folders_device_changed_is_its_own() {
        use std::os::unix::fs::MetadataExt;

        let scratch = tempfile::tempdir().unwrap();
        let root = scratch.path();
        let (home, this) = own_data_folder();
        let folder = fs::canonicalize(home.path().join("data")).unwrap();
        let found = fs::metadata(&folder).unwrap();
        let gone = id("86");
        let bytes = cache(&slot(root, &gone, 0), 1000);
        let mut held = format!(
            "agent-data\n{}:{}\n",
            found.dev().wrapping_add(1),
            found.ino()
        )
        .into_bytes();
        held.extend_from_slice(folder.as_os_str().as_encoded_bytes());
        file(
            &root
                .join(gone.as_str())
                .join(CLAIMS)
                .join("0123456789abcdef"),
            0,
        );
        fs::write(
            root.join(gone.as_str())
                .join(CLAIMS)
                .join("0123456789abcdef"),
            held,
        )
        .unwrap();

        let tidying = tidy_cache(root, &this, &recorded(&[]), SystemTime::now());

        assert!(!root.join(gone.as_str()).exists(), "the folder is gone");
        assert_eq!(
            tidying.removed,
            [Removed {
                repository: gone,
                what: RemovedKind::Unrecorded,
                count: 1,
                bytes,
            }]
        );
    }

    /// A gone data folder's claim renewed after the tidy found it, before
    /// any slot of its cache is removed, keeps the whole cache.
    #[test]
    fn a_gone_claim_renewed_while_the_tidy_runs_keeps_the_cache() {
        let scratch = tempfile::tempdir().unwrap();
        let root = scratch.path();
        let (home, this) = own_data_folder();
        let unseen = data_folder(home.path(), "unseen");
        let theirs = id("85");
        let dir = root.join(theirs.as_str());
        cache(&slot(root, &theirs, 0), 1000);
        cache(&slot(root, &theirs, 1), 1000);
        unseen.claim(&dir).unwrap();
        backdate_claim(&dir, THIRTY_DAYS + DAY);
        fs::remove_dir(home.path().join("unseen")).unwrap();

        let tidying = tidy_cache_between(
            root,
            &this,
            &recorded(&[]),
            SystemTime::now(),
            &mut |locked| {
                if locked == dir {
                    unseen.claim(locked).unwrap();
                }
            },
        );

        assert!(slot(root, &theirs, 0).join("CACHEDIR.TAG").exists());
        assert!(
            tidying
                .removed
                .iter()
                .all(|removed| removed.what == RemovedKind::SpareSlots),
            "{:?}",
            tidying.removed
        );
    }

    /// A copy of a data folder holds the original's agent ID: at another
    /// path, beside the original, it keeps the original's caches as
    /// another's (#2535's own case, a rollback test on a copy).
    #[test]
    fn a_copy_of_a_data_folder_keeps_the_originals_caches() {
        let scratch = tempfile::tempdir().unwrap();
        let root = scratch.path();
        let home = tempfile::tempdir().unwrap();
        let (original, copy) = (home.path().join("original"), home.path().join("copy"));
        fs::create_dir_all(&original).unwrap();
        fs::create_dir_all(&copy).unwrap();
        let theirs = id("8a");
        cache(&slot(root, &theirs, 0), 1000);
        CacheOwner::of_data_folder(&original, "same-agent")
            .claim(&root.join(theirs.as_str()))
            .unwrap();
        let copied = CacheOwner::of_data_folder(&copy, "same-agent");

        let tidying = tidy_cache(root, &copied, &recorded(&[]), SystemTime::now());

        assert!(slot(root, &theirs, 0).join("CACHEDIR.TAG").exists());
        assert!(tidying.removed.is_empty(), "{:?}", tidying.removed);
    }

    /// A copy of a data folder at the original's path, as a copied volume
    /// in another container, has the original's agent ID and path but is
    /// another folder: it keeps the original's caches.
    #[cfg(unix)]
    #[test]
    fn a_copy_at_the_originals_path_keeps_its_caches() {
        let scratch = tempfile::tempdir().unwrap();
        let root = scratch.path();
        let home = tempfile::tempdir().unwrap();
        let folder = home.path().join("data");
        fs::create_dir_all(&folder).unwrap();
        let theirs = id("89");
        cache(&slot(root, &theirs, 0), 1000);
        CacheOwner::of_data_folder(&folder, "same-agent")
            .claim(&root.join(theirs.as_str()))
            .unwrap();
        // Another folder in its place, made while the first still was.
        let copy = home.path().join("copy");
        fs::create_dir_all(&copy).unwrap();
        fs::remove_dir(&folder).unwrap();
        fs::rename(&copy, &folder).unwrap();
        let copied = CacheOwner::of_data_folder(&folder, "same-agent");

        let tidying = tidy_cache(root, &copied, &recorded(&[]), SystemTime::now());

        assert!(slot(root, &theirs, 0).join("CACHEDIR.TAG").exists());
        assert!(tidying.removed.is_empty(), "{:?}", tidying.removed);
    }

    /// While the daemon runs, its claims on the caches of the repositories
    /// its entries record are renewed, slot or no slot, so another data
    /// folder that can't see this one keeps them; a cache that isn't there
    /// isn't made.
    #[test]
    fn renewing_claims_renews_those_on_recorded_repositories_caches() {
        let scratch = tempfile::tempdir().unwrap();
        let root = scratch.path();
        let (home, this) = own_data_folder();
        let (kept, absent) = (id("88"), id("87"));
        let dir = root.join(kept.as_str());
        cache(&slot(root, &kept, 0), 1000);
        this.claim(&dir).unwrap();
        backdate_claim(&dir, THIRTY_DAYS + DAY);

        let failed = renew_claims(root, &this, &recorded(&[&kept, &absent]));

        assert!(failed.is_empty(), "{failed:?}");
        assert!(!root.join(absent.as_str()).exists(), "a cache was made");
        // The folder is gone from where another data folder looks.
        fs::rename(home.path().join("data"), home.path().join("away")).unwrap();
        let other = data_folder(home.path(), "other");
        let tidying = tidy_cache(root, &other, &recorded(&[]), SystemTime::now());
        assert!(slot(root, &kept, 0).join("CACHEDIR.TAG").exists());
        assert!(tidying.removed.is_empty(), "{:?}", tidying.removed);
    }

    /// Two data folders at one path, as two containers with the same
    /// layout sharing one cache volume, are two Ladderbacks: each has its
    /// own agent ID, and keeps the caches the other claims (#2535).
    #[test]
    fn two_data_folders_at_one_path_keep_each_others_caches() {
        let scratch = tempfile::tempdir().unwrap();
        let root = scratch.path();
        let home = tempfile::tempdir().unwrap();
        let folder = home.path().join("data");
        fs::create_dir_all(&folder).unwrap();
        let first = CacheOwner::of_data_folder(&folder, "first-agent");
        let second = CacheOwner::of_data_folder(&folder, "second-agent");
        let theirs = id("8d");
        cache(&slot(root, &theirs, 0), 1000);
        first.claim(&root.join(theirs.as_str())).unwrap();

        let tidying = tidy_cache(root, &second, &recorded(&[]), SystemTime::now());

        assert!(slot(root, &theirs, 0).join("CACHEDIR.TAG").exists());
        assert!(tidying.removed.is_empty(), "{:?}", tidying.removed);
    }

    /// A data folder moved and linked back from its old path made its
    /// claims at the old path: they are its own, and go with its cache.
    #[cfg(unix)]
    #[test]
    fn a_claim_made_at_the_data_folders_old_path_is_its_own() {
        let scratch = tempfile::tempdir().unwrap();
        let root = scratch.path();
        let home = tempfile::tempdir().unwrap();
        let (old, new) = (home.path().join("old"), home.path().join("new"));
        fs::create_dir_all(&old).unwrap();
        let gone = id("8e");
        let bytes = cache(&slot(root, &gone, 0), 1000);
        CacheOwner::of_data_folder(&old, "moved-agent")
            .claim(&root.join(gone.as_str()))
            .unwrap();
        fs::rename(&old, &new).unwrap();
        std::os::unix::fs::symlink(&new, &old).unwrap();
        let this = CacheOwner::of_data_folder(&new, "moved-agent");

        let tidying = tidy_cache(root, &this, &recorded(&[]), SystemTime::now());

        assert!(!root.join(gone.as_str()).exists(), "the folder is gone");
        assert_eq!(
            tidying.removed,
            [Removed {
                repository: gone,
                what: RemovedKind::Unrecorded,
                count: 1,
                bytes,
            }]
        );
    }

    /// A claim that holds nothing, or what no data folder's claim holds,
    /// may still be some data folder's: the cache is kept.
    #[test]
    fn a_claim_that_names_no_data_folder_keeps_the_cache() {
        for held in [&b""[..], b"no line between an agent and a path"] {
            let scratch = tempfile::tempdir().unwrap();
            let root = scratch.path();
            let (_home, this) = own_data_folder();
            let theirs = id("8f");
            let claims = root.join(theirs.as_str()).join(CLAIMS);
            cache(&slot(root, &theirs, 0), 1000);
            fs::create_dir_all(&claims).unwrap();
            fs::write(claims.join("0123456789abcdef"), held).unwrap();
            backdate_claim(&root.join(theirs.as_str()), THIRTY_DAYS + DAY);

            let tidying = tidy_cache(root, &this, &recorded(&[]), SystemTime::now());

            assert!(slot(root, &theirs, 0).join("CACHEDIR.TAG").exists());
            assert!(tidying.removed.is_empty(), "{:?}", tidying.removed);
        }
    }

    /// The claims' folder of a repository an entry records that is a link
    /// out of the cache folder: nothing is written through it, and the
    /// reason is said.
    #[cfg(unix)]
    #[test]
    fn a_recorded_repositorys_claims_folder_that_is_a_link_is_a_failure() {
        let scratch = tempfile::tempdir().unwrap();
        let root = scratch.path().join("cache");
        let outside = scratch.path().join("outside");
        fs::create_dir_all(&outside).unwrap();
        let (_home, this) = own_data_folder();
        let repository = id("9b");
        let dir = root.join(repository.as_str());
        cache(&slot(&root, &repository, 0), 10);
        std::os::unix::fs::symlink(&outside, dir.join(CLAIMS)).unwrap();

        let tidying = tidy_cache(&root, &this, &recorded(&[&repository]), SystemTime::now());

        assert_eq!(
            fs::read_dir(&outside).unwrap().count(),
            0,
            "written outside"
        );
        assert_eq!(
            tidying
                .failed
                .iter()
                .map(|failed| &failed.path)
                .collect::<Vec<_>>(),
            [&dir.join(CLAIMS)]
        );
    }

    /// What is named as the date a cache was found unclaimed but isn't a
    /// file, a link or a folder, dates nothing: the cache is kept, and
    /// that is said.
    #[cfg(unix)]
    #[test]
    fn an_unclaimed_date_that_is_not_a_file_is_a_failure() {
        let scratch = tempfile::tempdir().unwrap();
        let root = scratch.path();
        let (_home, this) = own_data_folder();
        let (folder, linked) = (id("9c"), id("9d"));
        cache(&slot(root, &folder, 0), 10);
        fs::create_dir(root.join(folder.as_str()).join(UNCLAIMED)).unwrap();
        cache(&slot(root, &linked, 0), 10);
        let old = scratch.path().join("old");
        file(&old, 0);
        fs::File::options()
            .write(true)
            .open(&old)
            .unwrap()
            .set_modified(SystemTime::now() - 2 * THIRTY_DAYS)
            .unwrap();
        std::os::unix::fs::symlink(&old, root.join(linked.as_str()).join(UNCLAIMED)).unwrap();

        let tidying = tidy_cache(root, &this, &recorded(&[]), SystemTime::now());

        assert!(slot(root, &folder, 0).join("CACHEDIR.TAG").exists());
        assert!(slot(root, &linked, 0).join("CACHEDIR.TAG").exists());
        assert!(tidying.removed.is_empty(), "{:?}", tidying.removed);
        assert_eq!(
            tidying
                .failed
                .iter()
                .map(|failed| &failed.path)
                .collect::<Vec<_>>(),
            [
                &root.join(folder.as_str()).join(UNCLAIMED),
                &root.join(linked.as_str()).join(UNCLAIMED),
            ]
        );
    }

    /// A cache first found unclaimed and claimed since by this data
    /// folder's workers goes whole once no entry records it: the date it
    /// was found goes with it.
    #[test]
    fn a_cache_found_unclaimed_and_claimed_since_goes_whole() {
        let scratch = tempfile::tempdir().unwrap();
        let root = scratch.path();
        let (_home, this) = own_data_folder();
        let gone = id("9e");
        let bytes = cache(&slot(root, &gone, 0), 1000);
        tidy_cache(root, &this, &recorded(&[]), SystemTime::now());
        assert!(root.join(gone.as_str()).join(UNCLAIMED).exists());
        this.claim(&root.join(gone.as_str())).unwrap();

        let tidying = tidy_cache(root, &this, &recorded(&[]), SystemTime::now());

        assert!(!root.join(gone.as_str()).exists(), "the folder is gone");
        assert_eq!(
            tidying.removed,
            [Removed {
                repository: gone,
                what: RemovedKind::Unrecorded,
                count: 1,
                bytes,
            }]
        );
        assert!(tidying.failed.is_empty(), "{:?}", tidying.failed);
    }

    /// Something not a claim in the claims' folder keeps the folder, and
    /// that is no failure: the user's own file, or one a later build
    /// writes.
    #[test]
    fn what_else_the_claims_folder_holds_keeps_it_and_is_no_failure() {
        let scratch = tempfile::tempdir().unwrap();
        let root = scratch.path();
        let (_home, this) = own_data_folder();
        let gone = id("9f");
        let dir = root.join(gone.as_str());
        cache(&slot(root, &gone, 0), 1000);
        this.claim(&dir).unwrap();
        file(&dir.join(CLAIMS).join("readme"), 10);

        let tidying = tidy_cache(root, &this, &recorded(&[]), SystemTime::now());

        assert!(!slot(root, &gone, 0).exists(), "the slot is gone");
        assert!(dir.join(CLAIMS).join("readme").exists());
        assert_eq!(fs::read_dir(dir.join(CLAIMS)).unwrap().count(), 1);
        assert!(tidying.failed.is_empty(), "{:?}", tidying.failed);
    }

    /// A slot that can't be removed keeps the claim on its cache, so the
    /// next start still knows whose it is.
    #[cfg(unix)]
    #[test]
    fn a_claim_stays_while_a_slot_of_its_cache_cannot_be_removed() {
        use std::os::unix::fs::PermissionsExt;

        let scratch = tempfile::tempdir().unwrap();
        let root = scratch.path();
        let (_home, this) = own_data_folder();
        let gone = id("a1");
        let dir = root.join(gone.as_str());
        cache(&slot(root, &gone, 0), 1000);
        let stuck = slot(root, &gone, 0).join("index");
        file(&stuck.join("pack"), 10);
        this.claim(&dir).unwrap();
        fs::set_permissions(&stuck, fs::Permissions::from_mode(0o500)).unwrap();
        let removable_anyway = fs::write(stuck.join("probe"), b"").is_ok();

        let tidying = tidy_cache(root, &this, &recorded(&[]), SystemTime::now());

        fs::set_permissions(&stuck, fs::Permissions::from_mode(0o700)).unwrap();
        if removable_anyway {
            testkit::skip!("running as root: permissions don't stop writing to a folder");
        }
        assert_eq!(fs::read_dir(dir.join(CLAIMS)).unwrap().count(), 1);
        assert!(!tidying.failed.is_empty());
    }

    /// A cache no data folder claims was made by a build from before
    /// claims, whose daemon may still run beside this one: it is kept for
    /// 30 days after a tidying first finds it, and goes then.
    #[test]
    fn an_unclaimed_cache_is_kept_for_30_days_after_it_is_first_found() {
        let scratch = tempfile::tempdir().unwrap();
        let root = scratch.path();
        let (_home, this) = own_data_folder();
        // A whole second, which every file system dates exactly.
        let now = SystemTime::UNIX_EPOCH
            + Duration::from_secs(
                SystemTime::now()
                    .duration_since(SystemTime::UNIX_EPOCH)
                    .unwrap()
                    .as_secs(),
            );
        let legacy = id("9a");
        let bytes = cache(&slot(root, &legacy, 0), 1000);

        let found = tidy_cache(root, &this, &recorded(&[]), now);
        let within = tidy_cache(root, &this, &recorded(&[]), now + THIRTY_DAYS);

        assert!(found.removed.is_empty(), "{:?}", found.removed);
        assert!(within.removed.is_empty(), "{:?}", within.removed);
        assert!(slot(root, &legacy, 0).join("CACHEDIR.TAG").exists());

        let after = tidy_cache(
            root,
            &this,
            &recorded(&[]),
            now + THIRTY_DAYS + Duration::from_secs(1),
        );

        assert!(!root.join(legacy.as_str()).exists(), "the folder is gone");
        assert_eq!(
            after.removed,
            [Removed {
                repository: legacy,
                what: RemovedKind::Unclaimed,
                count: 1,
                bytes,
            }]
        );
        assert!(after.failed.is_empty(), "{:?}", after.failed);
    }

    /// Only a regular file named as a claim (16 lowercase hex digits) is
    /// one: what else the claims' folder holds, a claim being written
    /// included, keeps no cache, though it names a data folder that exists.
    #[test]
    fn what_in_the_claims_folder_is_not_named_as_a_claim_is_none() {
        let scratch = tempfile::tempdir().unwrap();
        let root = scratch.path();
        let (home, this) = own_data_folder();
        let now = SystemTime::now();
        let stray = id("9e");
        let bytes = cache(&slot(root, &stray, 0), 1000);
        let claims = root.join(stray.as_str()).join(CLAIMS);
        let existing = home.path().join("data");
        fs::create_dir_all(claims.join("fedcba9876543210")).unwrap();
        for name in ["readme", "0123456789ABCDEF", "0123456789abcdef.partial"] {
            fs::write(claims.join(name), existing.as_os_str().as_encoded_bytes()).unwrap();
        }

        let found = tidy_cache(root, &this, &recorded(&[]), now);
        let after = tidy_cache(
            root,
            &this,
            &recorded(&[]),
            now + THIRTY_DAYS + Duration::from_secs(60),
        );

        assert!(found.removed.is_empty(), "{:?}", found.removed);
        assert!(!slot(root, &stray, 0).exists(), "the cache is gone");
        assert_eq!(
            after.removed,
            [Removed {
                repository: stray,
                what: RemovedKind::Unclaimed,
                count: 1,
                bytes,
            }]
        );
    }

    /// A claim that can't be let go of is said, and the cache it claims is
    /// kept all the same.
    #[cfg(unix)]
    #[test]
    fn a_claim_that_cannot_be_let_go_of_is_a_failure() {
        use std::os::unix::fs::PermissionsExt;

        let scratch = tempfile::tempdir().unwrap();
        let root = scratch.path();
        let (home, this) = own_data_folder();
        let other = data_folder(home.path(), "other");
        let shared = id("8d");
        cache(&slot(root, &shared, 0), 1000);
        this.claim(&root.join(shared.as_str())).unwrap();
        other.claim(&root.join(shared.as_str())).unwrap();
        let claims = root.join(shared.as_str()).join(CLAIMS);
        fs::set_permissions(&claims, fs::Permissions::from_mode(0o500)).unwrap();
        let writable_anyway = fs::write(claims.join("probe"), b"").is_ok();

        let tidying = tidy_cache(root, &this, &recorded(&[]), SystemTime::now());

        fs::set_permissions(&claims, fs::Permissions::from_mode(0o700)).unwrap();
        if writable_anyway {
            testkit::skip!("running as root: permissions don't stop writing to a folder");
        }
        assert!(slot(root, &shared, 0).join("CACHEDIR.TAG").exists());
        assert!(tidying.removed.is_empty(), "{:?}", tidying.removed);
        assert_eq!(
            tidying
                .failed
                .iter()
                .map(|failed| failed.error.kind())
                .collect::<Vec<_>>(),
            [io::ErrorKind::PermissionDenied]
        );
    }

    /// A repository's folder whose slots can't be listed may still hold
    /// one: its claims stay, and the failure is listed.
    #[cfg(unix)]
    #[test]
    fn a_repository_whose_slots_cannot_be_listed_keeps_its_claims() {
        use std::os::unix::fs::PermissionsExt;

        let scratch = tempfile::tempdir().unwrap();
        let root = scratch.path();
        let (_home, this) = own_data_folder();
        let gone = id("8f");
        let dir = root.join(gone.as_str());
        cache(&slot(root, &gone, 0), 10);
        this.claim(&dir).unwrap();
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o300)).unwrap();
        let listable_anyway = fs::read_dir(&dir).is_ok();

        let tidying = tidy_cache(root, &this, &recorded(&[]), SystemTime::now());

        fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
        if listable_anyway {
            testkit::skip!("running as root: permissions don't stop listing a folder");
        }
        assert!(slot(root, &gone, 0).join("CACHEDIR.TAG").exists());
        assert!(
            dir.join(CLAIMS).join(this_claim_name(&this)).exists(),
            "the claim stays"
        );
        assert!(
            tidying.failed.iter().any(|failed| failed.path == dir
                && failed.error.kind() == io::ErrorKind::PermissionDenied),
            "{:?}",
            tidying.failed
        );
        assert!(tidying.removed.is_empty(), "{:?}", tidying.removed);
    }

    /// A repository's folder listed whole that holds no slot, only this
    /// data folder's claim, goes.
    #[test]
    fn a_repository_listed_with_no_slot_goes() {
        let scratch = tempfile::tempdir().unwrap();
        let root = scratch.path();
        let (_home, this) = own_data_folder();
        let gone = id("90");
        let dir = root.join(gone.as_str());
        this.claim(&dir).unwrap();

        let tidying = tidy_cache(root, &this, &recorded(&[]), SystemTime::now());

        assert!(!dir.exists(), "the folder is gone");
        assert!(tidying.failed.is_empty(), "{:?}", tidying.failed);
    }

    /// The name of `owner`'s claim, the one file it puts in a claims'
    /// folder.
    fn this_claim_name(owner: &CacheOwner) -> std::ffi::OsString {
        let scratch = tempfile::tempdir().unwrap();
        owner.claim(scratch.path()).unwrap();
        fs::read_dir(scratch.path().join(CLAIMS))
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .file_name()
    }

    /// The claims' folder of a cache that went and can't be removed is
    /// said: the folder it is in can't be written to.
    #[cfg(unix)]
    #[test]
    fn a_claims_folder_that_cannot_be_removed_is_a_failure() {
        use std::os::unix::fs::PermissionsExt;

        let scratch = tempfile::tempdir().unwrap();
        let root = scratch.path();
        let (_home, this) = own_data_folder();
        let gone = id("8e");
        let dir = root.join(gone.as_str());
        this.claim(&dir).unwrap();
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o500)).unwrap();
        let writable_anyway = fs::write(dir.join("probe"), b"").is_ok();

        let tidying = tidy_cache(root, &this, &recorded(&[]), SystemTime::now());

        fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
        if writable_anyway {
            testkit::skip!("running as root: permissions don't stop writing to a folder");
        }
        assert_eq!(
            tidying
                .failed
                .iter()
                .map(|failed| (&failed.path, failed.error.kind()))
                .collect::<Vec<_>>(),
            [(&dir.join(CLAIMS), io::ErrorKind::PermissionDenied)]
        );
    }

    /// Claims that can't be looked at may be another data folder's: the
    /// cache is kept, never dated as one no data folder claims, and the
    /// reason is said.
    #[cfg(unix)]
    #[test]
    fn claims_that_cannot_be_looked_at_keep_the_cache() {
        use std::os::unix::fs::PermissionsExt;

        let scratch = tempfile::tempdir().unwrap();
        let root = scratch.path();
        let (home, this) = own_data_folder();
        let theirs = id("8f");
        let dir = root.join(theirs.as_str());
        cache(&slot(root, &theirs, 0), 1000);
        data_folder(home.path(), "other").claim(&dir).unwrap();
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o000)).unwrap();
        let opens_anyway = fs::read_dir(&dir).is_ok();

        let tidying = tidy_cache(root, &this, &recorded(&[]), SystemTime::now());

        fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
        if opens_anyway {
            testkit::skip!("running as root: permissions don't stop opening a folder");
        }
        assert!(slot(root, &theirs, 0).join("CACHEDIR.TAG").exists());
        assert!(!dir.join(UNCLAIMED).exists(), "the cache was dated");
        assert_eq!(
            tidying
                .failed
                .iter()
                .map(|failed| (&failed.path, failed.error.kind()))
                .collect::<Vec<_>>(),
            [
                (&dir.join(CLAIMS), io::ErrorKind::PermissionDenied),
                (&dir, io::ErrorKind::PermissionDenied),
            ]
        );
    }

    /// A daemon given its data folder through a link is the same data
    /// folder: the cache it claimed that way is its own, not another's.
    #[cfg(unix)]
    #[test]
    fn a_data_folder_reached_through_a_link_claims_as_itself() {
        let scratch = tempfile::tempdir().unwrap();
        let root = scratch.path();
        let (home, this) = own_data_folder();
        let linked = home.path().join("linked");
        std::os::unix::fs::symlink(home.path().join("data"), &linked).unwrap();
        let gone = id("5f");
        let bytes = cache(&slot(root, &gone, 0), 1000);
        CacheOwner::of_data_folder(&linked, "agent-data")
            .claim(&root.join(gone.as_str()))
            .unwrap();

        let tidying = tidy_cache(root, &this, &recorded(&[]), SystemTime::now());

        assert!(!root.join(gone.as_str()).exists(), "the folder is gone");
        assert_eq!(
            tidying.removed,
            [Removed {
                repository: gone,
                what: RemovedKind::Unrecorded,
                count: 1,
                bytes,
            }]
        );
    }

    /// A data folder claims at start the caches of the repositories its
    /// entries record, those an earlier build made included, so another
    /// data folder's start never finds them unclaimed, even while an entry
    /// records no ID.
    #[test]
    fn the_caches_of_the_repositories_entries_record_are_claimed_at_start() {
        let recordings: [fn(BTreeSet<RepositoryId>) -> Recorded; 2] =
            [Recorded::Exactly, Recorded::NotAllKnown];
        for recording in recordings {
            let scratch = tempfile::tempdir().unwrap();
            let root = scratch.path();
            let (home, this) = own_data_folder();
            let other = data_folder(home.path(), "other");
            let now = SystemTime::now();
            let recorded_here = id("ab");
            cache(&slot(root, &recorded_here, 0), 1000);

            tidy_cache(
                root,
                &this,
                &recording(BTreeSet::from([recorded_here.clone()])),
                now,
            );
            let found = tidy_cache(root, &other, &recorded(&[]), now);
            let later = tidy_cache(
                root,
                &other,
                &recorded(&[]),
                now + THIRTY_DAYS + Duration::from_secs(60),
            );

            assert!(slot(root, &recorded_here, 0).join("CACHEDIR.TAG").exists());
            assert!(found.removed.is_empty(), "{:?}", found.removed);
            assert!(later.removed.is_empty(), "{:?}", later.removed);
        }
    }

    /// A slot whose lock can't be looked at may be a running worker's: it
    /// counts as in use with every slot below it, and the reason is noted.
    #[cfg(unix)]
    #[test]
    fn a_slot_that_cannot_be_looked_at_counts_as_in_use() {
        use std::os::unix::fs::PermissionsExt;

        let scratch = tempfile::tempdir().unwrap();
        let root = scratch.path();
        let repository = id("78");
        for number in 0..=3 {
            cache(&slot(root, &repository, number), 10);
        }
        let closed = slot(root, &repository, 2);
        fs::set_permissions(&closed, fs::Permissions::from_mode(0o000)).unwrap();
        let opens_anyway = File::open(&closed).is_ok();
        let (_home, this) = own_data_folder();

        let tidying = tidy_cache(root, &this, &recorded(&[&repository]), SystemTime::now());

        fs::set_permissions(&closed, fs::Permissions::from_mode(0o700)).unwrap();
        if opens_anyway {
            testkit::skip!("running as root: permissions don't stop opening a folder");
        }
        assert!(closed.join("CACHEDIR.TAG").exists(), "slot 2 is kept");
        for number in 0..=1 {
            assert!(
                slot(root, &repository, number)
                    .join("CACHEDIR.TAG")
                    .exists(),
                "slot {number} is kept"
            );
        }
        assert!(!slot(root, &repository, 3).exists(), "slot 3 is spare");
        assert_eq!(
            tidying
                .failed
                .iter()
                .map(|failed| (&failed.path, failed.error.kind()))
                .collect::<Vec<_>>(),
            [(&closed, io::ErrorKind::PermissionDenied)]
        );
    }

    #[test]
    fn unfinished_files_over_a_day_old_are_removed_from_the_slots_kept() {
        let scratch = tempfile::tempdir().unwrap();
        let root = scratch.path();
        let now = SystemTime::now();
        let repository = id("69");
        let dir = slot(root, &repository, 0);
        cache(&dir, 10);
        let old = unfinished(&dir, "a1", 300, now, DAY + Duration::from_secs(1));
        let older = unfinished(&dir, "a2", 200, now, 30 * DAY);
        let recent = unfinished(&dir, "a3", 100, now, DAY - Duration::from_secs(60));
        let ahead = unfinished(&dir, "a4", 100, now, Duration::ZERO);
        fs::set_times(&ahead, FileTimes::new().set_modified(now + DAY)).unwrap();
        let (_home, this) = own_data_folder();

        let tidying = tidy_cache(root, &this, &recorded(&[&repository]), now);

        assert!(!old.exists() && !older.exists(), "the old ones are gone");
        assert!(recent.exists(), "one written within the day is kept");
        assert!(ahead.exists(), "one dated ahead of now is kept");
        assert!(dir.join("CACHEDIR.TAG").exists());
        assert_eq!(
            tidying.removed,
            [Removed {
                repository,
                what: RemovedKind::UnfinishedFiles,
                count: 2,
                bytes: 500,
            }]
        );
    }

    /// The folder a daemon is given may be wider than its own, as when
    /// `LADDERBACK_CACHE_DIR` names a folder of the user's: only folders
    /// named exactly as a repository ID, and slots named exactly by their
    /// number, are Ladderback's.
    #[test]
    fn what_is_not_named_as_ladderbacks_is_left_alone() {
        let scratch = tempfile::tempdir().unwrap();
        let root = scratch.path();
        let upper = root.join("0F".repeat(32));
        cache(&upper.join("0"), 10);
        let short = root.join("0f".repeat(31));
        cache(&short.join("0"), 10);
        let notes = root.join("notes");
        cache(&notes.join("0"), 10);
        file(&root.join("1e".repeat(32)), 10);
        let gone = id("2d");
        let odd: Vec<PathBuf> = ["00", "01", "64", "+1", "x", "4294967296"]
            .iter()
            .map(|name| root.join(gone.as_str()).join(name))
            .collect();
        for dir in &odd {
            cache(dir, 10);
        }
        let stray = root.join(gone.as_str()).join("readme");
        file(&stray, 10);
        let (_home, this) = own_data_folder();
        this.claim(&root.join(gone.as_str())).unwrap();
        let repository = id("3c");
        cache(&slot(root, &repository, 0), 10);
        // Not a name rustic gives an unfinished file: `<64 hex digits>-tmp-`.
        let not_rustics = slot(root, &repository, 0).join("x-tmp-");
        file(&not_rustics, 10);
        fs::set_times(
            &not_rustics,
            FileTimes::new().set_modified(SystemTime::now() - 2 * DAY),
        )
        .unwrap();

        let tidying = tidy_cache(root, &this, &recorded(&[&repository]), SystemTime::now());

        for dir in [&upper, &short, &notes].into_iter().chain(&odd) {
            assert!(dir.exists(), "{} is left alone", dir.display());
        }
        assert!(root.join("1e".repeat(32)).is_file());
        assert!(stray.is_file());
        assert!(not_rustics.exists());
        assert!(tidying.removed.is_empty(), "{:?}", tidying.removed);
        assert!(tidying.failed.is_empty(), "{:?}", tidying.failed);
    }

    /// Deleting is the one thing here that can do harm: a link in the
    /// cache folder, wherever it is and whatever it is named, is never
    /// followed, and what it points to outside the folder is kept.
    #[cfg(unix)]
    #[test]
    fn a_link_is_never_followed_out_of_the_cache_folder() {
        use std::os::unix::fs::symlink;

        use nix::fcntl::AT_FDCWD;
        use nix::sys::stat::{UtimensatFlags, utimensat};
        use nix::sys::time::TimeSpec;

        let scratch = tempfile::tempdir().unwrap();
        let (_home, this) = own_data_folder();
        let old = SystemTime::now() - 2 * DAY;
        let outside = scratch.path().join("outside");
        cache(&outside.join("0"), 100);
        // Named and dated as an unfinished file tidying would remove.
        let outside_unfinished = outside.join(format!("{}-tmp-", "ab".repeat(32)));
        file(&outside_unfinished, 10);
        fs::set_times(&outside_unfinished, FileTimes::new().set_modified(old)).unwrap();
        // This data folder's claim, which tidying would let go of.
        this.claim(&outside.join("claimed")).unwrap();
        let before = files(&outside);
        let root = scratch.path().join("cache");
        fs::create_dir(&root).unwrap();
        // A repository no entry records, as a link to the outside folder.
        symlink(&outside, root.join("0f".repeat(32))).unwrap();
        // A recorded repository whose folder is a link.
        let linked = id("1e");
        symlink(&outside, root.join(linked.as_str())).unwrap();
        // A recorded repository with a link named as a slot above its spare
        // slot (taken for a slot, its lock would be refused, a link not
        // being the folder, and the spare slot would stay), a spare slot
        // that holds a link, and a kept slot with links in it: one to a
        // folder, and one named and dated, itself, as an unfinished file.
        let repository = id("2d");
        cache(&slot(&root, &repository, 0), 10);
        symlink(&outside, slot(&root, &repository, 0).join("away")).unwrap();
        let linked_unfinished =
            slot(&root, &repository, 0).join(format!("{}-tmp-", "cd".repeat(32)));
        symlink(&outside_unfinished, &linked_unfinished).unwrap();
        let old_since_epoch = TimeSpec::from(old.duration_since(SystemTime::UNIX_EPOCH).unwrap());
        utimensat(
            AT_FDCWD,
            &linked_unfinished,
            &old_since_epoch,
            &old_since_epoch,
            UtimensatFlags::NoFollowSymlink,
        )
        .unwrap();
        symlink(&outside, slot(&root, &repository, 7)).unwrap();
        let spare = slot(&root, &repository, 6);
        let spare_bytes = cache(&spare, 10);
        symlink(&outside, spare.join("away")).unwrap();
        // An unrecorded repository whose slot holds a link.
        let gone = id("3c");
        let gone_bytes = cache(&slot(&root, &gone, 0), 10);
        symlink(&outside, slot(&root, &gone, 0).join("away")).unwrap();
        this.claim(&root.join(gone.as_str())).unwrap();
        // An unrecorded repository whose claims are a link to that claim
        // outside: no claim at all.
        let unclaimed = id("4b");
        cache(&slot(&root, &unclaimed, 0), 10);
        let claims = root.join(unclaimed.as_str()).join("owners");
        symlink(outside.join("claimed").join("owners"), &claims).unwrap();

        let tidying = tidy_cache(
            &root,
            &this,
            &recorded(&[&linked, &repository]),
            SystemTime::now(),
        );

        assert_eq!(files(&outside), before, "nothing outside was touched");
        assert!(!spare.exists() && !root.join(gone.as_str()).exists());
        assert_eq!(
            tidying.removed,
            [
                Removed {
                    repository: repository.clone(),
                    what: RemovedKind::SpareSlots,
                    count: 1,
                    bytes: spare_bytes,
                },
                Removed {
                    repository: gone,
                    what: RemovedKind::Unrecorded,
                    count: 1,
                    bytes: gone_bytes,
                },
            ]
        );
        for link in [
            root.join("0f".repeat(32)),
            root.join(linked.as_str()),
            slot(&root, &repository, 7),
            slot(&root, &repository, 0).join("away"),
            linked_unfinished,
            claims,
        ] {
            assert!(
                fs::symlink_metadata(&link)
                    .unwrap()
                    .file_type()
                    .is_symlink(),
                "the link {} is left alone",
                link.display()
            );
        }
    }

    /// Every file under `dir`, with its size and last write.
    #[cfg(unix)]
    fn files(dir: &Path) -> Vec<(PathBuf, u64, SystemTime)> {
        let mut found = Vec::new();
        let mut folders = vec![dir.to_owned()];
        while let Some(folder) = folders.pop() {
            for entry in fs::read_dir(&folder).unwrap() {
                let entry = entry.unwrap();
                let metadata = entry.metadata().unwrap();
                if metadata.is_dir() {
                    folders.push(entry.path());
                } else {
                    found.push((entry.path(), metadata.len(), metadata.modified().unwrap()));
                }
            }
        }
        found.sort();
        found
    }

    #[test]
    fn a_cache_folder_that_cannot_be_read_is_a_failure_and_nothing_else() {
        let scratch = tempfile::tempdir().unwrap();
        let missing = scratch.path().join("missing");
        let (_home, this) = own_data_folder();

        let tidying = tidy_cache(&missing, &this, &recorded(&[]), SystemTime::now());

        assert!(tidying.removed.is_empty());
        assert_eq!(
            tidying
                .failed
                .iter()
                .map(|failed| (&failed.path, failed.error.kind()))
                .collect::<Vec<_>>(),
            [(&missing, io::ErrorKind::NotFound)]
        );
    }
}
