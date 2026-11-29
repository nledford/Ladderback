//! A run keeps its place in the maintenance queue until `execute` ends,
//! however it ends, and gives it up then (decision 75, point 8).

use std::assert_matches;
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use domain::execution::{OperationStatus, Target};
use domain::planning::Concurrency;
use domain::secrets::SecretValue;
use domain::{AgentId, Timestamp, Uuid};
use futures::stream;

use super::*;
use crate::fakes::{
    FakeClock, FakeRetention, FakeSecrets, FakeSources, InMemoryConfigStore, InMemoryOperationStore,
};
use crate::ports::JobControl;

struct Nothing;

#[async_trait]
impl JobControl for Nothing {
    async fn stop(&mut self) {}
}

/// An engine whose every job starts and then says nothing.
struct Silent;

#[async_trait]
impl Engine for Silent {
    async fn run(&self, _op: OperationId, _job: Job) -> Result<RunningJob, EngineError> {
        Ok(RunningJob {
            events: stream::pending().boxed(),
            control: Box::new(Nothing),
        })
    }
}

/// An engine that can't be started.
struct Refuses;

#[async_trait]
impl Engine for Refuses {
    async fn run(&self, _op: OperationId, _job: Job) -> Result<RunningJob, EngineError> {
        Err(EngineError::Unavailable {
            detail: "no such file or directory".to_owned(),
        })
    }
}

fn use_case(engine: Arc<dyn Engine>) -> RunMaintenance {
    RunMaintenance::new(
        engine,
        Arc::new(FakeClock::auto_advancing(Timestamp::UNIX_EPOCH)),
        Arc::new(InMemoryOperationStore::new()),
        ResolveRepository::new(Arc::new(FakeSecrets::default())),
        Arc::new(FakeRetention),
        Arc::new(InMemoryConfigStore::new()),
        Arc::default(),
        AgentId::from_uuid(Uuid::from_u128(1)),
        "demo-host".to_owned(),
        Arc::new(FakeSources),
    )
}

fn alias(name: &str) -> RepositoryAlias {
    RepositoryAlias::parse(name).unwrap()
}

fn id(n: u128) -> OperationId {
    OperationId::from_uuid(Uuid::from_u128(n))
}

/// A running check of "nas" holding the queue's one turn, and the place
/// of a check of "laptop" waiting for it.
fn prepared(queue: &MaintenanceQueue) -> (PreparedMaintenance, Place) {
    let one = Concurrency::default();
    let place = queue.unless_going_as(&alias("nas"), id(1), one).unwrap();
    let mut next = queue.unless_going_as(&alias("laptop"), id(2), one).unwrap();
    assert!(
        next.turn().now_or_never().is_none(),
        "the limit of one holds"
    );
    let mut operation = Operation::queue(
        id(1),
        OperationKind::Check,
        Trigger::Manual,
        Target {
            plan: None,
            repository: None,
        },
        Timestamp::UNIX_EPOCH,
    );
    operation.start(Timestamp::UNIX_EPOCH).unwrap();
    let job = Job::Check(CheckJob {
        repository: RepositoryAccess {
            repository: "/srv/nas/repo".to_owned(),
            repo_hot: None,
            password: SecretValue::new("demo-password"),
            options: BTreeMap::new(),
            options_hot: BTreeMap::new(),
            options_cold: BTreeMap::new(),
            secrets: Vec::new(),
            id: None,
            entry: None,
        },
        read: domain::planning::DataRead::Structure,
    });
    let prepared = PreparedMaintenance {
        operation,
        job,
        partition: None,
        lease: None,
        place: Some(place),
    };
    (prepared, next)
}

/// The next run got the turn the ended one gave up.
fn released(queue: &MaintenanceQueue, mut next: Place) {
    assert!(
        next.turn().now_or_never().is_some(),
        "the next run didn't get its turn"
    );
    assert_eq!(queue.running(), 1, "the ended run still counts");
}

#[tokio::test]
async fn a_run_that_fails_gives_up_its_place_as_it_ends() {
    let queue = MaintenanceQueue::new();
    let (prepared, next) = prepared(&queue);
    let finished = use_case(Arc::new(Refuses))
        .execute(prepared, futures::future::pending())
        .await;
    assert_matches!(finished.operation.status(), OperationStatus::Failed { .. });
    released(&queue, next);
}

#[tokio::test]
async fn a_canceled_run_gives_up_its_place_as_it_ends() {
    let queue = MaintenanceQueue::new();
    let (prepared, next) = prepared(&queue);
    let finished = use_case(Arc::new(Silent))
        .execute(prepared, futures::future::ready(()))
        .await;
    assert_eq!(*finished.operation.status(), OperationStatus::Canceled);
    released(&queue, next);
}

#[tokio::test]
async fn a_run_dropped_while_it_runs_gives_up_its_place() {
    let queue = MaintenanceQueue::new();
    let (prepared, next) = prepared(&queue);
    let use_case = use_case(Arc::new(Silent));
    let run = use_case.execute(prepared, futures::future::pending());
    let dropped = tokio::time::timeout(Duration::from_millis(50), run).await;
    assert!(dropped.is_err(), "the silent run ended");
    released(&queue, next);
}
