//! The pairing world of the fleet's untagged scenarios: an agent pairing
//! with its hub, then connecting to it, both sides run in process on fakes
//! (§7.1, §7.2; §16, decision 120, "The handshake", "Pairing" and "Pending
//! approval"). The hub lists its agents as its page does, so a waiting
//! agent that lapsed is gone from them. Each feature family's steps are in
//! a module below; the steps several families share are in `common` (#2038).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use api::sync::AgentFrame;
use app::fakes::{
    FakeClock, FakeSigning, InMemoryAgentRegistry, InMemoryIdentity, InMemoryOwnershipRegistry,
    InMemoryReportInbox, LoopbackHubConnector, SeededRandom,
};
use app::ownership::RepositoryOwners;
use app::pairing::{
    AgentPairing, AgentPairingError, ConnectFailure, ConnectToHub, Connected, HubKeys, HubPairing,
    PairFailure, PairWithHub, PairedHub, ProofAnswer,
};
use app::ports::{AgentRegistry, Clock, Identity};
use domain::fleet::{
    Fingerprint, Hostname, HubAddress, ListedAgent, MachineIdentifier, MachineZone, PairingToken,
    SeedFile, SigningSeed, TokenTls,
};
use domain::{AgentId, Timestamp, Uuid};

use super::Agent;

#[path = "pairing_approval.rs"]
mod approval;
#[path = "pairing_common.rs"]
mod common;
#[path = "connecting.rs"]
mod connecting;
#[path = "pairing_dialog.rs"]
mod dialog;
#[path = "failure_words.rs"]
mod failure_words;
#[path = "following.rs"]
mod following;
#[path = "forked_recovery.rs"]
mod forked_recovery;
#[path = "held_prunes.rs"]
mod held_prunes;
#[path = "hub_commands.rs"]
mod hub_commands;
#[path = "hub_machines.rs"]
mod hub_machines;
#[path = "hub_plans.rs"]
mod hub_plans;
#[path = "hub_recovery.rs"]
mod hub_recovery;
#[path = "hub_refused.rs"]
mod hub_refused;
#[path = "hub_unreachable.rs"]
mod hub_unreachable;
#[path = "leaving.rs"]
mod leaving;
#[path = "offline_alerts.rs"]
mod offline_alerts;
#[path = "old_hub_gone.rs"]
mod old_hub_gone;
#[path = "one_hub_per_machine.rs"]
mod one_hub_per_machine;
#[path = "pairing_from_the_page.rs"]
mod page;
#[path = "recovery_followed.rs"]
mod recovery_followed;
#[path = "recovery_kit.rs"]
mod recovery_kit;
#[path = "refused_connections.rs"]
mod refused_connections;
#[path = "refused_for_its_build.rs"]
mod refused_for_its_build;
#[path = "removed_new_id.rs"]
mod removed_new_id;
#[path = "removing.rs"]
mod removing;
#[path = "reports_in_pages.rs"]
mod reports_in_pages;
#[path = "scheduler_pulse.rs"]
mod scheduler_pulse;
#[path = "second_machine.rs"]
mod second_machine;
#[path = "staying_connected.rs"]
mod staying_connected;
#[path = "sync_replay.rs"]
mod sync_replay;
#[path = "waiting_after_a_recovery.rs"]
mod waiting_after_a_recovery;
#[path = "waiting_for_approval.rs"]
mod waiting_for_approval;
#[path = "pairing_while_deleting.rs"]
mod while_deleting;

const EXPORTER: [u8; 32] = [0xee; 32];

/// When a machine pairs, on its own clock: as its sync loop's clock reads
/// at first, so a loop started at once starts as the machine paired.
fn paired_at() -> Timestamp {
    Timestamp::from_second(1_800_000_000).unwrap()
}

/// One hub: its registry, its key files, its keys and its clock.
struct Hub {
    registry: Arc<InMemoryAgentRegistry>,
    identity: Arc<InMemoryIdentity>,
    clock: Arc<FakeClock>,
    pairing: Arc<HubPairing>,
    keys: HubKeys,
    /// The reports it took of its agents.
    inbox: Arc<InMemoryReportInbox>,
    /// Where it tells its browsers of its machines.
    events: Arc<app::event_bus::BroadcastEventBus>,
    /// What a browser of the hub heard and the steps haven't read.
    heard: Arc<std::sync::Mutex<futures::stream::BoxStream<'static, api::UiEvent>>>,
    /// The views of its Recovery Kit.
    kit_views: Arc<app::fakes::InMemoryKitViews>,
    /// Who maintains each repository its machines report, and the registry
    /// it keeps them in: none on a hub started again on its registry.
    owners: Option<HubOwners>,
}

/// A hub's side of repository ownership, and the registry it keeps.
#[derive(Clone)]
struct HubOwners {
    use_case: Arc<RepositoryOwners>,
    registry: Arc<InMemoryOwnershipRegistry>,
}

impl Hub {
    async fn new(seed: u64) -> Self {
        Self::with_access(seed, None).await
    }

    /// A hub whose sign-in by the admin password is on when `access` is
    /// given. It decides which machine maintains each repository its
    /// machines report, as a real hub does.
    async fn with_access(seed: u64, access: Option<Arc<app::access::Access>>) -> Self {
        Self::built(seed, access, "0.5.0-hub").await
    }

    /// A hub running Ladderback `version` (`fleet/machine_version.feature`).
    async fn running(seed: u64, version: &str) -> Self {
        Self::built(seed, None, version).await
    }

    async fn built(seed: u64, access: Option<Arc<app::access::Access>>, version: &str) -> Self {
        let registry = Arc::new(InMemoryAgentRegistry::new());
        let identity = Arc::new(InMemoryIdentity::default());
        let inbox = Arc::new(InMemoryReportInbox::default());
        let clock = Arc::new(FakeClock::new(
            Timestamp::from_second(1_800_000_000).unwrap(),
        ));
        // The recovery seed is kept at the hub's time, as its file's would be.
        identity.keeps_at(clock.now());
        let pairing = HubPairing::new(
            registry.clone(),
            identity.clone(),
            Arc::new(FakeSigning),
            Arc::new(SeededRandom::new(seed)),
            clock.clone(),
            version.to_owned(),
        )
        .with_inbox(inbox.clone());
        let ownership = Arc::new(InMemoryOwnershipRegistry::new().with_agents(registry.clone()));
        let owners = HubOwners {
            use_case: Arc::new(RepositoryOwners::new(
                registry.clone(),
                ownership.clone(),
                clock.clone(),
                Arc::new(app::fakes::InMemoryDriveFlush::default()),
            )),
            registry: ownership,
        };
        let pairing = pairing.with_owners(owners.use_case.clone());
        let events = Arc::new(app::event_bus::BroadcastEventBus::new());
        let heard = Arc::new(std::sync::Mutex::new(
            app::ports::EventBus::subscribe(&*events).await,
        ));
        let kit_views = Arc::new(app::fakes::InMemoryKitViews::default());
        let pairing = pairing
            .with_events(events.clone())
            .with_kit_views(kit_views.clone());
        let pairing = Arc::new(match access {
            Some(access) => pairing.with_access(access),
            None => pairing,
        });
        let keys = pairing.keys().await.expect("the hub's keys");
        Self {
            registry,
            identity,
            clock,
            pairing,
            keys,
            inbox,
            events,
            heard,
            kit_views,
            owners: Some(owners),
        }
    }

    async fn token(&self) -> PairingToken {
        let address = HubAddress::parse("https://hub.example:9443").unwrap();
        let tls = TokenTls::Pinned(Fingerprint::from_digest([7; 32]));
        self.pairing
            .make_token(&self.keys, address, tls, None)
            .await
            .expect("a token")
    }

    /// This hub started again on its registry with its key files gone,
    /// which makes new keys while no agent is registered.
    async fn without_key_files(&self) -> Self {
        let restarted = self
            .restarted_on(Arc::new(InMemoryIdentity::default()))
            .await;
        assert_ne!(restarted.keys.key(), self.keys.key());
        restarted
    }

    /// A copy of this hub's key files as they are now, served on its
    /// registry: what someone with its leaked key holds, which a recovery
    /// of this hub leaves as it is.
    async fn copied(&self) -> Self {
        let identity = Arc::new(InMemoryIdentity::default());
        let seed = self.identity.seed(SeedFile::HubKey).await.unwrap();
        identity
            .keep_seed(SeedFile::HubKey, seed.expect("the hub's key"))
            .await
            .unwrap();
        let recovery_key = self.identity.recovery_key().await.unwrap();
        identity
            .keep_recovery_key(recovery_key.expect("the hub's recovery key"))
            .await
            .unwrap();
        let copy = self.restarted_on(identity).await;
        assert_eq!(copy.keys.key(), self.keys.key());
        copy
    }

    /// This hub's daemon started again: on its registry, its key files and
    /// its reports, with nothing of what it held in memory.
    async fn restarted(&self) -> Self {
        self.restarted_on(self.identity.clone()).await
    }

    async fn restarted_on(&self, identity: Arc<InMemoryIdentity>) -> Self {
        self.restarted_drawing(identity, 2).await
    }

    /// [`Self::restarted_on`], drawing its tokens from `seed`, so a hub on
    /// this registry makes tokens of its own.
    async fn restarted_drawing(&self, identity: Arc<InMemoryIdentity>, seed: u64) -> Self {
        let pairing = Arc::new(
            HubPairing::new(
                self.registry.clone(),
                identity.clone(),
                Arc::new(FakeSigning),
                Arc::new(SeededRandom::new(seed)),
                self.clock.clone(),
                "0.5.0-hub".to_owned(),
            )
            .with_inbox(self.inbox.clone())
            .with_events(self.events.clone())
            .with_kit_views(self.kit_views.clone()),
        );
        let keys = pairing.keys().await.expect("the hub's keys");
        Self {
            registry: self.registry.clone(),
            identity,
            clock: self.clock.clone(),
            pairing,
            keys,
            inbox: self.inbox.clone(),
            events: self.events.clone(),
            heard: self.heard.clone(),
            kit_views: self.kit_views.clone(),
            owners: None,
        }
    }
}

/// One machine: its key files, its agent ID, its hostname, the machine
/// zone it reports, the version of Ladderback it runs, the identifier of
/// the computer it runs on, and the leases and epoch floors it keeps.
#[derive(Clone)]
struct Machine {
    identity: Arc<InMemoryIdentity>,
    agent_id: AgentId,
    hostname: Hostname,
    zone: Option<MachineZone>,
    version: String,
    seed: u64,
    identifier: Option<MachineIdentifier>,
    leases: Arc<app::fakes::InMemoryLeaseCache>,
    /// The reports it keeps for its hub, under an epoch named for `n`.
    outbox: Arc<app::fakes::InMemoryOutbox>,
    /// Its own clock, as it pairs, leaves its hub and judges its leases.
    clock: Arc<FakeClock>,
    /// Where its prunes mark that they delete, when a scenario keeps one.
    guard: Option<Arc<dyn app::ports::DeletionGuard>>,
    /// What its `Hello` says pairing changes on it (#2218).
    summary: Option<domain::fleet::PairingSummary>,
}

impl Machine {
    fn new(n: u64, hostname: &str) -> Self {
        Self {
            identity: Arc::default(),
            agent_id: AgentId::from_uuid(Uuid::from_u128(u128::from(n))),
            hostname: Hostname::parse(hostname).unwrap(),
            zone: None,
            version: "0.5.0-agent".to_owned(),
            seed: n * 1_000_000,
            identifier: MachineIdentifier::parse(&format!("{n:032x}")).ok(),
            leases: Arc::default(),
            outbox: Arc::new(app::fakes::InMemoryOutbox::new(
                domain::fleet::OutboxEpoch::from_uuid(Uuid::from_u128(0xe0 + u128::from(n))),
            )),
            clock: Arc::new(FakeClock::new(paired_at())),
            guard: None,
            summary: None,
        }
    }

    fn pairing(&self) -> AgentPairing {
        let pairing = AgentPairing::new(
            self.identity.clone(),
            Arc::new(FakeSigning),
            Arc::new(SeededRandom::new(self.seed)),
            self.leases.clone(),
            self.outbox.clone(),
            self.clock.clone(),
            Arc::new(app::fakes::InMemoryDriveFlush::default()),
        );
        match &self.guard {
            Some(guard) => pairing.with_deletion_guard(Arc::clone(guard)),
            None => pairing,
        }
    }

    /// This machine's connection to its hub through `connector`.
    fn connecting(&self, connector: Arc<LoopbackHubConnector>) -> ConnectToHub {
        ConnectToHub::new(
            self.identity.clone(),
            Arc::new(FakeSigning),
            Arc::new(SeededRandom::new(self.seed + 1)),
            Arc::new(FakeClock::new(
                Timestamp::from_second(1_800_000_000).unwrap(),
            )),
            connector,
            self.version.clone(),
            self.identifier.clone(),
        )
    }

    /// This machine holding `like`'s pin and an agent key of its own, as a
    /// copy of the pin alone would leave it: it never paired.
    async fn with_pin_of(self, like: &Self) -> Self {
        let pin = like.identity.pin().await.unwrap().expect("a pin");
        self.identity.write_pin(&pin).await.unwrap();
        self.identity
            .keep_seed(SeedFile::AgentKey, SigningSeed::from_bytes([0x5a; 32]))
            .await
            .unwrap();
        self
    }
}

#[derive(Default)]
pub struct PairingWorld {
    hub: Option<Hub>,
    token: Option<PairingToken>,
    first: Option<Machine>,
    second: Option<Machine>,
    outcome: Option<Result<PairedHub, AgentPairingError>>,
    /// Whether the first agent may serve as a hub, as it was last asked.
    hub_mode: Option<Result<(), app::pairing::HubModeRefused>>,
    /// Whether the agent sent a `Pair`, the one message signed with the
    /// token's pairing key.
    sent_pair: AtomicBool,
    /// The connector the last pairing over a connection went through.
    connector: Option<Arc<LoopbackHubConnector>>,
    /// Why the last pairing over a connection stopped short of the
    /// handshake, when it did.
    failure: Option<PairFailure>,
    /// How each connection to the hub ended, in order.
    connections: Vec<Result<Connected, ConnectFailure>>,
    /// The hub's counter for the first agent after each connection.
    counters: Vec<u64>,
    /// What the hub answered the last token asked for on its page.
    asked: Option<Result<app::pairing::MadeToken, app::pairing::TokenAskRefused>>,
    /// What the hub answered the last approval asked for on its page.
    approved: Option<
        Result<
            Result<domain::fleet::AgentRecord, domain::fleet::ApprovalRefused>,
            app::pairing::TokenAskRefused,
        >,
    >,
    /// What the hub's page listed of the unused tokens last.
    listed: Option<app::pairing::UnusedTokens>,
    /// What the hub answered the last revoke asked for on its page.
    revoked: Option<Result<bool, app::pairing::TokenAskRefused>>,
    /// What the hub answered the last removal asked for on its page.
    removed: Option<removing::Removal>,
    /// The one host and port the hub answers at, once it answers at one.
    only_at: Option<(&'static str, u16)>,
    /// The certificate key the hub presents, once it presents another than
    /// its token's (§16, decision 186).
    tls_key: Option<Fingerprint>,
    /// Whether a party in the middle takes the connections opened to any
    /// key and relays the hub's proof from a session of its own.
    relaying: bool,
    /// The sync of the agents' reports (`fleet/sync_replay.feature`).
    syncing: sync_replay::SyncWorld,
    /// When the first agent asked its hub while it waited for approval
    /// (`fleet/waiting_for_approval.feature`).
    waiting: waiting_for_approval::Waiting,
    /// The sync of the first agent's plans and progress
    /// (`fleet/plans_and_progress.feature`).
    live: hub_plans::LiveWorld,
    /// The first agent's answers to its hub's commands
    /// (`fleet/hub_commands.feature`).
    commands: hub_commands::CommandsWorld,
    /// Two machines' prunes and backups through their syncs
    /// (`maintenance/prune_guard.feature`).
    held: held_prunes::HeldWorld,
    /// The first agent's machine ID before it took a new one
    /// (`fleet/removed_new_id.feature`).
    old_id: Option<AgentId>,
    /// The hub's notification rules for its offline alerts
    /// (`fleet/offline_alerts.feature`).
    alerts: Option<offline_alerts::Alerting>,
    /// The first agent's own notification rules, for its alerts of its hub
    /// unreachable (`fleet/hub_unreachable_alerts.feature`).
    own_alerts: Option<offline_alerts::Alerting>,
    /// How the hub closed the last connection whose frame it couldn't read
    /// (`fleet/refused_connections.feature`).
    refused_close: Option<String>,
    /// The first agent's reports while its hub refuses its build, and what
    /// its page says (`fleet/refused_for_its_build.feature`).
    refused_build: Option<refused_for_its_build::RefusedReports>,
    /// The first agent's scheduler pulse (`fleet/scheduler_pulse.feature`).
    pulse: scheduler_pulse::PulseWorld,
    /// The hub the first agent paired with after its own
    /// (`fleet/leaving_a_hub.feature`).
    other_hub: Option<Hub>,
    /// How the first agent's last leaving of its hub ended.
    left: Option<Result<domain::maintenance::HoldAfterLeaving, AgentPairingError>>,
    /// How the person's last saying that the hub the first agent left is
    /// gone ended (`fleet/old_hub_gone.feature`).
    said_gone: Option<old_hub_gone::Said>,
    /// How long each listing the first agent's sync runs before its
    /// sessions takes, when the sync runs them
    /// (`fleet/hub_unreachable_alerts.feature`).
    listing_takes: Option<domain::SignedDuration>,
    /// What the hub answered the last Recovery Kit asked for on its page
    /// (`fleet/recovery_kit.feature`).
    kit: Option<Result<app::pairing::RecoveryKit, app::pairing::KitAskRefused>>,
    /// The group of the seed the kit's confirmation asked for, by its
    /// page or the command, or why it asked for none.
    kit_group: Option<Result<domain::fleet::SeedGroup, app::pairing::KitAskRefused>>,
    /// What the hub answered the last confirmation of the kit.
    kit_confirmed: Option<Result<(), app::pairing::KitConfirmRefused>>,
    /// What the hub answered the last ask for the kit's Download.
    kit_download: Option<Result<(), app::pairing::KitAskRefused>>,
    /// The hub's recoveries with its recovery seed
    /// (`fleet/hub_recovery.feature`).
    recovery: hub_recovery::RecoveryWorld,
    /// The first agent following the hub's recovery
    /// (`fleet/pairing.feature`).
    followed: recovery_followed::FollowedWorld,
    /// The laptop that sees two hubs recovered from one Recovery Kit
    /// (`fleet/two_hubs_from_one_kit.feature`).
    fork: forked_recovery::ForkWorld,
    /// The machines the hub's browsers heard start waiting, by machine ID,
    /// each with the token ID it paired with, as the steps read them
    /// (`fleet/pairing_dialog.feature`).
    heard_waiting: Vec<(String, String)>,
    /// The machine pairing from its own page
    /// (`fleet/pairing_from_the_machines_page.feature`).
    page: page::PageWorld,
    /// The hub's sign-in, when it is on, and the person's sessions
    /// (`fleet/same_sitting_approval.feature`).
    sittings: dialog::Sittings,
    /// The hub's answer to a proof the agent made with its registered key,
    /// naming another key (`fleet/connecting.feature`).
    proved: Option<ProofAnswer>,
    /// The machines waiting after a recovery from the Recovery Kit
    /// (`fleet/waiting_after_a_recovery.feature`).
    intake: waiting_after_a_recovery::IntakeWorld,
    /// The first agent reporting its repositories in pages
    /// (`fleet/reports_in_pages.feature`).
    paged: reports_in_pages::PagesWorld,
}

impl std::fmt::Debug for PairingWorld {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PairingWorld")
            .field("outcome", &self.outcome)
            .finish_non_exhaustive()
    }
}

impl PairingWorld {
    fn hub(&self) -> &Hub {
        self.hub.as_ref().expect("a hub")
    }

    async fn ensure_hub(&mut self) {
        if self.hub.is_none() {
            self.hub = Some(Hub::new(1).await);
        }
    }

    async fn new_token(&mut self) {
        self.ensure_hub().await;
        self.token = Some(self.hub().token().await);
    }

    /// `machine` pairs with the world's token; `answering` is the hub that
    /// answers at the token's address. With `lose_answer`, the hub's answer
    /// never reaches the agent.
    async fn pair(
        &self,
        machine: &Machine,
        answering: Option<&Hub>,
        lose_answer: bool,
    ) -> Option<Result<PairedHub, AgentPairingError>> {
        let hub = answering.unwrap_or_else(|| self.hub());
        let token = self.token.clone().expect("a token");
        let agent = machine.pairing();
        let (connect, handshake) = match agent
            .connect_consenting(
                token,
                machine.agent_id,
                machine.hostname.clone(),
                machine.zone.clone(),
                true,
            )
            .await
        {
            Ok(started) => started,
            Err(error) => return Some(Err(error)),
        };
        let (challenge, hub_side) = hub
            .pairing
            .challenge(&hub.keys, &connect, Some(EXPORTER))
            .expect("the hub's challenge");
        let (pair, awaiting) = match agent
            .answer_challenge(handshake, &challenge, Some(EXPORTER))
            .await
        {
            Ok(paired) => paired,
            Err(error) => return Some(Err(error)),
        };
        self.sent_pair.store(true, Ordering::SeqCst);
        let answer = hub
            .pairing
            .pair(&hub.keys, &hub_side, &pair)
            .await
            .expect("the hub's answer");
        if lose_answer {
            return None;
        }
        Some(agent.take_answer(awaiting, &answer).await)
    }

    async fn pair_and_keep(&mut self, machine: &Machine) {
        let outcome = self.pair(machine, None, false).await;
        self.outcome = outcome;
    }

    fn refusal_code(&self) -> String {
        match self.outcome.as_ref().expect("a pairing") {
            Err(AgentPairingError::Refused(refused)) => refused.code.as_str().to_owned(),
            other => panic!("the pairing wasn't refused: {other:?}"),
        }
    }

    async fn agents(&self) -> Vec<domain::fleet::AgentRecord> {
        let listed = self.hub().pairing.agents().await.expect("the agents");
        listed.into_iter().map(|listed| listed.record).collect()
    }

    /// The second agent as the hub lists it.
    async fn second_listed(&self) -> ListedAgent {
        let second = self.second.as_ref().expect("the second agent");
        let hub = self.hub();
        let agents = hub.pairing.agents().await.expect("the agents");
        agents
            .into_iter()
            .find(|listed| listed.record.agent_id == second.agent_id)
            .expect("the second agent listed")
    }

    /// The world's token as a person pastes it: between quotes, with
    /// spaces and a line break around it.
    fn pasted_token(&self) -> PairingToken {
        let token = self.token.as_ref().expect("a token");
        let pasted = format!("  \"{}\"\n", token.to_text().expose());
        PairingToken::parse_pasted(&pasted).expect("the pasted token reads")
    }

    /// A first agent pairs with `token` over a connection from `connector`,
    /// as `ladderback pair` does.
    async fn pair_over(&mut self, token: PairingToken, connector: LoopbackHubConnector) {
        self.pair_machine_over(Machine::new(1, "laptop"), token, connector)
            .await;
    }

    /// `machine`, the first agent, pairs with `token` over a connection
    /// from `connector`, as `ladderback pair` does.
    async fn pair_machine_over(
        &mut self,
        machine: Machine,
        token: PairingToken,
        connector: LoopbackHubConnector,
    ) {
        let connector = Arc::new(connector);
        let outcome = PairWithHub::new(machine.pairing(), connector.clone())
            .pair_with_commands_consent(
                token,
                machine.agent_id,
                machine.hostname.clone(),
                machine.zone.clone(),
                true,
            )
            .await;
        (self.outcome, self.failure) = match outcome {
            Ok(paired) => (Some(Ok(paired)), None),
            Err(PairFailure::Pairing(error)) => (Some(Err(error)), None),
            Err(failure) => (None, Some(failure)),
        };
        self.connector = Some(connector);
        self.first = Some(machine);
    }

    fn hub_link(&self) -> LoopbackHubConnector {
        LoopbackHubConnector::to(self.hub().pairing.clone())
    }

    fn first(&self) -> &Machine {
        self.first.as_ref().expect("the first agent")
    }

    /// The key files a new machine ID is taken over: the copy's, or the
    /// first agent's; `None` when the scenario paired no machine.
    pub fn new_id_identity(&self, copy: bool) -> Option<Arc<InMemoryIdentity>> {
        let machine = if copy { &self.second } else { &self.first };
        machine
            .as_ref()
            .map(|machine| Arc::clone(&machine.identity))
    }

    /// The connector to `hub`, which answers only where the world says.
    fn connector_to(&self, hub: &Hub) -> Arc<LoopbackHubConnector> {
        Arc::new(self.connector(hub))
    }

    /// [`Self::connector_to`], unshared, for a test to shape further.
    fn connector(&self, hub: &Hub) -> LoopbackHubConnector {
        let mut connector =
            LoopbackHubConnector::to(hub.pairing.clone()).watching(hub.clock.clone());
        if let Some((host, port)) = self.only_at {
            connector = connector.only_at(host, port);
        }
        if let Some(key) = self.tls_key {
            connector = connector.presenting(key);
        }
        if self.relaying {
            connector.relay();
        }
        connector
    }

    /// `machine` connects to its hub; `answering` is the hub that answers
    /// at the pinned address, the world's by default.
    async fn connect(&mut self, machine: &Machine, answering: Option<&Hub>) {
        let hub = answering.unwrap_or_else(|| self.hub());
        let connector = self.connector_to(hub);
        let outcome = machine
            .connecting(connector.clone())
            .connect_with_summary(
                machine.agent_id,
                machine.hostname.clone(),
                machine.zone.clone(),
                machine.summary.clone(),
            )
            .await;
        self.record(outcome, connector).await;
    }

    /// The person gives `machine` the address `address` for its hub;
    /// `answering` is the hub that answers there, the world's by default.
    async fn give_address(&mut self, machine: &Machine, address: &str, answering: Option<&Hub>) {
        let hub = answering.unwrap_or_else(|| self.hub());
        let connector = self.connector_to(hub);
        let outcome = machine
            .connecting(connector.clone())
            .connect_at(
                machine.agent_id,
                machine.hostname.clone(),
                machine.zone.clone(),
                HubAddress::parse(address).unwrap(),
                machine.summary.clone(),
            )
            .await;
        self.record(outcome, connector).await;
    }

    async fn record(
        &mut self,
        outcome: Result<Connected, ConnectFailure>,
        connector: Arc<LoopbackHubConnector>,
    ) {
        let first = self.first().agent_id;
        let record = self.hub().registry.agent(first).await.unwrap();
        self.counters
            .push(record.map_or(0, |record| record.counter));
        self.connections.push(outcome);
        self.connector = Some(connector);
    }

    /// The addresses the first agent's pin says to try, in order.
    async fn addresses(&self) -> Vec<String> {
        let pin = self.first().identity.pin().await.unwrap().expect("a pin");
        pin.addresses()
            .map(|address| address.as_str().to_owned())
            .collect()
    }

    /// The host and port of each route the last connection tried.
    fn tried(&self) -> Vec<String> {
        let connector = self.connector.as_ref().expect("a connector");
        connector
            .routes()
            .into_iter()
            .map(|route| format!("{}:{}", route.host, route.port))
            .collect()
    }

    fn connected(&self) -> &Connected {
        match self.connections.last() {
            Some(Ok(connected)) => connected,
            other => panic!("the agent didn't connect: {other:?}"),
        }
    }

    fn connect_failure(&self) -> &ConnectFailure {
        match self.connections.last() {
            Some(Err(failure)) => failure,
            other => panic!("the connection didn't fail: {other:?}"),
        }
    }

    /// The counters of the proofs the agent sent on the last connection.
    fn proved_counters(&self) -> Vec<u64> {
        let connector = self.connector.as_ref().expect("a connector");
        connector
            .sent()
            .iter()
            .filter_map(|text| match AgentFrame::from_text(text) {
                Ok(AgentFrame::Proof { counter, .. }) => Some(counter),
                _ => None,
            })
            .collect()
    }

    /// A first machine reporting `zone` pairs with the world's token over
    /// its connection, and the pairing goes through.
    async fn pair_in_zone(&mut self, zone: Option<MachineZone>) {
        let machine = Machine {
            zone,
            ..Machine::new(1, "laptop")
        };
        let token = self.token.clone().expect("a token");
        let connector = self.hub_link();
        self.pair_machine_over(machine, token, connector).await;
        assert!(matches!(self.outcome, Some(Ok(_))), "{:?}", self.outcome);
    }

    /// The first machine, now reporting `zone`, connects to its hub.
    async fn connect_in_zone(&mut self, zone: Option<MachineZone>) {
        let machine = Machine {
            zone,
            ..self.first().clone()
        };
        self.connect(&machine, None).await;
        self.connected();
        self.first = Some(machine);
    }

    /// The machine zone the hub holds for the first machine.
    async fn held_zone(&self) -> Option<MachineZone> {
        let first = self.first().agent_id;
        let record = self.hub().registry.agent(first).await.unwrap();
        record.expect("the hub holds the machine").zone
    }
}
