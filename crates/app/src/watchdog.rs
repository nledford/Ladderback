//! Tells the service manager that runs the daemon when it is ready and that
//! it is still alive, from the scheduler's pulse (operations §12; §16,
//! decisions 196 and 201; #1919). The daemon is ready at its scheduler's
//! first pass, however long that pass waits (for the keyring, for a slow
//! `command` secret), so the manager's watchdog starts only then. From then
//! on the watchdog is fed while the pulse is fresh, and no longer once it is
//! stale, so the manager restarts a daemon whose scheduler stopped passing.
//! A notice the manager didn't hear is told again at the next turn.

use std::sync::Arc;

use domain::SignedDuration;

use crate::ports::{Clock, Notice, ServiceNotices};
use crate::pulse::Pulse;

/// How often the watchdog is fed at most: well within the unit's
/// `WatchdogSec`, which outlasts this and the daemon's whole stop together,
/// so a stop the daemon makes of itself is never cut short by the watchdog.
pub const FEED_EVERY: SignedDuration = SignedDuration::from_secs(15);

/// How often the pulse is looked at for the scheduler's first pass, and a
/// ready notice the manager didn't hear is told again.
pub const READY_CHECK_EVERY: SignedDuration = SignedDuration::from_secs(1);

/// The least time between two feeds, whatever short watchdog the manager
/// keeps: a manager that names none worth the name never makes the loop
/// spin.
pub const FEED_AT_MOST_EVERY: SignedDuration = SignedDuration::from_millis(100);

/// What the daemon's log says of its notices: each first notice the manager
/// didn't hear after one it did, and the first it heard again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WatchdogReport {
    /// The manager didn't hear `notice`; it is told again.
    Unheard { notice: Notice, detail: String },
    /// The manager heard `notice` again, after it didn't.
    HeardAgain { notice: Notice },
}

/// Tells the manager the daemon is ready, then feeds its watchdog while the
/// scheduler's pulse is fresh.
pub struct TellServiceManager {
    pub clock: Arc<dyn Clock>,
    /// The scheduler's pulse, the one the scheduler marks.
    pub pulse: Arc<Pulse>,
    pub notices: Arc<dyn ServiceNotices>,
    pub reports: Arc<dyn Fn(WatchdogReport) + Send + Sync>,
}

impl TellServiceManager {
    /// How often the watchdog is fed, for a manager that restarts the
    /// service once `watchdog` passes unfed: [`FEED_EVERY`], or half the
    /// watchdog when that is shorter, as systemd advises, never more often
    /// than [`FEED_AT_MOST_EVERY`].
    pub fn feed_every(watchdog: SignedDuration) -> SignedDuration {
        FEED_EVERY.min(watchdog / 2).max(FEED_AT_MOST_EVERY)
    }

    /// Runs until the future is dropped: tells the manager the daemon is
    /// ready once the scheduler has passed, looking every
    /// [`READY_CHECK_EVERY`], then, for a manager that keeps a watchdog,
    /// feeds it at once and every [`Self::feed_every`] while the pulse is
    /// fresh. For a manager with no watchdog it ends once the manager heard
    /// that the daemon is ready.
    pub async fn run(&self) {
        let mut unheard = false;
        while self.pulse.stale() || !self.tell(Notice::Ready, &mut unheard) {
            self.clock.sleep(READY_CHECK_EVERY).await;
        }
        let Some(watchdog) = self.notices.watchdog() else {
            return;
        };
        let every = Self::feed_every(watchdog).max(FEED_AT_MOST_EVERY);
        let mut unheard = false;
        loop {
            if !self.pulse.stale() {
                self.tell(Notice::Alive, &mut unheard);
            }
            self.clock.sleep(every).await;
        }
    }

    /// Tells the manager `notice`, and whether it heard it. The first
    /// notice it didn't hear after one it did is reported, and so is the
    /// first it heard after one it didn't; `unheard` keeps which was last.
    fn tell(&self, notice: Notice, unheard: &mut bool) -> bool {
        match self.notices.tell(notice) {
            Ok(()) => {
                if std::mem::replace(unheard, false) {
                    (self.reports)(WatchdogReport::HeardAgain { notice });
                }
                true
            }
            Err(not_heard) => {
                if !std::mem::replace(unheard, true) {
                    (self.reports)(WatchdogReport::Unheard {
                        notice,
                        detail: not_heard.detail,
                    });
                }
                false
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use domain::Timestamp;

    use super::*;
    use crate::fakes::{FakeClock, FakeServiceNotices};

    const WATCHDOG: SignedDuration = SignedDuration::from_secs(90);

    struct Telling {
        clock: Arc<FakeClock>,
        pulse: Arc<Pulse>,
        notices: Arc<FakeServiceNotices>,
        reports: Arc<Mutex<Vec<WatchdogReport>>>,
        use_case: TellServiceManager,
    }

    fn telling(watchdog: Option<SignedDuration>) -> Telling {
        let clock = Arc::new(FakeClock::new(
            Timestamp::from_second(1_800_000_000).unwrap(),
        ));
        let pulse = Arc::new(Pulse::new(clock.clone()));
        let notices = Arc::new(FakeServiceNotices::new(watchdog));
        let reports = Arc::new(Mutex::new(Vec::new()));
        let kept = Arc::clone(&reports);
        let use_case = TellServiceManager {
            clock: clock.clone(),
            pulse: Arc::clone(&pulse),
            notices: notices.clone(),
            reports: Arc::new(move |report| kept.lock().unwrap().push(report)),
        };
        Telling {
            clock,
            pulse,
            notices,
            reports,
            use_case,
        }
    }

    fn secs(seconds: i64) -> SignedDuration {
        SignedDuration::from_secs(seconds)
    }

    #[test]
    fn the_watchdog_is_fed_every_15_seconds_or_twice_within_a_shorter_one() {
        assert_eq!(TellServiceManager::feed_every(WATCHDOG), secs(15));
        assert_eq!(TellServiceManager::feed_every(secs(30)), secs(15));
        assert_eq!(TellServiceManager::feed_every(secs(20)), secs(10));
        assert_eq!(
            TellServiceManager::feed_every(SignedDuration::from_millis(300)),
            SignedDuration::from_millis(150)
        );
        assert_eq!(
            TellServiceManager::feed_every(SignedDuration::from_micros(1)),
            FEED_AT_MOST_EVERY
        );
    }

    /// Nothing is told before the scheduler's first pass, however long it
    /// waits; then the daemon is ready, and the watchdog is fed at once.
    #[tokio::test]
    async fn the_daemon_is_ready_at_the_first_pass_and_fed_at_once() {
        let t = telling(Some(WATCHDOG));
        let mut running = std::pin::pin!(t.use_case.run());
        assert!(futures::poll!(running.as_mut()).is_pending());
        for _ in 0..600 {
            t.clock.advance(READY_CHECK_EVERY);
            assert!(futures::poll!(running.as_mut()).is_pending());
        }
        assert_eq!(t.notices.heard(), [], "told before the first pass");
        t.pulse.passed();
        assert!(futures::poll!(running.as_mut()).is_pending());
        assert_eq!(t.notices.heard(), [], "told before the next look");
        t.clock.advance(READY_CHECK_EVERY);
        assert!(futures::poll!(running.as_mut()).is_pending());
        assert_eq!(t.notices.heard(), [Notice::Ready, Notice::Alive]);
    }

    /// While the scheduler passes, the watchdog is fed every 15 seconds,
    /// and no more often.
    #[tokio::test]
    async fn a_passing_scheduler_feeds_the_watchdog_every_15_seconds() {
        let t = telling(Some(WATCHDOG));
        t.pulse.passed();
        let mut running = std::pin::pin!(t.use_case.run());
        assert!(futures::poll!(running.as_mut()).is_pending());
        assert_eq!(t.notices.heard(), [Notice::Ready, Notice::Alive]);
        for second in 1..=60 {
            if second % 30 == 0 {
                t.pulse.passed();
            }
            t.clock.advance(secs(1));
            assert!(futures::poll!(running.as_mut()).is_pending());
            let fed = t.notices.heard().len() - 1;
            assert_eq!(fed, 1 + second / 15, "at {second} s");
        }
    }

    /// Once the scheduler stops passing, the watchdog is fed until the pulse
    /// is stale, 5 minutes 30 seconds after the last pass, and never again.
    #[tokio::test]
    async fn a_stale_pulse_feeds_the_watchdog_no_more() {
        let t = telling(Some(WATCHDOG));
        t.pulse.passed();
        let mut running = std::pin::pin!(t.use_case.run());
        assert!(futures::poll!(running.as_mut()).is_pending());
        let mut last_fed = SignedDuration::ZERO;
        for _ in 0..(20 * 60) {
            let before = t.notices.heard().len();
            t.clock.advance(secs(1));
            assert!(futures::poll!(running.as_mut()).is_pending());
            if t.notices.heard().len() > before {
                last_fed = t.clock.monotonic();
            }
        }
        assert_eq!(
            last_fed,
            secs(330),
            "fed last at the pulse's last fresh feed"
        );
        assert!(t.reports.lock().unwrap().is_empty());
    }

    /// The scheduler passing again after a stale pulse feeds it again.
    #[tokio::test]
    async fn a_pulse_fresh_again_feeds_the_watchdog_again() {
        let t = telling(Some(WATCHDOG));
        t.pulse.passed();
        let mut running = std::pin::pin!(t.use_case.run());
        assert!(futures::poll!(running.as_mut()).is_pending());
        t.clock.advance(secs(600));
        assert!(futures::poll!(running.as_mut()).is_pending());
        let before = t.notices.heard().len();
        t.pulse.passed();
        t.clock.advance(FEED_EVERY);
        assert!(futures::poll!(running.as_mut()).is_pending());
        assert_eq!(t.notices.heard().len(), before + 1);
        assert_eq!(t.notices.heard().last(), Some(&Notice::Alive));
    }

    /// A ready notice the manager didn't hear is told again each second
    /// until it is heard, and said once in the log, and once more when
    /// heard; the watchdog is fed only after it.
    #[tokio::test]
    async fn an_unheard_ready_is_told_again_until_heard() {
        let t = telling(Some(WATCHDOG));
        t.notices.go_away();
        t.pulse.passed();
        let mut running = std::pin::pin!(t.use_case.run());
        for _ in 0..5 {
            assert!(futures::poll!(running.as_mut()).is_pending());
            t.clock.advance(READY_CHECK_EVERY);
        }
        assert_eq!(t.notices.heard(), []);
        t.notices.come_back();
        assert!(futures::poll!(running.as_mut()).is_pending());
        assert_eq!(t.notices.heard(), [Notice::Ready, Notice::Alive]);
        assert_eq!(
            *t.reports.lock().unwrap(),
            [
                WatchdogReport::Unheard {
                    notice: Notice::Ready,
                    detail: "Connection refused".to_owned()
                },
                WatchdogReport::HeardAgain {
                    notice: Notice::Ready
                },
            ]
        );
    }

    /// A feed the manager didn't hear is said once, and once more when one
    /// is heard again.
    #[tokio::test]
    async fn an_unheard_feed_is_said_once_and_its_return_once() {
        let t = telling(Some(WATCHDOG));
        t.pulse.passed();
        let mut running = std::pin::pin!(t.use_case.run());
        assert!(futures::poll!(running.as_mut()).is_pending());
        t.notices.go_away();
        for _ in 0..3 {
            t.clock.advance(FEED_EVERY);
            assert!(futures::poll!(running.as_mut()).is_pending());
        }
        t.notices.come_back();
        for _ in 0..2 {
            t.clock.advance(FEED_EVERY);
            assert!(futures::poll!(running.as_mut()).is_pending());
        }
        assert_eq!(
            t.notices.heard(),
            [Notice::Ready, Notice::Alive, Notice::Alive, Notice::Alive]
        );
        assert_eq!(
            *t.reports.lock().unwrap(),
            [
                WatchdogReport::Unheard {
                    notice: Notice::Alive,
                    detail: "Connection refused".to_owned()
                },
                WatchdogReport::HeardAgain {
                    notice: Notice::Alive
                },
            ]
        );
    }

    /// A manager that keeps no watchdog is told the daemon is ready, and
    /// nothing more.
    #[tokio::test]
    async fn a_manager_without_a_watchdog_is_told_ready_alone() {
        let t = telling(None);
        t.pulse.passed();
        let mut running = std::pin::pin!(t.use_case.run());
        assert!(futures::poll!(running.as_mut()).is_ready());
        assert_eq!(t.notices.heard(), [Notice::Ready]);
    }

    /// A manager whose watchdog is short is fed within it.
    #[tokio::test]
    async fn a_short_watchdog_is_fed_twice_within_it() {
        let t = telling(Some(secs(4)));
        t.pulse.passed();
        let mut running = std::pin::pin!(t.use_case.run());
        assert!(futures::poll!(running.as_mut()).is_pending());
        t.clock.advance(secs(2));
        assert!(futures::poll!(running.as_mut()).is_pending());
        assert_eq!(
            t.notices.heard(),
            [Notice::Ready, Notice::Alive, Notice::Alive]
        );
    }
}
