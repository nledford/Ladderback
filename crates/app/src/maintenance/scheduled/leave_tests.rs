//! A scheduled run's queued row leaving the history tells live pages, and
//! only when it left (decision 184, point 5).

use std::sync::Arc;

use async_trait::async_trait;
use domain::execution::{OperationKind, Target, Trigger};
use domain::{AgentId, Timestamp, Uuid};

use super::*;
use crate::fakes::{
    FakeClock, FakeRetention, FakeSecrets, FakeSources, InMemoryConfigStore, InMemoryEventBus,
    InMemoryOperationStore, InMemoryScheduleStore,
};

/// An engine these tests never reach.
struct NoEngine;

#[async_trait]
impl Engine for NoEngine {
    async fn run(&self, _op: OperationId, _job: Job) -> Result<RunningJob, EngineError> {
        Err(EngineError::Unavailable {
            detail: "these tests run no job".to_owned(),
        })
    }
}

fn use_case(events: Arc<InMemoryEventBus>) -> RunMaintenance {
    RunMaintenance::new(
        Arc::new(NoEngine),
        Arc::new(FakeClock::new(Timestamp::UNIX_EPOCH)),
        Arc::new(InMemoryOperationStore::new()),
        ResolveRepository::new(Arc::new(FakeSecrets::default())),
        Arc::new(FakeRetention),
        Arc::new(InMemoryConfigStore::new()),
        Arc::default(),
        AgentId::from_uuid(Uuid::from_u128(1)),
        "demo-host".to_owned(),
        Arc::new(FakeSources),
    )
    .with_events(events)
}

fn queued_prune(n: u128) -> Operation {
    Operation::queue(
        OperationId::from_uuid(Uuid::from_u128(n)),
        OperationKind::Prune,
        Trigger::Schedule,
        Target {
            plan: None,
            repository: None,
        },
        Timestamp::UNIX_EPOCH,
    )
}

/// The rows live pages were told left the history so far.
fn told_removed(told: &mut futures::stream::BoxStream<'static, UiEvent>) -> Vec<String> {
    let mut removed = Vec::new();
    while let Some(Some(event)) = told.next().now_or_never() {
        if let UiEvent::OperationRemoved { operation } = event {
            removed.push(operation);
        }
    }
    removed
}

#[tokio::test]
async fn a_queued_row_that_leaves_the_history_is_told_to_live_pages() {
    let events = Arc::new(InMemoryEventBus::new());
    let mut told = events.subscribe().await;
    let skips = InMemoryScheduleStore::new();
    let queued = queued_prune(1);
    let saved = skips.operations().save(&queued, None).await;
    assert!(saved.is_ok(), "the log keeps the run: {saved:?}");

    let left = use_case(events).leave_queue(&queued, None, &skips).await;
    assert_eq!(left, Ok(true));
    assert_eq!(
        told_removed(&mut told),
        vec![queued.id().as_uuid().hyphenated().to_string()]
    );
}

#[tokio::test]
async fn a_queued_row_skipped_at_its_turn_names_maintained_repositories() {
    let events = Arc::new(InMemoryEventBus::new());
    let mut told = events.subscribe().await;
    let skips = InMemoryScheduleStore::new();
    let queued = queued_prune(1);
    let saved = skips.operations().save(&queued, None).await;
    assert!(saved.is_ok(), "the log keeps the run: {saved:?}");
    let skipped = SkippedRun {
        run: ScheduledRun::Maintenance {
            repository: RepositoryAlias::parse("nas").unwrap(),
            kind: ScheduledMaintenance::Prune,
        },
        due: Timestamp::UNIX_EPOCH,
        skipped_at: Timestamp::UNIX_EPOCH,
        reason: SkipReason::HeldByBackups,
    };

    let left = use_case(events)
        .leave_queue(&queued, Some(&skipped), &skips)
        .await;
    assert_eq!(left, Ok(true));
    let mut so_far = Vec::new();
    while let Some(Some(event)) = told.next().now_or_never() {
        so_far.push(event);
    }
    assert_eq!(
        so_far,
        [
            UiEvent::OperationRemoved {
                operation: queued.id().as_uuid().hyphenated().to_string(),
            },
            UiEvent::Changed {
                topics: vec![Topic::MaintainedRepositories],
            },
        ]
    );
}

#[tokio::test]
async fn a_row_no_longer_queued_is_told_to_no_page() {
    let events = Arc::new(InMemoryEventBus::new());
    let mut told = events.subscribe().await;
    let skips = InMemoryScheduleStore::new();

    let left = use_case(events)
        .leave_queue(&queued_prune(1), None, &skips)
        .await;
    assert_eq!(left, Ok(false));
    assert_eq!(told_removed(&mut told), Vec::<String>::new());
}
