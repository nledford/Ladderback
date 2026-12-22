//! Tests of the intake of a hub recovered onto an empty data folder from
//! its Recovery Kit (§16, decision 185): while its recovery hold runs, a
//! machine that follows the recovery and that the registry doesn't know
//! proves itself under the key it sends and waits for approval, with no
//! pairing token; nothing it reports is acted on.

use std::sync::Mutex;

use domain::fleet::{
    AgentEnvelope, AgentRecord, BindingKind, Challenge, Connect, HOLD, INTAKE_LIMIT, IntakeFrom,
    IntakeRequest, KeyFile, Leaving, Proof, RecoveryHold, Refused,
};
use domain::maintenance::{OldHubGone, ReportedHold};

use super::recovery::recover;
use super::*;
use crate::fakes::{InMemoryDriveFlush, InMemoryOwnershipRegistry};
use crate::ownership::RepositoryOwners;
use crate::pairing::agent::refusal_holds;
use crate::pairing::{HubHandshake, HubKeys};
use crate::ports::{EventBus, EventSubscription, IdentityError};
use crate::recovery_hold::{CountedHold, HoldStanding};

/// The events a hub told, in order.
#[derive(Default)]
pub(super) struct Told(Mutex<Vec<api::UiEvent>>);

#[async_trait]
impl EventBus for Told {
    async fn publish(&self, event: api::UiEvent) {
        self.0.lock().unwrap().push(event);
    }

    async fn subscribe_from(&self, _after: Option<api::EventCursor>) -> EventSubscription {
        EventSubscription {
            resync: None,
            stream: Box::pin(futures::stream::empty()),
        }
    }

    async fn subscribe(&self) -> futures::stream::BoxStream<'static, api::UiEvent> {
        Box::pin(futures::stream::empty())
    }
}

impl Told {
    pub(super) fn taken(&self) -> Vec<api::UiEvent> {
        std::mem::take(&mut *self.0.lock().unwrap())
    }
}

/// How the recovered hub's data folder holds its recovery hold.
#[derive(Clone, Copy, Debug)]
enum Hold {
    /// Made at the recovery, running.
    Running,
    /// None: an ordinary recovery, from the hub's own data folder.
    None,
    /// There but unreadable.
    Unreadable,
}

/// `hub`'s key files, recovered from its kit as `recovered` says, served
/// on an empty registry with its recovery hold as `hold` says: a hub
/// rebuilt onto an empty data folder. Its own owners read the hold at its
/// start, as the daemon's do.
async fn rebuilt(hub: &Hub, recovered: bool, hold: Hold) -> (Hub, Arc<Told>) {
    // The keys the old hub made at its first start, which its kit recovers.
    hub.pairing.keys().await.unwrap();
    if recovered {
        recover(hub).await;
    }
    match hold {
        Hold::Running => hub
            .identity
            .write_recovery_hold(&RecoveryHold::new(hub.clock.now()))
            .await
            .unwrap(),
        Hold::None => {}
        Hold::Unreadable => hub.identity.refuse_hold(Some(IdentityError::Damaged {
            file: KeyFile::HubRecoveryHold,
        })),
    }
    let registry = Arc::new(InMemoryAgentRegistry::new());
    let counted = CountedHold::read(hub.identity.clone(), hub.clock.clone()).await;
    let owners = RepositoryOwners::new(
        registry.clone(),
        Arc::new(InMemoryOwnershipRegistry::new().with_agents(registry.clone())),
        hub.clock.clone(),
        Arc::new(InMemoryDriveFlush::default()),
    )
    .with_hold(Arc::new(counted));
    owners.open().await.unwrap();
    let told = Arc::new(Told::default());
    let pairing = HubPairing::new(
        registry.clone(),
        hub.identity.clone(),
        Arc::new(FakeSigning),
        Arc::new(SeededRandom::new(31)),
        hub.clock.clone(),
        "0.5.0-hub".to_owned(),
    )
    .with_owners(Arc::new(owners))
    .with_events(told.clone());
    let standing = pairing.hold();
    assert!(
        matches!(
            (hold, standing),
            (Hold::Running, HoldStanding::Running { .. })
                | (Hold::None, HoldStanding::None)
                | (Hold::Unreadable, HoldStanding::Unreadable)
        ),
        "{hold:?}: {standing:?}"
    );
    let rebuilt = Hub {
        registry,
        identity: hub.identity.clone(),
        clock: hub.clock.clone(),
        pairing: Arc::new(pairing),
    };
    (rebuilt, told)
}

/// A hub rebuilt onto an empty data folder from its kit, its hold running.
async fn waiting_hub() -> (Hub, Arc<Told>) {
    rebuilt(&hub(1), true, Hold::Running).await
}

/// The seed of machine `n`'s own key.
fn machine_seed(n: u8) -> SigningSeed {
    SigningSeed::from_bytes([0x40 + n; KEY_BYTES])
}

/// One connection of machine `id` to a hub, up to its proof.
struct Proving {
    keys: HubKeys,
    connect: Connect,
    challenge: Challenge,
    handshake: HubHandshake,
}

impl Proving {
    async fn opened(hub: &Hub, id: AgentId, nonce: u8) -> Self {
        let keys = hub.pairing.keys().await.unwrap();
        let connect = Connect {
            reads: domain::fleet::ShapesRead::NONE,
            agent_id: id,
            agent_nonce: Nonce::from_bytes([nonce; KEY_BYTES]),
            binding_kind: BindingKind::TlsExporter,
        };
        let (challenge, handshake) = hub
            .pairing
            .challenge(&keys, &connect, Some(LOOPBACK_EXPORTER))
            .unwrap();
        Self {
            keys,
            connect,
            challenge,
            handshake,
        }
    }

    /// The proof signed with `seed`, naming `named`'s key.
    fn proof(&self, seed: &SigningSeed, named: &SigningSeed) -> Proof {
        let signed = SignedMessage::AgentProof {
            hub_key: *self.keys.key(),
            agent_id: self.connect.agent_id,
            agent_key: agent_key(named),
            agent_nonce: self.connect.agent_nonce,
            hub_nonce: self.challenge.hub_nonce,
            binding: Binding::TlsExporter(LOOPBACK_EXPORTER),
            counter: 40,
        };
        Proof {
            counter: 40,
            agent_key: agent_key(named),
            agent_proof: FakeSigning.sign(seed, &signed.to_bytes()).unwrap(),
        }
    }

    async fn prove(&self, hub: &Hub, seed: &SigningSeed, named: &SigningSeed) -> ProofAnswer {
        hub.pairing
            .prove(&self.keys, &self.handshake, &self.proof(seed, named))
            .await
            .unwrap()
    }

    /// The machine's `Hello` as `hello` has it, signed with `seed` as
    /// message `seq` of `kind`.
    fn hello(
        &self,
        hello: &domain::fleet::Hello,
        seq: u64,
        kind: WireName,
        seed: &SigningSeed,
    ) -> AgentEnvelope {
        let payload = crate::pairing::wire::hello_payload(hello);
        let signed = SignedMessage::AgentMessage {
            hub_key: *self.keys.key(),
            agent_id: self.connect.agent_id,
            agent_nonce: self.connect.agent_nonce,
            hub_nonce: self.challenge.hub_nonce,
            binding: Binding::TlsExporter(LOOPBACK_EXPORTER),
            sequence: seq,
            kind: &kind,
            payload: PayloadDigest::of(&payload),
        };
        AgentEnvelope {
            signature: FakeSigning.sign(seed, &signed.to_bytes()).unwrap(),
            kind,
            seq,
            payload,
        }
    }

    /// The hub's answer to the machine's first `Hello`, signed with `seed`,
    /// on a connection from `from`.
    async fn welcome_waiting(
        &self,
        hub: &Hub,
        seed: &SigningSeed,
        from: IntakeFrom,
        hello: &domain::fleet::Hello,
    ) -> Result<HelloAnswer, MessageRefused> {
        hub.pairing
            .welcome_waiting(
                &self.keys,
                &self.handshake,
                agent_key(seed),
                40,
                from,
                &self.hello(hello, 1, hello_kind(), seed),
            )
            .await
            .unwrap()
    }

    /// Whether `refused` holds as the machine checks it.
    fn holds(&self, refused: &Refused) -> bool {
        refusal_holds(
            &FakeSigning,
            *self.keys.key(),
            &self.connect,
            self.challenge.hub_nonce,
            Binding::TlsExporter(LOOPBACK_EXPORTER),
            refused,
        )
    }
}

/// A `Hello` of machine `n`, telling nothing more.
fn hello(n: u8) -> domain::fleet::Hello {
    domain::fleet::Hello {
        reads: domain::fleet::ShapesRead::NONE,
        agent_version: "0.5.0-agent".to_owned(),
        hostname: hostname(u128::from(n)),
        protocols: domain::fleet::PROTOCOLS,
        clock: EpochSeconds::from_seconds(1_800_000_000),
        zone: None,
        machine: None,
        outbox: None,
        accepts: None,
        old_hub_gone: None,
        held_after_leaving: None,
        summary: None,
    }
}

fn from(n: u8) -> IntakeFrom {
    IntakeFrom::Client(domain::access::Client::V4(u32::from(n)))
}

/// The refusal `answer` is, failing when it is none.
fn refused(answer: Result<HelloAnswer, MessageRefused>) -> Refused {
    match answer {
        Ok(HelloAnswer::Refused(refused)) => refused,
        other => panic!("not a signed refusal: {other:?}"),
    }
}

/// Machine `n`'s key, approved under `id` on `hub`, then removed by a
/// person, so its tombstone holds it.
async fn removed(hub: &Hub, id: AgentId, n: u8) {
    let now = hub.clock.now();
    hub.registry.hold(AgentRecord {
        agent_id: id,
        key: agent_key(&machine_seed(n)),
        hostname: hostname(u128::from(n)),
        status: AgentStatus::Approved { at: now },
        counter: 1,
        last_seen: now,
        zone: None,
        version: None,
    });
    hub.registry
        .remove(id, agent_key(&machine_seed(n)), Leaving::Removed, now)
        .await
        .unwrap()
        .unwrap();
}

/// A machine that followed the hub's recovery from its kit and that the
/// rebuilt hub doesn't know waits for approval under its own machine ID
/// and key, kept by the intake with the kind of the connection it came
/// on, and the hub's browsers are told it waits; it is no agent of the
/// registry.
#[tokio::test]
async fn a_machine_the_rebuilt_hub_doesnt_know_waits_under_its_own_key() {
    let old = hub(1);
    let identity = paired(&old, 1).await;
    let key = agent_key(&identity.seed(SeedFile::AgentKey).await.unwrap().unwrap());
    let (hub, told) = rebuilt(&old, true, Hold::Running).await;
    let connector = Arc::new(LoopbackHubConnector::to(hub.pairing.clone()));
    let connected = connecting(identity, connector)
        .connect(agent_id(1), hostname(1), None)
        .await
        .unwrap();
    assert_eq!(connected.approval, Approval::Pending);
    assert_eq!(connected.agent_key, key);
    let read = hub.registry.intake(hub.clock.now()).await.unwrap();
    let [entry] = read.entries.as_slice() else {
        panic!("one machine waits: {read:?}");
    };
    assert_eq!(
        (entry.agent_id, entry.key, entry.kind, &entry.hostname),
        (agent_id(1), key, BindingKind::TlsExporter, &hostname(1))
    );
    assert_eq!(hub.registry.agents().await.unwrap(), []);
    assert!(
        told.taken().iter().any(|event| matches!(
            event,
            api::UiEvent::MachinePending { machine, .. }
                if *machine == agent_id(1).as_uuid().to_string()
        )),
        "the browsers are told it waits"
    );
}

/// The intake is open only while the hold runs on a hub that keeps a
/// recovery, and only to a machine whose proof holds under the key it
/// names; a registered machine is still judged by its registered key
/// alone, and a removed one is told so as before (decision 203, item 4).
#[tokio::test]
async fn a_proof_takes_the_intake_only_while_a_recovery_from_the_kit_holds() {
    let seed = machine_seed(1);
    let (kit, _) = waiting_hub().await;
    let proving = Proving::opened(&kit, agent_id(1), 1).await;
    assert_eq!(
        proving.prove(&kit, &seed, &seed).await,
        ProofAnswer::Waiting(agent_key(&seed)),
        "a machine the hub doesn't know waits"
    );
    let other = machine_seed(2);
    assert!(
        matches!(proving.prove(&kit, &seed, &other).await, ProofAnswer::Refused(refused)
            if refused.code.as_str() == "proof-refused"),
        "a proof that doesn't hold under the key it names"
    );
    for (recovered, hold) in [
        (true, Hold::None),
        (true, Hold::Unreadable),
        (false, Hold::Running),
    ] {
        let (shut, _) = rebuilt(&hub(2), recovered, hold).await;
        let proving = Proving::opened(&shut, agent_id(1), 1).await;
        let answer = proving.prove(&shut, &seed, &seed).await;
        assert!(
            matches!(&answer, ProofAnswer::Refused(refused)
                if refused.code.as_str() == "proof-refused"),
            "{recovered} {hold:?}: {answer:?}"
        );
    }
    removed(&kit, agent_id(2), 2).await;
    let tombstoned = Proving::opened(&kit, agent_id(2), 2).await;
    let answer = tombstoned
        .prove(&kit, &machine_seed(2), &machine_seed(2))
        .await;
    assert!(
        matches!(&answer, ProofAnswer::Refused(refused)
            if refused.code.as_str() == "machine-removed"),
        "{answer:?}"
    );
    let answer = tombstoned
        .prove(&kit, &machine_seed(3), &machine_seed(3))
        .await;
    assert!(
        matches!(&answer, ProofAnswer::Refused(refused)
            if refused.code.as_str() == "proof-refused"),
        "another key under a removed ID: {answer:?}"
    );
}

/// A waiting machine's `Hello` is checked as any `Hello` is: signed with
/// the key its proof held under, first in sequence, of its kind.
#[tokio::test]
async fn a_waiting_machines_hello_is_checked_as_any_hello() {
    let seed = machine_seed(1);
    let (hub, _) = waiting_hub().await;
    let proving = Proving::opened(&hub, agent_id(1), 1).await;
    let sent = |seq, kind, signer: &SigningSeed| proving.hello(&hello(1), seq, kind, signer);
    for (envelope, refusal) in [
        (
            sent(1, hello_kind(), &machine_seed(2)),
            MessageRefused::Unsigned,
        ),
        (sent(2, hello_kind(), &seed), MessageRefused::OutOfSequence),
        (
            sent(1, WireName::parse("Goodbye").unwrap(), &seed),
            MessageRefused::Unexpected,
        ),
    ] {
        assert_eq!(
            hub.pairing
                .welcome_waiting(
                    &proving.keys,
                    &proving.handshake,
                    agent_key(&seed),
                    40,
                    from(1),
                    &envelope,
                )
                .await
                .unwrap(),
            Err(refusal)
        );
    }
    assert_eq!(
        hub.registry.intake(hub.clock.now()).await.unwrap().entries,
        []
    );
}

/// A waiting machine is welcomed, signed, as waiting for approval; its
/// summary is kept for the approval, and nothing else its `Hello` says:
/// neither a hold after leaving another hub nor a statement that that hub
/// is gone.
#[tokio::test]
async fn a_waiting_machine_is_welcomed_pending_and_only_its_summary_is_kept() {
    let seed = machine_seed(1);
    let (hub, told) = waiting_hub().await;
    let proving = Proving::opened(&hub, agent_id(1), 1).await;
    let now = hub.clock.now();
    let summary = domain::fleet::PairingSummary::new(
        vec![domain::RepositoryAlias::parse("photos").unwrap()],
        true,
        vec![],
    );
    let telling = domain::fleet::Hello {
        held_after_leaving: ReportedHold::heard(3_600, None),
        old_hub_gone: OldHubGone::heard(None, now, None, now),
        summary: Some(summary.clone()),
        ..hello(1)
    };
    let Ok(HelloAnswer::Welcome { envelope, .. }) = proving
        .welcome_waiting(&hub, &seed, from(1), &telling)
        .await
    else {
        panic!("a welcome");
    };
    let signed = SignedMessage::HubMessage {
        hub_key: *proving.keys.key(),
        agent_id: agent_id(1),
        agent_nonce: proving.connect.agent_nonce,
        hub_nonce: proving.challenge.hub_nonce,
        binding: Binding::TlsExporter(LOOPBACK_EXPORTER),
        sequence: 1,
        expires_at: envelope.expires_at,
        kind: &envelope.kind,
        payload: PayloadDigest::of(&envelope.payload),
    };
    assert!(FakeSigning.verify(proving.keys.key(), &signed.to_bytes(), &envelope.signature));
    assert_eq!(
        read_welcome(&envelope.payload).unwrap().approval,
        Approval::Pending
    );
    assert_eq!(
        hub.pairing.held_after_leaving(agent_id(1)).await.unwrap(),
        None
    );
    assert_eq!(hub.registry.old_hubs_gone().await.unwrap(), []);
    assert!(
        !told
            .taken()
            .iter()
            .any(|event| matches!(event, api::UiEvent::MachineNoted { .. })),
        "nothing it said is told"
    );
    assert_eq!(
        hub.registry.intake(now).await.unwrap().entries.len(),
        1,
        "it waits"
    );
    let listed = hub.pairing.agents().await.unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].summary, Some(summary.clone()));
    assert_eq!(
        hub.pairing.summary_of(&listed[0].record).await.unwrap(),
        Some(summary)
    );
}

/// A waiting machine that lists `consent` in its signed `Hello` is kept
/// asking first, in both the listed summary and the summary answer.
#[tokio::test]
async fn a_waiting_machines_consent_capability_is_kept_with_its_summary() {
    let seed = machine_seed(1);
    let (hub, _) = waiting_hub().await;
    let proving = Proving::opened(&hub, agent_id(1), 1).await;
    let summary = domain::fleet::PairingSummary::new(vec![], false, vec![]);
    let telling = domain::fleet::Hello {
        reads: domain::fleet::ShapesRead::of([domain::fleet::Shape::Consent]),
        summary: Some(summary.clone()),
        ..hello(1)
    };
    assert!(matches!(
        proving
            .welcome_waiting(&hub, &seed, from(1), &telling)
            .await,
        Ok(HelloAnswer::Welcome { .. })
    ));
    let expected = summary.with_consent(true);
    let listed = hub.pairing.agents().await.unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].summary, Some(expected.clone()));
    assert_eq!(
        hub.pairing.summary_of(&listed[0].record).await.unwrap(),
        Some(expected)
    );
}

/// A machine turned away because the intake is full is told so in a
/// refusal the machine accepts as its hub's, signed over this connection,
/// with a code of its own, never one that says to pair again.
#[tokio::test]
async fn a_full_intake_answers_a_signed_refusal_of_its_own() {
    let seed = machine_seed(1);
    let (hub, _) = waiting_hub().await;
    let now = hub.clock.now();
    for n in 0..INTAKE_LIMIT {
        let n = u8::try_from(n).unwrap();
        let taken = hub
            .registry
            .take_intake(
                &IntakeRequest {
                    agent_id: agent_id(100 + u128::from(n)),
                    key: agent_key(&SigningSeed::from_bytes([0x90 + n; KEY_BYTES])),
                    hostname: hostname(100 + u128::from(n)),
                    kind: BindingKind::TlsExporter,
                    from: from(100 + n),
                    counter: 1,
                    machine: None,
                },
                now,
            )
            .await
            .unwrap()
            .decided;
        assert!(taken.is_ok(), "{taken:?}");
    }
    let proving = Proving::opened(&hub, agent_id(1), 1).await;
    crate::test_log::capture_the_log();
    let refused = refused(
        proving
            .welcome_waiting(&hub, &seed, from(1), &hello(1))
            .await,
    );
    assert_eq!(refused.code.as_str(), "waiting-list-full");
    assert!(proving.holds(&refused));
    assert_eq!(
        warned(),
        [] as [String; 0],
        "no second computer is warned of"
    );
}

/// A machine refused because the intake is full tries again by itself, on
/// its sync's backoff, and waits once a place is free, as the refusal's
/// text tells it.
#[tokio::test]
async fn a_machine_refused_for_a_full_intake_waits_by_itself_once_a_place_is_free() {
    let old = hub(1);
    let identity = paired(&old, 1).await;
    let (hub, _) = rebuilt(&old, true, Hold::Running).await;
    // Twenty machines wait, each a minute short of its lapse.
    let began = hub.clock.now() - domain::fleet::PENDING_LIFE + SignedDuration::from_mins(1);
    for n in 0..INTAKE_LIMIT {
        let n = u8::try_from(n).unwrap();
        let taken = hub
            .registry
            .take_intake(
                &IntakeRequest {
                    agent_id: agent_id(100 + u128::from(n)),
                    key: agent_key(&SigningSeed::from_bytes([0x90 + n; KEY_BYTES])),
                    hostname: hostname(100 + u128::from(n)),
                    kind: BindingKind::TlsExporter,
                    from: from(100 + n),
                    counter: 1,
                    machine: None,
                },
                began,
            )
            .await
            .unwrap()
            .decided;
        assert!(taken.is_ok(), "{taken:?}");
    }
    let connector = Arc::new(LoopbackHubConnector::to(hub.pairing.clone()));
    let machine_clock = Arc::new(FakeClock::new(hub.clock.now()));
    let sync = crate::sync::SyncWithHub::new(
        connecting(identity, connector.clone()),
        Arc::new(crate::fakes::InMemoryOutbox::new(
            domain::fleet::OutboxEpoch::from_uuid(Uuid::from_u128(0xe1)),
        )),
        machine_clock.clone(),
        agent_id(1),
        hostname(1),
        None,
    );
    let waits = || async {
        hub.registry
            .intake(hub.clock.now())
            .await
            .unwrap()
            .entries
            .iter()
            .any(|entry| entry.agent_id == agent_id(1))
    };
    let watched = async {
        while sent_of(&connector, &hello_kind()).is_empty() {
            tokio::task::yield_now().await;
        }
        for _ in 0..10 {
            tokio::task::yield_now().await;
        }
        assert!(
            !waits().await,
            "the first Hello is refused: the list is full"
        );
        // The others lapse: a place is free.
        hub.clock.advance(SignedDuration::from_mins(1));
        for _ in 0..200 {
            if waits().await {
                return sent_of(&connector, &hello_kind()).len();
            }
            machine_clock.advance(crate::sync::LONGEST_BACKOFF);
            tokio::task::yield_now().await;
        }
        0
    };
    let running = std::pin::pin!(sync.run());
    let watched = std::pin::pin!(watched);
    let outcome = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        futures::future::select(running, watched),
    )
    .await;
    let Ok(futures::future::Either::Right((hellos, _))) = outcome else {
        panic!("the sync loop ended or timed out");
    };
    assert!(hellos >= 2, "it waits after trying again: {hellos} Hellos");
}

/// A removal kept between a waiting machine's proof and its `Hello` is
/// seen: under its ID with its key it is told, signed, that it was
/// removed; with its key removed under another ID its proof is refused,
/// signed; and nothing waits.
#[tokio::test]
async fn a_removal_between_the_proof_and_the_hello_is_seen() {
    let seed = machine_seed(1);
    let (hub, _) = waiting_hub().await;
    let proving = Proving::opened(&hub, agent_id(1), 1).await;
    assert_eq!(
        proving.prove(&hub, &seed, &seed).await,
        ProofAnswer::Waiting(agent_key(&seed))
    );
    removed(&hub, agent_id(1), 1).await;
    let told = refused(
        proving
            .welcome_waiting(&hub, &seed, from(1), &hello(1))
            .await,
    );
    assert_eq!(told.code.as_str(), "machine-removed");
    assert!(proving.holds(&told));
    let (hub, _) = waiting_hub().await;
    let proving = Proving::opened(&hub, agent_id(1), 1).await;
    assert_eq!(
        proving.prove(&hub, &seed, &seed).await,
        ProofAnswer::Waiting(agent_key(&seed))
    );
    removed(&hub, agent_id(7), 1).await;
    let told = refused(
        proving
            .welcome_waiting(&hub, &seed, from(1), &hello(1))
            .await,
    );
    assert_eq!(told.code.as_str(), "proof-refused");
    assert!(proving.holds(&told));
    assert_eq!(
        hub.registry.intake(hub.clock.now()).await.unwrap().entries,
        []
    );
}

/// A token pairing or an approval that registered the machine between its
/// proof and its `Hello` closes the connection unanswered: no refusal that
/// would send it to pair again, and nothing waits; its next connection
/// takes the registry's path.
#[tokio::test]
async fn a_machine_registered_between_its_proof_and_its_hello_is_left_unanswered() {
    let seed = machine_seed(1);
    let (hub, _) = waiting_hub().await;
    let proving = Proving::opened(&hub, agent_id(1), 1).await;
    assert_eq!(
        proving.prove(&hub, &seed, &seed).await,
        ProofAnswer::Waiting(agent_key(&seed))
    );
    let now = hub.clock.now();
    hub.registry.hold(AgentRecord {
        agent_id: agent_id(1),
        key: agent_key(&seed),
        hostname: hostname(1),
        status: AgentStatus::Pending { since: now },
        counter: 1,
        last_seen: now,
        zone: None,
        version: None,
    });
    let answer = proving
        .welcome_waiting(&hub, &seed, from(1), &hello(1))
        .await;
    assert!(answer.is_err(), "closed unanswered: {answer:?}");
    assert_eq!(hub.registry.intake(now).await.unwrap().entries, []);
}

/// The hold ending between a machine's proof and its `Hello` closes the
/// intake: the `Hello` decides, and is refused, signed, as a proof the hub
/// no longer takes.
#[tokio::test]
async fn the_hold_ending_between_the_proof_and_the_hello_refuses_the_proof() {
    let seed = machine_seed(1);
    let (hub, _) = waiting_hub().await;
    let proving = Proving::opened(&hub, agent_id(1), 1).await;
    assert_eq!(
        proving.prove(&hub, &seed, &seed).await,
        ProofAnswer::Waiting(agent_key(&seed))
    );
    hub.clock.advance(HOLD);
    let told = refused(
        proving
            .welcome_waiting(&hub, &seed, from(1), &hello(1))
            .await,
    );
    assert_eq!(told.code.as_str(), "proof-refused");
    assert!(proving.holds(&told));
    assert_eq!(
        hub.registry.intake(hub.clock.now()).await.unwrap().entries,
        []
    );
}

/// The fingerprint of computer `n`.
fn computer(n: u8) -> domain::fleet::MachineFingerprint {
    domain::fleet::MachineFingerprint::from_hex(&format!("{n:02x}").repeat(KEY_BYTES)).unwrap()
}

/// A `Hello` of machine `n` from computer `on`.
fn hello_on(n: u8, on: u8) -> domain::fleet::Hello {
    domain::fleet::Hello {
        machine: Some(computer(on)),
        ..hello(n)
    }
}

/// The lines the hub's pairing warned since this was last asked.
fn warned() -> Vec<String> {
    crate::test_log::logged_by("app::pairing")
        .into_iter()
        .filter(|(level, _)| *level == log::Level::Warn)
        .map(|(_, line)| line)
        .collect()
}

/// Machine `n`'s `Hello`, from computer `on`, answered on a connection of
/// its own, numbered `nonce`.
async fn waits(
    hub: &Hub,
    n: u8,
    on: u8,
    nonce: u8,
) -> (Proving, Result<HelloAnswer, MessageRefused>) {
    let proving = Proving::opened(hub, agent_id(u128::from(n)), nonce).await;
    let answer = proving
        .welcome_waiting(hub, &machine_seed(n), from(n), &hello_on(n, on))
        .await;
    (proving, answer)
}

/// Entries that lapsed are dropped by the take of the next waiting
/// machine's `Hello` and logged once: each it could read by its name, and
/// a count of those it couldn't.
#[tokio::test]
async fn lapsed_entries_are_dropped_by_the_next_take_and_logged_once() {
    let (hub, _) = waiting_hub().await;
    let began = hub.clock.now() - domain::fleet::PENDING_LIFE;
    let taken = hub
        .registry
        .take_intake(
            &IntakeRequest {
                agent_id: agent_id(2),
                key: agent_key(&machine_seed(2)),
                hostname: hostname(2),
                kind: BindingKind::TlsExporter,
                from: from(2),
                counter: 1,
                machine: None,
            },
            began,
        )
        .await
        .unwrap()
        .decided;
    assert!(taken.is_ok(), "{taken:?}");
    hub.registry.plant_unreadable_intake(began);
    crate::test_log::capture_the_log();
    let (_, answer) = waits(&hub, 1, 1, 1).await;
    assert!(
        matches!(answer, Ok(HelloAnswer::Welcome { .. })),
        "{answer:?}"
    );
    let logged = crate::test_log::logged_by("app::pairing");
    let lapsed: Vec<&(log::Level, String)> = logged
        .iter()
        .filter(|(_, line)| line.contains("waited 7 days") || line.contains("lapsed entries"))
        .collect();
    let [(log::Level::Info, named), (log::Level::Warn, counted)] = lapsed.as_slice() else {
        panic!("one line for each kind: {logged:?}");
    };
    assert!(
        named.contains(&agent_id(2).as_uuid().to_string()),
        "{named}"
    );
    assert!(counted.starts_with("the hub dropped 1 lapsed"), "{counted}");
    let read = hub.registry.intake(hub.clock.now()).await.unwrap();
    assert_eq!((read.entries.len(), read.unreadable), (1, 0));
    let (_, answer) = waits(&hub, 1, 1, 2).await;
    assert!(
        matches!(answer, Ok(HelloAnswer::Welcome { .. })),
        "{answer:?}"
    );
    assert!(
        !crate::test_log::logged_by("app::pairing")
            .iter()
            .any(|(_, line)| line.contains("waited 7 days") || line.contains("lapsed entries")),
        "logged once"
    );
}

/// A machine is announced to the browsers and logged as waiting when it
/// enters the intake, not again each time it reconnects while it waits.
#[tokio::test]
async fn a_waiting_machine_is_told_once_not_at_each_reconnect() {
    let (hub, told) = waiting_hub().await;
    crate::test_log::capture_the_log();
    for nonce in 1..=3 {
        let (_, answer) = waits(&hub, 1, 1, nonce).await;
        assert!(
            matches!(answer, Ok(HelloAnswer::Welcome { .. })),
            "{answer:?}"
        );
    }
    let pending = told
        .taken()
        .into_iter()
        .filter(|event| matches!(event, api::UiEvent::MachinePending { .. }))
        .count();
    assert_eq!(pending, 1);
    let waiting = crate::test_log::logged_by("app::pairing")
        .into_iter()
        .filter(|(_, line)| line.contains("waits for approval after the hub's recovery"))
        .count();
    assert_eq!(waiting, 1);
}

/// A second computer under a waiting machine's ID and key is refused each
/// time, signed, and warned of once.
#[tokio::test]
async fn a_second_computer_under_a_waiting_machine_is_warned_of_once() {
    let (hub, _) = waiting_hub().await;
    let (_, answer) = waits(&hub, 1, 1, 1).await;
    assert!(
        matches!(answer, Ok(HelloAnswer::Welcome { .. })),
        "{answer:?}"
    );
    crate::test_log::capture_the_log();
    for nonce in 2..=3 {
        let (proving, answer) = waits(&hub, 1, 2, nonce).await;
        let refused = refused(answer);
        assert_eq!(refused.code.as_str(), "identity-conflict");
        assert!(proving.holds(&refused));
    }
    let warned = warned();
    let [line] = warned.as_slice() else {
        panic!("warned once: {warned:?}");
    };
    assert!(
        line.contains("another computer waits for approval"),
        "{line}"
    );
}

/// A copy refused while its machine waited leaves the warning a copy of
/// the machine gets once the hub registered it: the two refusals are
/// warned of apart.
#[tokio::test]
async fn a_copy_refused_while_waiting_leaves_the_warning_of_one_refused_once_registered() {
    let (hub, _) = waiting_hub().await;
    let (_, answer) = waits(&hub, 1, 1, 1).await;
    assert!(
        matches!(answer, Ok(HelloAnswer::Welcome { .. })),
        "{answer:?}"
    );
    crate::test_log::capture_the_log();
    let (_, answer) = waits(&hub, 1, 2, 2).await;
    assert_eq!(refused(answer).code.as_str(), "identity-conflict");
    assert_eq!(warned().len(), 1, "the waiting copy is warned of");
    // Paired with a token under the same machine ID: its connections take
    // the registry's path, which takes the computer that comes first and
    // refuses the copy.
    let identity = paired(&hub, 1).await;
    let seed = identity.seed(SeedFile::AgentKey).await.unwrap().unwrap();
    crate::test_log::capture_the_log();
    for (on, nonce) in [(1, 3), (2, 4)] {
        let proving = Proving::opened(&hub, agent_id(1), nonce).await;
        let answer = proving.prove(&hub, &seed, &seed).await;
        let ProofAnswer::Proved(record) = answer else {
            panic!("the approved machine proves itself: {answer:?}");
        };
        let answer = hub
            .pairing
            .welcome(
                &proving.keys,
                &proving.handshake,
                &record,
                &proving.hello(&hello_on(1, on), 1, hello_kind(), &seed),
            )
            .await
            .unwrap();
        let taken = matches!(answer, Ok(HelloAnswer::Welcome { .. }));
        assert_eq!(taken, on == 1, "{answer:?}");
    }
    let warned = warned();
    let [line] = warned.as_slice() else {
        panic!("the registered copy is warned of: {warned:?}");
    };
    assert!(line.contains("the hub took another computer"), "{line}");
}

/// A machine whose own waiting entry the hub can't read is refused, signed,
/// as a second computer is, and a warning names it once, without its key
/// or where it connected from.
#[tokio::test]
async fn a_machine_whose_own_entry_cant_be_read_is_refused_and_warned_of_once() {
    let (hub, _) = waiting_hub().await;
    hub.registry.plant_unreadable_intake_under(
        agent_id(1),
        agent_key(&machine_seed(1)),
        hub.clock.now(),
    );
    crate::test_log::capture_the_log();
    for nonce in 1..=2 {
        let (proving, answer) = waits(&hub, 1, 1, nonce).await;
        let refused = refused(answer);
        assert_eq!(refused.code.as_str(), "identity-conflict");
        assert!(proving.holds(&refused));
    }
    let warned = warned();
    let [line] = warned.as_slice() else {
        panic!("warned once: {warned:?}");
    };
    assert!(line.contains("can't read the entry"), "{line}");
    assert!(line.contains(&agent_id(1).as_uuid().to_string()), "{line}");
}

/// An intake entry that can't be read, lapsed, never stops a registered
/// machine's connection nor a token pairing (plan review 1).
#[tokio::test]
async fn an_unreadable_lapsed_entry_stops_no_registered_machine() {
    let hub = hub(1);
    let identity = paired(&hub, 1).await;
    hub.registry
        .plant_unreadable_intake(hub.clock.now() - domain::fleet::PENDING_LIFE);
    let connector = Arc::new(LoopbackHubConnector::to(hub.pairing.clone()));
    let connected = connecting(identity, connector)
        .connect(agent_id(1), hostname(1), None)
        .await;
    assert!(connected.is_ok(), "{connected:?}");
    paired(&hub, 2).await;
    assert_eq!(hub.registry.agents().await.unwrap().len(), 2);
}

/// A waiting machine's connection, as the hub's transport steps it: its
/// `Connect` is challenged, its proof is taken with nothing sent back, its
/// `Hello` is answered with a signed `Welcome` that ends the session, so no
/// command or report can follow (I1, I9), and the entry counts where the
/// connection came from. A machine registered between its proof and its
/// `Hello` is closed unanswered.
#[tokio::test]
async fn a_waiting_machines_session_ends_at_its_welcome() {
    use crate::pairing::wire::{agent_envelope_frame, connect_frame, proof_frame};
    use crate::pairing::{HubStep, PROTOCOL_ERROR};

    let seed = machine_seed(1);
    let (hub, _) = waiting_hub().await;
    // Steps `id`'s `Connect` and proof on a session from `from`: the
    // session and the connection as the machine then holds it.
    let proved = |id: AgentId, from: IntakeFrom| {
        let hub = &hub;
        let seed = &seed;
        async move {
            let opened = Proving::opened(hub, id, 7).await;
            let mut session = hub
                .pairing
                .session(Some(LOOPBACK_EXPORTER), from)
                .await
                .unwrap();
            let step = hub
                .pairing
                .step(&mut session, &connect_frame(&opened.connect, None))
                .await;
            let HubStep::Reply(frame) = step else {
                panic!("a challenge: {step:?}");
            };
            let Ok(HubMessage::Challenge(challenge)) = hub_message(&frame) else {
                panic!("a challenge: {frame:?}");
            };
            let proving = Proving {
                challenge,
                ..opened
            };
            let step = hub
                .pairing
                .step(&mut session, &proof_frame(&proving.proof(seed, seed)))
                .await;
            assert!(matches!(step, HubStep::Wait), "{step:?}");
            (session, proving)
        }
    };
    let (mut session, proving) = proved(agent_id(1), from(5)).await;
    let first = proving.hello(&hello(1), 1, hello_kind(), &seed);
    let step = hub
        .pairing
        .step(&mut session, &agent_envelope_frame(&first))
        .await;
    let HubStep::Last(HubFrame::Signed { kind, .. }) = &step else {
        panic!("a last, signed Welcome: {step:?}");
    };
    assert_eq!(kind, "Welcome");
    assert_eq!(session.syncing_agent(), None);
    let next = proving.hello(&hello(1), 2, hello_kind(), &seed);
    assert!(matches!(
        hub.pairing
            .step(&mut session, &agent_envelope_frame(&next))
            .await,
        HubStep::Close(reason) if reason.as_str() == PROTOCOL_ERROR
    ));
    let read = hub.registry.intake(hub.clock.now()).await.unwrap();
    let [entry] = read.entries.as_slice() else {
        panic!("one machine waits: {read:?}");
    };
    assert_eq!((entry.agent_id, entry.from), (agent_id(1), from(5)));

    let (mut session, proving) = proved(agent_id(2), from(6)).await;
    let now = hub.clock.now();
    hub.registry.hold(AgentRecord {
        agent_id: agent_id(2),
        key: agent_key(&seed),
        hostname: hostname(2),
        status: AgentStatus::Pending { since: now },
        counter: 1,
        last_seen: now,
        zone: None,
        version: None,
    });
    let first = proving.hello(&hello(2), 1, hello_kind(), &seed);
    let step = hub
        .pairing
        .step(&mut session, &agent_envelope_frame(&first))
        .await;
    // The hub read the `Hello` and knows why it won't take it: a refusal,
    // not a skew, so it closes `protocol-error` and records nothing
    // (#2031).
    assert!(
        matches!(&step, HubStep::Close(reason) if reason.as_str() == PROTOCOL_ERROR),
        "closed unanswered: {step:?}"
    );
    assert_eq!(hub.pairing.refused_connection(agent_id(2)), None);
}

mod approval;
mod summary;
