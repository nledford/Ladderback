//! Steps for `features/fleet/hub_unreachable_alerts.feature`: an approved
//! machine's sync loop telling its own notification rules when it hasn't
//! reached its hub for 15 minutes, and when it reaches it again after that
//! alert (technical design §7.2, §11; §16, decision 199). The loop runs on
//! the agent's own clock, which `N minutes pass on the agent's clock` moves
//! from one of its waits to the next.

use std::sync::Arc;

use app::fakes::{
    FakeClock, FakeSecrets, InMemoryConfigStore, InMemoryDriveFlush, InMemoryLeaseCache,
    InMemoryOperationStore, ListingEngine, SeededRandom,
};
use app::leases::MaintenanceLeases;
use app::others_snapshots::{ListingsDue, NoteListings, OthersSnapshots};
use app::ports::{Clock as _, ConfigStore as _, Notification};
use app::secrets::ResolveRepository;
use app::snapshots::ListSnapshots;
use app::sync::SyncWithHub;
use cucumber::{given, then, when};
use domain::SignedDuration;
use domain::notifications::{ChannelKind, Ping};

use super::held_prunes;
use super::offline_alerts::Alerting;
use super::staying_connected::online;
use super::sync_replay::{WAKES, first};
use super::{Agent, Machine};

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
pub(super) async fn minutes_go_by(agent: &mut Agent, minutes: i64) {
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

#[then(regex = r#"^the agent's rules pinged only "(start|success|fail)"$"#)]
fn pinged_only(agent: &mut Agent, only: String) {
    let pings: Vec<Ping> = sent(agent)
        .iter()
        .map(|notification| notification.event.kind.ping())
        .collect();
    let expected = match only.as_str() {
        "start" => Ping::Start,
        "success" => Ping::Success,
        _ => Ping::Fail,
    };
    assert_eq!(pings, [expected]);
}

/// `sync`, of `machine` on `clock`, listing the repositories its
/// configuration asks it to maintain before each session, each listing
/// taking `long`, and asking for their leases after.
pub(super) fn listing(
    sync: SyncWithHub,
    machine: &Machine,
    clock: &Arc<FakeClock>,
    long: SignedDuration,
) -> SyncWithHub {
    let configs = Arc::new(InMemoryConfigStore::new());
    futures::executor::block_on(configs.save(&held_prunes::config()))
        .expect("the configuration saves");
    let operations = Arc::new(InMemoryOperationStore::default());
    let engine = Arc::new(ListingEngine::default());
    engine.takes(clock.clone(), long);
    let seen = Arc::new(OthersSnapshots::default());
    let listing = ListSnapshots::new(
        Arc::new(NoteListings::new(
            engine,
            Arc::clone(&seen),
            machine.agent_id,
            clock.clone(),
        )),
        clock.clone(),
        ResolveRepository::new(Arc::new(FakeSecrets::default())),
        Arc::default(),
    );
    let listings = ListingsDue::new(
        configs.clone(),
        operations.clone(),
        Arc::clone(&seen),
        listing,
        Arc::new(SeededRandom::new(1)),
        machine.agent_id,
        clock.clone(),
    );
    sync.with_leases(
        configs,
        Arc::new(MaintenanceLeases::new(
            machine.identity.clone(),
            Arc::new(InMemoryLeaseCache::default()),
            clock.clone(),
        )),
        operations,
        seen,
        Arc::new(InMemoryDriveFlush::default()),
    )
    .with_listings(Arc::new(listings))
}

#[given(regex = r"^the agent's listings each take (\d+) minutes$")]
fn listings_take(agent: &mut Agent, minutes: i64) {
    agent.pairing.listing_takes = Some(SignedDuration::from_mins(minutes));
}

/// The hub's handshakes still hold, but each heartbeat ends its link
/// unanswered, as a hub whose heartbeat path fails.
#[when("the agent's hub takes its handshakes but never answers its heartbeats")]
async fn heartbeats_fail(agent: &mut Agent) {
    let connector = &first(agent).connector;
    connector.fail_heartbeats();
    connector.drop_links().await;
}

/// The hub holds the approved agent pending again, as a hub restored
/// from a copy taken before its approval, and its open links drop.
#[when("the hub holds the agent pending again")]
async fn pending_again(agent: &mut Agent) {
    let id = agent.pairing.first().agent_id;
    let hub = agent.pairing.hub();
    hub.registry.hold_pending(id, hub.clock.now());
    first(agent).connector.drop_links().await;
}

#[when(
    regex = r#"^the agent's rule is changed to send "([^"]+)" to the webhook channel "([^"]+)"$"#
)]
async fn own_rule_changed(agent: &mut Agent, events: String, channel: String) {
    agent
        .pairing
        .own_alerts
        .as_ref()
        .expect("the agent has a notification rule")
        .send_only(&events, &channel)
        .await;
}

/// The agent's loop moves from one of its waits to the next until the hub
/// shows it online, which it must within `seconds` on its clock.
#[then(regex = r"^the agent reaches its hub again within (\d+) seconds$")]
async fn reaches_within(agent: &mut Agent, seconds: i64) {
    let from = first(agent)
        .running
        .as_ref()
        .expect("the agent keeps syncing")
        .clock
        .monotonic();
    reaches_again(agent).await;
    let after = first(agent)
        .running
        .as_ref()
        .expect("the agent keeps syncing")
        .clock
        .monotonic()
        - from;
    assert!(after <= SignedDuration::from_secs(seconds), "{after:?}");
}
