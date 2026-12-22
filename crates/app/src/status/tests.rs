//! What the summary takes each operation for: which counts as a plan's last
//! success, and which repository an operation tells of reading.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use domain::execution::plan_state::{PlanActivity, PlanState};
use domain::execution::skipped::SkipReason;
use domain::execution::{
    FailureReason, Operation, OperationKind, OperationStatus, Target, Trigger, Warning, WarningKind,
};
use domain::fleet::{
    Attention, Coverage, CoveredMachine, CoveredPlan, EpochSeconds, LastGoodBackup, ReportedSkips,
    coverage,
};
use domain::planning::{
    AgentConfig, AgentSettings, CronExpression, Hooks, Maintenance, Plan, RepositoryConfig,
    RepositorySettings, Schedule, ScheduledMaintenance, Source,
};
use domain::secrets::{SecretRef, SecretValue};
use domain::{OperationId, PlanId, RepositoryAlias, SignedDuration, TimeZone, Timestamp, Uuid};
use serde_json::json;

use super::{
    NextMaintenance, ReadStatus, Status, coverage_dto, plan_activity_dto, plan_state_dto,
    untold_failures_dto,
};
use crate::fakes::{FakeClock, InMemoryConfigStore, InMemoryOperationStore};
use crate::ports::{
    ConfigStore, HistoryPage, HistoryQuery, OperationDetail, OperationStore, Owing, Recovered,
    ScheduleStore, Start, StoreError,
};

fn now() -> Timestamp {
    Timestamp::from_second(1_800_000_000).unwrap_or_else(|e| panic!("a time: {e:?}"))
}

fn alias(text: &str) -> RepositoryAlias {
    RepositoryAlias::parse(text).unwrap_or_else(|e| panic!("an alias: {e:?}"))
}

fn plan_id(text: &str) -> PlanId {
    PlanId::parse(text).unwrap_or_else(|e| panic!("a plan ID: {e:?}"))
}

fn repository(name: &str) -> RepositoryConfig {
    RepositoryConfig {
        locations: Default::default(),
        settings: RepositorySettings {
            repository: format!("/home/demo/scratch/{name}"),
            repo_hot: None,
            password: SecretRef::Inline(SecretValue::new("demo-password")),
            options: BTreeMap::new(),
            options_hot: BTreeMap::new(),
            options_cold: BTreeMap::new(),
        },
        id: None,
        maintenance: Maintenance::None,
        group_by: Default::default(),
        hooks: Default::default(),
        schedules: Default::default(),
    }
}

/// The repositories "nas" and "office", and the plan "home" on "nas".
fn config() -> AgentConfig {
    let repositories = ["nas", "office"]
        .into_iter()
        .map(|name| (alias(name), repository(name)))
        .collect();
    let home = Plan::new(
        plan_id("home"),
        alias("nas"),
        vec![Source::parse("/home/demo/home").unwrap_or_else(|e| panic!("a source: {e:?}"))],
    );
    AgentConfig::new(
        AgentSettings::default(),
        Hooks::default(),
        repositories,
        vec![home],
    )
    .unwrap_or_else(|e| panic!("a valid configuration: {e:?}"))
}

/// The same, with the plan "home" run daily at 03:00 UTC.
fn daily_config() -> AgentConfig {
    let base = config();
    let home = Plan {
        schedule: Some(Schedule::new(
            CronExpression::parse("0 3 * * *").unwrap_or_else(|e| panic!("a cron: {e:?}")),
        )),
        ..base.plans()[0].clone()
    };
    AgentConfig::new(
        AgentSettings::default(),
        Hooks::default(),
        base.repositories().clone(),
        vec![home],
    )
    .unwrap_or_else(|e| panic!("a valid configuration: {e:?}"))
}

/// More operations than the summary reads in one page.
const MORE_THAN_A_PAGE: usize = 205;

/// The operation log, each operation queued a minute after the one before,
/// with time-ordered IDs as the log's are.
#[derive(Default)]
struct Log {
    store: Arc<InMemoryOperationStore>,
    /// The planned runs, with when each plan was first scheduled.
    schedules: Arc<crate::fakes::InMemoryScheduleStore>,
    made: u64,
}

impl Log {
    /// An operation of `kind` on `plan`, or on no plan, started; its
    /// repository's alias recorded when `on` names one.
    fn started(&mut self, kind: OperationKind, plan: Option<&str>, on: Option<&str>) -> Operation {
        let mut operation = self.queued(kind, Trigger::Schedule, plan, on);
        let at = operation.queued_at();
        operation
            .start(at)
            .unwrap_or_else(|e| panic!("a queued operation starts: {e:?}"));
        operation
    }

    /// An operation of `kind` on `plan`, or on no plan, queued by
    /// `trigger`; its repository's alias recorded when `on` names one.
    fn queued(
        &mut self,
        kind: OperationKind,
        trigger: Trigger,
        plan: Option<&str>,
        on: Option<&str>,
    ) -> Operation {
        self.made += 1;
        let minutes = i64::try_from(self.made).unwrap_or(i64::MAX);
        let at = now() - SignedDuration::from_hours(5) + SignedDuration::from_mins(minutes);
        let seconds = u128::try_from(at.as_second()).unwrap_or(0);
        let id = OperationId::from_uuid(Uuid::from_u128((seconds << 64) | u128::from(self.made)));
        let target = Target {
            plan: plan.map(plan_id),
            repository: None,
        };
        let mut operation = Operation::queue(id, kind, trigger, target, at);
        if let Some(on) = on {
            operation = operation.with_repository_alias(alias(on));
        }
        operation
    }

    /// A scheduled prune of "nas" refused at its turn while restic writes
    /// to it, kept in the log.
    async fn prune_refused(&mut self) {
        let mut prune = self.queued(OperationKind::Prune, Trigger::Schedule, None, Some("nas"));
        let at = prune.queued_at();
        prune
            .fail(
                FailureReason::TurnRefused(domain::execution::TurnRefusal::ResticActive {
                    alias: alias("nas"),
                }),
                at,
            )
            .unwrap_or_else(|e| panic!("a queued prune is refused: {e:?}"));
        self.keep(&prune).await;
    }

    /// A scheduled prune of "nas" skipped at `at`, kept by the scheduler.
    async fn prune_skipped(&self, at: Timestamp) {
        use domain::execution::skipped::{ScheduledRun, SkippedRun};
        self.schedules
            .record_skipped(&SkippedRun {
                run: ScheduledRun::Maintenance {
                    repository: alias("nas"),
                    kind: ScheduledMaintenance::Prune,
                },
                due: at,
                skipped_at: at,
                reason: SkipReason::HeldByBackups,
            })
            .await
            .unwrap_or_else(|e| panic!("the skip is kept: {e:?}"));
    }

    async fn keep(&self, operation: &Operation) {
        self.store
            .save(operation, None)
            .await
            .unwrap_or_else(|e| panic!("the log keeps it: {e:?}"));
    }

    async fn succeeded(&mut self, kind: OperationKind, plan: Option<&str>, on: Option<&str>) {
        let mut operation = self.started(kind, plan, on);
        let at = operation.queued_at();
        operation
            .succeed(at)
            .unwrap_or_else(|e| panic!("a running operation succeeds: {e:?}"));
        self.keep(&operation).await;
    }

    async fn failed(&mut self, plan: Option<&str>, on: Option<&str>, reason: FailureReason) {
        let kind = if plan.is_some() {
            OperationKind::Backup
        } else {
            OperationKind::Check
        };
        let mut operation = self.started(kind, plan, on);
        let at = operation.queued_at();
        operation
            .fail(reason, at)
            .unwrap_or_else(|e| panic!("a running operation fails: {e:?}"));
        self.keep(&operation).await;
    }

    async fn read(&self, config: &AgentConfig) -> Status {
        let store = InMemoryConfigStore::new();
        store
            .save(config)
            .await
            .unwrap_or_else(|e| panic!("the configuration is kept: {e:?}"));
        ReadStatus::new(
            Arc::new(store),
            Arc::clone(&self.store) as Arc<dyn OperationStore>,
            Arc::clone(&self.schedules) as Arc<dyn ScheduleStore>,
            Arc::new(FakeClock::new(now())),
            TimeZone::UTC,
            Arc::new(crate::fakes::FakeKeyringPlatform::new(
                domain::secrets::KeyringReach::WhileLoggedIn,
            )),
        )
        .read()
        .await
        .unwrap_or_else(|e| panic!("the summary is read: {e:?}"))
    }
}

fn unreadable(status: &Status) -> Vec<(&str, OperationKind)> {
    status
        .unreadable
        .iter()
        .map(|entry| (entry.repository.as_str(), entry.operation.kind))
        .collect()
}

#[tokio::test]
async fn a_restore_or_a_check_of_a_plan_that_succeeded_is_not_its_last_success() {
    let mut log = Log::default();
    log.succeeded(OperationKind::Restore, Some("home"), Some("nas"))
        .await;
    log.succeeded(OperationKind::Check, Some("home"), Some("nas"))
        .await;
    let status = log.read(&config()).await;
    assert_eq!(status.plans[0].last_success, None);
    assert_eq!(
        status.plans[0].last.as_ref().map(|last| last.kind),
        Some(OperationKind::Check)
    );
}

#[tokio::test]
async fn a_backup_with_warnings_is_a_last_success() {
    let mut log = Log::default();
    let mut backup = log.started(OperationKind::Backup, Some("home"), None);
    let at = backup.queued_at();
    backup
        .record_warning(Warning {
            kind: WarningKind::SourceUnreadable,
            item: None,
            during: "backup".to_owned(),
            detail: "permission denied".to_owned(),
        })
        .unwrap_or_else(|e| panic!("a running backup warns: {e:?}"));
    backup
        .succeed(at)
        .unwrap_or_else(|e| panic!("a running backup succeeds: {e:?}"));
    log.keep(&backup).await;
    let status = log.read(&config()).await;
    let success = status.plans[0]
        .last_success
        .as_ref()
        .map(|s| &s.operation.status);
    assert_eq!(success, Some(&OperationStatus::SucceededWithWarnings));
}

#[tokio::test]
async fn an_operation_names_the_repository_it_recorded_before_its_plans() {
    let mut log = Log::default();
    // A check of "office" that couldn't find it, run for no plan; and one
    // recorded on "office" though the plan "home" is on "nas".
    log.failed(None, Some("office"), FailureReason::RepositoryNotFound)
        .await;
    let mut restore = log.started(OperationKind::Restore, Some("home"), Some("office"));
    let at = restore.queued_at();
    restore
        .fail(FailureReason::PasswordNotAccepted, at)
        .unwrap_or_else(|e| panic!("a running restore fails: {e:?}"));
    log.keep(&restore).await;
    let status = log.read(&config()).await;
    assert_eq!(
        unreadable(&status),
        vec![("office", OperationKind::Restore)]
    );
}

#[tokio::test]
async fn a_repository_or_a_plan_the_configuration_no_longer_holds_is_not_named() {
    let mut log = Log::default();
    log.failed(None, Some("attic"), FailureReason::RepositoryNotFound)
        .await;
    log.failed(Some("gone"), None, FailureReason::RepositoryNotFound)
        .await;
    let status = log.read(&config()).await;
    assert_eq!(unreadable(&status), Vec::new());
}

#[tokio::test]
async fn an_operation_that_tells_nothing_of_reading_leaves_the_last_that_did() {
    let mut log = Log::default();
    log.failed(Some("home"), None, FailureReason::RepositoryNotFound)
        .await;
    let mut canceled = log.started(OperationKind::Backup, Some("home"), None);
    let at = canceled.queued_at();
    canceled
        .cancel(at)
        .unwrap_or_else(|e| panic!("a running backup is canceled: {e:?}"));
    log.keep(&canceled).await;
    log.failed(
        Some("home"),
        None,
        FailureReason::EngineFailed {
            detail: "a source folder is gone".to_owned(),
        },
    )
    .await;
    let status = log.read(&config()).await;
    assert_eq!(unreadable(&status), vec![("nas", OperationKind::Backup)]);
    assert_eq!(
        status.unreadable[0].operation.status,
        OperationStatus::Failed {
            reason: FailureReason::RepositoryNotFound
        }
    );
}

#[tokio::test]
async fn a_plan_whose_last_success_is_older_than_the_newest_page_is_not_overdue() {
    let mut log = Log::default();
    log.succeeded(OperationKind::Backup, Some("home"), None)
        .await;
    for _ in 0..MORE_THAN_A_PAGE {
        log.failed(Some("home"), None, FailureReason::DeadlinePassed)
            .await;
    }
    let status = log.read(&daily_config()).await;
    let standing = &status.plans[0];
    assert_eq!(
        standing.last_success.as_ref().map(|s| s.ago),
        Some(SignedDuration::from_hours(5) - SignedDuration::from_mins(1)),
        "the last success is the one older than the page"
    );
    assert!(!standing.overdue, "its next run isn't due");
}

impl Log {
    /// A backup of `plan` started and canceled.
    async fn canceled(&mut self, plan: &str) {
        let mut operation = self.started(OperationKind::Backup, Some(plan), None);
        let at = operation.queued_at();
        operation
            .cancel(at)
            .unwrap_or_else(|e| panic!("a running operation is canceled: {e:?}"));
        self.keep(&operation).await;
    }
}

/// The newest backup that ran to an end decides the plan state, though
/// the newest page holds nothing else and the last success is past it.
#[tokio::test]
async fn the_newest_backup_that_ran_to_an_end_is_found_behind_a_page_of_canceled_ones() {
    let mut log = Log::default();
    log.succeeded(OperationKind::Backup, Some("home"), None)
        .await;
    log.failed(Some("home"), None, FailureReason::DeadlinePassed)
        .await;
    for _ in 0..MORE_THAN_A_PAGE {
        log.canceled("home").await;
    }
    let status = log.read(&daily_config()).await;
    assert_eq!(status.plans[0].state, PlanState::Failed);
}

/// The newest page's end isn't replaced by the older success a later page
/// holds.
#[tokio::test]
async fn an_end_on_the_newest_page_stands_before_an_older_success() {
    let mut log = Log::default();
    log.succeeded(OperationKind::Backup, Some("home"), None)
        .await;
    for _ in 0..MORE_THAN_A_PAGE {
        log.canceled("home").await;
    }
    log.failed(Some("home"), None, FailureReason::DeadlinePassed)
        .await;
    let status = log.read(&daily_config()).await;
    assert_eq!(status.plans[0].state, PlanState::Failed);
}

/// An operation of the plan that isn't a backup, such as an adoption, is
/// neither its last end nor what it is doing.
#[tokio::test]
async fn an_operation_of_the_plan_that_isnt_a_backup_is_neither_its_end_nor_its_activity() {
    let mut log = Log::default();
    log.failed(Some("home"), None, FailureReason::DeadlinePassed)
        .await;
    log.succeeded(OperationKind::Adopt, Some("home"), None)
        .await;
    let running = log.started(OperationKind::Adopt, Some("home"), None);
    log.keep(&running).await;
    let status = log.read(&daily_config()).await;
    assert_eq!(status.plans[0].state, PlanState::Failed);
    assert_eq!(status.plans[0].activity, PlanActivity::Idle);
}

/// Past a scheduled run refused for a locked keyring, only the backup
/// waiting on that keyring is passed over for the plan's last run: an
/// operation of the plan that isn't a backup, queued after it, is still it.
#[tokio::test]
async fn a_queued_operation_that_isnt_a_backup_stays_last_past_a_waited_out_keyring() {
    let mut log = Log::default();
    log.failed(
        Some("home"),
        None,
        FailureReason::SecretRefused {
            field: "password".to_owned(),
            refusal: domain::execution::refusal::SettingRefusal::SecretKeyringLocked {
                source: "keyring ladderback/demo".to_owned(),
                detail: None,
            },
        },
    )
    .await;
    let waiting = log.queued(OperationKind::Backup, Trigger::Schedule, Some("home"), None);
    log.keep(&waiting).await;
    let adopt = log.queued(OperationKind::Adopt, Trigger::Schedule, Some("home"), None);
    log.keep(&adopt).await;
    let status = log.read(&daily_config()).await;
    assert_eq!(status.plans[0].activity, PlanActivity::Waiting);
    assert_eq!(
        status.plans[0].last.as_ref().map(|last| last.id),
        Some(adopt.id())
    );
}

/// A plan given a schedule long after its last success missed no run
/// before it had one: it counts from when it was first scheduled.
#[tokio::test]
async fn a_plan_given_a_schedule_counts_from_when_it_was_first_scheduled() {
    let log = Log::default();
    let id = OperationId::from_uuid(Uuid::from_u128(1));
    let long_ago = now() - SignedDuration::from_hours(240);
    let mut backup = Operation::queue(
        id,
        OperationKind::Backup,
        Trigger::Manual,
        Target {
            plan: Some(plan_id("home")),
            repository: None,
        },
        long_ago,
    );
    backup
        .start(long_ago)
        .unwrap_or_else(|e| panic!("a queued backup starts: {e:?}"));
    backup
        .succeed(long_ago)
        .unwrap_or_else(|e| panic!("a running backup succeeds: {e:?}"));
    log.keep(&backup).await;
    log.schedules
        .plan_run(&crate::ports::PlannedRun {
            plan: plan_id("home"),
            at: now() + SignedDuration::from_hours(19),
            since: now() - SignedDuration::from_hours(1),
        })
        .await
        .unwrap_or_else(|e| panic!("the run is planned: {e:?}"));
    let status = log.read(&daily_config()).await;
    assert!(!status.plans[0].overdue);
    assert_eq!(status.plans[0].state, PlanState::Ok);
}

#[tokio::test]
async fn a_scheduled_plan_that_never_succeeded_stays_overdue_through_a_long_history() {
    let mut log = Log::default();
    log.schedules
        .plan_run(&crate::ports::PlannedRun {
            plan: PlanId::parse("home").unwrap_or_else(|e| panic!("a plan ID: {e:?}")),
            at: now() + SignedDuration::from_hours(1),
            since: now() - SignedDuration::from_hours(72),
        })
        .await
        .unwrap_or_else(|e| panic!("the run is planned: {e:?}"));
    for _ in 0..MORE_THAN_A_PAGE {
        log.failed(Some("home"), None, FailureReason::DeadlinePassed)
            .await;
    }
    let status = log.read(&daily_config()).await;
    assert_eq!(status.plans[0].last_success, None);
    assert!(status.plans[0].overdue);
}

/// A scheduled plan never backed up whose grace has nothing to count from,
/// one the scheduler keeps no planned run for yet or whose planned runs
/// can't be read, still counts and fails closed: its grace has passed, so
/// the machine needs attention for it rather than looking covered. It is
/// not called overdue (§3.1), which needs a time to count from.
#[tokio::test]
async fn a_scheduled_plan_with_nothing_to_count_from_counts_with_no_grace() {
    let base = daily_config();
    let daily = base.plans()[0].clone();
    let photos = Plan {
        id: plan_id("photos"),
        ..daily.clone()
    };
    let config = AgentConfig::new(
        AgentSettings::default(),
        Hooks::default(),
        base.repositories().clone(),
        vec![daily, photos],
    )
    .unwrap_or_else(|e| panic!("a valid configuration: {e:?}"));
    let mut log = Log::default();
    log.succeeded(OperationKind::Backup, Some("home"), None)
        .await;
    log.schedules.fail_planned_runs();
    let status = log.read(&config).await;
    let plans: Vec<CoveredPlan> = status
        .plans
        .iter()
        .map(|standing| CoveredPlan {
            plan: standing.plan.clone(),
            cadence: standing.cadence,
            last: None,
            last_success: standing
                .last_success
                .as_ref()
                .and_then(|success| success.operation.finished_at),
        })
        .collect();
    let verdict = coverage(
        &CoveredMachine {
            approved_at: None,
            online: true,
            plans: Some(&plans),
            skips: &[],
        },
        now(),
    );
    assert_eq!(
        verdict.attention,
        Some(Attention::NoBackupYet {
            plan: plan_id("photos"),
            scheduled: true,
        })
    );
    assert_eq!(
        verdict
            .last_good_backup
            .map(|last| (last.plan, last.at, last.named)),
        Some((plan_id("photos"), None, true)),
        "its last good backup reads none yet"
    );
    assert!(
        status.plans.iter().all(|standing| !standing.overdue),
        "nothing to count from is not overdue"
    );
}

/// What an edit of a plan's schedule is judged by is what its status counts
/// from, however many failures came since.
#[tokio::test]
async fn a_plan_s_last_success_is_found_behind_a_long_run_of_failures() {
    let mut log = Log::default();
    let home = plan_id("home");
    let none = super::last_success(log.store.as_ref(), &home).await;
    assert_eq!(none, Ok(None));
    log.succeeded(OperationKind::Backup, Some("home"), None)
        .await;
    for _ in 0..MORE_THAN_A_PAGE {
        log.failed(Some("home"), None, FailureReason::DeadlinePassed)
            .await;
    }
    log.succeeded(OperationKind::Backup, Some("photos"), None)
        .await;
    let found = super::last_success(log.store.as_ref(), &home).await;
    let shown = log.read(&daily_config()).await.plans[0]
        .last_success
        .as_ref()
        .map(super::LastSuccess::counted_from);
    assert!(shown.is_some());
    assert_eq!(found, Ok(shown));
}

/// Planned runs the store can't read cost only what they tell, as planned
/// maintenance does: the summary still answers, and a planned run it can't
/// read makes no plan overdue.
#[tokio::test]
async fn the_summary_answers_when_the_planned_runs_cant_be_read() {
    let log = Log::default();
    log.schedules
        .plan_run(&crate::ports::PlannedRun {
            plan: PlanId::parse("home").unwrap_or_else(|e| panic!("a plan ID: {e:?}")),
            at: now() + SignedDuration::from_hours(1),
            since: now() - SignedDuration::from_hours(72),
        })
        .await
        .unwrap_or_else(|e| panic!("the run is planned: {e:?}"));
    log.schedules.fail_planned_runs();
    let status = log.read(&daily_config()).await;
    assert_eq!(status.plans[0].last_success, None);
    assert!(
        !status.plans[0].overdue,
        "read, the run planned 72 hours ago would make it overdue"
    );
}

#[tokio::test]
async fn a_repository_whose_last_reading_failed_before_the_newest_page_is_still_unreadable() {
    let mut log = Log::default();
    log.failed(Some("home"), None, FailureReason::RepositoryNotFound)
        .await;
    for _ in 0..MORE_THAN_A_PAGE {
        log.succeeded(OperationKind::Check, None, Some("office"))
            .await;
    }
    let status = log.read(&config()).await;
    assert_eq!(unreadable(&status), vec![("nas", OperationKind::Backup)]);
}

/// The log is read back only until every configured repository has been
/// told of: what is older can't change what the summary says.
#[tokio::test]
async fn every_configured_repository_told_of_completes_the_reading() {
    let mut log = Log::default();
    let mut record = async |plan: Option<&str>, on: Option<&str>| {
        let operation = log.started(OperationKind::Check, plan, on);
        log.keep(&operation).await;
        log.store
            .get(operation.id())
            .await
            .unwrap_or_else(|e| panic!("the log reads it: {e:?}"))
            .unwrap_or_else(|| panic!("the log holds it"))
            .record
    };
    let mut nas = record(None, Some("nas")).await;
    let mut office = record(None, Some("office")).await;
    for record in [&mut nas, &mut office] {
        record.status = OperationStatus::Succeeded;
    }
    let config = config();
    let mut told = super::Told::new(&config);
    assert!(!told.complete(), "nothing told of yet");
    told.take(std::slice::from_ref(&nas));
    assert!(!told.complete(), "office not told of yet");
    told.take(std::slice::from_ref(&office));
    assert!(told.complete());
}

/// A check of "nas" that ran to its end, reading `read`, kept in the log.
async fn checked(log: &mut Log, read: &str) {
    let mut check = log.started(OperationKind::Check, None, Some("nas"));
    let at = check.queued_at();
    check
        .succeed(at)
        .unwrap_or_else(|e| panic!("a running check succeeds: {e:?}"));
    let summary = crate::ports::CheckSummary {
        index: Default::default(),
        repository: domain::RepositoryId::parse(&"a".repeat(64))
            .unwrap_or_else(|e| panic!("a repository ID: {e:?}")),
        errors: 0,
        warnings: 0,
        read: read.parse().unwrap_or_else(|e| panic!("a read: {e:?}")),
    };
    log.store
        .save(&check, Some(&crate::ports::EngineResult::Check(summary)))
        .await
        .unwrap_or_else(|e| panic!("the log keeps it: {e:?}"));
}

/// The repository "nas" alone, maintained here, and the plan "home" on it.
fn maintained_here() -> AgentConfig {
    let base = config();
    let mut nas = repository("nas");
    nas.maintenance = Maintenance::Local;
    AgentConfig::new(
        AgentSettings::default(),
        Hooks::default(),
        BTreeMap::from([(alias("nas"), nas)]),
        base.plans().to_vec(),
    )
    .unwrap_or_else(|e| panic!("a valid configuration: {e:?}"))
}

#[tokio::test]
async fn the_newest_check_that_ran_to_its_end_is_the_last_check() {
    let mut log = Log::default();
    checked(&mut log, "all").await;
    checked(&mut log, "5%").await;
    log.failed(None, Some("nas"), FailureReason::RepositoryNotFound)
        .await;
    let status = log.read(&maintained_here()).await;
    assert_eq!(
        status.maintained[0]
            .last_check
            .as_ref()
            .map(|check| String::from(check.read)),
        Some("5%".to_owned())
    );
}

/// A check that ran to its end before more than a page of checks that
/// failed is still the last check: the repository's checks are read back a
/// page at a time until one is found.
#[tokio::test]
async fn the_last_check_is_found_behind_more_than_a_page_of_failed_checks() {
    let mut log = Log::default();
    checked(&mut log, "all").await;
    for _ in 0..MORE_THAN_A_PAGE {
        log.failed(None, Some("nas"), FailureReason::RepositoryNotFound)
            .await;
    }
    let status = log.read(&maintained_here()).await;
    assert_eq!(
        status.maintained[0]
            .last_check
            .as_ref()
            .map(|check| String::from(check.read)),
        Some("all".to_owned())
    );
}

/// The newest check that ran to its end is the last check however many
/// older ones follow it: no older page is read over it.
#[tokio::test]
async fn an_older_page_of_checks_does_not_replace_the_last_check() {
    let mut log = Log::default();
    for _ in 0..MORE_THAN_A_PAGE {
        checked(&mut log, "all").await;
    }
    checked(&mut log, "5%").await;
    let status = log.read(&maintained_here()).await;
    assert_eq!(
        status.maintained[0]
            .last_check
            .as_ref()
            .map(|check| String::from(check.read)),
        Some("5%".to_owned())
    );
}

/// The operation log, counting the pages of history read from it.
struct Counted {
    log: Arc<InMemoryOperationStore>,
    pages: AtomicUsize,
    /// How many rows each page of checks asked for, in turn.
    check_rows: std::sync::Mutex<Vec<usize>>,
    /// How many rows each page of prunes asked for, in turn.
    prune_rows: std::sync::Mutex<Vec<usize>>,
    /// The scheduler's store the summary reads.
    schedules: Arc<crate::fakes::InMemoryScheduleStore>,
}

impl Counted {
    fn new(log: &Log) -> Arc<Self> {
        Arc::new(Self {
            log: Arc::clone(&log.store),
            pages: AtomicUsize::new(0),
            check_rows: std::sync::Mutex::new(Vec::new()),
            prune_rows: std::sync::Mutex::new(Vec::new()),
            schedules: Arc::clone(&log.schedules),
        })
    }

    async fn read(counted: &Arc<Self>, config: &AgentConfig) -> Status {
        let store = InMemoryConfigStore::new();
        store
            .save(config)
            .await
            .unwrap_or_else(|e| panic!("the configuration is kept: {e:?}"));
        ReadStatus::new(
            Arc::new(store),
            Arc::clone(counted) as Arc<dyn OperationStore>,
            Arc::clone(&counted.schedules) as Arc<dyn ScheduleStore>,
            Arc::new(FakeClock::new(now())),
            TimeZone::UTC,
            Arc::new(crate::fakes::FakeKeyringPlatform::new(
                domain::secrets::KeyringReach::WhileLoggedIn,
            )),
        )
        .read()
        .await
        .unwrap_or_else(|e| panic!("the summary is read: {e:?}"))
    }

    fn check_rows(&self) -> Vec<usize> {
        self.check_rows
            .lock()
            .unwrap_or_else(|e| panic!("the rows asked for: {e:?}"))
            .clone()
    }

    fn prune_rows(&self) -> Vec<usize> {
        self.prune_rows
            .lock()
            .unwrap_or_else(|e| panic!("the rows asked for: {e:?}"))
            .clone()
    }
}

#[async_trait::async_trait]
impl OperationStore for Counted {
    async fn save(
        &self,
        operation: &Operation,
        result: Option<&crate::ports::EngineResult>,
    ) -> Result<(), StoreError> {
        self.log.save(operation, result).await
    }

    async fn try_start(&self, operation: &Operation) -> Result<Start, StoreError> {
        self.log.try_start(operation).await
    }

    async fn running_maintenance(
        &self,
        repository: Option<&domain::RepositoryId>,
    ) -> Result<Option<OperationId>, StoreError> {
        self.log.running_maintenance(repository).await
    }

    async fn get(&self, id: OperationId) -> Result<Option<OperationDetail>, StoreError> {
        self.log.get(id).await
    }

    async fn list(&self, query: &HistoryQuery) -> Result<HistoryPage, StoreError> {
        self.pages.fetch_add(1, Ordering::SeqCst);
        if query
            .runs
            .as_ref()
            .is_some_and(|runs| runs.kind == OperationKind::Check)
        {
            self.check_rows
                .lock()
                .unwrap_or_else(|e| panic!("the rows asked for: {e:?}"))
                .push(query.limit.get());
        }
        if query
            .runs
            .as_ref()
            .is_some_and(|runs| runs.kind == OperationKind::Prune)
        {
            self.prune_rows
                .lock()
                .unwrap_or_else(|e| panic!("the rows asked for: {e:?}"))
                .push(query.limit.get());
        }
        self.log.list(query).await
    }

    async fn noticed(
        &self,
        condition: domain::fleet::RepositoryCondition,
        repository: crate::ports::RepositoryKey<'_>,
    ) -> Result<Option<crate::ports::Noticed>, StoreError> {
        self.log.noticed(condition, repository).await
    }

    async fn ever_succeeded(&self, plan: &PlanId) -> Result<bool, StoreError> {
        self.log.ever_succeeded(plan).await
    }

    async fn recover(
        &self,
        reason: &FailureReason,
        owing: &Owing<'_>,
    ) -> Result<Recovered, StoreError> {
        self.log.recover(reason, owing).await
    }
}

/// A repository maintained here and never checked costs the summary the
/// same reads however long the log: its last check is looked for among its
/// own checks, not through every operation (decision 184, point 7).
#[tokio::test]
async fn a_repository_never_checked_costs_the_same_reads_however_long_the_log() {
    let mut read = Vec::new();
    for backups in [MORE_THAN_A_PAGE, 4 * MORE_THAN_A_PAGE] {
        let mut log = Log::default();
        for _ in 0..backups {
            log.succeeded(OperationKind::Backup, Some("home"), Some("nas"))
                .await;
        }
        let counted = Counted::new(&log);
        let status = Counted::read(&counted, &maintained_here()).await;
        assert_eq!(status.maintained[0].last_check, None);
        read.push(counted.pages.load(Ordering::SeqCst));
    }
    assert_eq!(read[0], read[1], "pages read: {read:?}");
}

/// A repository whose newest check ran to its end costs one small read of
/// its checks, not a page of them.
#[tokio::test]
async fn a_last_check_that_is_the_newest_check_costs_a_few_rows() {
    let mut log = Log::default();
    for _ in 0..MORE_THAN_A_PAGE {
        checked(&mut log, "all").await;
    }
    let counted = Counted::new(&log);
    let status = Counted::read(&counted, &maintained_here()).await;
    assert!(status.maintained[0].last_check.is_some());
    let rows = counted.check_rows();
    assert!(
        rows.len() == 1 && rows[0] <= 4,
        "the rows asked for: {rows:?}"
    );
}

/// The repository "nas" alone, maintained here with a created repository's
/// schedules, so pruned on a schedule.
fn pruned_here() -> AgentConfig {
    let base = config();
    let mut nas = repository("nas");
    nas.maintenance = Maintenance::Local;
    nas.schedules = domain::planning::MaintenanceSchedules::for_created_repository();
    AgentConfig::new(
        AgentSettings::default(),
        Hooks::default(),
        BTreeMap::from([(alias("nas"), nas)]),
        base.plans().to_vec(),
    )
    .unwrap_or_else(|e| panic!("a valid configuration: {e:?}"))
}

/// The kinds of "nas"'s scheduled runs skipped in a row, as the summary
/// tells them.
fn skipped_kinds(status: &Status) -> Vec<ScheduledMaintenance> {
    status
        .maintained
        .iter()
        .flat_map(|repository| &repository.skipped_in_a_row)
        .map(|row| row.kind)
        .collect()
}

/// A skip before the last prune that ran stays before it however many
/// scheduled prunes were refused since: the prunes are read back past a
/// page of refusals to that prune (#2447).
#[tokio::test]
async fn a_skip_before_the_last_prune_stays_before_it_behind_a_page_of_refusals() {
    let mut log = Log::default();
    log.prune_skipped(now() - SignedDuration::from_hours(6))
        .await;
    log.succeeded(OperationKind::Prune, None, Some("nas")).await;
    for _ in 0..MORE_THAN_A_PAGE {
        log.prune_refused().await;
    }
    let status = log.read(&pruned_here()).await;
    assert_eq!(skipped_kinds(&status), []);
}

/// A skip at the time a prune that ran was queued comes before it: the
/// prune queued then is read, and the count starts from it (#2447).
#[tokio::test]
async fn a_prune_queued_at_the_oldest_skip_starts_the_count_after_it() {
    let mut log = Log::default();
    let mut prune = log.started(OperationKind::Prune, None, Some("nas"));
    let at = prune.queued_at();
    prune
        .succeed(at)
        .unwrap_or_else(|e| panic!("a running prune succeeds: {e:?}"));
    log.keep(&prune).await;
    log.prune_skipped(at).await;
    log.prune_skipped(now() - SignedDuration::from_mins(2))
        .await;
    log.prune_skipped(now() - SignedDuration::from_mins(1))
        .await;
    let status = log.read(&pruned_here()).await;
    assert_eq!(skipped_kinds(&status), []);
}

/// Where the newest prune ran, the count costs one small read of the
/// prunes, not a page of them (#2447).
#[tokio::test]
async fn a_newest_prune_that_ran_costs_a_few_rows() {
    let mut log = Log::default();
    log.prune_skipped(now() - SignedDuration::from_hours(6))
        .await;
    for _ in 0..MORE_THAN_A_PAGE {
        log.succeeded(OperationKind::Prune, None, Some("nas")).await;
    }
    let counted = Counted::new(&log);
    Counted::read(&counted, &pruned_here()).await;
    let rows = counted.prune_rows();
    assert!(
        rows.len() == 1 && rows[0] <= 4,
        "the rows asked for: {rows:?}"
    );
}

/// Refusals older than the oldest skip kept don't count, and aren't read
/// past it: a schedule added again starts with none (#2447).
#[tokio::test]
async fn refusals_before_the_oldest_skip_are_neither_counted_nor_read() {
    let mut log = Log::default();
    for _ in 0..MORE_THAN_A_PAGE {
        log.prune_refused().await;
    }
    log.prune_skipped(now() - SignedDuration::from_mins(1))
        .await;
    let counted = Counted::new(&log);
    let status = Counted::read(&counted, &pruned_here()).await;
    assert_eq!(skipped_kinds(&status), []);
    let rows = counted.prune_rows();
    assert!(
        rows.len() == 1 && rows[0] <= 4,
        "the rows asked for: {rows:?}"
    );
}

/// `minutes` after an hour ago.
fn minute(minutes: i64) -> Timestamp {
    now() - SignedDuration::from_hours(1) + SignedDuration::from_mins(minutes)
}

/// How a prune in [`Log::prune_as`] ended.
#[derive(Clone, Copy)]
enum PruneEnd {
    Ran,
    Refused,
}

impl Log {
    /// A prune of "nas" with the ID `id`, queued by `trigger` `minutes`
    /// after an hour ago, that `ended`. An operation's ID is made before it
    /// is queued, so a scheduled prune that waited for backups may be
    /// queued after one with a later ID.
    async fn prune_as(&self, id: u128, minutes: i64, trigger: Trigger, ended: PruneEnd) {
        let at = minute(minutes);
        let target = Target {
            plan: None,
            repository: None,
        };
        let mut prune = Operation::queue(
            OperationId::from_uuid(Uuid::from_u128(id)),
            OperationKind::Prune,
            trigger,
            target,
            at,
        )
        .with_repository_alias(alias("nas"));
        match ended {
            PruneEnd::Ran => {
                prune
                    .start(at)
                    .unwrap_or_else(|e| panic!("a queued prune starts: {e:?}"));
                prune
                    .succeed(at)
                    .unwrap_or_else(|e| panic!("a running prune succeeds: {e:?}"));
            }
            PruneEnd::Refused => prune
                .fail(
                    FailureReason::TurnRefused(domain::execution::TurnRefusal::ResticActive {
                        alias: alias("nas"),
                    }),
                    at,
                )
                .unwrap_or_else(|e| panic!("a queued prune is refused: {e:?}")),
        }
        self.keep(&prune).await;
    }
}

/// A refusal queued before the oldest skip doesn't hide a prune that ran
/// after it with an earlier ID: newest ID first, prunes queued at 50, 40,
/// 10 and 30, the one at 30 ran, and the skip at 20 is before it (#2447).
#[tokio::test]
async fn a_refusal_before_the_oldest_skip_hides_no_later_run_with_an_earlier_id() {
    let log = Log::default();
    log.prune_as(1, 30, Trigger::Schedule, PruneEnd::Ran).await;
    log.prune_as(2, 10, Trigger::Manual, PruneEnd::Refused)
        .await;
    log.prune_as(3, 40, Trigger::Schedule, PruneEnd::Refused)
        .await;
    log.prune_as(4, 50, Trigger::Schedule, PruneEnd::Refused)
        .await;
    log.prune_skipped(minute(20)).await;
    let status = log.read(&pruned_here()).await;
    assert_eq!(skipped_kinds(&status), []);
}

/// Of two prunes that ran, the one queued last starts the count, whatever
/// their IDs: the skip at 20 is before the run at 30, though a run at 10
/// has a later ID (#2447).
#[tokio::test]
async fn the_run_queued_last_starts_the_count_whatever_its_id() {
    let log = Log::default();
    log.prune_as(1, 30, Trigger::Schedule, PruneEnd::Ran).await;
    log.prune_as(2, 10, Trigger::Manual, PruneEnd::Ran).await;
    log.prune_as(3, 50, Trigger::Schedule, PruneEnd::Refused)
        .await;
    log.prune_skipped(minute(20)).await;
    log.prune_skipped(minute(40)).await;
    let status = log.read(&pruned_here()).await;
    assert_eq!(skipped_kinds(&status), []);
}

/// A scheduled prune refused after the last run counts though its ID is
/// earlier than the run's: it waited for backups before it was queued
/// (#2447).
#[tokio::test]
async fn a_refusal_queued_after_the_last_run_counts_whatever_its_id() {
    let log = Log::default();
    log.prune_as(1, 45, Trigger::Schedule, PruneEnd::Refused)
        .await;
    log.prune_as(2, 30, Trigger::Manual, PruneEnd::Ran).await;
    log.prune_skipped(minute(40)).await;
    log.prune_skipped(minute(50)).await;
    let status = log.read(&pruned_here()).await;
    assert_eq!(skipped_kinds(&status), [ScheduledMaintenance::Prune]);
}

/// A page of prunes that holds one queued at the oldest skip isn't all
/// before it, so the next page is read: there a run with the earliest ID,
/// queued after the skip, starts the count again (#2447).
#[tokio::test]
async fn a_page_with_a_prune_at_the_oldest_skip_is_read_past() {
    let log = Log::default();
    log.prune_as(1, 30, Trigger::Schedule, PruneEnd::Ran).await;
    for (id, minutes) in [(2, 7), (3, 6), (4, 5)] {
        log.prune_as(id, minutes, Trigger::Manual, PruneEnd::Refused)
            .await;
    }
    log.prune_as(5, 20, Trigger::Schedule, PruneEnd::Refused)
        .await;
    log.prune_skipped(minute(20)).await;
    log.prune_skipped(minute(40)).await;
    let status = log.read(&pruned_here()).await;
    assert_eq!(skipped_kinds(&status), []);
}

/// A refusal queued at the very time the last run was queued isn't after
/// it, and doesn't count (#2447).
#[tokio::test]
async fn a_refusal_queued_with_the_last_run_does_not_count() {
    let log = Log::default();
    log.prune_as(1, 30, Trigger::Schedule, PruneEnd::Ran).await;
    log.prune_as(2, 30, Trigger::Schedule, PruneEnd::Refused)
        .await;
    log.prune_skipped(minute(25)).await;
    log.prune_skipped(minute(40)).await;
    log.prune_skipped(minute(50)).await;
    let status = log.read(&pruned_here()).await;
    assert_eq!(skipped_kinds(&status), []);
}

/// The repositories "nas" and "office", each maintained here with a created
/// repository's schedules and recording its ID, "a…" and "b…", with a check
/// of "office" planned in a day and a prune of "nas" in two.
async fn planned_for_both() -> (
    Arc<InMemoryConfigStore>,
    Arc<crate::fakes::InMemoryScheduleStore>,
) {
    use domain::planning::MaintenanceSchedules;

    use crate::ports::{PlannedMaintenance, ScheduleStore};

    let mut repositories = BTreeMap::new();
    for (name, digit) in [("nas", 'a'), ("office", 'b')] {
        let mut entry = repository(name);
        entry.maintenance = Maintenance::Local;
        entry.schedules = MaintenanceSchedules::for_created_repository();
        entry.id = Some(repository_id(digit));
        repositories.insert(alias(name), entry);
    }
    let config = AgentConfig::new(
        AgentSettings::default(),
        Hooks::default(),
        repositories,
        Vec::new(),
    )
    .unwrap_or_else(|e| panic!("a valid configuration: {e:?}"));
    let schedules = Arc::new(crate::fakes::InMemoryScheduleStore::new());
    for (name, kind, days) in [
        ("office", ScheduledMaintenance::Check, 1),
        ("nas", ScheduledMaintenance::Prune, 2),
    ] {
        schedules
            .plan_maintenance(&PlannedMaintenance {
                repository: alias(name),
                kind,
                at: in_days(days),
            })
            .await
            .unwrap_or_else(|e| panic!("the run is planned: {e:?}"));
    }
    let store = Arc::new(InMemoryConfigStore::new());
    store
        .save(&config)
        .await
        .unwrap_or_else(|e| panic!("the configuration is kept: {e:?}"));
    (store, schedules)
}

fn repository_id(digit: char) -> domain::RepositoryId {
    domain::RepositoryId::parse(&digit.to_string().repeat(64))
        .unwrap_or_else(|e| panic!("a repository ID: {e:?}"))
}

fn in_days(days: i64) -> Timestamp {
    now() + SignedDuration::from_hours(24 * days)
}

/// The summary `status` reads, which must be read.
async fn summary(status: ReadStatus) -> Status {
    status
        .read()
        .await
        .unwrap_or_else(|e| panic!("the summary is read: {e:?}"))
}

/// When each repository maintained here is next due, by alias.
fn next_runs(status: &Status) -> Vec<(&str, Vec<NextMaintenance>)> {
    status
        .maintained
        .iter()
        .map(|maintained| (maintained.repository.as_str(), maintained.next_runs.clone()))
        .collect()
}

fn reading(
    config: Arc<InMemoryConfigStore>,
    schedules: Arc<crate::fakes::InMemoryScheduleStore>,
) -> ReadStatus {
    ReadStatus::new(
        config,
        Arc::new(InMemoryOperationStore::new()),
        schedules,
        Arc::new(FakeClock::new(now())),
        TimeZone::UTC,
        Arc::new(crate::fakes::FakeKeyringPlatform::new(
            domain::secrets::KeyringReach::WhileLoggedIn,
        )),
    )
}

/// Each repository maintained here is due when the scheduler planned its
/// own runs, never another repository's.
#[tokio::test]
async fn each_repository_is_next_due_at_its_own_planned_runs() {
    let (config, schedules) = planned_for_both().await;
    let status = summary(reading(config, schedules)).await;
    assert_eq!(
        next_runs(&status),
        [
            (
                "nas",
                vec![NextMaintenance {
                    kind: ScheduledMaintenance::Prune,
                    at: in_days(2),
                }]
            ),
            (
                "office",
                vec![NextMaintenance {
                    kind: ScheduledMaintenance::Check,
                    at: in_days(1),
                }]
            ),
        ]
    );
}

/// A paired machine whose maintenance of a repository is paused for want
/// of a lease has every run there refused (decision 151), so the summary
/// says of it no next run; a repository whose maintenance isn't paused
/// keeps its own.
#[tokio::test]
async fn a_repository_whose_maintenance_is_paused_is_next_due_at_no_time() {
    use domain::fleet::{HubAddress, HubPin, PublicKey, TokenTls};

    use crate::fakes::{InMemoryIdentity, InMemoryLeaseCache};
    use crate::leases::MaintenanceLeases;
    use crate::ports::Identity;

    let (config, schedules) = planned_for_both().await;
    let identity = Arc::new(InMemoryIdentity::default());
    let key = |byte| PublicKey::from_bytes([byte; 32]).unwrap_or_else(|e| panic!("a key: {e:?}"));
    identity
        .write_pin(&HubPin::new(
            key(7),
            TokenTls::Ca,
            key(9),
            HubAddress::parse("https://hub.example:9898")
                .unwrap_or_else(|e| panic!("an address: {e:?}")),
        ))
        .await
        .unwrap_or_else(|e| panic!("the pin is kept: {e:?}"));
    let leases = Arc::new(MaintenanceLeases::new(
        identity,
        Arc::new(InMemoryLeaseCache::default()),
        Arc::new(FakeClock::new(now())),
    ));
    leases
        .watch(&[repository_id('a')])
        .await
        .unwrap_or_else(|e| panic!("the pause is noted: {e:?}"));
    let status = summary(reading(config, schedules).with_leases(leases)).await;
    assert_eq!(
        next_runs(&status),
        [
            ("nas", Vec::new()),
            (
                "office",
                vec![NextMaintenance {
                    kind: ScheduledMaintenance::Check,
                    at: in_days(1),
                }]
            ),
        ]
    );
}

/// A planned run the store can't read, such as one of a kind a newer
/// version wrote, costs the summary only when each repository is next due:
/// the rest is read, and the log says why, by the failure's code alone, as
/// its words were never checked for a value (I4).
#[tokio::test]
async fn planned_runs_that_cant_be_read_leave_the_summary_without_next_runs() {
    let (config, schedules) = planned_for_both().await;
    schedules.corrupt_planned_maintenance();
    crate::test_log::capture_the_log();
    let status = summary(reading(config, schedules)).await;
    assert_eq!(
        next_runs(&status),
        [("nas", Vec::new()), ("office", Vec::new())]
    );
    let logged = crate::test_log::logged_by("app::status");
    assert!(
        matches!(
            logged.as_slice(),
            [(log::Level::Warn, line)] if line.contains("(store-corrupt)") && !line.contains("defrag")
        ),
        "the log: {logged:?}"
    );
}

/// The summary says whether the machine is covered, on its own clock: a
/// daily plan backed up this morning needs no attention, its last good
/// backup is that backup's end, and the answer is read again when the plan
/// becomes overdue, an hour after the run it would miss (decision 243).
#[tokio::test]
async fn the_summary_says_the_machine_is_covered_and_when_to_read_it_again() {
    let mut log = Log::default();
    log.succeeded(OperationKind::Backup, Some("home"), None)
        .await;
    let status = log.read(&daily_config()).await;
    let backed_up = now() - SignedDuration::from_hours(5) + SignedDuration::from_mins(1);
    assert_eq!(
        status.coverage,
        Coverage {
            attention: None,
            last_good_backup: Some(LastGoodBackup {
                plan: plan_id("home"),
                at: Some(backed_up),
                named: false,
            }),
            // An hour after 03:00 the next day, the first moment after 03:01.
            review_at: Some(now() + SignedDuration::from_hours(20)),
        }
    );
}

/// A plan whose last run failed makes the machine need attention, however
/// recent its last good backup.
#[tokio::test]
async fn a_failed_last_run_makes_the_machine_need_attention() {
    let mut log = Log::default();
    log.succeeded(OperationKind::Backup, Some("home"), None)
        .await;
    log.failed(Some("home"), None, FailureReason::DeadlinePassed)
        .await;
    let status = log.read(&daily_config()).await;
    assert_eq!(
        status.coverage.attention,
        Some(Attention::Failed {
            plan: plan_id("home"),
        })
    );
}

/// The answer goes on the wire with its reason named and its times RFC
/// 3339; a reason that names a plan or a repository names it by its ID or
/// its alias.
#[test]
fn the_coverage_goes_on_the_wire_with_its_reason_named() {
    let home = plan_id("home");
    let skips = |kind| {
        Attention::Skipped(ReportedSkips {
            repository: alias("nas"),
            kind,
            reason: SkipReason::RunGoing,
            skipped_at: EpochSeconds::from_seconds(1_799_999_000),
        })
    };
    let at = "2027-01-15T08:00:00Z";
    for (attention, wire) in [
        (Attention::NotReported, json!({"reason": "not-reported"})),
        (Attention::NoPlans, json!({"reason": "no-plans"})),
        (
            Attention::Failed { plan: home.clone() },
            json!({"reason": "failed", "plan": "home"}),
        ),
        (
            Attention::NoBackupYet {
                plan: home.clone(),
                scheduled: false,
            },
            json!({"reason": "no-backup-yet", "plan": "home", "scheduled": false}),
        ),
        (
            Attention::Overdue {
                plan: home.clone(),
                last_success: now(),
                scheduled: true,
            },
            json!({"reason": "overdue", "plan": "home", "last-success": at, "scheduled": true}),
        ),
        (
            Attention::PastDue {
                plan: home.clone(),
                due: now(),
            },
            json!({"reason": "past-due", "plan": "home", "due": at}),
        ),
        (
            skips(ScheduledMaintenance::Check),
            json!({"reason": "skipped", "repository": "nas", "kind": "check"}),
        ),
        (
            skips(ScheduledMaintenance::Prune),
            json!({"reason": "skipped", "repository": "nas", "kind": "prune"}),
        ),
    ] {
        let dto = coverage_dto(&Coverage {
            attention: Some(attention),
            last_good_backup: None,
            review_at: None,
        });
        assert_eq!(to_value(&dto), json!({ "attention": wire }));
    }
    let covered = |at| Coverage {
        attention: None,
        last_good_backup: Some(LastGoodBackup {
            plan: home.clone(),
            at,
            named: at.is_some(),
        }),
        review_at: Some(now() + SignedDuration::from_hours(1)),
    };
    assert_eq!(
        to_value(&coverage_dto(&covered(Some(now())))),
        json!({
            "last-good-backup": {"plan": "home", "at": at, "named": true},
            "review-at": "2027-01-15T09:00:00Z",
        })
    );
    assert_eq!(
        to_value(&coverage_dto(&covered(None))),
        json!({
            "last-good-backup": {"plan": "home", "named": false},
            "review-at": "2027-01-15T09:00:00Z",
        })
    );
}

/// Untold failures go on the wire by state, the plans by their IDs in the
/// configuration's order (#1730).
#[test]
fn untold_failures_go_on_the_wire_by_state() {
    use domain::notifications::Untold;
    assert_eq!(
        untold_failures_dto(&Untold::NoScheduledPlan),
        api::UntoldFailuresDto::NoScheduledPlan
    );
    assert_eq!(
        untold_failures_dto(&Untold::Covered),
        api::UntoldFailuresDto::Covered
    );
    for every in [true, false] {
        assert_eq!(
            untold_failures_dto(&Untold::Untold {
                plans: vec![plan_id("home"), plan_id("docs")],
                every,
            }),
            api::UntoldFailuresDto::Untold {
                plans: vec!["home".to_owned(), "docs".to_owned()],
                every,
            }
        );
    }
}

/// Plans whose failures are told only through the keyring while the person
/// is logged out go on the wire by their IDs (decision 225, point 11).
#[test]
fn failures_told_only_through_the_keyring_go_on_the_wire_by_their_plans() {
    use domain::notifications::Untold;
    assert_eq!(
        untold_failures_dto(&Untold::KeyringWhileLoggedOut {
            plans: vec![plan_id("home"), plan_id("docs")],
        }),
        api::UntoldFailuresDto::KeyringWhileLoggedOut {
            plans: vec!["home".to_owned(), "docs".to_owned()],
        }
    );
}

fn to_value(dto: &api::CoverageDto) -> serde_json::Value {
    serde_json::to_value(dto).unwrap_or_else(|e| panic!("the answer is JSON: {e:?}"))
}

/// A covered machine whose repository's scheduled checks were skipped
/// three times in a row needs attention for it (decision 198, point 5).
#[tokio::test]
async fn skips_in_a_row_make_the_machine_need_attention() {
    use domain::execution::skipped::{ScheduledRun, SkippedRun};
    use domain::planning::MaintenanceSchedules;

    let base = config();
    let mut nas = repository("nas");
    nas.maintenance = Maintenance::Local;
    nas.schedules = MaintenanceSchedules::for_created_repository();
    let config = AgentConfig::new(
        AgentSettings::default(),
        Hooks::default(),
        BTreeMap::from([(alias("nas"), nas)]),
        base.plans().to_vec(),
    )
    .unwrap_or_else(|e| panic!("a valid configuration: {e:?}"));
    let mut log = Log::default();
    log.succeeded(OperationKind::Backup, Some("home"), None)
        .await;
    for hours in [3, 2, 1] {
        let at = now() - SignedDuration::from_hours(hours);
        log.schedules
            .record_skipped(&SkippedRun {
                run: ScheduledRun::Maintenance {
                    repository: alias("nas"),
                    kind: ScheduledMaintenance::Check,
                },
                due: at,
                skipped_at: at,
                reason: SkipReason::OnBattery,
            })
            .await
            .unwrap_or_else(|e| panic!("the skip is kept: {e:?}"));
    }
    let status = log.read(&config).await;
    assert_eq!(
        status.coverage.attention,
        Some(Attention::Skipped(ReportedSkips {
            repository: alias("nas"),
            kind: ScheduledMaintenance::Check,
            reason: SkipReason::OnBattery,
            skipped_at: EpochSeconds::from_seconds(
                u64::try_from((now() - SignedDuration::from_hours(1)).as_second()).unwrap_or(0)
            ),
        }))
    );
}

/// A plan whose own run waits or runs is held off until that run ends: the
/// machine reading its own status is online, so a long first backup isn't
/// flagged while it runs (decision 198, point 3).
#[tokio::test]
async fn a_plans_own_run_holds_it_off_on_its_own_machine() {
    let mut log = Log::default();
    log.schedules
        .plan_run(&crate::ports::PlannedRun {
            plan: plan_id("home"),
            at: now() + SignedDuration::from_hours(1),
            since: now() - SignedDuration::from_hours(72),
        })
        .await
        .unwrap_or_else(|e| panic!("the run is planned: {e:?}"));
    let running = log.started(OperationKind::Backup, Some("home"), None);
    log.keep(&running).await;
    let status = log.read(&daily_config()).await;
    assert_eq!(status.coverage.attention, None);
}

/// How a check of "nas" after its index was noticed incomplete ended.
#[derive(Clone, Copy)]
enum Ended {
    Succeeded,
    Failed,
    Canceled,
}

/// A log of "nas" holding a restore that failed on an incomplete index and
/// ended at three hours ago, then a check that found the index whole,
/// queued and started as given and ended as `ended`, saved with its
/// result, then `failed_after` checks that failed with none.
struct AfterCheck {
    queued: Timestamp,
    started: Timestamp,
    ended: Ended,
    /// The ID the entry of "nas" records, which the restore names; none:
    /// both by alias.
    id: Option<domain::RepositoryId>,
    /// The repository the restore names when the entry records no ID: an
    /// entry whose configuration is read-only never records one.
    noticing: Option<domain::RepositoryId>,
    /// The repository the check names.
    checked: Option<domain::RepositoryId>,
    /// The repository the check's result says it opened; by default the
    /// one it names, else `a`.
    opened: Option<domain::RepositoryId>,
    failed_after: usize,
    /// When each check that failed after it was queued and began, under a
    /// later ID; by default when the check ended.
    failed_began: Option<Timestamp>,
}

impl AfterCheck {
    fn clean(queued: Timestamp, started: Timestamp) -> Self {
        Self {
            queued,
            started,
            ended: Ended::Succeeded,
            id: None,
            noticing: None,
            checked: None,
            opened: None,
            failed_after: 0,
            failed_began: None,
        }
    }

    /// Whether the summary says the index of "nas" is incomplete.
    async fn incomplete(self) -> bool {
        self.status()
            .await
            .repository_attention
            .iter()
            .any(|attention| attention.repository == alias("nas"))
    }

    /// The status summary read over this log.
    async fn status(self) -> Status {
        let noticed = now() - SignedDuration::from_hours(3);
        let store = InMemoryOperationStore::new();
        let op = |n: u128, kind, at: Timestamp, repository: Option<domain::RepositoryId>| {
            Operation::queue(
                OperationId::from_uuid(Uuid::from_u128(n)),
                kind,
                Trigger::Manual,
                Target {
                    plan: None,
                    repository,
                },
                at,
            )
            .with_repository_alias(alias("nas"))
        };
        let named = self.id.clone().or_else(|| self.noticing.clone());
        let mut restore = op(1, OperationKind::Restore, noticed, named);
        let ran = restore.start(noticed).and_then(|()| {
            restore.fail(
                FailureReason::IndexIncomplete {
                    detail: "Tree ID `0a1b2c3d` not found in index".to_owned(),
                },
                noticed,
            )
        });
        ran.unwrap_or_else(|e| panic!("the restore fails: {e:?}"));
        let mut check = op(2, OperationKind::Check, self.queued, self.checked.clone());
        let at = self.started + SignedDuration::from_mins(5);
        check
            .start(self.started)
            .and_then(|()| match self.ended {
                Ended::Succeeded => check.succeed(at),
                Ended::Failed => check.fail(FailureReason::RepositoryNotFound, at),
                Ended::Canceled => check.cancel(at),
            })
            .unwrap_or_else(|e| panic!("the check ends: {e:?}"));
        let opened = self.opened.clone().or_else(|| self.checked.clone());
        let summary = whole_index_of(opened.unwrap_or_else(|| repository_id('a')));
        let save = |operation: Operation, result: Option<crate::ports::EngineResult>| {
            let store = &store;
            async move {
                store
                    .save(&operation, result.as_ref())
                    .await
                    .unwrap_or_else(|e| panic!("the log keeps it: {e:?}"));
            }
        };
        save(restore, None).await;
        save(check, Some(crate::ports::EngineResult::Check(summary))).await;
        for n in 0..self.failed_after {
            let n = u128::try_from(n).unwrap_or(u128::MAX);
            let began = self.failed_began.unwrap_or(at);
            let mut failed = op(3 + n, OperationKind::Check, began, self.checked.clone());
            failed
                .start(began)
                .and_then(|()| failed.fail(FailureReason::RepositoryNotFound, at))
                .unwrap_or_else(|e| panic!("the check fails: {e:?}"));
            save(failed, None).await;
        }
        let log = Log {
            store: Arc::new(store),
            ..Log::default()
        };
        log.read(&maintained_here_recording(self.id)).await
    }
}

/// What a check of `repository` that walked every tree and found the
/// index whole reports.
fn whole_index_of(repository: domain::RepositoryId) -> crate::ports::CheckSummary {
    crate::ports::CheckSummary {
        index: crate::ports::IndexFindings {
            incomplete: 0,
            awaiting_recovery: 0,
            trees_walked: true,
            packs_missing: Some(0),
        },
        repository,
        errors: 0,
        warnings: 0,
        read: "all".parse().unwrap_or_else(|e| panic!("a read: {e:?}")),
    }
}

/// [`maintained_here`], its entry of "nas" recording `id`.
fn maintained_here_recording(id: Option<domain::RepositoryId>) -> AgentConfig {
    let config = maintained_here();
    let Some(id) = id else { return config };
    let mut nas = repository("nas");
    nas.maintenance = Maintenance::Local;
    nas.id = Some(id);
    AgentConfig::new(
        AgentSettings::default(),
        Hooks::default(),
        BTreeMap::from([(alias("nas"), nas)]),
        config.plans().to_vec(),
    )
    .unwrap_or_else(|e| panic!("a valid configuration: {e:?}"))
}

/// Decision 231: the wire form names the repository, its recorded ID, its
/// condition and who ends it, as MCP's `status` and the dashboard read it.
#[tokio::test]
async fn the_status_answer_carries_each_repository_that_needs_attention() {
    let started = now() - SignedDuration::from_hours(2);
    let status = AfterCheck {
        id: Some(repository_id('a')),
        checked: Some(repository_id('b')),
        ..AfterCheck::clean(started, started)
    }
    .status()
    .await;
    assert_eq!(
        super::repository_attention_dto(&status.repository_attention),
        [api::RepositoryAttentionDto {
            repository: "nas".to_owned(),
            repository_id: Some("a".repeat(64)),
            condition: api::RepositoryConditionDto::IndexIncomplete,
            clears_here: true,
            restic_locks_unseen: false,
        }]
    );
}

/// #2446: the wire form says restic is writing, and that its locks went
/// unseen only where they did, so a reader that finds nothing of it says
/// that the prunes are refused.
#[test]
fn the_status_answer_says_whether_restics_locks_went_unseen_only_where_they_did() {
    let written = |locks_unseen| {
        let attention = domain::fleet::RepositoryAttention {
            repository: alias("nas"),
            id: None,
            condition: domain::fleet::RepositoryCondition::ResticWriting(
                domain::repository_activity::ResticWriting { locks_unseen },
            ),
            clears_here: true,
        };
        serde_json::to_value(super::repository_attention_dto(&[attention]))
            .unwrap_or_else(|e| panic!("the answer is written: {e:?}"))
    };
    assert_eq!(
        written(false),
        json!([{ "repository": "nas", "condition": "restic-writing", "clears-here": true }])
    );
    assert_eq!(
        written(true),
        json!([{
            "repository": "nas",
            "condition": "restic-writing",
            "clears-here": true,
            "restic-locks-unseen": true,
        }])
    );
}

async fn incomplete_after_check(queued: Timestamp, started: Timestamp) -> bool {
    AfterCheck::clean(queued, started).incomplete().await
}

/// I11: a check of another repository under the same alias, by the ID its
/// entry records, finds nothing of this one whole; one of this one does.
#[tokio::test]
async fn a_check_of_another_repository_under_the_alias_doesnt_end_the_attention() {
    let started = now() - SignedDuration::from_hours(2);
    let this = repository_id('a');
    let of = |checked: char| AfterCheck {
        id: Some(this.clone()),
        checked: Some(repository_id(checked)),
        ..AfterCheck::clean(started, started)
    };
    assert!(of('b').incomplete().await);
    assert!(!of('a').incomplete().await);
}

/// I11: a check that failed or was canceled ends nothing, whatever result
/// it kept.
#[tokio::test]
async fn a_check_that_failed_or_was_canceled_doesnt_end_the_attention_with_a_result() {
    let started = now() - SignedDuration::from_hours(2);
    for ended in [Ended::Failed, Ended::Canceled] {
        let after = AfterCheck {
            ended,
            ..AfterCheck::clean(started, started)
        };
        assert!(after.incomplete().await);
    }
}

/// The check that found the index whole is found behind more than a page of
/// checks that failed since: the checks are read back a page at a time.
#[tokio::test]
async fn a_clean_check_behind_more_than_a_page_of_failed_checks_ends_the_attention() {
    let started = now() - SignedDuration::from_hours(2);
    let after = AfterCheck {
        failed_after: MORE_THAN_A_PAGE,
        ..AfterCheck::clean(started, started)
    };
    assert!(!after.incomplete().await);
}

/// I11 (decision 223): a check counts when it began after the noticing
/// operation ended, even one queued before then that waited its turn past
/// it; one that began at that very instant may have read the index before
/// it, and one that began before it never counts.
#[tokio::test]
async fn a_check_counts_only_when_begun_after_the_noticing_end() {
    let noticed = now() - SignedDuration::from_hours(3);
    let minute = SignedDuration::from_mins(1);
    assert!(!incomplete_after_check(noticed - minute, noticed + minute).await);
    assert!(!incomplete_after_check(noticed, noticed + minute).await);
    assert!(incomplete_after_check(noticed, noticed).await);
    assert!(incomplete_after_check(noticed - minute * 2, noticed - minute).await);
}

/// A repository's maintenance runs one at a time, in the order it was
/// queued (decision 75, point 8), so a check that began by the noticing
/// end stands for every check queued before it, which began earlier still:
/// the checks are read back no further, and an older one the log shows as
/// beginning later doesn't count.
#[tokio::test]
async fn a_check_that_began_by_the_noticing_end_ends_the_reading() {
    let noticed = now() - SignedDuration::from_hours(3);
    let minute = SignedDuration::from_mins(1);
    for began in [noticed, noticed - minute] {
        let after = AfterCheck {
            failed_after: 1,
            failed_began: Some(began),
            ..AfterCheck::clean(noticed - minute * 2, noticed + minute)
        };
        assert!(after.incomplete().await, "a later check began at {began}");
    }
}

/// I11: a running backup's warning that the index is incomplete, which the
/// log keeps before the backup's ending hooks run, isn't ended by a clean
/// check that began after the backup started and before the warning came:
/// not while the backup still runs, nor once a crash has ended it with no
/// finish time. A clean check that began after the start that ended it
/// does end it. By the ID the entry records, and by its alias when it
/// records none.
#[tokio::test]
async fn a_check_before_a_running_backups_warning_doesnt_end_the_attention() {
    for recorded in [Some(repository_id('a')), None] {
        let started = now() - SignedDuration::from_hours(3);
        let minutes = |n: i64| started + SignedDuration::from_mins(n);
        let log = Log::default();
        let op = |n: u128, kind, at: Timestamp| {
            Operation::queue(
                OperationId::from_uuid(Uuid::from_u128(n)),
                kind,
                Trigger::Manual,
                Target {
                    plan: None,
                    repository: Some(repository_id('a')),
                },
                at,
            )
            .with_repository_alias(alias("nas"))
        };
        let clean_check = async |n: u128, began: Timestamp| {
            let mut check = op(n, OperationKind::Check, began);
            check
                .start(began)
                .and_then(|()| check.succeed(began + SignedDuration::from_mins(5)))
                .unwrap_or_else(|e| panic!("the check succeeds: {e:?}"));
            let summary = crate::ports::EngineResult::Check(whole_index_of(repository_id('a')));
            log.store
                .save(&check, Some(&summary))
                .await
                .unwrap_or_else(|e| panic!("the log keeps it: {e:?}"));
        };
        let config = maintained_here_recording(recorded.clone());
        let needs_attention = async || {
            log.read(&config)
                .await
                .repository_attention
                .iter()
                .any(|attention| attention.repository == alias("nas"))
        };
        let mut backup = op(1, OperationKind::Backup, started);
        backup
            .start(started)
            .unwrap_or_else(|e| panic!("the backup starts: {e:?}"));
        log.keep(&backup).await;
        clean_check(2, minutes(5)).await;
        backup
            .record_warning(Warning {
                kind: WarningKind::RepositoryIndexIncomplete,
                item: None,
                during: "backup".to_owned(),
                detail: "Tree ID `0a1b2c3d` not found in index".to_owned(),
            })
            .unwrap_or_else(|e| panic!("the backup warns: {e:?}"));
        log.keep(&backup).await;
        assert!(
            needs_attention().await,
            "while the backup runs, by {recorded:?}"
        );
        let owed = || OperationId::from_uuid(Uuid::from_u128(99));
        log.store
            .recover(
                &FailureReason::DaemonStopped,
                &Owing {
                    at: minutes(30),
                    id: &owed,
                },
            )
            .await
            .unwrap_or_else(|e| panic!("the log ends the backup: {e:?}"));
        assert!(
            needs_attention().await,
            "once a crash ended the backup, by {recorded:?}"
        );
        clean_check(3, minutes(40)).await;
        assert!(
            !needs_attention().await,
            "after a check that began after the start that ended it, by {recorded:?}"
        );
    }
}

/// I11: an entry that records no ID, its configuration read-only, is
/// asked by its alias; a clean check of another repository the alias
/// pointed at since ends nothing, while one of the repository the noticing
/// operation named, or one that names none, does.
#[tokio::test]
async fn a_check_of_another_repository_the_alias_pointed_at_doesnt_end_the_attention() {
    let started = now() - SignedDuration::from_hours(2);
    let of = |checked: Option<char>| AfterCheck {
        noticing: Some(repository_id('a')),
        checked: checked.map(repository_id),
        ..AfterCheck::clean(started, started)
    };
    assert!(of(Some('b')).incomplete().await);
    assert!(!of(Some('a')).incomplete().await);
    assert!(!of(None).incomplete().await);
    // A maintenance check of an entry with no ID names none in its target;
    // its result names the repository it opened.
    let opened_other = AfterCheck {
        opened: Some(repository_id('b')),
        ..of(None)
    };
    assert!(opened_other.incomplete().await);
}

/// Each plan state and activity goes on the wire as its own (#2457).
#[test]
fn a_plans_state_and_activity_go_on_the_wire_as_their_own() {
    use domain::execution::plan_state::{PlanActivity, PlanState};
    assert_eq!(
        [
            PlanState::Failed,
            PlanState::Overdue,
            PlanState::BackedUpWithWarnings,
            PlanState::NeverRun,
            PlanState::NoSchedule,
            PlanState::Ok,
        ]
        .map(plan_state_dto),
        [
            api::PlanStateDto::Failed,
            api::PlanStateDto::Overdue,
            api::PlanStateDto::BackedUpWithWarnings,
            api::PlanStateDto::NeverRun,
            api::PlanStateDto::NoSchedule,
            api::PlanStateDto::Ok,
        ]
    );
    assert_eq!(
        [
            PlanActivity::Idle,
            PlanActivity::Waiting,
            PlanActivity::Running,
        ]
        .map(plan_activity_dto),
        [
            api::PlanActivityDto::Idle,
            api::PlanActivityDto::Waiting,
            api::PlanActivityDto::Running,
        ]
    );
}
