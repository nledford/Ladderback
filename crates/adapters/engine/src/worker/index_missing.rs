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

use api::ErrorCode;
use rustic_core::{Id, RusticError};

use super::convert::JobError;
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

/// rustic 0.14's errors for data the index doesn't list, by their
/// templates: the key of the context that holds the data's short ID, and
/// whether the data is a tree, or `None` where the context's `type` says.
const TEMPLATES: [(&str, &str, Option<bool>); 4] = [
    // `blob/tree.rs`: a tree read through the index.
    (
        "Tree ID `{tree_id}` not found in index",
        "tree_id",
        Some(true),
    ),
    // `repository.rs`, through restore's `get_index_entry`.
    (
        "Blob ID `{id}` not found in index, but should be there.",
        "id",
        Some(false),
    ),
    // `commands/dump.rs`: a large file's data.
    ("Data Blob `{id}`  not found in index", "id", Some(false)),
    // `index.rs`: a blob read by its type, as a small file's data.
    (
        "Blob `{id}` with type `{type}` not found in index",
        "id",
        None,
    ),
];

/// How rustic's `Debug` form of an error starts, before its template.
pub(crate) const GUIDANCE: &str = "RusticError { kind: Internal, guidance: \"";

/// How that form writes the end of the context of the last template, by
/// what the data is.
const TYPED: [(bool, &str); 2] = [
    (true, "\"), (\"type\", \"Tree\")]"),
    (false, "\"), (\"type\", \"Data\")]"),
];

/// The data `error` names when it is one of rustic 0.14's four errors for
/// data the index doesn't list, exactly as rustic raises it, and nothing
/// else: an error with a cause, or with other context, is another.
pub(crate) fn missing(error: &RusticError) -> Option<Missing> {
    let debug = format!("{error:?}");
    let rest = debug.strip_prefix(GUIDANCE)?;
    let (template, key, tree) = TEMPLATES.into_iter().find(|(template, _, _)| {
        rest.strip_prefix(template)
            .is_some_and(|after| after.starts_with("\", "))
    })?;
    let (_, context) = rest.get(template.len()..)?.split_once(" context: [(\"")?;
    let context = context.strip_prefix(key)?.strip_prefix("\", \"")?;
    let short = context.get(..8)?;
    let after = context.get(8..)?;
    let (tree, tail) = match tree {
        Some(tree) => (tree, after.strip_prefix("\")]")?),
        None => TYPED
            .into_iter()
            .find_map(|(tree, end)| Some((tree, after.strip_prefix(end)?)))?,
    };
    let hex = short
        .bytes()
        .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte));
    (hex && tail.starts_with(", source: None, ")).then(|| Missing {
        short: short.to_owned(),
        tree,
    })
}

/// How `missing` stands, judged against `start`, the index files there
/// were before rustic read the index. Data no pack the scan read lists is
/// left unjudged when an index file couldn't be read again.
pub(crate) fn standing<R: ParentIndex>(
    missing: &Missing,
    start: &BTreeSet<Id>,
    repository: &R,
) -> Standing {
    let scan = repository.scan(start);
    match repository.index_files() {
        Ok(now) if now.is_superset(start) => {}
        Ok(_) => {
            return Standing::Unjudged(
                "the index changed while the read ran, as a prune that rewrote it leaves it"
                    .to_owned(),
            );
        }
        Err(error) => {
            return Standing::Unjudged(format!("the index files couldn't be listed: {error}"));
        }
    }
    let holders: Vec<Id> = if missing.tree {
        scan.tree_holders(&missing.short).copied().collect()
    } else {
        scan.data_holders(&missing.short).copied().collect()
    };
    if holders.is_empty() {
        // rustic read every index file of `start` moments before, so one the
        // scan couldn't read again failed for the moment, and may list the
        // data in a marked pack: that is no damage.
        return match scan.unread() {
            Some((count, first)) => Standing::Unjudged(format!(
                "{count} index file(s) couldn't be read again; the first: {first}"
            )),
            None => Standing::Unlisted,
        };
    }
    // A marked pack the storage lost brings nothing back (as a check's
    // `NoPack`).
    match repository.packs() {
        Ok(packs) if holders.iter().any(|pack| packs.contains(pack)) => Standing::AwaitingRecovery,
        Ok(_) => Standing::Unlisted,
        Err(error) => Standing::Unjudged(format!("the packs couldn't be listed: {error}")),
    }
}

/// `error`, a read's, with data the index doesn't list judged against
/// `start`, the index files there were before rustic read the index:
/// `repository-index-incomplete` when no index file lists it,
/// `repository-data-awaiting-recovery` when a marked pack the storage
/// holds does, each in rustic's words without advice. Only that data is
/// judged: rustic stops at the first it meets. Data that couldn't
/// be judged fails as rustic's error does, saying why. Any other error is
/// itself.
pub(crate) fn judged<R: ParentIndex>(
    error: JobError,
    start: &BTreeSet<Id>,
    repository: &R,
) -> JobError {
    let JobError::IndexMissing { missing, detail } = error else {
        return error;
    };
    let code = match standing(&missing, start, repository) {
        Standing::Unlisted => ErrorCode::RepositoryIndexIncomplete,
        Standing::AwaitingRecovery => ErrorCode::RepositoryDataAwaitingRecovery,
        Standing::Unjudged(why) => {
            return JobError::failed(format!("{detail}; the data is left unjudged: {why}"));
        }
    };
    JobError::Failed {
        code,
        detail: api::without_advice(&detail),
    }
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
        let with_source =
            RusticError::with_source(ErrorKind::Internal, TREE, std::io::Error::other("backend"))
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
            missing(&RusticError::new(
                ErrorKind::Internal,
                "Tree ID not found in index"
            )),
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
        for missing in [
            tree("deadbeef"),
            data("deadbeef"),
            data("5ca1ab1e"),
            tree("0ddba11a"),
        ] {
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

    fn index_missing(missing: Missing) -> JobError {
        JobError::IndexMissing {
            missing,
            detail: "Error: Tree ID `5ca1ab1e` not found in index (kind: related to internal \
                     operations)"
                .to_owned(),
        }
    }

    /// A read fails with the code of how the data stands, in rustic's words
    /// without advice; data left unjudged fails as rustic's error does,
    /// saying why; any other failure is itself.
    #[test]
    fn a_read_fails_with_the_code_of_how_the_data_stands() {
        let start = ids(&["11"]);
        let holding = Fake {
            packs: Ok([PACK.parse().unwrap()].into()),
            ..Fake::new(marking(), &["11"], &[])
        };
        for (missing, fake, want) in [
            (
                tree("5ca1ab1e"),
                &holding,
                ErrorCode::RepositoryDataAwaitingRecovery,
            ),
            (
                tree("deadbeef"),
                &holding,
                ErrorCode::RepositoryIndexIncomplete,
            ),
        ] {
            let JobError::Failed { code, detail } =
                judged(index_missing(missing.clone()), &start, fake)
            else {
                panic!("{missing:?}");
            };
            assert_eq!(code, want, "{missing:?}");
            assert!(
                detail.contains("Tree ID `5ca1ab1e` not found in index"),
                "{detail}"
            );
        }
        let offline = Fake {
            files: Err("offline"),
            ..Fake::new(marking(), &[], &[])
        };
        let JobError::Failed { code, detail } =
            judged(index_missing(tree("deadbeef")), &start, &offline)
        else {
            panic!("not a failure");
        };
        assert_eq!(code, ErrorCode::OperationFailed);
        assert!(
            detail.contains("not found in index") && detail.contains("offline"),
            "{detail}"
        );
        let JobError::Failed { code, detail } =
            judged(JobError::failed("the server is gone"), &start, &offline)
        else {
            panic!("not a failure");
        };
        assert_eq!(
            (code, detail.as_str()),
            (ErrorCode::OperationFailed, "the server is gone")
        );
    }
}
