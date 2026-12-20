use std::collections::BTreeMap;

use domain::execution::deadline::KeepDelete;
use domain::fleet::{AgentRecord, AgentStatus, Hostname, HubAddress, HubPin, PublicKey, TokenTls};
use domain::maintenance::{
    Grant, LEASE_LIFE, LeaseEpoch, RepoGrants, RepositoryReport, RepositoryReports,
};
use domain::planning::{
    AgentConfig, AgentSettings, CronExpression, GroupBy, Hooks, Maintenance, MaintenanceSchedules,
    RepositoryConfig, RepositorySettings, Schedule, ScheduledPrune,
};
use domain::secrets::{SecretRef, SecretValue};
use domain::{RepositoryAlias, SignedDuration, Timestamp, Uuid};

use super::*;
use crate::fakes::{
    FakeClock, InMemoryAgentRegistry, InMemoryConfigStore, InMemoryDriveFlush, InMemoryIdentity,
    InMemoryLeaseCache, InMemoryOwnershipRegistry,
};
use crate::machine::Standing;
use crate::ports::{Identity as _, SnapshotSummary};

fn start() -> Timestamp {
    Timestamp::from_second(1_800_000_000).unwrap()
}

fn hours(n: i64) -> SignedDuration {
    SignedDuration::from_hours(n)
}

fn photos() -> RepositoryId {
    RepositoryId::parse(&"a".repeat(64)).unwrap()
}

fn alias() -> RepositoryAlias {
    RepositoryAlias::parse("photos").unwrap()
}

fn this_machine() -> AgentId {
    AgentId::from_uuid(Uuid::from_u128(0x40b))
}

/// The entry of `photos` asking for `maintenance`, its scheduled prune
/// keeping what it marks for 36 hours.
fn entry(maintenance: Maintenance) -> RepositoryConfig {
    RepositoryConfig {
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
        schedules: MaintenanceSchedules {
            prune: Some(ScheduledPrune {
                schedule: Schedule::new(CronExpression::parse("0 4 * * 0").unwrap()),
                keep_delete: KeepDelete::new(hours(36)).unwrap(),
            }),
            ..Default::default()
        },
    }
}

fn saved(maintenance: Maintenance) -> SavedEntry {
    SavedEntry {
        alias: alias(),
        entry: entry(maintenance),
    }
}

/// This machine's parts: its configuration asks `maintenance` of `photos`.
struct Machine {
    config: Arc<InMemoryConfigStore>,
    standing: Arc<MachineStanding>,
    identity: Arc<InMemoryIdentity>,
    leases: Arc<MaintenanceLeases>,
    others: Arc<OthersSnapshots>,
    clock: Arc<FakeClock>,
}

impl Machine {
    async fn new(maintenance: Maintenance) -> Self {
        let clock = Arc::new(FakeClock::new(start()));
        let identity = Arc::new(InMemoryIdentity::default());
        let machine = Self {
            config: Arc::new(InMemoryConfigStore::new()),
            standing: Arc::new(MachineStanding::new(Standing::Same)),
            leases: Arc::new(MaintenanceLeases::new(
                identity.clone(),
                Arc::new(InMemoryLeaseCache::default()),
                clock.clone(),
            )),
            identity,
            others: Arc::default(),
            clock,
        };
        machine.asks(maintenance).await;
        machine
    }

    async fn asks(&self, maintenance: Maintenance) {
        let config = AgentConfig::new(
            AgentSettings::default(),
            Hooks::default(),
            BTreeMap::from([(alias(), entry(maintenance))]),
            Vec::new(),
        )
        .unwrap();
        self.config.save(&config).await.unwrap();
    }

    fn who(&self) -> WhoPrunes {
        WhoPrunes::new(
            self.config.clone(),
            self.standing.clone(),
            self.leases.clone(),
            self.others.clone(),
            this_machine(),
            self.clock.clone(),
        )
    }

    async fn pair(&self) {
        let key = |byte| PublicKey::from_bytes([byte; 32]).unwrap();
        self.identity
            .write_pin(&HubPin::new(
                key(7),
                TokenTls::Ca,
                key(9),
                HubAddress::parse("https://hub.example:9898").unwrap(),
            ))
            .await
            .unwrap();
    }

    /// The hub's lease on `photos`, for `life` from now.
    async fn leased_for(&self, life: SignedDuration) {
        let now = self.clock.now();
        let grants = RepoGrants {
            generation: 1,
            signed_at: now,
            grants: vec![Grant {
                repository: photos(),
                epoch: LeaseEpoch::new(1).unwrap(),
                expires_at: now.checked_add(life).unwrap(),
                signature: domain::fleet::Signature::from_bytes([0; 64]).unwrap(),
            }],
            refused: Vec::new(),
            deferred: Vec::new(),
        };
        self.leases.take(&grants, 0, now).await.unwrap();
    }
}

fn here(lease_ends: Option<Timestamp>) -> Pruner {
    Pruner::Here {
        scheduled: Some(KeepDelete::new(hours(36)).unwrap()),
        lease_ends,
    }
}

#[tokio::test]
async fn i3_a_standalone_machine_that_maintains_the_repository_prunes_it() {
    let machine = Machine::new(Maintenance::Local).await;
    let judged = machine
        .who()
        .judge(Some(&saved(Maintenance::Local)), Some(&photos()))
        .await;
    assert_eq!(judged.pruner, here(None));
    // With no ID known yet, the entry still says who prunes.
    let judged = machine
        .who()
        .judge(Some(&saved(Maintenance::Local)), None)
        .await;
    assert_eq!(judged.pruner, here(None));
}

/// The entry is read as the backup takes its turn: maintenance moved, or
/// the entry gone, while it waited counts (I3, #2185).
#[tokio::test]
async fn i3_the_entry_as_it_stands_at_the_turn_says_who_prunes() {
    for (asked, expected) in [
        (Maintenance::Hub, Pruner::Unknown),
        (Maintenance::None, Pruner::Unknown),
    ] {
        let machine = Machine::new(asked).await;
        let judged = machine
            .who()
            .judge(Some(&saved(Maintenance::Local)), Some(&photos()))
            .await;
        assert_eq!(judged.pruner, expected, "{asked:?}");
    }
    // Moved here since: the entry as it stands counts.
    let machine = Machine::new(Maintenance::Local).await;
    let judged = machine
        .who()
        .judge(Some(&saved(Maintenance::Hub)), Some(&photos()))
        .await;
    assert_eq!(judged.pruner, here(None));
    // An entry since removed, or none at all.
    let other = SavedEntry {
        alias: RepositoryAlias::parse("other").unwrap(),
        entry: entry(Maintenance::Local),
    };
    assert_eq!(
        machine
            .who()
            .judge(Some(&other), Some(&photos()))
            .await
            .pruner,
        Pruner::Unknown
    );
    assert_eq!(
        machine.who().judge(None, Some(&photos())).await.pruner,
        Pruner::Unknown
    );
}

#[tokio::test]
async fn i3_a_copied_data_folder_prunes_nothing() {
    let machine = Machine::new(Maintenance::Local).await;
    let copied = Machine {
        standing: Arc::new(MachineStanding::new(Standing::Copied)),
        ..machine
    };
    let judged = copied
        .who()
        .judge(Some(&saved(Maintenance::Local)), Some(&photos()))
        .await;
    assert_eq!(judged.pruner, Pruner::Unknown);
}

/// Two owners of one repository break I1, which a standalone machine only
/// warns of; its backups then keep rustic's budget (I3, #2185).
#[tokio::test]
async fn i3_a_listing_of_another_agents_snapshots_keeps_rustics_budget() {
    let machine = Machine::new(Maintenance::Local).await;
    let another = AgentId::from_uuid(Uuid::from_u128(0x77));
    let snapshot = SnapshotSummary {
        id: domain::SnapshotId::parse(&"b".repeat(64)).unwrap(),
        time: start(),
        offset: domain::Offset::UTC,
        hostname: "desk".to_owned(),
        label: String::new(),
        program_version: String::new(),
        tags: vec![
            format!("{}home", domain::execution::plan_tags::PLAN_TAG_PREFIX),
            format!(
                "{}{}",
                domain::execution::plan_tags::MACHINE_TAG_PREFIX,
                another.as_uuid().hyphenated()
            ),
        ],
        paths: vec!["/home/demo".to_owned()],
        paths_truncated: false,
        tags_truncated: false,
    };
    machine
        .others
        .listed(photos(), this_machine(), start(), &[snapshot]);
    let judged = machine
        .who()
        .judge(Some(&saved(Maintenance::Local)), Some(&photos()))
        .await;
    assert_eq!(judged.pruner, Pruner::Unknown);
}

/// A paired machine counts on its lease, until it ends, and leans on it
/// while the backup runs, so no sync releases it (I1, I3, #2185).
#[tokio::test]
async fn i3_a_paired_machine_prunes_under_its_lease_and_leans_on_it() {
    let machine = Machine::new(Maintenance::Local).await;
    machine.pair().await;
    let judged = machine
        .who()
        .judge(Some(&saved(Maintenance::Local)), Some(&photos()))
        .await;
    assert_eq!(judged.pruner, Pruner::Unknown, "no lease");
    assert!(judged.leaning.is_none());
    assert!(machine.leases.begin_release(&photos()).is_some());

    machine.leased_for(hours(30)).await;
    let judged = machine
        .who()
        .judge(Some(&saved(Maintenance::Local)), Some(&photos()))
        .await;
    assert_eq!(judged.pruner, here(Some(start() + hours(30))));
    assert!(judged.leaning.is_some());
    assert!(
        machine.leases.begin_release(&photos()).is_none(),
        "the backup leans on the lease"
    );
    drop(judged);
    let releasing = machine.leases.begin_release(&photos());
    assert!(releasing.is_some(), "the backup ended");

    // A lease being released lends no budget.
    let judged = machine
        .who()
        .judge(Some(&saved(Maintenance::Local)), Some(&photos()))
        .await;
    assert_eq!(judged.pruner, Pruner::Unknown);
    assert!(judged.leaning.is_none());
    drop(releasing);
}

#[tokio::test]
async fn i3_a_paired_machine_whose_lease_ran_out_counts_on_nothing() {
    let machine = Machine::new(Maintenance::Local).await;
    machine.pair().await;
    machine.leased_for(hours(30)).await;
    machine.clock.advance(hours(30));
    let judged = machine
        .who()
        .judge(Some(&saved(Maintenance::Local)), Some(&photos()))
        .await;
    assert_eq!(judged.pruner, Pruner::Unknown);
    assert!(judged.leaning.is_none());
    assert!(machine.leases.begin_release(&photos()).is_some());
}

fn approved(agents: &InMemoryAgentRegistry, n: u8, now: Timestamp) -> AgentId {
    let agent_id = AgentId::from_uuid(Uuid::from_u128(u128::from(n)));
    agents.hold(AgentRecord {
        agent_id,
        key: PublicKey::from_bytes([n; 32]).unwrap(),
        hostname: Hostname::parse(&format!("machine-{n}")).unwrap(),
        status: AgentStatus::Approved { at: now },
        counter: 1,
        last_seen: now,
        zone: None,
        version: None,
    });
    agent_id
}

/// The hub's backups count on the lease it holds in its own registry, not
/// on a lease it would be granted: a machine may be granted it at once
/// (I1, I3, #2185).
#[tokio::test]
async fn i3_the_hub_prunes_only_under_its_own_lease() {
    let machine = Machine::new(Maintenance::Local).await;
    let agents = Arc::new(InMemoryAgentRegistry::new());
    let owners = Arc::new(RepositoryOwners::new(
        agents.clone(),
        Arc::new(InMemoryOwnershipRegistry::new()),
        machine.clock.clone(),
        Arc::new(InMemoryDriveFlush::default()),
    ));
    owners.open().await.unwrap();
    let hub = machine.who().with_hub(owners.clone());
    let (local, id) = (saved(Maintenance::Local), photos());
    let judge = || hub.judge(Some(&local), Some(&id));
    assert_eq!(judge().await.pruner, Pruner::Unknown, "nobody holds it");

    let laptop = approved(&agents, 1, start());
    owners
        .grant(
            laptop,
            &RepositoryReports::new([RepositoryReport {
                repository: photos(),
                request: Maintenance::Local,
                holds_other_agents_snapshots: false,
                floor: None,
            }]),
            &[],
        )
        .await
        .unwrap();
    assert_eq!(judge().await.pruner, Pruner::Unknown, "a machine holds it");

    machine
        .clock
        .advance(LEASE_LIFE + domain::maintenance::LEASE_GRACE);
    owners
        .claim_own(this_machine(), &photos())
        .await
        .unwrap()
        .unwrap();
    let ends = machine.clock.now() + LEASE_LIFE;
    assert_eq!(judge().await.pruner, here(Some(ends)));
}
