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

#[given("the hub maintains the same repository")]
async fn hub_maintains(agent: &mut Agent) {
    let notifications = agent.notifications.notifications.take();
    let dir = testkit::daemon::config_dir(&hub_root(agent));
    save_daemon_config_in(agent, &dir, None).await;
    agent.notifications.notifications = notifications;
}

/// The hostname the hub names itself by, as a refusal names it: this
/// computer's, as the scenario's hub runs here, cut to
/// [`domain::maintenance::MAX_HELD_BY_BYTES`] as every refusal is (a CI
/// runner's hostname can be longer).
fn hub_hostname() -> String {
    let name = platform::hostname();
    domain::fleet::Hostname::parse(&name).map_or(name, |hostname| {
        hostname
            .cut_to(domain::maintenance::MAX_HELD_BY_BYTES)
            .as_str()
            .to_owned()
    })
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

#[then(
    expr = "the webhook is told {string} once, for the repository {string}, naming the hub by its hostname"
)]
async fn told_once(agent: &mut Agent, event: String, repository: String) {
    let holder = hub_hostname();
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

#[then(expr = "the machine soon lists {string} as paused because the hub maintains it")]
async fn lists_refused(agent: &mut Agent, repository: String) {
    let holder = hub_hostname();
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
