//! The daemon as the tray reads it (decision 242; #1352): only through
//! `/api/v1` and its events stream, over the local socket. The status is
//! the truth; the events only say when to read it again, and carry the
//! progress the status doesn't. They don't say so for everything the status
//! shows, so the tray reads it again on a timer too (decision 244).

use async_trait::async_trait;
use domain::OperationId;
use domain::desktop::builds::Build;
use domain::desktop::tray_state::{DaemonStatus, Progress, ProgressUnit};
use futures::stream::BoxStream;

/// Reads the daemon this machine runs.
///
/// Contract (checked by `contract::daemon_feed`):
/// - a daemon that answers gives its build and its status, its plans'
///   states and its live operations as it shows them, and a stream of its
///   events that says [`DaemonEvent::Changed`] after an operation started,
///   ended or was removed, or a backup retried or was missed, and carries a
///   running operation's [`DaemonEvent::Progress`]. It says nothing when an
///   operation is queued, a plan is added, removed or edited, Full Disk
///   Access is checked again or a scheduled maintenance run is skipped, so
///   the tray reads the status again at least every
///   [`STATUS_READ_EVERY`](domain::desktop::tray_state::STATUS_READ_EVERY);
/// - the stream ends when the daemon stops, and every read after is
///   [`FeedError::NotAnswering`];
/// - a daemon that doesn't run answers each read with
///   [`FeedError::NotAnswering`];
/// - a daemon whose local client lacks Backups answers each read with
///   [`FeedError::NoAccess`];
/// - a status the daemon answers with but that fails or can't be read is
///   [`FeedError::Unreadable`], never [`FeedError::NotAnswering`].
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
    /// The daemon answered, but the answer failed or couldn't be read: an
    /// error of its own, a read cut off after it connected, or an answer
    /// this build can't parse. Something serves the socket, so who holds
    /// the data folder says nothing more.
    Unreadable,
}

/// What a progress event's `unit` on the wire counts, as the tray reads
/// it: a unit this build doesn't know, which a later build added, counts
/// things, which the shell shows as a plain number, as a page does. The
/// adapter (#2459) reads each `OperationProgress` unit through it.
pub fn progress_unit(unit: api::ProgressUnit) -> ProgressUnit {
    match unit {
        api::ProgressUnit::Bytes => ProgressUnit::Bytes,
        api::ProgressUnit::Count | api::ProgressUnit::Unknown => ProgressUnit::Count,
    }
}

#[cfg(test)]
mod tests;
