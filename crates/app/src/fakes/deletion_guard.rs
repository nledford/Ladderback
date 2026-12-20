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
}

impl InMemoryDeletionGuard {
    fn markers(&self) -> MutexGuard<'_, Vec<DeletionMarker>> {
        self.markers.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[async_trait]
impl DeletionGuard for InMemoryDeletionGuard {
    async fn begin_deletion(&self, marker: &DeletionMarker) -> Result<(), StoreError> {
        todo!("{marker:?} {:?}", self.markers())
    }

    async fn end_deletion(&self, operation: OperationId) -> Result<(), StoreError> {
        todo!("{operation:?}")
    }

    async fn deleting(&self) -> Result<Vec<DeletionMarker>, StoreError> {
        todo!()
    }

    async fn sweep(&self, running: &[OperationId]) -> Result<u64, StoreError> {
        todo!("{running:?}")
    }

    async fn drop_markers(&self) -> Result<(), StoreError> {
        todo!()
    }
}
