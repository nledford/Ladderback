//! The daemon's start-up (technical design §4.2, §9): the hold on the data
//! folder, the configuration and the store read once, every adapter built
//! and handed to the router, and the work that no request starts.

use api::{MsgArg, WarningCode};
use app::conditions::NameWatch;
use app::daily_copy::KeepDailyCopy;
use app::data_folder::CopyBeforeBackup;
use app::event_bus::{BroadcastEventBus, CoalescingEventBus};
use app::full_disk_access::{FullDiskAccessCheck, StartNote};
use app::locations::{ChooseLocation, LocationReport};
use app::notifications::{Notify, Report};
use app::overdue::TellOverdue;
use app::ports::DELIVERY_TIMEOUT;
use app::ports::{
    Clock, ConfigError, ConfigStore, DailyCopy, DailyCopyError, Engine, EventBus, Network,
    NormalizeSources, OperationRecord, OperationStore, PowerSupply, RELEASE_TIMEOUT, Random,
    ReleaseFeed, ReleaseFeedError, ScheduleStore,
};
use app::queue::{MaintenanceQueue, RunQueue};
use app::reads::ReadTurns;
use app::recovery::RecoverOperations;
use app::repositories::{ConfigWrites, RecordOpened, Recording};
use app::schedule::{PlanRuns, Scheduler};
use app::secrets::ResolveRepository;
use app::updates::{CheckForUpdates, ReleaseCheckReport, UpdateNotice};
use async_trait::async_trait;
use config_adapter::FileConfigStore;
use domain::RepositoryId;
use domain::execution::data_folder::{DATABASE_FILE, DataFolder};
use domain::execution::locations::LocationOutcome;
use domain::planning::{NotRecorded, RestoreFolder};
use domain::updates::Version;
use engine::{Recorded, RemovedKind, WorkerEngine};
use hooks::ProcessHookRunner;
use http_adapter::{AppState, Catalog, Operations, Plans, Repositories, SignIn};
use l10n::{MessageId, msg};
use notify_adapter::HttpNotifier;
use platform::SystemClock;
use platform::admin_password::FileAdminPassword;
use platform::data_dir_lock::{DataDirLock, LOCK_FILE, LockError};
use platform::random::OsRandom;
use platform::{agent_id, dirs};
use releases_adapter::GitHubReleases;
use secrets::SystemSecrets;
use std::collections::BTreeSet;
use std::sync::Arc;
use store::{OpenError, SqliteStore};

use super::catalog::{ConfigCatalog, Paired};
use super::key_files::KeyFilesLeftOut;
use super::plan_runner::PlanRunner;
use super::repositories::RepositoryService;
use super::{
    CancelRegistry, Daemon, EventEngine, OperationLog, Refused, SignInDecided, downloads, dry_runs,
    exposed_args, inline_secret_warnings, log_secret_warning, never_matching_glob_warnings,
    new_operation, plain, plans, profiles, proposals, restores, runs, text,
};
use app::ports::config_unusable;

mod background;
mod cache;
mod checks;
mod logging;
mod paths;
mod refusals;

#[cfg(test)]
pub(super) use background::resume_queued;
pub(crate) use background::{Background, RunConditions};
pub(crate) use cache::workers_cache;
pub(crate) use checks::daemon_resolve;
pub(crate) use logging::{log_location, log_recording, report_line};
pub(crate) use paths::lock_refused;
pub(crate) use refusals::{config_refused, log_refused, recovery_refused, store_refused};

use background::{RELEASES_URL_VARIABLE, log_backup_copy, releases};
use cache::{recorded_repositories, renew_claims_hourly, tidy_workers_cache};
use checks::{
    full_disk_access_over, log_old_hub_gone, machine_checked, maintenance_leases, notify_over,
    restore_sessions,
};
use logging::{log_baseline_copy, log_inline_secrets, log_never_matching_globs};
use paths::deletion_holds;

/// The refusal of a data folder another process holds, named and unnamed. On
/// Linux and macOS that process may be the installed service, which its
/// manager starts again once killed (#1035): the message names the manager's
/// stop and `remove-service`.
#[cfg(target_os = "linux")]
pub(crate) const DATA_DIR_IN_USE: [MessageId; 2] = [
    msg::CLI_DATA_DIR_IN_USE_SYSTEMD,
    msg::CLI_DATA_DIR_IN_USE_UNNAMED_SYSTEMD,
];
#[cfg(target_os = "macos")]
pub(crate) const DATA_DIR_IN_USE: [MessageId; 2] = [
    msg::CLI_DATA_DIR_IN_USE_LAUNCHD,
    msg::CLI_DATA_DIR_IN_USE_UNNAMED_LAUNCHD,
];
#[cfg(not(any(target_os = "linux", target_os = "macos")))]
pub(crate) const DATA_DIR_IN_USE: [MessageId; 2] =
    [msg::CLI_DATA_DIR_IN_USE, msg::CLI_DATA_DIR_IN_USE_UNNAMED];

/// How long the daemon waits on one look at a plan's sources for its globs
/// (#510): a source on a mount that stopped answering is then read as
/// written, and holds nothing, so neither the daemon's start nor the plans
/// list waits on it.
const SOURCES_LOOK_LIMIT: std::time::Duration = std::time::Duration::from_secs(1);

/// `S`, with each look at the disk given up after its limit, as one that
/// can't be resolved.
pub(super) struct WithinLimit<S>(pub(super) S, pub(super) std::time::Duration);

#[async_trait]
impl<S: NormalizeSources> NormalizeSources for WithinLimit<S> {
    async fn normalized(
        &self,
        sources: &[domain::planning::Source],
    ) -> Result<Vec<domain::planning::Source>, app::ports::SourcesError> {
        tokio::time::timeout(self.1, self.0.normalized(sources))
            .await
            .unwrap_or_else(|_| {
                Err(app::ports::SourcesError::Unreadable {
                    detail: format!("no answer within {:?}", self.1),
                })
            })
    }
}

/// What the daemon's router runs against (§4.2), with `sign_in` deciding who
/// may use it, or why it cannot; who can reach it is set by the caller once
/// the `[serve]` table it hands back is read (§16, decision 167). With
/// sign-in on, the sessions draw their
/// tokens from `random`, and the API tokens are kept in the daemon's store.
/// A restart is offered when `service_managed`: a service manager runs the
/// daemon, and starts it again once it exits (decision 94).
pub(crate) async fn daemon(
    sign_in: SignInDecided,
    random: Arc<dyn Random>,
    service_managed: bool,
    logs: crate::Logs,
) -> Result<Daemon, Refused> {
    let mut daemon = daemon_at(dirs::config_dir(), dirs::data_dir(), dirs::cache_dir()).await?;
    // The one the daemon's log feeds, masked as the log is (I4, #618).
    daemon.state.recent_log = logs.recent;
    // Each run's lines, which the daemon's log hands over as it writes
    // them, kept by a writer of their own, outside any run (decision 204).
    tokio::spawn(
        app::run_log::RunLogWriter {
            queue: logs.runs,
            store: Arc::<SqliteStore>::clone(&daemon.log.store),
            clock: Arc::new(SystemClock),
            refused: Arc::new(|error| {
                log::warn!("a run's log lines could not be kept: {error:?}");
            }),
        }
        .run(),
    );
    daemon.state.restart = http_adapter::Restart::new(
        service_managed,
        Arc::new(runs::Work {
            queue: Arc::clone(&daemon.background.runner.queue),
            maintenance: Arc::clone(&daemon.background.runner.maintenance_queue),
            runs: daemon.background.runs(),
        }),
    );
    daemon.state.sign_in = match sign_in {
        SignInDecided::Off(kept) => SignIn::Off {
            password: kept,
            sessions: Arc::<SqliteStore>::clone(&daemon.log.store),
        },
        SignInDecided::On(password) => {
            let access = Arc::new(app::access::Access::new(
                password,
                Arc::clone(&random),
                Arc::new(SystemClock),
                Arc::<SqliteStore>::clone(&daemon.log.store),
                Arc::<SqliteStore>::clone(&daemon.log.store),
            ));
            restore_sessions(&access).await;
            SignIn::On(access)
        }
    };
    // A restore's and a proposal's step-up follow the sign-in just decided,
    // their one source: the admin password, in the sign-in waits, with
    // sign-in on (§10.4; decision 89, point 6).
    daemon.state.restores = Arc::new(restores::RestoreService::new(
        &daemon.background.runner,
        daemon.background.restore_folder.clone(),
        &daemon.state.sign_in,
    ));
    daemon.state.proposals = Arc::new(proposals::ProposalService::new(
        &daemon.background.proposals,
        &daemon.state.sign_in,
        daemon.background.runner.maintenance(),
    ));
    // So is a download's, its tickets drawn from the daemon's one source.
    daemon.state.downloads = Arc::new(downloads::DownloadService::new(
        &daemon.background.runner,
        &daemon.state.sign_in,
        random,
        Arc::new(SystemClock),
    ));
    daemon.background.releases = releases(std::env::var_os(RELEASES_URL_VARIABLE));
    Ok(daemon)
}

/// [`daemon`] with the folders supplied, for tests. The data folder is locked
/// before anything else is read or opened (§9), and what an earlier run left
/// unfinished is ended before the state is handed over, so nothing serves or
/// listens until both are done. The cache folder is no reason to refuse:
/// without one, the workers run without a cache.
pub(super) async fn daemon_at(
    config_dir: Option<std::path::PathBuf>,
    data_dir: Option<std::path::PathBuf>,
    cache_dir: Option<std::path::PathBuf>,
) -> Result<Daemon, Refused> {
    daemon_guarded_by(config_dir, data_dir, cache_dir, None).await
}

/// [`daemon_at`], whose guards are `guard`'s, which a test watches; none,
/// they are this program's, `ladderback guard`.
pub(super) async fn daemon_guarded_by(
    config_dir: Option<std::path::PathBuf>,
    data_dir: Option<std::path::PathBuf>,
    cache_dir: Option<std::path::PathBuf>,
    guard: Option<lifeline::Guard>,
) -> Result<Daemon, Refused> {
    let config_dir = config_dir.ok_or_else(|| plain(msg::CLI_NO_CONFIG_DIR))?;
    let data_dir = data_dir.ok_or_else(|| plain(msg::CLI_NO_DATA_DIR))?;
    // The data dir must be there before it is locked and the store opens in it.
    std::fs::create_dir_all(&data_dir)
        .map_err(|detail| store_refused(&data_dir, &detail.to_string()))?;
    // One daemon per data folder, before anything is read or opened: a second
    // process must not migrate the configuration the first is running on, read
    // what it runs, or end it as the leftover of a crash (§9).
    let lock = DataDirLock::acquire(&data_dir).map_err(|error| lock_refused(&data_dir, error))?;
    // The configuration next: a file this build cannot read is a refusal,
    // whatever the rest of the machine says.
    let config_file = config_dir.join("config.toml");
    let config: Arc<dyn ConfigStore> = Arc::new(FileConfigStore::new(
        config_file.clone(),
        Arc::new(SystemClock),
    ));
    let loaded = config.load().await.map_err(config_refused)?;
    // What `serve` starts with, read under the lock as the rest of the file
    // is (§9; §16, decision 167).
    let serve = loaded.serve().clone();
    log_inline_secrets(&loaded);
    log_never_matching_globs(
        &loaded,
        &WithinLimit(engine::RusticSources, SOURCES_LOOK_LIMIT),
    )
    .await;
    let recorded = recorded_repositories(&loaded);
    // A folder an earlier release left is upgraded under the lock, before
    // the log opens; the copy is in the log even when the open then fails.
    if let Some(copy) = super::upgrade::under(&lock, &data_dir).await? {
        log_baseline_copy(&copy);
    }
    let database = data_dir.join(DATABASE_FILE);
    let store = SqliteStore::open(&database)
        .await
        .map_err(|error| log_refused(&database, &error))?;
    let log = OperationLog {
        store: Arc::new(store),
        database,
        waits: Arc::default(),
        config: Arc::clone(&config),
    };
    // Every refusal from here on closes the log first: the refused daemon
    // leaves it as tidy as one that served and stopped.
    match state_over(
        config,
        config_file,
        &data_dir,
        cache_dir,
        recorded,
        &log,
        RunConditions::system(),
        guard,
    )
    .await
    {
        Ok((state, background, workers)) => Ok(Daemon {
            state,
            log,
            lock,
            background,
            workers,
            serve,
        }),
        Err(refused) => {
            log.close().await;
            Err(refused)
        }
    }
}

/// The router's state over the operation log `log`, the work the daemon
/// does with no request and its workers, once it has ended what an earlier
/// run left running, or why the daemon cannot serve. The workers' cache folder is
/// tidied first, keeping the caches of the repositories `recorded` names.
#[expect(
    clippy::too_many_arguments,
    reason = "the daemon's start hands in each part once"
)]
async fn state_over(
    config: Arc<dyn ConfigStore>,
    config_file: std::path::PathBuf,
    data_dir: &std::path::Path,
    cache_dir: Option<std::path::PathBuf>,
    recorded: Recorded,
    log: &OperationLog,
    conditions: RunConditions,
    guard: Option<lifeline::Guard>,
) -> Result<(AppState, Background, engine::Workers), Refused> {
    // When the daemon started, in monotonic time, as far as a run that waits
    // for the session's keyring service counts it (§5, decision 116).
    let started = SystemClock.monotonic();
    // Workers are this program: `ladderback worker` (§4.1).
    let program = std::env::current_exe().map_err(|detail| Refused {
        message: msg::CLI_CANNOT_FIND_OWN_PATH,
        args: vec![("detail", text(detail))],
    })?;
    // So are the guards that stop what a retention read, a hook or a
    // password command starts if the daemon dies: `ladderback guard` (§16,
    // decision 221), looked up once, here.
    let guard = guard.unwrap_or_else(|| super::own_guard(&program));
    // Every resolver of the daemon reads through these, so each password
    // command starts behind that guard.
    let secrets = Arc::new(SystemSecrets::new(guard.clone()));
    let store: Arc<dyn OperationStore> = Arc::<SqliteStore>::clone(&log.store);
    let schedules: Arc<dyn ScheduleStore> = Arc::<SqliteStore>::clone(&log.store);
    // The bus and the notification rules come first, so that recovery can
    // announce each operation it ends (decision 91).
    let broadcast =
        BroadcastEventBus::for_this_start(&OsRandom).map_err(|unavailable| Refused {
            message: msg::CLI_NO_RANDOMNESS,
            args: vec![("detail", text(unavailable.0))],
        })?;
    let (bus, hints) =
        CoalescingEventBus::new(Arc::new(broadcast), Arc::new(SystemClock) as Arc<dyn Clock>);
    tokio::spawn(hints.run());
    let bus: Arc<dyn EventBus> = bus;
    // The configuration file a proposal's apply writes through, wrapped with
    // the store so the apply's change is remembered and announced in one
    // place (decision 251).
    let config_file_store = Arc::new(FileConfigStore::new(
        config_file.clone(),
        Arc::new(SystemClock),
    ));
    let watching = Arc::new(app::config_watch::WatchingConfig::new(
        config,
        Arc::<FileConfigStore>::clone(&config_file_store),
        Arc::clone(&bus),
    ));
    let drafts: Arc<dyn app::ports::ConfigDrafts> =
        Arc::<app::config_watch::WatchingConfig>::clone(&watching);
    let config: Arc<dyn ConfigStore> = watching;
    // One for maintenance, its pause watch, the catalog and the sync with a
    // hub alike: the floor the sync's take of the hub's grants sets is the
    // one maintenance judges a lease by (I1, decision 151).
    // The hub's recovery hold, read once now and counted from here on
    // (decision 185): the hub's grants and its own maintenance wait for it.
    let hold = Arc::new(
        app::recovery_hold::CountedHold::read(
            Arc::new(platform::identity::FileIdentity::in_data_dir(data_dir)),
            Arc::new(SystemClock),
        )
        .await,
    );
    let held = maintenance_leases(data_dir, &log.store, Arc::clone(&hold), Arc::clone(&bus));
    log_old_hub_gone(log.store.as_ref()).await;
    // No prune runs yet, so none deletes: a mark left by a run that
    // never ended would keep pairing refused (#2214).
    app::maintenance::sweep_deletions(log.store.as_ref()).await;
    let leases = Some(Arc::clone(&held));
    let notify = notify_over(
        bus.as_ref(),
        Arc::clone(&config),
        Arc::clone(&store),
        Arc::clone(&held),
        Arc::clone(&secrets),
    )
    .await;
    // Nothing has run yet, so an operation the log still shows as running was
    // left by a process that stopped. It ends as failed now, which also lets
    // go of the repository a running maintenance operation held (I7), and
    // the run each backup the schedule started is owed is queued in the
    // same write (decision 183). A log that cannot be changed is a refusal:
    // serving over it would keep that repository held for good. Queued
    // operations stay queued (decision 73).
    let recovered = RecoverOperations::new(Arc::clone(&store))
        .with_events(Arc::clone(&bus))
        .recover(SystemClock.now(), &new_operation)
        .await
        .map_err(|error| recovery_refused(&log.database, &error))?;
    let ended = recovered.ended.len();
    if ended > 0 {
        log::warn!(
            "ended {ended} operation(s) the operation log still showed as running: the daemon that ran them stopped before they finished"
        );
    }
    // By its code alone: the store's account of a row repeats what the row
    // holds, which nobody has checked for a value (I4).
    for error in &recovered.unreadable_ended {
        log::warn!(
            "a running operation in the operation log can't be read: it has ended as failed without being named ({})",
            error.code()
        );
    }
    for error in &recovered.unreadable_queued {
        log::warn!(
            "a queued operation in the operation log can't be read, and stays queued ({})",
            error.code()
        );
    }
    let agent_id = agent_id::load_or_create(data_dir)
        .map_err(|detail| store_refused(data_dir, &detail.to_string()))?;
    // An earlier build's ID left beside the machine's own (decision 170).
    if let Ok(Some(earlier)) = agent_id::earlier_beside(data_dir) {
        log::info!(
            "the data folder holds an earlier build's agent-id ({}) beside machine-id ({}): machine-id is used, and agent-id is left as it is",
            earlier.as_uuid().hyphenated(),
            agent_id.as_uuid().hyphenated()
        );
    }
    // Before anything maintains: a data folder copied from another computer
    // runs no forget, prune or adoption (§7.1, §16 decision 144).
    let this_machine: Arc<dyn app::ports::ThisMachine> =
        Arc::new(platform::this_machine::SystemMachine::in_data_dir(data_dir));
    let standing = Arc::new(app::machine::MachineStanding::new(machine_checked(
        this_machine.as_ref(),
    )));
    // Before serving: a missing grant is said in the log once, at the start.
    let (full_disk_access, full_disk_access_route) =
        full_disk_access_over(&program, Arc::clone(&bus)).await;
    // Background work runs at the agent's priority, read at each start
    // (decision 209).
    let mut workers = WorkerEngine::new(program, ["worker"])
        .with_priority(app::priority::configured(Arc::clone(&config)));
    // The tools that start a hook at that priority are tried now, off the
    // path of any hook, which then finds the answer waiting (decision 209).
    drop(tokio::task::spawn_blocking(|| {
        platform::priority::SystemPriority.probe();
    }));
    if let Some(dir) = workers_cache(cache_dir) {
        // The caches this data folder's workers use are claimed for it, so
        // that another Ladderback's start leaves them alone (§16 decision
        // 250, #2535).
        let owner = engine::CacheOwner::of_data_folder(
            data_dir,
            &agent_id.as_uuid().hyphenated().to_string(),
        );
        tidy_workers_cache(&dir, owner.clone(), recorded).await;
        drop(renew_claims_hourly(
            dir.clone(),
            owner.clone(),
            Arc::clone(&config),
        ));
        workers = workers.with_cache_root(dir, owner);
    }
    // Each prune's worker holds a file here from before it asks to delete
    // until it exits, so a later start, or `pair`, tells a prune of a
    // daemon that died that may still delete from one that has ended (I1,
    // #2214). A folder that can't be made leaves each prune unable to take
    // its hold, so it deletes nothing.
    workers = workers.with_deletion_holds(deletion_holds(data_dir));
    let stopping = workers.workers();
    // One lock for every write of the configuration the daemon makes: a
    // connection, a creation, the record of an opened repository's ID and a
    // plan's change (§6.1, decisions 57 and 96).
    let writes = Arc::new(ConfigWrites::default());
    // A new machine ID gives up maintenance under the same lock, and not
    // while a maintenance operation the log holds still runs (I1).
    let take_new_id = app::machine::TakeNewId::new(
        this_machine,
        Arc::clone(&standing),
        Arc::clone(&config),
        Arc::clone(&store),
        Arc::clone(&writes),
    );
    // A build that pairs makes a new agent key with the new ID: a copy
    // holds the original's key (decision 154).
    let take_new_id = take_new_id.with_agent_key(
        Arc::new(platform::identity::FileIdentity::in_data_dir(data_dir)),
        Arc::new(OsRandom),
    );
    // Who this machine is, which a hub's dashboard shows on its own card
    // (decision 175); a hostname a hub would refuse from a machine is left
    // out.
    let machine_route = http_adapter::MachineRoute::new(Arc::new(take_new_id)).with_identity(
        http_adapter::MachineIdentity::new(
            agent_id.as_uuid().hyphenated().to_string(),
            &platform::hostname(),
            domain::fleet::MachineZone::of(&domain::TimeZone::system())
                .map(|zone| zone.as_str().to_owned()),
        ),
    );
    // What AI agents may do without a token: the configuration's
    // `[without-token]` table, changed under the same lock (§10.5).
    let without_token = Arc::new(app::without_token::WithoutToken::new(
        Arc::clone(&config),
        Arc::clone(&writes),
    ));
    let resolve = Arc::new(daemon_resolve(
        Arc::<SystemSecrets>::clone(&secrets),
        Arc::new(SystemClock),
        started,
    ));
    // Every listing passes what it shows of other agents' snapshots on to
    // a paired machine's reports to its hub (§7.3, I1).
    let events_engine: Arc<dyn Engine> = Arc::new(EventEngine {
        inner: Arc::new(workers),
        bus: Arc::clone(&bus),
        clock: Arc::new(SystemClock),
    });
    let others = Arc::new(app::others_snapshots::OthersSnapshots::default());
    let events_engine: Arc<dyn Engine> = Arc::new(app::others_snapshots::NoteListings::new(
        events_engine,
        Arc::clone(&others),
        agent_id,
        Arc::new(SystemClock),
    ));
    // The choice of a location comes first (decision 80): a job opens the
    // location it chose, and the record of an opened repository's ID
    // (decision 81) sees that job, never a probe.
    let locations = Arc::new(ChooseLocation::new(
        Arc::new(RecordOpened::new(
            events_engine,
            Arc::clone(&config),
            Arc::clone(&writes),
            Arc::new(log_recording),
        )),
        Arc::new(SystemClock),
        Arc::<NameWatch>::clone(&conditions.link),
        resolve.as_ref().clone(),
        Arc::new(log_location),
    ));
    let engine: Arc<dyn Engine> = Arc::<ChooseLocation>::clone(&locations);
    let (run_ends, ends) = app::retry::run_ends();
    let data_folder = DataFolder::new(data_dir.to_owned(), std::fs::canonicalize(data_dir).ok());
    // The turns to list a repository's snapshots: the snapshot list's
    // listings, the forget previews' reads and a prune's listing at its
    // start take them alike (#710, #967, #2173).
    let listings: Arc<ReadTurns> = Arc::default();
    let runner = Arc::new(PlanRunner {
        config: Arc::clone(&config),
        writes: Arc::clone(&writes),
        resolve: Arc::clone(&resolve),
        secrets: Arc::clone(&secrets),
        agent_id,
        left_out: KeyFilesLeftOut::of(data_dir),
        // Every backup that walks the data folder takes a fresh copy of the
        // database at its start, and none holds the live one (§16, decision
        // 192): on every daemon, hub or not.
        database_copy: Some(Arc::new(CopyBeforeBackup {
            folder: data_folder.clone(),
            copies: Arc::<SqliteStore>::clone(&log.store),
            sources: Arc::new(WithinLimit(engine::RusticSources, SOURCES_LOOK_LIMIT)),
            reports: Arc::new(log_backup_copy),
        })),
        engine: Arc::clone(&engine),
        locations: Some(locations),
        store: Arc::clone(&store),
        deletions: Arc::<SqliteStore>::clone(&log.store),
        retention: Arc::new(engine::RusticRetention::new(guard.clone())),
        registry: Arc::new(CancelRegistry::new()),
        // The hooks around a backup step aside as its worker does.
        hooks: Arc::new(ProcessHookRunner::new(guard).with_priority(
            Arc::new(platform::priority::SystemPriority),
            app::priority::configured(Arc::clone(&config)),
        )),
        events: Arc::clone(&bus),
        queue: Arc::new(RunQueue::new()),
        maintenance_queue: Arc::new(MaintenanceQueue::new()),
        listings: Arc::clone(&listings),
        ends: run_ends,
        runs: runs::Runs::default(),
        // A repository's stats, read on request and after each check, are
        // kept in the operation log's database (§16, decision 104).
        readings: Arc::<SqliteStore>::clone(&log.store),
        full_disk_access,
        machine: standing,
        leases: leases.clone(),
        others: Arc::clone(&others),
        owners: std::sync::OnceLock::new(),
        running: Arc::new(app::running::RunningBackups::new()),
        schedules: Arc::clone(&schedules),
        waits: Arc::clone(&log.waits),
        parked: Arc::default(),
    });
    // `~/ladderback-restore`. With no home folder, or one that isn't
    // UTF-8, there is none: a restore to a new folder then needs
    // `[agent] restore-folder`, and never lands beside the database and
    // the secrets in the data folder (§10.4).
    let restore_folder = std::env::home_dir().and_then(|home| {
        home.join("ladderback-restore")
            .to_str()
            .and_then(|folder| RestoreFolder::parse(folder).ok())
    });
    let sign_in = SignIn::Off {
        password: Arc::new(FileAdminPassword::in_data_dir(data_dir)),
        sessions: Arc::<SqliteStore>::clone(&log.store),
    };
    let restores: Arc<dyn http_adapter::Restores> = Arc::new(restores::RestoreService::new(
        &runner,
        restore_folder.clone(),
        &sign_in,
    ));
    let downloads: Arc<dyn http_adapter::Downloads> = Arc::new(downloads::DownloadService::new(
        &runner,
        &sign_in,
        Arc::new(OsRandom),
        Arc::new(SystemClock),
    ));
    let operations: Arc<dyn Operations> = Arc::<PlanRunner>::clone(&runner);
    let repositories: Arc<dyn Repositories> = Arc::new(
        RepositoryService::new(
            Arc::new(SystemClock),
            Arc::clone(&engine),
            Arc::<NameWatch>::clone(&conditions.link),
            resolve.as_ref().clone(),
            Arc::clone(&config),
            Arc::clone(&store),
            Arc::clone(&writes),
            Arc::clone(&secrets),
        )
        .with_leases(leases.clone()),
    );
    let (changed, changes) = app::schedule::config_changes();
    // Before each session with its hub, a paired machine lists each
    // repository it maintains that has no listing standing, in its turn
    // with the daemon's other listings (§7.3, decision 156).
    let listings_due = Arc::new(app::others_snapshots::ListingsDue::new(
        Arc::clone(&config),
        Arc::clone(&store),
        Arc::clone(&others),
        app::snapshots::ListSnapshots::new(
            Arc::clone(&engine),
            Arc::new(SystemClock),
            resolve.as_ref().clone(),
            Arc::clone(&listings),
        ),
        Arc::new(OsRandom),
        agent_id,
        Arc::new(SystemClock),
    ));
    let proposal_parts = proposals::ProposalParts {
        file: config_file_store,
        drafts,
        store: Arc::<SqliteStore>::clone(&log.store),
        config: Arc::clone(&config),
        secrets: Arc::clone(&secrets),
        writes: Arc::clone(&writes),
        changed: changed.another(),
        events: Arc::clone(&bus),
        revision_key: proposals::revision_key(),
        listings: Arc::clone(&listings),
    };
    // As with the operations: nothing has been approved yet, so a proposal
    // the store still shows being applied was left by a process that
    // stopped mid-apply. It ends as failed (decision 89). A store that
    // can't be read or changed leaves it so, and the daemon starts all the
    // same: no repository waits on a proposal.
    match proposal_parts.proposals().recover().await {
        Ok(ended) if !ended.is_empty() => log::warn!(
            "ended {} proposal(s) the store still showed being applied: the daemon that applied them stopped before it recorded the end",
            ended.len()
        ),
        Ok(_) => {}
        // By its code alone (I4).
        Err(error) => log::warn!(
            "the proposals left being applied could not be ended ({})",
            error.code()
        ),
    }
    // The plan dry run reads outside the backup concurrency limit, one at a
    // time, and gives way to every backup the queue holds (decision 89,
    // point 13). It leaves out the key files and the live database each
    // backup does, and is refused where the backup is (decisions 120 and
    // 192), so it predicts the backup.
    let queue = Arc::clone(&runner.queue);
    let dry_runs: Arc<dyn http_adapter::DryRuns> = Arc::new(dry_runs::DryRunService::new(
        app::dry_run::PlanDryRuns::new(
            Arc::clone(&config),
            Arc::new(WithinLimit(engine::RusticSources, SOURCES_LOOK_LIMIT)),
            Arc::new(engine::RusticWalk),
            Arc::new(SystemClock),
            Arc::new(move || queue.is_busy()),
            app::dry_run::DryRunLimits::DAEMON,
            runner.dry_runs_left_out(),
        ),
        app::dry_run::DryRunAllowlists::new(
            Arc::clone(&config),
            Arc::clone(&writes),
            changed.another(),
        ),
        std::env::home_dir().and_then(|home| home.to_str().map(str::to_owned)),
    ));
    let plans: Arc<dyn Plans> = Arc::new(plans::PlanService::new(
        Arc::clone(&config),
        app::plans::EditPlans::new(Arc::clone(&config), writes, changed)
            .with_proposals(Arc::new(proposal_parts.proposals())),
        data_folder,
        Arc::new(WithinLimit(engine::RusticSources, SOURCES_LOOK_LIMIT)),
        SOURCES_LOOK_LIMIT,
    ));
    let proposals: Arc<dyn http_adapter::Proposals> = Arc::new(proposals::ProposalService::new(
        &proposal_parts,
        &sign_in,
        runner.maintenance(),
    ));
    let profiles: Arc<dyn http_adapter::Profiles> = Arc::new(profiles::ProfileService::new(
        Arc::clone(&config),
        config_file,
        agent_id,
        Arc::new(WithinLimit(engine::RusticSources, SOURCES_LOOK_LIMIT)),
    ));
    let heard = Arc::new(app::pairing::HeardFromHub::default());
    let catalog: Arc<dyn Catalog> = Arc::new(ConfigCatalog {
        config: Arc::clone(&config),
        secrets,
        engine,
        operations: Arc::clone(&store),
        schedules: Arc::clone(&schedules),
        link: Arc::clone(&conditions.link),
        sources: Arc::new(WithinLimit(engine::RusticSources, SOURCES_LOOK_LIMIT)),
        reads: Arc::default(),
        listings,
        paired: leases.map(|leases| Paired {
            leases,
            heard: Arc::clone(&heard),
            listings_due: Arc::clone(&listings_due),
        }),
    });
    let notice = Arc::new(UpdateNotice::new());
    // The daemon listens before the backups queued before the start are
    // handed back to the queue (decision 73): until each is, a start by
    // hand of its plan is refused as if it waited already, so a plan never
    // has two runs waiting (decision 75, point 4).
    runner.queue.resuming(
        recovered
            .queued
            .iter()
            .filter(|record| record.kind == domain::execution::OperationKind::Backup)
            .filter_map(|record| record.target.plan.clone()),
    );
    let background = Background {
        runner,
        restore_folder,
        proposals: proposal_parts,
        queued: recovered.queued,
        config,
        schedules,
        store,
        copies: Arc::<SqliteStore>::clone(&log.store),
        conditions,
        hold,
        ends,
        changes,
        notice: Arc::clone(&notice),
        releases: None,
        listings_due,
        leases: held,
        heard,
        notify,
        pulse: Arc::new(app::pulse::Pulse::new(Arc::new(SystemClock))),
    };
    Ok((
        AppState {
            events: bus,
            operations,
            catalog,
            repositories,
            plans,
            profiles,
            restores,
            proposals,
            dry_runs,
            downloads,
            sign_in,
            exposure: http_adapter::Exposure::Loopback,
            build: build_info::running(),
            restart: http_adapter::Restart::default(),
            updates: notice,
            // An empty one: the daemon's own puts the one its log feeds here.
            recent_log: Arc::new(app::recent_log::RecentLogRing::new()),
            run_logs: Arc::<SqliteStore>::clone(&log.store),
            without_token,
            full_disk_access: full_disk_access_route,
            machine: machine_route,
            sync: http_adapter::SyncHub::default(),
            pairing: Arc::new(app::pairing::PairingState::new(Arc::new(
                platform::identity::FileIdentity::in_data_dir(data_dir),
            ))),
        },
        background,
        stopping,
    ))
}
