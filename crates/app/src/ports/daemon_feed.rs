//! The daemon as the tray reads it (decision 242; #1352): only through
//! `/api/v1` and its events stream, over the local socket. The status is
//! the truth; the events only say when to read it again, and carry the
//! progress the status doesn't.

use async_trait::async_trait;
use domain::OperationId;
use domain::desktop::builds::Build;
use domain::desktop::tray_state::{DaemonStatus, Progress};
use futures::stream::BoxStream;

/// Reads the daemon this machine runs.
///
/// Contract (checked by `contract::daemon_feed`):
/// - a daemon that answers gives its build and its status, and a stream of
///   its events that says [`DaemonEvent::Changed`] after its state changed;
/// - the stream ends when the daemon stops, and every read after is
///   [`FeedError::NotAnswering`];
/// - a daemon that doesn't run answers each read with
///   [`FeedError::NotAnswering`];
/// - a daemon whose local client lacks Backups answers each read with
///   [`FeedError::NoAccess`].
#[async_trait]
pub trait DaemonFeed: Send + Sync {
    /// The daemon's build, read alone, so a build whose status this one
    /// can't parse is a different build, not an error.
    async fn build(&self) -> Result<Build, FeedError>;

    /// The daemon's status, as the facts the tray's state needs.
    async fn status(&self) -> Result<DaemonStatus, FeedError>;

    /// The daemon's events from now on, until the stream drops.
    async fn follow(&self) -> Result<BoxStream<'static, DaemonEvent>, FeedError>;
}

/// What the daemon's events stream tells the tray.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DaemonEvent {
    /// Something the status shows may have changed: read it again.
    Changed,
    /// A running operation reported how far its step has come.
    Progress {
        operation: OperationId,
        progress: Progress,
    },
}

/// Why the daemon couldn't be read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FeedError {
    /// Nothing answered: no daemon serves the local socket, or it stopped.
    NotAnswering,
    /// The daemon answered and refused: its local client lacks Backups.
    NoAccess,
}
