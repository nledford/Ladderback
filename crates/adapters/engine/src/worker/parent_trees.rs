//! A backup's parent trees that the index it read doesn't list (#2165;
//! invariant I11, decision 223). rustic logs each one and reads its folder
//! as new; the worker keeps them ([`super::logging`]) and, once the snapshot
//! is saved, tells a tree no index file lists, damage, from one only a
//! marked pack the storage still holds lists, which a later prune brings
//! back, as a check does.
//!
//! Nothing here reads the repository unless rustic named a tree: a healthy
//! backup does no index work beyond one listing of the index files before
//! it reads the index. That listing bounds the scan to the index files
//! rustic could have read, never the backup's own, and tells when a prune
//! rewrote the index while the backup ran, which leaves the trees unjudged.

use std::collections::BTreeSet;
use std::fmt::Display;

use rustic_core::repofile::{IndexId, PackId};
use rustic_core::{Id, Open, Repository};

use super::index_scan::IndexScan;
use super::logging::ParentTree;
use crate::job::{Level, WorkerEvent};

/// What judging the parent trees reads of the repository.
pub(crate) trait ParentIndex {
    /// The error of a listing.
    type Error: Display;

    /// The scan of the index files `files`.
    fn scan(&self, files: &BTreeSet<Id>) -> IndexScan;

    /// The index files the storage holds.
    fn index_files(&self) -> Result<BTreeSet<Id>, Self::Error>;

    /// The packs the cold half holds, which every pack's data is in.
    fn packs(&self) -> Result<BTreeSet<Id>, Self::Error>;
}

impl<S: Open> ParentIndex for Repository<S> {
    /// rustic's one-line form of its error: the plain `Display` is several
    /// lines, with advice and a backtrace.
    type Error = String;

    fn scan(&self, files: &BTreeSet<Id>) -> IndexScan {
        IndexScan::read_listed(self, files)
    }

    fn index_files(&self) -> Result<BTreeSet<Id>, Self::Error> {
        index_files(self).map_err(|error| error.display_log())
    }

    fn packs(&self) -> Result<BTreeSet<Id>, Self::Error> {
        Ok(self
            .list::<PackId>()
            .map_err(|error| error.display_log())?
            .map(|pack| *pack)
            .collect())
    }
}

/// The index files `repository`'s storage holds, by ID.
pub(crate) fn index_files<S>(
    repository: &Repository<S>,
) -> rustic_core::RusticResult<BTreeSet<Id>> {
    Ok(repository.list::<IndexId>()?.map(|file| *file).collect())
}

/// The warning a backup ends with when rustic couldn't load some of
/// `trees`, its parent trees the index it read doesn't list, and no marked
/// pack the storage still holds lists them either: no index file lists
/// them, so the repository's index is incomplete. `start` is the index
/// files there were before rustic read the index. None when there are no
/// such trees, and when the trees can't be judged: an index file of `start`
/// is gone, as a prune that rewrote the index while the backup ran leaves
/// it, or a listing failed. Each such case, and index files the scan
/// couldn't read, whose trees count as listed nowhere, goes to `log`.
pub(crate) fn parent_trees_unlisted<R: ParentIndex>(
    trees: &[ParentTree],
    start: &BTreeSet<Id>,
    repository: &R,
    log: &mut impl FnMut(Level, String),
) -> Option<WorkerEvent> {
    if trees.is_empty() {
        return None;
    }
    let scan = repository.scan(start);
    let unjudged = |why: String| {
        (
            Level::Info,
            format!(
                "the backup's parent trees that the index it read doesn't list are left unjudged: {why}"
            ),
        )
    };
    match repository.index_files() {
        Ok(now) if now.is_superset(start) => {}
        Ok(_) => {
            let (level, message) = unjudged(
                "the index changed while the backup ran, as a prune that rewrote it leaves it"
                    .to_owned(),
            );
            log(level, message);
            return None;
        }
        Err(error) => {
            let (level, message) = unjudged(format!("the index files couldn't be listed: {error}"));
            log(level, message);
            return None;
        }
    }
    if let Some((count, first)) = scan.unread() {
        log(
            Level::Warn,
            format!(
                "the backup couldn't read {count} index file(s) again to tell a parent tree a \
                 prune marked from one no index file lists, so the trees only they list count \
                 as listed nowhere; the first: {first}"
            ),
        );
    }
    let holders = |tree: &ParentTree| -> Vec<Id> {
        match tree.full {
            Some(id) => scan.holders(id).copied().collect(),
            None => scan.tree_holders(&tree.short).copied().collect(),
        }
    };
    let held: Vec<(&ParentTree, Vec<Id>)> =
        trees.iter().map(|tree| (tree, holders(tree))).collect();
    // A marked pack the storage lost brings nothing back (as a check's
    // `NoPack`): the packs are listed only when a tree has a holder.
    let stored = if held.iter().any(|(_, packs)| !packs.is_empty()) {
        match repository.packs() {
            Ok(packs) => packs,
            Err(error) => {
                let (level, message) = unjudged(format!("the packs couldn't be listed: {error}"));
                log(level, message);
                return None;
            }
        }
    } else {
        BTreeSet::new()
    };
    let mut unlisted = held
        .iter()
        .filter(|(_, packs)| !packs.iter().any(|pack| stored.contains(pack)))
        .map(|(tree, _)| tree);
    let first = unlisted.next()?;
    let count = unlisted.fold(1_u64, |count, _| count.saturating_add(1));
    Some(WorkerEvent::Warning {
        item: None,
        during: "backup".to_owned(),
        code: api::WarningCode::RepositoryIndexIncomplete,
        detail: api::IndexFinding {
            gap: api::IndexGap::Incomplete,
            count,
            first: format!("Tree ID `{}` not found in index", first.short),
        }
        .detail(),
    })
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;

    const FULL: &str = "5ca1ab1e00000000000000000000000000000000000000000000000000000001";
    const OTHER: &str = "5ca1ab1e00000000000000000000000000000000000000000000000000000002";

    fn id(hex: &str) -> Id {
        hex.parse().unwrap()
    }

    fn ids(hexes: &[&str]) -> BTreeSet<Id> {
        hexes.iter().map(|hex| id(&hex.repeat(8))).collect()
    }

    fn tree(short: &str, full: Option<&str>) -> ParentTree {
        ParentTree {
            short: short.to_owned(),
            full: full.map(id),
        }
    }

    /// A repository whose reads are recorded: the files it was asked to
    /// scan, and whether its packs were listed.
    struct Fake {
        scan: IndexScan,
        files: Result<BTreeSet<Id>, &'static str>,
        packs: Result<BTreeSet<Id>, &'static str>,
        scanned: RefCell<Option<BTreeSet<Id>>>,
        packs_listed: RefCell<bool>,
    }

    impl Fake {
        fn new(scan: IndexScan, files: &[&str], packs: &[&str]) -> Fake {
            Fake {
                scan,
                files: Ok(ids(files)),
                packs: Ok(ids(packs)),
                scanned: RefCell::new(None),
                packs_listed: RefCell::new(false),
            }
        }
    }

    impl ParentIndex for Fake {
        type Error = &'static str;

        fn scan(&self, files: &BTreeSet<Id>) -> IndexScan {
            *self.scanned.borrow_mut() = Some(files.clone());
            self.scan.clone()
        }

        fn index_files(&self) -> Result<BTreeSet<Id>, Self::Error> {
            self.files.clone()
        }

        fn packs(&self) -> Result<BTreeSet<Id>, Self::Error> {
            *self.packs_listed.borrow_mut() = true;
            self.packs.clone()
        }
    }

    /// A repository that panics at any read.
    struct Untouched;

    impl ParentIndex for Untouched {
        type Error = &'static str;

        fn scan(&self, _: &BTreeSet<Id>) -> IndexScan {
            panic!("a healthy backup scanned the index files")
        }

        fn index_files(&self) -> Result<BTreeSet<Id>, Self::Error> {
            panic!("a healthy backup listed the index files again")
        }

        fn packs(&self) -> Result<BTreeSet<Id>, Self::Error> {
            panic!("a healthy backup listed the packs")
        }
    }

    /// Two trees marked in pack `ba5eba11…`: one starting as `FULL` does,
    /// and `0ddba11a…`.
    fn marked() -> IndexScan {
        IndexScan::marking(&[
            (OTHER, &"ba5eba11".repeat(8), true),
            (&"0ddba11a".repeat(8), &"ba5eba11".repeat(8), true),
        ])
    }

    fn judged(
        trees: &[ParentTree],
        repository: &impl ParentIndex,
    ) -> (Option<String>, Vec<(Level, String)>) {
        let mut logs = Vec::new();
        let warning = parent_trees_unlisted(
            trees,
            &ids(&["1111aaaa"]),
            repository,
            &mut |level, message| {
                logs.push((level, message));
            },
        );
        let detail = warning.map(|warning| match warning {
            WorkerEvent::Warning {
                item: None,
                during,
                code,
                detail,
            } if during == "backup" && code == api::WarningCode::RepositoryIndexIncomplete => {
                detail
            }
            other => panic!("not the backup's index warning: {other:?}"),
        });
        (detail, logs)
    }

    /// A backup whose parent rustic loaded whole reads nothing more of the
    /// repository: no scan, no listing (the scan stays off healthy backups).
    #[test]
    fn a_healthy_backup_does_no_index_work() {
        assert_eq!(judged(&[], &Untouched), (None, Vec::new()));
    }

    /// Only trees no marked pack the storage holds lists count, and only the
    /// index files there were before rustic read the index are scanned; a
    /// tree whose whole ID rustic gave is looked up by it, so another
    /// starting alike doesn't hide it (I11).
    #[test]
    fn only_parent_trees_no_held_marked_pack_lists_warn() {
        let fake = Fake::new(marked(), &["1111aaaa", "2222bbbb"], &["ba5eba11"]);
        assert_eq!(
            judged(&[tree("0ddba11a", None), tree("5ca1ab1e", None)], &fake),
            (None, Vec::new())
        );
        assert_eq!(*fake.scanned.borrow(), Some(ids(&["1111aaaa"])));
        let (detail, logs) = judged(
            &[
                tree("0ddba11a", None),
                tree("5ca1ab1e", Some(FULL)),
                tree("deadbeef", None),
            ],
            &fake,
        );
        assert_eq!(
            detail.as_deref(),
            Some("2: Tree ID `5ca1ab1e` not found in index")
        );
        assert_eq!(logs, []);
    }

    /// A marked pack the storage lost brings nothing back: the tree only it
    /// lists counts as listed nowhere, as a check counts it (review M1).
    #[test]
    fn a_tree_only_a_marked_pack_the_storage_lost_lists_warns() {
        let fake = Fake::new(marked(), &["1111aaaa"], &["c0ffee00"]);
        let (detail, _) = judged(&[tree("0ddba11a", None)], &fake);
        assert_eq!(
            detail.as_deref(),
            Some("1: Tree ID `0ddba11a` not found in index")
        );
        assert!(*fake.packs_listed.borrow());
    }

    /// The packs are listed only for a tree a marked pack lists: a tree no
    /// index file lists at all needs no listing.
    #[test]
    fn the_packs_are_listed_only_for_a_tree_a_marked_pack_lists() {
        let fake = Fake::new(marked(), &["1111aaaa"], &["ba5eba11"]);
        let (detail, _) = judged(&[tree("deadbeef", None)], &fake);
        assert_eq!(
            detail.as_deref(),
            Some("1: Tree ID `deadbeef` not found in index")
        );
        assert!(!*fake.packs_listed.borrow());
    }

    /// An index file that was there before rustic read the index and is gone
    /// now means a prune rewrote the index while the backup ran: a tree it
    /// marked may now be listed, so nothing is said of the trees but a log
    /// line (review M3).
    #[test]
    fn an_index_rewritten_while_the_backup_ran_leaves_the_trees_unjudged() {
        let fake = Fake::new(IndexScan::default(), &["2222bbbb"], &[]);
        let (detail, logs) = judged(&[tree("deadbeef", None)], &fake);
        assert_eq!(detail, None);
        let [(Level::Info, message)] = logs.as_slice() else {
            panic!("{logs:?}");
        };
        assert!(
            message.contains("the index changed while the backup ran"),
            "{message}"
        );
    }

    /// A listing that fails leaves the trees unjudged, and says why.
    #[test]
    fn a_failed_listing_leaves_the_trees_unjudged() {
        let mut files = Fake::new(marked(), &[], &["ba5eba11"]);
        files.files = Err("index listing refused");
        let mut packs = Fake::new(marked(), &["1111aaaa"], &[]);
        packs.packs = Err("pack listing refused");
        for (fake, why) in [
            (files, "index listing refused"),
            (packs, "pack listing refused"),
        ] {
            let (detail, logs) = judged(&[tree("0ddba11a", None)], &fake);
            assert_eq!(detail, None);
            let [(Level::Info, message)] = logs.as_slice() else {
                panic!("{logs:?}");
            };
            assert!(message.contains(why), "{message}");
        }
    }

    /// An index file the scan couldn't read is logged, and the trees only it
    /// may list count as listed nowhere.
    #[test]
    fn an_index_file_the_scan_couldnt_read_is_logged_and_its_trees_count_as_listed_nowhere() {
        let fake = Fake::new(
            IndexScan::of([Err::<rustic_core::repofile::IndexFile, _>("garbled")]),
            &["1111aaaa"],
            &[],
        );
        let (detail, logs) = judged(&[tree("0ddba11a", None)], &fake);
        assert_eq!(
            detail.as_deref(),
            Some("1: Tree ID `0ddba11a` not found in index")
        );
        let [(Level::Warn, message)] = logs.as_slice() else {
            panic!("{logs:?}");
        };
        assert!(
            message.contains("couldn't read 1 index file(s)") && message.contains("garbled"),
            "{message}"
        );
    }
}
