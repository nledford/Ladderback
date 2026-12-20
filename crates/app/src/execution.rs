//! Execution use cases.

use std::num::NonZeroU32;
use std::pin::pin;
use std::sync::Arc;

use domain::execution::deadline::Deadline;
use domain::execution::full_disk_access::FullDiskAccess;
use domain::execution::{
    FailureReason, HookEnd, HookLevel, HookPlace, Operation, OperationKind, OperationStatus,
    Target, Trigger, Warning, WarningKind,
};
use domain::planning::{HookEntry, OnFailure, Source};
use domain::{OperationId, RepositoryAlias, RepositoryId, SignedDuration, SnapshotId, Timestamp};
use futures::future::{BoxFuture, Fuse, FusedFuture};
use futures::{FutureExt, StreamExt, select_biased};

use crate::announce::{announce_end, announce_queued, announce_start, hook_warning};
use crate::data_folder::CopyBeforeBackup;
use crate::full_disk_access::FullDiskAccessCheck;
use crate::log_write::save_within_bound;
use crate::ports::{
    Clock, Engine, EngineEvent, EngineResult, EventBus, HookContext, HookOutcome, HookPhase,
    HookRunner, HookSetup, HookStatus, Job, JobControl, OperationStore, RunningJob, StoreError,
};
use crate::queue::Place;
use crate::running::RunningBackups;

/// Runs one operation on the engine and records its lifecycle in the
/// operation log: queued now, running once the engine starts, then finished
/// as the engine reports. Each write is the whole operation as it stands, so
/// a write the log refused is made good by the next one.
///
/// - Canceling stops the engine and records the operation as canceled.
/// - A job with a deadline budget gets a deadline once the engine reports
///   when it read the index; still running then, the engine is stopped, with
///   its grace period, and the operation fails with `DeadlinePassed` (I3). The
///   engine enforces the same deadline itself, so either side may notice
///   first; an engine that reports it is given the grace period too. A backup
///   that archives winds down in it, saving the index of what it wrote, and
///   starts no snapshot write; one already writing its snapshot finishes it
///   (§4.1).
/// - An engine that breaks the [`Engine`] contract fails the operation rather
///   than leaving it running: a stream that ends without a result counts as an
///   engine exit, and an event out of order as a protocol failure.
/// - The log never decides how an operation ends (backups never depend on
///   the database, §9): a write it refuses is reported in
///   [`Finished::recording_errors`] and nothing else changes.
/// - With a bus ([`Self::with_events`]) the run announces how the operation
///   ended, once, after the ending hooks and the last write to the log, so a
///   page that reads the history on the news finds the end there; a cancel
///   is announced too, for the hub's report (§4.4, §7.2).
pub struct RunOperation {
    engine: Arc<dyn Engine>,
    clock: Arc<dyn Clock>,
    store: Arc<dyn OperationStore>,
    hooks: Option<HookPlan>,
    events: Option<Arc<dyn EventBus>>,
    full_disk_access: Option<Arc<FullDiskAccessCheck>>,
    /// The fresh copy of the database a backup of the data folder takes at
    /// its start (§16, decision 192).
    database_copy: Option<Arc<CopyBeforeBackup>>,
    /// The backups the machine runs, which its heartbeat names.
    running: Option<Arc<RunningBackups>>,
    /// Who prunes a backup's repository, which its deadline follows
    /// (decision 257).
    pruners: Option<Arc<crate::who_prunes::WhoPrunes>>,
}

/// The runner and the three levels of hooks one run wraps (§6.1).
struct HookPlan {
    runner: Arc<dyn HookRunner>,
    setup: HookSetup,
}

/// An operation that is recorded as queued and waits to be run, with the job
/// it runs: what [`RunOperation::queue`] hands to [`RunOperation::run_queued`].
/// Dropping it unrun leaves the operation queued in the log for good.
#[must_use = "a queued operation that is never run stays queued in the log"]
pub struct Queued {
    run: Run,
    job: Job,
    /// Attached when the run starts ([`Self::with_warnings`]).
    warnings: Vec<Warning>,
}

impl Queued {
    /// `operation`, which the log already holds as queued, with the job it
    /// runs: a backup queued before the daemon stopped, taken up again by the
    /// persistent queue (§5, decision 73). Nothing is recorded: the log has
    /// it as it was queued, so it keeps its ID, trigger and queue time.
    pub fn resumed(operation: Operation, job: Job) -> Self {
        Self {
            run: Run {
                operation,
                result: None,
                recording_errors: Vec::new(),
                stopped_by_hook: false,
            },
            job,
            warnings: Vec::new(),
        }
    }

    /// The run with `warnings` it carries from its start: what reading the
    /// job's secrets told (#386). They are attached when the run starts, not
    /// here, so the queued row holds none and a run the queue takes up again,
    /// which reads its secrets anew, carries them once.
    pub fn with_warnings(self, warnings: Vec<Warning>) -> Self {
        Self { warnings, ..self }
    }
}

/// How the write that says an operation is running ended, or what cut it
/// short.
enum Written {
    Saved(Result<(), StoreError>),
    Canceled,
    DeadlinePassed,
}

/// How a run ended: the operation as it finished, what the engine reported
/// when it succeeded, and what went wrong writing the operation log.
#[derive(Debug)]
pub struct Finished {
    pub operation: Operation,
    /// Set only when the operation accepted the engine's result: one the
    /// operation refused (a protocol violation) isn't kept.
    pub result: Option<EngineResult>,
    /// One for each write the log refused or never answered: a run writes at
    /// most four times. The last of them has no write after it to make it
    /// good.
    pub recording_errors: Vec<StoreError>,
    /// Why the stats a check reads before its end is recorded couldn't be
    /// read or kept (§16, decision 104); `None` for every other run. The
    /// daemon notes it in its log, and the check's own outcome stands.
    pub stats_failed: Option<crate::stats::StatsError>,
}

/// How many times the end of a backup the log held as queued is written
/// again when the log refuses it ([`RunOperation::end_resumed`]).
pub const END_WRITE_RETRIES: u32 = 3;

/// How long [`RunOperation::end_resumed`] waits before it writes a refused
/// end again.
pub const END_WRITE_SPACING: SignedDuration = SignedDuration::from_secs(15);

/// How [`RunOperation::end_resumed`] ended a backup the log held as queued:
/// the operation as it ended, and whether the log took the end.
#[derive(Debug)]
pub struct ResumedEnd {
    pub finished: Finished,
    pub written: bool,
}

/// A run in progress.
struct Run {
    operation: Operation,
    result: Option<EngineResult>,
    recording_errors: Vec<StoreError>,
    /// A before-hook with `on-failure = error` stopped the run before the
    /// engine: only the finally-hooks still run.
    stopped_by_hook: bool,
}

impl RunOperation {
    pub fn new(
        engine: Arc<dyn Engine>,
        clock: Arc<dyn Clock>,
        store: Arc<dyn OperationStore>,
    ) -> Self {
        Self {
            engine,
            clock,
            store,
            hooks: None,
            events: None,
            full_disk_access: None,
            database_copy: None,
            running: None,
            pruners: None,
        }
    }

    /// Runs the agent, repository and plan hooks of `setup` around the
    /// operation (§6.1): before-hooks before the engine, after-hooks on
    /// success, failed-hooks on failure, finally-hooks either way.
    pub fn with_hooks(mut self, runner: Arc<dyn HookRunner>, setup: HookSetup) -> Self {
        self.hooks = Some(HookPlan { runner, setup });
        self
    }

    /// Announces how each operation ends on `events` (§4.4): once, after the
    /// ending hooks and the last write to the log, whether the log took that
    /// write or not.
    pub fn with_events(mut self, events: Arc<dyn EventBus>) -> Self {
        self.events = Some(events);
        self
    }

    /// Runs `check`'s Full Disk Access probe before each backup, and records
    /// each warning as what it found explains it (§16, decision 115): a
    /// source item the system refused while the grant was missing gets the
    /// grant's own warning.
    pub fn with_full_disk_access(mut self, check: Arc<FullDiskAccessCheck>) -> Self {
        self.full_disk_access = Some(check);
        self
    }

    /// Takes a fresh copy of the database through `copy` at the start of
    /// each backup whose sources walk the data folder, just before its
    /// engine is asked, so its snapshot holds the database as it stood then
    /// (§16, decision 192). A copy that can't be taken is a warning on the
    /// operation, and the backup goes on with the last daily copy.
    pub fn with_database_copy(mut self, copy: Arc<CopyBeforeBackup>) -> Self {
        self.database_copy = Some(copy);
        self
    }

    /// Names each backup among `running` from before its engine is asked
    /// until it ends, with the repository its engine opened once it says,
    /// so the machine's heartbeat tells its hub (§7.3, layer 2; §16,
    /// decision 166).
    pub fn with_running(mut self, running: Arc<RunningBackups>) -> Self {
        self.running = Some(running);
        self
    }

    /// A backup's deadline follows who prunes its repository, judged as
    /// it takes its turn (§7.3; decision 257). Without it, a backup keeps
    /// the budget its job carries.
    #[must_use]
    pub fn with_pruners(mut self, pruners: Arc<crate::who_prunes::WhoPrunes>) -> Self {
        self.pruners = Some(pruners);
        self
    }

    /// Runs `job`, started by `trigger`. When `cancel` completes, the
    /// operation is canceled.
    pub async fn run(
        &self,
        id: OperationId,
        trigger: Trigger,
        job: Job,
        cancel: impl Future<Output = ()> + Send,
    ) -> Finished {
        let queued = self.queue(id, trigger, job).await;
        self.run_queued(queued, cancel).await
    }

    /// Queues the operation for `job` and records it, before the engine is
    /// asked for anything: an operation that never gets going is in the
    /// history too, and a caller that answers its client first can answer
    /// with an operation the log already knows. The first write names the
    /// repository by the alias the job keeps for the log ([`Job::logged_alias`]).
    /// [`Self::run_queued`] runs it.
    pub async fn queue(&self, id: OperationId, trigger: Trigger, job: Job) -> Queued {
        let operation = Operation::queue(id, job.kind(), trigger, job.target(), self.clock.now());
        let operation = match job.entry() {
            Some(entry) => operation.with_entry(entry),
            None => operation,
        };
        let operation = match job.restored_to() {
            Some(restored_to) => operation.with_restored_to(restored_to),
            None => operation,
        };
        let operation = match job.logged_alias() {
            Some(alias) => operation.with_repository_alias(alias),
            None => operation,
        };
        let mut run = Run {
            operation,
            result: None,
            recording_errors: Vec::new(),
            stopped_by_hook: false,
        };
        if self.record(&mut run).await {
            announce_queued(self.events.as_deref(), &run.operation).await;
        }
        Queued {
            run,
            job,
            warnings: Vec::new(),
        }
    }

    /// Records a backup of `target` queued before its job is built: the hub
    /// asked for it, and its repository's secrets are read once the
    /// machine has answered (decision 176). One write, within the log's
    /// bound: the operation, and why the log didn't take it when it
    /// didn't, for the run goes on without it as any run does (§9).
    /// [`Queued::resumed`] runs it once it is built. It records the alias of
    /// the plan's repository, as [`Job::logged_alias`] does for a backup
    /// built first.
    pub async fn queue_backup(
        &self,
        id: OperationId,
        trigger: Trigger,
        target: Target,
        alias: RepositoryAlias,
    ) -> (Operation, Option<StoreError>) {
        let operation =
            Operation::queue(id, OperationKind::Backup, trigger, target, self.clock.now())
                .with_repository_alias(alias);
        let refused = save_within_bound(&*self.clock, &*self.store, &operation, None)
            .await
            .err();
        if refused.is_none() {
            announce_queued(self.events.as_deref(), &operation).await;
        }
        (operation, refused)
    }

    /// Records a backup the schedule started whose start was refused before
    /// anything ran (§5): one write, of the operation queued and failed with
    /// `reason` in the same instant, then the news that it failed, as any
    /// failed operation's. No hook runs and the engine is never asked.
    pub async fn refused(
        &self,
        id: OperationId,
        trigger: Trigger,
        target: Target,
        reason: FailureReason,
    ) -> Finished {
        let operation = Operation::refused(
            id,
            OperationKind::Backup,
            trigger,
            target,
            reason,
            self.clock.now(),
        );
        let mut run = Run {
            operation,
            result: None,
            recording_errors: Vec::new(),
            stopped_by_hook: false,
        };
        let _ = self.record(&mut run).await;
        announce_end(self.events.as_deref(), &run.operation).await;
        Finished {
            operation: run.operation,
            result: None,
            recording_errors: run.recording_errors,
            stats_failed: None,
        }
    }

    /// Ends `operation`, a backup the log held as queued, failed with
    /// `reason`: the next start took it up again (decision 73) and its
    /// start was refused before anything ran (§5), or it can't run again
    /// (decision 135). One write, of the end, written again up to
    /// [`END_WRITE_RETRIES`] times, [`END_WRITE_SPACING`] apart, while the
    /// log refuses it: left unwritten, the backup would show as queued with
    /// nothing to run or cancel it until the next start (#1250). Then the
    /// news that it failed, as [`Self::refused`], once the log took the
    /// end: one it never takes stays queued, and the next start ends and
    /// announces it then, so it is announced once (#522). No hook runs and
    /// the engine is never asked.
    pub async fn end_resumed(&self, operation: Operation, reason: FailureReason) -> ResumedEnd {
        let mut run = Run {
            operation,
            result: None,
            recording_errors: Vec::new(),
            stopped_by_hook: false,
        };
        self.fail(&mut run, reason);
        let written = self.record_end(&mut run).await;
        if written {
            announce_end(self.events.as_deref(), &run.operation).await;
        }
        ResumedEnd {
            finished: Finished {
                operation: run.operation,
                result: None,
                recording_errors: run.recording_errors,
                stats_failed: None,
            },
            written,
        }
    }

    /// Writes `run`'s end, and again, as [`Self::end_resumed`] says, while
    /// the log refuses it; each refusal is one of `run`'s recording
    /// errors. Whether the log took it.
    async fn record_end(&self, run: &mut Run) -> bool {
        for retry in 0..=END_WRITE_RETRIES {
            if retry > 0 {
                let again_at = self
                    .clock
                    .now()
                    .checked_add(END_WRITE_SPACING)
                    .unwrap_or(domain::Timestamp::MAX);
                self.clock.sleep_until(again_at).await;
            }
            match save_within_bound(&*self.clock, &*self.store, &run.operation, None).await {
                Ok(()) => return true,
                Err(error) => run.recording_errors.push(error),
            }
        }
        false
    }

    /// Runs the job of an operation [`Self::queue`] recorded, as
    /// [`Self::run`] does. What its hooks and its job log while they run is
    /// its run's log (decision 204, [`run_log::running`](crate::run_log::running)).
    pub async fn run_queued(
        &self,
        queued: Queued,
        cancel: impl Future<Output = ()> + Send,
    ) -> Finished {
        let Queued {
            mut run,
            job,
            warnings,
        } = queued;
        for warning in warnings {
            let _ = run.operation.attach_warning(warning);
        }
        let operation = run.operation.id();
        crate::run_log::running(operation, async {
            self.run_before_hooks(&mut run).await;
            if !run.stopped_by_hook {
                self.drive(&mut run, job, cancel).await;
            }
            self.run_ending_hooks(&mut run).await;
        })
        .await;
        let _ = self.record(&mut run).await;
        announce_end(self.events.as_deref(), &run.operation).await;
        Finished {
            operation: run.operation,
            result: run.result,
            recording_errors: run.recording_errors,
            stats_failed: None,
        }
    }

    /// Runs the job of an operation [`Self::queue`] recorded once `place`'s
    /// turn comes, as [`Self::run_queued`] does, and gives the place up when
    /// the run has ended (§5, the concurrency limit). A cancel that comes
    /// while it waits ends the operation canceled at once: nothing ran, so
    /// no hook runs and the engine isn't asked.
    pub async fn run_in_turn(
        &self,
        queued: Queued,
        mut place: Place,
        cancel: impl Future<Output = ()> + Send,
    ) -> Finished {
        let mut cancel = pin!(cancel.fuse());
        let turn = select_biased! {
            () = cancel => false,
            () = place.turn().fuse() => true,
        };
        let finished = if turn {
            self.run_queued(queued, cancel).await
        } else {
            self.cancel_waiting(queued).await
        };
        drop(place);
        finished
    }

    /// Ends `queued` canceled before its turn came: it records the end and
    /// announces it, as a run does, and nothing else.
    async fn cancel_waiting(&self, queued: Queued) -> Finished {
        let Queued { run, .. } = queued;
        self.end_canceled(run).await
    }

    /// Ends `operation`, a backup the log held as queued when the daemon
    /// stopped, canceled before it ran: its start waited for its keyring
    /// to be unlocked, and a cancel came first (#1221). One write, of the
    /// end, then the news, as [`Self::end_resumed`]. No hook runs and
    /// the engine is never asked.
    pub async fn cancel_resumed(&self, operation: Operation) -> Finished {
        self.end_canceled(Run {
            operation,
            result: None,
            recording_errors: Vec::new(),
            stopped_by_hook: false,
        })
        .await
    }

    /// Ends `run` canceled before anything of it ran: records the end and
    /// announces it.
    async fn end_canceled(&self, mut run: Run) -> Finished {
        self.cancel(&mut run);
        let _ = self.record(&mut run).await;
        announce_end(self.events.as_deref(), &run.operation).await;
        Finished {
            operation: run.operation,
            result: run.result,
            recording_errors: run.recording_errors,
            stats_failed: None,
        }
    }

    /// Plays the engine's events into the operation until it finishes.
    async fn drive(&self, run: &mut Run, job: Job, cancel: impl Future<Output = ()> + Send) {
        // Judged as the backup takes its turn, which is now, and held until
        // it ends: its lean keeps the lease it counts on from a release
        // (§7.3, I3; decision 257).
        let (job, latest, _leaning) = self.judge_pruner(job).await;
        let budget = job.deadline_budget();
        let ruled = crate::locations::ruled_positions(&job);
        // Run just before the backup, so a grant given since the last probe
        // counts, and one taken away does too.
        let found = match (&self.full_disk_access, &job) {
            (Some(check), Job::Backup(_)) => Some(check.check().await),
            _ => None,
        };
        let mut cancel = pin!(cancel.fuse());
        // Taken last before the engine is asked, so the snapshot holds the
        // database as it stood at the backup's start (decision 192). A
        // cancel ends the run at once, without waiting for the copy, or for
        // the sources' resolution before it, on a disk that stopped
        // answering.
        if let (Some(copy), Job::Backup(backup)) = (&self.database_copy, &job) {
            let sources: Vec<Source> = backup
                .sources
                .iter()
                .filter_map(|source| Source::parse(source).ok())
                .collect();
            let mut copied = pin!(copy.before_backup(&sources).fuse());
            select_biased! {
                () = cancel => {
                    self.cancel(run);
                    return;
                }
                warning = copied => {
                    if let Some(warning) = warning {
                        let _ = run.operation.attach_warning(warning);
                    }
                }
            }
        }
        // Named from before the engine is asked until the run ends, so a
        // heartbeat meanwhile holds other machines' prunes of the
        // repository (decision 166).
        let backing_up = match (&self.running, &job) {
            (Some(running), Job::Backup(backup)) => {
                Some(running.begin(run.operation.id(), backup.repository.id.clone()))
            }
            _ => None,
        };
        let RunningJob {
            events,
            mut control,
        } = match self.engine.run(run.operation.id(), job).await {
            Ok(running) => running,
            Err(error) => {
                self.fail(run, FailureReason::from(error));
                return;
            }
        };
        // A cancel made before the engine was up is honored at once, not
        // raced against the events the engine already has ready: the client
        // was told it was accepted.
        if (&mut cancel).now_or_never().is_some() {
            control.stop().await;
            self.cancel(run);
            return;
        }
        // Ended streams stay ended; `select_biased!` needs that guarantee.
        let mut events = events.fuse();
        let mut deadline: Option<Deadline> = None;
        let mut timer: Fuse<BoxFuture<'_, ()>> = Fuse::terminated();
        loop {
            select_biased! {
                event = events.next() => {
                    let Some(event) = event else {
                        self.fail(run, self.reason_events_ended(deadline));
                        return;
                    };
                    let is_start = matches!(event, EngineEvent::Started { .. });
                    // The repository the engine says it opened, for the news
                    // of the start: a first job knew none (decision 57).
                    let opened = match &event {
                        EngineEvent::Started { repository, .. } => repository.clone(),
                        _ => None,
                    };
                    if let (Some(backing_up), Some(opened)) = (&backing_up, &opened) {
                        backing_up.opened(opened.clone());
                    }
                    self.arm_deadline(&event, budget, latest, &mut deadline, &mut timer);
                    self.keep_result(run, &event).await;
                    self.apply(run, event, &ruled, found);
                    if run.operation.status().is_finished() {
                        stop_past_deadline(run, &mut *control).await;
                        return;
                    }
                    if is_start {
                        let announced = self
                            .announce_running(
                                run,
                                opened.as_ref(),
                                &mut *control,
                                &mut cancel,
                                &mut timer,
                            )
                            .await;
                        if !announced {
                            return;
                        }
                    }
                    // Checked on every event, so a stream that never pauses
                    // can't keep the timer from its turn.
                    if deadline.is_some_and(|d| d.has_passed(self.clock.now())) {
                        control.stop().await;
                        self.fail(run, FailureReason::DeadlinePassed);
                        return;
                    }
                }
                () = cancel => {
                    control.stop().await;
                    self.cancel(run);
                    return;
                }
                () = timer => {
                    // The engine's grace period lets a backup that archives
                    // wind down: it saves the index of what it wrote and
                    // starts no snapshot write, but finishes one it began
                    // (§4.1).
                    control.stop().await;
                    self.fail(run, FailureReason::DeadlinePassed);
                    return;
                }
            }
        }
    }

    /// A backup's pruner, judged now: the job with the budget it gives the
    /// worker from now, the latest its deadline may come whatever the index
    /// read, and its lean on the lease it counts on. Any other job, or any
    /// job without [`Self::with_pruners`], is as it came.
    async fn judge_pruner(
        &self,
        job: Job,
    ) -> (Job, Option<Timestamp>, Option<crate::leases::Leaning>) {
        let Some(pruners) = &self.pruners else {
            return (job, None, None);
        };
        match job {
            Job::Backup(mut backup) => {
                let judged = pruners
                    .judge(
                        backup.repository.entry.as_ref(),
                        backup.repository.id.as_ref(),
                    )
                    .await;
                let latest = judged.pruner.latest_deadline();
                backup.deadline_budget = judged.pruner.budget_at(self.clock.now());
                // The worker's watchdog holds to it too, wherever its index
                // read comes (decision 257).
                backup.latest_deadline = latest;
                (Job::Backup(backup), latest, judged.leaning)
            }
            other => (other, None, None),
        }
    }

    /// Why a run whose engine's events ended before it finished failed: its
    /// deadline, if that has passed, or else the engine's exit.
    fn reason_events_ended(&self, deadline: Option<Deadline>) -> FailureReason {
        match deadline {
            Some(d) if d.has_passed(self.clock.now()) => FailureReason::DeadlinePassed,
            _ => FailureReason::EngineExited { exit_code: None },
        }
    }

    /// Sets the run's deadline, once, when the engine says it read the
    /// index of a job that has a deadline budget, and the timer that fires
    /// at it.
    fn arm_deadline<'a>(
        &'a self,
        event: &EngineEvent,
        budget: Option<SignedDuration>,
        latest: Option<Timestamp>,
        deadline: &mut Option<Deadline>,
        timer: &mut Fuse<BoxFuture<'a, ()>>,
    ) {
        if let EngineEvent::Started { index_read_at, .. } = event
            && let Some(budget) = budget
            && timer.is_terminated()
        {
            let d = Deadline::after_index_read(*index_read_at, budget).no_later_than(latest);
            *deadline = Some(d);
            *timer = self.clock.sleep_until(d.at()).fuse();
        }
    }

    /// A success's result is in the log on the running operation before any
    /// ending hook runs: a backup's snapshot is written by then, so an
    /// orderly stop that ends the run in its after hooks keeps it on the
    /// record (decision 92). A result the operation can't take, as one
    /// before its start, is never written.
    async fn keep_result(&self, run: &mut Run, event: &EngineEvent) {
        if let EngineEvent::Succeeded(result) = event
            && run.operation.status() == &OperationStatus::Running
        {
            let saved =
                save_within_bound(&*self.clock, &*self.store, &run.operation, Some(result)).await;
            if let Err(error) = saved {
                run.recording_errors.push(error);
            }
        }
    }

    /// Writes the operation that has just started running, then announces
    /// it. The operation is running now. Nothing else it does changes what
    /// the log shows until it finishes, so progress and warnings aren't
    /// written one by one. A cancel or the deadline doesn't wait for the
    /// write: a log that stalls must not hold them. Either one ends the run
    /// here, and then this returns `false`.
    async fn announce_running(
        &self,
        run: &mut Run,
        opened: Option<&RepositoryId>,
        control: &mut dyn JobControl,
        mut cancel: &mut (impl FusedFuture<Output = ()> + Unpin + Send),
        mut timer: &mut Fuse<BoxFuture<'_, ()>>,
    ) -> bool {
        let written = {
            let write = save_within_bound(
                &*self.clock,
                &*self.store,
                &run.operation,
                run.result.as_ref(),
            );
            let mut write = pin!(write.fuse());
            select_biased! {
                saved = write => Written::Saved(saved),
                () = cancel => Written::Canceled,
                () = timer => Written::DeadlinePassed,
            }
        };
        match written {
            // Told only once the log has it, or has refused it: a page that
            // reads the history on the news finds the operation running
            // there (#305).
            Written::Saved(saved) => {
                if let Err(error) = saved {
                    run.recording_errors.push(error);
                }
                announce_start(self.events.as_deref(), &run.operation, opened).await;
                true
            }
            Written::Canceled => {
                control.stop().await;
                self.cancel(run);
                false
            }
            Written::DeadlinePassed => {
                control.stop().await;
                self.fail(run, FailureReason::DeadlinePassed);
                false
            }
        }
    }

    /// Applies `event` to the run's operation; `ruled` are the positions of
    /// the repository's locations that have a rule, and `found` what the Full
    /// Disk Access probe found before a backup, which explains its warnings.
    fn apply(
        &self,
        run: &mut Run,
        event: EngineEvent,
        ruled: &[u8],
        found: Option<FullDiskAccess>,
    ) {
        let at = self.clock.now();
        let applied = match event {
            // A backup queued before its repository's ID was known names
            // the repository from its start on (§9).
            EngineEvent::Started { repository, .. } => {
                run.operation.start_on(at, repository.as_ref())
            }
            EngineEvent::Progress(_) => run.operation.report_progress(),
            // A dump is a download's read, and a look at locks a listing's,
            // never run as an operation.
            EngineEvent::Dumping(_) | EngineEvent::Piece(_) | EngineEvent::Locks(_) => Ok(()),
            // Only a prune asks before it deletes, and a prune is a
            // maintenance run's (§7.3): dropped, the question refuses.
            EngineEvent::DeletionAsked(_) => Ok(()),
            EngineEvent::Warning(warning) => run.operation.record_warning(match found {
                Some(found) => found.explain(warning),
                None => warning,
            }),
            EngineEvent::Succeeded(result) => {
                let succeeded = run.operation.succeed(at);
                if succeeded.is_ok() {
                    run.result = Some(result);
                }
                succeeded
            }
            EngineEvent::Failed(reason) => run.operation.fail(reason, at),
            // A location the choice probed had no rule or one that held.
            EngineEvent::Located(record) => run
                .operation
                .record_locations(record, |position| ruled.contains(&position)),
        };
        if let Err(error) = applied {
            let transition = error.transition;
            self.fail(run, FailureReason::ProtocolViolated { transition });
        }
    }

    /// Writes the operation as it stands. A refused write, or one that
    /// stalls past [`crate::log_write::SAVE_BOUND`], is noted for the caller and nothing more; whether the log took it.
    async fn record(&self, run: &mut Run) -> bool {
        let saved = save_within_bound(
            &*self.clock,
            &*self.store,
            &run.operation,
            run.result.as_ref(),
        )
        .await;
        match saved {
            Ok(()) => true,
            Err(error) => {
                run.recording_errors.push(error);
                false
            }
        }
    }

    // `run` returns as soon as the operation finishes, so it only ever
    // cancels or fails an unfinished one; a finished one keeps the outcome
    // it already has.
    fn cancel(&self, run: &mut Run) {
        let _ = run.operation.cancel(self.clock.now());
    }

    /// Runs the before-hooks of the three levels, in §6.1's order: agent,
    /// repository, plan. A failing one ends the run before the engine
    /// starts, as its `on-failure` says: `error` fails the operation with
    /// the hook's own exit, `warn` attaches a warning and the run goes on,
    /// `ignore` changes nothing.
    async fn run_before_hooks(&self, run: &mut Run) {
        let Some(hooks) = &self.hooks else {
            return;
        };
        let setup = hooks.setup.clone();
        for (place, entry) in before_list(&setup) {
            let context = self.context(run, &setup, HookPhase::Before);
            let outcome = hooks.runner.run(entry, &context, &setup.redactor).await;
            self.priority_not_lowered(run, &outcome).await;
            if outcome.succeeded() {
                continue;
            }
            if entry.on_failure == OnFailure::Error {
                self.fail(
                    run,
                    FailureReason::HookFailed {
                        hook: Some(place),
                        ended: end_of(&outcome),
                    },
                );
                run.stopped_by_hook = true;
                return;
            }
            if entry.on_failure == OnFailure::Warn {
                self.warn(run, HookPhase::Before, &outcome).await;
            }
        }
    }

    /// Runs the after-hooks on success or the failed-hooks on failure, then
    /// the finally-hooks of the three levels, in §6.1's order: plan,
    /// repository, agent. None of them changes how a finished operation
    /// ended: a hook that failed with `error` or `warn` attaches a warning,
    /// and `ignore` changes nothing.
    async fn run_ending_hooks(&self, run: &mut Run) {
        let Some(hooks) = &self.hooks else {
            return;
        };
        let setup = hooks.setup.clone();
        let status = run.operation.status().clone();
        let phase = ending_phase(&status, run.stopped_by_hook);
        if let Some(phase) = phase {
            for entry in ending_list(&setup, phase) {
                let context = self.context(run, &setup, phase);
                let outcome = hooks.runner.run(entry, &context, &setup.redactor).await;
                self.priority_not_lowered(run, &outcome).await;
                if !outcome.succeeded() && entry.on_failure != OnFailure::Ignore {
                    self.warn(run, phase, &outcome).await;
                }
            }
        }
        for entry in ending_list(&setup, HookPhase::Finally) {
            let context = self.context(run, &setup, HookPhase::Finally);
            let outcome = hooks.runner.run(entry, &context, &setup.redactor).await;
            self.priority_not_lowered(run, &outcome).await;
            if !outcome.succeeded() && entry.on_failure != OnFailure::Ignore {
                self.warn(run, HookPhase::Finally, &outcome).await;
            }
        }
    }

    /// The context every hook of `phase` runs in. After success the
    /// snapshot is known; after a failure its code is.
    fn context(&self, run: &Run, setup: &HookSetup, phase: HookPhase) -> HookContext {
        HookContext {
            phase,
            plan: setup.plan_id.clone(),
            repository: setup.repository_alias.clone(),
            operation: run.operation.id(),
            snapshot: run.result.as_ref().and_then(snapshot_of),
            error: match run.operation.status() {
                OperationStatus::Failed { reason }
                    if phase == HookPhase::Failed || phase == HookPhase::Finally =>
                {
                    Some(reason.code().to_owned())
                }
                _ => None,
            },
        }
    }

    /// Attaches a hook's failure as a warning, with how it ended and no
    /// English: a code's own words are the renderer's business (§8.4). An
    /// open page is told of it as it happens, as it is of an engine's
    /// warning (#369).
    async fn warn(&self, run: &mut Run, phase: HookPhase, outcome: &HookOutcome) {
        let warning = Warning {
            kind: WarningKind::Hook,
            item: None,
            during: phase.as_env().to_owned(),
            detail: outcome_detail(outcome),
        };
        if run.operation.attach_warning(warning).is_err() {
            return;
        }
        if let Some(events) = &self.events {
            let exit_code = end_of(outcome).and_then(HookEnd::exit_code);
            events
                .publish(hook_warning(run.operation.id(), phase, exit_code))
                .await;
        }
    }

    /// Attaches a warning for each part of the agent's priority the system
    /// didn't lower for a hook, which ran on at the priority it started
    /// with for that part (§16, decision 209; #2064), and tells an open
    /// page of each. The refusals alone decide: the port leaves them empty
    /// for a hook that never started.
    async fn priority_not_lowered(&self, run: &mut Run, outcome: &HookOutcome) {
        for refusal in &outcome.priority_refused {
            let warning = Warning {
                kind: WarningKind::PriorityNotLowered,
                item: Some(refusal.part.code().to_owned()),
                during: "hook".to_owned(),
                detail: refusal.reason.code().to_owned(),
            };
            let news = crate::announce::operation_warning(run.operation.id(), &warning);
            if run.operation.attach_warning(warning).is_err() {
                return;
            }
            if let Some(events) = &self.events {
                events.publish(news).await;
            }
        }
    }

    fn fail(&self, run: &mut Run, reason: FailureReason) {
        let _ = run.operation.fail(reason, self.clock.now());
    }
}

/// Stops the engine of a run that has just finished, if it finished by
/// passing its deadline. A result stands even past the deadline: the
/// snapshot it reports was written already. Dropping the job stops whatever
/// the engine still runs, but for a backup the engine stopped at its
/// deadline, which may still be saving the index of its packs or finishing a
/// snapshot write it began before the deadline.
async fn stop_past_deadline(run: &Run, control: &mut dyn JobControl) {
    if matches!(
        run.operation.status(),
        OperationStatus::Failed {
            reason: FailureReason::DeadlinePassed
        }
    ) {
        control.stop().await;
    }
}

/// The before-hooks of the three levels in §6.1's order: agent,
/// repository, plan, each with its place in its level's list.
fn before_list(setup: &HookSetup) -> impl Iterator<Item = (HookPlace, &'_ HookEntry)> {
    placed(HookLevel::Agent, &setup.agent.run_before)
        .chain(placed(HookLevel::Repository, &setup.repository.run_before))
        .chain(placed(HookLevel::Plan, &setup.plan.run_before))
}

/// The hooks of `level`'s `list`, each with its place in it, counted from 1.
fn placed(level: HookLevel, list: &[HookEntry]) -> impl Iterator<Item = (HookPlace, &HookEntry)> {
    list.iter().enumerate().map(move |(index, entry)| {
        let index = u32::try_from(index).unwrap_or(u32::MAX);
        let position = NonZeroU32::MIN.saturating_add(index);
        (HookPlace { level, position }, entry)
    })
}

/// The `phase` hooks of the three levels in §6.1's order: plan,
/// repository, agent.
fn ending_list(setup: &HookSetup, phase: HookPhase) -> impl Iterator<Item = &'_ HookEntry> {
    let plan = match phase {
        HookPhase::After => &setup.plan.run_after,
        HookPhase::Failed => &setup.plan.run_failed,
        _ => &setup.plan.run_finally,
    };
    let repository = match phase {
        HookPhase::After => &setup.repository.run_after,
        HookPhase::Failed => &setup.repository.run_failed,
        _ => &setup.repository.run_finally,
    };
    let agent = match phase {
        HookPhase::After => &setup.agent.run_after,
        HookPhase::Failed => &setup.agent.run_failed,
        _ => &setup.agent.run_finally,
    };
    plan.iter().chain(repository).chain(agent)
}

/// Which ending list runs for `status`: the after-hooks on a success, the
/// failed-hooks on a failure, and neither when a before-hook stopped the run
/// or the operation was canceled. The finally-hooks always run.
fn ending_phase(status: &OperationStatus, stopped_by_hook: bool) -> Option<HookPhase> {
    match status {
        OperationStatus::Succeeded | OperationStatus::SucceededWithWarnings => {
            Some(HookPhase::After)
        }
        OperationStatus::Failed { .. } if !stopped_by_hook => Some(HookPhase::Failed),
        _ => None,
    }
}

/// How a failing hook ended, as its outcome reports it: `None` only for one
/// that succeeded.
fn end_of(outcome: &HookOutcome) -> Option<HookEnd> {
    match outcome.status {
        HookStatus::Failed {
            exit_code: Some(code),
        } => Some(HookEnd::Exited { code }),
        HookStatus::Failed { exit_code: None } => Some(HookEnd::Signalled),
        HookStatus::TimedOut => Some(HookEnd::TimedOut),
        HookStatus::NotStarted { .. } => Some(HookEnd::NotStarted),
        HookStatus::Succeeded => None,
    }
}

/// How a failing hook ended, as a code the renderer can describe: its exit
/// status, `timeout`, or `not-started`.
fn outcome_detail(outcome: &HookOutcome) -> String {
    match outcome.status {
        HookStatus::Failed {
            exit_code: Some(code),
        } => code.to_string(),
        HookStatus::Failed { exit_code: None } => "no-exit".to_owned(),
        HookStatus::TimedOut => "timeout".to_owned(),
        HookStatus::NotStarted { .. } => "not-started".to_owned(),
        HookStatus::Succeeded => String::new(),
    }
}

/// The snapshot a successful backup produced, when it was one.
fn snapshot_of(result: &EngineResult) -> Option<SnapshotId> {
    match result {
        EngineResult::Backup(summary) => Some(summary.snapshot.clone()),
        _ => None,
    }
}
#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use domain::execution::{
        FailureReason, Operation, OperationKind, OperationStatus, Target, Trigger, Warning,
        WarningKind,
    };
    use domain::planning::{HookEntry, Hooks, OnFailure};
    use domain::{OperationId, PlanId, RepositoryAlias, RepositoryId, SnapshotId, Timestamp};

    use super::{HookPhase, HookSetup, Run, RunOperation, ending_list, ending_phase, snapshot_of};
    use crate::fakes::{FakeClock, InMemoryOperationStore, SimulatedEngine};
    use crate::ports::{BackupSummary, EngineEvent, EngineResult};

    fn t(seconds: i64) -> Timestamp {
        Timestamp::from_second(1_800_000_000 + seconds).expect("the demo time is valid")
    }

    fn entry(name: &str) -> HookEntry {
        HookEntry::new(name, ["demo"], OnFailure::Error).expect("the demo hook is valid")
    }

    /// A setup with one named hook in every list of every level, so a list
    /// that runs the wrong phase is told apart by the program name.
    fn setup() -> HookSetup {
        let lists = |word: &str| Hooks {
            run_before: vec![entry(&format!("{word}-before"))],
            run_after: vec![entry(&format!("{word}-after"))],
            run_failed: vec![entry(&format!("{word}-failed"))],
            run_finally: vec![entry(&format!("{word}-finally"))],
        };
        HookSetup {
            agent: lists("agent"),
            repository: lists("repository"),
            plan: lists("plan"),
            plan_id: PlanId::parse("demo-plan").expect("the demo plan parses"),
            repository_alias: RepositoryAlias::parse("nas").expect("the demo alias parses"),
            redactor: Default::default(),
        }
    }

    fn use_case() -> RunOperation {
        let clock = Arc::new(FakeClock::new(t(0)));
        RunOperation::new(
            Arc::new(SimulatedEngine::new(clock.clone())),
            clock,
            Arc::new(InMemoryOperationStore::new()),
        )
    }

    fn run_of(operation: Operation) -> Run {
        Run {
            operation,
            result: None,
            recording_errors: Vec::new(),
            stopped_by_hook: false,
        }
    }

    fn operation(kind: OperationKind) -> Operation {
        Operation::queue(
            OperationId::from_uuid(uuid::Uuid::from_u128(7)),
            kind,
            Trigger::Manual,
            Target::default(),
            t(0),
        )
    }

    fn failed_run() -> Run {
        let mut op = operation(OperationKind::Backup);
        op.start(t(1)).expect("the demo operation starts");
        op.fail(FailureReason::EngineExited { exit_code: Some(1) }, t(2))
            .expect("the demo operation fails");
        run_of(op)
    }

    fn succeeded_run() -> Run {
        let mut op = operation(OperationKind::Backup);
        op.start(t(1)).expect("the demo operation starts");
        op.succeed(t(2)).expect("the demo operation succeeds");
        run_of(op)
    }

    #[test]
    fn only_the_failed_and_finally_phases_carry_the_error_code() {
        let run = failed_run();
        let setup = setup();
        let use_case = use_case();
        for phase in [
            HookPhase::Before,
            HookPhase::After,
            HookPhase::Failed,
            HookPhase::Finally,
        ] {
            let want = matches!(phase, HookPhase::Failed | HookPhase::Finally)
                .then(|| "engine-exited".to_owned());
            assert_eq!(
                use_case.context(&run, &setup, phase).error,
                want,
                "LADDERBACK_ERROR of {phase:?}"
            );
        }
    }

    #[test]
    fn no_phase_of_a_success_carries_an_error_code() {
        let run = succeeded_run();
        let setup = setup();
        let use_case = use_case();
        for phase in [
            HookPhase::Before,
            HookPhase::After,
            HookPhase::Failed,
            HookPhase::Finally,
        ] {
            assert_eq!(
                use_case.context(&run, &setup, phase).error,
                None,
                "LADDERBACK_ERROR of {phase:?}"
            );
        }
    }

    #[test]
    fn every_ending_list_holds_only_its_own_phase() {
        let setup = setup();
        for (phase, word) in [
            (HookPhase::After, "after"),
            (HookPhase::Failed, "failed"),
            (HookPhase::Finally, "finally"),
        ] {
            let ran: Vec<String> = ending_list(&setup, phase)
                .map(|entry| entry.command.program().to_owned())
                .collect();
            assert_eq!(
                ran,
                [
                    format!("plan-{word}"),
                    format!("repository-{word}"),
                    format!("agent-{word}")
                ],
                "the {word}-hooks of the three levels, in order"
            );
        }
    }

    /// A backup queued from an entry that recorded no repository ID names
    /// none until its engine starts; from its start the log names the
    /// repository the engine opened (§9).
    #[test]
    fn a_run_queued_before_its_repository_was_known_names_the_one_its_engine_opened() {
        let opened = RepositoryId::parse(&"07".repeat(32)).expect("a repository ID");
        let use_case = use_case();
        let mut run = run_of(operation(OperationKind::Backup));
        use_case.apply(
            &mut run,
            EngineEvent::Started {
                index_read_at: t(1),
                repository: Some(opened.clone()),
            },
            &[],
            None,
        );
        assert_eq!(run.operation.status(), &OperationStatus::Running);
        assert_eq!(run.operation.target().repository, Some(opened));
    }

    #[test]
    fn a_before_hook_stop_runs_neither_after_nor_failed_hooks() {
        let failed = OperationStatus::Failed {
            reason: FailureReason::EngineExited { exit_code: Some(1) },
        };
        assert_eq!(ending_phase(&failed, true), None);
        assert_eq!(ending_phase(&failed, false), Some(HookPhase::Failed));
    }

    #[test]
    fn a_success_runs_the_after_hooks_even_with_warnings() {
        assert_eq!(
            ending_phase(&OperationStatus::Succeeded, false),
            Some(HookPhase::After)
        );
        assert_eq!(
            ending_phase(&OperationStatus::SucceededWithWarnings, false),
            Some(HookPhase::After)
        );
    }

    #[test]
    fn only_a_backup_result_carries_a_snapshot() {
        let snapshot = SnapshotId::parse(&"1".repeat(64)).expect("the demo snapshot parses");
        let backup = EngineResult::Backup(BackupSummary {
            repository: RepositoryId::parse(&"1".repeat(64)).expect("the demo repository parses"),
            snapshot: snapshot.clone(),
            parent: None,
            files_new: 1,
            files_changed: 0,
            files_unmodified: 0,
            bytes_processed: Some(100),
            data_added: 10,
            data_added_packed: 5,
            error_count: 0,
        });
        assert_eq!(snapshot_of(&backup), Some(snapshot));
        assert_eq!(
            snapshot_of(&EngineResult::Fake { steps_completed: 1 }),
            None
        );
    }

    #[test]
    fn a_hook_warning_names_how_the_hook_ended() {
        use crate::ports::{HookOutcome, HookOutput, HookStatus};
        let outcome = |status: HookStatus| HookOutcome {
            status,
            stdout: HookOutput::default(),
            stderr: HookOutput::default(),
            priority_refused: Vec::new(),
        };
        assert_eq!(
            super::outcome_detail(&outcome(HookStatus::Failed { exit_code: Some(3) })),
            "3"
        );
        assert_eq!(
            super::outcome_detail(&outcome(HookStatus::Failed { exit_code: None })),
            "no-exit"
        );
        assert_eq!(
            super::outcome_detail(&outcome(HookStatus::TimedOut)),
            "timeout"
        );
        assert_eq!(
            super::outcome_detail(&outcome(HookStatus::NotStarted {
                detail: "gone".to_owned()
            })),
            "not-started"
        );
        assert_eq!(super::outcome_detail(&outcome(HookStatus::Succeeded)), "");
    }

    /// What an open page is told of a run whose plan has a failing after
    /// hook (exit 3) and a finally hook that runs out of time, both with
    /// `on-failure = "warn"`, and how the run ended. `cancel` ends the run
    /// before its engine reports anything.
    async fn told_of_hook_warnings(cancel: bool) -> (Vec<api::UiEvent>, OperationStatus) {
        use futures::{FutureExt, StreamExt};

        use crate::fakes::{FakeHookRunner, InMemoryEventBus, Scripted};
        use crate::ports::{EventBus, FakeEnd, FakeJob, Job};

        let warn = |name: &str| {
            HookEntry::new(name, ["demo"], OnFailure::Warn).expect("the demo hook is valid")
        };
        let runner = Arc::new(FakeHookRunner::new());
        runner.script("after", Scripted::fails_with(3));
        runner.script("finally", Scripted::times_out());
        let bus = Arc::new(InMemoryEventBus::new());
        let mut heard = bus.subscribe().await;
        let events = if cancel {
            Vec::new()
        } else {
            vec![
                EngineEvent::Started {
                    index_read_at: t(1),
                    repository: None,
                },
                EngineEvent::Succeeded(backup_result()),
            ]
        };
        let use_case = RunOperation::new(
            Arc::new(Reports(events)),
            Arc::new(FakeClock::new(t(0))),
            Arc::new(InMemoryOperationStore::new()),
        )
        .with_hooks(
            runner,
            HookSetup {
                agent: Hooks::default(),
                repository: Hooks::default(),
                plan: Hooks {
                    run_after: vec![warn("after")],
                    run_finally: vec![warn("finally")],
                    ..Hooks::default()
                },
                plan_id: PlanId::parse("demo-plan").expect("the demo plan parses"),
                repository_alias: RepositoryAlias::parse("nas").expect("the demo alias parses"),
                redactor: Default::default(),
            },
        )
        .with_events(bus);
        let job = Job::Fake(FakeJob {
            steps: 0,
            step_delay: std::time::Duration::ZERO,
            warnings: Vec::new(),
            end: FakeEnd::Succeed,
            deadline_budget: None,
        });
        let id = OperationId::from_uuid(uuid::Uuid::from_u128(9));
        let finished = if cancel {
            use_case
                .run(id, Trigger::Manual, job, std::future::ready(()))
                .await
        } else {
            use_case
                .run(id, Trigger::Manual, job, std::future::pending::<()>())
                .await
        };
        // Every publish was awaited before the run returned, so what the
        // page was told is waiting in its queue; the stream itself never
        // ends.
        let mut warnings = Vec::new();
        while let Some(Some(event)) = heard.next().now_or_never() {
            if matches!(event, api::UiEvent::OperationWarning { .. }) {
                warnings.push(event);
            }
        }
        (warnings, finished.operation.status().clone())
    }

    #[tokio::test]
    async fn queueing_an_operation_announces_it_with_its_plan_or_repository() {
        use futures::{FutureExt, StreamExt};

        use crate::fakes::InMemoryEventBus;
        use crate::ports::{EventBus, FakeEnd, FakeJob, Job};

        let bus = Arc::new(InMemoryEventBus::new());
        let mut heard = bus.subscribe().await;
        let clock = Arc::new(FakeClock::new(t(0)));
        let use_case = RunOperation::new(
            Arc::new(SimulatedEngine::new(clock.clone())),
            clock,
            Arc::new(InMemoryOperationStore::new()),
        )
        .with_events(bus);
        let job = Job::Fake(FakeJob {
            steps: 0,
            step_delay: std::time::Duration::ZERO,
            warnings: Vec::new(),
            end: FakeEnd::Succeed,
            deadline_budget: None,
        });
        let id = OperationId::from_uuid(uuid::Uuid::from_u128(7));
        let _queued = use_case.queue(id, Trigger::Manual, job).await;
        assert_eq!(
            heard.next().now_or_never().flatten(),
            Some(api::UiEvent::OperationQueued {
                operation: id.as_uuid().hyphenated().to_string(),
                kind: "fake".to_owned(),
                plan: None,
                repository: None,
                queued_at: t(0).to_string(),
            })
        );
        let backup = OperationId::from_uuid(uuid::Uuid::from_u128(8));
        let (_operation, refused) = use_case
            .queue_backup(
                backup,
                Trigger::Manual,
                Target {
                    plan: Some(PlanId::parse("home").unwrap()),
                    repository: None,
                },
                RepositoryAlias::parse("nas").unwrap(),
            )
            .await;
        assert_eq!(refused, None);
        assert_eq!(
            heard.next().now_or_never().flatten(),
            Some(api::UiEvent::OperationQueued {
                operation: backup.as_uuid().hyphenated().to_string(),
                kind: "backup".to_owned(),
                plan: Some("home".to_owned()),
                repository: Some("nas".to_owned()),
                queued_at: t(0).to_string(),
            })
        );
    }

    /// A queued write the log refuses announces no `operation-queued`: the
    /// event says the history has the row (decision 251, rule 7).
    #[tokio::test]
    async fn a_queued_write_the_log_refuses_announces_nothing() {
        use futures::{FutureExt, StreamExt};

        use crate::fakes::InMemoryEventBus;
        use crate::ports::{EventBus, FakeEnd, FakeJob, Job};

        let bus = Arc::new(InMemoryEventBus::new());
        let mut heard = bus.subscribe().await;
        let clock = Arc::new(FakeClock::new(t(0)));
        let store = Arc::new(InMemoryOperationStore::new());
        store.refuses_saves();
        let use_case =
            RunOperation::new(Arc::new(SimulatedEngine::new(clock.clone())), clock, store)
                .with_events(bus);
        let job = Job::Fake(FakeJob {
            steps: 0,
            step_delay: std::time::Duration::ZERO,
            warnings: Vec::new(),
            end: FakeEnd::Succeed,
            deadline_budget: None,
        });
        let _queued = use_case
            .queue(
                OperationId::from_uuid(uuid::Uuid::from_u128(7)),
                Trigger::Manual,
                job,
            )
            .await;
        let (_operation, refused) = use_case
            .queue_backup(
                OperationId::from_uuid(uuid::Uuid::from_u128(8)),
                Trigger::Manual,
                Target {
                    plan: Some(PlanId::parse("home").unwrap()),
                    repository: None,
                },
                RepositoryAlias::parse("nas").unwrap(),
            )
            .await;
        assert!(refused.is_some());
        assert_eq!(heard.next().now_or_never().flatten(), None);
    }

    /// An open page is told of each hook's warning as the hook ends, with
    /// its phase and, for an exit, its status, as the history shows it
    /// (#369).
    #[tokio::test]
    async fn a_hook_warning_is_told_with_its_phase_and_its_exit_status() {
        let text = |text: &str| api::MsgArg::Text(text.to_owned());
        let warning = |args| api::UiEvent::OperationWarning {
            operation: "00000000-0000-0000-0000-000000000009".to_owned(),
            code: api::WarningCode::HookWarning,
            args,
        };
        assert_eq!(
            told_of_hook_warnings(false).await,
            (
                vec![
                    warning(vec![text("after"), text("3")]),
                    warning(vec![text("finally")]),
                ],
                OperationStatus::SucceededWithWarnings
            )
        );
    }

    /// A canceled operation keeps no warning, so a page is told of none,
    /// though its finally hook ran and failed.
    #[tokio::test]
    async fn a_hook_warning_a_canceled_operation_does_not_keep_is_not_told() {
        assert_eq!(
            told_of_hook_warnings(true).await,
            (Vec::new(), OperationStatus::Canceled)
        );
    }

    /// What an open page is told of a run whose plan has two finally
    /// hooks the system didn't lower, with `on-failure = "ignore"`: one
    /// that ran without its processor priority, and one without its disk
    /// priority whose output couldn't be read once it started, which the
    /// adapter reports as not started with its refusals kept. `cancel`
    /// ends the run before its engine reports anything.
    async fn told_of_priority_not_lowered(cancel: bool) -> (Vec<api::UiEvent>, OperationStatus) {
        use futures::{FutureExt, StreamExt};

        use crate::fakes::{FakeHookRunner, InMemoryEventBus};
        use crate::ports::{
            EventBus, FakeEnd, FakeJob, HookOutcome, HookOutput, HookStatus, Job, PriorityPart,
            PriorityRefusal, RefusalReason,
        };

        let outcome = |status: HookStatus, part| HookOutcome {
            status,
            stdout: HookOutput::default(),
            stderr: HookOutput::default(),
            priority_refused: vec![PriorityRefusal {
                part,
                reason: RefusalReason::ToolMissing,
                detail: "/usr/bin/nice isn't installed".to_owned(),
            }],
        };
        let runner = Arc::new(FakeHookRunner::new());
        runner.simulate("lowered", move |_, _| {
            outcome(HookStatus::Succeeded, PriorityPart::Processor)
        });
        runner.simulate("gone", move |_, _| {
            outcome(
                HookStatus::NotStarted {
                    detail: "gone".to_owned(),
                },
                PriorityPart::Disk,
            )
        });
        let ignore = |name: &str| {
            HookEntry::new(name, ["demo"], OnFailure::Ignore).expect("the demo hook is valid")
        };
        let bus = Arc::new(InMemoryEventBus::new());
        let mut heard = bus.subscribe().await;
        let events = if cancel {
            Vec::new()
        } else {
            vec![
                EngineEvent::Started {
                    index_read_at: t(1),
                    repository: None,
                },
                EngineEvent::Succeeded(backup_result()),
            ]
        };
        let use_case = RunOperation::new(
            Arc::new(Reports(events)),
            Arc::new(FakeClock::new(t(0))),
            Arc::new(InMemoryOperationStore::new()),
        )
        .with_hooks(
            runner,
            HookSetup {
                agent: Hooks::default(),
                repository: Hooks::default(),
                plan: Hooks {
                    run_finally: vec![ignore("lowered"), ignore("gone")],
                    ..Hooks::default()
                },
                plan_id: PlanId::parse("demo-plan").expect("the demo plan parses"),
                repository_alias: RepositoryAlias::parse("nas").expect("the demo alias parses"),
                redactor: Default::default(),
            },
        )
        .with_events(bus);
        let job = Job::Fake(FakeJob {
            steps: 0,
            step_delay: std::time::Duration::ZERO,
            warnings: Vec::new(),
            end: FakeEnd::Succeed,
            deadline_budget: None,
        });
        let id = OperationId::from_uuid(uuid::Uuid::from_u128(9));
        let finished = if cancel {
            use_case
                .run(id, Trigger::Manual, job, std::future::ready(()))
                .await
        } else {
            use_case
                .run(id, Trigger::Manual, job, std::future::pending::<()>())
                .await
        };
        let mut warnings = Vec::new();
        while let Some(Some(event)) = heard.next().now_or_never() {
            if matches!(event, api::UiEvent::OperationWarning { .. }) {
                warnings.push(event);
            }
        }
        (warnings, finished.operation.status().clone())
    }

    /// A hook the system didn't lower is told to an open page as it ends,
    /// by its part and reason, whatever its status: the port leaves the
    /// refusals empty for one that never started, so they alone decide.
    /// A canceled operation keeps no warning, so a page is told of none
    /// (#2064).
    #[tokio::test]
    async fn a_priority_not_lowered_is_told_for_each_refusal_a_hook_reports_and_a_warning_kept() {
        let text = |text: &str| api::MsgArg::Text(text.to_owned());
        let told = |part: &str| api::UiEvent::OperationWarning {
            operation: "00000000-0000-0000-0000-000000000009".to_owned(),
            code: api::WarningCode::PriorityNotLowered,
            args: vec![text(part), text("tool-missing")],
        };
        assert_eq!(
            told_of_priority_not_lowered(false).await,
            (
                vec![told("cpu"), told("disk")],
                OperationStatus::SucceededWithWarnings
            )
        );
        assert_eq!(
            told_of_priority_not_lowered(true).await,
            (Vec::new(), OperationStatus::Canceled)
        );
    }

    /// What the job's secrets told is the run's from its start, not the
    /// queued row's (#386).
    #[tokio::test]
    async fn warnings_handed_with_a_queued_run_are_attached_when_it_starts() {
        use crate::ports::{FakeEnd, FakeJob, Job, OperationStore};

        let readable = Warning {
            kind: WarningKind::SecretFileReadable,
            item: Some("/home/demo/nas-password".to_owned()),
            during: "secret".to_owned(),
            detail: "0644".to_owned(),
        };
        let clock = Arc::new(FakeClock::new(t(0)));
        let store = Arc::new(InMemoryOperationStore::new());
        let use_case = RunOperation::new(
            Arc::new(SimulatedEngine::new(clock.clone())),
            clock,
            store.clone(),
        );
        let id = OperationId::from_uuid(uuid::Uuid::from_u128(7));
        let job = Job::Fake(FakeJob {
            steps: 0,
            step_delay: std::time::Duration::ZERO,
            warnings: Vec::new(),
            end: FakeEnd::Succeed,
            deadline_budget: None,
        });
        let queued = use_case
            .queue(id, Trigger::Manual, job)
            .await
            .with_warnings(vec![readable.clone()]);
        let held = store.get(id).await.expect("the log answers");
        assert_eq!(
            held.map(|detail| detail.warnings),
            Some(Vec::new()),
            "the queued row holds none"
        );
        let finished = use_case
            .run_queued(queued, std::future::pending::<()>())
            .await;
        assert_eq!(finished.operation.warnings(), [readable]);
        assert_eq!(
            finished.operation.status(),
            &OperationStatus::SucceededWithWarnings
        );
    }

    /// A file the run's start read and its job met again, as a choice of
    /// location that reads the same password file does, is named once
    /// (#386).
    #[tokio::test]
    async fn a_readable_secret_file_met_at_the_start_and_in_the_job_is_named_once() {
        use crate::ports::{FakeEnd, FakeJob, Job};

        let readable = Warning {
            kind: WarningKind::SecretFileReadable,
            item: Some("/home/demo/nas-password".to_owned()),
            during: "secret".to_owned(),
            detail: "0644".to_owned(),
        };
        let clock = Arc::new(FakeClock::new(t(0)));
        let use_case = RunOperation::new(
            Arc::new(SimulatedEngine::new(clock.clone())),
            clock,
            Arc::new(InMemoryOperationStore::new()),
        );
        let job = Job::Fake(FakeJob {
            steps: 0,
            step_delay: std::time::Duration::ZERO,
            warnings: vec![readable.clone()],
            end: FakeEnd::Succeed,
            deadline_budget: None,
        });
        let queued = use_case
            .queue(
                OperationId::from_uuid(uuid::Uuid::from_u128(8)),
                Trigger::Manual,
                job,
            )
            .await
            .with_warnings(vec![readable.clone()]);
        let finished = use_case
            .run_queued(queued, std::future::pending::<()>())
            .await;
        assert_eq!(finished.operation.warnings(), [readable]);
        assert_eq!(finished.operation.warning_count(), 1);
    }

    #[tokio::test]
    async fn ending_hooks_attach_a_warning_only_when_not_ignored() {
        use crate::fakes::{FakeHookRunner, Scripted};

        let runner = Arc::new(FakeHookRunner::new());
        runner.script("after-error", Scripted::fails_with(4));
        runner.script("after-ignore", Scripted::fails_with(5));
        runner.script("finally-error", Scripted::fails_with(6));
        let mut plan = Hooks::default();
        plan.run_after.push(entry("after-error")); // on-failure error
        plan.run_after.push(
            HookEntry::new("after-ignore", ["demo"], OnFailure::Ignore)
                .expect("the demo hook is valid"),
        );
        plan.run_finally.push(entry("finally-error")); // on-failure error
        let use_case = use_case().with_hooks(
            runner,
            HookSetup {
                agent: Hooks::default(),
                repository: Hooks::default(),
                plan,
                plan_id: PlanId::parse("demo-plan").expect("the demo plan parses"),
                repository_alias: RepositoryAlias::parse("nas").expect("the demo alias parses"),
                redactor: Default::default(),
            },
        );
        let mut run = succeeded_run();
        use_case.run_ending_hooks(&mut run).await;
        let warnings = run.operation.warnings();
        assert_eq!(
            warnings
                .iter()
                .map(|warning| warning.detail.as_str())
                .collect::<Vec<_>>(),
            ["4", "6"],
            "the error hooks of both ending loops warn, the ignored one is silent"
        );
    }

    /// An engine whose job reports `events`, then ends.
    struct Reports(Vec<EngineEvent>);

    #[async_trait::async_trait]
    impl crate::ports::Engine for Reports {
        async fn run(
            &self,
            _: OperationId,
            _: crate::ports::Job,
        ) -> Result<crate::ports::RunningJob, crate::ports::EngineError> {
            use futures::StreamExt;
            Ok(crate::ports::RunningJob {
                events: futures::stream::iter(self.0.clone()).boxed(),
                control: Box::new(Ended),
            })
        }
    }

    struct Ended;

    #[async_trait::async_trait]
    impl crate::ports::JobControl for Ended {
        async fn stop(&mut self) {}
    }

    /// Every hook reads the log and succeeds: what it reads is what an
    /// orderly stop that came while the hook ran would find (decision 92).
    struct ReadsTheLog {
        store: Arc<InMemoryOperationStore>,
        seen: std::sync::Mutex<Vec<crate::ports::OperationRecord>>,
    }

    #[async_trait::async_trait]
    impl crate::ports::HookRunner for ReadsTheLog {
        async fn run(
            &self,
            _: &HookEntry,
            context: &crate::ports::HookContext,
            _: &domain::secrets::Redactor,
        ) -> crate::ports::HookOutcome {
            use crate::ports::OperationStore;
            let held = self.store.get(context.operation).await;
            if let Ok(Some(detail)) = held {
                self.seen.lock().unwrap().push(detail.record);
            }
            crate::ports::HookOutcome {
                status: crate::ports::HookStatus::Succeeded,
                stdout: crate::ports::HookOutput::default(),
                stderr: crate::ports::HookOutput::default(),
                priority_refused: Vec::new(),
            }
        }

        fn environment_secrets(&self) -> Vec<domain::secrets::SecretValue> {
            Vec::new()
        }
    }

    /// The log as each ending hook of a run whose engine reports `events`
    /// finds it: one after, failed and finally hook at the plan's level.
    async fn the_log_as_the_ending_hooks_find_it(
        events: Vec<EngineEvent>,
    ) -> Vec<crate::ports::OperationRecord> {
        use crate::ports::{FakeEnd, FakeJob, Job};

        let clock = Arc::new(FakeClock::new(t(0)));
        let store = Arc::new(InMemoryOperationStore::new());
        let runner = Arc::new(ReadsTheLog {
            store: Arc::clone(&store),
            seen: std::sync::Mutex::new(Vec::new()),
        });
        let plan = Hooks {
            run_before: Vec::new(),
            run_after: vec![entry("after")],
            run_failed: vec![entry("failed")],
            run_finally: vec![entry("finally")],
        };
        let use_case = RunOperation::new(Arc::new(Reports(events)), clock, store).with_hooks(
            runner.clone(),
            HookSetup {
                agent: Hooks::default(),
                repository: Hooks::default(),
                plan,
                plan_id: PlanId::parse("demo-plan").expect("the demo plan parses"),
                repository_alias: RepositoryAlias::parse("nas").expect("the demo alias parses"),
                redactor: Default::default(),
            },
        );
        let job = Job::Fake(FakeJob {
            steps: 0,
            step_delay: std::time::Duration::ZERO,
            warnings: Vec::new(),
            end: FakeEnd::Succeed,
            deadline_budget: None,
        });
        let _ = use_case
            .run(
                OperationId::from_uuid(uuid::Uuid::from_u128(9)),
                Trigger::Manual,
                job,
                std::future::pending::<()>(),
            )
            .await;
        runner.seen.lock().unwrap().clone()
    }

    fn backup_result() -> EngineResult {
        EngineResult::Backup(BackupSummary {
            repository: RepositoryId::parse(&"1".repeat(64)).expect("the demo repository parses"),
            snapshot: SnapshotId::parse(&"2".repeat(64)).expect("the demo snapshot parses"),
            parent: None,
            files_new: 1,
            files_changed: 0,
            files_unmodified: 0,
            bytes_processed: Some(100),
            data_added: 10,
            data_added_packed: 5,
            error_count: 0,
        })
    }

    /// A backup's snapshot is on its record, the operation still running,
    /// before its after hooks run: an orderly stop that ends the run in them
    /// keeps the snapshot on the record (decision 92).
    #[tokio::test]
    async fn a_backups_snapshot_is_on_its_running_record_before_its_after_hooks_run() {
        let seen = the_log_as_the_ending_hooks_find_it(vec![
            EngineEvent::Started {
                index_read_at: t(1),
                repository: None,
            },
            EngineEvent::Succeeded(backup_result()),
        ])
        .await;
        let first = seen.first().expect("the after hook read the log");
        assert_eq!(first.status, OperationStatus::Running);
        assert_eq!(first.result, Some(backup_result()));
    }

    /// A result the operation can't take, as one before its start, is never
    /// in the log: the run fails on it as a protocol violation.
    #[tokio::test]
    async fn a_result_before_the_start_is_never_in_the_log() {
        let seen =
            the_log_as_the_ending_hooks_find_it(vec![EngineEvent::Succeeded(backup_result())])
                .await;
        let first = seen.first().expect("an ending hook read the log");
        assert_eq!(first.result, None);
    }

    /// Notes which run the thread is in as the engine starts the job and
    /// each time its events are read, and as each hook runs.
    #[derive(Default)]
    struct NotesTheRun(std::sync::Mutex<Vec<(&'static str, Option<OperationId>)>>);

    impl NotesTheRun {
        fn note(&self, what: &'static str) {
            self.0
                .lock()
                .unwrap()
                .push((what, crate::run_log::current()));
        }
    }

    #[async_trait::async_trait]
    impl crate::ports::Engine for Arc<NotesTheRun> {
        async fn run(
            &self,
            _: OperationId,
            _: crate::ports::Job,
        ) -> Result<crate::ports::RunningJob, crate::ports::EngineError> {
            use futures::StreamExt;
            self.note("engine");
            let notes = Arc::clone(self);
            let mut events = vec![
                EngineEvent::Started {
                    index_read_at: t(1),
                    repository: None,
                },
                EngineEvent::Succeeded(EngineResult::Fake { steps_completed: 0 }),
            ]
            .into_iter();
            Ok(crate::ports::RunningJob {
                events: futures::stream::poll_fn(move |_| {
                    notes.note("events");
                    std::task::Poll::Ready(events.next())
                })
                .boxed(),
                control: Box::new(Ended),
            })
        }
    }

    #[async_trait::async_trait]
    impl crate::ports::HookRunner for Arc<NotesTheRun> {
        async fn run(
            &self,
            entry: &HookEntry,
            _: &crate::ports::HookContext,
            _: &domain::secrets::Redactor,
        ) -> crate::ports::HookOutcome {
            self.note(if entry.command.program() == "before" {
                "before hook"
            } else {
                "after hook"
            });
            crate::ports::HookOutcome {
                status: crate::ports::HookStatus::Succeeded,
                stdout: crate::ports::HookOutput::default(),
                stderr: crate::ports::HookOutput::default(),
                priority_refused: Vec::new(),
            }
        }

        fn environment_secrets(&self) -> Vec<domain::secrets::SecretValue> {
            Vec::new()
        }
    }

    /// What a run's hooks and its job log is that run's log, and nothing
    /// after the run is (decision 204, point 1).
    #[tokio::test]
    async fn what_a_runs_hooks_and_job_log_belongs_to_its_run() {
        use crate::ports::{FakeEnd, FakeJob, Job};

        let notes = Arc::new(NotesTheRun::default());
        let use_case = RunOperation::new(
            Arc::new(Arc::clone(&notes)),
            Arc::new(FakeClock::new(t(0))),
            Arc::new(InMemoryOperationStore::new()),
        )
        .with_hooks(
            Arc::new(Arc::clone(&notes)),
            HookSetup {
                agent: Hooks::default(),
                repository: Hooks::default(),
                plan: Hooks {
                    run_before: vec![entry("before")],
                    run_after: vec![entry("after")],
                    run_failed: Vec::new(),
                    run_finally: Vec::new(),
                },
                plan_id: PlanId::parse("demo-plan").expect("the demo plan parses"),
                repository_alias: RepositoryAlias::parse("nas").expect("the demo alias parses"),
                redactor: Default::default(),
            },
        );
        let id = OperationId::from_uuid(uuid::Uuid::from_u128(7));
        let job = Job::Fake(FakeJob {
            steps: 0,
            step_delay: std::time::Duration::ZERO,
            warnings: Vec::new(),
            end: FakeEnd::Succeed,
            deadline_budget: None,
        });
        let finished = use_case
            .run(id, Trigger::Manual, job, std::future::pending::<()>())
            .await;
        assert_eq!(finished.operation.status(), &OperationStatus::Succeeded);
        let notes = notes.0.lock().unwrap().clone();
        assert!(notes.len() >= 4, "{notes:?}");
        assert!(
            notes.iter().all(|(_, run)| *run == Some(id)),
            "every note names the run: {notes:?}"
        );
        assert_eq!(crate::run_log::current(), None, "and nothing after it");
    }

    /// A secret only the run's redactor knows.
    const CANARY: &str = "canary-of-the-run";

    /// Every hook writes the canary and succeeds; what the redactor it was
    /// handed made of the canary is recorded with its program.
    struct MasksTheCanary {
        masked: std::sync::Mutex<Vec<(String, String)>>,
    }

    #[async_trait::async_trait]
    impl crate::ports::HookRunner for MasksTheCanary {
        async fn run(
            &self,
            entry: &HookEntry,
            _: &crate::ports::HookContext,
            redactor: &domain::secrets::Redactor,
        ) -> crate::ports::HookOutcome {
            self.masked
                .lock()
                .unwrap()
                .push((entry.command.program().to_owned(), redactor.redact(CANARY)));
            crate::ports::HookOutcome {
                status: crate::ports::HookStatus::Succeeded,
                stdout: crate::ports::HookOutput::default(),
                stderr: crate::ports::HookOutput::default(),
                priority_refused: Vec::new(),
            }
        }

        fn environment_secrets(&self) -> Vec<domain::secrets::SecretValue> {
            Vec::new()
        }
    }

    /// Every hook of a run is handed the run's redactor, the agent's, the
    /// repository's and the plan's, in every phase: before and after a run
    /// that succeeded, failed and finally after one that failed (security.md
    /// §10.2, #853).
    #[tokio::test]
    async fn every_hook_of_a_run_is_handed_the_runs_redactor() {
        use domain::secrets::{Redactor, SecretValue};

        let runner = Arc::new(MasksTheCanary {
            masked: std::sync::Mutex::new(Vec::new()),
        });
        let use_case = use_case().with_hooks(
            runner.clone(),
            HookSetup {
                redactor: Arc::new(Redactor::new([&SecretValue::new(CANARY)])),
                ..setup()
            },
        );
        use_case
            .run_before_hooks(&mut run_of(operation(OperationKind::Backup)))
            .await;
        use_case.run_ending_hooks(&mut succeeded_run()).await;
        use_case.run_ending_hooks(&mut failed_run()).await;

        let masked = runner.masked.lock().unwrap().clone();
        let programs: std::collections::BTreeSet<&str> =
            masked.iter().map(|(program, _)| program.as_str()).collect();
        let every_hook: std::collections::BTreeSet<String> = ["agent", "repository", "plan"]
            .iter()
            .flat_map(|level| {
                ["before", "after", "failed", "finally"].map(|phase| format!("{level}-{phase}"))
            })
            .collect();
        assert_eq!(
            programs,
            every_hook.iter().map(String::as_str).collect(),
            "every hook of every level and phase ran"
        );
        for (program, text) in &masked {
            assert_eq!(text, "***", "{program} was handed the run's redactor");
        }
    }
}
