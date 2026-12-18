//! Steps for `features/maintenance/ownership.feature`: the hub's registry of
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
            .save(&maintaining(&holder.maintains, &names))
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
/// its name in `names`.
fn maintaining(
    repositories: &[RepositoryId],
    names: &BTreeMap<RepositoryId, String>,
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
                    password: SecretRef::Inline(SecretValue::new("demo-password")),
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

#[given(expr = "a hub that approved the machines {string} and {string}")]
fn a_hub_that_approved(world: &mut Agent, first: String, second: String) {
    world.ownership.register(&first, true);
    world.ownership.register(&second, true);
}

#[given(expr = "the machine {string} is waiting for the hub's approval")]
fn waiting_for_approval(world: &mut Agent, name: String) {
    world.ownership.register(&name, false);
}

#[given(expr = "the hub approved the machine {string}")]
fn approved(world: &mut Agent, name: String) {
    world.ownership.register(&name, true);
}

#[given(expr = "the machine {string} isn't known to the hub")]
fn unknown_to_the_hub(world: &mut Agent, name: String) {
    world.ownership.unknown(&name);
}

#[given(expr = "{string} holds the lease on {string}")]
async fn holds_the_lease(world: &mut Agent, machine: String, repository: String) {
    world.ownership.claim(&machine, &repository, false).await;
    assert!(
        matches!(world.ownership.outcome(&machine), ClaimOutcome::Granted(_)),
        "{machine} was granted {repository}"
    );
}

#[given(expr = "{string} can't reach the hub any more")]
fn cant_reach_the_hub(_world: &mut Agent, _machine: String) {
    // A machine that can't reach its hub reports nothing: no step of the
    // scenario has it report again.
}

#[when(expr = "{string} claims the repository {string}")]
async fn claims(world: &mut Agent, machine: String, repository: String) {
    world.ownership.claim(&machine, &repository, false).await;
}

#[when(expr = "{string} claims the repository {string}, which holds another machine's snapshots")]
async fn claims_with_others_snapshots(world: &mut Agent, machine: String, repository: String) {
    world.ownership.claim(&machine, &repository, true).await;
}

#[when(expr = "{string} and {string} claim the repository {string} at the same moment")]
async fn claim_at_once(world: &mut Agent, first: String, second: String, repository: String) {
    let id = world.ownership.repository(&repository);
    let entry = |id: RepositoryId| {
        RepositoryReports::new([RepositoryReport {
            repository: id,
            request: Maintenance::Local,
            holds_other_agents_snapshots: false,
            floor: None,
        }])
    };
    let use_case = world.ownership.use_case();
    let (a, b) = (
        world.ownership.machine(&first),
        world.ownership.machine(&second),
    );
    let (first_report, second_report) = (entry(id.clone()), entry(id));
    let (one, other) = futures::join!(
        use_case.report(a, &first_report, &[]),
        use_case.report(b, &second_report, &[])
    );
    world
        .ownership
        .last
        .insert(first.clone(), one.expect("the registry answers"));
    world
        .ownership
        .last
        .insert(second.clone(), other.expect("the registry answers"));
    world.ownership.racers = Some((first, second));
}

#[when(expr = "{string} stops using {string}")]
async fn stops_using(world: &mut Agent, machine: String, _repository: String) {
    world.ownership.report(&machine, Vec::new()).await;
}

#[when(expr = "{string} releases its lease on {string} at epoch {int}")]
async fn releases(world: &mut Agent, machine: String, repository: String, number: u64) {
    let agent = world.ownership.machine(&machine);
    let repository = world.ownership.repository(&repository);
    let released = world
        .ownership
        .use_case()
        .release(agent, &repository, epoch(number))
        .await
        .expect("the registry answers");
    if released.is_ok() {
        world.ownership.told.remove(&(machine, repository));
    }
    world.ownership.released = Some(released);
}

#[given(expr = "{int} days passed on the hub")]
#[when(expr = "{int} days pass on the hub")]
fn days_pass(world: &mut Agent, days: i64) {
    world.ownership.pass(SignedDuration::from_hours(24 * days));
}

#[when("1 hour passes on the hub")]
fn an_hour_passes(world: &mut Agent) {
    world.ownership.pass(SignedDuration::from_hours(1));
}

#[when(expr = "the hub's clock is set back {int} days")]
fn clock_set_back(world: &mut Agent, days: i64) {
    world
        .ownership
        .clock
        .set_back(SignedDuration::from_hours(24 * days));
}

#[when(expr = "the hub's clock is set forward {int} days")]
fn clock_set_forward(world: &mut Agent, days: i64) {
    // Only the wall clock steps: the hub's monotonic time doesn't move.
    world
        .ownership
        .clock
        .suspend(SignedDuration::from_hours(24 * days));
}

#[given(expr = "{string} reported the repository {string} without claiming it")]
async fn reported_without_claim(world: &mut Agent, machine: String, repository: String) {
    world
        .ownership
        .report_without_claim(&machine, &repository)
        .await;
}

#[given("the hub's database is backed up")]
#[when("the hub's database is backed up")]
fn database_backed_up(world: &mut Agent) {
    world.ownership.backup = Some(world.ownership.owners.backup());
}

#[when("the hub is restored from that backup and starts")]
fn restored_and_starts(world: &mut Agent) {
    let backup = world.ownership.backup.take().expect("a backup was made");
    world.ownership.start_hub(Arc::new(backup));
}

#[when("the hub restarts")]
fn hub_restarts(world: &mut Agent) {
    let owners = world.ownership.owners.clone();
    world.ownership.start_hub(owners);
}

#[when(expr = "7 days and 1 hour pass while {string} and {string} keep claiming {string}")]
async fn time_passes_while_claiming(
    world: &mut Agent,
    first: String,
    second: String,
    repository: String,
) {
    for _ in 0..7 {
        world.ownership.pass(SignedDuration::from_hours(24));
        world.ownership.claim(&first, &repository, false).await;
        world.ownership.claim(&second, &repository, false).await;
    }
    world.ownership.pass(SignedDuration::from_hours(1));
    world.ownership.claim(&first, &repository, false).await;
    world.ownership.claim(&second, &repository, false).await;
}

#[then(expr = "{string} holds the lease on {string} at epoch {int}, for 7 days from now")]
async fn holds_for_7_days(world: &mut Agent, machine: String, repository: String, number: u64) {
    let expected = Lease {
        holder: world.ownership.machine(&machine),
        epoch: epoch(number),
        expires_at: world
            .ownership
            .clock
            .now()
            .checked_add(SignedDuration::from_hours(7 * 24))
            .unwrap(),
    };
    assert_eq!(world.ownership.binding(&repository).await, Some(expected));
    assert!(
        matches!(
            world.ownership.outcome(&machine),
            ClaimOutcome::Granted(lease) | ClaimOutcome::Renewed(lease) if lease == expected
        ),
        "{machine} was told of its lease: {:?}",
        world.ownership.last.get(&machine)
    );
}

#[then(expr = "{string} holds the lease on {string} at epoch {int}")]
async fn holds_at_epoch(world: &mut Agent, machine: String, repository: String, number: u64) {
    let holder = world.ownership.machine(&machine);
    let lease = world.ownership.binding(&repository).await;
    assert_eq!(
        lease.map(|lease| (lease.holder, lease.epoch)),
        Some((holder, epoch(number)))
    );
}

#[then(expr = "exactly one of them holds the lease on {string}")]
async fn one_of_them_holds(world: &mut Agent, repository: String) {
    let (first, second) = world
        .ownership
        .racers
        .clone()
        .expect("two machines claimed");
    let holders = [&first, &second]
        .into_iter()
        .filter(|machine| matches!(world.ownership.outcome(machine), ClaimOutcome::Granted(_)))
        .count();
    assert_eq!(holders, 1, "{:?}", world.ownership.last);
    let lease = world.ownership.binding(&repository).await.expect("a lease");
    assert!(
        [first, second]
            .iter()
            .any(|machine| world.ownership.machine(machine) == lease.holder)
    );
}

#[then("the other's claim was refused because that one holds the lease")]
fn the_other_refused(world: &mut Agent) {
    let (first, second) = world
        .ownership
        .racers
        .clone()
        .expect("two machines claimed");
    let (winner, loser) = if matches!(world.ownership.outcome(&first), ClaimOutcome::Granted(_)) {
        (first, second)
    } else {
        (second, first)
    };
    assert_eq!(
        world.ownership.outcome(&loser),
        ClaimOutcome::Refused(ClaimRefused::HeldByAnother(
            world.ownership.machine(&winner)
        ))
    );
}

#[then(expr = "the claim of {string} was refused because {string} holds the lease")]
fn refused_held(world: &mut Agent, machine: String, holder: String) {
    assert_eq!(
        world.ownership.outcome(&machine),
        ClaimOutcome::Refused(ClaimRefused::HeldByAnother(
            world.ownership.machine(&holder)
        ))
    );
}

#[then(expr = "the claim of {string} was refused because another machine uses the repository")]
fn refused_shared(world: &mut Agent, machine: String) {
    assert_eq!(
        world.ownership.outcome(&machine),
        ClaimOutcome::Refused(ClaimRefused::Shared)
    );
}

#[then(expr = "the claim of {string} was refused because the hub is in recovery mode")]
fn refused_recovering(world: &mut Agent, machine: String) {
    assert_eq!(
        world.ownership.outcome(&machine),
        ClaimOutcome::Refused(ClaimRefused::Recovering)
    );
}

#[then("the hub is in recovery mode")]
async fn in_recovery(world: &mut Agent) {
    assert!(world.ownership.use_case().recovering().await.unwrap());
}

#[then("the hub isn't in recovery mode")]
async fn not_in_recovery(world: &mut Agent) {
    assert!(!world.ownership.use_case().recovering().await.unwrap());
}

#[when("a person confirms on the hub that the old hub is stopped or gone")]
async fn confirms_old_hub_gone(world: &mut Agent) {
    assert_eq!(
        world.ownership.use_case().end_recovery().await.unwrap(),
        RecoveryEnd::Ended
    );
}

/// On another computer than its data folder records, the confirmation is
/// refused and changes nothing: only the recovery handover ends recovery
/// mode there (decision 137).
#[then("a person's confirmation on the hub that the old hub is stopped or gone doesn't end it")]
async fn confirmation_refused(world: &mut Agent) {
    assert_eq!(
        world.ownership.use_case().end_recovery().await.unwrap(),
        RecoveryEnd::NeedsHandover
    );
    assert!(world.ownership.use_case().recovering().await.unwrap());
    assert!(
        world.ownership.use_case().needs_handover(),
        "the page is told only the recovery handover ends it"
    );
}

#[given(
    "the hub's data folder is copied with its key files to a computer with another machine identifier"
)]
fn copied_to_another_computer(world: &mut Agent) {
    // The in-memory key files go with it; the data folder still records
    // the computer it was copied from.
    world.ownership.computer =
        Arc::new(FakeThisMachine::new(Some("new-computer")).with_recorded("hub"));
}

#[given("the hub's computer gives no machine identifier, as a container without its own does")]
fn computer_gives_none(world: &mut Agent) {
    world.ownership.computer = Arc::new(FakeThisMachine::new(None).with_recorded("hub"));
}

#[given("the hub's data folder records a machine identifier that can't be read")]
fn record_unreadable(world: &mut Agent) {
    let computer = FakeThisMachine::new(Some("hub")).with_recorded("hub");
    computer.refuse_recorded(Some(MachineError {
        detail: "machine-identifier holds no machine identifier".to_owned(),
    }));
    world.ownership.computer = Arc::new(computer);
}

#[then("the hub doesn't start, as its machine identifier can't be read")]
fn start_refused_unread(world: &mut Agent) {
    assert!(
        world.ownership.start_refused.is_some(),
        "the hub started, unable to tell a copy of itself"
    );
}

#[when("the hub starts")]
fn hub_starts(world: &mut Agent) {
    let owners = world.ownership.owners.clone();
    world.ownership.start_hub(owners);
}

#[then("the hub's data folder records this computer's machine identifier")]
fn records_this_computer(world: &mut Agent) {
    let recorded = app::ports::ThisMachine::recorded(world.ownership.computer.as_ref()).unwrap();
    assert_eq!(
        recorded.as_ref().map(MachineIdentifier::as_str),
        Some("new-computer")
    );
}

#[then(expr = "the claim of {string} was refused because the hub has just started")]
fn refused_starting(world: &mut Agent, machine: String) {
    assert_eq!(
        world.ownership.outcome(&machine),
        ClaimOutcome::Refused(ClaimRefused::Starting)
    );
}

#[then(expr = "the claim of {string} was refused because it didn't prove it holds the lease")]
fn refused_unproven(world: &mut Agent, machine: String) {
    assert_eq!(
        world.ownership.outcome(&machine),
        ClaimOutcome::Refused(ClaimRefused::Unproven)
    );
}

#[given(expr = "{string} sends no floor with its reports")]
fn sends_no_floor(world: &mut Agent, machine: String) {
    world.ownership.floorless.insert(machine);
}

#[then(
    expr = "the lease of {string} on {string} wasn't renewed, because another machine uses the repository"
)]
async fn not_renewed(world: &mut Agent, machine: String, repository: String) {
    let granted = *world
        .ownership
        .granted
        .get(&machine)
        .expect("a granted lease");
    assert_eq!(
        world.ownership.outcome(&machine),
        ClaimOutcome::Unrenewed(granted)
    );
    assert_eq!(world.ownership.binding(&repository).await, Some(granted));
}

#[then(expr = "the lease of {string} on {string} still runs out 7 days after it was granted")]
async fn still_runs_out(world: &mut Agent, machine: String, repository: String) {
    let granted = *world
        .ownership
        .granted
        .get(&machine)
        .expect("a granted lease");
    assert_eq!(
        world.ownership.outcome(&machine),
        ClaimOutcome::Renewed(granted)
    );
    assert_eq!(world.ownership.binding(&repository).await, Some(granted));
}

#[then(expr = "nobody holds the lease on {string}")]
async fn nobody_holds(world: &mut Agent, repository: String) {
    assert_eq!(world.ownership.binding(&repository).await, None);
}

#[then("the release was refused")]
fn release_refused(world: &mut Agent) {
    assert_eq!(world.ownership.released, Some(Err(ReleaseRefused)));
}

#[then(expr = "the hub decided nothing of the report of {string}")]
fn decided_nothing(world: &mut Agent, machine: String) {
    assert_eq!(
        world.ownership.last.get(&machine),
        Some(&Reported::NotApproved)
    );
}

#[given(expr = "{string} is paired with the hub and has heard no grant from it")]
async fn paired_no_grant(world: &mut Agent, machine: String) {
    world
        .ownership
        .start_machine(&machine, true, SignedDuration::ZERO)
        .await;
}

#[given(expr = "{string} isn't paired with a hub")]
async fn not_paired(world: &mut Agent, machine: String) {
    world
        .ownership
        .start_machine(&machine, false, SignedDuration::ZERO)
        .await;
}

#[given(expr = "the clock of {string} runs {int} days behind the hub's")]
async fn clock_behind(world: &mut Agent, machine: String, days: i64) {
    world
        .ownership
        .start_machine(&machine, true, SignedDuration::from_hours(-24 * days))
        .await;
}

#[given(expr = "the clock of {string} runs {int} days ahead of the hub's")]
async fn clock_ahead(world: &mut Agent, machine: String, days: i64) {
    world
        .ownership
        .start_machine(&machine, true, SignedDuration::from_hours(24 * days))
        .await;
}

#[given(expr = "{string} claims the repository {string} and hears the hub's grants")]
#[when(expr = "{string} claims the repository {string} and hears the hub's grants")]
async fn claims_and_hears(world: &mut Agent, machine: String, repository: String) {
    world.ownership.hear(&machine, &repository).await;
}

#[when(
    expr = "{string} claims the repository {string} and hears the hub's grants every hour for {int} days"
)]
async fn hears_every_hour(world: &mut Agent, machine: String, repository: String, days: u32) {
    for _ in 0..days * 24 {
        world.ownership.hear(&machine, &repository).await;
        world.ownership.watch_both(&repository).await;
        world.ownership.pass(SignedDuration::from_hours(1));
        world.ownership.watch_both(&repository).await;
    }
    world.ownership.hear(&machine, &repository).await;
    world.ownership.watch_both(&repository).await;
}

#[given(expr = "{string} heard a grant of {string} at epoch {int}")]
async fn heard_a_grant(world: &mut Agent, machine: String, repository: String, number: u64) {
    let grants = world
        .ownership
        .grant_at(&machine, &repository, number, SignedBy::TheHub)
        .await;
    world.ownership.take(&machine, &grants).await;
    assert_eq!(world.ownership.holder(&machine).await.refused, vec![]);
}

#[given(expr = "{string} heard a grant of {string} at epoch {int} signed by another hub's key")]
async fn heard_another_hubs_grant(
    world: &mut Agent,
    machine: String,
    repository: String,
    number: u64,
) {
    // The hub has keys of its own, which signed none of it.
    world.ownership.keys().await;
    let grants = world
        .ownership
        .grant_at(&machine, &repository, number, SignedBy::AnotherHub)
        .await;
    world.ownership.take(&machine, &grants).await;
    assert_eq!(world.ownership.holder(&machine).await.refused, vec![]);
}

#[when("the person recovers the hub with its recovery seed")]
async fn recovers_the_hub(world: &mut Agent) {
    world.ownership.recover_hub(false).await;
}

#[when("the person recovers the hub with its recovery seed, its hub key lost")]
async fn recovers_the_hub_key_lost(world: &mut Agent) {
    world.ownership.recover_hub(true).await;
}

/// `machine` takes a grant of `repository` at `number` signed `by`, and
/// refuses none of it.
async fn hears_a_grant(
    world: &mut Agent,
    machine: &str,
    repository: &str,
    number: u64,
    by: SignedBy,
) {
    let grants = world
        .ownership
        .grant_at(machine, repository, number, by)
        .await;
    world.ownership.take(machine, &grants).await;
    assert_eq!(world.ownership.holder(machine).await.refused, vec![]);
}

#[when(
    expr = "{string} hears a grant of {string} at epoch {int} signed by the key the recovery replaced"
)]
async fn hears_the_replaced_keys_grant(
    world: &mut Agent,
    machine: String,
    repository: String,
    number: u64,
) {
    hears_a_grant(
        world,
        &machine,
        &repository,
        number,
        SignedBy::TheReplacedKey,
    )
    .await;
}

#[when(expr = "{string} hears a grant of {string} at epoch {int} signed by another hub's key")]
async fn hears_another_hubs_grant(
    world: &mut Agent,
    machine: String,
    repository: String,
    number: u64,
) {
    hears_a_grant(world, &machine, &repository, number, SignedBy::AnotherHub).await;
}

#[when(expr = "the hub grants {string} the repository {string} at epoch {int}")]
async fn hub_grants_at(world: &mut Agent, machine: String, repository: String, number: u64) {
    let grants = world
        .ownership
        .grant_at(&machine, &repository, number, SignedBy::TheHub)
        .await;
    world.ownership.take(&machine, &grants).await;
}

#[given(expr = "{string} lost its hub and holds no pin")]
async fn lost_its_hub(world: &mut Agent, machine: String) {
    let holder = world.ownership.holder(&machine).await;
    let fresh = Arc::new(InMemoryIdentity::default());
    // The machine keeps its own key: only the hub's pin is gone.
    if let Some(seed) = holder.identity.seed(SeedFile::AgentKey).await.unwrap() {
        fresh.keep_seed(SeedFile::AgentKey, seed).await.unwrap();
    }
    holder.identity = fresh.clone();
    holder.leases = Arc::new(MaintenanceLeases::new(
        fresh,
        holder.cache.clone(),
        holder.clock.clone(),
    ));
}

#[given(expr = "{string} paired with a hub from its token")]
async fn paired_from_a_token(world: &mut Agent, machine: String) {
    world
        .ownership
        .start_machine(&machine, false, SignedDuration::ZERO)
        .await;
    let hub = world.ownership.make_hub().await;
    world.ownership.pair(&machine, hub).await;
}

#[when(expr = "{string} pairs with a new hub")]
async fn pairs_with_a_new_hub(world: &mut Agent, machine: String) {
    let hub = world.ownership.make_hub().await;
    world.ownership.pair(&machine, hub).await;
}

#[when(expr = "{string} pairs again with that hub from a new token")]
async fn pairs_again(world: &mut Agent, machine: String) {
    let hub = world
        .ownership
        .paired_with
        .take()
        .expect("a hub the machine paired with");
    world.ownership.pair(&machine, hub).await;
}

#[when(expr = "the new hub grants {string} the repository {string} at epoch {int}")]
async fn new_hub_grants_at(world: &mut Agent, machine: String, repository: String, number: u64) {
    hub_grants_at(world, machine, repository, number).await;
}

#[when(expr = "{string} stops using {string} and the hub acknowledges its release")]
async fn stops_and_released(world: &mut Agent, machine: String, repository: String) {
    let agent = world.ownership.machine(&machine);
    let id = world.ownership.repository(&repository);
    let leases = world.ownership.holder(&machine).await.leases.clone();
    for (held, at) in leases.held().await.expect("the cache answers") {
        if held != id {
            continue;
        }
        world
            .ownership
            .use_case()
            .release(agent, &held, at)
            .await
            .expect("the registry answers")
            .expect("the hub takes the holder's release");
        leases.released(&held, at).await.expect("the cache answers");
    }
    world.ownership.report(&machine, Vec::new()).await;
}

#[then(expr = "{string} may maintain {string}")]
async fn may_maintain(world: &mut Agent, machine: String, repository: String) {
    assert_eq!(world.ownership.permits(&machine, &repository).await, Ok(()));
}

#[then(expr = "{string} may not maintain {string}, because it holds no lease on it")]
async fn may_not_none_held(world: &mut Agent, machine: String, repository: String) {
    assert_eq!(
        world.ownership.permits(&machine, &repository).await,
        Err(NoLease::NoneHeld)
    );
}

#[then(expr = "{string} may not maintain {string}, because its lease ran out")]
async fn may_not_ran_out(world: &mut Agent, machine: String, repository: String) {
    assert_eq!(
        world.ownership.permits(&machine, &repository).await,
        Err(NoLease::RanOut)
    );
}

#[then(expr = "{string} and {string} never both may maintain {string}")]
async fn never_both(world: &mut Agent, first: String, second: String, repository: String) {
    let both = world.ownership.permits(&first, &repository).await.is_ok()
        && world.ownership.permits(&second, &repository).await.is_ok();
    assert!(
        !world.ownership.both_maintained && !both,
        "{first} and {second} both maintained {repository} at once"
    );
}

#[then(expr = "{string} refused the grant of {string} as below the highest it has seen")]
async fn refused_lower(world: &mut Agent, machine: String, repository: String) {
    let id = world.ownership.repository(&repository);
    let refused = &world.ownership.holder(&machine).await.refused;
    assert!(
        matches!(refused.as_slice(), [EpochLower { repository, .. }] if *repository == id),
        "{refused:?}"
    );
}

/// `machine`'s configuration: `repository`, of its ID on the hub, asking
/// `maintenance` of it, and, when `rule` names a channel, a rule that sends
/// `repo.maintenance_paused` to that webhook channel.
async fn asks_to_maintain_with(
    world: &mut Agent,
    machine: &str,
    repository: &str,
    maintenance: Maintenance,
    rule: Option<(&str, EventKind)>,
) {
    let entry = repository_entry(world, repository, maintenance);
    let mut config = AgentConfig::new(
        AgentSettings::default(),
        Hooks::default(),
        BTreeMap::from([(RepositoryAlias::parse(repository).unwrap(), entry)]),
        vec![],
    )
    .unwrap();
    let secrets = Arc::new(FakeSecrets::new());
    if let Some((name, event)) = rule {
        secrets.set_env("DEMO_OPS_URL", "https://ops.example/hook");
        let channel = ChannelName::parse(name).unwrap();
        let notifications = Notifications::new(
            BTreeMap::from([(
                channel.clone(),
                Channel::new(
                    ChannelKind::Webhook,
                    SecretRef::Env("DEMO_OPS_URL".to_owned()),
                    None,
                )
                .unwrap(),
            )]),
            BTreeMap::from([(
                RuleName::parse(name).unwrap(),
                Rule::new(BTreeSet::from([event]), channel, BTreeSet::new(), None).unwrap(),
            )]),
        )
        .unwrap();
        config = config.with_notifications(notifications).unwrap();
    }
    keeps_config(world, machine, &config, secrets).await;
}

/// The entry of `repository`, of its ID on the hub, asking `maintenance`
/// of it.
fn repository_entry(
    world: &mut Agent,
    repository: &str,
    maintenance: Maintenance,
) -> RepositoryConfig {
    RepositoryConfig {
        locations: Default::default(),
        id: Some(world.ownership.repository(repository)),
        settings: RepositorySettings {
            repository: format!("/srv/{repository}"),
            repo_hot: None,
            password: SecretRef::Env("DEMO_PASSWORD".to_owned()),
            options: BTreeMap::new(),
            options_hot: BTreeMap::new(),
            options_cold: BTreeMap::new(),
        },
        maintenance,
        group_by: GroupBy::default(),
        hooks: Hooks::default(),
        schedules: Default::default(),
    }
}

/// `machine` keeps `config`, its secrets from `secrets`, and tells its
/// notification rules through it.
async fn keeps_config(
    world: &mut Agent,
    machine: &str,
    config: &AgentConfig,
    secrets: Arc<FakeSecrets>,
) {
    let store = InMemoryConfigStore::new();
    store.save(config).await.unwrap();
    let config: Arc<dyn ConfigStore> = Arc::new(store);
    let notifier = Arc::new(RecordingNotifier::new());
    let notify = Arc::new(Notify::new(
        config.clone(),
        Arc::new(InMemoryOperationStore::new()),
        secrets,
        notifier.clone(),
    ));
    world.ownership.watchers.insert(
        machine.to_owned(),
        Watcher {
            config,
            notify,
            notifier,
        },
    );
}

#[given(expr = "{string} asks to maintain {string}")]
async fn asks_to_maintain(world: &mut Agent, machine: String, repository: String) {
    asks_to_maintain_with(world, &machine, &repository, Maintenance::Local, None).await;
}

#[given(expr = "{string} keeps {string} without maintaining it")]
async fn keeps_without_maintaining(world: &mut Agent, machine: String, repository: String) {
    asks_to_maintain_with(world, &machine, &repository, Maintenance::None, None).await;
}

/// `machine` turns maintenance of `repository` on, as the Snapshots page's
/// toggle does, which notes a pause at once when it holds no lease (#1671).
#[when(expr = "{string} turns on maintenance of {string}")]
async fn turns_on_maintenance(world: &mut Agent, machine: String, repository: String) {
    let leases = world.ownership.holder(&machine).await.leases.clone();
    let config = watcher(world, &machine).config.clone();
    let changed = app::repositories::ChangeMaintainer::new(
        config,
        Arc::new(InMemoryOperationStore::new()),
        Arc::default(),
    )
    .with_leases(leases)
    .change(&RepositoryAlias::parse(&repository).unwrap(), true)
    .await;
    assert_eq!(changed, Ok(Maintenance::Local));
}

#[given(
    expr = "{string} asks to maintain {string}, with a rule that sends \"repo.maintenance_paused\" to the webhook channel {string}"
)]
async fn asks_to_maintain_with_a_rule(
    world: &mut Agent,
    machine: String,
    repository: String,
    channel: String,
) {
    asks_to_maintain_with(
        world,
        &machine,
        &repository,
        Maintenance::Local,
        Some((&channel, EventKind::RepoMaintenancePaused)),
    )
    .await;
}

#[when("a day passes on the hub")]
fn a_day_passes(world: &mut Agent) {
    world.ownership.pass(SignedDuration::from_hours(24));
}

#[when(expr = "{string} watches its maintenance")]
async fn watches(world: &mut Agent, machine: String) {
    let leases = world.ownership.holder(&machine).await.leases.clone();
    let watcher = watcher(world, &machine);
    let watch = WatchPauses::new(watcher.config.clone(), leases, watcher.notify.clone());
    assert_eq!(watch.watch().await, vec![]);
}

/// Since when `machine` says its maintenance of `repository` is paused.
async fn paused(world: &mut Agent, machine: &str, repository: &str) -> Option<Timestamp> {
    let id = world.ownership.repository(repository);
    world
        .ownership
        .holder(machine)
        .await
        .leases
        .paused(Some(&id))
        .await
}

/// `days` days before now on `machine`'s clock.
async fn days_ago(world: &mut Agent, machine: &str, days: i64) -> Timestamp {
    let now = world.ownership.holder(machine).await.clock.now();
    now.checked_sub(SignedDuration::from_hours(24 * days))
        .unwrap()
}

#[then(
    expr = "maintenance of {string} on {string} is paused since its lease ran out {int} days ago"
)]
#[then(expr = "maintenance of {string} on {string} is paused since {int} days ago")]
async fn paused_since(world: &mut Agent, repository: String, machine: String, days: i64) {
    let since = days_ago(world, &machine, days).await;
    assert_eq!(paused(world, &machine, &repository).await, Some(since));
}

/// Paused since `machine`'s clock reads now: turning maintenance on noted
/// the pause the moment it saw no lease, with no watch since (#1671).
#[then(expr = "maintenance of {string} on {string} is paused since now")]
async fn paused_since_now(world: &mut Agent, repository: String, machine: String) {
    let now = world.ownership.holder(&machine).await.clock.now();
    assert_eq!(paused(world, &machine, &repository).await, Some(now));
}

#[then(expr = "maintenance of {string} on {string} isn't paused")]
async fn not_paused(world: &mut Agent, repository: String, machine: String) {
    assert_eq!(paused(world, &machine, &repository).await, None);
}

/// The watcher of the machine the scenario named.
fn watcher<'a>(world: &'a Agent, machine: &str) -> &'a Watcher {
    world
        .ownership
        .watchers
        .get(machine)
        .expect("a machine the scenario named")
}

#[then(expr = "{string} sent no notification")]
fn sent_nothing(world: &mut Agent, machine: String) {
    let sent = watcher(world, &machine).notifier.delivered();
    assert!(sent.is_empty(), "{sent:?}");
}

#[then(
    expr = "{string} was sent {string} for the repository {string}, paused since {int} days ago"
)]
async fn was_sent(
    world: &mut Agent,
    channel: String,
    event: String,
    repository: String,
    days: i64,
) {
    let machine = world.ownership.watchers.keys().next().cloned().unwrap();
    let since = days_ago(world, &machine, days).await;
    let sent = watcher(world, &machine).notifier.delivered();
    let [notification] = sent.as_slice() else {
        panic!("one notification to {channel}: {sent:?}");
    };
    assert_eq!(notification.event.kind.name(), event);
    assert_eq!(
        notification.event.repository,
        Some(RepositoryAlias::parse(&repository).unwrap())
    );
    assert_eq!(notification.event.at, since);
    assert_eq!(notification.event.operation, None);
}

#[then(expr = "{string} was sent {string} only once")]
fn sent_once(world: &mut Agent, channel: String, event: String) {
    let sent: Vec<_> = world
        .ownership
        .watchers
        .values()
        .flat_map(|watcher| watcher.notifier.delivered())
        .filter(|notification| notification.event.kind.name() == event)
        .collect();
    assert_eq!(sent.len(), 1, "{event} to {channel}: {sent:?}");
}

#[given(expr = "{string} asks to maintain the repository {string}")]
async fn asks_to_maintain_the_repository(world: &mut Agent, machine: String, repository: String) {
    let id = world.ownership.repository(&repository);
    world.ownership.holder(&machine).await.maintains.push(id);
}

#[given(
    expr = "{string} listed {string}, which holds a snapshot another machine made {int} days ago"
)]
async fn listed_another_machines(
    world: &mut Agent,
    machine: String,
    repository: String,
    days: i64,
) {
    world
        .ownership
        .list(&machine, &repository, another_machine(), days)
        .await;
}

#[given(expr = "{string} listed {string}, which holds only its own snapshots")]
async fn listed_its_own(world: &mut Agent, machine: String, repository: String) {
    let me = world.ownership.machine(&machine);
    world.ownership.list(&machine, &repository, me, 1).await;
}

#[given(
    expr = "{string} listed {string}, which holds the history its earlier installation made {int} days ago"
)]
async fn listed_earlier_history(world: &mut Agent, machine: String, repository: String, days: i64) {
    world
        .ownership
        .list(&machine, &repository, earlier_installation(), days)
        .await;
}

/// An adoption rewrites the history under this machine's agent tag (§16,
/// decision 62), so the listing after it shows this machine's tag.
#[given(
    expr = "{string} listed {string}, which holds the history its earlier installation made {int} days ago, adopted since"
)]
async fn listed_adopted_history(world: &mut Agent, machine: String, repository: String, days: i64) {
    let me = world.ownership.machine(&machine);
    world.ownership.list(&machine, &repository, me, days).await;
}

#[when(expr = "{string} reports the repositories it uses")]
async fn reports_its_repositories(world: &mut Agent, machine: String) {
    world.ownership.report_uses(&machine).await;
}

#[then(expr = "{string} told the hub that {string} holds another machine's snapshots")]
async fn told_others(world: &mut Agent, machine: String, repository: String) {
    let told = world.ownership.told(&machine, &repository).await;
    assert!(told.holds_other_agents_snapshots, "{told:?}");
}

#[then(expr = "{string} told the hub that {string} holds no other machine's snapshots")]
async fn told_no_others(world: &mut Agent, machine: String, repository: String) {
    let told = world.ownership.told(&machine, &repository).await;
    assert!(!told.holds_other_agents_snapshots, "{told:?}");
}

#[given(expr = "{string} holds only snapshots {string} made")]
async fn holds_only_own(world: &mut Agent, repository: String, machine: String) {
    let id = world.ownership.repository(&repository);
    let me = world.ownership.machine(&machine);
    let holder = world.ownership.holder(&machine).await;
    let made = holder.clock.now() - SignedDuration::from_hours(24);
    holder.engine.holds(id, vec![snapshot_of(me, made)]);
}

#[given(expr = "{string} synced with the hub")]
#[when(expr = "{string} syncs with the hub")]
async fn syncs(world: &mut Agent, machine: String) {
    world.ownership.sync(&machine).await;
}

#[when(expr = "another machine backs up to {string}")]
async fn another_backs_up(world: &mut Agent, repository: String) {
    let id = world.ownership.repository(&repository);
    for holder in world.ownership.holders.values() {
        let made = holder.clock.now();
        holder
            .engine
            .holds(id.clone(), vec![snapshot_of(another_machine(), made)]);
    }
}

#[then(expr = "{string} listed {string} {int} time(s)")]
async fn listed_times(world: &mut Agent, machine: String, repository: String, times: usize) {
    let id = world.ownership.repository(&repository);
    let holder = world.ownership.holder(&machine).await;
    assert_eq!(holder.engine.listings(&id), times);
}

// The hub's recovery hold (decision 185).

/// Keeps a recovery hold made at the hub's now in its data folder, as a
/// recovery onto an empty data folder will, and starts the hub again, as
/// the hold is read at the start.
#[given("the hub was recovered onto an empty data folder just now")]
#[when("the hub was recovered onto an empty data folder just now")]
async fn recovered_onto_empty(world: &mut Agent) {
    let made = world.ownership.clock.now();
    world
        .ownership
        .hold_files
        .write_recovery_hold(&domain::fleet::RecoveryHold::new(made))
        .await
        .unwrap();
    let owners = world.ownership.owners.clone();
    world.ownership.start_hub(owners);
}

#[given("the hub's recovery hold file is there but can't be read")]
fn hold_unreadable(world: &mut Agent) {
    world
        .ownership
        .hold_files
        .refuse_hold(Some(app::ports::IdentityError::Damaged {
            file: domain::fleet::KeyFile::HubRecoveryHold,
        }));
    let owners = world.ownership.owners.clone();
    world.ownership.start_hub(owners);
}

#[then(expr = "the claim of {string} was refused because the hub's recovery hold runs")]
fn refused_held_by_hold(world: &mut Agent, machine: String) {
    assert_eq!(
        world.ownership.outcome(&machine),
        ClaimOutcome::Refused(ClaimRefused::Held)
    );
}

#[when(expr = "{string} reports the repository {string} without claiming it")]
async fn reports_without_claim(world: &mut Agent, machine: String, repository: String) {
    world
        .ownership
        .report_without_claim(&machine, &repository)
        .await;
}

/// A report that claims nothing is told so while the hold runs, never
/// refused as a claim would be.
#[then(expr = "the report of {string} claimed nothing")]
fn claimed_nothing(world: &mut Agent, machine: String) {
    assert_eq!(world.ownership.outcome(&machine), ClaimOutcome::NoClaim);
}

/// The leases of the machine that runs the hub: it isn't paired, so its
/// maintenance of its own claims no lease, and only the hold holds it.
fn hubs_own_leases(world: &Agent) -> MaintenanceLeases {
    MaintenanceLeases::new(
        Arc::new(InMemoryIdentity::default()),
        Arc::new(InMemoryLeaseCache::default()),
        world.ownership.clock.clone(),
    )
    .with_hold(world.ownership.hold.clone())
}

#[then(expr = "the hub's own maintenance of {string} is refused because its recovery hold runs")]
async fn hubs_own_refused(world: &mut Agent, repository: String) {
    let id = world.ownership.repository(&repository);
    assert_eq!(
        hubs_own_leases(world).permits(Some(&id)).await,
        Err(NoLease::RecoveryHold)
    );
}

/// The hold no longer refuses the hub's own maintenance. This is the hold's
/// gate alone: whether a machine holds a lease on the repository is not
/// looked at here (#2027).
#[then(expr = "the recovery hold no longer refuses the hub's own maintenance of {string}")]
async fn hubs_own_not_held(world: &mut Agent, repository: String) {
    let id = world.ownership.repository(&repository);
    assert_eq!(hubs_own_leases(world).permits(Some(&id)).await, Ok(None));
}

#[then(
    expr = "the hub's own maintenance of {string} is refused until a person mends its recovery hold file and restarts the hub"
)]
async fn hubs_own_refused_unreadable(world: &mut Agent, repository: String) {
    let id = world.ownership.repository(&repository);
    assert_eq!(
        hubs_own_leases(world).permits(Some(&id)).await,
        Err(NoLease::HoldUnreadable)
    );
}

#[when("7 days and 1 hour less 1 second pass on the hub")]
fn hold_less_a_second(world: &mut Agent) {
    world
        .ownership
        .pass(domain::fleet::HOLD - SignedDuration::from_secs(1));
}

#[when("1 second passes on the hub")]
fn a_second_passes(world: &mut Agent) {
    world.ownership.pass(SignedDuration::from_secs(1));
}

#[when("3 days less 1 second pass on the hub")]
fn three_days_less_a_second(world: &mut Agent) {
    world
        .ownership
        .pass(SignedDuration::from_hours(72) - SignedDuration::from_secs(1));
}

#[when("7 days and 1 hour pass on the hub")]
fn seven_days_and_an_hour(world: &mut Agent) {
    world.ownership.pass(SignedDuration::from_hours(7 * 24 + 1));
}

#[when("30 minutes pass on the hub")]
fn half_an_hour_passes(world: &mut Agent) {
    world.ownership.pass(SignedDuration::from_mins(30));
}

/// The daemon writes the time the hold ran at least every hour.
#[when(
    expr = "{int} hours pass on the hub, which writes the time its recovery hold ran every hour"
)]
async fn hours_pass_counted(world: &mut Agent, hours: u32) {
    for _ in 0..hours {
        world.ownership.pass(SignedDuration::from_hours(1));
        world.ownership.hold.count().await.unwrap();
    }
}

#[when("the hub stops without writing the time its recovery hold ran, and starts again")]
fn crashes_and_starts(world: &mut Agent) {
    let owners = world.ownership.owners.clone();
    world.ownership.start_hub(owners);
}

#[then(expr = "the hub's recovery hold has {int} hours left")]
fn hold_left(world: &mut Agent, hours: i64) {
    assert_eq!(
        world.ownership.hold.standing(),
        HoldStanding::Running {
            left: SignedDuration::from_hours(hours)
        }
    );
}

/// The hub's own machine ID, which no machine paired with it has.
fn the_hub() -> AgentId {
    AgentId::from_uuid(Uuid::from_u128(0x40b))
}

/// The hub's configuration: `repository`, at `/srv/<repository>`, which it
/// asks to maintain itself (`local`).
fn hub_config(repository: &str, id: RepositoryId) -> AgentConfig {
    let entry = RepositoryConfig {
        locations: Default::default(),
        id: Some(id),
        settings: RepositorySettings {
            repository: format!("/srv/{repository}"),
            repo_hot: None,
            password: SecretRef::Inline(SecretValue::new("demo-password")),
            options: BTreeMap::new(),
            options_hot: BTreeMap::new(),
            options_cold: BTreeMap::new(),
        },
        maintenance: Maintenance::Local,
        group_by: GroupBy::default(),
        hooks: Hooks::default(),
        schedules: Default::default(),
    };
    AgentConfig::new(
        AgentSettings::default(),
        Hooks::default(),
        BTreeMap::from([(RepositoryAlias::parse(repository).unwrap(), entry)]),
        vec![],
    )
    .unwrap()
}

/// An engine that opens each repository of the scenario at
/// `/srv/<name>`, and lists no snapshots in it.
struct OpensByPath(BTreeMap<String, RepositoryId>);

struct NothingToStop;

#[async_trait::async_trait]
impl app::ports::JobControl for NothingToStop {
    async fn stop(&mut self) {}
}

#[async_trait::async_trait]
impl Engine for OpensByPath {
    async fn run(
        &self,
        _op: OperationId,
        job: Job,
    ) -> Result<app::ports::RunningJob, app::ports::EngineError> {
        let result = match job {
            Job::Identify(access) => app::ports::EngineResult::Repository {
                id: self.0.get(&access.repository).cloned().ok_or_else(|| {
                    app::ports::EngineError::Unavailable {
                        detail: format!("no repository at {}", access.repository),
                    }
                })?,
            },
            Job::Ls(_) => app::ports::EngineResult::Snapshots(Vec::new()),
            other => {
                return Err(app::ports::EngineError::Unavailable {
                    detail: format!("the hub's assessment runs no {other:?}"),
                });
            }
        };
        Ok(app::ports::RunningJob {
            events: futures::stream::iter([EngineEvent::Succeeded(result)]).boxed(),
            control: Box::new(NothingToStop),
        })
    }
}

impl OwnershipWorld {
    /// The hub's own maintenance as the daemon serving as the hub makes
    /// it: its configuration, its machine's leases with no hub pinned, and
    /// the hub's registry since its last start, which its own maintenance
    /// claims through (#2027).
    fn hub_maintenance(&mut self) -> app::maintenance::RunMaintenance {
        let config = self
            .hub_config
            .clone()
            .expect("the hub asks to maintain a repository");
        let leases = Arc::new(MaintenanceLeases::new(
            Arc::new(InMemoryIdentity::default()),
            Arc::new(InMemoryLeaseCache::default()),
            self.clock.clone(),
        ));
        let paths = self
            .repositories
            .iter()
            .map(|(name, id)| (format!("/srv/{name}"), id.clone()))
            .collect();
        app::maintenance::RunMaintenance::new(
            Arc::new(OpensByPath(paths)),
            self.clock.clone(),
            Arc::new(InMemoryOperationStore::new()),
            ResolveRepository::new(Arc::new(FakeSecrets::default())),
            Arc::new(app::fakes::FakeRetention),
            config,
            Arc::default(),
            the_hub(),
            "hub".to_owned(),
            Arc::new(app::fakes::FakeSources),
        )
        .with_leases(leases)
        .with_owners(self.hub.clone())
    }
}

#[given(expr = "the hub asks to maintain {string} itself")]
async fn hub_asks_to_maintain(world: &mut Agent, repository: String) {
    let id = world.ownership.repository(&repository);
    let config = Arc::new(InMemoryConfigStore::new());
    config
        .save(&hub_config(&repository, id))
        .await
        .expect("the configuration saves");
    world.ownership.hub_config = Some(config);
}

#[given(expr = "the hub starts a {word} of {string}")]
#[when(expr = "the hub starts a {word} of {string}")]
async fn hub_starts_maintenance(world: &mut Agent, kind: String, repository: String) {
    let kind = match kind.as_str() {
        "check" => app::maintenance::MaintenanceKind::Check,
        "prune" => app::maintenance::MaintenanceKind::Prune,
        other => panic!("the hub starts no {other}"),
    };
    let use_case = world.ownership.hub_maintenance();
    let alias = RepositoryAlias::parse(&repository).unwrap();
    let started = match use_case
        .assess(OperationId::from_uuid(Uuid::from_u128(0xcc)), &alias, kind)
        .await
    {
        Ok(assessment) => use_case.start(assessment).await.map(|_| ()),
        Err(refused) => Err(refused),
    };
    world.ownership.hub_started = Some(started);
}

#[then(expr = "the hub's {word} of {string} was refused because {string} holds the lease")]
fn hub_refused_held(world: &mut Agent, _kind: String, _repository: String, holder: String) {
    assert_eq!(
        world.ownership.hub_started,
        Some(Err(app::maintenance::MaintenanceError::NoLease(
            NoLease::HeldBy { machine: holder }
        )))
    );
}

/// The hub's own maintenance waits while a machine that left its previous
/// hub is held after leaving, for as long as that hold still runs by the
/// hub's clock (#2078).
#[then(
    expr = "the hub's {word} of {string} was refused because {string} is held after leaving its previous hub, for {int} more {word}"
)]
fn hub_refused_held_after_leaving(
    world: &mut Agent,
    _kind: String,
    _repository: String,
    machine: String,
    count: i64,
    unit: String,
) {
    let left = match unit.as_str() {
        "day" | "days" => SignedDuration::from_hours(24 * count),
        "second" | "seconds" => SignedDuration::from_secs(count),
        other => panic!("no hold runs for {count} more {other}"),
    };
    let until = world.ownership.clock.now().checked_add(left).unwrap();
    assert_eq!(
        world.ownership.hub_started,
        Some(Err(app::maintenance::MaintenanceError::NoLease(
            NoLease::HeldForMachineThatLeft {
                machine: Some(machine),
                until,
            }
        )))
    );
}

/// What a machine that left its previous hub with `ladderback unpair`
/// tells the hub it pairs with next: how long its hold after leaving still
/// runs, naming no hub, read as its `Hello` enters the hub, capped (#2078).
#[given(
    expr = "{string} told the hub it is held after leaving its previous hub for {int} more day(s)"
)]
#[when(
    expr = "{string} tells the hub it is held after leaving its previous hub for {int} more day(s)"
)]
async fn tells_held_after_leaving(world: &mut Agent, machine: String, days: u64) {
    let agent_id = world.ownership.machine(&machine);
    let held = ReportedHold::heard(days * 24 * 60 * 60, None).expect("a hold of a day or more");
    world
        .ownership
        .hub
        .hear_hold(agent_id, held)
        .await
        .expect("the hub keeps the hold");
}

#[when(expr = "{string} tells the hub its person said its previous hub is gone")]
async fn tells_old_hub_gone(world: &mut Agent, machine: String) {
    let agent_id = world.ownership.machine(&machine);
    world
        .ownership
        .hub
        .end_hold(agent_id)
        .await
        .expect("the hub ends the hold");
}

/// `machine` reports that it uses no repository.
#[when(expr = "{string} reports no repository")]
async fn reports_nothing(world: &mut Agent, machine: String) {
    world.ownership.report(&machine, Vec::new()).await;
}

/// The hub put the claim off, as in its start window: it grants no new
/// lease while it can't know which repositories a held machine uses
/// (#2078).
#[then(expr = "the claim of {string} was put off")]
fn put_off(world: &mut Agent, machine: String) {
    let outcome = world.ownership.outcome(&machine);
    assert_eq!(outcome, ClaimOutcome::Refused(ClaimRefused::Starting));
    assert!(outcome.put_off_by_the_hub());
}

/// The claim was refused for the hold of `held`, which reported the
/// repository, ending `days` days from now on the hub's clock; a machine
/// is shown it as another machine using the repository (#2078).
#[then(
    expr = "the claim of {string} was refused because {string} is held after leaving its previous hub, for {int} more days"
)]
fn refused_held_after_leaving(world: &mut Agent, machine: String, held: String, days: i64) {
    let outcome = world.ownership.outcome(&machine);
    let until = world
        .ownership
        .clock
        .now()
        .checked_add(SignedDuration::from_hours(24 * days))
        .unwrap();
    assert_eq!(
        outcome,
        ClaimOutcome::Refused(ClaimRefused::HeldAfterLeaving {
            machine: world.ownership.machine(&held),
            until,
        })
    );
    assert_eq!(outcome.refused_for(), Some(RefusedFor::Shared));
}

/// The hub's registry still counts the lease, whatever its holder was
/// told: no other machine is granted the repository while it binds.
#[then(expr = "the hub still counts the lease of {string} on {string} at epoch {int}")]
async fn still_counts(world: &mut Agent, machine: String, repository: String, number: u64) {
    holds_at_epoch(world, machine, repository, number).await;
}

#[then(expr = "the hub's {word} of {string} started")]
fn hub_started(world: &mut Agent, _kind: String, _repository: String) {
    assert_eq!(world.ownership.hub_started, Some(Ok(())));
}

/// The hub's own lease is in the registry the hub decides machines'
/// claims in, so a machine's claim sees it.
#[then(expr = "the claim of {string} was refused because the hub holds the lease")]
fn refused_held_by_hub(world: &mut Agent, machine: String) {
    assert_eq!(
        world.ownership.outcome(&machine),
        ClaimOutcome::Refused(ClaimRefused::HeldByAnother(the_hub()))
    );
}

/// The hub's own maintenance waits, after its start, for the machines
/// whose reports named the repository to report again (decision 207).
#[then(
    expr = "the hub's {word} of {string} was refused because the hub waits for {string} to connect"
)]
fn hub_refused_starting(world: &mut Agent, _kind: String, _repository: String, machine: String) {
    assert_eq!(
        world.ownership.hub_started,
        Some(Err(app::maintenance::MaintenanceError::NoLease(
            NoLease::HubStarting {
                machines: vec![machine]
            }
        )))
    );
}

/// A person removes `machine` on the hub's Machines tab: its record goes,
/// and with it its last report, as the store's cascade takes it, while the
/// hub keeps it as a reporter of every repository it named.
#[when(expr = "{string} is removed from the hub")]
async fn removed_from_the_hub(world: &mut Agent, machine: String) {
    let agent_id = world.ownership.machine(&machine);
    let n = u8::try_from(agent_id.as_uuid().as_u128()).unwrap();
    let removed = app::ports::AgentRegistry::remove(
        world.ownership.agents.as_ref(),
        agent_id,
        PublicKey::from_bytes([n; 32]).unwrap(),
        domain::fleet::Leaving::Removed,
        world.ownership.clock.now(),
    )
    .await
    .expect("the registry answers");
    assert!(removed.is_ok(), "{removed:?}");
    world.ownership.owners.forget(agent_id);
}

#[given(
    expr = "{string} asks to maintain {string}, with a rule that sends \"repo.claim_rejected\" to the webhook channel {string}"
)]
async fn asks_to_maintain_with_a_refusal_rule(
    world: &mut Agent,
    machine: String,
    repository: String,
    channel: String,
) {
    asks_to_maintain_with(
        world,
        &machine,
        &repository,
        Maintenance::Local,
        Some((&channel, EventKind::RepoClaimRejected)),
    )
    .await;
}

#[when(
    expr = "{string} claims the repository {string}, which holds another machine's snapshots, and hears the hub's answer"
)]
async fn claims_shared_and_hears(world: &mut Agent, machine: String, repository: String) {
    world
        .ownership
        .hear_shared(&machine, &repository, true)
        .await;
}

#[given(expr = "{string} heard that the hub holds it pending")]
async fn heard_pending(world: &mut Agent, machine: String) {
    world.ownership.holder(&machine).await.approved = Some(false);
}

#[given(expr = "listing {string} on {string} has failed since now")]
async fn listing_failing(world: &mut Agent, repository: String, machine: String) {
    let id = world.ownership.repository(&repository);
    let holder = world.ownership.holder(&machine).await;
    let now = holder.clock.now();
    holder.listing_failing.insert(id, now);
}

/// `machine` starts again over the cache and key files it kept.
#[when(expr = "{string} restarts")]
async fn machine_restarts(world: &mut Agent, machine: String) {
    let holder = world.ownership.holder(&machine).await;
    holder.leases = Arc::new(MaintenanceLeases::new(
        holder.identity.clone(),
        holder.cache.clone(),
        holder.clock.clone(),
    ));
}

/// `machine`'s maintenance standing on `repository` now.
async fn standing(world: &mut Agent, machine: &str, repository: &str) -> MaintenanceStanding {
    let config = watcher(world, machine).config.load().await.unwrap();
    let holder = world.ownership.holder(machine).await;
    let mut standings = holder
        .leases
        .standings(&config, holder.approved, &holder.listing_failing)
        .await;
    standings
        .remove(&RepositoryAlias::parse(repository).unwrap())
        .expect("a standing for each repository the machine keeps")
}

/// The reason `machine`'s maintenance of `repository` is paused.
async fn pause_reason(world: &mut Agent, machine: &str, repository: &str) -> PauseReason {
    match standing(world, machine, repository).await {
        MaintenanceStanding::Paused { reason, .. } => reason,
        other => panic!("paused: {other:?}"),
    }
}

#[then(expr = "the maintenance standing of {string} on {string} is maintaining")]
async fn standing_maintaining(world: &mut Agent, repository: String, machine: String) {
    let standing = standing(world, &machine, &repository).await;
    assert!(
        matches!(standing, MaintenanceStanding::Maintaining { .. }),
        "{standing:?}"
    );
}

#[then(expr = "the maintenance standing of {string} on {string} is not its own")]
async fn standing_not_ours(world: &mut Agent, repository: String, machine: String) {
    assert_eq!(
        standing(world, &machine, &repository).await,
        MaintenanceStanding::NotOurs { left_out: false }
    );
}

#[then(
    expr = "the maintenance standing of {string} on {string} is refused because {string} maintains it"
)]
async fn standing_refused_by(
    world: &mut Agent,
    repository: String,
    machine: String,
    holder: String,
) {
    let reason = pause_reason(world, &machine, &repository).await;
    assert!(
        matches!(&reason, PauseReason::Refused { held_by: Some(held_by), .. }
            if *held_by == Hostname::parse(&holder).unwrap()),
        "{reason:?}"
    );
}

#[then(
    expr = "the maintenance standing of {string} on {string} is refused because another machine uses it"
)]
async fn standing_refused_shared(world: &mut Agent, repository: String, machine: String) {
    let reason = pause_reason(world, &machine, &repository).await;
    assert!(
        matches!(reason, PauseReason::Refused { held_by: None, .. }),
        "{reason:?}"
    );
}

/// The hub refused `machine`'s claim on `repository` first `days` days ago
/// on `machine`'s clock, whatever refusals it repeated since.
#[then(expr = "the claim of {string} on {string} was first refused {int} days ago")]
async fn refused_days_ago(world: &mut Agent, repository: String, machine: String, days: i64) {
    let first = days_ago(world, &machine, days).await;
    let reason = pause_reason(world, &machine, &repository).await;
    assert!(
        matches!(reason, PauseReason::Refused { at: Some(at), .. } if at == first),
        "{reason:?}"
    );
}

#[then(expr = "the maintenance standing of {string} on {string} is awaiting a grant")]
async fn standing_awaiting_grant(world: &mut Agent, repository: String, machine: String) {
    assert_eq!(
        pause_reason(world, &machine, &repository).await,
        PauseReason::AwaitingGrant
    );
}

#[then(expr = "the maintenance standing of {string} on {string} is awaiting approval")]
async fn standing_awaiting_approval(world: &mut Agent, repository: String, machine: String) {
    assert_eq!(
        pause_reason(world, &machine, &repository).await,
        PauseReason::AwaitingApproval
    );
}

#[then(expr = "the maintenance standing of {string} on {string} is a lease that ran out")]
async fn standing_lease_expired(world: &mut Agent, repository: String, machine: String) {
    assert_eq!(
        pause_reason(world, &machine, &repository).await,
        PauseReason::LeaseExpired
    );
}

#[then(expr = "the maintenance standing of {string} on {string} is a listing failing since now")]
async fn standing_listing_failing(world: &mut Agent, repository: String, machine: String) {
    let now = world.ownership.holder(&machine).await.clock.now();
    assert_eq!(
        pause_reason(world, &machine, &repository).await,
        PauseReason::ListingFailing { since: now }
    );
}

#[then(expr = "{string} was sent {string} for the repository {string}, held by {string}")]
fn sent_refusal(
    world: &mut Agent,
    channel: String,
    event: String,
    repository: String,
    holder: String,
) {
    let sent: Vec<_> = world
        .ownership
        .watchers
        .values()
        .flat_map(|watcher| watcher.notifier.delivered())
        .collect();
    let [notification] = sent.as_slice() else {
        panic!("one notification to {channel}: {sent:?}");
    };
    assert_eq!(notification.event.kind.name(), event);
    assert_eq!(
        notification.event.repository,
        Some(RepositoryAlias::parse(&repository).unwrap())
    );
    assert_eq!(
        notification.event.holder,
        Some(Hostname::parse(&holder).unwrap())
    );
}

#[then(expr = "{string} was sent {string} {int} times")]
fn sent_times(world: &mut Agent, channel: String, event: String, times: usize) {
    let sent: Vec<_> = world
        .ownership
        .watchers
        .values()
        .flat_map(|watcher| watcher.notifier.delivered())
        .filter(|notification| notification.event.kind.name() == event)
        .collect();
    assert_eq!(sent.len(), times, "{event} to {channel}: {sent:?}");
}

/// The hub, as its daemon builds it at a start, over the world's registries.
fn hub_pairing(world: &Agent) -> HubPairing {
    let ownership = &world.ownership;
    HubPairing::new(
        ownership.agents.clone(),
        Arc::new(InMemoryIdentity::default()),
        Arc::new(FakeSigning),
        Arc::new(SeededRandom::new(7)),
        ownership.clock.clone(),
        "0.0.0-hub".to_owned(),
    )
    .with_owners(ownership.hub.clone())
}

#[given(
    expr = "the hub keeps {string} and has a rule that sends \"repo.claim_rejected\" to the webhook channel {string}"
)]
async fn hub_rule(world: &mut Agent, repository: String, name: String) {
    let id = world.ownership.repository(&repository);
    let secrets = Arc::new(FakeSecrets::new());
    secrets.set_env("DEMO_DESK_URL", "https://desk.example/hook");
    let channel = ChannelName::parse(&name).unwrap();
    let notifications = Notifications::new(
        BTreeMap::from([(
            channel.clone(),
            Channel::new(
                ChannelKind::Webhook,
                SecretRef::Env("DEMO_DESK_URL".to_owned()),
                None,
            )
            .unwrap(),
        )]),
        BTreeMap::from([(
            RuleName::parse(&name).unwrap(),
            Rule::new(
                BTreeSet::from([EventKind::RepoClaimRejected]),
                channel,
                BTreeSet::new(),
                None,
            )
            .unwrap(),
        )]),
    )
    .unwrap();
    let config = hub_config(&repository, id)
        .with_notifications(notifications)
        .unwrap();
    let store = InMemoryConfigStore::new();
    store.save(&config).await.unwrap();
    world.ownership.hub_rules = Some(HubRules {
        config: Arc::new(store),
        secrets,
        notifier: Arc::new(RecordingNotifier::new()),
    });
}

/// The hub's watch of its machines runs once, as every 30 seconds in its
/// daemon.
#[given("the hub watches its machines for refused claims")]
#[when("the hub watches its machines for refused claims")]
#[when("the hub starts again and watches its machines for refused claims")]
async fn hub_watches(world: &mut Agent) {
    let rules = world
        .ownership
        .hub_rules
        .as_ref()
        .expect("the hub has rules");
    let notify = Arc::new(Notify::new(
        rules.config.clone(),
        Arc::new(InMemoryOperationStore::new()),
        rules.secrets.clone(),
        rules.notifier.clone(),
    ));
    let watch = app::pairing::WatchMachines::new(Arc::new(hub_pairing(world)), notify);
    watch.watch().await;
}

/// What the hub's own rules sent of `event`.
fn hub_sent(world: &Agent, event: &str) -> Vec<domain::notifications::Event> {
    world
        .ownership
        .hub_rules
        .as_ref()
        .expect("the hub has rules")
        .notifier
        .delivered()
        .into_iter()
        .map(|sent| sent.event)
        .filter(|sent| sent.kind.name() == event)
        .collect()
}

#[then(
    expr = "the hub's channel {string} was sent {string} once, for {string} on {string}, held by {string}"
)]
fn hub_sent_once(
    world: &mut Agent,
    channel: String,
    event: String,
    machine: String,
    repository: String,
    holder: String,
) {
    let sent = hub_sent(world, &event);
    let [told] = sent.as_slice() else {
        panic!("one {event} to {channel}: {sent:?}");
    };
    assert_eq!(told.machine, Some(Hostname::parse(&machine).unwrap()));
    assert_eq!(
        told.repository,
        Some(RepositoryAlias::parse(&repository).unwrap())
    );
    assert_eq!(told.holder, Some(Hostname::parse(&holder).unwrap()));
}

#[then(expr = "the hub's channel {string} was sent {string} {int} times")]
fn hub_sent_times(world: &mut Agent, channel: String, event: String, times: usize) {
    let sent = hub_sent(world, &event);
    assert_eq!(sent.len(), times, "{event} to {channel}: {sent:?}");
}

#[then(expr = "the hub's channel {string} was sent {string} once")]
fn hub_sent_one(world: &mut Agent, channel: String, event: String) {
    hub_sent_times(world, channel, event, 1);
}

/// The hub's configuration keeps an entry for `repository`, which names it
/// on the hub's dashboard (decision 210).
#[given(expr = "the hub keeps {string}")]
async fn hub_keeps(world: &mut Agent, repository: String) {
    let id = world.ownership.repository(&repository);
    let config = Arc::new(InMemoryConfigStore::new());
    config
        .save(&hub_config(&repository, id))
        .await
        .expect("the configuration saves");
    world.ownership.hub_config = Some(config);
}

/// The claims the hub's dashboard lists refused to `machine`, read as the
/// daemon serving as the hub reads them, with its configuration when it
/// keeps one.
async fn dashboard_refused(world: &Agent, machine: &str) -> Vec<RefusedClaim> {
    let pairing = hub_pairing(world);
    let pairing = match &world.ownership.hub_config {
        Some(config) => pairing.with_config(config.clone()),
        None => pairing,
    };
    let agent = world.ownership.machine(machine);
    pairing
        .machines_read()
        .await
        .expect("the hub reads its machines")
        .machines
        .into_iter()
        .find(|shown| shown.record.agent_id == agent)
        .expect("the dashboard lists the machine")
        .refused
}

#[then(
    expr = "the hub's dashboard lists the claim of {string} on {string} refused, held by {string}"
)]
async fn dashboard_held_by(world: &mut Agent, machine: String, repository: String, holder: String) {
    assert_eq!(
        dashboard_refused(world, &machine).await,
        [RefusedClaim {
            repository: RepositoryAlias::parse(&repository).unwrap(),
            why: RefusedBecause::HeldBy(Hostname::parse(&holder).unwrap()),
        }]
    );
}

#[then(expr = "the hub's dashboard lists no refused claim of {string}")]
async fn dashboard_none(world: &mut Agent, machine: String) {
    assert_eq!(dashboard_refused(world, &machine).await, []);
}

#[then(
    expr = "the hub's dashboard lists the claim of {string} on the short ID of {string} refused, as another machine uses it"
)]
async fn dashboard_shared(world: &mut Agent, machine: String, repository: String) {
    let id = world.ownership.repository(&repository);
    assert_eq!(
        dashboard_refused(world, &machine).await,
        [RefusedClaim {
            repository: RepositoryAlias::of_short_id(&id),
            why: RefusedBecause::Shared,
        }]
    );
}

/// The lease `holder` holds on `repository`, as the hub keeps it.
async fn lease_of(world: &mut Agent, holder: &str, repository: &str) -> Lease {
    let id = world.ownership.repository(repository);
    let lease = world
        .ownership
        .owners
        .ownership(&id)
        .await
        .expect("the registry answers")
        .lease
        .expect("a lease on the repository");
    assert_eq!(lease.holder, world.ownership.machine(holder));
    lease
}

#[then(
    expr = "the hub's dashboard lists the claim of {string} on the short ID of {string} refused, held by a removed machine until the end of the lease of {string}"
)]
async fn dashboard_held_by_removed(
    world: &mut Agent,
    machine: String,
    repository: String,
    holder: String,
) {
    let until = lease_of(world, &holder, &repository).await.binds_until();
    let id = world.ownership.repository(&repository);
    assert_eq!(
        dashboard_refused(world, &machine).await,
        [RefusedClaim {
            repository: RepositoryAlias::of_short_id(&id),
            why: RefusedBecause::HeldByRemoved { until: Some(until) },
        }]
    );
}

/// The hub's clock, and every machine's, reaches the instant the lease
/// `holder` held on `repository` stops binding.
#[when(expr = "the lease {string} held on {string} runs out")]
async fn lease_runs_out(world: &mut Agent, holder: String, repository: String) {
    let until = lease_of(world, &holder, &repository).await.binds_until();
    let left = until.duration_since(world.ownership.clock.now());
    world.ownership.pass(left);
}

/// `machine` asks to maintain `local` repositories itself and gives
/// `hub` others to the hub, whose IDs are lower than its own (#2046).
#[given(
    expr = "{string} asks to maintain {int} repositories and gives {int} others, of lower IDs, to the hub"
)]
async fn asks_to_maintain_many(world: &mut Agent, machine: String, local: usize, hub: usize) {
    let entries: BTreeMap<RepositoryAlias, RepositoryConfig> = (0..hub)
        .map(|n| (format!("hub-{n}"), Maintenance::Hub))
        .chain((0..local).map(|n| (format!("own-{n}"), Maintenance::Local)))
        .map(|(name, maintenance)| {
            let entry = repository_entry(world, &name, maintenance);
            (RepositoryAlias::parse(&name).unwrap(), entry)
        })
        .collect();
    let config =
        AgentConfig::new(AgentSettings::default(), Hooks::default(), entries, vec![]).unwrap();
    keeps_config(world, &machine, &config, Arc::new(FakeSecrets::new())).await;
}

#[when(expr = "{string} reports its repositories to a hub before pages and hears its grants")]
async fn reports_and_hears(world: &mut Agent, machine: String) {
    world.ownership.hear_planned(&machine).await;
}

#[then(expr = "{string} maintains the first {int} repositories it asks to maintain, by ID")]
async fn maintains_the_first(world: &mut Agent, machine: String, count: usize) {
    for n in 0..count {
        let repository = format!("own-{n}");
        let standing = standing(world, &machine, &repository).await;
        assert!(
            matches!(standing, MaintenanceStanding::Maintaining { .. }),
            "{repository}: {standing:?}"
        );
    }
}

#[then(
    expr = "the maintenance standing of the repository {string} asks to maintain {int}th by ID is left out of its report"
)]
async fn left_out_of_report(world: &mut Agent, machine: String, nth: usize) {
    let repository = format!("own-{}", nth - 1);
    assert_eq!(
        pause_reason(world, &machine, &repository).await,
        PauseReason::LeftOutOfReport
    );
}

/// The first repository, by ID, that `machine` gives to the hub is past
/// what its report names: the standing says so though it isn't a claim
/// (#2211).
#[then(
    expr = "the maintenance standing of the first repository by ID that {string} gives the hub is not its own, and left out of its report"
)]
async fn hubs_left_out_of_report(world: &mut Agent, machine: String) {
    assert_eq!(
        standing(world, &machine, "hub-0").await,
        MaintenanceStanding::NotOurs { left_out: true }
    );
}
