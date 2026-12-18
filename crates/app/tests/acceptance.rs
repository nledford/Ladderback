//! Runs every scenario in `features/` tagged neither `@e2e` nor `@ui`,
//! driving use cases with in-memory fakes and a fake clock (§13.2).

use std::sync::Arc;
use std::time::Duration;

use app::execution::{Finished, RunOperation};
use app::fakes::{FakeClock, InMemoryOperationStore, SimulatedEngine};
use app::ports::{Clock, Engine, EngineError, FakeEnd, FakeJob, Job, OperationStore, RunningJob};
use async_trait::async_trait;
use cucumber::{World, when};
use domain::execution::{Operation, Trigger};
use domain::{OperationId, SignedDuration, Timestamp, Uuid};
use futures::FutureExt;
use testkit::scenario_watch::ScenarioWatch;

#[path = "steps/announcement.rs"]
mod announcement_steps;

#[path = "steps/conditions.rs"]
mod conditions_steps;

#[path = "steps/config.rs"]
mod config_steps;

#[path = "steps/coverage.rs"]
mod coverage_steps;

#[path = "steps/daily_copy.rs"]
mod daily_copy_steps;

#[path = "steps/data_folder_backup.rs"]
mod data_folder_backup_steps;

#[path = "steps/locations.rs"]
mod locations_steps;

#[path = "steps/maintenance_queue.rs"]
mod maintenance_queue_steps;
#[path = "steps/maintenance.rs"]
mod maintenance_steps;

#[path = "steps/machine.rs"]
mod machine_steps;
#[path = "steps/maintainer.rs"]
mod maintainer_steps;
#[path = "steps/operation.rs"]
mod operation_steps;

#[path = "steps/adopt.rs"]
mod adopt_steps;
#[path = "steps/forget.rs"]
mod forget_steps;
#[path = "steps/full_disk_access.rs"]
mod full_disk_access_steps;
#[path = "steps/other_hosts.rs"]
mod other_hosts_steps;
#[path = "steps/owner.rs"]
mod owner_steps;
#[path = "steps/preview.rs"]
mod preview_steps;
#[path = "steps/secrets.rs"]
mod secrets_steps;

#[path = "steps/api_tokens.rs"]
mod api_tokens_steps;
#[path = "steps/download.rs"]
mod download_steps;
#[path = "steps/hooks.rs"]
mod hooks_steps;
#[path = "steps/hub_tls_key.rs"]
mod hub_tls_key_steps;
#[path = "steps/interop.rs"]
mod interop_steps;
#[path = "steps/notifications.rs"]
mod notifications_steps;
#[path = "steps/ownership.rs"]
mod ownership_steps;
#[path = "steps/pairing.rs"]
mod pairing_steps;
#[path = "steps/plans.rs"]
mod plans_steps;
#[path = "steps/proposals.rs"]
mod proposals_steps;
#[path = "steps/prune_guard.rs"]
mod prune_guard_steps;
#[path = "steps/recent_log.rs"]
mod recent_log_steps;
#[path = "steps/recovery.rs"]
mod recovery_steps;
#[path = "steps/repositories.rs"]
mod repositories_steps;
#[path = "steps/restic_active.rs"]
mod restic_active_steps;
#[path = "steps/restore.rs"]
mod restore_steps;
#[path = "steps/run_log.rs"]
mod run_log_steps;
#[path = "steps/schedule.rs"]
mod schedule_steps;
#[path = "steps/scheduled_wait.rs"]
mod scheduled_wait_steps;
#[path = "steps/scheduler.rs"]
mod scheduler_steps;
#[path = "steps/service_watchdog.rs"]
mod service_watchdog_steps;
#[path = "steps/sign_in.rs"]
mod sign_in_steps;
#[path = "steps/stats.rs"]
mod stats_steps;
#[path = "steps/status.rs"]
mod status_steps;
#[path = "steps/tray_state.rs"]
mod tray_state_steps;
#[path = "steps/untold.rs"]
mod untold_steps;
#[path = "steps/updates.rs"]
mod updates_steps;

#[derive(World)]
#[world(init = Self::new)]
struct Agent {
    clock: Arc<FakeClock>,
    engine: Arc<dyn Engine>,
    store: Arc<InMemoryOperationStore>,
    job: FakeJob,
    finished: Option<Finished>,
    hooks: hooks_steps::HooksWorld,
    hub_tls_key: hub_tls_key_steps::HubTlsKeyWorld,
    pairing: Box<pairing_steps::PairingWorld>,
    secrets: secrets_steps::SecretsWorld,
    config: config_steps::ConfigWorld,
    conditions: conditions_steps::ConditionsWorld,
    maintenance: maintenance_steps::MaintenanceWorld,
    maintenance_queue: maintenance_queue_steps::MaintenanceQueueWorld,
    repositories: Box<repositories_steps::RepositoriesWorld>,
    forget: Box<forget_steps::ForgetWorld>,
    interop: Box<interop_steps::InteropWorld>,
    locations: locations_steps::LocationsWorld,
    recovery: recovery_steps::RecoveryWorld,
    announcement: announcement_steps::AnnouncementWorld,
    preview: preview_steps::PreviewWorld,
    schedule: schedule_steps::ScheduleWorld,
    scheduler: scheduler_steps::SchedulerWorld,
    service_watchdog: service_watchdog_steps::ServiceWatchdogWorld,
    scheduled_wait: scheduled_wait_steps::ScheduledWaitWorld,
    notifications: notifications_steps::NotificationsWorld,
    daily_copy: daily_copy_steps::DailyCopyWorld,
    data_folder_backup: data_folder_backup_steps::DataFolderBackupWorld,
    sign_in: sign_in_steps::SignInWorld,
    api_tokens: api_tokens_steps::ApiTokensWorld,
    plans: plans_steps::PlansWorld,
    proposals: Box<proposals_steps::ProposalsWorld>,
    stats: stats_steps::StatsWorld,
    updates: updates_steps::UpdatesWorld,
    restore: Box<restore_steps::RestoreWorld>,
    recent_log: recent_log_steps::RecentLogWorld,
    run_log: run_log_steps::RunLogWorld,
    maintainer: maintainer_steps::MaintainerWorld,
    machine: machine_steps::MachineWorld,
    full_disk_access: full_disk_access_steps::FullDiskAccessWorld,
    download: download_steps::DownloadWorld,
    status: status_steps::StatusWorld,
    ownership: ownership_steps::OwnershipWorld,
    prune_guard: prune_guard_steps::PruneGuardWorld,
    coverage: coverage_steps::CoverageWorld,
    untold: untold_steps::UntoldWorld,
    tray: tray_state_steps::TrayWorld,
}

impl std::fmt::Debug for Agent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Agent")
            .field("job", &self.job)
            .field("finished", &self.finished)
            .finish_non_exhaustive()
    }
}

impl Agent {
    fn new() -> Self {
        let clock = Arc::new(FakeClock::auto_advancing(
            Timestamp::from_second(1_800_000_000).unwrap(),
        ));
        Self {
            engine: Arc::new(SimulatedEngine::new(clock.clone())),
            clock,
            store: Arc::new(InMemoryOperationStore::new()),
            job: FakeJob {
                steps: 1,
                step_delay: Duration::from_secs(1),
                warnings: Vec::new(),
                end: FakeEnd::Succeed,
                deadline_budget: None,
            },
            finished: None,
            scheduler: Default::default(),
            service_watchdog: Default::default(),
            scheduled_wait: Default::default(),
            secrets: Default::default(),
            config: Default::default(),
            schedule: Default::default(),
            conditions: Default::default(),
            sign_in: Default::default(),
            api_tokens: Default::default(),
            maintenance: Default::default(),
            maintenance_queue: Default::default(),
            hooks: hooks_steps::HooksWorld::new(),
            hub_tls_key: Default::default(),
            pairing: Default::default(),
            repositories: Default::default(),
            forget: Default::default(),
            interop: Default::default(),
            locations: Default::default(),
            recovery: Default::default(),
            restore: Default::default(),
            download: Default::default(),
            announcement: Default::default(),
            preview: Default::default(),
            notifications: Default::default(),
            plans: Default::default(),
            proposals: Default::default(),
            stats: Default::default(),
            updates: Default::default(),
            daily_copy: Default::default(),
            data_folder_backup: Default::default(),
            recent_log: Default::default(),
            run_log: Default::default(),
            maintainer: Default::default(),
            machine: Default::default(),
            full_disk_access: Default::default(),
            prune_guard: Default::default(),
            coverage: Default::default(),
            status: Default::default(),
            ownership: Default::default(),
            untold: Default::default(),
            tray: Default::default(),
        }
    }

    fn make_engine_unavailable(&mut self) {
        self.engine = Arc::new(Unavailable);
    }

    async fn run_operation(&mut self) {
        self.run_operation_until(futures::future::pending()).await;
    }

    async fn run_operation_until(&mut self, cancel: impl Future<Output = ()> + Send) {
        let mut use_case = RunOperation::new(
            self.engine.clone(),
            self.clock.clone(),
            self.announcement.log(&self.store),
        );
        if !self.hooks.setup.is_empty() {
            use_case = use_case.with_hooks(self.hooks.runner.clone(), self.hooks.setup.clone());
        }
        let use_case = self.announcement.listening(use_case);
        let id = OperationId::from_uuid(Uuid::from_u128(1));
        let job = Job::Fake(self.job.clone());
        self.finished = Some(use_case.run(id, Trigger::Manual, job, cancel).await);
    }

    fn finished(&self) -> &Finished {
        self.finished.as_ref().expect("the operation has run")
    }

    fn operation(&self) -> &Operation {
        &self.finished().operation
    }

    /// The operation log the runs write to.
    async fn store(&mut self) -> Arc<dyn OperationStore> {
        self.store.clone()
    }
}

#[when("the agent runs the operation after the user has canceled it")]
async fn run_after_cancel(agent: &mut Agent) {
    agent.run_operation_until(futures::future::ready(())).await;
}

/// The shared clock jumps straight to each sleeper's deadline, so the engine
/// would never let a cancel in; this scenario moves time by hand instead.
#[when(expr = "the agent runs the operation and the user cancels it after {int} minute(s)")]
async fn run_and_cancel(agent: &mut Agent, minutes: u32) {
    let clock = Arc::new(FakeClock::new(agent.clock.now()));
    let use_case = RunOperation::new(
        Arc::new(SimulatedEngine::new(clock.clone())),
        clock.clone(),
        agent.store.clone(),
    );
    let (cancel, canceled) = futures::channel::oneshot::channel::<()>();
    let job = Job::Fake(agent.job.clone());
    let id = OperationId::from_uuid(Uuid::from_u128(1));
    let running = tokio::spawn(async move {
        use_case
            .run(id, Trigger::Manual, job, async move {
                let _ = canceled.await;
            })
            .await
    });
    for _ in 0..minutes {
        until_sleeping(&clock).await;
        clock.advance(SignedDuration::from_mins(1));
    }
    until_sleeping(&clock).await;
    cancel.send(()).expect("the operation is still running");
    agent.finished = Some(running.await.expect("the operation ran"));
}

/// Waits until the engine sleeps on `clock`, so the next `advance` wakes it.
/// The operation runs on another worker thread; a fixed number of yields
/// doesn't guarantee it got that far, and an early `advance` loses a minute.
async fn until_sleeping(clock: &FakeClock) {
    for _ in 0..100_000 {
        if clock.sleepers() > 0 {
            return;
        }
        tokio::task::yield_now().await;
    }
    panic!("the engine never slept on the clock");
}

/// An engine whose worker can't be launched.
struct Unavailable;

#[async_trait]
impl Engine for Unavailable {
    async fn run(&self, _op: OperationId, _job: Job) -> Result<RunningJob, EngineError> {
        Err(EngineError::Unavailable {
            detail: "worker not found".to_owned(),
        })
    }
}

/// The longest a scenario may run before the run stops, naming it. The whole
/// runner takes about 7 s on CI's macOS runner and 3 s on Linux, and its
/// slowest scenario took 2.4 s on a ten-core Mac with every other scenario
/// running beside it; the limit is many times that, so a scenario that waits
/// for something that never comes (#246) fails within a minute, not when CI
/// cancels the job.
const SCENARIO_LIMIT: Duration = Duration::from_secs(60);

/// The runner's stack. cucumber keeps the future of the step it runs inside
/// each of its own futures, so every frame of its loop is as big as the
/// biggest step future of the whole suite, and a debug build copies it from
/// frame to frame: the frames of a maintenance step outgrew the main
/// thread's 8 MiB once a repository's entry held its schedules (#974). After
/// boxing large worlds and use-case futures, all acceptance scenarios passed
/// on 8 MiB (#1776); 64 MiB leaves 56 MiB above that tested size for growth.
const RUNNER_STACK: usize = 64 * 1024 * 1024;

fn main() {
    let runner = std::thread::Builder::new()
        .name("acceptance runner".to_owned())
        .stack_size(RUNNER_STACK)
        .spawn(|| {
            tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()
                .expect("a runtime for the runner")
                .block_on(run());
        })
        .expect("a thread for the runner");
    if let Err(panic) = runner.join() {
        std::panic::resume_unwind(panic);
    }
}

#[expect(
    clippy::disallowed_methods,
    reason = "a test runner reads its own argv"
)]
async fn run() {
    // `cargo test -- --list` passes `--list` to every test target; this
    // runner has no individually listable tests (scenarios run by name).
    if std::env::args().any(|a| a == "--list") {
        return;
    }
    let features = concat!(env!("CARGO_MANIFEST_DIR"), "/../../features");
    // `--name` and `--tags` narrow this runner's scenarios rather than
    // replace its filter (see `operation_steps::picked_by_cli_tags`).
    let mut cli = cucumber::cli::Opts::<_, _, _>::parsed();
    let name = cli.re_filter.take();
    let tags = cli.tags_filter.take();
    let watch = ScenarioWatch::start("acceptance runner", SCENARIO_LIMIT);
    let _report = watch.report_slowest();
    let (begun, ended) = (watch.clone(), watch);
    Agent::cucumber()
        .with_cli(cli)
        .fail_on_skipped()
        .before(move |feature, _, scenario, _| {
            let name = ScenarioWatch::describe(
                &scenario.name,
                scenario.position.line,
                feature.path.as_deref(),
                &feature.name,
            );
            begun.began(scenario, name);
            futures::future::ready(()).boxed_local()
        })
        .after(move |_, _, scenario, _, _| {
            ended.ended(scenario);
            futures::future::ready(()).boxed_local()
        })
        .filter_run_and_exit(features, move |feature, rule, scenario| {
            !operation_steps::tagged(feature, rule, scenario, "e2e")
                && !operation_steps::tagged(feature, rule, scenario, "ui")
                && name.as_ref().is_none_or(|re| re.is_match(&scenario.name))
                && operation_steps::picked_by_cli_tags(tags.as_ref(), feature, rule, scenario)
        })
        .await;
}
