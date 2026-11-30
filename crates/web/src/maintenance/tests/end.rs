//! Tests of how a run's end is announced and what the page lists of what a
//! check found (technical design §4.4).

use api::{OperationDetailDto, OperationResultDto, WarningCode};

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
            Finding {
                code: WarningCode::CheckError,
                detail: "pack 0dd0dd0d is missing".to_owned(),
            },
            Finding {
                code: WarningCode::CheckWarning,
                detail: "pack 5ca1ab1e not referenced in index.".to_owned(),
            },
            Finding {
                code: WarningCode::CheckWarning,
                detail: "pack feedface not referenced in index.".to_owned(),
            },
        ]
    );
    assert_eq!(findings.more, 0);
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
    assert_eq!(findings.listed[0].detail, "pack 00000000 not referenced");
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
