//! Each run's own log (technical design §9 `op_logs`; §16, decision 204,
//! points 1 and 2): the `RunLogStore` port on the store's own file.

use app::ports::{RunLogStore, StoreError};
use async_trait::async_trait;
use domain::run_log::{RunLines, RunLogPage};
use domain::{OperationId, Timestamp};

use crate::SqliteStore;

#[async_trait]
impl RunLogStore for SqliteStore {
    async fn keep(&self, _runs: &[RunLines], _now: Timestamp) -> Result<(), StoreError> {
        todo!()
    }

    async fn sweep(&self, _now: Timestamp) -> Result<(), StoreError> {
        todo!()
    }

    async fn page(
        &self,
        _operation: OperationId,
        _before: Option<u64>,
    ) -> Result<RunLogPage, StoreError> {
        todo!()
    }
}
