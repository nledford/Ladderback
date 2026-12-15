//! Steps for the untagged scenarios of `features/fleet/connecting.feature`:
//! a paired agent connecting to its hub and proving itself with its key
//! (§7.2; §16, decision 120, "The handshake").

use api::sync::AgentFrame;
use app::fakes::FakeSigning;
use app::pairing::{ChallengeRefused, ConnectFailure, ProofAnswer};
use app::ports::{AgentRegistry, Clock, Identity, Signing};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use cucumber::{then, when};
use domain::fleet::{
    Approval, Binding, BindingKind, Connect, KEY_BYTES, Nonce, Proof, SeedFile, SignedMessage,
    SigningSeed,
};

use super::{Agent, EXPORTER, Hub, Machine};

#[when("another hub that has another key answers its connection")]
async fn another_hub_connected(agent: &mut Agent) {
    let world = &mut agent.pairing;
    let other = Hub::new(500).await;
    let machine = world.first().clone();
    world.connect(&machine, Some(&other)).await;
}

#[when("a machine that holds the same pin but never paired connects to the hub")]
async fn stranger_connects(agent: &mut Agent) {
    let world = &mut agent.pairing;
    let machine = Machine::new(9, "stranger").with_pin_of(world.first()).await;
    world.connect(&machine, None).await;
}

#[when("a machine with another key connects under the agent's ID")]
async fn impostor_connects(agent: &mut Agent) {
    let world = &mut agent.pairing;
    let first = world.first().clone();
    let machine = Machine {
        agent_id: first.agent_id,
        ..Machine::new(99, "desktop")
    }
    .with_pin_of(&first)
    .await;
    world.connect(&machine, None).await;
}

#[when("the agent proves itself with its registered key, naming another key")]
async fn proves_naming_another_key(agent: &mut Agent) {
    let world = &mut agent.pairing;
    let answer = {
        let hub = world.hub();
        let first = world.first();
        let seed = first
            .identity
            .seed(SeedFile::AgentKey)
            .await
            .unwrap()
            .expect("the agent's key");
        let agent_nonce = Nonce::from_bytes([3; KEY_BYTES]);
        let connect = Connect {
            reads: domain::fleet::ShapesRead::NONE,
            agent_id: first.agent_id,
            agent_nonce,
            binding_kind: BindingKind::TlsExporter,
        };
        let (challenge, handshake) = hub
            .pairing
            .challenge(&hub.keys, &connect, Some(EXPORTER))
            .expect("the hub's challenge");
        let signed = SignedMessage::AgentProof {
            hub_key: *hub.keys.key(),
            agent_id: first.agent_id,
            agent_key: FakeSigning.public_key(&seed).unwrap(),
            agent_nonce,
            hub_nonce: challenge.hub_nonce,
            binding: Binding::TlsExporter(EXPORTER),
            counter: 1 << 40,
        };
        let other = SigningSeed::from_bytes([5; KEY_BYTES]);
        let proof = Proof {
            counter: 1 << 40,
            agent_key: FakeSigning.public_key(&other).unwrap(),
            agent_proof: FakeSigning.sign(&seed, &signed.to_bytes()).unwrap(),
        };
        hub.pairing
            .prove(&hub.keys, &handshake, &proof)
            .await
            .expect("the hub's answer")
    };
    world.proved = Some(answer);
}

#[then("the hub takes the proof under the agent's registered key")]
async fn proof_taken_under_registered_key(agent: &mut Agent) {
    let world = &agent.pairing;
    let seed = world
        .first()
        .identity
        .seed(SeedFile::AgentKey)
        .await
        .unwrap()
        .expect("the agent's key");
    let Some(ProofAnswer::Proved(record)) = world.proved.as_ref() else {
        panic!("the proof wasn't taken: {:?}", world.proved);
    };
    assert_eq!(record.key, FakeSigning.public_key(&seed).unwrap());
    assert_eq!(record.counter, 1 << 40);
}

#[then("the agent's proof named its registered key")]
async fn proof_named_registered_key(agent: &mut Agent) {
    let world = &agent.pairing;
    world.connected();
    let seed = world
        .first()
        .identity
        .seed(SeedFile::AgentKey)
        .await
        .unwrap()
        .expect("the agent's key");
    let registered = URL_SAFE_NO_PAD.encode(FakeSigning.public_key(&seed).unwrap().as_bytes());
    let connector = world.connector.as_ref().expect("a connector");
    let named: Vec<_> = connector
        .sent()
        .iter()
        .filter_map(|text| match AgentFrame::from_text(text) {
            Ok(AgentFrame::Proof { machine_key, .. }) => Some(machine_key),
            _ => None,
        })
        .collect();
    assert_eq!(named, [registered]);
}

#[then("the hub accepts the agent's proof")]
async fn proof_accepted(agent: &mut Agent) {
    let world = &agent.pairing;
    world.connected();
    let hub = world.hub();
    let record = hub
        .registry
        .agent(world.first().agent_id)
        .await
        .unwrap()
        .expect("the agent's record");
    assert_eq!(record.last_seen, hub.clock.now());
    assert_eq!(world.proved_counters(), [record.counter]);
}

#[then("the agent is told it waits for approval")]
fn told_pending(agent: &mut Agent) {
    assert_eq!(agent.pairing.connected().approval, Approval::Pending);
}

#[then("the agent is told the hub approved it")]
fn told_approved(agent: &mut Agent) {
    assert_eq!(agent.pairing.connected().approval, Approval::Approved);
}

#[then("the hub holds the counter of the agent's second connection")]
fn holds_second_counter(agent: &mut Agent) {
    let world = &agent.pairing;
    assert!(
        world.connections.iter().all(Result::is_ok),
        "{:?}",
        world.connections
    );
    let [first, second] = world.counters.as_slice() else {
        panic!("two connections: {:?}", world.counters);
    };
    assert!(second > first, "{first} then {second}");
    assert_eq!(world.proved_counters(), [*second]);
}

#[then("the agent stops because the hub's key isn't the one it trusts")]
fn stops_on_untrusted_key(agent: &mut Agent) {
    assert_eq!(
        agent.pairing.connect_failure(),
        &ConnectFailure::Challenge(ChallengeRefused::HubKeyMismatch)
    );
}

#[then("the agent sent no proof")]
fn sent_no_proof(agent: &mut Agent) {
    let world = &agent.pairing;
    assert_eq!(world.proved_counters(), Vec::<u64>::new());
    let connector = world.connector.as_ref().expect("a connector");
    assert_eq!(connector.sent().len(), 1);
}

#[then("the hub refuses the machine's proof")]
fn proof_refused(agent: &mut Agent) {
    let failure = agent.pairing.connect_failure();
    let ConnectFailure::Refused(refused) = failure else {
        panic!("the proof wasn't refused: {failure:?}");
    };
    assert_eq!(refused.code.as_str(), "proof-refused");
}

#[then("the hub lists only the paired agent")]
async fn lists_only_paired(agent: &mut Agent) {
    let world = &agent.pairing;
    let ids: Vec<_> = world
        .agents()
        .await
        .iter()
        .map(|record| record.agent_id)
        .collect();
    assert_eq!(ids, [world.first().agent_id]);
}

#[then("the hub still holds the agent's key")]
async fn still_holds_key(agent: &mut Agent) {
    let world = &agent.pairing;
    let first = world.first();
    let seed = first
        .identity
        .seed(SeedFile::AgentKey)
        .await
        .unwrap()
        .expect("the agent's key");
    let agents = world.agents().await;
    let [held] = agents.as_slice() else {
        panic!("one agent: {agents:?}");
    };
    assert_eq!(held.key, FakeSigning.public_key(&seed).unwrap());
    assert!(held.is_pending(), "{held:?}");
}
