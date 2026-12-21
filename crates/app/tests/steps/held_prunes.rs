//! Steps for the scenario of `features/maintenance/prune_guard.feature`
//! that runs the guard through the machines' own syncs: two machines
//! paired with one hub, each running the daemon's sync loop on a clock of
//! its own. The other machine's heartbeats name the backups its
//! `RunningBackups` holds; this machine's take the hub's leases and keep
//! the hub's answer in the `MaintenanceLeases` its prune reads (§7.3,
//! layer 2; §16, decision 166). Nothing here hands the hub or the leases
//! what a heartbeat would carry: a loop that drops its backups or the
//! hub's answer leaves the prune unheld.

use std::collections::BTreeMap;
use std::sync::Arc;

use api::sync::AgentFrame;
use app::fakes::{
    FakeClock, FakeRetention, FakeSecrets, FakeSources, InMemoryConfigStore, InMemoryLeaseCache,
    InMemoryOperationStore, InMemoryOutbox, LoopbackHubConnector,
};
use app::leases::MaintenanceLeases;
use app::machine::{MachineStanding, Standing};
use app::maintenance::{MaintenanceError, MaintenanceKind, RunMaintenance};
use app::others_snapshots::OthersSnapshots;
use app::ports::{
    AgentRegistry as _, Clock as _, ConfigStore as _, Engine, EngineError, EngineEvent,
    EngineResult, Job, JobControl, RunningJob,
};
use app::ports::{OwnershipRegistry as _, SavedEntry};
use app::running::{BackupRunning, RunningBackups};
use app::secrets::ResolveRepository;
use app::sync::GRANTS_EVERY;
use app::sync::SyncWithHub;
use app::who_prunes::{Judged, WhoPrunes};
use async_trait::async_trait;
use cucumber::{given, then, when};
use domain::execution::deadline::Pruner;
use domain::fleet::OutboxEpoch;
use domain::planning::{
    AgentConfig, AgentSettings, GroupBy, Hooks, Maintenance, RepositoryConfig, RepositorySettings,
};
use domain::secrets::{SecretRef, SecretValue};
use domain::{OperationId, RepositoryAlias, RepositoryId, SignedDuration, Timestamp, Uuid};
use futures::StreamExt as _;

use super::sync_replay::Running;
use super::{Agent, Machine};

/// How many of a loop's waits a step moves through for one heartbeat: one
/// is due every 30 seconds, and the loop wakes every 2 between them.
const WAKES_PER_HEARTBEAT: usize = 40;

/// The repository the other machine backs up to, and the one it doesn't,
/// by alias, path and ID.
const REPOSITORIES: [(&str, &str, &str); 2] = [
    ("demo", "/srv/demo/repo", "07"),
    ("other", "/srv/other/repo", "08"),
];

fn alias(name: &str) -> RepositoryAlias {
    RepositoryAlias::parse(name).expect("an alias")
}

fn repository(name: &str) -> RepositoryId {
    let (_, _, digits) = REPOSITORIES
        .iter()
        .find(|(alias, _, _)| *alias == name)
        .expect("a repository of the scenario");
    RepositoryId::parse(&digits.repeat(32)).expect("a repository ID")
}

/// The two machines' syncs, this machine's leases and configuration, and
/// the other machine's backups.
#[derive(Default)]
pub(super) struct HeldWorld {
    this: Option<Syncing>,
    other: Option<Syncing>,
    leases: Option<Arc<MaintenanceLeases>>,
    config: Option<Arc<InMemoryConfigStore>>,
    /// The backups the other machine runs, which its heartbeats name.
    running: Arc<RunningBackups>,
    /// The other machine's backup, until it finishes.
    backup: Option<BackupRunning>,
    /// This machine's backup's pruner and its lean on its lease, until it
    /// ends.
    judged: Option<Judged>,
}

/// One machine's sync loop and the connector it reaches the hub through.
struct Syncing {
    machine: Machine,
    connector: Arc<LoopbackHubConnector>,
    running: Running,
}

impl Syncing {
    fn heartbeats(&self) -> usize {
        self.connector
            .sent()
            .iter()
            .filter(|text| {
                matches!(
                    AgentFrame::from_text(text),
                    Ok(AgentFrame::Signed { kind, .. }) if kind == "Heartbeat"
                )
            })
            .count()
    }

    /// Moves the loop on to its next heartbeat, and until it has taken the
    /// hub's answer and waits again.
    async fn next_heartbeat(&self) {
        let before = self.heartbeats();
        for _ in 0..WAKES_PER_HEARTBEAT {
            if self.heartbeats() > before {
                break;
            }
            assert!(
                self.running.wake().await,
                "{}'s loop stopped",
                self.machine.hostname.as_str()
            );
        }
        self.running.settle().await;
        assert!(
            self.heartbeats() > before,
            "{} sent no heartbeat",
            self.machine.hostname.as_str()
        );
    }
}

/// This machine's configuration: both repositories, maintained here.
pub(super) fn config() -> AgentConfig {
    config_asking(Maintenance::Local)
}

/// This machine's configuration: the repository asking `demo` of its
/// maintenance, the other one maintained here.
fn config_asking(demo: Maintenance) -> AgentConfig {
    let repositories = REPOSITORIES.map(|(name, path, _)| {
        (
            alias(name),
            RepositoryConfig {
                locations: Default::default(),
                id: Some(repository(name)),
                settings: RepositorySettings {
                    repository: path.to_owned(),
                    repo_hot: None,
                    password: SecretRef::Inline(SecretValue::new("demo-password")),
                    options: BTreeMap::new(),
                    options_hot: BTreeMap::new(),
                    options_cold: BTreeMap::new(),
                },
                maintenance: if name == "demo" {
                    demo
                } else {
                    Maintenance::Local
                },
                group_by: GroupBy::default(),
                hooks: Hooks::default(),
                schedules: Default::default(),
            },
        )
    });
    AgentConfig::new(
        AgentSettings::default(),
        Hooks::default(),
        BTreeMap::from(repositories),
        Vec::new(),
    )
    .expect("a valid configuration")
}

#[given("this machine and another one are approved by their hub and keep syncing with it")]
async fn both_syncing(agent: &mut Agent) {
    let world = &mut agent.pairing;
    let this = Machine::new(1, "laptop");
    let other = Machine::new(2, "desk");
    for machine in [&this, &other] {
        world.new_token().await;
        world.pair_and_keep(machine).await;
        assert!(matches!(world.outcome, Some(Ok(_))), "{:?}", world.outcome);
        let hub = world.hub();
        let waiting = hub.registry.agent(machine.agent_id).await.unwrap().unwrap();
        hub.registry
            .approve(machine.agent_id, waiting.key, hub.clock.now())
            .await
            .unwrap()
            .unwrap();
    }

    let start = Timestamp::from_second(1_800_000_000).unwrap();
    // The other machine reports first, as every paired machine does,
    // naming no repository: until it has, the hub's start window holds
    // every repository from this machine (decision 178).
    let clock = Arc::new(FakeClock::new(start));
    let connector = world.connector_to(world.hub());
    let sync = SyncWithHub::new(
        other.connecting(connector.clone()),
        Arc::new(InMemoryOutbox::new(OutboxEpoch::from_uuid(
            Uuid::from_u128(0xf2),
        ))),
        clock.clone(),
        other.agent_id,
        other.hostname.clone(),
        other.zone.clone(),
    )
    .with_leases(
        Arc::new(InMemoryConfigStore::new()),
        Arc::new(MaintenanceLeases::new(
            other.identity.clone(),
            Arc::new(InMemoryLeaseCache::default()),
            clock.clone(),
        )),
        Arc::new(InMemoryOperationStore::default()),
        Arc::new(OthersSnapshots::default()),
        Arc::new(app::fakes::InMemoryDriveFlush::default()),
    )
    .with_running(Arc::clone(&world.held.running));
    world.held.other = Some(Syncing {
        machine: other,
        connector,
        running: Running {
            clock,
            task: tokio::spawn(async move { sync.run().await }),
        },
    });
    if let Some(other) = &world.held.other {
        other.running.settle().await;
    }

    let clock = Arc::new(FakeClock::new(start));
    let configs = Arc::new(InMemoryConfigStore::new());
    configs
        .save(&config())
        .await
        .expect("the configuration saves");
    let leases = Arc::new(MaintenanceLeases::new(
        this.identity.clone(),
        Arc::new(InMemoryLeaseCache::default()),
        clock.clone(),
    ));
    // Its listings found no other machine's snapshots, so the hub grants
    // it both repositories.
    let others = Arc::new(OthersSnapshots::default());
    for (name, _, _) in REPOSITORIES {
        others.listed(repository(name), this.agent_id, start, &[]);
    }
    let connector = world.connector_to(world.hub());
    let sync = SyncWithHub::new(
        this.connecting(connector.clone()),
        Arc::new(InMemoryOutbox::new(OutboxEpoch::from_uuid(
            Uuid::from_u128(0xf1),
        ))),
        clock.clone(),
        this.agent_id,
        this.hostname.clone(),
        this.zone.clone(),
    )
    .with_leases(
        configs.clone(),
        leases.clone(),
        Arc::new(InMemoryOperationStore::default()),
        others,
        Arc::new(app::fakes::InMemoryDriveFlush::default()),
    )
    .with_running(Arc::new(RunningBackups::new()));
    world.held.this = Some(Syncing {
        machine: this,
        connector,
        running: Running {
            clock: clock.clone(),
            task: tokio::spawn(async move { sync.run().await }),
        },
    });
    world.held.leases = Some(leases);
    world.held.config = Some(configs);
}

#[given("this machine's sync took the hub's leases on the repository and on another repository")]
async fn took_leases(agent: &mut Agent) {
    let held = &agent.pairing.held;
    let leases = held.leases.as_ref().expect("this machine syncs");
    let this = held.this.as_ref().expect("this machine syncs");
    for _ in 0..WAKES_PER_HEARTBEAT {
        this.running.settle().await;
        let mut granted = true;
        for (name, _, _) in REPOSITORIES {
            granted &= matches!(leases.permits(Some(&repository(name))).await, Ok(Some(_)));
        }
        if granted {
            return;
        }
        assert!(this.running.wake().await, "this machine's loop stopped");
    }
    panic!("this machine's sync never took both leases");
}

#[given("the other machine is backing up to the repository")]
async fn other_backing_up(agent: &mut Agent) {
    let held = &mut agent.pairing.held;
    held.backup = Some(held.running.begin(
        OperationId::from_uuid(Uuid::from_u128(0xbb)),
        Some(repository("demo")),
    ));
}

#[when("the other machine's backup finishes")]
async fn other_finishes(agent: &mut Agent) {
    agent.pairing.held.backup = None;
}

#[when("each machine's next heartbeat reaches the hub")]
async fn next_heartbeats(agent: &mut Agent) {
    let held = &agent.pairing.held;
    // The other machine's first, so this machine's answer follows it.
    held.other
        .as_ref()
        .expect("the other machine syncs")
        .next_heartbeat()
        .await;
    held.this
        .as_ref()
        .expect("this machine syncs")
        .next_heartbeat()
        .await;
}

#[given("this machine is backing up to the repository, its deadline taken from its lease")]
async fn backing_up_under_lease(agent: &mut Agent) {
    let held = &mut agent.pairing.held;
    let this = held.this.as_ref().expect("this machine syncs");
    let config = held.config.clone().expect("this machine's configuration");
    let entry = config
        .load()
        .await
        .expect("the configuration loads")
        .repository(&alias("demo"))
        .expect("the repository is configured")
        .clone();
    let judged = WhoPrunes::new(
        config,
        Arc::new(MachineStanding::new(Standing::Same)),
        held.leases.clone().expect("this machine's leases"),
        Arc::default(),
        this.machine.agent_id,
        this.running.clock.clone(),
    )
    .judge(
        Some(&SavedEntry {
            alias: alias("demo"),
            entry,
        }),
        Some(&repository("demo")),
    )
    .await;
    assert!(
        matches!(
            judged.pruner,
            Pruner::Here {
                lease_ends: Some(_),
                ..
            }
        ),
        "the backup took its deadline from the lease: {judged:?}"
    );
    held.judged = Some(judged);
}

#[when("this machine's configuration asks the hub to maintain the repository")]
async fn asks_the_hub(agent: &mut Agent) {
    agent
        .pairing
        .held
        .config
        .as_ref()
        .expect("this machine's configuration")
        .save(&config_asking(Maintenance::Hub))
        .await
        .expect("the configuration saves");
}

#[when("this machine's backup ends")]
fn this_backup_ends(agent: &mut Agent) {
    assert!(
        agent.pairing.held.judged.take().is_some(),
        "this machine was backing up"
    );
}

/// Moves this machine's loop on past the time its next ask for leases is
/// due, and until it has taken the hub's answer.
#[when("this machine's sync next asks the hub for its leases")]
async fn next_ask_for_leases(agent: &mut Agent) {
    let this = agent
        .pairing
        .held
        .this
        .as_ref()
        .expect("this machine syncs");
    let clock = &this.running.clock;
    let until = clock
        .now()
        .checked_add(GRANTS_EVERY + SignedDuration::from_mins(1))
        .expect("a time");
    while clock.now() < until {
        this.running.settle().await;
        assert!(this.running.wake().await, "this machine's loop stopped");
    }
    this.running.settle().await;
}

/// Who the hub's registry counts as holding the repository's lease now.
async fn holder(agent: &Agent) -> Option<domain::AgentId> {
    let hub = agent.pairing.hub();
    let owners = hub.owners.as_ref().expect("the hub keeps owners");
    owners
        .registry
        .ownership(&repository("demo"))
        .await
        .expect("the registry answers")
        .binding(hub.clock.now())
        .map(|lease| lease.holder)
}

#[then("the hub still counts this machine's lease on the repository")]
async fn still_counts(agent: &mut Agent) {
    let this = agent
        .pairing
        .held
        .this
        .as_ref()
        .expect("this machine syncs");
    assert_eq!(holder(agent).await, Some(this.machine.agent_id));
}

#[then("the hub counts no lease on the repository")]
async fn counts_none(agent: &mut Agent) {
    assert_eq!(holder(agent).await, None);
}

/// The hub's own maintenance claims the repository, as it starts: granted,
/// as no lease binds it.
#[then("the hub claims the repository for its own maintenance")]
async fn hub_claims(agent: &mut Agent) {
    let hub_machine = domain::AgentId::from_uuid(Uuid::from_u128(0x4b));
    let owners = agent
        .pairing
        .hub()
        .owners
        .as_ref()
        .expect("the hub keeps owners");
    let claimed = owners
        .use_case
        .claim_own(hub_machine, &repository("demo"))
        .await
        .expect("the registry answers");
    assert!(
        claimed.is_ok(),
        "the hub's own claim was refused: {claimed:?}"
    );
    assert_eq!(holder(agent).await, Some(hub_machine));
}

/// This machine's prune of the repository `name` assessed, as a person
/// starts one: refused, or not.
async fn prune(agent: &mut Agent, name: &str) -> Result<(), MaintenanceError> {
    let held = &agent.pairing.held;
    let this = held.this.as_ref().expect("this machine syncs");
    let use_case = RunMaintenance::new(
        Arc::new(Identifies),
        this.running.clock.clone(),
        Arc::new(InMemoryOperationStore::default()),
        ResolveRepository::new(Arc::new(FakeSecrets::default())),
        Arc::new(FakeRetention),
        held.config.clone().expect("this machine's configuration"),
        Arc::default(),
        this.machine.agent_id,
        "laptop".to_owned(),
        Arc::new(FakeSources),
    )
    .with_leases(held.leases.clone().expect("this machine's leases"));
    use_case
        .assess(
            OperationId::from_uuid(Uuid::from_u128(0xcc)),
            &alias(name),
            MaintenanceKind::Prune,
        )
        .await
        .map(|_| ())
}

#[then(
    "this machine's prune of the repository is held because another machine may be backing up to it"
)]
async fn held(agent: &mut Agent) {
    let assessed = prune(agent, "demo").await;
    assert!(
        matches!(assessed, Err(MaintenanceError::PruneHeld)),
        "the prune wasn't held: {assessed:?}"
    );
}

#[then(regex = r"^this machine's prune of the (repository|other repository) isn't held$")]
async fn not_held(agent: &mut Agent, which: String) {
    let name = if which == "repository" {
        "demo"
    } else {
        "other"
    };
    let assessed = prune(agent, name).await;
    assert!(assessed.is_ok(), "the prune was refused: {assessed:?}");
}

/// An engine that names each repository by its path, and lists no
/// snapshots in it.
struct Identifies;

struct Nothing;

#[async_trait]
impl JobControl for Nothing {
    async fn stop(&mut self) {}
}

#[async_trait]
impl Engine for Identifies {
    async fn run(&self, _op: OperationId, job: Job) -> Result<RunningJob, EngineError> {
        let result = match job {
            Job::Identify(access) => {
                let (name, _, _) = REPOSITORIES
                    .iter()
                    .find(|(_, path, _)| *path == access.repository)
                    .expect("a repository of the scenario");
                EngineResult::Repository {
                    id: repository(name),
                }
            }
            Job::Ls(_) => EngineResult::Snapshots(Vec::new()),
            other => {
                return Err(EngineError::Unavailable {
                    detail: format!("a prune's assessment runs no {other:?}"),
                });
            }
        };
        Ok(RunningJob {
            events: futures::stream::iter([EngineEvent::Succeeded(result)]).boxed(),
            control: Box::new(Nothing),
        })
    }
}
