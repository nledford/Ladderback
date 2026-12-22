//! Tests of the handshake: an agent's proof, its welcome or refusal, its computer's fingerprint and the hub's addresses.

use super::*;
use api::UiEvent;
use domain::maintenance::OldHubGone;
use futures::StreamExt as _;

use crate::ports::EventBus as _;

/// A paired agent proves itself and is told the hub holds it pending; the
/// hub keeps the counter of this connection and when it saw the agent
/// (decision 120, "The handshake").
#[tokio::test]
async fn a_paired_agent_is_welcomed_pending_and_its_counter_kept() {
    let hub = hub(1);
    let identity = paired(&hub, 1).await;
    let before = hub.registry.agent(agent_id(1)).await.unwrap().unwrap();
    hub.clock.advance(SignedDuration::from_secs(60));
    let connector = Arc::new(LoopbackHubConnector::to(hub.pairing.clone()));
    let connected = connecting(identity.clone(), connector.clone())
        .connect(agent_id(1), hostname(1), None)
        .await
        .unwrap();
    let seed = identity.seed(SeedFile::AgentKey).await.unwrap().unwrap();
    assert_eq!(
        connected,
        Connected {
            approval: Approval::Pending,
            pin: identity.pin().await.unwrap().unwrap(),
            agent_key: agent_key(&seed),
            new_epoch: false,
        }
    );
    let after = hub.registry.agent(agent_id(1)).await.unwrap().unwrap();
    assert_eq!(after.counter, before.counter + 1);
    assert_eq!(after.last_seen, hub.clock.now());
    assert_eq!(after.status, before.status);
    let kinds: Vec<_> = connector
        .sent()
        .iter()
        .map(
            |text| match agent_message(&AgentFrame::from_text(text).unwrap()) {
                Ok(AgentMessage::Connect(_)) => "connect",
                Ok(AgentMessage::Proof(proof)) => {
                    // The machine names its own key, not the hub's
                    // (decision 203, item 2).
                    assert_eq!(proof.agent_key, agent_key(&seed));
                    "proof"
                }
                Ok(AgentMessage::Signed(envelope)) if envelope.kind == hello_kind() => "hello",
                other => panic!("{other:?}"),
            },
        )
        .collect();
    assert_eq!(kinds, ["connect", "proof", "hello"]);
}

/// An agent a person approved is told so.
#[tokio::test]
async fn an_approved_agent_is_welcomed_approved() {
    let hub = hub(1);
    let identity = paired(&hub, 1).await;
    let waiting = hub.registry.agent(agent_id(1)).await.unwrap().unwrap();
    hub.pairing.approve(&waiting).await.unwrap().unwrap();
    let connector = Arc::new(LoopbackHubConnector::to(hub.pairing.clone()));
    let connected = connecting(identity, connector)
        .connect(agent_id(1), hostname(1), None)
        .await
        .unwrap();
    assert_eq!(connected.approval, Approval::Approved);
    assert!(matches!(
        hub.registry
            .agent(agent_id(1))
            .await
            .unwrap()
            .unwrap()
            .status,
        AgentStatus::Approved { .. }
    ));
}

/// The key files of `inner`, counting each write of the pin and running
/// `after_write` once each is written.
pub(super) struct CountingPinWrites {
    pub(super) inner: Arc<InMemoryIdentity>,
    pub(super) writes: std::sync::atomic::AtomicUsize,
    pub(super) after_write: Option<Box<dyn Fn() + Send + Sync>>,
}

#[async_trait]
impl crate::ports::Identity for CountingPinWrites {
    async fn seed(
        &self,
        file: SeedFile,
    ) -> Result<Option<SigningSeed>, crate::ports::IdentityError> {
        self.inner.seed(file).await
    }

    async fn keep_seed(
        &self,
        file: SeedFile,
        seed: SigningSeed,
    ) -> Result<SigningSeed, crate::ports::IdentityError> {
        self.inner.keep_seed(file, seed).await
    }

    async fn forget_recovery_seed(&self) -> Result<(), crate::ports::IdentityError> {
        self.inner.forget_recovery_seed().await
    }

    async fn recovery_seed_made(&self) -> Result<Option<Timestamp>, crate::ports::IdentityError> {
        self.inner.recovery_seed_made().await
    }

    async fn renew_agent_key(&self, seed: SigningSeed) -> Result<(), crate::ports::IdentityError> {
        self.inner.renew_agent_key(seed).await
    }

    async fn recovery_key(&self) -> Result<Option<PublicKey>, crate::ports::IdentityError> {
        self.inner.recovery_key().await
    }

    async fn keep_recovery_key(
        &self,
        key: PublicKey,
    ) -> Result<PublicKey, crate::ports::IdentityError> {
        self.inner.keep_recovery_key(key).await
    }

    async fn tls_key(&self) -> Result<Option<domain::fleet::TlsKey>, crate::ports::IdentityError> {
        self.inner.tls_key().await
    }

    async fn keep_tls_key(
        &self,
        key: domain::fleet::TlsKey,
    ) -> Result<domain::fleet::TlsKey, crate::ports::IdentityError> {
        self.inner.keep_tls_key(key).await
    }

    async fn pin(&self) -> Result<Option<domain::fleet::HubPin>, crate::ports::IdentityError> {
        self.inner.pin().await
    }

    async fn write_pin(
        &self,
        pin: &domain::fleet::HubPin,
    ) -> Result<(), crate::ports::IdentityError> {
        self.writes
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        self.inner.write_pin(pin).await?;
        if let Some(after_write) = &self.after_write {
            after_write();
        }
        Ok(())
    }

    async fn forget_pin(&self) -> Result<(), crate::ports::IdentityError> {
        self.inner.forget_pin().await
    }

    async fn begin_attempt(&self) -> Result<crate::ports::Attempt, crate::ports::IdentityError> {
        self.inner.begin_attempt().await
    }
    async fn recoveries(
        &self,
    ) -> Result<domain::fleet::HubRecoveries, crate::ports::IdentityError> {
        self.inner.recoveries().await
    }

    async fn write_recoveries(
        &self,
        recoveries: &domain::fleet::HubRecoveries,
    ) -> Result<(), crate::ports::IdentityError> {
        self.inner.write_recoveries(recoveries).await
    }

    async fn stage_seed(
        &self,
        file: SeedFile,
        seed: &SigningSeed,
    ) -> Result<(), crate::ports::IdentityError> {
        self.inner.stage_seed(file, seed).await
    }

    async fn staged_seed(
        &self,
        file: SeedFile,
    ) -> Result<Option<SigningSeed>, crate::ports::IdentityError> {
        self.inner.staged_seed(file).await
    }

    async fn promote_seed(&self, file: SeedFile) -> Result<(), crate::ports::IdentityError> {
        self.inner.promote_seed(file).await
    }

    async fn discard_staged_seed(&self, file: SeedFile) -> Result<(), crate::ports::IdentityError> {
        self.inner.discard_staged_seed(file).await
    }

    async fn replace_recovery_key(
        &self,
        key: PublicKey,
    ) -> Result<(), crate::ports::IdentityError> {
        self.inner.replace_recovery_key(key).await
    }

    async fn recovery_hold(
        &self,
    ) -> Result<Option<domain::fleet::RecoveryHold>, crate::ports::IdentityError> {
        self.inner.recovery_hold().await
    }

    async fn write_recovery_hold(
        &self,
        hold: &domain::fleet::RecoveryHold,
    ) -> Result<(), crate::ports::IdentityError> {
        self.inner.write_recovery_hold(hold).await
    }
}

/// A welcome at the generation the pin already holds writes no pin: the
/// key files are written only when the hub's pin changes.
#[tokio::test]
async fn a_welcome_at_the_pins_own_generation_writes_no_pin() {
    let hub = hub(1);
    let identity = approved(&hub).await;
    let pinned = identity.pin().await.unwrap();
    let counting = Arc::new(CountingPinWrites {
        inner: identity.clone(),
        writes: std::sync::atomic::AtomicUsize::new(0),
        after_write: None,
    });
    let connector = Arc::new(LoopbackHubConnector::to(hub.pairing.clone()));
    let connected = ConnectToHub::new(
        counting.clone(),
        Arc::new(FakeSigning),
        Arc::new(SeededRandom::new(77)),
        Arc::new(FakeClock::new(
            Timestamp::from_second(1_800_000_030).unwrap(),
        )),
        connector,
        "0.5.0-agent".to_owned(),
        None,
    )
    .connect(agent_id(1), hostname(1), None)
    .await
    .unwrap();
    assert_eq!(connected.approval, Approval::Approved);
    assert_eq!(counting.writes.load(std::sync::atomic::Ordering::SeqCst), 0);
    assert_eq!(identity.pin().await.unwrap(), pinned);
}

/// A channel shows its sequence numbers in a log and leaves out its keys.
#[tokio::test]
async fn a_channel_shows_its_sequence_numbers_and_no_key() {
    let hub = hub_with(1, |pairing| pairing);
    let identity = paired(&hub, 1).await;
    let connector = Arc::new(LoopbackHubConnector::to(hub.pairing.clone()));
    let (_, channel) = connecting(identity, connector)
        .connect_channel(agent_id(1), hostname(1), None, None)
        .await
        .unwrap();
    let next = domain::fleet::FIRST_SEQUENCE + 1;
    assert_eq!(
        format!("{channel:?}"),
        format!("AgentChannel {{ next_sent: {next}, next_received: {next}, .. }}")
    );
}

/// An acknowledgement the hub never sent is never taken: a link the hub
/// drops before its plans or heartbeat acknowledgement ends the wait for
/// it with the link's failure.
#[tokio::test]
async fn a_link_dropped_before_an_acknowledgement_fails_the_wait_for_it() {
    use crate::pairing::ChannelError;

    let hub = hub_with(1, |pairing| pairing);
    let identity = approved(&hub).await;
    for kind in ["plans", "heartbeat"] {
        let connector = Arc::new(LoopbackHubConnector::to(hub.pairing.clone()));
        let (_, mut channel) = connecting(identity.clone(), connector.clone())
            .connect_channel(agent_id(1), hostname(1), None, None)
            .await
            .unwrap();
        connector.drop_links().await;
        let waited = if kind == "plans" {
            channel.receive_plans_ack().await
        } else {
            channel.receive_heartbeat_ack().await.map(|_| ())
        };
        assert!(
            matches!(waited, Err(ChannelError::Link(_))),
            "{kind}: {waited:?}"
        );
    }
}

/// The hub logs an approved agent's first connection since its approval
/// once, even when the approval lands while the hub checks that
/// connection's proof, after it read the agent and before it kept the
/// proof (#1342).
#[tokio::test]
async fn an_approval_during_a_proof_logs_the_first_connection_once() {
    let hub = hub(1);
    let identity = paired(&hub, 1).await;
    hub.clock.advance(SignedDuration::from_secs(30));
    hub.registry.approves_before_next_proof(hub.clock.now());
    let connector = Arc::new(LoopbackHubConnector::to(hub.pairing.clone()));
    crate::test_log::capture_the_log();
    for _ in 0..2 {
        hub.clock.advance(SignedDuration::from_secs(30));
        let connected = connecting(identity.clone(), connector.clone())
            .connect(agent_id(1), hostname(1), None)
            .await
            .unwrap();
        assert_eq!(connected.approval, Approval::Approved);
    }
    let logged = crate::test_log::logged_by("app::pairing");
    let first: Vec<_> = logged
        .iter()
        .filter(|(_, line)| line.contains("its first connection since it was approved"))
        .collect();
    assert_eq!(first.len(), 1, "{logged:?}");
}

/// A machine with no pin, or no agent key, never connects.
#[tokio::test]
async fn a_machine_never_paired_connects_to_nothing() {
    let hub = hub(1);
    let paired_one = paired(&hub, 1).await;
    let pin_only = Arc::new(InMemoryIdentity::default());
    pin_only
        .write_pin(&paired_one.pin().await.unwrap().unwrap())
        .await
        .unwrap();
    for identity in [Arc::new(InMemoryIdentity::default()), pin_only] {
        let connector = Arc::new(LoopbackHubConnector::to(hub.pairing.clone()));
        let failure = connecting(identity, connector.clone())
            .connect(agent_id(2), hostname(2), None)
            .await;
        assert_eq!(failure, Err(ConnectFailure::NotPaired));
        assert!(connector.routes().is_empty());
    }
}

/// A hub with another key than the pinned one gets the agent's `Connect`
/// and nothing after it.
#[tokio::test]
async fn another_hub_gets_no_proof() {
    let pinned = hub(1);
    let identity = paired(&pinned, 1).await;
    let other = hub(2);
    let connector = Arc::new(LoopbackHubConnector::to(other.pairing.clone()));
    let failure = connecting(identity, connector.clone())
        .connect(agent_id(1), hostname(1), None)
        .await;
    assert_eq!(
        failure,
        Err(ConnectFailure::Challenge(ChallengeRefused::HubKeyMismatch))
    );
    assert_eq!(connector.sent().len(), 1);
}

/// An agent the hub never registered, and another key under a registered
/// agent's ID, get the same signed refusal, and the hub keeps its record
/// as it was.
#[tokio::test]
async fn an_unknown_agent_and_another_key_get_one_signed_refusal() {
    let hub = hub(1);
    let identity = paired(&hub, 1).await;
    let stranger = with_pin_of(&identity).await;
    let before = hub.registry.agents().await.unwrap();
    for id in [agent_id(9), agent_id(1)] {
        let connector = Arc::new(LoopbackHubConnector::to(hub.pairing.clone()));
        let failure = connecting(stranger.clone(), connector)
            .connect(id, hostname(9), None)
            .await;
        let Err(ConnectFailure::Refused(refused)) = failure else {
            panic!("{failure:?}");
        };
        assert_eq!(refused.code.as_str(), "proof-refused");
        assert_eq!(refused.holder, None);
    }
    assert_eq!(hub.registry.agents().await.unwrap(), before);
}

/// Only a refusal as a second computer stands the machine refused by its
/// hub: another signed refusal, as a key the hub doesn't hold gets, leaves
/// it as it was (#1462).
#[tokio::test]
async fn only_a_signed_identity_conflict_stands_the_machine_refused() {
    use crate::machine::{MachineStanding, Standing};
    use crate::sync::{SyncFailure, SyncWithHub};
    use domain::fleet::OutboxEpoch;

    let hub = hub(1);
    let identity = paired(&hub, 1).await;
    let stranger = with_pin_of(&identity).await;
    let standing = Arc::new(MachineStanding::new(Standing::Same));
    let sync = SyncWithHub::new(
        connecting(
            stranger,
            Arc::new(LoopbackHubConnector::to(hub.pairing.clone())),
        ),
        Arc::new(crate::fakes::InMemoryOutbox::new(OutboxEpoch::from_uuid(
            Uuid::from_u128(0xe1),
        ))),
        Arc::new(FakeClock::new(
            Timestamp::from_second(1_800_000_030).unwrap(),
        )),
        agent_id(1),
        hostname(1),
        None,
    )
    .with_standing(standing.clone());
    let failure = sync.sync_once().await;
    let Err(SyncFailure::Connect(ConnectFailure::Refused(refused))) = failure else {
        panic!("{failure:?}");
    };
    assert_eq!(refused.code.as_str(), "proof-refused");
    assert_eq!(standing.get(), Standing::Same);
}

/// Only the paired hub's signed `machine-removed` stands the machine removed
/// by its hub, so it may take a new machine ID: the same refusal with a
/// signature the hub didn't make leaves it as it was (#1489).
#[tokio::test]
async fn only_a_signed_agent_removed_stands_the_machine_removed() {
    use crate::machine::{MachineStanding, Standing};
    use crate::sync::{SyncFailure, SyncWithHub};
    use domain::fleet::OutboxEpoch;

    let hub = hub(1);
    let identity = paired(&hub, 1).await;
    let record = hub.registry.agent(agent_id(1)).await.unwrap().unwrap();
    hub.registry
        .remove(
            agent_id(1),
            record.key,
            domain::fleet::Leaving::Removed,
            hub.clock.now(),
        )
        .await
        .unwrap()
        .unwrap();
    let standing = Arc::new(MachineStanding::new(Standing::Same));
    let connector = Arc::new(LoopbackHubConnector::to(hub.pairing.clone()));
    let sync = SyncWithHub::new(
        connecting(identity.clone(), connector.clone()),
        Arc::new(crate::fakes::InMemoryOutbox::new(OutboxEpoch::from_uuid(
            Uuid::from_u128(0xe1),
        ))),
        Arc::new(FakeClock::new(
            Timestamp::from_second(1_800_000_030).unwrap(),
        )),
        agent_id(1),
        hostname(1),
        None,
    )
    .with_standing(standing.clone());

    connector.forge_refusals();
    let failure = sync.sync_once().await;
    assert!(
        matches!(failure, Err(SyncFailure::Connect(ConnectFailure::Unsigned))),
        "{failure:?}"
    );
    assert_eq!(standing.get(), Standing::Same);

    let signed = Arc::new(LoopbackHubConnector::to(hub.pairing.clone()));
    let sync = SyncWithHub::new(
        connecting(identity, signed),
        Arc::new(crate::fakes::InMemoryOutbox::new(OutboxEpoch::from_uuid(
            Uuid::from_u128(0xe1),
        ))),
        Arc::new(FakeClock::new(
            Timestamp::from_second(1_800_000_030).unwrap(),
        )),
        agent_id(1),
        hostname(1),
        None,
    )
    .with_standing(standing.clone());
    let failure = sync.sync_once().await;
    let Err(SyncFailure::Connect(ConnectFailure::Refused(refused))) = failure else {
        panic!("{failure:?}");
    };
    assert_eq!(refused.code.as_str(), "machine-removed");
    assert_eq!(standing.get(), Standing::RemovedByHub);
}

/// The `Hello` carries the fingerprint of the computer the agent runs on,
/// under its ID, and never the identifier itself (decision 150).
#[tokio::test]
async fn a_hello_carries_this_computers_fingerprint_under_the_agents_id() {
    let hub = hub(1);
    let identity = paired(&hub, 1).await;
    let connector = Arc::new(LoopbackHubConnector::to(hub.pairing.clone()));
    connecting_on(identity, connector.clone(), Some(identifier(1)))
        .connect(agent_id(1), hostname(1), None)
        .await
        .unwrap();
    let told: Vec<_> = connector
        .sent()
        .iter()
        .filter_map(
            |text| match agent_message(&AgentFrame::from_text(text).unwrap()) {
                Ok(AgentMessage::Signed(envelope)) if envelope.kind == hello_kind() => {
                    Some(read_hello(&envelope.payload).unwrap().machine)
                }
                _ => None,
            },
        )
        .collect();
    assert_eq!(
        told,
        [Some(MachineFingerprint::of(agent_id(1), &identifier(1)))]
    );
    assert!(
        connector
            .sent()
            .iter()
            .all(|text| !text.contains(identifier(1).as_str())),
        "the identifier stays on the computer"
    );
}

/// The hostnames the `Hello`s sent on `connector` carry.
fn hello_hostnames(connector: &LoopbackHubConnector) -> Vec<Hostname> {
    connector
        .sent()
        .iter()
        .filter_map(
            |text| match agent_message(&AgentFrame::from_text(text).unwrap()) {
                Ok(AgentMessage::Signed(envelope)) if envelope.kind == hello_kind() => {
                    Some(read_hello(&envelope.payload).unwrap().hostname)
                }
                _ => None,
            },
        )
        .collect()
}

/// The `Hello` carries the name the machine paired under, which its pin
/// keeps, not the computer's own, so a rebuilt hub holds it waiting under
/// that name; a pin kept before it was carries the computer's (#2179).
#[tokio::test]
async fn a_hello_carries_the_name_the_machine_paired_under() {
    let hub = hub(1);
    let identity = paired(&hub, 1).await;
    let computer = Hostname::parse("the-computer").unwrap();
    let connector = Arc::new(LoopbackHubConnector::to(hub.pairing.clone()));
    connecting(identity.clone(), connector.clone())
        .connect(agent_id(1), computer.clone(), None)
        .await
        .unwrap();
    assert_eq!(hello_hostnames(&connector), [hostname(1)]);

    let text = identity.pin().await.unwrap().unwrap().to_text();
    let older: String = text
        .lines()
        .filter(|line| !line.starts_with("paired-as"))
        .map(|line| format!("{line}\n"))
        .collect();
    identity
        .write_pin(&HubPin::parse(&older).unwrap())
        .await
        .unwrap();
    let connector = Arc::new(LoopbackHubConnector::to(hub.pairing.clone()));
    connecting(identity, connector.clone())
        .connect(agent_id(1), computer.clone(), None)
        .await
        .unwrap();
    assert_eq!(hello_hostnames(&connector), [computer]);
}

/// A second computer under one agent's ID, as a copied data folder makes,
/// is refused with a signed `identity-conflict`, keeps neither its reports,
/// its zone nor its statement that the hub it left is gone on the hub, and
/// is flagged and warned of once; the first computer is taken as before
/// (I1, I6; decisions 150 and 217).
#[tokio::test]
async fn a_second_computer_under_one_id_is_refused_and_the_first_kept() {
    let hub = hub(1);
    let identity = paired(&hub, 1).await;
    let waiting = hub.registry.agent(agent_id(1)).await.unwrap().unwrap();
    hub.pairing.approve(&waiting).await.unwrap().unwrap();
    let copy = copied(&identity).await;
    let connect = |identity: &Arc<InMemoryIdentity>,
                   n: u128,
                   zone: Option<MachineZone>,
                   statement: Option<OldHubGone>| {
        let connector = Arc::new(LoopbackHubConnector::to(hub.pairing.clone()));
        let identity = identity.clone();
        async move {
            connecting_on(identity, connector, Some(identifier(n)))
                .connect_stating(
                    agent_id(1),
                    hostname(1),
                    zone,
                    None,
                    None,
                    AfterLeaving {
                        old_hub_gone: statement,
                        held: None,
                    },
                )
                .await
                .map(|(connected, _)| connected)
        }
    };
    let first = connect(&identity, 1, None, None).await.unwrap();
    assert_eq!(first.approval, Approval::Approved);
    crate::test_log::capture_the_log();
    let berlin = MachineZone::parse("Europe/Berlin").ok();
    let statement = OldHubGone {
        hub: None,
        stated_at: Timestamp::from_second(1_800_000_000).unwrap(),
        hold_until: None,
    };
    for _ in 0..2 {
        hub.clock.advance(SignedDuration::from_secs(60));
        let failure = connect(&copy, 2, berlin.clone(), Some(statement)).await;
        let Err(ConnectFailure::Refused(refused)) = failure else {
            panic!("{failure:?}");
        };
        assert_eq!(refused.code.as_str(), "identity-conflict");
        assert_eq!(refused.holder, None);
    }
    let held = hub.registry.agent(agent_id(1)).await.unwrap().unwrap();
    assert_eq!(held.zone, None, "the copy's zone isn't kept");
    assert!(
        hub.registry.old_hubs_gone().await.unwrap().is_empty(),
        "the copy's statement isn't kept"
    );
    let listed = hub.pairing.agents().await.unwrap();
    assert_eq!(listed[0].second_machine_at, Some(hub.clock.now()));
    assert_eq!(listed[0].old_hub_gone, None);
    let again = connect(&identity, 1, None, None).await.unwrap();
    assert_eq!(again.approval, Approval::Approved, "the first is taken");
    let logged = crate::test_log::logged_by("app::pairing");
    assert!(
        !logged.iter().any(|(_, line)| line.contains("is gone")),
        "{logged:?}"
    );
    let warned: Vec<_> = logged
        .iter()
        .filter(|(level, line)| *level == log::Level::Warn && line.contains("second computer"))
        .collect();
    assert_eq!(warned.len(), 1, "{logged:?}");
    assert!(
        warned[0].1.contains(&agent_id(1).as_uuid().to_string()),
        "{warned:?}"
    );
    assert!(
        warned[0]
            .1
            .contains(&format!("pairing-token --forget-computer {}", hostname(1))),
        "the line names the way back: {warned:?}"
    );
}

/// The hub logs a statement that the hub a machine left is gone the first
/// time it hears it, not again at each connection, and once more for
/// another statement (#2078).
#[tokio::test]
async fn a_statement_is_logged_once_and_another_logged_again() {
    let hub = hub(1);
    let identity = paired(&hub, 1).await;
    let said = |seconds: i64| OldHubGone {
        hub: None,
        stated_at: Timestamp::from_second(seconds).unwrap(),
        hold_until: None,
    };
    crate::test_log::capture_the_log();
    for statement in [
        said(1_800_000_000),
        said(1_800_000_000),
        said(1_800_000_010),
    ] {
        hub.clock.advance(SignedDuration::from_secs(60));
        let connector = Arc::new(LoopbackHubConnector::to(hub.pairing.clone()));
        connecting(identity.clone(), connector)
            .connect_stating(
                agent_id(1),
                hostname(1),
                None,
                None,
                None,
                AfterLeaving {
                    old_hub_gone: Some(statement),
                    held: None,
                },
            )
            .await
            .unwrap();
    }
    let logged = crate::test_log::logged_by("app::pairing");
    let told: Vec<_> = logged
        .iter()
        .filter(|(level, line)| *level == log::Level::Info && line.contains("is gone"))
        .collect();
    assert_eq!(told.len(), 2, "{logged:?}");
    assert!(told[0].1.contains("at 2027-01-15T08:00:00Z"), "{told:?}");
    assert!(told[1].1.contains("at 2027-01-15T08:00:10Z"), "{told:?}");
}

/// A statement that names the hub hearing it as the one gone is neither
/// kept nor logged: a hub isn't told it is gone (#2078).
#[tokio::test]
async fn a_statement_naming_the_hub_hearing_it_keeps_nothing() {
    let hub = hub(1);
    let identity = paired(&hub, 1).await;
    let keys = hub.pairing.keys().await.unwrap();
    let statement = OldHubGone {
        hub: Some(*keys.key()),
        stated_at: Timestamp::from_second(1_800_000_000).unwrap(),
        hold_until: None,
    };
    crate::test_log::capture_the_log();
    hub.clock.advance(SignedDuration::from_secs(60));
    let connector = Arc::new(LoopbackHubConnector::to(hub.pairing.clone()));
    connecting(identity, connector)
        .connect_stating(
            agent_id(1),
            hostname(1),
            None,
            None,
            None,
            AfterLeaving {
                old_hub_gone: Some(statement),
                held: None,
            },
        )
        .await
        .unwrap();
    assert!(hub.registry.old_hubs_gone().await.unwrap().is_empty());
    assert_eq!(hub.pairing.agents().await.unwrap()[0].old_hub_gone, None);
    let logged = crate::test_log::logged_by("app::pairing");
    assert!(
        !logged.iter().any(|(_, line)| line.contains("is gone")),
        "{logged:?}"
    );
}

/// The browsers are told of a statement the hub keeps, so a page listing
/// its machines reads them again; not of one heard again, nor of one
/// naming the hub hearing it (#2078).
#[tokio::test]
async fn a_new_statement_is_told_to_the_browsers_and_one_heard_again_is_not() {
    let bus = Arc::new(crate::event_bus::BroadcastEventBus::new());
    let hub = hub_with(1, |pairing| pairing.with_events(bus.clone()));
    let mut events = bus.subscribe().await;
    let identity = paired(&hub, 1).await;
    let own = *hub.pairing.keys().await.unwrap().key();
    let said = |hub: Option<PublicKey>, seconds: i64| OldHubGone {
        hub,
        stated_at: Timestamp::from_second(seconds).unwrap(),
        hold_until: None,
    };
    for statement in [
        said(None, 1_800_000_000),
        said(None, 1_800_000_000),
        said(Some(own), 1_800_000_010),
        said(None, 1_800_000_020),
    ] {
        hub.clock.advance(SignedDuration::from_secs(60));
        let connector = Arc::new(LoopbackHubConnector::to(hub.pairing.clone()));
        connecting(identity.clone(), connector)
            .connect_stating(
                agent_id(1),
                hostname(1),
                None,
                None,
                None,
                AfterLeaving {
                    old_hub_gone: Some(statement),
                    held: None,
                },
            )
            .await
            .unwrap();
    }
    let noted = UiEvent::MachineNoted {
        machine: agent_id(1).as_uuid().to_string(),
    };
    let mut told = Vec::new();
    while let Some(Some(event)) = futures::FutureExt::now_or_never(events.next()) {
        told.push(event);
    }
    assert_eq!(
        told.iter().filter(|event| **event == noted).count(),
        2,
        "{told:?}"
    );
}

/// The way back for a machine refused as a second computer: a person at the
/// hub forgets the computer it took under the ID, and the next one to
/// connect is taken in its place; the one forgotten is then the second
/// (decision 150).
#[tokio::test]
async fn a_forgotten_computer_lets_the_next_one_be_taken_in_its_place() {
    let hub = hub(1);
    let identity = paired(&hub, 1).await;
    let waiting = hub.registry.agent(agent_id(1)).await.unwrap().unwrap();
    hub.pairing.approve(&waiting).await.unwrap().unwrap();
    let copy = copied(&identity).await;
    let connect = |identity: &Arc<InMemoryIdentity>, n: u128| {
        let connector = Arc::new(LoopbackHubConnector::to(hub.pairing.clone()));
        let identity = identity.clone();
        async move {
            connecting_on(identity, connector, Some(identifier(n)))
                .connect(agent_id(1), hostname(1), None)
                .await
        }
    };
    connect(&identity, 1).await.unwrap();
    assert!(connect(&copy, 2).await.is_err());
    crate::test_log::capture_the_log();
    let held = hub.registry.agent(agent_id(1)).await.unwrap().unwrap();
    hub.pairing.forget_machine(&held).await.unwrap();
    let listed = hub.pairing.agents().await.unwrap();
    assert_eq!(listed[0].second_machine_at, None);
    let taken = connect(&copy, 2).await.unwrap();
    assert_eq!(taken.approval, Approval::Approved);
    let failure = connect(&identity, 1).await;
    let Err(ConnectFailure::Refused(refused)) = failure else {
        panic!("{failure:?}");
    };
    assert_eq!(refused.code.as_str(), "identity-conflict");
    let logged = crate::test_log::logged_by("app::pairing");
    assert!(
        logged.iter().any(|(level, line)| *level == log::Level::Info
            && line.contains("forgot the computer")
            && line.contains(&agent_id(1).as_uuid().to_string())),
        "{logged:?}"
    );
}

/// A computer whose identifier can't be read tells no fingerprint, and is
/// taken: nothing can be told of it (decision 144).
#[tokio::test]
async fn a_computer_that_tells_no_fingerprint_is_taken() {
    let hub = hub(1);
    let identity = paired(&hub, 1).await;
    let first = Arc::new(LoopbackHubConnector::to(hub.pairing.clone()));
    connecting_on(identity.clone(), first, Some(identifier(1)))
        .connect(agent_id(1), hostname(1), None)
        .await
        .unwrap();
    let untold = Arc::new(LoopbackHubConnector::to(hub.pairing.clone()));
    let connected = connecting_on(copied(&identity).await, untold, None)
        .connect(agent_id(1), hostname(1), None)
        .await
        .unwrap();
    assert_eq!(connected.approval, Approval::Pending);
    let listed = hub.pairing.agents().await.unwrap();
    assert_eq!(listed[0].second_machine_at, None);
}

/// The hub's new address in these tests; the token's is
/// `https://hub.example:9443`.
fn new_address() -> HubAddress {
    HubAddress::parse("https://hub-new.example:9443").unwrap()
}

/// The host and port of each route connected to, in order.
pub(super) fn hosts(connector: &LoopbackHubConnector) -> Vec<String> {
    connector
        .routes()
        .into_iter()
        .map(|route| format!("{}:{}", route.host, route.port))
        .collect()
}

pub(super) fn proofs(connector: &LoopbackHubConnector) -> usize {
    connector
        .sent()
        .iter()
        .filter(|text| matches!(AgentFrame::from_text(text), Ok(AgentFrame::Proof { .. })))
        .count()
}

/// Decision 120, "Addresses and the transport statement": an address the
/// person gives is kept once the pinned hub proved itself there, and tried
/// first from then on; the token's address stays the fallback.
#[tokio::test]
async fn an_address_the_person_gave_is_kept_once_the_hub_proves_itself_there() {
    let hub = hub(1);
    let identity = paired(&hub, 1).await;
    let moved =
        || Arc::new(LoopbackHubConnector::to(hub.pairing.clone()).only_at("hub-new.example", 9443));
    let given = moved();
    let connected = connecting(identity.clone(), given.clone())
        .connect_at(agent_id(1), hostname(1), None, new_address(), None)
        .await
        .unwrap();
    assert_eq!(connected.approval, Approval::Pending);
    let pin = identity.pin().await.unwrap().unwrap();
    assert_eq!(pin.given_address, Some(new_address()));
    assert_eq!(connected.pin, pin);
    assert_eq!(hosts(&given), ["hub-new.example:9443"]);
    let again = moved();
    connecting(identity.clone(), again.clone())
        .connect(agent_id(1), hostname(1), None)
        .await
        .unwrap();
    // Tried first; the token's is tried after it only for a recovery.
    assert_eq!(hosts(&again), ["hub-new.example:9443", "hub.example:9443"]);
    let back = Arc::new(LoopbackHubConnector::to(hub.pairing.clone()).only_at("hub.example", 9443));
    connecting(identity, back.clone())
        .connect(agent_id(1), hostname(1), None)
        .await
        .unwrap();
    assert_eq!(hosts(&back), ["hub-new.example:9443", "hub.example:9443"]);
    assert_eq!(proofs(&back), 1);
}

/// An address where the pinned hub doesn't prove itself is not kept:
/// another hub's, or one where nothing answers. The agent tries only the
/// address it was given.
#[tokio::test]
async fn an_address_where_the_pinned_hub_doesnt_prove_itself_is_not_kept() {
    let pinned = hub(1);
    let identity = paired(&pinned, 1).await;
    let before = identity.pin().await.unwrap().unwrap();
    let other = hub(2);
    let failure = connecting(
        identity.clone(),
        Arc::new(LoopbackHubConnector::to(other.pairing.clone())),
    )
    .connect_at(agent_id(1), hostname(1), None, new_address(), None)
    .await;
    assert_eq!(
        failure,
        Err(ConnectFailure::Challenge(ChallengeRefused::HubKeyMismatch))
    );
    let unanswered = Arc::new(LoopbackHubConnector::unanswered());
    let failure = connecting(identity.clone(), unanswered.clone())
        .connect_at(agent_id(1), hostname(1), None, new_address(), None)
        .await;
    assert!(
        matches!(
            failure,
            Err(ConnectFailure::Link(LinkError::Unreachable { .. }))
        ),
        "{failure:?}"
    );
    assert_eq!(hosts(&unanswered), ["hub-new.example:9443"]);
    assert_eq!(identity.pin().await.unwrap().unwrap(), before);
}

/// Once the pinned hub has proved itself at an address, its answer stands:
/// the agent tries the other addresses only for a recovery to follow, and
/// proves itself to no other hub (decision 120, "What recovery can't do").
#[tokio::test]
async fn once_the_pinned_hub_proves_itself_its_answer_stands() {
    let hub = hub(1);
    let identity = paired(&hub, 1).await;
    connecting(
        identity.clone(),
        Arc::new(LoopbackHubConnector::to(hub.pairing.clone())),
    )
    .connect_at(agent_id(1), hostname(1), None, new_address(), None)
    .await
    .unwrap();
    let stranger = with_pin_of(&identity).await;
    let connector = Arc::new(LoopbackHubConnector::to(hub.pairing.clone()));
    let failure = connecting(stranger, connector.clone())
        .connect(agent_id(9), hostname(9), None)
        .await;
    assert!(
        matches!(failure, Err(ConnectFailure::Refused(_))),
        "{failure:?}"
    );
    assert_eq!(
        hosts(&connector),
        ["hub-new.example:9443", "hub.example:9443"]
    );
    assert_eq!(proofs(&connector), 1);
}

/// When no address leads to the pinned hub, the agent says what went wrong
/// at the first, the one the person gave, and proved itself to no one.
#[tokio::test]
async fn when_no_address_reaches_the_hub_the_first_failure_is_said() {
    let pinned = hub(1);
    let identity = paired(&pinned, 1).await;
    connecting(
        identity.clone(),
        Arc::new(LoopbackHubConnector::to(pinned.pairing.clone())),
    )
    .connect_at(agent_id(1), hostname(1), None, new_address(), None)
    .await
    .unwrap();
    let other = hub(2);
    let connector =
        Arc::new(LoopbackHubConnector::to(other.pairing.clone()).only_at("hub.example", 9443));
    let failure = connecting(identity, connector.clone())
        .connect(agent_id(1), hostname(1), None)
        .await;
    assert!(
        matches!(
            failure,
            Err(ConnectFailure::Link(LinkError::Unreachable { .. }))
        ),
        "{failure:?}"
    );
    assert_eq!(
        hosts(&connector),
        ["hub-new.example:9443", "hub.example:9443"]
    );
    assert_eq!(proofs(&connector), 0);
}

/// The pinned hub proving itself at an address isn't enough: an address
/// is kept only once the hub's `Welcome` holds, so a hub that refuses the
/// proof leaves the pin as it was.
#[tokio::test]
async fn an_address_where_the_hub_refuses_the_proof_is_not_kept() {
    let hub = hub(1);
    let identity = paired(&hub, 1).await;
    let stranger = with_pin_of(&identity).await;
    let before = stranger.pin().await.unwrap().unwrap();
    let failure = connecting(
        stranger.clone(),
        Arc::new(LoopbackHubConnector::to(hub.pairing.clone())),
    )
    .connect_at(agent_id(9), hostname(9), None, new_address(), None)
    .await;
    assert!(
        matches!(failure, Err(ConnectFailure::Refused(_))),
        "{failure:?}"
    );
    assert_eq!(stranger.pin().await.unwrap().unwrap(), before);
}
