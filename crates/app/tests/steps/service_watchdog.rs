//! Steps for `features/execution/service_watchdog.feature`: the daemon
//! telling its service manager it is ready and feeding its watchdog from
//! the scheduler's pulse (§16, decisions 196 and 201). The use case runs on
//! a clock of its own, moved a second at a time; the scheduler is the pulse
//! marked every 30 seconds while it passes; the manager is a fake that
//! keeps what it heard, and the steps note when, and restart the daemon as
//! systemd would once its watchdog goes unfed.

use std::pin::Pin;
use std::sync::Arc;

use app::fakes::{FakeClock, FakeServiceNotices};
use app::ports::{Clock as _, Notice};
use app::pulse::Pulse;
use app::watchdog::TellServiceManager;
use cucumber::{given, then, when};
use domain::{SignedDuration, Timestamp};

use super::Agent;

type Telling = Pin<Box<dyn Future<Output = ()> + Send>>;

/// The daemon under its service manager, once a scenario starts it.
#[derive(Default)]
pub(super) struct ServiceWatchdogWorld {
    running: Option<Running>,
}

struct Running {
    clock: Arc<FakeClock>,
    pulse: Arc<Pulse>,
    manager: Arc<FakeServiceNotices>,
    watchdog: Option<SignedDuration>,
    /// The use case, polled after each second.
    telling: Option<Telling>,
    /// When the scheduler started passing, while it passes.
    passing_since: Option<SignedDuration>,
    /// When the scheduler last passed.
    last_pass: Option<SignedDuration>,
    /// How many notices the manager had heard at the last look.
    seen: usize,
    /// When the manager heard the daemon was ready.
    ready_at: Option<SignedDuration>,
    /// When the manager heard each feed.
    fed: Vec<SignedDuration>,
    /// When the manager restarted the daemon.
    restarted_at: Option<SignedDuration>,
}

impl Running {
    fn now(&self) -> SignedDuration {
        self.clock.monotonic()
    }

    /// Polls the use case, then notes what the manager heard since and
    /// whether it restarted the daemon.
    async fn look(&mut self) {
        if let Some(telling) = self.telling.as_mut()
            && futures::poll!(telling.as_mut()).is_ready()
        {
            self.telling = None;
        }
        let now = self.now();
        let heard = self.manager.heard();
        for notice in heard.get(self.seen..).unwrap_or_default() {
            match notice {
                Notice::Ready => self.ready_at = Some(now),
                Notice::Alive => self.fed.push(now),
            }
        }
        self.seen = heard.len();
        if let (Some(watchdog), Some(ready_at), None) =
            (self.watchdog, self.ready_at, self.restarted_at)
        {
            let last = self.fed.last().copied().unwrap_or(ready_at).max(ready_at);
            if now - last > watchdog {
                self.restarted_at = Some(now);
            }
        }
    }

    /// One second on the daemon's clock: the scheduler passes when it is
    /// due, then the clock moves on.
    async fn second(&mut self) {
        if let Some(since) = self.passing_since {
            let now = self.now();
            if (now - since).as_secs() % 30 == 0 {
                self.pulse.passed();
                self.last_pass = Some(now);
            }
        }
        self.clock.advance(SignedDuration::from_secs(1));
        self.look().await;
    }
}

fn running(agent: &mut Agent) -> &mut Running {
    agent
        .service_watchdog
        .running
        .as_mut()
        .expect("the daemon runs under a service manager")
}

async fn start(agent: &mut Agent, watchdog: Option<SignedDuration>) {
    let clock = Arc::new(FakeClock::new(
        Timestamp::from_second(1_800_000_000).unwrap(),
    ));
    let pulse = Arc::new(Pulse::new(clock.clone()));
    let manager = Arc::new(FakeServiceNotices::new(watchdog));
    let use_case = TellServiceManager {
        clock: clock.clone(),
        pulse: Arc::clone(&pulse),
        notices: manager.clone(),
        reports: Arc::new(|_| {}),
    };
    let mut running = Running {
        clock,
        pulse,
        manager,
        watchdog,
        telling: Some(Box::pin(async move { use_case.run().await })),
        passing_since: None,
        last_pass: None,
        seen: 0,
        ready_at: None,
        fed: Vec::new(),
        restarted_at: None,
    };
    running.look().await;
    agent.service_watchdog.running = Some(running);
}

#[given(expr = "the daemon runs under a service manager with a {int}-second watchdog")]
async fn under_a_watchdog(agent: &mut Agent, seconds: i64) {
    start(agent, Some(SignedDuration::from_secs(seconds))).await;
}

#[given("the daemon runs under a service manager that keeps no watchdog")]
async fn under_no_watchdog(agent: &mut Agent) {
    start(agent, None).await;
}

#[given("the daemon's scheduler hasn't passed yet")]
fn not_passed(agent: &mut Agent) {
    assert_eq!(running(agent).last_pass, None);
}

#[given("the daemon's scheduler passes every 30 seconds")]
#[when("the daemon's scheduler passes every 30 seconds")]
fn passes(agent: &mut Agent) {
    let running = running(agent);
    running.passing_since = Some(running.now());
}

#[when("the daemon's scheduler stops passing")]
fn stops_passing(agent: &mut Agent) {
    running(agent).passing_since = None;
}

#[given("the service manager can't be reached")]
fn unreachable(agent: &mut Agent) {
    running(agent).manager.go_away();
}

#[when("the service manager can be reached again")]
fn reachable(agent: &mut Agent) {
    running(agent).manager.come_back();
}

#[given(regex = r"^(\d+) (?:more )?(second|minute)s? pass(?:es)? on the daemon's clock$")]
#[when(regex = r"^(\d+) (?:more )?(second|minute)s? pass(?:es)? on the daemon's clock$")]
async fn time_passes(agent: &mut Agent, count: i64, unit: String) {
    let seconds = if unit == "minute" { count * 60 } else { count };
    let running = running(agent);
    for _ in 0..seconds {
        running.second().await;
    }
}

#[then("the service manager hasn't heard that the daemon is ready")]
fn not_ready(agent: &mut Agent) {
    assert_eq!(running(agent).ready_at, None);
}

#[then("the service manager has heard that the daemon is ready")]
fn ready(agent: &mut Agent) {
    assert!(running(agent).ready_at.is_some());
}

#[then("the watchdog was fed as the daemon said it is ready")]
fn fed_at_ready(agent: &mut Agent) {
    let running = running(agent);
    let ready_at = running.ready_at.expect("the daemon said it is ready");
    assert_eq!(running.fed.first(), Some(&ready_at));
}

#[then("the service manager hasn't restarted the daemon")]
fn not_restarted(agent: &mut Agent) {
    assert_eq!(running(agent).restarted_at, None);
}

#[then(expr = "the watchdog never went more than {int} seconds unfed")]
fn never_unfed(agent: &mut Agent, seconds: i64) {
    let running = running(agent);
    let mut feeds = running.fed.clone();
    feeds.push(running.now());
    let longest = feeds
        .windows(2)
        .map(|pair| match pair {
            [earlier, later] => *later - *earlier,
            _ => SignedDuration::ZERO,
        })
        .max()
        .expect("the watchdog was fed");
    assert!(
        longest <= SignedDuration::from_secs(seconds),
        "unfed for {longest:?}"
    );
}

fn since_last_pass(running: &Running, at: SignedDuration) -> SignedDuration {
    at - running.last_pass.expect("the scheduler passed")
}

#[then("the watchdog was last fed within 5 minutes and 30 seconds of the scheduler's last pass")]
fn last_fed(agent: &mut Agent) {
    let running = running(agent);
    let last = since_last_pass(running, *running.fed.last().expect("the watchdog was fed"));
    // The last feed of a fresh pulse, one feed or less before it went stale.
    assert!(
        last <= SignedDuration::from_secs(330) && last > SignedDuration::from_secs(315),
        "fed last {last:?} after the last pass"
    );
}

#[then(
    expr = "the service manager restarted the daemon within {int} minutes of the scheduler's last pass"
)]
fn restarted_within(agent: &mut Agent, minutes: i64) {
    let running = running(agent);
    let restarted = running
        .restarted_at
        .expect("the manager restarted the daemon");
    let after = since_last_pass(running, restarted);
    assert!(
        after <= SignedDuration::from_mins(minutes),
        "restarted {after:?} after the last pass"
    );
}

#[then("the service manager heard nothing else")]
fn nothing_else(agent: &mut Agent) {
    let running = running(agent);
    assert_eq!(running.manager.heard(), [Notice::Ready]);
    assert!(
        running.telling.is_none(),
        "the daemon still tells its manager"
    );
}
