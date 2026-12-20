//! A [`DeletionGuard`] in memory.

use std::sync::{Mutex, MutexGuard, PoisonError};

use async_trait::async_trait;
use domain::OperationId;
use domain::fleet::DeletionMarker;

use crate::ports::{DeletionGuard, StoreError};

/// The markers of the prunes that are deleting, in memory, for use-case
/// tests and acceptance scenarios: one instance stands for one database,
/// so a use case built again on it stands for one after a restart.
#[derive(Debug, Default)]
pub struct InMemoryDeletionGuard {
    markers: Mutex<Vec<DeletionMarker>>,
    /// What every call fails with, while it is set.
    failing: Mutex<Option<StoreError>>,
}

impl InMemoryDeletionGuard {
    /// Every call from now on fails with `error`, as on a database that
    /// can't be read or written.
    pub fn fail(&self, error: StoreError) {
        *self.failing.lock().unwrap_or_else(PoisonError::into_inner) = Some(error);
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
    async fn begin_deletion(&self, marker: &DeletionMarker) -> Result<(), StoreError> {
        let mut markers = self.markers()?;
        if !markers
            .iter()
            .any(|kept| kept.operation == marker.operation)
        {
            markers.push(marker.clone());
        }
        Ok(())
    }

    async fn end_deletion(&self, operation: OperationId) -> Result<(), StoreError> {
        self.markers()?.retain(|kept| kept.operation != operation);
        Ok(())
    }

    async fn deleting(&self) -> Result<Vec<DeletionMarker>, StoreError> {
        let mut markers = self.markers()?.clone();
        markers.sort_by_key(|marker| (marker.since, marker.operation));
        Ok(markers)
    }

    async fn sweep(&self, running: &[OperationId]) -> Result<u64, StoreError> {
        let mut markers = self.markers()?;
        let before = markers.len();
        markers.retain(|kept| running.contains(&kept.operation));
        Ok(u64::try_from(before.saturating_sub(markers.len())).unwrap_or(u64::MAX))
    }

    async fn drop_markers(&self) -> Result<(), StoreError> {
        self.markers()?.clear();
        Ok(())
    }
}
