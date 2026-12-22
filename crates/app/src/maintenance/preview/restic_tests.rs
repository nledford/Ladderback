//! A prune refused while restic still writes to its repository (#2173).

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};

use async_trait::async_trait;
use domain::execution::{FailureReason, PackFault};
use domain::planning::{
    AgentSettings, GroupBy, Hooks, Maintenance, RepositoryConfig, RepositorySettings,
};
use domain::repository_activity::{LockCheck, ResticJudgment};
use domain::secrets::{SecretRef, SecretValue};
use domain::{AgentId, OperationId, RepositoryId, SnapshotId, Timestamp, Uuid};
use futures::stream;

use super::*;
use crate::fakes::{
    FakeClock, FakeRetention, FakeSecrets, FakeSources, InMemoryConfigStore,
    InMemoryOperationStore, InMemoryScheduleStore,
};
use crate::ports::{JobControl, PrunePlanSummary, RepositoryKey};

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
/// `looks`, one for each look a listing takes. It answers an identify, a
/// listing and a prune's plan, the last failed with `plan` when it is set,
/// and keeps the kind of each job it was sent. A listing tells of its looks
/// first, then fails when `failing` says so; its worker fails to start,
/// telling nothing, when `unstarted` says so; each notes whether the
/// configuration's writes were free while it ran.
struct Repository {
    snapshots: Mutex<Vec<SnapshotSummary>>,
    looks: Mutex<Vec<LockCheck>>,
    plan: Mutex<Option<FailureReason>>,
    failing: Mutex<bool>,
    unstarted: Mutex<bool>,
    writes: Mutex<Option<Arc<ConfigWrites>>>,
    listed_with_writes_free: Mutex<Vec<bool>>,
    sent: Mutex<Vec<&'static str>>,
    /// The clock each listing moves on by a minute, once a test gives it.
    listing_takes_a_minute: Mutex<Option<Arc<FakeClock>>>,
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
            looks: Mutex::new(vec![locks]),
            plan: Mutex::default(),
            failing: Mutex::new(false),
            unstarted: Mutex::new(false),
            writes: Mutex::default(),
            listed_with_writes_free: Mutex::default(),
            sent: Mutex::default(),
            listing_takes_a_minute: Mutex::default(),
        })
    }

    /// Makes the prune's plan fail with `reason`, as a worker's plan that
    /// finds the repository damaged fails.
    fn plan_fails(&self, reason: FailureReason) {
        *self.plan.lock().unwrap_or_else(PoisonError::into_inner) = Some(reason);
    }

    fn shows(&self, locks: LockCheck) {
        self.looks_show(&[locks]);
    }

    /// From now on, a listing's looks at the locks show `looks`, in turn.
    fn looks_show(&self, looks: &[LockCheck]) {
        *self.looks.lock().unwrap_or_else(PoisonError::into_inner) = looks.to_vec();
    }

    /// From now on, a listing's worker fails to start, before it looks at
    /// anything.
    fn fails_to_start(&self) {
        *self
            .unstarted
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = true;
    }

    fn listings(&self) -> usize {
        self.sent().iter().filter(|kind| **kind == "ls").count()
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
                if let Some(clock) = self
                    .listing_takes_a_minute
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .as_ref()
                {
                    clock.advance(SignedDuration::from_mins(1));
                }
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
                if *self
                    .unstarted
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                {
                    return Err(EngineError::StartTimedOut);
                }
                let looks = self
                    .looks
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .clone();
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
                    events: stream::iter(
                        looks
                            .into_iter()
                            .map(EngineEvent::Locks)
                            .chain(std::iter::once(end)),
                    )
                    .boxed(),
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
    maintaining_on(engine, clock()).await
}

fn clock() -> Arc<FakeClock> {
    Arc::new(FakeClock::new(Timestamp::from_second(NOW).expect("a time")))
}

async fn maintaining_on(engine: Arc<Repository>, clock: Arc<FakeClock>) -> RunMaintenance {
    let configs = Arc::new(InMemoryConfigStore::new());
    configs
        .save(&maintained_by(Maintenance::Local))
        .await
        .expect("the configuration saves");
    maintaining_from(engine, clock, configs)
}

/// The configuration of the one repository, maintained by `maintenance`.
fn maintained_by(maintenance: Maintenance) -> AgentConfig {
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
        maintenance,
        group_by: GroupBy::default(),
        hooks: Hooks::default(),
        schedules: Default::default(),
    };
    AgentConfig::new(
        AgentSettings::default(),
        Hooks::default(),
        BTreeMap::from([(alias(), repository)]),
        Vec::new(),
    )
    .expect("a valid configuration")
}

/// [`maintaining`], recording into `store`.
async fn maintaining_into(
    engine: Arc<Repository>,
    store: Arc<InMemoryOperationStore>,
) -> RunMaintenance {
    let configs = Arc::new(InMemoryConfigStore::new());
    configs
        .save(&maintained_by(Maintenance::Local))
        .await
        .expect("the configuration saves");
    maintaining_with(engine, clock(), configs, store)
}

fn maintaining_from(
    engine: Arc<Repository>,
    clock: Arc<FakeClock>,
    configs: Arc<InMemoryConfigStore>,
) -> RunMaintenance {
    maintaining_with(
        engine,
        clock,
        configs,
        Arc::new(InMemoryOperationStore::new()),
    )
}

fn maintaining_with(
    engine: Arc<Repository>,
    clock: Arc<FakeClock>,
    configs: Arc<InMemoryConfigStore>,
    store: Arc<InMemoryOperationStore>,
) -> RunMaintenance {
    let writes: Arc<ConfigWrites> = Arc::default();
    *engine.writes.lock().unwrap_or_else(PoisonError::into_inner) = Some(writes.clone());
    RunMaintenance::new(
        engine,
        clock,
        store,
        ResolveRepository::new(Arc::new(FakeSecrets::default())),
        Arc::new(FakeRetention),
        configs,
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

/// What a scheduled prune's assessment of `engine`'s repository, each
/// listing of which takes a minute, keeps of restic.
async fn kept_of_restic(engine: Arc<Repository>) -> Vec<ResticJudgment> {
    kept_by(ScheduledMaintenance::Prune, engine).await
}

/// [`kept_of_restic`], of a scheduled run of `kind`.
async fn kept_by(kind: ScheduledMaintenance, engine: Arc<Repository>) -> Vec<ResticJudgment> {
    let clock = clock();
    *engine
        .listing_takes_a_minute
        .lock()
        .unwrap_or_else(PoisonError::into_inner) = Some(clock.clone());
    let schedules = InMemoryScheduleStore::new();
    let _ = maintaining_on(engine, clock)
        .await
        .assess_scheduled(op(), &alias(), kind, Trigger::Schedule, &schedules)
        .await;
    schedules
        .restic_judgments(RepositoryKey::Id(&repository_id()))
        .await
        .expect("the judgments are read")
}

/// Decision 255, point 10: a scheduled prune's assessment keeps what it
/// found of restic, with when its look began and ended.
#[tokio::test]
async fn a_scheduled_assessment_keeps_what_it_found_of_restic_and_when() {
    for (locks, activity) in [
        (LockCheck::Fresh, ResticActivity::Active),
        (LockCheck::Absent, ResticActivity::Quiet),
        (LockCheck::Unchecked, ResticActivity::LocksUnchecked),
    ] {
        let engine = Repository::holding(&[(30 * DAY, LADDERBACK)], locks);
        assert_eq!(
            kept_of_restic(engine).await,
            [ResticJudgment {
                activity,
                began: Timestamp::from_second(NOW).expect("a time"),
                ended: Timestamp::from_second(NOW + 60).expect("a time"),
            }],
            "{locks:?}"
        );
    }
}

/// A scheduled check runs whatever restic does, so it lists nothing to look
/// for it and keeps nothing.
#[tokio::test]
async fn a_scheduled_check_looks_for_no_restic() {
    let engine = Repository::holding(&[(30 * DAY, LADDERBACK)], LockCheck::Fresh);
    let kept = kept_by(ScheduledMaintenance::Check, engine.clone()).await;
    assert_eq!(kept, []);
    assert_eq!(engine.listings(), 0);
}

/// A listing that fails found nothing of restic, unless it saw a lock that
/// restic holds before it failed.
#[tokio::test]
async fn a_listing_that_fails_keeps_a_judgment_only_when_it_saw_restics_lock() {
    let engine = Repository::holding(&[(30 * DAY, LADDERBACK)], LockCheck::Absent);
    engine.fails_listing();
    assert_eq!(kept_of_restic(engine).await, []);
    let engine = Repository::holding(&[(30 * DAY, LADDERBACK)], LockCheck::Fresh);
    engine.fails_listing();
    let kept = kept_of_restic(engine).await;
    assert!(
        matches!(
            kept.as_slice(),
            [ResticJudgment {
                activity: ResticActivity::Active,
                ..
            }]
        ),
        "{kept:?}"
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

/// A listing that fails at the start, having seen no fresh lock, refuses
/// the prune as the review's does: restic went unjudged, and a snapshot
/// restic made since the assessment may be among those it couldn't read.
#[tokio::test]
async fn a_listing_that_fails_at_the_start_refuses_the_prune_as_the_listing_failed() {
    let engine = Repository::holding(&[(30 * DAY, LADDERBACK)], LockCheck::Absent);
    let use_case = maintaining(engine.clone()).await;
    let assessment = assessed(&use_case).await.expect("the prune is assessed");
    engine.fails_listing();
    assert!(matches!(
        use_case.start(assessment).await,
        Err(MaintenanceError::Failed(FailureReason::EngineFailed { .. }))
    ));
}

/// A worker that fails before it looks at the locks tells nothing of them:
/// never looked isn't the same as couldn't read, so the prune is refused,
/// though no look reported the lock restic holds.
#[tokio::test]
async fn a_listing_whose_worker_fails_before_it_looks_refuses_the_prune_at_its_start() {
    let engine = Repository::holding(&[(30 * DAY, LADDERBACK)], LockCheck::Absent);
    let use_case = maintaining(engine.clone()).await;
    let assessment = assessed(&use_case).await.expect("the prune is assessed");
    engine.shows(LockCheck::Fresh);
    engine.fails_to_start();
    assert!(matches!(
        use_case.start(assessment).await,
        Err(MaintenanceError::Failed(FailureReason::EngineStartTimedOut))
    ));
}

/// A queued prune whose listing fails when its turn comes ends failed as
/// the listing did.
#[test]
fn a_prune_whose_listing_fails_at_its_turn_ends_failed_as_the_listing_did() {
    let ended = |error| {
        SlotRefused::Unlisted(Box::new(error))
            .failure(&alias())
            .expect("a refusal")
    };
    let failed = FailureReason::EngineFailed {
        detail: "the repository couldn't be read".to_owned(),
    };
    assert_eq!(ended(MaintenanceError::Failed(failed.clone())), failed);
    assert_eq!(
        ended(MaintenanceError::Engine {
            detail: "no worker".to_owned()
        }),
        FailureReason::EngineUnavailable {
            detail: "no worker".to_owned()
        }
    );
    // A read given up stopped the engine with no result.
    assert_eq!(
        ended(MaintenanceError::TimedOut),
        FailureReason::EngineExited { exit_code: None }
    );
}

/// A lock restic took while the snapshots were read, and had dropped by
/// the look after, refuses the prune: a look that finds no lock doesn't
/// cancel one that found it.
#[tokio::test]
async fn a_fresh_lock_seen_by_one_look_refuses_the_prune_though_the_other_finds_none() {
    let engine = Repository::holding(&[(30 * DAY, LADDERBACK)], LockCheck::Absent);
    engine.looks_show(&[LockCheck::Fresh, LockCheck::Absent]);
    assert!(matches!(
        previewed(&engine).await,
        Err(MaintenanceError::ResticActive)
    ));
    let use_case = maintaining(engine.clone()).await;
    engine.shows(LockCheck::Absent);
    let assessment = assessed(&use_case).await.expect("the prune is assessed");
    engine.looks_show(&[LockCheck::Fresh, LockCheck::Absent]);
    assert!(matches!(
        use_case.start(assessment).await,
        Err(MaintenanceError::ResticActive)
    ));
}

/// The start's listing reads the repository's whole index, so it takes
/// its turn with the daemon's other listings: while two hold the turns, it
/// waits, having listed nothing.
#[tokio::test]
async fn the_start_lists_the_repository_in_its_turn_with_the_daemons_other_listings() {
    let engine = Repository::holding(&[(30 * DAY, LADDERBACK)], LockCheck::Absent);
    let turns: Arc<ReadTurns> = Arc::default();
    let use_case = maintaining(engine.clone())
        .await
        .with_listings(Arc::clone(&turns));
    let assessment = assessed(&use_case).await.expect("the prune is assessed");
    let first = turns.turn().await;
    let _second = turns.turn().await;
    let mut starting = Box::pin(use_case.start(assessment));
    assert!(futures::poll!(&mut starting).is_pending());
    assert_eq!(engine.listings(), 1, "only the assessment listed");
    drop(first);
    starting.await.expect("the prune starts");
    assert_eq!(engine.listings(), 2);
}

/// A start whose turn to list comes only once the read timeout ended is
/// refused, having listed nothing.
#[tokio::test]
async fn a_start_whose_turn_to_list_comes_too_late_is_refused_having_listed_nothing() {
    let engine = Repository::holding(&[(30 * DAY, LADDERBACK)], LockCheck::Absent);
    let turns: Arc<ReadTurns> = Arc::default();
    let clock = clock();
    let use_case = maintaining_on(engine.clone(), clock.clone())
        .await
        .with_listings(Arc::clone(&turns));
    let assessment = assessed(&use_case).await.expect("the prune is assessed");
    let first = turns.turn().await;
    let _second = turns.turn().await;
    let mut starting = Box::pin(use_case.start(assessment));
    assert!(futures::poll!(&mut starting).is_pending());
    clock.advance(READ_TIMEOUT);
    drop(first);
    assert!(matches!(starting.await, Err(MaintenanceError::TimedOut)));
    assert_eq!(engine.listings(), 1, "only the assessment listed");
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

/// A listing that fails with no fresh lock refuses the assessment as the
/// listing did, not as restic writing: a person's prune says so, and a
/// scheduled prune ends with that error, storing nothing (decision 184,
/// point 4), as only a refusal for restic is stored (#2398).
#[tokio::test]
async fn a_listing_that_fails_with_no_fresh_lock_refuses_the_assessment_as_the_listing_did() {
    let engine = Repository::holding(&[(30 * DAY, LADDERBACK)], LockCheck::Absent);
    engine.fails_listing();
    let store = Arc::new(InMemoryOperationStore::new());
    let use_case = maintaining_into(engine, store.clone()).await;
    assert!(matches!(
        assessed(&use_case).await,
        Err(MaintenanceError::Failed(FailureReason::EngineFailed { .. }))
    ));
    let due = DueMaintenance {
        repository: alias(),
        kind: ScheduledMaintenance::Prune,
        trigger: Trigger::Schedule,
        due: Timestamp::from_second(NOW).expect("a time"),
        until: None,
    };
    use_case.keep_scheduled(op(), &due);
    let started = use_case
        .queue_scheduled(op(), &due, &InMemoryScheduleStore::new(), || Some(()))
        .await;
    assert!(matches!(
        started,
        Err(MaintenanceError::Failed(FailureReason::EngineFailed { .. }))
    ));
    assert!(store.get(op()).await.expect("the log answers").is_none());
}

/// Whether `app::maintenance` logged a prune refused for restic since the
/// log was last read.
fn logged_restic_refusal() -> bool {
    crate::test_log::logged_by("app::maintenance")
        .iter()
        .any(|(_, line)| line.contains("(maintenance-restic-active)"))
}

/// A prune of a repository this agent no longer maintains is refused for
/// that, as the start's refusals come in their order, though restic holds
/// a lock: the log says nothing of restic.
#[tokio::test]
async fn a_prune_no_longer_maintained_here_is_refused_for_that_though_restic_writes() {
    let engine = Repository::holding(&[(30 * DAY, LADDERBACK)], LockCheck::Absent);
    let configs = Arc::new(InMemoryConfigStore::new());
    configs
        .save(&maintained_by(Maintenance::Local))
        .await
        .expect("the configuration saves");
    let use_case = maintaining_from(engine.clone(), clock(), configs.clone());
    let assessment = assessed(&use_case).await.expect("the prune is assessed");
    engine.shows(LockCheck::Fresh);
    configs
        .save(&maintained_by(Maintenance::None))
        .await
        .expect("the configuration saves");
    crate::test_log::capture_the_log();
    assert!(matches!(
        use_case.start(assessment).await,
        Err(MaintenanceError::NotOwner)
    ));
    assert!(!logged_restic_refusal());
}

/// A prune its hub holds is refused for the hold, as the start's refusals
/// come in their order, though restic holds a lock: the log says nothing
/// of restic (decision 166).
#[tokio::test]
async fn a_held_prune_is_refused_for_its_hold_though_restic_writes() {
    use domain::fleet::{HubAddress, HubPin, PublicKey, TokenTls};
    use domain::maintenance::{Grant, LeaseEpoch, RepoGrants};

    use crate::fakes::{InMemoryIdentity, InMemoryLeaseCache};
    use crate::ports::Identity as _;

    let engine = Repository::holding(&[(30 * DAY, LADDERBACK)], LockCheck::Absent);
    let clock = clock();
    let now = clock.now();
    let identity = Arc::new(InMemoryIdentity::default());
    let key = |byte| PublicKey::from_bytes([byte; 32]).expect("a key");
    identity
        .write_pin(&HubPin::new(
            key(7),
            TokenTls::Ca,
            key(9),
            HubAddress::parse("https://hub.example:9898").expect("an address"),
        ))
        .await
        .expect("the pin is kept");
    let leases = Arc::new(crate::leases::MaintenanceLeases::new(
        identity,
        Arc::new(InMemoryLeaseCache::default()),
        clock.clone(),
    ));
    leases
        .take(
            &RepoGrants {
                generation: 1,
                signed_at: now,
                grants: vec![Grant {
                    repository: repository_id(),
                    epoch: LeaseEpoch::new(1).expect("an epoch"),
                    expires_at: now + domain::SignedDuration::from_hours(7 * 24),
                    signature: domain::fleet::Signature::from_bytes([0; 64]).expect("a signature"),
                }],
                refused: Vec::new(),
                deferred: Vec::new(),
            },
            0,
            now,
        )
        .await
        .expect("the grants are kept");
    let use_case = maintaining_on(engine.clone(), clock)
        .await
        .with_leases(leases.clone());
    leases.heard_holds(Some(Vec::new()));
    let assessment = assessed(&use_case).await.expect("the prune is assessed");
    engine.shows(LockCheck::Fresh);
    leases.heard_holds(Some(vec![repository_id()]));
    crate::test_log::capture_the_log();
    assert!(matches!(
        use_case.start(assessment).await,
        Err(MaintenanceError::PruneHeld)
    ));
    assert!(!logged_restic_refusal());
}

/// A prune refused for restic says so in the log, at its review and at its
/// start, where the refusal is applied.
#[tokio::test]
async fn a_prune_refused_for_restic_is_logged_as_such_at_its_review_and_its_start() {
    let engine = Repository::holding(&[(30 * DAY, LADDERBACK)], LockCheck::Fresh);
    crate::test_log::capture_the_log();
    assert!(matches!(
        previewed(&engine).await,
        Err(MaintenanceError::ResticActive)
    ));
    assert!(logged_restic_refusal());
    engine.shows(LockCheck::Absent);
    let use_case = maintaining(engine.clone()).await;
    let assessment = assessed(&use_case).await.expect("the prune is assessed");
    engine.shows(LockCheck::Fresh);
    assert!(!logged_restic_refusal());
    assert!(matches!(
        use_case.start(assessment).await,
        Err(MaintenanceError::ResticActive)
    ));
    assert!(logged_restic_refusal());
}

/// A listing that succeeds telling no look at the locks couldn't look at
/// them: the prune goes ahead, saying restic went unchecked.
#[tokio::test]
async fn a_listing_that_tells_no_look_at_the_locks_lets_the_prune_go_ahead_with_a_warning() {
    let engine = Repository::holding(&[(30 * DAY, LADDERBACK)], LockCheck::Absent);
    engine.looks_show(&[]);
    let preview = previewed(&engine).await.expect("the preview goes ahead");
    assert_eq!(preview.warnings, [unchecked()]);
}

/// A paired machine that holds no lease on the repository is still told,
/// by a prune's preview, that restic writes to it (#2399): restic comes
/// first among a preview's refusals, and its run, refused for the lease at
/// its start, never lists the repository.
#[tokio::test]
async fn an_unleased_preview_is_refused_while_restic_writes() {
    use domain::fleet::{HubAddress, HubPin, PublicKey, TokenTls};

    use crate::fakes::{InMemoryIdentity, InMemoryLeaseCache};
    use crate::ports::Identity as _;

    let engine = Repository::holding(&[(30 * DAY, LADDERBACK)], LockCheck::Fresh);
    let clock = clock();
    let identity = Arc::new(InMemoryIdentity::default());
    let key = |byte| PublicKey::from_bytes([byte; 32]).expect("a key");
    identity
        .write_pin(&HubPin::new(
            key(7),
            TokenTls::Ca,
            key(9),
            HubAddress::parse("https://hub.example:9898").expect("an address"),
        ))
        .await
        .expect("the pin is kept");
    let leases = Arc::new(crate::leases::MaintenanceLeases::new(
        identity,
        Arc::new(InMemoryLeaseCache::default()),
        clock.clone(),
    ));
    let use_case = maintaining_on(engine.clone(), clock)
        .await
        .with_leases(leases);
    crate::test_log::capture_the_log();
    assert!(matches!(
        use_case
            .preview(op(), &alias(), &MaintenanceKind::Prune)
            .await,
        Err(MaintenanceError::ResticActive)
    ));
    assert!(logged_restic_refusal());
    assert!(!engine.sent().contains(&"prune-plan"));
}

/// A paired machine that holds no lease on the repository judges restic for
/// a prune's preview (#2399), so a listing that couldn't look at restic's
/// locks says so there too, and no other host is named.
#[tokio::test]
async fn an_unleased_preview_warns_that_restics_locks_went_unchecked() {
    use domain::fleet::{HubAddress, HubPin, PublicKey, TokenTls};

    use crate::fakes::{InMemoryIdentity, InMemoryLeaseCache};
    use crate::ports::Identity as _;

    let engine = Repository::holding(&[(30 * DAY, LADDERBACK)], LockCheck::Absent);
    engine.looks_show(&[]);
    let clock = clock();
    let identity = Arc::new(InMemoryIdentity::default());
    let key = |byte| PublicKey::from_bytes([byte; 32]).expect("a key");
    identity
        .write_pin(&HubPin::new(
            key(7),
            TokenTls::Ca,
            key(9),
            HubAddress::parse("https://hub.example:9898").expect("an address"),
        ))
        .await
        .expect("the pin is kept");
    let leases = Arc::new(crate::leases::MaintenanceLeases::new(
        identity,
        Arc::new(InMemoryLeaseCache::default()),
        clock.clone(),
    ));
    let use_case = maintaining_on(engine.clone(), clock)
        .await
        .with_leases(leases);
    let preview = use_case
        .preview(op(), &alias(), &MaintenanceKind::Prune)
        .await
        .expect("the preview goes ahead");
    assert_eq!(preview.warnings, [unchecked()]);
    assert_eq!(
        preview.other_hosts,
        domain::maintenance::OtherHosts::default()
    );
}
