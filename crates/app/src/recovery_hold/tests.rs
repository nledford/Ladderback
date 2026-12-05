use domain::Timestamp;
use domain::fleet::HOLD;

use super::*;
use crate::fakes::{FakeClock, InMemoryIdentity};

fn start() -> Timestamp {
    Timestamp::from_second(1_800_000_000).unwrap()
}

fn hours(n: i64) -> SignedDuration {
    SignedDuration::from_hours(n)
}

/// Key files holding a hold that has run `held_for`.
async fn holding(held_for: SignedDuration) -> Arc<InMemoryIdentity> {
    let identity = Arc::new(InMemoryIdentity::default());
    identity
        .write_recovery_hold(&RecoveryHold::new(start()).ran(held_for))
        .await
        .unwrap();
    identity
}

async fn kept(identity: &InMemoryIdentity) -> SignedDuration {
    identity
        .recovery_hold()
        .await
        .unwrap()
        .expect("a hold is kept")
        .held_for()
}

#[tokio::test]
async fn no_file_is_no_hold() {
    let identity = Arc::new(InMemoryIdentity::default());
    let clock = Arc::new(FakeClock::new(start()));
    let hold = CountedHold::read(identity.clone(), clock.clone()).await;
    assert_eq!(hold.standing(), HoldStanding::None);
    assert!(!hold.holds());
    clock.advance(hours(2));
    assert_eq!(hold.count().await, Ok(()));
    assert_eq!(identity.recovery_hold().await, Ok(None), "nothing written");
}

/// The time left counts down on the monotonic clock, and the hold ends at
/// `HOLD` run, not a second before.
#[tokio::test]
async fn a_hold_runs_on_the_monotonic_clock_until_its_time() {
    let identity = holding(hours(1)).await;
    let clock = Arc::new(FakeClock::new(start()));
    let hold = CountedHold::read(identity, clock.clone()).await;
    assert_eq!(
        hold.standing(),
        HoldStanding::Running {
            left: HOLD - hours(1)
        }
    );
    clock.suspend(hours(48));
    clock.set_back(hours(100));
    assert_eq!(
        hold.standing(),
        HoldStanding::Running {
            left: HOLD - hours(1)
        },
        "neither sleep nor a clock set back counts"
    );
    clock.advance(HOLD - hours(1) - SignedDuration::from_secs(1));
    assert_eq!(
        hold.standing(),
        HoldStanding::Running {
            left: SignedDuration::from_secs(1)
        }
    );
    assert!(hold.holds());
    clock.advance(SignedDuration::from_secs(1));
    assert_eq!(hold.standing(), HoldStanding::None);
    assert!(!hold.holds());
}

/// A count writes the time run; a hold read again after a stop goes on
/// from there, and only whole seconds are ever written.
#[tokio::test]
async fn the_time_run_is_written_and_read_again() {
    let identity = holding(SignedDuration::ZERO).await;
    let clock = Arc::new(FakeClock::new(start()));
    let hold = CountedHold::read(identity.clone(), clock.clone()).await;
    clock.advance(SignedDuration::from_millis(2_600));
    hold.count().await.unwrap();
    assert_eq!(kept(&identity).await, SignedDuration::from_secs(2));
    clock.advance(SignedDuration::from_millis(1_500));
    hold.count().await.unwrap();
    assert_eq!(
        kept(&identity).await,
        SignedDuration::from_secs(4),
        "the part of a second left over counts at the next write"
    );
    clock.advance(hours(3));
    hold.count().await.unwrap();
    let again = CountedHold::read(identity.clone(), Arc::new(FakeClock::new(start()))).await;
    assert_eq!(
        again.standing(),
        HoldStanding::Running {
            left: HOLD - hours(3) - SignedDuration::from_secs(4)
        }
    );
    // A write that fails is said in the log, and its time is counted at
    // the next write.
    crate::test_log::capture_the_log();
    identity.refuse_hold(Some(IdentityError::Unavailable {
        file: KeyFile::HubRecoveryHold,
        detail: "No space left on device".to_owned(),
    }));
    clock.advance(hours(1));
    hold.counted().await;
    assert_eq!(
        warnings(),
        [
            "the time this hub's recovery hold has run couldn't be written to hub-recovery-hold \
             (No space left on device); it is counted again at the next write, and a stop \
             before then makes the hold longer"
        ]
    );
    identity.refuse_hold(None);
    hold.count().await.unwrap();
    assert_eq!(
        kept(&identity).await,
        hours(4) + SignedDuration::from_secs(4)
    );
}

/// The warnings this module logged since the capture began.
fn warnings() -> Vec<String> {
    crate::test_log::logged_by("app::recovery_hold")
        .into_iter()
        .filter(|(level, _)| *level == log::Level::Warn)
        .map(|(_, line)| line)
        .collect()
}

/// A hold whose file says it has run its time is kept as it is: never
/// written again.
#[tokio::test]
async fn a_hold_that_has_run_is_written_no_more() {
    let identity = holding(HOLD).await;
    let clock = Arc::new(FakeClock::new(start()));
    let hold = CountedHold::read(identity.clone(), clock.clone()).await;
    assert_eq!(hold.standing(), HoldStanding::None);
    clock.advance(hours(5));
    hold.count().await.unwrap();
    assert_eq!(kept(&identity).await, HOLD);
}

/// A file that is there and can't be read holds every grant, however long
/// the daemon runs, is never written, and the log says why, never with the
/// file's text.
#[tokio::test]
async fn an_unreadable_hold_holds_every_grant() {
    crate::test_log::capture_the_log();
    let identity = holding(SignedDuration::ZERO).await;
    identity.refuse_hold(Some(IdentityError::Damaged {
        file: KeyFile::HubRecoveryHold,
    }));
    let clock = Arc::new(FakeClock::new(start()));
    let hold = CountedHold::read(identity.clone(), clock.clone()).await;
    assert_eq!(
        warnings(),
        [
            "hub-recovery-hold can't be read (it isn't a recovery hold), so this hub grants no \
             lease, moves no owner and runs no maintenance of its own until a person mends the \
             file and restarts the hub"
        ]
    );
    clock.advance(HOLD + hours(1));
    assert_eq!(hold.standing(), HoldStanding::Unreadable);
    assert!(hold.holds());
    hold.count().await.unwrap();
    identity.refuse_hold(None);
    assert_eq!(kept(&identity).await, SignedDuration::ZERO);
    // Each other reason is said, never with the file's text.
    for (error, said) in [
        (
            IdentityError::Exposed {
                file: KeyFile::HubRecoveryHold,
                mode: 0o644,
            },
            "other users can read or change it, mode 644",
        ),
        (
            IdentityError::Unavailable {
                file: KeyFile::HubRecoveryHold,
                detail: "Permission denied".to_owned(),
            },
            "Permission denied",
        ),
        (IdentityError::AttemptInFlight, "AttemptInFlight"),
        (IdentityError::CounterExhausted, "CounterExhausted"),
    ] {
        crate::test_log::capture_the_log();
        identity.refuse_hold(Some(error));
        let hold = CountedHold::read(identity.clone(), clock.clone()).await;
        assert_eq!(hold.standing(), HoldStanding::Unreadable);
        assert_eq!(
            warnings(),
            [format!(
                "hub-recovery-hold can't be read ({said}), so this hub grants no lease, moves no \
                 owner and runs no maintenance of its own until a person mends the file and \
                 restarts the hub"
            )]
        );
    }
}

/// The daemon's count writes every hour while the hold runs, and stops
/// once the file says it has run its time.
#[tokio::test]
async fn the_daemon_counts_each_hour_until_the_hold_has_run() {
    let identity = holding(HOLD - hours(2) - SignedDuration::from_secs(30)).await;
    let clock = Arc::new(FakeClock::auto_advancing(start()));
    let hold = CountedHold::read(identity.clone(), clock.clone()).await;
    tokio::time::timeout(
        std::time::Duration::from_secs(5),
        hold.keep_counting(std::future::pending()),
    )
    .await
    .expect("the count goes on past the hold's end: nothing it writes ends it");
    assert_eq!(
        kept(&identity).await,
        HOLD + hours(1) - SignedDuration::from_secs(30)
    );
    assert_eq!(clock.monotonic(), hours(3));
}

/// With no hold there is nothing to count, and the count returns at once.
#[tokio::test]
async fn with_no_hold_the_daemon_counts_nothing() {
    let clock = Arc::new(FakeClock::auto_advancing(start()));
    let hold = CountedHold::read(Arc::new(InMemoryIdentity::default()), clock.clone()).await;
    hold.keep_counting(std::future::pending()).await;
    assert_eq!(clock.monotonic(), SignedDuration::ZERO);
}

/// The daemon's stop ends the count: at once while it waits for the next
/// hour, writing nothing, so the count the stop then makes is the last
/// one written (decision 185).
#[tokio::test]
async fn the_daemons_stop_ends_the_count_while_it_waits() {
    let identity = holding(hours(1)).await;
    let clock = Arc::new(FakeClock::new(start()));
    let hold = CountedHold::read(identity.clone(), clock.clone()).await;
    let (stop, stopped) = futures::channel::oneshot::channel::<()>();
    let counting = hold.keep_counting(async {
        let _ = stopped.await;
    });
    let stopping = async {
        tokio::task::yield_now().await;
        assert_eq!(clock.sleepers(), 1, "the count waits for the next hour");
        stop.send(()).unwrap();
    };
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        tokio::join!(counting, stopping)
    })
    .await
    .expect("the stop ends the count");
    assert_eq!(kept(&identity).await, hours(1), "nothing written");
    assert_eq!(clock.monotonic(), SignedDuration::ZERO);
}
