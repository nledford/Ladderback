//! History use cases: reading the operation log (technical design §3.2).

use std::sync::Arc;

use domain::{OperationId, PlanId, Timestamp};

use crate::ports::{
    HistoryPage, HistoryQuery, OperationDetail, OperationStore, PageSize, StoreError,
};

/// Lists operations, newest first, a page at a time.
pub struct ListOperations {
    store: Arc<dyn OperationStore>,
}

impl ListOperations {
    pub fn new(store: Arc<dyn OperationStore>) -> Self {
        Self { store }
    }

    /// One page of history. `plan` limits it to one plan's operations;
    /// `after` continues from a page's `next`. This use case clamps a size
    /// for internal callers: `None` asks for the default
    /// ([`DEFAULT_PAGE_SIZE`](crate::ports::DEFAULT_PAGE_SIZE)), and no page
    /// holds more than [`MAX_PAGE_SIZE`](crate::ports::MAX_PAGE_SIZE) or
    /// fewer than one. The HTTP route validates `limit` strictly before
    /// reaching here (decision 259).
    pub async fn list(
        &self,
        plan: Option<PlanId>,
        after: Option<OperationId>,
        limit: Option<usize>,
    ) -> Result<HistoryPage, StoreError> {
        self.list_between(plan, after, limit, None, None).await
    }

    /// One page of history in an export window: `since` is inclusive and
    /// `until` is exclusive, both on the operation's queued-at instant.
    pub async fn list_between(
        &self,
        plan: Option<PlanId>,
        after: Option<OperationId>,
        limit: Option<usize>,
        since: Option<Timestamp>,
        until: Option<Timestamp>,
    ) -> Result<HistoryPage, StoreError> {
        let limit = limit.map_or(PageSize::DEFAULT, PageSize::new);
        self.store
            .list(&HistoryQuery {
                plan,
                runs: None,
                after,
                limit,
                since,
                until,
            })
            .await
    }
}

/// Reads one operation: what happened, with its warnings.
pub struct GetOperation {
    store: Arc<dyn OperationStore>,
}

impl GetOperation {
    pub fn new(store: Arc<dyn OperationStore>) -> Self {
        Self { store }
    }

    /// The operation, or `None` when the log has none with this ID.
    pub async fn get(&self, id: OperationId) -> Result<Option<OperationDetail>, StoreError> {
        self.store.get(id).await
    }
}
