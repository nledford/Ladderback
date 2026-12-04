//! The `RunLogStore` port (technical design §9 `op_logs`; §16, decision 204,
//! points 1 to 3): where a machine keeps each operation's own log lines,
//! masked as the daemon log wrote them (I4), and reads them a page at a time.

use async_trait::async_trait;
use domain::run_log::{RunLines, RunLogPage};
use domain::{OperationId, Timestamp};

use super::StoreError;

/// Keeps each run's log lines within the caps of `domain::run_log`.
#[async_trait]
pub trait RunLogStore: Send + Sync {
    /// Keeps each run's lines in `runs`, numbered within the run after the
    /// lines it kept before (a run's `let_go` lines take their numbers first,
    /// and count as let go), then lets go of what the caps no longer keep
    /// at `now`: a run's lines past `MAX_LINES`, oldest first; every line of
    /// a run that ended more than `KEPT_FOR` before `now`; and, past
    /// `MAX_BYTES` in all, the lines of the oldest runs first. Lines of an
    /// operation the operation log doesn't hold are not kept. All of it
    /// happens or none of it does.
    async fn keep(&self, runs: &[RunLines], now: Timestamp) -> Result<(), StoreError>;

    /// Lets go of what the caps no longer keep at `now`, as [`Self::keep`]
    /// does after its lines, when no line comes.
    async fn sweep(&self, now: Timestamp) -> Result<(), StoreError>;

    /// The page of `operation`'s log below the line numbered `before`, when
    /// given, newest first (`domain::run_log::page`). An operation whose
    /// run wrote nothing is an empty page.
    async fn page(
        &self,
        operation: OperationId,
        before: Option<u64>,
    ) -> Result<RunLogPage, StoreError>;
}
