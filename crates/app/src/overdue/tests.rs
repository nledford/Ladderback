//! What a look at the plans tells, keeps and reads (decision 252, point 7).
//! The scenarios in `features/notifications/overdue.feature` play the
//! episode out through the scheduler; these pin the telling, the marking,
//! their retries and what a look reads.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use async_trait::async_trait;
use domain::execution::{FailureReason, Operation, OperationKind, Target, Trigger};
use domain::fleet::RepositoryCondition;
use domain::notifications::{
    Channel, ChannelKind, ChannelName, EventKind, Notifications, Rule, RuleName,
};
use domain::planning::{
    AgentConfig, AgentSettings, CronExpression, Hooks, Maintenance, Plan, RepositoryConfig,
    RepositorySettings, Schedule, Source,
};
use domain::secrets::{KeyringEntry, SecretRef, SecretValue};
use domain::{
    OperationId, PlanId, RepositoryAlias, RepositoryId, SignedDuration, TimeZone, Timestamp, Uuid,
};

use super::{OverdueError, TellOverdue, backoff};
use crate::fakes::{
    FakeClock, FakeSecrets, InMemoryConfigStore, InMemoryOperationStore, InMemoryScheduleStore,
    RecordingNotifier,
};
use crate::notifications::Notify;
use crate::ports::{
    Clock, ConfigStore, EngineResult, HistoryPage, HistoryQuery, Noticed, NotifyError,
    OperationDetail, OperationStore, OverdueTold, Owing, PlannedRun, Recovered, RepositoryKey,
    ScheduleStore, Start, StoreError,
};
use crate::status::ReadStatus;

const OPS: &str = "https://ops.example/hook";
const PAGER: &str = "https://pager.example/hook";

fn at(text: &str) -> Timestamp {
    text.parse()
        .unwrap_or_else(|e| panic!("{text:?} is a time: {e:?}"))
}

fn plan_id(text: &str) -> PlanId {
    PlanId::parse(text).unwrap_or_else(|e| panic!("a plan ID: {e:?}"))
}

fn alias() -> RepositoryAlias {
    RepositoryAlias::parse("nas").unwrap_or_else(|e| panic!("an alias: {e:?}"))
}

fn op(n: u128) -> OperationId {
    OperationId::from_uuid(Uuid::from_u128(n))
}

/// A configuration with the plan `home` backed up daily at 03:00 UTC, each
/// of `unscheduled` with no schedule, and for each of `channels` a webhook
/// channel at that URL and a rule of the same name that sends
/// `backup.overdue` to it.
fn config(unscheduled: &[&str], channels: &[(&str, SecretRef)]) -> AgentConfig {
    let repository = RepositoryConfig {
        locations: Default::default(),
        settings: RepositorySettings {
            repository: "/home/demo/scratch/nas".to_owned(),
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
    };
    let plan = |name: &str| {
        Plan::new(
            plan_id(name),
            alias(),
            vec![Source::parse("/home/demo/home").unwrap_or_else(|e| panic!("a source: {e:?}"))],
        )
    };
    let mut plans = vec![Plan {
        schedule: Some(Schedule::new(
            CronExpression::parse("0 3 * * *").unwrap_or_else(|e| panic!("a cron: {e:?}")),
        )),
        ..plan("home")
    }];
    plans.extend(unscheduled.iter().map(|name| plan(name)));
    let name = |text: &str| ChannelName::parse(text).unwrap_or_else(|e| panic!("{e:?}"));
    let notifications = Notifications::new(
        channels
            .iter()
            .map(|(channel, url)| {
                let made = Channel::new(ChannelKind::Webhook, url.clone(), None)
                    .unwrap_or_else(|e| panic!("a channel: {e:?}"));
                (name(channel), made)
            })
            .collect(),
        channels
            .iter()
            .map(|(channel, _)| {
                let rule = Rule::new(
                    BTreeSet::from([EventKind::BackupOverdue]),
                    name(channel),
                    BTreeSet::new(),
                    None,
                )
                .unwrap_or_else(|e| panic!("a rule: {e:?}"));
                (
                    RuleName::parse(channel).unwrap_or_else(|e| panic!("{e:?}")),
                    rule,
                )
            })
            .collect(),
    )
    .unwrap_or_else(|e| panic!("valid notifications: {e:?}"));
    AgentConfig::new(
        AgentSettings::default(),
        Hooks::default(),
        BTreeMap::from([(alias(), repository)]),
        plans,
    )
    .and_then(|config| config.with_notifications(notifications))
    .unwrap_or_else(|e| panic!("a valid configuration: {e:?}"))
}

/// The channel `ops`, its URL [`OPS`] in a variable.
fn ops() -> (&'static str, SecretRef) {
    ("ops", SecretRef::Env("DEMO_OPS_URL".to_owned()))
}

/// The channel `pager`, its URL [`PAGER`] in a variable.
fn pager() -> (&'static str, SecretRef) {
    ("pager", SecretRef::Env("DEMO_PAGER_URL".to_owned()))
}

/// An operation log that counts the pages of history read from it, and
/// fails to read them when told to.
#[derive(Default)]
struct Counted {
    log: InMemoryOperationStore,
    lists: AtomicUsize,
    failing: AtomicBool,
}

#[async_trait]
impl OperationStore for Counted {
    async fn save(
        &self,
        operation: &Operation,
        result: Option<&EngineResult>,
    ) -> Result<(), StoreError> {
        self.log.save(operation, result).await
    }

    async fn try_start(&self, operation: &Operation) -> Result<Start, StoreError> {
        self.log.try_start(operation).await
    }

    async fn running_maintenance(
        &self,
        repository: Option<&RepositoryId>,
    ) -> Result<Option<OperationId>, StoreError> {
        self.log.running_maintenance(repository).await
    }

    async fn get(&self, id: OperationId) -> Result<Option<OperationDetail>, StoreError> {
        self.log.get(id).await
    }

    async fn list(&self, query: &HistoryQuery) -> Result<HistoryPage, StoreError> {
        self.lists.fetch_add(1, Ordering::SeqCst);
        if self.failing.load(Ordering::SeqCst) {
            return Err(StoreError::Unavailable {
                detail: "the operation log is failing".to_owned(),
            });
        }
        self.log.list(query).await
    }

    async fn ever_succeeded(&self, plan: &PlanId) -> Result<bool, StoreError> {
        self.log.ever_succeeded(plan).await
    }

    async fn noticed(
        &self,
        condition: RepositoryCondition,
        repository: RepositoryKey<'_>,
    ) -> Result<Option<Noticed>, StoreError> {
        self.log.noticed(condition, repository).await
    }

    async fn recover(
        &self,
        reason: &FailureReason,
        owing: &Owing<'_>,
    ) -> Result<Recovered, StoreError> {
        self.log.recover(reason, owing).await
    }
}

/// A look from 2027-01-10 12:00 UTC on, the plan `home` first scheduled on
/// 2027-01-01 and never backed up: overdue since 04:00 on 2027-01-01.
struct World {
    config: Arc<InMemoryConfigStore>,
    operations: Arc<Counted>,
    schedules: Arc<InMemoryScheduleStore>,
    notifier: Arc<RecordingNotifier>,
    secrets: Arc<FakeSecrets>,
    clock: Arc<FakeClock>,
}

impl World {
    async fn new(config: &AgentConfig) -> Self {
        let store = InMemoryConfigStore::new();
        store
            .save(config)
            .await
            .unwrap_or_else(|e| panic!("the configuration is kept: {e:?}"));
        let schedules = Arc::new(InMemoryScheduleStore::new());
        schedules
            .plan_run(&PlannedRun {
                plan: plan_id("home"),
                at: at("2027-01-11T03:00:00Z"),
                since: at("2027-01-01T00:00:00Z"),
            })
            .await
            .unwrap_or_else(|e| panic!("the run is planned: {e:?}"));
        let secrets = FakeSecrets::new();
        secrets.set_env("DEMO_OPS_URL", OPS);
        secrets.set_env("DEMO_PAGER_URL", PAGER);
        Self {
            config: Arc::new(store),
            operations: Arc::default(),
            schedules,
            notifier: Arc::new(RecordingNotifier::new()),
            secrets: Arc::new(secrets),
            clock: Arc::new(FakeClock::new(at("2027-01-10T12:00:00Z"))),
        }
    }

    /// What looks at the plans, as a daemon that just started has it.
    fn tell(&self) -> TellOverdue {
        let config = Arc::clone(&self.config) as Arc<dyn ConfigStore>;
        let clock = Arc::clone(&self.clock) as Arc<dyn Clock>;
        TellOverdue::new(
            ReadStatus::new(
                Arc::clone(&config),
                Arc::clone(&self.operations) as Arc<dyn OperationStore>,
                Arc::clone(&self.schedules) as Arc<dyn ScheduleStore>,
                Arc::clone(&clock),
                TimeZone::UTC,
                Arc::new(crate::fakes::FakeKeyringPlatform::new(
                    domain::secrets::KeyringReach::WhileLoggedIn,
                )),
            ),
            Arc::clone(&config),
            Arc::clone(&self.schedules) as Arc<dyn ScheduleStore>,
            Arc::new(Notify::new(
                config,
                Arc::clone(&self.operations) as Arc<dyn OperationStore>,
                Arc::clone(&self.secrets) as Arc<dyn crate::ports::SecretResolver>,
                Arc::clone(&self.notifier) as Arc<dyn crate::ports::Notifier>,
            )),
            clock,
        )
    }

    async fn told_before(&self, plan: &str, since: &str, against: Option<OperationId>) {
        self.schedules
            .keep_overdue_told(&OverdueTold {
                plan: plan_id(plan),
                at: at(since),
                against,
            })
            .await
            .unwrap_or_else(|e| panic!("the episode is kept: {e:?}"));
    }

    async fn kept(&self) -> Vec<OverdueTold> {
        self.schedules
            .overdue_told()
            .await
            .unwrap_or_else(|e| panic!("the store answers: {e:?}"))
    }

    /// The `backup.overdue` each channel was sent, in order: its URL and
    /// since when.
    fn sent(&self) -> Vec<(String, Timestamp)> {
        self.notifier
            .delivered()
            .into_iter()
            .filter(|sent| sent.event.kind == EventKind::BackupOverdue)
            .map(|sent| (sent.destination.url.expose().to_owned(), sent.event.at))
            .collect()
    }

    /// A backup of `home` that succeeded as the operation `id`, queued at
    /// `queued` and ended a minute later.
    async fn succeeded(&self, id: OperationId, queued: &str) {
        let queued = at(queued);
        let mut backup = Operation::queue(
            id,
            OperationKind::Backup,
            Trigger::Schedule,
            Target {
                plan: Some(plan_id("home")),
                repository: None,
            },
            queued,
        );
        let ended = queued + SignedDuration::from_mins(1);
        backup
            .start(queued)
            .and_then(|()| backup.succeed(ended))
            .unwrap_or_else(|e| panic!("the backup succeeds: {e:?}"));
        self.operations
            .save(&backup, None)
            .await
            .unwrap_or_else(|e| panic!("the log keeps it: {e:?}"));
    }

    /// A backup of `home` saved queued as the operation `id`, now; then,
    /// with `failed`, saved again failed a minute on.
    async fn backup(&self, id: OperationId, failed: bool) {
        let now = self.clock.now();
        let mut backup = Operation::queue(
            id,
            OperationKind::Backup,
            Trigger::Schedule,
            Target {
                plan: Some(plan_id("home")),
                repository: None,
            },
            now,
        );
        if failed {
            backup
                .start(now)
                .and_then(|()| {
                    backup.fail(
                        FailureReason::EngineFailed {
                            detail: "the source is unreadable".to_owned(),
                        },
                        now + SignedDuration::from_mins(1),
                    )
                })
                .unwrap_or_else(|e| panic!("the backup fails: {e:?}"));
        }
        self.operations
            .save(&backup, None)
            .await
            .unwrap_or_else(|e| panic!("the log keeps it: {e:?}"));
    }

    fn advance(&self, minutes: i64) {
        self.clock.advance(SignedDuration::from_mins(minutes));
    }

    fn lists(&self) -> usize {
        self.operations.lists.load(Ordering::SeqCst)
    }
}

fn kept(plan: &str, since: &str, against: Option<OperationId>) -> OverdueTold {
    OverdueTold {
        plan: plan_id(plan),
        at: at(since),
        against,
    }
}

/// Whether `errors` are only channels that didn't take it.
fn only_undelivered(errors: &[OverdueError], count: usize) -> bool {
    errors.len() == count
        && errors.iter().all(|error| {
            matches!(
                error,
                OverdueError::Told(crate::notifications::Report::Undelivered(_))
            )
        })
}

#[tokio::test]
async fn a_plan_overdue_is_told_then_kept_as_told() {
    let world = World::new(&config(&[], &[ops()])).await;
    let errors = world.tell().look(false).await;
    assert!(errors.is_empty(), "{errors:?}");
    assert_eq!(
        world.sent(),
        vec![(OPS.to_owned(), at("2027-01-01T04:00:00Z"))]
    );
    let repositories: Vec<_> = world
        .notifier
        .delivered()
        .into_iter()
        .map(|sent| sent.event.repository)
        .collect();
    assert_eq!(repositories, vec![Some(alias())], "the plan's repository");
    assert_eq!(
        world.kept().await,
        vec![kept("home", "2027-01-01T04:00:00Z", None)]
    );
    // The next look, as after a restart, tells nothing more.
    assert!(world.tell().look(false).await.is_empty());
    assert_eq!(world.sent().len(), 1);
}

#[tokio::test]
async fn an_episode_no_rule_sends_is_kept_as_told_at_once() {
    let world = World::new(&config(&[], &[])).await;
    assert!(world.tell().look(false).await.is_empty());
    assert_eq!(
        world.kept().await,
        vec![kept("home", "2027-01-01T04:00:00Z", None)]
    );
}

#[tokio::test]
async fn a_channel_that_didn_t_take_it_is_told_again_once_its_retry_is_due_and_only_it() {
    let world = World::new(&config(&[], &[ops(), pager()])).await;
    world.notifier.fail_at(OPS, NotifyError::Unreachable);
    let tell = world.tell();
    assert!(only_undelivered(&tell.look(false).await, 1));
    assert_eq!(world.kept().await, Vec::new(), "not every rule took it");
    // The first retry is due 5 minutes on, the next 10 minutes after it.
    world.advance(4);
    assert!(tell.look(true).await.is_empty(), "not due yet");
    world.advance(1);
    assert!(only_undelivered(&tell.look(false).await, 1));
    world.notifier.answer_at(OPS);
    world.advance(9);
    assert!(tell.look(true).await.is_empty(), "not due yet");
    assert_eq!(world.kept().await, Vec::new());
    world.advance(1);
    assert!(tell.look(false).await.is_empty());
    let since = at("2027-01-01T04:00:00Z");
    assert_eq!(
        world.sent(),
        vec![(PAGER.to_owned(), since), (OPS.to_owned(), since)],
        "the channel that took it isn't told again"
    );
    assert_eq!(
        world.kept().await,
        vec![kept("home", "2027-01-01T04:00:00Z", None)]
    );
}

#[tokio::test]
async fn a_channel_that_took_it_isn_t_told_again_after_a_backup_that_waited_and_failed() {
    let world = World::new(&config(&[], &[ops(), pager()])).await;
    world.notifier.fail_at(PAGER, NotifyError::Unreachable);
    let tell = world.tell();
    assert!(only_undelivered(&tell.look(false).await, 1));
    // A backup queued holds the plan off overdue, and fails.
    world.backup(op(1), false).await;
    world.advance(1);
    assert!(tell.look(true).await.is_empty());
    world.backup(op(1), true).await;
    world.advance(1);
    assert!(tell.look(true).await.is_empty(), "the retry isn't due yet");
    world.notifier.answer_at(PAGER);
    world.advance(3);
    assert!(tell.look(true).await.is_empty());
    let since = at("2027-01-01T04:00:00Z");
    assert_eq!(
        world.sent(),
        vec![(OPS.to_owned(), since), (PAGER.to_owned(), since)],
        "ops is told once, pager once it answers"
    );
    assert_eq!(
        world.kept().await,
        vec![kept("home", "2027-01-01T04:00:00Z", None)]
    );
}

#[tokio::test]
async fn a_plan_held_off_by_a_backup_that_ends_unannounced_is_told_at_the_next_look() {
    let world = World::new(&config(&[], &[ops()])).await;
    world.backup(op(1), false).await;
    let tell = world.tell();
    assert!(tell.look(false).await.is_empty());
    assert_eq!(world.sent(), Vec::new(), "held off by the queued backup");
    // It ends with no end sent to the scheduler, as a parked run the
    // configuration no longer runs does.
    world.backup(op(1), true).await;
    world.advance(1);
    assert!(tell.look(false).await.is_empty());
    assert_eq!(
        world.sent(),
        vec![(OPS.to_owned(), at("2027-01-01T04:00:00Z"))]
    );
}

#[tokio::test]
async fn a_channel_whose_url_is_in_a_locked_keyring_is_told_once_it_is_unlocked() {
    let entry = KeyringEntry::parse("ladderback-demo/ops").unwrap_or_else(|e| panic!("{e:?}"));
    let world = World::new(&config(&[], &[("ops", SecretRef::Keyring(entry.clone()))])).await;
    world.secrets.set_keyring_entry(&entry, OPS);
    world.secrets.lock_keyring_until(
        Arc::clone(&world.clock) as Arc<dyn Clock>,
        at("2027-01-10T12:03:00Z"),
    );
    let tell = world.tell();
    assert!(only_undelivered(&tell.look(false).await, 1));
    assert_eq!(world.kept().await, Vec::new());
    world.advance(5);
    assert!(tell.look(false).await.is_empty());
    assert_eq!(
        world.sent(),
        vec![(OPS.to_owned(), at("2027-01-01T04:00:00Z"))]
    );
    assert_eq!(world.kept().await.len(), 1);
}

#[tokio::test]
async fn a_tell_whose_mark_is_refused_isn_t_told_again_until_the_mark_is_kept() {
    let world = World::new(&config(&[], &[ops()])).await;
    world.schedules.refuse_planned_runs();
    let tell = world.tell();
    let errors = tell.look(false).await;
    assert!(
        matches!(errors.as_slice(), [OverdueError::Store(_)]),
        "the refused mark is reported: {errors:?}"
    );
    assert_eq!(world.sent().len(), 1);
    // The daemon holds it as told: a backup ending looks again, and tells
    // nothing.
    world.advance(1);
    assert!(tell.look(true).await.is_empty(), "the mark isn't due yet");
    world.schedules.accept_planned_runs();
    world.advance(4);
    assert!(tell.look(false).await.is_empty());
    assert_eq!(world.sent().len(), 1, "told once");
    assert_eq!(
        world.kept().await,
        vec![kept("home", "2027-01-01T04:00:00Z", None)]
    );
}

#[tokio::test]
async fn a_restart_between_telling_and_marking_tells_it_once_more() {
    let world = World::new(&config(&[], &[ops()])).await;
    world.schedules.refuse_planned_runs();
    assert_eq!(world.tell().look(false).await.len(), 1);
    // A crash before the mark was kept: the next start tells it again,
    // once, as decision 215 accepts.
    world.schedules.accept_planned_runs();
    assert!(world.tell().look(false).await.is_empty());
    assert_eq!(world.sent().len(), 2);
    assert!(world.tell().look(false).await.is_empty());
    assert_eq!(world.sent().len(), 2);
}

#[tokio::test]
async fn told_episodes_that_can_t_be_read_tell_nothing() {
    let world = World::new(&config(&[], &[ops()])).await;
    world.schedules.fail_overdue_told();
    let errors = world.tell().look(false).await;
    assert!(
        matches!(errors.as_slice(), [OverdueError::Store(_)]),
        "{errors:?}"
    );
    assert_eq!(world.sent(), Vec::new());
}

#[tokio::test]
async fn standings_that_can_t_be_read_tell_nothing() {
    let world = World::new(&config(&[], &[ops()])).await;
    world.operations.failing.store(true, Ordering::SeqCst);
    let errors = world.tell().look(false).await;
    assert!(
        matches!(errors.as_slice(), [OverdueError::Status(_)]),
        "{errors:?}"
    );
    assert_eq!(world.sent(), Vec::new());
}

#[tokio::test]
async fn a_failed_read_is_read_again_at_the_next_pass() {
    let world = World::new(&config(&[], &[ops()])).await;
    world.operations.failing.store(true, Ordering::SeqCst);
    let tell = world.tell();
    assert_eq!(tell.look(false).await.len(), 1);
    world.operations.failing.store(false, Ordering::SeqCst);
    assert!(tell.look(false).await.is_empty());
    assert_eq!(world.sent().len(), 1);
}

#[tokio::test]
async fn a_success_since_the_episode_told_forgets_it() {
    let world = World::new(&config(&[], &[ops()])).await;
    world
        .told_before("home", "2027-01-01T04:00:00Z", None)
        .await;
    world.succeeded(op(1), "2027-01-10T11:00:00Z").await;
    assert!(world.tell().look(false).await.is_empty());
    assert_eq!(world.kept().await, Vec::new());
    assert_eq!(world.sent(), Vec::new());
}

#[tokio::test]
async fn a_success_that_ended_before_an_instant_told_while_the_clock_ran_ahead_ends_it() {
    // Told while the clock ran a day ahead, against the success `1`; the
    // clock set right, the success `2` ends before the instant told.
    let world = World::new(&config(&[], &[ops()])).await;
    world.succeeded(op(1), "2027-01-01T02:00:00Z").await;
    world
        .told_before("home", "2027-01-11T04:00:00Z", Some(op(1)))
        .await;
    world.succeeded(op(2), "2027-01-10T11:00:00Z").await;
    assert!(world.tell().look(false).await.is_empty());
    assert_eq!(world.kept().await, Vec::new());
}

#[tokio::test]
async fn the_success_told_against_doesn_t_end_the_episode() {
    let world = World::new(&config(&[], &[ops()])).await;
    world.succeeded(op(1), "2027-01-02T02:00:00Z").await;
    world
        .told_before("home", "2027-01-03T04:00:00Z", Some(op(1)))
        .await;
    assert!(world.tell().look(false).await.is_empty());
    assert_eq!(
        world.kept().await,
        vec![kept("home", "2027-01-03T04:00:00Z", Some(op(1)))]
    );
    assert_eq!(world.sent(), Vec::new());
}

#[tokio::test]
async fn an_episode_is_told_against_the_plan_s_last_success() {
    let world = World::new(&config(&[], &[ops()])).await;
    world.succeeded(op(1), "2027-01-02T02:00:00Z").await;
    assert!(world.tell().look(false).await.is_empty());
    assert_eq!(
        world.kept().await,
        vec![kept("home", "2027-01-02T04:00:00Z", Some(op(1)))]
    );
}

#[tokio::test]
async fn an_episode_of_a_plan_gone_or_unscheduled_is_forgotten() {
    let world = World::new(&config(&["docs"], &[ops()])).await;
    world
        .told_before("home", "2027-01-01T04:00:00Z", None)
        .await;
    world
        .told_before("docs", "2027-01-02T04:00:00Z", None)
        .await;
    world
        .told_before("gone", "2027-01-03T04:00:00Z", None)
        .await;
    assert!(world.tell().look(false).await.is_empty());
    assert_eq!(
        world.kept().await,
        vec![kept("home", "2027-01-01T04:00:00Z", None)]
    );
    assert_eq!(world.sent(), Vec::new());
}

#[tokio::test]
async fn an_end_that_can_t_be_kept_is_reported_and_the_episode_stays() {
    let world = World::new(&config(&[], &[ops()])).await;
    world
        .told_before("home", "2027-01-01T04:00:00Z", None)
        .await;
    world
        .told_before("gone", "2027-01-03T04:00:00Z", None)
        .await;
    world.succeeded(op(1), "2027-01-10T11:00:00Z").await;
    world.schedules.refuse_planned_runs();
    let tell = world.tell();
    assert_eq!(tell.look(false).await.len(), 2, "each refusal is reported");
    assert_eq!(world.kept().await.len(), 2);
    assert_eq!(world.sent(), Vec::new());
    // Refused, the end is tried again at the next pass.
    world.schedules.accept_planned_runs();
    assert!(tell.look(false).await.is_empty());
    assert_eq!(world.kept().await, Vec::new());
}

#[tokio::test]
async fn a_look_with_nothing_changed_reads_no_history() {
    let world = World::new(&config(&[], &[ops()])).await;
    // On time: its last success makes it overdue at 04:00 on 2027-01-11.
    world.succeeded(op(1), "2027-01-10T03:00:00Z").await;
    let tell = world.tell();
    assert!(tell.look(false).await.is_empty());
    let read = world.lists();
    assert!(read > 0, "the first look reads the history");
    world.advance(60);
    assert!(tell.look(false).await.is_empty());
    assert_eq!(world.lists(), read, "nothing changed: no history read");
    assert!(tell.look(true).await.is_empty());
    let after_an_end = world.lists();
    assert!(after_an_end > read, "a backup that ended is read");
    world
        .config
        .save(&config(&["docs"], &[ops()]))
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert!(tell.look(false).await.is_empty());
    let after_a_change = world.lists();
    assert!(
        after_a_change > after_an_end,
        "a changed configuration is read"
    );
    // Up to the minute before the plan turns overdue, nothing is read.
    world
        .clock
        .advance(at("2027-01-11T03:59:00Z").duration_since(world.clock.now()));
    assert!(tell.look(false).await.is_empty());
    assert_eq!(world.lists(), after_a_change);
    assert_eq!(world.sent(), Vec::new());
    world.advance(1);
    assert!(tell.look(false).await.is_empty());
    assert!(
        world.lists() > after_a_change,
        "the instant it turns overdue"
    );
    assert_eq!(
        world.sent(),
        vec![(OPS.to_owned(), at("2027-01-11T04:00:00Z"))]
    );
}

#[test]
fn a_retry_waits_5_minutes_then_twice_as_long_each_time_up_to_6_hours() {
    let minutes = |tries| backoff(tries).as_mins();
    assert_eq!(
        (0..9).map(minutes).collect::<Vec<_>>(),
        vec![5, 10, 20, 40, 80, 160, 320, 360, 360]
    );
    assert_eq!(minutes(u32::MAX), 360);
}
