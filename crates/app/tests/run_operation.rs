//! `RunOperation` when an engine breaks its contract, and when an operation
//! is canceled or passes its deadline; and what a run writes to the
//! operation log. The well-behaved paths are specified in
//! `features/execution/*.feature`.

use std::assert_matches;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use app::execution::{Finished, Queued, RunOperation};
use app::fakes::{FakeClock, InMemoryOperationStore};
use app::log_write::SAVE_BOUND;
use app::ports::{
    Engine, EngineError, EngineEvent, EngineResult, FakeEnd, FakeJob, HistoryPage, HistoryQuery,
    Job, JobControl, OperationDetail, OperationRecord, OperationStore, ProgressEvent,
    RepositoryAccess, RunningJob, Start, StoreError,
};
use async_trait::async_trait;
use domain::execution::{
    FailureReason, Operation, OperationKind, OperationStatus, Target, Transition, Trigger, Warning,
    WarningKind,
};
use domain::secrets::SecretValue;
use domain::{OperationId, RepositoryId, SignedDuration, Timestamp, Uuid};
use futures::channel::{mpsc, oneshot};
use futures::future::{self, BoxFuture, FutureExt};
use futures::stream::{self, StreamExt};

fn t(seconds: i64) -> Timestamp {
    Timestamp::from_second(1_800_000_000 + seconds).unwrap()
}

fn id() -> OperationId {
    OperationId::from_uuid(Uuid::from_u128(1))
}

fn fake_job(deadline_budget: Option<SignedDuration>) -> Job {
    Job::Fake(FakeJob {
        steps: 0,
        step_delay: std::time::Duration::ZERO,
        warnings: Vec::new(),
        end: FakeEnd::Succeed,
        deadline_budget,
    })
}

fn repository() -> RepositoryId {
    RepositoryId::parse(&"ab".repeat(32)).unwrap()
}

/// A job that opens the demo repository, whose ID is already known.
fn identify_job() -> Job {
    Job::Identify(RepositoryAccess {
        repository: "/srv/demo/repo".to_owned(),
        repo_hot: None,
        password: SecretValue::new("demo-password"),
        options: BTreeMap::new(),
        options_hot: BTreeMap::new(),
        options_cold: BTreeMap::new(),
        secrets: Vec::new(),
        id: Some(repository()),
        entry: None,
    })
}

fn started() -> EngineEvent {
    EngineEvent::Started {
        index_read_at: t(0),
        repository: None,
    }
}

fn succeeded() -> EngineEvent {
    EngineEvent::Succeeded(EngineResult::Fake { steps_completed: 0 })
}

/// Counts `stop` calls, and drops without a stop (kills); stopping ends the
/// event stream.
struct Control {
    stops: Arc<AtomicUsize>,
    kills: Arc<AtomicUsize>,
    stopped: bool,
    events: Option<mpsc::UnboundedSender<EngineEvent>>,
}

#[async_trait]
impl JobControl for Control {
    async fn stop(&mut self) {
        self.stopped = true;
        self.stops.fetch_add(1, Ordering::SeqCst);
        if let Some(events) = &self.events {
            events.close_channel();
        }
    }
}

impl Drop for Control {
    fn drop(&mut self) {
        if !self.stopped {
            self.kills.fetch_add(1, Ordering::SeqCst);
        }
    }
}

/// Plays a fixed list of events, whatever the job, then ends.
struct Scripted {
    events: Vec<EngineEvent>,
    stops: Arc<AtomicUsize>,
    kills: Arc<AtomicUsize>,
}

impl Scripted {
    fn new(events: Vec<EngineEvent>) -> Self {
        Self {
            events,
            stops: Arc::default(),
            kills: Arc::default(),
        }
    }
}

#[async_trait]
impl Engine for Scripted {
    async fn run(&self, _op: OperationId, _job: Job) -> Result<RunningJob, EngineError> {
        Ok(RunningJob {
            events: stream::iter(self.events.clone()).boxed(),
            control: Box::new(Control {
                stops: self.stops.clone(),
                kills: self.kills.clone(),
                stopped: false,
                events: None,
            }),
        })
    }
}

/// Hands out events the test sends, one job at a time; stopping the job
/// closes its stream.
struct Live {
    events: Mutex<Option<mpsc::UnboundedReceiver<EngineEvent>>>,
    sender: mpsc::UnboundedSender<EngineEvent>,
    stops: Arc<AtomicUsize>,
    kills: Arc<AtomicUsize>,
}

impl Live {
    fn new() -> Self {
        let (sender, receiver) = mpsc::unbounded();
        Self {
            events: Mutex::new(Some(receiver)),
            sender,
            stops: Arc::default(),
            kills: Arc::default(),
        }
    }

    fn send(&self, event: EngineEvent) {
        self.sender.unbounded_send(event).unwrap();
    }

    fn stops(&self) -> usize {
        self.stops.load(Ordering::SeqCst)
    }

    fn kills(&self) -> usize {
        self.kills.load(Ordering::SeqCst)
    }
}

#[async_trait]
impl Engine for Live {
    async fn run(&self, _op: OperationId, _job: Job) -> Result<RunningJob, EngineError> {
        let events = self
            .events
            .lock()
            .unwrap()
            .take()
            .expect("one job per test");
        Ok(RunningJob {
            events: events.boxed(),
            control: Box::new(Control {
                stops: self.stops.clone(),
                kills: self.kills.clone(),
                stopped: false,
                events: Some(self.sender.clone()),
            }),
        })
    }
}

/// Takes its time to accept a job: `run` waits for the test to let it go,
/// then plays `then`.
struct Gated {
    release: Mutex<Option<oneshot::Receiver<()>>>,
    then: Scripted,
}

#[async_trait]
impl Engine for Gated {
    async fn run(&self, op: OperationId, job: Job) -> Result<RunningJob, EngineError> {
        let release = self
            .release
            .lock()
            .unwrap()
            .take()
            .expect("one job per test");
        let _ = release.await;
        self.then.run(op, job).await
    }
}

/// Refuses every job.
struct Refusing(EngineError);

#[async_trait]
impl Engine for Refusing {
    async fn run(&self, _op: OperationId, _job: Job) -> Result<RunningJob, EngineError> {
        Err(self.0.clone())
    }
}

fn log() -> Arc<InMemoryOperationStore> {
    Arc::new(InMemoryOperationStore::new())
}

/// An operation log that remembers each write it was asked for, in order,
/// and otherwise keeps what it is given.
#[derive(Default)]
struct Journal {
    inner: InMemoryOperationStore,
    writes: Mutex<Vec<OperationStatus>>,
}

impl Journal {
    fn writes(&self) -> Vec<OperationStatus> {
        self.writes.lock().unwrap().clone()
    }
}

#[async_trait]
impl OperationStore for Journal {
    async fn noticed(
        &self,
        _condition: domain::fleet::RepositoryCondition,
        _repository: app::ports::RepositoryKey<'_>,
    ) -> Result<Option<app::ports::Noticed>, app::ports::StoreError> {
        Ok(None)
    }
    async fn recover(
        &self,
        reason: &domain::execution::FailureReason,
        owing: &app::ports::Owing<'_>,
    ) -> Result<app::ports::Recovered, StoreError> {
        self.inner.recover(reason, owing).await
    }

    async fn save(
        &self,
        operation: &Operation,
        result: Option<&EngineResult>,
    ) -> Result<(), StoreError> {
        self.writes.lock().unwrap().push(operation.status().clone());
        self.inner.save(operation, result).await
    }

    async fn try_start(&self, operation: &Operation) -> Result<Start, StoreError> {
        self.writes.lock().unwrap().push(operation.status().clone());
        self.inner.try_start(operation).await
    }

    async fn get(&self, id: OperationId) -> Result<Option<OperationDetail>, StoreError> {
        self.inner.get(id).await
    }

    async fn list(&self, query: &HistoryQuery) -> Result<HistoryPage, StoreError> {
        self.inner.list(query).await
    }

    async fn ever_succeeded(&self, plan: &domain::PlanId) -> Result<bool, StoreError> {
        self.inner.ever_succeeded(plan).await
    }

    async fn running_maintenance(
        &self,
        repository: Option<&RepositoryId>,
    ) -> Result<Option<OperationId>, StoreError> {
        self.inner.running_maintenance(repository).await
    }
}

/// An operation log that refuses its first `refuse` writes, then works.
struct Flaky {
    refuse: usize,
    writes: AtomicUsize,
    error: StoreError,
    inner: InMemoryOperationStore,
}

impl Flaky {
    fn refusing(refuse: usize, error: StoreError) -> Self {
        Self {
            refuse,
            writes: AtomicUsize::new(0),
            error,
            inner: InMemoryOperationStore::new(),
        }
    }

    /// A log that is broken for good.
    fn broken(error: StoreError) -> Self {
        Self::refusing(usize::MAX, error)
    }
}

#[async_trait]
impl OperationStore for Flaky {
    async fn noticed(
        &self,
        _condition: domain::fleet::RepositoryCondition,
        _repository: app::ports::RepositoryKey<'_>,
    ) -> Result<Option<app::ports::Noticed>, app::ports::StoreError> {
        Ok(None)
    }
    async fn recover(
        &self,
        reason: &domain::execution::FailureReason,
        owing: &app::ports::Owing<'_>,
    ) -> Result<app::ports::Recovered, StoreError> {
        self.inner.recover(reason, owing).await
    }

    async fn save(
        &self,
        operation: &Operation,
        result: Option<&EngineResult>,
    ) -> Result<(), StoreError> {
        if self.writes.fetch_add(1, Ordering::SeqCst) < self.refuse {
            return Err(self.error.clone());
        }
        self.inner.save(operation, result).await
    }

    async fn try_start(&self, operation: &Operation) -> Result<Start, StoreError> {
        if self.writes.fetch_add(1, Ordering::SeqCst) < self.refuse {
            return Err(self.error.clone());
        }
        self.inner.try_start(operation).await
    }

    async fn get(&self, id: OperationId) -> Result<Option<OperationDetail>, StoreError> {
        self.inner.get(id).await
    }

    async fn list(&self, query: &HistoryQuery) -> Result<HistoryPage, StoreError> {
        self.inner.list(query).await
    }

    async fn ever_succeeded(&self, plan: &domain::PlanId) -> Result<bool, StoreError> {
        self.inner.ever_succeeded(plan).await
    }

    async fn running_maintenance(
        &self,
        repository: Option<&RepositoryId>,
    ) -> Result<Option<OperationId>, StoreError> {
        self.inner.running_maintenance(repository).await
    }
}

/// An operation log whose writes, from the `passes`th on, never answer: a
/// stalled disk.
struct Stalled {
    passes: usize,
    writes: AtomicUsize,
    inner: InMemoryOperationStore,
}

impl Stalled {
    fn after(passes: usize) -> Self {
        Self {
            passes,
            writes: AtomicUsize::new(0),
            inner: InMemoryOperationStore::new(),
        }
    }
}

#[async_trait]
impl OperationStore for Stalled {
    async fn noticed(
        &self,
        _condition: domain::fleet::RepositoryCondition,
        _repository: app::ports::RepositoryKey<'_>,
    ) -> Result<Option<app::ports::Noticed>, app::ports::StoreError> {
        Ok(None)
    }
    async fn recover(
        &self,
        reason: &domain::execution::FailureReason,
        owing: &app::ports::Owing<'_>,
    ) -> Result<app::ports::Recovered, StoreError> {
        self.inner.recover(reason, owing).await
    }

    async fn save(
        &self,
        operation: &Operation,
        result: Option<&EngineResult>,
    ) -> Result<(), StoreError> {
        if self.writes.fetch_add(1, Ordering::SeqCst) >= self.passes {
            future::pending::<()>().await;
        }
        self.inner.save(operation, result).await
    }

    async fn try_start(&self, operation: &Operation) -> Result<Start, StoreError> {
        self.inner.try_start(operation).await
    }

    async fn get(&self, id: OperationId) -> Result<Option<OperationDetail>, StoreError> {
        self.inner.get(id).await
    }

    async fn list(&self, query: &HistoryQuery) -> Result<HistoryPage, StoreError> {
        self.inner.list(query).await
    }

    async fn ever_succeeded(&self, plan: &domain::PlanId) -> Result<bool, StoreError> {
        self.inner.ever_succeeded(plan).await
    }

    async fn running_maintenance(
        &self,
        repository: Option<&RepositoryId>,
    ) -> Result<Option<OperationId>, StoreError> {
        self.inner.running_maintenance(repository).await
    }
}

fn disk_error() -> StoreError {
    StoreError::Unavailable {
        detail: "disk I/O error".to_owned(),
    }
}

/// The words of a failure are the platform's own, or a stored row's, and
/// nobody has checked them for a value (I4): a line of the daemon's log that
/// says a write was refused names the kind of failure by its code instead.
#[test]
fn each_kind_of_store_error_has_a_code_of_its_own_that_holds_none_of_its_words() {
    let words = "canary: the disk of /srv/secret-folder is full";
    let unavailable = StoreError::Unavailable {
        detail: words.to_owned(),
    };
    let corrupt = StoreError::Corrupt {
        detail: words.to_owned(),
    };
    assert_eq!(unavailable.code(), "store-unavailable");
    assert_eq!(corrupt.code(), "store-corrupt");
}

/// Runs a job on an engine that plays `events`, writing to `store`.
async fn scripted(events: Vec<EngineEvent>, store: Arc<dyn OperationStore>) -> Finished {
    RunOperation::new(
        Arc::new(Scripted::new(events)),
        Arc::new(FakeClock::new(t(0))),
        store,
    )
    .run(id(), Trigger::Manual, fake_job(None), future::pending())
    .await
}

/// The operation an engine that plays `events` leaves behind.
async fn run(events: Vec<EngineEvent>) -> Operation {
    scripted(events, log()).await.operation
}

/// Runs a job that is canceled five seconds after the engine started it.
async fn canceled_while_running(store: Arc<dyn OperationStore>) -> Finished {
    let clock = Arc::new(FakeClock::new(t(0)));
    let engine = Arc::new(Live::new());
    let (cancel, canceled) = oneshot::channel::<()>();
    let use_case = RunOperation::new(engine.clone(), clock.clone(), store);
    let running = tokio::spawn(async move {
        use_case
            .run(id(), Trigger::Manual, fake_job(None), canceled.map(|_| ()))
            .await
    });
    engine.send(started());
    settle().await;
    clock.advance(SignedDuration::from_secs(5));
    cancel.send(()).unwrap();
    finished(running).await
}

/// Runs a job whose deadline, a minute after it read the index, passes while
/// the engine is still running it.
async fn killed_at_its_deadline(store: Arc<dyn OperationStore>) -> Finished {
    let clock = Arc::new(FakeClock::new(t(0)));
    let engine = Arc::new(Live::new());
    let use_case = RunOperation::new(engine.clone(), clock.clone(), store);
    let budget = Some(SignedDuration::from_secs(60));
    let running = tokio::spawn(async move {
        use_case
            .run(id(), Trigger::Manual, fake_job(budget), future::pending())
            .await
    });
    engine.send(started());
    settle().await;
    clock.advance(SignedDuration::from_secs(60));
    finished(running).await
}

/// Runs a job on an engine that refuses it.
async fn refused(error: EngineError, store: Arc<dyn OperationStore>) -> Finished {
    RunOperation::new(
        Arc::new(Refusing(error)),
        Arc::new(FakeClock::new(t(0))),
        store,
    )
    .run(id(), Trigger::Manual, fake_job(None), future::pending())
    .await
}

/// Lets spawned work run until it waits on something.
async fn settle() {
    for _ in 0..10 {
        tokio::task::yield_now().await;
    }
}

/// The spawned run's outcome. Fails rather than hangs if the run never
/// ends: a missed cancel or deadline would otherwise wait forever.
async fn finished(running: tokio::task::JoinHandle<Finished>) -> Finished {
    tokio::time::timeout(std::time::Duration::from_secs(5), running)
        .await
        .expect("the operation ended")
        .unwrap()
}

/// What the log holds for the operation these tests run.
async fn logged(store: &InMemoryOperationStore) -> OperationDetail {
    store
        .get(id())
        .await
        .unwrap()
        .expect("the operation is in the log")
}

/// The log holds the operation exactly as the run ended it.
async fn assert_logged_as_it_ended(store: &InMemoryOperationStore, ended: &Finished) {
    let detail = logged(store).await;
    assert_eq!(
        detail.record,
        OperationRecord::of(&ended.operation, ended.result.as_ref())
    );
    assert_eq!(detail.warnings, ended.operation.warnings());
    assert!(
        ended.recording_errors.is_empty(),
        "{:?}",
        ended.recording_errors
    );
}

fn warning() -> Warning {
    Warning {
        kind: WarningKind::Other,
        item: None,
        during: "backup".to_owned(),
        detail: "odd".to_owned(),
    }
}

#[tokio::test]
async fn a_queued_operation_taken_up_from_the_log_runs_under_its_id_and_is_not_recorded_again() {
    let journal = Arc::new(Journal::default());
    let queued = Operation::queue(
        id(),
        OperationKind::Backup,
        Trigger::Schedule,
        Target::default(),
        t(-60),
    );
    journal.inner.save(&queued, None).await.unwrap();
    let use_case = RunOperation::new(
        Arc::new(Scripted::new(vec![started(), succeeded()])),
        Arc::new(FakeClock::new(t(0))),
        journal.clone(),
    );
    let finished = use_case
        .run_queued(Queued::resumed(queued, fake_job(None)), future::pending())
        .await;
    assert_eq!(finished.operation.id(), id());
    assert_eq!(finished.operation.status(), &OperationStatus::Succeeded);
    assert_eq!(finished.operation.trigger(), &Trigger::Schedule);
    assert_eq!(
        journal.writes(),
        // The second running write carries the result, before any ending
        // hook (decision 92).
        vec![
            OperationStatus::Running,
            OperationStatus::Running,
            OperationStatus::Succeeded
        ],
        "a run taken up from the log writes no second queued row"
    );
    let detail = logged(&journal.inner).await;
    assert_eq!(
        detail.record.queued_at,
        t(-60),
        "it keeps when it was queued"
    );
}

#[tokio::test]
async fn a_stream_that_ends_without_a_result_fails_the_operation() {
    let op = run(vec![started()]).await;
    assert_eq!(
        op.status(),
        &OperationStatus::Failed {
            reason: FailureReason::EngineExited { exit_code: None }
        }
    );
}

#[tokio::test]
async fn an_empty_stream_fails_the_queued_operation() {
    let op = run(vec![]).await;
    assert_matches!(op.status(), OperationStatus::Failed { .. });
    assert_eq!(op.started_at(), None);
}

#[tokio::test]
async fn an_event_before_started_is_a_protocol_violation() {
    let op = run(vec![EngineEvent::Warning(warning()), started()]).await;
    assert_eq!(
        op.status(),
        &OperationStatus::Failed {
            reason: FailureReason::ProtocolViolated {
                transition: Transition::RecordWarning
            }
        }
    );
}

#[tokio::test]
async fn progress_before_started_is_a_protocol_violation() {
    let op = run(vec![
        EngineEvent::Progress(ProgressEvent::Finish { key: 0 }),
        started(),
    ])
    .await;
    assert_eq!(
        op.status(),
        &OperationStatus::Failed {
            reason: FailureReason::ProtocolViolated {
                transition: Transition::ReportProgress
            }
        }
    );
}

#[tokio::test]
async fn events_after_the_result_are_ignored() {
    let op = run(vec![
        started(),
        EngineEvent::Succeeded(EngineResult::Fake { steps_completed: 0 }),
        EngineEvent::Warning(warning()),
        EngineEvent::Failed(FailureReason::EngineExited { exit_code: None }),
    ])
    .await;
    assert_eq!(op.status(), &OperationStatus::Succeeded);
    assert!(op.warnings().is_empty());
}

#[tokio::test]
async fn canceling_a_running_operation_stops_the_engine() {
    let clock = Arc::new(FakeClock::new(t(0)));
    let engine = Arc::new(Live::new());
    let (cancel, canceled) = oneshot::channel::<()>();
    let use_case = RunOperation::new(engine.clone(), clock.clone(), log());
    let running = tokio::spawn(async move {
        use_case
            .run(id(), Trigger::Manual, fake_job(None), canceled.map(|_| ()))
            .await
    });
    engine.send(started());
    settle().await;
    clock.advance(SignedDuration::from_secs(5));
    cancel.send(()).unwrap();
    let op = finished(running).await.operation;
    assert_eq!(op.status(), &OperationStatus::Canceled);
    assert_eq!(op.finished_at(), Some(t(5)));
    assert_eq!(engine.stops(), 1);
}

#[tokio::test]
async fn canceling_before_the_engine_starts_cancels_the_queued_operation() {
    let clock = Arc::new(FakeClock::new(t(0)));
    let engine = Arc::new(Live::new());
    let use_case = RunOperation::new(engine.clone(), clock, log());
    let running = tokio::spawn(async move {
        use_case
            .run(id(), Trigger::Manual, fake_job(None), future::ready(()))
            .await
    });
    let op = finished(running).await.operation;
    assert_eq!(op.status(), &OperationStatus::Canceled);
    assert_eq!(op.started_at(), None);
    assert_eq!(engine.stops(), 1);
}

#[tokio::test]
async fn a_cancel_made_before_the_engine_is_up_wins_over_the_events_it_already_has() {
    let clock = Arc::new(FakeClock::new(t(0)));
    let engine = Arc::new(Live::new());
    engine.send(started());
    engine.send(EngineEvent::Succeeded(EngineResult::Fake {
        steps_completed: 0,
    }));
    let store = log();
    let use_case = RunOperation::new(engine.clone(), clock, store.clone());
    let ended = use_case
        .run(id(), Trigger::Manual, fake_job(None), future::ready(()))
        .await;
    assert_eq!(ended.operation.status(), &OperationStatus::Canceled);
    assert_eq!(engine.stops(), 1);
    assert_logged_as_it_ended(&store, &ended).await;
}

#[tokio::test]
async fn a_queued_operation_is_in_the_log_before_anything_runs() {
    let clock = Arc::new(FakeClock::new(t(0)));
    let engine = Arc::new(Live::new());
    let store = log();
    let use_case = RunOperation::new(engine.clone(), clock, store.clone());
    let job = fake_job(None);
    let queued = use_case.queue(id(), Trigger::Manual, job).await;
    assert_eq!(logged(&store).await.record.status, OperationStatus::Queued);
    engine.send(started());
    engine.send(EngineEvent::Succeeded(EngineResult::Fake {
        steps_completed: 0,
    }));
    let ended = use_case.run_queued(queued, future::pending()).await;
    assert_eq!(ended.operation.status(), &OperationStatus::Succeeded);
    assert_logged_as_it_ended(&store, &ended).await;
}

#[tokio::test]
async fn an_operation_running_at_its_deadline_is_stopped_with_its_grace_and_fails() {
    let clock = Arc::new(FakeClock::new(t(0)));
    let engine = Arc::new(Live::new());
    let use_case = RunOperation::new(engine.clone(), clock.clone(), log());
    let budget = Some(SignedDuration::from_secs(60));
    let running = tokio::spawn(async move {
        use_case
            .run(id(), Trigger::Manual, fake_job(budget), future::pending())
            .await
    });
    engine.send(started());
    settle().await;
    clock.advance(SignedDuration::from_secs(59));
    settle().await;
    assert_eq!(engine.kills(), 0, "killed before the deadline");
    clock.advance(SignedDuration::from_secs(1));
    let op = finished(running).await.operation;
    assert_eq!(
        op.status(),
        &OperationStatus::Failed {
            reason: FailureReason::DeadlinePassed
        }
    );
    assert_eq!(op.finished_at(), Some(t(60)));
    // A backup still archiving winds down within the engine's grace period,
    // which a stop gives and a kill doesn't (§4.1).
    assert_eq!((engine.stops(), engine.kills()), (1, 0));
}

/// Events that keep arriving can't hold off the deadline: it is checked on
/// every one, not only when the timer gets a turn.
#[tokio::test]
async fn events_arriving_past_the_deadline_fail_it_and_stop_the_engine_before_a_later_result() {
    let budget = Some(SignedDuration::from_secs(60));
    let mut events = vec![EngineEvent::Started {
        index_read_at: t(-120),
        repository: None,
    }];
    events.extend(std::iter::repeat_n(EngineEvent::Warning(warning()), 100));
    events.push(EngineEvent::Succeeded(EngineResult::Fake {
        steps_completed: 0,
    }));
    let engine = Arc::new(Scripted::new(events));
    let op = RunOperation::new(engine.clone(), Arc::new(FakeClock::new(t(0))), log())
        .run(id(), Trigger::Manual, fake_job(budget), future::pending())
        .await
        .operation;
    assert_eq!(
        op.status(),
        &OperationStatus::Failed {
            reason: FailureReason::DeadlinePassed
        }
    );
    assert_eq!(engine.stops.load(Ordering::SeqCst), 1);
    assert_eq!(engine.kills.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn the_deadline_counts_from_the_index_read() {
    let clock = Arc::new(FakeClock::new(t(0)));
    let engine = Arc::new(Live::new());
    let use_case = RunOperation::new(engine.clone(), clock.clone(), log());
    let budget = Some(SignedDuration::from_secs(60));
    let running = tokio::spawn(async move {
        use_case
            .run(id(), Trigger::Manual, fake_job(budget), future::pending())
            .await
    });
    engine.send(EngineEvent::Started {
        index_read_at: t(-30),
        repository: None,
    });
    settle().await;
    clock.advance(SignedDuration::from_secs(30));
    let op = finished(running).await.operation;
    assert_eq!(op.finished_at(), Some(t(30)));
    assert_eq!(
        op.status(),
        &OperationStatus::Failed {
            reason: FailureReason::DeadlinePassed
        }
    );
}

#[tokio::test]
async fn an_engine_that_stops_itself_after_its_deadline_failed_the_deadline() {
    let budget = Some(SignedDuration::from_secs(60));
    let engine = Scripted::new(vec![EngineEvent::Started {
        index_read_at: t(-120),
        repository: None,
    }]);
    let op = RunOperation::new(Arc::new(engine), Arc::new(FakeClock::new(t(0))), log())
        .run(id(), Trigger::Manual, fake_job(budget), future::pending())
        .await
        .operation;
    assert_eq!(
        op.status(),
        &OperationStatus::Failed {
            reason: FailureReason::DeadlinePassed
        }
    );
}

/// The deadline passes as the engine's events end, before the timer has its
/// turn: the run failed the deadline, not the engine.
#[tokio::test]
async fn an_engine_whose_events_end_as_its_deadline_passes_failed_the_deadline() {
    let clock = Arc::new(FakeClock::new(t(0)));
    let engine = Arc::new(Live::new());
    let use_case = RunOperation::new(engine.clone(), clock.clone(), log());
    let budget = Some(SignedDuration::from_secs(60));
    let running = tokio::spawn(async move {
        use_case
            .run(id(), Trigger::Manual, fake_job(budget), future::pending())
            .await
    });
    engine.send(started());
    settle().await;
    // Both before the run's next turn, so it finds its events ended first.
    engine.sender.close_channel();
    clock.advance(SignedDuration::from_secs(60));
    let op = finished(running).await.operation;
    assert_eq!(
        op.status(),
        &OperationStatus::Failed {
            reason: FailureReason::DeadlinePassed
        }
    );
}

/// Events that end before the deadline mean the engine exited, deadline or
/// not.
#[tokio::test]
async fn an_engine_whose_events_end_before_its_deadline_exited() {
    let budget = Some(SignedDuration::from_secs(60));
    let op = RunOperation::new(
        Arc::new(Scripted::new(vec![started()])),
        Arc::new(FakeClock::new(t(59))),
        log(),
    )
    .run(id(), Trigger::Manual, fake_job(budget), future::pending())
    .await
    .operation;
    assert_eq!(
        op.status(),
        &OperationStatus::Failed {
            reason: FailureReason::EngineExited { exit_code: None }
        }
    );
}

/// The worker's own watchdog may report the deadline first, before this
/// side's clock says it passed. The backup it stopped may still be saving
/// the index of its packs, so the engine is given its grace period to end
/// rather than killed (§4.1).
#[tokio::test]
async fn an_engine_that_reports_its_deadline_is_given_its_grace_to_wind_down() {
    let budget = Some(SignedDuration::from_secs(60));
    let engine = Arc::new(Scripted::new(vec![
        started(),
        EngineEvent::Failed(FailureReason::DeadlinePassed),
    ]));
    let op = RunOperation::new(engine.clone(), Arc::new(FakeClock::new(t(59))), log())
        .run(id(), Trigger::Manual, fake_job(budget), future::pending())
        .await
        .operation;
    assert_eq!(
        op.status(),
        &OperationStatus::Failed {
            reason: FailureReason::DeadlinePassed
        }
    );
    assert_eq!(
        (
            engine.stops.load(Ordering::SeqCst),
            engine.kills.load(Ordering::SeqCst)
        ),
        (1, 0)
    );
}

/// Any other failure ends a worker that is ending anyway: nothing is left
/// to wind down, and the job is dropped.
#[tokio::test]
async fn an_engine_that_reports_another_failure_is_not_stopped() {
    let engine = Arc::new(Scripted::new(vec![
        started(),
        EngineEvent::Failed(FailureReason::EngineExited { exit_code: Some(1) }),
    ]));
    RunOperation::new(engine.clone(), Arc::new(FakeClock::new(t(0))), log())
        .run(id(), Trigger::Manual, fake_job(None), future::pending())
        .await;
    assert_eq!(engine.stops.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn a_result_before_the_deadline_stands() {
    let budget = Some(SignedDuration::from_secs(60));
    let engine = Arc::new(Scripted::new(vec![
        started(),
        EngineEvent::Succeeded(EngineResult::Fake { steps_completed: 0 }),
    ]));
    let op = RunOperation::new(engine.clone(), Arc::new(FakeClock::new(t(0))), log())
        .run(id(), Trigger::Manual, fake_job(budget), future::pending())
        .await
        .operation;
    assert_eq!(op.status(), &OperationStatus::Succeeded);
    assert_eq!(engine.stops.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn without_a_budget_an_operation_has_no_deadline() {
    let clock = Arc::new(FakeClock::new(t(0)));
    let engine = Arc::new(Live::new());
    let use_case = RunOperation::new(engine.clone(), clock.clone(), log());
    let running = tokio::spawn(async move {
        use_case
            .run(id(), Trigger::Manual, fake_job(None), future::pending())
            .await
    });
    engine.send(started());
    settle().await;
    clock.advance(SignedDuration::from_hours(24 * 365));
    settle().await;
    assert_eq!(engine.stops(), 0);
    engine.send(EngineEvent::Succeeded(EngineResult::Fake {
        steps_completed: 0,
    }));
    assert_eq!(
        finished(running).await.operation.status(),
        &OperationStatus::Succeeded
    );
}

// The operation log. Every run writes it as it goes (§9): queued before the
// engine is asked to run anything, running once the engine says so, and as it
// finished.

#[tokio::test]
async fn an_operation_is_in_the_log_as_queued_before_the_engine_accepts_its_job() {
    let (release, held) = oneshot::channel();
    let engine = Gated {
        release: Mutex::new(Some(held)),
        then: Scripted::new(vec![
            started(),
            EngineEvent::Succeeded(EngineResult::Repository { id: repository() }),
        ]),
    };
    let clock = Arc::new(FakeClock::new(t(0)));
    let store = log();
    let use_case = RunOperation::new(Arc::new(engine), clock.clone(), store.clone());
    let running = tokio::spawn(async move {
        use_case
            .run(id(), Trigger::Schedule, identify_job(), future::pending())
            .await
    });
    settle().await;

    let waiting = logged(&store).await.record;
    assert_eq!(waiting.status, OperationStatus::Queued);
    assert_eq!(waiting.queued_at, t(0));
    assert_eq!((waiting.started_at, waiting.finished_at), (None, None));
    assert_eq!(waiting.kind, OperationKind::Identify);
    assert_eq!(waiting.trigger, Trigger::Schedule);

    release.send(()).unwrap();
    let ended = finished(running).await;
    assert_eq!(ended.operation.status(), &OperationStatus::Succeeded);
    assert_logged_as_it_ended(&store, &ended).await;
}

#[tokio::test]
async fn the_log_shows_the_operation_running_as_soon_as_the_engine_has_started_it() {
    let clock = Arc::new(FakeClock::new(t(0)));
    let engine = Arc::new(Live::new());
    let store = log();
    let use_case = RunOperation::new(engine.clone(), clock.clone(), store.clone());
    let running = tokio::spawn(async move {
        use_case
            .run(id(), Trigger::Manual, fake_job(None), future::pending())
            .await
    });
    // Let the run queue the operation before time moves.
    settle().await;
    clock.advance(SignedDuration::from_secs(3));
    engine.send(started());
    settle().await;

    let record = logged(&store).await.record;
    assert_eq!(record.status, OperationStatus::Running);
    assert_eq!(record.queued_at, t(0));
    assert_eq!(record.started_at, Some(t(3)));
    assert_eq!(record.finished_at, None);
    assert_eq!(record.result, None);

    clock.advance(SignedDuration::from_secs(4));
    engine.send(EngineEvent::Succeeded(EngineResult::Fake {
        steps_completed: 2,
    }));
    let ended = finished(running).await;
    let record = logged(&store).await.record;
    assert_eq!(record.status, OperationStatus::Succeeded);
    assert_eq!(record.finished_at, Some(t(7)));
    assert_eq!(
        record.result,
        Some(EngineResult::Fake { steps_completed: 2 })
    );
    assert_logged_as_it_ended(&store, &ended).await;
}

#[tokio::test]
async fn every_way_a_run_can_end_is_in_the_log_as_it_ended() {
    let cases: Vec<(&str, Vec<EngineEvent>, OperationStatus)> = vec![
        (
            "a success",
            vec![started(), succeeded()],
            OperationStatus::Succeeded,
        ),
        (
            "a success with warnings",
            vec![
                started(),
                EngineEvent::Warning(warning()),
                EngineEvent::Warning(warning()),
                succeeded(),
            ],
            OperationStatus::SucceededWithWarnings,
        ),
        (
            "a failure the engine reports",
            vec![
                started(),
                EngineEvent::Failed(FailureReason::EngineFailed {
                    detail: "no space left on device".to_owned(),
                }),
            ],
            OperationStatus::Failed {
                reason: FailureReason::EngineFailed {
                    detail: "no space left on device".to_owned(),
                },
            },
        ),
        (
            "an engine that vanishes",
            vec![started()],
            OperationStatus::Failed {
                reason: FailureReason::EngineExited { exit_code: None },
            },
        ),
        (
            "an event out of order",
            vec![EngineEvent::Warning(warning()), started()],
            OperationStatus::Failed {
                reason: FailureReason::ProtocolViolated {
                    transition: Transition::RecordWarning,
                },
            },
        ),
    ];
    for (name, events, status) in cases {
        let store = log();
        let ended = scripted(events, store.clone()).await;
        assert_eq!(ended.operation.status(), &status, "{name}");
        assert_logged_as_it_ended(&store, &ended).await;
        let record = logged(&store).await.record;
        assert_eq!(record.status, status, "{name}");
        assert_eq!(record.finished_at, Some(t(0)), "{name}");
    }
}

#[tokio::test]
async fn a_canceled_operation_is_in_the_log_as_canceled() {
    let store = log();
    let ended = canceled_while_running(store.clone()).await;
    assert_eq!(ended.operation.status(), &OperationStatus::Canceled);
    assert_logged_as_it_ended(&store, &ended).await;
    let record = logged(&store).await.record;
    assert_eq!(record.status, OperationStatus::Canceled);
    assert_eq!(record.started_at, Some(t(0)));
    assert_eq!(record.finished_at, Some(t(5)));
}

#[tokio::test]
async fn an_operation_canceled_before_it_starts_is_in_the_log_as_canceled() {
    let store = log();
    let engine = Arc::new(Live::new());
    let use_case = RunOperation::new(engine, Arc::new(FakeClock::new(t(0))), store.clone());
    let ended = use_case
        .run(id(), Trigger::Manual, fake_job(None), future::ready(()))
        .await;
    assert_logged_as_it_ended(&store, &ended).await;
    let record = logged(&store).await.record;
    assert_eq!(record.status, OperationStatus::Canceled);
    assert_eq!(record.started_at, None);
}

#[tokio::test]
async fn an_operation_killed_at_its_deadline_is_in_the_log_as_failed() {
    let store = log();
    let ended = killed_at_its_deadline(store.clone()).await;
    assert_logged_as_it_ended(&store, &ended).await;
    let record = logged(&store).await.record;
    assert_eq!(
        record.status,
        OperationStatus::Failed {
            reason: FailureReason::DeadlinePassed
        }
    );
    assert_eq!(record.finished_at, Some(t(60)));
}

#[tokio::test]
async fn what_the_engine_reported_on_success_is_logged_and_returned() {
    let first = EngineResult::Fake { steps_completed: 7 };
    let store = log();
    let ended = scripted(
        vec![
            started(),
            EngineEvent::Succeeded(first.clone()),
            EngineEvent::Succeeded(EngineResult::Fake { steps_completed: 8 }),
        ],
        store.clone(),
    )
    .await;
    assert_eq!(ended.result, Some(first.clone()));
    assert_eq!(logged(&store).await.record.result, Some(first));
}

#[tokio::test]
async fn a_result_the_operation_refused_is_neither_logged_nor_returned() {
    // A result before the engine has started: the operation fails instead.
    let store = log();
    let ended = scripted(vec![succeeded(), started()], store.clone()).await;
    assert_eq!(
        ended.operation.status(),
        &OperationStatus::Failed {
            reason: FailureReason::ProtocolViolated {
                transition: Transition::Succeed
            }
        }
    );
    assert_eq!(ended.result, None);
    assert_eq!(logged(&store).await.record.result, None);
}

#[tokio::test]
async fn an_operation_is_logged_with_its_trigger_and_what_its_job_targets() {
    let result = EngineResult::Repository { id: repository() };
    let store = log();
    let ended = RunOperation::new(
        Arc::new(Scripted::new(vec![
            started(),
            EngineEvent::Succeeded(result.clone()),
        ])),
        Arc::new(FakeClock::new(t(0))),
        store.clone(),
    )
    .run(id(), Trigger::Retry, identify_job(), future::pending())
    .await;
    assert_logged_as_it_ended(&store, &ended).await;
    let record = logged(&store).await.record;
    assert_eq!(record.kind, OperationKind::Identify);
    assert_eq!(record.trigger, Trigger::Retry);
    assert_eq!(
        record.target,
        Target {
            plan: None,
            repository: Some(repository())
        }
    );
    assert_eq!(record.result, Some(result));
}

#[tokio::test]
async fn a_busy_run_writes_the_log_when_its_state_changes_not_for_every_event() {
    let mut events = vec![started()];
    events.extend((0..20).map(|key| EngineEvent::Progress(ProgressEvent::Finish { key })));
    events.extend(std::iter::repeat_n(EngineEvent::Warning(warning()), 20));
    events.push(succeeded());
    let journal = Arc::new(Journal::default());
    let ended = scripted(events, journal.clone()).await;
    assert_eq!(
        ended.operation.status(),
        &OperationStatus::SucceededWithWarnings
    );
    assert_eq!(
        journal.writes(),
        [
            OperationStatus::Queued,
            OperationStatus::Running,
            // The result, before any ending hook (decision 92).
            OperationStatus::Running,
            OperationStatus::SucceededWithWarnings
        ]
    );
}

#[tokio::test]
async fn an_engine_that_never_took_the_job_fails_the_queued_operation() {
    let store = log();
    let ended = refused(EngineError::StartTimedOut, store.clone()).await;
    assert_eq!(
        ended.operation.status(),
        &OperationStatus::Failed {
            reason: FailureReason::EngineStartTimedOut
        }
    );
    assert_eq!(ended.operation.started_at(), None);
    assert_logged_as_it_ended(&store, &ended).await;
    assert_eq!(
        logged(&store).await.record.status,
        OperationStatus::Failed {
            reason: FailureReason::EngineStartTimedOut
        }
    );
}

#[tokio::test]
async fn an_engine_that_cannot_start_is_logged_with_the_platforms_own_message() {
    let detail = "No such file or directory (os error 2)".to_owned();
    let store = log();
    let ended = refused(
        EngineError::Unavailable {
            detail: detail.clone(),
        },
        store.clone(),
    )
    .await;
    assert_logged_as_it_ended(&store, &ended).await;
    assert_eq!(
        logged(&store).await.record.status,
        OperationStatus::Failed {
            reason: FailureReason::EngineUnavailable { detail }
        }
    );
}

/// An engine that refuses a job for more secrets than it masks fails the
/// operation with that reason, typed, never with words of its own (§10.2).
#[tokio::test]
async fn an_engine_that_cannot_mask_the_jobs_secrets_fails_it_with_the_typed_reason() {
    let store = log();
    let ended = refused(
        EngineError::SecretsTooLargeToMask {
            field: Some("HTTPS_PROXY".to_owned()),
            limit: 262_144,
        },
        store.clone(),
    )
    .await;
    let failed = OperationStatus::Failed {
        reason: FailureReason::SecretsTooLargeToMask {
            field: Some("HTTPS_PROXY".to_owned()),
            limit: 262_144,
        },
    };
    assert_eq!(ended.operation.status(), &failed);
    assert_eq!(ended.operation.started_at(), None);
    assert_logged_as_it_ended(&store, &ended).await;
    assert_eq!(logged(&store).await.record.status, failed);
}

/// Backups never depend on the database (§9): a log that can't be written
/// is reported and nothing else.
#[tokio::test]
async fn a_log_that_fails_never_changes_how_an_operation_ends() {
    type Ending = fn(Arc<dyn OperationStore>) -> BoxFuture<'static, Finished>;
    let endings: Vec<(&str, Ending)> = vec![
        ("a success", |store| {
            scripted(vec![started(), succeeded()], store).boxed()
        }),
        ("a success with warnings", |store| {
            scripted(
                vec![started(), EngineEvent::Warning(warning()), succeeded()],
                store,
            )
            .boxed()
        }),
        ("an engine that vanishes", |store| {
            scripted(vec![started()], store).boxed()
        }),
        ("an event out of order", |store| {
            scripted(vec![succeeded(), started()], store).boxed()
        }),
        ("a cancel", |store| canceled_while_running(store).boxed()),
        ("a deadline", |store| killed_at_its_deadline(store).boxed()),
        ("an engine that never took the job", |store| {
            refused(EngineError::StartTimedOut, store).boxed()
        }),
    ];
    for (name, ending) in endings {
        let journal = Arc::new(Journal::default());
        let healthy = ending(journal.clone()).await;
        assert!(healthy.recording_errors.is_empty(), "{name}");

        let broken = ending(Arc::new(Flaky::broken(disk_error()))).await;
        assert_eq!(broken.operation, healthy.operation, "{name}");
        assert_eq!(broken.result, healthy.result, "{name}");
        assert_eq!(
            broken.recording_errors,
            vec![disk_error(); journal.writes().len()],
            "{name}: one error for each write the log refused"
        );
    }
}

#[tokio::test]
async fn a_log_that_missed_a_write_is_made_good_by_the_next() {
    let store = Arc::new(Flaky::refusing(1, disk_error()));
    let ended = scripted(vec![started(), succeeded()], store.clone()).await;
    assert_eq!(ended.recording_errors, [disk_error()]);
    assert_eq!(ended.operation.status(), &OperationStatus::Succeeded);
    // Each write is the whole operation as it stands, so the history of a run
    // whose first write failed is complete.
    let detail = logged(&store.inner).await;
    assert_eq!(
        detail.record,
        OperationRecord::of(&ended.operation, ended.result.as_ref())
    );
}

/// Moves the clock a bound at a time until the run is over, as a stalled
/// log's writes give up one after another.
async fn give_up_on_the_log(clock: &FakeClock, running: &tokio::task::JoinHandle<Finished>) {
    for _ in 0..10 {
        settle().await;
        if running.is_finished() {
            return;
        }
        clock.advance(SAVE_BOUND);
    }
}

#[tokio::test]
async fn a_stalled_write_does_not_delay_a_cancel() {
    let clock = Arc::new(FakeClock::new(t(0)));
    let engine = Arc::new(Live::new());
    let store = Arc::new(Stalled::after(1));
    let (cancel, canceled) = oneshot::channel::<()>();
    let use_case = RunOperation::new(engine.clone(), clock.clone(), store);
    let running = tokio::spawn(async move {
        use_case
            .run(id(), Trigger::Manual, fake_job(None), canceled.map(|_| ()))
            .await
    });
    // The write that says the operation is running never answers.
    engine.send(started());
    settle().await;
    cancel.send(()).unwrap();
    settle().await;
    // The worker is stopped at once, with the write still stalled.
    assert_eq!(engine.stops(), 1);
    // Only the final write is left to give up on.
    give_up_on_the_log(&clock, &running).await;
    let ended = finished(running).await;
    assert_eq!(ended.operation.status(), &OperationStatus::Canceled);
    assert_eq!(ended.operation.finished_at(), Some(t(0)));
    assert_matches!(
        ended.recording_errors.as_slice(),
        [StoreError::Unavailable { .. }],
        "{:?}",
        ended.recording_errors
    );
}

#[tokio::test]
async fn a_log_that_never_answers_does_not_hold_the_run() {
    let clock = Arc::new(FakeClock::new(t(0)));
    let engine = Arc::new(Live::new());
    let use_case = RunOperation::new(engine.clone(), clock.clone(), Arc::new(Stalled::after(0)));
    engine.send(started());
    engine.send(succeeded());
    let running = tokio::spawn(async move {
        use_case
            .run(id(), Trigger::Manual, fake_job(None), future::pending())
            .await
    });
    give_up_on_the_log(&clock, &running).await;
    let ended = finished(running).await;
    assert_eq!(ended.operation.status(), &OperationStatus::Succeeded);
    assert_eq!(
        ended.recording_errors.len(),
        4,
        "the queued, running, result and final writes"
    );
}

/// An operation log whose writes take `delay` on the clock to answer.
struct Slow {
    clock: Arc<FakeClock>,
    delay: SignedDuration,
    inner: InMemoryOperationStore,
}

#[async_trait]
impl OperationStore for Slow {
    async fn noticed(
        &self,
        _condition: domain::fleet::RepositoryCondition,
        _repository: app::ports::RepositoryKey<'_>,
    ) -> Result<Option<app::ports::Noticed>, app::ports::StoreError> {
        Ok(None)
    }
    async fn recover(
        &self,
        reason: &domain::execution::FailureReason,
        owing: &app::ports::Owing<'_>,
    ) -> Result<app::ports::Recovered, StoreError> {
        self.inner.recover(reason, owing).await
    }

    async fn save(
        &self,
        operation: &Operation,
        result: Option<&EngineResult>,
    ) -> Result<(), StoreError> {
        use app::ports::Clock;
        self.clock.sleep_until(self.clock.now() + self.delay).await;
        self.inner.save(operation, result).await
    }

    async fn try_start(&self, operation: &Operation) -> Result<Start, StoreError> {
        self.inner.try_start(operation).await
    }

    async fn get(&self, id: OperationId) -> Result<Option<OperationDetail>, StoreError> {
        self.inner.get(id).await
    }

    async fn list(&self, query: &HistoryQuery) -> Result<HistoryPage, StoreError> {
        self.inner.list(query).await
    }

    async fn ever_succeeded(&self, plan: &domain::PlanId) -> Result<bool, StoreError> {
        self.inner.ever_succeeded(plan).await
    }

    async fn running_maintenance(
        &self,
        repository: Option<&RepositoryId>,
    ) -> Result<Option<OperationId>, StoreError> {
        self.inner.running_maintenance(repository).await
    }
}

#[tokio::test]
async fn a_write_that_answers_just_inside_the_bound_is_kept() {
    let clock = Arc::new(FakeClock::new(t(0)));
    let engine = Arc::new(Live::new());
    let store = Arc::new(Slow {
        clock: clock.clone(),
        delay: SAVE_BOUND - SignedDuration::from_secs(1),
        inner: InMemoryOperationStore::new(),
    });
    let use_case = RunOperation::new(engine.clone(), clock.clone(), store.clone());
    engine.send(started());
    engine.send(succeeded());
    let running = tokio::spawn(async move {
        use_case
            .run(id(), Trigger::Manual, fake_job(None), future::pending())
            .await
    });
    // One second at a time, so a bound shorter than the write fires first.
    for _ in 0..200 {
        settle().await;
        if running.is_finished() {
            break;
        }
        clock.advance(SignedDuration::from_secs(1));
    }
    let ended = finished(running).await;
    assert_eq!(ended.operation.status(), &OperationStatus::Succeeded);
    assert!(
        ended.recording_errors.is_empty(),
        "{:?}",
        ended.recording_errors
    );
    let kept = store
        .inner
        .get(id())
        .await
        .unwrap()
        .expect("the operation is logged");
    assert_eq!(kept.record.status, OperationStatus::Succeeded);
}

#[tokio::test]
async fn a_stalled_write_does_not_hold_the_deadline() {
    let clock = Arc::new(FakeClock::new(t(0)));
    let engine = Arc::new(Live::new());
    let use_case = RunOperation::new(engine.clone(), clock.clone(), Arc::new(Stalled::after(1)));
    let budget = SignedDuration::from_secs(5);
    let running = tokio::spawn(async move {
        use_case
            .run(
                id(),
                Trigger::Manual,
                fake_job(Some(budget)),
                future::pending(),
            )
            .await
    });
    engine.send(started());
    settle().await;
    // The deadline passes while the write that says the operation is running
    // is still stalled, and well before the bound on it.
    clock.advance(budget);
    give_up_on_the_log(&clock, &running).await;
    let ended = finished(running).await;
    assert_eq!(
        ended.operation.status(),
        &OperationStatus::Failed {
            reason: FailureReason::DeadlinePassed
        }
    );
    assert_eq!(ended.operation.finished_at(), Some(t(5)));
    assert_eq!((engine.stops(), engine.kills()), (1, 0));
}

fn plan(name: &str) -> domain::PlanId {
    domain::PlanId::parse(name).unwrap()
}

/// Whether `place`'s turn has come, without waiting for it.
fn has_turn(place: &mut app::queue::Place) -> bool {
    place.turn().now_or_never().is_some()
}

#[tokio::test]
async fn a_queued_operation_waits_for_its_turn_and_gives_its_place_up_when_it_ends() {
    let limit = domain::planning::Concurrency::default();
    let queue = app::queue::RunQueue::new();
    let running = queue.push(&plan("docs"), limit);
    let waiting = queue.push(&plan("home"), limit);
    let engine = Arc::new(Live::new());
    let store = log();
    let use_case = RunOperation::new(
        engine.clone(),
        Arc::new(FakeClock::new(t(0))),
        store.clone(),
    );
    let queued = use_case.queue(id(), Trigger::Manual, fake_job(None)).await;
    engine.send(started());
    engine.send(succeeded());
    let run = tokio::spawn(async move {
        use_case
            .run_in_turn(queued, waiting, future::pending())
            .await
    });
    settle().await;
    assert!(!run.is_finished(), "the run went ahead of its turn");
    assert_eq!(logged(&store).await.record.status, OperationStatus::Queued);

    drop(running);
    let ended = finished(run).await;
    assert_eq!(ended.operation.status(), &OperationStatus::Succeeded);
    assert_logged_as_it_ended(&store, &ended).await;
    // The run gave its place up: the next one takes its turn at once.
    let mut next = queue.push(&plan("photos"), limit);
    assert!(has_turn(&mut next));
}

#[tokio::test]
async fn a_queued_operation_canceled_while_it_waits_ends_at_once_and_runs_nothing() {
    let limit = domain::planning::Concurrency::default();
    let queue = app::queue::RunQueue::new();
    let running = queue.push(&plan("docs"), limit);
    let waiting = queue.push(&plan("home"), limit);
    let engine = Arc::new(Live::new());
    let store = log();
    // A hook in every list: none of them may run for a run that never had
    // its turn.
    let hooks = Arc::new(app::fakes::FakeHookRunner::new());
    hooks.script("demo-hook", app::fakes::Scripted::succeeds());
    let entry = || {
        domain::planning::HookEntry::new("demo-hook", ["demo"], domain::planning::OnFailure::Error)
            .unwrap()
    };
    let setup = app::ports::HookSetup {
        agent: domain::planning::Hooks {
            run_before: vec![entry()],
            run_after: vec![entry()],
            run_failed: vec![entry()],
            run_finally: vec![entry()],
        },
        repository: domain::planning::Hooks::default(),
        plan: domain::planning::Hooks::default(),
        plan_id: plan("home"),
        repository_alias: domain::RepositoryAlias::parse("nas").unwrap(),
        redactor: Default::default(),
    };
    let use_case = RunOperation::new(
        engine.clone(),
        Arc::new(FakeClock::new(t(3))),
        store.clone(),
    )
    .with_hooks(hooks.clone(), setup);
    let queued = use_case.queue(id(), Trigger::Manual, fake_job(None)).await;
    let run = tokio::spawn(async move {
        use_case
            .run_in_turn(queued, waiting, future::ready(()))
            .await
    });
    let ended = finished(run).await;
    assert_eq!(ended.operation.status(), &OperationStatus::Canceled);
    assert_eq!(ended.operation.started_at(), None);
    assert_eq!(ended.operation.finished_at(), Some(t(3)));
    // The engine was never asked: a job it had been given would be stopped.
    assert_eq!((engine.stops(), engine.kills()), (0, 0));
    assert_eq!(
        hooks.calls().len(),
        0,
        "a hook ran for a run that never had its turn"
    );
    assert_logged_as_it_ended(&store, &ended).await;
    // Its place left the queue: the next run takes its turn once the
    // running one ends, not after the canceled one too.
    let mut next = queue.push(&plan("photos"), limit);
    assert!(!has_turn(&mut next));
    drop(running);
    assert!(has_turn(&mut next));
}

/// An engine no run may ask: it counts each time it is.
#[derive(Default)]
struct NeverAsked(AtomicUsize);

#[async_trait]
impl Engine for NeverAsked {
    async fn run(&self, _op: OperationId, _job: Job) -> Result<RunningJob, EngineError> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Err(EngineError::Unavailable {
            detail: "a refused run asked the engine".to_owned(),
        })
    }
}

/// A backup the schedule started whose start was refused is written to the
/// log once, failed with the refusal and never started, and its end is
/// announced as any failed operation's (§4.4, §5). The engine is never
/// asked.
#[tokio::test]
async fn a_refused_run_is_written_once_as_failed_and_announced() {
    use api::{ErrorCode, MsgArg, UiEvent};
    use app::event_bus::BroadcastEventBus;
    use app::ports::EventBus;
    use domain::execution::refusal::SettingRefusal;

    let store = Arc::new(Journal::default());
    let engine = Arc::new(NeverAsked::default());
    let bus = Arc::new(BroadcastEventBus::new());
    let mut page = bus.subscribe().await;
    let reason = FailureReason::SecretRefused {
        field: "password".to_owned(),
        refusal: SettingRefusal::SecretMissing {
            source: "ladderback/demo".to_owned(),
        },
    };
    let target = Target {
        plan: Some(domain::PlanId::parse("home").unwrap()),
        repository: None,
    };
    let finished = RunOperation::new(
        engine.clone(),
        Arc::new(FakeClock::new(t(9))),
        store.clone(),
    )
    .with_events(bus)
    .refused(id(), Trigger::Schedule, target.clone(), reason.clone())
    .await;

    let failed = OperationStatus::Failed { reason };
    assert_eq!(finished.operation.status(), &failed);
    assert_eq!(finished.operation.trigger(), &Trigger::Schedule);
    assert_eq!(finished.operation.target(), &target);
    assert_eq!(finished.operation.started_at(), None);
    assert_eq!(finished.operation.finished_at(), Some(t(9)));
    assert!(finished.result.is_none());
    assert!(finished.recording_errors.is_empty());
    assert_eq!(
        store.writes(),
        std::slice::from_ref(&failed),
        "one write, of the end"
    );
    assert_eq!(
        store
            .get(id())
            .await
            .unwrap()
            .map(|found| found.record.status),
        Some(failed)
    );
    assert_eq!(engine.0.load(Ordering::SeqCst), 0, "the engine was asked");
    let heard = page.next().now_or_never().flatten();
    assert_eq!(
        heard,
        Some(UiEvent::OperationFailed {
            operation: "00000000-0000-0000-0000-000000000001".to_owned(),
            code: ErrorCode::SecretMissing,
            args: vec![
                MsgArg::Text("password".to_owned()),
                MsgArg::Text("ladderback/demo".to_owned()),
            ],
            finished_at: t(9).to_string(),
            warnings: Vec::new(),
        })
    );
}

/// A backup the log held as queued from before the daemon stopped, whose
/// start is refused when the next start takes it up again, ends failed with
/// the refusal: one write, of the end, under its own ID, trigger and queue
/// time, never started, and announced as any failed operation (§5, decision
/// 73). The engine is never asked.
#[tokio::test]
async fn a_resumed_backup_refused_before_it_runs_is_written_once_as_failed_and_announced() {
    use api::{ErrorCode, UiEvent};
    use app::event_bus::BroadcastEventBus;
    use app::ports::EventBus;
    use domain::execution::refusal::SettingRefusal;

    let store = Arc::new(Journal::default());
    let engine = Arc::new(NeverAsked::default());
    let bus = Arc::new(BroadcastEventBus::new());
    let mut page = bus.subscribe().await;
    let target = Target {
        plan: Some(domain::PlanId::parse("home").unwrap()),
        repository: None,
    };
    let queued = Operation::queue(
        id(),
        OperationKind::Backup,
        Trigger::Retry,
        target.clone(),
        t(1),
    );
    let reason = FailureReason::SecretRefused {
        field: "password".to_owned(),
        refusal: SettingRefusal::SecretMissing {
            source: "/srv/demo-password".to_owned(),
        },
    };
    // An auto-advancing clock, so a wait before the first write moves it
    // and fails the test at once instead of hanging on a stopped clock.
    let clock = Arc::new(FakeClock::auto_advancing(t(9)));
    let finished = RunOperation::new(engine.clone(), clock.clone(), store.clone())
        .with_events(bus)
        .end_resumed(queued, reason.clone())
        .await
        .finished;
    assert_eq!(
        app::ports::Clock::now(&*clock),
        t(9),
        "the first write waited for nothing"
    );

    let failed = OperationStatus::Failed { reason };
    assert_eq!(finished.operation.id(), id());
    assert_eq!(finished.operation.status(), &failed);
    assert_eq!(finished.operation.trigger(), &Trigger::Retry);
    assert_eq!(finished.operation.target(), &target);
    assert_eq!(finished.operation.queued_at(), t(1));
    assert_eq!(finished.operation.started_at(), None);
    assert_eq!(finished.operation.finished_at(), Some(t(9)));
    assert!(finished.result.is_none());
    assert!(finished.recording_errors.is_empty());
    assert_eq!(
        store.writes(),
        std::slice::from_ref(&failed),
        "one write, of the end"
    );
    assert_eq!(engine.0.load(Ordering::SeqCst), 0, "the engine was asked");
    let heard = page.next().now_or_never().flatten();
    assert!(
        matches!(
            heard,
            Some(UiEvent::OperationFailed {
                code: ErrorCode::SecretMissing,
                ..
            })
        ),
        "{heard:?}"
    );
}

/// A backup left queued, refused for a secret.
fn refused_queued_backup() -> (Operation, FailureReason) {
    let queued = Operation::queue(
        id(),
        OperationKind::Backup,
        Trigger::Schedule,
        Target {
            plan: Some(domain::PlanId::parse("home").unwrap()),
            repository: None,
        },
        t(1),
    );
    let reason = FailureReason::SecretRefused {
        field: "password".to_owned(),
        refusal: domain::execution::refusal::SettingRefusal::SecretMissing {
            source: "/srv/demo-password".to_owned(),
        },
    };
    (queued, reason)
}

/// The end of a backup left queued that the log refuses at first is
/// written again, `END_WRITE_SPACING` apart, until the log takes it, and
/// announced once, after the write that took (#1250): left unwritten, it
/// would show as queued with nothing to run or cancel it.
#[tokio::test]
async fn a_resumed_backups_end_the_log_refuses_at_first_is_written_again_and_announced_once() {
    use app::event_bus::BroadcastEventBus;
    use app::execution::END_WRITE_SPACING;
    use app::ports::{Clock, EventBus};

    let store = Arc::new(Flaky::refusing(
        2,
        StoreError::Unavailable {
            detail: "the database is locked".to_owned(),
        },
    ));
    let clock = Arc::new(FakeClock::auto_advancing(t(9)));
    let bus = Arc::new(BroadcastEventBus::new());
    let mut page = bus.subscribe().await;
    let (queued, reason) = refused_queued_backup();

    let ended = RunOperation::new(
        Arc::new(NeverAsked::default()),
        clock.clone(),
        store.clone(),
    )
    .with_events(bus)
    .end_resumed(queued, reason.clone())
    .await;

    assert!(ended.written, "the log took the end");
    assert_eq!(ended.finished.recording_errors.len(), 2);
    assert_eq!(store.writes.load(Ordering::SeqCst), 3, "three writes");
    assert_eq!(
        clock.now(),
        t(9) + END_WRITE_SPACING + END_WRITE_SPACING,
        "each write again waited its spacing"
    );
    let kept = store
        .inner
        .get(id())
        .await
        .unwrap()
        .expect("the end is kept");
    assert_eq!(kept.record.status, OperationStatus::Failed { reason });
    assert_eq!(ended.finished.operation.finished_at(), Some(t(9)));
    assert!(
        matches!(
            page.next().now_or_never().flatten(),
            Some(api::UiEvent::OperationFailed { .. })
        ),
        "the end is announced"
    );
    assert!(
        page.next().now_or_never().is_none(),
        "the end is announced once"
    );
}

/// The end of a backup left queued that the log never takes is not
/// announced: the operation stays queued for the next start, which ends
/// and announces it then, so it is announced once (#522). The log is
/// asked `END_WRITE_RETRIES` times more, then given up on (#1250).
#[tokio::test]
async fn a_resumed_backups_end_the_log_never_takes_is_not_announced() {
    use app::event_bus::BroadcastEventBus;
    use app::execution::END_WRITE_RETRIES;
    use app::ports::EventBus;

    let store = Arc::new(Flaky::broken(StoreError::Unavailable {
        detail: "the disk is full".to_owned(),
    }));
    let bus = Arc::new(BroadcastEventBus::new());
    let mut page = bus.subscribe().await;
    let (queued, reason) = refused_queued_backup();

    let ended = RunOperation::new(
        Arc::new(NeverAsked::default()),
        Arc::new(FakeClock::auto_advancing(t(9))),
        store.clone(),
    )
    .with_events(bus)
    .end_resumed(queued, reason.clone())
    .await;

    let tries = usize::try_from(END_WRITE_RETRIES).unwrap() + 1;
    assert!(!ended.written, "the log never took the end");
    assert_eq!(store.writes.load(Ordering::SeqCst), tries);
    assert_eq!(ended.finished.recording_errors.len(), tries);
    assert_eq!(
        ended.finished.operation.status(),
        &OperationStatus::Failed { reason }
    );
    assert!(page.next().now_or_never().is_none(), "nothing is announced");
}

/// A backup to a repository whose ID its entry doesn't record yet.
fn first_backup_job() -> Job {
    use app::ports::BackupJob;
    use domain::execution::plan_tags::PlanTags;
    use domain::planning::SourceFilter;
    use domain::{AgentId, PlanId};

    Job::Backup(BackupJob {
        repository: RepositoryAccess {
            repository: "/srv/demo/repo".to_owned(),
            repo_hot: None,
            password: SecretValue::new("demo-password"),
            options: BTreeMap::new(),
            options_hot: BTreeMap::new(),
            options_cold: BTreeMap::new(),
            secrets: Vec::new(),
            id: None,
            entry: None,
        },
        sources: vec!["/home/demo".to_owned()],
        tags: PlanTags::new(
            PlanId::parse("demo-plan").unwrap(),
            AgentId::from_uuid(Uuid::from_u128(9)),
        ),
        extra_tags: Vec::new(),
        label: None,
        host: None,
        filter: SourceFilter::default(),
        left_out: Vec::new(),
        deadline_budget: SignedDuration::from_hours(1),
        latest_deadline: None,
    })
}

/// A backup is among the backups a heartbeat names from before its engine
/// is asked until it ends, with no repository until its engine says which
/// it opened (§7.3, layer 2; §16, decision 166). Other jobs aren't.
#[tokio::test]
async fn a_backup_is_named_running_from_its_start_to_its_end() {
    use app::running::RunningBackups;
    use domain::maintenance::RunningBackup;

    let engine = Arc::new(Live::new());
    let running = Arc::new(RunningBackups::new());
    let use_case = RunOperation::new(
        engine.clone(),
        Arc::new(FakeClock::new(t(0))),
        Arc::new(InMemoryOperationStore::new()),
    )
    .with_running(running.clone());
    let named = |repository| {
        Some(vec![RunningBackup {
            op_id: id(),
            repository,
        }])
    };
    // Gives the run its turns until `listed` changes from `was`, a bounded
    // number of times.
    let after = |was: Option<Vec<RunningBackup>>| {
        let running = running.clone();
        async move {
            for _ in 0..1_000 {
                if running.listed() != was {
                    return running.listed();
                }
                tokio::task::yield_now().await;
            }
            panic!("the running backups stayed {was:?}");
        }
    };
    let watch = async {
        assert_eq!(
            after(Some(Vec::new())).await,
            named(None),
            "named before it opened"
        );
        engine.send(EngineEvent::Started {
            index_read_at: t(0),
            repository: Some(repository()),
        });
        assert_eq!(after(named(None)).await, named(Some(repository())));
        engine.send(succeeded());
    };
    let (finished, ()) = futures::join!(
        use_case.run(id(), Trigger::Manual, first_backup_job(), future::pending()),
        watch
    );
    assert!(finished.operation.status().is_finished());
    assert_eq!(running.listed(), Some(Vec::new()), "gone once it ended");

    let scripted = RunOperation::new(
        Arc::new(Scripted::new(vec![started(), succeeded()])),
        Arc::new(FakeClock::new(t(0))),
        Arc::new(InMemoryOperationStore::new()),
    )
    .with_running(running.clone());
    scripted
        .run(id(), Trigger::Manual, identify_job(), future::pending())
        .await;
    assert_eq!(running.listed(), Some(Vec::new()), "an identify isn't");
}

/// A copy of the database that never ends, as one stuck on a disk that
/// stopped answering would, and says when it began.
struct Hanging {
    began: Mutex<Option<oneshot::Sender<()>>>,
}

#[async_trait]
impl app::ports::DailyCopy for Hanging {
    async fn taken_at(&self) -> Result<Option<Timestamp>, app::ports::DailyCopyError> {
        Ok(None)
    }

    async fn take(&self) -> Result<(), app::ports::DailyCopyError> {
        if let Some(began) = self.began.lock().unwrap().take() {
            let _ = began.send(());
        }
        future::pending().await
    }
}

/// A backup of the data folder canceled while it copies the database ends
/// canceled at once, without waiting for the copy, and its engine is never
/// asked (§16, decision 192).
#[tokio::test]
async fn a_backup_canceled_while_it_copies_the_database_ends_canceled() {
    use app::data_folder::CopyBeforeBackup;
    use app::fakes::FakeSources;
    use domain::execution::data_folder::DataFolder;

    let (began, copying) = oneshot::channel();
    let copy = Arc::new(CopyBeforeBackup {
        folder: DataFolder::new("/home/demo/.local/share/ladderback".into(), None),
        copies: Arc::new(Hanging {
            began: Mutex::new(Some(began)),
        }),
        sources: Arc::new(FakeSources),
        reports: Arc::new(|_| {}),
    });
    let engine = Arc::new(Live::new());
    let use_case = RunOperation::new(engine.clone(), Arc::new(FakeClock::new(t(0))), log())
        .with_database_copy(copy);
    let (cancel, canceled) = oneshot::channel::<()>();
    let running = tokio::spawn(async move {
        use_case
            .run(id(), Trigger::Manual, first_backup_job(), async move {
                let _ = canceled.await;
            })
            .await
    });
    copying.await.expect("the copy began");
    cancel.send(()).expect("the run listens for a cancel");

    let op = finished(running).await.operation;
    assert_eq!(op.status(), &OperationStatus::Canceled);
    assert_eq!(op.started_at(), None);
    assert_eq!(engine.stops(), 0, "the engine was never asked");
}

/// A backup of the data folder that a before-hook stops takes no copy of
/// the database: the copy is the last step before its engine is asked
/// (§16, decision 192).
#[tokio::test]
async fn a_backup_a_before_hook_stops_takes_no_copy_of_the_database() {
    use app::data_folder::CopyBeforeBackup;
    use app::fakes::{FakeHookRunner, FakeSources, InMemoryDailyCopy, Scripted};
    use app::ports::HookSetup;
    use domain::execution::data_folder::DataFolder;
    use domain::planning::{HookEntry, Hooks, OnFailure};
    use domain::{PlanId, RepositoryAlias};

    let clock = Arc::new(FakeClock::new(t(0)));
    let copies = Arc::new(InMemoryDailyCopy::new(clock.clone()));
    let copy = Arc::new(CopyBeforeBackup {
        folder: DataFolder::new("/home/demo/.local/share/ladderback".into(), None),
        copies: copies.clone(),
        sources: Arc::new(FakeSources),
        reports: Arc::new(|_| {}),
    });
    let hooks = Arc::new(FakeHookRunner::new());
    hooks.script("stop", Scripted::fails_with(1));
    let setup = HookSetup {
        agent: Hooks::default(),
        repository: Hooks::default(),
        plan: Hooks {
            run_before: vec![HookEntry::new("stop", ["demo"], OnFailure::Error).unwrap()],
            ..Hooks::default()
        },
        plan_id: PlanId::parse("demo-plan").unwrap(),
        repository_alias: RepositoryAlias::parse("nas").unwrap(),
        redactor: Default::default(),
    };
    let engine = Arc::new(Live::new());
    let use_case = RunOperation::new(engine, clock, log())
        .with_hooks(hooks, setup)
        .with_database_copy(copy);

    let finished = use_case
        .run(id(), Trigger::Manual, first_backup_job(), future::pending())
        .await;

    assert_matches!(finished.operation.status(), OperationStatus::Failed { .. });
    assert_eq!(copies.taken(), Vec::<Timestamp>::new());
}

/// A backup of the data folder canceled while a before-hook runs takes no
/// copy of the database and never asks its engine: the cancel, already
/// there when the copy's turn comes, wins over the copy (§16, decision 192).
#[tokio::test]
async fn a_backup_canceled_during_a_before_hook_takes_no_copy_of_the_database() {
    use app::data_folder::CopyBeforeBackup;
    use app::fakes::{FakeHookRunner, FakeSources, InMemoryDailyCopy};
    use app::ports::{HookOutcome, HookOutput, HookSetup, HookStatus};
    use domain::execution::data_folder::DataFolder;
    use domain::planning::{HookEntry, Hooks, OnFailure};
    use domain::{PlanId, RepositoryAlias};

    let clock = Arc::new(FakeClock::new(t(0)));
    let copies = Arc::new(InMemoryDailyCopy::new(clock.clone()));
    let copy = Arc::new(CopyBeforeBackup {
        folder: DataFolder::new("/home/demo/.local/share/ladderback".into(), None),
        copies: copies.clone(),
        sources: Arc::new(FakeSources),
        reports: Arc::new(|_| {}),
    });
    let (cancel, canceled) = oneshot::channel::<()>();
    let cancel = Mutex::new(Some(cancel));
    let hooks = Arc::new(FakeHookRunner::new());
    hooks.simulate("prepare", move |_, _| {
        if let Some(cancel) = cancel.lock().unwrap().take() {
            cancel.send(()).expect("the run listens for a cancel");
        }
        HookOutcome {
            status: HookStatus::Succeeded,
            stdout: HookOutput::default(),
            stderr: HookOutput::default(),
            priority_refused: Vec::new(),
        }
    });
    let setup = HookSetup {
        agent: Hooks::default(),
        repository: Hooks::default(),
        plan: Hooks {
            run_before: vec![HookEntry::new("prepare", ["demo"], OnFailure::Error).unwrap()],
            ..Hooks::default()
        },
        plan_id: PlanId::parse("demo-plan").unwrap(),
        repository_alias: RepositoryAlias::parse("nas").unwrap(),
        redactor: Default::default(),
    };
    let engine = Arc::new(Live::new());
    let use_case = RunOperation::new(engine.clone(), clock, log())
        .with_hooks(hooks, setup)
        .with_database_copy(copy);

    let finished = use_case
        .run(id(), Trigger::Manual, first_backup_job(), async move {
            let _ = canceled.await;
        })
        .await;

    assert_eq!(finished.operation.status(), &OperationStatus::Canceled);
    assert_eq!(copies.taken(), Vec::<Timestamp>::new());
    assert_eq!(engine.stops(), 0, "the engine was never asked");
}

/// A hook the system didn't lower runs on at the priority it started with,
/// and the operation says so: one `priority-not-lowered` warning for each
/// part refused, naming the part and a closed reason, never the system's
/// own words, for a before-hook and an ending one alike (§16, decision 209;
/// #2064).
#[tokio::test]
async fn each_part_of_a_hooks_priority_the_system_refused_is_a_warning() {
    use app::fakes::FakeHookRunner;
    use app::ports::{
        HookOutcome, HookOutput, HookSetup, HookStatus, PriorityPart, PriorityRefusal,
        RefusalReason,
    };
    use domain::planning::{HookEntry, Hooks, OnFailure};
    use domain::{PlanId, RepositoryAlias};

    let hooks = Arc::new(FakeHookRunner::new());
    hooks.simulate("lowered", |_, _| HookOutcome {
        status: HookStatus::Succeeded,
        stdout: HookOutput::default(),
        stderr: HookOutput::default(),
        priority_refused: vec![
            PriorityRefusal {
                part: PriorityPart::Processor,
                reason: RefusalReason::ToolMissing,
                detail: "/usr/bin/nice isn't installed".to_owned(),
            },
            PriorityRefusal {
                part: PriorityPart::BackgroundPolicy,
                reason: RefusalReason::TimedOut,
                detail: "taskpolicy didn't end within 2 s".to_owned(),
            },
        ],
    });
    let entry = || HookEntry::new("lowered", ["demo"], OnFailure::Error).unwrap();
    let setup = HookSetup {
        agent: Hooks::default(),
        repository: Hooks::default(),
        plan: Hooks {
            run_before: vec![entry()],
            run_finally: vec![entry()],
            ..Hooks::default()
        },
        plan_id: PlanId::parse("demo-plan").unwrap(),
        repository_alias: RepositoryAlias::parse("nas").unwrap(),
        redactor: Default::default(),
    };
    let finished = RunOperation::new(
        Arc::new(Scripted::new(vec![started(), succeeded()])),
        Arc::new(FakeClock::new(t(0))),
        log(),
    )
    .with_hooks(hooks, setup)
    .run(id(), Trigger::Manual, fake_job(None), future::pending())
    .await;

    assert_eq!(
        finished.operation.status(),
        &OperationStatus::SucceededWithWarnings
    );
    let warning = |item: &str, detail: &str| Warning {
        kind: WarningKind::PriorityNotLowered,
        item: Some(item.to_owned()),
        during: "hook".to_owned(),
        detail: detail.to_owned(),
    };
    let both = [warning("cpu", "tool-missing"), warning("disk", "timed-out")];
    assert_eq!(
        finished.operation.warnings(),
        [both.clone(), both].concat().as_slice()
    );
}
