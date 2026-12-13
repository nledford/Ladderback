//! Steps for `features/fleet/refused_for_its_build.feature` (#2031): a
//! machine whose hub, once it proved itself, can't read the machine's
//! frames or sends one the machine can't read, and how `hub-status`,
//! `pair` and the machine's page say which side to upgrade.

use std::sync::Arc;

use api::{MachinePairingDto, MachineRefusedDto, MsgArg, OlderBuildDto};
use app::fakes::{FakeClock, Garbled, InMemoryOutbox, LoopbackHubConnector};
use app::pairing::{
    HeardFromHub, PairFailure, PairWithHub, PairingState, Refusal, Unconnected, Unpaired,
};
use app::sync::SyncWithHub;
use cucumber::{given, then, when};
use domain::fleet::{MachineVersion, OutboxEpoch};
use domain::{Timestamp, Uuid};

use super::{Agent, Hub, Machine};

/// The address a failure names, as `hub-status` passes the first it tried.
const ADDRESS: &str = "https://hub.example:9899";

#[given("a hub of a release from before builds were named")]
async fn hub_naming_no_build(agent: &mut Agent) {
    // A build that doesn't read as a version is named in no frame, as a
    // release from before builds were named names none.
    agent.pairing.hub = Some(Hub::running(1, "").await);
}

/// The first agent, now running Ladderback `version`, checks its link to
/// its hub, as `hub-status` does, through a connector `shaped` makes.
pub(super) async fn check_link(
    agent: &mut Agent,
    version: String,
    shaped: impl FnOnce(&LoopbackHubConnector),
) {
    let world = &mut agent.pairing;
    let machine = Machine {
        version,
        ..world.first().clone()
    };
    let connector = world.connector_to(world.hub());
    shaped(&connector);
    let outcome = machine
        .connecting(connector.clone())
        .connect(
            machine.agent_id,
            machine.hostname.clone(),
            machine.zone.clone(),
        )
        .await;
    world.record(outcome, connector).await;
    world.first = Some(machine);
}

#[when(
    expr = "the agent, running Ladderback {string}, checks its link to a hub that can't read its proof"
)]
async fn hub_cant_read_proof(agent: &mut Agent, version: String) {
    // The agent's second frame is its proof.
    check_link(agent, version, |connector| connector.misread_from(2)).await;
}

#[when(
    expr = "the agent, running Ladderback {string}, checks its link to its hub and can't read the hub's answer to its proof"
)]
async fn cant_read_hubs_answer(agent: &mut Agent, version: String) {
    // The hub's second answer is its answer to the proof.
    check_link(agent, version, |connector| {
        connector.garble_answers_from(2, Garbled::NotAFrame);
    })
    .await;
}

/// How `hub-status` says the first agent's last failed connection.
fn hub_status_said(agent: &Agent) -> Refusal {
    match agent.pairing.connect_failure().said(ADDRESS) {
        Unconnected::Refused(refusal) => refusal,
        other => panic!("said in words of its own: {other:?}"),
    }
}

/// Asserts `refusal` is `hub-version-mismatch`, naming `older` as the side
/// with the older release, the hub's build `hub`, none when it named none,
/// and the machine's `machine`.
pub(super) fn assert_upgrade(refusal: &Refusal, older: &str, hub: Option<&str>, machine: &str) {
    assert_eq!(
        serde_json::to_value(refusal.code).unwrap(),
        "hub-version-mismatch",
        "{refusal:?}"
    );
    let arg = |name: &str| {
        refusal
            .args
            .iter()
            .find(|(named, _)| *named == name)
            .map(|(_, value)| value.clone())
    };
    let text = |value: &str| MsgArg::Text(value.to_owned());
    assert_eq!(arg("older"), Some(text(older)), "{refusal:?}");
    assert_eq!(arg("hub"), hub.map(text), "{refusal:?}");
    assert_eq!(arg("machine"), Some(text(machine)), "{refusal:?}");
    assert_eq!(refusal.detail, None, "{refusal:?}");
}

#[then(
    expr = "the agent says to upgrade this machine to the hub's {string}, naming its own {string}"
)]
fn says_upgrade_machine(agent: &mut Agent, hub: String, machine: String) {
    assert_upgrade(&hub_status_said(agent), "machine", Some(&hub), &machine);
}

#[then(expr = "the agent says to upgrade the hub to its own {string}, naming the hub's {string}")]
fn says_upgrade_hub(agent: &mut Agent, machine: String, hub: String) {
    assert_upgrade(&hub_status_said(agent), "hub", Some(&hub), &machine);
}

#[then(
    expr = "the agent says to upgrade the hub to its own {string}, the hub having named no build"
)]
fn says_upgrade_unnamed_hub(agent: &mut Agent, machine: String) {
    assert_upgrade(&hub_status_said(agent), "unnamed-hub", None, &machine);
}

#[when(
    expr = "a machine running Ladderback {string} pairs with the token at a hub that can't read its pairing"
)]
async fn pairs_with_hub_that_cant_read(agent: &mut Agent, version: String) {
    let world = &mut agent.pairing;
    let machine = Machine {
        version,
        ..Machine::new(1, "laptop")
    };
    let connector = Arc::new(world.connector(world.hub()));
    // The agent's second frame is its pairing.
    connector.misread_from(2);
    let token = world.token.clone().expect("a token");
    let outcome = PairWithHub::new(machine.pairing(), connector.clone())
        .with_version(MachineVersion::parse(&machine.version).ok())
        .pair(
            token,
            machine.agent_id,
            machine.hostname.clone(),
            machine.zone.clone(),
        )
        .await;
    world.failure = Some(outcome.expect_err("the hub can't read the pairing"));
    world.connector = Some(connector);
    world.first = Some(machine);
}

/// How `pair` says the last pairing's failure.
fn pair_said(failure: &PairFailure) -> Refusal {
    match failure.said(ADDRESS) {
        Unpaired::Refused(refusal) => refusal,
        other => panic!("said in words of its own: {other:?}"),
    }
}

#[then(
    expr = "the pairing says to upgrade this machine to the hub's {string}, naming its own {string}"
)]
fn pairing_says_upgrade_machine(agent: &mut Agent, hub: String, machine: String) {
    let failure = agent.pairing.failure.as_ref().expect("a failed pairing");
    assert_upgrade(&pair_said(failure), "machine", Some(&hub), &machine);
}

/// The first agent's reports, refused for its build, and what they told
/// its page.
pub struct RefusedReports {
    sync: SyncWithHub,
    connector: Arc<LoopbackHubConnector>,
    heard: Arc<HeardFromHub>,
}

#[when(
    expr = "the agent's reports, running Ladderback {string}, connect to a hub that can't read its proof"
)]
async fn reports_refused(agent: &mut Agent, version: String) {
    let world = &mut agent.pairing;
    let machine = Machine {
        version,
        ..world.first().clone()
    };
    let connector = world.connector_to(world.hub());
    // The agent's second frame is its proof.
    connector.misread_from(2);
    let heard = Arc::new(HeardFromHub::default());
    let sync = SyncWithHub::new(
        machine.connecting(connector.clone()),
        Arc::new(InMemoryOutbox::new(OutboxEpoch::from_uuid(
            Uuid::from_u128(0xe1),
        ))),
        Arc::new(FakeClock::new(
            Timestamp::from_second(1_800_000_000).unwrap(),
        )),
        machine.agent_id,
        machine.hostname.clone(),
        machine.zone.clone(),
    )
    .with_heard(heard.clone());
    assert!(sync.sync_once().await.is_err(), "the hub took the reports");
    world.refused_build = Some(RefusedReports {
        sync,
        connector,
        heard,
    });
    world.first = Some(machine);
}

#[when("the hub reads the agent's frames again and the agent's reports connect")]
async fn reports_connect(agent: &mut Agent) {
    let reports = agent.pairing.refused_build.as_ref().expect("the reports");
    reports.connector.misread_from(0);
    reports
        .sync
        .sync_once()
        .await
        .expect("the hub takes the reports");
}

/// What the first agent's page says of its pairing.
async fn page_read(agent: &mut Agent) -> MachinePairingDto {
    let world = &mut agent.pairing;
    let heard = world
        .refused_build
        .as_ref()
        .expect("the reports")
        .heard
        .clone();
    // The page of the refused machine itself: its pin and its key files.
    let refused = world.first().clone();
    let identity = Arc::clone(&refused.identity);
    world.page.machine = Some(refused);
    let page = Arc::new(world.page().hearing(heard));
    PairingState::new(identity)
        .with_page(page)
        .machine()
        .await
        .unwrap()
        .expect("a page")
}

#[then(
    expr = "the machine's page says to upgrade this machine to the hub's {string}, naming its own {string}"
)]
async fn page_says_upgrade_machine(agent: &mut Agent, hub: String, machine: String) {
    assert_eq!(
        page_read(agent).await.refused,
        Some(MachineRefusedDto {
            older: OlderBuildDto::Machine,
            hub: Some(hub),
            machine,
            since: "2027-01-15T08:00:00Z".to_owned(),
        })
    );
}

#[then("the machine's page says nothing of a refused build")]
async fn page_says_no_refusal(agent: &mut Agent) {
    assert_eq!(page_read(agent).await.refused, None);
}
