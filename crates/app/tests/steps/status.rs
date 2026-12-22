//! Steps for `features/automation/status.feature`: the status summary read
//! through `ReadStatus` over an in-memory configuration and operation log of
//! the scenario's own, on a clock stopped on the hour.

use std::collections::BTreeMap;
use std::sync::Arc;

use app::fakes::{FakeClock, InMemoryConfigStore, InMemoryOperationStore, InMemoryScheduleStore};
use app::ports::{
    CheckSummary, ConfigStore, EngineResult, IndexFindings, OperationStore, PlannedMaintenance,
    PlannedRun, ScheduleStore,
};
use app::status::{NextMaintenance, ReadStatus, Status};
use cucumber::{given, then, when};
use domain::execution::plan_state::{PlanActivity, PlanState};
use domain::execution::skipped::{ScheduledRun, SkipReason, SkippedInARow, SkippedRun};
use domain::execution::{
    FailureReason, Operation, OperationKind, OperationStatus, PackFault, Target, Trigger,
    TurnRefusal, Warning, WarningKind,
};
use domain::fleet::{Attention, LastGoodBackup, RepositoryAttention, RepositoryCondition};
use domain::planning::{
    AgentConfig, AgentSettings, CronExpression, DataRead, GroupBy, Hooks, Interval, Maintenance,
    MaintenanceSchedules, Plan, RepositoryConfig, RepositorySettings, Schedule, ScheduledCheck,
    ScheduledMaintenance, ScheduledPrune,
};
use domain::repository_activity::{ResticActivity, ResticJudgment, ResticWriting};
use domain::secrets::{SecretRef, SecretValue};
use domain::{
    OperationId, PlanId, RepositoryAlias, RepositoryId, SignedDuration, TimeZone, Timestamp, Uuid,
};

use super::Agent;
use super::scheduler_steps::config_with_plans;

/// The scenario's configuration, operation log and summary.
#[derive(Default)]
pub struct StatusWorld {
    config: Option<AgentConfig>,
    /// The skipped scheduled runs the scenario recorded.
    schedules: Arc<InMemoryScheduleStore>,
    store: Arc<InMemoryOperationStore>,
    /// How many operations the scenario has put in the log.
    made: u128,
    status: Option<Status>,
}

impl StatusWorld {
    /// An ID that sorts after every operation queued earlier, as the log's
    /// time-ordered IDs do.
    fn id_at(&mut self, at: Timestamp) -> OperationId {
        self.made += 1;
        let seconds = u128::try_from(at.as_second()).expect("a time after 1970");
        OperationId::from_uuid(Uuid::from_u128((seconds << 64) | self.made))
    }

    fn backup(&mut self, plan: &str, queued: Timestamp) -> Operation {
        Operation::queue(
            self.id_at(queued),
            OperationKind::Backup,
            Trigger::Schedule,
            Target {
                plan: Some(plan_id(plan)),
                repository: None,
            },
            queued,
        )
    }

    async fn keep(&self, operation: &Operation) {
        self.store
            .save(operation, None)
            .await
            .expect("the log keeps the operation");
    }

    /// Takes `status`, read over `config` by another feature's steps, as
    /// the summary the steps here speak of.
    pub(super) fn was_read(&mut self, config: AgentConfig, status: Status) {
        self.config = Some(config);
        self.status = Some(status);
    }

    fn status(&self) -> &Status {
        self.status
            .as_ref()
            .expect("the scenario read the status summary")
    }
}

/// The scenario's now: on the hour (08:00 UTC), the summary's clock.
fn now() -> Timestamp {
    Timestamp::from_second(1_800_000_000).expect("a time")
}

fn ago(amount: i64, unit: &str) -> SignedDuration {
    match unit {
        "minute" | "minutes" => SignedDuration::from_mins(amount),
        "hour" | "hours" => SignedDuration::from_hours(amount),
        other => panic!("the scenario names a unit of time that isn't one: {other}"),
    }
}

fn plan_id(name: &str) -> PlanId {
    PlanId::parse(name).expect("the scenario's plan ID is valid")
}

fn repository_id(alias: &str) -> RepositoryId {
    let folded = alias.bytes().fold(0x5747_u128, |acc, byte| {
        acc.wrapping_mul(257).wrapping_add(u128::from(byte))
    });
    RepositoryId::parse(&format!("{folded:064x}")).expect("64 hex digits are a repository ID")
}

#[given(expr = "the plans {string} on {string} and {string} on {string}, each run every hour")]
fn the_plans(agent: &mut Agent, first: String, on: String, second: String, other: String) {
    let listed = config_with_plans(&[(&first, &on), (&second, &other)], repository_id);
    let hourly = Schedule::new(CronExpression::parse("0 * * * *").expect("a cron expression"));
    let plans: Vec<Plan> = listed
        .plans()
        .iter()
        .cloned()
        .map(|plan| Plan {
            schedule: Some(hourly.clone()),
            ..plan
        })
        .collect();
    agent.status.config = Some(
        AgentConfig::new(
            AgentSettings::default(),
            Hooks::default(),
            listed.repositories().clone(),
            plans,
        )
        .expect("the scenario's configuration is valid"),
    );
}

/// A successful backup of the plan, run by its schedule or, `by hand`,
/// started by the person.
#[given(
    regex = r#"^the plan "([^"]+)" last backed up successfully (\d+) (minutes?|hours?) ago( by hand)?$"#
)]
async fn backed_up(agent: &mut Agent, plan: String, amount: i64, unit: String, by_hand: String) {
    let finished = now() - ago(amount, &unit);
    let started = finished - SignedDuration::from_mins(1);
    let mut backup = agent.status.backup(&plan, started);
    if !by_hand.is_empty() {
        backup = Operation::queue(
            backup.id(),
            OperationKind::Backup,
            Trigger::Manual,
            Target {
                plan: Some(plan_id(&plan)),
                repository: None,
            },
            started,
        );
    }
    backup.start(started).expect("a queued backup starts");
    backup.succeed(finished).expect("a running backup succeeds");
    agent.status.keep(&backup).await;
}

/// The scheduler kept the plan's next run, and when it first scheduled it.
#[given(regex = r#"^the plan "([^"]+)" was first scheduled (\d+) (minutes?|hours?) ago$"#)]
async fn first_scheduled(agent: &mut Agent, plan: String, amount: i64, unit: String) {
    agent
        .status
        .schedules
        .plan_run(&PlannedRun {
            plan: plan_id(&plan),
            at: now() + SignedDuration::from_mins(30),
            since: now() - ago(amount, &unit),
        })
        .await
        .expect("the schedule store keeps the run");
}

#[given(
    regex = r#"^the plan "([^"]+)" last failed (\d+) (minutes?|hours?) ago( because no repository's config file was found)?$"#
)]
async fn failed(agent: &mut Agent, plan: String, amount: i64, unit: String, why: String) {
    let finished = now() - ago(amount, &unit);
    let started = finished - SignedDuration::from_mins(1);
    let reason = if why.is_empty() {
        FailureReason::EngineFailed {
            detail: "a source folder is gone".to_owned(),
        }
    } else {
        FailureReason::RepositoryConfigNotFound {
            detail: "no config file at the location".to_owned(),
        }
    };
    let mut backup = agent.status.backup(&plan, started);
    // A repository that can't be opened fails the backup before the engine
    // reports it started, as the worker opens it first: it has no start time.
    if why.is_empty() {
        backup.start(started).expect("a queued backup starts");
    }
    backup.fail(reason, finished).expect("the backup fails");
    agent.status.keep(&backup).await;
}

/// A run of the plan's schedule — on time, to catch up, or owed by a
/// stop — or a retry, refused before it started because the keyring
/// holding the repository's password was locked: the schedule's run
/// waited for it until its bound (decision 135), and the retry was refused
/// at once.
#[given(
    regex = r#"^the (scheduled run|catch-up run|owed run|retry) of the plan "([^"]+)" was refused (\d+) minutes ago because its keyring is locked$"#
)]
async fn refused_for_a_locked_keyring(agent: &mut Agent, run: String, plan: String, minutes: i64) {
    let ended = now() - SignedDuration::from_mins(minutes);
    let trigger = match run.as_str() {
        "retry" => Trigger::Retry,
        "catch-up run" => Trigger::CatchUp,
        "owed run" => Trigger::Owed,
        _ => Trigger::Schedule,
    };
    let mut backup = Operation::queue(
        agent.status.id_at(ended),
        OperationKind::Backup,
        trigger,
        Target {
            plan: Some(plan_id(&plan)),
            repository: None,
        },
        ended,
    );
    backup
        .fail(
            FailureReason::SecretRefused {
                field: "password".to_owned(),
                refusal: domain::execution::refusal::SettingRefusal::SecretKeyringLocked {
                    source: "keyring ladderback/demo".to_owned(),
                    detail: None,
                },
            },
            ended,
        )
        .expect("the refused backup fails");
    agent.status.keep(&backup).await;
}

#[given(regex = r#"^a backup of the plan "([^"]+)" is (running|waiting its turn)$"#)]
async fn in_the_queue(agent: &mut Agent, plan: String, state: String) {
    let queued = now() - SignedDuration::from_mins(5);
    let mut backup = agent.status.backup(&plan, queued);
    if state == "running" {
        backup.start(queued).expect("a queued backup starts");
    }
    agent.status.keep(&backup).await;
}

/// The plan `name` runs on `schedule`, or on none; the rest of the
/// configuration as it was.
fn reschedule(agent: &mut Agent, name: &str, schedule: Option<Schedule>) {
    let config = agent
        .status
        .config
        .take()
        .expect("the scenario configured its plans");
    let plans: Vec<Plan> = config
        .plans()
        .iter()
        .cloned()
        .map(|plan| {
            if plan.id == plan_id(name) {
                Plan {
                    schedule: schedule.clone(),
                    ..plan
                }
            } else {
                plan
            }
        })
        .collect();
    agent.status.config = Some(
        AgentConfig::new(
            config.agent().clone(),
            config.hooks().clone(),
            config.repositories().clone(),
            plans,
        )
        .expect("the scenario's configuration is valid"),
    );
}

#[given(regex = r#"^the plan "([^"]+)" runs every day at (\d\d):(\d\d)$"#)]
fn runs_daily(agent: &mut Agent, plan: String, hour: String, minute: String) {
    let daily = Schedule::new(
        CronExpression::parse(&format!("{minute} {hour} * * *")).expect("a cron expression"),
    );
    reschedule(agent, &plan, Some(daily));
}

#[given(regex = r#"^the plan "([^"]+)" runs every (\d+) hours$"#)]
fn runs_every(agent: &mut Agent, plan: String, hours: i64) {
    let every = Schedule::new(
        Interval::new(SignedDuration::from_hours(hours)).expect("an interval within the limits"),
    );
    reschedule(agent, &plan, Some(every));
}

#[given(expr = "the plan {string} has no schedule")]
fn no_schedule(agent: &mut Agent, plan: String) {
    reschedule(agent, &plan, None);
}

#[given(regex = r#"^the plan "([^"]+)" last backed up with warnings (\d+) (minutes?|hours?) ago$"#)]
async fn backed_up_with_warnings(agent: &mut Agent, plan: String, amount: i64, unit: String) {
    let finished = now() - ago(amount, &unit);
    let started = finished - SignedDuration::from_mins(1);
    let mut backup = agent.status.backup(&plan, started);
    backup.start(started).expect("a queued backup starts");
    backup
        .record_warning(Warning {
            kind: WarningKind::SourceUnreadable,
            item: None,
            during: "backup".to_owned(),
            detail: "a file couldn't be read".to_owned(),
        })
        .expect("a running backup warns");
    backup.succeed(finished).expect("a running backup succeeds");
    agent.status.keep(&backup).await;
}

/// A backup queued, then run from one time to another; queued when it
/// started unless the step says when.
#[given(
    regex = r#"^the plan "([^"]+)" last backed up successfully(?:, queued (\d+) hours ago,)? from (\d+) (minutes|hours) ago to (\d+) (minutes|hours) ago$"#
)]
async fn backed_up_from_to(
    agent: &mut Agent,
    plan: String,
    queued: String,
    from: i64,
    from_unit: String,
    to: i64,
    to_unit: String,
) {
    let started = now() - ago(from, &from_unit);
    let finished = now() - ago(to, &to_unit);
    let queued = if queued.is_empty() {
        started
    } else {
        now() - ago(queued.parse().expect("a number of hours"), "hours")
    };
    let mut backup = agent.status.backup(&plan, queued);
    backup.start(started).expect("a queued backup starts");
    backup.succeed(finished).expect("a running backup succeeds");
    agent.status.keep(&backup).await;
}

#[given(
    regex = r#"^a backup of the plan "([^"]+)" was superseded before it started, (\d+) (minutes?|hours?) ago$"#
)]
async fn superseded(agent: &mut Agent, plan: String, amount: i64, unit: String) {
    let at = now() - ago(amount, &unit);
    let mut backup = agent.status.backup(&plan, at);
    backup
        .fail(FailureReason::Superseded, at)
        .expect("a queued backup fails");
    agent.status.keep(&backup).await;
}

#[given(regex = r#"^the plan "([^"]+)" last backup was canceled (\d+) (minutes?|hours?) ago$"#)]
async fn canceled(agent: &mut Agent, plan: String, amount: i64, unit: String) {
    let finished = now() - ago(amount, &unit);
    let started = finished - SignedDuration::from_mins(1);
    let mut backup = agent.status.backup(&plan, started);
    backup.start(started).expect("a queued backup starts");
    backup
        .cancel(finished)
        .expect("a running backup is canceled");
    agent.status.keep(&backup).await;
}

#[when("an AI agent reads the status summary")]
async fn reads(agent: &mut Agent) {
    let config = InMemoryConfigStore::new();
    config
        .save(
            agent
                .status
                .config
                .as_ref()
                .expect("the scenario configured its plans"),
        )
        .await
        .expect("the configuration is kept");
    let read = ReadStatus::new(
        Arc::new(config),
        agent.status.store.clone(),
        agent.status.schedules.clone(),
        Arc::new(FakeClock::new(now())),
        TimeZone::UTC,
        Arc::new(app::fakes::FakeKeyringPlatform::new(
            domain::secrets::KeyringReach::WhileLoggedIn,
        )),
    );
    agent.status.status = Some(read.read().await.expect("the summary is read"));
}

fn standing<'a>(agent: &'a Agent, plan: &str) -> &'a app::status::PlanStanding {
    agent
        .status
        .status()
        .plans
        .iter()
        .find(|standing| standing.plan == plan_id(plan))
        .unwrap_or_else(|| panic!("the summary has no plan {plan}"))
}

#[then(regex = r#"^the plan "([^"]+)" last backed up successfully (\d+) (minutes?|hours?) ago$"#)]
fn last_success(agent: &mut Agent, plan: String, amount: i64, unit: String) {
    let success = standing(agent, &plan)
        .last_success
        .as_ref()
        .unwrap_or_else(|| panic!("the plan {plan} has no successful backup in the summary"));
    assert_eq!(success.ago, ago(amount, &unit));
    assert_eq!(success.operation.status, OperationStatus::Succeeded);
}

/// The plan's last run, as the summary and its hub show it, is the one
/// that failed `minutes` ago.
#[then(regex = r#"^the plan "([^"]+)" last ran (\d+) minutes ago and failed$"#)]
fn last_failed(agent: &mut Agent, plan: String, minutes: i64) {
    let last = standing(agent, &plan)
        .last
        .as_ref()
        .unwrap_or_else(|| panic!("the plan {plan} has no last run in the summary"));
    assert!(
        matches!(last.status, OperationStatus::Failed { .. }),
        "{plan}: {:?}",
        last.status
    );
    assert_eq!(
        last.finished_at,
        Some(now() - SignedDuration::from_mins(minutes))
    );
}

#[then(expr = "the plan {string} has no successful backup")]
fn no_success(agent: &mut Agent, plan: String) {
    assert_eq!(standing(agent, &plan).last_success, None);
}

#[then(regex = r#"^the plan "([^"]+)" is (not )?overdue$"#)]
fn overdue(agent: &mut Agent, plan: String, not: String) {
    assert_eq!(standing(agent, &plan).overdue, not.is_empty(), "{plan}");
}

#[then("no plan is overdue")]
fn none_overdue(agent: &mut Agent) {
    let overdue: Vec<&PlanId> = agent
        .status
        .status()
        .plans
        .iter()
        .filter(|standing| standing.overdue)
        .map(|standing| &standing.plan)
        .collect();
    assert!(overdue.is_empty(), "overdue: {overdue:?}");
}

fn unreadable(agent: &Agent) -> BTreeMap<String, String> {
    agent
        .status
        .status()
        .unreadable
        .iter()
        .map(|unreadable| {
            let code = match &unreadable.operation.status {
                OperationStatus::Failed { reason } => reason.code(),
                other => panic!("an unreadable repository's operation {other:?} didn't fail"),
            };
            (unreadable.repository.as_str().to_owned(), code.to_owned())
        })
        .collect()
}

#[then("no repository is said to be unreadable")]
fn none_unreadable(agent: &mut Agent) {
    assert_eq!(unreadable(agent), BTreeMap::new());
}

#[then(expr = "the repository {string} is said to be unreadable with {string}")]
fn is_unreadable(agent: &mut Agent, repository: String, code: String) {
    assert_eq!(unreadable(agent).get(&repository), Some(&code));
}

#[then(expr = "the repository {string} is not said to be unreadable")]
fn is_not_unreadable(agent: &mut Agent, repository: String) {
    assert_eq!(unreadable(agent).get(&repository), None);
}

/// Neither the machine's coverage nor any of its repositories needs
/// attention (decision 231): one answer alone isn't healthy.
#[then(expr = "the summary says this machine needs no attention")]
fn says_no_attention(agent: &mut Agent) {
    let status = agent.status.status();
    assert_eq!(status.coverage.attention, None);
    assert_eq!(status.repository_attention, []);
}

#[then(
    expr = "the summary says this machine needs attention because the plan {string} last failed"
)]
fn says_failed(agent: &mut Agent, plan: String) {
    assert_eq!(
        agent.status.status().coverage.attention,
        Some(Attention::Failed {
            plan: plan_id(&plan)
        })
    );
}

#[then(
    expr = "the summary says this machine needs attention because the plan {string} has no backup yet"
)]
fn says_no_backup_yet(agent: &mut Agent, plan: String) {
    assert_eq!(
        agent.status.status().coverage.attention,
        Some(Attention::NoBackupYet {
            plan: plan_id(&plan),
            scheduled: true,
        })
    );
}

#[then(
    expr = "the summary says this machine's last good backup is none yet, for the plan {string}"
)]
fn says_no_last_good_backup(agent: &mut Agent, plan: String) {
    assert_eq!(
        agent.status.status().coverage.last_good_backup,
        Some(LastGoodBackup {
            plan: plan_id(&plan),
            at: None,
            named: true,
        })
    );
}

#[then(
    regex = r#"^the summary says this machine's last good backup is (\d+) (minutes?|hours?) ago, for the plan "([^"]+)"$"#
)]
fn says_last_good_backup(agent: &mut Agent, amount: i64, unit: String, plan: String) {
    assert_eq!(
        agent.status.status().coverage.last_good_backup,
        Some(LastGoodBackup {
            plan: plan_id(&plan),
            at: Some(now() - ago(amount, &unit)),
            named: true,
        })
    );
}

#[then(regex = r"^the summary says to read it again in (\d+) (minutes?|hours?)$")]
fn says_read_again(agent: &mut Agent, amount: i64, unit: String) {
    assert_eq!(
        agent.status.status().coverage.review_at,
        Some(now() + ago(amount, &unit))
    );
}

#[then(
    regex = r#"^the state of the plan "([^"]+)" is (OK|Failed|Overdue|Backed up with warnings|Never run|No schedule)$"#
)]
fn plan_state(agent: &mut Agent, plan: String, state: String) {
    let expected = match state.as_str() {
        "OK" => PlanState::Ok,
        "Failed" => PlanState::Failed,
        "Overdue" => PlanState::Overdue,
        "Backed up with warnings" => PlanState::BackedUpWithWarnings,
        "Never run" => PlanState::NeverRun,
        "No schedule" => PlanState::NoSchedule,
        other => panic!("the scenario names a plan state that isn't one: {other}"),
    };
    assert_eq!(standing(agent, &plan).state, expected, "{plan}");
}

#[then(
    regex = r#"^the plan "([^"]+)" has (a backup running|a backup waiting its turn|no backup running or waiting)$"#
)]
fn plan_activity(agent: &mut Agent, plan: String, activity: String) {
    let expected = match activity.as_str() {
        "a backup running" => PlanActivity::Running,
        "a backup waiting its turn" => PlanActivity::Waiting,
        _ => PlanActivity::Idle,
    };
    assert_eq!(standing(agent, &plan).activity, expected, "{plan}");
}

#[then("no backup is running or waiting")]
fn empty_queue(agent: &mut Agent) {
    assert_eq!(agent.status.status().queue, Vec::new());
}

#[then(regex = r#"^the backup of the plan "([^"]+)" is (running|waiting)$"#)]
fn queued(agent: &mut Agent, plan: String, state: String) {
    let status = if state == "running" {
        OperationStatus::Running
    } else {
        OperationStatus::Queued
    };
    let found = agent
        .status
        .status()
        .queue
        .iter()
        .find(|operation| operation.target.plan == Some(plan_id(&plan)))
        .unwrap_or_else(|| panic!("the queue holds no backup of the plan {plan}"));
    assert_eq!(found.kind, OperationKind::Backup);
    assert_eq!(found.status, status);
}

// Steps for `features/maintenance/last_check.feature` (decision 184,
// points 6 and 7): a repository maintained here, its checks and prunes in
// the log, and its skipped scheduled runs in the schedule store.

/// The entry of the repository `name`, maintained here, checked and pruned
/// on its schedules.
fn scheduled_here(name: &str) -> RepositoryConfig {
    let weekly = || Schedule::new(CronExpression::parse("0 3 * * 0").expect("a cron expression"));
    RepositoryConfig {
        locations: Default::default(),
        id: Some(repository_id(name)),
        settings: RepositorySettings {
            repository: format!("/home/demo/scratch/{name}"),
            repo_hot: None,
            password: SecretRef::Inline(SecretValue::new("demo-password")),
            options: Default::default(),
            options_hot: Default::default(),
            options_cold: Default::default(),
        },
        maintenance: Maintenance::Local,
        group_by: GroupBy::default(),
        hooks: Hooks::default(),
        schedules: MaintenanceSchedules {
            check: Some(ScheduledCheck {
                schedule: weekly(),
                read: DataRead::Structure,
            }),
            prune: Some(ScheduledPrune {
                schedule: weekly(),
                keep_delete: app::maintenance::default_keep_delete(),
            }),
        },
    }
}

fn repository_alias(name: &str) -> RepositoryAlias {
    RepositoryAlias::parse(name).expect("the scenario's alias is valid")
}

impl StatusWorld {
    /// Changes the scenario's repositories, and keeps its plans.
    fn change_repositories(
        &mut self,
        change: impl FnOnce(&mut BTreeMap<RepositoryAlias, RepositoryConfig>),
    ) {
        let config = self.config.take().unwrap_or_else(|| {
            AgentConfig::new(
                AgentSettings::default(),
                Hooks::default(),
                BTreeMap::new(),
                Vec::new(),
            )
            .expect("an empty configuration is valid")
        });
        let mut repositories = config.repositories().clone();
        change(&mut repositories);
        self.config = Some(
            AgentConfig::new(
                config.agent().clone(),
                Hooks::default(),
                repositories,
                config.plans().to_vec(),
            )
            .expect("the scenario's configuration is valid"),
        );
    }

    /// A maintenance run of `kind` on `repository`, queued at `queued`.
    fn maintenance(
        &mut self,
        kind: OperationKind,
        trigger: Trigger,
        repository: &str,
        queued: Timestamp,
    ) -> Operation {
        Operation::queue(
            self.id_at(queued),
            kind,
            trigger,
            Target {
                plan: None,
                repository: Some(repository_id(repository)),
            },
            queued,
        )
        .with_repository_alias(repository_alias(repository))
    }

    fn maintained(&self, repository: &str) -> Option<&app::status::MaintainedRepository> {
        self.status()
            .maintained
            .iter()
            .find(|maintained| maintained.repository == repository_alias(repository))
    }

    fn maintained_here(&self, repository: &str) -> &app::status::MaintainedRepository {
        self.maintained(repository)
            .unwrap_or_else(|| panic!("the summary doesn't show {repository} as maintained here"))
    }
}

fn days_or_hours(amount: i64, unit: &str) -> SignedDuration {
    match unit {
        "day" | "days" => SignedDuration::from_hours(24 * amount),
        other => ago(amount, other),
    }
}

#[given(expr = "the repository {string} is maintained here, checked and pruned on its schedules")]
fn scheduled_repository(agent: &mut Agent, name: String) {
    agent.status.change_repositories(|repositories| {
        repositories.insert(repository_alias(&name), scheduled_here(&name));
    });
}

#[given(expr = "the repository {string} is maintained by the hub")]
fn maintained_by_hub(agent: &mut Agent, name: String) {
    agent.status.change_repositories(|repositories| {
        repositories.insert(
            repository_alias(&name),
            RepositoryConfig {
                maintenance: Maintenance::Hub,
                ..scheduled_here(&name)
            },
        );
    });
}

/// The schedule goes from the configuration only: what the daemon's
/// scheduler does once it is gone is a step of its own.
#[given(regex = r#"^the repository "([^"]+)" is no longer (checked|pruned) on a schedule$"#)]
fn unscheduled(agent: &mut Agent, name: String, kind: String) {
    let kind = scheduled_kind(&kind);
    agent.status.change_repositories(|repositories| {
        if let Some(entry) = repositories.get_mut(&repository_alias(&name)) {
            match kind {
                ScheduledMaintenance::Check => entry.schedules.check = None,
                ScheduledMaintenance::Prune => entry.schedules.prune = None,
            }
        }
    });
}

/// What the daemon's scheduler does for a schedule gone (`app::schedule`,
/// its tests): it forgets the planned run.
#[given(regex = r#"^the daemon forgets the planned (check|prune) of the repository "([^"]+)"$"#)]
async fn forgets_planned(agent: &mut Agent, kind: String, name: String) {
    let kind = ScheduledMaintenance::parse(&kind).expect("a kind of scheduled run");
    agent
        .status
        .schedules
        .unplan_maintenance(&repository_alias(&name), kind)
        .await
        .expect("the store forgets the planned run");
}

#[given(regex = r#"^the repository "([^"]+)" is (checked|pruned) on its schedule again$"#)]
fn scheduled_again(agent: &mut Agent, name: String, kind: String) {
    let kind = scheduled_kind(&kind);
    let again = scheduled_here(&name).schedules;
    agent.status.change_repositories(|repositories| {
        if let Some(entry) = repositories.get_mut(&repository_alias(&name)) {
            match kind {
                ScheduledMaintenance::Check => entry.schedules.check = again.check,
                ScheduledMaintenance::Prune => entry.schedules.prune = again.prune,
            }
        }
    });
}

/// The kind of scheduled run a step's "checked" or "pruned" names.
fn scheduled_kind(done: &str) -> ScheduledMaintenance {
    match done {
        "checked" => ScheduledMaintenance::Check,
        _ => ScheduledMaintenance::Prune,
    }
}

#[given(
    regex = r#"^a check of the repository "([^"]+)" that read "([^"]+)" found (\d+) errors and (\d+) warnings (\d+) (hours?|days?) ago$"#
)]
async fn checked(
    agent: &mut Agent,
    repository: String,
    read: String,
    errors: u64,
    warnings: u64,
    amount: i64,
    unit: String,
) {
    let finished = now() - days_or_hours(amount, &unit);
    let started = finished - SignedDuration::from_mins(10);
    let world = &mut agent.status;
    let mut check = world.maintenance(
        OperationKind::Check,
        Trigger::Schedule,
        &repository,
        started,
    );
    check.start(started).expect("a queued check starts");
    check.succeed(finished).expect("a running check succeeds");
    let summary = CheckSummary {
        index: Default::default(),
        repository: repository_id(&repository),
        errors,
        warnings,
        read: read.parse().expect("the scenario's read is valid"),
    };
    world
        .store
        .save(&check, Some(&EngineResult::Check(summary)))
        .await
        .expect("the log keeps the check");
}

#[given(regex = r#"^a check of the repository "([^"]+)" failed (\d+) (hours?|days?) ago$"#)]
async fn check_failed(agent: &mut Agent, repository: String, amount: i64, unit: String) {
    let finished = now() - days_or_hours(amount, &unit);
    let world = &mut agent.status;
    let mut check = world.maintenance(
        OperationKind::Check,
        Trigger::Schedule,
        &repository,
        finished,
    );
    check.start(finished).expect("a queued check starts");
    check
        .fail(
            FailureReason::EngineFailed {
                detail: "the repository couldn't be reached".to_owned(),
            },
            finished,
        )
        .expect("a running check fails");
    world.keep(&check).await;
}

#[given(regex = r#"^a person pruned the repository "([^"]+)" (\d+) (hours?|days?) ago$"#)]
async fn pruned(agent: &mut Agent, repository: String, amount: i64, unit: String) {
    let queued = now() - days_or_hours(amount, &unit);
    let world = &mut agent.status;
    let mut prune = world.maintenance(OperationKind::Prune, Trigger::Manual, &repository, queued);
    prune.start(queued).expect("a queued prune starts");
    prune
        .succeed(queued + SignedDuration::from_mins(5))
        .expect("a running prune succeeds");
    world.keep(&prune).await;
}

#[given(
    regex = r#"^(the scheduled|a person's) prune of the repository "([^"]+)" was refused (\d+) (hours?|days?) ago because restic was writing to it$"#
)]
async fn prune_refused_restic(
    agent: &mut Agent,
    whose: String,
    repository: String,
    amount: i64,
    unit: String,
) {
    let queued = now() - days_or_hours(amount, &unit);
    let trigger = if whose == "the scheduled" {
        Trigger::Schedule
    } else {
        Trigger::Manual
    };
    let world = &mut agent.status;
    let mut prune = world.maintenance(OperationKind::Prune, trigger, &repository, queued);
    prune
        .fail(
            FailureReason::TurnRefused(TurnRefusal::ResticActive {
                alias: repository_alias(&repository),
            }),
            queued,
        )
        .expect("a queued prune is refused");
    world.keep(&prune).await;
}

#[given(regex = r#"^a prune of the repository "([^"]+)" failed (\d+) (hours?|days?) ago$"#)]
async fn prune_failed(agent: &mut Agent, repository: String, amount: i64, unit: String) {
    let queued = now() - days_or_hours(amount, &unit);
    let world = &mut agent.status;
    let mut prune = world.maintenance(OperationKind::Prune, Trigger::Schedule, &repository, queued);
    prune.start(queued).expect("a queued prune starts");
    prune
        .fail(
            FailureReason::EngineFailed {
                detail: "the repository couldn't be reached".to_owned(),
            },
            queued + SignedDuration::from_mins(5),
        )
        .expect("a running prune fails");
    world.keep(&prune).await;
}

#[given(expr = "{int} checks of the repository {string} failed since")]
async fn checks_failed_since(agent: &mut Agent, times: i64, repository: String) {
    for minutes in (1..=times).rev() {
        let finished = now() - SignedDuration::from_mins(minutes);
        let world = &mut agent.status;
        let mut check = world.maintenance(
            OperationKind::Check,
            Trigger::Schedule,
            &repository,
            finished,
        );
        check.start(finished).expect("a queued check starts");
        check
            .fail(
                FailureReason::EngineFailed {
                    detail: "the repository couldn't be reached".to_owned(),
                },
                finished,
            )
            .expect("a running check fails");
        world.keep(&check).await;
    }
}

#[given(
    regex = r#"^the scheduled (prune|check) of the repository "([^"]+)" was skipped (\d+) (hours?|days?) ago because "([^"]+)"$"#
)]
async fn skipped(
    agent: &mut Agent,
    kind: String,
    repository: String,
    amount: i64,
    unit: String,
    reason: String,
) {
    let skipped_at = now() - days_or_hours(amount, &unit);
    agent
        .status
        .schedules
        .record_skipped(&SkippedRun {
            run: ScheduledRun::Maintenance {
                repository: repository_alias(&repository),
                kind: ScheduledMaintenance::parse(&kind).expect("a kind of scheduled run"),
            },
            due: skipped_at - SignedDuration::from_hours(24 * 7),
            skipped_at,
            reason: SkipReason::parse(&reason).expect("the scenario's reason is a code"),
        })
        .await
        .expect("the store keeps the skip");
}

#[then(
    regex = r#"^the last check of the repository "([^"]+)" finished (\d+) (hours?|days?) ago, read "([^"]+)", and found (\d+) errors and (\d+) warnings$"#
)]
fn last_check(
    agent: &mut Agent,
    repository: String,
    amount: i64,
    unit: String,
    read: String,
    errors: u64,
    warnings: u64,
) {
    let check = agent
        .status
        .maintained_here(&repository)
        .last_check
        .as_ref()
        .unwrap_or_else(|| panic!("the repository {repository} has no last check"));
    assert_eq!(check.finished_at, now() - days_or_hours(amount, &unit));
    assert_eq!(String::from(check.read), read);
    assert_eq!((check.errors, check.warnings), (errors, warnings));
}

#[then(expr = "the repository {string} has no last check")]
fn no_last_check(agent: &mut Agent, repository: String) {
    assert_eq!(agent.status.maintained_here(&repository).last_check, None);
}

#[then(regex = r#"^the summary (shows|doesn't show) the repository "([^"]+)" as maintained here$"#)]
fn shown_as_maintained(agent: &mut Agent, shows: String, repository: String) {
    assert_eq!(
        agent.status.maintained(&repository).is_some(),
        shows == "shows",
        "{repository}"
    );
}

#[then(
    regex = r#"^the repository "([^"]+)" needs attention, its scheduled (prune|check)s skipped in a row, the last (\d+) (hours?|days?) ago because "([^"]+)"$"#
)]
fn needs_attention(
    agent: &mut Agent,
    repository: String,
    kind: String,
    amount: i64,
    unit: String,
    reason: String,
) {
    let kind = ScheduledMaintenance::parse(&kind).expect("a kind of scheduled run");
    let skipped: Vec<&SkippedInARow> = agent
        .status
        .maintained_here(&repository)
        .skipped_in_a_row
        .iter()
        .filter(|row| row.kind == kind)
        .collect();
    assert_eq!(
        skipped,
        [&SkippedInARow {
            repository: repository_alias(&repository),
            kind,
            reason: SkipReason::parse(&reason).expect("the scenario's reason is a code"),
            skipped_at: now() - days_or_hours(amount, &unit),
        }]
    );
}

#[then(
    regex = r#"^the repository "([^"]+)" needs no attention( for its scheduled (prune|check)s)?$"#
)]
fn needs_no_attention(agent: &mut Agent, repository: String, _for: String, kind: String) {
    let kind = ScheduledMaintenance::parse(&kind);
    let skipped: Vec<&SkippedInARow> = agent
        .status
        .maintained_here(&repository)
        .skipped_in_a_row
        .iter()
        .filter(|row| kind.is_none_or(|kind| row.kind == kind))
        .collect();
    assert!(skipped.is_empty(), "{skipped:?}");
}

/// What the daemon's scheduler keeps when it plans a repository's scheduled
/// run (`app::schedule`, its tests): the planned run.
#[given(
    regex = r#"^the next scheduled (check|prune) of the repository "([^"]+)" is planned in (\d+) days?$"#
)]
async fn planned(agent: &mut Agent, kind: String, repository: String, days: i64) {
    agent
        .status
        .schedules
        .plan_maintenance(&PlannedMaintenance {
            repository: repository_alias(&repository),
            kind: ScheduledMaintenance::parse(&kind).expect("a kind of scheduled run"),
            at: now() + days_or_hours(days, "days"),
        })
        .await
        .expect("the store keeps the planned run");
}

fn next(kind: ScheduledMaintenance, days: i64) -> NextMaintenance {
    NextMaintenance {
        kind,
        at: now() + days_or_hours(days, "days"),
    }
}

#[then(expr = "the repository {string} is next checked in {int} days, then pruned in {int} days")]
fn next_checked_then_pruned(agent: &mut Agent, repository: String, check: i64, prune: i64) {
    assert_eq!(
        agent.status.maintained_here(&repository).next_runs,
        [
            next(ScheduledMaintenance::Check, check),
            next(ScheduledMaintenance::Prune, prune),
        ]
    );
}

#[then(expr = "the repository {string} is next checked in {int} days, with no prune due")]
fn next_checked_only(agent: &mut Agent, repository: String, check: i64) {
    assert_eq!(
        agent.status.maintained_here(&repository).next_runs,
        [next(ScheduledMaintenance::Check, check)]
    );
}

/// When an operation that noticed an incomplete index ended: each step
/// names its end, so the end is what the rule compares a check's start to.
fn hours_ago(hours: i64) -> Timestamp {
    now() - SignedDuration::from_hours(hours)
}

/// The words rustic writes for data no index file lists, as the engine
/// passes them on.
const NOT_IN_INDEX: &str = "Tree ID `0a1b2c3d` not found in index";

#[given(
    regex = r#"^a backup of the plan "([^"]+)" (into another repository under its alias )?warned "([^"]+)" (\d+) hours ago$"#
)]
async fn backup_warned(agent: &mut Agent, plan: String, other: String, code: String, hours: i64) {
    let ended = hours_ago(hours);
    let started = ended - SignedDuration::from_mins(5);
    let world = &mut agent.status;
    let config = world
        .config
        .as_ref()
        .expect("the scenario configured its plans");
    let alias = config
        .plans()
        .iter()
        .find(|configured| configured.id == plan_id(&plan))
        .expect("the scenario's plan is configured")
        .repository
        .clone();
    let repository = if other.is_empty() {
        repository_id(alias.as_str())
    } else {
        repository_id("another repository")
    };
    let mut backup = Operation::queue(
        world.id_at(started),
        OperationKind::Backup,
        Trigger::Schedule,
        Target {
            plan: Some(plan_id(&plan)),
            repository: Some(repository),
        },
        started,
    )
    // As a backup made from its entry logs it (`Job::logged_alias`).
    .with_repository_alias(alias);
    backup.start(started).expect("a queued backup starts");
    backup
        .record_warning(Warning {
            kind: match code.as_str() {
                "repository-index-incomplete" => WarningKind::RepositoryIndexIncomplete,
                "repository-data-awaiting-recovery" => WarningKind::RepositoryDataAwaitingRecovery,
                other => panic!("the scenario names a warning this step doesn't make: {other}"),
            },
            item: None,
            during: "backup".to_owned(),
            detail: NOT_IN_INDEX.to_owned(),
        })
        .expect("a running backup warns");
    backup.succeed(ended).expect("a running backup succeeds");
    world.keep(&backup).await;
}

#[given(
    regex = r#"^a (restore|download|prune) of the repository "([^"]+)" failed with "([^"]+)" (\d+) hours ago$"#
)]
async fn failed_on_damage(
    agent: &mut Agent,
    kind: String,
    repository: String,
    code: String,
    hours: i64,
) {
    let ended = hours_ago(hours);
    let started = ended - SignedDuration::from_mins(5);
    let kind = match kind.as_str() {
        "restore" => OperationKind::Restore,
        "download" => OperationKind::Download,
        _ => OperationKind::Prune,
    };
    let detail = NOT_IN_INDEX.to_owned();
    let reason = match code.as_str() {
        "repository-index-incomplete" => FailureReason::IndexIncomplete { detail },
        "prune-refused-repository-damaged" => FailureReason::PruneRefusedDamaged { detail },
        "repository-data-awaiting-recovery" => FailureReason::DataAwaitingRecovery { detail },
        "prune-refused-pack-missing" => FailureReason::PruneRefusedPackMissing {
            what: PackFault::Missing,
            pack: "0a1b2c3d".to_owned(),
            detail: "Pack `0a1b2c3d` does not exist.".to_owned(),
        },
        other => panic!("the scenario names a failure this step doesn't make: {other}"),
    };
    let world = &mut agent.status;
    let mut run = world.maintenance(kind, Trigger::Manual, &repository, started);
    run.start(started).expect("a queued run starts");
    run.fail(reason, ended).expect("a running run fails");
    world.keep(&run).await;
}

/// A check of the repository that ended `hours` hours ago, 5 minutes after
/// it began, counting `missing` packs gone from storage or of another
/// size: it noticed them then.
#[given(
    regex = r#"^a check of the repository "([^"]+)" counted (\d+) packs? missing (\d+) hours ago$"#
)]
async fn check_counted_packs_missing(
    agent: &mut Agent,
    repository: String,
    missing: u64,
    hours: i64,
) {
    let ended = hours_ago(hours);
    let started = ended - SignedDuration::from_mins(5);
    let index = IndexFindings {
        incomplete: 0,
        awaiting_recovery: 0,
        trees_walked: true,
        packs_missing: Some(missing),
    };
    keep_check(&mut agent.status, &repository, started, ended, index).await;
}

/// A check of the repository that began `began` hours ago and ended an
/// hour later, as `outcome` says.
#[given(
    regex = r#"^a check of the repository "([^"]+)" began (\d+) hours ago and (walked every tree and found nothing no index file lists|walked every tree and found nothing no index file lists but counted \d+ packs? missing|found \d+ things? no index file lists|stopped walking the trees|found every pack|found every pack but stopped walking the trees|counted \d+ packs? missing|was recorded before packs were counted|failed|was canceled)$"#
)]
async fn check_began(agent: &mut Agent, repository: String, began: i64, outcome: String) {
    let started = hours_ago(began);
    let ended = started + SignedDuration::from_hours(1);
    let world = &mut agent.status;
    if matches!(outcome.as_str(), "failed" | "was canceled") {
        let mut check = world.maintenance(
            OperationKind::Check,
            Trigger::Schedule,
            &repository,
            started,
        );
        check.start(started).expect("a queued check starts");
        if outcome == "was canceled" {
            check.cancel(ended).expect("a running check is canceled");
        } else {
            check
                .fail(
                    FailureReason::EngineFailed {
                        detail: "the repository couldn't be reached".to_owned(),
                    },
                    ended,
                )
                .expect("a running check fails");
        }
        world.keep(&check).await;
        return;
    }
    // The number the outcome names, if it names one.
    let count = || {
        outcome
            .split(' ')
            .find_map(|word| word.parse::<u64>().ok())
            .expect("the outcome names a number")
    };
    let whole = IndexFindings {
        incomplete: 0,
        awaiting_recovery: 0,
        trees_walked: true,
        packs_missing: Some(0),
    };
    let index = match outcome.as_str() {
        "stopped walking the trees" => IndexFindings::default(),
        "found every pack but stopped walking the trees" => IndexFindings {
            trees_walked: false,
            ..whole
        },
        "was recorded before packs were counted" => IndexFindings {
            packs_missing: None,
            ..whole
        },
        counted if counted.contains("counted ") => IndexFindings {
            packs_missing: Some(count()),
            ..whole
        },
        found if found.ends_with("no index file lists") && found.starts_with("found ") => {
            IndexFindings {
                incomplete: count(),
                ..whole
            }
        }
        _ => whole,
    };
    keep_check(world, &repository, started, ended, index).await;
}

/// Keeps a check of `repository` that began at `started` and succeeded at
/// `ended`, finding `index`.
async fn keep_check(
    world: &mut StatusWorld,
    repository: &str,
    started: Timestamp,
    ended: Timestamp,
    index: IndexFindings,
) {
    let mut check = world.maintenance(OperationKind::Check, Trigger::Schedule, repository, started);
    check.start(started).expect("a queued check starts");
    check.succeed(ended).expect("a running check succeeds");
    let summary = CheckSummary {
        index,
        repository: repository_id(repository),
        errors: 0,
        warnings: 0,
        read: DataRead::Structure,
    };
    world
        .store
        .save(&check, Some(&EngineResult::Check(summary)))
        .await
        .expect("the log keeps the check");
}

#[then(
    regex = r#"^the summary says the repository "([^"]+)" needs attention because its index is incomplete, until (a check here|this machine maintains it and a check here) finds it whole$"#
)]
fn says_index_incomplete(agent: &mut Agent, repository: String, by: String) {
    let status = agent.status.status();
    let alias = repository_alias(&repository);
    let configured = agent
        .status
        .config
        .as_ref()
        .and_then(|config| config.repository(&alias))
        .and_then(|entry| entry.id.clone());
    assert_eq!(
        status.repository_attention,
        [RepositoryAttention {
            repository: alias,
            id: configured,
            condition: RepositoryCondition::IndexIncomplete,
            clears_here: by == "a check here",
        }]
    );
}

#[then(
    regex = r#"^the summary says the repository "([^"]+)" needs attention because packs are missing, until (a check here|this machine maintains it and a check here) finds them all$"#
)]
fn says_packs_missing(agent: &mut Agent, repository: String, by: String) {
    let status = agent.status.status();
    assert_eq!(
        status.repository_attention,
        [attention_of(
            agent,
            &repository,
            RepositoryCondition::PacksMissing,
            by == "a check here"
        )]
    );
}

#[then(
    expr = "the summary says the repository {string} needs attention because its index is incomplete and because packs are missing"
)]
fn says_index_incomplete_and_packs_missing(agent: &mut Agent, repository: String) {
    let status = agent.status.status();
    assert_eq!(
        status.repository_attention,
        [
            attention_of(
                agent,
                &repository,
                RepositoryCondition::IndexIncomplete,
                true
            ),
            attention_of(agent, &repository, RepositoryCondition::PacksMissing, true),
        ]
    );
}

#[then(expr = "the summary says no pack of {string} is missing")]
fn says_no_pack_missing(agent: &mut Agent, repository: String) {
    let status = agent.status.status();
    assert!(
        !status.repository_attention.iter().any(|attention| {
            attention.repository == repository_alias(&repository)
                && attention.condition == RepositoryCondition::PacksMissing
        }),
        "{:?}",
        status.repository_attention
    );
}

/// What a scheduled prune found of restic in the repository `name`, whose
/// look at it lasted from one time to another. `named`, when set, is the
/// alias the repository had then, or another repository that had `name`.
#[given(
    regex = r#"^a scheduled prune of the repository "([^"]+)"(, (?:then named|then another repository) "([^"]+)",)? (found restic writing|found restic quiet|couldn't look at restic's locks), looking from (\d+) to (\d+) minutes ago$"#
)]
async fn found_of_restic(
    agent: &mut Agent,
    name: String,
    differing: String,
    named: String,
    found: String,
    from: i64,
    to: i64,
) {
    let (id, alias) = match differing.as_str() {
        "" => (&name, &name),
        renamed if renamed.contains("then named") => (&name, &named),
        _ => (&named, &name),
    };
    let judgment = ResticJudgment {
        activity: match found.as_str() {
            "found restic writing" => ResticActivity::Active,
            "found restic quiet" => ResticActivity::Quiet,
            _ => ResticActivity::LocksUnchecked,
        },
        began: now() - SignedDuration::from_mins(from),
        ended: now() - SignedDuration::from_mins(to),
    };
    agent
        .status
        .schedules
        .record_restic_judgment(&repository_id(id), &repository_alias(alias), &judgment)
        .await
        .expect("the judgment is kept");
}

#[given(expr = "the maintenance of the repository {string} is now {string}")]
fn maintenance_is_now(agent: &mut Agent, name: String, maintenance: String) {
    let maintenance = match maintenance.as_str() {
        "local" => Maintenance::Local,
        "hub" => Maintenance::Hub,
        "none" => Maintenance::None,
        other => panic!("the scenario names a maintenance that isn't one: {other}"),
    };
    agent.status.change_repositories(|repositories| {
        repositories
            .get_mut(&repository_alias(&name))
            .expect("the repository is configured")
            .maintenance = maintenance;
    });
}

#[then(
    regex = r#"^the summary says the repository "([^"]+)" needs attention because restic is writing to it, (its scheduled prunes refused|its prunes running again but restic's locks unseen)$"#
)]
fn says_restic_writing(agent: &mut Agent, repository: String, how: String) {
    let condition = RepositoryCondition::ResticWriting(ResticWriting {
        locks_unseen: how.ends_with("unseen"),
    });
    assert_eq!(
        agent.status.status().repository_attention,
        [attention_of(agent, &repository, condition, true)]
    );
}

#[then(expr = "the summary says nothing of restic writing to the repository {string}")]
fn says_nothing_of_restic(agent: &mut Agent, repository: String) {
    let status = agent.status.status();
    assert!(
        !status.repository_attention.iter().any(|attention| {
            attention.repository == repository_alias(&repository)
                && matches!(attention.condition, RepositoryCondition::ResticWriting(_))
        }),
        "{:?}",
        status.repository_attention
    );
}

/// The repository `name` in `condition`, as the summary names it.
fn attention_of(
    agent: &Agent,
    name: &str,
    condition: RepositoryCondition,
    clears_here: bool,
) -> RepositoryAttention {
    let alias = repository_alias(name);
    let id = agent
        .status
        .config
        .as_ref()
        .and_then(|config| config.repository(&alias))
        .and_then(|entry| entry.id.clone());
    RepositoryAttention {
        repository: alias,
        id,
        condition,
        clears_here,
    }
}

#[then(expr = "the summary says the index of {string} is whole")]
fn says_index_whole(agent: &mut Agent, repository: String) {
    let status = agent.status.status();
    assert!(
        !status
            .repository_attention
            .iter()
            .any(|attention| attention.repository == repository_alias(&repository)),
        "{:?}",
        status.repository_attention
    );
}

#[given(expr = "the entry of the repository {string} records no repository ID")]
fn records_no_id(agent: &mut Agent, name: String) {
    agent.status.change_repositories(|repositories| {
        if let Some(entry) = repositories.get_mut(&repository_alias(&name)) {
            entry.id = None;
        }
    });
}
