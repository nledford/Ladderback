use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use async_trait::async_trait;
use domain::execution::{OperationKind, OperationStatus, Target};
use domain::secrets::SecretValue;
use domain::{AgentId, OperationId, RepositoryId, SnapshotId, Timestamp, Uuid};
use futures::StreamExt;
use futures::stream;

use super::*;
use crate::fakes::{
    FakeClock, FakeRetention, FakeSecrets, FakeSources, InMemoryConfigStore, InMemoryOperationStore,
};
use crate::ports::{ForgetSummary, JobControl};

/// A worker's control that counts the stops it is given.
struct Stops(Arc<AtomicUsize>);

#[async_trait]
impl JobControl for Stops {
    async fn stop(&mut self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}

/// An engine that finishes every forget job at once and counts them. The
/// first job to finish fires `cancel_with_the_first_result`, if there is
/// one: the cancel is there when the job ends, not before it started.
struct Counting {
    runs: Arc<AtomicUsize>,
    stops: Arc<AtomicUsize>,
    cancel_with_the_first_result: std::sync::Mutex<Option<futures::channel::oneshot::Sender<()>>>,
}

#[async_trait]
impl Engine for Counting {
    async fn run(&self, _op: OperationId, job: Job) -> Result<RunningJob, EngineError> {
        self.runs.fetch_add(1, Ordering::SeqCst);
        let Job::Forget(job) = job else {
            return Err(EngineError::StartTimedOut);
        };
        let result = EngineResult::Forget(ForgetSummary {
            repository: RepositoryId::parse(&"07".repeat(32)).expect("a repository ID"),
            removed: job.ids,
        });
        let cancel = self
            .cancel_with_the_first_result
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        Ok(RunningJob {
            events: stream::once(async move {
                if let Some(cancel) = cancel {
                    let _ = cancel.send(());
                }
                EngineEvent::Succeeded(result)
            })
            .boxed(),
            control: Box::new(Stops(Arc::clone(&self.stops))),
        })
    }
}

fn prepared(count: usize) -> PreparedMaintenance {
    let mut operation = Operation::queue(
        OperationId::from_uuid(Uuid::from_u128(1)),
        OperationKind::Forget,
        Trigger::Manual,
        Target {
            plan: None,
            repository: None,
        },
        Timestamp::UNIX_EPOCH,
    );
    operation
        .start(Timestamp::UNIX_EPOCH)
        .expect("a queued operation starts");
    PreparedMaintenance {
        operation,
        job: Job::Forget(ForgetJob {
            repository: RepositoryAccess {
                repository: "/srv/demo/repo".to_owned(),
                repo_hot: None,
                password: SecretValue::new("demo-password"),
                options: BTreeMap::new(),
                options_hot: BTreeMap::new(),
                options_cold: BTreeMap::new(),
                secrets: Vec::new(),
                id: None,
                entry: None,
            },
            ids: (0..count)
                .map(|n| SnapshotId::parse(&format!("{n:064x}")).expect("a snapshot ID"))
                .collect(),
        }),
        partition: None,
        lease: None,
        place: None,
    }
}

fn use_case(runs: &Arc<AtomicUsize>, stops: &Arc<AtomicUsize>) -> RunMaintenance {
    use_case_canceling(runs, stops, None)
}

fn use_case_canceling(
    runs: &Arc<AtomicUsize>,
    stops: &Arc<AtomicUsize>,
    cancel: Option<futures::channel::oneshot::Sender<()>>,
) -> RunMaintenance {
    RunMaintenance::new(
        Arc::new(Counting {
            runs: Arc::clone(runs),
            stops: Arc::clone(stops),
            cancel_with_the_first_result: std::sync::Mutex::new(cancel),
        }),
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

#[tokio::test]
async fn a_cancel_that_is_already_there_when_a_job_ends_starts_no_further_job() {
    let runs = Arc::new(AtomicUsize::new(0));
    let stops = Arc::new(AtomicUsize::new(0));
    // Fires as the first job reports, before the second is asked for.
    let (fire, cancel) = futures::channel::oneshot::channel::<()>();
    let finished = use_case_canceling(&runs, &stops, Some(fire))
        .execute(prepared(2 * MAX_JOB_IDS + 1), async move {
            let _ = cancel.await;
        })
        .await;
    assert_eq!(runs.load(Ordering::SeqCst), 1, "only the first job started");
    assert_eq!(finished.operation.status(), &OperationStatus::Canceled);
    let [warning] = finished.operation.warnings() else {
        panic!("one warning: {:?}", finished.operation.warnings());
    };
    assert_eq!(warning.kind, WarningKind::MaintenancePartial);
    assert_eq!(warning.during, "forget");
    assert_eq!(
        warning.detail,
        format!("{MAX_JOB_IDS}/{}", 2 * MAX_JOB_IDS + 1),
        "the first job's snapshots of all the run names"
    );
    assert_eq!(finished.result, None);
}

#[tokio::test]
async fn a_cancel_that_is_there_before_the_first_result_stops_the_worker_and_keeps_nothing() {
    let runs = Arc::new(AtomicUsize::new(0));
    let stops = Arc::new(AtomicUsize::new(0));
    let finished = use_case(&runs, &stops)
        .execute(prepared(2 * MAX_JOB_IDS + 1), futures::future::ready(()))
        .await;
    assert_eq!(runs.load(Ordering::SeqCst), 1, "only the first job started");
    assert_eq!(stops.load(Ordering::SeqCst), 1, "its worker was stopped");
    assert_eq!(finished.operation.status(), &OperationStatus::Canceled);
    assert!(
        finished.operation.warnings().is_empty(),
        "nothing had been done to report: {:?}",
        finished.operation.warnings()
    );
    assert_eq!(finished.result, None);
}

#[tokio::test]
async fn without_a_cancel_every_job_runs_and_the_result_is_one() {
    let runs = Arc::new(AtomicUsize::new(0));
    let stops = Arc::new(AtomicUsize::new(0));
    let finished = use_case(&runs, &stops)
        .execute(prepared(2 * MAX_JOB_IDS + 1), futures::future::pending())
        .await;
    assert_eq!(runs.load(Ordering::SeqCst), 3);
    assert_eq!(finished.operation.status(), &OperationStatus::Succeeded);
    let Some(EngineResult::Forget(summary)) = finished.result else {
        panic!("one merged result");
    };
    assert_eq!(summary.removed.len(), 2 * MAX_JOB_IDS + 1);
}
