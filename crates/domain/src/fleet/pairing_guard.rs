//! No pairing while a prune deletes (I1; §7.1, §7.3; #2214): a pairing
//! that starts while a prune on this machine is deleting is refused, since
//! the hub it pairs with may grant the repository to another machine before
//! the deletion ends. The rule only: the markers are the caller's to read,
//! each kept from a prune's first delete to its run's end.

use crate::{OperationId, RepositoryAlias, Timestamp};

/// A prune of `repository`, the operation `operation`, deleting since
/// `since`: its marker, kept from its first delete to its run's end.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeletionMarker {
    pub operation: OperationId,
    pub repository: RepositoryAlias,
    pub since: Timestamp,
}

/// Why a pairing may not start now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PairBlocked {
    /// A prune of `repository`, the operation `operation`, is deleting:
    /// the pairing waits for it to end.
    Deleting {
        operation: OperationId,
        repository: RepositoryAlias,
    },
}

/// Whether a pairing may start while the prunes `deleting` mark are
/// deleting: only while none is. With several, the one deleting longest
/// is named, the first to end in the common case.
pub fn decide_pairing_start(deleting: &[DeletionMarker]) -> Result<(), PairBlocked> {
    match deleting.iter().min_by_key(|marker| marker.since) {
        None => Ok(()),
        Some(marker) => Err(PairBlocked::Deleting {
            operation: marker.operation,
            repository: marker.repository.clone(),
        }),
    }
}

#[cfg(test)]
mod tests;
