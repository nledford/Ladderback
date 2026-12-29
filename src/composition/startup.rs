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

/// Says in the log, once at load, each secret the configuration holds as
/// text (§10.2), in every location, and each location that sends its
/// credentials where whoever answers at its address can read them (§10.6):
/// the repository and the setting or the cause, in the catalog's words,
/// never the secret (I4) nor the address.
fn log_inline_secrets(config: &domain::planning::AgentConfig) {
    let localizer = l10n::Localizer::new(&l10n::PosixEnv::from_process().preferences());
    for (alias, repository) in config.repositories() {
        let secrets = inline_secret_warnings(repository)
            .into_iter()
            .map(|(_, code, args)| (code, args));
        let exposed = repository.location_warnings().into_iter().map(|warning| {
            (
                WarningCode::LocationPlainHttpCredentials,
                exposed_args(repository, warning),
            )
        });
        for (code, args) in secrets.chain(exposed) {
            let message = localizer.warning(code, &args, None);
            log::warn!("repository {}: {message}", alias.as_str());
        }
    }
}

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

/// Says in the log, once at load, each glob of a plan that can never match
/// (#510): the plan, the glob and the whole path to write instead, read
/// against the plan's sources as the backup walks them.
async fn log_never_matching_globs(
    config: &domain::planning::AgentConfig,
    sources: &dyn NormalizeSources,
) {
    let localizer = l10n::Localizer::new(&l10n::PosixEnv::from_process().preferences());
    for plan in config.plans() {
        for (code, args) in never_matching_glob_warnings(plan, sources).await {
            let message = localizer.warning(code, &args, None);
            log::warn!("{message}");
        }
    }
}

/// What the conditions before a scheduled run ask the machine (§5): what
/// powers it, whether it is online, and the network link the rules of a
/// repository's locations are evaluated against (decision 80), its reads of
/// the Wi-Fi network's name watched for the Repositories page.
pub(crate) struct RunConditions {
    pub(crate) power: Arc<dyn PowerSupply>,
    pub(crate) network: Arc<dyn Network>,
    pub(crate) link: Arc<NameWatch>,
}

impl RunConditions {
    /// This machine's. The first name it can't read is said once in the
    /// log, never with what was read (decision 80).
    fn system() -> Self {
        Self {
            power: platform::power::system_power(),
            network: platform::network::system_network(),
            link: Arc::new(NameWatch::new(
                platform::network_link::system_link(),
                || {
                    log::warn!(
                        "can't read the name of the Wi-Fi network this machine is on: a location's rule that names Wi-Fi networks doesn't hold here, so that location is skipped; a rule of `wired` or `wifi` alone needs no name"
                    );
                },
            )),
        }
    }
}

/// The daemon's work that no request starts (§5): the backups the operation
/// log still holds as queued from before the start, then the scheduler; and
/// beside them the release check, when there is a feed to ask.
pub(crate) struct Background {
    runner: Arc<PlanRunner>,
    /// Where a restore makes its new folder when `[agent] restore-folder`
    /// is unset (§10.4): none on a machine without a home folder.
    restore_folder: Option<RestoreFolder>,
    /// What the proposals are kept and applied over, for the service the
    /// daemon builds again once sign-in is decided.
    proposals: proposals::ProposalParts,
    /// The queued operations recovery found, oldest first.
    queued: Vec<OperationRecord>,
    config: Arc<dyn ConfigStore>,
    schedules: Arc<dyn ScheduleStore>,
    store: Arc<dyn OperationStore>,
    /// Where the daily copy of the database is kept (§9).
    copies: Arc<dyn DailyCopy>,
    conditions: RunConditions,
    /// How each backup ended, which the scheduler reads to retry a failed
    /// one (§5).
    ends: app::retry::RunEnds,
    /// The changes of the configuration a request saved, which wake the
    /// scheduler to read it again at once (decision 96).
    changes: app::schedule::ConfigChanges,
    /// What the header shows of the release check's findings.
    notice: Arc<UpdateNotice>,
    /// Where the release check asks, `None` for a daemon that never checks.
    releases: Option<Releases>,
    /// The listings a paired machine's sync runs before each session, of
    /// each repository it maintains that has no listing standing, and what
    /// the daemon's listings showed of other agents' snapshots, which the
    /// sync tells its hub with each repository (§7.3; §16, decision 156).
    listings_due: Arc<app::others_snapshots::ListingsDue>,
    /// The leases this machine maintains under, the same the runner's
    /// maintenance reads.
    leases: Arc<app::leases::MaintenanceLeases>,
    /// What the hub says of the machine, which its page's pairing and its
    /// reports tell, and its page and its repository list show.
    heard: Arc<app::pairing::HeardFromHub>,
    /// What tells the notification rules, for the hub's offline alerts
    /// (decision 168): none when no notification can be sent.
    notify: Option<Arc<Notify>>,
    /// The scheduler's pulse, which the scheduler marks and a paired
    /// machine's sync reads (§16, decision 196).
    pulse: Arc<app::pulse::Pulse>,
    /// The hub's recovery hold, the one the leases above wait for.
    hold: Arc<app::recovery_hold::CountedHold>,
}

/// What the release check asks (decision 107): its feed, and the version it
/// compares the feed's newest release with.
pub(crate) struct Releases {
    feed: Arc<dyn ReleaseFeed>,
    running: Version,
}

impl Background {
    /// The leases the runner's maintenance reads, for a test of what the
    /// daemon wires.
    #[cfg(test)]
    pub(super) fn maintenance_reads(&self) -> Option<Arc<app::leases::MaintenanceLeases>> {
        self.runner.leases.clone()
    }

    /// The runner whose backups run, for a test of what the daemon wires.
    #[cfg(test)]
    pub(super) fn runner(&self) -> &PlanRunner {
        &self.runner
    }

    /// What the daemon's orderly stop freezes: every run of an operation,
    /// whoever started it (decision 92).
    pub(crate) fn runs(&self) -> runs::Runs {
        self.runner.runs.clone()
    }

    /// The configuration the daemon runs on, which a paired machine's sync
    /// reads for the leases it asks its hub for (§7.3).
    pub(crate) fn config(&self) -> Arc<dyn ConfigStore> {
        Arc::clone(&self.config)
    }

    /// Where this machine stands, which its sync with a hub it paired with
    /// tells what the hub made of it (decision 150).
    pub(crate) fn standing(&self) -> Arc<app::machine::MachineStanding> {
        Arc::clone(&self.runner.machine)
    }

    /// The leases this machine maintains under (§7.3, I1), the one handle
    /// its sync with a hub takes the hub's grants through and its
    /// maintenance reads them through, so both judge a lease by one floor
    /// (decision 151).
    pub(crate) fn leases(&self) -> Arc<app::leases::MaintenanceLeases> {
        Arc::clone(&self.leases)
    }

    /// What the hub says of the machine: its pairing and its reports tell
    /// it, and the repository list reads whether the hub holds it pending
    /// (decision 210).
    pub(crate) fn heard(&self) -> Arc<app::pairing::HeardFromHub> {
        Arc::clone(&self.heard)
    }

    /// The hub's recovery hold, read at the daemon's start (decision 185):
    /// the hub's pairing refuses claims while it runs, and the daemon
    /// counts it while it runs and when it stops.
    pub(crate) fn hold(&self) -> Arc<app::recovery_hold::CountedHold> {
        Arc::clone(&self.hold)
    }

    /// Gives the hub's registry of maintenance owners, the one its pairing
    /// decides machines' claims through, to the hub's own maintenance,
    /// which claims each repository there before it runs (I1; decision
    /// 207). Only the first call counts: a daemon serves one hub.
    pub(crate) fn serve_owners(&self, owners: Arc<app::ownership::RepositoryOwners>) {
        let _ = self.runner.owners.set(owners);
    }

    /// The hub's watch of its machines for offline alerts (§11; §16,
    /// decision 168): every 30 seconds while the daemon runs, saying in the
    /// log what telling an alert left to report. None when no notification
    /// can be sent.
    pub(crate) fn watch_machines(
        &self,
        pairing: Arc<app::pairing::HubPairing>,
    ) -> Option<tokio::task::JoinHandle<()>> {
        let watch = app::pairing::WatchMachines::new(pairing, Arc::clone(self.notify.as_ref()?));
        let localizer = l10n::Localizer::new(&l10n::PosixEnv::from_process().preferences());
        Some(tokio::spawn(async move {
            let every = app::pairing::MACHINES_WATCHED_EVERY
                .as_secs()
                .unsigned_abs();
            let mut ticks = tokio::time::interval(std::time::Duration::from_secs(every));
            // A hub that slept watches once on waking, not once per tick it
            // missed.
            ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                ticks.tick().await;
                for report in watch.watch().await {
                    log::warn!("{}", report_line(&localizer, &report));
                }
            }
        }))
    }

    /// The backups this daemon runs, which a paired machine's heartbeat
    /// names (§16, decision 166).
    pub(crate) fn running(&self) -> Arc<app::running::RunningBackups> {
        Arc::clone(&self.runner.running)
    }

    /// What starts, finds and cancels the backups a paired machine's hub
    /// asks for (§7.2).
    pub(crate) fn hub_runs(&self) -> Arc<dyn app::hub_commands::HubRuns> {
        Arc::clone(&self.runner) as Arc<dyn app::hub_commands::HubRuns>
    }

    /// What a paired machine tells its hub of its plans (§7.2): their
    /// standing in the log this daemon keeps, with their planned runs.
    pub(crate) fn read_plans(&self) -> app::sync::ReadPlans {
        app::sync::ReadPlans::new(app::status::ReadStatus::new(
            Arc::clone(&self.config),
            Arc::clone(&self.store),
            Arc::clone(&self.schedules),
            Arc::new(SystemClock),
            domain::TimeZone::system(),
            Arc::new(platform::keyring_reach::OsKeyringReach::system()),
        ))
    }

    /// The scheduler's pulse (§16, decision 196): a paired machine's sync
    /// holds no connection to its hub while it is stale.
    pub(crate) fn pulse(&self) -> Arc<app::pulse::Pulse> {
        Arc::clone(&self.pulse)
    }

    /// What tells this machine's own notification rules, which a paired
    /// machine's sync tells when its hub is unreachable (§16, decision
    /// 199): none when no notification can be sent.
    pub(crate) fn notify(&self) -> Option<Arc<Notify>> {
        self.notify.clone()
    }

    /// The listings a paired machine's sync runs before each session, and
    /// what the daemon's listings showed of other agents' snapshots (§7.3,
    /// decision 156).
    pub(crate) fn listings_due(&self) -> Arc<app::others_snapshots::ListingsDue> {
        Arc::clone(&self.listings_due)
    }

    /// What the orderly stop freezes ([`Self::runs`]) of a daemon that
    /// leaves the queue's leftovers and the scheduler unstarted, as a
    /// headless or scratch session does: the backups queued before it stay
    /// in the log for the next `serve` (decision 73), so none waits in its
    /// queue, and no plan is refused a run by hand for one (decision 75,
    /// point 4).
    pub(crate) fn unstarted(self) -> runs::Runs {
        self.runner.queue.resumed();
        self.runs()
    }

    /// Runs the queue's leftovers, oldest first, then the scheduler, with
    /// `random` spreading its runs over their jitter, and beside them the
    /// release check, with `random` spreading its checks too, and the daily
    /// copy of the database, until the future is dropped.
    pub(crate) async fn run(self, random: Arc<dyn Random>) {
        let check = self.releases.map(|releases| CheckForUpdates {
            clock: Arc::new(SystemClock),
            random: Arc::clone(&random),
            feed: releases.feed,
            schedules: Arc::clone(&self.schedules),
            config: Arc::clone(&self.config),
            running: releases.running,
            notice: self.notice,
            reports: Arc::new(log_release_check),
        });
        let checking = async {
            if let Some(check) = &check {
                check.run().await;
            }
        };
        let copying = KeepDailyCopy {
            clock: Arc::new(SystemClock),
            copies: self.copies,
            reports: Arc::new(log_daily_copy),
        };
        let queue = Arc::clone(&self.runner.queue);
        let maintenance = Arc::clone(&self.runner.maintenance_queue);
        let events = Arc::clone(&self.runner.events);
        let runs: Arc<dyn PlanRuns> = self.runner;
        // With no client to send notifications, no episode is told, nor kept
        // as told: a start that can send them tells it.
        let overdue = self.notify.map(|notify| {
            Arc::new(TellOverdue::new(
                app::status::ReadStatus::new(
                    Arc::clone(&self.config),
                    Arc::clone(&self.store),
                    Arc::clone(&self.schedules),
                    Arc::new(SystemClock),
                    domain::TimeZone::system(),
                    Arc::new(platform::keyring_reach::OsKeyringReach::system()),
                ),
                Arc::clone(&self.config),
                Arc::clone(&self.schedules),
                notify,
                Arc::new(SystemClock),
            ))
        });
        let operations = Arc::clone(&self.store);
        let scheduling = async {
            resume_queued(
                self.queued,
                self.config.as_ref(),
                self.store,
                Arc::clone(&self.schedules),
                Arc::clone(&events),
                runs.as_ref(),
                Arc::clone(&self.pulse),
            )
            .await;
            // Every backup queued before the start has its place again, or
            // has ended: a start by hand is refused only for a run waiting.
            queue.resumed();
            Scheduler {
                clock: Arc::new(SystemClock),
                random,
                schedules: self.schedules,
                config: self.config,
                power: self.conditions.power,
                network: self.conditions.network,
                link: self.conditions.link,
                runs,
                queue,
                maintenance,
                zone: domain::TimeZone::system(),
                ends: self.ends,
                events,
                changes: self.changes,
                pulse: self.pulse,
                overdue,
                operations,
            }
            .run()
            .await;
        };
        tokio::join!(scheduling, checking, copying.run());
    }
}

/// The variable that points the release check at another address than
/// GitHub's (decision 107). The tests, `just try` and the smoke test set it
/// to one nothing answers at, so none of them asks the network.
const RELEASES_URL_VARIABLE: &str = "LADDERBACK_RELEASES_URL";

/// Where the release check asks: GitHub Releases, or the address `url`
/// (the value of [`RELEASES_URL_VARIABLE`]) names. `None`, said once in the
/// log, when that address isn't one or the client can't be built: the
/// daemon then never checks, rather than ask an address it wasn't given.
fn releases(url: Option<std::ffi::OsString>) -> Option<Releases> {
    let running = match Version::parse(env!("CARGO_PKG_VERSION")) {
        Ok(running) => running,
        Err(_) => {
            log::warn!("the release check is off: this build's version isn't one it can compare");
            return None;
        }
    };
    let url = match url.map(std::ffi::OsString::into_string) {
        None => releases_adapter::LATEST_RELEASE.to_owned(),
        Some(Ok(url)) => url,
        Some(Err(_)) => {
            log::warn!("the release check is off: {RELEASES_URL_VARIABLE} isn't an address");
            return None;
        }
    };
    match GitHubReleases::new(&url, &running, RELEASE_TIMEOUT) {
        Ok(feed) => Some(Releases {
            feed: Arc::new(feed),
            running,
        }),
        Err(error) => {
            log::warn!("the release check is off: {error}");
            None
        }
    }
}

/// Says in the log what the release check did (decision 107): a new
/// available update once, with where its notes are; a check that couldn't
/// read the newest release only for debugging, as nothing is wrong with
/// the agent, and never with the feed's own words; the last check that
/// couldn't be read or kept by the store's code alone (I4).
fn log_release_check(report: ReleaseCheckReport) {
    match report {
        ReleaseCheckReport::UpdateAvailable(version) => log::info!(
            "Ladderback {version} is available; its release notes are at {}",
            version.release_notes()
        ),
        ReleaseCheckReport::Failed(ReleaseFeedError::Rejected { status }) => log::debug!(
            "the release check couldn't read the newest release: it was answered with status {status}"
        ),
        ReleaseCheckReport::Failed(error) => log::debug!(
            "the release check couldn't read the newest release ({})",
            error.reason()
        ),
        ReleaseCheckReport::Store(error) => log::warn!(
            "the release check couldn't read or keep its last check in the operation log ({}); it checks again on its schedule",
            error.code()
        ),
        // The scheduler says the configuration can't be read already.
        ReleaseCheckReport::Config(error) => {
            log::debug!("the release check didn't ask: the configuration can't be read: {error}")
        }
    }
}

/// Says in the log why the daily copy of the database wasn't taken, or
/// that the one taken may not survive a power loss (§9).
fn log_daily_copy(error: DailyCopyError) {
    match error {
        DailyCopyError::Unavailable { detail } => log::warn!(
            "the daily copy of the database was skipped: the database is unavailable ({detail}); the next try is in an hour"
        ),
        DailyCopyError::Failed { detail } => log::warn!(
            "the daily copy of the database failed ({detail}); the copy before it, if any, is kept as it was, and the next try is in an hour"
        ),
        DailyCopyError::Unsynced { detail } => log::warn!(
            "the daily copy of the database is in place, but it may not survive a power loss ({detail}); the next copy is due in a day"
        ),
    }
}

/// Says in the log that the copy of the database a backup of the data
/// folder took may not survive a power loss (§16, decision 192). A copy it
/// couldn't take is that backup's warning instead, so the log says so only
/// in case one comes here.
fn log_backup_copy(error: DailyCopyError) {
    match error {
        DailyCopyError::Unsynced { detail } => log::warn!(
            "the copy of the database taken for a backup of the data folder is in place, but it may not survive a power loss ({detail}); the next backup of the data folder or the next daily copy replaces it"
        ),
        DailyCopyError::Unavailable { detail } | DailyCopyError::Failed { detail } => log::warn!(
            "the copy of the database for a backup of the data folder wasn't taken ({detail}); the copy before it, if any, is kept as it was"
        ),
    }
}

/// Hands each of `queued` to the queue, oldest first, against the
/// configuration read once now. A configuration that can't be read builds
/// no job, so each ends as failed with `daemon-stopped`, and the log says
/// why (decision 73): left queued, it would show as queued with nothing to
/// run it until the next start. Each that ends is announced on `events`,
/// and each backup run again marks the scheduler's `pulse` (decision 196).
pub(super) async fn resume_queued(
    queued: Vec<OperationRecord>,
    config: &dyn ConfigStore,
    store: Arc<dyn OperationStore>,
    schedules: Arc<dyn ScheduleStore>,
    events: Arc<dyn EventBus>,
    runs: &dyn PlanRuns,
    pulse: Arc<app::pulse::Pulse>,
) {
    let config = match config.load().await {
        Ok(config) => Some(config),
        Err(error) => {
            log::warn!(
                "the configuration can't be read, so any operation queued before the start ends as failed: {error}"
            );
            None
        }
    };
    // The bound a queued run waits for its keyring within is the next run
    // its plan's planner kept, handed to the run as the scheduler hands
    // one it starts its own bound (#1221). None kept, or none readable, is
    // no bound: such a run is refused at once, as it always was.
    let unlock_of = match schedules.planned_runs().await {
        Ok(planned) => planned
            .into_iter()
            .map(|run| {
                (
                    run.plan,
                    app::secrets::UnlockWait::new(Arc::new(SystemClock), run.at),
                )
            })
            .collect(),
        Err(error) => {
            log::warn!(
                "the planned runs can't be read, so a queued backup of a locked keyring is refused at once: {error}"
            );
            std::collections::BTreeMap::new()
        }
    };
    RecoverOperations::new(store)
        .with_events(events)
        .with_pulse(pulse)
        .resume(queued, config.as_ref(), &unlock_of, runs, SystemClock.now())
        .await;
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

/// Brings back the sessions kept from before the start (§10.1): a failure
/// starts the daemon with none, and says so in the log.
async fn restore_sessions(access: &app::access::Access) {
    match access.restore().await {
        Ok(restored) if restored.unreadable > 0 => log::warn!(
            "{} kept session(s) could not be read and were forgotten",
            restored.unreadable
        ),
        Ok(_) => {}
        Err(error) => {
            log::warn!("the sessions kept from before the start were not brought back: {error:?}");
        }
    }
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

/// The leases a paired machine maintains under (§7.3, I1): its pin in
/// `data_dir` and its lease cache in `store`, which the sync with its hub
/// keeps (`hub::reporting`). An unpaired machine isn't held to them, only
/// to `hold`: the machine that runs a hub maintains as one that isn't
/// paired, claiming no lease, so the hub's recovery hold refuses its
/// maintenance here (§7.3, I1; decision 185).
fn maintenance_leases(
    data_dir: &std::path::Path,
    store: &Arc<SqliteStore>,
    hold: Arc<app::recovery_hold::CountedHold>,
    events: Arc<dyn EventBus>,
) -> Arc<app::leases::MaintenanceLeases> {
    Arc::new(
        app::leases::MaintenanceLeases::new(
            Arc::new(platform::identity::FileIdentity::in_data_dir(data_dir)),
            Arc::<SqliteStore>::clone(store),
            Arc::new(SystemClock),
        )
        .with_hold(hold)
        .with_events(events),
    )
}

/// Says in the log, at each start while it stands, that this machine's
/// person said the hub it left is gone, which ended its hold after leaving
/// (§7.3, I1; decision 213, #2078): their word, kept where whoever reads
/// the log sees it. A statement that can't be read is said too, and
/// changes nothing here.
async fn log_old_hub_gone(store: &SqliteStore) {
    use app::ports::LeaseCache as _;
    match store.old_hub_gone().await {
        Ok(Some(statement)) if statement.stands(SystemClock.now()) => {
            let hub = statement.hub.map_or_else(
                || "a hub it can't name".to_owned(),
                |hub| {
                    format!(
                        "the hub whose key is {}",
                        domain::fleet::Fingerprint::of_key(&hub)
                    )
                },
            );
            let until = statement.hold_until.map_or_else(
                || "an end it couldn't read".to_owned(),
                |until| until.to_string(),
            );
            log::warn!(
                "this machine's person said the hub it left is gone, at {}: {hub}; that ended a hold after leaving that would have run until {until}",
                statement.stated_at
            );
        }
        Ok(_) => {}
        Err(error) => log::warn!(
            "can't read whether this machine's person said the hub it left is gone ({})",
            error.code()
        ),
    }
}

/// Where this machine stands, from the check at start of whether its data
/// folder was copied from another computer (§7.1, §16 decision 144), each
/// finding said in the log. A check that can't tell refuses nothing here;
/// a hub's start refuses it, once hub mode is decided (decision 137).
fn machine_checked(machine: &dyn app::ports::ThisMachine) -> app::machine::Standing {
    use app::machine::Found;
    let found = app::machine::check_at_start(machine);
    match &found {
        Found::Same => {}
        Found::Recorded => log::info!(
            "recorded this computer's machine identifier beside the machine ID, so a copy of this data folder on another computer can be told"
        ),
        Found::RecordFailed(error) => log::warn!(
            "this computer's machine identifier couldn't be recorded beside the machine ID, so a copy of this data folder on another computer can't be told yet; the next start tries again: {}",
            error.detail
        ),
        // What the copy does next, a new machine ID or `hub-recover`, is
        // said once hub mode is decided (decision 137).
        Found::Copied => log::warn!(
            "this data folder was copied from another computer: backups run as usual, and forget, prune and adoption are stopped so this computer can't remove the other's snapshots"
        ),
        Found::Unread(error) => log::warn!(
            "this computer's machine identifier couldn't be read, so a copy of this data folder from another computer can't be told, and maintenance runs as usual: {}",
            error.detail
        ),
    }
    found.standing()
}

/// The agent's Full Disk Access check and its routes (§16, decision 115): on
/// macOS, the probe of `~/Library/Safari` under the home the daemon runs
/// with, which a test's daemon has in its scratch folder, and System
/// Settings' pane, showing `program`; nothing elsewhere. The probe runs once
/// here, and a grant found missing is said in the log.
async fn full_disk_access_over(
    program: &std::path::Path,
    bus: Arc<dyn EventBus>,
) -> (
    Option<Arc<FullDiskAccessCheck>>,
    http_adapter::FullDiskAccessRoute,
) {
    let Some(probe) = platform::full_disk_access::system_probe() else {
        return (None, http_adapter::FullDiskAccessRoute::default());
    };
    let check = Arc::new(FullDiskAccessCheck::new(Arc::new(probe)).with_events(bus));
    if let Some(StartNote::FullDiskAccessMissing) = check.at_start().await {
        log::warn!(
            "this program hasn't been given Full Disk Access, so backups can't read Mail, Messages, Safari and other apps' data on this Mac: turn it on in System Settings, under Privacy & Security, then Full Disk Access; the start page shows how"
        );
    }
    let pane = SystemSettings(platform::full_disk_access::SettingsPane::new(
        program.to_path_buf(),
    ));
    (
        Some(Arc::clone(&check)),
        http_adapter::FullDiskAccessRoute::new(check, Arc::new(pane)),
    )
}

/// System Settings' Full Disk Access pane, as the routes open it.
struct SystemSettings(platform::full_disk_access::SettingsPane);

#[async_trait]
impl http_adapter::SettingsOpener for SystemSettings {
    async fn open(&self) -> Result<(), http_adapter::SettingsUnopened> {
        self.0
            .open()
            .await
            .map_err(|detail| http_adapter::SettingsUnopened { detail })
    }
}

/// Tells the channels of the agent's notification rules of the news on `bus`
/// for as long as the daemon runs (§11), and of each repository whose
/// maintenance has been paused for want of a lease from `leases` long
/// enough, watched as often as the machine asks its hub for grants
/// (decision 158). A notification that wasn't delivered is said in
/// the log by its warning code, never with a secret (I4), and an event the
/// configuration couldn't be read for by the configuration's error code. A
/// client that can't be built is said once, and nothing is sent. Returns
/// what tells the rules, for the hub's offline alerts (decision 168); none
/// when no client could be built.
async fn notify_over(
    bus: &dyn EventBus,
    config: Arc<dyn ConfigStore>,
    store: Arc<dyn OperationStore>,
    leases: Arc<app::leases::MaintenanceLeases>,
    secrets: Arc<SystemSecrets>,
) -> Option<Arc<Notify>> {
    let localizer = || l10n::Localizer::new(&l10n::PosixEnv::from_process().preferences());
    let notifier = match HttpNotifier::new(localizer(), DELIVERY_TIMEOUT) {
        Ok(notifier) => notifier,
        Err(error) => {
            log::warn!("no notification is sent: {error}");
            return None;
        }
    };
    let notify = Arc::new(
        Notify::new(Arc::clone(&config), store, secrets, Arc::new(notifier))
            .telling(Arc::new(log_secret_warning)),
    );
    let pauses = app::leases::WatchPauses::new(config, leases, Arc::clone(&notify));
    let watch_localizer = localizer();
    tokio::spawn(async move {
        let every = app::sync::GRANTS_EVERY.as_secs().unsigned_abs();
        let mut ticks = tokio::time::interval(std::time::Duration::from_secs(every));
        // A machine that slept watches once on waking, not once per
        // tick it missed.
        ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            ticks.tick().await;
            for report in pauses.watch().await {
                log::warn!("{}", report_line(&watch_localizer, &report));
            }
        }
    });
    // Subscribed before any run can start, so no news is missed.
    let news = bus.subscribe().await;
    let localizer = localizer();
    let told = Arc::clone(&notify);
    tokio::spawn(async move {
        told.run(news, |report| {
            log::warn!("{}", report_line(&localizer, &report))
        })
        .await;
    });
    Some(notify)
}

/// What telling an event left to report, as the log says it, by its code: a
/// notification that wasn't delivered, with the event, the rule, the channel
/// and why; or a configuration that couldn't be read, as its code's message
/// says it.
pub(crate) fn report_line(localizer: &l10n::Localizer, report: &Report) -> String {
    match report {
        Report::Undelivered(undelivered) => {
            let args = [
                ("event", text(undelivered.event.name())),
                ("rule", text(undelivered.rule.as_str())),
                ("channel", text(undelivered.channel.as_str())),
                ("reason", text(undelivered.reason.reason())),
            ];
            let message = localizer.warning(WarningCode::NotificationUndelivered, &args, None);
            format!("{:?}: {message}", WarningCode::NotificationUndelivered)
        }
        Report::ConfigUnavailable(error) => config_unusable(error.clone(), |code, args, detail| {
            let message = localizer.error(code, &args, detail.as_deref());
            format!("no notification was sent for an event: {code:?}: {message}")
        }),
        Report::OperationLogUnavailable => "no notification was sent for an event: the operation log could not be read; check the daemon log and store".to_owned(),
    }
}

/// The folder the workers keep rustic's caches in (§4.1): `dir`, made for
/// the daemon's user alone when it isn't there yet. `None`, said once in the
/// log, when there is no such folder, it can't be made or files can't be
/// made in it: the workers then run without a cache, which costs each job
/// time and nothing else, instead of each job warning about it again.
pub(super) fn workers_cache(dir: Option<std::path::PathBuf>) -> Option<std::path::PathBuf> {
    let Some(dir) = dir else {
        log::warn!(
            "workers run without a cache: there is no home directory to keep one under; set LADDERBACK_CACHE_DIR to give them one"
        );
        return None;
    };
    if let Err(error) = dirs::create_private_dir(&dir) {
        log::warn!(
            "workers run without a cache: the cache folder {} can't be made: {error}",
            dir.display()
        );
        return None;
    }
    if let Err(error) = dirs::probe_writable(&dir) {
        log::warn!(
            "workers run without a cache: the cache folder {} can't be written to: {error}",
            dir.display()
        );
        return None;
    }
    Some(dir)
}

/// Says in the log what became of the ID of a repository a job opened,
/// whose entry recorded none. It names the entry by its alias and the
/// repository by its ID, neither of which opens it (I4).
pub(super) fn log_recording(recording: Recording) {
    match recording {
        Recording::Recorded { alias, id } => log::info!(
            "recorded the repository ID {} in the entry {} of the configuration: a job opened it",
            id.as_str(),
            alias.as_str()
        ),
        Recording::NotRecorded {
            alias,
            id,
            why: NotRecorded::SameRepository { other },
        } => log::warn!(
            "did not record the repository ID {} in the entry {} of the configuration: the entry {} records it, so the two entries are one repository; remove one of them",
            id.as_str(),
            alias.as_str(),
            other.as_str()
        ),
        Recording::NotRecorded { alias, id, why } => log::info!(
            "did not record the repository ID {} in the entry {} of the configuration ({why:?}); the next job that opens it tries again",
            id.as_str(),
            alias.as_str()
        ),
        Recording::NotInPlace { alias, id, why } => log::warn!(
            "did not record the repository ID {} in the entry {} of the configuration: it can't be added without changing something else in the file ({why:?}); the next job that opens it tries again",
            id.as_str(),
            alias.as_str()
        ),
        Recording::Busy { alias, id } => log::info!(
            "did not record the repository ID {} in the entry {} of the configuration: another change to it was being saved; the next job that opens it tries again",
            id.as_str(),
            alias.as_str()
        ),
        Recording::Failed { alias, id, error } => log::warn!(
            "did not record the repository ID {} in the entry {} of the configuration ({error:?}); the next job that opens it tries again",
            id.as_str(),
            alias.as_str()
        ),
    }
}

/// The repositories the entries of `config` record. While an entry records
/// no ID, its repository's cache may be any in the cache folder (§16
/// decision 61).
fn recorded_repositories(config: &domain::planning::AgentConfig) -> Recorded {
    let mut entries = config.repositories().values();
    let ids: BTreeSet<RepositoryId> = entries
        .clone()
        .filter_map(|repository| repository.id.clone())
        .collect();
    if entries.all(|repository| repository.id.is_some()) {
        Recorded::Exactly(ids)
    } else {
        Recorded::NotAllKnown(ids)
    }
}

/// Tidies the workers' cache folder `dir` before any worker runs (§4.1,
/// §16 decisions 61 and 250), keeping the caches of the repositories
/// `recorded` names, which `owner`, the daemon's data folder, claims, and
/// those another data folder claims, and says in the log what went and its
/// size. Nothing here stops the daemon from starting.
async fn tidy_workers_cache(dir: &std::path::Path, owner: engine::CacheOwner, recorded: Recorded) {
    let root = dir.to_owned();
    let mut tidying = tokio::task::spawn_blocking(move || {
        engine::tidy_cache(&root, &owner, &recorded, std::time::SystemTime::now())
    });
    // A claim naming a path that hangs (a dead network mount) can hold the
    // tidying up: the daemon starts all the same, and the tidying goes on
    // beside it, under the slots' locks (§16 decision 250). What it did is
    // said in the log when it ends (decision 61).
    match tokio::time::timeout(TIDYING_WAITED, &mut tidying).await {
        Ok(tidied) => log_tidied(dir, tidied),
        Err(_) => {
            log::warn!(
                "tidying the cache folder {} took over {} s; the daemon starts, and the tidying goes on beside it",
                dir.display(),
                TIDYING_WAITED.as_secs()
            );
            let dir = dir.to_owned();
            drop(tokio::spawn(async move {
                log_tidied(&dir, tidying.await);
            }));
        }
    }
}

/// Says in the log how the tidying of the cache folder `dir` ended.
fn log_tidied(dir: &std::path::Path, tidied: Result<engine::CacheTidying, tokio::task::JoinError>) {
    match tidied {
        Ok(tidying) => log_tidying(&tidying),
        Err(ended) => log::warn!("{}", untidied_line(dir, &ended)),
    }
}

/// How long a start waits for the cache folder's tidying.
const TIDYING_WAITED: std::time::Duration = std::time::Duration::from_secs(60);

/// How often a running daemon renews its claims on the caches of the
/// repositories its entries record: a handful of files' dates, renewed
/// often enough that a machine that slept renews them within the hour it
/// is awake again.
const CLAIMS_RENEWED_EVERY: std::time::Duration = std::time::Duration::from_secs(60 * 60);

/// Renews, every hour the daemon runs, its data folder's claims on the
/// caches in `dir` of the repositories the entries in `config` record, so
/// that a data folder that can't see this one, as a container its host,
/// keeps them though no worker took a slot for 30 days (§16 decision 250).
fn renew_claims_hourly(
    dir: std::path::PathBuf,
    owner: engine::CacheOwner,
    config: Arc<dyn ConfigStore>,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut ticks = tokio::time::interval_at(
            tokio::time::Instant::now() + CLAIMS_RENEWED_EVERY,
            CLAIMS_RENEWED_EVERY,
        );
        // The ticks' clock stops while the machine sleeps, so a machine
        // that slept renews within its first hour awake; ticks a busy
        // runtime missed are one renewal, not one each.
        ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            ticks.tick().await;
            let Ok(loaded) = config.load().await else {
                log::warn!(
                    "the claims on the repository caches aren't renewed this hour: the configuration can't be read"
                );
                continue;
            };
            let recorded = recorded_repositories(&loaded);
            let (root, owner) = (dir.clone(), owner.clone());
            let renewed =
                tokio::task::spawn_blocking(move || engine::renew_claims(&root, &owner, &recorded))
                    .await;
            let failed = match renewed {
                Ok(failed) => failed,
                Err(ended) => {
                    let how = if ended.is_panic() {
                        "panicked"
                    } else {
                        "was canceled"
                    };
                    log::warn!(
                        "the claims on the repository caches in {} weren't renewed: the renewal {how}",
                        dir.display()
                    );
                    continue;
                }
            };
            for failed in failed {
                log::warn!(
                    "couldn't renew the claim on the cache {}: {}",
                    failed.path.display(),
                    failed.error
                );
            }
        }
    })
}

/// The log line for a tidying task that ended without a result: how it
/// ended, never a panic's message (I4).
fn untidied_line(dir: &std::path::Path, ended: &tokio::task::JoinError) -> String {
    let how = if ended.is_panic() {
        "panicked"
    } else {
        "was canceled"
    };
    format!(
        "the cache folder {} was not tidied: the tidying {how}",
        dir.display()
    )
}

/// Says in the log what tidying the cache removed, and what it couldn't.
fn log_tidying(tidying: &engine::CacheTidying) {
    for removed in &tidying.removed {
        let (id, count, bytes) = (removed.repository.as_str(), removed.count, removed.bytes);
        match removed.what {
            RemovedKind::Unrecorded => log::info!(
                "removed the cache of repository {id}, which no repository entry records: {count} cache slot(s), {bytes} bytes"
            ),
            RemovedKind::SpareSlots => {
                log::info!("removed {count} spare cache slot(s) of repository {id}: {bytes} bytes")
            }
            RemovedKind::UnfinishedFiles => log::info!(
                "removed {count} unfinished cache file(s) of repository {id}: {bytes} bytes"
            ),
            RemovedKind::Unclaimed => log::info!(
                "removed the cache of repository {id}, which no Ladderback's data folder has claimed in the 30 days since it was found: {count} cache slot(s), {bytes} bytes"
            ),
        }
    }
    for failed in &tidying.failed {
        log::warn!(
            "the cache {} could not be tidied: {}",
            failed.path.display(),
            failed.error
        );
    }
}

/// The refusal of a data folder another process holds, named and unnamed. On
/// Linux and macOS that process may be the installed service, which its
/// manager starts again once killed (#1035): the message names the manager's
/// stop and `remove-service`.
#[cfg(target_os = "linux")]
pub(super) const DATA_DIR_IN_USE: [MessageId; 2] = [
    msg::CLI_DATA_DIR_IN_USE_SYSTEMD,
    msg::CLI_DATA_DIR_IN_USE_UNNAMED_SYSTEMD,
];
#[cfg(target_os = "macos")]
pub(super) const DATA_DIR_IN_USE: [MessageId; 2] = [
    msg::CLI_DATA_DIR_IN_USE_LAUNCHD,
    msg::CLI_DATA_DIR_IN_USE_UNNAMED_LAUNCHD,
];
#[cfg(not(any(target_os = "linux", target_os = "macos")))]
pub(super) const DATA_DIR_IN_USE: [MessageId; 2] =
    [msg::CLI_DATA_DIR_IN_USE, msg::CLI_DATA_DIR_IN_USE_UNNAMED];

/// A data folder another process holds, or a lock that couldn't be taken, as
/// the message for whoever started the daemon.
/// The folder of the prunes' deletion holds in `data_dir`, made owner-only
/// if it isn't there. One that can't be made is logged: each prune then
/// can't take its hold, and deletes nothing.
fn deletion_holds(data_dir: &std::path::Path) -> std::path::PathBuf {
    use std::os::unix::fs::DirBuilderExt as _;

    let holds = data_dir.join(domain::fleet::DELETION_HOLDS);
    if let Err(error) = std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&holds)
    {
        log::warn!(
            "the folder of the prunes' deletion holds can't be made, so no prune will delete: \
             {error}"
        );
    }
    holds
}

pub(crate) fn lock_refused(data_dir: &std::path::Path, error: LockError) -> Refused {
    let [named, unnamed] = DATA_DIR_IN_USE;
    match error {
        LockError::InUse { holder: Some(pid) } => Refused {
            message: named,
            args: vec![("path", text(data_dir.display())), ("pid", text(pid))],
        },
        LockError::InUse { holder: None } => Refused {
            message: unnamed,
            args: vec![("path", text(data_dir.display()))],
        },
        LockError::Unavailable { detail } => Refused {
            message: msg::CLI_CANNOT_LOCK_DATA_DIR,
            args: vec![
                ("path", text(data_dir.join(LOCK_FILE).display())),
                ("detail", text(detail)),
            ],
        },
    }
}

/// An operation log that couldn't end what an earlier run left unfinished, as
/// the message for whoever started the daemon.
pub(super) fn recovery_refused(
    database: &std::path::Path,
    error: &app::ports::StoreError,
) -> Refused {
    let (app::ports::StoreError::Unavailable { detail }
    | app::ports::StoreError::Corrupt { detail }) = error;
    Refused {
        message: msg::CLI_CANNOT_RECOVER_OPERATIONS,
        args: vec![("path", text(database.display())), ("detail", text(detail))],
    }
}

/// A configuration the daemon cannot use, as the message for whoever wrote it.
pub(crate) fn config_refused(error: ConfigError) -> Refused {
    fn refused(message: MessageId, args: Vec<(&'static str, MsgArg)>) -> Refused {
        Refused { message, args }
    }
    match error {
        ConfigError::Unavailable { file, detail } => refused(
            msg::CLI_CONFIG_UNAVAILABLE,
            vec![("file", text(file)), ("detail", text(detail))],
        ),
        ConfigError::TooLarge { file, limit } => refused(
            msg::CLI_CONFIG_TOO_LARGE,
            vec![("file", text(file)), ("limit", MsgArg::Bytes(limit))],
        ),
        ConfigError::SchemaMissing { file } => {
            refused(msg::CLI_CONFIG_SCHEMA_MISSING, vec![("file", text(file))])
        }
        ConfigError::SchemaNewer {
            file,
            found,
            supported,
        } => refused(
            msg::CLI_CONFIG_SCHEMA_NEWER,
            vec![
                ("file", text(file)),
                ("found", text(found)),
                ("supported", text(supported)),
            ],
        ),
        ConfigError::Invalid {
            file,
            key,
            at,
            problem,
            detail,
        } => {
            // `repository-id` is required only of a repository with further
            // locations (decision 80), and the way out is to record it.
            let needs_id = problem == app::ports::Problem::MissingKey
                && key
                    .as_deref()
                    .is_some_and(|key| key.ends_with(".repository-id"));
            let mut where_ = key.unwrap_or_else(|| "an earlier rule".to_owned());
            if let Some(at) = at {
                where_ = format!("{where_} (line {}, column {})", at.line, at.column);
            }
            if problem == app::ports::Problem::Value(domain::planning::ValueKind::TrustedProxy) {
                return refused(
                    msg::CLI_CONFIG_TRUSTED_PROXY_INVALID,
                    vec![("file", text(file)), ("where", text(where_))],
                );
            }
            if needs_id {
                return refused(
                    msg::CLI_CONFIG_LOCATIONS_NEED_ID,
                    vec![("file", text(file)), ("where", text(where_))],
                );
            }
            refused(
                msg::CLI_CONFIG_INVALID,
                vec![
                    ("file", text(file)),
                    ("where", text(where_)),
                    ("detail", text(format!("{problem:?}: {detail}"))),
                ],
            )
        }
    }
}

/// A folder or database the daemon cannot open.
pub(crate) fn store_refused(path: &std::path::Path, detail: &str) -> Refused {
    Refused {
        message: msg::CLI_CANNOT_OPEN_STORE,
        args: vec![("path", text(path.display())), ("detail", text(detail))],
    }
}

/// The operation log a command cannot open: one the migrations before the
/// baseline schema left is named as such, and so is a copy of one into the
/// baseline that failed (§16, decisions 165 and 170); one a newer release
/// migrated names the copy that release kept before its update, and the
/// steps that put it back, and a copy this build couldn't keep before its
/// own migrations names that copy (#1474).
pub(crate) fn log_refused(path: &std::path::Path, error: &OpenError) -> Refused {
    match error {
        OpenError::NewerSchema {
            version,
            copy: Some(copy),
        } => Refused {
            message: msg::CLI_STORE_NEWER_SCHEMA,
            args: vec![
                ("path", text(path.display())),
                ("version", text(version)),
                ("copy", text(copy.display())),
            ],
        },
        OpenError::NewerSchema {
            version,
            copy: None,
        } => Refused {
            message: msg::CLI_STORE_NEWER_SCHEMA_NO_COPY,
            args: vec![("path", text(path.display())), ("version", text(version))],
        },
        OpenError::PreUpdateCopy { copy, detail } => Refused {
            message: msg::CLI_STORE_PRE_UPDATE_COPY_FAILED,
            args: vec![
                ("path", text(path.display())),
                ("copy", text(copy.display())),
                ("detail", text(detail)),
            ],
        },
        OpenError::OldSchema { version } => Refused {
            message: msg::CLI_STORE_OLD_SCHEMA,
            args: vec![("path", text(path.display())), ("version", text(version))],
        },
        OpenError::BaselineCopy { version, cause } => baseline_copy_refused(path, *version, cause),
        OpenError::BeforeBaseline { version } => Refused {
            message: msg::CLI_STORE_BEFORE_BASELINE,
            args: vec![("path", text(path.display())), ("version", text(version))],
        },
        OpenError::LogInUse { version } => Refused {
            message: msg::CLI_STORE_BASELINE_LOG_IN_USE,
            args: vec![("path", text(path.display())), ("version", text(version))],
        },
        other => store_refused(path, &other.to_string()),
    }
}

/// A copy of the operation log at `path`, at migration `version`, into the
/// baseline that failed for `cause` (decision 170), each cause in words of
/// its own; a detail is only ever the database's or the system's.
fn baseline_copy_refused(
    path: &std::path::Path,
    version: i64,
    cause: &store::CopyFailure,
) -> Refused {
    use store::CopyFailure;
    let mut args = vec![("path", text(path.display())), ("version", text(version))];
    let message = match cause {
        CopyFailure::Files { detail } => {
            args.push(("detail", text(detail)));
            msg::CLI_STORE_BASELINE_COPY_FILES
        }
        CopyFailure::Database { detail } => {
            args.push(("detail", text(detail)));
            msg::CLI_STORE_BASELINE_COPY_DATABASE
        }
        CopyFailure::OldMigration { detail } => {
            args.push(("detail", text(detail)));
            msg::CLI_STORE_BASELINE_COPY_OLD_MIGRATION
        }
        CopyFailure::Tables { old, baseline } => {
            args.push(("old", text(old.join(", "))));
            args.push(("baseline", text(baseline.join(", "))));
            msg::CLI_STORE_BASELINE_COPY_TABLES
        }
        CopyFailure::Columns { table, unmatched } => {
            args.push(("table", text(table)));
            args.push(("columns", text(unmatched.join(", "))));
            msg::CLI_STORE_BASELINE_COPY_COLUMNS
        }
        CopyFailure::RefusedRow { table, detail } => {
            args.push(("table", text(table)));
            args.push(("detail", text(detail)));
            msg::CLI_STORE_BASELINE_COPY_REFUSED_ROW
        }
        CopyFailure::Counts {
            table,
            source,
            copied,
            dropped,
        } => {
            args.push(("table", text(table)));
            args.push(("source", text(source)));
            args.push(("copied", text(copied)));
            args.push(("dropped", text(dropped)));
            msg::CLI_STORE_BASELINE_COPY_COUNTS
        }
        CopyFailure::ForeignKeys { broken } => {
            args.push(("broken", text(broken)));
            msg::CLI_STORE_BASELINE_COPY_FOREIGN_KEYS
        }
        CopyFailure::Integrity { detail } => {
            args.push(("detail", text(detail)));
            msg::CLI_STORE_BASELINE_COPY_INTEGRITY
        }
        CopyFailure::NotUtf8 { path: file } => {
            args.push(("file", text(file.display())));
            msg::CLI_STORE_BASELINE_COPY_NOT_UTF8
        }
    };
    Refused { message, args }
}

/// What the copy of an operation log an earlier release left into the
/// baseline tells the daemon's log (decision 170): where the old one is
/// kept, and the rows of each table the baseline's rules dropped as junk.
fn log_baseline_copy(copy: &store::BaselineCopy) {
    let dropped: Vec<String> = copy
        .dropped
        .iter()
        .map(|dropped| format!("{} from {}", dropped.rows, dropped.table))
        .collect();
    log::info!(
        "copied the operation log an earlier version left at migration {} into this version's schema; the old log is kept at {}; rows dropped as junk: {}",
        copy.from_version,
        copy.kept.display(),
        if dropped.is_empty() {
            "none".to_owned()
        } else {
            dropped.join(", ")
        }
    );
    if let Some(detail) = &copy.unsynced {
        log::warn!(
            "the data folder couldn't be synced after the copied operation log took the old one's place ({detail}): a power loss now could bring the old log back, and the next start would copy it again"
        );
    }
}

/// What the choice of a location tells the daemon's log (decision 80): for
/// each job on a repository reached at several, which location it used and
/// why each earlier one was skipped, by position and outcome code, never an
/// address or a network's name.
pub(super) fn log_location(report: LocationReport) {
    match report {
        LocationReport::ExposedCredentials {
            alias,
            position: Some(position),
            cause,
        } => log::warn!(
            "repository {}: location {position} sends its credentials where whoever answers at its address can read them ({})",
            alias.as_str(),
            cause.code()
        ),
        LocationReport::ExposedCredentials {
            alias,
            position: None,
            cause,
        } => log::warn!(
            "repository {}: this repository sends its credentials where whoever answers at its address can read them ({})",
            alias.as_str(),
            cause.code()
        ),
        LocationReport::OtherRepository { alias, position } => log::warn!(
            "repository {}: location {position} holds another repository, so it was not used",
            alias.as_str()
        ),
        LocationReport::Chosen { alias, record } => {
            let count = record.locations.len();
            let skipped: Vec<String> = record
                .locations
                .iter()
                .filter(|tried| {
                    !matches!(
                        tried.outcome,
                        LocationOutcome::Used | LocationOutcome::NotTried
                    )
                })
                .map(|tried| format!("location {} {}", tried.position, tried.outcome.code()))
                .collect();
            let skipped = if skipped.is_empty() {
                String::new()
            } else {
                format!(" (skipped: {})", skipped.join(", "))
            };
            match record.used() {
                Some(used) => {
                    log::info!(
                        "repository {}: used location {used} of {count}{skipped}",
                        alias.as_str()
                    );
                }
                None => {
                    log::warn!(
                        "repository {}: no location of {count} could be used{skipped}",
                        alias.as_str()
                    )
                }
            }
        }
    }
}

/// The daemon's resolution of secrets, through `secrets`: each warning it
/// gives is said in the log, and a run nobody waits on holds for the
/// session's keyring service while the daemon, which started at the
/// monotonic time `started` by `clock`, starts (§5, decision 116).
pub(super) fn daemon_resolve(
    secrets: Arc<dyn app::ports::SecretResolver>,
    clock: Arc<dyn Clock>,
    started: domain::SignedDuration,
) -> ResolveRepository {
    ResolveRepository::new(secrets)
        .telling(Arc::new(log_secret_warning))
        .waiting_for_keyring(app::secrets::KeyringWait::new(clock, started))
}

#[cfg(test)]
mod untidied_tests {
    use super::untidied_line;

    #[tokio::test]
    async fn a_panicked_tidying_is_logged_without_its_message() {
        let ended = tokio::task::spawn_blocking(|| -> () { panic!("canary-1384-secret") })
            .await
            .expect_err("the task panics");
        let line = untidied_line(std::path::Path::new("/cache"), &ended);
        assert!(!line.contains("canary-1384-secret"), "{line}");
        assert_eq!(
            line,
            "the cache folder /cache was not tidied: the tidying panicked"
        );
    }
}

#[cfg(test)]
mod backup_copy_tests {
    use app::ports::DailyCopyError;

    use super::log_backup_copy;
    use crate::composition::captured_log;

    #[test]
    fn a_backups_unsynced_copy_is_logged_as_the_backups() {
        captured_log::capture();
        log_backup_copy(DailyCopyError::Unsynced {
            detail: "canary-1770-unsynced".to_owned(),
        });
        let said: Vec<_> = captured_log::lines()
            .into_iter()
            .filter(|(_, line)| line.contains("canary-1770-unsynced"))
            .collect();
        assert_eq!(
            said,
            vec![(
                log::Level::Warn,
                "the copy of the database taken for a backup of the data folder is in place, but it may not survive a power loss (canary-1770-unsynced); the next backup of the data folder or the next daily copy replaces it".to_owned()
            )]
        );
    }
}
