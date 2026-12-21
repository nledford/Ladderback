use std::assert_matches;
use std::sync::Arc;

use async_trait::async_trait;
use domain::execution::{OperationKind, Target, Trigger};
use domain::{AgentId, OperationId, Timestamp, Uuid};

use super::*;
use crate::fakes::{
    FakeClock, FakeRetention, FakeSecrets, FakeSources, InMemoryConfigStore, InMemoryOperationStore,
};
use crate::ports::{HistoryPage, HistoryQuery, OperationDetail, Start};

/// An operation log whose writes never answer: a stalled disk.
struct Stalled;

#[async_trait]
impl OperationStore for Stalled {
    async fn noticed(
        &self,
        _condition: domain::fleet::RepositoryCondition,
        _repository: crate::ports::RepositoryKey<'_>,
    ) -> Result<Option<crate::ports::Noticed>, crate::ports::StoreError> {
        Ok(None)
    }
    async fn recover(
        &self,
        _reason: &domain::execution::FailureReason,
        _owing: &crate::ports::Owing<'_>,
    ) -> Result<crate::ports::Recovered, StoreError> {
        futures::future::pending().await
    }

    async fn save(
        &self,
        _operation: &Operation,
        _result: Option<&EngineResult>,
    ) -> Result<(), StoreError> {
        futures::future::pending().await
    }

    async fn try_start(&self, _operation: &Operation) -> Result<Start, StoreError> {
        futures::future::pending().await
    }

    async fn get(&self, _id: OperationId) -> Result<Option<OperationDetail>, StoreError> {
        Ok(None)
    }

    async fn list(&self, _query: &HistoryQuery) -> Result<HistoryPage, StoreError> {
        futures::future::pending().await
    }

    async fn ever_succeeded(&self, _plan: &domain::PlanId) -> Result<bool, StoreError> {
        futures::future::pending().await
    }

    async fn running_maintenance(
        &self,
        _repository: Option<&RepositoryId>,
    ) -> Result<Option<OperationId>, StoreError> {
        futures::future::pending().await
    }
}

fn use_case(store: Arc<dyn OperationStore>) -> RunMaintenance {
    RunMaintenance::new(
        Arc::new(crate::fakes::SimulatedEngine::new(Arc::new(
            FakeClock::auto_advancing(Timestamp::UNIX_EPOCH),
        ))),
        Arc::new(FakeClock::auto_advancing(Timestamp::UNIX_EPOCH)),
        store,
        ResolveRepository::new(Arc::new(FakeSecrets::default())),
        Arc::new(FakeRetention),
        Arc::new(InMemoryConfigStore::new()),
        Arc::default(),
        AgentId::from_uuid(Uuid::from_u128(1)),
        "demo-host".to_owned(),
        Arc::new(FakeSources),
    )
}

fn operation() -> Operation {
    Operation::queue(
        OperationId::from_uuid(Uuid::from_u128(1)),
        OperationKind::Check,
        Trigger::Manual,
        Target {
            plan: None,
            repository: None,
        },
        Timestamp::UNIX_EPOCH,
    )
}

#[tokio::test]
async fn a_write_the_log_never_answers_is_given_up_on_and_noted() {
    let mut errors = Vec::new();
    let use_case = use_case(Arc::new(Stalled));
    tokio::time::timeout(
        std::time::Duration::from_secs(5),
        use_case.record(&operation(), &None, &mut errors),
    )
    .await
    .expect("the write is given up on");
    assert_matches!(
        errors.as_slice(),
        [StoreError::Unavailable { .. }],
        "{errors:?}"
    );
}

#[tokio::test]
async fn a_write_the_log_answers_is_not_noted() {
    let mut errors = Vec::new();
    use_case(Arc::new(InMemoryOperationStore::new()))
        .record(&operation(), &None, &mut errors)
        .await;
    assert!(errors.is_empty(), "{errors:?}");
}

/// The double stays stalled for the one write of the log that no use case
/// in this module issues: ending what a stopped daemon left unfinished.
#[tokio::test]
async fn a_stalled_log_never_answers_a_recovery_either() {
    let answered = tokio::time::timeout(
        std::time::Duration::from_millis(100),
        Stalled.recover(
            &domain::execution::FailureReason::DaemonStopped,
            &crate::fakes::owing_at(domain::Timestamp::UNIX_EPOCH),
        ),
    )
    .await;
    assert!(answered.is_err(), "a stalled log answers nothing");
}
