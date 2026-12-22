//! The in-memory fakes pass the same contract suites as the real adapters.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use app::contract;
use app::contract::clock::ClockHarness;
use app::contract::hooks::HooksHarness;
use app::contract::secrets::SecretsHarness;
use app::fakes::{
    FakeClock, FakeFullDiskAccessProbe, FakeHookRunner, FakeSecrets, InMemoryEventBus,
    InMemoryOperationStore, Script, SimulatedEngine,
};
use app::fakes::{InMemoryConfigStore, InMemoryScheduleStore, SeededRandom};
use app::ports::{
    Clock, Engine, EventBus, HookOutcome, HookOutput, HookStatus, KeyringActivation, ScheduleStore,
    SecretResolver,
};
use async_trait::async_trait;
use domain::execution::full_disk_access::FullDiskAccess;
use domain::secrets::{CommandLine, KeyringCause, KeyringEntry};
use domain::{SignedDuration, Timestamp};

fn epoch() -> Timestamp {
    Timestamp::from_second(1_800_000_000).unwrap()
}

struct ManualClock(Arc<FakeClock>);

#[async_trait]
impl ClockHarness for ManualClock {
    fn clock(&self) -> Arc<dyn Clock> {
        self.0.clone()
    }

    async fn let_time_pass(&self, by: SignedDuration) {
        self.0.advance(by);
    }
}

#[tokio::test]
async fn fake_clock_meets_the_clock_contract() {
    let harness = ManualClock(Arc::new(FakeClock::new(epoch())));
    contract::clock::run(&harness, SignedDuration::from_secs(60)).await;
}

#[tokio::test]
async fn simulated_engine_meets_the_engine_contract() {
    let clock = Arc::new(FakeClock::auto_advancing(epoch()));
    let engine = SimulatedEngine::new(clock);
    contract::engine::run(&engine, Duration::from_secs(5)).await;
}

#[tokio::test]
async fn in_memory_operation_store_meets_the_operation_store_contract() {
    contract::operation_store::run(&InMemoryOperationStore::new()).await;
}

#[tokio::test]
async fn in_memory_operation_store_recovers_its_unfinished_operations() {
    contract::operation_store::run_recovery(&InMemoryOperationStore::new()).await;
}

/// The in-memory schedule store: a new one for each `empty`, and the same
/// one again for `reopened`, as the real store's file outlives its handle.
#[derive(Default)]
struct InMemorySchedules(Mutex<Option<Arc<InMemoryScheduleStore>>>);

#[async_trait]
impl contract::schedule_store::ScheduleHarness for InMemorySchedules {
    async fn empty(&self) -> Arc<dyn ScheduleStore> {
        let store = Arc::new(InMemoryScheduleStore::new());
        *self.0.lock().unwrap() = Some(Arc::clone(&store));
        store
    }

    async fn reopened(&self) -> Arc<dyn ScheduleStore> {
        self.0.lock().unwrap().clone().expect("a store was opened")
    }

    async fn operations(&self) -> Arc<dyn app::ports::OperationStore> {
        self.0
            .lock()
            .unwrap()
            .as_ref()
            .expect("a store was opened")
            .operations()
    }
}

#[tokio::test]
async fn in_memory_schedule_store_meets_the_schedule_store_contract() {
    contract::schedule_store::run(&InMemorySchedules::default()).await;
}

#[tokio::test]
async fn in_memory_schedule_store_replans_a_changed_schedule() {
    contract::schedule_store::run_replan(&InMemorySchedules::default()).await;
}

#[tokio::test]
async fn in_memory_schedule_store_keeps_each_plans_pending_retry() {
    contract::schedule_store::run_retries(&InMemorySchedules::default()).await;
}

#[tokio::test]
async fn in_memory_schedule_store_keeps_the_last_release_check() {
    contract::schedule_store::run_release_check(&InMemorySchedules::default()).await;
}

#[tokio::test]
async fn in_memory_schedule_store_keeps_each_repositorys_planned_maintenance() {
    contract::schedule_store::run_maintenance(&InMemorySchedules::default()).await;
}

#[tokio::test]
async fn in_memory_schedule_store_keeps_each_plan_s_told_overdue_episode() {
    contract::schedule_store::run_overdue_told(&InMemorySchedules::default()).await;
}

#[tokio::test]
async fn in_memory_schedule_store_keeps_what_scheduled_prunes_found_of_restic() {
    contract::schedule_store::run_restic_judgments(&InMemorySchedules::default()).await;
}

#[tokio::test]
async fn in_memory_schedule_store_lets_no_later_look_bring_back_restic_writing() {
    contract::schedule_store::run_restic_quiet(&InMemorySchedules::default()).await;
}

#[tokio::test]
async fn in_memory_schedule_store_keeps_the_newest_skipped_runs() {
    contract::schedule_store::run_skipped(&InMemorySchedules::default()).await;
}

#[tokio::test]
async fn in_memory_schedule_store_meets_the_schedule_store_contract_for_queued_runs() {
    contract::schedule_store::run_skip_queued(&InMemorySchedules::default()).await;
}

/// The scripted feed, told each answer as the real one's server is.
struct ScriptedFeeds;

impl contract::release_feed::ReleaseFeedHarness for ScriptedFeeds {
    fn feed(&self, answer: contract::release_feed::Answer) -> Arc<dyn app::ports::ReleaseFeed> {
        use app::ports::ReleaseFeedError;
        use contract::release_feed::Answer;
        let feed = app::fakes::ScriptedReleaseFeed::new(Arc::new(FakeClock::new(epoch())));
        match answer {
            Answer::Release { tag, prerelease } => feed.release(tag, prerelease),
            Answer::Status(status) => feed.fail(ReleaseFeedError::Rejected { status }),
            Answer::Garbage | Answer::Oversized => feed.fail(ReleaseFeedError::Unreadable),
            Answer::Refuses => feed.fail(ReleaseFeedError::Unreachable),
            Answer::Hangs => feed.fail(ReleaseFeedError::TimedOut),
        }
        Arc::new(feed)
    }
}

#[tokio::test]
async fn scripted_release_feed_meets_the_release_feed_contract() {
    contract::release_feed::run(&ScriptedFeeds).await;
}

/// The fake probe, told what each folder of the contract would answer.
struct FakeProbes;

impl contract::full_disk_access::FullDiskAccessHarness for FakeProbes {
    fn folder_lists(&self) -> Arc<dyn app::ports::FullDiskAccessProbe> {
        Arc::new(FakeFullDiskAccessProbe::new(FullDiskAccess::Granted))
    }

    fn folder_missing(&self) -> Arc<dyn app::ports::FullDiskAccessProbe> {
        Arc::new(FakeFullDiskAccessProbe::new(FullDiskAccess::Unknown))
    }

    fn not_a_folder(&self) -> Arc<dyn app::ports::FullDiskAccessProbe> {
        Arc::new(FakeFullDiskAccessProbe::new(FullDiskAccess::Unknown))
    }
}

#[tokio::test]
async fn fake_full_disk_access_probe_meets_the_full_disk_access_contract() {
    contract::full_disk_access::run(&FakeProbes).await;
    contract::full_disk_access::a_folder_its_permissions_refuse_is_unknown(
        &FakeFullDiskAccessProbe::new(FullDiskAccess::Unknown),
    )
    .await;
}

#[tokio::test]
async fn the_fake_probe_finds_what_it_was_told_last_and_counts_each_probe() {
    use app::ports::FullDiskAccessProbe;
    let probe = FakeFullDiskAccessProbe::new(FullDiskAccess::Missing);
    assert_eq!(probe.probe().await, FullDiskAccess::Missing);
    probe.set(FullDiskAccess::Granted);
    assert_eq!(probe.probe().await, FullDiskAccess::Granted);
    assert_eq!(probe.asked(), 2);
}

/// The in-memory token store: a new one for each `empty`, and the same one
/// again for `reopened`, as the real store's file outlives its handle.
#[derive(Default)]
struct InMemoryApiTokens(Mutex<Option<Arc<app::fakes::InMemoryApiTokenStore>>>);

#[async_trait]
impl contract::api_token_store::ApiTokenHarness for InMemoryApiTokens {
    async fn empty(&self) -> Arc<dyn app::ports::ApiTokenStore> {
        let store = Arc::new(app::fakes::InMemoryApiTokenStore::new());
        *self.0.lock().unwrap() = Some(Arc::clone(&store));
        store
    }

    async fn reopened(&self) -> Arc<dyn app::ports::ApiTokenStore> {
        self.0.lock().unwrap().clone().expect("a store was opened")
    }
}

#[tokio::test]
async fn in_memory_api_token_store_meets_the_api_token_store_contract() {
    contract::api_token_store::run(&InMemoryApiTokens::default()).await;
}

/// The in-memory registry: a new one for each `empty`, and the same one
/// again for `reopened`, as the real store's file outlives its handle.
#[derive(Default)]
struct InMemoryRegistries(Mutex<Option<Arc<app::fakes::InMemoryAgentRegistry>>>);

#[async_trait]
impl contract::agent_registry::AgentRegistryHarness for InMemoryRegistries {
    async fn empty(&self) -> Arc<dyn app::ports::AgentRegistry> {
        let registry = Arc::new(app::fakes::InMemoryAgentRegistry::new());
        *self.0.lock().unwrap() = Some(Arc::clone(&registry));
        registry
    }

    async fn reopened(&self) -> Arc<dyn app::ports::AgentRegistry> {
        self.0
            .lock()
            .unwrap()
            .clone()
            .expect("a registry was opened")
    }

    async fn plant_unreadable_intake(&self, entered_at: domain::Timestamp) {
        self.0
            .lock()
            .unwrap()
            .as_ref()
            .expect("a registry was opened")
            .plant_unreadable_intake(entered_at);
    }

    async fn plant_unreadable_intake_under(
        &self,
        agent_id: domain::AgentId,
        key: domain::fleet::PublicKey,
        entered_at: domain::Timestamp,
    ) {
        self.0
            .lock()
            .unwrap()
            .as_ref()
            .expect("a registry was opened")
            .plant_unreadable_intake_under(agent_id, key, entered_at);
    }

    async fn plant_agent(&self, agent: &domain::fleet::AgentRecord) {
        self.0
            .lock()
            .unwrap()
            .as_ref()
            .expect("a registry was opened")
            .hold(agent.clone());
    }

    async fn plant_unreadable_summary(
        &self,
        agent_id: domain::AgentId,
        key: domain::fleet::PublicKey,
    ) {
        self.0
            .lock()
            .unwrap()
            .as_ref()
            .expect("a registry was opened")
            .plant_unreadable_summary(agent_id, key);
    }
}

#[tokio::test]
async fn in_memory_agent_registry_meets_the_agent_registry_contract() {
    contract::agent_registry::run(&InMemoryRegistries::default()).await;
}

/// The in-memory proposal store: a new one for each `empty`, and the same
/// one again for `reopened`, as the real store's file outlives its handle.
#[derive(Default)]
struct InMemoryProposals(Mutex<Option<Arc<app::fakes::InMemoryProposalStore>>>);

#[async_trait]
impl contract::proposal_store::ProposalHarness for InMemoryProposals {
    async fn empty(&self) -> Arc<dyn app::ports::ProposalStore> {
        let store = Arc::new(app::fakes::InMemoryProposalStore::new());
        *self.0.lock().unwrap() = Some(Arc::clone(&store));
        store
    }

    async fn reopened(&self) -> Arc<dyn app::ports::ProposalStore> {
        self.0.lock().unwrap().clone().expect("a store was opened")
    }
}

#[tokio::test]
async fn in_memory_proposal_store_meets_the_proposal_store_contract() {
    contract::proposal_store::run(&InMemoryProposals::default()).await;
}

#[test]
fn fake_change_codec_meets_the_change_codec_contract() {
    contract::change_codec::run(&app::fakes::FakeChangeCodec::new());
}

/// The in-memory session store: a new one for each `empty`, and the same one
/// again for `reopened`, as the real store's file outlives its handle.
#[derive(Default)]
struct InMemorySessions(Mutex<Option<Arc<app::fakes::InMemorySessionStore>>>);

#[async_trait]
impl contract::session_store::SessionHarness for InMemorySessions {
    async fn empty(&self) -> Arc<dyn app::ports::SessionStore> {
        let store = Arc::new(app::fakes::InMemorySessionStore::new());
        *self.0.lock().unwrap() = Some(Arc::clone(&store));
        store
    }

    async fn reopened(&self) -> Arc<dyn app::ports::SessionStore> {
        self.0.lock().unwrap().clone().expect("a store was opened")
    }
}

#[tokio::test]
async fn in_memory_session_store_meets_the_session_store_contract() {
    contract::session_store::run(&InMemorySessions::default()).await;
}

/// The in-memory stats store: a new one for each `empty`, and the same one
/// again for `reopened`, as the real store's file outlives its handle.
#[derive(Default)]
struct InMemoryStats(Mutex<Option<Arc<app::fakes::InMemoryStatsStore>>>);

#[async_trait]
impl contract::stats_store::StatsHarness for InMemoryStats {
    async fn empty(&self) -> Arc<dyn app::ports::StatsStore> {
        let store = Arc::new(app::fakes::InMemoryStatsStore::new());
        *self.0.lock().unwrap() = Some(Arc::clone(&store));
        store
    }

    async fn reopened(&self) -> Arc<dyn app::ports::StatsStore> {
        self.0.lock().unwrap().clone().expect("a store was opened")
    }
}

#[tokio::test]
async fn in_memory_stats_store_meets_the_stats_store_contract() {
    contract::stats_store::run(&InMemoryStats::default()).await;
}

/// The in-memory run log: a new one, beside a new operation log, for each
/// `empty`, and the same one again for `reopened`, as the real store's file
/// outlives its handle.
#[derive(Default)]
struct InMemoryRunLogs(Mutex<Option<Arc<app::fakes::InMemoryRunLog>>>);

#[async_trait]
impl contract::run_log::RunLogHarness for InMemoryRunLogs {
    async fn empty(&self) -> Arc<dyn app::ports::RunLogStore> {
        let store = Arc::new(app::fakes::InMemoryRunLog::with_operations(Arc::new(
            InMemoryOperationStore::new(),
        )));
        *self.0.lock().unwrap() = Some(Arc::clone(&store));
        store
    }

    async fn reopened(&self) -> Arc<dyn app::ports::RunLogStore> {
        self.0.lock().unwrap().clone().expect("a store was opened")
    }

    async fn operations(&self) -> Arc<dyn app::ports::OperationStore> {
        self.0
            .lock()
            .unwrap()
            .as_ref()
            .expect("a store was opened")
            .operations()
    }
}

#[tokio::test]
async fn in_memory_run_log_meets_the_run_log_contract() {
    contract::run_log::run(&InMemoryRunLogs::default()).await;
}

/// The in-memory daily copy: a new one for each `empty`, and the same one
/// again for `reopened`, as the real copy's file outlives its handle.
#[derive(Default)]
struct InMemoryDailyCopies(Mutex<Option<Arc<app::fakes::InMemoryDailyCopy>>>);

#[async_trait]
impl contract::daily_copy::DailyCopyHarness for InMemoryDailyCopies {
    async fn empty(&self) -> Arc<dyn app::ports::DailyCopy> {
        let copy = Arc::new(app::fakes::InMemoryDailyCopy::new(Arc::new(
            FakeClock::new(epoch()),
        )));
        *self.0.lock().unwrap() = Some(Arc::clone(&copy));
        copy
    }

    async fn reopened(&self) -> Arc<dyn app::ports::DailyCopy> {
        self.0.lock().unwrap().clone().expect("a copy was opened")
    }
}

#[tokio::test]
async fn in_memory_daily_copy_meets_the_daily_copy_contract() {
    contract::daily_copy::run(&InMemoryDailyCopies::default()).await;
}

/// The drive of a database in memory: one told nothing, or one told to
/// fail as a closed database's does.
struct InMemoryDrives;

#[async_trait]
impl contract::drive_flush::DriveFlushHarness for InMemoryDrives {
    async fn open(&self) -> Arc<dyn app::ports::DriveFlush> {
        Arc::new(app::fakes::InMemoryDriveFlush::default())
    }

    async fn closed(&self) -> Arc<dyn app::ports::DriveFlush> {
        let drive = app::fakes::InMemoryDriveFlush::default();
        drive.fail(app::ports::StoreError::Unavailable {
            detail: "the database is closed".to_owned(),
        });
        Arc::new(drive)
    }
}

#[tokio::test]
async fn in_memory_drive_flush_meets_the_drive_flush_contract() {
    contract::drive_flush::run(&InMemoryDrives).await;
}

#[test]
fn seeded_randomness_meets_the_random_contract() {
    contract::random::run(&SeededRandom::new(0x5eed));
}

#[test]
fn fake_signing_meets_the_signing_contract() {
    contract::signing::run(&app::fakes::FakeSigning);
}

#[test]
fn fake_tls_keys_meet_the_tls_keys_contract() {
    contract::tls_keys::run(&app::fakes::FakeTlsKeys::default());
}

/// The loopback connector, on a route of `0`'s kind.
struct Loopback(domain::fleet::RouteSession);

#[async_trait]
impl contract::hub_connector::HubConnectorHarness for Loopback {
    async fn hub(
        &self,
        pairing: Arc<app::pairing::HubPairing>,
    ) -> (Arc<dyn app::ports::HubConnector>, domain::fleet::HubRoute) {
        let connector = Arc::new(app::fakes::LoopbackHubConnector::to(pairing));
        (connector, self.route())
    }

    async fn unanswered(&self) -> (Arc<dyn app::ports::HubConnector>, domain::fleet::HubRoute) {
        let connector = Arc::new(app::fakes::LoopbackHubConnector::unanswered());
        (connector, self.route())
    }
}

impl Loopback {
    /// On loopback, where a plain `http://` address is allowed.
    fn route(&self) -> domain::fleet::HubRoute {
        domain::fleet::HubRoute {
            host: "127.0.0.1".to_owned(),
            port: 9443,
            session: self.0,
        }
    }
}

#[tokio::test]
async fn the_loopback_connector_meets_the_hub_connector_contract() {
    use domain::fleet::{Fingerprint, RouteSession};

    for session in [
        RouteSession::Plain,
        RouteSession::Ca,
        RouteSession::Pinned(Fingerprint::from_digest([7; 32])),
    ] {
        contract::hub_connector::run(&Loopback(session)).await;
    }
}

#[tokio::test]
async fn in_memory_identity_meets_the_identity_contract() {
    contract::identity::run(&app::fakes::InMemoryIdentity::default()).await;
}

#[tokio::test]
async fn in_memory_kit_views_meet_the_kit_views_contract() {
    contract::kit_views::run(&app::fakes::InMemoryKitViews::default()).await;
}

#[tokio::test]
async fn simulated_engine_steps_take_time_on_its_clock() {
    let clock = Arc::new(FakeClock::auto_advancing(epoch()));
    let engine = SimulatedEngine::new(clock.clone());
    let job = app::ports::FakeJob {
        steps: 3,
        step_delay: Duration::from_secs(60),
        warnings: Vec::new(),
        end: app::ports::FakeEnd::Succeed,
        deadline_budget: None,
    };
    let op = domain::OperationId::from_uuid(domain::Uuid::from_u128(1));
    let events = engine
        .run(op, app::ports::Job::Fake(job))
        .await
        .unwrap()
        .events;
    futures::StreamExt::collect::<Vec<_>>(events).await;
    assert_eq!(clock.now(), epoch() + SignedDuration::from_mins(3));
}

/// The in-memory secret store, set up through the contract's harness.
#[derive(Default)]
struct FakeSecretsHarness {
    secrets: Arc<FakeSecrets>,
    commands: AtomicUsize,
}

impl FakeSecretsHarness {
    /// A command of its own for each script, since a fake tells commands
    /// apart by their program and arguments.
    fn script(&self, program: &str, script: Script) -> CommandLine {
        let number = self.commands.fetch_add(1, Ordering::Relaxed);
        let command = CommandLine::new(program, [number.to_string()]).unwrap();
        self.secrets.script(&command, script);
        command
    }
}

impl SecretsHarness for FakeSecretsHarness {
    fn resolver(&self) -> Arc<dyn SecretResolver> {
        self.secrets.clone()
    }

    fn keyring(&self) -> Arc<dyn app::ports::Keyring> {
        self.secrets.clone()
    }

    fn without_keyring_service(&self) -> Arc<dyn SecretResolver> {
        let secrets = FakeSecrets::new();
        secrets.remove_keyring_service();
        Arc::new(secrets)
    }

    fn with_refusing_keyring(&self) -> Arc<dyn SecretResolver> {
        let secrets = FakeSecrets::new();
        secrets.remove_default_collection();
        Arc::new(secrets)
    }

    fn with_dismissed_unlock_prompt(&self) -> Arc<dyn SecretResolver> {
        let secrets = FakeSecrets::new();
        secrets.dismiss_unlock_prompt();
        Arc::new(secrets)
    }

    fn with_locked_keyring(&self) -> Arc<dyn SecretResolver> {
        let secrets = FakeSecrets::new();
        secrets.lock_keyring();
        Arc::new(secrets)
    }

    fn keyring_that_cannot_be_asked(&self, cause: KeyringCause) -> Arc<dyn app::ports::Keyring> {
        let secrets = FakeSecrets::new();
        match cause {
            KeyringCause::NoService => secrets.remove_keyring_service(),
            KeyringCause::Locked => secrets.lock_keyring(),
            KeyringCause::Dismissed => secrets.dismiss_unlock_prompt(),
            KeyringCause::Refused => secrets.remove_default_collection(),
        }
        Arc::new(secrets)
    }

    fn keyring_activated(&self, activation: KeyringActivation) -> Arc<dyn app::ports::Keyring> {
        let secrets = FakeSecrets::new();
        secrets.set_keyring_activation(activation);
        Arc::new(secrets)
    }

    fn set_env(&self, name: &str, value: &str) {
        self.secrets.set_env(name, value);
    }

    fn write_file(&self, name: &str, contents: &[u8], mode: u32) -> String {
        let path = format!("/fake/secrets/{name}");
        self.secrets.write_file(&path, contents, mode);
        path
    }

    fn link(&self, name: &str, target: &str) -> String {
        let path = format!("/fake/secrets/{name}");
        self.secrets.link(&path, target);
        path
    }

    fn missing_file(&self) -> String {
        "/fake/secrets/nothing-here".to_owned()
    }

    fn directory(&self) -> String {
        let path = "/fake/secrets/a-directory".to_owned();
        self.secrets.make_directory(&path);
        path
    }

    fn set_keyring_entry(&self, name: &str, secret: &str) -> KeyringEntry {
        let entry = KeyringEntry::parse(&format!("ladderback-demo/{name}")).unwrap();
        self.secrets.set_keyring_entry(&entry, secret);
        entry
    }

    fn empty_keyring_entry(&self) -> KeyringEntry {
        KeyringEntry::parse("ladderback-demo/empty").unwrap()
    }

    fn unused_keyring_entry(&self, name: &str) -> KeyringEntry {
        let number = self.commands.fetch_add(1, Ordering::Relaxed);
        KeyringEntry::parse(&format!("ladderback-demo/{name}-{number}")).unwrap()
    }

    fn printing(&self, stdout: &[u8]) -> CommandLine {
        self.script(
            "print",
            Script::Exits {
                status: 0,
                stdout: stdout.to_vec(),
                stderr: Vec::new(),
            },
        )
    }

    fn failing(&self, status: i32, stdout: &str, stderr: &str) -> CommandLine {
        self.script(
            "fail",
            Script::Exits {
                status,
                stdout: stdout.as_bytes().to_vec(),
                stderr: format!("{stderr}\n").into_bytes(),
            },
        )
    }

    fn hanging(&self) -> CommandLine {
        self.script("hang", Script::Hangs)
    }

    fn unstartable(&self) -> CommandLine {
        CommandLine::new("no-such-program", Vec::<String>::new()).unwrap()
    }
}

#[tokio::test]
async fn fake_secrets_meet_the_secrets_contract() {
    contract::secrets::run(&FakeSecretsHarness::default()).await;
}

#[tokio::test]
async fn in_memory_config_store_meets_the_config_store_contract() {
    contract::config_store::run(&InMemoryConfigStore::new()).await;
}

/// The fake hook runner, set up through the contract's harness. The
/// simulated environment follows the worker's rule (components/worker.md §4.1):
/// the allow-list plus the `LADDERBACK_*` context variables, and nothing
/// else of the daemon's.
struct FakeHooksHarness {
    runner: Arc<FakeHookRunner>,
    written: Arc<Mutex<Vec<String>>>,
    counter: AtomicUsize,
}

impl Default for FakeHooksHarness {
    fn default() -> Self {
        Self {
            runner: Arc::new(
                FakeHookRunner::new().with_environment([("HTTPS_PROXY", Self::proxy())]),
            ),
            written: Arc::new(Mutex::new(Vec::new())),
            counter: AtomicUsize::new(0),
        }
    }
}

impl FakeHooksHarness {
    /// A fresh program name, so every scripted hook is its own.
    fn program(&self) -> String {
        format!("demo-hook-{}", self.counter.fetch_add(1, Ordering::Relaxed))
    }

    fn secret() -> &'static str {
        "hunter2-pw"
    }

    /// The proxy URL of the environment the fake claims to give a hook.
    fn proxy() -> &'static str {
        "http://demo:hunter3-proxy-pw@proxy.demo:3128"
    }
}

#[async_trait]
impl HooksHarness for FakeHooksHarness {
    fn runner(&self) -> &dyn app::ports::HookRunner {
        self.runner.as_ref()
    }

    fn hook_logging(&self, label: &str) -> domain::planning::HookEntry {
        let program = self.program();
        let written = self.written.clone();
        let label = label.to_owned();
        self.runner.simulate(&program, move |_, _| {
            if let Ok(mut lines) = written.lock() {
                lines.push(format!("log: {label}"));
            }
            outcome(HookStatus::Succeeded)
        });
        no_op_entry(&program)
    }

    fn hook_env(&self, arg: &str) -> domain::planning::HookEntry {
        let program = self.program();
        let written = self.written.clone();
        self.runner.simulate(&program, move |entry, context| {
            if let Ok(mut lines) = written.lock() {
                for argument in entry.command.args() {
                    lines.push(format!("argv: {argument}"));
                }
                lines.push("env: PATH=/usr/bin".to_owned());
                lines.push("env: HOME=/home/demo".to_owned());
                lines.push(format!("env: HTTPS_PROXY={}", Self::proxy()));
                lines.push(format!("env: LADDERBACK_HOOK={}", context.phase.as_env()));
                lines.push(format!("env: LADDERBACK_PLAN={}", context.plan.as_str()));
                lines.push(format!(
                    "env: LADDERBACK_REPOSITORY={}",
                    context.repository.as_str()
                ));
                lines.push(format!(
                    "env: LADDERBACK_OPERATION_ID={}",
                    context.operation.as_uuid()
                ));
            }
            outcome(HookStatus::Succeeded)
        });
        domain::planning::HookEntry::new(&program, [arg], domain::planning::OnFailure::Error)
            .expect("the demo hook is valid")
    }

    fn hook_exits(&self, code: i32, text: &str) -> domain::planning::HookEntry {
        let program = self.program();
        self.runner.script(
            &program,
            app::fakes::Scripted {
                status: HookStatus::Failed {
                    exit_code: Some(code),
                },
                stdout: text.to_owned(),
                stderr: text.to_owned(),
            },
        );
        no_op_entry(&program)
    }

    fn hook_hangs(&self) -> domain::planning::HookEntry {
        let program = self.program();
        self.runner
            .script(&program, app::fakes::Scripted::times_out());
        no_op_entry(&program)
    }

    fn hook_missing(&self) -> domain::planning::HookEntry {
        no_op_entry("no-such-demo-program")
    }

    fn hook_prints(&self, text: &str) -> domain::planning::HookEntry {
        let program = self.program();
        self.runner.script(
            &program,
            app::fakes::Scripted {
                status: HookStatus::Succeeded,
                stdout: text.to_owned(),
                stderr: String::new(),
            },
        );
        no_op_entry(&program)
    }

    fn secret(&self) -> String {
        Self::secret().to_owned()
    }

    fn proxy_password(&self) -> String {
        "hunter3-proxy-pw".to_owned()
    }

    fn leaked_env_var(&self) -> String {
        "LADDERBACK_DEMO_SECRET".to_owned()
    }

    async fn written(&self) -> Vec<String> {
        self.written.lock().map_or_default(|lines| lines.clone())
    }
}

/// A quiet success outcome.
fn outcome(status: HookStatus) -> HookOutcome {
    HookOutcome {
        status,
        stdout: HookOutput::default(),
        stderr: HookOutput::default(),
        priority_refused: Vec::new(),
    }
}

/// An entry whose program is `program`: the fake behaves as scripted.
fn no_op_entry(program: &str) -> domain::planning::HookEntry {
    domain::planning::HookEntry::new(program, ["demo"], domain::planning::OnFailure::Error).unwrap()
}

#[tokio::test]
async fn fake_hooks_meet_the_hooks_contract() {
    contract::hooks::run(&FakeHooksHarness::default()).await;
}

struct InMemoryEventBusHarness;

#[async_trait]
impl contract::event_bus::EventBusHarness for InMemoryEventBusHarness {
    fn bus(&self) -> Arc<dyn EventBus> {
        Arc::new(InMemoryEventBus::new())
    }
}

#[tokio::test]
async fn the_in_memory_event_bus_meets_the_event_bus_contract() {
    contract::event_bus::run(&InMemoryEventBusHarness).await;
}

/// The daemon's own recent log, `app::recent_log::RecentLogRing`: the real
/// adapter of the `RecentLogStore` port, which keeps its lines in memory
/// already, so it has no I/O to fake (`app::fakes::InMemoryRecentLog` is the
/// same type under the fakes' name).
struct RecentLogRingHarness;

impl contract::recent_log::RecentLogHarness for RecentLogRingHarness {
    fn log(&self) -> Arc<dyn app::ports::RecentLogStore> {
        Arc::new(app::recent_log::RecentLogRing::new())
    }
}

#[test]
fn the_daemons_recent_log_ring_meets_the_recent_log_contract() {
    contract::recent_log::run(&RecentLogRingHarness);
}

/// The fake reader gives the profile a harness method scripted, at the path
/// the method returns, and the fake writer renders in memory.
struct FakeProfilesHarness {
    reader: Arc<app::fakes::FakeProfileReader>,
    writer: Arc<app::fakes::FakeProfileWriter>,
}

impl FakeProfilesHarness {
    fn new() -> Self {
        Self {
            reader: Arc::new(app::fakes::FakeProfileReader::new(Err(
                app::ports::ProfileError::Unreadable {
                    file: "nothing scripted".to_owned(),
                },
            ))),
            writer: Arc::new(app::fakes::FakeProfileWriter::new()),
        }
    }

    /// Scripts a profile of the plan `home` into `repository`, at `location`,
    /// with `notices`.
    fn script_profile(
        &self,
        repository: &domain::RepositoryAlias,
        location: &str,
        notices: Vec<app::ports::ProfileNotice>,
    ) -> PathBuf {
        use domain::planning::{
            GroupBy, Hooks, Maintenance, Plan, RepositoryConfig, RepositorySettings, Source,
        };
        use domain::secrets::{FileRead, SecretRef};
        let plan = Plan::new(
            domain::PlanId::parse("home").expect("a plan ID"),
            repository.clone(),
            vec![Source::parse("/home/demo").expect("a source")],
        );
        let settings = RepositorySettings {
            repository: location.to_owned(),
            repo_hot: None,
            password: SecretRef::File {
                path: "/srv/demo-password".to_owned(),
                read: FileRead::FirstLine,
            },
            options: Default::default(),
            options_hot: Default::default(),
            options_cold: Default::default(),
        };
        self.reader.script(Ok(app::ports::ImportedProfile {
            repository: RepositoryConfig {
                locations: Default::default(),
                id: None,
                settings,
                maintenance: Maintenance::None,
                group_by: GroupBy::default(),
                hooks: Hooks::default(),
                schedules: Default::default(),
            },
            plans: vec![plan],
            hooks: Hooks::default(),
            notices,
        }));
        PathBuf::from("/demo/nas.toml")
    }
}

impl contract::profiles::ProfilesHarness for FakeProfilesHarness {
    fn reader(&self) -> Arc<dyn app::ports::ProfileReader> {
        self.reader.clone()
    }

    fn writer(&self) -> Arc<dyn app::ports::ProfileWriter> {
        self.writer.clone()
    }

    fn good_profile(&self, repository: &domain::RepositoryAlias) -> PathBuf {
        self.script_profile(repository, "/srv/demo-repo", Vec::new())
    }

    fn reference_profile(&self, repository: &domain::RepositoryAlias) -> PathBuf {
        // What the real reader hands back for the text `${file:…}`: escaped.
        self.script_profile(repository, "s3:$${file:/srv/demo-endpoint}", Vec::new())
    }

    fn broken_profile(&self) -> PathBuf {
        let file = PathBuf::from("/demo/broken.toml");
        self.reader.script(Err(app::ports::ProfileError::Invalid {
            file: file.display().to_string(),
            key: None,
            at: None,
            problem: app::ports::ProfileProblem::Syntax,
            detail: String::new(),
        }));
        file
    }

    fn missing_profile(&self) -> PathBuf {
        let file = PathBuf::from("/demo/missing.toml");
        self.reader
            .script(Err(app::ports::ProfileError::Unreadable {
                file: file.display().to_string(),
            }));
        file
    }

    fn text_using(&self, repository: &domain::RepositoryAlias, used: &str) -> String {
        // What the real reader gives for a text naming `used`: a notice.
        self.script_profile(
            repository,
            "/srv/demo-repo",
            vec![app::ports::ProfileNotice::UsedProfileNotRead {
                name: used.to_owned(),
            }],
        );
        "the text of a profile".to_owned()
    }
}

#[tokio::test]
async fn the_fake_profile_reader_and_writer_meet_the_profiles_contract() {
    contract::profiles::run(&FakeProfilesHarness::new()).await;
}

/// The fake power supply, told what to say.
struct FakePowerHarness;

impl FakePowerHarness {
    fn saying(
        answer: Result<domain::execution::conditions::PowerSource, app::ports::PlatformError>,
    ) -> Arc<dyn app::ports::PowerSupply> {
        let power = Arc::new(app::fakes::FakePower::new());
        power.set(answer);
        power
    }
}

impl contract::power::PowerHarness for FakePowerHarness {
    fn on_ac(&self) -> Arc<dyn app::ports::PowerSupply> {
        Self::saying(Ok(domain::execution::conditions::PowerSource::Ac))
    }

    fn on_battery(&self) -> Arc<dyn app::ports::PowerSupply> {
        Self::saying(Ok(domain::execution::conditions::PowerSource::Battery))
    }

    fn without_battery(&self) -> Arc<dyn app::ports::PowerSupply> {
        Self::saying(Ok(domain::execution::conditions::PowerSource::Ac))
    }

    fn battery_not_discharging(&self) -> Arc<dyn app::ports::PowerSupply> {
        Self::saying(Ok(domain::execution::conditions::PowerSource::Ac))
    }

    fn unrecognized(&self) -> Arc<dyn app::ports::PowerSupply> {
        Self::saying(Err(app::ports::PlatformError::Unrecognized {
            from: "fake".to_owned(),
            detail: "Solar".to_owned(),
        }))
    }

    fn unreadable(&self) -> Arc<dyn app::ports::PowerSupply> {
        Self::saying(Err(app::ports::PlatformError::Unreadable {
            from: "fake".to_owned(),
            detail: "gone".to_owned(),
        }))
    }
}

/// The fake answers from its own memory.
struct FakeService(app::fakes::FakeServiceManager);

#[async_trait]
impl contract::service::ServiceHarness for FakeService {
    fn manager(&self) -> &dyn app::ports::ServiceManager {
        &self.0
    }

    fn programs(&self) -> [domain::service::ServicePath; 2] {
        [
            "/home/demo/bin/ladderback",
            "/opt/ladderback/bin/ladderback",
        ]
        .map(|path| domain::service::ServicePath::parse(std::path::Path::new(path)).unwrap())
    }

    async fn runs(&self) -> bool {
        self.0.runs()
    }

    fn file_text(&self) -> Option<String> {
        self.0.file_text()
    }
}

struct FakeKeyringReaches;

impl contract::keyring_reach::KeyringReachHarness for FakeKeyringReaches {
    fn platform(&self) -> Arc<dyn app::ports::KeyringPlatform> {
        Arc::new(app::fakes::FakeKeyringPlatform::new(
            domain::secrets::KeyringReach::WhileLoggedIn,
        ))
    }
}

#[test]
fn the_fake_keyring_platform_meets_the_keyring_reach_contract() {
    contract::keyring_reach::run(&FakeKeyringReaches);
}

#[tokio::test]
async fn the_fake_power_supply_meets_the_power_contract() {
    contract::power::run(&FakePowerHarness).await;
}

#[tokio::test]
async fn the_fake_power_supply_is_on_ac_power_until_told_otherwise() {
    use app::ports::PowerSupply;
    let power = app::fakes::FakePower::new();
    assert_eq!(power.asked(), 0);
    assert_eq!(
        power.source().await,
        Ok(domain::execution::conditions::PowerSource::Ac)
    );
    assert_eq!(power.asked(), 1);
    let _ = power.source().await;
    assert_eq!(power.asked(), 2);
}

/// The fake network, told what to say.
struct FakeNetworkHarness;

impl FakeNetworkHarness {
    fn saying(answer: Result<bool, app::ports::PlatformError>) -> Arc<dyn app::ports::Network> {
        let network = Arc::new(app::fakes::FakeNetwork::new());
        network.set(answer);
        network
    }
}

impl contract::network::NetworkHarness for FakeNetworkHarness {
    fn online(&self) -> Arc<dyn app::ports::Network> {
        Self::saying(Ok(true))
    }

    fn offline(&self) -> Arc<dyn app::ports::Network> {
        Self::saying(Ok(false))
    }

    fn only_loopback(&self) -> Arc<dyn app::ports::Network> {
        Self::saying(Ok(false))
    }

    fn unrecognized(&self) -> Arc<dyn app::ports::Network> {
        Self::saying(Err(app::ports::PlatformError::Unrecognized {
            from: "fake".to_owned(),
            detail: "maybe".to_owned(),
        }))
    }

    fn unreadable(&self) -> Arc<dyn app::ports::Network> {
        Self::saying(Err(app::ports::PlatformError::Unreadable {
            from: "fake".to_owned(),
            detail: "gone".to_owned(),
        }))
    }
}

#[tokio::test]
async fn the_fake_network_meets_the_network_contract() {
    contract::network::run(&FakeNetworkHarness).await;
}

/// The fake network link, told what to say.
struct FakeNetworkLinkHarness;

impl FakeNetworkLinkHarness {
    fn saying(
        answer: Result<domain::planning::Link, app::ports::PlatformError>,
    ) -> Arc<dyn app::ports::NetworkLink> {
        let link = Arc::new(app::fakes::FakeNetworkLink::new());
        link.set(answer);
        link
    }

    /// On Wi-Fi, with the name answering `answer`.
    fn named(
        answer: Result<Option<domain::planning::CurrentNetworkName>, app::ports::PlatformError>,
    ) -> Arc<dyn app::ports::NetworkLink> {
        let link = Arc::new(app::fakes::FakeNetworkLink::new());
        link.set(Ok(domain::planning::Link::WiFi));
        link.set_name(answer);
        link
    }
}

impl contract::network_link::NetworkLinkHarness for FakeNetworkLinkHarness {
    fn wired(&self) -> Arc<dyn app::ports::NetworkLink> {
        Self::saying(Ok(domain::planning::Link::Wired))
    }

    fn wifi(&self) -> Arc<dyn app::ports::NetworkLink> {
        Self::saying(Ok(domain::planning::Link::WiFi))
    }

    fn tunnel(&self) -> Arc<dyn app::ports::NetworkLink> {
        Self::saying(Ok(domain::planning::Link::Other))
    }

    fn no_route(&self) -> Arc<dyn app::ports::NetworkLink> {
        Self::saying(Ok(domain::planning::Link::NoRoute))
    }

    fn unrecognized(&self) -> Arc<dyn app::ports::NetworkLink> {
        Self::saying(Err(app::ports::PlatformError::Unrecognized {
            from: "fake".to_owned(),
            detail: "maybe".to_owned(),
        }))
    }

    fn unreadable(&self) -> Arc<dyn app::ports::NetworkLink> {
        Self::saying(Err(app::ports::PlatformError::Unreadable {
            from: "fake".to_owned(),
            detail: "gone".to_owned(),
        }))
    }

    fn on_network(&self, name: &str) -> Arc<dyn app::ports::NetworkLink> {
        Self::named(Ok(domain::planning::CurrentNetworkName::new(
            name.as_bytes(),
        )))
    }

    fn on_no_network(&self) -> Arc<dyn app::ports::NetworkLink> {
        Self::named(Ok(None))
    }

    fn name_hidden(&self) -> Arc<dyn app::ports::NetworkLink> {
        Self::named(Err(app::ports::PlatformError::Unrecognized {
            from: "fake".to_owned(),
            detail: "the name is hidden".to_owned(),
        }))
    }

    fn no_name_reader(&self) -> Arc<dyn app::ports::NetworkLink> {
        Self::named(Err(app::ports::PlatformError::Unreadable {
            from: "fake".to_owned(),
            detail: "no reader".to_owned(),
        }))
    }

    fn name_unrecognized(&self, _name: &str) -> Arc<dyn app::ports::NetworkLink> {
        Self::named(Err(app::ports::PlatformError::Unrecognized {
            from: "fake".to_owned(),
            detail: "two networks".to_owned(),
        }))
    }

    fn ipv4_only(&self) -> Arc<dyn app::ports::NetworkLink> {
        Self::saying(Ok(domain::planning::Link::WiFi))
    }

    fn ipv6_only(&self) -> Arc<dyn app::ports::NetworkLink> {
        Self::saying(Ok(domain::planning::Link::Wired))
    }

    fn both_on_network(&self, name: &str) -> Arc<dyn app::ports::NetworkLink> {
        self.on_network(name)
    }

    fn mixed(&self, name: &str) -> Arc<dyn app::ports::NetworkLink> {
        use domain::planning::{CurrentNetworkName, Family, InterfaceKind, Link};
        let link = Arc::new(app::fakes::FakeNetworkLink::new());
        link.set(Ok(Link::Mixed {
            ipv4: InterfaceKind::WiFi,
            ipv6: InterfaceKind::Wired,
        }));
        link.set_name_of(
            None,
            Err(app::ports::PlatformError::Unreadable {
                from: "fake".to_owned(),
                detail: "a mixed link".to_owned(),
            }),
        );
        link.set_name_of(
            Some(Family::Ipv4),
            Ok(CurrentNetworkName::new(name.as_bytes())),
        );
        link.set_name_of(Some(Family::Ipv6), Ok(None));
        link
    }

    /// The fake lists no routes: it says the link they make.
    fn carries_nothing(
        &self,
        _family: domain::planning::Family,
    ) -> Vec<Arc<dyn app::ports::NetworkLink>> {
        vec![self.wifi()]
    }
}

#[tokio::test]
async fn the_fake_network_link_meets_the_network_link_contract() {
    contract::network_link::run(&FakeNetworkLinkHarness).await;
}

#[tokio::test]
async fn the_fake_network_link_counts_each_reading() {
    let link = app::fakes::FakeNetworkLink::new();
    assert_eq!(
        app::ports::NetworkLink::link(&link).await,
        Ok(domain::planning::Link::Wired)
    );
    assert_eq!(link.asked(), 1);
}

#[tokio::test]
async fn the_fake_network_is_online_until_told_otherwise() {
    use app::ports::Network;
    let network = app::fakes::FakeNetwork::new();
    assert_eq!(network.asked(), 0);
    assert_eq!(network.is_online().await, Ok(true));
    assert_eq!(network.asked(), 1);
    let _ = network.is_online().await;
    assert_eq!(network.asked(), 2);
}

/// While the machine sleeps, wall-clock time moves on and monotonic time
/// stands still: a sleeper on the wall clock wakes, one on monotonic time
/// waits on for the rest of its time.
#[tokio::test]
async fn a_suspended_fake_clock_moves_only_its_wall_clock() {
    use futures::FutureExt;
    let clock = FakeClock::new(epoch());
    let monotonic = clock.monotonic();
    let mut on_the_wall = clock.sleep_until(epoch() + SignedDuration::from_mins(1));
    let mut monotonic_sleeper = clock.sleep(SignedDuration::from_mins(1));
    assert!((&mut on_the_wall).now_or_never().is_none());
    assert!((&mut monotonic_sleeper).now_or_never().is_none());

    clock.suspend(SignedDuration::from_hours(3));
    assert_eq!(clock.now(), epoch() + SignedDuration::from_hours(3));
    assert_eq!(clock.monotonic(), monotonic, "monotonic time stood still");
    assert!((&mut on_the_wall).now_or_never().is_some());
    assert!((&mut monotonic_sleeper).now_or_never().is_none());

    clock.advance(SignedDuration::from_secs(59));
    assert!((&mut monotonic_sleeper).now_or_never().is_none());
    clock.advance(SignedDuration::from_secs(1));
    assert!(monotonic_sleeper.now_or_never().is_some());
    assert_eq!(clock.monotonic(), monotonic + SignedDuration::from_mins(1));
}

/// An auto-advancing fake clock jumps straight to a monotonic sleeper's
/// time, as it does to a wall-clock deadline.
#[tokio::test]
async fn an_auto_advancing_fake_clock_jumps_to_a_monotonic_sleepers_time() {
    let clock = FakeClock::auto_advancing(epoch());
    clock.sleep(SignedDuration::from_mins(5)).await;
    assert_eq!(clock.now(), epoch() + SignedDuration::from_mins(5));
    assert_eq!(clock.monotonic(), SignedDuration::from_mins(5));
}

/// A fake clock gives way to its runtime on every 128th sleep in a row that
/// is over at once, as tokio's timers do once their task's budget is spent:
/// that sleep is pending once, then over. So a loop whose every sleep is
/// over at once still lets its runtime run a test's timeout. A sleep that
/// waits starts the count again.
#[tokio::test]
async fn a_fake_clock_gives_way_once_in_128_sleeps_over_at_once() {
    use futures::FutureExt;
    let clock = FakeClock::new(epoch());
    let over_at_once = |sleeps: usize| {
        for sleep in 1..=sleeps {
            assert!(
                clock.sleep_until(epoch()).now_or_never().is_some(),
                "sleep {sleep} in a row is over at once"
            );
        }
    };
    let gives_way = || {
        let mut sleeping = clock.sleep_until(epoch());
        assert!(
            (&mut sleeping).now_or_never().is_none(),
            "the 128th sleep gives way"
        );
        assert!(sleeping.now_or_never().is_some(), "then it is over");
    };
    over_at_once(127);
    gives_way();
    over_at_once(127);
    gives_way();

    over_at_once(100);
    assert!(
        clock
            .sleep(SignedDuration::from_secs(1))
            .now_or_never()
            .is_none()
    );
    over_at_once(127);
    gives_way();
}

#[tokio::test]
async fn in_memory_admin_password_meets_the_admin_password_contract() {
    contract::admin_password::run(&app::fakes::InMemoryAdminPassword::default()).await;
}

#[tokio::test]
async fn fake_service_manager_meets_the_service_manager_contract() {
    let harness = FakeService(app::fakes::FakeServiceManager::new(PathBuf::from(
        "/home/demo/.config/systemd/user/ladderback.service",
    )));
    contract::service::run(&harness).await;
}

/// Each `notices` a fake manager of its own; the steps after it ask the latest.
#[derive(Default)]
struct FakeNotices(Mutex<Option<Arc<app::fakes::FakeServiceNotices>>>);

impl FakeNotices {
    fn latest(&self) -> Arc<app::fakes::FakeServiceNotices> {
        Arc::clone(self.0.lock().unwrap().as_ref().expect("notices were made"))
    }
}

impl contract::service_notices::ServiceNoticesHarness for FakeNotices {
    fn notices(&self, watchdog: Option<SignedDuration>) -> Arc<dyn app::ports::ServiceNotices> {
        let notices = Arc::new(app::fakes::FakeServiceNotices::new(watchdog));
        *self.0.lock().unwrap() = Some(Arc::clone(&notices));
        notices
    }

    fn heard(&self) -> Vec<app::ports::Notice> {
        self.latest().heard()
    }

    fn go_away(&self) {
        self.latest().go_away();
    }

    fn come_back(&self) {
        self.latest().come_back();
    }
}

#[test]
fn fake_service_notices_meet_the_service_notices_contract() {
    contract::service_notices::run(&FakeNotices::default());
}

/// Channels for the recording fake: each URL is fresh, and one that doesn't
/// accept is told to fail as its behavior says.
#[derive(Default)]
struct FakeNotifierHarness {
    notifier: app::fakes::RecordingNotifier,
    next: AtomicUsize,
}

#[async_trait]
impl contract::notifier::NotifierHarness for FakeNotifierHarness {
    fn notifier(&self) -> &dyn app::ports::Notifier {
        &self.notifier
    }

    fn url(
        &self,
        kind: domain::notifications::ChannelKind,
        behavior: contract::notifier::Behavior,
    ) -> String {
        use app::ports::NotifyError;
        use contract::notifier::Behavior;
        let number = self.next.fetch_add(1, Ordering::Relaxed);
        let url = format!("http://127.0.0.1/{}/{number}", kind.name());
        let failure = match behavior {
            Behavior::Accepts => None,
            Behavior::Refuses => Some(NotifyError::Unreachable),
            Behavior::Hangs => Some(NotifyError::TimedOut),
            Behavior::Answers(status) if (200..300).contains(&status) => None,
            Behavior::Answers(status) => Some(NotifyError::Rejected { status }),
        };
        if let Some(error) = failure {
            self.notifier.fail_at(&url, error);
        }
        url
    }

    async fn received(&self) -> Vec<contract::notifier::Received> {
        use app::ports::{Credentials, Message};
        use contract::notifier::{Received, ReceivedAuth};
        use domain::notifications::ChannelKind;
        self.notifier
            .delivered()
            .into_iter()
            .map(|notification| {
                let kind = notification.destination.kind;
                let pinged = kind == ChannelKind::Healthchecks;
                Received {
                    kind,
                    ping: pinged.then(|| notification.event.kind.ping()),
                    event: if pinged {
                        String::new()
                    } else {
                        notification.event.kind.name().to_owned()
                    },
                    message: match notification.message {
                        Message::Default => {
                            format!("default text of {}", notification.event.kind.name())
                        }
                        Message::Custom(text) => text,
                    },
                    auth: notification.destination.auth.map(|auth| match auth {
                        Credentials::Bearer(token) => {
                            ReceivedAuth::Bearer(token.expose().to_owned())
                        }
                        Credentials::Basic { username, password } => ReceivedAuth::Basic {
                            username: username.as_str().to_owned(),
                            password: password.expose().to_owned(),
                        },
                    }),
                }
            })
            .collect()
    }
}

#[tokio::test]
async fn the_recording_notifier_meets_the_notifier_contract() {
    contract::notifier::run(&FakeNotifierHarness::default()).await;
}

/// The in-memory configuration as both ports; a hand edit edits its
/// comment.
#[derive(Default)]
struct InMemoryDrafts(Mutex<Option<Arc<InMemoryConfigStore>>>);

#[async_trait]
impl contract::config_drafts::DraftsHarness for InMemoryDrafts {
    async fn empty(
        &self,
    ) -> (
        Arc<dyn app::ports::ConfigStore>,
        Arc<dyn app::ports::ConfigDrafts>,
    ) {
        let store = Arc::new(InMemoryConfigStore::new());
        *self.0.lock().unwrap() = Some(Arc::clone(&store));
        (store.clone(), store)
    }

    async fn edit_by_hand(&self) {
        let store = self.0.lock().unwrap().clone().expect("a store was opened");
        store.edit_comment("edited by hand");
    }
}

#[tokio::test]
async fn in_memory_config_store_meets_the_config_drafts_contract() {
    contract::config_drafts::run(&InMemoryDrafts::default()).await;
}

/// Builds each case's tree in memory, under `/srv/demo`.
struct InMemoryTrees;

impl contract::walk::WalkHarness for InMemoryTrees {
    fn tree(
        &self,
        files: &[(&str, u64)],
    ) -> (Arc<dyn app::ports::WalkSources>, domain::planning::Source) {
        let root = "/srv/demo";
        let mut entries = Vec::new();
        for (path, size) in files {
            let mut folder = root.to_owned();
            let mut parts: Vec<&str> = path.split('/').collect();
            let name = parts.pop().unwrap_or_default();
            for part in parts {
                folder = format!("{folder}/{part}");
                if !entries.iter().any(|(path, _)| *path == folder) {
                    entries.push((folder.clone(), None));
                }
            }
            entries.push((format!("{folder}/{name}"), Some(*size)));
        }
        (
            Arc::new(app::fakes::InMemoryTree::new(entries)),
            domain::planning::Source::parse(root).expect("a source"),
        )
    }
}

#[tokio::test]
async fn in_memory_tree_meets_the_walk_contract() {
    contract::walk::run(&InMemoryTrees).await;
}

/// Builds each case's repository in memory: the fake reads none, so the
/// snapshots are made up, one a day apart, and the access points nowhere.
struct FakeRetentionHarness;

#[async_trait]
impl contract::retention::RetentionHarness for FakeRetentionHarness {
    async fn repository(&self, count: usize) -> contract::retention::Repository {
        let newest = Timestamp::from_second(1_800_000_000).unwrap();
        let snapshots = (0..count)
            .map(|number| domain::maintenance::Snapshot {
                id: domain::SnapshotId::parse(&format!("{:064x}", number + 1)).unwrap(),
                time: newest - SignedDuration::from_hours(24 * i64::try_from(number).unwrap()),
                offset: domain::Offset::UTC,
                hostname: "demo-host".to_owned(),
                label: String::new(),
                tags: Vec::new(),
                paths: vec!["/srv/demo".to_owned()],
            })
            .collect();
        contract::retention::Repository {
            retention: Arc::new(app::fakes::FakeRetention),
            access: app::ports::RepositoryAccess {
                repository: "/srv/demo/repo".to_owned(),
                repo_hot: None,
                password: domain::secrets::SecretValue::new("demo-password"),
                options: Default::default(),
                options_hot: Default::default(),
                options_cold: Default::default(),
                secrets: Vec::new(),
                id: None,
                entry: None,
            },
            snapshots,
        }
    }
}

#[tokio::test]
async fn the_fake_retention_meets_the_retention_contract() {
    contract::retention::run(&FakeRetentionHarness).await;
}

/// Builds each case's disk in memory, under `/srv/demo`: the fake reads no
/// disk, so it has no folders to make.
struct FakeDisks;

impl contract::sources::SourcesHarness for FakeDisks {
    fn disk(
        &self,
        _folders: &[&str],
    ) -> (
        Arc<dyn app::ports::NormalizeSources>,
        domain::planning::Source,
    ) {
        (
            Arc::new(app::fakes::FakeSources),
            domain::planning::Source::parse("/srv/demo").unwrap(),
        )
    }
}

#[tokio::test]
async fn the_fake_sources_meet_the_sources_contract() {
    contract::sources::run(&FakeDisks).await;
}

struct FakeMachines;

impl contract::this_machine::ThisMachineHarness for FakeMachines {
    fn on(&self, identifier: Option<&str>) -> Arc<dyn app::ports::ThisMachine> {
        Arc::new(app::fakes::FakeThisMachine::new(identifier))
    }
}

#[test]
fn the_fake_machine_meets_the_this_machine_contract() {
    contract::this_machine::run(&FakeMachines);
}

/// The in-memory outbox: a new one for each `empty`, and the same one again
/// for `reopened`, as the real store's file outlives its handle.
#[derive(Default)]
struct InMemoryOutboxes(Mutex<Option<Arc<app::fakes::InMemoryOutbox>>>);

#[async_trait]
impl contract::outbox::OutboxHarness for InMemoryOutboxes {
    async fn empty(&self) -> Arc<dyn app::ports::Outbox> {
        let epoch = domain::fleet::OutboxEpoch::from_uuid(domain::Uuid::from_u128(0x0e));
        let outbox = Arc::new(app::fakes::InMemoryOutbox::new(epoch));
        *self.0.lock().unwrap() = Some(Arc::clone(&outbox));
        outbox
    }

    async fn reopened(&self) -> Arc<dyn app::ports::Outbox> {
        self.0
            .lock()
            .unwrap()
            .clone()
            .expect("an outbox was opened")
    }
}

#[tokio::test]
async fn in_memory_outbox_meets_the_outbox_contract() {
    contract::outbox::run(&InMemoryOutboxes::default()).await;
}

/// The hub's reports in memory, kept for `reopened` as with the outbox.
#[derive(Default)]
struct InMemoryInboxes(Mutex<Option<Arc<app::fakes::InMemoryReportInbox>>>);

#[async_trait]
impl contract::outbox::ReportInboxHarness for InMemoryInboxes {
    async fn empty(&self) -> Arc<dyn app::ports::ReportInbox> {
        let inbox = Arc::new(app::fakes::InMemoryReportInbox::default());
        *self.0.lock().unwrap() = Some(Arc::clone(&inbox));
        inbox
    }

    async fn reopened(&self) -> Arc<dyn app::ports::ReportInbox> {
        self.0.lock().unwrap().clone().expect("an inbox was opened")
    }
}

#[tokio::test]
async fn in_memory_report_inbox_meets_the_report_inbox_contract() {
    contract::outbox::run_inbox(&InMemoryInboxes::default()).await;
}

/// The hub's registry of maintenance owners in memory, kept for `reopened`
/// as with the outbox, and the machines it asks whether one is approved,
/// the suite's machines approved in each new one.
#[derive(Default)]
struct InMemoryOwners(Mutex<Option<OpenedOwners>>);

/// A registry of maintenance owners in memory, and its machines.
type OpenedOwners = (
    Arc<app::fakes::InMemoryOwnershipRegistry>,
    Arc<app::fakes::InMemoryAgentRegistry>,
);

impl InMemoryOwners {
    fn opened(&self) -> OpenedOwners {
        self.0
            .lock()
            .unwrap()
            .clone()
            .expect("a registry was opened")
    }
}

/// The record of the suite's machine `agent`, in `status`.
fn suite_machine(
    agent: domain::AgentId,
    status: domain::fleet::AgentStatus,
) -> domain::fleet::AgentRecord {
    let n = u8::try_from(agent.as_uuid().as_u128()).unwrap();
    domain::fleet::AgentRecord {
        agent_id: agent,
        key: domain::fleet::PublicKey::from_bytes([n; 32]).unwrap(),
        hostname: domain::fleet::Hostname::parse(&format!("machine-{n}")).unwrap(),
        status,
        counter: 1,
        last_seen: domain::Timestamp::UNIX_EPOCH,
        zone: None,
        version: None,
    }
}

#[async_trait]
impl contract::ownership_registry::OwnershipRegistryHarness for InMemoryOwners {
    async fn empty(&self) -> Arc<dyn app::ports::OwnershipRegistry> {
        let agents = Arc::new(app::fakes::InMemoryAgentRegistry::new());
        for agent in contract::ownership_registry::machines() {
            agents.hold(suite_machine(
                agent,
                domain::fleet::AgentStatus::Approved {
                    at: domain::Timestamp::UNIX_EPOCH,
                },
            ));
        }
        let registry =
            Arc::new(app::fakes::InMemoryOwnershipRegistry::new().with_agents(agents.clone()));
        *self.0.lock().unwrap() = Some((Arc::clone(&registry), agents));
        registry
    }

    async fn reopened(&self) -> Arc<dyn app::ports::OwnershipRegistry> {
        self.opened().0
    }

    async fn remove(&self, agent: domain::AgentId) {
        let (registry, agents) = self.opened();
        registry.forget(agent);
        let n = u8::try_from(agent.as_uuid().as_u128()).unwrap();
        let removed = app::ports::AgentRegistry::remove(
            agents.as_ref(),
            agent,
            domain::fleet::PublicKey::from_bytes([n; 32]).unwrap(),
            domain::fleet::Leaving::Removed,
            domain::Timestamp::UNIX_EPOCH,
        )
        .await
        .expect("the registry answers");
        assert!(removed.is_ok(), "{removed:?}");
    }

    async fn pend(&self, agent: domain::AgentId) {
        self.opened()
            .1
            .hold_pending(agent, domain::Timestamp::UNIX_EPOCH);
    }
}

#[tokio::test]
async fn in_memory_ownership_registry_meets_the_ownership_registry_contract() {
    contract::ownership_registry::run(&InMemoryOwners::default()).await;
}

/// A machine's lease cache in memory, kept for `reopened` as with the
/// outbox.
#[derive(Default)]
struct InMemoryLeases(Mutex<Option<Arc<app::fakes::InMemoryLeaseCache>>>);

#[async_trait]
impl contract::lease_cache::LeaseCacheHarness for InMemoryLeases {
    async fn empty(&self) -> Arc<dyn app::ports::LeaseCache> {
        let cache = Arc::new(app::fakes::InMemoryLeaseCache::default());
        *self.0.lock().unwrap() = Some(Arc::clone(&cache));
        cache
    }

    async fn reopened(&self) -> Arc<dyn app::ports::LeaseCache> {
        self.0.lock().unwrap().clone().expect("a cache was opened")
    }

    async fn damage_hold(&self, damage: app::fakes::HoldDamage) {
        self.0
            .lock()
            .unwrap()
            .as_ref()
            .expect("a cache was opened")
            .damage_hold(damage);
    }
}

#[tokio::test]
async fn in_memory_lease_cache_meets_the_lease_cache_contract() {
    contract::lease_cache::run(&InMemoryLeases::default()).await;
}

/// A machine's command ledger in memory, kept for `reopened` as with the
/// lease cache.
#[derive(Default)]
struct InMemoryCommands(Mutex<Option<Arc<app::fakes::InMemoryCommandLedger>>>);

#[async_trait]
impl contract::command_ledger::CommandLedgerHarness for InMemoryCommands {
    async fn empty(&self) -> Arc<dyn app::ports::CommandLedger> {
        let ledger = Arc::new(app::fakes::InMemoryCommandLedger::default());
        *self.0.lock().unwrap() = Some(Arc::clone(&ledger));
        ledger
    }

    async fn reopened(&self) -> Arc<dyn app::ports::CommandLedger> {
        self.0.lock().unwrap().clone().expect("a ledger was opened")
    }
}

#[tokio::test]
async fn in_memory_command_ledger_meets_the_command_ledger_contract() {
    contract::command_ledger::run(&InMemoryCommands::default()).await;
}

/// The markers of the prunes that are deleting, in memory, kept for
/// `reopened` as with the command ledger.
#[derive(Default)]
struct InMemoryDeletions(Mutex<Option<Arc<app::fakes::InMemoryDeletionGuard>>>);

#[async_trait]
impl contract::deletion_guard::DeletionGuardHarness for InMemoryDeletions {
    async fn empty(&self) -> Arc<dyn app::ports::DeletionGuard> {
        let guard = Arc::new(app::fakes::InMemoryDeletionGuard::default());
        *self.0.lock().unwrap() = Some(Arc::clone(&guard));
        guard
    }

    async fn reopened(&self) -> Arc<dyn app::ports::DeletionGuard> {
        self.0.lock().unwrap().clone().expect("a guard was opened")
    }

    async fn worker_holds(&self, operation: domain::OperationId) -> Box<dyn Send> {
        let guard = self.0.lock().unwrap().clone().expect("a guard was opened");
        guard.hold(operation);
        Box::new(Released(guard, operation))
    }

    async fn unopenable_hold(&self, operation: domain::OperationId) {
        let guard = self.0.lock().unwrap().clone().expect("a guard was opened");
        guard.unopenable(operation);
    }
}

/// Lets go of a prune's hold on the fake when dropped, as its worker's exit
/// does.
struct Released(Arc<app::fakes::InMemoryDeletionGuard>, domain::OperationId);

impl Drop for Released {
    fn drop(&mut self) {
        self.0.release(self.1);
    }
}

#[tokio::test]
async fn in_memory_deletion_guard_meets_the_deletion_guard_contract() {
    contract::deletion_guard::run(&InMemoryDeletions::default()).await;
}

#[tokio::test]
async fn in_memory_deletion_guard_meets_the_pairing_attempt_contract() {
    contract::deletion_guard::run_attempts(&InMemoryDeletions::default()).await;
}

/// The fake priority port, with process 1 alive and process 2 gone: any
/// number names a process to the fake.
struct FakePriorities(app::fakes::FakeProcessPriority);

impl contract::process_priority::ProcessPriorityHarness for FakePriorities {
    fn port(&self) -> &dyn app::ports::ProcessPriority {
        &self.0
    }

    fn live(&self) -> u32 {
        1
    }

    fn gone(&self) -> u32 {
        2
    }

    fn starting_nice(&self) -> u8 {
        0
    }
}

#[test]
fn fake_process_priority_meets_the_process_priority_contract() {
    let fake = app::fakes::FakeProcessPriority::default();
    fake.gone(2);
    contract::process_priority::run(&FakePriorities(fake));
}

/// What the fake does beyond the contract, which the adapters' tests rely
/// on: it refuses every part the real adapter asks for on the fake's
/// platform once told to, and remembers each call.
#[test]
fn the_refusing_fake_refuses_every_part_linux_asks_for_and_remembers_each_call() {
    use app::ports::{PriorityPart, PriorityRefusal, ProcessPriority, RefusalReason};
    use domain::planning::{BackgroundWork, Nice, Priority};

    let fake = app::fakes::FakeProcessPriority::refusing();
    let refused = |part| PriorityRefusal {
        part,
        reason: RefusalReason::Refused,
        detail: "Operation not permitted".to_owned(),
    };
    let backup = Priority::Background.lowering(BackgroundWork::Backup);
    let maintenance = Priority::Background.lowering(BackgroundWork::Maintenance);
    let both = [
        refused(PriorityPart::Processor),
        refused(PriorityPart::Disk),
    ];
    assert_eq!(fake.lower(7, backup), both);
    assert_eq!(fake.lower(7, maintenance), both);
    let five = Priority::Nice(Nice::new(5).unwrap()).lowering(BackgroundWork::Maintenance);
    assert_eq!(fake.lower(8, five), [refused(PriorityPart::Processor)]);
    assert_eq!(fake.asked(), [(7, backup), (7, maintenance), (8, five)]);
    fake.gone(9);
    assert_eq!(
        fake.lower(9, five),
        [PriorityRefusal {
            part: PriorityPart::Processor,
            reason: RefusalReason::Refused,
            detail: "No such process".to_owned(),
        }]
    );
}

/// A start the refusing fake is asked for has nothing before the command,
/// and refuses each part asked for, as where a tool isn't installed.
#[test]
fn the_refusing_fake_starts_a_command_as_it_is_and_refuses_every_part() {
    use app::ports::{LoweredStart, PriorityPart, PriorityRefusal, ProcessPriority, RefusalReason};
    use domain::planning::{BackgroundWork, Priority};

    let refused = |part| PriorityRefusal {
        part,
        reason: RefusalReason::ToolMissing,
        detail: "the tool isn't installed".to_owned(),
    };
    assert_eq!(
        app::fakes::FakeProcessPriority::refusing()
            .start_lowered(Priority::Background.lowering(BackgroundWork::Backup)),
        LoweredStart {
            prefix: Vec::new(),
            refused: vec![
                refused(PriorityPart::Processor),
                refused(PriorityPart::Disk)
            ],
        }
    );
}

/// On macOS, an idle disk is the background policy, and maintenance's disk
/// asks for nothing: there is no best-effort level (decision 209).
#[test]
fn the_refusing_fake_on_macos_refuses_the_background_policy_for_a_backup_alone() {
    use app::fakes::{FakePlatform, FakeProcessPriority};
    use app::ports::{PriorityPart, PriorityRefusal, ProcessPriority, RefusalReason};
    use domain::planning::{BackgroundWork, Priority};

    let fake = FakeProcessPriority::refusing().on(FakePlatform::MacOs);
    let refused = |part| PriorityRefusal {
        part,
        reason: RefusalReason::Refused,
        detail: "Operation not permitted".to_owned(),
    };
    assert_eq!(
        fake.lower(7, Priority::Background.lowering(BackgroundWork::Backup)),
        [
            refused(PriorityPart::Processor),
            refused(PriorityPart::BackgroundPolicy)
        ]
    );
    assert_eq!(
        fake.lower(
            7,
            Priority::Background.lowering(BackgroundWork::Maintenance)
        ),
        [refused(PriorityPart::Processor)]
    );
}

/// A fake daemon for each call, kept so the harness can act on the last.
#[derive(Default)]
struct FakeDaemons(Mutex<Option<Arc<app::fakes::FakeDaemonFeed>>>);

impl FakeDaemons {
    fn daemon(&self) -> Arc<app::fakes::FakeDaemonFeed> {
        let daemon = Arc::new(app::fakes::FakeDaemonFeed::new(
            tray_build(),
            tray_status(),
            Arc::new(FakeClock::new(epoch())),
        ));
        *self.0.lock().unwrap() = Some(daemon.clone());
        daemon
    }

    fn last(&self) -> Arc<app::fakes::FakeDaemonFeed> {
        self.0.lock().unwrap().clone().expect("a daemon answers")
    }
}

fn tray_build() -> domain::desktop::builds::Build {
    domain::desktop::builds::Build {
        version: domain::updates::Version::parse("0.6.0").unwrap(),
        commit: Some(domain::desktop::builds::Commit::parse("3f937cf").unwrap()),
        dirty: false,
        release: true,
    }
}

/// The backup the answering daemon runs.
fn tray_backup() -> domain::OperationId {
    domain::OperationId::from_uuid(domain::Uuid::from_u128(1))
}

/// The status the harness's daemon shows: `home` last failed, and its
/// backup runs.
fn tray_status() -> domain::desktop::tray_state::DaemonStatus {
    use domain::desktop::tray_state::{Live, LiveOperation, PlanReading};
    domain::desktop::tray_state::DaemonStatus {
        plans: vec![PlanReading {
            plan: domain::PlanId::parse("home").unwrap(),
            state: Some(domain::execution::plan_state::PlanState::Failed),
        }],
        operations: vec![LiveOperation {
            operation: tray_backup(),
            kind: domain::execution::OperationKind::Backup,
            live: Live::Running,
        }],
        unreadable_repositories: Vec::new(),
        repository_attention: Vec::new(),
        skipped_maintenance: Vec::new(),
        full_disk_access: None,
        review_at: None,
    }
}

#[async_trait]
impl contract::daemon_feed::DaemonFeedHarness for FakeDaemons {
    async fn answering(
        &self,
    ) -> (
        Arc<dyn app::ports::DaemonFeed>,
        domain::desktop::builds::Build,
        domain::OperationId,
    ) {
        (self.daemon(), tray_build(), tray_backup())
    }

    async fn report_progress(&self) {
        self.last().progress(
            tray_backup(),
            domain::desktop::tray_state::Progress {
                done: 40,
                total: Some(100),
                unit: domain::desktop::tray_state::ProgressUnit::Count,
            },
        );
    }

    async fn garbling(&self) -> Arc<dyn app::ports::DaemonFeed> {
        let daemon = self.daemon();
        daemon.garble_status();
        daemon
    }

    async fn change(&self) {
        let mut status = tray_status();
        status.full_disk_access = Some(FullDiskAccess::Missing);
        self.last().change(status);
    }

    async fn add_plan(&self) -> domain::PlanId {
        let plan = domain::PlanId::parse("docs").unwrap();
        self.last().add_plan(
            plan.clone(),
            Some(domain::execution::plan_state::PlanState::Ok),
        );
        plan
    }

    async fn queue_operation(&self) -> domain::OperationId {
        let operation = domain::OperationId::from_uuid(domain::Uuid::from_u128(2));
        self.last()
            .queue_operation(operation, domain::execution::OperationKind::Prune);
        operation
    }

    async fn check_full_disk_access(&self) -> FullDiskAccess {
        self.last().check_full_disk_access(FullDiskAccess::Missing);
        FullDiskAccess::Missing
    }

    async fn skip_scheduled_maintenance(&self) -> domain::desktop::tray_state::SkippedMaintenance {
        let repository = domain::RepositoryAlias::parse("nas").unwrap();
        let kind = domain::planning::ScheduledMaintenance::Prune;
        self.last()
            .skip_scheduled_maintenance(repository.clone(), kind);
        domain::desktop::tray_state::SkippedMaintenance { repository, kind }
    }

    async fn stop(&self) {
        self.last().stop();
    }

    async fn stopped(&self) -> Arc<dyn app::ports::DaemonFeed> {
        let daemon = self.daemon();
        daemon.stop();
        daemon
    }

    async fn refusing(&self) -> Arc<dyn app::ports::DaemonFeed> {
        let daemon = self.daemon();
        daemon.refuse_access();
        daemon
    }
}

#[tokio::test]
async fn fake_daemon_feed_meets_the_daemon_feed_contract() {
    contract::daemon_feed::run(&FakeDaemons::default()).await;
}

/// The fake data folder, told who holds it and which process its service
/// runs; it keeps the free one it gave last, to take its lock.
#[derive(Default)]
struct FakeDataFolders(Mutex<Option<Arc<app::fakes::FakeDataFolderHolder>>>);

impl contract::data_folder_holder::DataFolderHolderHarness for FakeDataFolders {
    fn free(&self) -> Arc<dyn app::ports::DataFolderHolder> {
        let holder = Arc::new(app::fakes::FakeDataFolderHolder::new(
            domain::desktop::not_answering::LockHolder::Free,
        ));
        *self.0.lock().unwrap() = Some(holder.clone());
        holder
    }

    fn take_free(&self) -> bool {
        let holder = self.0.lock().unwrap().clone().expect("a free data folder");
        holder.take(domain::desktop::not_answering::ProcessId::new(4300))
    }

    fn held(
        &self,
    ) -> (
        Arc<dyn app::ports::DataFolderHolder>,
        domain::desktop::not_answering::ProcessId,
    ) {
        let process = domain::desktop::not_answering::ProcessId::new(4242);
        let holder = app::fakes::FakeDataFolderHolder::new(
            domain::desktop::not_answering::LockHolder::Held {
                process: Some(process),
                since: Some(epoch()),
            },
        );
        (Arc::new(holder), process)
    }

    fn unreadable(&self) -> Arc<dyn app::ports::DataFolderHolder> {
        Arc::new(app::fakes::FakeDataFolderHolder::new(
            domain::desktop::not_answering::LockHolder::Unreadable,
        ))
    }

    fn service_running(
        &self,
    ) -> (
        Arc<dyn app::ports::DataFolderHolder>,
        domain::desktop::not_answering::ProcessId,
    ) {
        let process = domain::desktop::not_answering::ProcessId::new(4100);
        let holder =
            app::fakes::FakeDataFolderHolder::new(domain::desktop::not_answering::LockHolder::Free);
        holder.set_service(Some(process));
        (Arc::new(holder), process)
    }
}

#[tokio::test]
async fn fake_data_folder_holder_meets_the_data_folder_holder_contract() {
    contract::data_folder_holder::run(&FakeDataFolders::default()).await;
}
