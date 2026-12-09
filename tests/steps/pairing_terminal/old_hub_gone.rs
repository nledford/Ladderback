//! `ladderback old-hub-gone` at the machine: the person says the hub it
//! left is gone, which ends the hold after leaving at once, and the daemon
//! says so in its log as it starts (`features/fleet/old_hub_gone.feature`;
//! §16, decision 213; #2078).

use std::time::{Duration, Instant};

use cucumber::{given, then, when};

use super::leaving::unpairs;
use super::{hub_key_printed, on_machine, said};
use crate::operations_steps::exchange_at;
use crate::{Agent, blocking};

/// How long the machine's daemon may take to list its repositories on a
/// loaded runner.
const WITHIN: Duration = Duration::from_secs(30);

/// What the machine says of the hold it ended: when it would have run
/// until.
const WOULD_HAVE: &str = "would have run until";

/// What the daemon logs at each start while the statement stands.
const LOGGED: &str = "said the hub it left is gone";

#[given("the person unpaired the machine from its terminal with --yes")]
async fn unpaired(agent: &mut Agent) {
    unpairs(agent).await;
    let said = said(agent);
    assert!(said.success, "{said:?}");
}

#[when("the person says at the machine's terminal that its old hub is gone, with --yes")]
async fn says_gone(agent: &mut Agent) {
    let said = on_machine(agent, &["old-hub-gone", "--yes"], None).await;
    agent.pairing_terminal.said = Some(said);
}

#[then(
    "the terminal says the hold ended, naming the hub's key fingerprint and when the hold would have ended"
)]
fn says_ended(agent: &mut Agent) {
    let fingerprint = hub_key_printed(agent);
    let said = said(agent);
    assert!(said.success, "{said:?}");
    for expected in [fingerprint.as_str(), WOULD_HAVE] {
        assert!(said.stderr.contains(expected), "{expected}: {said:?}");
    }
}

#[then("the terminal refuses to end the hold while the machine's daemon runs")]
fn refuses_while_running(agent: &mut Agent) {
    let said = said(agent);
    assert!(!said.success, "{said:?}");
    for expected in ["daemon is running", "Nothing changed"] {
        assert!(said.stderr.contains(expected), "{expected}: {said:?}");
    }
}

#[then(expr = "the machine lists {string} as maintained here")]
async fn lists_maintained(agent: &mut Agent, repository: String) {
    let address = agent
        .pairing_terminal
        .machine_address
        .expect("the machine's daemon serves");
    let deadline = Instant::now() + WITHIN;
    loop {
        let (status, body) =
            blocking(move || exchange_at(address, "GET", "/api/v1/repositories", "")).await;
        assert_eq!(status, 200, "{body}");
        let list: serde_json::Value = serde_json::from_str(&body).expect("the list is JSON");
        let row = list["repositories"]
            .as_array()
            .and_then(|rows| rows.iter().find(|row| row["alias"] == repository.as_str()))
            .cloned()
            .unwrap_or_default();
        // A machine that stands alone says nothing of where it stands.
        if row["maintained-here"] == true && row.get("maintenance-standing").is_none() {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "not maintained here within {WITHIN:?}: {body}"
        );
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}

#[then("the daemon's log says its person said the hub it left is gone")]
async fn log_says_gone(agent: &mut Agent) {
    let path = agent
        .pairing_terminal
        .machine_log
        .clone()
        .expect("the machine's daemon started");
    let fingerprint = hub_key_printed(agent);
    let deadline = Instant::now() + WITHIN;
    loop {
        let read = path.clone();
        let log = blocking(move || std::fs::read_to_string(read).unwrap_or_default()).await;
        if log.contains(LOGGED) {
            let line = log
                .lines()
                .find(|line| line.contains(LOGGED))
                .unwrap_or_default();
            assert!(line.contains(&fingerprint), "{fingerprint}: {line}");
            return;
        }
        assert!(
            Instant::now() < deadline,
            "the log doesn't say {LOGGED:?} within {WITHIN:?}:\n{log}"
        );
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}
