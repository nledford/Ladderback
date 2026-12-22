//! Steps for `features/fleet/plans_and_progress.feature`: an approved
//! agent tells its hub its plans each time it connects and when they
//! change, and the progress of the operation it runs, each time it
//! connects and when it moves, at most every 5 seconds, and the hub's
//! dashboard reads them (technical design §7.2). One sync, kept for the
//! scenario, remembers what it told the hub, as the daemon's does; the
//! agent's clock is a fake the steps move. And for
//! `features/fleet/coverage_on_the_hub.feature`: whether the hub, on its
//! own clock, says the agent is covered (decision 198). And for
//! `features/fleet/repository_conditions_on_the_hub.feature`: the
//! repositories' conditions the agent's plans relay (#2235).

use std::sync::Arc;

use api::sync::{AgentFrame, PlanPayload};
use api::{OperationStep, ProgressUnit, UiEvent};
use app::fakes::{
    FakeClock, InMemoryConfigStore, InMemoryOperationStore, InMemoryOutbox, InMemoryScheduleStore,
    LoopbackHubConnector,
};
use app::ports::{
    AgentRegistry as _, CheckSummary, Clock, ConfigStore, EngineResult, IndexFindings,
    OperationStore, PlannedRun, ReportInbox as _, ScheduleStore,
};
use app::status::ReadStatus;
use app::sync::{LiveProgress, ReadPlans, RecordReports, SyncWithHub, Synced};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use cucumber::{given, then, when};
use domain::execution::skipped::{ScheduledRun, SkipReason, SkippedRun};
use domain::execution::{FailureReason, Operation, OperationKind, PackFault, Target, Trigger};
use domain::fleet::{
    AgentStatus, Attention, Coverage, EpochSeconds, LastGoodBackup, LastRunOutcome, OutboxEpoch,
    PlanCadence, PlansReport, ReportedOutcome, ReportedPlan, ReportedProgress, ReportedSkips,
    RepositoryAttention, RepositoryCondition,
};
use domain::planning::{
    CronExpression, DataRead, Interval, Maintenance, Plan, Schedule, ScheduledMaintenance,
    ScheduledPrune,
};
use domain::repository_activity::{ResticActivity, ResticJudgment, ResticWriting};
use domain::{
    OperationId, PlanId, RepositoryAlias, RepositoryId, SignedDuration, TimeZone, Timestamp, Uuid,
};

use super::Agent;
use crate::scheduler_steps::config_with_plans;

/// The agent's side: its configuration, log, planned runs, progress and
/// outbox, the one sync that tells the hub, and its backup.
#[derive(Default)]
pub(super) struct LiveWorld {
    side: Option<Side>,
}

struct Side {
    config: Arc<InMemoryConfigStore>,
    operations: Arc<InMemoryOperationStore>,
    schedules: Arc<InMemoryScheduleStore>,
    progress: Arc<LiveProgress>,
    outbox: Arc<InMemoryOutbox>,
    record: RecordReports,
    clock: Arc<FakeClock>,
    connector: Arc<LoopbackHubConnector>,
    sync: Option<SyncWithHub>,
    backup: Option<OperationId>,
    made: u128,
}

fn side(agent: &mut Agent) -> &mut Side {
    let world = &mut agent.pairing;
    if world.live.side.is_none() {
        let connector = world.connector_to(world.hub());
        let outbox = Arc::new(InMemoryOutbox::new(OutboxEpoch::from_uuid(
            Uuid::from_u128(0xe1),
        )));
        world.live.side = Some(Side {
            config: Arc::new(InMemoryConfigStore::new()),
            operations: Arc::new(InMemoryOperationStore::new()),
            schedules: Arc::new(InMemoryScheduleStore::new()),
            progress: Arc::new(LiveProgress::new()),
            record: RecordReports::new(outbox.clone()),
            outbox,
            clock: Arc::new(FakeClock::new(
                Timestamp::from_second(1_800_000_000).unwrap(),
            )),
            connector,
            sync: None,
            backup: None,
            made: 0,
        });
    }
    world.live.side.as_mut().expect("the agent's side")
}

fn plan_id(name: &str) -> PlanId {
    PlanId::parse(name).expect("the scenario's plan ID is valid")
}

fn repository_id(alias: &str) -> RepositoryId {
    let folded = alias.bytes().fold(0x5748_u128, |acc, byte| {
        acc.wrapping_mul(257).wrapping_add(u128::from(byte))
    });
    RepositoryId::parse(&format!("{folded:064x}")).expect("64 hex digits are a repository ID")
}

fn hour() -> SignedDuration {
    SignedDuration::from_hours(1)
}

impl Side {
    /// The agent's status summary, read from its side.
    fn read_status(&self) -> ReadStatus {
        ReadStatus::new(
            self.config.clone(),
            self.operations.clone(),
            self.schedules.clone(),
            self.clock.clone(),
            TimeZone::UTC,
            Arc::new(app::fakes::FakeKeyringPlatform::new(
                domain::secrets::KeyringReach::WhileLoggedIn,
            )),
        )
    }

    /// One sync session, by the sync the scenario keeps.
    async fn sync(&mut self, agent: &super::Machine) {
        if self.sync.is_none() {
            let status = self.read_status();
            self.sync = Some(
                SyncWithHub::new(
                    agent.connecting(self.connector.clone()),
                    self.outbox.clone(),
                    self.clock.clone(),
                    agent.agent_id,
                    agent.hostname.clone(),
                    agent.zone.clone(),
                )
                .with_plans(ReadPlans::new(status))
                .with_progress(self.progress.clone()),
            );
        }
        let outcome = self.sync.as_ref().expect("the sync").sync_once().await;
        assert!(
            matches!(outcome, Ok(Synced::Replayed { .. })),
            "{outcome:?}"
        );
    }

    /// The plans snapshots the hub was sent.
    fn plans_sent(&self) -> usize {
        self.connector
            .sent()
            .iter()
            .filter(|text| {
                matches!(
                    AgentFrame::from_text(text),
                    Ok(AgentFrame::Signed { kind, .. }) if kind == "PlansSnapshot"
                )
            })
            .count()
    }

    /// The payload of the last plans snapshot the hub was sent, as JSON.
    fn last_plans_payload(&self) -> Vec<u8> {
        let payload = self
            .connector
            .sent()
            .iter()
            .filter_map(|text| match AgentFrame::from_text(text) {
                Ok(AgentFrame::Signed { kind, payload, .. }) if kind == "PlansSnapshot" => {
                    Some(payload)
                }
                _ => None,
            })
            .next_back()
            .expect("the hub was sent a plans snapshot");
        URL_SAFE_NO_PAD
            .decode(payload)
            .expect("a signed message's payload is base64")
    }

    /// The agent's event `event`, heard as the daemon hears it: kept in its
    /// outbox when it is a report, and as the progress when it is one.
    async fn hear(&self, event: &UiEvent) {
        self.record.record(event).await.expect("recorded");
        self.progress.hear(event);
    }

    fn next_id(&mut self) -> OperationId {
        self.made += 1;
        OperationId::from_uuid(Uuid::from_u128((0x0190_u128 << 112) | self.made))
    }
}

/// The machine the hub shows of the first agent.
async fn shown(agent: &Agent) -> app::pairing::Machine {
    let first = agent.pairing.first.as_ref().expect("the first agent");
    agent
        .pairing
        .hub()
        .pairing
        .machines()
        .await
        .expect("the hub's machines")
        .into_iter()
        .find(|machine| machine.record.agent_id == first.agent_id)
        .expect("the hub shows the agent")
}

async fn shown_plan(agent: &Agent, name: &str) -> ReportedPlan {
    let plans: PlansReport = shown(agent).await.plans.expect("the hub shows plans");
    plans
        .plans()
        .iter()
        .find(|plan| plan.plan == plan_id(name))
        .cloned()
        .expect("the hub shows the plan")
}

#[given(expr = "the agent has the plans {string} and {string}")]
async fn has_plans(agent: &mut Agent, first: String, second: String) {
    let config = config_with_plans(&[(&first, "nas"), (&second, "nas")], repository_id);
    side(agent)
        .config
        .save(&config)
        .await
        .expect("the configuration is kept");
}

/// `more` plans after those the agent has, each backing up to "nas".
#[given(expr = "the agent has {int} more plans")]
async fn has_more_plans(agent: &mut Agent, more: usize) {
    let side = side(agent);
    let config = side.config.load().await.expect("the configuration");
    let mut names: Vec<String> = config
        .plans()
        .iter()
        .map(|plan| plan.id.as_str().to_owned())
        .collect();
    names.extend((1..=more).map(|n| format!("more-{n:02}")));
    let plans: Vec<(&str, &str)> = names.iter().map(|name| (name.as_str(), "nas")).collect();
    side.config
        .save(&config_with_plans(&plans, repository_id))
        .await
        .expect("the configuration is kept");
}

#[given(expr = "the plan {string} last backed up successfully and runs next in an hour")]
#[when(expr = "the plan {string} last backed up successfully and runs next in an hour")]
async fn backed_up(agent: &mut Agent, plan: String) {
    let side = side(agent);
    let now = side.clock.now();
    let id = side.next_id();
    let mut backup = Operation::queue(
        id,
        OperationKind::Backup,
        Trigger::Schedule,
        Target {
            plan: Some(plan_id(&plan)),
            repository: None,
        },
        now - SignedDuration::from_mins(2),
    );
    backup
        .start(now - SignedDuration::from_mins(2))
        .expect("a queued backup starts");
    backup
        .succeed(now - SignedDuration::from_mins(1))
        .expect("a running backup succeeds");
    side.operations
        .save(&backup, None)
        .await
        .expect("the log keeps the backup");
    side.schedules
        .plan_run(&PlannedRun {
            plan: plan_id(&plan),
            at: now + hour(),
            since: now - hour(),
        })
        .await
        .expect("the run is planned");
}

/// The plan runs every hour, never backed up, and the scheduler first
/// scheduled it `hours` ago.
#[given(expr = "the plan {string} runs every hour, first scheduled {int} hours ago")]
async fn runs_hourly(agent: &mut Agent, plan: String, hours: i64) {
    let side = side(agent);
    let now = side.clock.now();
    let config = side.config.load().await.expect("the configuration");
    let hourly = Schedule::new(Interval::new(hour()).expect("an interval"));
    let plans = config
        .plans()
        .iter()
        .cloned()
        .map(|listed| {
            if listed.id == plan_id(&plan) {
                Plan {
                    schedule: Some(hourly.clone()),
                    ..listed
                }
            } else {
                listed
            }
        })
        .collect();
    let config = config
        .replacing(
            config.agent().clone(),
            config.hooks().clone(),
            config.repositories().clone(),
            plans,
        )
        .expect("the configuration holds");
    side.config
        .save(&config)
        .await
        .expect("the configuration is kept");
    side.schedules
        .plan_run(&PlannedRun {
            plan: plan_id(&plan),
            at: now + SignedDuration::from_mins(30),
            since: now - SignedDuration::from_hours(hours),
        })
        .await
        .expect("the run is planned");
}

#[when(expr = "the plan {string} runs again")]
async fn runs_again(agent: &mut Agent, plan: String) {
    let side = side(agent);
    let now = side.clock.now();
    let id = side.next_id();
    let mut backup = Operation::queue(
        id,
        OperationKind::Backup,
        Trigger::Schedule,
        Target {
            plan: Some(plan_id(&plan)),
            repository: None,
        },
        now,
    );
    backup.start(now).expect("a queued backup starts");
    side.operations
        .save(&backup, None)
        .await
        .expect("the log keeps the backup");
}

fn alias(name: &str) -> RepositoryAlias {
    RepositoryAlias::parse(name).expect("the scenario's alias is valid")
}

/// The repository `name` the agent's plans back up to, maintained by the
/// agent and pruned every day at 03:00.
#[given(expr = "the agent maintains its repository {string}, pruned on a schedule")]
async fn maintains(agent: &mut Agent, name: String) {
    let side = side(agent);
    let config = side.config.load().await.expect("the configuration");
    let mut repositories = config.repositories().clone();
    let repository = repositories
        .get_mut(&alias(&name))
        .expect("the agent's plans back up to the repository");
    repository.maintenance = Maintenance::Local;
    repository.schedules.prune = Some(ScheduledPrune {
        schedule: Schedule::new(CronExpression::parse("0 3 * * *").expect("a cron expression")),
        keep_delete: app::maintenance::default_keep_delete(),
    });
    let config = config
        .replacing(
            config.agent().clone(),
            config.hooks().clone(),
            repositories,
            config.plans().to_vec(),
        )
        .expect("the configuration holds");
    side.config
        .save(&config)
        .await
        .expect("the configuration is kept");
}

/// `count` of the repository's scheduled prunes skipped, a day apart, the
/// newest an hour ago, each as backups to it were running.
#[given(
    regex = r#"^the agent skipped the last (\d+) scheduled prunes of "([^"]+)", the last as backups to it were running$"#
)]
async fn skipped_prunes(agent: &mut Agent, count: i64, name: String) {
    let side = side(agent);
    let newest = side.clock.now() - hour();
    for days_ago in (0..count).rev() {
        let skipped_at = newest - SignedDuration::from_hours(24 * days_ago);
        side.schedules
            .record_skipped(&SkippedRun {
                run: ScheduledRun::Maintenance {
                    repository: alias(&name),
                    kind: ScheduledMaintenance::Prune,
                },
                due: skipped_at - SignedDuration::from_mins(1),
                skipped_at,
                reason: SkipReason::HeldByBackups,
            })
            .await
            .expect("the skipped run is kept");
    }
}

/// A prune of the repository `name`, queued a minute from now and run to
/// its end.
#[when(expr = "the agent prunes {string}")]
async fn prunes(agent: &mut Agent, name: String) {
    let side = side(agent);
    side.clock.advance(SignedDuration::from_mins(1));
    let now = side.clock.now();
    let id = side.next_id();
    let mut prune = Operation::queue(
        id,
        OperationKind::Prune,
        Trigger::Manual,
        Target {
            plan: None,
            repository: Some(repository_id(&name)),
        },
        now,
    )
    .with_repository_alias(alias(&name));
    prune.start(now).expect("a queued prune starts");
    prune
        .succeed(now + SignedDuration::from_secs(30))
        .expect("a running prune succeeds");
    side.operations
        .save(&prune, None)
        .await
        .expect("the log keeps the prune");
    side.clock.advance(SignedDuration::from_mins(1));
}

#[given("the agent's sync with its hub ran")]
#[when("the agent's sync with its hub runs")]
#[when("the agent reconnects to its hub")]
async fn sync_runs(agent: &mut Agent) {
    let machine = agent.pairing.first.take().expect("the first agent");
    side(agent).sync(&machine).await;
    agent.pairing.first = Some(machine);
}

#[given("the agent started a backup")]
async fn started(agent: &mut Agent) {
    let side = side(agent);
    let id = side.next_id();
    side.backup = Some(id);
    let event = UiEvent::OperationStarted {
        operation: id.as_uuid().to_string(),
        repository: Some("nas".to_owned()),
        started_at: side.clock.now().to_string(),
    };
    side.hear(&event).await;
}

#[given(regex = r"^the backup has backed up (\d+) of (\d+) bytes$")]
async fn progressed(agent: &mut Agent, current: u64, total: u64) {
    let side = side(agent);
    let operation = side.backup.expect("a backup").as_uuid().to_string();
    let event = UiEvent::OperationProgress {
        operation,
        step: Some(OperationStep::BackingUp),
        unit: ProgressUnit::Bytes,
        current,
        total: Some(total),
        at: Some(side.clock.now().to_string()),
    };
    side.hear(&event).await;
}

#[when(
    regex = r"^the agent's clock moves on (\d+) seconds and the backup has backed up (\d+) of (\d+) bytes$"
)]
async fn later_progressed(agent: &mut Agent, seconds: i64, current: u64, total: u64) {
    seconds_pass(agent, seconds).await;
    progressed(agent, current, total).await;
}

#[given("the hub misses the agent's next progress, lost with its connection")]
async fn progress_lost(agent: &mut Agent) {
    side(agent).connector.lose_progresses(1);
}

#[when(regex = r"^the agent's clock moves on (\d+) seconds$")]
async fn seconds_pass(agent: &mut Agent, seconds: i64) {
    side(agent)
        .clock
        .advance(SignedDuration::from_secs(seconds));
}

#[when("the backup ends")]
async fn ends(agent: &mut Agent) {
    let side = side(agent);
    let event = UiEvent::OperationSucceeded {
        operation: side.backup.expect("a backup").as_uuid().to_string(),
        finished_at: side.clock.now().to_string(),
        warnings: Vec::new(),
    };
    side.hear(&event).await;
}

#[when("the backup is canceled")]
async fn canceled(agent: &mut Agent) {
    let side = side(agent);
    let event = UiEvent::OperationCanceled {
        operation: side.backup.expect("a backup").as_uuid().to_string(),
        finished_at: side.clock.now().to_string(),
        warnings: Vec::new(),
    };
    side.hear(&event).await;
}

#[then(expr = "the hub shows the agent's plans {string} and {string}, in that order")]
async fn shows_plans(agent: &mut Agent, first: String, second: String) {
    let plans = shown(agent).await.plans.expect("the hub shows plans");
    let names: Vec<_> = plans.plans().iter().map(|plan| plan.plan.clone()).collect();
    assert_eq!(names, [plan_id(&first), plan_id(&second)]);
    assert_eq!(plans.left_out(), 0);
}

#[then(
    expr = "the hub shows the agent's first {int} plans, in its configuration's order, and that it left out {int}"
)]
async fn shows_first_plans(agent: &mut Agent, count: usize, left_out: u64) {
    let config = side(agent).config.load().await.expect("the configuration");
    let first: Vec<_> = config
        .plans()
        .iter()
        .take(count)
        .map(|plan| plan.id.clone())
        .collect();
    let plans = shown(agent).await.plans.expect("the hub shows plans");
    let names: Vec<_> = plans.plans().iter().map(|plan| plan.plan.clone()).collect();
    assert_eq!(names, first);
    assert_eq!(plans.left_out(), left_out);
}

#[then(expr = "the hub shows the plan {string} last succeeded and runs next in an hour")]
async fn shows_succeeded(agent: &mut Agent, plan: String) {
    let now = side(agent).clock.now();
    let shown = shown_plan(agent, &plan).await;
    let last = shown.last.expect("a last run");
    assert_eq!(last.outcome, LastRunOutcome::Succeeded);
    assert_eq!(
        last.at,
        EpochSeconds::from_timestamp(now - SignedDuration::from_mins(1)).unwrap()
    );
    assert_eq!(shown.next_run, EpochSeconds::from_timestamp(now + hour()));
}

#[then(expr = "the hub shows the plan {string} never ran and has no next run")]
async fn shows_never_ran(agent: &mut Agent, plan: String) {
    let shown = shown_plan(agent, &plan).await;
    assert_eq!(
        (shown.last, shown.last_success, shown.next_run),
        (None, None, None)
    );
}

#[then(expr = "the hub reads the plan {string} as overdue since an hour ago")]
async fn reads_overdue(agent: &mut Agent, plan: String) {
    let since = side(agent).clock.now() - hour();
    let shown = shown_plan(agent, &plan).await;
    assert_eq!(
        PlanCadence::reported(&shown),
        PlanCadence::Scheduled {
            overdue_at: Some(since)
        }
    );
}

#[then(expr = "the hub reads the plan {string} as unscheduled")]
async fn reads_unscheduled(agent: &mut Agent, plan: String) {
    let shown = shown_plan(agent, &plan).await;
    assert_eq!(PlanCadence::reported(&shown), PlanCadence::Unscheduled);
}

#[then(expr = "the hub shows the plan {string} running")]
async fn shows_running(agent: &mut Agent, plan: String) {
    let now = side(agent).clock.now();
    let last = shown_plan(agent, &plan).await.last.expect("a last run");
    assert_eq!(last.outcome, LastRunOutcome::Running);
    assert_eq!(last.at, EpochSeconds::from_timestamp(now).unwrap());
}

#[then(expr = "the hub shows the plan {string} last backed up successfully a minute ago")]
async fn shows_last_success(agent: &mut Agent, plan: String) {
    let now = side(agent).clock.now();
    assert_eq!(
        shown_plan(agent, &plan).await.last_success,
        EpochSeconds::from_timestamp(now - SignedDuration::from_mins(1))
    );
}

#[then("the hub was sent the agent's plans twice")]
async fn plans_sent(agent: &mut Agent) {
    assert_eq!(side(agent).plans_sent(), 2);
}

#[then(regex = r"^the hub shows the agent's backup at (\d+) of (\d+) bytes$")]
async fn shows_progress(agent: &mut Agent, current: u64, total: u64) {
    let backup = side(agent).backup.expect("a backup");
    let progress: Option<ReportedProgress> = shown(agent).await.progress;
    let progress = progress.expect("the hub shows a progress");
    assert_eq!(progress.op_id, backup);
    assert_eq!((progress.current, progress.total), (current, Some(total)));
    assert_eq!(progress.unit.as_str(), "bytes");
    assert_eq!(
        progress
            .step
            .map(|step| step.as_str().to_owned())
            .as_deref(),
        Some("backing-up")
    );
}

#[then("the hub shows no progress of the agent")]
async fn shows_no_progress(agent: &mut Agent) {
    assert_eq!(shown(agent).await.progress, None);
}

#[then("the hub shows the agent's backup was canceled")]
async fn shows_canceled(agent: &mut Agent) {
    let backup = side(agent).backup.expect("a backup");
    let operations = shown(agent).await.operations;
    let shown = operations
        .iter()
        .find(|operation| operation.op_id == backup)
        .expect("the hub shows the backup");
    assert_eq!(shown.outcome, ReportedOutcome::Canceled);
}

#[then(
    expr = "the hub shows the agent's repository {string} needing attention: its scheduled prunes were skipped in a row, the last as backups to it were running"
)]
async fn shows_skipped(agent: &mut Agent, name: String) {
    let newest = side(agent).clock.now() - hour();
    let plans = shown(agent).await.plans.expect("the hub shows plans");
    assert_eq!(
        plans.skipped(),
        [ReportedSkips {
            repository: alias(&name),
            kind: ScheduledMaintenance::Prune,
            reason: SkipReason::HeldByBackups,
            skipped_at: EpochSeconds::from_timestamp(newest).expect("after 1970"),
        }]
    );
}

#[then("the hub shows no repository of the agent needing attention")]
async fn shows_no_skips(agent: &mut Agent) {
    let plans = shown(agent).await.plans.expect("the hub shows plans");
    assert_eq!(plans.skipped(), []);
}

/// The snapshot's payload holds the keys a release before this one wrote,
/// and no other.
#[then("the agent's snapshot of its plans holds only what a release before this one sent")]
async fn snapshot_as_before(agent: &mut Agent) {
    let payload: serde_json::Value = serde_json::from_slice(&side(agent).last_plans_payload())
        .expect("the snapshot's payload is JSON");
    let mut keys: Vec<&str> = payload
        .as_object()
        .expect("the snapshot's payload is an object")
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    assert_eq!(keys, ["left_out", "plans"]);
}

/// A hub before this release reads a snapshot into these fields, past any
/// other.
#[derive(serde::Deserialize)]
struct PlansBeforeSkips {
    plans: Vec<PlanPayload>,
    left_out: u64,
}

#[then(
    expr = "a hub before this release reads the agent's plans {string} and {string} from its snapshot"
)]
async fn older_hub_reads(agent: &mut Agent, first: String, second: String) {
    let side = side(agent);
    let payload = side.last_plans_payload();
    let text = String::from_utf8(payload.clone()).expect("the payload is text");
    assert!(
        text.contains("\"skipped\""),
        "the snapshot tells the skips: {text}"
    );
    let read: PlansBeforeSkips =
        serde_json::from_slice(&payload).expect("an older hub reads the snapshot");
    let names: Vec<_> = read.plans.iter().map(|plan| plan.plan.as_str()).collect();
    assert_eq!(names, [first.as_str(), second.as_str()]);
    assert_eq!(read.left_out, 0);
}

/// A plan as a hub before this release reads it, past any other field.
#[derive(serde::Deserialize)]
struct PlanBeforeOverdue {
    plan: String,
    next: Option<u64>,
}

#[derive(serde::Deserialize)]
struct PlansBeforeOverdue {
    plans: Vec<PlanBeforeOverdue>,
}

#[then(
    expr = "a hub before this release reads the agent's plans {string} and {string} past when they become overdue"
)]
async fn older_hub_reads_past_overdue(agent: &mut Agent, first: String, second: String) {
    let now = side(agent).clock.now();
    let payload = side(agent).last_plans_payload();
    let text = String::from_utf8(payload.clone()).expect("the payload is text");
    assert!(
        text.contains("\"overdue\""),
        "the snapshot tells when a plan becomes overdue: {text}"
    );
    let read: PlansBeforeOverdue =
        serde_json::from_slice(&payload).expect("an older hub reads the snapshot");
    let names: Vec<_> = read.plans.iter().map(|plan| plan.plan.as_str()).collect();
    assert_eq!(names, [first.as_str(), second.as_str()]);
    let next = EpochSeconds::from_timestamp(now + SignedDuration::from_mins(30))
        .map(EpochSeconds::seconds);
    assert_eq!(read.plans.first().and_then(|plan| plan.next), next);
}

/// What the hub says of the first agent: whether it is covered.
async fn coverage_shown(agent: &Agent) -> Coverage {
    shown(agent).await.coverage
}

/// When the hub reads the plan as becoming overdue, from its snapshot.
async fn overdue_at(agent: &Agent, plan: &str) -> Timestamp {
    match PlanCadence::reported(&shown_plan(agent, plan).await) {
        PlanCadence::Scheduled {
            overdue_at: Some(at),
        } => at,
        other => panic!("the hub reads the plan {plan} as {other:?}"),
    }
}

#[then("the hub says the agent needs no attention")]
async fn says_no_attention(agent: &mut Agent) {
    assert_eq!(coverage_shown(agent).await.attention, None);
}

#[then(expr = "the hub says the agent needs attention because the plan {string} has no backup yet")]
async fn says_no_backup_yet(agent: &mut Agent, plan: String) {
    assert_eq!(
        coverage_shown(agent).await.attention,
        Some(Attention::NoBackupYet {
            plan: plan_id(&plan),
            scheduled: true,
        })
    );
}

#[then(
    expr = "the hub says the agent needs attention because the plan {string} is overdue since its last good backup"
)]
async fn says_overdue(agent: &mut Agent, plan: String) {
    let last_success = shown_plan(agent, &plan)
        .await
        .last_success
        .and_then(EpochSeconds::timestamp)
        .expect("the hub shows the plan's last good backup");
    assert_eq!(
        coverage_shown(agent).await.attention,
        Some(Attention::Overdue {
            plan: plan_id(&plan),
            last_success,
            scheduled: true,
        })
    );
}

#[then(
    expr = "the hub says the agent needs attention because the plan {string} is more than 5 minutes past its next run"
)]
async fn says_past_due(agent: &mut Agent, plan: String) {
    let due = shown_plan(agent, &plan)
        .await
        .next_run
        .and_then(EpochSeconds::timestamp)
        .expect("the hub shows the plan's next run");
    assert_eq!(
        coverage_shown(agent).await.attention,
        Some(Attention::PastDue {
            plan: plan_id(&plan),
            due,
        })
    );
}

#[then(
    "the hub says the agent needs attention because it hasn't reported its plans since it was approved"
)]
async fn says_not_reported(agent: &mut Agent) {
    assert_eq!(
        coverage_shown(agent).await.attention,
        Some(Attention::NotReported)
    );
}

#[then(expr = "the hub says the agent's last good backup is none yet, for the plan {string} alone")]
async fn says_no_last_good_backup(agent: &mut Agent, plan: String) {
    assert_eq!(
        coverage_shown(agent).await.last_good_backup,
        Some(LastGoodBackup {
            plan: plan_id(&plan),
            at: None,
            named: false,
        })
    );
}

#[then(
    expr = "the hub says the agent's last good backup is a minute ago, for the plan {string} alone"
)]
async fn says_last_good_backup(agent: &mut Agent, plan: String) {
    let now = agent.pairing.hub().clock.now();
    assert_eq!(
        coverage_shown(agent).await.last_good_backup,
        Some(LastGoodBackup {
            plan: plan_id(&plan),
            at: Some(now - SignedDuration::from_mins(1)),
            named: false,
        })
    );
}

#[then(expr = "the hub reads the answer again when the plan {string} becomes overdue")]
async fn reads_again_when_overdue(agent: &mut Agent, plan: String) {
    let at = overdue_at(agent, &plan).await;
    assert!(
        at > agent.pairing.hub().clock.now(),
        "{at} is still to come"
    );
    assert_eq!(coverage_shown(agent).await.review_at, Some(at));
}

#[then("the hub reads the answer again 15 minutes after the agent's approval")]
async fn reads_again_after_approval(agent: &mut Agent) {
    let first = agent.pairing.first().agent_id;
    let record = agent
        .pairing
        .hub()
        .registry
        .agent(first)
        .await
        .expect("the registry answers")
        .expect("the hub registered the agent");
    let AgentStatus::Approved { at } = record.status else {
        panic!("the agent is {:?}", record.status);
    };
    assert_eq!(
        coverage_shown(agent).await.review_at,
        Some(at + SignedDuration::from_mins(15))
    );
}

#[when(expr = "the hub's clock reaches when the plan {string} becomes overdue")]
async fn hub_clock_reaches_overdue(agent: &mut Agent, plan: String) {
    let at = overdue_at(agent, &plan).await;
    let clock = &agent.pairing.hub().clock;
    clock.advance(clock.now().duration_until(at));
}

#[when(regex = r"^(\d+) minutes? pass(?:es)? on the hub's clock$")]
fn minutes_pass_on_the_hub(agent: &mut Agent, minutes: i64) {
    agent
        .pairing
        .hub()
        .clock
        .advance(SignedDuration::from_mins(minutes));
}

/// The hub keeps the agent's plans as a release before decision 198 sent
/// them: each with its next run, and no instant it becomes overdue.
#[given(
    expr = "the agent's release before decision 198 told the hub its plan {string}, next run in {int} minutes"
)]
async fn told_before_decision_198(agent: &mut Agent, plan: String, minutes: i64) {
    let hub = agent.pairing.hub();
    let next_run = hub.clock.now() + SignedDuration::from_mins(minutes);
    let report = PlansReport::of(vec![ReportedPlan {
        plan: plan_id(&plan),
        last: None,
        last_success: None,
        next_run: EpochSeconds::from_timestamp(next_run),
        overdue: None,
    }]);
    hub.inbox
        .keep_plans(agent.pairing.first().agent_id, &report)
        .await
        .expect("the hub keeps the plans");
}

/// The agent's repository `name`, maintained here, beside "nas" when it
/// isn't "nas", under an ID of its own.
async fn maintained_here(side: &Side, name: &str) {
    let config = side.config.load().await.expect("the configuration");
    let mut repositories = config.repositories().clone();
    let mut entry = repositories
        .get(&alias("nas"))
        .expect("the agent's plans back up to nas")
        .clone();
    entry.id = Some(repository_id(name));
    entry.maintenance = Maintenance::Local;
    repositories.insert(alias(name), entry);
    let config = config
        .replacing(
            config.agent().clone(),
            config.hooks().clone(),
            repositories,
            config.plans().to_vec(),
        )
        .expect("the configuration holds");
    side.config
        .save(&config)
        .await
        .expect("the configuration is kept");
}

impl Side {
    /// A run of `kind` on the repository `name`, queued and started now,
    /// that fails 30 seconds later for `reason`; the clock moves a minute
    /// past it.
    async fn failed_on(&mut self, kind: OperationKind, name: &str, reason: FailureReason) {
        let now = self.clock.now();
        let id = self.next_id();
        let mut run = Operation::queue(
            id,
            kind,
            Trigger::Manual,
            Target {
                plan: None,
                repository: Some(repository_id(name)),
            },
            now,
        )
        .with_repository_alias(alias(name));
        run.start(now).expect("a queued run starts");
        run.fail(reason, now + SignedDuration::from_secs(30))
            .expect("a running run fails");
        self.operations
            .save(&run, None)
            .await
            .expect("the log keeps the run");
        self.clock.advance(SignedDuration::from_mins(1));
    }
}

fn pack_missing() -> FailureReason {
    FailureReason::PruneRefusedPackMissing {
        what: PackFault::Missing,
        pack: "0a1b2c3d".to_owned(),
        detail: "Pack `0a1b2c3d` does not exist.".to_owned(),
    }
}

#[given(
    expr = "a prune of the agent's repository {string} was refused as a pack it needs is gone from storage"
)]
async fn prune_refused_pack_missing(agent: &mut Agent, name: String) {
    let side = side(agent);
    maintained_here(side, &name).await;
    side.failed_on(OperationKind::Prune, &name, pack_missing())
        .await;
}

/// The agent's scheduled prune of its repository `name` looked at restic
/// for the 30 seconds before now, and found `activity`.
async fn prune_found(agent: &mut Agent, name: &str, activity: ResticActivity) {
    let side = side(agent);
    side.clock.advance(SignedDuration::from_mins(1));
    let ended = side.clock.now();
    let config = side.config.load().await.expect("the configuration");
    let id = config
        .repository(&alias(name))
        .and_then(|entry| entry.id.clone())
        .unwrap_or_else(|| repository_id(name));
    side.schedules
        .record_restic_judgment(
            &id,
            &alias(name),
            &ResticJudgment {
                activity,
                began: ended - SignedDuration::from_secs(30),
                ended,
            },
        )
        .await
        .expect("the judgment is kept");
}

#[given(expr = "the agent's scheduled prune of {string} found restic writing to it")]
async fn prune_found_writing(agent: &mut Agent, name: String) {
    prune_found(agent, &name, ResticActivity::Active).await;
}

#[when(expr = "the agent's scheduled prune of {string} finds restic quiet")]
async fn prune_finds_quiet(agent: &mut Agent, name: String) {
    prune_found(agent, &name, ResticActivity::Quiet).await;
}

#[then(
    expr = "the hub shows the agent's repository {string} needing attention as restic is writing to it"
)]
async fn shows_restic_writing(agent: &mut Agent, name: String) {
    let (shown, left_out) = conditions_shown(agent).await;
    let shown: Vec<_> = shown
        .into_iter()
        .map(|shown| (shown.repository, shown.condition, shown.clears_here))
        .collect();
    let condition = RepositoryCondition::ResticWriting(ResticWriting {
        locks_unseen: false,
    });
    assert_eq!(
        (shown, left_out),
        (vec![(alias(&name), condition, true)], 0)
    );
}

#[given(
    expr = "the agent's repositories {string}, {string} and {string} each have an incomplete index and packs missing"
)]
async fn each_damaged(agent: &mut Agent, first: String, second: String, third: String) {
    let side = side(agent);
    for name in [first, second, third] {
        maintained_here(side, &name).await;
        side.failed_on(
            OperationKind::Restore,
            &name,
            FailureReason::IndexIncomplete {
                detail: "Tree ID `0a1b2c3d` not found in index".to_owned(),
            },
        )
        .await;
        side.failed_on(OperationKind::Prune, &name, pack_missing())
            .await;
    }
}

/// A check of the repository `name` that begins now and ends a minute
/// later, having walked every tree and found every pack.
#[when(expr = "a check of {string} on the agent finds every pack")]
async fn check_finds_every_pack(agent: &mut Agent, name: String) {
    let side = side(agent);
    let now = side.clock.now();
    let id = side.next_id();
    let mut check = Operation::queue(
        id,
        OperationKind::Check,
        Trigger::Manual,
        Target {
            plan: None,
            repository: Some(repository_id(&name)),
        },
        now,
    )
    .with_repository_alias(alias(&name));
    check.start(now).expect("a queued check starts");
    check
        .succeed(now + SignedDuration::from_mins(1))
        .expect("a running check succeeds");
    let summary = CheckSummary {
        index: IndexFindings {
            incomplete: 0,
            awaiting_recovery: 0,
            trees_walked: true,
            packs_missing: Some(0),
        },
        repository: repository_id(&name),
        errors: 0,
        warnings: 0,
        read: DataRead::Structure,
    };
    side.operations
        .save(&check, Some(&EngineResult::Check(summary)))
        .await
        .expect("the log keeps the check");
    side.clock.advance(SignedDuration::from_mins(2));
}

/// The agent's plans as a release before #2235 reports them: as this one
/// reads them, but relaying no condition; kept by the hub as it reads them.
#[when("the agent's release before this one sends its snapshot of its plans")]
async fn older_release_sends(agent: &mut Agent) {
    let report = ReadPlans::new(side(agent).read_status())
        .read()
        .await
        .expect("the agent's plans");
    let before = PlansReport::from_parts(report.plans().to_vec(), report.left_out())
        .and_then(|before| before.with_skipped_parts(report.skipped().to_vec()))
        .expect("a report holds its own plans");
    agent
        .pairing
        .hub()
        .inbox
        .keep_plans(agent.pairing.first().agent_id, &before)
        .await
        .expect("the hub keeps the plans");
}

#[given(expr = "the agent's report told the hub {int} repository conditions and named none")]
async fn counted_only(agent: &mut Agent, total: u64) {
    let report = PlansReport::of(Vec::new())
        .with_conditions_parts(Vec::new(), total)
        .expect("a report counts conditions it doesn't name");
    agent
        .pairing
        .hub()
        .inbox
        .keep_plans(agent.pairing.first().agent_id, &report)
        .await
        .expect("the hub keeps the plans");
}

/// The repositories' conditions the hub shows of the agent, and how many
/// more its report counted.
async fn conditions_shown(agent: &Agent) -> (Vec<RepositoryAttention>, u64) {
    shown(agent).await.plans.map_or((Vec::new(), 0), |plans| {
        (plans.conditions().to_vec(), plans.conditions_left_out())
    })
}

#[then(
    expr = "the hub shows the agent's repository {string} needing attention as packs are missing, ended by a check on the agent"
)]
async fn shows_packs_missing(agent: &mut Agent, name: String) {
    assert_eq!(
        conditions_shown(agent).await,
        (
            vec![RepositoryAttention {
                repository: alias(&name),
                id: Some(repository_id(&name)),
                condition: RepositoryCondition::PacksMissing,
                clears_here: true,
            }],
            0
        )
    );
}

#[then("the hub shows no repository condition of the agent")]
async fn shows_no_condition(agent: &mut Agent) {
    assert_eq!(conditions_shown(agent).await.0, []);
}

#[then(
    expr = "the hub shows {int} of the agent's repository conditions, the first by alias, and {int} more"
)]
async fn shows_first_conditions(agent: &mut Agent, named: usize, more: u64) {
    let (shown, left_out) = conditions_shown(agent).await;
    let expected: Vec<_> = ["cellar", "nas", "usb"]
        .into_iter()
        .flat_map(|name| {
            [
                RepositoryCondition::IndexIncomplete,
                RepositoryCondition::PacksMissing,
            ]
            .map(|condition| RepositoryAttention {
                repository: alias(name),
                id: Some(repository_id(name)),
                condition,
                clears_here: true,
            })
        })
        .take(named)
        .collect();
    assert_eq!((shown, left_out), (expected, more));
}

#[then("the hub counts the agent as needing attention for its repositories")]
async fn counts_repositories(agent: &mut Agent) {
    let plans = shown(agent).await.plans.expect("the hub shows plans");
    assert!(
        !plans.conditions().is_empty() || plans.conditions_left_out() > 0,
        "{plans:?}"
    );
}

#[then("the hub doesn't count the agent as needing attention for its repositories")]
async fn counts_no_repositories(agent: &mut Agent) {
    let plans = shown(agent).await.plans.expect("the hub shows plans");
    assert!(
        plans.conditions().is_empty() && plans.conditions_left_out() == 0,
        "{plans:?}"
    );
}

#[then(
    expr = "a hub before this release reads the agent's plans {string} and {string} past its repository conditions"
)]
async fn older_hub_reads_past_conditions(agent: &mut Agent, first: String, second: String) {
    let payload = side(agent).last_plans_payload();
    let text = String::from_utf8(payload.clone()).expect("the payload is text");
    assert!(
        text.contains("\"repos\"") && text.contains("\"repos_total\":1"),
        "the snapshot relays the condition: {text}"
    );
    let read: PlansBeforeSkips =
        serde_json::from_slice(&payload).expect("an older hub reads the snapshot");
    let names: Vec<_> = read.plans.iter().map(|plan| plan.plan.as_str()).collect();
    assert_eq!(names, [first.as_str(), second.as_str()]);
}
