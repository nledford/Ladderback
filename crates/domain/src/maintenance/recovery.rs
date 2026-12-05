//! A restored hub's recovery mode (technical design §7.3, "A rewound hub";
//! §16, decision 137): [`HubRecovery`], the epoch floors machines proved
//! above the hub's own counters. A hub restored from a copy can count fewer
//! epochs than it gave, so a machine may hold a lease the hub doesn't know
//! of. Each machine reports its floor with the hub-signed lease entry that
//! set it; once one proves a floor above what the hub counts, the hub grants
//! and renews nothing until a person confirms the old hub is stopped or
//! gone. The confirmation raises each counter to the floor proved for it and
//! gives a held lease back to its holder. Rules only: the hub checks the
//! signatures before a floor reaches here.

use std::collections::BTreeMap;

use super::lease::{ClaimOutcome, ClaimRefused, Lease, LeaseEpoch, RepositoryOwnership};
use crate::fleet::Signature;
use crate::planning::Maintenance;
use crate::{AgentId, RepositoryId, Timestamp};

/// What a machine reports of its epoch floor on one repository: the epoch,
/// and the expiry and hub signature of the lease entry that set it, its
/// proof; `held` while the machine still holds that lease.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReportedFloor {
    pub epoch: LeaseEpoch,
    /// The entry's expiry on the hub's clock, in whole seconds as signed.
    pub expires_at: Timestamp,
    pub signature: Signature,
    pub held: bool,
}

/// A floor whose proof the hub checked: a signature by a key of its own
/// chain over a lease it granted `holder` on `repository`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProvenFloor {
    pub repository: RepositoryId,
    pub holder: AgentId,
    pub epoch: LeaseEpoch,
    pub expires_at: Timestamp,
    pub held: bool,
    /// Signed by a hub key a recovery has since replaced. The hub's
    /// recovery outranks it, a leaked key's included, so it proves the
    /// lease its holder still holds but never puts the hub in recovery
    /// mode (decisions 137 and 194).
    pub outranked: bool,
}

/// The epoch of the lease on `repository` that one agent's `proven` floors
/// show it still holds: its floor there, when the floor is `held`. What a
/// holder's renewal needs (decision 194).
pub fn held_epoch(proven: &[ProvenFloor], repository: &RepositoryId) -> Option<LeaseEpoch> {
    proven
        .iter()
        .find(|floor| floor.held && &floor.repository == repository)
        .map(|floor| floor.epoch)
}

/// The floors a restored hub heard above its counters, at most one per
/// repository: the highest. The hub is in recovery mode while it holds any.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HubRecovery {
    floors: BTreeMap<RepositoryId, ProvenFloor>,
}

impl HubRecovery {
    /// The floors a store kept.
    pub fn from_floors(floors: impl IntoIterator<Item = ProvenFloor>) -> Self {
        Self {
            floors: floors
                .into_iter()
                .map(|floor| (floor.repository.clone(), floor))
                .collect(),
        }
    }

    pub fn floors(&self) -> impl Iterator<Item = &ProvenFloor> {
        self.floors.values()
    }

    /// Whether the hub is in recovery mode: it grants and renews nothing.
    pub fn is_on(&self) -> bool {
        !self.floors.is_empty()
    }

    /// Hears `floor`, proved for the repository `ownership` records: kept
    /// when it shows the hub's counter rewound, or while the hub is already
    /// in recovery mode, unless a higher floor is kept for the repository
    /// or a recovery outranks it. Its holder's newer report at the same
    /// epoch replaces its own. Whether anything changed.
    pub fn hear(&mut self, ownership: &RepositoryOwnership, floor: &ProvenFloor) -> bool {
        if floor.outranked || (!self.is_on() && !ownership.is_rewound(floor)) {
            return false;
        }
        let stands = self.floors.get(&floor.repository).is_some_and(|kept| {
            kept.epoch > floor.epoch
                || (kept.epoch == floor.epoch && (kept.holder != floor.holder || kept == floor))
        });
        if stands {
            return false;
        }
        self.floors.insert(floor.repository.clone(), floor.clone());
        true
    }

    /// Decides a report asking for `request` while the hub is in recovery
    /// mode: a claim (`local`) is refused, and nothing is renewed.
    pub fn decide(&self, request: Maintenance) -> ClaimOutcome {
        if request == Maintenance::Local {
            ClaimOutcome::Refused(ClaimRefused::Recovering)
        } else {
            ClaimOutcome::NoClaim
        }
    }
}

impl RepositoryOwnership {
    /// Whether `floor` lies above the epochs this hub counts as given.
    pub fn is_behind(&self, floor: &ProvenFloor) -> bool {
        self.last_epoch.is_none_or(|last| last < floor.epoch)
    }

    /// Whether `floor` shows the hub's counter rewound: it lies above the
    /// counter, or its holder still holds an epoch the hub gave another
    /// holder, as the hub's own grant after a restore does (I1, #2027). A
    /// floor at the counter its holder let go shows no lease two hold.
    fn is_rewound(&self, floor: &ProvenFloor) -> bool {
        self.is_behind(floor) || (floor.held && self.is_taken(floor))
    }

    /// Whether the lease at `floor`'s epoch is another holder's.
    fn is_taken(&self, floor: &ProvenFloor) -> bool {
        self.lease
            .as_ref()
            .is_some_and(|lease| lease.epoch == floor.epoch && lease.holder != floor.holder)
    }

    /// Takes `floor` once a person ends recovery mode: the counter rises to
    /// it, a lease below it is dropped, and a lease its holder still holds
    /// at it is the hub's again, another holder's lease at its epoch
    /// included (#2027). A counter past the floor stands.
    pub fn recover(&mut self, floor: &ProvenFloor) {
        if self.is_behind(floor) {
            self.last_epoch = Some(floor.epoch);
        } else if !self.is_taken(floor) {
            return;
        }
        self.lease = floor.held.then_some(Lease {
            holder: floor.holder,
            epoch: floor.epoch,
            expires_at: floor.expires_at,
        });
    }
}

#[cfg(test)]
mod tests;
