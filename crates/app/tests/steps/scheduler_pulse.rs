//! Steps for `features/fleet/scheduler_pulse.feature`: a machine's sync
//! loop holding its hub connection only while its scheduler's pulse is
//! fresh (technical design §5, §7.2; §16, decision 196). The scheduler is
//! a task on the agent's own clock that marks the pulse every 30 seconds,
//! as the scheduler's loop does at least that often; stopping it is a
//! scheduler that hung.

use std::sync::Arc;
use std::time::Duration;

use app::fakes::FakeClock;
use app::ports::Clock as _;
use app::pulse::Pulse;
use cucumber::{given, then, when};
use domain::SignedDuration;
use tokio::sync::Notify;

use super::Agent;
use super::staying_connected::online;
use super::sync_replay::{WAKES, first};

/// How long a step waits, at most, for the scheduler's task, which goes on
/// on another of the runtime's threads, to pass.
const IN_TIME: Duration = Duration::from_secs(5);

/// The first agent's scheduler pulse, when a scenario gives it one.
#[derive(Default)]
pub(super) struct PulseWorld {
    /// Whether the scheduler passes once the sync starts; none for a sync
    /// without a pulse.
    passing: Option<bool>,
    /// The pulse, once the sync started with it.
    pulse: Option<Arc<Pulse>>,
    /// The clock the pulse is marked on: the agent's.
    clock: Option<Arc<FakeClock>>,
    /// The scheduler marking the pulse, while it passes.
    scheduler: Option<tokio::task::JoinHandle<()>>,
    /// Told each time the scheduler passed.
    passed: Arc<Notify>,
}

impl Drop for PulseWorld {
    fn drop(&mut self) {
        if let Some(scheduler) = self.scheduler.take() {
            scheduler.abort();
        }
    }
}

impl PulseWorld {
    /// The pulse the first agent's sync starts with, on `clock`, its
    /// scheduler passing from now when the scenario says so; none when the
    /// scenario gives the sync no pulse.
    pub(super) fn starting(&mut self, clock: &Arc<FakeClock>) -> Option<Arc<Pulse>> {
        let passing = self.passing?;
        let pulse = Arc::new(Pulse::new(clock.clone()));
        self.pulse = Some(Arc::clone(&pulse));
        self.clock = Some(Arc::clone(clock));
        if passing {
            self.pass();
        }
        Some(pulse)
    }

    /// Starts the scheduler: it marks the pulse now and every 30 seconds.
    fn pass(&mut self) {
        let (Some(pulse), Some(clock)) = (self.pulse.clone(), self.clock.clone()) else {
            self.passing = Some(true);
            return;
        };
        let passed = Arc::clone(&self.passed);
        self.scheduler = Some(tokio::spawn(async move {
            loop {
                pulse.passed();
                passed.notify_one();
                clock.sleep(SignedDuration::from_secs(30)).await;
            }
        }));
    }
}

/// Once the sync started, the scheduler's first pass lands before the
/// step ends, as the scheduler's loop passes before the agent's clock
/// moves on. The scheduler's task runs on another of the runtime's
/// threads, so the step waits until the pulse is fresh, on real time: the
/// runtime's time isn't paused, and the agent's clock doesn't move here.
#[given("the agent's scheduler passes every 30 seconds")]
#[when("the agent's scheduler passes every 30 seconds")]
async fn scheduler_passes(agent: &mut Agent) {
    agent.pairing.pulse.pass();
    let Some(pulse) = agent.pairing.pulse.pulse.clone() else {
        return;
    };
    let passed = Arc::clone(&agent.pairing.pulse.passed);
    // `notify_one` keeps a pass that lands before the step waits.
    let fresh = async {
        while pulse.stale() {
            passed.notified().await;
        }
    };
    if tokio::time::timeout(IN_TIME, fresh).await.is_err() {
        panic!("the scheduler never passed");
    }
}

#[given("the agent's scheduler hasn't passed yet")]
fn scheduler_not_passed(agent: &mut Agent) {
    agent.pairing.pulse.passing = Some(false);
}

#[when("the agent's scheduler stops passing")]
fn scheduler_stops(agent: &mut Agent) {
    let scheduler = agent
        .pairing
        .pulse
        .scheduler
        .take()
        .expect("the scheduler passes");
    scheduler.abort();
}

/// How far the agent's own clock moved since its loop started.
fn agent_time(agent: &mut Agent) -> SignedDuration {
    first(agent)
        .running
        .as_ref()
        .expect("the agent keeps syncing")
        .clock
        .monotonic()
}

/// Waits until the agent's loop sleeps on its clock again, done with what
/// its last wake made due, beside the scheduler's own sleep while it
/// passes: without counting that, the next wake would move the clock to
/// the scheduler's next pass before the loop had slept.
async fn settle(agent: &mut Agent) {
    let sleepers = 1 + usize::from(agent.pairing.pulse.scheduler.is_some());
    let running = first(agent)
        .running
        .as_ref()
        .expect("the agent keeps syncing");
    for _ in 0..1_000 {
        if running.clock.sleepers() >= sleepers {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(1)).await;
    }
}

#[when(regex = r"^(\d+) (?:more )?minutes? pass(?:es)? on the agent's clock$")]
async fn minutes_pass(agent: &mut Agent, minutes: i64) {
    let until = agent_time(agent) + SignedDuration::from_mins(minutes);
    while agent_time(agent) < until {
        let running = first(agent)
            .running
            .as_ref()
            .expect("the agent keeps syncing");
        assert!(running.wake().await, "the agent's loop stopped");
        settle(agent).await;
    }
}

#[then("the agent never connected to its hub")]
fn never_connected(agent: &mut Agent) {
    assert_eq!(first(agent).connector.routes().len(), 0);
}

#[then("the agent connects to its hub within 2 seconds")]
async fn connects_within(agent: &mut Agent) {
    let (from, routes) = (agent_time(agent), first(agent).connector.routes().len());
    for _ in 0..WAKES {
        if first(agent).connector.routes().len() > routes && online(agent).await {
            let after = agent_time(agent) - from;
            assert!(after <= SignedDuration::from_secs(2), "{after:?}");
            return;
        }
        let running = first(agent)
            .running
            .as_ref()
            .expect("the agent keeps syncing");
        assert!(running.wake().await, "the agent's loop stopped");
        settle(agent).await;
    }
    panic!("the agent never connected");
}
