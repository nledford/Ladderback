use std::sync::Arc;

use api::sync::{AgentFrame, HubFrame};
use domain::fleet::{BindingKind, Connect, Nonce, TokenTls};

use super::*;
use crate::fakes::InMemoryIdentity;
use crate::pairing::tests::{EXPORTER, Hub, agent, agent_id, laptop};
use crate::pairing::wire::{connect_frame, pair_frame};
use crate::ports::AgentRegistry;

/// Whether `step` closes the connection with `reason`.
fn closes(step: &HubStep, reason: &str) -> bool {
    matches!(step, HubStep::Close(closed) if closed.as_str() == reason)
}

fn connect_of(kind: u8) -> AgentFrame {
    connect_frame(
        &Connect {
            reads: domain::fleet::ShapesRead::NONE,
            agent_id: agent_id(),
            agent_nonce: Nonce::from_bytes([3; KEY_BYTES]),
            binding_kind: BindingKind::from_byte(kind).unwrap(),
        },
        None,
    )
}

/// The agent's `Connect` gets the hub's `Challenge`, and its `Pair` gets
/// the hub's signed answer, which ends the session: here a refusal, since
/// the `Pair` was signed for another connection's nonce.
#[tokio::test]
async fn a_connect_is_challenged_and_a_pair_answered() {
    let hub = Hub::new(1);
    let token = hub.token(TokenTls::Ca).await;
    let agent = agent(Arc::new(InMemoryIdentity::default()));
    let (connect, handshake) = agent
        .connect(token, agent_id(), laptop(), None)
        .await
        .unwrap();
    let mut session = hub
        .pairing
        .session(None, domain::fleet::IntakeFrom::Proxied)
        .await
        .unwrap();
    let step = hub
        .pairing
        .step(&mut session, &connect_frame(&connect, None))
        .await;
    assert!(
        matches!(step, HubStep::Reply(HubFrame::Challenge { .. })),
        "{step:?}"
    );
    let keys = hub.pairing.keys().await.unwrap();
    let (elsewhere, _) = hub.pairing.challenge(&keys, &connect, None).unwrap();
    let (pair, _) = agent
        .answer_challenge(handshake, &elsewhere, None)
        .await
        .unwrap();
    let step = hub.pairing.step(&mut session, &pair_frame(&pair)).await;
    let HubStep::Last(HubFrame::Refused { code, .. }) = step else {
        panic!("{step:?}");
    };
    assert_eq!(code, "proof-refused");
    assert!(hub.registry.agents().await.unwrap().is_empty());
}

/// A `Pair` before any `Connect`, a second `Connect`, and a frame whose
/// fields don't read close the connection unanswered.
#[tokio::test]
async fn a_message_out_of_turn_closes_the_connection() {
    let hub = Hub::new(1);
    let token = hub.token(TokenTls::Ca).await;
    let agent = agent(Arc::new(InMemoryIdentity::default()));
    let (connect, handshake) = agent
        .connect(token, agent_id(), laptop(), None)
        .await
        .unwrap();
    let keys = hub.pairing.keys().await.unwrap();
    let (challenge, _) = hub.pairing.challenge(&keys, &connect, None).unwrap();
    let (pair, _) = agent
        .answer_challenge(handshake, &challenge, None)
        .await
        .unwrap();

    let mut session = hub
        .pairing
        .session(None, domain::fleet::IntakeFrom::Proxied)
        .await
        .unwrap();
    let step = hub.pairing.step(&mut session, &pair_frame(&pair)).await;
    assert!(closes(&step, PROTOCOL_ERROR), "{step:?}");

    let mut session = hub
        .pairing
        .session(None, domain::fleet::IntakeFrom::Proxied)
        .await
        .unwrap();
    hub.pairing.step(&mut session, &connect_of(0)).await;
    let step = hub.pairing.step(&mut session, &connect_of(0)).await;
    assert!(closes(&step, PROTOCOL_ERROR), "{step:?}");

    let mut session = hub
        .pairing
        .session(None, domain::fleet::IntakeFrom::Proxied)
        .await
        .unwrap();
    let AgentFrame::Connect {
        machine_nonce: agent_nonce,
        binding_kind,
        ..
    } = connect_of(0)
    else {
        panic!("a Connect frame")
    };
    let unreadable = AgentFrame::Connect {
        reads: None,
        machine_id: "not-a-uuid".to_owned(),
        machine_nonce: agent_nonce,
        binding_kind,
        machine_version: None,
    };
    // A frame that doesn't read is the transport's to close (#2031).
    let step = hub.pairing.step(&mut session, &unreadable).await;
    assert!(matches!(step, HubStep::Unreadable), "{step:?}");
    assert!(hub.registry.agents().await.unwrap().is_empty());
}

/// Binding kind 1 on a session without the hub's own TLS closes with
/// `binding-unavailable`; on one with it, the hub challenges.
#[tokio::test]
async fn the_hub_binds_only_where_its_own_tls_is() {
    let hub = Hub::new(1);
    let mut session = hub
        .pairing
        .session(None, domain::fleet::IntakeFrom::Proxied)
        .await
        .unwrap();
    let step = hub.pairing.step(&mut session, &connect_of(1)).await;
    assert!(closes(&step, BINDING_UNAVAILABLE), "{step:?}");
    let mut session = hub
        .pairing
        .session(Some(EXPORTER), domain::fleet::IntakeFrom::Proxied)
        .await
        .unwrap();
    let step = hub.pairing.step(&mut session, &connect_of(1)).await;
    assert!(
        matches!(step, HubStep::Reply(HubFrame::Challenge { .. })),
        "{step:?}"
    );
}

/// A `version-mismatch` close names the hub's build within the 123 bytes a
/// WebSocket close frame carries, at the longest build (#2031).
#[test]
fn a_version_mismatch_close_names_the_hubs_build_within_a_close_frame() {
    use domain::fleet::{MAX_VERSION_BYTES, MachineVersion};

    let longest = MachineVersion::parse(&"1".repeat(MAX_VERSION_BYTES)).unwrap();
    let reason = CloseReason::version_mismatch(Some(&longest));
    assert_eq!(
        reason.as_str(),
        format!("version-mismatch {}", longest.as_str())
    );
    assert!(reason.as_str().len() <= 123, "{}", reason.as_str().len());
    assert_eq!(
        CloseReason::version_mismatch(None).as_str(),
        "version-mismatch"
    );
}

/// A peer that hasn't proved itself is told the hub's release, never its
/// commit or whether it had changes: in the `Challenge`, and in the close
/// on a frame the hub can't read (#2031; web-ui.md).
#[tokio::test]
async fn an_unproved_peer_is_told_only_the_hubs_release() {
    let hub = Hub::running(1, "0.7.0+3f937cf.dirty");
    let mut session = hub
        .pairing
        .session(None, domain::fleet::IntakeFrom::Proxied)
        .await
        .unwrap();
    let step = hub.pairing.step(&mut session, &connect_of(0)).await;
    let HubStep::Reply(HubFrame::Challenge { hub_version, .. }) = step else {
        panic!("{step:?}");
    };
    assert_eq!(hub_version.as_deref(), Some("0.7.0"));
    let closed = hub
        .pairing
        .unreadable(&mut session, r#"{"type":"proof"}"#)
        .await;
    assert_eq!(closed.as_str(), "version-mismatch 0.7.0");
}

/// A machine pairing again names its build in its `Connect`, so a `Pair`
/// the hub can't read says which side to upgrade: here the hub, older than
/// the machine (#2031).
#[tokio::test]
async fn a_pair_the_hub_cant_read_names_the_pairing_machines_build() {
    use domain::fleet::{AgentRecord, AgentStatus, MachineVersion, Older, PublicKey};

    let hub = Hub::running(1, "0.7.0");
    let token = hub.token(TokenTls::Ca).await;
    let now = domain::Timestamp::from_second(1_800_000_000).unwrap();
    hub.registry.hold(AgentRecord {
        agent_id: agent_id(),
        key: PublicKey::from_bytes([9; KEY_BYTES]).unwrap(),
        hostname: laptop(),
        status: AgentStatus::Approved { at: now },
        counter: 1,
        last_seen: now,
        zone: None,
        version: None,
    });
    let agent = agent(Arc::new(InMemoryIdentity::default()));
    let (connect, _) = agent
        .connect(token, agent_id(), laptop(), None)
        .await
        .unwrap();
    let mut session = hub
        .pairing
        .session(None, domain::fleet::IntakeFrom::Proxied)
        .await
        .unwrap();
    let frame = connect_frame(&connect, Some(&MachineVersion::parse("0.8.0").unwrap()));
    assert!(matches!(
        hub.pairing.step(&mut session, &frame).await,
        HubStep::Reply(_)
    ));
    let closed = hub
        .pairing
        .unreadable(&mut session, r#"{"type":"pair","later":true}"#)
        .await;
    assert_eq!(closed.as_str(), "version-mismatch 0.7.0");
    let refused = hub.pairing.refused_connection(agent_id()).unwrap();
    assert_eq!(refused.mismatch.older(), Older::Hub);
}

/// Everything the hub told its browsers.
#[derive(Default)]
struct Told(std::sync::Mutex<Vec<api::UiEvent>>);

#[async_trait::async_trait]
impl crate::ports::EventBus for Told {
    async fn publish(&self, event: api::UiEvent) {
        self.0.lock().unwrap().push(event);
    }

    async fn subscribe_from(
        &self,
        _after: Option<api::EventCursor>,
    ) -> crate::ports::EventSubscription {
        crate::ports::EventSubscription {
            resync: None,
            stream: Box::pin(futures::stream::empty()),
        }
    }

    async fn subscribe(&self) -> futures::stream::BoxStream<'static, api::UiEvent> {
        Box::pin(futures::stream::empty())
    }
}

/// A hub of `version` holding the approved machine [`agent_id`], telling
/// its browsers into the returned list.
async fn hub_telling(version: &str) -> (Hub, Arc<Told>) {
    let told = Arc::new(Told::default());
    let mut hub = Hub::running(1, version);
    hub.pairing = hub.pairing.with_events(told.clone());
    // The hub's keys are made before it registers any machine.
    hub.pairing.keys().await.unwrap();
    let now = domain::Timestamp::from_second(1_800_000_000).unwrap();
    hub.registry.hold(domain::fleet::AgentRecord {
        agent_id: agent_id(),
        key: domain::fleet::PublicKey::from_bytes([9; KEY_BYTES]).unwrap(),
        hostname: laptop(),
        status: domain::fleet::AgentStatus::Approved { at: now },
        counter: 1,
        last_seen: now,
        zone: None,
        version: None,
    });
    (hub, told)
}

/// A `Connect` naming [`agent_id`] and `version`, then a frame the hub
/// can't read.
async fn refused_as(hub: &Hub, version: &str) {
    let mut session = hub
        .pairing
        .session(None, domain::fleet::IntakeFrom::Proxied)
        .await
        .unwrap();
    let connect = Connect {
        reads: domain::fleet::ShapesRead::NONE,
        agent_id: agent_id(),
        agent_nonce: Nonce::from_bytes([3; KEY_BYTES]),
        binding_kind: BindingKind::from_byte(0).unwrap(),
    };
    let named = domain::fleet::MachineVersion::parse(version).unwrap();
    hub.pairing
        .step(&mut session, &connect_frame(&connect, Some(&named)))
        .await;
    hub.pairing
        .unreadable(&mut session, r#"{"type":"proof"}"#)
        .await;
}

/// The browsers are told when a machine's refusal starts or its builds
/// change, not at each attempt of a machine that retries (#2031).
#[tokio::test]
async fn the_browsers_are_told_a_refusal_once_until_it_changes() {
    let (hub, told) = hub_telling("0.7.0").await;
    for _ in 0..3 {
        refused_as(&hub, "0.6.0").await;
    }
    refused_as(&hub, "0.6.1").await;
    let refused = api::UiEvent::MachineRefused {
        machine: agent_id().as_uuid().to_string(),
    };
    let heard = told.0.lock().unwrap().clone();
    assert_eq!(heard, vec![refused.clone(), refused]);
}

/// A machine that pairs again, its `Pair` taken, is no longer refused
/// (#2031).
#[tokio::test]
async fn a_pairing_taken_clears_the_refusal() {
    let told = Arc::new(Told::default());
    let mut hub = Hub::running(1, "0.7.0");
    hub.pairing = hub.pairing.with_events(told.clone());
    let identity = Arc::new(InMemoryIdentity::default());
    assert_eq!(pair_through_steps(&hub, &identity).await, "paired");
    refused_as(&hub, "0.6.0").await;
    assert!(hub.pairing.refused_connection(agent_id()).is_some());
    told.0.lock().unwrap().clear();
    assert_eq!(pair_through_steps(&hub, &identity).await, "paired");
    assert_eq!(hub.pairing.refused_connection(agent_id()), None);
    assert_eq!(
        told.0
            .lock()
            .unwrap()
            .iter()
            .filter(|event| matches!(event, api::UiEvent::MachineRefused { .. }))
            .count(),
        1,
        "the browsers are told it cleared"
    );
}

/// Pairs the machine of `identity` with `hub` through the hub's steps: the
/// answer's frame type.
async fn pair_through_steps(hub: &Hub, identity: &Arc<InMemoryIdentity>) -> &'static str {
    let token = hub.token(TokenTls::Ca).await;
    let agent = agent(identity.clone());
    let (connect, handshake) = agent
        .connect(token, agent_id(), laptop(), None)
        .await
        .unwrap();
    let mut session = hub
        .pairing
        .session(None, domain::fleet::IntakeFrom::Proxied)
        .await
        .unwrap();
    let HubStep::Reply(challenge) = hub
        .pairing
        .step(&mut session, &connect_frame(&connect, None))
        .await
    else {
        panic!("no challenge");
    };
    let Ok(crate::pairing::wire::HubMessage::Challenge(challenge)) =
        crate::pairing::wire::hub_message(&challenge)
    else {
        panic!("not a challenge");
    };
    let (pair, _) = agent
        .answer_challenge(handshake, &challenge, None)
        .await
        .unwrap();
    match hub.pairing.step(&mut session, &pair_frame(&pair)).await {
        HubStep::Last(HubFrame::Paired { .. }) => "paired",
        HubStep::Last(HubFrame::Refused { .. }) => "refused",
        other => panic!("{other:?}"),
    }
}

/// The machine [`agent_id`], registered on a hub of 0.8.0, connects naming
/// `connected`, then closes the connection with `reason` before its
/// `Welcome`: what the hub keeps of it (#2210).
async fn closed_as(
    connected: Option<&str>,
    reason: &str,
) -> Option<domain::fleet::RefusedConnection> {
    let (hub, _) = hub_telling("0.8.0").await;
    let mut session = hub
        .pairing
        .session(None, domain::fleet::IntakeFrom::Proxied)
        .await
        .unwrap();
    let connect = Connect {
        reads: domain::fleet::ShapesRead::NONE,
        agent_id: agent_id(),
        agent_nonce: Nonce::from_bytes([3; KEY_BYTES]),
        binding_kind: BindingKind::from_byte(0).unwrap(),
    };
    let named = connected.map(|version| domain::fleet::MachineVersion::parse(version).unwrap());
    let step = hub
        .pairing
        .step(&mut session, &connect_frame(&connect, named.as_ref()))
        .await;
    assert!(matches!(step, HubStep::Reply(_)), "{step:?}");
    hub.pairing.machine_closed(&mut session, reason).await;
    hub.pairing.refused_connection(agent_id())
}

/// A close in the handshake keeps nothing, whatever it names: the machine
/// proved nothing yet, so any device naming a registered machine's ID
/// could send it, and a machine of another build closes only after its
/// `Welcome` (#2210).
#[tokio::test]
async fn a_close_before_the_welcome_keeps_nothing() {
    assert_eq!(
        closed_as(Some("0.7.0"), "version-mismatch 0.7.1").await,
        None
    );
    assert_eq!(closed_as(None, "version-mismatch 0.7.1").await, None);
}
