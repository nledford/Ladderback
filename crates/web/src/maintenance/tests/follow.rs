//! Tests of the wait for a run to end: its pace, its patience and what it
//! came to (technical design §4.4).

use std::assert_matches;
use std::time::Duration;

use api::{OperationDetailDto, WarningCode};

use super::*;
use crate::announcer::Politeness;

/// A read of a check that is `status` and has no result yet.
fn read(status: &str) -> OperationDetailDto {
    OperationDetailDto {
        operation: summary("check", status, None),
        warnings: Vec::new(),
    }
}

#[test]
fn a_check_that_ended_is_announced_with_what_it_found() {
    let detail = ended_check(
        0,
        1,
        vec![found(
            WarningCode::CheckWarning,
            "pack 5ca1ab1e not referenced in index.",
        )],
    );
    assert_eq!(Pace::default().after(Some(&detail)), Beat::Ended(&detail));
    assert_eq!(
        Watched::of(Kind::Check, Awaited::Ended(Box::new(detail.clone()))),
        Watched::Ended(
            End::read(Kind::Check, &detail.operation),
            Findings::of(&detail)
        )
    );
}

#[test]
fn the_status_of_a_run_is_read_every_quarter_of_a_second_at_first() {
    for reads in [0, 1, 20] {
        assert_eq!(poll_delay(reads), Duration::from_millis(250), "{reads}");
    }
}

#[test]
fn the_status_of_a_run_is_then_read_every_second() {
    for reads in [21, 50, 80] {
        assert_eq!(poll_delay(reads), Duration::from_secs(1), "{reads}");
    }
}

#[test]
fn the_status_of_a_long_run_is_read_every_five_seconds() {
    for reads in [81, 1_000, u32::MAX] {
        assert_eq!(poll_delay(reads), Duration::from_secs(5), "{reads}");
    }
}

#[test]
fn a_run_that_is_still_going_is_read_again_after_the_poll_delay() {
    let mut pace = Pace::default();
    for status in ["queued", "running"] {
        assert_eq!(
            pace.after(Some(&read(status))),
            Beat::Again(Duration::from_millis(250)),
            "{status}"
        );
    }
}

#[test]
fn the_wait_slows_down_as_the_reads_pile_up() {
    let mut pace = Pace::default();
    for _ in 0..20 {
        pace.after(Some(&read("running")));
    }
    assert_eq!(
        pace.after(Some(&read("running"))),
        Beat::Again(Duration::from_secs(1))
    );
}

#[test]
fn a_run_that_ended_is_announced_as_its_kind_and_status_say() {
    for (status, outcome, politeness) in [
        ("succeeded", Outcome::Finished, Politeness::Polite),
        (
            "succeeded-with-warnings",
            Outcome::Finished,
            Politeness::Polite,
        ),
        ("cancelled", Outcome::Canceled, Politeness::Polite),
        ("failed", Outcome::Failed, Politeness::Assertive),
    ] {
        let detail = read(status);
        assert_eq!(
            Pace::default().after(Some(&detail)),
            Beat::Ended(&detail),
            "{status}"
        );
        assert_eq!(
            Watched::of(Kind::Check, Awaited::Ended(Box::new(detail.clone()))),
            Watched::Ended(
                End {
                    kind: Kind::Check,
                    outcome,
                    politeness
                },
                Findings::default()
            ),
            "{status}"
        );
    }
}

#[test]
fn a_wait_that_gave_up_or_whose_page_is_gone_is_told_as_such() {
    assert_eq!(Watched::of(Kind::Prune, Awaited::GaveUp), Watched::GaveUp);
    assert_eq!(Watched::of(Kind::Prune, Awaited::Gone), Watched::Gone);
}

#[test]
fn a_read_that_got_no_answer_is_tried_again_after_a_growing_pause() {
    let mut pace = Pace::default();
    let pauses: Vec<Beat> = (0..6).map(|_| pace.after(None)).collect();
    assert_eq!(
        pauses,
        [1, 2, 4, 8, 16, 30].map(|seconds| Beat::Again(Duration::from_secs(seconds)))
    );
}

#[test]
fn the_wait_gives_up_when_the_daemon_stays_silent() {
    let mut pace = Pace::default();
    for _ in 0..6 {
        assert_matches!(pace.after(None), Beat::Again(_));
    }
    assert_eq!(pace.after(None), Beat::GaveUp);
}

#[test]
fn an_answer_forgives_the_reads_that_went_before_it() {
    let mut pace = Pace::default();
    for _ in 0..6 {
        pace.after(None);
    }
    assert_matches!(pace.after(Some(&read("running"))), Beat::Again(_));
    assert_eq!(
        pace.after(None),
        Beat::Again(Duration::from_secs(1)),
        "the misses start over"
    );
}

#[test]
fn the_reads_that_got_no_answer_do_not_slow_the_poll() {
    let mut pace = Pace::default();
    for _ in 0..10 {
        pace.after(None);
        pace.after(Some(&read("running")));
    }
    // The eleventh answered read: still within the quarter-second pace,
    // as it would not be if the ten misses counted as reads.
    assert_eq!(
        pace.after(Some(&read("running"))),
        Beat::Again(Duration::from_millis(250))
    );
}
