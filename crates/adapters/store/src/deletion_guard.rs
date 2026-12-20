//! The markers of the prunes that are deleting (I1; §7.3; #2214; table
//! `maintenance_deleting`): the `DeletionGuard` port on the store's own
//! file, which the daemon and `ladderback pair` both open.

use app::ports::{DeletionGuard, StoreError};
use async_trait::async_trait;
use domain::OperationId;
use domain::fleet::DeletionMarker;

use crate::SqliteStore;

#[async_trait]
impl DeletionGuard for SqliteStore {
    async fn begin_deletion(&self, marker: &DeletionMarker) -> Result<(), StoreError> {
        todo!("{marker:?}")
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
