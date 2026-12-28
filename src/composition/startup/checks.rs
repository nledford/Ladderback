use super::*;

/// Brings back the sessions kept from before the start (§10.1): a failure
/// starts the daemon with none, and says so in the log.
pub(super) async fn restore_sessions(access: &app::access::Access) {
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

/// The leases a paired machine maintains under (§7.3, I1): its pin in
/// `data_dir` and its lease cache in `store`, which the sync with its hub
/// keeps (`hub::reporting`). An unpaired machine isn't held to them, only
/// to `hold`: the machine that runs a hub maintains as one that isn't
/// paired, claiming no lease, so the hub's recovery hold refuses its
/// maintenance here (§7.3, I1; decision 185).
pub(super) fn maintenance_leases(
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
pub(super) async fn log_old_hub_gone(store: &SqliteStore) {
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
pub(super) fn machine_checked(machine: &dyn app::ports::ThisMachine) -> app::machine::Standing {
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
pub(super) async fn full_disk_access_over(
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
pub(super) async fn notify_over(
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

/// The daemon's resolution of secrets, through `secrets`: each warning it
/// gives is said in the log, and a run nobody waits on holds for the
/// session's keyring service while the daemon, which started at the
/// monotonic time `started` by `clock`, starts (§5, decision 116).
pub(in crate::composition) fn daemon_resolve(
    secrets: Arc<dyn app::ports::SecretResolver>,
    clock: Arc<dyn Clock>,
    started: domain::SignedDuration,
) -> ResolveRepository {
    ResolveRepository::new(secrets)
        .telling(Arc::new(log_secret_warning))
        .waiting_for_keyring(app::secrets::KeyringWait::new(clock, started))
}
