//! The tray following the daemon (decision 242; #1352): the tray's state,
//! read on start and again on every event, and while the daemon doesn't
//! answer, why. Its builds are compared before the status is read, so a
//! daemon whose status this build can't read is a different build, not an
//! error. A stream that drops is followed again after a capped backoff,
//! and the status read again then, so a missed event can't leave the state
//! wrong past one read.

use std::collections::BTreeMap;
use std::sync::Arc;

use domain::desktop::builds::{Build, skew};
use domain::desktop::not_answering::{
    CantRead, LOCK_READ_EVERY, LockHolder, ProcessId, reconnect_after,
};
use domain::desktop::tray_state::{DaemonStatus, Live, Progress, TrayState};
use domain::{OperationId, SignedDuration};
use futures::future::{self, Either, FutureExt};
use futures::stream::{BoxStream, StreamExt};

use crate::ports::{Clock, DaemonEvent, DaemonFeed, DataFolderHolder, FeedError};

/// Follows the daemon and works out the tray's state.
pub struct FollowDaemon {
    feed: Arc<dyn DaemonFeed>,
    holder: Arc<dyn DataFolderHolder>,
    clock: Arc<dyn Clock>,
    /// The tray's own build.
    build: Build,
    /// The daemon, while it is followed.
    followed: Option<Followed>,
    /// The progress each running operation reported last.
    progress: BTreeMap<OperationId, Progress>,
    /// The wait before the last try to reach the daemon, none after one
    /// that held.
    wait: Option<SignedDuration>,
    /// The data folder's lock as last read, with the service's process and
    /// when, in monotonic time, it was read; none once the daemon answered.
    lock: Option<(SignedDuration, LockHolder, Option<ProcessId>)>,
}

/// A daemon followed: its events, and the status last read.
struct Followed {
    events: BoxStream<'static, DaemonEvent>,
    status: DaemonStatus,
}

impl Followed {
    /// Whether the status last read shows `operation` running.
    fn runs(&self, operation: OperationId) -> bool {
        self.status
            .operations
            .iter()
            .any(|live| live.operation == operation && live.live == Live::Running)
    }
}

/// What woke the tray while it followed the daemon.
enum Woke {
    /// An event, or `None` when the stream ended.
    Event(Option<DaemonEvent>),
    /// The time the status said it changes on its own.
    Review,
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
            followed: None,
            progress: BTreeMap::new(),
            wait: None,
            lock: None,
        }
    }

    /// Cuts the wait before the next try to reach the daemon short.
    pub fn try_now(&mut self) {
        todo!()
    }

    /// Reaches the daemon and reads it: the tray's state now.
    pub async fn start(&mut self) -> TrayState {
        self.connect().await
    }

    /// Waits for what comes next (an event, the time the state changes on
    /// its own, or the next try to reach the daemon) and returns the state
    /// after it.
    pub async fn next(&mut self) -> TrayState {
        let Some(mut followed) = self.followed.take() else {
            return self.reconnect().await;
        };
        let review = match followed.status.review_at {
            Some(at) => self.clock.sleep_until(at).left_future(),
            None => future::pending().right_future(),
        };
        let woke = match future::select(followed.events.next(), review).await {
            Either::Left((event, _)) => Woke::Event(event),
            Either::Right(((), _)) => Woke::Review,
        };
        match woke {
            Woke::Event(None) => {
                self.wait = None;
                self.reconnect().await
            }
            Woke::Event(Some(DaemonEvent::Progress {
                operation,
                progress,
            })) => {
                self.progress.insert(operation, progress);
                if followed.runs(operation) {
                    self.follow(followed)
                } else {
                    self.reread(followed.events).await
                }
            }
            Woke::Event(Some(DaemonEvent::Changed)) | Woke::Review => {
                self.reread(followed.events).await
            }
        }
    }

    /// Tries to reach the daemon again after the next wait.
    async fn reconnect(&mut self) -> TrayState {
        let wait = reconnect_after(self.wait);
        self.wait = Some(wait);
        self.clock.sleep(wait).await;
        self.connect().await
    }

    /// Reads the daemon's build, and when this tray reads it, follows its
    /// events and reads its status: following first, so no change between
    /// the two goes unheard.
    async fn connect(&mut self) -> TrayState {
        let build = match self.feed.build().await {
            Ok(build) => build,
            Err(error) => return self.unanswered(error).await,
        };
        if let Some(older) = skew(&self.build, &build) {
            return TrayState::cant_read(CantRead::DifferentBuild { older });
        }
        let events = match self.feed.follow().await {
            Ok(events) => events,
            Err(error) => return self.unanswered(error).await,
        };
        match self.feed.status().await {
            Ok(status) => {
                self.wait = None;
                self.lock = None;
                self.follow(Followed { events, status })
            }
            Err(error) => self.unanswered(error).await,
        }
    }

    /// Reads the status again, still following `events`.
    async fn reread(&mut self, events: BoxStream<'static, DaemonEvent>) -> TrayState {
        match self.feed.status().await {
            Ok(status) => self.follow(Followed { events, status }),
            Err(error) => {
                self.wait = None;
                self.unanswered(error).await
            }
        }
    }

    /// Keeps following the daemon, its status as last read, and works out
    /// the state from it.
    fn follow(&mut self, followed: Followed) -> TrayState {
        self.progress
            .retain(|operation, _| followed.runs(*operation));
        let state = TrayState::of(&followed.status, &self.progress);
        self.followed = Some(followed);
        state
    }

    /// The state of a daemon that refused or didn't answer.
    async fn unanswered(&mut self, error: FeedError) -> TrayState {
        let why = match error {
            FeedError::NoAccess => CantRead::NoAccess,
            FeedError::NotAnswering => self.not_answering().await,
            FeedError::Unreadable => todo!(),
        };
        TrayState::cant_read(why)
    }

    /// Why the daemon doesn't answer, by the data folder's lock, read at
    /// most once in [`LOCK_READ_EVERY`].
    async fn not_answering(&mut self) -> CantRead {
        let now = self.clock.monotonic();
        let (holder, service) = match self.lock {
            Some((read_at, holder, service)) if now.saturating_sub(read_at) < LOCK_READ_EVERY => {
                (holder, service)
            }
            _ => {
                let holder = self.holder.holder().await;
                let service = self.holder.service_process().await;
                self.lock = Some((now, holder, service));
                (holder, service)
            }
        };
        CantRead::of(holder, service, self.clock.now())
    }
}

#[cfg(test)]
mod tests;
