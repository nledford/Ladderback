//! The tray following the daemon (decision 242; #1352): the tray's state,
//! read on start and again on every event, and while the daemon doesn't
//! answer, why. Its builds are compared before the status is read, so a
//! daemon whose status this build can't read is a different build, not an
//! error. A stream that drops is followed again after a capped backoff,
//! and the status read again then, so a missed event can't leave the state
//! wrong past one read.

use std::collections::BTreeMap;
use std::sync::Arc;

use domain::desktop::builds::Build;
use domain::desktop::not_answering::{LockHolder, ProcessId};
use domain::desktop::tray_state::{DaemonStatus, Progress, TrayState};
use domain::{OperationId, SignedDuration};
use futures::stream::BoxStream;

use crate::ports::{Clock, DaemonEvent, DaemonFeed, DataFolderHolder};

/// Follows the daemon and works out the tray's state.
pub struct FollowDaemon {
    feed: Arc<dyn DaemonFeed>,
    holder: Arc<dyn DataFolderHolder>,
    clock: Arc<dyn Clock>,
    /// The tray's own build.
    build: Build,
    /// The daemon's events, while it is followed.
    events: Option<BoxStream<'static, DaemonEvent>>,
    /// The status last read.
    status: Option<DaemonStatus>,
    /// The progress each running operation reported last.
    progress: BTreeMap<OperationId, Progress>,
    /// The wait before the last try to reach the daemon, none after one
    /// that held.
    wait: Option<SignedDuration>,
    /// The data folder's lock as last read, with the service's process and
    /// when, in monotonic time, it was read.
    lock: Option<(SignedDuration, LockHolder, Option<ProcessId>)>,
    /// The state last worked out.
    state: Option<TrayState>,
}

impl FollowDaemon {
    /// Follows the daemon through `feed`, telling why it doesn't answer by
    /// `holder`, for a tray of `build`.
    pub fn new(
        feed: Arc<dyn DaemonFeed>,
        holder: Arc<dyn DataFolderHolder>,
        clock: Arc<dyn Clock>,
        build: Build,
    ) -> Self {
        Self {
            feed,
            holder,
            clock,
            build,
            events: None,
            status: None,
            progress: BTreeMap::new(),
            wait: None,
            lock: None,
            state: None,
        }
    }

    /// Reaches the daemon and reads it: the tray's state now.
    pub async fn start(&mut self) -> TrayState {
        todo!()
    }

    /// Waits for what comes next (an event, the time the state changes on
    /// its own, or the next try to reach the daemon) and returns the state
    /// after it.
    pub async fn next(&mut self) -> TrayState {
        todo!()
    }
}

#[cfg(test)]
mod tests;
