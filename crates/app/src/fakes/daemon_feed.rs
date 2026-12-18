use std::sync::{Arc, Mutex, PoisonError};

use async_trait::async_trait;
use domain::OperationId;
use domain::Timestamp;
use domain::desktop::builds::Build;
use domain::desktop::tray_state::{DaemonStatus, Progress};
use futures::channel::mpsc::UnboundedSender;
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
            }),
        }
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The status shows `status` from now on, and no event says so: as an
    /// event the tray missed.
    pub fn set_status(&self, status: DaemonStatus) {
        let _ = status;
        todo!()
    }

    /// The status shows `status` from now on, and each stream says so.
    pub fn change(&self, status: DaemonStatus) {
        let _ = status;
        todo!()
    }

    /// Each stream tells of `operation`'s `progress`.
    pub fn progress(&self, operation: OperationId, progress: Progress) {
        let _ = (operation, progress);
        todo!()
    }

    /// The daemon runs `build` from now on.
    pub fn set_build(&self, build: Build) {
        let _ = build;
        todo!()
    }

    /// The daemon stops: each stream ends, and nothing answers.
    pub fn stop(&self) {
        todo!()
    }

    /// The daemon answers again.
    pub fn start(&self) {
        todo!()
    }

    /// The daemon refuses the local client: it lacks Backups.
    pub fn refuse_access(&self) {
        todo!()
    }

    /// Each stream ends, as a dropped connection does; the daemon still
    /// answers.
    pub fn drop_streams(&self) {
        todo!()
    }

    /// When each try to reach the daemon read its build.
    pub fn tries(&self) -> Vec<Timestamp> {
        todo!()
    }

    /// How many times its status was read.
    pub fn status_reads(&self) -> usize {
        todo!()
    }
}

#[async_trait]
impl DaemonFeed for FakeDaemonFeed {
    async fn build(&self) -> Result<Build, FeedError> {
        let _ = &self.clock;
        drop(self.state());
        todo!()
    }

    async fn status(&self) -> Result<DaemonStatus, FeedError> {
        todo!()
    }

    async fn follow(&self) -> Result<BoxStream<'static, DaemonEvent>, FeedError> {
        todo!()
    }
}
