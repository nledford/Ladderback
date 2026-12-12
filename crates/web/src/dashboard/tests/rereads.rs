//! When the page reads the machines and the hub's status again.

use super::*;

/// An approval and a report read the machines again; a machine that waits
/// isn't on the dashboard, and nothing else is the dashboard's.
#[test]
fn an_approval_and_a_report_read_the_machines_again() {
    let agent = || "agent-demo-laptop".to_owned();
    assert!(reads_again(&UiEvent::MachineApproved {
        machine: agent(),
        hostname: "demo-laptop".to_owned(),
        at: AT.to_owned(),
    }));
    assert!(reads_again(&UiEvent::MachineReported {
        machine: agent(),
        operation: "op-1".to_owned(),
        outcome: MachineOutcomeDto::Succeeded,
    }));
    assert!(
        reads_again(&UiEvent::MachineRemoved {
            machine: agent(),
            hostname: "demo-laptop".to_owned(),
            at: AT.to_owned(),
        }),
        "a removed machine leaves the dashboard"
    );
    for other in [
        UiEvent::MachinePending {
            machine: agent(),
            hostname: "demo-laptop".to_owned(),
            token: Some("3F9A8B21".to_owned()),
            at: AT.to_owned(),
        },
        UiEvent::ProposalChanged {
            proposal: "p1".to_owned(),
            status: api::ProposalStatusDto::Pending,
        },
    ] {
        assert!(!reads_again(&other), "{other:?}");
    }
}

/// The hub taking a machine's plans or its running operation's progress
/// reads the machines again, so both show as they come.
#[test]
fn new_plans_and_new_progress_read_the_machines_again() {
    let agent = || "agent-demo-laptop".to_owned();
    assert!(reads_again(&UiEvent::MachinePlans { machine: agent() }));
    assert!(reads_again(&UiEvent::MachineProgress {
        machine: agent(),
        progress: progress(AT),
    }));
}

/// A machine coming online or going offline reads the machines again, so
/// the page shows whether the hub holds its connection (decision 159).
#[test]
fn a_machine_coming_online_or_going_offline_reads_the_machines_again() {
    let agent = || "agent-demo-laptop".to_owned();
    assert!(reads_again(&UiEvent::MachineOnline {
        machine: agent(),
        at: AT.to_owned(),
    }));
    assert!(reads_again(&UiEvent::MachineOffline {
        machine: agent(),
        at: AT.to_owned(),
    }));
}

/// The page reads the machines again when the earliest verdict can next
/// change: its `review-at` less the answer's `read-at`, both the hub's
/// clock, so the browser's never enters; not at all when no verdict can
/// change by itself or the hub didn't say when it read.
#[test]
fn the_page_reads_again_when_the_earliest_verdict_can_change() {
    let reviewed = |minutes: Option<i64>| {
        judged(machine("demo-laptop", AT), None)
            .coverage
            .map(|coverage| api::CoverageDto {
                review_at: minutes.map(at),
                ..coverage
            })
    };
    let read = |read_at: Option<String>, reviews: Vec<Option<i64>>| HubMachinesDto {
        machines: reviews
            .into_iter()
            .map(|minutes| HubMachineDto {
                coverage: reviewed(minutes),
                ..machine("demo-laptop", AT)
            })
            .collect(),
        read_at,
    };
    let minutes = |n: u64| Some(std::time::Duration::from_secs(n * 60));
    assert_eq!(
        machines_review(&read(Some(at(-10)), vec![Some(20), None, Some(5)])),
        minutes(15),
        "the earliest, counted from when the hub read"
    );
    assert_eq!(
        machines_review(&read(Some(at(-10)), vec![None, None])),
        None
    );
    assert_eq!(machines_review(&read(None, vec![Some(5)])), None);
    assert_eq!(
        machines_review(&read(Some("soon".to_owned()), vec![Some(5)])),
        None
    );
    assert_eq!(
        machines_review(&read(Some(at(10)), vec![Some(5)])),
        Some(std::time::Duration::ZERO),
        "a review already past reads again at once"
    );

    let status = StatusDto {
        read_at: Some(at(0)),
        coverage: reviewed(Some(90)),
        ..bare_status()
    };
    assert_eq!(status_review(&status), minutes(90));
    assert_eq!(status_review(&bare_status()), None);
}

/// A review further off than a day, as a monthly plan's is, reads again
/// within a day, which brings a fresh `review-at`: never a wait a
/// browser's timer can't hold, which would fire at once, again and again
/// (2^31 ms), or not at all (2^32 ms).
#[test]
fn a_review_further_off_than_a_day_reads_again_within_one() {
    let later = |ms: i64| {
        jiff::Timestamp::from_millisecond(AT_MS + ms)
            .unwrap()
            .to_string()
    };
    let day = Some(std::time::Duration::from_secs(24 * 60 * 60));
    for ms in [1_i64 << 31, 1 << 32, 58 * 24 * 60 * MINUTE_MS] {
        let review = later(ms);
        assert_eq!(review_in(Some(AT), [review.as_str()]), day, "{ms} ms off");
    }
    let sooner = later(23 * 60 * MINUTE_MS);
    assert_eq!(
        review_in(Some(AT), [sooner.as_str()]),
        Some(std::time::Duration::from_secs(23 * 60 * 60)),
        "within a day, it waits for the review"
    );
}

/// A `review-at` that can't be read is passed over: the earliest of the
/// others is when the page reads again.
#[test]
fn a_review_that_cant_be_read_is_passed_over_among_those_that_can() {
    let (soon, later) = (at(30), at(90));
    assert_eq!(
        review_in(Some(AT), ["soon", later.as_str(), soon.as_str(), ""]),
        Some(std::time::Duration::from_secs(30 * 60))
    );
}

/// Each kind of read keeps one review timer: an answer sets it for when
/// it asks to be read again, or stops it when it asks for none, and no
/// answer leaves it while no review is owed, as a read an event asked for
/// may go unanswered with a review still to come. The wait is always one
/// a browser's timer holds.
#[test]
fn each_answer_sets_the_review_timer_and_no_answer_leaves_it() {
    let again = std::time::Duration::from_secs(3);
    let mut review = Review::default();
    assert_eq!(
        review.landed(Some(Some(std::time::Duration::from_secs(90))), false, again),
        Timer::Set(90_000)
    );
    assert_eq!(
        review.landed(Some(None), false, again),
        Timer::Stop,
        "no verdict can change by itself"
    );
    assert_eq!(review.landed(None, false, again), Timer::Keep);
    assert_eq!(
        review.landed(None, true, again),
        Timer::Keep,
        "its tries ran out, with no review owed"
    );
    assert_eq!(
        review.landed(
            Some(Some(std::time::Duration::from_millis(1 << 32))),
            false,
            again
        ),
        Timer::Set(2_147_483_647),
        "within what setTimeout holds"
    );
}

/// A review whose read goes unanswered is tried again once the read's
/// tries run out, after the page's few seconds, and again, until an answer
/// lands: an old verdict never stands with no review to come.
#[test]
fn a_review_whose_read_goes_unanswered_is_tried_again_until_an_answer_lands() {
    let again = std::time::Duration::from_secs(3);
    let mut review = Review::default();
    let _ = review.landed(Some(Some(std::time::Duration::from_secs(60))), false, again);
    review.fired();
    assert_eq!(
        review.landed(None, false, again),
        Timer::Keep,
        "its read tries again"
    );
    assert_eq!(review.landed(None, true, again), Timer::Set(3_000));
    review.fired();
    assert_eq!(
        review.landed(None, true, again),
        Timer::Set(3_000),
        "still owed"
    );
    assert_eq!(review.landed(Some(None), false, again), Timer::Stop);
    assert_eq!(
        review.landed(None, true, again),
        Timer::Keep,
        "an answer landed"
    );
}

/// The hub's own status is read again at a tick that finds its card's
/// next run past due (#1689): a plan's next run can move on with no
/// operation, and the read brings it. Not before it falls due, nor for a
/// card with none planned. While no read answers after it fell due, the
/// next tick tries again, a few times and no more for that run, so a hub
/// that never answers isn't read forever; a later run past due gets its
/// own tries.
#[test]
fn a_next_run_past_due_reads_the_hubs_status_again_until_a_read_answers() {
    let mut due = OwnDue::default();
    assert!(!due.falls(&NextRun::NotPlanned));
    assert!(!due.falls(&NextRun::At(at(0))));
    for tick in 1..=3 {
        assert!(due.falls(&NextRun::WasDue(at(0))), "try {tick}");
    }
    assert!(!due.falls(&NextRun::WasDue(at(0))), "its tries ran out");
    assert!(due.falls(&NextRun::WasDue(at(60))), "the next one past due");
    due.answered(AT_MS + 65 * MINUTE_MS);
    assert!(
        due.falls(&NextRun::WasDue(at(60))),
        "answered as it fell due, not after"
    );
    due.answered(AT_MS + 65 * MINUTE_MS + 1);
    assert!(
        !due.falls(&NextRun::WasDue(at(60))),
        "a read answered since it fell due"
    );
}

/// A read that answered once the next run had fallen due brought what the
/// hub says of it, as the opening page's first read does: no tick reads
/// again for it. One that answered before it fell due didn't.
#[test]
fn a_read_answered_after_the_next_run_fell_due_is_not_followed_by_another() {
    let mut due = OwnDue::default();
    due.answered(AT_MS + 10 * MINUTE_MS);
    assert!(!due.falls(&NextRun::WasDue(at(0))), "the opening read");
    assert!(due.falls(&NextRun::WasDue(at(30))), "fell due since");
}

/// A claim held by a machine removed since reads the machines again when
/// that machine's lease stops binding (decision 210), so the page drops
/// the date it gave; the earliest of it and every verdict's `review-at`.
#[test]
fn the_page_reads_again_when_a_removed_holders_lease_stops_binding() {
    let refusing = |until: Option<i64>| HubMachineDto {
        refused_claims: vec![api::RefusedClaimDto {
            repository: "photos".to_owned(),
            reason: api::RefusedClaimReasonDto::Held,
            holder: None,
            until: until.map(at),
        }],
        ..machine("demo-laptop", AT)
    };
    let reviewed = |minutes: i64| HubMachineDto {
        coverage: Some(api::CoverageDto {
            attention: None,
            last_good_backup: None,
            review_at: Some(at(minutes)),
        }),
        ..machine("demo-desktop", AT)
    };
    let read = |machines: Vec<HubMachineDto>| HubMachinesDto {
        machines,
        read_at: Some(at(-10)),
    };
    let minutes = |n: u64| Some(std::time::Duration::from_secs(n * 60));
    assert_eq!(
        machines_review(&read(vec![refusing(Some(20))])),
        minutes(30)
    );
    assert_eq!(
        machines_review(&read(vec![reviewed(5), refusing(Some(20))])),
        minutes(15)
    );
    assert_eq!(
        machines_review(&read(vec![reviewed(5), refusing(Some(2))])),
        minutes(12)
    );
    assert_eq!(machines_review(&read(vec![refusing(None)])), None);
}
