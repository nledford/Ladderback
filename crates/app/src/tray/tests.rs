use domain::desktop::builds::Commit;
use domain::desktop::not_answering::CantRead;
use domain::desktop::tray_state::{Outcome, PlanReading};
use domain::execution::plan_state::PlanState;
use domain::updates::Version;
use domain::{PlanId, Timestamp};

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
            state,
        }],
        operations: Vec::new(),
        unreadable_repositories: Vec::new(),
        repository_attention: Vec::new(),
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
    let clock = Arc::new(FakeClock::auto_advancing(
        Timestamp::from_second(1_800_000_000).unwrap(),
    ));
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

#[tokio::test]
async fn the_lock_is_read_anew_after_ladderback_answered() {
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

    tray.holder.set(LockHolder::Free);
    tray.daemon.stop();
    let state = tray.follow.next().await;
    assert_eq!(
        state.outcome,
        Outcome::CantRead(CantRead::Stopped),
        "a reading from before Ladderback answered says nothing of now"
    );
    assert_eq!(tray.holder.reads(), 2);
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
    tray.daemon.drop_streams();
    tray.follow.next().await;
    let tries = tray.daemon.tries();
    let gaps: Vec<i64> = tries
        .windows(2)
        .map(|pair| pair[0].duration_until(pair[1]).as_secs())
        .collect();
    assert_eq!(gaps, [1, 2, 4, 1]);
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
