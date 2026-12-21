//! Shared world for the ownership steps in `features/maintenance/ownership.feature`,
//! `paused.feature`, and `standing.feature`: the hub's registry of
//! maintenance owners, driven through its use case with the in-memory
//! registries and a clock of the hub's own that moves only when a step
//! moves it (technical design §7.3, I1). A machine's claim is its report of
//! the one repository with the request `local`; a machine that stops using
//! a repository reports none. The hub's use case is made once, at the
//! hub's start; a restart makes it again over the same registry, and a
//! restore over a copy the registry's backup kept. A machine's own side,
//! whether it may maintain a repository, is its leases use case on an
//! in-memory cache and a clock of its own, which may run off the hub's and
//! moves with it; what it sees of its repositories is an engine of
//! in-memory repositories, listed through its daemon's listings and those
//! its sync runs before each session. A machine that pairs does so in
//! process, on that cache, with a hub's pairing use case of its own. The
//! hub signs each lease it grants with keys of its own, made when a grant
//! is first signed, and checks the floors each report carries against
//! them.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use app::fakes::{
    FakeClock, FakeSecrets, FakeSigning, FakeThisMachine, InMemoryAgentRegistry,
    InMemoryConfigStore, InMemoryDriveFlush, InMemoryIdentity, InMemoryKitViews,
    InMemoryLeaseCache, InMemoryOperationStore, InMemoryOwnershipRegistry, ListingEngine,
    RecordingNotifier, SeededRandom,
};
use app::leases::{MaintenanceLeases, WatchPauses};
use app::machine::Standing;
use app::notifications::Notify;
use app::others_snapshots::{ListingsDue, NoteListings, OthersSnapshots};
use app::ownership::{Granting, RecoveryEnd, Reported, RepositoryOwners};
use app::pairing::{
    AgentPairing, HubKeys, HubPairing, HubRecovery, RefusedBecause, RefusedClaim, proven_floors,
    signed_grants,
};
use app::ports::{
    ClaimDecision, Clock, ConfigStore, Engine, EngineEvent, Identity, Job, MachineError,
    OwnershipRegistry, RepositoryAccess, SnapshotSummary,
};
use app::recovery_hold::{CountedHold, HoldStanding};
use app::secrets::ResolveRepository;
use app::snapshots::ListSnapshots;
use cucumber::{given, then, when};
use domain::execution::plan_tags::{MACHINE_TAG_PREFIX, PLAN_TAG_PREFIX};
use domain::fleet::{
    AgentRecord, AgentStatus, Fingerprint, GENERATION, Hostname, HubAddress, HubPin,
    MachineIdentifier, OsUserName, PublicKey, SeedFile, TokenTls,
};
use domain::maintenance::{
    ClaimOutcome, ClaimRefused, EpochLower, Lease, LeaseEpoch, MaintenanceStanding, NoLease,
    PauseReason, ProvenFloor, RefusedFor, ReleaseRefused, RepoGrants, ReportedHold,
    RepositoryOwnership, RepositoryReport, RepositoryReports,
};
use domain::notifications::{
    Channel, ChannelKind, ChannelName, EventKind, Notifications, Rule, RuleName,
};
use domain::planning::{
    AgentConfig, AgentSettings, GroupBy, Hooks, Maintenance, RepositoryConfig, RepositorySettings,
};
use domain::secrets::{SecretRef, SecretValue};
use domain::{
    AgentId, OperationId, RepositoryAlias, RepositoryId, SignedDuration, SnapshotId, Timestamp,
    Uuid,
};
use futures::StreamExt;

use super::Agent;

#[path = "ownership/after_leaving.rs"]
mod after_leaving;
#[path = "ownership/machine.rs"]
mod machine;
#[path = "ownership/recovery_hold.rs"]
mod recovery_hold;
#[path = "ownership/registry.rs"]
mod registry;
#[path = "ownership/restart.rs"]
mod restart;

/// The hub's side: its clock, its registries, its use case since its last
/// start, and what each machine's last report came to.
pub(super) struct OwnershipWorld {
    clock: Arc<FakeClock>,
    agents: Arc<InMemoryAgentRegistry>,
    owners: Arc<InMemoryOwnershipRegistry>,
    hub: Arc<RepositoryOwners>,
    /// The registry as the last backup of the hub's database kept it.
    backup: Option<InMemoryOwnershipRegistry>,
    machines: BTreeMap<String, AgentId>,
    repositories: BTreeMap<String, RepositoryId>,
    /// What the hub decided of each machine's last report.
    last: BTreeMap<String, Reported>,
    /// The lease each machine was last granted.
    granted: BTreeMap<String, Lease>,
    /// The lease a machine with no side of its own was last told it holds
    /// on each repository, which its reports prove as an honest machine's
    /// floor would (decision 194).
    told: BTreeMap<(String, RepositoryId), Lease>,
    /// The machines whose reports carry no floor.
    floorless: BTreeSet<String>,
    /// The two machines that claimed at once.
    racers: Option<(String, String)>,
    released: Option<Result<(), ReleaseRefused>>,
    /// Each machine's own side: its leases and its clock.
    holders: BTreeMap<String, Holder>,
    /// Whether two machines were both let maintain one repository at once.
    both_maintained: bool,
    /// The hub a machine last paired with, when one did.
    paired_with: Option<PairingHub>,
    /// How many hubs machines have paired with, each with keys of its own.
    hubs_made: u64,
    /// The keys the hub signs its grants with, once it has signed one.
    keys: Option<HubKeys>,
    /// The key files those keys are read from.
    key_files: Option<Arc<InMemoryIdentity>>,
    /// The keys the hub signed with before its last recovery.
    replaced_keys: Option<HubKeys>,
    /// Each machine's configuration and notification rules, for a machine
    /// that watches its maintenance.
    watchers: BTreeMap<String, Watcher>,
    /// The computer the hub runs on: its identifier, and the one its data
    /// folder records.
    computer: Arc<FakeThisMachine>,
    /// Why the hub's last start was refused, which leaves the hub before
    /// it as it was.
    start_refused: Option<MachineError>,
    /// The hub's data folder as its recovery hold is kept there.
    hold_files: Arc<InMemoryIdentity>,
    /// The hub's recovery hold since its last start.
    hold: Arc<CountedHold>,
    /// The hub's own configuration, once it asks to maintain a repository
    /// itself.
    hub_config: Option<Arc<InMemoryConfigStore>>,
    /// What the hub's last start of its own maintenance came to.
    hub_started: Option<Result<(), app::maintenance::MaintenanceError>>,
    /// The hub's own notification rules, once a scenario gives it some.
    hub_rules: Option<HubRules>,
}

/// The hub's own configuration and rules, and what they sent.
struct HubRules {
    config: Arc<dyn ConfigStore>,
    secrets: Arc<FakeSecrets>,
    notifier: Arc<RecordingNotifier>,
}

/// A machine's configuration, the rules that read it, and what they sent.
struct Watcher {
    config: Arc<dyn ConfigStore>,
    notify: Arc<Notify>,
    notifier: Arc<RecordingNotifier>,
}

/// A hub a machine pairs with: its pairing use case, its keys and the key
/// files they are read from.
struct PairingHub {
    pairing: HubPairing,
    keys: HubKeys,
    identity: Arc<InMemoryIdentity>,
}

/// Whose keys sign a grant a step makes.
#[derive(Clone, Copy)]
enum SignedBy {
    /// The hub's own, now.
    TheHub,
    /// Another hub's, which no machine paired with.
    AnotherHub,
    /// The hub key the hub's last recovery replaced, as a leak keeps it.
    TheReplacedKey,
}

/// The binding both sides of an in-process pairing agree on.
const EXPORTER: [u8; 32] = [0xee; 32];

/// A machine's own side: its key files, the leases it keeps and their
/// cache, its clock, the grants it refused last as below its floor, what
/// its listings showed of other machines' snapshots, the repositories it
/// asks to maintain, and what it last told the hub of them.
struct Holder {
    identity: Arc<InMemoryIdentity>,
    cache: Arc<InMemoryLeaseCache>,
    leases: Arc<MaintenanceLeases>,
    clock: Arc<FakeClock>,
    refused: Vec<EpochLower>,
    /// Whether the hub last said it holds the machine approved.
    approved: Option<bool>,
    /// Since when each repository's listing has failed.
    listing_failing: BTreeMap<RepositoryId, Timestamp>,
    others: Arc<OthersSnapshots>,
    maintains: Vec<RepositoryId>,
    /// The repositories whose password the person changed in the
    /// configuration, each with where its password now is.
    passwords: BTreeMap<RepositoryId, SecretRef>,
    told: Vec<RepositoryReport>,
    /// The repositories as the machine sees them, and how often each was
    /// listed.
    engine: Arc<ListingEngine>,
}

impl Default for OwnershipWorld {
    fn default() -> Self {
        let clock = Arc::new(FakeClock::new(
            Timestamp::from_second(1_800_000_000).unwrap(),
        ));
        let agents = Arc::new(InMemoryAgentRegistry::new());
        let owners = Arc::new(InMemoryOwnershipRegistry::new().with_agents(agents.clone()));
        let computer = Arc::new(FakeThisMachine::new(Some("hub")).with_recorded("hub"));
        let hold_files = Arc::new(InMemoryIdentity::default());
        let (hub, hold) = started(&agents, &owners, &clock, computer.as_ref(), &hold_files)
            .expect("the hub's computer reads its identifier");
        Self {
            hub,
            hold,
            hold_files,
            computer,
            start_refused: None,
            clock,
            agents,
            owners,
            backup: None,
            machines: BTreeMap::new(),
            repositories: BTreeMap::new(),
            last: BTreeMap::new(),
            granted: BTreeMap::new(),
            told: BTreeMap::new(),
            floorless: BTreeSet::new(),
            racers: None,
            released: None,
            holders: BTreeMap::new(),
            both_maintained: false,
            paired_with: None,
            hubs_made: 0,
            keys: None,
            key_files: None,
            replaced_keys: None,
            watchers: BTreeMap::new(),
            hub_config: None,
            hub_started: None,
            hub_rules: None,
        }
    }
}

impl OwnershipWorld {
    fn use_case(&self) -> Arc<RepositoryOwners> {
        self.hub.clone()
    }

    /// The hub starts again over `owners`, or is refused, as a hub whose
    /// machine identifier can't be read is (decision 137).
    fn start_hub(&mut self, owners: Arc<InMemoryOwnershipRegistry>) {
        self.owners = owners;
        match started(
            &self.agents,
            &self.owners,
            &self.clock,
            self.computer.as_ref(),
            &self.hold_files,
        ) {
            Ok((hub, hold)) => {
                self.hub = hub;
                self.hold = hold;
                self.start_refused = None;
            }
            Err(error) => self.start_refused = Some(error),
        }
    }
}

/// The hub's use case at its start, over `agents` and `owners`, with its
/// start window opened, as the hub's start opens it, and in recovery mode
/// when the check at start finds `computer` isn't the one its data folder
/// records; refused when that check can't read either identifier
/// (decision 137). Its recovery hold is read from `hold_files` at the
/// start, as the daemon's start reads it (decision 185).
fn started(
    agents: &Arc<InMemoryAgentRegistry>,
    owners: &Arc<InMemoryOwnershipRegistry>,
    clock: &Arc<FakeClock>,
    computer: &FakeThisMachine,
    hold_files: &Arc<InMemoryIdentity>,
) -> Result<(Arc<RepositoryOwners>, Arc<CountedHold>), MachineError> {
    let standing = app::machine::check_at_start(computer).hub_standing()?;
    // The in-memory key files answer at once.
    let hold = Arc::new(futures::executor::block_on(CountedHold::read(
        hold_files.clone(),
        clock.clone(),
    )));
    let hub = RepositoryOwners::new(
        agents.clone(),
        owners.clone(),
        clock.clone(),
        Arc::new(InMemoryDriveFlush::default()),
    )
    .on_another_machine(standing == Standing::Copied)
    .with_hold(hold.clone());
    // The in-memory registries answer at once.
    futures::executor::block_on(hub.open()).expect("the registries answer");
    Ok((Arc::new(hub), hold))
}

impl OwnershipWorld {
    /// Registers `name` on the hub, approved or waiting for approval.
    fn register(&mut self, name: &str, approved: bool) {
        let n = u8::try_from(self.machines.len() + 1).unwrap();
        let agent_id = AgentId::from_uuid(Uuid::from_u128(u128::from(n)));
        let now = self.clock.now();
        self.agents.hold(AgentRecord {
            agent_id,
            key: PublicKey::from_bytes([n; 32]).unwrap(),
            hostname: Hostname::parse(name).unwrap(),
            status: if approved {
                AgentStatus::Approved { at: now }
            } else {
                AgentStatus::Pending { since: now }
            },
            counter: 1,
            last_seen: now,
            zone: None,
            version: None,
        });
        self.machines.insert(name.to_owned(), agent_id);
    }

    fn machine(&self, name: &str) -> AgentId {
        *self
            .machines
            .get(name)
            .expect("a machine the scenario named")
    }

    /// Names `name` as a machine the hub has no record of.
    fn unknown(&mut self, name: &str) {
        let agent_id = AgentId::from_uuid(Uuid::from_u128(u128::from(u8::MAX)));
        self.machines.insert(name.to_owned(), agent_id);
    }

    fn repository(&mut self, name: &str) -> RepositoryId {
        let next = self.repositories.len();
        self.repositories
            .entry(name.to_owned())
            .or_insert_with(|| RepositoryId::parse(&format!("{:064x}", next + 10)).unwrap())
            .clone()
    }

    /// `machine` reports `entries` as every repository it uses, each with
    /// the floor it holds on it and its proof.
    async fn report(&mut self, machine: &str, entries: Vec<RepositoryReport>) {
        let agent = self.machine(machine);
        let entries = match self.holders.get(machine) {
            Some(holder) if !self.floorless.contains(machine) => holder
                .leases
                .with_floors(entries)
                .await
                .expect("the cache answers"),
            _ => entries,
        };
        let reports = RepositoryReports::new(entries);
        let mut proven = self.proven(agent, &reports);
        if !self.holders.contains_key(machine) && !self.floorless.contains(machine) {
            proven.extend(self.told_floors(machine, agent, &reports));
        }
        let reported = self
            .use_case()
            .report(agent, &reports, &proven)
            .await
            .expect("the registry answers");
        if let Reported::Decided(decided) = &reported {
            for decision in decided {
                let key = (machine.to_owned(), decision.repository.clone());
                match decision.outcome {
                    ClaimOutcome::Granted(lease) => {
                        self.granted.insert(machine.to_owned(), lease);
                        self.told.insert(key, lease);
                    }
                    ClaimOutcome::Renewed(lease) | ClaimOutcome::Unrenewed(lease) => {
                        self.told.insert(key, lease);
                    }
                    ClaimOutcome::Refused(_) | ClaimOutcome::NoClaim => {
                        self.told.remove(&key);
                    }
                }
            }
        }
        self.last.insert(machine.to_owned(), reported);
    }

    /// The floors a machine with no side of its own proves: the leases it
    /// was told of on the repositories it reports, still running.
    fn told_floors(
        &self,
        machine: &str,
        agent: AgentId,
        reports: &RepositoryReports,
    ) -> Vec<ProvenFloor> {
        let now = self.clock.now();
        reports
            .entries()
            .iter()
            .filter_map(|report| {
                let lease = self
                    .told
                    .get(&(machine.to_owned(), report.repository.clone()))?;
                Some(ProvenFloor {
                    repository: report.repository.clone(),
                    holder: agent,
                    epoch: lease.epoch,
                    expires_at: lease.expires_at,
                    held: now < lease.expires_at,
                    outranked: false,
                })
            })
            .collect()
    }

    async fn claim(&mut self, machine: &str, repository: &str, others_snapshots: bool) {
        let repository = self.repository(repository);
        self.report(
            machine,
            vec![RepositoryReport {
                repository,
                request: Maintenance::Local,
                holds_other_agents_snapshots: others_snapshots,
                floor: None,
            }],
        )
        .await;
    }

    /// `machine` reports `repository` with the request `none`.
    async fn report_without_claim(&mut self, machine: &str, repository: &str) {
        let repository = self.repository(repository);
        self.report(
            machine,
            vec![RepositoryReport {
                repository,
                request: Maintenance::None,
                holds_other_agents_snapshots: false,
                floor: None,
            }],
        )
        .await;
    }

    /// The one outcome of `machine`'s last report.
    fn outcome(&self, machine: &str) -> ClaimOutcome {
        match self.last.get(machine) {
            Some(Reported::Decided(decided)) => match decided.as_slice() {
                [ClaimDecision { outcome, .. }] => *outcome,
                other => panic!("{machine} reported one repository, decided {other:?}"),
            },
            other => panic!("{machine}'s report was decided: {other:?}"),
        }
    }

    async fn ownership(&mut self, repository: &str) -> RepositoryOwnership {
        let repository = self.repository(repository);
        self.owners
            .ownership(&repository)
            .await
            .expect("the registry answers")
    }

    async fn binding(&mut self, repository: &str) -> Option<Lease> {
        let now = self.clock.now();
        self.ownership(repository).await.binding(now).copied()
    }

    /// Moves the hub's clock and every machine's by `by`.
    fn pass(&self, by: SignedDuration) {
        self.clock.advance(by);
        for holder in self.holders.values() {
            holder.clock.advance(by);
        }
    }

    /// Starts `machine`'s own side, paired with the hub or not, its clock
    /// `skew` off the hub's.
    async fn start_machine(&mut self, machine: &str, paired: bool, skew: SignedDuration) {
        let identity = Arc::new(InMemoryIdentity::default());
        if paired {
            let key = |byte| PublicKey::from_bytes([byte; 32]).unwrap();
            let pin = HubPin::new(
                key(7),
                TokenTls::Ca,
                key(9),
                HubAddress::parse("https://hub.example:9898").unwrap(),
            );
            identity.write_pin(&pin).await.unwrap();
        }
        let clock = Arc::new(FakeClock::new(self.clock.now().checked_add(skew).unwrap()));
        let cache = Arc::new(InMemoryLeaseCache::default());
        let leases = Arc::new(MaintenanceLeases::new(
            identity.clone(),
            cache.clone(),
            clock.clone(),
        ));
        self.holders.insert(
            machine.to_owned(),
            Holder {
                identity,
                cache,
                leases,
                clock,
                refused: Vec::new(),
                approved: None,
                listing_failing: BTreeMap::new(),
                others: Arc::default(),
                maintains: Vec::new(),
                passwords: BTreeMap::new(),
                told: Vec::new(),
                engine: Arc::default(),
            },
        );
    }

    /// `machine`'s own side, paired with the hub and on its time when no
    /// step started it otherwise.
    async fn holder(&mut self, machine: &str) -> &mut Holder {
        if !self.holders.contains_key(machine) {
            self.start_machine(machine, true, SignedDuration::ZERO)
                .await;
        }
        self.holders.get_mut(machine).unwrap()
    }

    /// `machine` takes `grants`, its answer to a request it sent now on its
    /// own clock.
    async fn take(&mut self, machine: &str, grants: &RepoGrants) {
        let holder = self.holder(machine).await;
        let asked_at = holder.clock.now();
        holder.refused = holder
            .leases
            .take(grants, 0, asked_at)
            .await
            .expect("the cache answers");
    }

    /// `machine` claims `repository` and takes the hub's grants in answer;
    /// grants the hub withholds leave it what it holds.
    async fn hear(&mut self, machine: &str, repository: &str) {
        self.hear_shared(machine, repository, false).await;
    }

    /// `machine` reports its claim of `repository`, holding another
    /// machine's snapshots when `shared`, takes the hub's answer, and tells
    /// its notification rules of each refusal, as its sync does.
    async fn hear_shared(&mut self, machine: &str, repository: &str, shared: bool) {
        let report = RepositoryReport {
            repository: self.repository(repository),
            request: Maintenance::Local,
            holds_other_agents_snapshots: shared,
            floor: None,
        };
        self.hear_reports(machine, vec![report]).await;
    }

    /// `machine` reports the repositories its report plan to a hub before
    /// pages names, holding no other machine's snapshots, takes the hub's
    /// answer, and tells its notification rules of each refusal, as its
    /// sync does (#2213).
    async fn hear_planned(&mut self, machine: &str) {
        self.holder(machine)
            .await
            .leases
            .heard_hub_reads_pages(false);
        let config = self
            .watchers
            .get(machine)
            .expect("a machine the scenario named")
            .config
            .load()
            .await
            .expect("the config reads");
        let reports = app::leases::report_plan(&config, false, &Default::default())
            .pages()
            .concat()
            .iter()
            .map(|(repository, request)| RepositoryReport {
                repository: repository.clone(),
                request: *request,
                holds_other_agents_snapshots: false,
                floor: None,
            })
            .collect();
        self.hear_reports(machine, reports).await;
    }

    /// `machine` reports `reports`, with the floors it holds unless it
    /// sends none, takes the hub's answer, and tells its notification
    /// rules of each refusal.
    async fn hear_reports(&mut self, machine: &str, reports: Vec<RepositoryReport>) {
        let agent = self.machine(machine);
        let asked_at = self.holder(machine).await.clock.now();
        let reports = if self.floorless.contains(machine) {
            reports
        } else {
            self.holder(machine)
                .await
                .leases
                .with_floors(reports)
                .await
                .expect("the cache answers")
        };
        let reports = RepositoryReports::new(reports);
        let proven = self.proven(agent, &reports);
        let granting = self
            .use_case()
            .grant(agent, &reports, &proven)
            .await
            .expect("the registry answers");
        let (generation, signed_at, leases, verdicts) = match granting {
            Granting::Leases {
                generation,
                signed_at,
                leases,
                verdicts,
            } => (generation, signed_at, leases, verdicts),
            Granting::Withheld | Granting::Held => return,
            Granting::NotApproved => panic!("an approved machine is answered"),
        };
        let keys = self.keys().await;
        let grants = signed_grants(&FakeSigning, keys, agent, generation, signed_at, leases)
            .expect("the hub signs")
            .with_verdicts(verdicts);
        let holder = self.holder(machine).await;
        holder.refused = holder
            .leases
            .take(&grants, 0, asked_at)
            .await
            .expect("the cache answers");
        let leases = holder.leases.clone();
        if let Some(watcher) = self.watchers.get(machine) {
            let config = watcher.config.load().await.expect("the config reads");
            assert_eq!(leases.tell_refusals(&config, &watcher.notify).await, vec![]);
        }
    }

    /// The keys the hub signs its grants with.
    async fn keys(&mut self) -> &HubKeys {
        if self.keys.is_none() {
            let hub = self.make_hub().await;
            self.key_files = Some(hub.identity);
            self.keys = Some(hub.keys);
        }
        self.keys.as_ref().unwrap()
    }

    /// The floors in `agent`'s `reports` whose proof the hub's keys hold.
    fn proven(&self, agent: AgentId, reports: &RepositoryReports) -> Vec<ProvenFloor> {
        self.keys
            .as_ref()
            .map(|keys| proven_floors(&FakeSigning, keys, agent, reports, self.clock.now()))
            .unwrap_or_default()
    }

    /// Whether `machine` may maintain `repository` now.
    async fn permits(&mut self, machine: &str, repository: &str) -> Result<(), NoLease> {
        let id = self.repository(repository);
        self.holder(machine)
            .await
            .leases
            .permits(Some(&id))
            .await
            .map(|_| ())
    }

    /// Notes whether more than one machine may maintain `repository` now.
    async fn watch_both(&mut self, repository: &str) {
        let machines: Vec<String> = self.holders.keys().cloned().collect();
        let mut allowed = 0;
        for machine in machines {
            if self.permits(&machine, repository).await.is_ok() {
                allowed += 1;
            }
        }
        self.both_maintained |= allowed > 1;
    }

    /// The hub's grant to `machine` of `repository` at `number`, signed now
    /// for 7 days, as a hub rewound to any epoch would sign it: with the
    /// keys `by` names.
    async fn grant_at(
        &mut self,
        machine: &str,
        repository: &str,
        number: u64,
        by: SignedBy,
    ) -> RepoGrants {
        let agent = self.machine(machine);
        let repository = self.repository(repository);
        let signed_at = self.clock.now();
        let lease = Lease {
            holder: agent,
            epoch: epoch(number),
            expires_at: signed_at
                .checked_add(SignedDuration::from_hours(7 * 24))
                .unwrap(),
        };
        let other;
        let keys = match by {
            SignedBy::TheHub => self.keys().await,
            SignedBy::AnotherHub => {
                other = self.make_hub().await.keys;
                &other
            }
            SignedBy::TheReplacedKey => self
                .replaced_keys
                .as_ref()
                .expect("a key the hub's recovery replaced"),
        };
        signed_grants(
            &FakeSigning,
            keys,
            agent,
            GENERATION,
            signed_at,
            vec![(repository, lease)],
        )
        .expect("the hub signs")
    }

    /// A hub with keys of its own that no machine has paired with yet.
    async fn make_hub(&mut self) -> PairingHub {
        self.hubs_made += 1;
        let identity = Arc::new(InMemoryIdentity::default());
        let pairing = HubPairing::new(
            Arc::new(InMemoryAgentRegistry::new()),
            identity.clone(),
            Arc::new(FakeSigning),
            Arc::new(SeededRandom::new(self.hubs_made * 1_000)),
            self.clock.clone(),
            "0.5.0-hub".to_owned(),
        );
        let keys = pairing.keys().await.expect("the hub's keys");
        PairingHub {
            pairing,
            keys,
            identity,
        }
    }

    /// The person recovers the hub with its recovery seed, its `hub-key`
    /// lost first when `lost`: from now on the hub signs with the keys the
    /// recovery made, and the keys it replaced are kept apart, as a leak
    /// would keep them. On another computer than its data folder records,
    /// the person has said the old hub is stopped or gone.
    async fn recover_hub(&mut self, lost: bool) {
        self.keys().await;
        let identity = self.key_files.clone().expect("the hub's key files");
        if lost {
            identity.lose_seed(SeedFile::HubKey);
        }
        let seed = identity
            .seed(SeedFile::RecoverySeed)
            .await
            .unwrap()
            .expect("the hub's recovery seed");
        HubRecovery::new(
            identity.clone(),
            Arc::new(FakeSigning),
            self.clock.clone(),
            Arc::new(InMemoryKitViews::default()),
            Arc::new(SeededRandom::new(77)),
            self.computer.clone(),
        )
        .old_hub_gone()
        .recover(seed, OsUserName::parse("nick").unwrap())
        .await
        .expect("the hub is recovered");
        let pairing = HubPairing::new(
            Arc::new(InMemoryAgentRegistry::new()),
            identity,
            Arc::new(FakeSigning),
            Arc::new(SeededRandom::new(78)),
            self.clock.clone(),
            "0.5.0-hub".to_owned(),
        );
        let keys = pairing.keys().await.expect("the recovered hub's keys");
        self.replaced_keys = self.keys.replace(keys);
    }

    /// `machine` pairs with `hub` from a token the hub made, as the person
    /// runs `ladderback pair` on it.
    async fn pair(&mut self, machine: &str, hub: PairingHub) {
        let agent_id = self.machine(machine);
        let holder = self.holder(machine).await;
        let agent = AgentPairing::new(
            holder.identity.clone(),
            Arc::new(FakeSigning),
            Arc::new(SeededRandom::new(9_000)),
            holder.cache.clone(),
            Arc::new(app::fakes::InMemoryOutbox::new(
                domain::fleet::OutboxEpoch::from_uuid(domain::Uuid::nil()),
            )),
            Arc::new(app::fakes::FakeClock::new(
                domain::Timestamp::from_second(1_800_000_000).unwrap(),
            )),
            Arc::new(app::fakes::InMemoryDriveFlush::default()),
        );
        let token = hub
            .pairing
            .make_token(
                &hub.keys,
                HubAddress::parse("https://hub.example:9443").unwrap(),
                TokenTls::Pinned(Fingerprint::from_digest([7; 32])),
                None,
            )
            .await
            .expect("a token");
        let (connect, handshake) = agent
            .connect(token, agent_id, Hostname::parse(machine).unwrap(), None)
            .await
            .expect("the machine connects");
        let (challenge, hub_side) = hub
            .pairing
            .challenge(&hub.keys, &connect, Some(EXPORTER))
            .expect("the hub's challenge");
        let (pair, awaiting) = agent
            .answer_challenge(handshake, &challenge, Some(EXPORTER))
            .await
            .expect("the machine answers");
        let answer = hub
            .pairing
            .pair(&hub.keys, &hub_side, &pair)
            .await
            .expect("the hub's answer");
        agent
            .take_answer(awaiting, &answer)
            .await
            .expect("the machine is paired");
        self.paired_with = Some(hub);
    }

    /// `machine` lists `repository`, which holds one snapshot `agent`
    /// tagged, made `days` days ago on its clock, through the listings the
    /// machine's daemon runs.
    async fn list(&mut self, machine: &str, repository: &str, agent: AgentId, days: i64) {
        let id = self.repository(repository);
        let me = self.machine(machine);
        let holder = self.holder(machine).await;
        let made = holder
            .clock
            .now()
            .checked_sub(SignedDuration::from_hours(days * 24))
            .unwrap();
        holder
            .engine
            .holds(id.clone(), vec![snapshot_of(agent, made)]);
        let noting = NoteListings::new(
            holder.engine.clone(),
            Arc::clone(&holder.others),
            me,
            holder.clock.clone(),
        );
        let running = noting
            .run(
                OperationId::from_uuid(Uuid::from_u128(1)),
                Job::Ls(access(id)),
            )
            .await
            .expect("the listing runs");
        let _: Vec<EngineEvent> = running.events.collect().await;
    }

    /// `machine` syncs with the hub: its sync first lists each repository
    /// it asks to maintain whose listing doesn't stand, then reports them.
    async fn sync(&mut self, machine: &str) {
        let me = self.machine(machine);
        let names: BTreeMap<RepositoryId, String> = self
            .repositories
            .iter()
            .map(|(name, id)| (id.clone(), name.clone()))
            .collect();
        let holder = self.holder(machine).await;
        let config = Arc::new(InMemoryConfigStore::new());
        config
            .save(&maintaining(&holder.maintains, &names, &holder.passwords))
            .await
            .expect("the configuration is saved");
        let listing = ListSnapshots::new(
            Arc::new(NoteListings::new(
                holder.engine.clone(),
                Arc::clone(&holder.others),
                me,
                holder.clock.clone(),
            )),
            holder.clock.clone(),
            ResolveRepository::new(Arc::new(FakeSecrets::default())),
            Arc::default(),
        );
        ListingsDue::new(
            config,
            Arc::new(InMemoryOperationStore::new()),
            Arc::clone(&holder.others),
            listing,
            Arc::new(SeededRandom::new(1)),
            me,
            holder.clock.clone(),
        )
        .list()
        .await;
        self.report_uses(machine).await;
    }

    /// `machine` reports every repository it asks to maintain, as its sync
    /// with the hub does, at the time its clock says.
    async fn report_uses(&mut self, machine: &str) {
        let me = self.machine(machine);
        let holder = self.holder(machine).await;
        let now = holder.clock.now();
        let told: Vec<RepositoryReport> = holder
            .maintains
            .iter()
            .map(|id| {
                holder
                    .others
                    .report(id.clone(), Maintenance::Local, &me, now)
            })
            .collect();
        holder.told.clone_from(&told);
        self.report(machine, told).await;
        self.take_decided(machine).await;
    }

    /// `machine` takes the leases the hub decided of its last report, as
    /// the grants that answer it.
    async fn take_decided(&mut self, machine: &str) {
        let Some(Reported::Decided(decided)) = self.last.get(machine) else {
            return;
        };
        let leases = decided
            .iter()
            .filter_map(|decision| match decision.outcome {
                ClaimOutcome::Granted(lease)
                | ClaimOutcome::Renewed(lease)
                | ClaimOutcome::Unrenewed(lease) => Some((decision.repository.clone(), lease)),
                ClaimOutcome::Refused(_) | ClaimOutcome::NoClaim => None,
            })
            .collect();
        let agent = self.machine(machine);
        let signed_at = self.clock.now();
        let keys = self.keys().await;
        let grants = signed_grants(&FakeSigning, keys, agent, GENERATION, signed_at, leases)
            .expect("the hub signs");
        self.take(machine, &grants).await;
    }

    /// What `machine` last told the hub of `repository`.
    async fn told(&mut self, machine: &str, repository: &str) -> RepositoryReport {
        let id = self.repository(repository);
        self.holder(machine)
            .await
            .told
            .iter()
            .find(|report| report.repository == id)
            .cloned()
            .expect("the machine reported the repository")
    }
}

fn epoch(number: u64) -> LeaseEpoch {
    LeaseEpoch::new(number).expect("an epoch above 0")
}

/// Another machine's agent.
fn another_machine() -> AgentId {
    AgentId::from_uuid(Uuid::from_u128(0xa0))
}

/// The agent of a machine's earlier installation, before it was
/// reinstalled under a new machine ID.
fn earlier_installation() -> AgentId {
    AgentId::from_uuid(Uuid::from_u128(0xe0))
}

/// A snapshot `agent`'s plan `home` made at `time`.
fn snapshot_of(agent: AgentId, time: Timestamp) -> SnapshotSummary {
    SnapshotSummary {
        id: SnapshotId::parse(&"5".repeat(64)).unwrap(),
        time,
        offset: domain::Offset::UTC,
        hostname: "laptop".to_owned(),
        label: String::new(),
        program_version: String::new(),
        tags: vec![
            format!("{PLAN_TAG_PREFIX}home"),
            format!("{MACHINE_TAG_PREFIX}{}", agent.as_uuid().hyphenated()),
        ],
        paths: vec!["/home/demo".to_owned()],
        paths_truncated: false,
        tags_truncated: false,
    }
}

/// A configuration that asks to maintain each of `repositories` here, under
/// its name in `names`, with the password `passwords` names for it, else
/// the demo password.
fn maintaining(
    repositories: &[RepositoryId],
    names: &BTreeMap<RepositoryId, String>,
    passwords: &BTreeMap<RepositoryId, SecretRef>,
) -> AgentConfig {
    let entries = repositories
        .iter()
        .map(|id| {
            let name = names.get(id).expect("a named repository");
            let entry = RepositoryConfig {
                locations: Default::default(),
                id: Some(id.clone()),
                settings: RepositorySettings {
                    repository: format!("/srv/{name}"),
                    repo_hot: None,
                    password: passwords
                        .get(id)
                        .cloned()
                        .unwrap_or_else(|| SecretRef::Inline(SecretValue::new("demo-password"))),
                    options: BTreeMap::new(),
                    options_hot: BTreeMap::new(),
                    options_cold: BTreeMap::new(),
                },
                maintenance: Maintenance::Local,
                group_by: GroupBy::default(),
                hooks: Hooks::default(),
                schedules: Default::default(),
            };
            (RepositoryAlias::parse(name).expect("an alias"), entry)
        })
        .collect();
    AgentConfig::new(
        AgentSettings::default(),
        Hooks::default(),
        entries,
        Vec::new(),
    )
    .expect("a valid configuration")
}

/// The access a listing of the repository `id` opens it with.
fn access(id: RepositoryId) -> RepositoryAccess {
    RepositoryAccess {
        repository: "/srv/photos".to_owned(),
        repo_hot: None,
        password: SecretValue::new("demo-password"),
        options: BTreeMap::new(),
        options_hot: BTreeMap::new(),
        options_cold: BTreeMap::new(),
        secrets: Vec::new(),
        id: Some(id),
        entry: None,
    }
}
