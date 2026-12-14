//! Tests of the connections the hub refuses because a machine's build and
//! its own don't read each other's frames (#2031), once the handshake is
//! over.

use super::*;
use crate::fakes::Garbled;

/// A signed message the hub can't read after its `Welcome`, as a newer
/// build's message of a later shape, closes the connection
/// `version-mismatch` with the hub's build; the hub keeps nothing of it,
/// since the machine read its `Welcome`.
#[tokio::test]
async fn a_message_the_hub_cant_read_after_its_welcome_closes_and_is_not_kept() {
    let hub = keeping_reports(1);
    let identity = approved(&hub).await;
    let (_, mut channel) = connecting(
        identity,
        Arc::new(LoopbackHubConnector::to(hub.pairing.clone())),
    )
    .connect_channel(agent_id(1), hostname(1), None, None)
    .await
    .unwrap();
    let _ = channel
        .send_as_is(domain::fleet::heartbeat_kind(), b"a later shape".to_vec())
        .await;
    let heard = channel.receive_heartbeat_ack().await;
    assert_eq!(
        heard,
        Err(crate::pairing::ChannelError::Link(LinkError::Closed {
            reason: Some("version-mismatch 0.5.0-hub".to_owned()),
        }))
    );
    assert_eq!(hub.pairing.refused_connection(agent_id(1)), None);
}

/// A machine a person removed while its connection was open reports its
/// repositories: the hub read the report and won't take it, so it closes
/// `protocol-error`, not `version-mismatch`, and records nothing (#2031;
/// decision 120).
#[tokio::test]
async fn a_removed_machines_report_closes_protocol_error_and_is_not_kept() {
    use domain::fleet::Leaving;

    let start = Timestamp::from_second(1_800_000_000).unwrap();
    let leasing = super::leasing(start).await;
    let (_, mut channel) = connecting(
        leasing.identity.clone(),
        Arc::new(LoopbackHubConnector::to(leasing.hub.pairing.clone())),
    )
    .connect_channel(agent_id(1), hostname(1), None, None)
    .await
    .unwrap();
    let record = leasing
        .hub
        .registry
        .agent(agent_id(1))
        .await
        .unwrap()
        .unwrap();
    // Removed in the registry alone, so the connection stays open, as when
    // the removal lands while its report is on the way.
    leasing
        .hub
        .registry
        .remove(agent_id(1), record.key, Leaving::Removed, start)
        .await
        .unwrap()
        .unwrap();
    let _ = channel
        .send_as_is(domain::fleet::repos_kind(), br#"{"repos":[]}"#.to_vec())
        .await;
    let heard = channel.receive_grants().await;
    assert!(
        matches!(
            &heard,
            Err(crate::pairing::ChannelError::Link(LinkError::Closed { reason: Some(reason) }))
                if reason == crate::pairing::PROTOCOL_ERROR
        ),
        "{heard:?}"
    );
    assert_eq!(leasing.hub.pairing.refused_connection(agent_id(1)), None);
}

/// A forged refusal of a machine whose connection has its `Welcome` but
/// isn't live yet is recorded, as nothing proves it yet, and cleared by
/// the first message that connection signs (#2031).
#[tokio::test]
async fn a_refusal_recorded_before_a_connection_goes_live_clears_at_its_first_message() {
    let leasing = super::leasing(Timestamp::from_second(1_800_000_000).unwrap()).await;
    let hub = &leasing.hub;
    let (_, mut channel) = connecting(
        leasing.identity.clone(),
        Arc::new(LoopbackHubConnector::to(hub.pairing.clone())),
    )
    .connect_channel(agent_id(1), hostname(1), None, None)
    .await
    .unwrap();
    assert!(!hub.pairing.is_online(agent_id(1)));
    forge_refusal(hub).await;
    assert!(hub.pairing.refused_connection(agent_id(1)).is_some());
    channel.send_heartbeat(None).await.unwrap();
    channel.receive_heartbeat_ack().await.unwrap();
    assert_eq!(hub.pairing.refused_connection(agent_id(1)), None);
}

/// Another device names machine 1 in a `Connect` with a build of its
/// choosing, then sends a frame the hub can't read.
async fn forge_refusal(hub: &Hub) {
    use domain::fleet::IntakeFrom;

    let mut forged = hub
        .pairing
        .session(None, IntakeFrom::Proxied)
        .await
        .unwrap();
    let connect = AgentFrame::Connect {
        reads: None,
        machine_id: agent_id(1).as_uuid().hyphenated().to_string(),
        machine_nonce: "A".repeat(43),
        binding_kind: 0,
        machine_version: Some("99.0.0-from-evil-example".to_owned()),
    };
    assert!(matches!(
        hub.pairing.step(&mut forged, &connect).await,
        crate::pairing::HubStep::Reply(_)
    ));
    let closed = hub
        .pairing
        .unreadable(&mut forged, r#"{"type":"proof"}"#)
        .await;
    assert_eq!(closed.as_str(), "version-mismatch 0.5.0-hub");
}

/// A device on the network that names an online machine's ID in a
/// `Connect`, with a build of its choosing, then sends a frame the hub
/// can't read leaves no refusal on that machine: its live connection proves
/// the two builds read each other's frames (#2031; decision 182).
#[tokio::test]
async fn a_forged_refusal_of_an_online_machine_is_not_kept() {
    use domain::fleet::IntakeFrom;

    let leasing = super::leasing(Timestamp::from_second(1_800_000_000).unwrap()).await;
    let hub = &leasing.hub;
    let (_, mut channel) = connecting(
        leasing.identity.clone(),
        Arc::new(LoopbackHubConnector::to(hub.pairing.clone())),
    )
    .connect_channel(agent_id(1), hostname(1), None, None)
    .await
    .unwrap();
    channel.send_heartbeat(None).await.unwrap();
    channel.receive_heartbeat_ack().await.unwrap();
    assert!(hub.pairing.is_online(agent_id(1)));

    let mut forged = hub
        .pairing
        .session(None, IntakeFrom::Proxied)
        .await
        .unwrap();
    let connect = AgentFrame::Connect {
        reads: None,
        machine_id: agent_id(1).as_uuid().hyphenated().to_string(),
        machine_nonce: "A".repeat(43),
        binding_kind: 0,
        machine_version: Some("99.0.0-from-evil-example".to_owned()),
    };
    assert!(matches!(
        hub.pairing.step(&mut forged, &connect).await,
        crate::pairing::HubStep::Reply(_)
    ));
    let closed = hub
        .pairing
        .unreadable(&mut forged, r#"{"type":"proof"}"#)
        .await;
    assert_eq!(closed.as_str(), "version-mismatch 0.5.0-hub");
    assert_eq!(hub.pairing.refused_connection(agent_id(1)), None);
    channel.send_heartbeat(None).await.unwrap();
    channel.receive_heartbeat_ack().await.unwrap();
    assert_eq!(hub.pairing.refused_connection(agent_id(1)), None);
}

/// A forged refusal whose read of the registry is still under way when the
/// machine's connection goes live keeps nothing: the refusal is decided
/// after the read, under the lock going live takes (#2031).
#[tokio::test]
async fn a_forged_refusal_still_reading_when_the_machine_goes_live_is_not_kept() {
    let leasing = super::leasing(Timestamp::from_second(1_800_000_000).unwrap()).await;
    let hub = &leasing.hub;
    let (_, mut channel) = connecting(
        leasing.identity.clone(),
        Arc::new(LoopbackHubConnector::to(hub.pairing.clone())),
    )
    .connect_channel(agent_id(1), hostname(1), None, None)
    .await
    .unwrap();
    let gate = Arc::new(futures::lock::Mutex::new(()));
    let held = gate.lock().await;
    hub.registry.hold_next_read(gate.clone());
    let forging = forge_refusal(hub);
    futures::pin_mut!(forging);
    assert!(
        futures::poll!(forging.as_mut()).is_pending(),
        "the read is held"
    );
    let live = async {
        channel.send_heartbeat(None).await.unwrap();
        channel.receive_heartbeat_ack().await.unwrap();
    };
    futures::pin_mut!(live);
    // The machine's first message after its `Welcome` is on its way while
    // the forged refusal reads the registry.
    let _ = futures::poll!(live.as_mut());
    drop(held);
    futures::join!(forging, live);
    assert!(hub.pairing.is_online(agent_id(1)));
    assert_eq!(hub.pairing.refused_connection(agent_id(1)), None);
}

/// A forged refusal whose read of the registry is under way when a person
/// removes the machine keeps nothing (#2031).
#[tokio::test]
async fn a_forged_refusal_still_reading_when_the_machine_is_removed_is_not_kept() {
    let hub = hub(1);
    let _identity = approved(&hub).await;
    let key = hub.registry.agent(agent_id(1)).await.unwrap().unwrap().key;
    let gate = Arc::new(futures::lock::Mutex::new(()));
    let held = gate.lock().await;
    hub.registry.hold_next_read(gate.clone());
    let forging = forge_refusal(&hub);
    futures::pin_mut!(forging);
    assert!(
        futures::poll!(forging.as_mut()).is_pending(),
        "the read is held"
    );
    let removing = hub
        .pairing
        .remove_now(agent_id(1), key, domain::fleet::Leaving::Removed);
    futures::pin_mut!(removing);
    // The removal is asked while the forged refusal reads the registry.
    let _ = futures::poll!(removing.as_mut());
    drop(held);
    let ((), removed) = futures::join!(forging, removing);
    removed.unwrap().unwrap();
    assert_eq!(hub.pairing.refused_connection(agent_id(1)), None);
}

/// The key of `hub`.
async fn hub_key(hub: &Hub) -> PublicKey {
    *hub.pairing.keys().await.unwrap().key()
}

/// The builds the hub of these tests and its machine run: `0.5.0-hub` is
/// the newer, by its pre-release.
fn hub_newer(hub_key: PublicKey) -> crate::pairing::BuildMismatch {
    crate::pairing::BuildMismatch {
        hub_key,
        hub: crate::pairing::HubBuild::Named(
            domain::fleet::MachineVersion::parse("0.5.0-hub").unwrap(),
        ),
        machine: domain::fleet::MachineVersion::parse("0.5.0-agent").unwrap(),
    }
}

/// Agent 1, approved on `hub`, connects through `connector`.
async fn connect_through(
    hub: &Hub,
    connector: LoopbackHubConnector,
) -> Result<Connected, ConnectFailure> {
    let identity = approved(hub).await;
    connecting(identity, Arc::new(connector))
        .connect(agent_id(1), hostname(1), None)
        .await
}

/// Once the hub's `Challenge` proved it, the hub's close `version-mismatch`
/// of a proof it can't read is a mismatch of the two builds. The hub closes
/// before the machine's `Hello` goes out, so that send fails with no
/// reason, as on the real transport, and the close read after it wins
/// (#2031).
#[tokio::test]
async fn a_proven_hubs_close_of_a_proof_it_cant_read_is_a_mismatch() {
    let hub = hub(1);
    let connector = LoopbackHubConnector::to(hub.pairing.clone());
    // The agent's second frame is its proof.
    connector.misread_from(2);
    assert_eq!(
        connect_through(&hub, connector).await,
        Err(ConnectFailure::VersionMismatch(hub_newer(
            hub_key(&hub).await
        )))
    );
}

/// A close `version-mismatch` before a `Challenge` proved the hub could
/// come from anyone on the path, so it is believed no more than any close:
/// the connection was lost (#2031).
#[tokio::test]
async fn a_close_before_a_proven_challenge_is_a_lost_connection() {
    let hub = hub(1);
    let connector = LoopbackHubConnector::to(hub.pairing.clone());
    // The agent's first frame is its `Connect`.
    connector.misread_from(1);
    let failure = connect_through(&hub, connector).await.unwrap_err();
    assert_eq!(
        failure,
        ConnectFailure::Link(LinkError::Closed {
            reason: Some("version-mismatch 0.5.0-hub".to_owned()),
        })
    );
    assert_eq!(
        failure.said("https://hub.example"),
        crate::pairing::Unconnected::Refused(crate::pairing::Refusal {
            code: api::ErrorCode::HubLinkLost,
            args: Vec::new(),
            detail: None,
        })
    );
}

/// An answer to the proof that isn't a frame of this build's, or holds a
/// field that doesn't read, from a hub whose `Challenge` proved it and
/// named another release, is a mismatch with that release (#2031).
#[tokio::test]
async fn an_answer_that_doesnt_read_from_a_proven_hub_is_a_mismatch() {
    for how in [Garbled::NotAFrame, Garbled::FieldUnread] {
        let hub = hub(1);
        let connector = LoopbackHubConnector::to(hub.pairing.clone());
        // The hub's second answer is its answer to the proof.
        connector.garble_answers_from(2, how);
        assert_eq!(
            connect_through(&hub, connector).await,
            Err(ConnectFailure::VersionMismatch(hub_newer(
                hub_key(&hub).await
            ))),
            "{how:?}"
        );
    }
}

/// A `Challenge` that doesn't read is no proof, whatever build it names:
/// the connection is treated as dropped (#2031).
#[tokio::test]
async fn a_challenge_that_doesnt_read_is_a_dropped_connection() {
    let hub = hub(1);
    let connector = LoopbackHubConnector::to(hub.pairing.clone());
    connector.garble_answers_from(1, Garbled::NotAFrame);
    assert_eq!(
        connect_through(&hub, connector).await,
        Err(ConnectFailure::Link(LinkError::Unreadable))
    );
}

/// An answer that doesn't read from a hub of this machine's very build is
/// a fault, not a skew: the connection is treated as dropped (#2031).
#[tokio::test]
async fn an_answer_that_doesnt_read_from_the_same_build_is_out_of_turn() {
    let hub = hub_with(1, |pairing| pairing);
    let identity = approved(&hub).await;
    let connector = LoopbackHubConnector::to(hub.pairing.clone());
    connector.garble_answers_from(2, Garbled::FieldUnread);
    let outcome = ConnectToHub::new(
        identity,
        Arc::new(FakeSigning),
        Arc::new(SeededRandom::new(77)),
        Arc::new(FakeClock::new(
            Timestamp::from_second(1_800_000_030).unwrap(),
        )),
        Arc::new(connector),
        "0.5.0-hub".to_owned(),
        None,
    )
    .connect(agent_id(1), hostname(1), None)
    .await;
    assert_eq!(outcome, Err(ConnectFailure::OutOfTurn));
}

/// A hub of another build that refuses the proof, signed, still says
/// `proof-refused`, whose advice is to pair again: its answer reads,
/// whatever the builds (#2031).
#[tokio::test]
async fn a_refused_proof_from_another_build_still_says_to_pair_again() {
    let hub = hub(1);
    let identity = paired(&hub, 1).await;
    // Another agent key under the same pin: the hub refuses its proof.
    let stranger = with_pin_of(&identity).await;
    let failure = connecting(
        stranger,
        Arc::new(LoopbackHubConnector::to(hub.pairing.clone())),
    )
    .connect(agent_id(1), hostname(1), None)
    .await
    .unwrap_err();
    assert_eq!(
        failure.said("https://hub.example"),
        crate::pairing::Unconnected::Refused(crate::pairing::Refusal {
            code: api::ErrorCode::ProofRefused,
            args: Vec::new(),
            detail: None,
        })
    );
}

/// An answer that doesn't read from a hub of this machine's release in
/// another build is a mismatch of the two builds, neither older (#2031).
#[tokio::test]
async fn an_answer_that_doesnt_read_from_another_build_of_this_release_is_a_mismatch() {
    let hub = hub(1);
    let identity = approved(&hub).await;
    let connector = LoopbackHubConnector::to(hub.pairing.clone());
    connector.garble_answers_from(2, Garbled::FieldUnread);
    let outcome = ConnectToHub::new(
        identity,
        Arc::new(FakeSigning),
        Arc::new(SeededRandom::new(77)),
        Arc::new(FakeClock::new(
            Timestamp::from_second(1_800_000_030).unwrap(),
        )),
        Arc::new(connector),
        "0.5.0-hub+3f937cf".to_owned(),
        None,
    )
    .connect(agent_id(1), hostname(1), None)
    .await;
    let Err(ConnectFailure::VersionMismatch(mismatch)) = outcome else {
        panic!("{outcome:?}");
    };
    assert_eq!(
        mismatch,
        crate::pairing::BuildMismatch {
            hub_key: hub_key(&hub).await,
            hub: crate::pairing::HubBuild::Named(
                domain::fleet::MachineVersion::parse("0.5.0-hub").unwrap()
            ),
            machine: domain::fleet::MachineVersion::parse("0.5.0-hub+3f937cf").unwrap(),
        }
    );
    assert_eq!(
        ConnectFailure::VersionMismatch(mismatch).said("https://hub.example"),
        crate::pairing::Unconnected::Refused(crate::pairing::Refusal {
            code: api::ErrorCode::HubVersionMismatch,
            args: vec![
                ("older", api::MsgArg::Text("another-build".to_owned())),
                ("hub", api::MsgArg::Text("0.5.0-hub".to_owned())),
                ("machine", api::MsgArg::Text("0.5.0-hub+3f937cf".to_owned())),
            ],
            detail: None,
        })
    );
}

/// A `Welcome` the hub signed whose payload this build can't read, as a
/// later status, is a mismatch of the two builds; from a hub of this very
/// build it is a fault, and treated as unsigned (#2031).
#[tokio::test]
async fn a_signed_welcome_whose_payload_doesnt_read_is_a_mismatch() {
    use crate::pairing::proven::{HubBuild, ProvenBuilds};

    let hub = hub(1);
    let identity = paired(&hub, 1).await;
    let pin = identity.pin().await.unwrap().expect("a pin");
    let connecting = connecting(
        identity,
        Arc::new(LoopbackHubConnector::to(hub.pairing.clone())),
    );
    let welcome = HubEnvelope {
        kind: welcome_kind(),
        seq: FIRST_SEQUENCE,
        expires_at: EpochSeconds::from_seconds(0),
        payload: br#"{"status":"a-later-status"}"#.to_vec(),
        signature: domain::fleet::Signature::from_bytes([0; 64]).unwrap(),
    };
    let version = |text: &str| domain::fleet::MachineVersion::parse(text).unwrap();
    for (hub_build, failure) in [
        (
            "0.7.0",
            ConnectFailure::VersionMismatch(crate::pairing::BuildMismatch {
                hub_key: pin.hub_key,
                hub: HubBuild::Named(version("0.7.0")),
                machine: version("0.6.0"),
            }),
        ),
        ("0.6.0", ConnectFailure::Unsigned),
    ] {
        let builds = ProvenBuilds {
            hub_key: pin.hub_key,
            hub: HubBuild::Named(version(hub_build)),
            machine: Some(version("0.6.0")),
        };
        let taken = connecting
            .take_welcome(
                pin.clone(),
                pin.hub_key,
                &welcome,
                SignedDuration::ZERO,
                false,
                &builds,
            )
            .await;
        assert_eq!(taken.err(), Some(failure), "{hub_build}");
    }
}

/// A machine running `version` pairs with a token of `hub` through a
/// connector `shaped` makes.
async fn pair_through(
    hub: &Hub,
    version: &str,
    shaped: impl FnOnce(&LoopbackHubConnector),
) -> Result<crate::pairing::PairedHub, crate::pairing::PairFailure> {
    let keys = hub.pairing.keys().await.unwrap();
    let address = HubAddress::parse("https://hub.example:9443").unwrap();
    let tls = TokenTls::Pinned(Fingerprint::from_digest([7; 32]));
    let token = hub
        .pairing
        .make_token(&keys, address, tls, None)
        .await
        .unwrap();
    let pairing = AgentPairing::new(
        Arc::new(InMemoryIdentity::default()),
        Arc::new(FakeSigning),
        Arc::new(SeededRandom::new(9_001)),
        Arc::new(crate::fakes::InMemoryLeaseCache::default()),
        Arc::new(crate::fakes::InMemoryOutbox::new(
            domain::fleet::OutboxEpoch::from_uuid(domain::Uuid::nil()),
        )),
        Arc::new(FakeClock::new(
            Timestamp::from_second(1_800_000_000).unwrap(),
        )),
        Arc::new(crate::fakes::InMemoryDriveFlush::default()),
    );
    let connector = LoopbackHubConnector::to(hub.pairing.clone());
    shaped(&connector);
    PairWithHub::new(pairing, Arc::new(connector))
        .with_version(domain::fleet::MachineVersion::parse(version).ok())
        .pair(token, agent_id(1), hostname(1), None)
        .await
}

/// A pairing whose hub's `Challenge` proved the token's hub and whose
/// answer to the pairing doesn't read, as text that isn't a frame or a
/// frame whose fields don't read, is a mismatch with the `Challenge`'s
/// build: another build of the machine's release included, and a fault
/// only from the machine's very build (#2031).
#[tokio::test]
async fn a_pairing_answer_that_doesnt_read_from_a_proven_hub_is_a_mismatch() {
    use crate::pairing::{BuildMismatch, HubBuild, PairFailure};

    let version = |text: &str| domain::fleet::MachineVersion::parse(text).unwrap();
    let key = hub_key(&hub(1)).await;
    let mismatch = |machine: &str| {
        PairFailure::VersionMismatch(BuildMismatch {
            hub_key: key,
            hub: HubBuild::Named(version("0.5.0-hub")),
            machine: version(machine),
        })
    };
    for (machine, how, failure) in [
        ("0.5.0-agent", Garbled::NotAFrame, mismatch("0.5.0-agent")),
        ("0.5.0-agent", Garbled::FieldUnread, mismatch("0.5.0-agent")),
        (
            "0.5.0-hub+3f937cf",
            Garbled::FieldUnread,
            mismatch("0.5.0-hub+3f937cf"),
        ),
        ("0.5.0-hub", Garbled::FieldUnread, PairFailure::OutOfTurn),
    ] {
        let hub = hub(1);
        // The hub's second answer is its answer to the pairing.
        let outcome = pair_through(&hub, machine, |connector| {
            connector.garble_answers_from(2, how)
        })
        .await;
        assert_eq!(outcome.err(), Some(failure), "{machine} {how:?}");
    }
}

/// A close `version-mismatch` before the pairing's `Challenge` proved the
/// token's hub could come from anyone on the path: the pairing says the
/// connection was lost (#2031).
#[tokio::test]
async fn a_pairing_closed_before_a_proven_challenge_is_a_lost_connection() {
    let hub = hub(1);
    // The machine's first frame is its `Connect`.
    let Err(failure) =
        pair_through(&hub, "0.5.0-agent", |connector| connector.misread_from(1)).await
    else {
        panic!("the pairing went through");
    };
    assert_eq!(
        failure.said("https://hub.example"),
        crate::pairing::Unpaired::Refused(crate::pairing::Refusal {
            code: api::ErrorCode::HubConnectionLost,
            args: Vec::new(),
            detail: None,
        })
    );
}

/// Agent 1, approved on `hub`, connects through a connector `shaped` makes:
/// the reasons of the closes it gave the hub (#2210).
async fn closes_through(hub: &Hub, shaped: impl FnOnce(&LoopbackHubConnector)) -> Vec<String> {
    let identity = approved(hub).await;
    let connector = Arc::new(LoopbackHubConnector::to(hub.pairing.clone()));
    shaped(&connector);
    let _ = connecting(identity, connector.clone())
        .connect(agent_id(1), hostname(1), None)
        .await;
    connector.closes()
}

/// A machine that can't read an answer from the hub its `Challenge`
/// proved closes the connection `version-mismatch` naming its own build,
/// which the hub keeps as refused (#2210).
#[tokio::test]
async fn a_machine_that_cant_read_its_proven_hubs_answer_closes_naming_its_build() {
    for how in [Garbled::NotAFrame, Garbled::FieldUnread] {
        let hub = keeping_reports(1);
        // The hub's second answer is its answer to the proof.
        let closes = closes_through(&hub, |connector| connector.garble_answers_from(2, how)).await;
        assert_eq!(closes, ["version-mismatch 0.5.0-agent"], "{how:?}");
        let refused = hub.pairing.refused_connection(agent_id(1)).expect("kept");
        assert_eq!(
            refused
                .mismatch
                .machine
                .as_ref()
                .map(|version| version.as_str()),
            Some("0.5.0-agent")
        );
    }
}

/// A connector to the hub through `inner` whose links close with `reason`
/// whatever reason the machine gives, as a machine of another build might
/// word its close.
struct Reclosing {
    inner: Arc<LoopbackHubConnector>,
    reason: String,
}

struct ReclosingLink {
    inner: Box<dyn HubLink>,
    reason: String,
}

#[async_trait]
impl HubConnector for Reclosing {
    async fn connect_any_key(
        &self,
        _: &HubRoute,
    ) -> Result<(Box<dyn HubLink>, Fingerprint), LinkError> {
        panic!("this double never meets another TLS key")
    }

    async fn connect(&self, route: &HubRoute) -> Result<Box<dyn HubLink>, LinkError> {
        Ok(Box::new(ReclosingLink {
            inner: self.inner.connect(route).await?,
            reason: self.reason.clone(),
        }))
    }
}

#[async_trait]
impl HubLink for ReclosingLink {
    fn exporter(&self) -> Option<[u8; KEY_BYTES]> {
        self.inner.exporter()
    }

    async fn send(&mut self, frame: &AgentFrame) -> Result<(), LinkError> {
        self.inner.send(frame).await
    }

    async fn receive(&mut self) -> Result<HubFrame, LinkError> {
        self.inner.receive().await
    }

    async fn close(&mut self, _: &str) -> Result<(), LinkError> {
        self.inner.close(&self.reason).await
    }
}

/// Agent 1, approved on a hub of 0.5.0-hub that keeps reports, its
/// `Connect` naming 0.5.0-agent, can't read the hub's `Welcome` and closes
/// the connection with `reason`: what the hub keeps of it (#2210).
async fn closed_with(reason: &str) -> Option<domain::fleet::RefusedConnection> {
    let hub = keeping_reports(1);
    let identity = approved(&hub).await;
    let loopback = Arc::new(LoopbackHubConnector::to(hub.pairing.clone()));
    // The hub's second answer is its `Welcome`.
    loopback.garble_answers_from(2, Garbled::NotAFrame);
    let connector = Reclosing {
        inner: loopback,
        reason: reason.to_owned(),
    };
    let _ = connecting(identity, Arc::new(connector))
        .connect(agent_id(1), hostname(1), None)
        .await;
    hub.pairing.refused_connection(agent_id(1))
}

/// The build `refused` names as the machine's.
fn machine_build(refused: Option<domain::fleet::RefusedConnection>) -> Option<String> {
    refused?
        .mismatch
        .machine
        .map(|version| version.as_str().to_owned())
}

/// A machine's close `version-mismatch` names its build, which the hub
/// keeps over the one its `Connect` named (#2210).
#[tokio::test]
async fn a_machines_close_naming_its_build_is_kept_with_that_build() {
    assert_eq!(
        machine_build(closed_with("version-mismatch 0.7.1").await).as_deref(),
        Some("0.7.1")
    );
}

/// A close `version-mismatch` naming no build, or one that doesn't read as
/// a version, is kept with the build the machine's `Connect` named
/// (#2210).
#[tokio::test]
async fn a_machines_close_naming_no_build_it_reads_is_kept_with_its_connects() {
    let too_long = format!("version-mismatch {}", "7".repeat(65));
    for reason in ["version-mismatch", "version-mismatch  0.7.1", &too_long] {
        assert_eq!(
            machine_build(closed_with(reason).await).as_deref(),
            Some("0.5.0-agent"),
            "{reason:?}"
        );
    }
}

/// A close for any other reason, or one naming the hub's own build, keeps
/// nothing: the builds read each other, or the machine said nothing of
/// them (#2210).
#[tokio::test]
async fn a_close_not_naming_another_build_keeps_nothing() {
    for reason in [
        "",
        "protocol-error",
        "version-mismatch0.7.1",
        "version-mismatched 0.7.1",
        "version-mismatch 0.5.0-hub",
    ] {
        assert_eq!(closed_with(reason).await, None, "{reason:?}");
    }
}

/// A `Welcome` signed by the hub its `Challenge` proved, whose payload this
/// build can't read, makes the machine close the connection
/// `version-mismatch` naming its own build, which the hub keeps (#2210).
#[tokio::test]
async fn a_signed_welcome_the_machine_cant_read_closes_naming_its_build() {
    let hub = keeping_reports(1);
    let identity = approved(&hub).await;
    let later_status: Rewrite = |forge, frame| match hub_message(&frame) {
        Ok(HubMessage::Signed(mut envelope)) if envelope.kind == welcome_kind() => {
            envelope.payload = br#"{"status":"a-later-status"}"#.to_vec();
            forge.sign(envelope)
        }
        _ => frame,
    };
    let connector = Rewriting {
        hub: hub.pairing.clone(),
        hub_identity: hub.identity.clone(),
        rewrite: later_status,
    };
    let outcome = connecting(identity, Arc::new(connector))
        .connect(agent_id(1), hostname(1), None)
        .await;
    assert_eq!(
        outcome,
        Err(ConnectFailure::VersionMismatch(hub_newer(
            hub_key(&hub).await
        )))
    );
    assert_eq!(
        machine_build(hub.pairing.refused_connection(agent_id(1))).as_deref(),
        Some("0.5.0-agent")
    );
}

/// A machine sends no build to a hub whose `Challenge` it couldn't read,
/// as nothing proved the hub (#2210).
#[tokio::test]
async fn a_machine_sends_no_build_to_a_hub_it_hasnt_proven() {
    let hub = keeping_reports(1);
    let closes = closes_through(&hub, |connector| {
        connector.garble_answers_from(1, Garbled::NotAFrame);
    })
    .await;
    assert_eq!(closes, Vec::<String>::new());
}

/// A proven hub's answer that doesn't read is a fault, not a skew, when
/// the hub is of this machine's very build: the machine sends it no close
/// naming an upgrade (#2210).
#[tokio::test]
async fn a_machine_sends_no_close_for_a_fault_of_its_own_build() {
    let hub = keeping_reports(1);
    let identity = approved(&hub).await;
    let connector = Arc::new(LoopbackHubConnector::to(hub.pairing.clone()));
    connector.garble_answers_from(2, Garbled::FieldUnread);
    let outcome = ConnectToHub::new(
        identity,
        Arc::new(FakeSigning),
        Arc::new(SeededRandom::new(77)),
        Arc::new(FakeClock::new(
            Timestamp::from_second(1_800_000_030).unwrap(),
        )),
        connector.clone(),
        "0.5.0-hub".to_owned(),
        None,
    )
    .connect(agent_id(1), hostname(1), None)
    .await;
    assert_eq!(outcome, Err(ConnectFailure::OutOfTurn));
    assert_eq!(connector.closes(), Vec::<String>::new());
}

/// An approved machine that can't read the hub's `Welcome` on two attempts
/// in a row is one refusal streak: the browsers are told once, not told it
/// cleared and started again at each `Welcome` the hub sends. Its first
/// connection that goes live clears it (#2210; decision 219).
#[tokio::test]
async fn a_welcome_unread_twice_is_one_refusal_until_a_connection_goes_live() {
    let told = Arc::new(super::intake::Told::default());
    let hub = hub_with(1, |pairing| {
        pairing
            .with_inbox(Arc::new(crate::fakes::InMemoryReportInbox::default()))
            .with_events(told.clone())
    });
    let identity = approved(&hub).await;
    told.taken();
    for attempt in 1..=2 {
        let connector = Arc::new(LoopbackHubConnector::to(hub.pairing.clone()));
        // The hub's second answer is its `Welcome`.
        connector.garble_answers_from(2, Garbled::NotAFrame);
        let outcome = connecting(identity.clone(), connector)
            .connect(agent_id(1), hostname(1), None)
            .await;
        assert!(
            matches!(outcome, Err(ConnectFailure::VersionMismatch(_))),
            "{attempt}: {outcome:?}"
        );
    }
    let refused = |events: Vec<api::UiEvent>| {
        events
            .into_iter()
            .filter(|event| matches!(event, api::UiEvent::MachineRefused { .. }))
            .count()
    };
    assert_eq!(refused(told.taken()), 1, "told once for the streak");
    assert!(hub.pairing.refused_connection(agent_id(1)).is_some());

    let (_, mut channel) = connecting(
        identity,
        Arc::new(LoopbackHubConnector::to(hub.pairing.clone())),
    )
    .connect_channel(agent_id(1), hostname(1), None, None)
    .await
    .unwrap();
    // The first message after the `Welcome` makes the connection live.
    channel.send_heartbeat(None).await.unwrap();
    channel.receive_heartbeat_ack().await.unwrap();
    assert_eq!(hub.pairing.refused_connection(agent_id(1)), None);
    assert_eq!(refused(told.taken()), 1, "told it cleared");
}

/// An approved machine refused at an earlier connection, whose next
/// connection reads the hub's `Welcome` but whose first message the hub
/// can't read, is no longer refused: a frame after the `Welcome` proves the
/// machine read it, and the old refusal names builds it no longer runs
/// (#2210).
#[tokio::test]
async fn a_refusal_clears_at_a_message_the_hub_cant_read_after_its_welcome() {
    let hub = keeping_reports(1);
    let identity = approved(&hub).await;
    forge_refusal(&hub).await;
    assert!(hub.pairing.refused_connection(agent_id(1)).is_some());
    let (_, mut channel) = connecting(
        identity,
        Arc::new(LoopbackHubConnector::to(hub.pairing.clone())),
    )
    .connect_channel(agent_id(1), hostname(1), None, None)
    .await
    .unwrap();
    let _ = channel
        .send_as_is(domain::fleet::heartbeat_kind(), b"a later shape".to_vec())
        .await;
    assert!(channel.receive_heartbeat_ack().await.is_err());
    assert_eq!(hub.pairing.refused_connection(agent_id(1)), None);
}

/// A waiting machine refused at an earlier connection is no longer refused
/// once the hub sends its next connection's `Welcome`, which ends it
/// (#2031, #2210).
#[tokio::test]
async fn a_waiting_machines_refusal_clears_at_its_welcome() {
    let hub = keeping_reports(1);
    let identity = paired(&hub, 1).await;
    forge_refusal(&hub).await;
    assert!(hub.pairing.refused_connection(agent_id(1)).is_some());
    let _ = connecting(
        identity,
        Arc::new(LoopbackHubConnector::to(hub.pairing.clone())),
    )
    .connect(agent_id(1), hostname(1), None)
    .await;
    assert_eq!(hub.pairing.refused_connection(agent_id(1)), None);
}

/// An approved machine refused at an earlier connection is no longer
/// refused when its first frame after the `Welcome` doesn't read as a frame
/// at all: the machine read the `Welcome` all the same (#2210).
#[tokio::test]
async fn a_refusal_clears_at_a_frame_the_hub_cant_read_after_its_welcome() {
    let hub = keeping_reports(1);
    let identity = approved(&hub).await;
    forge_refusal(&hub).await;
    assert!(hub.pairing.refused_connection(agent_id(1)).is_some());
    let connector = Arc::new(LoopbackHubConnector::to(hub.pairing.clone()));
    // The machine's `Connect`, `Proof` and `Hello` read; its heartbeat doesn't.
    connector.misread_from(4);
    let (_, mut channel) = connecting(identity, connector)
        .connect_channel(agent_id(1), hostname(1), None, None)
        .await
        .unwrap();
    let _ = channel.send_heartbeat(None).await;
    assert!(channel.receive_heartbeat_ack().await.is_err());
    assert_eq!(hub.pairing.refused_connection(agent_id(1)), None);
}
