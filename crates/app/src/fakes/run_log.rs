use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use async_trait::async_trait;
use domain::run_log::{RunLines, RunLogPage};
use domain::{OperationId, Timestamp};

use crate::fakes::InMemoryOperationStore;
use crate::ports::{RunLogStore, StoreError};

/// Each run's log, kept in memory, for use-case tests and acceptance
/// scenarios. It keeps what the real store keeps, within the same caps.
#[derive(Default)]
pub struct InMemoryRunLog {
    /// The operation log in the same database, whose operations' ends the
    /// retention counts from, and without whose operation no line is kept.
    operations: Arc<InMemoryOperationStore>,
    /// Whether it refuses every call, as a database that fails does.
    failing: AtomicBool,
}

impl InMemoryRunLog {
    /// Shares a database with `operations`, as the real stores do.
    pub fn with_operations(operations: Arc<InMemoryOperationStore>) -> Self {
        Self {
            operations,
            ..Self::default()
        }
    }

    /// The operation log in the same database.
    pub fn operations(&self) -> Arc<InMemoryOperationStore> {
        Arc::clone(&self.operations)
    }

    /// From now on, refuses every call.
    pub fn fail(&self) {
        self.failing.store(true, Ordering::SeqCst);
    }
}

#[async_trait]
impl RunLogStore for InMemoryRunLog {
    async fn keep(&self, _given: &[RunLines], _now: Timestamp) -> Result<(), StoreError> {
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
