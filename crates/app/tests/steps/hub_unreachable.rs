//! Steps for `features/fleet/hub_unreachable_alerts.feature`: an approved
//! machine's sync loop telling its own notification rules when it hasn't
//! reached its hub for 15 minutes, and when it reaches it again after that
//! alert (technical design §7.2, §11; §16, decision 199). The loop runs on
//! the agent's own clock, which `N minutes pass on the agent's clock` moves
//! from one of its waits to the next.

use app::ports::{Clock as _, Notification};
use cucumber::{given, then, when};
use domain::SignedDuration;
use domain::notifications::{ChannelKind, Ping};

use super::Agent;
use super::offline_alerts::Alerting;
use super::staying_connected::online;
use super::sync_replay::{WAKES, first};

/// What the agent's own rules were sent, in order.
fn sent(agent: &Agent) -> Vec<Notification> {
    agent
        .pairing
        .own_alerts
        .as_ref()
        .expect("the agent has a notification rule")
        .sent()
}

/// The agent's clock now.
fn agent_now(agent: &mut Agent) -> domain::Timestamp {
    first(agent)
        .running
        .as_ref()
        .expect("the agent keeps syncing")
        .clock
        .now()
}

#[given(
    regex = r#"^the agent has a rule that sends "([^"]+)" to the (webhook|healthchecks) channel "([^"]+)"$"#
)]
async fn agent_rule(agent: &mut Agent, events: String, kind: String, channel: String) {
    let kind = if kind == "webhook" {
        ChannelKind::Webhook
    } else {
        ChannelKind::Healthchecks
    };
    agent.pairing.own_alerts = Some(Alerting::new(&events, &channel, kind).await);
}

/// The agent reached its hub, which holds it pending: it shows on no
/// dashboard.
#[given("the hub holds the agent pending")]
async fn held_pending(agent: &mut Agent) {
    assert!(
        !first(agent).connector.routes().is_empty(),
        "never connected"
    );
    let id = agent.pairing.first().agent_id;
    let machines = agent.pairing.hub().pairing.machines().await.unwrap();
    assert!(
        machines.iter().all(|machine| machine.record.agent_id != id),
        "the agent is approved"
    );
}

/// The hub stops answering, and its open links drop, as a hub that went
/// down or a network that went away.
#[when("the agent's hub goes down")]
async fn hub_goes_down(agent: &mut Agent) {
    let connector = &first(agent).connector;
    connector.set_down(true);
    connector.drop_links().await;
}

#[when("the agent's hub comes back")]
fn hub_comes_back(agent: &mut Agent) {
    first(agent).connector.set_down(false);
}

/// The agent's loop moves from one of its waits to the next until the hub
/// shows it online, however long its retries wait.
#[when("the agent reaches its hub again")]
async fn reaches_again(agent: &mut Agent) {
    for _ in 0..WAKES {
        if online(agent).await {
            return;
        }
        let running = first(agent)
            .running
            .as_ref()
            .expect("the agent keeps syncing");
        assert!(running.wake().await, "the agent's loop stopped");
        running.settle().await;
    }
    panic!("the agent never reached its hub");
}

/// The agent's clock moves on exactly `minutes` minutes, waking the loop
/// at each of its waits that ends by then, so an alert due at a minute is
/// sent at that minute and none later is.
#[given(regex = r"^(\d+) (?:more )?minutes? (?:go|goes) by on the agent's clock$")]
#[when(regex = r"^(\d+) (?:more )?minutes? (?:go|goes) by on the agent's clock$")]
async fn minutes_go_by(agent: &mut Agent, minutes: i64) {
    let running = first(agent)
        .running
        .as_ref()
        .expect("the agent keeps syncing");
    let until = running.clock.monotonic() + SignedDuration::from_mins(minutes);
    loop {
        running.settle().await;
        let left = until - running.clock.monotonic();
        match running.clock.until_next_sleeper() {
            Some(next) if next <= left => running.clock.advance(next),
            _ => {
                running.clock.advance(left);
                running.settle().await;
                return;
            }
        }
    }
}

#[then("the agent's rules were sent nothing")]
fn sent_nothing(agent: &mut Agent) {
    let sent = sent(agent);
    assert!(sent.is_empty(), "{sent:?}");
}

#[then(regex = r#"^the agent's rules were sent "([^"]+)" for "([^"]+)", since (\d+) minutes ago$"#)]
fn sent_unreachable(agent: &mut Agent, event: String, hostname: String, minutes: i64) {
    let sent = sent(agent);
    let [notification] = sent.as_slice() else {
        panic!("one notification: {sent:?}");
    };
    let since = agent_now(agent)
        .checked_sub(SignedDuration::from_mins(minutes))
        .unwrap();
    assert_eq!(notification.event.kind.name(), event);
    assert_eq!(
        notification
            .event
            .machine
            .as_ref()
            .map(|machine| machine.as_str()),
        Some(hostname.as_str())
    );
    assert_eq!(notification.event.at, since);
}

#[then(regex = r#"^the agent's rules were sent only "([^"]+)"$"#)]
fn sent_only(agent: &mut Agent, event: String) {
    let sent = sent(agent);
    let kinds: Vec<&str> = sent.iter().map(|sent| sent.event.kind.name()).collect();
    assert_eq!(kinds, [event.as_str()]);
}

#[then(regex = r#"^the agent's rules were sent "([^"]+)", then "([^"]+)" for "([^"]+)", now$"#)]
fn sent_unreachable_then_reachable(
    agent: &mut Agent,
    unreachable: String,
    reachable: String,
    hostname: String,
) {
    let sent = sent(agent);
    let kinds: Vec<&str> = sent.iter().map(|sent| sent.event.kind.name()).collect();
    assert_eq!(kinds, [unreachable.as_str(), reachable.as_str()]);
    let back = &sent
        .get(1)
        .expect("the two kinds were just checked, so a second event was sent")
        .event;
    assert_eq!(
        back.machine.as_ref().map(|machine| machine.as_str()),
        Some(hostname.as_str())
    );
    assert_eq!(back.at, agent_now(agent));
}

#[then(
    regex = r#"^the agent's rules pinged "(start|success|fail)" and then "(start|success|fail)"$"#
)]
fn pinged(agent: &mut Agent, first_ping: String, second_ping: String) {
    let ping = |name: &str| match name {
        "start" => Ping::Start,
        "success" => Ping::Success,
        _ => Ping::Fail,
    };
    let pings: Vec<Ping> = sent(agent)
        .iter()
        .map(|notification| notification.event.kind.ping())
        .collect();
    assert_eq!(pings, [ping(&first_ping), ping(&second_ping)]);
}
