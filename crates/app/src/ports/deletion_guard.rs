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
/// - a marker counts while its prune's worker may still delete: while it
///   holds its deletion hold (`domain::fleet::DELETION_HOLDS`), which the
///   kernel lets go of when the worker exits, however it exits, or while
///   that can't be told. One whose worker let go of it is not read;
/// - dropping the markers drops only those whose worker let go of its
///   hold, and says how many.
#[async_trait]
pub trait DeletionGuard: Send + Sync {
    /// Marks the prune `marker` names as deleting, before its first
    /// delete. An error means it isn't marked, so it must not delete.
    async fn begin_deletion(&self, marker: &DeletionMarker) -> Result<(), StoreError>;

    /// The prune `operation` no longer deletes: its run ended.
    async fn end_deletion(&self, operation: OperationId) -> Result<(), StoreError>;

    /// The prunes marked as deleting whose worker may still delete, the
    /// longest deleting first.
    async fn deleting(&self) -> Result<Vec<DeletionMarker>, StoreError>;

    /// Drops the markers of the prunes whose worker has let go of its
    /// hold, which can delete no more, and returns how many it dropped. A
    /// worker of a daemon that died may outlive it, so a marker whose
    /// worker still holds its hold is kept.
    async fn drop_markers(&self) -> Result<u64, StoreError>;
}
