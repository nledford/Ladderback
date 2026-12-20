//! The deletion guard (I1; §7.3; #2214): a marker for each prune on this
//! machine that is deleting, kept from its first delete to its run's end,
//! so a pairing that starts meanwhile is refused. Both processes that may
//! pair, the daemon and `ladderback pair`, read the one store.

use async_trait::async_trait;
use domain::OperationId;
use domain::fleet::DeletionMarker;

use super::StoreError;

/// Where the markers of the prunes that are deleting are kept, in the
/// database, so they outlive a crash of the daemon.
///
/// Contract (checked by `contract::deletion_guard`); each call is one
/// transaction:
/// - a marker begun reads back as it was begun, across a reopening;
///   begun again for the same operation, the first is kept;
/// - ending a deletion drops its own marker only, and ending one that has
///   none changes nothing;
/// - a sweep drops every marker but those of the operations it names as
///   running;
/// - dropping the markers drops every one.
#[async_trait]
pub trait DeletionGuard: Send + Sync {
    /// Marks the prune `marker` names as deleting, before its first
    /// delete. An error means it isn't marked, so it must not delete.
    async fn begin_deletion(&self, marker: &DeletionMarker) -> Result<(), StoreError>;

    /// The prune `operation` no longer deletes: its run ended.
    async fn end_deletion(&self, operation: OperationId) -> Result<(), StoreError>;

    /// The prunes marked as deleting, the longest deleting first.
    async fn deleting(&self) -> Result<Vec<DeletionMarker>, StoreError>;

    /// Drops the marker of every prune but the `running` ones: a marker no
    /// running operation keeps was left by a run that never ended, as
    /// when the daemon stopped mid-deletion. Returns how many it dropped.
    async fn sweep(&self, running: &[OperationId]) -> Result<u64, StoreError>;

    /// Drops every marker: the caller holds the data folder's lock, so no
    /// daemon runs, and no prune deletes.
    async fn drop_markers(&self) -> Result<(), StoreError>;
}
