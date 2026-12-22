//! Tests of the message shapes each side of a connection keeps of its
//! peer's `reads` lists (#2212).

use domain::fleet::{BindingKind, Connect, IntakeFrom, Shape, ShapesRead};

use super::*;
use crate::pairing::HubStep;
use crate::pairing::wire::{agent_envelope_frame, connect_frame, hello_payload, proof_frame};

fn paged() -> ShapesRead {
    ShapesRead::of([Shape::PagedReports, Shape::Consent])
}

/// The machine keeps for the connection the shapes its hub's signed
/// `Welcome` lists: a hub of this build lists paged reports (#2213), and
/// one that lists none, as one before the lists, none.
#[tokio::test]
async fn the_machine_keeps_the_shapes_its_hubs_welcome_lists() {
    let hub = hub(1);
    let identity = paired(&hub, 1).await;
    let listing_none: Rewrite =
        |forge, frame| forge.rewelcome(frame, |welcome| welcome.reads = ShapesRead::NONE);
    let connector = Rewriting {
        hub: hub.pairing.clone(),
        hub_identity: hub.identity.clone(),
        rewrite: listing_none,
    };
    let (_, channel) = connecting(identity.clone(), Arc::new(connector))
        .connect_channel(agent_id(1), hostname(1), None, None)
        .await
        .unwrap();
    assert_eq!(channel.hub_shapes(), ShapesRead::NONE);
    let (_, channel) = connecting(
        identity,
        Arc::new(LoopbackHubConnector::to(hub.pairing.clone())),
    )
    .connect_channel(agent_id(1), hostname(1), None, None)
    .await
    .unwrap();
    assert_eq!(channel.hub_shapes(), paged());
    assert_eq!(paged(), ShapesRead::OWN_SESSION);
}

/// The hub keeps for the session only the shapes the machine's signed
/// `Hello` lists, never its unsigned `Connect`'s list.
#[tokio::test]
async fn the_hub_keeps_the_shapes_the_machines_signed_hello_lists() {
    let hub = hub(1);
    let identity = paired(&hub, 1).await;
    let seed = identity.seed(SeedFile::AgentKey).await.unwrap().unwrap();
    let mut session = hub
        .pairing
        .session(Some(LOOPBACK_EXPORTER), IntakeFrom::Proxied)
        .await
        .unwrap();
    assert_eq!(session.machine_shapes(), ShapesRead::NONE);
    let connect = Connect {
        agent_id: agent_id(1),
        agent_nonce: Nonce::from_bytes([3; KEY_BYTES]),
        binding_kind: BindingKind::TlsExporter,
        reads: paged(),
    };
    let step = hub
        .pairing
        .step(&mut session, &connect_frame(&connect, None))
        .await;
    let HubStep::Reply(frame) = step else {
        panic!("a challenge: {step:?}");
    };
    let Ok(HubMessage::Challenge(challenge)) = hub_message(&frame) else {
        panic!("a challenge: {frame:?}");
    };
    assert_eq!(session.machine_shapes(), ShapesRead::NONE);
    let keys = hub.pairing.keys().await.unwrap();
    let binding = Binding::TlsExporter(LOOPBACK_EXPORTER);
    let proved = SignedMessage::AgentProof {
        hub_key: *keys.key(),
        agent_id: agent_id(1),
        agent_key: agent_key(&seed),
        agent_nonce: connect.agent_nonce,
        hub_nonce: challenge.hub_nonce,
        binding,
        counter: 40,
    };
    let proof = domain::fleet::Proof {
        counter: 40,
        agent_key: agent_key(&seed),
        agent_proof: FakeSigning.sign(&seed, &proved.to_bytes()).unwrap(),
    };
    let step = hub.pairing.step(&mut session, &proof_frame(&proof)).await;
    assert!(matches!(step, HubStep::Wait), "{step:?}");
    let payload = hello_payload(&domain::fleet::Hello {
        agent_version: "0.5.0-agent".to_owned(),
        hostname: hostname(1),
        protocols: domain::fleet::PROTOCOLS,
        clock: EpochSeconds::from_seconds(1_800_000_000),
        zone: None,
        machine: None,
        outbox: None,
        accepts: None,
        old_hub_gone: None,
        held_after_leaving: None,
        reads: paged(),
        summary: None,
    });
    let kind = hello_kind();
    let said = SignedMessage::AgentMessage {
        hub_key: *keys.key(),
        agent_id: agent_id(1),
        agent_nonce: connect.agent_nonce,
        hub_nonce: challenge.hub_nonce,
        binding,
        sequence: 1,
        kind: &kind,
        payload: PayloadDigest::of(&payload),
    };
    let hello = domain::fleet::AgentEnvelope {
        signature: FakeSigning.sign(&seed, &said.to_bytes()).unwrap(),
        kind,
        seq: 1,
        payload,
    };
    let step = hub
        .pairing
        .step(&mut session, &agent_envelope_frame(&hello))
        .await;
    assert!(
        matches!(step, HubStep::Reply(_) | HubStep::Last(_)),
        "a Welcome: {step:?}"
    );
    assert_eq!(session.machine_shapes(), paged());
}
