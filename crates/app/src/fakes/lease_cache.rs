use std::sync::{Mutex, PoisonError};

use async_trait::async_trait;
use domain::maintenance::{HeldLeases, HoldAfterLeaving};

use crate::ports::{LeaseCache, StoreError};

/// A machine's lease cache in memory, for use-case tests and acceptance
/// scenarios: one instance stands for one database.
#[derive(Debug, Default)]
pub struct InMemoryLeaseCache {
    kept: Mutex<HeldLeases>,
    /// The hold after leaving a hub, kept apart from the leases.
    left: Mutex<Option<HoldAfterLeaving>>,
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
}
