//! Steps for `features/fleet/waiting_for_approval.feature`: a machine its
//! hub holds pending asks it again every 5 seconds for 15 minutes after a
//! token paired it, then backs off as before (technical design §7.2;
//! #1665). The machine pairs at [`paired_at`](super::paired_at) on its own
//! clock, and its sync loop runs on a clock of its own, started then or
//! later, which the steps move from one of the loop's waits to the next,
//! noting the time since the pairing of each connection the loop makes.

use app::ports::Clock as _;
use cucumber::{given, then, when};
use domain::SignedDuration;

use super::sync_replay::{WAKES, first, start_syncing};
use super::{Agent, paired_at};

/// When, since it paired, the first agent asked its hub.
#[derive(Default)]
pub(super) struct Waiting {
    /// How long after the pairing the agent's sync loop started.
    started: SignedDuration,
    /// The time since the pairing of each connection the loop made, in
    /// order.
    asks: Vec<SignedDuration>,
}

/// The time since the pairing on the agent's loop's clock.
fn since_paired(agent: &mut Agent) -> SignedDuration {
    let started = agent.pairing.waiting.started;
    let running = first(agent)
        .running
        .as_ref()
        .expect("the agent keeps syncing");
    started + running.clock.monotonic()
}

/// Notes each connection the loop made since the last note, at the time
/// it made it, once the loop waits again.
async fn note_asks(agent: &mut Agent) {
    first(agent)
        .running
        .as_ref()
        .expect("the agent keeps syncing")
        .settle()
        .await;
    let made = first(agent).connector.routes().len();
    let at = since_paired(agent);
    let asks = &mut agent.pairing.waiting.asks;
    while asks.len() < made {
        asks.push(at);
    }
}

/// Whether the hub shows the first agent online, as its dashboard does,
/// which shows only approved machines.
async fn online(agent: &mut Agent) -> bool {
    let id = agent.pairing.first().agent_id;
    let machines = agent.pairing.hub().pairing.machines().await.unwrap();
    machines
        .iter()
        .find(|machine| machine.record.agent_id == id)
        .is_some_and(|machine| machine.online)
}

fn minutes(text: &str) -> SignedDuration {
    match text {
        "a minute" => SignedDuration::from_mins(1),
        "an hour" => SignedDuration::from_hours(1),
        _ => {
            let count = text.strip_suffix(" minutes").expect("minutes");
            SignedDuration::from_mins(count.parse().unwrap())
        }
    }
}

#[when(regex = r"^the agent's daemon starts (\d+) minutes after it paired$")]
async fn starts_later(agent: &mut Agent, after: i64) {
    let started = SignedDuration::from_mins(after);
    agent.pairing.waiting.started = started;
    start_syncing(agent, paired_at().checked_add(started).unwrap());
}

#[given(
    regex = r"^the agent waited for approval until (a minute|an hour|\d+ minutes) after it paired$"
)]
#[when(
    regex = r"^the agent waits for approval until (a minute|an hour|\d+ minutes) after it paired$"
)]
async fn waits_until(agent: &mut Agent, until: String) {
    let until = minutes(&until);
    note_asks(agent).await;
    while since_paired(agent) < until {
        let running = first(agent)
            .running
            .as_ref()
            .expect("the agent keeps syncing");
        assert!(running.wake().await, "the agent's loop stopped");
        note_asks(agent).await;
    }
    assert!(!online(agent).await, "the agent waits for approval");
}

#[then("within 10 seconds the agent holds its connection to the hub as approved")]
async fn approved_within(agent: &mut Agent) {
    let approved = since_paired(agent);
    for _ in 0..WAKES {
        if online(agent).await {
            let took = since_paired(agent) - approved;
            assert!(took <= SignedDuration::from_secs(10), "{took:?}");
            return;
        }
        let running = first(agent)
            .running
            .as_ref()
            .expect("the agent keeps syncing");
        assert!(running.wake().await, "the agent's loop stopped");
        running.settle().await;
    }
    panic!("the agent never came online");
}

#[then("the agent asked its hub every 5 seconds until 15 minutes after it paired")]
async fn every_five_seconds(agent: &mut Agent) {
    let asks = &agent.pairing.waiting.asks;
    let fresh = SignedDuration::from_mins(15);
    assert!(asks.first().is_some_and(|first| *first < fresh), "{asks:?}");
    for (earlier, later) in asks.iter().zip(asks.iter().skip(1)) {
        if *earlier < fresh {
            assert_eq!(*later - *earlier, SignedDuration::from_secs(5), "{asks:?}");
        }
    }
}

#[then("the agent asked its hub 15 minutes after it paired, and next 10 seconds later")]
async fn then_ten_seconds(agent: &mut Agent) {
    let asks = &agent.pairing.waiting.asks;
    let fresh = SignedDuration::from_mins(15);
    let at = asks
        .iter()
        .position(|ask| *ask == fresh)
        .unwrap_or_else(|| panic!("no ask at 15 minutes: {asks:?}"));
    assert_eq!(
        asks.get(at + 1).map(|next| *next - fresh),
        Some(SignedDuration::from_secs(10)),
        "{asks:?}"
    );
}

#[then(regex = r"^the agent's last (\d+) asks of its hub came (5 seconds|5 minutes) apart$")]
async fn last_asks_apart(agent: &mut Agent, count: usize, apart: String) {
    let apart = if apart == "5 seconds" {
        SignedDuration::from_secs(5)
    } else {
        SignedDuration::from_mins(5)
    };
    let asks = &agent.pairing.waiting.asks;
    let last = asks.get(asks.len() - count..).expect("that many asks");
    for (earlier, later) in last.iter().zip(last.iter().skip(1)) {
        assert_eq!(*later - *earlier, apart, "{asks:?}");
    }
}

#[then(
    regex = r"^the agent asked its hub (\d+) seconds after it paired, then ([\d, and]+) seconds apart$"
)]
async fn asked_then_apart(agent: &mut Agent, at: i64, apart: String) {
    let asks = &agent.pairing.waiting.asks;
    let at = SignedDuration::from_secs(at);
    let from = asks
        .iter()
        .position(|ask| *ask == at)
        .unwrap_or_else(|| panic!("no ask at {at:?}: {asks:?}"));
    let expected: Vec<SignedDuration> = apart
        .split([',', ' '])
        .filter(|word| !word.is_empty() && *word != "and")
        .map(|seconds| SignedDuration::from_secs(seconds.parse().unwrap()))
        .collect();
    let after = asks.get(from..).expect("the asks from then");
    let waits: Vec<SignedDuration> = after
        .iter()
        .zip(after.iter().skip(1))
        .map(|(earlier, later)| *later - *earlier)
        .take(expected.len())
        .collect();
    assert_eq!(waits, expected, "{asks:?}");
}
