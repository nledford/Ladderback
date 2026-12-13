//! A restore or download that met data the index it read doesn't list
//! (#2229; invariant I11, decision 223). rustic stops the read with one of
//! four errors, each naming the data by the first 8 hex digits of its ID;
//! the worker then tells data no index file lists, damage, from data only a
//! marked pack the storage still holds lists, which a later prune brings
//! back, as a check and a backup do ([`super::parent_trees`]).
//!
//! The index files are listed before rustic reads the index, so the scan
//! reads only the files rustic could have read, and a prune that rewrote
//! the index while the read ran leaves the data unjudged.

use std::collections::BTreeSet;

use rustic_core::{Id, RusticError};

use super::parent_trees::ParentIndex;

/// Data a read met that the index it read doesn't list: rustic's first 8
/// hex digits of its ID, and whether it is a tree or a file's data.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Missing {
    pub(crate) short: String,
    pub(crate) tree: bool,
}

/// How data a read met that the index it read doesn't list stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Standing {
    /// No index file lists it, nor any marked pack the storage holds: the
    /// repository's index is incomplete.
    Unlisted,
    /// A marked pack the storage holds lists it: a later prune brings it
    /// back.
    AwaitingRecovery,
    /// It couldn't be judged, for the reason given.
    Unjudged(String),
}

/// The data `error` names when it is one of rustic 0.14's four errors for
/// data the index doesn't list, exactly as rustic raises it, and nothing
/// else: an error with a cause, or with other context, is another.
pub(crate) fn missing(error: &RusticError) -> Option<Missing> {
    todo!("{error:?}")
}

/// How `missing` stands, judged against `start`, the index files there
/// were before rustic read the index.
pub(crate) fn standing<R: ParentIndex>(
    missing: &Missing,
    start: &BTreeSet<Id>,
    repository: &R,
) -> Standing {
    let _ = (start, repository.index_files().is_ok());
    todo!("{missing:?}")
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};

    use rustic_core::ErrorKind;

    use super::*;
    use crate::worker::index_scan::IndexScan;

    const TREE: &str = "Tree ID `{tree_id}` not found in index";
    const BLOB: &str = "Blob ID `{id}` not found in index, but should be there.";
    const DATA: &str = "Data Blob `{id}`  not found in index";
    const TYPED: &str = "Blob `{id}` with type `{type}` not found in index";

    fn typed(short: &str, tpe: &str) -> Option<Missing> {
        missing(
            &RusticError::new(ErrorKind::Internal, TYPED)
                .attach_context("id", short)
                .attach_context("type", tpe),
        )
    }

    fn id(hex: &str) -> Id {
        hex.repeat(64 / hex.len()).parse().unwrap()
    }

    fn ids(hexes: &[&str]) -> BTreeSet<Id> {
        hexes.iter().map(|hex| id(hex)).collect()
    }

    fn found(template: &'static str, key: &str, short: &str) -> Option<Missing> {
        missing(&RusticError::new(ErrorKind::Internal, template).attach_context(key, short))
    }

    fn data(short: &str) -> Missing {
        Missing {
            short: short.to_owned(),
            tree: false,
        }
    }

    fn tree(short: &str) -> Missing {
        Missing {
            short: short.to_owned(),
            tree: true,
        }
    }

    /// Each of rustic's four errors names its data, as rustic raises it:
    /// a tree's, a restored file's (rustic asks for a report on it), a
    /// downloaded file's, and a blob read by its type, a downloaded small
    /// file's or a tree's.
    #[test]
    fn each_of_rustics_four_errors_names_the_data_the_index_doesnt_list() {
        assert_eq!(found(TREE, "tree_id", "5ca1ab1e"), Some(tree("5ca1ab1e")));
        assert_eq!(
            missing(
                &RusticError::new(ErrorKind::Internal, BLOB)
                    .attach_context("id", "0ddba11a")
                    .ask_report()
            ),
            Some(data("0ddba11a"))
        );
        assert_eq!(found(DATA, "id", "deadbeef"), Some(data("deadbeef")));
        assert_eq!(typed("21c082df", "Data"), Some(data("21c082df")));
        assert_eq!(typed("21c082df", "Tree"), Some(tree("21c082df")));
    }

    /// Only rustic's exact error counts: a cause after it (a backend,
    /// decryption or JSON error), another kind, other context, an ID that
    /// isn't 8 hex digits, or another template is no index finding.
    #[test]
    fn nothing_but_rustics_exact_errors_names_data() {
        let with_source = RusticError::with_source(
            ErrorKind::Internal,
            TREE,
            std::io::Error::other("backend"),
        )
        .attach_context("tree_id", "5ca1ab1e");
        assert_eq!(missing(&with_source), None);
        let other_kind =
            RusticError::new(ErrorKind::Backend, TREE).attach_context("tree_id", "5ca1ab1e");
        assert_eq!(missing(&other_kind), None);
        let more = RusticError::new(ErrorKind::Internal, DATA)
            .attach_context("id", "deadbeef")
            .attach_context("path", "a");
        assert_eq!(missing(&more), None);
        for short in ["5ca1ab1", "5ca1ab1e0", "5CA1AB1E", "5ca1ab1g", ""] {
            assert_eq!(found(TREE, "tree_id", short), None, "{short}");
        }
        assert_eq!(found(TREE, "id", "5ca1ab1e"), None);
        assert_eq!(found(DATA, "tree_id", "5ca1ab1e"), None);
        assert_eq!(found(TYPED, "id", "deadbeef"), None);
        assert_eq!(typed("21c082df", "Blob"), None);
        assert_eq!(typed("21c082d", "Data"), None);
        assert_eq!(
            found("Blob `{id}` not found in index", "id", "deadbeef"),
            None
        );
        assert_eq!(
            missing(&RusticError::new(ErrorKind::Internal, "Tree ID not found in index")),
            None
        );
    }

    /// A repository whose reads are recorded: whether its packs were listed.
    struct Fake {
        scan: IndexScan,
        files: Result<BTreeSet<Id>, &'static str>,
        packs: Result<BTreeSet<Id>, &'static str>,
        packs_listed: Cell<bool>,
        scanned: RefCell<Option<BTreeSet<Id>>>,
    }

    impl Fake {
        fn new(scan: IndexScan, files: &[&str], packs: &[&str]) -> Fake {
            Fake {
                scan,
                files: Ok(ids(files)),
                packs: Ok(ids(packs)),
                packs_listed: Cell::new(false),
                scanned: RefCell::new(None),
            }
        }
    }

    impl ParentIndex for Fake {
        type Error = &'static str;

        fn scan(&self, files: &BTreeSet<Id>) -> IndexScan {
            self.scanned.replace(Some(files.clone()));
            self.scan.clone()
        }

        fn index_files(&self) -> Result<BTreeSet<Id>, Self::Error> {
            self.files.clone()
        }

        fn packs(&self) -> Result<BTreeSet<Id>, Self::Error> {
            self.packs_listed.set(true);
            self.packs.clone()
        }
    }

    const MARKED_TREE: &str = "5ca1ab1e00000000000000000000000000000000000000000000000000000001";
    const MARKED_DATA: &str = "0ddba11a00000000000000000000000000000000000000000000000000000001";
    const PACK: &str = "abcdef0000000000000000000000000000000000000000000000000000000001";

    fn marking() -> IndexScan {
        IndexScan::marking(&[(MARKED_TREE, PACK, true), (MARKED_DATA, PACK, false)])
    }

    /// Data a marked pack the storage holds lists awaits recovery, a tree
    /// or a file's data alike.
    #[test]
    fn data_a_marked_pack_the_storage_holds_lists_awaits_recovery() {
        let fake = Fake {
            packs: Ok([PACK.parse().unwrap()].into()),
            ..Fake::new(marking(), &["11"], &[])
        };
        let start = ids(&["11"]);
        assert_eq!(
            standing(&tree("5ca1ab1e"), &start, &fake),
            Standing::AwaitingRecovery
        );
        assert_eq!(
            standing(&data("0ddba11a"), &start, &fake),
            Standing::AwaitingRecovery
        );
    }

    /// Data no marked pack lists is unlisted, and the packs aren't listed
    /// for it; a file's data a marked tree's ID begins alike isn't held by
    /// it, nor a tree by a file's data.
    #[test]
    fn data_no_marked_pack_lists_is_unlisted_without_listing_the_packs() {
        let fake = Fake::new(marking(), &["11"], &[]);
        let start = ids(&["11"]);
        for missing in [tree("deadbeef"), data("deadbeef"), data("5ca1ab1e"), tree("0ddba11a")] {
            assert_eq!(
                standing(&missing, &start, &fake),
                Standing::Unlisted,
                "{missing:?}"
            );
        }
        assert!(!fake.packs_listed.get(), "the packs were listed");
    }

    /// A marked pack the storage lost brings nothing back: the data only it
    /// lists is unlisted.
    #[test]
    fn data_only_a_marked_pack_the_storage_lost_lists_is_unlisted() {
        let fake = Fake::new(marking(), &["11"], &["22"]);
        assert_eq!(
            standing(&tree("5ca1ab1e"), &ids(&["11"]), &fake),
            Standing::Unlisted
        );
        assert!(fake.packs_listed.get());
    }

    /// An index file of the start gone, as a prune that rewrote the index
    /// leaves it, or a listing that fails leaves the data unjudged.
    #[test]
    fn a_changed_index_or_a_failed_listing_leaves_the_data_unjudged() {
        let start = ids(&["11", "33"]);
        let changed = Fake::new(marking(), &["11", "22"], &[]);
        let Standing::Unjudged(why) = standing(&tree("deadbeef"), &start, &changed) else {
            panic!("judged although the index changed");
        };
        assert!(why.contains("the index changed"), "{why}");
        let unlisted = Fake {
            files: Err("offline"),
            ..Fake::new(marking(), &[], &[])
        };
        let Standing::Unjudged(why) = standing(&tree("deadbeef"), &start, &unlisted) else {
            panic!("judged although the index files couldn't be listed");
        };
        assert!(why.contains("offline"), "{why}");
        let no_packs = Fake {
            packs: Err("gone"),
            ..Fake::new(marking(), &["11", "33"], &[])
        };
        let Standing::Unjudged(why) = standing(&tree("5ca1ab1e"), &start, &no_packs) else {
            panic!("judged although the packs couldn't be listed");
        };
        assert!(why.contains("gone"), "{why}");
    }

    /// An index file the scan couldn't read again, which rustic read
    /// moments before, may list the data in a marked pack: data no pack the
    /// scan read lists is left unjudged, never called damage (review M2).
    #[test]
    fn data_an_index_file_the_scan_couldnt_read_again_may_list_is_left_unjudged() {
        let fake = Fake::new(
            IndexScan::of([Err::<rustic_core::repofile::IndexFile, _>("transient")]),
            &["11"],
            &[],
        );
        let Standing::Unjudged(why) = standing(&tree("deadbeef"), &ids(&["11"]), &fake) else {
            panic!("judged although an index file couldn't be read again");
        };
        assert!(why.contains("transient"), "{why}");
    }

    /// The scan reads the index files there were before rustic read the
    /// index, never one written since, and an index file there now beside
    /// them leaves the data judged.
    #[test]
    fn the_scan_reads_the_index_files_rustic_could_have_read() {
        let fake = Fake::new(marking(), &["11", "22"], &[]);
        assert_eq!(
            standing(&tree("deadbeef"), &ids(&["11"]), &fake),
            Standing::Unlisted
        );
        assert_eq!(fake.scanned.take(), Some(ids(&["11"])));
    }
}
