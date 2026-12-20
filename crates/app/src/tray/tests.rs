use domain::desktop::builds::Commit;
use domain::desktop::not_answering::CantRead;
use domain::desktop::tray_state::{
    Attention, Live, LiveOperation, Outcome, PlanReading, STATUS_READ_EVERY, SkippedMaintenance,
};
use domain::execution::OperationKind;
use domain::execution::full_disk_access::FullDiskAccess;
use domain::execution::plan_state::PlanState;
use domain::planning::ScheduledMaintenance;
use domain::updates::Version;
use domain::{OperationId, PlanId, RepositoryAlias, Timestamp, Uuid};
use futures::{FutureExt, poll};

use super::*;
use crate::fakes::{FakeClock, FakeDaemonFeed, FakeDataFolderHolder};

const SERVICE: ProcessId = ProcessId::new(4100);

fn build() -> Build {
    Build {
        version: Version::parse("0.6.0").unwrap(),
        commit: Some(Commit::parse("3f937cf").unwrap()),
        dirty: false,
        release: true,
    }
}

fn status(state: PlanState) -> DaemonStatus {
    DaemonStatus {
        plans: vec![PlanReading {
            plan: PlanId::parse("home").unwrap(),
            state: Some(state),
        }],
        operations: Vec::new(),
        unreadable_repositories: Vec::new(),
        repository_attention: Vec::new(),
        skipped_maintenance: Vec::new(),
        full_disk_access: None,
        review_at: None,
    }
}

struct Tray {
    clock: Arc<FakeClock>,
    daemon: Arc<FakeDaemonFeed>,
    holder: Arc<FakeDataFolderHolder>,
    follow: FollowDaemon,
}

fn tray() -> Tray {
    tray_on(FakeClock::auto_advancing(
        Timestamp::from_second(1_800_000_000).unwrap(),
    ))
}

/// A tray on a clock that only moves when told to.
fn tray_on_a_manual_clock() -> Tray {
    tray_on(FakeClock::new(
        Timestamp::from_second(1_800_000_000).unwrap(),
    ))
}

fn tray_on(clock: FakeClock) -> Tray {
    let clock = Arc::new(clock);
    let daemon = Arc::new(FakeDaemonFeed::new(
        build(),
        status(PlanState::Ok),
        clock.clone(),
    ));
    let holder = Arc::new(FakeDataFolderHolder::new(LockHolder::Free));
    let follow = FollowDaemon::new(daemon.clone(), holder.clone(), clock.clone(), build());
    Tray {
        clock,
        daemon,
        holder,
        follow,
    }
}

#[tokio::test]
async fn a_status_that_cant_be_read_after_an_event_says_why_and_tries_again_soon() {
    let mut tray = tray();
    tray.follow.start().await;
    tray.daemon.change(status(PlanState::Failed));
    tray.daemon.stop();
    let state = tray.follow.next().await;
    assert_eq!(state.outcome, Outcome::CantRead(CantRead::Stopped));

    tray.daemon.start();
    let state = tray.follow.next().await;
    assert_eq!(
        state.outcome,
        Outcome::Failed {
            plans: vec![PlanId::parse("home").unwrap()]
        }
    );
    let tries = tray.daemon.tries();
    assert_eq!(tries.len(), 2);
    assert_eq!(tries[0].duration_until(tries[1]).as_secs(), 1);
}

#[tokio::test]
async fn a_refusal_on_a_read_after_an_event_is_no_access() {
    let mut tray = tray();
    tray.follow.start().await;
    tray.daemon.change(status(PlanState::Failed));
    tray.daemon.refuse_access();
    let state = tray.follow.next().await;
    assert_eq!(state.outcome, Outcome::CantRead(CantRead::NoAccess));
    assert_eq!(tray.holder.reads(), 0);
}

/// Gaps between the tries to reach the daemon, in seconds.
fn gaps(tray: &Tray) -> Vec<i64> {
    tray.daemon
        .tries()
        .windows(2)
        .map(|pair| pair[0].duration_until(pair[1]).as_secs())
        .collect()
}

#[tokio::test]
async fn the_lock_is_read_at_most_once_a_minute_even_after_ladderback_answered() {
    let mut tray = tray();
    tray.daemon.stop();
    tray.holder.set(LockHolder::Held {
        process: Some(SERVICE),
        since: Some(tray.clock.now()),
    });
    tray.holder.set_service(Some(SERVICE));
    let state = tray.follow.start().await;
    assert!(matches!(
        state.outcome,
        Outcome::CantRead(CantRead::Starting { .. })
    ));

    tray.daemon.start();
    assert_eq!(tray.follow.next().await.outcome, Outcome::None);

    tray.daemon.stop();
    let state = tray.follow.next().await;
    assert!(
        matches!(state.outcome, Outcome::CantRead(CantRead::Starting { .. })),
        "the reading of seconds ago still stands: {state:?}"
    );
    assert_eq!(tray.holder.reads(), 1, "within a minute of the last read");
}

#[tokio::test]
async fn an_answer_that_cant_be_read_after_an_event_says_so_without_reading_the_lock() {
    let mut tray = tray();
    tray.follow.start().await;
    tray.daemon.garble_status();
    tray.daemon.change(status(PlanState::Failed));
    let state = tray.follow.next().await;
    assert_eq!(state.outcome, Outcome::CantRead(CantRead::AnswerUnreadable));
    assert_eq!(tray.holder.reads(), 0);
}

#[tokio::test]
async fn the_services_process_is_asked_only_when_the_lock_is_held() {
    for (holder, asked) in [
        (LockHolder::Free, 0),
        (LockHolder::Unreadable, 0),
        (
            LockHolder::Held {
                process: Some(SERVICE),
                since: None,
            },
            1,
        ),
    ] {
        let mut tray = tray();
        tray.daemon.stop();
        tray.holder.set(holder);
        tray.follow.start().await;
        assert_eq!(tray.holder.service_reads(), asked, "{holder:?}");
    }
}

#[tokio::test]
async fn a_stream_that_ends_at_once_backs_off_up_to_thirty_seconds() {
    let mut tray = tray();
    tray.daemon.end_streams_at_once();
    tray.follow.start().await;
    for _ in 0..7 {
        tray.follow.next().await;
    }
    assert_eq!(gaps(&tray), [1, 2, 4, 8, 16, 30, 30]);
}

#[tokio::test]
async fn a_stream_that_lived_a_minute_starts_the_backoff_over() {
    let mut tray = tray();
    tray.daemon.stop();
    tray.follow.start().await;
    tray.daemon.start();
    let mut reviewed = status(PlanState::Ok);
    reviewed.review_at = Some(tray.clock.now() + SignedDuration::from_secs(61));
    tray.daemon.set_status(reviewed);
    tray.follow.next().await;
    tray.follow.next().await;
    assert_eq!(tray.daemon.status_reads(), 2, "read again when reviewed");
    tray.daemon.drop_streams();
    tray.follow.next().await;
    assert_eq!(gaps(&tray), [1, 61], "a minute, then a second");
}

#[tokio::test]
async fn next_keeps_the_stream_when_it_is_dropped_while_following() {
    let mut tray = tray_on_a_manual_clock();
    tray.follow.start().await;
    {
        let mut next = std::pin::pin!(tray.follow.next());
        assert!(poll!(&mut next).is_pending());
    }
    tray.daemon.change(status(PlanState::Failed));
    let state = tray.follow.next().now_or_never();
    assert_eq!(
        state.map(|state| state.outcome),
        Some(Outcome::Failed {
            plans: vec![PlanId::parse("home").unwrap()]
        }),
        "the event reaches the stream still followed"
    );
    assert_eq!(tray.daemon.tries().len(), 1);
}

#[tokio::test]
async fn next_keeps_its_backoff_when_it_is_dropped_while_waiting() {
    let mut tray = tray_on_a_manual_clock();
    tray.daemon.stop();
    tray.follow.start().await;
    for _ in 0..2 {
        let mut next = std::pin::pin!(tray.follow.next());
        assert!(poll!(&mut next).is_pending());
    }
    tray.clock.advance(SignedDuration::from_secs(1));
    assert!(
        tray.follow.next().now_or_never().is_some(),
        "tried after 1 s"
    );
    {
        let mut next = std::pin::pin!(tray.follow.next());
        assert!(poll!(&mut next).is_pending());
    }
    tray.clock.advance(SignedDuration::from_secs(2));
    assert!(
        tray.follow.next().now_or_never().is_some(),
        "then after 2 s"
    );
    assert_eq!(gaps(&tray), [1, 2]);
}

#[tokio::test]
async fn a_status_read_dropped_midway_is_made_again_by_the_next_call() {
    let mut tray = tray_on_a_manual_clock();
    tray.follow.start().await;
    tray.daemon.hold_status();
    tray.daemon.change(status(PlanState::Failed));
    {
        let mut next = std::pin::pin!(tray.follow.next());
        assert!(
            poll!(&mut next).is_pending(),
            "the read after the event waits"
        );
    }
    tray.daemon.release_status();
    let state = tray.follow.next().now_or_never();
    assert_eq!(
        state.map(|state| state.outcome),
        Some(Outcome::Failed {
            plans: vec![PlanId::parse("home").unwrap()]
        }),
        "the status is read again before the stream is waited on"
    );
    assert_eq!(tray.daemon.status_reads(), 2);
}

#[tokio::test]
async fn trying_now_cuts_the_backoff_short() {
    let mut tray = tray();
    tray.daemon.stop();
    tray.follow.start().await;
    tray.follow.next().await;
    tray.follow.next().await;
    tray.daemon.start();
    tray.follow.try_now();
    assert_eq!(tray.follow.next().await.outcome, Outcome::None);
    assert_eq!(gaps(&tray), [1, 2, 0]);

    tray.follow.try_now();
    tray.daemon.drop_streams();
    tray.follow.next().await;
    assert_eq!(
        gaps(&tray),
        [1, 2, 0, 4],
        "while following, there was no wait to cut"
    );
}

#[tokio::test]
async fn a_try_due_when_a_start_turns_to_running_is_made_then() {
    let mut tray = tray();
    tray.daemon.stop();
    tray.holder.set(LockHolder::Held {
        process: Some(SERVICE),
        since: Some(tray.clock.now() - SignedDuration::from_secs(29)),
    });
    tray.holder.set_service(Some(SERVICE));
    tray.follow.start().await;
    for _ in 0..5 {
        tray.follow.next().await;
    }
    assert_eq!(
        gaps(&tray),
        [1, 2, 4, 8, 16],
        "the try 31 s in, when the start turns, is made"
    );
}

#[tokio::test]
async fn a_review_at_or_before_the_read_wakes_nothing() {
    let mut tray = tray_on_a_manual_clock();
    let mut status = status(PlanState::Ok);
    status.review_at = Some(tray.clock.now());
    tray.daemon.set_status(status);
    tray.follow.start().await;
    assert!(tray.follow.next().now_or_never().is_none());
    assert_eq!(tray.daemon.status_reads(), 1);
}

#[tokio::test]
async fn the_status_is_read_again_five_minutes_after_the_last_read() {
    let mut tray = tray_on_a_manual_clock();
    tray.follow.start().await;
    tray.daemon.set_status(status(PlanState::Failed));
    tray.clock
        .advance(STATUS_READ_EVERY - SignedDuration::from_secs(1));
    assert!(
        tray.follow.next().now_or_never().is_none(),
        "not before five minutes"
    );
    tray.clock.advance(SignedDuration::from_secs(1));
    let state = tray.follow.next().now_or_never();
    assert_eq!(
        state.map(|state| state.outcome),
        Some(Outcome::Failed {
            plans: vec![PlanId::parse("home").unwrap()]
        }),
        "read five minutes after the last, though each wait was dropped"
    );
    assert_eq!(tray.daemon.status_reads(), 2);
}

#[tokio::test]
async fn a_timed_read_that_finds_a_change_no_event_announced_names_the_fact() {
    crate::test_log::capture_the_log();
    let mut tray = tray_on_a_manual_clock();
    tray.follow.start().await;
    tray.daemon.set_status(status(PlanState::Failed));
    tray.clock.advance(STATUS_READ_EVERY);
    let state = tray.follow.next().now_or_never().expect("the timed read");
    assert!(matches!(state.outcome, Outcome::Failed { .. }));
    no_hint_within_its_wait(&mut tray);
    let logged = crate::test_log::logged_by("app::tray");
    assert!(
        logged
            .iter()
            .any(|(level, line)| *level == log::Level::Warn && line.contains("plans")),
        "the warning names the changed fact: {logged:?}"
    );
}

/// No hint comes within [`HINT_GRACE`] of a timed read: the tray waits on
/// for what comes next.
fn no_hint_within_its_wait(tray: &mut Tray) {
    tray.clock.advance(HINT_GRACE);
    assert!(
        tray.follow.next().now_or_never().is_none(),
        "nothing else comes"
    );
}

/// A timed read can land between a change and its hint: the daemon holds a
/// hint up to 100 ms, and a read of the status can itself find a hand edit
/// of the configuration and announce it. The hint that follows is no
/// missing hint (decision 251, rule 8).
#[tokio::test]
async fn a_timed_read_just_before_the_changes_hint_logs_no_warning() {
    crate::test_log::capture_the_log();
    let mut tray = tray_on_a_manual_clock();
    tray.follow.start().await;
    tray.daemon.set_status(status(PlanState::Failed));
    tray.clock.advance(STATUS_READ_EVERY);
    let state = tray.follow.next().now_or_never().expect("the timed read");
    assert!(
        matches!(state.outcome, Outcome::Failed { .. }),
        "the read shows the change at once"
    );
    tray.clock.advance(SignedDuration::from_millis(100));
    tray.daemon.change(status(PlanState::Failed));
    let state = tray.follow.next().now_or_never().expect("the event read");
    assert!(matches!(state.outcome, Outcome::Failed { .. }));
    no_hint_within_its_wait(&mut tray);
    let logged = crate::test_log::logged_by("app::tray");
    assert!(
        logged.iter().all(|(level, _)| *level != log::Level::Warn),
        "the hint came: {logged:?}"
    );
}

/// A second timed read inside the first one's wait, at the time the status
/// gave, adds what it found to the same warning, at the first one's time.
#[tokio::test]
async fn a_second_timed_read_within_the_wait_joins_the_first_ones_warning() {
    crate::test_log::capture_the_log();
    let mut tray = tray_on_a_manual_clock();
    tray.follow.start().await;
    let first_read = tray.clock.now().checked_add(STATUS_READ_EVERY).unwrap();
    tray.daemon.set_status(DaemonStatus {
        review_at: Some(
            first_read
                .checked_add(SignedDuration::from_millis(500))
                .unwrap(),
        ),
        ..status(PlanState::Failed)
    });
    tray.clock.advance(STATUS_READ_EVERY);
    let _ = tray.follow.next().now_or_never().expect("the timed read");
    tray.daemon.set_status(DaemonStatus {
        full_disk_access: Some(FullDiskAccess::Missing),
        ..status(PlanState::Ok)
    });
    tray.clock.advance(SignedDuration::from_millis(500));
    let _ = tray
        .follow
        .next()
        .now_or_never()
        .expect("the read at review");
    tray.clock.advance(SignedDuration::from_millis(500));
    assert!(
        tray.follow.next().now_or_never().is_none(),
        "nothing else comes"
    );
    let warned: Vec<String> = crate::test_log::logged_by("app::tray")
        .into_iter()
        .filter(|(level, _)| *level == log::Level::Warn)
        .map(|(_, line)| line)
        .collect();
    assert_eq!(warned.len(), 2, "{warned:?}");
    assert!(
        warned.iter().any(|line| line.contains("in plans ")),
        "{warned:?}"
    );
    assert!(
        warned.iter().any(|line| line.contains("full-disk-access")),
        "{warned:?}"
    );
}

#[tokio::test]
async fn an_event_read_announcing_a_plan_change_logs_no_warning() {
    crate::test_log::capture_the_log();
    let mut tray = tray_on_a_manual_clock();
    tray.follow.start().await;
    tray.daemon.change(status(PlanState::Failed));
    let state = tray.follow.next().now_or_never().expect("the event read");
    assert!(matches!(state.outcome, Outcome::Failed { .. }));
    no_hint_within_its_wait(&mut tray);
    let logged = crate::test_log::logged_by("app::tray");
    assert!(
        logged.iter().all(|(level, _)| *level != log::Level::Warn),
        "an event announced the change: {logged:?}"
    );
}

#[tokio::test]
async fn a_timed_read_names_each_unannounced_fact() {
    let alias = || RepositoryAlias::parse("nas").unwrap();
    // A different plan with the same state changes the plan list.
    let renamed_plan = DaemonStatus {
        plans: vec![PlanReading {
            plan: PlanId::parse("docs").unwrap(),
            state: Some(PlanState::Ok),
        }],
        ..status(PlanState::Ok)
    };
    let added_plan = DaemonStatus {
        plans: vec![
            PlanReading {
                plan: PlanId::parse("home").unwrap(),
                state: Some(PlanState::Ok),
            },
            PlanReading {
                plan: PlanId::parse("docs").unwrap(),
                state: Some(PlanState::Ok),
            },
        ],
        ..status(PlanState::Ok)
    };
    let operations = DaemonStatus {
        operations: vec![LiveOperation {
            operation: OperationId::from_uuid(Uuid::from_u128(9)),
            kind: OperationKind::Backup,
            live: Live::Queued,
        }],
        ..status(PlanState::Ok)
    };
    let unreadable = DaemonStatus {
        unreadable_repositories: vec![alias()],
        ..status(PlanState::Ok)
    };
    let attention = DaemonStatus {
        repository_attention: vec![alias()],
        ..status(PlanState::Ok)
    };
    let maintained = DaemonStatus {
        skipped_maintenance: vec![SkippedMaintenance {
            repository: alias(),
            kind: ScheduledMaintenance::Prune,
        }],
        ..status(PlanState::Ok)
    };
    let full_disk_access = DaemonStatus {
        full_disk_access: Some(FullDiskAccess::Missing),
        ..status(PlanState::Ok)
    };
    for (fact, changed) in [
        ("plans", renamed_plan),
        ("plans", added_plan),
        ("operations", operations),
        ("unreadable-repositories", unreadable),
        ("repository-attention", attention),
        ("maintained-repositories", maintained),
        ("full-disk-access", full_disk_access),
    ] {
        crate::test_log::capture_the_log();
        let mut tray = tray_on_a_manual_clock();
        tray.follow.start().await;
        tray.daemon.set_status(changed);
        tray.clock.advance(STATUS_READ_EVERY);
        let _ = tray.follow.next().now_or_never().expect("the timed read");
        no_hint_within_its_wait(&mut tray);
        let logged = crate::test_log::logged_by("app::tray");
        assert!(
            logged
                .iter()
                .any(|(level, line)| *level == log::Level::Warn && line.contains(fact)),
            "{fact}: {logged:?}"
        );
    }
}

#[tokio::test]
async fn a_timed_read_that_only_finds_a_plan_overdue_logs_no_warning() {
    for before in [Some(PlanState::Ok), None] {
        crate::test_log::capture_the_log();
        let mut tray = tray_on_a_manual_clock();
        let initial = DaemonStatus {
            plans: vec![PlanReading {
                plan: PlanId::parse("home").unwrap(),
                state: before,
            }],
            ..status(PlanState::Ok)
        };
        tray.daemon.set_status(initial);
        tray.follow.start().await;
        tray.daemon.set_status(status(PlanState::Overdue));
        tray.clock.advance(STATUS_READ_EVERY);
        let state = tray.follow.next().now_or_never().expect("the timed read");
        assert!(matches!(
            state.outcome,
            Outcome::NeedsAttention { ref reasons }
                if matches!(reasons.as_slice(), [Attention::Overdue(_)])
        ));
        no_hint_within_its_wait(&mut tray);
        let logged = crate::test_log::logged_by("app::tray");
        assert!(
            logged.iter().all(|(level, _)| *level != log::Level::Warn),
            "a plan turning Overdue is the time-driven arm: {logged:?}"
        );
    }
}

#[tokio::test]
async fn a_read_after_an_event_puts_the_next_timed_read_back() {
    let mut tray = tray_on_a_manual_clock();
    tray.follow.start().await;
    tray.clock.advance(SignedDuration::from_mins(4));
    tray.daemon.change(status(PlanState::Ok));
    assert!(tray.follow.next().now_or_never().is_some(), "the event");
    tray.daemon.set_status(status(PlanState::Failed));
    tray.clock.advance(SignedDuration::from_mins(1));
    assert!(
        tray.follow.next().now_or_never().is_none(),
        "five minutes after the start, one after the last read"
    );
    tray.clock
        .advance(STATUS_READ_EVERY - SignedDuration::from_mins(1));
    assert_eq!(
        tray.follow.next().now_or_never().map(|state| state.outcome),
        Some(Outcome::Failed {
            plans: vec![PlanId::parse("home").unwrap()]
        }),
        "five minutes after the last read"
    );
    assert_eq!(tray.daemon.status_reads(), 3);
}

#[tokio::test]
async fn a_review_before_the_timed_read_comes_first() {
    let mut tray = tray_on_a_manual_clock();
    let mut reviewed = status(PlanState::Ok);
    reviewed.review_at = Some(tray.clock.now() + SignedDuration::from_mins(2));
    tray.daemon.set_status(reviewed);
    tray.follow.start().await;
    tray.daemon.set_status(status(PlanState::Overdue));
    tray.clock.advance(SignedDuration::from_mins(2));
    assert!(
        tray.follow.next().now_or_never().is_some(),
        "read at the review, before five minutes"
    );
    assert_eq!(tray.daemon.status_reads(), 2);
}

#[tokio::test]
async fn a_tray_that_reaches_ladderback_again_starts_its_backoff_over() {
    let mut tray = tray();
    tray.daemon.stop();
    tray.follow.start().await;
    tray.follow.next().await;
    tray.follow.next().await;
    tray.daemon.start();
    tray.follow.next().await;
    tray.daemon.change(status(PlanState::Ok));
    tray.follow.next().await;
    tray.daemon.drop_streams();
    tray.follow.next().await;
    assert_eq!(gaps(&tray), [1, 2, 4, 1], "a stream that told of a change");
}

#[tokio::test]
async fn the_lock_is_read_again_a_minute_after_it_was() {
    let mut tray = tray();
    tray.follow.start().await;
    tray.daemon.stop();
    tray.follow.next().await;
    assert_eq!(tray.holder.reads(), 1);
    for _ in 0..4 {
        tray.follow.next().await;
    }
    assert_eq!(tray.holder.reads(), 1, "30 seconds after it was read");
    tray.follow.next().await;
    assert_eq!(tray.holder.reads(), 2, "60 seconds after it was read");
}

/// The service's process took the data folder `ago` seconds before now,
/// so the tray reads a start until a minute after.
fn service_took_the_lock(tray: &Tray, ago: i64) {
    tray.holder.set(LockHolder::Held {
        process: Some(SERVICE),
        since: Some(tray.clock.now() - SignedDuration::from_secs(ago)),
    });
    tray.holder.set_service(Some(SERVICE));
}

/// Waits for what comes next `times` times, asserting that each state is
/// `outcome` and came of a try to reach the daemon, never of a reading
/// of the lock made before it.
async fn each_try_reads(tray: &mut Tray, times: usize, outcome: &Outcome) {
    for _ in 0..times {
        let tries = tray.daemon.tries().len();
        let state = tray.follow.next().await;
        assert_eq!(&state.outcome, outcome);
        assert_eq!(
            tray.daemon.tries().len(),
            tries + 1,
            "only a try changes the state"
        );
    }
}

#[tokio::test]
async fn a_different_build_after_a_start_stands_past_the_starts_review() {
    let mut tray = tray();
    tray.daemon.stop();
    service_took_the_lock(&tray, 10);
    let state = tray.follow.start().await;
    assert!(matches!(
        state.outcome,
        Outcome::CantRead(CantRead::Starting { .. })
    ));
    let mut newer = build();
    newer.version = Version::parse("0.7.0").unwrap();
    tray.daemon.set_build(newer);
    tray.daemon.start();
    // Tries 1, 3, 7, 15, 31 and 61 s in; the start's review, 50 s in,
    // comes between the last two.
    each_try_reads(
        &mut tray,
        6,
        &Outcome::CantRead(CantRead::DifferentBuild {
            older: domain::desktop::builds::Older::Tray,
        }),
    )
    .await;
}

#[tokio::test]
async fn no_access_or_an_unreadable_answer_after_a_start_stands_past_the_starts_review() {
    for (garbled, why) in [
        (false, CantRead::NoAccess),
        (true, CantRead::AnswerUnreadable),
    ] {
        let mut tray = tray();
        tray.daemon.stop();
        service_took_the_lock(&tray, 10);
        tray.follow.start().await;
        if garbled {
            tray.daemon.start();
            tray.daemon.garble_status();
        } else {
            tray.daemon.refuse_access();
        }
        each_try_reads(&mut tray, 6, &Outcome::CantRead(why)).await;
    }
}

#[tokio::test]
async fn a_stream_dropped_after_a_start_doesnt_bring_the_start_back() {
    let mut tray = tray();
    tray.daemon.stop();
    service_took_the_lock(&tray, 58);
    tray.follow.start().await;
    tray.daemon.start();
    assert_eq!(tray.follow.next().await.outcome, Outcome::None);
    tray.daemon.drop_streams();
    // The next try is 2 s after the last, 3 s in; the start's review was
    // due 2 s in.
    each_try_reads(&mut tray, 1, &Outcome::None).await;
}
