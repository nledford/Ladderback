//! Tests of answers the hub didn't sign, sent out of sequence, or too late to act on.

use super::*;

async fn connect_rewritten(
    hub: &Hub,
    identity: Arc<InMemoryIdentity>,
    id: AgentId,
    rewrite: Rewrite,
) -> Result<Connected, ConnectFailure> {
    let connector = Rewriting {
        hub: hub.pairing.clone(),
        hub_identity: hub.identity.clone(),
        rewrite,
    };
    connecting(identity, Arc::new(connector))
        .connect(id, hostname(1), None)
        .await
}

/// An answer that isn't signed on this connection, or is signed out of
/// sequence, is a dropped connection; a signed message of another kind is
/// out of turn (decision 120, "Signed messages after the handshake").
#[tokio::test]
async fn an_unsigned_or_out_of_sequence_answer_is_a_dropped_connection() {
    let hub = hub(1);
    let identity = paired(&hub, 1).await;
    let stranger = with_pin_of(&identity).await;
    let unsigned_refusal: Rewrite = |_, frame| match frame {
        HubFrame::Refused { code, holder, .. } => HubFrame::Refused {
            code,
            holder,
            signature: "A".repeat(86),
        },
        other => other,
    };
    let failure = connect_rewritten(&hub, stranger, agent_id(9), unsigned_refusal).await;
    assert_eq!(failure, Err(ConnectFailure::Unsigned));
    let altered: Rewrite = |_, frame| match frame {
        HubFrame::Signed {
            kind,
            seq,
            expires_at,
            signature,
            ..
        } => HubFrame::Signed {
            kind,
            seq,
            expires_at,
            payload: "e30".to_owned(),
            signature,
        },
        other => other,
    };
    let second: Rewrite = |forge, frame| {
        let Ok(HubMessage::Signed(envelope)) = hub_message(&frame) else {
            return frame;
        };
        forge.sign(HubEnvelope { seq: 2, ..envelope })
    };
    let later: Rewrite = |_, frame| match frame {
        HubFrame::Signed {
            kind,
            seq,
            expires_at,
            payload,
            signature,
        } => HubFrame::Signed {
            kind,
            seq,
            expires_at: expires_at + 1,
            payload,
            signature,
        },
        other => other,
    };
    for rewrite in [altered, second, later] {
        let failure = connect_rewritten(&hub, identity.clone(), agent_id(1), rewrite).await;
        assert_eq!(failure, Err(ConnectFailure::Unsigned));
    }
    let another_kind: Rewrite = |forge, frame| {
        let Ok(HubMessage::Signed(envelope)) = hub_message(&frame) else {
            return frame;
        };
        forge.sign(HubEnvelope {
            kind: WireName::parse("Removed").unwrap(),
            ..envelope
        })
    };
    let failure = connect_rewritten(&hub, identity, agent_id(1), another_kind).await;
    assert_eq!(failure, Err(ConnectFailure::OutOfTurn));
}

/// A signed `Welcome` the agent can't act on: past its window, with the
/// agent's protocols changed, or of a generation below the pinned one. A
/// higher generation raises the pin's.
#[tokio::test]
async fn a_welcome_is_checked_before_it_is_acted_on() {
    let hub = hub(1);
    let identity = paired(&hub, 1).await;
    let past_the_window: Rewrite = |forge, frame| {
        let Ok(HubMessage::Signed(envelope)) = hub_message(&frame) else {
            return frame;
        };
        let welcome = read_welcome(&envelope.payload).unwrap();
        forge.sign(HubEnvelope {
            expires_at: EpochSeconds::from_seconds(welcome.signed_at.seconds() + 901),
            ..envelope
        })
    };
    let failure = connect_rewritten(&hub, identity.clone(), agent_id(1), past_the_window).await;
    assert_eq!(
        failure,
        Err(ConnectFailure::Welcome(WelcomeRefused::Expiry))
    );
    let stripped: Rewrite = |forge, frame| {
        forge.rewelcome(frame, |welcome| {
            welcome.agent_protocols = Protocols::new(1, 2).unwrap();
        })
    };
    let failure = connect_rewritten(&hub, identity.clone(), agent_id(1), stripped).await;
    assert_eq!(
        failure,
        Err(ConnectFailure::Welcome(WelcomeRefused::Protocols))
    );
    let mut pin = identity.pin().await.unwrap().unwrap();
    pin.generation = 2;
    identity.write_pin(&pin).await.unwrap();
    let failure = connecting(
        identity.clone(),
        Arc::new(LoopbackHubConnector::to(hub.pairing.clone())),
    )
    .connect(agent_id(1), hostname(1), None)
    .await;
    assert_eq!(
        failure,
        Err(ConnectFailure::Welcome(WelcomeRefused::GenerationLower))
    );
    let raised: Rewrite = |forge, frame| forge.rewelcome(frame, |welcome| welcome.generation = 3);
    let connected = connect_rewritten(&hub, identity.clone(), agent_id(1), raised)
        .await
        .unwrap();
    assert_eq!(connected.pin.generation, 3);
    assert_eq!(identity.pin().await.unwrap().unwrap().generation, 3);
}

/// A connector to `hub` whose link lets `delay` pass on the agent's clock
/// before it hands over a signed message, as a link that held the
/// `Welcome` in a buffer would.
struct Delaying {
    hub: Arc<HubPairing>,
    clock: Arc<FakeClock>,
    delay: SignedDuration,
}

struct DelayingLink {
    inner: Box<dyn HubLink>,
    clock: Arc<FakeClock>,
    delay: SignedDuration,
}

#[async_trait]
impl HubConnector for Delaying {
    async fn connect_any_key(
        &self,
        _: &domain::fleet::HubRoute,
    ) -> Result<(Box<dyn HubLink>, domain::fleet::Fingerprint), LinkError> {
        panic!("this double never meets another TLS key")
    }

    async fn connect(&self, route: &HubRoute) -> Result<Box<dyn HubLink>, LinkError> {
        let inner = LoopbackHubConnector::to(self.hub.clone())
            .connect(route)
            .await?;
        Ok(Box::new(DelayingLink {
            inner,
            clock: self.clock.clone(),
            delay: self.delay,
        }))
    }
}

#[async_trait]
impl HubLink for DelayingLink {
    fn exporter(&self) -> Option<[u8; KEY_BYTES]> {
        self.inner.exporter()
    }

    async fn send(&mut self, frame: &AgentFrame) -> Result<(), LinkError> {
        self.inner.send(frame).await
    }

    async fn receive(&mut self) -> Result<HubFrame, LinkError> {
        let frame = self.inner.receive().await?;
        if let Ok(HubMessage::Signed(_)) = hub_message(&frame) {
            self.clock.advance(self.delay);
        }
        Ok(frame)
    }

    async fn close(&mut self, reason: &str) -> Result<(), LinkError> {
        self.inner.close(reason).await
    }
}

/// A `Welcome` that reaches the agent as long after its `Hello` as the
/// message lives had expired by then, so the agent acts on none of it,
/// whatever its own wall clock says; one a little sooner is taken
/// (decision 120, "Expiry is judged on the hub's time").
#[tokio::test]
async fn a_welcome_that_arrives_after_its_life_is_not_acted_on() {
    let hub = hub(1);
    let identity = paired(&hub, 1).await;
    let life = SignedDuration::from_secs(i64::try_from(domain::fleet::MESSAGE_LIFE).unwrap());
    let connect = |delay: SignedDuration| {
        let clock = Arc::new(FakeClock::new(
            Timestamp::from_second(1_800_000_030).unwrap(),
        ));
        ConnectToHub::new(
            identity.clone(),
            Arc::new(FakeSigning),
            Arc::new(SeededRandom::new(77)),
            clock.clone(),
            Arc::new(Delaying {
                hub: hub.pairing.clone(),
                clock,
                delay,
            }),
            "0.5.0-agent".to_owned(),
            None,
        )
    };
    let late = connect(life).connect(agent_id(1), hostname(1), None).await;
    assert_eq!(late, Err(ConnectFailure::Welcome(WelcomeRefused::Expiry)));
    let in_time = connect(life - SignedDuration::from_secs(1))
        .connect(agent_id(1), hostname(1), None)
        .await;
    assert!(in_time.is_ok(), "{in_time:?}");
}

/// The hub's side on its own: a proof is checked against the key the hub
/// registered, and a `Hello` must be the agent's, first in sequence, and
/// of its kind; the `Welcome` it gets is signed and lives 10 minutes.
#[tokio::test]
async fn the_hub_welcomes_only_a_proved_agents_first_hello() {
    let hub = hub(1);
    let identity = paired(&hub, 1).await;
    let keys = hub.pairing.keys().await.unwrap();
    let agent_seed = identity.seed(SeedFile::AgentKey).await.unwrap().unwrap();
    let agent_nonce = Nonce::from_bytes([3; KEY_BYTES]);
    let connect = domain::fleet::Connect {
        reads: domain::fleet::ShapesRead::NONE,
        agent_id: agent_id(1),
        agent_nonce,
        binding_kind: domain::fleet::BindingKind::TlsExporter,
    };
    let (challenge, handshake) = hub
        .pairing
        .challenge(&keys, &connect, Some(LOOPBACK_EXPORTER))
        .unwrap();
    let binding = Binding::TlsExporter(LOOPBACK_EXPORTER);
    let proof_bytes = SignedMessage::AgentProof {
        hub_key: *keys.key(),
        agent_id: agent_id(1),
        agent_key: agent_key(&agent_seed),
        agent_nonce,
        hub_nonce: challenge.hub_nonce,
        binding,
        counter: 40,
    }
    .to_bytes();
    let wrong = domain::fleet::Proof {
        counter: 40,
        agent_key: agent_key(&agent_seed),
        agent_proof: FakeSigning
            .sign(&SigningSeed::from_bytes([5; KEY_BYTES]), &proof_bytes)
            .unwrap(),
    };
    let refused = hub.pairing.prove(&keys, &handshake, &wrong).await.unwrap();
    assert!(matches!(refused, ProofAnswer::Refused(_)), "{refused:?}");
    // A proof made with another key, naming that key, under the registered
    // ID: the registered key alone decides (decision 203, item 4).
    let other_seed = SigningSeed::from_bytes([5; KEY_BYTES]);
    let other_bytes = SignedMessage::AgentProof {
        hub_key: *keys.key(),
        agent_id: agent_id(1),
        agent_key: agent_key(&other_seed),
        agent_nonce,
        hub_nonce: challenge.hub_nonce,
        binding,
        counter: 40,
    }
    .to_bytes();
    let other = domain::fleet::Proof {
        counter: 40,
        agent_key: agent_key(&other_seed),
        agent_proof: FakeSigning.sign(&other_seed, &other_bytes).unwrap(),
    };
    let refused = hub.pairing.prove(&keys, &handshake, &other).await.unwrap();
    assert!(matches!(refused, ProofAnswer::Refused(_)), "{refused:?}");
    // The registered key's proof naming another key is taken: the key it
    // names is neither checked nor kept.
    let proof = domain::fleet::Proof {
        counter: 40,
        agent_key: agent_key(&other_seed),
        agent_proof: FakeSigning.sign(&agent_seed, &proof_bytes).unwrap(),
    };
    let ProofAnswer::Proved(agent) = hub.pairing.prove(&keys, &handshake, &proof).await.unwrap()
    else {
        panic!("the proof was refused");
    };
    assert_eq!(agent.counter, 40);
    assert_eq!(agent.key, agent_key(&agent_seed));
    let hello = |seq: u64, kind: WireName, seed: &SigningSeed| {
        let payload = crate::pairing::wire::hello_payload(&domain::fleet::Hello {
            reads: domain::fleet::ShapesRead::NONE,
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
            summary: None,
        });
        let signed = SignedMessage::AgentMessage {
            hub_key: *keys.key(),
            agent_id: agent_id(1),
            agent_nonce,
            hub_nonce: challenge.hub_nonce,
            binding,
            sequence: seq,
            kind: &kind,
            payload: PayloadDigest::of(&payload),
        };
        domain::fleet::AgentEnvelope {
            signature: FakeSigning.sign(seed, &signed.to_bytes()).unwrap(),
            kind,
            seq,
            payload,
        }
    };
    let other_seed = SigningSeed::from_bytes([5; KEY_BYTES]);
    for (sent, refusal) in [
        (
            hello(1, hello_kind(), &other_seed),
            MessageRefused::Unsigned,
        ),
        (
            hello(2, hello_kind(), &agent_seed),
            MessageRefused::OutOfSequence,
        ),
        (
            hello(1, WireName::parse("Goodbye").unwrap(), &agent_seed),
            MessageRefused::Unexpected,
        ),
    ] {
        assert_eq!(
            hub.pairing
                .welcome(&keys, &handshake, &agent, &sent)
                .await
                .unwrap(),
            Err(refusal)
        );
    }
    let Ok(HelloAnswer::Welcome {
        envelope: welcome, ..
    }) = hub
        .pairing
        .welcome(
            &keys,
            &handshake,
            &agent,
            &hello(1, hello_kind(), &agent_seed),
        )
        .await
        .unwrap()
    else {
        panic!("a welcome");
    };
    assert_eq!(welcome.seq, 1);
    assert_eq!(welcome.kind, domain::fleet::welcome_kind());
    assert_eq!(
        welcome.expires_at,
        EpochSeconds::from_seconds(1_800_000_600)
    );
    let signed = SignedMessage::HubMessage {
        hub_key: *keys.key(),
        agent_id: agent_id(1),
        agent_nonce,
        hub_nonce: challenge.hub_nonce,
        binding,
        sequence: 1,
        expires_at: welcome.expires_at,
        kind: &welcome.kind,
        payload: PayloadDigest::of(&welcome.payload),
    };
    assert!(FakeSigning.verify(keys.key(), &signed.to_bytes(), &welcome.signature));
    let read = read_welcome(&welcome.payload).unwrap();
    assert_eq!(read.approval, Approval::Pending);
    assert_eq!(read.hub_version, "0.5.0-hub");
    assert_eq!(read.protocol, Some(1));
}
