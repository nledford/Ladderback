use std::sync::atomic::{AtomicBool, Ordering};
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
    /// Whether the hold kept can't be read, as a damaged row can't.
    hold_unreadable: AtomicBool,
    /// The person's statement that the hub left is gone.
    said: Mutex<Option<OldHubGone>>,
}

impl InMemoryLeaseCache {
    /// The hold kept can't be read from now on, as a damaged row can't,
    /// until it is ended.
    pub fn damage_hold(&self) {
        self.hold_unreadable.store(true, Ordering::SeqCst);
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
        if self.hold_unreadable.load(Ordering::SeqCst) {
            return Err(damaged());
        }
        Ok(*self.left.lock().unwrap_or_else(PoisonError::into_inner))
    }

    async fn leave(&self, hold: &HoldAfterLeaving) -> Result<HoldAfterLeaving, StoreError> {
        let mut kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        let mut left = self.left.lock().unwrap_or_else(PoisonError::into_inner);
        *kept = HeldLeases::default();
        let held = match *left {
            Some(earlier) if earlier.until >= hold.until => earlier,
            _ => *hold,
        };
        *left = Some(held);
        Ok(held)
    }

    async fn old_hub_gone(&self) -> Result<Option<OldHubGone>, StoreError> {
        todo!()
    }

    async fn end_hold(&self, ending: &HoldEnding, now: Timestamp) -> Result<HoldEnded, StoreError> {
        let _ = (ending, now);
        todo!()
    }

    async fn drop_old_hub_gone(&self, hub: &PublicKey) -> Result<(), StoreError> {
        let _ = hub;
        todo!()
    }
}

fn damaged() -> StoreError {
    StoreError::Corrupt {
        detail: "the hold after leaving doesn't read".to_owned(),
    }
}
