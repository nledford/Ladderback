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

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Display;

use api::ErrorCode;
use domain::execution::PackFault;
use rustic_core::{Id, RusticError};

use super::convert::JobError;
use super::index_missing::GUIDANCE;

/// rustic 0.14's errors in a prune's plan for data no index file lists, by
/// their templates, each with the key of the context that names the data.
const TEMPLATES: [(&str, &str); 2] = [
    // `blob/tree.rs`, through prune's `find_used_blobs`.
    ("Tree ID `{tree_id}` not found in index", "tree_id"),
    // `commands/prune.rs`, `PrunePlan::check`.
    ("Blob ID `{blob_id}` is missing in index files.", "blob_id"),
];

/// rustic 0.14's errors in a prune's plan for a pack the prune keeps,
/// recovers or repacks that the storage doesn't hold as the index lists it
/// (`commands/prune.rs`, `check_existing_packs`; #2231), by their templates,
/// each with the keys of its context in rustic's order. rustic raises
/// neither for a pack only marked for deletion, nor for an unused one older
/// than `keep-pack`; an unused one younger is kept, and raises them (#2186).
const PACK_TEMPLATES: [(&str, &[&str]); 2] = [
    ("Pack `{pack_id}` does not exist.", &["pack_id"]),
    (
        "Pack size `{size_in_pack_real}` of id `{pack_id}` does not match the expected size \
         `{size_in_index_expected}` in the index file. ",
        &["pack_id", "size_in_index_expected", "size_in_pack_real"],
    ),
];

/// A pack a prune's plan needs that the storage doesn't hold as the index
/// lists it, as rustic 0.14 names it in its error (#2231).
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Lost {
    /// Whether the pack is gone or of another size.
    what: PackFault,
    /// The pack's first 8 hex digits, as rustic names it.
    pack: String,
    /// The size the index lists, for a pack of another size.
    expected: Option<u64>,
}

impl Lost {
    /// Whether `packs`, the packs the storage holds with their sizes, still
    /// lack this pack as the index lists it: no pack by its short ID, or,
    /// for a pack of another size, none of the size the index lists.
    fn still(&self, packs: &BTreeMap<Id, u32>) -> bool {
        !packs.iter().any(|(id, size)| {
            id.to_string() == self.pack
                && self
                    .expected
                    .is_none_or(|expected| u64::from(*size) == expected)
        })
    }
}

/// The pack of one of rustic 0.14's two errors in a prune's plan for a pack
/// it needs that the storage doesn't hold, or holds at another size, when
/// `error` is one exactly as rustic raises it: a pack's short ID and sizes
/// in digits, no cause, no other kind and no other context.
pub(crate) fn pack_missing(error: &RusticError) -> Option<Lost> {
    let debug = format!("{error:?}");
    let rest = debug.strip_prefix(GUIDANCE)?;
    PACK_TEMPLATES.into_iter().find_map(|(template, keys)| {
        let (_, context) = rest
            .strip_prefix(template)?
            .strip_prefix("\", ")?
            .split_once(" context: [(\"")?;
        let (context, _) = context.split_once("\")], source: None, ")?;
        let values = pack_context(context, keys)?;
        let expected = match values.get(1) {
            Some(expected) => Some(expected.parse().ok()?),
            None => None,
        };
        Some(Lost {
            what: if expected.is_some() {
                PackFault::Size
            } else {
                PackFault::Missing
            },
            pack: values.first()?.to_string(),
            expected,
        })
    })
}

/// The values of `context`, rustic's `Debug` form of a context's pairs
/// between its first and last quote, when it holds exactly `keys`, in
/// order: a pack's first 8 hex digits, as rustic names it, and sizes in
/// decimal digits.
fn pack_context<'a>(context: &'a str, keys: &[&str]) -> Option<Vec<&'a str>> {
    let pairs: Vec<_> = context.split("\"), (\"").collect();
    if pairs.len() != keys.len() {
        return None;
    }
    pairs
        .iter()
        .zip(keys)
        .map(|(pair, key)| {
            let value = pair.strip_prefix(key)?.strip_prefix("\", \"")?;
            let valid = if *key == "pack_id" {
                value.len() == 8 && value.bytes().all(hex)
            } else {
                !value.is_empty() && value.bytes().all(|byte| byte.is_ascii_digit())
            };
            valid.then_some(value)
        })
        .collect()
}

/// Whether `byte` is a lowercase hex digit, as rustic writes an ID.
fn hex(byte: u8) -> bool {
    byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)
}

/// Whether `error` is one of rustic 0.14's two errors in a prune's plan for
/// data no index file lists, exactly as rustic raises it: an error with a
/// cause, another kind or other context is another.
pub(crate) fn damaged(error: &RusticError) -> bool {
    let debug = format!("{error:?}");
    let Some(rest) = debug.strip_prefix(GUIDANCE) else {
        return false;
    };
    TEMPLATES.into_iter().any(|(template, key)| {
        rest.strip_prefix(template)
            .and_then(|after| after.strip_prefix("\", "))
            .and_then(|after| after.split_once(" context: [(\""))
            .and_then(|(_, context)| context.strip_prefix(key)?.strip_prefix("\", \""))
            .is_some_and(|context| {
                context.get(..8).is_some_and(|short| short.bytes().all(hex))
                    && context
                        .get(8..)
                        .is_some_and(|tail| tail.starts_with("\")], source: None, "))
            })
    })
}

/// The failure of a prune's plan that stopped on `error`, `start` being the
/// index files the storage held before rustic read the index,
/// `index_files` listing them again and `packs` listing the packs the
/// storage holds with their sizes:
/// - `prune-refused-repository-damaged` in rustic's words without advice
///   when a snapshot uses data no index file lists and the storage holds the
///   same index files as before;
/// - `prune-refused-pack-missing` when a pack the prune needs is gone from
///   storage or of another size, and still is when the packs are listed
///   again;
/// - rustic's own failure otherwise.
pub(crate) fn refused<E: Display, F: Display>(
    error: &RusticError,
    start: &BTreeSet<Id>,
    index_files: impl FnOnce() -> Result<BTreeSet<Id>, E>,
    packs: impl FnOnce() -> Result<BTreeMap<Id, u32>, F>,
) -> JobError {
    let detail = error.display_log();
    if let Some(lost) = pack_missing(error) {
        // A backup saves a pack before the index file that lists it, so a
        // pack the index read lists was saved; but rustic's backends drop a
        // listing's errors and list on, so a pack missing from one listing
        // may only be unlisted. Only a pack a second listing still lacks, or
        // still holds at another size, is lost from storage. A listing of no
        // packs at all, where the index lists this one, is one that read
        // nothing (a store that answers empty), so it judges nothing either.
        return match packs() {
            Ok(packs) if packs.is_empty() => JobError::failed(format!(
                "{detail}; the storage listed no packs at all when the packs were listed again, \
                 so no pack is judged lost: check that the storage is reachable and prune again"
            )),
            Ok(packs) if lost.still(&packs) => JobError::PackMissing {
                what: lost.what,
                pack: lost.pack,
                detail: api::without_advice(&detail),
            },
            Ok(_) => JobError::failed(format!(
                "{detail}; the pack listing changed when the packs were listed again, as a \
                 listing the storage cut short changes it, so no pack is judged lost: prune again"
            )),
            Err(why) => JobError::failed(format!(
                "{detail}; the packs couldn't be listed again, so no pack is judged lost: {why}"
            )),
        };
    }
    if !damaged(error) {
        // Any other error of the plan stays `operation-failed`, even one a
        // read would judge (review H2).
        return JobError::failed(detail);
    }
    // A backup saves its index file before its snapshot, so one that ended
    // while the plan was worked out left an index file rustic never read,
    // and the set differs (a file another program removed does too). Only
    // the same set means the data is listed nowhere.
    match index_files() {
        Ok(now) if now == *start => JobError::Failed {
            code: ErrorCode::PruneRefusedRepositoryDamaged,
            detail: api::without_advice(&detail),
        },
        Ok(_) => JobError::failed(format!(
            "{detail}; the index changed while the prune worked out its plan, as a backup \
             that ends meanwhile changes it, so nothing is judged damaged: prune again"
        )),
        Err(why) => JobError::failed(format!(
            "{detail}; the index files couldn't be listed again, so nothing is judged \
             damaged: {why}"
        )),
    }
}

#[cfg(test)]
mod tests {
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

    const GONE: &str = "Pack `{pack_id}` does not exist.";
    const SIZE: &str = "Pack size `{size_in_pack_real}` of id `{pack_id}` does not match the \
                        expected size `{size_in_index_expected}` in the index file. ";
    const PACK: &str = "c0ffee00";

    fn gone(pack: &str) -> Box<RusticError> {
        RusticError::new(ErrorKind::Internal, GONE)
            .attach_context("pack_id", pack)
            .ask_report()
    }

    fn resized(pack: &str, expected: &str, real: &str) -> Box<RusticError> {
        RusticError::new(ErrorKind::Internal, SIZE)
            .attach_context("pack_id", pack)
            .attach_context("size_in_index_expected", expected)
            .attach_context("size_in_pack_real", real)
            .ask_report()
    }

    /// The refusal of `error` when listing the packs again gives `packs`,
    /// pack IDs repeated from 8 hex digits with their sizes. The index files
    /// are never listed again for a pack.
    fn pack_refused(error: &RusticError, packs: Result<&[(&str, u32)], &str>) -> JobError {
        refused(
            error,
            &ids(&["11"]),
            || -> Result<BTreeSet<Id>, &str> { panic!("the index files were listed again") },
            || packs.map(|packs| packs.iter().map(|(hex, size)| (id(hex), *size)).collect()),
        )
    }

    /// A pack the second listing still lacks, or still holds at another size
    /// than the index lists, refuses the prune with its own code, which
    /// fault, the pack's short ID and rustic's words without advice.
    #[test]
    fn a_pack_still_gone_or_of_another_size_refuses_the_prune_with_its_own_code() {
        let other: &[(&str, u32)] = &[("ba5eba11", 4096)];
        for (error, what, packs) in [
            (gone(PACK), PackFault::Missing, other),
            (
                resized(PACK, "4096", "4097"),
                PackFault::Size,
                &[(PACK, 4097)][..],
            ),
            (
                resized(PACK, "4096", "4097"),
                PackFault::Size,
                &[(PACK, 1)][..],
            ),
            (resized(PACK, "4096", "4097"), PackFault::Size, other),
        ] {
            let refusal = pack_refused(&error, Ok(packs));
            let JobError::PackMissing {
                what: refused,
                pack,
                detail,
            } = &refusal
            else {
                panic!("not refused for {packs:?}: {refusal:?}");
            };
            assert_eq!(*refused, what);
            assert_eq!(pack, PACK);
            assert_eq!(*detail, api::without_advice(&error.display_log()));
        }
        let JobError::PackMissing { detail, .. } = pack_refused(&gone(PACK), Ok(other)) else {
            panic!("not refused");
        };
        assert_eq!(
            detail,
            "Error: Pack `c0ffee00` does not exist. (kind: related to internal operations)"
        );
    }

    /// A pack that the second listing holds, at the size the index lists for
    /// one of another size, was only cut from the first listing, as
    /// rustic's backends drop a listing's errors: the prune fails in
    /// rustic's words and says to prune again. A second listing that fails
    /// judges nothing either and says why.
    #[test]
    fn a_pack_the_second_listing_holds_or_a_listing_that_fails_refuses_nothing() {
        for (error, packs) in [
            (gone(PACK), &[(PACK, 4096)][..]),
            (gone(PACK), &[(PACK, 1), ("ba5eba11", 1)][..]),
            (resized(PACK, "4096", "4097"), &[(PACK, 4096)][..]),
        ] {
            let failure = pack_refused(&error, Ok(packs));
            let JobError::Failed { code, detail } = &failure else {
                panic!("not a failure: {failure:?}");
            };
            assert_eq!(*code, ErrorCode::OperationFailed, "{packs:?}");
            assert!(detail.contains(PACK), "{detail}");
            assert!(
                detail.ends_with("so no pack is judged lost: prune again"),
                "{detail}"
            );
        }
        for error in [gone(PACK), resized(PACK, "4096", "4097")] {
            let failure = pack_refused(&error, Ok(&[]));
            let JobError::Failed { code, detail } = &failure else {
                panic!("not a failure: {failure:?}");
            };
            assert_eq!(*code, ErrorCode::OperationFailed);
            assert!(detail.contains("listed no packs at all"), "{detail}");
        }
        for error in [gone(PACK), resized(PACK, "4096", "4097")] {
            let failure = pack_refused(&error, Err("offline"));
            let JobError::Failed { code, detail } = &failure else {
                panic!("not a failure: {failure:?}");
            };
            assert_eq!(*code, ErrorCode::OperationFailed);
            assert!(detail.contains(PACK), "{detail}");
            assert!(
                detail.ends_with("couldn't be listed again, so no pack is judged lost: offline"),
                "{detail}"
            );
        }
    }

    /// Only rustic's exact pack errors are a pack missing: a cause, another
    /// kind, a short or uppercase ID, a size not in digits, a missing or
    /// extra context, or a damage template is not.
    #[test]
    fn nothing_but_rustics_exact_pack_errors_is_a_pack_missing() {
        assert_eq!(
            pack_missing(&gone(PACK)),
            Some(Lost {
                what: PackFault::Missing,
                pack: PACK.to_owned(),
                expected: None,
            })
        );
        assert_eq!(
            pack_missing(&resized(PACK, "1", "22")),
            Some(Lost {
                what: PackFault::Size,
                pack: PACK.to_owned(),
                expected: Some(1),
            })
        );
        let with_source =
            RusticError::with_source(ErrorKind::Internal, GONE, std::io::Error::other("backend"))
                .attach_context("pack_id", PACK);
        assert_eq!(None, pack_missing(&with_source));
        assert_eq!(
            None,
            pack_missing(
                &RusticError::new(ErrorKind::Backend, GONE).attach_context("pack_id", PACK)
            )
        );
        for pack in ["c0ffee0", "c0ffee000", "C0FFEE00", "c0ffee0g", ""] {
            assert_eq!(None, pack_missing(&gone(pack)), "{pack}");
            assert_eq!(None, pack_missing(&resized(pack, "1", "2")), "{pack}");
        }
        for (expected, real) in [("", "2"), ("1", "x"), ("-1", "2")] {
            assert_eq!(
                None,
                pack_missing(&resized(PACK, expected, real)),
                "{expected} {real}"
            );
        }
        assert_eq!(None, pack_missing(&gone(PACK).attach_context("path", "a")));
        assert_eq!(
            None,
            pack_missing(&RusticError::new(ErrorKind::Internal, GONE).attach_context("id", PACK))
        );
        assert_eq!(
            None,
            pack_missing(
                &RusticError::new(ErrorKind::Internal, SIZE)
                    .attach_context("pack_id", PACK)
                    .attach_context("size_in_index_expected", "1")
            )
        );
        assert_eq!(
            None,
            pack_missing(
                &RusticError::new(ErrorKind::Internal, "Pack `{pack_id}` does not exist")
                    .attach_context("pack_id", PACK)
            )
        );
        assert_eq!(None, pack_missing(&tree("5ca1ab1e")));
        assert_eq!(None, pack_missing(&blob("0ddba11a")));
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
        refused(
            error,
            &ids(start),
            || now.map(ids),
            || -> Result<BTreeMap<Id, u32>, &str> { panic!("the packs were listed again") },
        )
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
