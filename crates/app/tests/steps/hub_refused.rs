//! Steps for `features/fleet/hub_refused_alerts.feature` (#2031): an
//! approved machine's sync loop telling its own notification rules once
//! for a streak of sessions its pinned hub refused for its build, and again
//! only after a handshake passes.

use cucumber::{then, when};

use super::Agent;
use super::sync_replay::first;

/// From now on the hub can't read the agent's proof, its second frame, as
/// a hub of another build can't, and the open links drop.
#[when("the agent's hub starts refusing its build")]
async fn hub_refuses_build(agent: &mut Agent) {
    let connector = &first(agent).connector;
    connector.misread_from(2);
    connector.drop_links().await;
}

#[when("the agent's hub reads its build again")]
fn hub_reads_build(agent: &mut Agent) {
    first(agent).connector.misread_from(0);
}

#[then(regex = r#"^the agent's rules were sent, in order, "([^"]+)"$"#)]
fn sent_in_order(agent: &mut Agent, events: String) {
    let sent = agent
        .pairing
        .own_alerts
        .as_ref()
        .expect("the agent has a notification rule")
        .sent();
    let kinds: Vec<&str> = sent.iter().map(|sent| sent.event.kind.name()).collect();
    let expected: Vec<&str> = events.split(", ").collect();
    assert_eq!(kinds, expected, "{sent:?}");
}
