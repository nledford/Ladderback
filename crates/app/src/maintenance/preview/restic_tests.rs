//! A prune refused while restic still writes to its repository (#2173).

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};

use async_trait::async_trait;
use domain::execution::{FailureReason, PackFault};
use domain::planning::{
    AgentSettings, GroupBy, Hooks, Maintenance, RepositoryConfig, RepositorySettings,
};
use domain::repository_activity::LockCheck;
use domain::secrets::{SecretRef, SecretValue};
use domain::{AgentId, OperationId, RepositoryId, SnapshotId, Timestamp, Uuid};
use futures::stream;

use super::*;
use crate::fakes::{
    FakeClock, FakeRetention, FakeSecrets, FakeSources, InMemoryConfigStore, InMemoryOperationStore,
};
use crate::ports::{JobControl, PrunePlanSummary};

const DAY: i64 = 24 * 60 * 60;
const NOW: i64 = 1_000 * DAY;
const RESTIC: &str = "restic 0.19.1";
const LADDERBACK: &str = "ladderback 0.4.0";

struct Gone;

#[async_trait]
impl JobControl for Gone {
    async fn stop(&mut self) {}
}

fn repository_id() -> RepositoryId {
    RepositoryId::parse(&"07".repeat(32)).expect("a repository ID")
}

/// An engine of one repository holding `snapshots`, whose `locks/` shows
/// `locks`. It answers an identify, a listing and a prune's plan, the last
/// failed with `plan` when it is set, and keeps the kind of each job it was
/// sent. A listing tells of the locks first, then fails when `failing` says
/// so; each notes whether the configuration's writes were free while it ran.
struct Repository {
    snapshots: Mutex<Vec<SnapshotSummary>>,
    locks: Mutex<LockCheck>,
    plan: Mutex<Option<FailureReason>>,
    failing: Mutex<bool>,
    writes: Mutex<Option<Arc<ConfigWrites>>>,
    listed_with_writes_free: Mutex<Vec<bool>>,
    sent: Mutex<Vec<&'static str>>,
}

impl Repository {
    fn holding(snapshots: &[(i64, &str)], locks: LockCheck) -> Arc<Self> {
        Arc::new(Self {
            snapshots: Mutex::new(
                snapshots
                    .iter()
                    .enumerate()
                    .map(|(n, (ago, program))| snapshot(n, NOW - ago, program))
                    .collect(),
            ),
            locks: Mutex::new(locks),
            plan: Mutex::default(),
            failing: Mutex::new(false),
            writes: Mutex::default(),
            listed_with_writes_free: Mutex::default(),
            sent: Mutex::default(),
        })
    }

    /// Makes the prune's plan fail with `reason`, as a worker's plan that
    /// finds the repository damaged fails.
    fn plan_fails(&self, reason: FailureReason) {
        *self.plan.lock().unwrap_or_else(PoisonError::into_inner) = Some(reason);
    }

    fn shows(&self, locks: LockCheck) {
        *self.locks.lock().unwrap_or_else(PoisonError::into_inner) = locks;
    }

    /// From now on, each listing fails once it has told of the locks.
    fn fails_listing(&self) {
        *self.failing.lock().unwrap_or_else(PoisonError::into_inner) = true;
    }

    fn listed_with_writes_free(&self) -> Vec<bool> {
        self.listed_with_writes_free
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn sent(&self) -> Vec<&'static str> {
        self.sent
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

fn snapshot(n: usize, time: i64, program: &str) -> SnapshotSummary {
    SnapshotSummary {
        id: SnapshotId::parse(&format!("{n:064x}")).expect("a snapshot ID"),
        time: Timestamp::from_second(time).expect("a time"),
        offset: domain::Offset::UTC,
        hostname: "demo-host".to_owned(),
        label: String::new(),
        program_version: program.to_owned(),
        tags: Vec::new(),
        paths: vec!["/home/demo".to_owned()],
        paths_truncated: false,
        tags_truncated: false,
    }
}

#[async_trait]
impl Engine for Repository {
    async fn run(&self, _op: OperationId, job: Job) -> Result<RunningJob, EngineError> {
        let (kind, result) = match job {
            Job::Identify(_) => (
                "identify",
                EngineResult::Repository {
                    id: repository_id(),
                },
            ),
            Job::Ls(_) => {
                self.sent
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push("ls");
                if let Some(writes) = self
                    .writes
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .as_ref()
                {
                    let free = writes.try_lock().is_some();
                    self.listed_with_writes_free
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .push(free);
                }
                let locks = *self.locks.lock().unwrap_or_else(PoisonError::into_inner);
                let end = if *self.failing.lock().unwrap_or_else(PoisonError::into_inner) {
                    EngineEvent::Failed(FailureReason::EngineFailed {
                        detail: "the repository couldn't be read".to_owned(),
                    })
                } else {
                    EngineEvent::Succeeded(EngineResult::Snapshots(
                        self.snapshots
                            .lock()
                            .unwrap_or_else(PoisonError::into_inner)
                            .clone(),
                    ))
                };
                return Ok(RunningJob {
                    events: stream::iter([EngineEvent::Locks(locks), end]).boxed(),
                    control: Box::new(Gone),
                });
            }
            Job::PrunePlan(_) => {
                let failure = self
                    .plan
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .clone();
                if let Some(reason) = failure {
                    self.sent
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .push("prune-plan");
                    return Ok(RunningJob {
                        events: stream::iter([EngineEvent::Failed(reason)]).boxed(),
                        control: Box::new(Gone),
                    });
                }
                (
                    "prune-plan",
                    EngineResult::PrunePlan(PrunePlanSummary {
                        repository: repository_id(),
                        packs_marked: 0,
                        packs_deleted: 0,
                        packs_recovered: 0,
                        bytes_deleted: 0,
                    }),
                )
            }
            Job::Prune(_) => {
                self.sent
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push("prune");
                return Err(EngineError::StartTimedOut);
            }
            _ => return Err(EngineError::StartTimedOut),
        };
        self.sent
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(kind);
        Ok(RunningJob {
            events: stream::iter([EngineEvent::Succeeded(result)]).boxed(),
            control: Box::new(Gone),
        })
    }
}

fn alias() -> RepositoryAlias {
    RepositoryAlias::parse("demo").expect("an alias")
}

async fn maintaining(engine: Arc<Repository>) -> RunMaintenance {
    let repository = RepositoryConfig {
        locations: Default::default(),
        id: None,
        settings: RepositorySettings {
            repository: "/srv/demo/repo".to_owned(),
            repo_hot: None,
            password: SecretRef::Inline(SecretValue::new("correct-horse".to_owned())),
            options: BTreeMap::new(),
            options_hot: BTreeMap::new(),
            options_cold: BTreeMap::new(),
        },
        maintenance: Maintenance::Local,
        group_by: GroupBy::default(),
        hooks: Hooks::default(),
        schedules: Default::default(),
    };
    let config = AgentConfig::new(
        AgentSettings::default(),
        Hooks::default(),
        BTreeMap::from([(alias(), repository)]),
        Vec::new(),
    )
    .expect("a valid configuration");
    let configs = InMemoryConfigStore::new();
    configs
        .save(&config)
        .await
        .expect("the configuration saves");
    let writes: Arc<ConfigWrites> = Arc::default();
    *engine.writes.lock().unwrap_or_else(PoisonError::into_inner) = Some(writes.clone());
    RunMaintenance::new(
        engine,
        Arc::new(FakeClock::new(Timestamp::from_second(NOW).expect("a time"))),
        Arc::new(InMemoryOperationStore::new()),
        ResolveRepository::new(Arc::new(FakeSecrets::default())),
        Arc::new(FakeRetention),
        Arc::new(configs),
        writes,
        AgentId::from_uuid(Uuid::from_u128(1)),
        "demo-host".to_owned(),
        Arc::new(FakeSources),
    )
}

fn op() -> OperationId {
    OperationId::from_uuid(Uuid::from_u128(1))
}

async fn previewed(engine: &Arc<Repository>) -> Result<Previewed, MaintenanceError> {
    maintaining(engine.clone())
        .await
        .preview(op(), &alias(), &MaintenanceKind::Prune)
        .await
}

async fn assessed(use_case: &RunMaintenance) -> Result<MaintenanceAssessment, MaintenanceError> {
    use_case
        .assess(op(), &alias(), MaintenanceKind::Prune)
        .await
}

#[tokio::test]
async fn a_recent_restic_snapshot_after_ladderbacks_first_refuses_the_preview_before_its_plan() {
    let engine = Repository::holding(&[(30 * DAY, LADDERBACK), (DAY, RESTIC)], LockCheck::Absent);
    assert!(matches!(
        previewed(&engine).await,
        Err(MaintenanceError::ResticActive)
    ));
    assert!(
        !engine.sent().contains(&"prune-plan"),
        "{:?}",
        engine.sent()
    );
}

#[tokio::test]
async fn a_recent_restic_snapshot_after_ladderbacks_first_refuses_the_run_before_its_prune() {
    let engine = Repository::holding(&[(30 * DAY, LADDERBACK), (DAY, RESTIC)], LockCheck::Absent);
    let use_case = maintaining(engine.clone()).await;
    assert!(matches!(
        assessed(&use_case).await,
        Err(MaintenanceError::ResticActive)
    ));
    assert!(!engine.sent().contains(&"prune"), "{:?}", engine.sent());
}

/// Restic still writing to the repository is the refusal a preview gives
/// when its plan would also be refused for the repository's damage, a pack
/// gone from storage (#2231) or data no index lists (decision 223): restic's
/// own prune may be what deleted the pack or the index file, so the person
/// stops restic before judging the damage. Once restic is quiet, the plan's
/// refusal is the answer.
#[tokio::test]
async fn restic_still_writing_refuses_the_preview_before_its_plans_damage() {
    for damage in [
        FailureReason::PruneRefusedPackMissing {
            what: PackFault::Missing,
            pack: "c0ffee00".to_owned(),
            detail: "Error: Pack `c0ffee00` does not exist.".to_owned(),
        },
        FailureReason::PruneRefusedDamaged {
            detail: "Error: Tree ID `c0ffee00` not found in index".to_owned(),
        },
    ] {
        let engine = Repository::holding(&[(30 * DAY, LADDERBACK)], LockCheck::Fresh);
        engine.plan_fails(damage.clone());
        assert!(matches!(
            previewed(&engine).await,
            Err(MaintenanceError::ResticActive)
        ));
        assert!(
            !engine.sent().contains(&"prune-plan"),
            "{:?}",
            engine.sent()
        );

        engine.shows(LockCheck::Absent);
        let Err(MaintenanceError::Failed(reason)) = previewed(&engine).await else {
            panic!("the plan's refusal isn't the answer once restic is quiet");
        };
        assert_eq!(reason, damage);
    }
}

#[tokio::test]
async fn a_restic_snapshot_older_than_ladderbacks_first_lets_the_prune_go_ahead() {
    let engine = Repository::holding(
        &[(3 * DAY, RESTIC), (2 * DAY, LADDERBACK)],
        LockCheck::Absent,
    );
    let preview = previewed(&engine).await.expect("the preview goes ahead");
    assert!(preview.warnings.is_empty());
    assert!(engine.sent().contains(&"prune-plan"));
}

#[tokio::test]
async fn restic_stopped_more_than_7_days_ago_lets_the_prune_go_ahead() {
    let engine = Repository::holding(
        &[(30 * DAY, LADDERBACK), (8 * DAY, RESTIC)],
        LockCheck::Absent,
    );
    let use_case = maintaining(engine).await;
    let assessment = assessed(&use_case).await.expect("the prune is assessed");
    use_case.start(assessment).await.expect("the prune starts");
}

#[tokio::test]
async fn a_fresh_restic_lock_refuses_the_preview_and_the_run() {
    let engine = Repository::holding(&[(30 * DAY, LADDERBACK)], LockCheck::Fresh);
    assert!(matches!(
        previewed(&engine).await,
        Err(MaintenanceError::ResticActive)
    ));
    let use_case = maintaining(engine.clone()).await;
    assert!(matches!(
        assessed(&use_case).await,
        Err(MaintenanceError::ResticActive)
    ));
    let sent = engine.sent();
    assert!(
        !sent.contains(&"prune-plan") && !sent.contains(&"prune"),
        "{sent:?}"
    );
}

#[tokio::test]
async fn restic_that_starts_after_the_assessment_refuses_the_prune_at_its_start() {
    let engine = Repository::holding(&[(30 * DAY, LADDERBACK)], LockCheck::Absent);
    let use_case = maintaining(engine.clone()).await;
    let assessment = assessed(&use_case).await.expect("the prune is assessed");
    engine.shows(LockCheck::Fresh);
    assert!(matches!(
        use_case.start(assessment).await,
        Err(MaintenanceError::ResticActive)
    ));
    assert!(!engine.sent().contains(&"prune"));
}

#[tokio::test]
async fn locks_that_cant_be_looked_at_let_the_prune_go_ahead_with_a_warning() {
    let unchecked = Warning {
        kind: WarningKind::ResticLocksUnchecked,
        item: None,
        during: "prune".to_owned(),
        detail: String::new(),
    };
    let engine = Repository::holding(&[(30 * DAY, LADDERBACK)], LockCheck::Unchecked);
    let preview = previewed(&engine).await.expect("the preview goes ahead");
    assert_eq!(preview.warnings, std::slice::from_ref(&unchecked));
    let use_case = maintaining(engine).await;
    let assessment = assessed(&use_case).await.expect("the prune is assessed");
    let prepared = use_case.start(assessment).await.expect("the prune starts");
    assert_eq!(prepared.operation().warnings(), [unchecked]);
}

#[test]
fn a_prune_refused_at_its_turn_for_restic_ends_under_its_code() {
    let failure = SlotRefused::ResticActive
        .failure(&alias())
        .expect("a refusal");
    assert_eq!(
        failure,
        FailureReason::TurnRefused(domain::execution::TurnRefusal::ResticActive { alias: alias() })
    );
}

fn unchecked() -> Warning {
    Warning {
        kind: WarningKind::ResticLocksUnchecked,
        item: None,
        during: "prune".to_owned(),
        detail: String::new(),
    }
}

#[tokio::test]
async fn a_fresh_lock_refuses_the_review_though_its_listing_fails() {
    let engine = Repository::holding(&[(30 * DAY, LADDERBACK)], LockCheck::Fresh);
    engine.fails_listing();
    assert!(matches!(
        previewed(&engine).await,
        Err(MaintenanceError::ResticActive)
    ));
}

#[tokio::test]
async fn a_fresh_lock_refuses_the_prune_at_its_start_though_its_listing_fails() {
    let engine = Repository::holding(&[(30 * DAY, LADDERBACK)], LockCheck::Absent);
    let use_case = maintaining(engine.clone()).await;
    let assessment = assessed(&use_case).await.expect("the prune is assessed");
    engine.shows(LockCheck::Fresh);
    engine.fails_listing();
    assert!(matches!(
        use_case.start(assessment).await,
        Err(MaintenanceError::ResticActive)
    ));
}

#[tokio::test]
async fn a_listing_that_fails_at_the_start_lets_the_prune_go_ahead_saying_restic_went_unchecked() {
    let engine = Repository::holding(&[(30 * DAY, LADDERBACK)], LockCheck::Absent);
    let use_case = maintaining(engine.clone()).await;
    let assessment = assessed(&use_case).await.expect("the prune is assessed");
    engine.fails_listing();
    let prepared = use_case.start(assessment).await.expect("the prune starts");
    assert_eq!(prepared.operation().warnings(), [unchecked()]);
}

#[tokio::test]
async fn locks_that_cant_be_looked_at_by_the_start_warn_on_the_run() {
    let engine = Repository::holding(&[(30 * DAY, LADDERBACK)], LockCheck::Absent);
    let use_case = maintaining(engine.clone()).await;
    let assessment = assessed(&use_case).await.expect("the prune is assessed");
    engine.shows(LockCheck::Unchecked);
    let prepared = use_case.start(assessment).await.expect("the prune starts");
    assert_eq!(prepared.operation().warnings(), [unchecked()]);
}

/// The start lists the repository again, which may take as long as a
/// read may, without holding the configuration's writes: a plan's edit
/// and another repository's start don't wait for it.
#[tokio::test]
async fn the_start_lists_the_repository_with_the_configuration_free() {
    let engine = Repository::holding(&[(30 * DAY, LADDERBACK)], LockCheck::Absent);
    let use_case = maintaining(engine.clone()).await;
    let assessment = assessed(&use_case).await.expect("the prune is assessed");
    use_case.start(assessment).await.expect("the prune starts");
    assert_eq!(engine.listed_with_writes_free(), [true, true]);
}

#[tokio::test]
async fn a_listing_that_fails_with_no_fresh_lock_fails_the_review_as_the_listing_did() {
    let engine = Repository::holding(&[(30 * DAY, LADDERBACK)], LockCheck::Absent);
    engine.fails_listing();
    assert!(matches!(
        previewed(&engine).await,
        Err(MaintenanceError::Failed(FailureReason::EngineFailed { .. }))
    ));
}
