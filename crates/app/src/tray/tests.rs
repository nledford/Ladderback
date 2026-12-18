use domain::desktop::builds::Commit;
use domain::desktop::not_answering::CantRead;
use domain::desktop::tray_state::{Outcome, PlanReading};
use domain::execution::plan_state::PlanState;
use domain::updates::Version;
use domain::{PlanId, Timestamp};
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
    let mut tray = tray();
    let mut status = status(PlanState::Ok);
    status.review_at = Some(tray.clock.now());
    tray.daemon.set_status(status);
    tray.follow.start().await;
    assert!(tray.follow.next().now_or_never().is_none());
    assert_eq!(tray.daemon.status_reads(), 1);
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
