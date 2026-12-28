use super::*;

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
    pub(super) fn system() -> Self {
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
    pub(super) runner: Arc<PlanRunner>,
    /// Where a restore makes its new folder when `[agent] restore-folder`
    /// is unset (§10.4): none on a machine without a home folder.
    pub(super) restore_folder: Option<RestoreFolder>,
    /// What the proposals are kept and applied over, for the service the
    /// daemon builds again once sign-in is decided.
    pub(super) proposals: proposals::ProposalParts,
    /// The queued operations recovery found, oldest first.
    pub(super) queued: Vec<OperationRecord>,
    pub(super) config: Arc<dyn ConfigStore>,
    pub(super) schedules: Arc<dyn ScheduleStore>,
    pub(super) store: Arc<dyn OperationStore>,
    /// Where the daily copy of the database is kept (§9).
    pub(super) copies: Arc<dyn DailyCopy>,
    pub(super) conditions: RunConditions,
    /// How each backup ended, which the scheduler reads to retry a failed
    /// one (§5).
    pub(super) ends: app::retry::RunEnds,
    /// The changes of the configuration a request saved, which wake the
    /// scheduler to read it again at once (decision 96).
    pub(super) changes: app::schedule::ConfigChanges,
    /// What the header shows of the release check's findings.
    pub(super) notice: Arc<UpdateNotice>,
    /// Where the release check asks, `None` for a daemon that never checks.
    pub(super) releases: Option<Releases>,
    /// The listings a paired machine's sync runs before each session, of
    /// each repository it maintains that has no listing standing, and what
    /// the daemon's listings showed of other agents' snapshots, which the
    /// sync tells its hub with each repository (§7.3; §16, decision 156).
    pub(super) listings_due: Arc<app::others_snapshots::ListingsDue>,
    /// The leases this machine maintains under, the same the runner's
    /// maintenance reads.
    pub(super) leases: Arc<app::leases::MaintenanceLeases>,
    /// What the hub says of the machine, which its page's pairing and its
    /// reports tell, and its page and its repository list show.
    pub(super) heard: Arc<app::pairing::HeardFromHub>,
    /// What tells the notification rules, for the hub's offline alerts
    /// (decision 168): none when no notification can be sent.
    pub(super) notify: Option<Arc<Notify>>,
    /// The scheduler's pulse, which the scheduler marks and a paired
    /// machine's sync reads (§16, decision 196).
    pub(super) pulse: Arc<app::pulse::Pulse>,
    /// The hub's recovery hold, the one the leases above wait for.
    pub(super) hold: Arc<app::recovery_hold::CountedHold>,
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
    pub(in crate::composition) fn maintenance_reads(
        &self,
    ) -> Option<Arc<app::leases::MaintenanceLeases>> {
        self.runner.leases.clone()
    }

    /// The runner whose backups run, for a test of what the daemon wires.
    #[cfg(test)]
    pub(in crate::composition) fn runner(&self) -> &PlanRunner {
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
pub(super) const RELEASES_URL_VARIABLE: &str = "LADDERBACK_RELEASES_URL";

/// Where the release check asks: GitHub Releases, or the address `url`
/// (the value of [`RELEASES_URL_VARIABLE`]) names. `None`, said once in the
/// log, when that address isn't one or the client can't be built: the
/// daemon then never checks, rather than ask an address it wasn't given.
pub(super) fn releases(url: Option<std::ffi::OsString>) -> Option<Releases> {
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
pub(super) fn log_backup_copy(error: DailyCopyError) {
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
pub(crate) async fn resume_queued(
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
