//! The deletion guard (I1; §7.3; #2214, #2215): a marker for each prune on
//! this machine that is deleting, kept from its first delete to its run's
//! end, so a pairing that starts meanwhile is refused; and the one pairing
//! attempt under way, renewed before each of its waits, so a prune that
//! would start deleting meanwhile deletes nothing. Both processes that may
//! pair, the daemon and `ladderback pair`, read the one store.

use async_trait::async_trait;
use domain::OperationId;
use domain::fleet::{
    DeletionMarker, PairBlocked, PairingAttempt, PairingAttemptId, PairingUnderway,
};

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
///   hold, and says how many;
/// - a deletion isn't begun while a pairing attempt is live at its marker's
///   `since`, and a pairing isn't begun while a marker counts or another
///   holder's attempt is live at its `renewed`
///   (`domain::fleet::decide_deletion`, `decide_pairing_start`); each
///   decides and writes in one transaction, so of a deletion and a pairing
///   begun at once, one is refused;
/// - while a pin hold is held, no deletion is begun: `begin_deletion`
///   fails, as on a database another process is writing, until it is
///   released; a pin hold isn't given while a marker counts or another
///   holder's attempt is live, and is given whatever the clock says of its
///   own attempt, since it is a lock, not a lease;
/// - a pairing begun again by its holder renews its attempt; ending it
///   drops its holder's attempt only, and dropping the markers leaves the
///   attempt as it is.
#[async_trait]
pub trait DeletionGuard: Send + Sync {
    /// Marks the prune `marker` names as deleting, before its first
    /// delete, unless a pairing is under way at `marker.since`, when it
    /// isn't marked. Either refusal or an error means it isn't marked, so it
    /// must not delete.
    async fn begin_deletion(
        &self,
        marker: &DeletionMarker,
    ) -> Result<Result<(), PairingUnderway>, StoreError>;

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

    /// Keeps `attempt` as the pairing under way, renewed at
    /// `attempt.renewed`: it begins one, or renews its holder's own before
    /// each wait. Refused, keeping nothing, while a prune is deleting or
    /// another pairing's attempt is live.
    async fn begin_pairing(
        &self,
        attempt: &PairingAttempt,
    ) -> Result<Result<(), PairBlocked>, StoreError>;

    /// The pairing `holder` has ended, however it ended: its attempt goes,
    /// and another's is left as it is.
    async fn end_pairing(&self, holder: PairingAttemptId) -> Result<(), StoreError>;

    /// Holds the guard while the pairing `attempt` names writes its pin:
    /// from the check to the release, no prune is marked as deleting, so
    /// none starts deleting under the new pin whatever the clock does
    /// meanwhile (I1, #2215). Refused, holding nothing, while a prune is
    /// deleting or another pairing's attempt is live.
    async fn hold_for_pin(
        &self,
        attempt: &PairingAttempt,
    ) -> Result<Result<Box<dyn PinHold>, PairBlocked>, StoreError>;
}

/// The guard held while a pairing writes its pin: released once the pin is
/// on disk, or dropped, as when the pairing's task is, and with its process
/// at the latest.
#[async_trait]
pub trait PinHold: Send {
    /// Lets prunes be marked again.
    async fn release(self: Box<Self>);
}
