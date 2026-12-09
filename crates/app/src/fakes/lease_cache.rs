use std::sync::{Mutex, PoisonError};

use async_trait::async_trait;
use domain::Timestamp;
use domain::fleet::PublicKey;
use domain::maintenance::{HeldLeases, HoldAfterLeaving, HoldEnding, OldHubGone};

use crate::ports::{HoldEnded, LeaseCache, StoreError};

/// A machine's lease cache in memory, for use-case tests and acceptance
/// scenarios: one instance stands for one database.
#[derive(Debug, Default)]
pub struct InMemoryLeaseCache {
    kept: Mutex<HeldLeases>,
    /// The hold after leaving a hub, kept apart from the leases.
    left: Mutex<Option<HoldAfterLeaving>>,
    /// How the hold kept is damaged, if it is, as a row can be.
    damage: Mutex<Option<HoldDamage>>,
    /// The person's statement that the hub left is gone.
    said: Mutex<Option<OldHubGone>>,
}

/// How a hold kept is damaged: either way it can't be read whole.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HoldDamage {
    /// Its hub's key doesn't read; when it began and when it ends do.
    Key,
    /// Nothing of it reads.
    Whole,
}

impl InMemoryLeaseCache {
    /// The hold kept can't be read from now on, as a damaged row can't,
    /// until it is ended or replaced.
    pub fn damage_hold(&self, damage: HoldDamage) {
        *self.damage.lock().unwrap_or_else(PoisonError::into_inner) = Some(damage);
    }

    fn damaged(&self) -> bool {
        self.damage
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_some()
    }
}

#[async_trait]
impl LeaseCache for InMemoryLeaseCache {
    async fn load(&self) -> Result<HeldLeases, StoreError> {
        Ok(self
            .kept
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone())
    }

    async fn save(&self, leases: &HeldLeases) -> Result<(), StoreError> {
        let mut kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        let pauses = kept.pauses().map(|(id, pause)| (id.clone(), *pause));
        *kept = leases.clone().with_pauses(pauses.collect::<Vec<_>>());
        Ok(())
    }

    async fn save_pauses(&self, leases: &HeldLeases) -> Result<(), StoreError> {
        let mut kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        let pauses = leases.pauses().map(|(id, pause)| (id.clone(), *pause));
        *kept = kept.clone().with_pauses(pauses);
        Ok(())
    }

    async fn hold_after_leaving(&self) -> Result<Option<HoldAfterLeaving>, StoreError> {
        if self.damaged() {
            return Err(damaged());
        }
        Ok(*self.left.lock().unwrap_or_else(PoisonError::into_inner))
    }

    async fn leave(&self, hold: &HoldAfterLeaving) -> Result<HoldAfterLeaving, StoreError> {
        let mut kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        let mut left = self.left.lock().unwrap_or_else(PoisonError::into_inner);
        let mut said = self.said.lock().unwrap_or_else(PoisonError::into_inner);
        *kept = HeldLeases::default();
        // A damaged hold is replaced, as the store's is, keeping its
        // times where they still read (#2078).
        let damage = self
            .damage
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        let held = match damage {
            None => hold.after(*left),
            // Its times still read; the new hold names no hub whatever the
            // damaged one held.
            Some(HoldDamage::Key) => hold.over_unreadable(*left),
            Some(HoldDamage::Whole) => hold.over_unreadable(None),
        };
        *left = Some(held);
        *said = None;
        Ok(held)
    }

    async fn old_hub_gone(&self) -> Result<Option<OldHubGone>, StoreError> {
        Ok(*self.said.lock().unwrap_or_else(PoisonError::into_inner))
    }

    async fn end_hold(&self, ending: &HoldEnding, now: Timestamp) -> Result<HoldEnded, StoreError> {
        let mut left = self.left.lock().unwrap_or_else(PoisonError::into_inner);
        let mut said = self.said.lock().unwrap_or_else(PoisonError::into_inner);
        let kept = match ending {
            // A damaged row matches no hold read before it was damaged,
            // and a hold that ran out has nothing left to end.
            HoldEnding::Kept(hold) => {
                !self.damaged() && left.as_ref() == Some(hold) && hold.holds(now).is_some()
            }
            HoldEnding::Unreadable => left.is_some(),
        };
        if !kept {
            return Ok(HoldEnded::NotKept);
        }
        let stated = OldHubGone::stated(ending, now);
        *left = None;
        *self.damage.lock().unwrap_or_else(PoisonError::into_inner) = None;
        *said = Some(stated);
        Ok(HoldEnded::Ended(stated))
    }

    async fn drop_old_hub_gone(&self, hub: &PublicKey) -> Result<(), StoreError> {
        let mut said = self.said.lock().unwrap_or_else(PoisonError::into_inner);
        if said.is_some_and(|stated| stated.hub.as_ref() == Some(hub)) {
            *said = None;
        }
        Ok(())
    }
}

fn damaged() -> StoreError {
    StoreError::Corrupt {
        detail: "the hold after leaving doesn't read".to_owned(),
    }
}
