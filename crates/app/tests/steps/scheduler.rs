//! Steps for `features/execution/scheduler.feature`, `overlap.feature`,
//! `retry.feature`, `owed_run.feature` and `scheduled_outcome.feature`: the
//! scheduler's loop, run as `serve` runs it, on a manual fake clock the
//! steps move from one of its sleeps to the next, with the in-memory
//! configuration, schedule and operation stores, a scripted power supply and
//! network, the agent's one queue of backups, and in place of the backups a
//! recording of the runs it starts, each of which takes its turn in the
//! queue, is saved in the operation log as it starts, then takes as long as
//! the scenario says, and ends as it says, announced on a bus the scenario's
//! notification rules hear. An update stops the agent as the daemon's
//! orderly stop does, a crash writes nothing, and the agent starts again as
//! the daemon does: it recovers the log, then takes up what is queued.

use std::collections::{BTreeMap, VecDeque};
use std::pin::pin;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use api::UiEvent;
use app::announce::end_of;
use app::fakes::{
    FakeClock, FakeNetwork, FakeNetworkLink, FakePower, InMemoryConfigStore,
    InMemoryOperationStore, InMemoryScheduleStore, SeededRandom, next_owed_id,
};
use app::maintenance::DueMaintenance;
use app::notifications::Notify;
use app::ports::{
    Clock, ConfigStore, EventBus, EventSubscription, OperationStore, Owing, PendingRetry,
    PlannedMaintenance, PlannedRun, ScheduleStore,
};
use app::queue::{MaintenanceQueue, Place, RunQueue};
use app::recovery::RecoverOperations;
use app::retry::{RunEnd, RunEndSender, RunEnds, RunOutcome, run_ends};
use app::schedule::{PlanRuns, ScheduleReport, Scheduler};
use app::secrets::UnlockWait;
use async_trait::async_trait;
use cucumber::{given, then, when};
use domain::execution::conditions::{PowerSource, UnmetCondition};
use domain::execution::queue::{Overlapping, RunWaiting};
use domain::execution::retry::{NoRetry, RetryScheduled};
use domain::execution::skipped::{ScheduledRun, SkipReason, SkippedRun};
use domain::execution::{
    FailureReason, Operation, OperationKind, Target, Trigger, Warning, WarningKind,
};
use domain::planning::{
    AgentConfig, AgentSettings, Concurrency, CronExpression, DataRead, Hooks, LocationRule,
    Maintenance, NetworkKind, Overlap, Plan, RepositoryConfig, RepositorySettings, RetryPolicy,
    Schedule, ScheduleZone, ScheduledCheck, ScheduledMaintenance, ScheduledPrune, Source,
};
use domain::secrets::{FileRead, SecretRef};
use domain::{
    OperationId, PlanId, RepositoryAlias, RepositoryId, SignedDuration, TimeZone, Timestamp,
};
use futures::FutureExt;
use futures::channel::oneshot;
use futures::future::{BoxFuture, Either, select};

use super::Agent;

/// More turns of the loop than any scenario's stretch of time takes: a loop
/// that spins without sleeping fails instead of hanging.
const MOST_TURNS: u32 = 100_000;

/// What the scheduler and the runs announced, in order, each told to the
/// scenario's notification rules as it is published, once the agent starts.
#[derive(Default)]
pub struct RecordingEvents {
    published: Mutex<Vec<UiEvent>>,
    notify: Mutex<Option<Arc<Notify>>>,
}

impl RecordingEvents {
    pub(super) fn published(&self) -> Vec<UiEvent> {
        self.published
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Tells `notify` of each piece of news published from now on.
    fn heard_by(&self, notify: Notify) {
        *self.notify.lock().unwrap_or_else(PoisonError::into_inner) = Some(Arc::new(notify));
    }

    /// What tells the scenario's notification rules, once the agent starts.
    fn notify(&self) -> Option<Arc<Notify>> {
        self.notify
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

#[async_trait]
impl EventBus for RecordingEvents {
    async fn publish(&self, event: UiEvent) {
        self.published
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(event.clone());
        let notify = self
            .notify
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        if let Some(notify) = notify {
            notify.tell(event).await;
        }
    }

    async fn subscribe_from(&self, _after: Option<api::EventCursor>) -> EventSubscription {
        EventSubscription {
            resync: None,
            stream: Box::pin(futures::stream::empty()),
        }
    }

    async fn subscribe(&self) -> futures::stream::BoxStream<'static, UiEvent> {
        Box::pin(futures::stream::empty())
    }
}

/// A run the scheduler started.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Started {
    pub plan: PlanId,
    pub trigger: Trigger,
    pub at: Timestamp,
}

/// What the scheduler and the queue asked of the backups: the runs they
/// started, the queued operations they ran again, and what they said. A run
/// started is recorded when its turn comes, saved in the log as running,
/// and holds its place for as long as the scenario says a run of its plan
/// takes; its end is saved and announced, then said to the scheduler.
pub struct RecordingRuns {
    clock: Arc<dyn Clock>,
    started: Arc<Mutex<Vec<Started>>>,
    resumed: Mutex<Vec<Operation>>,
    reports: Mutex<Vec<ScheduleReport>>,
    /// How long a run of each plan takes; one not listed ends at once.
    takes: Arc<Mutex<BTreeMap<PlanId, SignedDuration>>>,
    /// How the runs of each plan end, in order, and how every run after
    /// them ends; a plan not listed succeeds.
    outcomes: Arc<Mutex<BTreeMap<PlanId, Outcomes>>>,
    /// The operation log the runs are saved in.
    store: Arc<InMemoryOperationStore>,
    /// Where the runs announce how they ended.
    events: Arc<RecordingEvents>,
    /// Where each run says how it ended, as the daemon's runs do.
    ends: RunEndSender,
    /// What the scheduler reads the ends from, until it serves.
    to_read: Mutex<Option<RunEnds>>,
    /// The runs not ended yet, which the steps poll beside the loop.
    going: Mutex<Vec<BoxFuture<'static, ()>>>,
    /// What cancels each run a person started, while it waits for its
    /// turn, the last started last.
    by_hand: Mutex<Vec<oneshot::Sender<()>>>,
    /// The scheduled maintenance runs started, in order (decision 184).
    maintained: Arc<Mutex<Vec<Maintained>>>,
    /// The same runs as the scheduler handed them over: when each was due,
    /// and how long it may wait.
    due: Arc<Mutex<Vec<DueMaintenance>>>,
    /// How many operations the runs made, which numbers the next: one
    /// count for the runs the scheduler queued and those a person started,
    /// so their IDs follow the order they were made in, as the daemon's
    /// UUIDv7s do.
    made: Arc<AtomicU64>,
    /// Whether the keyring that holds the repository's password is locked:
    /// a run with a wait for it parks, as the daemon's does (#1221).
    keyring_locked: Arc<AtomicBool>,
    /// Each run's operation, by its ID, and the number of its start.
    numbers: Arc<Mutex<BTreeMap<OperationId, usize>>>,
}

/// A scheduled maintenance run the scheduler started.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Maintained {
    pub repository: RepositoryAlias,
    pub kind: ScheduledMaintenance,
    pub trigger: Trigger,
    pub at: Timestamp,
}

/// How a plan's runs end: the listed ones in order, then every other one
/// as `rest`.
struct Outcomes {
    listed: VecDeque<Ending>,
    rest: Ending,
}

/// How a run ends, as its operation records it.
#[derive(Clone)]
enum Ending {
    Succeeded,
    /// It succeeded with a warning.
    Warned,
    Failed(FailureReason),
    Canceled,
}

impl Ending {
    /// A failure as the engine reports one.
    fn failed() -> Self {
        Self::Failed(FailureReason::EngineFailed {
            detail: "the backup failed".to_owned(),
        })
    }

    /// How the scheduler hears of it.
    fn outcome(&self) -> RunOutcome {
        match self {
            Self::Succeeded | Self::Warned => RunOutcome::Succeeded,
            Self::Failed(_) => RunOutcome::Failed,
            Self::Canceled => RunOutcome::Canceled,
        }
    }

    /// Ends `operation`, running, at `at`.
    fn end(&self, operation: &mut Operation, at: Timestamp) {
        let ended = match self {
            Self::Succeeded => operation.succeed(at),
            Self::Warned => operation
                .record_warning(Warning {
                    kind: WarningKind::SourceUnreadable,
                    item: Some("/home/demo/locked".to_owned()),
                    during: "backup".to_owned(),
                    detail: "permission denied".to_owned(),
                })
                .and_then(|()| operation.succeed(at)),
            Self::Failed(reason) => operation.fail(reason.clone(), at),
            Self::Canceled => operation.cancel(at),
        };
        ended.expect("a running run ends");
    }
}

impl RecordingRuns {
    pub fn new(clock: Arc<dyn Clock>) -> Self {
        Self::logging(clock, Arc::default(), Arc::default())
    }

    /// Runs saved in `store` and announced on `events`.
    fn logging(
        clock: Arc<dyn Clock>,
        store: Arc<InMemoryOperationStore>,
        events: Arc<RecordingEvents>,
    ) -> Self {
        let (ends, to_read) = run_ends();
        Self {
            clock,
            started: Arc::default(),
            resumed: Mutex::default(),
            reports: Mutex::default(),
            takes: Arc::default(),
            outcomes: Arc::default(),
            store,
            events,
            ends,
            to_read: Mutex::new(Some(to_read)),
            going: Mutex::default(),
            by_hand: Mutex::default(),
            maintained: Arc::default(),
            due: Arc::default(),
            made: Arc::default(),
            keyring_locked: Arc::default(),
            numbers: Arc::default(),
        }
    }

    /// The runs of the agent started again on `clock`: what was started,
    /// how long runs take and how the ones not ended yet end carry over;
    /// the runs going are gone.
    fn restarted(&self, clock: Arc<dyn Clock>) -> Self {
        Self {
            started: Arc::clone(&self.started),
            takes: Arc::clone(&self.takes),
            outcomes: Arc::clone(&self.outcomes),
            maintained: Arc::clone(&self.maintained),
            due: Arc::clone(&self.due),
            made: Arc::clone(&self.made),
            keyring_locked: Arc::clone(&self.keyring_locked),
            numbers: Arc::clone(&self.numbers),
            ..Self::logging(clock, Arc::clone(&self.store), Arc::clone(&self.events))
        }
    }

    /// Drops every run going, as a stop or a crash does.
    fn drop_going(&self) {
        self.going
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
    }

    /// The ends the scheduler reads; there is one reader.
    fn ends(&self) -> RunEnds {
        self.to_read
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
            .expect("one scheduler reads the ends")
    }

    fn end_as(&self, plan: PlanId, listed: Vec<Ending>, rest: Ending) {
        self.outcomes
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(
                plan,
                Outcomes {
                    listed: listed.into(),
                    rest,
                },
            );
    }

    pub fn started(&self) -> Vec<Started> {
        self.started
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    pub fn due(&self) -> Vec<DueMaintenance> {
        self.due
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    pub fn maintained(&self) -> Vec<Maintained> {
        self.maintained
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// The run, in [`Self::started`], whose operation is `operation`.
    pub fn run_of(&self, operation: &str) -> Option<Started> {
        let number = *self
            .numbers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&OperationId::parse(operation)?)?;
        self.started().get(number.checked_sub(1)?).cloned()
    }

    pub fn resumed(&self) -> Vec<Operation> {
        self.resumed
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    pub fn reports(&self) -> Vec<ScheduleReport> {
        self.reports
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn takes(&self, plan: PlanId, how_long: SignedDuration) {
        self.takes
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(plan, how_long);
    }

    /// Starts a run of `plan` as a person does, in `place`: they may cancel
    /// it while it waits for its turn ([`Self::cancel_by_hand`]).
    fn start_by_hand(&self, plan: &PlanId, place: Place) {
        let (cancel, canceled) = oneshot::channel();
        self.by_hand
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(cancel);
        self.run(plan, Trigger::Manual, place, Some(canceled), None);
    }

    /// Cancels the run a person started last, which waits for its turn.
    fn cancel_by_hand(&self) {
        let cancel = self
            .by_hand
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .pop()
            .expect("a person started a run");
        cancel
            .send(())
            .expect("the run a person started waits for its turn");
    }

    /// Runs `plan` in `place`, once its turn comes, as long as the scenario
    /// says, and says how it ended; or, canceled through `cancel` before
    /// its turn, gives up its place and says it was canceled. The run is
    /// `resumed`, a queued operation taken up again, or a new one.
    fn run(
        &self,
        plan: &PlanId,
        trigger: Trigger,
        mut place: Place,
        cancel: Option<oneshot::Receiver<()>>,
        resumed: Option<Operation>,
    ) {
        let clock = Arc::clone(&self.clock);
        let started = Arc::clone(&self.started);
        let numbers = Arc::clone(&self.numbers);
        let made = Arc::clone(&self.made);
        let outcomes = Arc::clone(&self.outcomes);
        let store = Arc::clone(&self.store);
        let events = Arc::clone(&self.events);
        let ends = self.ends.clone();
        let plan = plan.clone();
        let how_long = self
            .takes
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&plan)
            .copied()
            .unwrap_or(SignedDuration::ZERO);
        let run = async move {
            let canceled = match cancel {
                None => {
                    place.turn().await;
                    false
                }
                Some(cancel) => match select(pin!(place.turn()), cancel).await {
                    Either::Left(((), _)) => false,
                    Either::Right((Ok(()), _)) => true,
                    // Nobody can cancel it any more: it waits for its turn.
                    Either::Right((Err(_), turn)) => {
                        turn.await;
                        false
                    }
                },
            };
            if canceled {
                // It never started: it leaves the queue and says it was
                // canceled, as a run of the daemon's canceled while it
                // waits does.
                drop(place);
                ends.send(RunEnd {
                    operation: OperationId::from_uuid(uuid::Uuid::from_u128(u128::MAX)),
                    plan,
                    trigger: trigger.clone(),
                    outcome: RunOutcome::Canceled,
                });
                return;
            }
            let number = {
                let mut started = started.lock().unwrap_or_else(PoisonError::into_inner);
                started.push(Started {
                    plan: plan.clone(),
                    trigger: trigger.clone(),
                    at: clock.now(),
                });
                started.len()
            };
            let mut operation = resumed.unwrap_or_else(|| {
                Operation::queue(
                    next_operation(&made),
                    OperationKind::Backup,
                    trigger.clone(),
                    Target {
                        plan: Some(plan.clone()),
                        repository: Some(demo_repository_id()),
                    },
                    clock.now(),
                )
            });
            numbers
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .insert(operation.id(), number);
            operation.start(clock.now()).expect("a queued run starts");
            store
                .save(&operation, None)
                .await
                .expect("the log takes the start");
            if how_long > SignedDuration::ZERO {
                clock.sleep(how_long).await;
            }
            let ending = outcomes
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .get_mut(&plan)
                .map_or(Ending::Succeeded, |outcomes| {
                    outcomes
                        .listed
                        .pop_front()
                        .unwrap_or_else(|| outcomes.rest.clone())
                });
            ending.end(&mut operation, clock.now());
            store
                .save(&operation, None)
                .await
                .expect("the log takes the end");
            // The place goes before the run says how it ended, as a run of
            // the daemon's gives it up before it returns; its end is
            // announced before the scheduler hears it, as the daemon's is.
            drop(place);
            if let Some(end) = end_of(&operation) {
                events.publish(end).await;
            }
            ends.send(RunEnd {
                operation: operation.id(),
                plan,
                trigger: trigger.clone(),
                outcome: ending.outcome(),
            });
        };
        self.going
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(run.boxed());
    }

    /// Polls every run not ended yet, again while one ends: a run that ends
    /// gives the next its turn. Says whether a run ended.
    fn poll_going(&self, context: &mut std::task::Context<'_>) -> bool {
        let mut any = false;
        loop {
            let mut going =
                std::mem::take(&mut *self.going.lock().unwrap_or_else(PoisonError::into_inner));
            let before = going.len();
            going.retain_mut(|run| run.poll_unpin(context).is_pending());
            let ended = going.len() < before;
            self.going
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .append(&mut going);
            if !ended {
                return any;
            }
            any = true;
        }
    }
}

/// The ID of the next operation the runs make, counted by `made`: above
/// 2^64, past the IDs the scenarios give the operations they put in the
/// log, and increasing in the order they are made, as the daemon's UUIDv7s
/// are.
fn next_operation(made: &AtomicU64) -> OperationId {
    let number = made.fetch_add(1, Ordering::Relaxed);
    OperationId::from_uuid(uuid::Uuid::from_u128((1_u128 << 64) | u128::from(number)))
}

#[async_trait]
impl PlanRuns for RecordingRuns {
    async fn start(
        &self,
        plan: &PlanId,
        trigger: Trigger,
        place: Place,
        unlock: Option<UnlockWait>,
    ) {
        // The run is saved queued before `start` returns, as the daemon's
        // `PlanRunner::run_built` saves it: a pass that starts a run sees
        // it in the log at once. A run parked for a locked keyring is too,
        // as the daemon's `start` records it (#1221).
        let operation = Operation::queue(
            next_operation(&self.made),
            OperationKind::Backup,
            trigger.clone(),
            Target {
                plan: Some(plan.clone()),
                repository: Some(demo_repository_id()),
            },
            self.clock.now(),
        );
        self.store
            .save(&operation, None)
            .await
            .expect("the log takes the queued run");
        if unlock.is_some() && self.keyring_locked.load(Ordering::SeqCst) {
            // It waits for the keyring with no place, queued in the log; the
            // keyring stays locked for as long as the scenario runs.
            drop(place);
            return;
        }
        self.run(plan, trigger, place, None, Some(operation));
    }

    async fn resume(&self, operation: Operation, _unlock: Option<UnlockWait>) {
        self.resumed
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(operation);
    }

    async fn start_scheduled_maintenance(&self, due: DueMaintenance) {
        self.maintained
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(Maintained {
                repository: due.repository.clone(),
                kind: due.kind,
                trigger: due.trigger.clone(),
                at: self.clock.now(),
            });
        self.due
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(due);
    }

    fn report(&self, report: ScheduleReport) {
        self.reports
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(report);
    }
}

pub struct SchedulerWorld {
    clock: Arc<FakeClock>,
    zone: TimeZone,
    config: Arc<InMemoryConfigStore>,
    schedules: Arc<InMemoryScheduleStore>,
    /// The operation log, which outlasts a stop and a crash.
    store: Arc<InMemoryOperationStore>,
    power: Arc<FakePower>,
    network: Arc<FakeNetwork>,
    /// The machine's network link, which the steps about the network the
    /// machine is on set for this world and the locations' alike.
    link: Arc<FakeNetworkLink>,
    runs: Arc<RecordingRuns>,
    /// The queue the scheduler's runs and a person's take their turns in.
    queue: Arc<RunQueue>,
    /// What the scheduler and the runs announced.
    events: Arc<RecordingEvents>,
    /// The agent's concurrency limit.
    concurrency: Concurrency,
    /// How each start by hand went, oldest first: refused, or `None` once
    /// it took its place.
    by_hand: Vec<(PlanId, Option<RunWaiting>)>,
    plans: Vec<Plan>,
    /// The rule of the repository's one location, if any.
    rule: Option<LocationRule>,
    /// Who maintains the repository.
    maintenance: Maintenance,
    /// The repository's scheduled check, if any (decision 184).
    check: Option<ScheduledCheck>,
    /// The repository's scheduled prune, if any (decision 184).
    prune: Option<ScheduledPrune>,
    /// The scheduler's loop, once the agent serves.
    serving: Option<BoxFuture<'static, ()>>,
    /// When the machine last woke.
    woke_at: Option<Timestamp>,
    /// When the network comes back; `None` when nothing brings it back.
    network_back_at: Option<Timestamp>,
}

impl Default for SchedulerWorld {
    fn default() -> Self {
        let clock = Arc::new(FakeClock::new(time("2026-06-10 00:00+00:00")));
        let store = Arc::new(InMemoryOperationStore::new());
        let events = Arc::new(RecordingEvents::default());
        Self {
            runs: Arc::new(RecordingRuns::logging(
                clock.clone(),
                store.clone(),
                events.clone(),
            )),
            queue: Arc::new(RunQueue::new()),
            concurrency: Concurrency::default(),
            clock,
            zone: TimeZone::UTC,
            config: Arc::new(InMemoryConfigStore::new()),
            schedules: Arc::new(InMemoryScheduleStore::new()),
            store,
            power: Arc::new(FakePower::new()),
            network: Arc::new(FakeNetwork::new()),
            link: Arc::new(FakeNetworkLink::new()),
            plans: Vec::new(),
            rule: None,
            maintenance: Maintenance::default(),
            check: None,
            prune: None,
            serving: None,
            events,
            woke_at: None,
            network_back_at: None,
            by_hand: Vec::new(),
        }
    }
}

impl SchedulerWorld {
    /// The machine's network link.
    pub(super) fn link(&self) -> &FakeNetworkLink {
        &self.link
    }

    /// The machine's power supply, which the steps about what powers the
    /// machine set for this world and the conditions' alike.
    pub(super) fn power(&self) -> &FakePower {
        &self.power
    }

    /// The configuration the scheduler reads.
    pub(super) fn config(&self) -> Arc<InMemoryConfigStore> {
        self.config.clone()
    }

    fn plan(&mut self, name: &str) -> &mut Plan {
        let id = plan_id(name);
        self.plans
            .iter_mut()
            .find(|plan| plan.id == id)
            .unwrap_or_else(|| panic!("the scenario has no plan {name}"))
    }

    fn schedule(&mut self, name: &str) -> &mut Schedule {
        self.plan(name)
            .schedule
            .as_mut()
            .unwrap_or_else(|| panic!("the plan {name} has a schedule"))
    }

    /// Saves the plans as the configuration the scheduler reads.
    pub(super) async fn save(&self) {
        let mut repository = demo_repository();
        repository.locations.first_when = self.rule.clone();
        repository.maintenance = self.maintenance;
        repository.schedules.check = self.check.clone();
        repository.schedules.prune = self.prune.clone();
        let config = config_holding(self.concurrency, repository, self.plans.clone());
        self.config.save(&config).await.expect("the config saves");
    }

    /// Runs the scheduler, moving the clock from one of its sleeps to the
    /// next, until the clock reads `until`.
    fn serve_until(&mut self, until: Timestamp) {
        let serving = self.serving.get_or_insert_with(|| {
            let scheduler = Scheduler {
                clock: self.clock.clone(),
                random: Arc::new(SeededRandom::new(7)),
                schedules: self.schedules.clone(),
                config: self.config.clone(),
                power: self.power.clone(),
                network: self.network.clone(),
                link: self.link.clone(),
                runs: self.runs.clone(),
                queue: self.queue.clone(),
                maintenance: Arc::new(MaintenanceQueue::new()),
                zone: self.zone.clone(),
                ends: self.runs.ends(),
                events: self.events.clone(),
                // The scenarios' changes are read at the next wake check.
                changes: app::schedule::config_changes().1,
                operations: self.store.clone(),
                pulse: Arc::new(app::pulse::Pulse::new(self.clock.clone())),
                // Told by the scenario's notification rules, once the agent
                // starts.
                overdue: self.events.notify().map(|notify| {
                    Arc::new(app::overdue::TellOverdue::new(
                        app::status::ReadStatus::new(
                            self.config.clone(),
                            self.store.clone(),
                            self.schedules.clone(),
                            self.clock.clone(),
                            self.zone.clone(),
                            Arc::new(app::fakes::FakeKeyringPlatform::new(
                                domain::secrets::KeyringReach::WhileLoggedIn,
                            )),
                        ),
                        self.config.clone(),
                        self.schedules.clone(),
                        notify,
                        self.clock.clone(),
                    ))
                }),
            };
            async move { scheduler.run().await }.boxed()
        });
        let mut context = std::task::Context::from_waker(std::task::Waker::noop());
        for _ in 0..MOST_TURNS {
            let now = self.clock.now();
            if self.network_back_at.is_some_and(|back| back <= now) {
                self.network.set(Ok(true));
            }
            // Until nothing more happens at this moment: a run that ends
            // says so, and the loop hears it before time moves on.
            let mut ended = true;
            while ended {
                self.runs.poll_going(&mut context);
                assert!(
                    serving.poll_unpin(&mut context).is_pending(),
                    "the scheduler's loop ended"
                );
                ended = self.runs.poll_going(&mut context);
            }
            if now >= until {
                return;
            }
            let mut step = now.duration_until(until);
            if let Some(next) = self.clock.until_next_sleeper() {
                step = step.min(next);
            }
            if let Some(back) = self.network_back_at.filter(|back| *back > now) {
                step = step.min(now.duration_until(back));
            }
            self.clock.advance(step.max(SignedDuration::ZERO));
        }
        panic!("the scheduler's loop turned {MOST_TURNS} times before {until}");
    }

    /// When the scheduled check of `repository` is planned next.
    async fn check_planned(&self, repository: &str) -> Option<Timestamp> {
        let repository = RepositoryAlias::parse(repository).expect("an alias");
        self.schedules
            .planned_maintenance()
            .await
            .expect("the schedule store answers")
            .into_iter()
            .find(|run| run.repository == repository && run.kind == ScheduledMaintenance::Check)
            .map(|run| run.at)
    }

    /// The scheduled checks of `repository` started.
    fn checked(&self, repository: &str) -> Vec<Maintained> {
        let repository = RepositoryAlias::parse(repository).expect("an alias");
        self.runs
            .maintained()
            .into_iter()
            .filter(|run| run.repository == repository && run.kind == ScheduledMaintenance::Check)
            .collect()
    }

    async fn planned(&self, name: &str) -> Option<Timestamp> {
        let plan = plan_id(name);
        self.schedules
            .planned_runs()
            .await
            .expect("the schedule store answers")
            .into_iter()
            .find(|run| run.plan == plan)
            .map(|run| run.at)
    }

    fn started(&self, name: &str) -> Vec<Started> {
        let plan = plan_id(name);
        self.runs
            .started()
            .into_iter()
            .filter(|run| run.plan == plan)
            .collect()
    }

    /// Stops the scheduler's loop and every run going, writing nothing, as
    /// the process ending does.
    fn halt(&mut self) {
        self.serving = None;
        self.runs.drop_going();
    }

    /// Starts the agent again at `at`, as the daemon starts: it recovers
    /// the log, ending what a crash left running, then takes up what is
    /// queued, each queued backup bound by its plan's next planned run.
    async fn start_again(&mut self, at: Timestamp) {
        self.clock = Arc::new(FakeClock::new(at));
        self.runs = Arc::new(self.runs.restarted(self.clock.clone()));
        self.queue = Arc::new(RunQueue::new());
        self.woke_at = None;
        let recovery = RecoverOperations::new(self.store.clone()).with_events(self.events.clone());
        let recovered = recovery
            .recover(at, &next_owed_id)
            .await
            .expect("the log recovers");
        let config = self.config.load().await.expect("the configuration loads");
        let clock: Arc<dyn Clock> = self.clock.clone();
        let unlock_of = self
            .schedules
            .planned_runs()
            .await
            .expect("the schedule store answers")
            .into_iter()
            .map(|run| (run.plan, UnlockWait::new(clock.clone(), run.at)))
            .collect();
        recovery
            .resume(
                recovered.queued,
                Some(&config),
                &unlock_of,
                self.runs.as_ref(),
                at,
            )
            .await;
        for operation in self.runs.resumed() {
            let plan = operation
                .target()
                .plan
                .clone()
                .expect("a queued backup of a plan");
            let place = self.queue.push(&plan, self.concurrency);
            let trigger = operation.trigger().clone();
            self.runs.run(&plan, trigger, place, None, Some(operation));
        }
    }
}

/// A time as the scenario writes it: `2026-06-10 03:00+02:00`.
fn time(text: &str) -> Timestamp {
    text.parse()
        .unwrap_or_else(|error| panic!("{text:?} is a time with its offset: {error}"))
}

pub(super) fn plan_id(name: &str) -> PlanId {
    PlanId::parse(name).expect("the scenario's plan ID is valid")
}

fn alias() -> RepositoryAlias {
    RepositoryAlias::parse("nas").expect("an alias")
}

/// The ID of the demo repository, which each run of the fake backs up to,
/// so a queued run of a plan on it is still the plan's (#1711).
fn demo_repository_id() -> RepositoryId {
    RepositoryId::parse(&"de".repeat(32)).expect("a repository ID")
}

pub(super) fn demo_repository() -> RepositoryConfig {
    RepositoryConfig {
        locations: Default::default(),
        id: Some(demo_repository_id()),
        settings: RepositorySettings {
            repository: "/srv/demo-repo".to_owned(),
            repo_hot: None,
            password: SecretRef::File {
                path: "/srv/demo-password".to_owned(),
                read: FileRead::FirstLine,
            },
            options: BTreeMap::new(),
            options_hot: BTreeMap::new(),
            options_cold: BTreeMap::new(),
        },
        maintenance: Default::default(),
        group_by: Default::default(),
        hooks: Hooks::default(),
        schedules: Default::default(),
    }
}

/// A valid configuration holding `plans`, each on the demo repository, for
/// an agent that runs at most `concurrency` backups at once.
fn config_holding(
    concurrency: Concurrency,
    repository: RepositoryConfig,
    plans: Vec<Plan>,
) -> AgentConfig {
    AgentConfig::new(
        AgentSettings {
            concurrency,
            ..AgentSettings::default()
        },
        Hooks::default(),
        BTreeMap::from([(alias(), repository)]),
        plans,
    )
    .expect("the scenario's configuration is valid")
}

/// A configuration with a plan, unscheduled, for each of `plans`: a plan's
/// name and the alias of the repository it backs up to. Each repository has
/// the ID `id` gives its alias.
pub fn config_with_plans(plans: &[(&str, &str)], id: fn(&str) -> RepositoryId) -> AgentConfig {
    let mut repositories = BTreeMap::new();
    let mut listed: Vec<Plan> = Vec::new();
    for (name, on) in plans {
        let repository = RepositoryAlias::parse(on).expect("the scenario's alias is valid");
        repositories.insert(
            repository.clone(),
            RepositoryConfig {
                locations: Default::default(),
                id: Some(id(on)),
                ..demo_repository()
            },
        );
        if listed.iter().all(|plan| plan.id != plan_id(name)) {
            listed.push(plan_on(name, repository));
        }
    }
    AgentConfig::new(
        AgentSettings::default(),
        Hooks::default(),
        repositories,
        listed,
    )
    .expect("the scenario's configuration is valid")
}

pub(super) fn plan_named(name: &str) -> Plan {
    plan_on(name, alias())
}

pub(super) fn plan_on(name: &str, repository: RepositoryAlias) -> Plan {
    Plan::new(
        plan_id(name),
        repository,
        vec![Source::parse(&format!("/home/demo/{name}")).expect("a source")],
    )
}

fn schedule_zone(name: &str) -> ScheduleZone {
    let zone =
        TimeZone::get(name).unwrap_or_else(|error| panic!("{name:?} is a time zone: {error}"));
    ScheduleZone::new(name, zone).expect("the scenario's time zone has a name")
}

#[given(expr = "the machine's time zone is {string}")]
fn machine_zone(agent: &mut Agent, name: String) {
    agent.scheduler.zone =
        TimeZone::get(&name).unwrap_or_else(|error| panic!("{name:?} is a time zone: {error}"));
}

#[given(expr = "the agent starts at {string}")]
async fn starts_at(agent: &mut Agent, text: String) {
    let notify = agent
        .notifications
        .notify_over(agent.scheduler.store.clone())
        .await;
    let world = &mut agent.scheduler;
    world.events.heard_by(notify);
    world.clock = Arc::new(FakeClock::new(time(&text)));
    world.runs = Arc::new(RecordingRuns::logging(
        world.clock.clone(),
        world.store.clone(),
        world.events.clone(),
    ));
}

#[given(expr = "the plan {string} is scheduled {string}")]
async fn scheduled(agent: &mut Agent, name: String, cron: String) {
    let cron = CronExpression::parse(&cron).expect("a cron expression");
    let mut plan = plan_named(&name);
    plan.schedule = Some(Schedule::new(cron));
    agent.scheduler.plans.push(plan);
    agent.scheduler.save().await;
}

#[given(expr = "the plan {string} doesn't make up for runs it missed")]
async fn no_catch_up(agent: &mut Agent, name: String) {
    let schedule = agent.scheduler.schedule(&name);
    *schedule = schedule.clone().with_catch_up(false);
    agent.scheduler.save().await;
}

#[given(expr = "the plan {string} runs only on AC power")]
async fn on_ac_only(agent: &mut Agent, name: String) {
    let schedule = agent.scheduler.schedule(&name);
    *schedule = schedule.clone().with_on_ac_power(true);
    agent.scheduler.save().await;
}

#[given(expr = "the plan {string} reads its schedule in the time zone {string}")]
#[when(expr = "the plan {string} reads its schedule in the time zone {string}")]
async fn plan_zone(agent: &mut Agent, name: String, zone: String) {
    let schedule = agent.scheduler.schedule(&name);
    *schedule = schedule.clone().with_zone(schedule_zone(&zone));
    agent.scheduler.save().await;
}

#[given("the machine runs on battery")]
fn on_battery(agent: &mut Agent) {
    agent.scheduler.power.set(Ok(PowerSource::Battery));
}

#[given(expr = "the plan {string} queues a run that comes due while its last run is going")]
#[when(expr = "the plan {string} queues a run that comes due while its last run is going")]
async fn queues_overlapping(agent: &mut Agent, name: String) {
    agent.scheduler.plan(&name).overlap = Overlap::Queue;
    agent.scheduler.save().await;
}

#[given("the keyring that holds the repository's password is locked")]
fn keyring_locked(agent: &mut Agent) {
    agent
        .scheduler
        .runs
        .keyring_locked
        .store(true, Ordering::SeqCst);
}

#[given(expr = "a run of the plan {string} takes {int} minutes")]
fn run_takes(agent: &mut Agent, name: String, minutes: i64) {
    agent
        .scheduler
        .runs
        .takes(plan_id(&name), SignedDuration::from_mins(minutes));
}

#[given(expr = "the agent runs at most {int} backup(s) at once")]
#[when(expr = "the agent runs at most {int} backup(s) at once")]
async fn at_most(agent: &mut Agent, limit: i64) {
    agent.scheduler.concurrency = Concurrency::new(limit).expect("the scenario's limit is valid");
    agent.scheduler.save().await;
}

#[given(expr = "the next run of the plan {string} was planned for {string}")]
async fn planned_for(agent: &mut Agent, name: String, text: String) {
    agent
        .scheduler
        .schedules
        .plan_run(&PlannedRun {
            plan: plan_id(&name),
            at: time(&text),
            since: time(&text),
        })
        .await
        .expect("the schedule store keeps the run");
}

#[when(expr = "the agent serves until {string}")]
fn serves_until(agent: &mut Agent, text: String) {
    agent.scheduler.serve_until(time(&text));
}

#[when("the network goes down")]
fn network_down(agent: &mut Agent) {
    agent.scheduler.network.set(Ok(false));
}

#[when(expr = "the machine sleeps until {string}")]
fn sleeps_until(agent: &mut Agent, text: String) {
    let world = &mut agent.scheduler;
    let woke = time(&text);
    world.clock.suspend(world.clock.now().duration_until(woke));
    world.woke_at = Some(woke);
}

#[when(expr = "the network comes back {int} seconds after the machine wakes")]
fn network_back(agent: &mut Agent, seconds: i64) {
    let world = &mut agent.scheduler;
    let woke = world.woke_at.expect("the machine slept");
    world.network_back_at = Some(
        woke.checked_add(SignedDuration::from_secs(seconds))
            .expect("a time in range"),
    );
}

#[when(expr = "the schedule of the plan {string} is removed")]
async fn schedule_removed(agent: &mut Agent, name: String) {
    agent.scheduler.plan(&name).schedule = None;
    agent.scheduler.save().await;
}

#[then(regex = r#"^the agent's status says the plan "([^"]+)" is (not )?overdue$"#)]
async fn status_overdue(agent: &mut Agent, name: String, not: String) {
    let world = &agent.scheduler;
    let read = app::status::ReadStatus::new(
        world.config.clone(),
        world.store.clone(),
        world.schedules.clone(),
        world.clock.clone(),
        world.zone.clone(),
        Arc::new(app::fakes::FakeKeyringPlatform::new(
            domain::secrets::KeyringReach::WhileLoggedIn,
        )),
    );
    let status = read.read().await.expect("the status summary is read");
    let plan = plan_id(&name);
    let standing = status
        .plans
        .iter()
        .find(|standing| standing.plan == plan)
        .unwrap_or_else(|| panic!("the summary has no plan {name}"));
    assert_eq!(standing.overdue, not.is_empty(), "{name}");
}

#[then(expr = "the plan {string} ran once, on schedule, at {string}")]
fn ran_on_schedule(agent: &mut Agent, name: String, text: String) {
    assert_eq!(
        agent.scheduler.started(&name),
        vec![Started {
            plan: plan_id(&name),
            trigger: Trigger::Schedule,
            at: time(&text),
        }]
    );
}

#[then(expr = "the plan {string} ran once, to catch up, at {string}")]
fn ran_to_catch_up_at(agent: &mut Agent, name: String, text: String) {
    assert_eq!(
        agent.scheduler.started(&name),
        vec![Started {
            plan: plan_id(&name),
            trigger: Trigger::CatchUp,
            at: time(&text),
        }]
    );
}

#[then(expr = "the plan {string} ran once, to catch up, once the network was up")]
fn ran_to_catch_up_online(agent: &mut Agent, name: String) {
    let started = agent.scheduler.started(&name);
    let back = agent
        .scheduler
        .network_back_at
        .expect("the network came back");
    match started.as_slice() {
        [run] => {
            assert_eq!(run.trigger, Trigger::CatchUp, "{run:?}");
            assert!(
                run.at >= back,
                "the run started at {}, before the network came back at {back}",
                run.at
            );
        }
        runs => panic!("the plan {name} ran {} times: {runs:?}", runs.len()),
    }
}

#[then(expr = "the plan {string} hasn't run")]
fn not_run(agent: &mut Agent, name: String) {
    assert_eq!(agent.scheduler.started(&name), Vec::new());
}

#[then(expr = "the runs of the plan {string} started at {string}")]
fn runs_started_at(agent: &mut Agent, name: String, times: String) {
    let at: Vec<Timestamp> = agent
        .scheduler
        .started(&name)
        .into_iter()
        .map(|run| run.at)
        .collect();
    let expected: Vec<Timestamp> = times.split(", ").map(time).collect();
    assert_eq!(at, expected, "the runs of the plan {name}");
}

/// How often the scheduler said it waited for the network.
fn network_waits(agent: &Agent) -> usize {
    agent
        .scheduler
        .runs
        .reports()
        .into_iter()
        .filter(|report| matches!(report, ScheduleReport::NetworkWaited(_)))
        .count()
}

#[then("the agent waited for the network once")]
fn waited_once(agent: &mut Agent) {
    assert_eq!(network_waits(agent), 1);
}

#[then("the agent didn't wait for the network")]
fn didnt_wait(agent: &mut Agent) {
    assert_eq!(network_waits(agent), 0);
}

#[then(
    expr = "the agent said the run of the plan {string} was skipped because the machine is on battery"
)]
fn said_skipped(agent: &mut Agent, name: String) {
    let skipped = ScheduleReport::Skipped {
        plan: plan_id(&name),
        unmet: UnmetCondition::OnBattery,
    };
    assert!(
        agent.scheduler.runs.reports().contains(&skipped),
        "the agent said {:?}",
        agent.scheduler.runs.reports()
    );
}

#[then(
    expr = "the agent said the run of the plan {string} was skipped because its last run is still going"
)]
fn said_overlapped_running(agent: &mut Agent, name: String) {
    said_overlapped(agent, &name, Overlapping::Running);
}

#[then(
    expr = "the agent said the run of the plan {string} was skipped because a run of it is already waiting"
)]
fn said_overlapped_waiting(agent: &mut Agent, name: String) {
    said_overlapped(agent, &name, Overlapping::Waiting);
}

fn said_overlapped(agent: &Agent, name: &str, overlapping: Overlapping) {
    let skipped = ScheduleReport::Overlapped {
        plan: plan_id(name),
        overlapping,
    };
    assert!(
        agent.scheduler.runs.reports().contains(&skipped),
        "the agent said {:?}",
        agent.scheduler.runs.reports()
    );
}

#[then(expr = "the next run of the plan {string} is planned for {string}")]
async fn planned_next(agent: &mut Agent, name: String, text: String) {
    assert_eq!(agent.scheduler.planned(&name).await, Some(time(&text)));
}

#[then(expr = "the plan {string} has no planned run")]
async fn no_planned_run(agent: &mut Agent, name: String) {
    assert_eq!(agent.scheduler.planned(&name).await, None);
}

#[given(
    expr = "the plan {string} retries a failed backup {int} time(s), {int} minute(s) apart at first"
)]
#[when(
    expr = "the plan {string} retries a failed backup {int} time(s), {int} minute(s) apart at first"
)]
async fn retries(agent: &mut Agent, name: String, attempts: i64, minutes: i64) {
    agent.scheduler.plan(&name).retry = Some(
        RetryPolicy::new(attempts, SignedDuration::from_mins(minutes))
            .expect("the scenario's retry policy is valid"),
    );
    agent.scheduler.save().await;
}

#[when(expr = "the plan {string} no longer retries a failed backup")]
async fn retries_no_more(agent: &mut Agent, name: String) {
    agent.scheduler.plan(&name).retry = None;
    agent.scheduler.save().await;
}

fn outcome(text: &str) -> Ending {
    match text {
        "failed" => Ending::failed(),
        "succeeded" => Ending::Succeeded,
        "canceled" => Ending::Canceled,
        other => panic!("{other:?} is no way for a run to end"),
    }
}

#[given(expr = "the runs of the plan {string} end {string}")]
fn runs_end(agent: &mut Agent, name: String, outcomes: String) {
    let listed = outcomes.split(", ").map(outcome).collect();
    agent
        .scheduler
        .runs
        .end_as(plan_id(&name), listed, Ending::Succeeded);
}

#[given(expr = "every run of the plan {string} fails")]
fn every_run_fails(agent: &mut Agent, name: String) {
    agent
        .scheduler
        .runs
        .end_as(plan_id(&name), Vec::new(), Ending::failed());
}

#[when("an update stops the agent")]
fn update_stops(agent: &mut Agent) {
    let world = &mut agent.scheduler;
    world.halt();
    world.store.end_running(
        &FailureReason::DaemonShutDown,
        &Owing {
            at: world.clock.now(),
            id: &next_owed_id,
        },
    );
}

#[when("the agent crashes")]
fn crashes(agent: &mut Agent) {
    agent.scheduler.halt();
}

#[when(expr = "the agent starts again at {string}")]
async fn starts_again(agent: &mut Agent, text: String) {
    agent.scheduler.start_again(time(&text)).await;
}

/// The failure a scheduled backup of the I8 table ends in, by its code.
fn failure_of(code: &str) -> FailureReason {
    match code {
        "operation-failed" => FailureReason::EngineFailed {
            detail: "the backup failed".to_owned(),
        },
        "engine-exited" => FailureReason::EngineExited { exit_code: Some(1) },
        "hook-failed" => FailureReason::HookFailed {
            hook: None,
            ended: None,
        },
        "repository-config-not-found" => FailureReason::RepositoryConfigNotFound {
            detail: "no config file".to_owned(),
        },
        "no-location-usable" => FailureReason::NoLocationUsable,
        other => panic!("{other:?} is no failure code of the table"),
    }
}

/// One way a scheduled backup ends (invariant I8): the plan's 03:00 run,
/// with the agent started at 02:50, played out until the outcome is told.
#[when(expr = "the scheduled backup of the plan {string} ends {string}")]
async fn scheduled_backup_ends(agent: &mut Agent, name: String, how: String) {
    let how = match how.strip_suffix(", on a plan that doesn't catch up") {
        Some(how) => {
            no_catch_up(agent, name.clone()).await;
            how.to_owned()
        }
        None => how,
    };
    let plan = plan_id(&name);
    let ending = match how.as_str() {
        "in a success" => Some(Ending::Succeeded),
        "in a success with warnings" => Some(Ending::Warned),
        "past its deadline" => Some(Ending::Failed(FailureReason::DeadlinePassed)),
        "refused before it started" => Some(Ending::Failed(FailureReason::KeyFilesNotLeftOut)),
        "superseded by a later run of its plan" => Some(Ending::Failed(FailureReason::Superseded)),
        "canceled by a person" => Some(Ending::Canceled),
        failed => failed
            .strip_prefix("failed with the code ")
            .map(|code| Ending::Failed(failure_of(code))),
    };
    let world = &mut agent.scheduler;
    if let Some(ending) = ending {
        world.runs.end_as(plan, vec![ending], Ending::Succeeded);
        world.serve_until(time("2026-06-10 03:30+00:00"));
        return;
    }
    match how.as_str() {
        "cut off by an orderly stop" | "cut off by a crash" => {
            world.runs.takes(plan, SignedDuration::from_mins(30));
            world.serve_until(time("2026-06-10 03:10+00:00"));
            if how == "cut off by a crash" {
                crashes(agent);
            } else {
                update_stops(agent);
            }
            let world = &mut agent.scheduler;
            world.start_again(time("2026-06-10 03:12+00:00")).await;
            world.serve_until(time("2026-06-10 04:00+00:00"));
        }
        "in a sleep past its slot" => {
            world.serve_until(time("2026-06-10 02:55+00:00"));
            sleeps_until(agent, "2026-06-10 04:00+00:00".to_owned());
            agent.scheduler.serve_until(time("2026-06-10 04:30+00:00"));
        }
        other => panic!("{other:?} is no way the table ends a scheduled backup"),
    }
}

#[then(expr = "the plan {string} ran the run it was owed at {string}")]
fn ran_owed(agent: &mut Agent, name: String, text: String) {
    let owed: Vec<Timestamp> = agent
        .scheduler
        .started(&name)
        .into_iter()
        .filter(|run| run.trigger == Trigger::Owed)
        .map(|run| run.at)
        .collect();
    assert_eq!(owed, vec![time(&text)]);
}

#[then(expr = "the plan {string} didn't run the run it was owed")]
fn did_not_run_owed(agent: &mut Agent, name: String) {
    let started = agent.scheduler.started(&name);
    assert!(
        started.iter().all(|run| run.trigger != Trigger::Owed),
        "the plan ran {started:?}"
    );
}

/// The events sent to `channel` for the plan `plan`, in order: their names
/// and times.
fn sent_for(agent: &Agent, channel: &str, plan: &str) -> Vec<(String, Timestamp)> {
    agent
        .notifications
        .sent_to(channel)
        .into_iter()
        .filter(|sent| sent.event.plan.as_ref().map(PlanId::as_str) == Some(plan))
        .map(|sent| (sent.event.kind.name().to_owned(), sent.event.at))
        .collect()
}

#[then(expr = "{string} is sent, in order, {string} for the plan {string}")]
fn sent_in_order(agent: &mut Agent, channel: String, events: String, plan: String) {
    let told: Vec<String> = sent_for(agent, &channel, &plan)
        .into_iter()
        .map(|(name, _)| name)
        .collect();
    assert_eq!(told, events.split(", ").collect::<Vec<_>>());
}

#[then(expr = "{string} is sent nothing for the plan {string}")]
fn sent_nothing(agent: &mut Agent, channel: String, plan: String) {
    assert_eq!(sent_for(agent, &channel, &plan), Vec::new());
}

#[then(expr = "{string} is sent {string} for the plan {string} at {string}")]
fn sent_at(agent: &mut Agent, channel: String, event: String, plan: String, at: String) {
    let told: Vec<Timestamp> = sent_for(agent, &channel, &plan)
        .into_iter()
        .filter(|(name, _)| *name == event)
        .map(|(_, at)| at)
        .collect();
    assert_eq!(told, at.split(", ").map(time).collect::<Vec<_>>());
}

#[then(expr = "the one outcome {string} is told of the plan {string} is {string}")]
fn one_outcome(agent: &mut Agent, channel: String, plan: String, report: String) {
    let told: Vec<String> = sent_for(agent, &channel, &plan)
        .into_iter()
        .map(|(name, _)| name)
        .collect();
    let expected: Vec<String> = match report.as_str() {
        "nothing" => Vec::new(),
        report => vec![report.to_owned()],
    };
    assert_eq!(told, expected);
}

#[given(
    expr = "retry {int} of the plan {string} was pending for {string}, before the run planned for {string}"
)]
async fn retry_pending(agent: &mut Agent, attempt: u32, name: String, at: String, until: String) {
    agent
        .scheduler
        .schedules
        .keep_retry(&PendingRetry {
            plan: plan_id(&name),
            retry: RetryScheduled {
                attempt,
                at: time(&at),
                until: Some(time(&until)),
            },
        })
        .await
        .expect("the schedule store keeps the retry");
}

#[when(expr = "a person starts a backup of the plan {string}")]
async fn person_starts(agent: &mut Agent, name: String) {
    let plan = plan_id(&name);
    let taken = agent
        .scheduler
        .queue
        .by_hand(&plan, agent.scheduler.concurrency);
    match taken {
        Ok(place) => {
            agent.scheduler.runs.start_by_hand(&plan, place);
            agent.scheduler.by_hand.push((plan, None));
        }
        Err(refused) => agent.scheduler.by_hand.push((plan, Some(refused))),
    }
}

#[then(
    expr = "the person's last start of the plan {string} was refused because a run of it is already waiting"
)]
fn last_start_refused(agent: &mut Agent, name: String) {
    let plan = plan_id(&name);
    let last = agent
        .scheduler
        .by_hand
        .iter()
        .rev()
        .find(|(started, _)| *started == plan)
        .map(|(_, refused)| *refused);
    assert_eq!(
        last,
        Some(Some(RunWaiting)),
        "the starts by hand: {:?}",
        agent.scheduler.by_hand
    );
}

#[when("the person cancels that backup while it waits for its turn")]
fn person_cancels(agent: &mut Agent) {
    agent.scheduler.runs.cancel_by_hand();
}

#[then(expr = "the retries of the plan {string} started at {string}")]
fn retries_started_at(agent: &mut Agent, name: String, times: String) {
    let at: Vec<Timestamp> = agent
        .scheduler
        .started(&name)
        .into_iter()
        .filter(|run| run.trigger == Trigger::Retry)
        .map(|run| run.at)
        .collect();
    let expected: Vec<Timestamp> = times.split(", ").map(time).collect();
    assert_eq!(at, expected, "the retries of the plan {name}");
}

#[then(expr = "the agent announced retry {int} of {int} of the plan {string} for {string}")]
fn announced_retry(agent: &mut Agent, attempt: u32, attempts: u32, name: String, at: String) {
    let published = agent.scheduler.events.published();
    let started = agent.scheduler.runs.started();
    // The run that failed: the first retry follows a run the schedule
    // started, each later one a retry.
    let failed = |operation: &str| {
        agent.scheduler.runs.run_of(operation).is_some_and(|run| {
            run.plan.as_str() == name
                && run.at < time(&at)
                && (run.trigger == Trigger::Retry) == (attempt > 1)
        })
    };
    let announced = published.iter().any(|event| {
        matches!(
            event,
            UiEvent::BackupRetrying {
                operation,
                plan,
                attempt: said,
                attempts: of,
                at: when,
            } if *plan == name
                && *said == attempt
                && *of == attempts
                && when.parse::<Timestamp>().ok() == Some(time(&at))
                && failed(operation)
        )
    });
    assert!(
        announced,
        "the agent announced {published:?} after {started:?}"
    );
}

#[then(expr = "the agent announced {int} retry/retries of the plan {string}")]
fn announced_retries(agent: &mut Agent, count: usize, name: String) {
    let published = agent.scheduler.events.published();
    let announced = published
        .iter()
        .filter(|event| matches!(event, UiEvent::BackupRetrying { plan, .. } if *plan == name))
        .count();
    assert_eq!(announced, count, "the agent announced {published:?}");
}

fn said_retries_ended(agent: &Agent, name: &str, why: NoRetry) {
    let ended = ScheduleReport::RetriesEnded {
        plan: plan_id(name),
        why,
    };
    assert!(
        agent.scheduler.runs.reports().contains(&ended),
        "the agent said {:?}",
        agent.scheduler.runs.reports()
    );
}

#[then(expr = "the agent said the retries of the plan {string} ran out")]
fn said_ran_out(agent: &mut Agent, name: String) {
    said_retries_ended(agent, &name, NoRetry::Exhausted);
}

#[then(expr = "the agent said the retries of the plan {string} stopped at its next scheduled run")]
fn said_next_run(agent: &mut Agent, name: String) {
    said_retries_ended(agent, &name, NoRetry::NextRun);
}

#[then(
    expr = "the agent said the retries of the plan {string} stopped because a run of it is going"
)]
fn said_run_going(agent: &mut Agent, name: String) {
    said_retries_ended(agent, &name, NoRetry::RunGoing);
}

#[then(expr = "the plan {string} has no pending retry")]
async fn no_pending_retry(agent: &mut Agent, name: String) {
    let plan = plan_id(&name);
    let pending = agent
        .scheduler
        .schedules
        .pending_retries()
        .await
        .expect("the schedule store answers");
    assert!(
        pending.iter().all(|retry| retry.plan != plan),
        "{pending:?}"
    );
}

#[given("the repository's one location is eligible only on a wired network")]
#[when("the repository's one location is eligible only on a wired network")]
async fn location_eligible_wired(agent: &mut Agent) {
    agent.scheduler.rule =
        Some(LocationRule::new(vec![NetworkKind::Wired.into()]).expect("a rule"));
    agent.scheduler.save().await;
}

#[then(
    expr = "the agent said the run of the plan {string} was skipped because no location's rule holds"
)]
fn said_skipped_no_rule(agent: &mut Agent, name: String) {
    let skipped = ScheduleReport::Skipped {
        plan: plan_id(&name),
        unmet: UnmetCondition::NoLocationRuleHolds,
    };
    assert!(
        agent.scheduler.runs.reports().contains(&skipped),
        "the agent said {:?}",
        agent.scheduler.runs.reports()
    );
}

#[then("the network link was read once")]
fn link_read_once(agent: &mut Agent) {
    assert_eq!(agent.scheduler.link.asked(), 1);
}

/// The scenario's one repository is `nas`: the steps about a repository's
/// check name it so the scenario reads whole.
fn the_repository(name: &str) {
    assert_eq!(
        name, "nas",
        "the scheduler's scenarios have the one repository nas"
    );
}

/// `name`'s check on the cron schedule `cron`, maintained by `maintenance`.
async fn checked_on(agent: &mut Agent, name: &str, maintenance: Maintenance, cron: &str) {
    the_repository(name);
    let world = &mut agent.scheduler;
    world.maintenance = maintenance;
    world.check = Some(ScheduledCheck {
        schedule: Schedule::new(CronExpression::parse(cron).expect("a cron expression")),
        read: DataRead::Structure,
    });
    world.save().await;
}

#[given(expr = "the repository {string} is maintained here and checked on the schedule {string}")]
async fn checked_here(agent: &mut Agent, name: String, cron: String) {
    checked_on(agent, &name, Maintenance::Local, &cron).await;
}

#[given(
    expr = "the repository {string} is maintained by the hub and checked on the schedule {string}"
)]
async fn checked_by_hub(agent: &mut Agent, name: String, cron: String) {
    checked_on(agent, &name, Maintenance::Hub, &cron).await;
}

#[given(expr = "the next check of the repository {string} was planned for {string}")]
async fn check_planned_for(agent: &mut Agent, name: String, text: String) {
    agent
        .scheduler
        .schedules
        .plan_maintenance(&PlannedMaintenance {
            repository: RepositoryAlias::parse(&name).expect("an alias"),
            kind: ScheduledMaintenance::Check,
            at: time(&text),
        })
        .await
        .expect("the schedule store keeps the run");
}

#[when(expr = "the check schedule of the repository {string} is removed")]
async fn check_schedule_removed(agent: &mut Agent, name: String) {
    the_repository(&name);
    agent.scheduler.check = None;
    agent.scheduler.save().await;
}

#[then(expr = "the repository {string} was checked once, on schedule, at {string}")]
fn checked_on_schedule(agent: &mut Agent, name: String, text: String) {
    assert_eq!(
        agent.scheduler.checked(&name),
        vec![Maintained {
            repository: RepositoryAlias::parse(&name).expect("an alias"),
            kind: ScheduledMaintenance::Check,
            trigger: Trigger::Schedule,
            at: time(&text),
        }]
    );
}

#[then(expr = "the repository {string} was checked once, to catch up, at {string}")]
fn checked_to_catch_up(agent: &mut Agent, name: String, text: String) {
    assert_eq!(
        agent.scheduler.checked(&name),
        vec![Maintained {
            repository: RepositoryAlias::parse(&name).expect("an alias"),
            kind: ScheduledMaintenance::Check,
            trigger: Trigger::CatchUp,
            at: time(&text),
        }]
    );
}

#[then(expr = "the repository {string} hasn't been checked")]
fn not_checked(agent: &mut Agent, name: String) {
    assert_eq!(agent.scheduler.checked(&name), Vec::new());
}

#[then(expr = "the next check of the repository {string} is planned for {string}")]
async fn check_planned_next(agent: &mut Agent, name: String, text: String) {
    assert_eq!(
        agent.scheduler.check_planned(&name).await,
        Some(time(&text))
    );
}

#[then(expr = "the repository {string} has no planned check")]
async fn no_planned_check(agent: &mut Agent, name: String) {
    assert_eq!(agent.scheduler.check_planned(&name).await, None);
}

#[then(
    expr = "the agent said once that the check of the repository {string} is passed over, as it isn't maintained here"
)]
fn said_passed_over(agent: &mut Agent, name: String) {
    said_passed_over_times(agent, &name, 1);
}

/// The agent said `times` times that `name`'s check is passed over.
fn said_passed_over_times(agent: &Agent, name: &str, times: usize) {
    let passed = ScheduleReport::MaintenancePassedOver {
        repository: RepositoryAlias::parse(name).expect("an alias"),
        kind: ScheduledMaintenance::Check,
    };
    let said = agent
        .scheduler
        .runs
        .reports()
        .into_iter()
        .filter(|report| *report == passed)
        .count();
    assert_eq!(said, times);
}

#[then(
    expr = "the agent said twice that the check of the repository {string} is passed over, as it isn't maintained here"
)]
fn said_passed_over_twice(agent: &mut Agent, name: String) {
    said_passed_over_times(agent, &name, 2);
}

/// `name`'s scheduled check, which the scenario sets.
fn the_check<'a>(agent: &'a mut Agent, name: &str) -> &'a mut ScheduledCheck {
    the_repository(name);
    agent
        .scheduler
        .check
        .as_mut()
        .unwrap_or_else(|| panic!("the repository {name} is checked on a schedule"))
}

#[given(expr = "the check of the repository {string} doesn't make up for checks it missed")]
async fn check_no_catch_up(agent: &mut Agent, name: String) {
    let check = the_check(agent, &name);
    check.schedule = check.schedule.clone().with_catch_up(false);
    agent.scheduler.save().await;
}

#[given(expr = "the check of the repository {string} runs only on AC power")]
async fn check_on_ac_only(agent: &mut Agent, name: String) {
    let check = the_check(agent, &name);
    check.schedule = check.schedule.clone().with_on_ac_power(true);
    agent.scheduler.save().await;
}

#[when(expr = "the check of the repository {string} is scheduled {string} instead")]
async fn check_rescheduled(agent: &mut Agent, name: String, cron: String) {
    let check = the_check(agent, &name);
    check.schedule = Schedule::new(CronExpression::parse(&cron).expect("a cron expression"));
    agent.scheduler.save().await;
}

#[when(expr = "the repository {string} comes to be maintained here")]
async fn comes_to_be_maintained_here(agent: &mut Agent, name: String) {
    the_repository(&name);
    agent.scheduler.maintenance = Maintenance::Local;
    agent.scheduler.save().await;
}

#[when(expr = "the repository {string} comes to be maintained by the hub")]
async fn comes_to_be_maintained_by_hub(agent: &mut Agent, name: String) {
    the_repository(&name);
    agent.scheduler.maintenance = Maintenance::Hub;
    agent.scheduler.save().await;
}

#[then(expr = "the repository {string} was checked once, to catch up, once the network was up")]
fn checked_to_catch_up_online(agent: &mut Agent, name: String) {
    let checked = agent.scheduler.checked(&name);
    let back = agent
        .scheduler
        .network_back_at
        .expect("the network came back");
    match checked.as_slice() {
        [check] => {
            assert_eq!(check.trigger, Trigger::CatchUp, "{check:?}");
            assert!(
                check.at >= back,
                "the check started at {}, before the network came back at {back}",
                check.at
            );
        }
        checks => panic!(
            "the repository {name} was checked {} times: {checks:?}",
            checks.len()
        ),
    }
}

#[then(
    expr = "the agent said the check of the repository {string} was skipped because the machine is on battery"
)]
fn said_check_skipped(agent: &mut Agent, name: String) {
    let skipped = ScheduleReport::MaintenanceSkipped {
        repository: RepositoryAlias::parse(&name).expect("an alias"),
        kind: ScheduledMaintenance::Check,
        unmet: UnmetCondition::OnBattery,
    };
    assert!(
        agent.scheduler.runs.reports().contains(&skipped),
        "the agent said {:?}",
        agent.scheduler.runs.reports()
    );
}

#[then(
    expr = "the agent said the check of the repository {string} started though the machine couldn't tell what powers it"
)]
fn said_check_power_unknown(agent: &mut Agent, name: String) {
    let repository = RepositoryAlias::parse(&name).expect("an alias");
    let reports = agent.scheduler.runs.reports();
    assert!(
        reports.iter().any(|report| matches!(
            report,
            ScheduleReport::MaintenancePowerUnknown { repository: said, kind: ScheduledMaintenance::Check, .. }
                if *said == repository
        )),
        "the agent said {reports:?}"
    );
}

/// `name`'s prune on the cron schedule `cron`, keeping what it marks for
/// the six days a manual prune keeps it.
fn prune_on(cron: &str) -> ScheduledPrune {
    ScheduledPrune {
        schedule: Schedule::new(CronExpression::parse(cron).expect("a cron expression")),
        keep_delete: app::maintenance::default_keep_delete(),
    }
}

#[given(expr = "the repository {string} is maintained here and pruned on the schedule {string}")]
async fn pruned_here(agent: &mut Agent, name: String, cron: String) {
    the_repository(&name);
    let world = &mut agent.scheduler;
    world.maintenance = Maintenance::Local;
    world.prune = Some(prune_on(&cron));
    world.save().await;
}

#[given(
    expr = "the repository {string} is maintained by the hub and pruned on the schedule {string}"
)]
async fn pruned_by_hub(agent: &mut Agent, name: String, cron: String) {
    the_repository(&name);
    let world = &mut agent.scheduler;
    world.maintenance = Maintenance::Hub;
    world.prune = Some(prune_on(&cron));
    world.save().await;
}

#[given(expr = "the repository {string} is pruned on the schedule {string} too")]
async fn pruned_too(agent: &mut Agent, name: String, cron: String) {
    the_repository(&name);
    agent.scheduler.prune = Some(prune_on(&cron));
    agent.scheduler.save().await;
}

#[given(expr = "the prune of the repository {string} runs only on AC power")]
async fn prune_on_ac_only(agent: &mut Agent, name: String) {
    the_repository(&name);
    let prune = agent
        .scheduler
        .prune
        .as_mut()
        .unwrap_or_else(|| panic!("the repository {name} is pruned on a schedule"));
    prune.schedule = prune.schedule.clone().with_on_ac_power(true);
    agent.scheduler.save().await;
}

#[then(
    expr = "the repository {string} was pruned once, on schedule, due at {string}, waiting no later than {string}"
)]
fn pruned_on_schedule(agent: &mut Agent, name: String, due: String, until: String) {
    let repository = RepositoryAlias::parse(&name).expect("an alias");
    let pruned: Vec<DueMaintenance> = agent
        .scheduler
        .runs
        .due()
        .into_iter()
        .filter(|run| run.repository == repository && run.kind == ScheduledMaintenance::Prune)
        .collect();
    assert_eq!(
        pruned,
        vec![DueMaintenance {
            repository,
            kind: ScheduledMaintenance::Prune,
            trigger: Trigger::Schedule,
            due: time(&due),
            until: Some(time(&until)),
        }]
    );
}

#[then(expr = "the repository {string} hasn't been pruned")]
fn not_pruned(agent: &mut Agent, name: String) {
    let repository = RepositoryAlias::parse(&name).expect("an alias");
    let pruned: Vec<DueMaintenance> = agent
        .scheduler
        .runs
        .due()
        .into_iter()
        .filter(|run| run.repository == repository && run.kind == ScheduledMaintenance::Prune)
        .collect();
    assert_eq!(pruned, Vec::new());
}

#[then(
    expr = "the schedule started the check of the repository {string} before its prune, both due at {string}"
)]
fn check_started_first(agent: &mut Agent, name: String, due: String) {
    let repository = RepositoryAlias::parse(&name).expect("an alias");
    let started: Vec<(ScheduledMaintenance, Timestamp)> = agent
        .scheduler
        .runs
        .due()
        .into_iter()
        .filter(|run| run.repository == repository)
        .map(|run| (run.kind, run.due))
        .collect();
    let due = time(&due);
    assert_eq!(
        started,
        vec![
            (ScheduledMaintenance::Check, due),
            (ScheduledMaintenance::Prune, due)
        ]
    );
}

/// When `name`'s scheduled run of `kind` is planned next.
async fn planned(agent: &Agent, name: &str, kind: ScheduledMaintenance) -> Option<Timestamp> {
    let repository = RepositoryAlias::parse(name).expect("an alias");
    agent
        .scheduler
        .schedules
        .planned_maintenance()
        .await
        .expect("the schedule store answers")
        .into_iter()
        .find(|run| run.repository == repository && run.kind == kind)
        .map(|run| run.at)
}

#[then(expr = "the next prune of the repository {string} is planned for {string}")]
async fn prune_planned_next(agent: &mut Agent, name: String, text: String) {
    assert_eq!(
        planned(agent, &name, ScheduledMaintenance::Prune).await,
        Some(time(&text))
    );
}

#[then(expr = "the repository {string} has no planned prune")]
async fn no_planned_prune(agent: &mut Agent, name: String) {
    assert_eq!(
        planned(agent, &name, ScheduledMaintenance::Prune).await,
        None
    );
}

#[then(
    expr = "the agent said once that the prune of the repository {string} is passed over, as it isn't maintained here"
)]
fn said_prune_passed_over(agent: &mut Agent, name: String) {
    let passed = ScheduleReport::MaintenancePassedOver {
        repository: RepositoryAlias::parse(&name).expect("an alias"),
        kind: ScheduledMaintenance::Prune,
    };
    let said = agent
        .scheduler
        .runs
        .reports()
        .into_iter()
        .filter(|report| *report == passed)
        .count();
    assert_eq!(said, 1);
}

#[then(
    expr = "the {word} of the repository {string} due at {string} is recorded as skipped at {string} because {string}"
)]
async fn recorded_skipped(
    agent: &mut Agent,
    kind: String,
    name: String,
    due: String,
    at: String,
    reason: String,
) {
    let run = ScheduledRun::Maintenance {
        repository: RepositoryAlias::parse(&name).expect("an alias"),
        kind: ScheduledMaintenance::parse(&kind).expect("a scheduled kind"),
    };
    assert_eq!(
        agent
            .scheduler
            .schedules
            .skipped_runs(&run)
            .await
            .expect("the schedule store answers"),
        vec![SkippedRun {
            run: run.clone(),
            due: time(&due),
            skipped_at: time(&at),
            reason: SkipReason::parse(&reason).expect("a reason's code"),
        }]
    );
}
