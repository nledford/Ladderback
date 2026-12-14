//! Steps for the connections the hub refuses because a machine's build and
//! its own don't read each other's frames, in
//! `features/fleet/refused_connections.feature` (#2031): a machine of
//! another build sends its hub a frame the hub can't read, as its
//! transport hands it on, and the hub's pages show what it kept.

use std::sync::Arc;

use api::sync::AgentFrame;
use app::fakes::Garbled;
use cucumber::{given, then, when};
use domain::AgentId;
use domain::fleet::{IntakeFrom, Older, RefusedConnection};

use super::{Agent, Machine};

/// A `Proof` without `machine_key`, as a build from before decision 203
/// sends it: it doesn't read as a frame of this build.
const PROOF_WITHOUT_KEY: &str = r#"{"type":"proof","counter":1,"machine_proof":"AAAA"}"#;

/// The ID of the machine the hub doesn't know.
fn unknown_machine() -> AgentId {
    AgentId::from_uuid(domain::Uuid::from_u128(0xdead))
}

/// `machine` running `version`, none when it names no build, sends the
/// world's hub its `Connect` and then a proof the hub can't read; or, when
/// `connect_unread`, a `Connect` of a shape the hub can't read in place of
/// both. The hub's close reason is kept.
async fn send_unreadable(
    agent: &mut Agent,
    machine: AgentId,
    version: Option<String>,
    connect_unread: bool,
) {
    let world = &mut agent.pairing;
    let pairing = Arc::clone(&world.hub().pairing);
    let mut session = pairing
        .session(None, IntakeFrom::Proxied)
        .await
        .expect("a session");
    let machine_id = machine.as_uuid().hyphenated().to_string();
    let reason = if connect_unread {
        // A `Connect` of a later shape: its binding kind isn't a number.
        let text = serde_json::json!({
            "type": "connect",
            "machine_id": machine_id,
            "machine_nonce": "A".repeat(43),
            "binding_kind": "tls-exporter-2",
            "machine_version": version,
        })
        .to_string();
        pairing.unreadable(&mut session, &text).await
    } else {
        let connect = AgentFrame::Connect {
            reads: None,
            machine_id,
            machine_nonce: "A".repeat(43),
            binding_kind: 0,
            machine_version: version,
        };
        let step = pairing.step(&mut session, &connect).await;
        assert!(
            matches!(step, app::pairing::HubStep::Reply(_)),
            "the hub challenges: {step:?}"
        );
        pairing.unreadable(&mut session, PROOF_WITHOUT_KEY).await
    };
    world.refused_close = Some(reason.as_str().to_owned());
}

#[when(expr = "the agent, running Ladderback {string}, sends its hub a proof the hub can't read")]
async fn sends_unreadable_proof(agent: &mut Agent, version: String) {
    let machine = agent.pairing.first().agent_id;
    send_unreadable(agent, machine, Some(version), false).await;
}

#[given(expr = "the agent, running Ladderback {string}, sent its hub a proof the hub can't read")]
async fn sent_unreadable_proof(agent: &mut Agent, version: String) {
    sends_unreadable_proof(agent, version).await;
    // What the browsers heard of it is read here, so a later step hears
    // only what came after.
    drain_heard(agent);
    assert!(
        agent
            .pairing
            .hub()
            .pairing
            .refused_connection(agent.pairing.first().agent_id)
            .is_some(),
        "the hub keeps the refusal"
    );
}

#[when("the agent, naming no build, sends its hub a proof the hub can't read")]
async fn sends_unreadable_proof_unnamed(agent: &mut Agent) {
    let machine = agent.pairing.first().agent_id;
    send_unreadable(agent, machine, None, false).await;
}

#[when(expr = "the agent, running Ladderback {string}, sends its hub a Connect the hub can't read")]
async fn sends_unreadable_connect(agent: &mut Agent, version: String) {
    let machine = agent.pairing.first().agent_id;
    send_unreadable(agent, machine, Some(version), true).await;
}

#[when(
    expr = "a machine the hub doesn't know, running Ladderback {string}, sends the hub a proof the hub can't read"
)]
async fn unknown_sends_unreadable_proof(agent: &mut Agent, version: String) {
    send_unreadable(agent, unknown_machine(), Some(version), false).await;
}

#[when(
    expr = "the agent, running Ladderback {string}, checks its link to a hub whose Challenge it can't read"
)]
async fn cant_read_challenge(agent: &mut Agent, version: String) {
    // The hub's first answer is its `Challenge`.
    super::refused_for_its_build::check_link(agent, version, |connector| {
        connector.garble_answers_from(1, Garbled::NotAFrame);
    })
    .await;
}

#[then("the agent gives its hub no close reason")]
fn agent_gives_no_close(agent: &mut Agent) {
    let connector = agent.pairing.connector.as_ref().expect("a connection");
    assert_eq!(connector.closes(), Vec::<String>::new());
}

/// The first agent, now running Ladderback `version`, connects to its hub
/// and sends its first message, a heartbeat, which makes the connection
/// live, and hears the hub's answer.
#[when(
    expr = "the agent, running Ladderback {string}, connects to its hub and its connection goes live"
)]
async fn connects_live(agent: &mut Agent, version: String) {
    let world = &agent.pairing;
    let machine = Machine {
        version,
        ..world.first().clone()
    };
    let (_, mut channel) = machine
        .connecting(world.connector_to(world.hub()))
        .connect_channel(
            machine.agent_id,
            machine.hostname.clone(),
            machine.zone.clone(),
            None,
        )
        .await
        .expect("the agent connects");
    channel
        .send_heartbeat(None)
        .await
        .expect("the heartbeat goes");
    channel
        .receive_heartbeat_ack()
        .await
        .expect("the hub answers the heartbeat");
}

#[then(expr = "the agent closes the connection with {string}")]
fn agent_closes_with(agent: &mut Agent, reason: String) {
    let connector = agent.pairing.connector.as_ref().expect("a connection");
    assert_eq!(connector.closes(), [reason]);
}

#[then(expr = "the hub closes the connection with {string}")]
fn closes_with(agent: &mut Agent, reason: String) {
    assert_eq!(
        agent.pairing.refused_close.as_deref(),
        Some(reason.as_str())
    );
}

/// What the hub's browsers heard since a step last read it.
fn drain_heard(agent: &Agent) -> Vec<api::UiEvent> {
    use futures::FutureExt as _;
    use futures::StreamExt as _;

    let heard = Arc::clone(&agent.pairing.hub().heard);
    let mut stream = heard.lock().unwrap();
    let mut told = Vec::new();
    while let Some(Some(event)) = stream.next().now_or_never() {
        told.push(event);
    }
    told
}

/// The first agent's refused connection as the hub's dashboard shows it,
/// and as the hub keeps it.
async fn shown_refused(agent: &Agent) -> Option<RefusedConnection> {
    let world = &agent.pairing;
    let first = world.first().agent_id;
    let pairing = &world.hub().pairing;
    let shown = pairing
        .machines()
        .await
        .expect("the hub's machines")
        .into_iter()
        .find(|machine| machine.record.agent_id == first)
        .expect("the hub shows the agent")
        .refused_connection;
    assert_eq!(shown, pairing.refused_connection(first));
    shown
}

/// Asserts `refused` names `machine` and `hub` as the builds, the one
/// `older` than the other.
fn assert_refused(
    refused: Option<RefusedConnection>,
    machine: Option<&str>,
    hub: &str,
    older: Older,
) {
    let refused = refused.expect("a refused connection");
    let named = |version: Option<&domain::fleet::MachineVersion>| {
        version.map(|version| version.as_str().to_owned())
    };
    assert_eq!(named(refused.mismatch.machine.as_ref()).as_deref(), machine);
    assert_eq!(named(refused.mismatch.hub.as_ref()).as_deref(), Some(hub));
    assert_eq!(refused.mismatch.older(), older);
}

#[then(
    expr = "the hub shows the agent's connection refused, its build {string} older than the hub's {string}"
)]
async fn shows_refused_older(agent: &mut Agent, machine: String, hub: String) {
    assert_refused(
        shown_refused(agent).await,
        Some(&machine),
        &hub,
        Older::Machine,
    );
}

#[then(
    expr = "the hub shows the agent's connection refused, its build {string} newer than the hub's {string}"
)]
async fn shows_refused_newer(agent: &mut Agent, machine: String, hub: String) {
    assert_refused(shown_refused(agent).await, Some(&machine), &hub, Older::Hub);
}

#[then(
    expr = "the hub shows the agent's connection refused, its build {string} another build of the hub's {string}"
)]
async fn shows_refused_another_build(agent: &mut Agent, machine: String, hub: String) {
    assert_refused(
        shown_refused(agent).await,
        Some(&machine),
        &hub,
        Older::AnotherBuild,
    );
}

#[then("the hub shows the agent's connection refused, from a build older than the check")]
async fn shows_refused_before_the_check(agent: &mut Agent) {
    assert_refused(
        shown_refused(agent).await,
        None,
        "0.7.0",
        Older::BeforeTheCheck,
    );
}

#[then("the hub shows no refused connection of the agent")]
async fn shows_none_refused(agent: &mut Agent) {
    assert_eq!(shown_refused(agent).await, None);
}

#[then("the hub keeps no refused connection of the agent")]
fn keeps_none_of_agent(agent: &mut Agent) {
    let world = &agent.pairing;
    assert_eq!(
        world
            .hub()
            .pairing
            .refused_connection(world.first().agent_id),
        None
    );
}

#[then("the hub keeps no refused connection of the machine it doesn't know")]
fn keeps_none_of_unknown(agent: &mut Agent) {
    assert_eq!(
        agent
            .pairing
            .hub()
            .pairing
            .refused_connection(unknown_machine()),
        None
    );
}

/// The first agent's refused connection as the hub's list of its machines
/// shows it, while it waits for approval.
async fn listed_refused(agent: &Agent) -> Option<RefusedConnection> {
    let world = &agent.pairing;
    let first = world.first().agent_id;
    let listed = world
        .hub()
        .pairing
        .agents()
        .await
        .expect("the hub's agents")
        .into_iter()
        .find(|listed| listed.record.agent_id == first)
        .expect("the hub lists the agent");
    assert!(listed.record.is_pending(), "the agent waits");
    listed.refused_connection
}

#[then(
    expr = "the hub lists the waiting agent's connection refused, its build {string} older than the hub's {string}"
)]
async fn lists_waiting_refused(agent: &mut Agent, machine: String, hub: String) {
    assert_refused(
        listed_refused(agent).await,
        Some(&machine),
        &hub,
        Older::Machine,
    );
}

#[then("the hub lists the waiting agent with no refused connection")]
async fn lists_waiting_none(agent: &mut Agent) {
    assert_eq!(listed_refused(agent).await, None);
}

/// The hub's browsers heard, since the last step that read them, that the
/// agent's refused connection changed, so a page that shows it reads the
/// hub's machines again.
#[then("the hub's browsers were told the agent's refused connection changed")]
async fn browsers_told_refused(agent: &mut Agent) {
    let machine = agent.pairing.first().agent_id.as_uuid().to_string();
    let told = drain_heard(agent);
    assert!(
        told.contains(&api::UiEvent::MachineRefused { machine }),
        "{told:?}"
    );
}
