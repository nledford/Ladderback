//! A prune, or its preview, that rustic refuses because a snapshot uses data
//! no index file lists (#2230; invariant I11, decision 223). rustic works out
//! a prune's plan before it writes anything, and stops the plan with one of
//! two errors when a snapshot uses a tree or a blob that no index file it
//! read lists. It reads every index file's packs, marked ones too, but
//! lists the snapshots after it read the index, so a backup that ended in
//! between raises the same errors over a healthy repository. The worker
//! lists the index files before the plan and again after such an error: the
//! repository is damaged only when it held the same index files both times
//! and a snapshot uses data none of them lists.

use std::collections::BTreeSet;
use std::fmt::Display;

use rustic_core::{Id, RusticError};

use super::convert::JobError;

/// rustic 0.14's errors in a prune's plan for data no index file lists, by
/// their templates, each with the key of the context that names the data.
const TEMPLATES: [(&str, &str); 2] = [
    // `blob/tree.rs`, through prune's `find_used_blobs`.
    ("Tree ID `{tree_id}` not found in index", "tree_id"),
    // `commands/prune.rs`, `PrunePlan::check`.
    ("Blob ID `{blob_id}` is missing in index files.", "blob_id"),
];

/// Whether `error` is one of rustic 0.14's two errors in a prune's plan for
/// data no index file lists, exactly as rustic raises it: an error with a
/// cause, another kind or other context is another.
pub(crate) fn damaged(error: &RusticError) -> bool {
    todo!("{error:?} {TEMPLATES:?}")
}

/// The failure of a prune's plan that stopped on `error`, `start` being the
/// index files the storage held before rustic read the index and `now`
/// listing them again: `prune-refused-repository-damaged` in rustic's words
/// without advice when a snapshot uses data no index file lists and the
/// storage holds the same index files as before, and rustic's own failure
/// otherwise.
pub(crate) fn refused<E: Display>(
    error: &RusticError,
    start: &BTreeSet<Id>,
    now: impl FnOnce() -> Result<BTreeSet<Id>, E>,
) -> JobError {
    let _ = (start, now);
    todo!("{error:?}")
}

#[cfg(test)]
mod tests {
    use api::ErrorCode;
    use rustic_core::ErrorKind;

    use super::*;

    const TREE: &str = "Tree ID `{tree_id}` not found in index";
    const BLOB: &str = "Blob ID `{blob_id}` is missing in index files.";

    fn tree(short: &str) -> Box<RusticError> {
        RusticError::new(ErrorKind::Internal, TREE).attach_context("tree_id", short)
    }

    fn blob(short: &str) -> Box<RusticError> {
        RusticError::new(ErrorKind::Internal, BLOB)
            .attach_context("blob_id", short)
            .ask_report()
    }

    /// Both of rustic's errors for data no index file lists are damage, as
    /// rustic raises them in a prune's plan.
    #[test]
    fn both_of_rustics_errors_for_data_no_index_lists_are_damage() {
        assert!(damaged(&tree("5ca1ab1e")));
        assert!(damaged(&blob("0ddba11a")));
    }

    /// Only rustic's exact errors are damage: a cause after them, another
    /// kind, other context, another key, an ID that isn't 8 hex digits,
    /// another template, or one of a prune's other refusals is not.
    #[test]
    fn nothing_but_rustics_exact_errors_is_damage() {
        let with_source =
            RusticError::with_source(ErrorKind::Internal, TREE, std::io::Error::other("backend"))
                .attach_context("tree_id", "5ca1ab1e");
        assert!(!damaged(&with_source));
        assert!(!damaged(
            &RusticError::new(ErrorKind::Backend, TREE).attach_context("tree_id", "5ca1ab1e")
        ));
        assert!(!damaged(&tree("5ca1ab1e").attach_context("path", "a")));
        assert!(!damaged(
            &RusticError::new(ErrorKind::Internal, BLOB).attach_context("id", "0ddba11a")
        ));
        for short in ["5ca1ab1", "5ca1ab1e0", "5CA1AB1E", "5ca1ab1g", ""] {
            assert!(!damaged(&tree(short)), "{short}");
            assert!(!damaged(&blob(short)), "{short}");
        }
        for other in [
            "Blob ID `{id}` not found in index, but should be there.",
            "Pack `{pack_id}` does not exist.",
            "Blob ID `{blob_id}` is missing in index files",
        ] {
            assert!(
                !damaged(
                    &RusticError::new(ErrorKind::Internal, other)
                        .attach_context("blob_id", "0ddba11a")
                ),
                "{other}"
            );
        }
        assert!(!damaged(&RusticError::new(
            ErrorKind::Unsupported,
            "Pruning is not supported for append-only repositories"
        )));
    }

    fn id(hex: &str) -> Id {
        hex.repeat(64 / hex.len()).parse().unwrap()
    }

    fn ids(hexes: &[&str]) -> BTreeSet<Id> {
        hexes.iter().map(|hex| id(hex)).collect()
    }

    /// The refusal of `error` with the index files `start` before the plan
    /// and `now` after it.
    fn refused_with(error: &RusticError, start: &[&str], now: Result<&[&str], &str>) -> JobError {
        refused(error, &ids(start), || now.map(ids))
    }

    fn code_of(failure: &JobError) -> ErrorCode {
        let JobError::Failed { code, .. } = failure else {
            panic!("not a failure: {failure:?}");
        };
        *code
    }

    /// A refused plan fails with the prune's own code in rustic's words
    /// when the repository held the same index files after the plan as
    /// before it; any other error of the plan stays `operation-failed`.
    #[test]
    fn only_damage_refuses_the_prune_with_its_own_code() {
        let same: Result<&[&str], &str> = Ok(&["11", "22"]);
        let refusal = refused_with(&tree("5ca1ab1e"), &["11", "22"], same);
        let JobError::Failed { code, detail } = &refusal else {
            panic!("not a failure: {refusal:?}");
        };
        assert_eq!(*code, ErrorCode::PruneRefusedRepositoryDamaged);
        assert!(detail.contains("5ca1ab1e"), "{detail}");
        assert_eq!(
            code_of(&refused_with(&blob("0ddba11a"), &["11", "22"], same)),
            ErrorCode::PruneRefusedRepositoryDamaged
        );
        for other in [
            RusticError::new(ErrorKind::Backend, "listing failed"),
            RusticError::new(
                ErrorKind::Unsupported,
                "Pruning is not supported for append-only repositories",
            ),
            RusticError::with_source(ErrorKind::Internal, TREE, std::io::Error::other("io"))
                .attach_context("tree_id", "5ca1ab1e"),
        ] {
            assert_eq!(
                code_of(&refused_with(&other, &["11", "22"], same)),
                ErrorCode::OperationFailed,
                "{other:?}"
            );
        }
    }

    /// A backup that ends while the prune works out its plan writes an index
    /// file the plan never read, then a snapshot the plan does read: rustic
    /// raises the same errors over a healthy repository. A plan whose index
    /// files changed meanwhile, by a file added or one removed, or whose
    /// index files can't be listed again, isn't refused as damaged, and says
    /// why in rustic's words.
    #[test]
    fn a_plan_over_index_files_that_changed_or_cant_be_listed_again_is_no_damage() {
        for now in [
            Ok(&["11", "22", "33"][..]),
            Ok(&["11"][..]),
            Ok(&["11", "33"][..]),
            Err("offline"),
        ] {
            for error in [tree("5ca1ab1e"), blob("0ddba11a")] {
                let failure = refused_with(&error, &["11", "22"], now);
                let JobError::Failed { code, detail } = &failure else {
                    panic!("not a failure: {failure:?}");
                };
                assert_eq!(*code, ErrorCode::OperationFailed, "{now:?}");
                assert!(
                    detail.contains("not found in index")
                        || detail.contains("is missing in index files"),
                    "{detail}"
                );
                let why = if now.is_ok() {
                    "the index changed"
                } else {
                    "offline"
                };
                assert!(detail.contains(why), "{now:?}: {detail}");
            }
        }
    }
}
