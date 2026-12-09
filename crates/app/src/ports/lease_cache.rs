use async_trait::async_trait;
use domain::Timestamp;
use domain::fleet::PublicKey;
use domain::maintenance::{HeldLeases, HoldAfterLeaving, HoldEnding, OldHubGone};

use super::StoreError;

/// How ending the hold after leaving went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HoldEnded {
    /// The hold is gone, and the statement kept in its place.
    Ended(OldHubGone),
    /// The hold kept isn't the one to end, or none is kept: nothing
    /// changed.
    NotKept,
}

/// Where a paired machine keeps the leases its hub granted it, its epoch
/// floors and its paused maintenance (technical design §7.3, I1), in its
/// database, so they outlive a restart: a lease still holds while the hub
/// can't be reached, a floor still refuses a rewound hub's grant, and a
/// pause keeps its date and whether it was told.
#[async_trait]
pub trait LeaseCache: Send + Sync {
    /// What was last kept: none held, no floor and no pause before anything
    /// was.
    async fn load(&self) -> Result<HeldLeases, StoreError>;

    /// Keeps the leases and floors of `leases` in place of those kept, in
    /// one step. The pauses kept stay as they were.
    async fn save(&self, leases: &HeldLeases) -> Result<(), StoreError>;

    /// Keeps the pauses of `leases` in place of those kept, in one step.
    /// The leases and floors kept stay as they were, so a watch of the
    /// pauses never writes back a lease a grant taken meanwhile let go
    /// (I1).
    async fn save_pauses(&self, leases: &HeldLeases) -> Result<(), StoreError>;

    /// The hold the machine keeps since it last left a hub, run out or
    /// not: none before it left one (decision 213).
    async fn hold_after_leaving(&self) -> Result<Option<HoldAfterLeaving>, StoreError>;

    /// Leaves the hub, in one step: drops every lease, floor, proof,
    /// verdict and pause kept, and keeps `hold` after the hold kept, as
    /// [`HoldAfterLeaving::after`] says: leaving again never shortens a
    /// hold that runs, and one that covers two hubs names neither (I1).
    /// A hold kept that can't be read is replaced by `hold` naming no hub.
    /// Returns the hold kept. The person's statement that the hub left
    /// before is gone goes in the same step: it was about that hub.
    async fn leave(&self, hold: &HoldAfterLeaving) -> Result<HoldAfterLeaving, StoreError>;

    /// The person's statement that the hub the machine left is gone, while
    /// it is kept: none before one was made, or after the machine left a
    /// hub again.
    async fn old_hub_gone(&self) -> Result<Option<OldHubGone>, StoreError>;

    /// Ends the hold after leaving, as its person says the hub it left is
    /// gone, at `now`: in one step, drops the hold `ending` names, only if
    /// it is the one kept, its hub, when it left and until when alike, and
    /// still runs at `now`, or the one kept whatever it is when it can't be
    /// read, and keeps the statement of it in place of any other.
    async fn end_hold(&self, ending: &HoldEnding, now: Timestamp) -> Result<HoldEnded, StoreError>;

    /// Drops the statement if it names the hub `hub`: the machine pairs
    /// with that hub again, so it isn't gone. One naming another hub, or
    /// none, stays.
    async fn drop_old_hub_gone(&self, hub: &PublicKey) -> Result<(), StoreError>;
}
