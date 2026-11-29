//! A run a repository's own schedule started (decision 184, points 5 and
//! 6): assessed and queued as a person's run is, but one held by backups
//! to its repository, or by another maintenance run of it, waits rather
//! than ends. It waits before it takes its place in the maintenance queue,
//! so it holds no place under `maintenance-concurrency` and nothing is
//! stored while it waits: operations stay what ran. It looks again every
//! [`WAIT_LOOK_EVERY`], and once its next occurrence comes first it is
//! skipped, and the skip recorded.

use domain::execution::skipped::{WAIT_LOOK_EVERY, next_look, skipped_at};

use super::*;
use crate::ports::ScheduleStore;

impl RunMaintenance {
    /// Assesses and queues the scheduled run `due` as `op`, waiting while
    /// it is held: by backups to the repository, for a prune or a check
    /// that reads data ([`MaintenanceError::HeldByBackups`]), or by another
    /// maintenance run of it ([`MaintenanceError::Busy`]). Each try runs
    /// with what `admit` gives, kept with the run's place once it has one,
    /// and `admit` gives nothing while a restart holds new runs, which ends
    /// the wait with [`MaintenanceError::RestartPending`]. Any other
    /// refusal ends it with that refusal, as a person's run would meet it.
    /// A run its next occurrence finds still held is skipped, and the skip
    /// recorded in `skips`: a skip the store refuses is logged, and the run
    /// is skipped all the same.
    pub async fn queue_scheduled<G: Send>(
        &self,
        op: OperationId,
        due: &DueMaintenance,
        skips: &dyn ScheduleStore,
        admit: impl FnMut() -> Option<G> + Send,
    ) -> Result<ScheduledStart<G>, MaintenanceError> {
        let _ = (WAIT_LOOK_EVERY, next_look, skipped_at, skips, admit);
        todo!("{op:?} {due:?}")
    }
}
