mod acks;
mod claim_answers;
mod forged_answers;
mod grants;
mod handshake;
mod held_after_leaving;
mod held_connection;
mod hub_commands;
mod intake;
mod leases;
mod listing_once_approved;
mod pages;
mod peer_reads;
mod recovery;
mod refused_connections;
mod repin;
mod reports;
mod stalls;
mod sync_loop;

use std::sync::Arc;

use api::sync::{AgentFrame, HubFrame};
use async_trait::async_trait;
use domain::fleet::{
    AgentStatus, Approval, Binding, EpochSeconds, Fingerprint, HubAddress, HubEnvelope, HubPin,
    HubRoute, KEY_BYTES, MachineFingerprint, MachineIdentifier, MachineZone, Nonce, PayloadDigest,
    Protocols, PublicKey, SeedFile, SignedMessage, SigningSeed, TokenTls, Welcome, WelcomeRefused,
    WireName, hello_kind,
};
use domain::{SignedDuration, Timestamp, Uuid};

use super::*;
use crate::fakes::{
    FakeClock, FakeSigning, InMemoryAgentRegistry, InMemoryIdentity, LOOPBACK_EXPORTER,
    LoopbackHubConnector, SeededRandom,
};
use crate::pairing::wire::{
    AgentMessage, HubMessage, agent_message, hub_envelope_frame, hub_message, read_hello,
    read_welcome, welcome_payload,
};
use crate::pairing::{
    AgentPairing, HelloAnswer, HubPairing, MessageRefused, PairWithHub, ProofAnswer,
};
use crate::ports::{AgentRegistry, HubLink};

/// One hub on fakes: its registry, its key files, its clock.
struct Hub {
    registry: Arc<InMemoryAgentRegistry>,
    identity: Arc<InMemoryIdentity>,
    clock: Arc<FakeClock>,
    pairing: Arc<HubPairing>,
}

/// How long until the sync loop's next wait on `clock` ends, once it
/// waits. The loop runs on a thread of its own: this waits for the clock
/// to say a sleeper registered, not on real time, and a loop that never
/// waits again fails the test within 2 s.
async fn next_wait(clock: &FakeClock) -> SignedDuration {
    tokio::time::timeout(std::time::Duration::from_secs(2), clock.next_sleeper())
        .await
        .expect("the sync loop stopped waiting")
}

fn hub(seed: u64) -> Hub {
    hub_with(seed, |pairing| pairing)
}

/// One hub on fakes, its pairing as `shaped` makes it.
fn hub_with(seed: u64, shaped: impl FnOnce(HubPairing) -> HubPairing) -> Hub {
    let registry = Arc::new(InMemoryAgentRegistry::new());
    let identity = Arc::new(InMemoryIdentity::default());
    let clock = Arc::new(FakeClock::new(
        Timestamp::from_second(1_800_000_000).unwrap(),
    ));
    let pairing = Arc::new(shaped(HubPairing::new(
        registry.clone(),
        identity.clone(),
        Arc::new(FakeSigning),
        Arc::new(SeededRandom::new(seed)),
        clock.clone(),
        "0.5.0-hub".to_owned(),
    )));
    Hub {
        registry,
        identity,
        clock,
        pairing,
    }
}

fn agent_id(n: u128) -> AgentId {
    AgentId::from_uuid(Uuid::from_u128(n))
}

fn hostname(n: u128) -> Hostname {
    Hostname::parse(&format!("laptop-{n}")).unwrap()
}

/// The key files of machine `n`, paired with `hub` through a token for the
/// hub's own TLS.
async fn paired(hub: &Hub, n: u128) -> Arc<InMemoryIdentity> {
    let keys = hub.pairing.keys().await.unwrap();
    let address = HubAddress::parse("https://hub.example:9443").unwrap();
    let tls = TokenTls::Pinned(Fingerprint::from_digest([7; 32]));
    let token = hub
        .pairing
        .make_token(&keys, address, tls, None)
        .await
        .unwrap();
    let identity = Arc::new(InMemoryIdentity::default());
    let pairing = AgentPairing::new(
        identity.clone(),
        Arc::new(FakeSigning),
        Arc::new(SeededRandom::new(9_000 + u64::try_from(n).unwrap())),
        Arc::new(crate::fakes::InMemoryLeaseCache::default()),
        Arc::new(crate::fakes::InMemoryOutbox::new(
            domain::fleet::OutboxEpoch::from_uuid(domain::Uuid::nil()),
        )),
        Arc::new(crate::fakes::FakeClock::new(
            domain::Timestamp::from_second(1_800_000_000).unwrap(),
        )),
        Arc::new(crate::fakes::InMemoryDriveFlush::default()),
    );
    let connector = LoopbackHubConnector::to(hub.pairing.clone());
    PairWithHub::new(pairing, Arc::new(connector))
        .pair(token, agent_id(n), hostname(n), None)
        .await
        .unwrap();
    identity
}

/// The key files of a machine that holds `like`'s pin and an agent key of
/// its own, and never paired.
async fn with_pin_of(like: &InMemoryIdentity) -> Arc<InMemoryIdentity> {
    let identity = Arc::new(InMemoryIdentity::default());
    identity
        .write_pin(&like.pin().await.unwrap().unwrap())
        .await
        .unwrap();
    identity
        .keep_seed(SeedFile::AgentKey, SigningSeed::from_bytes([5; KEY_BYTES]))
        .await
        .unwrap();
    identity
}

fn connecting(identity: Arc<InMemoryIdentity>, connector: Arc<dyn HubConnector>) -> ConnectToHub {
    connecting_on(identity, connector, None)
}

/// Connecting from the computer whose identifier is `machine`.
fn connecting_on(
    identity: Arc<InMemoryIdentity>,
    connector: Arc<dyn HubConnector>,
    machine: Option<MachineIdentifier>,
) -> ConnectToHub {
    ConnectToHub::new(
        identity,
        Arc::new(FakeSigning),
        Arc::new(SeededRandom::new(77)),
        Arc::new(FakeClock::new(
            Timestamp::from_second(1_800_000_030).unwrap(),
        )),
        connector,
        "0.5.0-agent".to_owned(),
        machine,
    )
}

/// The identifier of computer `n`.
fn identifier(n: u128) -> MachineIdentifier {
    MachineIdentifier::parse(&format!("{n:032x}")).unwrap()
}

/// The key files of a copy of `of`'s data folder: its pin and its agent
/// key.
async fn copied(of: &InMemoryIdentity) -> Arc<InMemoryIdentity> {
    let copy = Arc::new(InMemoryIdentity::default());
    copy.write_pin(&of.pin().await.unwrap().unwrap())
        .await
        .unwrap();
    copy.keep_seed(
        SeedFile::AgentKey,
        of.seed(SeedFile::AgentKey).await.unwrap().unwrap(),
    )
    .await
    .unwrap();
    copy
}

fn agent_key(seed: &SigningSeed) -> PublicKey {
    FakeSigning.public_key(seed).unwrap()
}

/// The hub's reports, on which every new report lets go of one before it.
#[derive(Default)]
struct FullInbox {
    inner: crate::fakes::InMemoryReportInbox,
    let_go: std::sync::atomic::AtomicU64,
}

#[async_trait]
impl crate::ports::ReportInbox for FullInbox {
    async fn ingest(
        &self,
        agent: domain::AgentId,
        entry: &crate::ports::OutboxEntry,
        received_at: Timestamp,
    ) -> Result<crate::ports::Ingested, crate::ports::StoreError> {
        use std::sync::atomic::Ordering;
        let mut taken = self.inner.ingest(agent, entry, received_at).await?;
        if taken.ingest == domain::fleet::Ingest::New {
            taken.dropped = Some(self.let_go.fetch_add(1, Ordering::SeqCst) + 1);
        }
        Ok(taken)
    }

    async fn reports(
        &self,
        agent: domain::AgentId,
    ) -> Result<Vec<crate::ports::OutboxEntry>, crate::ports::StoreError> {
        self.inner.reports(agent).await
    }

    async fn latest(
        &self,
        agent: domain::AgentId,
        limit: usize,
    ) -> Result<crate::ports::LatestReports, crate::ports::StoreError> {
        self.inner.latest(agent, limit).await
    }

    async fn keep_plans(
        &self,
        agent: domain::AgentId,
        plans: &domain::fleet::PlansReport,
    ) -> Result<(), crate::ports::StoreError> {
        self.inner.keep_plans(agent, plans).await
    }

    async fn plans(
        &self,
        agent: domain::AgentId,
    ) -> Result<Option<domain::fleet::PlansReport>, crate::ports::StoreError> {
        self.inner.plans(agent).await
    }

    async fn keep_progress(
        &self,
        agent: domain::AgentId,
        progress: &domain::fleet::ReportedProgress,
    ) -> Result<(), crate::ports::StoreError> {
        self.inner.keep_progress(agent, progress).await
    }

    async fn progress(
        &self,
        agent: domain::AgentId,
    ) -> Result<Option<domain::fleet::ReportedProgress>, crate::ports::StoreError> {
        self.inner.progress(agent).await
    }

    async fn taken_through(
        &self,
        agent: domain::AgentId,
        epoch: domain::fleet::OutboxEpoch,
    ) -> Result<Option<domain::fleet::ReportSeq>, crate::ports::StoreError> {
        self.inner.taken_through(agent, epoch).await
    }

    async fn diverged(
        &self,
        agent: domain::AgentId,
        epoch: domain::fleet::OutboxEpoch,
    ) -> Result<bool, crate::ports::StoreError> {
        self.inner.diverged(agent, epoch).await
    }
}

/// An outbox the agent's database can't read.
struct UnreadableOutbox;

#[async_trait]
impl crate::ports::Outbox for UnreadableOutbox {
    async fn append(
        &self,
        _: &domain::fleet::AgentReport,
    ) -> Result<crate::ports::Appended, crate::ports::StoreError> {
        Err(unreadable())
    }

    async fn unacknowledged(
        &self,
        _: Option<domain::fleet::ReportSeq>,
        _: usize,
    ) -> Result<Vec<crate::ports::OutboxEntry>, crate::ports::StoreError> {
        Err(unreadable())
    }

    async fn acknowledge(
        &self,
        _: domain::fleet::OutboxEpoch,
        _: domain::fleet::ReportSeq,
    ) -> Result<(), crate::ports::StoreError> {
        Err(unreadable())
    }

    async fn position(
        &self,
    ) -> Result<Option<domain::fleet::OutboxPosition>, crate::ports::StoreError> {
        Err(unreadable())
    }

    async fn start_epoch(
        &self,
        _: domain::fleet::OutboxEpoch,
    ) -> Result<Option<domain::fleet::OutboxEpoch>, crate::ports::StoreError> {
        Err(unreadable())
    }

    async fn clear(&self) -> Result<(), crate::ports::StoreError> {
        Err(unreadable())
    }
}

fn unreadable() -> crate::ports::StoreError {
    crate::ports::StoreError::Unavailable {
        detail: "disk I/O error".to_owned(),
    }
}

/// A configuration the agent can't read.
struct UnreadableConfig;

#[async_trait]
impl crate::ports::ConfigStore for UnreadableConfig {
    async fn load(&self) -> Result<domain::planning::AgentConfig, crate::ports::ConfigError> {
        Err(crate::ports::ConfigError::Unavailable {
            file: "ladderback.toml".to_owned(),
            detail: "unreadable".to_owned(),
        })
    }

    async fn save(
        &self,
        _: &domain::planning::AgentConfig,
    ) -> Result<(), crate::ports::ConfigError> {
        Ok(())
    }

    async fn record_id(
        &self,
        _: &domain::RepositoryAlias,
        _: &domain::planning::RepositoryConfig,
        _: &domain::RepositoryId,
    ) -> Result<(), crate::ports::RecordError> {
        Ok(())
    }
}

/// An outbox whose position can be read but whose reports can't, as when
/// the store fails a read after the session opened.
struct UnreadableReportsOutbox(crate::fakes::InMemoryOutbox);

#[async_trait]
impl crate::ports::Outbox for UnreadableReportsOutbox {
    async fn append(
        &self,
        report: &domain::fleet::AgentReport,
    ) -> Result<crate::ports::Appended, crate::ports::StoreError> {
        self.0.append(report).await
    }

    async fn unacknowledged(
        &self,
        _: Option<domain::fleet::ReportSeq>,
        _: usize,
    ) -> Result<Vec<crate::ports::OutboxEntry>, crate::ports::StoreError> {
        Err(unreadable())
    }

    async fn acknowledge(
        &self,
        epoch: domain::fleet::OutboxEpoch,
        through: domain::fleet::ReportSeq,
    ) -> Result<(), crate::ports::StoreError> {
        self.0.acknowledge(epoch, through).await
    }

    async fn position(
        &self,
    ) -> Result<Option<domain::fleet::OutboxPosition>, crate::ports::StoreError> {
        self.0.position().await
    }

    async fn start_epoch(
        &self,
        from: domain::fleet::OutboxEpoch,
    ) -> Result<Option<domain::fleet::OutboxEpoch>, crate::ports::StoreError> {
        self.0.start_epoch(from).await
    }

    async fn clear(&self) -> Result<(), crate::ports::StoreError> {
        self.0.clear().await
    }
}

/// What the hub signs on one connection, to forge its answers with.
struct Forge {
    seed: SigningSeed,
    hub_key: PublicKey,
    agent_id: AgentId,
    agent_nonce: Nonce,
    hub_nonce: Nonce,
}

impl Forge {
    /// `envelope` signed as the hub signs on this connection.
    fn sign(&self, mut envelope: HubEnvelope) -> HubFrame {
        let signed = SignedMessage::HubMessage {
            hub_key: self.hub_key,
            agent_id: self.agent_id,
            agent_nonce: self.agent_nonce,
            hub_nonce: self.hub_nonce,
            binding: Binding::TlsExporter(LOOPBACK_EXPORTER),
            sequence: envelope.seq,
            expires_at: envelope.expires_at,
            kind: &envelope.kind,
            payload: PayloadDigest::of(&envelope.payload),
        };
        envelope.signature = FakeSigning.sign(&self.seed, &signed.to_bytes()).unwrap();
        hub_envelope_frame(&envelope)
    }

    /// The `Welcome` in `frame`, changed by `change` and signed again.
    fn rewelcome(&self, frame: HubFrame, change: impl FnOnce(&mut Welcome)) -> HubFrame {
        let Ok(HubMessage::Signed(mut envelope)) = hub_message(&frame) else {
            panic!("{frame:?}");
        };
        let mut welcome = read_welcome(&envelope.payload).unwrap();
        change(&mut welcome);
        envelope.payload = welcome_payload(&welcome);
        self.sign(envelope)
    }
}

type Rewrite = fn(&Forge, HubFrame) -> HubFrame;

/// A connector to `hub` whose every answer after the `Challenge` is
/// rewritten, as a proxy or a hub's stolen key would.
struct Rewriting {
    hub: Arc<HubPairing>,
    hub_identity: Arc<InMemoryIdentity>,
    rewrite: Rewrite,
}

struct RewritingLink {
    inner: Box<dyn HubLink>,
    hub_identity: Arc<InMemoryIdentity>,
    rewrite: Rewrite,
    connect: Option<(AgentId, Nonce)>,
    challenge: Option<(PublicKey, Nonce)>,
}

#[async_trait]
impl HubConnector for Rewriting {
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
        Ok(Box::new(RewritingLink {
            inner,
            hub_identity: self.hub_identity.clone(),
            rewrite: self.rewrite,
            connect: None,
            challenge: None,
        }))
    }
}

#[async_trait]
impl HubLink for RewritingLink {
    fn exporter(&self) -> Option<[u8; KEY_BYTES]> {
        self.inner.exporter()
    }

    async fn send(&mut self, frame: &AgentFrame) -> Result<(), LinkError> {
        if let Ok(AgentMessage::Connect(connect)) = agent_message(frame) {
            self.connect = Some((connect.agent_id, connect.agent_nonce));
        }
        self.inner.send(frame).await
    }

    async fn receive(&mut self) -> Result<HubFrame, LinkError> {
        let frame = self.inner.receive().await?;
        if let Ok(HubMessage::Challenge(challenge)) = hub_message(&frame) {
            self.challenge = Some((challenge.hub_key, challenge.hub_nonce));
            return Ok(frame);
        }
        let (agent_id, agent_nonce) = self.connect.unwrap();
        let (hub_key, hub_nonce) = self.challenge.unwrap();
        let forge = Forge {
            seed: self
                .hub_identity
                .seed(SeedFile::HubKey)
                .await
                .unwrap()
                .unwrap(),
            hub_key,
            agent_id,
            agent_nonce,
            hub_nonce,
        };
        Ok((self.rewrite)(&forge, frame))
    }

    async fn close(&mut self, reason: &str) -> Result<(), LinkError> {
        self.inner.close(reason).await
    }
}

/// One report, of place 1 in a new epoch.
fn one_report() -> crate::ports::OutboxEntry {
    use domain::fleet::{AgentReport, Happening, OutboxEpoch, ReportSeq};
    crate::ports::OutboxEntry {
        epoch: OutboxEpoch::from_uuid(Uuid::from_u128(0xe1)),
        seq: ReportSeq::new(1).unwrap(),
        report: AgentReport {
            op_id: domain::OperationId::from_uuid(Uuid::from_u128(0x0d)),
            happening: Happening::Started,
            at: EpochSeconds::from_seconds(1_800_000_000),
            warnings: domain::fleet::WarningCounts::none(),
        },
    }
}

/// Agent 1, paired with `hub` and approved there.
async fn approved(hub: &Hub) -> Arc<InMemoryIdentity> {
    let identity = paired(hub, 1).await;
    let waiting = hub.registry.agent(agent_id(1)).await.unwrap().unwrap();
    hub.pairing.approve(&waiting).await.unwrap().unwrap();
    identity
}

fn keeping_reports(seed: u64) -> Hub {
    hub_with(seed, |pairing| {
        pairing.with_inbox(Arc::new(crate::fakes::InMemoryReportInbox::default()))
    })
}

/// A connector to `hub` that notes, after each frame the agent sends,
/// whether the hub's session then takes the agent's signed messages, and
/// each reason the hub closes with. When `twice`, each report reaches the
/// hub twice, as a replayed frame would.
#[derive(Default)]
struct Watching {
    hub: Option<Arc<HubPairing>>,
    syncing: Arc<std::sync::Mutex<Vec<bool>>>,
    closes: Arc<std::sync::Mutex<Vec<String>>>,
    twice: bool,
    /// The hub's answer to a release is lost on the way, as when the
    /// connection drops after the hub took it.
    drop_released: bool,
}

struct WatchingLink {
    hub: Arc<HubPairing>,
    session: crate::pairing::HubSession,
    answers: std::collections::VecDeque<HubFrame>,
    syncing: Arc<std::sync::Mutex<Vec<bool>>>,
    closes: Arc<std::sync::Mutex<Vec<String>>>,
    twice: bool,
    drop_released: bool,
}

#[async_trait]
impl HubConnector for Watching {
    async fn connect_any_key(
        &self,
        _: &domain::fleet::HubRoute,
    ) -> Result<(Box<dyn HubLink>, domain::fleet::Fingerprint), LinkError> {
        panic!("this double never meets another TLS key")
    }

    async fn connect(&self, _: &HubRoute) -> Result<Box<dyn HubLink>, LinkError> {
        let hub = self.hub.clone().expect("a hub to watch");
        Ok(Box::new(WatchingLink {
            session: hub
                .session(Some(LOOPBACK_EXPORTER), domain::fleet::IntakeFrom::Proxied)
                .await
                .unwrap(),
            hub,
            answers: std::collections::VecDeque::new(),
            syncing: self.syncing.clone(),
            closes: self.closes.clone(),
            twice: self.twice,
            drop_released: self.drop_released,
        }))
    }
}

#[async_trait]
impl HubLink for WatchingLink {
    fn exporter(&self) -> Option<[u8; KEY_BYTES]> {
        Some(LOOPBACK_EXPORTER)
    }

    async fn send(&mut self, frame: &AgentFrame) -> Result<(), LinkError> {
        use crate::pairing::HubStep;
        let report = matches!(
            agent_message(frame),
            Ok(AgentMessage::Signed(envelope)) if envelope.kind == domain::fleet::report_kind()
        );
        let times = if self.twice && report { 2 } else { 1 };
        let release = matches!(
            agent_message(frame),
            Ok(AgentMessage::Signed(envelope)) if envelope.kind == domain::fleet::release_kind()
        );
        for _ in 0..times {
            match self.hub.step(&mut self.session, frame).await {
                HubStep::Reply(_) | HubStep::Last(_) if self.drop_released && release => {}
                HubStep::Reply(answer) | HubStep::Last(answer) => self.answers.push_back(answer),
                HubStep::Replies(answers) => self.answers.extend(answers),
                HubStep::Close(reason) => {
                    self.closes.lock().unwrap().push(reason.as_str().to_owned())
                }
                HubStep::Unreadable => {
                    let reason = self
                        .hub
                        .unreadable(&mut self.session, &frame.to_text())
                        .await;
                    self.closes.lock().unwrap().push(reason.as_str().to_owned());
                }
                HubStep::Wait | HubStep::Fail(_) => {}
            }
        }
        self.syncing
            .lock()
            .unwrap()
            .push(self.session.syncing_agent().is_some());
        Ok(())
    }

    async fn receive(&mut self) -> Result<HubFrame, LinkError> {
        self.answers
            .pop_front()
            .ok_or(LinkError::Closed { reason: None })
    }

    async fn close(&mut self, reason: &str) -> Result<(), LinkError> {
        self.hub.machine_closed(&mut self.session, reason).await;
        Ok(())
    }
}

/// The repository `photos`, as its entry records it.
fn photos_config(maintenance: domain::planning::Maintenance) -> domain::planning::AgentConfig {
    use std::collections::BTreeMap;

    use domain::planning::{
        AgentConfig, AgentSettings, GroupBy, Hooks, RepositoryConfig, RepositorySettings,
    };
    use domain::secrets::{SecretRef, SecretValue};

    let repository = RepositoryConfig {
        locations: Default::default(),
        id: Some(photos()),
        settings: RepositorySettings {
            repository: "/srv/photos".to_owned(),
            repo_hot: None,
            password: SecretRef::Inline(SecretValue::new("demo-password")),
            options: BTreeMap::new(),
            options_hot: BTreeMap::new(),
            options_cold: BTreeMap::new(),
        },
        maintenance,
        group_by: GroupBy::default(),
        hooks: Hooks::default(),
        schedules: Default::default(),
    };
    AgentConfig::new(
        AgentSettings::default(),
        Hooks::default(),
        BTreeMap::from([(
            domain::RepositoryAlias::parse("photos").unwrap(),
            repository,
        )]),
        Vec::new(),
    )
    .unwrap()
}

fn photos() -> domain::RepositoryId {
    domain::RepositoryId::parse(&"0a".repeat(32)).unwrap()
}

/// An approved agent on a hub that decides leases, with the repository
/// `photos`, which its entry asks to maintain, and a sync that asks for its
/// leases, on a clock of the machine's own from `machine_start`. The hub's
/// drive and the machine's are each a fake.
struct Leasing {
    hub: Hub,
    owners: Arc<crate::fakes::InMemoryOwnershipRegistry>,
    hub_drive: Arc<crate::fakes::InMemoryDriveFlush>,
    configs: Arc<crate::fakes::InMemoryConfigStore>,
    cache: Arc<crate::fakes::InMemoryLeaseCache>,
    leases: Arc<crate::leases::MaintenanceLeases>,
    machine_clock: Arc<FakeClock>,
    sync: crate::sync::SyncWithHub,
    identity: Arc<InMemoryIdentity>,
    operations: Arc<crate::fakes::InMemoryOperationStore>,
    others: Arc<crate::others_snapshots::OthersSnapshots>,
    drive: Arc<crate::fakes::InMemoryDriveFlush>,
    /// The connector the sync reaches the hub through.
    connector: Arc<LoopbackHubConnector>,
}

async fn leasing(machine_start: Timestamp) -> Leasing {
    leasing_held(machine_start, None).await
}

/// [`leasing`], on a hub whose data folder keeps `hold`, read at its start.
async fn leasing_held(
    machine_start: Timestamp,
    hold: Option<domain::fleet::RecoveryHold>,
) -> Leasing {
    use domain::fleet::OutboxEpoch;
    use domain::planning::Maintenance;

    use crate::fakes::{InMemoryConfigStore, InMemoryLeaseCache, InMemoryOwnershipRegistry};
    use crate::leases::MaintenanceLeases;
    use crate::ownership::RepositoryOwners;
    use crate::ports::{ConfigStore as _, Identity as _};
    use crate::recovery_hold::CountedHold;
    use crate::sync::SyncWithHub;

    let inbox = Arc::new(crate::fakes::InMemoryReportInbox::default());
    let owners = Arc::new(InMemoryOwnershipRegistry::new());
    let hub_drive = Arc::new(crate::fakes::InMemoryDriveFlush::default());
    let hub = hub(1);
    if let Some(hold) = hold {
        hub.identity.write_recovery_hold(&hold).await.unwrap();
    }
    let counted = Arc::new(CountedHold::read(hub.identity.clone(), hub.clock.clone()).await);
    let hub = Hub {
        pairing: Arc::new(
            HubPairing::new(
                hub.registry.clone(),
                hub.identity.clone(),
                Arc::new(FakeSigning),
                Arc::new(SeededRandom::new(1)),
                hub.clock.clone(),
                "0.5.0-hub".to_owned(),
            )
            .with_inbox(inbox)
            .with_owners(Arc::new(
                RepositoryOwners::new(
                    hub.registry.clone(),
                    owners.clone(),
                    hub.clock.clone(),
                    hub_drive.clone(),
                )
                .with_hold(counted),
            )),
        ),
        ..hub
    };
    // The hub starts before any machine is approved, as a new hub does.
    hub.pairing.start().await.unwrap();
    let identity = paired(&hub, 1).await;
    let waiting = hub.registry.agent(agent_id(1)).await.unwrap().unwrap();
    hub.pairing.approve(&waiting).await.unwrap().unwrap();
    let configs = Arc::new(InMemoryConfigStore::new());
    configs
        .save(&photos_config(Maintenance::Local))
        .await
        .unwrap();
    let machine_clock = Arc::new(FakeClock::new(machine_start));
    let cache = Arc::new(InMemoryLeaseCache::default());
    let leases = Arc::new(MaintenanceLeases::new(
        identity.clone(),
        cache.clone(),
        machine_clock.clone(),
    ));
    let connector = Arc::new(LoopbackHubConnector::to(hub.pairing.clone()));
    let operations = Arc::new(crate::fakes::InMemoryOperationStore::new());
    let drive = Arc::new(crate::fakes::InMemoryDriveFlush::default());
    // The machine listed `photos` and found no other agent's snapshots, so
    // its claims are the hub's to grant.
    let others = Arc::new(crate::others_snapshots::OthersSnapshots::default());
    others.listed(photos(), agent_id(1), machine_start, &[]);
    let sync = SyncWithHub::new(
        connecting(identity.clone(), connector.clone()),
        Arc::new(crate::fakes::InMemoryOutbox::new(OutboxEpoch::from_uuid(
            Uuid::from_u128(0xe1),
        ))),
        machine_clock.clone(),
        agent_id(1),
        hostname(1),
        None,
    )
    .with_leases(
        configs.clone(),
        leases.clone(),
        operations.clone(),
        others.clone(),
        drive.clone(),
    );
    Leasing {
        hub,
        owners,
        hub_drive,
        configs,
        cache,
        leases,
        machine_clock,
        sync,
        identity,
        operations,
        others,
        drive,
        connector,
    }
}

/// When the machine's lease on `photos` runs out on its own clock, as its
/// cache keeps it.
async fn kept_end(cache: &crate::fakes::InMemoryLeaseCache) -> Option<Timestamp> {
    use crate::ports::LeaseCache as _;
    cache
        .load()
        .await
        .unwrap()
        .leases()
        .find(|(repository, _)| **repository == photos())
        .map(|(_, lease)| lease.ends_at)
}

/// A sync of the machine `leasing` sets up that has listed nothing since it
/// started, and lists through `engine` before each session, on `connector`.
fn listing_first(
    leasing: &Leasing,
    engine: Arc<dyn crate::ports::Engine>,
    connector: Arc<LoopbackHubConnector>,
) -> crate::sync::SyncWithHub {
    use domain::fleet::OutboxEpoch;

    use crate::others_snapshots::{ListingsDue, NoteListings, OthersSnapshots};

    let seen = Arc::new(OthersSnapshots::default());
    let listing = crate::snapshots::ListSnapshots::new(
        Arc::new(NoteListings::new(
            engine,
            seen.clone(),
            agent_id(1),
            leasing.machine_clock.clone(),
        )),
        leasing.machine_clock.clone(),
        crate::secrets::ResolveRepository::new(Arc::new(crate::fakes::FakeSecrets::default())),
        Arc::default(),
    );
    let listings = Arc::new(ListingsDue::new(
        leasing.configs.clone(),
        leasing.operations.clone(),
        seen.clone(),
        listing,
        Arc::new(SeededRandom::new(3)),
        agent_id(1),
        leasing.machine_clock.clone(),
    ));
    crate::sync::SyncWithHub::new(
        connecting(leasing.identity.clone(), connector),
        Arc::new(crate::fakes::InMemoryOutbox::new(OutboxEpoch::from_uuid(
            Uuid::from_u128(0xe4),
        ))),
        leasing.machine_clock.clone(),
        agent_id(1),
        hostname(1),
        None,
    )
    .with_leases(
        leasing.configs.clone(),
        leasing.leases.clone(),
        leasing.operations.clone(),
        Arc::clone(listings.seen()),
        leasing.drive.clone(),
    )
    .with_listings(listings)
}

/// The hub's runs for a sync that takes its commands: no plan runs, and
/// each start is the operation `0x0e`.
struct StartsOne;

#[async_trait]
impl crate::hub_commands::HubRuns for StartsOne {
    async fn going(&self, _plan: &domain::PlanId) -> Option<domain::OperationId> {
        None
    }

    async fn queue(
        &self,
        _plan: &domain::PlanId,
        _asked_by: Option<domain::access::SessionTag>,
    ) -> Result<domain::OperationId, crate::hub_commands::HubRunRefused> {
        Ok(domain::OperationId::from_uuid(Uuid::from_u128(0x0e)))
    }

    async fn cancel(
        &self,
        _operation: &domain::OperationId,
    ) -> Result<(), crate::hub_commands::HubCancelRefused> {
        Err(crate::hub_commands::HubCancelRefused::Unknown)
    }
}

/// A sync of machine 1 with `hub` on `connector` and `clock`, taking the
/// hub's commands.
async fn sync_taking_commands(
    hub: &Hub,
    connector: Arc<LoopbackHubConnector>,
    clock: Arc<FakeClock>,
) -> crate::sync::SyncWithHub {
    let identity = approved(hub).await;
    crate::sync::SyncWithHub::new(
        connecting(identity, connector),
        Arc::new(crate::fakes::InMemoryOutbox::new(
            domain::fleet::OutboxEpoch::from_uuid(Uuid::from_u128(0xe1)),
        )),
        clock.clone(),
        agent_id(1),
        hostname(1),
        None,
    )
    .with_commands(answering(clock))
}

/// Answers to the hub's commands on `clock`, with the runs [`StartsOne`].
fn answering(clock: Arc<FakeClock>) -> Arc<crate::hub_commands::AnswerHubCommands> {
    Arc::new(crate::hub_commands::AnswerHubCommands::new(
        consenting(),
        Arc::new(crate::fakes::InMemoryCommandLedger::default()),
        Arc::new(StartsOne),
        clock,
    ))
}

/// An identity whose pin lets its hub run commands.
fn consenting() -> Arc<dyn crate::ports::Identity> {
    let mut pin = HubPin::new(
        PublicKey::from_hex("d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a")
            .unwrap(),
        TokenTls::Ca,
        PublicKey::from_hex("3d4017c3e843895a92b70aa74d1b7ebc9c982ccf2ec4968cc0cd55f12af4660c")
            .unwrap(),
        HubAddress::parse("https://hub.example:9443").unwrap(),
    );
    pin.set_commands_consent(true).unwrap();
    Arc::new(InMemoryIdentity::with_pin(pin))
}

/// A listing engine whose listings wait to be let through, after saying
/// one has begun.
struct HeldListings {
    engine: crate::fakes::ListingEngine,
    begun: tokio::sync::Notify,
    through: tokio::sync::Notify,
}

#[async_trait]
impl crate::ports::Engine for HeldListings {
    async fn run(
        &self,
        op: domain::OperationId,
        job: crate::ports::Job,
    ) -> Result<crate::ports::RunningJob, crate::ports::EngineError> {
        self.begun.notify_one();
        self.through.notified().await;
        self.engine.run(op, job).await
    }
}

/// The signed messages of `kind` the agent sent on `connector`, as their
/// payloads.
fn sent_of(connector: &LoopbackHubConnector, kind: &WireName) -> Vec<Vec<u8>> {
    connector
        .sent()
        .iter()
        .filter_map(
            |text| match agent_message(&AgentFrame::from_text(text).ok()?) {
                Ok(AgentMessage::Signed(envelope)) if envelope.kind == *kind => {
                    Some(envelope.payload)
                }
                _ => None,
            },
        )
        .collect()
}
