//! The `@e2e` scenario of `features/fleet/claim_rejected.feature`: a real
//! hub that holds its own lease on a repository refuses a real paired
//! machine's claim of it, and the machine tells its webhook once and lists
//! the repository as paused, naming the hub (§7.3; §16, decisions 207 and
//! 210).

use std::time::{Duration, Instant};

use cucumber::{given, then};

use super::hub_page::page_asks;
use super::{hub_root, machine_root};
use crate::events_steps::save_daemon_config_in;
use crate::operations_steps::exchange_at;
use crate::{Agent, blocking};

/// How long the machine's first sync and its webhook may take on a loaded
/// runner.
const WITHIN: Duration = Duration::from_secs(30);

#[given("the machine maintains the repository, and tells that rule")]
async fn machine_maintains(agent: &mut Agent) {
    let dir = testkit::daemon::config_dir(&machine_root(agent));
    save_daemon_config_in(agent, &dir, None).await;
}

#[given(expr = "the hub, named {string}, maintains the same repository")]
async fn hub_maintains(agent: &mut Agent, name: String) {
    let notifications = agent.notifications.notifications.take();
    let hostname = agent
        .backup
        .agent_hostname
        .replace(domain::planning::Hostname::parse(&name).expect("the scenario's hostname"));
    let dir = testkit::daemon::config_dir(&hub_root(agent));
    save_daemon_config_in(agent, &dir, None).await;
    agent.backup.agent_hostname = hostname;
    agent.notifications.notifications = notifications;
}

#[given("the hub checks the repository, which takes its lease")]
async fn hub_checks(agent: &mut Agent) {
    let (status, body) = page_asks(
        agent,
        "POST",
        "/api/v1/repositories/demo/maintenance",
        serde_json::json!({ "kind": "check" }).to_string(),
    )
    .await;
    assert_eq!(status, 202, "{body}");
}

#[then(expr = "the webhook is told {string} once, for the repository {string}, naming {string}")]
async fn told_once(agent: &mut Agent, event: String, repository: String, holder: String) {
    let deadline = Instant::now() + WITHIN;
    let bodies = loop {
        let bodies = crate::notifications_steps::received_bodies(agent);
        if !bodies.is_empty() {
            break bodies;
        }
        assert!(
            Instant::now() < deadline,
            "the webhook was told nothing within {WITHIN:?}"
        );
        tokio::time::sleep(Duration::from_millis(200)).await;
    };
    let [body] = bodies.as_slice() else {
        panic!("one notification: {bodies:?}");
    };
    let body: serde_json::Value = serde_json::from_str(body).expect("the webhook is posted JSON");
    assert_eq!(body["event"], event.as_str(), "{body}");
    assert_eq!(body["repository"], repository.as_str(), "{body}");
    assert_eq!(body["machine"], holder.as_str(), "{body}");
}

#[then(expr = "the machine soon lists {string} as paused because {string} maintains it")]
async fn lists_refused(agent: &mut Agent, repository: String, holder: String) {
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
        let standing = list["repositories"]
            .as_array()
            .and_then(|rows| rows.iter().find(|row| row["alias"] == repository.as_str()))
            .map(|row| row["maintenance-standing"].clone())
            .unwrap_or_default();
        if standing["reason"] == "refused" {
            assert_eq!(standing["state"], "paused", "{standing}");
            assert_eq!(standing["held-by"], holder.as_str(), "{standing}");
            return;
        }
        assert!(
            Instant::now() < deadline,
            "not refused within {WITHIN:?}: {body}"
        );
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}
