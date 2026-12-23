//! Steps for `features/maintenance/scheduled_wait.feature`: a scheduled
//! prune or check of the repository `nas`, maintained here, waits through
//! the maintenance use case's `queue_scheduled` on a clock of the
//! scenario's own, which the steps move by hand, then runs against an
//! engine that ends each job at once. The hub's holds come through the
//! machine's `MaintenanceLeases`, this machine's backups through its
//! `RunningBackups`, another maintenance run through a place in the
//! maintenance queue, the skips through the schedule store, and a stop of
//! the daemon as its stop does it: the run's task dropped where it stands,
//! then the runs it cut off recorded through `ScheduledWaits`. The same
//! repository gives a backup in `features/execution/deadline.feature` the
//! deadline it takes from who prunes it (#2185).

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use api::UiEvent;
use app::execution::{Finished, RunOperation};
use app::fakes::{
    FakeClock, FakeRetention, FakeSecrets, FakeSources, InMemoryConfigStore, InMemoryEventBus,
    InMemoryIdentity, InMemoryLeaseCache, InMemoryOperationStore, InMemoryScheduleStore,
};
use app::fakes::{
    InMemoryAgentRegistry, InMemoryDriveFlush, InMemoryOwnershipRegistry, SimulatedEngine,
};
use app::leases::MaintenanceLeases;
use app::machine::{MachineStanding, Standing};
use app::maintenance::{
    DueMaintenance, MaintenanceError, MaintenanceKind, Queued, RunMaintenance, ScheduledEnd,
    ScheduledStart, ScheduledWaits,
};
use app::others_snapshots::OthersSnapshots;
use app::ownership::RepositoryOwners;
use app::ports::{BackupJob, FakeEnd, FakeJob, RepositoryAccess, SavedEntry, SnapshotSummary};
use app::ports::{
    CheckSummary, Clock as _, ConfigError, ConfigStore, Engine, EngineError, EngineEvent,
    EngineResult, EventBus, HistoryPage, HistoryQuery, Identity as _, Job, JobControl,
    OperationDetail, OperationStore, Owing, PruneSummary, RecordError, Recovered, RepositoryKey,
    RunningJob, ScheduleStore as _, Start, StoreError,
};
use app::queue::{MaintenanceQueue, Place};
use app::running::{BackupRunning, RunningBackups};
use app::secrets::ResolveRepository;
use app::status::ReadStatus;
use app::who_prunes::{Judged, WhoPrunes};
use async_trait::async_trait;
use cucumber::{given, then, when};
use domain::execution::deadline::{KeepDelete, backup_budget};
use domain::execution::plan_tags::{MACHINE_TAG_PREFIX, PLAN_TAG_PREFIX, PlanTags};
use domain::execution::skipped::{ScheduledRun, SkipReason, SkippedRun};
use domain::execution::{
    FailureReason, Operation, OperationKind, OperationStatus, Trigger, WarningKind,
};
use domain::fleet::{
    AgentRecord, AgentStatus, Hostname, HubAddress, HubPin, PublicKey, Signature, TokenTls,
};
use domain::maintenance::{Grant, LeaseEpoch, RepoGrants, RepositoryReport, RepositoryReports};
use domain::planning::SourceFilter;
use domain::planning::{
    AgentConfig, AgentSettings, Concurrency, CronExpression, DataRead, GroupBy, Hooks, Maintenance,
    MaintenanceSchedules, RepositoryConfig, RepositorySettings, Schedule, ScheduledCheck,
    ScheduledMaintenance, ScheduledPrune, parse_keep_delete,
};
use domain::repository_activity::LockCheck;
use domain::secrets::{SecretRef, SecretValue};
use domain::{
    OperationId, PlanId, RepositoryAlias, RepositoryId, SignedDuration, TimeZone, Timestamp, Uuid,
};
use futures::stream::BoxStream;
use futures::{StreamExt as _, stream};
use tokio::task::JoinHandle;

use super::Agent;

/// How many times a step lets the run go on before it takes what it sees.
const PATIENCE: usize = 2_000;

/// When each scenario's scheduled run comes due.
fn due_at() -> Timestamp {
    Timestamp::from_second(1_800_000_000).expect("a time")
}

fn nas() -> RepositoryAlias {
    RepositoryAlias::parse("nas").expect("an alias")
}

/// The ID the engine reads from the repository, and the hub's lease names.
fn nas_id() -> RepositoryId {
    RepositoryId::parse(&"07".repeat(32)).expect("a repository ID")
}

fn this_machine() -> domain::AgentId {
    domain::AgentId::from_uuid(Uuid::from_u128(1))
}

/// How a scheduled run ended.
#[derive(Debug)]
enum Outcome {
    Ran(OperationId),
    /// Skipped, and why the store couldn't keep the skip, if it couldn't.
    Skipped(SkippedRun, Option<StoreError>),
    /// Ended with no skip: no longer scheduled here.
    Unscheduled,
    Refused(MaintenanceError),
}

/// The repository, the machine around it, and the run of the scenario.
pub struct ScheduledWaitWorld {
    clock: Arc<FakeClock>,
    config: Arc<InMemoryConfigStore>,
    /// Who maintains `nas`: here, unless a step moved it.
    maintenance: Maintenance,
    /// The repository `nas` names: its own, unless a step re-pointed it.
    points_elsewhere: bool,
    /// How long after its turn a backup reads the repository's index.
    index_read_after: SignedDuration,
    /// When the scenario's backup reached its engine, and the latest
    /// deadline its worker was told.
    worker_told: WorkerTold,
    schedules: MaintenanceSchedules,
    store: Arc<InMemoryOperationStore>,
    skips: Arc<InMemoryScheduleStore>,
    engine: Arc<Immediate>,
    identity: Arc<InMemoryIdentity>,
    leases: Option<Arc<MaintenanceLeases>>,
    standing: Standing,
    running: Arc<RunningBackups>,
    backup: Option<BackupRunning>,
    /// The pruner the running backup judged, and its lean on its lease.
    judged: Option<Judged>,
    /// The hub's registry of maintenance owners, when this machine serves
    /// as the hub.
    hub: Option<HubRegistry>,
    /// What listings of the repository showed.
    others: Arc<OthersSnapshots>,
    /// A backup that waits for its turn, made from the entry as it stood.
    waiting_backup: Option<Job>,
    queue: Arc<MaintenanceQueue>,
    other_run: Option<Place>,
    /// Another repository's maintenance run, which takes the one turn the
    /// maintenance limit gives.
    other_repository_run: Option<Place>,
    /// The scheduled runs that wait, which a stop of the daemon records.
    waits: Arc<ScheduledWaits>,
    /// The scheduled run's kind, once it came due.
    kind: Option<ScheduledMaintenance>,
    run: Option<JoinHandle<Outcome>>,
    /// A scheduled run of the other kind, which came due while the
    /// scenario's run waited (#1907).
    later: Option<LaterRun>,
    /// A person's cancel of the scheduled run, which its run listens for.
    cancel: Option<futures::channel::oneshot::Sender<()>>,
    outcome: Option<Outcome>,
    /// Whether the daemon waits to restart, so no run is admitted.
    restarting: Arc<AtomicBool>,
    /// The operation log's saves, which a step can stall.
    log_stall: Arc<Stall>,
    /// The configuration's reads, which a step can stall.
    config_stall: Arc<Stall>,
    /// What live pages are told.
    events: Arc<InMemoryEventBus>,
    /// What live pages were told since the run came due.
    told: Option<BoxStream<'static, UiEvent>>,
}

impl Default for ScheduledWaitWorld {
    fn default() -> Self {
        let store = Arc::new(InMemoryOperationStore::new());
        Self {
            clock: Arc::new(FakeClock::new(due_at())),
            config: Arc::new(InMemoryConfigStore::new()),
            maintenance: Maintenance::Local,
            points_elsewhere: false,
            index_read_after: SignedDuration::ZERO,
            worker_told: Arc::default(),
            schedules: MaintenanceSchedules::default(),
            store: Arc::clone(&store),
            skips: Arc::new(InMemoryScheduleStore::with_operations(store)),
            engine: Arc::new(Immediate::default()),
            identity: Arc::new(InMemoryIdentity::default()),
            leases: None,
            standing: Standing::Same,
            running: Arc::new(RunningBackups::new()),
            restarting: Arc::new(AtomicBool::new(false)),
            backup: None,
            judged: None,
            hub: None,
            others: Arc::default(),
            waiting_backup: None,
            queue: Arc::new(MaintenanceQueue::new()),
            other_run: None,
            other_repository_run: None,
            waits: Arc::default(),
            kind: None,
            run: None,
            later: None,
            cancel: None,
            outcome: None,
            log_stall: Arc::default(),
            config_stall: Arc::default(),
            events: Arc::new(InMemoryEventBus::new()),
            told: None,
        }
    }
}

impl ScheduledWaitWorld {
    async fn save(&self) {
        let (id, address) = if self.points_elsewhere {
            (
                RepositoryId::parse(&"08".repeat(32)).expect("a repository ID"),
                "/srv/other/repo",
            )
        } else {
            (nas_id(), "/srv/nas/repo")
        };
        let entry = RepositoryConfig {
            locations: Default::default(),
            id: Some(id),
            settings: RepositorySettings {
                repository: address.to_owned(),
                repo_hot: None,
                password: SecretRef::Inline(SecretValue::new("demo-password")),
                options: BTreeMap::new(),
                options_hot: BTreeMap::new(),
                options_cold: BTreeMap::new(),
            },
            maintenance: self.maintenance,
            group_by: GroupBy::default(),
            hooks: Hooks::default(),
            schedules: self.schedules.clone(),
        };
        let config = AgentConfig::new(
            AgentSettings::default(),
            Hooks::default(),
            BTreeMap::from([(nas(), entry)]),
            Vec::new(),
        )
        .expect("the configuration is valid");
        self.config
            .save(&config)
            .await
            .expect("the configuration saves");
    }

    fn use_case(&self) -> Arc<RunMaintenance> {
        let mut use_case = RunMaintenance::new(
            Arc::clone(&self.engine) as Arc<dyn Engine>,
            self.clock.clone(),
            Arc::new(StallingLog {
                log: Arc::clone(&self.store),
                stall: Arc::clone(&self.log_stall),
            }),
            ResolveRepository::new(Arc::new(FakeSecrets::default())),
            Arc::new(FakeRetention),
            Arc::new(StallingConfig {
                config: Arc::clone(&self.config),
                stall: Arc::clone(&self.config_stall),
            }),
            Arc::default(),
            this_machine(),
            "demo-host".to_owned(),
            Arc::new(FakeSources),
        )
        .with_queue(Arc::clone(&self.queue))
        .with_running(Arc::clone(&self.running))
        .with_machine(Arc::new(MachineStanding::new(self.standing)))
        .with_waits(Arc::clone(&self.waits))
        .with_events(Arc::clone(&self.events) as Arc<dyn EventBus>);
        if let Some(leases) = &self.leases {
            use_case = use_case.with_leases(Arc::clone(leases));
        }
        Arc::new(use_case)
    }

    /// The leases of a machine paired with a hub, a lease on `nas` taken
    /// when `leased`.
    async fn paired(&mut self, lease: Option<SignedDuration>) {
        let key = |byte| PublicKey::from_bytes([byte; 32]).expect("a key");
        self.identity
            .write_pin(&HubPin::new(
                key(7),
                TokenTls::Ca,
                key(9),
                HubAddress::parse("https://hub.example:9898").expect("an address"),
            ))
            .await
            .expect("the pin is kept");
        let leases = Arc::new(MaintenanceLeases::new(
            self.identity.clone(),
            Arc::new(InMemoryLeaseCache::default()),
            self.clock.clone(),
        ));
        if let Some(life) = lease {
            let now = self.clock.now();
            let grants = RepoGrants {
                generation: 1,
                signed_at: now,
                grants: vec![Grant {
                    repository: nas_id(),
                    epoch: LeaseEpoch::new(1).expect("an epoch"),
                    expires_at: now.checked_add(life).expect("a time"),
                    signature: Signature::from_bytes([0; 64]).expect("a signature"),
                }],
                refused: Vec::new(),
                deferred: Vec::new(),
            };
            leases
                .take(&grants, 0, now)
                .await
                .expect("the grants are kept");
        }
        leases.heard_holds(Some(Vec::new()));
        self.leases = Some(leases);
    }

    /// Who prunes a backup's repository, judged as the backup takes its
    /// turn (#2185): through this machine's leases, unpaired ones when the
    /// scenario paired it with no hub, and the hub's registry when it
    /// serves as the hub.
    fn who_prunes(&self) -> WhoPrunes {
        let leases = self.leases.clone().unwrap_or_else(|| {
            Arc::new(MaintenanceLeases::new(
                self.identity.clone(),
                Arc::new(InMemoryLeaseCache::default()),
                self.clock.clone(),
            ))
        });
        let who = WhoPrunes::new(
            self.config.clone(),
            Arc::new(MachineStanding::new(self.standing)),
            leases,
            Arc::clone(&self.others),
            this_machine(),
            self.clock.clone(),
        );
        match &self.hub {
            Some(hub) => who.with_hub(Arc::clone(&hub.owners)),
            None => who,
        }
    }

    /// A backup to `nas` made from its entry as it stands now, its budget
    /// rustic's until it takes its turn, playing `hours` steps of an hour.
    async fn backup_job(&self, hours: u32) -> Job {
        let config = self.config.load().await.expect("the configuration loads");
        let entry = config
            .repository(&nas())
            .expect("nas is configured")
            .clone();
        Job::Backup(BackupJob {
            repository: RepositoryAccess {
                repository: entry.settings.repository.clone(),
                repo_hot: None,
                password: SecretValue::new("demo-password"),
                options: BTreeMap::new(),
                options_hot: BTreeMap::new(),
                options_cold: BTreeMap::new(),
                secrets: Vec::new(),
                id: Some(nas_id()),
                entry: Some(SavedEntry {
                    alias: nas(),
                    entry,
                }),
            },
            sources: vec![format!("/home/demo/{hours}h")],
            tags: PlanTags::new(PlanId::parse("home").expect("a plan ID"), this_machine()),
            extra_tags: Vec::new(),
            label: None,
            host: None,
            filter: SourceFilter::default(),
            left_out: Vec::new(),
            deadline_budget: backup_budget(None, None),
            latest_deadline: None,
        })
    }

    /// Runs `job` as the daemon does when it takes its turn, its pruner
    /// judged then, the clock moved on to each wait's end.
    async fn run_backup(&self, job: Job) -> Finished {
        let use_case = RunOperation::new(
            Arc::new(PlaysBackups {
                engine: SimulatedEngine::new(self.clock.clone()),
                clock: self.clock.clone(),
                index_read_after: self.index_read_after,
                told: Arc::clone(&self.worker_told),
            }),
            self.clock.clone(),
            Arc::clone(&self.store) as Arc<dyn OperationStore>,
        )
        .with_pruners(Arc::new(self.who_prunes()));
        let id = OperationId::from_uuid(Uuid::from_u128(0xba));
        let run = tokio::spawn(async move {
            use_case
                .run(id, Trigger::Manual, job, futures::future::pending())
                .await
        });
        let clock = self.clock.clone();
        for _ in 0..100_000 {
            if run.is_finished() {
                break;
            }
            if clock.sleepers() > 0
                && let Some(next) = clock.until_next_sleeper()
            {
                clock.advance(next);
            }
            tokio::task::yield_now().await;
        }
        run.await.expect("the backup's run ends")
    }

    fn leases(&self) -> &MaintenanceLeases {
        self.leases
            .as_deref()
            .expect("this machine is paired with a hub")
    }

    /// Lets the runs go on until each sleeps on the clock or ends.
    async fn settle(&self) {
        for _ in 0..PATIENCE {
            let going = [
                self.run.as_ref(),
                self.later.as_ref().and_then(|later| later.run.as_ref()),
            ]
            .into_iter()
            .flatten()
            .filter(|run| !run.is_finished())
            .count();
            if going == 0 || self.clock.sleepers() >= going {
                return;
            }
            tokio::task::yield_now().await;
        }
    }

    /// Moves the clock on by `by`, from one of the run's sleeps to the
    /// next, letting it go on at each.
    async fn pass(&mut self, by: SignedDuration) {
        let end = self.clock.now().checked_add(by).expect("a time");
        loop {
            self.settle().await;
            let now = self.clock.now();
            if now >= end {
                break;
            }
            let mut step = now.duration_until(end);
            if let Some(next) = self.clock.until_next_sleeper() {
                step = step.min(next);
            }
            self.clock.advance(step.max(SignedDuration::from_millis(1)));
        }
        self.settle().await;
        if self.run.as_ref().is_some_and(JoinHandle::is_finished)
            && let Some(run) = self.run.take()
        {
            self.outcome = Some(run.await.expect("the run's task ends"));
        }
        if let Some(later) = &mut self.later
            && later.run.as_ref().is_some_and(JoinHandle::is_finished)
            && let Some(run) = later.run.take()
        {
            later.outcome = Some(run.await.expect("the later run's task ends"));
        }
    }

    /// The scheduled run's kind, once it came due.
    fn kind(&self) -> ScheduledMaintenance {
        self.kind.expect("a scheduled run came due")
    }

    /// The scheduled run's operation, once it ran.
    fn ran(&self) -> OperationId {
        match &self.outcome {
            Some(Outcome::Ran(operation)) => *operation,
            other => panic!("the run didn't run: {other:?}"),
        }
    }

    /// Whether the log holds no scheduled run.
    /// The scheduled run's status in the operation log, if it is there.
    async fn status(&self) -> Option<OperationStatus> {
        self.store
            .get(scheduled_operation())
            .await
            .expect("the log answers")
            .map(|detail| detail.record.status)
    }

    async fn logged_nothing(&self) -> bool {
        self.store
            .get(scheduled_operation())
            .await
            .expect("the log answers")
            .is_none()
    }

    /// Lets the run go on until its operation is in the log, or fails the
    /// step. A run waiting for its turn sleeps on no clock of the
    /// scenario's, so [`Self::settle`] can't tell it was admitted: it goes
    /// on on another thread, maybe still on its way to the log.
    async fn until_logged(&self) {
        let logged = async {
            while self.logged_nothing().await {
                tokio::task::yield_now().await;
            }
        };
        tokio::time::timeout(IN_TIME, logged)
            .await
            .expect("the run is in the operation log in time");
    }

    async fn skipped(&self, kind: ScheduledMaintenance) -> Vec<SkippedRun> {
        self.skips
            .skipped_runs(&ScheduledRun::Maintenance {
                repository: nas(),
                kind,
            })
            .await
            .expect("the schedule store answers")
    }

    /// The operations live pages were told left the history since the
    /// last look, by their IDs.
    fn told_removed(&mut self) -> Vec<String> {
        let told = self.told.as_mut().expect("the run came due");
        let mut removed = Vec::new();
        while let Some(Some(event)) = futures::FutureExt::now_or_never(told.next()) {
            if let UiEvent::OperationRemoved { operation } = event {
                removed.push(operation);
            }
        }
        removed
    }
}

/// The scheduled run's operation.
fn scheduled_operation() -> OperationId {
    OperationId::from_uuid(Uuid::from_u128(0xaa))
}

/// The operation of the scheduled run that came due while the scenario's
/// run waited.
fn later_operation() -> OperationId {
    OperationId::from_uuid(Uuid::from_u128(0xab))
}

/// A scheduled run of the other kind, which came due while the scenario's
/// run waited.
struct LaterRun {
    kind: ScheduledMaintenance,
    run: Option<JoinHandle<Outcome>>,
    outcome: Option<Outcome>,
}

/// Runs `queued`, a person's run `operation`, to its end, as the daemon
/// does once a run has its place.
async fn run_queued(use_case: &RunMaintenance, operation: OperationId, queued: Queued) -> Outcome {
    let finished = match queued {
        Queued::Turn(turn) => match Box::pin(use_case.start_turn(turn)).await {
            Ok(prepared) => Box::pin(use_case.execute(prepared, futures::future::pending())).await,
            Err(refused) => return Outcome::Refused(refused),
        },
        Queued::Waiting(waiting) => {
            Box::pin(use_case.run_waiting(waiting, futures::future::pending())).await
        }
    };
    assert_eq!(finished.operation.id(), operation);
    Outcome::Ran(operation)
}

/// The outcome of the scheduled run `operation` that had its place, as it `ended`.
fn ran(operation: OperationId, ended: ScheduledEnd) -> Outcome {
    match ended {
        ScheduledEnd::Finished(finished) => {
            assert_eq!(finished.operation.id(), operation);
            Outcome::Ran(operation)
        }
        ScheduledEnd::Refused(refused) => Outcome::Refused(refused),
        ScheduledEnd::Skipped {
            skipped,
            unrecorded,
        } => Outcome::Skipped(skipped, unrecorded),
        ScheduledEnd::Unscheduled => Outcome::Unscheduled,
        ScheduledEnd::Unrecorded(error) => panic!("the queued run stayed in the log: {error}"),
    }
}

/// An engine that reads the repository's ID, lists no snapshots, and ends
/// each prune and check at once, keeping what each was asked, unless the
/// scenario stalls its prunes.
#[derive(Default)]
struct Immediate {
    opened: AtomicUsize,
    /// What its listings see in the repository's `locks/`: no lock restic
    /// refreshed, unless a step says otherwise.
    locks: Mutex<Option<LockCheck>>,
    keep_deletes: Mutex<Vec<KeepDelete>>,
    reads: Mutex<Vec<DataRead>>,
    prunes: Stall,
    /// Each prune and check, in the order they ran.
    ran: Mutex<Vec<ScheduledMaintenance>>,
}

impl Immediate {
    /// From now on, its listings see `locks`.
    fn shows(&self, locks: LockCheck) {
        *self.locks.lock().unwrap_or_else(PoisonError::into_inner) = Some(locks);
    }

    fn ran(&self, kind: ScheduledMaintenance) {
        self.ran
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(kind);
    }
}

struct Nothing;

#[async_trait]
impl JobControl for Nothing {
    async fn stop(&mut self) {}
}

#[async_trait]
impl Engine for Immediate {
    async fn run(&self, _op: OperationId, job: Job) -> Result<RunningJob, EngineError> {
        let result = match &job {
            Job::Identify(_) => {
                self.opened.fetch_add(1, Ordering::SeqCst);
                EngineResult::Repository { id: nas_id() }
            }
            Job::Ls(_) => EngineResult::Snapshots(Vec::new()),
            Job::Prune(job) => {
                self.ran(ScheduledMaintenance::Prune);
                self.prunes.answer(()).await;
                self.keep_deletes
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push(job.keep_delete);
                EngineResult::Prune(PruneSummary {
                    repository: nas_id(),
                    packs_marked: 0,
                    packs_deleted: 0,
                    packs_recovered: 0,
                })
            }
            Job::Check(job) => {
                self.ran(ScheduledMaintenance::Check);
                self.reads
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push(job.read);
                EngineResult::Check(CheckSummary {
                    index: Default::default(),
                    read: job.read,
                    repository: nas_id(),
                    errors: 0,
                    warnings: 0,
                })
            }
            _ => {
                return Err(EngineError::Unavailable {
                    detail: "these steps open, list, prune and check only".to_owned(),
                });
            }
        };
        let started = EngineEvent::Started {
            index_read_at: due_at(),
            repository: None,
        };
        let locks = self
            .locks
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .unwrap_or(LockCheck::Absent);
        let looked = matches!(job, Job::Ls(_)).then_some(EngineEvent::Locks(locks));
        Ok(RunningJob {
            events: stream::iter(
                std::iter::once(started)
                    .chain(looked)
                    .chain([EngineEvent::Succeeded(result)]),
            )
            .boxed(),
            control: Box::new(Nothing),
        })
    }
}

/// How long a step waits, at most, for the run's task, which goes on on
/// another of the runtime's threads, to come to what the step waits for.
const IN_TIME: std::time::Duration = std::time::Duration::from_secs(10);

/// A store the scenario can stall: once it is `stalling`, each call it
/// holds does its work, then doesn't answer until the scenario lets it
/// ([`Self::resume`]), or never, as a call the daemon's stop cuts off.
/// `stuck` counts the calls it holds.
#[derive(Default)]
struct Stall {
    stalling: AtomicBool,
    stuck: AtomicUsize,
    resumed: tokio::sync::Notify,
}

impl Stall {
    /// `done`, the answer of a call that did its work, once the store
    /// answers.
    async fn answer<T>(&self, done: T) -> T {
        if self.stalling.load(Ordering::SeqCst) {
            // Made before the call counts as stuck, so a resume the count
            // let through wakes it.
            let resumed = self.resumed.notified();
            self.stuck.fetch_add(1, Ordering::SeqCst);
            resumed.await;
        }
        done
    }

    /// Answers the calls it holds, and every call from now on.
    fn resume(&self) {
        self.stalling.store(false, Ordering::SeqCst);
        self.resumed.notify_waiters();
    }

    /// Lets the run go on until a call is stuck in this store, or fails
    /// the step.
    async fn until_stuck(&self) {
        let stuck = async {
            while self.stuck.load(Ordering::SeqCst) == 0 {
                tokio::task::yield_now().await;
            }
        };
        tokio::time::timeout(IN_TIME, stuck)
            .await
            .expect("the run comes to the stalled store in time");
    }
}

/// The operation log, whose saves the scenario can stall.
struct StallingLog {
    log: Arc<InMemoryOperationStore>,
    stall: Arc<Stall>,
}

#[async_trait]
impl OperationStore for StallingLog {
    async fn noticed(
        &self,
        _condition: domain::fleet::RepositoryCondition,
        _repository: app::ports::RepositoryKey<'_>,
    ) -> Result<Option<app::ports::Noticed>, app::ports::StoreError> {
        Ok(None)
    }
    async fn save(
        &self,
        operation: &Operation,
        result: Option<&EngineResult>,
    ) -> Result<(), StoreError> {
        let saved = self.log.save(operation, result).await;
        self.stall.answer(saved).await
    }

    async fn try_start(&self, operation: &Operation) -> Result<Start, StoreError> {
        self.log.try_start(operation).await
    }

    async fn running_maintenance(
        &self,
        repository: Option<&RepositoryId>,
    ) -> Result<Option<OperationId>, StoreError> {
        self.log.running_maintenance(repository).await
    }

    async fn get(&self, id: OperationId) -> Result<Option<OperationDetail>, StoreError> {
        self.log.get(id).await
    }

    async fn list(&self, query: &HistoryQuery) -> Result<HistoryPage, StoreError> {
        self.log.list(query).await
    }

    async fn ever_succeeded(&self, plan: &PlanId) -> Result<bool, StoreError> {
        self.log.ever_succeeded(plan).await
    }

    async fn recover(
        &self,
        reason: &FailureReason,
        owing: &Owing<'_>,
    ) -> Result<Recovered, StoreError> {
        self.log.recover(reason, owing).await
    }
}

/// The configuration, whose reads the scenario can stall.
struct StallingConfig {
    config: Arc<InMemoryConfigStore>,
    stall: Arc<Stall>,
}

#[async_trait]
impl ConfigStore for StallingConfig {
    async fn load(&self) -> Result<AgentConfig, ConfigError> {
        let loaded = self.config.load().await;
        self.stall.answer(loaded).await
    }

    async fn save(&self, config: &AgentConfig) -> Result<(), ConfigError> {
        self.config.save(config).await
    }

    async fn record_id(
        &self,
        alias: &RepositoryAlias,
        read: &RepositoryConfig,
        id: &RepositoryId,
    ) -> Result<(), RecordError> {
        self.config.record_id(alias, read, id).await
    }
}

fn the_repository(name: &str) {
    assert_eq!(name, "nas", "these scenarios have the one repository nas");
}

fn weekly() -> Schedule {
    Schedule::new(CronExpression::parse("0 3 * * 0").expect("a cron expression"))
}

async fn pruned_keeping(agent: &mut Agent, name: &str, keep_delete: KeepDelete) {
    the_repository(name);
    let world = &mut agent.scheduled_wait;
    world.schedules.prune = Some(ScheduledPrune {
        schedule: weekly(),
        keep_delete,
    });
    world.save().await;
}

#[given(expr = "the repository {string} is maintained here, pruned on its schedule")]
async fn pruned_here(agent: &mut Agent, name: String) {
    pruned_keeping(agent, &name, app::maintenance::default_keep_delete()).await;
}

#[when(expr = "the {word} schedule of the repository {string} is removed while its run waits")]
async fn schedule_removed(agent: &mut Agent, kind: String, name: String) {
    the_repository(&name);
    let world = &mut agent.scheduled_wait;
    match kind_named(&kind) {
        ScheduledMaintenance::Check => world.schedules.check = None,
        ScheduledMaintenance::Prune => world.schedules.prune = None,
    }
    world.save().await;
}

#[when(expr = "the repository {string} is maintained by the hub from now, while its run waits")]
async fn maintained_by_the_hub_now(agent: &mut Agent, name: String) {
    the_repository(&name);
    let world = &mut agent.scheduled_wait;
    world.maintenance = Maintenance::Hub;
    world.save().await;
}

#[when(
    expr = "the prune of the repository {string} is set to keep what it marks for {string} while its run waits"
)]
#[when(expr = "the prune of the repository {string} is set to keep what it marks for {string}")]
async fn keep_delete_set(agent: &mut Agent, name: String, keep: String) {
    the_repository(&name);
    let world = &mut agent.scheduled_wait;
    let prune = world
        .schedules
        .prune
        .as_mut()
        .expect("the repository is pruned on its schedule");
    prune.keep_delete = parse_keep_delete(&keep).expect("the scenario's keep-delete is valid");
    world.save().await;
}

#[when(expr = "the check of the repository {string} is set to read {string} while its run waits")]
async fn check_read_set(agent: &mut Agent, name: String, read: String) {
    the_repository(&name);
    let world = &mut agent.scheduled_wait;
    let check = world
        .schedules
        .check
        .as_mut()
        .expect("the repository is checked on its schedule");
    check.read = read.parse().expect("the scenario's read is valid");
    world.save().await;
}

#[given(
    expr = "the repository {string} is maintained here, pruned on its schedule keeping what it marks for {string}"
)]
async fn pruned_here_keeping(agent: &mut Agent, name: String, keep: String) {
    let keep_delete = parse_keep_delete(&keep).expect("the scenario's keep-delete is valid");
    pruned_keeping(agent, &name, keep_delete).await;
}

#[given(expr = "the repository {string} is maintained here, its scheduled check reading {string}")]
async fn checked_here_reading(agent: &mut Agent, name: String, read: String) {
    the_repository(&name);
    let world = &mut agent.scheduled_wait;
    world.schedules.check = Some(ScheduledCheck {
        schedule: weekly(),
        read: read.parse().expect("the scenario's read is valid"),
    });
    world.save().await;
}

#[given(expr = "this machine is paired with a hub and holds the lease on the repository {string}")]
async fn paired_and_leased(agent: &mut Agent, name: String) {
    the_repository(&name);
    agent
        .scheduled_wait
        .paired(Some(SignedDuration::from_hours(30 * 24)))
        .await;
}

#[given(expr = "this machine is paired with a hub and holds no lease on the repository {string}")]
async fn paired_without_lease(agent: &mut Agent, name: String) {
    the_repository(&name);
    agent.scheduled_wait.paired(None).await;
}

#[given(
    expr = "the hub holds prunes of the repository {string}, as another machine backs up to it"
)]
#[when(
    expr = "the hub comes to hold prunes of the repository {string}, as another machine backs up to it"
)]
fn hub_holds(agent: &mut Agent, name: String) {
    the_repository(&name);
    agent
        .scheduled_wait
        .leases()
        .heard_holds(Some(vec![nas_id()]));
}

#[when(expr = "the hub stops holding prunes of the repository {string}")]
fn hub_stops_holding(agent: &mut Agent, name: String) {
    the_repository(&name);
    agent.scheduled_wait.leases().heard_holds(Some(Vec::new()));
}

#[given(
    expr = "the repository {string} is maintained by the hub, its entry's prune keeping what it marks for {string}"
)]
async fn maintained_by_the_hub_keeping(agent: &mut Agent, name: String, keep: String) {
    let keep_delete = parse_keep_delete(&keep).expect("the scenario's keep-delete is valid");
    pruned_keeping(agent, &name, keep_delete).await;
    let world = &mut agent.scheduled_wait;
    world.maintenance = Maintenance::Hub;
    world.save().await;
}

/// A backup to the repository, made from its entry as it stands, playing
/// `hours` hours of work; its pruner is judged as it takes its turn, now
/// (I3, #2185).
#[when(expr = "this machine backs up to the repository {string} for {int} hours")]
async fn backs_up_for(agent: &mut Agent, name: String, hours: u32) {
    the_repository(&name);
    let world = &agent.scheduled_wait;
    let job = world.backup_job(hours).await;
    agent.finished = Some(world.run_backup(job).await);
}

#[given(expr = "a backup to the repository {string} for {int} hours waits for its turn")]
async fn backup_waits(agent: &mut Agent, name: String, hours: u32) {
    the_repository(&name);
    let world = &mut agent.scheduled_wait;
    world.waiting_backup = Some(world.backup_job(hours).await);
}

#[when("the backup takes its turn")]
async fn backup_takes_its_turn(agent: &mut Agent) {
    let world = &mut agent.scheduled_wait;
    let job = world.waiting_backup.take().expect("a backup waits");
    agent.finished = Some(world.run_backup(job).await);
}

#[when(expr = "the repository {string} now names another repository, maintained here")]
async fn now_names_another(agent: &mut Agent, name: String) {
    the_repository(&name);
    let world = &mut agent.scheduled_wait;
    world.points_elsewhere = true;
    world.save().await;
}

#[given(expr = "the backup reads the repository's index {int} hours after it takes its turn")]
fn index_read_after(agent: &mut Agent, hours: i64) {
    agent.scheduled_wait.index_read_after = SignedDuration::from_hours(hours);
}

#[then(expr = "the backup's worker was told to stop no later than {int} hours after its turn")]
fn worker_told(agent: &mut Agent, hours: i64) {
    let told = *agent
        .scheduled_wait
        .worker_told
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    let (turn, latest) = told.expect("the backup reached its engine");
    assert_eq!(latest, Some(turn + SignedDuration::from_hours(hours)));
}

#[when(expr = "the repository {string} is now maintained by the hub")]
async fn now_maintained_by_the_hub(agent: &mut Agent, name: String) {
    the_repository(&name);
    let world = &mut agent.scheduled_wait;
    world.maintenance = Maintenance::Hub;
    world.save().await;
}

#[given(
    expr = "this machine is paired with a hub and holds the lease on the repository {string}, ending in {int} hours"
)]
async fn paired_and_leased_for(agent: &mut Agent, name: String, hours: i64) {
    the_repository(&name);
    agent
        .scheduled_wait
        .paired(Some(SignedDuration::from_hours(hours)))
        .await;
}

#[given(
    regex = r#"^this machine serves as the hub, and (the machine "laptop"|this machine|nobody) holds the lease on the repository "nas"$"#
)]
async fn serves_as_the_hub(agent: &mut Agent, holder: String) {
    let world = &mut agent.scheduled_wait;
    let hub = HubRegistry::new(world.clock.clone()).await;
    match holder.as_str() {
        "nobody" => {}
        "this machine" => {
            hub.owners
                .claim_own(this_machine(), &nas_id())
                .await
                .expect("the registry answers")
                .expect("the hub holds the lease");
        }
        _ => hub.laptop_holds(world.clock.now()).await,
    }
    world.hub = Some(hub);
}

#[given(
    expr = "a listing of the repository {string} showed another machine's snapshot from {int} day(s) ago"
)]
fn listing_showed_another(agent: &mut Agent, name: String, days: i64) {
    the_repository(&name);
    let world = &agent.scheduled_wait;
    let now = world.clock.now();
    let another = domain::AgentId::from_uuid(Uuid::from_u128(0x77));
    let made = now - SignedDuration::from_hours(24 * days);
    world.others.listed(
        nas_id(),
        this_machine(),
        now,
        &[SnapshotSummary {
            id: domain::SnapshotId::parse(&"b".repeat(64)).expect("a snapshot ID"),
            time: made,
            offset: domain::Offset::UTC,
            hostname: "desk".to_owned(),
            label: String::new(),
            program_version: String::new(),
            tags: vec![
                format!("{PLAN_TAG_PREFIX}home"),
                format!("{MACHINE_TAG_PREFIX}{}", another.as_uuid().hyphenated()),
            ],
            paths: vec!["/home/demo".to_owned()],
            paths_truncated: false,
            tags_truncated: false,
        }],
    );
}

/// A backup that judged its pruner as it took its turn, and runs on.
#[given(
    expr = "this machine is backing up to the repository {string}, its deadline {int} hours after it read the index"
)]
async fn backing_up_until(agent: &mut Agent, name: String, hours: i64) {
    the_repository(&name);
    let world = &mut agent.scheduled_wait;
    let job = world.backup_job(1).await;
    let Job::Backup(backup) = &job else {
        unreachable!("a backup job")
    };
    let judged = world
        .who_prunes()
        .judge(
            backup.repository.entry.as_ref(),
            backup.repository.id.as_ref(),
        )
        .await;
    assert_eq!(
        judged.pruner.budget_at(world.clock.now()),
        SignedDuration::from_hours(hours),
        "the backup's deadline"
    );
    world.judged = Some(judged);
    backing_up(agent, name);
}

#[given(expr = "this machine is backing up to the repository {string}")]
#[when(expr = "this machine starts backing up to the repository {string}")]
fn backing_up(agent: &mut Agent, name: String) {
    the_repository(&name);
    let world = &mut agent.scheduled_wait;
    world.backup = Some(world.running.begin(
        OperationId::from_uuid(Uuid::from_u128(0xbb)),
        Some(nas_id()),
    ));
}

#[when(expr = "this machine's backup to the repository {string} ends")]
fn backup_ends(agent: &mut Agent, name: String) {
    the_repository(&name);
    assert!(
        agent.scheduled_wait.backup.take().is_some(),
        "this machine was backing up"
    );
    agent.scheduled_wait.judged = None;
}

#[given(expr = "another maintenance run of the repository {string} is going")]
fn other_run_going(agent: &mut Agent, name: String) {
    the_repository(&name);
    let world = &mut agent.scheduled_wait;
    let place = world
        .queue
        .unless_going_as(
            &nas(),
            OperationId::from_uuid(Uuid::from_u128(0xcc)),
            Concurrency::default(),
        )
        .expect("the repository has no run going yet");
    world.other_run = Some(place);
}

#[when(expr = "the other maintenance run of the repository {string} ends")]
fn other_run_ends(agent: &mut Agent, name: String) {
    the_repository(&name);
    assert!(
        agent.scheduled_wait.other_run.take().is_some(),
        "another run was going"
    );
}

#[given(
    expr = "another repository's maintenance run is going, so a run of {string} waits for its turn"
)]
fn other_repository_run_going(agent: &mut Agent, name: String) {
    the_repository(&name);
    let world = &mut agent.scheduled_wait;
    let mut place = world
        .queue
        .unless_going_as(
            &RepositoryAlias::parse("laptop").expect("an alias"),
            OperationId::from_uuid(Uuid::from_u128(0xee)),
            Concurrency::default(),
        )
        .expect("the other repository has no run going yet");
    assert!(
        futures::FutureExt::now_or_never(place.turn()).is_some(),
        "the other repository's run takes the one turn at once"
    );
    world.other_repository_run = Some(place);
}

#[when("the other repository's maintenance run ends")]
fn other_repository_run_ends(agent: &mut Agent) {
    assert!(
        agent.scheduled_wait.other_repository_run.take().is_some(),
        "another repository's run was going"
    );
}

#[given("a scheduled check of another repository waits")]
fn other_repository_check_waits(agent: &mut Agent) {
    let world = &agent.scheduled_wait;
    let now = world.clock.now();
    let check = DueMaintenance {
        repository: RepositoryAlias::parse("laptop").expect("an alias"),
        kind: ScheduledMaintenance::Check,
        trigger: Trigger::Schedule,
        due: now,
        until: now.checked_add(SignedDuration::from_hours(24 * 7)).ok(),
    };
    // Kept as the daemon keeps a run as it comes due, and while it waits.
    world
        .use_case()
        .keep_scheduled(OperationId::from_uuid(Uuid::from_u128(0xdd)), &check);
}

#[given("this machine's data folder was copied from another computer")]
fn data_folder_copied(agent: &mut Agent) {
    agent.scheduled_wait.standing = Standing::Copied;
}

fn kind_named(kind: &str) -> ScheduledMaintenance {
    ScheduledMaintenance::parse(kind).unwrap_or_else(|| panic!("no scheduled {kind}"))
}

/// The scheduled run of `kind`, due now, its next one due in `days`.
fn due_now(world: &ScheduledWaitWorld, kind: ScheduledMaintenance, days: i64) -> DueMaintenance {
    DueMaintenance {
        repository: nas(),
        kind,
        trigger: Trigger::Schedule,
        due: world.clock.now(),
        until: world
            .clock
            .now()
            .checked_add(SignedDuration::from_hours(24 * days))
            .ok(),
    }
}

/// Starts the scheduled run `operation` of `kind`, due now, its next one
/// due in `days`, as the daemon does: kept as waiting, then on a task of
/// its own, listening for `canceled`.
fn start_due(
    world: &ScheduledWaitWorld,
    kind: ScheduledMaintenance,
    days: i64,
    operation: OperationId,
    canceled: impl Future<Output = ()> + Send + 'static,
) -> JoinHandle<Outcome> {
    let due = due_now(world, kind, days);
    world.use_case().keep_scheduled(operation, &due);
    spawn_due(world, due, operation, canceled)
}

/// Runs `due`, the scheduled run `operation` the daemon kept as waiting, on
/// a task of its own, as the daemon does, listening for `canceled`.
fn spawn_due(
    world: &ScheduledWaitWorld,
    due: DueMaintenance,
    operation: OperationId,
    canceled: impl Future<Output = ()> + Send + 'static,
) -> JoinHandle<Outcome> {
    let use_case = world.use_case();
    let skips = Arc::clone(&world.skips);
    let restarting = Arc::clone(&world.restarting);
    tokio::spawn(async move {
        match use_case
            .queue_scheduled(operation, &due, skips.as_ref(), || {
                (!restarting.load(Ordering::SeqCst)).then_some(())
            })
            .await
        {
            Ok(ScheduledStart::Queued { queued, .. }) => {
                let ended = use_case
                    .run_scheduled(operation, *queued, &due, skips.as_ref(), canceled)
                    .await;
                ran(operation, ended)
            }
            Ok(ScheduledStart::Skipped {
                skipped,
                unrecorded,
            }) => Outcome::Skipped(skipped, unrecorded),
            Ok(ScheduledStart::Unscheduled) => Outcome::Unscheduled,
            Ok(ScheduledStart::Ended(finished)) => {
                assert_eq!(finished.operation.id(), operation);
                Outcome::Ran(operation)
            }
            Err(refused) => Outcome::Refused(refused),
        }
    })
}

#[when(
    expr = "the scheduled {word} of the repository {string} comes due, its next one due in {int} day(s)"
)]
async fn comes_due(agent: &mut Agent, kind: String, name: String, days: i64) {
    the_repository(&name);
    let kind = kind_named(&kind);
    let world = &mut agent.scheduled_wait;
    world.told = Some(world.events.subscribe().await);
    let (cancel, canceled) = futures::channel::oneshot::channel::<()>();
    let canceled = async move {
        let _ = canceled.await;
    };
    world.run = Some(start_due(
        world,
        kind,
        days,
        scheduled_operation(),
        canceled,
    ));
    world.cancel = Some(cancel);
    world.kind = Some(kind);
}

#[when(
    expr = "the scheduled {word} of the repository {string} comes due too, its next one due in {int} day(s)"
)]
fn comes_due_too(agent: &mut Agent, kind: String, name: String, days: i64) {
    the_repository(&name);
    let kind = kind_named(&kind);
    let world = &mut agent.scheduled_wait;
    assert_ne!(Some(kind), world.kind, "the later run is of the other kind");
    let run = start_due(
        world,
        kind,
        days,
        later_operation(),
        futures::future::pending(),
    );
    world.later = Some(LaterRun {
        kind,
        run: Some(run),
        outcome: None,
    });
}

#[when(
    expr = "the scheduled check and prune of the repository {string} come due at once, the prune's task going first"
)]
async fn come_due_at_once(agent: &mut Agent, name: String) {
    the_repository(&name);
    let world = &mut agent.scheduled_wait;
    let check = due_now(world, ScheduledMaintenance::Check, 7);
    // The daemon keeps each run as waiting as it comes due, the check
    // first, as the scheduler starts it first; the prune's task may go on
    // before the check's does, as on another of the runtime's threads.
    world
        .use_case()
        .keep_scheduled(scheduled_operation(), &check);
    let prune = start_due(
        world,
        ScheduledMaintenance::Prune,
        7,
        later_operation(),
        futures::future::pending(),
    );
    world.later = Some(LaterRun {
        kind: ScheduledMaintenance::Prune,
        run: Some(prune),
        outcome: None,
    });
    world.settle().await;
    world.run = Some(spawn_due(
        world,
        check,
        scheduled_operation(),
        futures::future::pending(),
    ));
    world.kind = Some(ScheduledMaintenance::Check);
}

/// `count` of `unit`, as a step names a length of time.
fn length(count: i64, unit: &str) -> SignedDuration {
    match unit.trim_end_matches('s') {
        "second" => SignedDuration::from_secs(count),
        "minute" => SignedDuration::from_mins(count),
        "hour" => SignedDuration::from_hours(count),
        _ => SignedDuration::from_hours(24 * count),
    }
}

#[when(
    regex = r"^(\d+) (second|seconds|minute|minutes|hour|hours|day|days) pass(?:es)? on this machine's clock$"
)]
async fn time_passes(agent: &mut Agent, count: i64, unit: String) {
    agent.scheduled_wait.pass(length(count, &unit)).await;
}

#[then(
    expr = "the scheduled {word} of the repository {string} waits, with nothing in the operation log"
)]
async fn waits(agent: &mut Agent, kind: String, name: String) {
    the_repository(&name);
    let world = &agent.scheduled_wait;
    assert_eq!(world.kind(), kind_named(&kind));
    assert!(
        world.outcome.is_none() && world.run.as_ref().is_some_and(|run| !run.is_finished()),
        "the run ended: {:?}",
        world.outcome
    );
    assert!(
        world.logged_nothing().await,
        "the operation log holds the run"
    );
    assert_eq!(world.skipped(world.kind()).await, Vec::new());
}

impl ScheduledWaitWorld {
    fn later(&self) -> &LaterRun {
        self.later
            .as_ref()
            .expect("a scheduled run came due while the scenario's run waited")
    }

    fn engine_ran(&self) -> Vec<ScheduledMaintenance> {
        self.engine
            .ran
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

#[then(
    expr = "the scheduled {word} of the repository {string} waits while its scheduled {word} waits"
)]
async fn waits_while_other_waits(agent: &mut Agent, kind: String, name: String, other: String) {
    the_repository(&name);
    let world = &agent.scheduled_wait;
    let later = world.later();
    assert_eq!(later.kind, kind_named(&kind));
    assert_eq!(world.kind(), kind_named(&other));
    assert!(
        later.outcome.is_none() && later.run.as_ref().is_some_and(|run| !run.is_finished()),
        "the {kind} ended: {:?}",
        later.outcome
    );
    assert!(
        world.outcome.is_none() && world.run.as_ref().is_some_and(|run| !run.is_finished()),
        "the {other} ended: {:?}",
        world.outcome
    );
    assert_eq!(world.engine_ran(), Vec::new(), "a run ran");
    assert!(
        world
            .store
            .get(later_operation())
            .await
            .expect("the log answers")
            .is_none(),
        "the operation log holds the {kind}"
    );
}

#[then(expr = "the scheduled {word} of the repository {string} ran before its scheduled {word}")]
fn ran_before(agent: &mut Agent, first: String, name: String, second: String) {
    the_repository(&name);
    let world = &agent.scheduled_wait;
    let (first, second) = (kind_named(&first), kind_named(&second));
    assert_eq!(world.kind(), first);
    assert!(
        matches!(world.outcome, Some(Outcome::Ran(_))),
        "{:?}",
        world.outcome
    );
    let later = world.later();
    assert_eq!(later.kind, second);
    assert!(
        matches!(later.outcome, Some(Outcome::Ran(_))),
        "{:?}",
        later.outcome
    );
    assert_eq!(world.engine_ran(), vec![first, second]);
}

#[then(expr = "only the scheduled {word} of the repository {string} ran")]
fn only_later_ran(agent: &mut Agent, kind: String, name: String) {
    the_repository(&name);
    let world = &agent.scheduled_wait;
    let kind = kind_named(&kind);
    let later = world.later();
    assert_eq!(later.kind, kind);
    assert!(
        matches!(later.outcome, Some(Outcome::Ran(_))),
        "{:?}",
        later.outcome
    );
    assert_eq!(world.engine_ran(), vec![kind]);
}

#[then(
    expr = "the scheduled {word} of the repository {string} waits for its turn, queued in the operation log"
)]
async fn waits_queued(agent: &mut Agent, kind: String, name: String) {
    the_repository(&name);
    let world = &agent.scheduled_wait;
    world.until_logged().await;
    assert_eq!(world.kind(), kind_named(&kind));
    assert!(
        world.outcome.is_none() && world.run.as_ref().is_some_and(|run| !run.is_finished()),
        "the run ended: {:?}",
        world.outcome
    );
    assert_eq!(world.status().await, Some(OperationStatus::Queued));
    assert_eq!(world.skipped(world.kind()).await, Vec::new());
}

#[when(expr = "a person cancels the scheduled {word} waiting for its turn")]
async fn person_cancels(agent: &mut Agent, kind: String) {
    let world = &mut agent.scheduled_wait;
    assert_eq!(world.kind(), kind_named(&kind));
    let cancel = world.cancel.take().expect("the run came due");
    assert!(cancel.send(()).is_ok(), "the run no longer listens");
    world.pass(SignedDuration::from_secs(1)).await;
}

#[then(expr = "the scheduled {word} of the repository {string} ended as canceled, with no skip")]
async fn ended_canceled(agent: &mut Agent, kind: String, name: String) {
    the_repository(&name);
    let world = &agent.scheduled_wait;
    assert_eq!(world.kind(), kind_named(&kind));
    assert_eq!(world.status().await, Some(OperationStatus::Canceled));
    assert_eq!(world.skipped(world.kind()).await, Vec::new());
}

async fn ran_with(agent: &Agent, trigger: &str) {
    let world = &agent.scheduled_wait;
    let operation = world.ran();
    let record = world
        .store
        .get(operation)
        .await
        .expect("the log answers")
        .expect("the run is in the log")
        .record;
    assert_eq!(record.status, OperationStatus::Succeeded);
    let trigger = match trigger {
        "schedule" => Trigger::Schedule,
        "manual" => Trigger::Manual,
        other => panic!("these steps start no run by {other}"),
    };
    assert_eq!(record.trigger, trigger);
    let ran = match world.kind() {
        ScheduledMaintenance::Prune => world
            .engine
            .keep_deletes
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .len(),
        ScheduledMaintenance::Check => world
            .engine
            .reads
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .len(),
    };
    assert_eq!(ran, 1, "the engine ran the job once");
}

#[then(
    expr = "the scheduled {word} of the repository {string} ran, recorded with the trigger {string}"
)]
async fn scheduled_ran(agent: &mut Agent, kind: String, name: String, trigger: String) {
    the_repository(&name);
    assert_eq!(agent.scheduled_wait.kind(), kind_named(&kind));
    ran_with(agent, &trigger).await;
}

#[then(expr = "the repository {string} was opened once")]
fn opened_once(agent: &mut Agent, name: String) {
    the_repository(&name);
    assert_eq!(
        agent.scheduled_wait.engine.opened.load(Ordering::SeqCst),
        1,
        "the repository was opened again while the run waited"
    );
}

#[then(expr = "no skipped run of the repository {string} is recorded")]
async fn no_skip(agent: &mut Agent, name: String) {
    the_repository(&name);
    for kind in [ScheduledMaintenance::Check, ScheduledMaintenance::Prune] {
        assert_eq!(agent.scheduled_wait.skipped(kind).await, Vec::new());
    }
}

#[then(expr = "the scheduled {word} of the repository {string} was skipped")]
fn was_skipped(agent: &mut Agent, kind: String, name: String) {
    the_repository(&name);
    let world = &agent.scheduled_wait;
    assert_eq!(world.kind(), kind_named(&kind));
    assert!(
        matches!(world.outcome, Some(Outcome::Skipped(..))),
        "the run wasn't skipped: {:?}",
        world.outcome
    );
}

#[then(
    regex = r#"^its skip is recorded, due when it came due, skipped (\d+) (second|seconds|minute|minutes|day|days) later, because "([^"]+)"$"#
)]
async fn skip_recorded(agent: &mut Agent, count: i64, unit: String, reason: String) {
    let world = &agent.scheduled_wait;
    let kind = world.kind();
    let expected = SkippedRun {
        run: ScheduledRun::Maintenance {
            repository: nas(),
            kind,
        },
        due: due_at(),
        skipped_at: due_at().checked_add(length(count, &unit)).expect("a time"),
        reason: SkipReason::parse(&reason).expect("a reason's code"),
    };
    assert_eq!(world.skipped(kind).await, vec![expected.clone()]);
    assert!(
        matches!(&world.outcome, Some(Outcome::Skipped(skipped, None)) if *skipped == expected),
        "{:?}",
        world.outcome
    );
}

#[then(expr = "the operation log holds no run of the repository {string}")]
async fn log_holds_none(agent: &mut Agent, name: String) {
    the_repository(&name);
    assert!(agent.scheduled_wait.logged_nothing().await);
}

#[when(expr = "a person prunes the repository {string}")]
async fn person_prunes(agent: &mut Agent, name: String) {
    the_repository(&name);
    let use_case = agent.scheduled_wait.use_case();
    let operation = OperationId::from_uuid(Uuid::from_u128(0xdd));
    let outcome = match use_case
        .assess(operation, &nas(), MaintenanceKind::Prune)
        .await
    {
        Ok(assessment) => match use_case.queue(assessment).await {
            Ok(queued) => run_queued(&use_case, operation, queued).await,
            Err(refused) => Outcome::Refused(refused),
        },
        Err(refused) => Outcome::Refused(refused),
    };
    assert!(
        matches!(outcome, Outcome::Ran(_)),
        "the person's prune ran: {outcome:?}"
    );
}

#[then(expr = "the person's prune kept what it marked for the default {int} days")]
fn person_kept_for(agent: &mut Agent, days: i64) {
    assert_eq!(
        agent
            .scheduled_wait
            .engine
            .keep_deletes
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .last()
            .map(|keep| keep.get()),
        Some(SignedDuration::from_hours(24 * days))
    );
}

#[then(expr = "the prune kept what it marked for {int} days")]
fn kept_for(agent: &mut Agent, days: i64) {
    assert_eq!(
        agent
            .scheduled_wait
            .engine
            .keep_deletes
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .map(|keep| keep.get())
            .collect::<Vec<_>>(),
        vec![SignedDuration::from_hours(24 * days)]
    );
}

#[then(expr = "the check read {string}")]
fn check_read(agent: &mut Agent, read: String) {
    let read: DataRead = read.parse().expect("the scenario's read is valid");
    assert_eq!(
        *agent
            .scheduled_wait
            .engine
            .reads
            .lock()
            .unwrap_or_else(PoisonError::into_inner),
        vec![read]
    );
}

#[then(
    expr = "the scheduled {word} of the repository {string} ended, as it is no longer scheduled here"
)]
fn ended_unscheduled(agent: &mut Agent, kind: String, name: String) {
    the_repository(&name);
    let world = &agent.scheduled_wait;
    assert_eq!(world.kind(), kind_named(&kind));
    assert!(
        matches!(world.outcome, Some(Outcome::Unscheduled)),
        "{:?}",
        world.outcome
    );
}

#[given(expr = "restic holds a lock on the repository {string}")]
#[when(expr = "restic takes a lock on the repository {string}")]
fn restic_locked(agent: &mut Agent, name: String) {
    the_repository(&name);
    agent.scheduled_wait.engine.shows(LockCheck::Fresh);
}

#[when(expr = "restic lets go of its lock on the repository {string}")]
fn restic_let_go(agent: &mut Agent, name: String) {
    the_repository(&name);
    agent.scheduled_wait.engine.shows(LockCheck::Absent);
}

#[when(expr = "restic's locks on the repository {string} can no longer be looked at")]
fn restic_locks_unseen(agent: &mut Agent, name: String) {
    the_repository(&name);
    agent.scheduled_wait.engine.shows(LockCheck::Unchecked);
}

#[then(
    expr = "the scheduled prune of the repository {string} ran, warning that it couldn't look at restic's locks"
)]
async fn ran_unseeing(agent: &mut Agent, name: String) {
    the_repository(&name);
    let world = &agent.scheduled_wait;
    let ran = world
        .store
        .get(world.ran())
        .await
        .expect("the log answers")
        .expect("the run is in the log");
    assert_eq!(ran.record.status, OperationStatus::SucceededWithWarnings);
    assert_eq!(
        ran.record.warning_kinds,
        [WarningKind::ResticLocksUnchecked]
    );
}

/// Read by the daemon's own status use case, over the configuration, the
/// operation log and the schedule store the scheduled run used.
#[when("an AI agent reads this machine's status summary")]
async fn reads_status(agent: &mut Agent) {
    let world = &agent.scheduled_wait;
    let config = world.config.load().await.expect("the configuration loads");
    let mut read = ReadStatus::new(
        world.config.clone(),
        world.store.clone(),
        world.skips.clone(),
        world.clock.clone(),
        TimeZone::UTC,
        Arc::new(app::fakes::FakeKeyringPlatform::new(
            domain::secrets::KeyringReach::WhileLoggedIn,
        )),
    );
    if let Some(leases) = &world.leases {
        read = read.with_leases(Arc::clone(leases));
    }
    let status = read.read().await.expect("the summary is read");
    agent.status.was_read(config, status);
}

#[when(expr = "a person prunes the repository {string}, and is refused")]
async fn person_refused(agent: &mut Agent, name: String) {
    the_repository(&name);
    let refused = agent
        .scheduled_wait
        .use_case()
        .assess(
            OperationId::from_uuid(Uuid::from_u128(0xdd)),
            &nas(),
            MaintenanceKind::Prune,
        )
        .await;
    assert!(
        matches!(refused, Err(MaintenanceError::ResticActive)),
        "the person's prune is refused"
    );
}

#[given("the schedule store refuses to keep what scheduled prunes find of restic")]
fn store_refuses_judgments(agent: &mut Agent) {
    agent.scheduled_wait.skips.refuse_restic_judgments();
}

#[then(
    expr = "nothing is kept of what scheduled prunes of the repository {string} found of restic"
)]
async fn no_judgment_kept(agent: &mut Agent, name: String) {
    the_repository(&name);
    let kept = agent
        .scheduled_wait
        .skips
        .restic_judgments(RepositoryKey::Alias(&nas()))
        .await;
    assert_eq!(kept, Ok(Vec::new()));
}

#[then(expr = "live pages are told to read what repositories need attention for again")]
fn attention_announced(agent: &mut Agent) {
    let told = agent
        .scheduled_wait
        .told
        .as_mut()
        .expect("the run came due");
    let mut topics = Vec::new();
    while let Some(Some(event)) = futures::FutureExt::now_or_never(told.next()) {
        if let UiEvent::Changed { topics: changed } = event {
            topics.extend(changed);
        }
    }
    assert!(
        topics.contains(&api::Topic::RepositoryAttention),
        "live pages were told {topics:?}"
    );
}

#[then(
    expr = "the scheduled {word} of the repository {string} is in the operation history, failed with the code {string}"
)]
async fn failed_in_history(agent: &mut Agent, kind: String, name: String, code: String) {
    the_repository(&name);
    let world = &agent.scheduled_wait;
    assert_eq!(world.kind(), kind_named(&kind));
    let record = world
        .store
        .get(scheduled_operation())
        .await
        .expect("the log answers")
        .unwrap_or_else(|| panic!("the run isn't in the log; it ended {:?}", world.outcome))
        .record;
    assert_eq!(record.kind, OperationKind::Prune);
    assert_eq!(record.trigger, Trigger::Schedule);
    assert_eq!(record.repository_alias.as_ref(), Some(&nas()));
    assert_eq!(record.target.repository.as_ref(), Some(&nas_id()));
    match &record.status {
        OperationStatus::Failed { reason } => assert_eq!(reason.code(), code),
        other => panic!("the run ended {other:?}"),
    }
}

#[then(expr = "the repository {string} wasn't pruned")]
fn not_pruned(agent: &mut Agent, name: String) {
    the_repository(&name);
    let ran = agent
        .scheduled_wait
        .engine
        .ran
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    assert!(
        !ran.contains(&ScheduledMaintenance::Prune),
        "the engine ran {ran:?}"
    );
}

#[then(
    expr = "the scheduled prune of the repository {string} was refused, as the data folder was copied"
)]
fn refused_copied(agent: &mut Agent, name: String) {
    the_repository(&name);
    assert!(
        matches!(
            agent.scheduled_wait.outcome,
            Some(Outcome::Refused(MaintenanceError::DataFolderCopied))
        ),
        "{:?}",
        agent.scheduled_wait.outcome
    );
}

#[then(
    expr = "the scheduled prune of the repository {string} was refused, as this machine holds no lease on it"
)]
fn refused_no_lease(agent: &mut Agent, name: String) {
    the_repository(&name);
    assert!(
        matches!(
            agent.scheduled_wait.outcome,
            Some(Outcome::Refused(MaintenanceError::NoLease(_)))
        ),
        "{:?}",
        agent.scheduled_wait.outcome
    );
}

#[given("the schedule store refuses to keep skipped runs")]
fn store_refuses_skips(agent: &mut Agent) {
    agent.scheduled_wait.skips.refuse_skips();
}

#[then(expr = "the skip of the scheduled {word} couldn't be kept, and the store's refusal is told")]
async fn skip_unkept(agent: &mut Agent, kind: String) {
    let world = &agent.scheduled_wait;
    assert_eq!(world.kind(), kind_named(&kind));
    assert!(
        matches!(
            &world.outcome,
            Some(Outcome::Skipped(_, Some(StoreError::Unavailable { .. })))
        ),
        "{:?}",
        world.outcome
    );
    assert_eq!(world.skipped(world.kind()).await, Vec::new());
}

#[when("the daemon comes to wait to restart")]
fn daemon_restarts(agent: &mut Agent) {
    agent
        .scheduled_wait
        .restarting
        .store(true, Ordering::SeqCst);
}

#[given("the operation log stops answering once it stores a row")]
fn log_stalls(agent: &mut Agent) {
    agent
        .scheduled_wait
        .log_stall
        .stalling
        .store(true, Ordering::SeqCst);
}

#[when("the configuration stops answering once it is read")]
fn config_stalls(agent: &mut Agent) {
    agent
        .scheduled_wait
        .config_stall
        .stalling
        .store(true, Ordering::SeqCst);
}

#[then(
    expr = "the scheduled {word} of the repository {string} is held reading the configuration at its turn"
)]
async fn held_reading_config(agent: &mut Agent, kind: String, name: String) {
    the_repository(&name);
    let world = &agent.scheduled_wait;
    assert_eq!(world.kind(), kind_named(&kind));
    world.config_stall.until_stuck().await;
}

/// The configuration answers the read it held, and the run goes on to its
/// end, on another of the runtime's threads.
#[when("the configuration answers again")]
async fn config_answers(agent: &mut Agent) {
    let world = &mut agent.scheduled_wait;
    world.config_stall.resume();
    let run = world.run.take().expect("the run came due");
    let outcome = tokio::time::timeout(IN_TIME, run)
        .await
        .expect("the run ends in time")
        .expect("the run's task ends");
    world.outcome = Some(outcome);
}

/// The daemon's orderly stop: the run's task is dropped where it stands, as
/// freezing it does, then the stop records each run it cut off.
#[when("the daemon stops")]
async fn daemon_stops(agent: &mut Agent) {
    let world = &mut agent.scheduled_wait;
    if let Some(run) = world.run.take() {
        run.abort();
        assert!(
            run.await.is_err_and(|ended| ended.is_cancelled()),
            "the run was still going when the daemon stopped"
        );
    }
    let mut cut_off = world
        .waits
        .cut_off(
            world.clock.now(),
            world.skips.as_ref(),
            world.config.as_ref(),
        )
        .await;
    assert!(cut_off.len() <= 1, "one run was scheduled: {cut_off:?}");
    if let Some((skipped, unrecorded)) = cut_off.pop() {
        world.outcome = Some(Outcome::Skipped(skipped, unrecorded));
    }
}

#[given("the engine stops answering once it is asked to prune")]
fn engine_stalls(agent: &mut Agent) {
    agent
        .scheduled_wait
        .engine
        .prunes
        .stalling
        .store(true, Ordering::SeqCst);
}

#[then(expr = "the scheduled {word} of the repository {string} is held running at its turn")]
async fn held_running(agent: &mut Agent, kind: String, name: String) {
    the_repository(&name);
    let world = &agent.scheduled_wait;
    assert_eq!(world.kind(), kind_named(&kind));
    world.engine.prunes.until_stuck().await;
    assert_eq!(world.status().await, Some(OperationStatus::Running));
}

#[then(
    expr = "the scheduled {word} of the repository {string} is left in the operation log as running, for the next start to end"
)]
async fn left_running(agent: &mut Agent, kind: String, name: String) {
    the_repository(&name);
    let world = &agent.scheduled_wait;
    assert_eq!(world.kind(), kind_named(&kind));
    assert!(world.outcome.is_none(), "{:?}", world.outcome);
    assert_eq!(world.status().await, Some(OperationStatus::Running));
}

#[then("live pages are told its queued row left the operation log")]
fn told_left(agent: &mut Agent) {
    assert_eq!(
        agent.scheduled_wait.told_removed(),
        vec![scheduled_operation().as_uuid().hyphenated().to_string()]
    );
}

#[then("live pages are told of no row leaving the operation log")]
fn told_none_left(agent: &mut Agent) {
    assert_eq!(agent.scheduled_wait.told_removed(), Vec::<String>::new());
}

/// The hub's registry of maintenance owners, on this machine's clock.
struct HubRegistry {
    owners: Arc<RepositoryOwners>,
    agents: Arc<InMemoryAgentRegistry>,
}

impl HubRegistry {
    async fn new(clock: Arc<FakeClock>) -> Self {
        let agents = Arc::new(InMemoryAgentRegistry::new());
        let owners = Arc::new(RepositoryOwners::new(
            agents.clone(),
            Arc::new(InMemoryOwnershipRegistry::new()),
            clock,
            Arc::new(InMemoryDriveFlush::default()),
        ));
        owners.open().await.expect("the registry opens");
        Self { owners, agents }
    }

    /// The machine `laptop` is granted the lease on `nas`.
    async fn laptop_holds(&self, now: Timestamp) {
        let laptop = domain::AgentId::from_uuid(Uuid::from_u128(0x1a));
        self.agents.hold(AgentRecord {
            agent_id: laptop,
            key: PublicKey::from_bytes([1; 32]).expect("a key"),
            hostname: Hostname::parse("laptop").expect("a hostname"),
            status: AgentStatus::Approved { at: now },
            counter: 1,
            last_seen: now,
            zone: None,
            version: None,
        });
        self.owners
            .grant(
                laptop,
                &RepositoryReports::new([RepositoryReport {
                    repository: nas_id(),
                    request: Maintenance::Local,
                    holds_other_agents_snapshots: false,
                    floor: None,
                }]),
                &[],
            )
            .await
            .expect("the registry answers");
    }
}

/// When a backup reached its engine, and the latest deadline its worker was
/// told.
type WorkerTold = Arc<Mutex<Option<(Timestamp, Option<Timestamp>)>>>;

/// The engine of the scenario's backups: each plays as a fake job of an
/// hour a step, as many as its first source names, with the budget the
/// backup was given, as the worker's watchdog counts it. It
/// reads the index `index_read_after` its turn, and keeps when the backup
/// reached it and the latest deadline it was told in `told`; like a worker
/// that doesn't take that deadline, it plays on to its budget alone.
struct PlaysBackups {
    engine: SimulatedEngine,
    clock: Arc<FakeClock>,
    index_read_after: SignedDuration,
    told: WorkerTold,
}

#[async_trait]
impl Engine for PlaysBackups {
    async fn run(&self, op: OperationId, job: Job) -> Result<RunningJob, EngineError> {
        let Job::Backup(backup) = job else {
            return self.engine.run(op, job).await;
        };
        *self.told.lock().unwrap_or_else(PoisonError::into_inner) =
            Some((self.clock.now(), backup.latest_deadline));
        if self.index_read_after > SignedDuration::ZERO {
            self.clock.sleep(self.index_read_after).await;
        }
        let steps = backup
            .sources
            .first()
            .and_then(|source| source.strip_prefix("/home/demo/"))
            .and_then(|hours| hours.strip_suffix('h'))
            .and_then(|hours| hours.parse().ok())
            .expect("the scenario's backup names its hours");
        self.engine
            .run(
                op,
                Job::Fake(FakeJob {
                    steps,
                    step_delay: std::time::Duration::from_secs(3600),
                    warnings: Vec::new(),
                    end: FakeEnd::Succeed,
                    deadline_budget: Some(backup.deadline_budget),
                }),
            )
            .await
    }
}
