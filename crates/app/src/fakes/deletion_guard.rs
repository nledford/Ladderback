//! A [`DeletionGuard`] in memory.

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, PoisonError};

use async_trait::async_trait;
use domain::OperationId;
use domain::fleet::{
    DeletionMarker, PairBlocked, PairingAttempt, PairingAttemptId, PairingUnderway,
};

use crate::ports::{DeletionGuard, StoreError};

/// The markers of the prunes that are deleting, in memory, for use-case
/// tests and acceptance scenarios: one instance stands for one database,
/// so a use case built again on it stands for one after a restart.
#[derive(Debug, Default)]
pub struct InMemoryDeletionGuard {
    markers: Mutex<Vec<DeletionMarker>>,
    /// What every call fails with, while it is set.
    failing: Mutex<Option<StoreError>>,
    /// The deletion holds there are, by prune. A marker counts while its
    /// hold is held or can't be opened; one with no hold doesn't.
    holds: Mutex<HashMap<OperationId, Hold>>,
}

/// A prune's deletion hold, as the store finds it on disk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hold {
    /// Its worker holds it.
    Held,
    /// Its worker exited.
    LetGo,
    /// It is there but can't be opened.
    Unopenable,
}

impl InMemoryDeletionGuard {
    /// Every call from now on fails with `error`, as on a database that
    /// can't be read or written.
    pub fn fail(&self, error: StoreError) {
        *self.failing.lock().unwrap_or_else(PoisonError::into_inner) = Some(error);
    }

    /// Every marker kept, those whose worker let go of its hold too: what
    /// a drop has left.
    pub fn kept(&self) -> Vec<DeletionMarker> {
        self.markers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// The worker of the prune `operation` takes its deletion hold, as it
    /// does before it asks to delete.
    pub fn hold(&self, operation: OperationId) {
        self.holds().insert(operation, Hold::Held);
    }

    /// The worker of the prune `operation` let go of its deletion hold:
    /// it exited.
    pub fn release(&self, operation: OperationId) {
        self.holds().insert(operation, Hold::LetGo);
    }

    /// The deletion hold of the prune `operation` is there, but can't be
    /// opened.
    pub fn unopenable(&self, operation: OperationId) {
        self.holds().insert(operation, Hold::Unopenable);
    }

    fn holds(&self) -> MutexGuard<'_, HashMap<OperationId, Hold>> {
        self.holds.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether no worker of the prune `operation` can be deleting: its
    /// hold is free, or gone.
    fn let_go(&self, operation: OperationId) -> bool {
        !matches!(
            self.holds().get(&operation),
            Some(Hold::Held | Hold::Unopenable)
        )
    }

    /// The markers, or the error a test set.
    fn markers(&self) -> Result<MutexGuard<'_, Vec<DeletionMarker>>, StoreError> {
        if let Some(error) = self
            .failing
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
        {
            return Err(error);
        }
        Ok(self.markers.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

#[async_trait]
impl DeletionGuard for InMemoryDeletionGuard {
    async fn begin_deletion(
        &self,
        marker: &DeletionMarker,
    ) -> Result<Result<(), PairingUnderway>, StoreError> {
        let mut markers = self.markers()?;
        if !markers
            .iter()
            .any(|kept| kept.operation == marker.operation)
        {
            markers.push(marker.clone());
        }
        Ok(Ok(()))
    }

    async fn end_deletion(&self, operation: OperationId) -> Result<(), StoreError> {
        self.markers()?.retain(|kept| kept.operation != operation);
        Ok(())
    }

    async fn deleting(&self) -> Result<Vec<DeletionMarker>, StoreError> {
        let mut markers = self.markers()?.clone();
        markers.retain(|marker| !self.let_go(marker.operation));
        markers.sort_by_key(|marker| (marker.since, marker.operation));
        Ok(markers)
    }

    async fn drop_markers(&self) -> Result<u64, StoreError> {
        let mut markers = self.markers()?;
        let before = markers.len();
        markers.retain(|marker| !self.let_go(marker.operation));
        let dropped = before.saturating_sub(markers.len());
        Ok(u64::try_from(dropped).unwrap_or(u64::MAX))
    }

    async fn begin_pairing(
        &self,
        attempt: &PairingAttempt,
    ) -> Result<Result<(), PairBlocked>, StoreError> {
        todo!("{attempt:?}")
    }

    async fn end_pairing(&self, holder: PairingAttemptId) -> Result<(), StoreError> {
        todo!("{holder:?}")
    }
}
