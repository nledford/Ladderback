use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Poll, Waker};

use async_trait::async_trait;
use domain::desktop::builds::Build;
use domain::desktop::tray_state::{DaemonStatus, Progress};
use domain::{OperationId, Timestamp};
use futures::StreamExt;
use futures::channel::mpsc::{self, UnboundedSender};
use futures::stream::BoxStream;

use crate::ports::{Clock, DaemonEvent, DaemonFeed, FeedError};

/// A daemon the tray reads, told what it runs and shows: it answers, has
/// stopped, or refuses the local client. It records when each try to reach
/// it read its build, and how often its status was read.
pub struct FakeDaemonFeed {
    clock: Arc<dyn Clock>,
    state: Mutex<State>,
}

struct State {
    answer: Result<(), FeedError>,
    build: Build,
    status: DaemonStatus,
    streams: Vec<UnboundedSender<DaemonEvent>>,
    tries: Vec<Timestamp>,
    status_reads: usize,
    /// Whether its status answer can't be read.
    garbled: bool,
    /// Whether each stream it gives ends at once.
    streams_end_at_once: bool,
    /// Whether each status read waits until [`FakeDaemonFeed::release_status`].
    status_held: bool,
    /// The status reads waiting, woken once they may go on.
    held_reads: Vec<Waker>,
}

impl State {
    /// Tells each stream still followed of `event`.
    fn tell(&mut self, event: DaemonEvent) {
        self.streams
            .retain(|stream| stream.unbounded_send(event).is_ok());
    }
}

impl FakeDaemonFeed {
    /// A daemon that answers, runs `build` and shows `status`; `clock`
    /// times each try to reach it.
    pub fn new(build: Build, status: DaemonStatus, clock: Arc<dyn Clock>) -> Self {
        Self {
            clock,
            state: Mutex::new(State {
                answer: Ok(()),
                build,
                status,
                streams: Vec::new(),
                tries: Vec::new(),
                status_reads: 0,
                garbled: false,
                streams_end_at_once: false,
                status_held: false,
                held_reads: Vec::new(),
            }),
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The status shows `status` from now on, and no event says so: as an
    /// event the tray missed.
    pub fn set_status(&self, status: DaemonStatus) {
        self.state().status = status;
    }

    /// The status shows `status` from now on, and each stream says so.
    pub fn change(&self, status: DaemonStatus) {
        let mut state = self.state();
        state.status = status;
        state.tell(DaemonEvent::Changed);
    }

    /// Adds the plan `plan` to the daemon's status, with `state`, and each
    /// stream says the status changed.
    pub fn add_plan(
        &self,
        plan: domain::PlanId,
        state: Option<domain::execution::plan_state::PlanState>,
    ) {
        let mut daemon = self.state();
        let reading = domain::desktop::tray_state::PlanReading { plan, state };
        match daemon
            .status
            .plans
            .iter_mut()
            .find(|existing| existing.plan == reading.plan)
        {
            Some(existing) => *existing = reading,
            None => daemon.status.plans.push(reading),
        }
        daemon.tell(DaemonEvent::Changed);
    }

    /// Queues `operation` of `kind` in the daemon's status, and each stream
    /// says the status changed.
    pub fn queue_operation(&self, operation: OperationId, kind: domain::execution::OperationKind) {
        let mut daemon = self.state();
        let reading = domain::desktop::tray_state::LiveOperation {
            operation,
            kind,
            live: domain::desktop::tray_state::Live::Queued,
        };
        if !daemon
            .status
            .operations
            .iter()
            .any(|live| live.operation == operation)
        {
            daemon.status.operations.insert(0, reading);
        }
        daemon.tell(DaemonEvent::Changed);
    }

    /// Shows what the Full Disk Access probe found as `found`, and each
    /// stream says the status changed.
    pub fn check_full_disk_access(
        &self,
        found: domain::execution::full_disk_access::FullDiskAccess,
    ) {
        let mut daemon = self.state();
        daemon.status.full_disk_access = Some(found);
        daemon.tell(DaemonEvent::Changed);
    }

    /// Shows a scheduled maintenance run of `repository` and `kind` as
    /// skipped, and each stream says the status changed.
    pub fn skip_scheduled_maintenance(
        &self,
        repository: domain::RepositoryAlias,
        kind: domain::planning::ScheduledMaintenance,
    ) {
        let mut daemon = self.state();
        let skipped = domain::desktop::tray_state::SkippedMaintenance { repository, kind };
        if !daemon.status.skipped_maintenance.contains(&skipped) {
            daemon.status.skipped_maintenance.push(skipped);
        }
        daemon.tell(DaemonEvent::Changed);
    }

    /// Each stream tells of `operation`'s `progress`.
    pub fn progress(&self, operation: OperationId, progress: Progress) {
        self.state().tell(DaemonEvent::Progress {
            operation,
            progress,
        });
    }

    /// The daemon runs `build` from now on.
    pub fn set_build(&self, build: Build) {
        self.state().build = build;
    }

    /// The daemon stops: each stream ends, and nothing answers.
    pub fn stop(&self) {
        let mut state = self.state();
        state.answer = Err(FeedError::NotAnswering);
        state.streams.clear();
    }

    /// The daemon answers again.
    pub fn start(&self) {
        self.state().answer = Ok(());
    }

    /// The daemon refuses the local client, which lacks Backups: each
    /// stream ends, as the daemon's check of an open stream ends it.
    pub fn refuse_access(&self) {
        let mut state = self.state();
        state.answer = Err(FeedError::NoAccess);
        state.streams.clear();
    }

    /// The daemon answers its status with what can't be read, from now on;
    /// its build and its events still answer.
    pub fn garble_status(&self) {
        self.state().garbled = true;
    }

    /// Each stream the daemon gives from now on ends at once, as a daemon
    /// that drops each connection it takes.
    pub fn end_streams_at_once(&self) {
        self.state().streams_end_at_once = true;
    }

    /// Each status read from now on waits, unanswered, until
    /// [`release_status`](Self::release_status): a read the tray began and
    /// may drop before it ends.
    pub fn hold_status(&self) {
        self.state().status_held = true;
    }

    /// Each status read held goes on, and those after don't wait.
    pub fn release_status(&self) {
        let mut state = self.state();
        state.status_held = false;
        for read in state.held_reads.drain(..) {
            read.wake();
        }
    }

    /// Each stream ends, as a dropped connection does; the daemon still
    /// answers.
    pub fn drop_streams(&self) {
        self.state().streams.clear();
    }

    /// When each try to reach the daemon read its build.
    pub fn tries(&self) -> Vec<Timestamp> {
        self.state().tries.clone()
    }

    /// How many times its status was read and answered.
    pub fn status_reads(&self) -> usize {
        self.state().status_reads
    }
}

#[async_trait]
impl DaemonFeed for FakeDaemonFeed {
    async fn build(&self) -> Result<Build, FeedError> {
        let now = self.clock.now();
        let mut state = self.state();
        state.tries.push(now);
        state.answer?;
        Ok(state.build.clone())
    }

    async fn status(&self) -> Result<DaemonStatus, FeedError> {
        futures::future::poll_fn(|context| {
            let mut state = self.state();
            if state.status_held {
                state.held_reads.push(context.waker().clone());
                Poll::Pending
            } else {
                Poll::Ready(())
            }
        })
        .await;
        let mut state = self.state();
        state.answer?;
        if state.garbled {
            return Err(FeedError::Unreadable);
        }
        state.status_reads += 1;
        Ok(state.status.clone())
    }

    async fn follow(&self) -> Result<BoxStream<'static, DaemonEvent>, FeedError> {
        let mut state = self.state();
        state.answer?;
        let (stream, events) = mpsc::unbounded();
        if !state.streams_end_at_once {
            state.streams.push(stream);
        }
        Ok(events.boxed())
    }
}
