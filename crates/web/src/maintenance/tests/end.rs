//! Tests of how a run's end is announced and what the page lists of what a
//! check found (technical design §4.4).

use api::{MsgArg, OperationDetailDto, OperationResultDto, WarningCode};

use super::*;
use crate::announcer::Politeness;

#[test]
fn a_failed_run_ends_assertively() {
    let end = End::of(Kind::Prune, "failed");
    assert_eq!(end.kind, Kind::Prune);
    assert_eq!(end.outcome, Outcome::Failed);
    assert_eq!(end.politeness, Politeness::Assertive);
}

#[test]
fn a_canceled_run_ends_politely() {
    let end = End::of(Kind::Check, "cancelled");
    assert_eq!(end.kind, Kind::Check);
    assert_eq!(end.outcome, Outcome::Canceled);
    assert_eq!(end.politeness, Politeness::Polite);
}

#[test]
fn a_run_that_succeeded_or_ended_with_warnings_or_any_other_status_finished_politely() {
    for status in ["succeeded", "succeeded-with-warnings", "mystery", ""] {
        let end = End::of(Kind::Forget, status);
        assert_eq!(end.kind, Kind::Forget, "{status:?}");
        assert_eq!(end.outcome, Outcome::Finished, "{status:?}");
        assert_eq!(end.politeness, Politeness::Polite, "{status:?}");
    }
}

#[test]
fn a_check_that_found_damage_ends_assertively_counting_both() {
    let end = End::read(
        Kind::Check,
        &summary("check", "succeeded-with-warnings", checked(2, 3)),
    );
    assert_eq!(end.kind, Kind::Check);
    assert_eq!(
        end.outcome,
        Outcome::Found {
            errors: 2,
            warnings: 3
        }
    );
    assert_eq!(end.politeness, Politeness::Assertive);
}

#[test]
fn a_check_that_found_only_errors_ends_assertively() {
    let end = End::read(
        Kind::Check,
        &summary("check", "succeeded-with-warnings", checked(1, 0)),
    );
    assert_eq!(
        end.outcome,
        Outcome::Found {
            errors: 1,
            warnings: 0
        }
    );
    assert_eq!(end.politeness, Politeness::Assertive);
}

#[test]
fn a_check_that_found_only_things_to_tidy_ends_politely() {
    let end = End::read(
        Kind::Check,
        &summary("check", "succeeded-with-warnings", checked(0, 1)),
    );
    assert_eq!(
        end.outcome,
        Outcome::Found {
            errors: 0,
            warnings: 1
        }
    );
    assert_eq!(end.politeness, Politeness::Polite);
}

#[test]
fn a_run_that_found_nothing_ends_as_its_status_says() {
    for (kind, operation) in [
        (Kind::Check, summary("check", "succeeded", checked(0, 0))),
        (Kind::Check, summary("check", "failed", None)),
        (Kind::Check, summary("check", "cancelled", None)),
        (
            Kind::Forget,
            summary(
                "forget",
                "succeeded-with-warnings",
                Some(OperationResultDto::Forget {
                    removed: 2,
                    duration_ms: 1_000,
                }),
            ),
        ),
    ] {
        assert_eq!(
            End::read(kind, &operation),
            End::of(kind, &operation.status),
            "{operation:?}"
        );
    }
}

#[test]
fn what_a_check_found_is_listed_damage_first_then_in_the_order_found() {
    let detail = ended_check(
        1,
        2,
        vec![
            found(
                WarningCode::CheckWarning,
                "pack 5ca1ab1e not referenced in index.",
            ),
            found(WarningCode::HookWarning, "a hook said something"),
            found(WarningCode::CheckError, "pack 0dd0dd0d is missing"),
            found(
                WarningCode::CheckWarning,
                "pack feedface not referenced in index.",
            ),
        ],
    );
    let findings = Findings::of(&detail);
    assert_eq!(
        findings.listed,
        [
            in_rustics_words(WarningCode::CheckError, "pack 0dd0dd0d is missing"),
            in_rustics_words(
                WarningCode::CheckWarning,
                "pack 5ca1ab1e not referenced in index."
            ),
            in_rustics_words(
                WarningCode::CheckWarning,
                "pack feedface not referenced in index."
            ),
        ]
    );
    assert_eq!(findings.more, 0);
}

fn in_rustics_words(code: WarningCode, detail: &str) -> Finding {
    Finding {
        code,
        args: Vec::new(),
        detail: Some(detail.to_owned()),
    }
}

/// A finding Ladderback words is listed with the arguments its message
/// reads and none of rustic's words, among the errors or the things to tidy
/// as its kind is, in the order found (#2180).
#[test]
fn a_finding_ladderback_words_is_listed_with_its_arguments_by_its_kind() {
    let detail = ended_check(
        3,
        2,
        vec![
            found(WarningCode::CheckError, "pack 0dd0dd0d: Hash mismatch."),
            found(
                WarningCode::CheckIndexMismatch,
                "missing none 5ca1ab1e 4096",
            ),
            found(WarningCode::CheckPacksUnindexed, "40"),
            found(WarningCode::CheckWarning, "pack feedface: odd"),
            found(WarningCode::CheckPackTimeUnset, "feedface"),
        ],
    );
    let text = |s: &str| MsgArg::Text(s.to_owned());
    assert_eq!(
        Findings::of(&detail).listed,
        [
            in_rustics_words(WarningCode::CheckError, "pack 0dd0dd0d: Hash mismatch."),
            Finding {
                code: WarningCode::CheckIndexMismatch,
                args: vec![
                    ("what", text("missing")),
                    ("mark", text("none")),
                    ("pack", text("5ca1ab1e")),
                    ("listed", MsgArg::Count(4096)),
                    ("found", MsgArg::Count(0)),
                ],
                detail: None,
            },
            Finding {
                code: WarningCode::CheckPackTimeUnset,
                args: vec![("pack", text("feedface"))],
                detail: None,
            },
            Finding {
                code: WarningCode::CheckPacksUnindexed,
                args: vec![("count", MsgArg::Count(40))],
                detail: None,
            },
            in_rustics_words(WarningCode::CheckWarning, "pack feedface: odd"),
        ]
    );
}

/// Data the index doesn't list is listed first among the errors, with its
/// count and rustic's words for the first (#2165).
#[test]
fn data_the_index_doesnt_list_is_listed_with_its_count_among_the_errors() {
    let detail = ended_check(
        3,
        0,
        vec![
            found(
                WarningCode::RepositoryIndexIncomplete,
                "2: dir \"x\" subtree blob 5ca1ab1e is missing in index",
            ),
            found(WarningCode::RepositoryDataAwaitingRecovery, "1:"),
            found(WarningCode::RepositoryIndexIncomplete, "***: x"),
        ],
    );
    assert_eq!(
        Findings::of(&detail).listed,
        [
            Finding {
                code: WarningCode::RepositoryIndexIncomplete,
                args: vec![("count", MsgArg::Count(2))],
                detail: Some("dir \"x\" subtree blob 5ca1ab1e is missing in index".to_owned()),
            },
            Finding {
                code: WarningCode::RepositoryDataAwaitingRecovery,
                args: vec![("count", MsgArg::Count(1))],
                detail: None,
            },
            in_rustics_words(WarningCode::CheckError, "***: x"),
        ]
    );
}

/// A worded finding whose detail doesn't read, as when a secret's mask
/// changed it, is listed as its level's finding in the words recorded, not
/// as a message missing its arguments.
#[test]
fn a_worded_finding_whose_detail_doesnt_read_is_listed_in_the_words_recorded() {
    let detail = ended_check(
        1,
        1,
        vec![
            found(WarningCode::CheckPacksUnindexed, "***"),
            found(WarningCode::CheckIndexMismatch, "missing none *** 4096"),
        ],
    );
    assert_eq!(
        Findings::of(&detail).listed,
        [
            in_rustics_words(WarningCode::CheckError, "missing none *** 4096"),
            in_rustics_words(WarningCode::CheckWarning, "***"),
        ]
    );
}

#[test]
fn a_check_lists_at_most_its_cap_and_counts_the_rest_its_result_counted() {
    let recorded = (0..=MAX_LISTED_FINDINGS)
        .map(|n| {
            found(
                WarningCode::CheckWarning,
                &format!("pack {n:08x} not referenced"),
            )
        })
        .collect();
    // The log kept fewer than the check found.
    let findings = Findings::of(&ended_check(0, 30, recorded));
    assert_eq!(findings.listed.len(), MAX_LISTED_FINDINGS);
    assert_eq!(
        findings.listed[0].detail.as_deref(),
        Some("pack 00000000 not referenced")
    );
    assert_eq!(findings.more, 30 - MAX_LISTED_FINDINGS as u64);
}

#[test]
fn a_run_that_is_no_check_lists_nothing() {
    let detail = OperationDetailDto {
        operation: summary(
            "forget",
            "succeeded-with-warnings",
            Some(OperationResultDto::Forget {
                removed: 2,
                duration_ms: 1_000,
            }),
        ),
        warnings: vec![found(WarningCode::CheckWarning, "odd")],
    };
    assert_eq!(Findings::of(&detail), Findings::default());
    assert_eq!(
        Findings::of(&ended_check(0, 0, Vec::new())),
        Findings::default()
    );
}
