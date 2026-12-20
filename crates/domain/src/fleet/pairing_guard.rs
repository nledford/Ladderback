//! No pairing while a prune deletes (I1; §7.1, §7.3; #2214, #2215): a
//! pairing that starts while a prune on this machine is deleting is
//! refused, since the hub it pairs with may grant the repository to another
//! machine before the deletion ends; and a prune that would start deleting
//! while a pairing is under way deletes nothing. One pairing at a time: a
//! second is refused while one is under way. The rules only: the markers
//! and the attempt are the caller's to read and write, in one transaction
//! with the decision, so either order excludes the other.

use crate::{OperationId, RepositoryAlias, SignedDuration, Timestamp, Uuid};

/// A prune of `repository`, the operation `operation`, deleting since
/// `since`: its marker, kept from its first delete to its run's end.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeletionMarker {
    pub operation: OperationId,
    pub repository: RepositoryAlias,
    pub since: Timestamp,
}

/// The folder, in the data folder, of the prunes' deletion holds: the
/// file each prune's worker holds locked from before it asks to delete
/// until it exits, so the kernel lets go of it however the worker ends. A
/// marker counts while its hold is held, or can't be told free (I1,
/// #2214).
pub const DELETION_HOLDS: &str = "deleting";

/// The name, in [`DELETION_HOLDS`], of the hold of the prune `operation`.
pub fn deletion_hold_file(operation: OperationId) -> String {
    format!("{}.lock", operation.as_uuid().hyphenated())
}

/// How long after its last renewal a pairing attempt stops counting, either
/// way on the clock: one whose process died never ends it, and the clock
/// may have been set back since. A pairing renews it before each of its
/// waits, each far shorter (#2215).
pub const PAIRING_ATTEMPT_LAPSES: SignedDuration = SignedDuration::from_mins(10);

/// The ID one pairing draws for its attempt, so it renews and ends only its
/// own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PairingAttemptId(Uuid);

impl PairingAttemptId {
    pub const fn from_uuid(uuid: Uuid) -> Self {
        Self(uuid)
    }

    pub const fn as_uuid(&self) -> &Uuid {
        &self.0
    }
}

/// The pairing under way on this machine, the one there may be: its ID,
/// and when it last renewed its attempt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PairingAttempt {
    pub holder: PairingAttemptId,
    pub renewed: Timestamp,
}

impl PairingAttempt {
    /// Whether the pairing may still be under way at `now`: while it is no
    /// further than [`PAIRING_ATTEMPT_LAPSES`] from its last renewal, before
    /// or after it.
    pub fn live_at(&self, now: Timestamp) -> bool {
        now.duration_since(self.renewed).abs() <= PAIRING_ATTEMPT_LAPSES
    }
}

/// A pairing is under way on this machine: a prune deletes nothing until
/// it ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PairingUnderway;

/// Why a pairing may not start, or go on, now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PairBlocked {
    /// A prune of `repository`, the operation `operation`, is deleting:
    /// the pairing waits for it to end.
    Deleting {
        operation: OperationId,
        repository: RepositoryAlias,
    },
    /// Another pairing of this machine is under way.
    Underway,
    /// This pairing's own attempt has lapsed, or is gone: a prune may have
    /// deleted, and ended, meanwhile. Only [`decide_pin`] says so.
    Lapsed,
}

/// Whether a prune may start deleting at `now`, with `attempt` the pairing
/// attempt kept, if any: only while no pairing is under way.
pub fn decide_deletion(
    attempt: Option<&PairingAttempt>,
    now: Timestamp,
) -> Result<(), PairingUnderway> {
    match attempt {
        Some(attempt) if attempt.live_at(now) => Err(PairingUnderway),
        _ => Ok(()),
    }
}

/// Whether the pairing `holder` may start, or go on, at `now`, while the
/// prunes `deleting` mark are deleting and `attempt` is the pairing attempt
/// kept: only while no prune is deleting, and no other pairing's attempt is
/// live. With several prunes deleting, the one deleting longest is named,
/// the first to end in the common case.
pub fn decide_pairing_start(
    deleting: &[DeletionMarker],
    attempt: Option<&PairingAttempt>,
    holder: PairingAttemptId,
    now: Timestamp,
) -> Result<(), PairBlocked> {
    if let Some(marker) = deleting.iter().min_by_key(|marker| marker.since) {
        return Err(PairBlocked::Deleting {
            operation: marker.operation,
            repository: marker.repository.clone(),
        });
    }
    match attempt {
        Some(attempt) if attempt.holder != holder && attempt.live_at(now) => {
            Err(PairBlocked::Underway)
        }
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests;

/// Whether the pairing `holder`, its `Pair` sent, may write its pin at
/// `now`, while the prunes `deleting` mark are deleting and `attempt` is
/// the pairing attempt kept: only while no prune is deleting and its own
/// attempt is live. One that lapsed, or is gone, may have let a prune
/// delete, and end, meanwhile (I1, #2215).
pub fn decide_pin(
    deleting: &[DeletionMarker],
    attempt: Option<&PairingAttempt>,
    holder: PairingAttemptId,
    now: Timestamp,
) -> Result<(), PairBlocked> {
    if let Some(marker) = deleting.iter().min_by_key(|marker| marker.since) {
        return Err(PairBlocked::Deleting {
            operation: marker.operation,
            repository: marker.repository.clone(),
        });
    }
    match attempt {
        Some(kept) if kept.live_at(now) && kept.holder == holder => Ok(()),
        Some(kept) if kept.live_at(now) => Err(PairBlocked::Underway),
        _ => Err(PairBlocked::Lapsed),
    }
}
