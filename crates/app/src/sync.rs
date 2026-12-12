//! An agent's reports to its hub (technical design §7.2, §4.2; §16, decision
//! 120, "Signed messages after the handshake"): what the agent's operations
//! did enters its persistent outbox as it happens, whether or not the hub
//! can be reached, and a sync session replays what the hub hasn't
//! acknowledged, in order, once the hub has approved the agent. Delivery is
//! at least once: a report leaves the outbox only when the hub's signed
//! acknowledgement covers it, and the hub takes a report it took before as
//! a duplicate. A session then tells the hub the agent's plans when they
//! changed since it last acknowledged them, and the progress of the
//! operation it runs (`live`). The agent's loop holds one connection open
//! while it runs, telling the hub each of these as it comes, with a
//! heartbeat every [`HEARTBEAT_EVERY`] (decision 159).

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use futures::future::{Either, select};

use api::{ErrorCode, ErrorDto, UiEvent, WarningCode};
use domain::fleet::{
    AckRefused, AgentReport, Approval, EpochSeconds, FailureDetail, FailureWords, ForkId,
    HEARTBEAT_EVERY, Happening, Hostname, HubContact, MAX_OUTBOX_REPORTS, MachineCheck,
    MachineZone, PairRefusal, PlansReport, ReportedProgress, SEND_WINDOW, WarningCounts, WireName,
    check_ack,
};
use domain::maintenance::{ReportPlan, RepositoryReports};
use domain::notifications::Event;
use domain::planning::{AgentConfig, Maintenance};
use domain::{AgentId, OperationId, RepositoryId, SignedDuration, Timestamp, Uuid};

use crate::conditions;
use crate::hub_commands::{AnswerHubCommands, Heard};
use crate::leases::MaintenanceLeases;
use crate::machine::MachineStanding;
use crate::notifications::{Notify, Report};
use crate::others_snapshots::{ListingsDue, OthersSnapshots};
use crate::pairing::{
    AgentChannel, ChannelError, ConnectFailure, ConnectToHub, Connected, ForkMarkFailed, HubGrants,
};
use crate::ports::{
    Appended, Clock, ConfigError, ConfigStore, DriveFlush, OperationStore, Outbox, StoreError,
};
use crate::pulse::Pulse;
use crate::running::RunningBackups;

mod live;

pub use live::{LiveProgress, PLANS_CHECK, PROGRESS_EVERY, ReadPlans};

/// How long the agent waits before it tries its hub again after the first
/// failure; each failure after doubles it, up to [`LONGEST_BACKOFF`].
pub const FIRST_BACKOFF: SignedDuration = SignedDuration::from_secs(1);
/// The longest the agent waits between tries.
pub const LONGEST_BACKOFF: SignedDuration = SignedDuration::from_secs(300);
/// How often a machine the hub holds pending asks again while its pairing
/// is fresh, for [`FRESH_PAIRING`](domain::fleet::FRESH_PAIRING) after a
/// token paired it, so its person's approval reaches it at once (#1665).
/// A failed connection backs off all the same. After the window a pending
/// answer counts as a failure: the wait doubles from twice this in a loop
/// that was asking every 5 seconds, from [`FIRST_BACKOFF`] in one started
/// after the window.
pub const PENDING_EVERY: SignedDuration = SignedDuration::from_secs(5);
/// How often the agent looks for reports in its outbox, and for plans and
/// progress to tell, while it holds its connection.
pub const POLL: SignedDuration = SignedDuration::from_secs(2);
/// How often a machine paired with a hub asks for its grants when it has
/// no report to send: far inside a lease's life, so a lease the hub keeps
/// renewing never runs out while the hub can be reached.
pub const GRANTS_EVERY: SignedDuration = SignedDuration::from_mins(15);

/// Puts each report the hub needs into the outbox as the agent's operations
/// make it, an end's with the warnings its operation recorded.
pub struct RecordReports {
    outbox: Arc<dyn Outbox>,
}

impl RecordReports {
    pub fn new(outbox: Arc<dyn Outbox>) -> Self {
        Self { outbox }
    }

    /// The report `event` makes: an operation's start or end, a failure
    /// with the machine's own words for it, an end with the warnings it
    /// counts (decision 187); none for its progress, its warnings or
    /// anything else the hub doesn't need, nor for an event whose ID or
    /// time doesn't read.
    pub fn report_of(event: &UiEvent) -> Option<AgentReport> {
        let (operation, happening, at, warnings) = match event {
            UiEvent::OperationStarted {
                operation,
                started_at,
                ..
            } => (operation, Happening::Started, started_at, &[][..]),
            UiEvent::OperationSucceeded {
                operation,
                finished_at,
                warnings,
            } => (operation, Happening::Succeeded, finished_at, &warnings[..]),
            UiEvent::OperationCanceled {
                operation,
                finished_at,
                warnings,
            } => (operation, Happening::Canceled, finished_at, &warnings[..]),
            UiEvent::OperationFailed {
                operation,
                code,
                args,
                finished_at,
                warnings,
            } => (
                operation,
                Happening::Failed {
                    code: WireName::parse(&api::sync::code_name(*code)).ok()?,
                    words: failure_words(*code, args),
                },
                finished_at,
                &warnings[..],
            ),
            _ => return None,
        };
        Some(AgentReport {
            op_id: OperationId::from_uuid(Uuid::try_parse(operation).ok()?),
            happening,
            at: EpochSeconds::from_timestamp(at.parse::<Timestamp>().ok()?)?,
            warnings: WarningCounts::of(
                warnings
                    .iter()
                    .filter_map(|warning| Some((warning_name(warning.code)?, warning.count))),
            ),
        })
    }

    /// Puts `event`'s report into the outbox, none for an event that makes
    /// none. A full outbox loses no report silently: the start it gives up
    /// for this one, or this one when it refuses it, is logged as a
    /// warning. Neither fails the operation that made the event.
    pub async fn record(&self, event: &UiEvent) -> Result<Option<Appended>, StoreError> {
        let Some(report) = Self::report_of(event) else {
            return Ok(None);
        };
        let report = crate::pairing::fitted(report);
        let appended = self.outbox.append(&report).await?;
        let operation = report.op_id.as_uuid();
        match appended {
            Appended::Kept(_) => {}
            Appended::KeptGivingUp { gave_up, .. } => log::warn!(
                "the outbox holds {MAX_OUTBOX_REPORTS} reports the hub hasn't acknowledged: \
                 it gave up its oldest start, at place {}, to keep a report of operation \
                 {operation}",
                gave_up.get(),
            ),
            Appended::Refused => log::warn!(
                "the outbox holds {MAX_OUTBOX_REPORTS} ends the hub hasn't acknowledged, or \
                 ran out of places: a report of operation {operation} wasn't kept"
            ),
        }
        Ok(Some(appended))
    }
}

/// What a sync session came to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Synced {
    /// The hub acknowledged every report the session sent, `sent` of them.
    Replayed { sent: u64 },
    /// The hub holds the agent pending: it sent nothing, and the reports
    /// wait in the outbox for the approval.
    Pending,
}

/// Why a sync session ended before the hub acknowledged what it sent. The
/// reports stay in the outbox for the next session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SyncFailure {
    Connect(ConnectFailure),
    /// The connection ended, or carried a message the agent acts on none of.
    Channel(ChannelError),
    /// The hub acknowledged what this session didn't send.
    Ack(AckRefused),
    Store(StoreError),
    /// The configuration, which names the repositories whose leases the
    /// machine asks for, couldn't be read: the leases it holds are kept
    /// as they were.
    Config(Box<ConfigError>),
    /// The scheduler's pulse went stale: the machine lets go of its
    /// connection until its scheduler passes again (§16, decision 196).
    Stalled,
}

/// The agent's side of the sync: one connection at a time with the hub it
/// pinned, replaying its outbox, then telling its plans and progress.
pub struct SyncWithHub {
    /// Where the machine stands, which each session tells what the hub made
    /// of it, when the sync is given it.
    standing: Option<Arc<MachineStanding>>,
    /// Told what the hub says of the machine at each connection, for its
    /// page.
    heard: Option<Arc<crate::pairing::HeardFromHub>>,
    connect: ConnectToHub,
    outbox: Arc<dyn Outbox>,
    clock: Arc<dyn Clock>,
    agent_id: AgentId,
    hostname: Hostname,
    zone: Option<MachineZone>,
    /// The machine's leases, when it asks its hub for them.
    leases: Option<Leasing>,
    plans: Option<ReadPlans>,
    progress: Option<Arc<LiveProgress>>,
    told: Mutex<Told>,
    /// The listings run before each session, when the sync is given them.
    listings: Option<Arc<ListingsDue>>,
    /// The backups the machine runs, which each heartbeat names; without
    /// them, a heartbeat says it can't tell.
    running: Option<Arc<RunningBackups>>,
    /// What answers the hub's commands, when the machine takes them.
    commands: Option<Arc<AnswerHubCommands>>,
    /// The scheduler's pulse, when the daemon runs a scheduler: no
    /// connection is held while it is stale (§16, decision 196).
    pulse: Option<Arc<Pulse>>,
    /// The machine's own notification rules, told when its hub has been
    /// unreachable 15 minutes and when it is reachable again (§16,
    /// decision 199).
    hub_alerts: Option<HubAlerts>,
    /// Whether the hub's last answer to the machine's claims came from a
    /// hub older than decision 210, so a streak of those is warned of once.
    older_hub: AtomicBool,
}

/// What tells the machine's own rules of its hub unreachable, and what
/// says what telling them left to report.
struct HubAlerts {
    notify: Arc<Notify>,
    report: Arc<dyn Fn(Report) + Send + Sync>,
}

/// What a session needs to ask for the machine's leases: the repositories
/// it uses, from its configuration, where it keeps what it is granted, the
/// maintenance running here, which keeps its lease from a release, what
/// its listings showed of other agents' snapshots in each repository, and
/// the drive its leases are kept on.
struct Leasing {
    config: Arc<dyn ConfigStore>,
    leases: Arc<MaintenanceLeases>,
    operations: Arc<dyn OperationStore>,
    others: Arc<OthersSnapshots>,
    drive: Arc<dyn DriveFlush>,
}

/// What the agent told its hub besides its reports, on its monotonic clock.
#[derive(Default)]
struct Told {
    /// The plans the hub last acknowledged in this session; none since the
    /// agent started or last connected.
    plans: Option<PlansReport>,
    /// When the agent last read its plans.
    plans_read: Option<SignedDuration>,
    /// Whether the last read of its plans failed, so a streak of failures
    /// is logged once.
    plans_unreadable: bool,
    /// The progress last sent, and when.
    progress: Option<(ReportedProgress, SignedDuration)>,
    /// The repositories used without a claim that a report left out and
    /// the log warned of, each once while the daemon runs.
    left_out_uses: BTreeSet<RepositoryId>,
}

impl SyncWithHub {
    pub fn new(
        connect: ConnectToHub,
        outbox: Arc<dyn Outbox>,
        clock: Arc<dyn Clock>,
        agent_id: AgentId,
        hostname: Hostname,
        zone: Option<MachineZone>,
    ) -> Self {
        Self {
            standing: None,
            heard: None,
            connect,
            outbox,
            clock,
            agent_id,
            hostname,
            zone,
            leases: None,
            plans: None,
            progress: None,
            told: Mutex::new(Told::default()),
            listings: None,
            running: None,
            commands: None,
            pulse: None,
            hub_alerts: None,
            older_hub: AtomicBool::new(false),
        }
    }

    /// Tells the hub the plans `plans` reads, in each session and whenever
    /// they changed.
    #[must_use]
    pub fn with_plans(mut self, plans: ReadPlans) -> Self {
        self.plans = Some(plans);
        self
    }

    /// Tells the hub the progress `progress` keeps, at most every
    /// [`PROGRESS_EVERY`].
    #[must_use]
    pub fn with_progress(mut self, progress: Arc<LiveProgress>) -> Self {
        self.progress = Some(progress);
        self
    }

    /// This sync asking, in each session, for the leases on the
    /// repositories `config` asks to maintain here, and keeping them in
    /// `leases`: a lease the configuration no longer asks for is released
    /// first, unless `operations` has a maintenance of its repository
    /// running, and only once `drive` has its letting go on its permanent
    /// storage; then every repository whose ID is known is reported, with
    /// whether `others` saw another agent's recent snapshots in it, and
    /// the hub's grants taken (§7.2, §7.3, I1).
    #[must_use]
    pub fn with_leases(
        mut self,
        config: Arc<dyn ConfigStore>,
        leases: Arc<MaintenanceLeases>,
        operations: Arc<dyn OperationStore>,
        others: Arc<OthersSnapshots>,
        drive: Arc<dyn DriveFlush>,
    ) -> Self {
        self.leases = Some(Leasing {
            config,
            leases,
            operations,
            others,
            drive,
        });
        self
    }

    /// This sync running `listings` before each session, so the session
    /// reports what each repository the machine asks to maintain holds
    /// rather than what one it hasn't listed may hold (§7.3; §16, decision
    /// 156).
    #[must_use]
    pub fn with_listings(mut self, listings: Arc<ListingsDue>) -> Self {
        self.listings = Some(listings);
        self
    }

    /// Each heartbeat naming the backups `running` holds, so the hub holds
    /// another machine's prune of their repositories meanwhile (§7.3,
    /// layer 2; §16, decision 166).
    #[must_use]
    pub fn with_running(mut self, running: Arc<RunningBackups>) -> Self {
        self.running = Some(running);
        self
    }

    /// This sync taking its hub's commands: its `Hello` says which
    /// `answer` takes, and `answer` answers each the hub sends, between
    /// the machine's own messages (§16, decision 176).
    #[must_use]
    pub fn with_commands(mut self, answer: Arc<AnswerHubCommands>) -> Self {
        self.commands = Some(answer);
        self
    }

    /// This sync holding no connection to its hub while `pulse`, the
    /// scheduler's, is stale: it connects only once the scheduler passed,
    /// and lets go of its connection when the scheduler stops passing, so
    /// the hub shows the machine offline and alerts it (§7.2; §16,
    /// decisions 168 and 196).
    #[must_use]
    pub fn with_pulse(mut self, pulse: Arc<Pulse>) -> Self {
        self.pulse = Some(pulse);
        self
    }

    /// This sync telling `notify`, the machine's own notification rules,
    /// once its hub, which approved it, hasn't answered for
    /// [`HUB_UNREACHABLE_ALERT_AFTER`](domain::fleet::HUB_UNREACHABLE_ALERT_AFTER),
    /// with `hub.unreachable`, and once it answers again after that alert,
    /// with `hub.reachable`; `report` says what telling them left to report
    /// (§7.2, §11; §16, decision 199).
    #[must_use]
    pub fn with_hub_alerts(
        mut self,
        notify: Arc<Notify>,
        report: Arc<dyn Fn(Report) + Send + Sync>,
    ) -> Self {
        self.hub_alerts = Some(HubAlerts { notify, report });
        self
    }

    /// Releases what the configuration no longer asks to maintain here,
    /// reports every repository it uses, and takes the hub's grants; the
    /// configuration it read, when it took them, so the refusals they
    /// carry are told. An answer from a hub older than decision 210 is
    /// refused and warned of, once a streak, and the connection goes on
    /// with nothing taken: the machine keeps the leases it holds, which run
    /// out on their own, and its reports, plans and progress still go to
    /// the hub.
    async fn exchange_leases(
        &self,
        leasing: &Leasing,
        connected: &Connected,
        channel: &mut AgentChannel,
    ) -> Result<Option<AgentConfig>, SyncFailure> {
        let config = leasing
            .config
            .load()
            .await
            .map_err(|error| SyncFailure::Config(Box::new(error)))?;
        let local: Vec<_> = config
            .repositories()
            .values()
            .filter(|repository| repository.maintenance == Maintenance::Local)
            .filter_map(|repository| repository.id.clone())
            .collect();
        // The report names what the plan names, the repositories this
        // machine maintains itself first, as each one's standing says
        // (#2046). Each one's recent snapshots of other agents are judged
        // on the machine's clock now, from its last listing (decision 62).
        let now = self.clock.now();
        let plan = crate::leases::report_plan(&config);
        self.warn_of_left_out_uses(&config, &plan);
        let reports: Vec<_> = plan
            .reported()
            .iter()
            .map(|(id, request)| {
                leasing
                    .others
                    .report(id.clone(), *request, &self.agent_id, now)
            })
            .collect();
        let held = leasing.leases.held().await.map_err(SyncFailure::Store)?;
        for (repository, epoch) in held {
            if local.contains(&repository) {
                continue;
            }
            // A release lets the hub grant the repository to another
            // machine, so none goes out while a maintenance of it runs
            // here: the hub counts the lease until it runs out instead.
            let running = leasing
                .operations
                .running_maintenance(Some(&repository))
                .await
                .map_err(SyncFailure::Store)?;
            if running.is_some() {
                continue;
            }
            // Let go first: a release the hub takes but whose answer is
            // lost must leave nothing here to maintain under. The letting
            // go is on the drive's permanent storage before the release
            // leaves, so a power cut can't bring back a lease the hub may
            // have granted elsewhere (decision 178).
            leasing
                .leases
                .released(&repository, epoch)
                .await
                .map_err(SyncFailure::Store)?;
            leasing.drive.flush().await.map_err(SyncFailure::Store)?;
            channel
                .send_release(&repository, epoch)
                .await
                .map_err(SyncFailure::Channel)?;
            let released = channel
                .receive_released()
                .await
                .map_err(SyncFailure::Channel)?;
            if released != (repository.clone(), epoch) {
                return Err(SyncFailure::Channel(ChannelError::OutOfTurn));
            }
        }
        // Each report carries the proof of its floor, so a hub restored from
        // an older copy learns of the epochs it gave since (decision 137).
        let reports = leasing
            .leases
            .with_floors(reports)
            .await
            .map_err(SyncFailure::Store)?;
        // The machine's clock before the request leaves: the hub signs
        // after, so the lease the machine counts never outlasts the hub's.
        let asked_at = self.clock.now();
        channel
            .send_repos(&RepositoryReports::new(reports))
            .await
            .map_err(SyncFailure::Channel)?;
        // A hub in recovery mode withholds its grants: the machine keeps
        // the leases it holds, which run out on their own.
        let grants = match channel
            .receive_grants()
            .await
            .map_err(SyncFailure::Channel)?
        {
            HubGrants::Granted(grants) => grants,
            HubGrants::Withheld => return Ok(None),
            HubGrants::FromAnOlderHub => {
                if !self.older_hub.swap(true, Ordering::Relaxed) {
                    log::warn!(
                        "the hub runs an older Ladderback than this machine: its answer to this \
                         machine's claims names no refused or deferred claims, so it is refused \
                         and no lease is taken from it; maintenance from this machine stays \
                         paused until the hub is upgraded, while its reports still reach the hub"
                    );
                }
                return Ok(None);
            }
        };
        self.older_hub.store(false, Ordering::Relaxed);
        let refused = leasing
            .leases
            .take(&grants, connected.pin.recovery_number, asked_at)
            .await
            .map_err(SyncFailure::Store)?;
        for lower in refused {
            log::warn!(
                "the hub's grant of repository {} was refused (epoch-lower): recovery {}, \
                 generation {}, epoch {} lies below the highest this machine has seen, \
                 recovery {}, generation {}, epoch {}; the hub may have been rewound or \
                 restored from an older copy, and this machine maintains the repository no \
                 more until a grant at or above it",
                lower.repository.as_str(),
                lower.granted.recovery_number,
                lower.granted.generation,
                lower.granted.epoch.get(),
                lower.floor.recovery_number,
                lower.floor.generation,
                lower.floor.epoch.get(),
            );
        }
        Ok(Some(config))
    }

    /// Tells the machine's own rules, when the sync is given them, of each
    /// claim the hub refused that they weren't told of, by its alias in
    /// `config`, and says what telling them left to report (decision 210).
    async fn tell_refusals(&self, leasing: &Leasing, config: &AgentConfig) {
        let Some(alerts) = &self.hub_alerts else {
            return;
        };
        for report in leasing.leases.tell_refusals(config, &alerts.notify).await {
            (alerts.report)(report);
        }
    }

    /// This sync telling `standing` what its hub made of the machine in
    /// each session: a refusal as a second computer, verified as signed by
    /// the paired hub, or a connection the hub took.
    #[must_use]
    pub fn with_standing(mut self, standing: Arc<MachineStanding>) -> Self {
        self.standing = Some(standing);
        self
    }

    /// This sync telling `heard` what its hub says of the machine at each
    /// connection, so the machine's page shows a person's approval once the
    /// machine hears of it.
    #[must_use]
    pub fn with_heard(mut self, heard: Arc<crate::pairing::HeardFromHub>) -> Self {
        self.heard = Some(heard);
        self
    }

    /// One session: lists the repositories whose listing is due, if the
    /// sync is given its listings, before it connects, so no connection
    /// waits on a repository; then connects and tells the hub what
    /// `tell` does, leases included. A pending agent sends nothing.
    pub async fn sync_once(&self) -> Result<Synced, SyncFailure> {
        if let Some(listings) = &self.listings {
            listings.list().await;
        }
        let (connected, Some(mut channel)) = self.open().await? else {
            return Ok(Synced::Pending);
        };
        let sent = self.tell(&connected, &mut channel, true).await?;
        Ok(Synced::Replayed { sent })
    }

    /// Connects, its `Hello` saying where the outbox stands, and telling
    /// `standing` what the hub made of the machine; what the hub said, with
    /// the connection, none when the hub holds the machine pending. When
    /// the hub took the place the outbox gives next, as after a restore
    /// from an older database, the outbox starts a new epoch before
    /// anything is sent (§16, decision 177). Each session forgets the plans
    /// it told, so its first look tells them whatever they hold, as a hub
    /// may have dropped or lost what it was told (§7.2, #1699).
    async fn open(&self) -> Result<(Connected, Option<AgentChannel>), SyncFailure> {
        // An outbox whose position can't be read ends the session with
        // nothing sent, as a new epoch that can't be started does: stated as
        // none, its reports at places the hub took would be let go of.
        let stated = self.outbox.position().await.map_err(SyncFailure::Store)?;
        let accepts = match &self.commands {
            Some(answer) => Some(answer.accepts().await),
            None => None,
        };
        let leaving = match &self.leases {
            Some(leasing) => crate::pairing::AfterLeaving {
                old_hub_gone: leasing.leases.old_hub_gone().await,
                held: leasing.leases.reported_hold().await,
            },
            None => crate::pairing::AfterLeaving::default(),
        };
        let connected = self
            .connect
            .connect_stating(
                self.agent_id,
                self.hostname.clone(),
                self.zone.clone(),
                stated,
                accepts,
                leaving,
            )
            .await;
        if let Some(standing) = &self.standing {
            match &connected {
                // The hub's `Welcome` held: it took this computer.
                Ok(_) => standing.hub_took(),
                // Only a refusal the paired hub signed reaches here: one it
                // didn't is `Unsigned`, and unlocks nothing.
                Err(ConnectFailure::Refused(refused))
                    if refused.code == MachineCheck::refusal() =>
                {
                    standing.hub_refused();
                }
                // A person removed this machine on its hub, or rejected it
                // while it waited: the hub never takes its ID again.
                Err(ConnectFailure::Refused(refused))
                    if refused.code == PairRefusal::AgentRemoved.code() =>
                {
                    standing.hub_removed();
                }
                Err(_) => {}
            }
        }
        let (connected, channel) = connected.map_err(SyncFailure::Connect)?;
        if let Some(heard) = &self.heard {
            heard.connected(&connected);
        }
        // Read and told at the session's first look, unchanged or not.
        {
            let mut told = self.told();
            told.plans = None;
            told.plans_read = None;
        }
        if let Some(stated) = stated.filter(|_| connected.new_epoch) {
            let started = self
                .outbox
                .start_epoch(stated.epoch)
                .await
                .map_err(SyncFailure::Store)?;
            match started {
                Some(epoch) => log::warn!(
                    "the hub told this machine to start a new outbox epoch, as after a restore \
                     from an older database: its reports wait under epoch {} so the hub keeps \
                     them",
                    epoch.as_uuid()
                ),
                None => log::info!(
                    "the hub told this machine to start a new outbox epoch, and the outbox has \
                     started one already"
                ),
            }
        }
        let channel = (connected.approval != Approval::Pending).then_some(channel);
        Ok((connected, channel))
    }

    /// Tells the hub on `channel`: the machine's leases first, when
    /// `leases` and the sync asks for them; then every report not yet
    /// acknowledged, in order, in windows of at most [`SEND_WINDOW`]
    /// places ahead of the hub's acknowledgements, and once the hub
    /// acknowledged the last of them, the agent's plans when the hub hasn't
    /// acknowledged them as they stand in this session, waiting for that
    /// acknowledgement, and then the latest progress when one is due. The
    /// hub's commands that came meanwhile are answered after each window
    /// and at the end. The refusals the hub's grants carried are told last,
    /// so a slow channel holds up nothing the hub waits for. It returns how
    /// many reports it sent.
    async fn tell(
        &self,
        connected: &Connected,
        channel: &mut AgentChannel,
        leases: bool,
    ) -> Result<u64, SyncFailure> {
        let taken = match &self.leases {
            Some(leasing) if leases => self.exchange_leases(leasing, connected, channel).await?,
            _ => None,
        };
        let sent = self.replay(channel).await?;
        if let Some(plans) = self.plans_to_tell().await {
            channel
                .send_plans(&plans)
                .await
                .map_err(SyncFailure::Channel)?;
            channel
                .receive_plans_ack()
                .await
                .map_err(SyncFailure::Channel)?;
            self.told().plans = Some(plans);
        }
        if let Some(progress) = self.progress_to_tell() {
            channel
                .send_progress(&progress)
                .await
                .map_err(SyncFailure::Channel)?;
            self.told().progress = Some((progress, self.clock.monotonic()));
        }
        self.answer_held(channel).await?;
        if let (Some(leasing), Some(config)) = (&self.leases, taken) {
            self.tell_refusals(leasing, &config).await;
        }
        Ok(sent)
    }

    /// Sends every report not yet acknowledged, and returns how many once
    /// the hub acknowledged the last of them; after each window, it answers
    /// the hub's commands that came while it waited.
    async fn replay(&self, channel: &mut AgentChannel) -> Result<u64, SyncFailure> {
        let mut sent = 0;
        // Each window starts after the last place acknowledged, so a session
        // goes through the outbox once even if acknowledging kept nothing.
        let mut after = None;
        loop {
            let mut window = self
                .outbox
                .unacknowledged(after, SEND_WINDOW)
                .await
                .map_err(SyncFailure::Store)?;
            // A window spans places, not reports: the hub tells a report sent
            // again from an older database's by how far behind its last it
            // lies, and the gaps a full outbox leaves would stretch it.
            if let Some(start) = window.first().map(|entry| entry.seq.get()) {
                let span = u64::try_from(SEND_WINDOW).unwrap_or(u64::MAX);
                window.retain(|entry| entry.seq.get().saturating_sub(start) < span);
            }
            let (Some(first), Some(last)) = (window.first(), window.last()) else {
                return Ok(sent);
            };
            let (epoch, through) = (first.epoch, last.seq);
            after = Some(through);
            for entry in &window {
                channel
                    .send_report(entry)
                    .await
                    .map_err(SyncFailure::Channel)?;
                sent += 1;
            }
            loop {
                let ack = channel.receive_ack().await.map_err(SyncFailure::Channel)?;
                check_ack(epoch, Some(through), ack).map_err(SyncFailure::Ack)?;
                self.outbox
                    .acknowledge(ack.epoch, ack.seq)
                    .await
                    .map_err(SyncFailure::Store)?;
                if ack.seq >= through {
                    break;
                }
            }
            self.answer_held(channel).await?;
        }
    }

    fn told(&self) -> std::sync::MutexGuard<'_, Told> {
        self.told.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Warns, once while the daemon runs, of each repository `config` uses
    /// without asking to maintain it that `plan` leaves out of the report:
    /// the hub doesn't know this machine uses it, and nothing on the page
    /// says so, where a claim left out shows its pause (#2046).
    fn warn_of_left_out_uses(&self, config: &AgentConfig, plan: &ReportPlan) {
        let mut told = self.told();
        for (alias, entry) in config.repositories() {
            let Some(id) = &entry.id else { continue };
            if entry.maintenance == Maintenance::Local || !plan.leaves_out(id) {
                continue;
            }
            if told.left_out_uses.insert(id.clone()) {
                log::warn!(
                    "the report to the hub leaves out the repository \"{}\", whose entry \
                     asks for maintenance \"{}\": a report names at most {} \
                     repositories, those this machine maintains itself first, so the hub \
                     doesn't know this machine uses it, and refuses another machine's claim \
                     on it only when that machine's own listing finds this one's snapshots",
                    alias.as_str(),
                    entry.maintenance.as_str(),
                    crate::pairing::MAX_REPORTED_REPOSITORIES,
                );
            }
        }
    }

    /// The agent's plans as they stand now, when they differ from those the
    /// hub last acknowledged in this session; none when they don't, or
    /// don't read. A streak of failed reads is logged once.
    async fn plans_to_tell(&self) -> Option<PlansReport> {
        let read = self.plans.as_ref()?.read().await;
        let mut told = self.told();
        told.plans_read = Some(self.clock.monotonic());
        match read {
            Ok(plans) => {
                told.plans_unreadable = false;
                (told.plans.as_ref() != Some(&plans)).then_some(plans)
            }
            Err(error) => {
                if !told.plans_unreadable {
                    log::warn!("the plans for the hub couldn't be read: {error:?}");
                }
                told.plans_unreadable = true;
                None
            }
        }
    }

    /// Whether [`PLANS_CHECK`] passed since the agent last read its plans.
    fn plans_due(&self) -> bool {
        self.plans.is_some()
            && self
                .told()
                .plans_read
                .is_none_or(|read| self.clock.monotonic().saturating_sub(read) >= PLANS_CHECK)
    }

    /// The latest progress, when it isn't the one last sent and
    /// [`PROGRESS_EVERY`] passed since then.
    fn progress_to_tell(&self) -> Option<ReportedProgress> {
        let latest = self.progress.as_ref()?.latest()?;
        let now = self.clock.monotonic();
        match &self.told().progress {
            Some((sent, at)) if *sent == latest || now.saturating_sub(*at) < PROGRESS_EVERY => None,
            _ => Some(latest),
        }
    }

    /// Whether a session has anything to tell the hub besides reports: a
    /// progress due, or plans that changed once [`PLANS_CHECK`] passed.
    async fn live_due(&self) -> bool {
        self.progress_to_tell().is_some()
            || (self.plans_due() && self.plans_to_tell().await.is_some())
    }

    /// A connection held for as long as the agent runs: it connects at
    /// once, and while the hub holds it approved, it sends a heartbeat at
    /// once and every [`HEARTBEAT_EVERY`] after, and every [`POLL`] tells
    /// the hub what `tell` does whenever its outbox holds a report
    /// the hub hasn't acknowledged, a progress is due, or its plans changed
    /// when it read them, at each connection's first look and every
    /// [`PLANS_CHECK`] after. A sync that asks for the
    /// machine's leases lists what is due and asks at each connection's
    /// first look and once [`GRANTS_EVERY`] has passed since the last that
    /// held, on the machine's clock. Heartbeats go on through the listings,
    /// so a connection that dropped is found at the next one at the latest.
    /// A failed connection, or one the hub holds pending, is tried again
    /// after [`backoff`], which starts over once the hub answered a
    /// heartbeat on a connection; one the hub holds pending while its
    /// pairing is fresh, after [`PENDING_EVERY`], so a person's approval
    /// reaches it at once (#1665). It never touches the agent's operations,
    /// so an agent that can't reach its hub backs up on schedule all the
    /// same. Given the scheduler's pulse, it holds no connection while the
    /// pulse is stale, looking again every [`POLL`], and lets go of the one
    /// it holds once the pulse goes stale, so the hub shows the machine
    /// offline (decision 196).
    /// After each session, given the machine's rules, it tells them
    /// `hub.forked` of a fork its pin keeps and hasn't marked told, whether
    /// the hub approved the machine, holds it pending or refused it
    /// (decision 215).
    pub async fn run(&self) {
        let mut wait = None;
        // Each streak of failures is logged once, at its first.
        let mut failing = false;
        let mut holding = Holding::default();
        loop {
            if self.stalled(&mut holding) {
                // Let go of on purpose: no outage of the hub to count.
                holding.contact.forget();
                self.clock.sleep(POLL).await;
                continue;
            }
            let mut fresh = false;
            let failure = match self.open().await {
                Ok((connected, Some(channel))) => {
                    let ended = self.hold(&connected, channel, &mut holding).await;
                    let answered = std::mem::take(&mut holding.answered);
                    if matches!(ended, SyncFailure::Stalled) {
                        // Let go of on purpose, and said in the log as the
                        // pulse went stale: no drop to say again.
                        wait = None;
                        None
                    } else if answered {
                        // A connection that held ending is no failure: the
                        // agent connects again after the first backoff.
                        log::info!("the connection to the hub ended; connecting again: {ended:?}");
                        wait = None;
                        None
                    } else {
                        Some(ended)
                    }
                }
                Ok((connected, None)) => {
                    // A machine its hub holds pending has no hub to lose.
                    holding.contact.forget();
                    fresh = connected.pin.fresh_at(self.clock.now());
                    None
                }
                Err(failure) => {
                    // A signed refusal is the hub answering: a machine it
                    // refused has no hub to lose either.
                    if matches!(failure, SyncFailure::Connect(ConnectFailure::Refused(_))) {
                        holding.contact.forget();
                    }
                    Some(failure)
                }
            };
            if !failing && let Some(failure) = &failure {
                log::warn!("the agent's reports didn't reach its hub: {failure:?}");
            }
            failing = failure.is_some();
            let next = if fresh { PENDING_EVERY } else { backoff(wait) };
            wait = Some(next);
            self.after_session(&mut holding, next).await;
        }
    }

    /// Holds the approved connection `channel` until it fails: a heartbeat
    /// at once, so the hub shows the machine online, then what is due every
    /// [`POLL`] and a heartbeat every [`HEARTBEAT_EVERY`]; why it ended.
    /// The first answered heartbeat tells the machine's rules
    /// `hub.reachable` when they were told `hub.unreachable`, while the
    /// heartbeats go on (decision 199).
    /// It tells them `hub.forked` of a fork its pin keeps at its first look
    /// and every [`GRANTS_EVERY`] after, while the heartbeats go on
    /// (decision 215).
    async fn hold(
        &self,
        connected: &Connected,
        mut channel: AgentChannel,
        holding: &mut Holding,
    ) -> SyncFailure {
        let mut beat_at = self.clock.monotonic();
        if let Err(failure) = self.beat(&mut channel, &mut beat_at).await {
            return failure;
        }
        holding.answered = true;
        if let Some(at) = self.answered_beat(holding)
            && let Some(alerts) = &self.hub_alerts
            && let Err(failure) = self
                .beating_while(
                    &mut channel,
                    &mut beat_at,
                    holding,
                    self.tell_reachable(alerts, at),
                )
                .await
        {
            return failure;
        }
        // Each connection asks for the leases at its first look.
        let mut leased_at = None;
        // And looks for a fork to tell at its first look.
        holding.fork_looked = None;
        loop {
            if self.stalled(holding) {
                return SyncFailure::Stalled;
            }
            if let Err(failure) = self
                .tell_due(
                    connected,
                    &mut channel,
                    &mut beat_at,
                    &mut leased_at,
                    holding,
                )
                .await
            {
                return failure;
            }
            if let Err(failure) = self.answer_held(&mut channel).await {
                return failure;
            }
            if let Err(failure) = self
                .look_for_fork(&mut channel, &mut beat_at, holding)
                .await
            {
                return failure;
            }
            if self.clock.monotonic() >= beat_at {
                if let Err(failure) = self.beat(&mut channel, &mut beat_at).await {
                    return failure;
                }
                self.answered_beat(holding);
            }
            let left = beat_at.saturating_sub(self.clock.monotonic());
            // The hub's command, if one comes before the next poll, is
            // answered at once.
            let heard = {
                let sleep = std::pin::pin!(self.clock.sleep(POLL.min(left)));
                let listen = std::pin::pin!(self.listen(&mut channel));
                match select(sleep, listen).await {
                    Either::Left(((), _)) => None,
                    Either::Right((heard, _)) => Some(heard),
                }
            };
            if let Some(heard) = heard
                && let Err(failure) = self.reply(&mut channel, heard).await
            {
                return failure;
            }
        }
    }

    /// Tells the hub what is due on `channel`, if anything: the leases,
    /// when [`GRANTS_EVERY`] passed since `leased_at`, after the listings
    /// they need, which run while the heartbeat at `beat_at` goes on, as
    /// does telling the machine's rules of the claims the hub refused. A
    /// configuration the machine can't read skips the leases, with a
    /// warning, and keeps the connection: it is the machine's trouble, not
    /// the hub's.
    async fn tell_due(
        &self,
        connected: &Connected,
        channel: &mut AgentChannel,
        beat_at: &mut SignedDuration,
        leased_at: &mut Option<Timestamp>,
        holding: &mut Holding,
    ) -> Result<(), SyncFailure> {
        let waiting = match self.outbox.unacknowledged(None, 1).await {
            Ok(waiting) => {
                holding.unreadable = false;
                !waiting.is_empty()
            }
            Err(error) => {
                if !holding.unreadable {
                    log::warn!("the outbox couldn't be read: {error:?}");
                }
                holding.unreadable = true;
                false
            }
        };
        let started = self.clock.now();
        // A clock set back counts as time passed, so a lease is still
        // renewed.
        let leases_due =
            leased_at.is_none_or(|at| started.duration_since(at).abs() >= GRANTS_EVERY);
        if leases_due && let Some(leasing) = &self.leases {
            if let Some(listings) = &self.listings {
                self.beating_while(channel, beat_at, holding, listings.list())
                    .await?;
            }
            // A scheduler that stalled while the machine listed renews no
            // lease (decision 196, I1).
            if self.stalled(holding) {
                return Err(SyncFailure::Stalled);
            }
            match self.exchange_leases(leasing, connected, channel).await {
                Ok(taken) => {
                    holding.unconfigured = false;
                    *leased_at = Some(started);
                    // A channel that is slow to answer holds up neither
                    // the heartbeats nor the reports after it (decision
                    // 199's way with `hub.reachable`).
                    if let Some(config) = taken {
                        self.beating_while(
                            channel,
                            beat_at,
                            holding,
                            self.tell_refusals(leasing, &config),
                        )
                        .await?;
                    }
                }
                Err(SyncFailure::Config(error)) => {
                    if !holding.unconfigured {
                        log::warn!("the leases weren't asked for: {error:?}");
                    }
                    holding.unconfigured = true;
                }
                Err(failure) => return Err(failure),
            }
        }
        if !waiting && !self.live_due().await {
            return Ok(());
        }
        self.tell(connected, channel, false).await?;
        Ok(())
    }

    /// `work`, while a heartbeat goes out on `channel` whenever one is due
    /// at `beat_at`, so the hub keeps a connection that waits on it, and
    /// each command the hub sends meanwhile is answered. A scheduler's
    /// pulse gone stale by a heartbeat's turn ends it with
    /// [`SyncFailure::Stalled`] instead (decision 196).
    async fn beating_while<T>(
        &self,
        channel: &mut AgentChannel,
        beat_at: &mut SignedDuration,
        holding: &mut Holding,
        work: impl Future<Output = T>,
    ) -> Result<T, SyncFailure> {
        let mut work = std::pin::pin!(work);
        loop {
            let left = beat_at.saturating_sub(self.clock.monotonic());
            let woke = {
                let sleep = std::pin::pin!(self.clock.sleep(left));
                let listen = std::pin::pin!(self.listen(channel));
                match select(work.as_mut(), select(sleep, listen)).await {
                    Either::Left((done, _)) => return Ok(done),
                    Either::Right((Either::Left(((), _)), _)) => None,
                    Either::Right((Either::Right((heard, _)), _)) => Some(heard),
                }
            };
            match woke {
                None if self.stalled(holding) => return Err(SyncFailure::Stalled),
                None => {
                    self.beat(channel, beat_at).await?;
                    self.answered_beat(holding);
                }
                Some(heard) => self.reply(channel, heard).await?,
            }
        }
    }

    /// The hub's next command or read on `channel`, when the sync takes
    /// them; otherwise it never comes, and a frame the hub sends unasked
    /// waits for the next read.
    async fn listen(&self, channel: &mut AgentChannel) -> Result<Heard, ChannelError> {
        if self.commands.is_none() {
            return std::future::pending().await;
        }
        channel.listen().await
    }

    /// Answers `heard`, the hub's command or read, on `channel`, or ends
    /// the connection with why the listen failed.
    async fn reply(
        &self,
        channel: &mut AgentChannel,
        heard: Result<Heard, ChannelError>,
    ) -> Result<(), SyncFailure> {
        let heard = heard.map_err(SyncFailure::Channel)?;
        match &self.commands {
            Some(answer) => answer
                .answer_heard(channel, &heard)
                .await
                .map_err(SyncFailure::Channel),
            None => Ok(()),
        }
    }

    /// Answers each command the hub sent while the machine waited for
    /// another message.
    async fn answer_held(&self, channel: &mut AgentChannel) -> Result<(), SyncFailure> {
        match &self.commands {
            Some(answer) => answer
                .answer_held(channel)
                .await
                .map_err(SyncFailure::Channel),
            None => Ok(()),
        }
    }

    /// Sends a heartbeat on `channel`, naming the backups the machine runs,
    /// and waits for the hub's answer, whose prunes held the machine's
    /// leases keep; the next is due [`HEARTBEAT_EVERY`] after.
    async fn beat(
        &self,
        channel: &mut AgentChannel,
        beat_at: &mut SignedDuration,
    ) -> Result<(), SyncFailure> {
        let running = self.running.as_ref().and_then(|running| running.listed());
        channel
            .send_heartbeat(running.as_deref())
            .await
            .map_err(SyncFailure::Channel)?;
        let held = channel
            .receive_heartbeat_ack()
            .await
            .map_err(SyncFailure::Channel)?;
        if let Some(leasing) = &self.leases {
            leasing.leases.heard_holds(held);
        }
        *beat_at = self.clock.monotonic().saturating_add(HEARTBEAT_EVERY);
        Ok(())
    }

    /// Whether the scheduler's pulse is stale, so no connection is held;
    /// never without a pulse. A pulse that goes stale after it was fresh
    /// is said in the log, and its return; one stale from the start, as
    /// before the scheduler's first pass, isn't.
    fn stalled(&self, holding: &mut Holding) -> bool {
        let stalled = self.pulse.as_ref().is_some_and(|pulse| pulse.stale());
        let was = holding.stalled.replace(stalled);
        if stalled && was == Some(false) {
            log::warn!(
                "the scheduler hasn't passed for over 5 minutes and 30 seconds: the connection \
                 to the hub is let go of until it passes again, so the hub shows this machine \
                 offline"
            );
            holding.warned = true;
        } else if !stalled && holding.warned {
            log::info!("the scheduler passes again: connecting to the hub");
            holding.warned = false;
        }
        stalled
    }

    /// Tells the machine's rules, through `alerts`, `hub.reachable` at
    /// `at`, when the hub answered a heartbeat again after they were told
    /// `hub.unreachable`.
    async fn tell_reachable(&self, alerts: &HubAlerts, at: Timestamp) {
        let event = Event::hub_reachable(self.hostname.clone(), at);
        let (_, reports) = alerts.notify.tell_machines(&[event]).await;
        reports
            .into_iter()
            .for_each(|report| (alerts.report)(report));
    }

    /// The hub answered a heartbeat on the connection held: the count of
    /// its outage starts over. When the machine's rules were told
    /// `hub.unreachable`, the time it answered, which `hub.reachable`
    /// tells. Only the connection's first answer can return one, since no
    /// alert is told while a connection is held.
    fn answered_beat(&self, holding: &mut Holding) -> Option<Timestamp> {
        self.hub_alerts.as_ref()?;
        holding
            .contact
            .reached(conditions::sample(self.clock.as_ref()))
    }

    /// Tells the machine's rules `hub.unreachable` when it is due; how
    /// long until it falls due, when it is still to come. An alert no rule
    /// sent stays due (decision 199).
    async fn alert_unreachable(&self, holding: &mut Holding) -> Option<SignedDuration> {
        let alerts = self.hub_alerts.as_ref()?;
        let now = conditions::sample(self.clock.as_ref());
        if let Some(since) = holding.contact.due(now) {
            let event = Event::hub_unreachable(self.hostname.clone(), since);
            let (sent, reports) = alerts.notify.tell_machines(&[event]).await;
            // Each retry tells the alert again while it stays due: what is
            // left to report is said only when it changes.
            if reports != holding.alert_reports {
                reports
                    .iter()
                    .for_each(|report| (alerts.report)(report.clone()));
                holding.alert_reports = reports;
            }
            if sent.first() == Some(&true) {
                holding.contact.alerted();
            }
        }
        holding.contact.until_due(now)
    }

    /// Tells the machine's rules of the fork its pin keeps, on the held
    /// `channel`, at the connection's first look and every [`GRANTS_EVERY`]
    /// after: a fork the person gave an address to is found meanwhile. Only
    /// the telling runs while the heartbeat at `beat_at` goes on, so a rule
    /// slow to answer holds up no heartbeat; the mark, which holds the
    /// pairing attempt, runs after it, so no heartbeat's round trip holds
    /// the attempt (decision 212).
    async fn look_for_fork(
        &self,
        channel: &mut AgentChannel,
        beat_at: &mut SignedDuration,
        holding: &mut Holding,
    ) -> Result<(), SyncFailure> {
        if self.hub_alerts.is_none() {
            return Ok(());
        }
        let now = self.clock.now();
        // A clock set back counts as time passed.
        if holding
            .fork_looked
            .is_some_and(|at| now.duration_since(at).abs() < GRANTS_EVERY)
        {
            return Ok(());
        }
        holding.fork_looked = Some(now);
        let Some((alerts, id, event)) = self.fork_due(holding).await else {
            return Ok(());
        };
        if let Some(event) = event {
            let told = self
                .beating_while(
                    channel,
                    beat_at,
                    holding,
                    alerts.notify.tell_machines(&[event]),
                )
                .await?;
            if !fork_sent(alerts, holding, id, told) {
                return Ok(());
            }
        }
        self.mark_fork(holding, id).await;
        Ok(())
    }

    /// Tells the machine's rules `hub.unreachable` when it is due, then
    /// waits `next`, or until the alert falls due if sooner, while it tells
    /// them `hub.forked` of a fork the session found or one kept before
    /// (decisions 199, 212 and 215). A channel slow to take `hub.forked`
    /// holds up no alert due now. It holds up the next connection, and a
    /// `hub.unreachable` that falls due meanwhile or that no rule took, by
    /// what the telling outlasts the wait: at most one channel's telling,
    /// its secrets read and its delivery timeout, since the channels are
    /// told together, once a fork.
    async fn after_session(&self, holding: &mut Holding, next: SignedDuration) {
        // The loop wakes when the alert falls due, not at the next retry
        // only, which can be 5 minutes later.
        let until_due = self.alert_unreachable(holding).await;
        let wait = until_due.map_or(next, |until| until.min(next));
        futures::join!(self.tell_fork(holding), self.clock.sleep(wait));
    }

    /// Tells the machine's rules `hub.forked` of the fork its pin keeps,
    /// once, then marks it told in the pin (decision 212).
    async fn tell_fork(&self, holding: &mut Holding) {
        let Some((alerts, id, event)) = self.fork_due(holding).await else {
            return;
        };
        if let Some(event) = event {
            let told = alerts.notify.tell_machines(&[event]).await;
            if !fork_sent(alerts, holding, id, told) {
                return;
            }
        }
        self.mark_fork(holding, id).await;
    }

    /// The fork the pin keeps and hasn't marked told, while the sync tells
    /// the machine's rules, with its `hub.forked`; none for a fork told
    /// whose mark the pin hasn't taken, which is only to mark. A pin that
    /// reads and keeps no untold fork of the one told forgets it.
    async fn fork_due(&self, holding: &mut Holding) -> Option<(&HubAlerts, ForkId, Option<Event>)> {
        let alerts = self.hub_alerts.as_ref()?;
        // A pin that doesn't read says nothing of the fork told.
        let to_tell = self.connect.fork_to_tell().await.ok()?;
        let id = to_tell.as_ref().map(|(id, _)| *id);
        // A pin that keeps no untold fork of the one told, none or another
        // or that one marked, says from now on whether a fork is told, so a
        // later fork of the same keys and instant is told, and its mark's
        // refusal logged.
        if holding.fork_told != id {
            holding.forget_fork();
        }
        let (id, hubs) = to_tell?;
        let event = (holding.fork_told != Some(id))
            .then(|| Event::hub_forked(self.hostname.clone(), &hubs));
        Some((alerts, id, event))
    }

    /// Marks `id` told in the pin. A pin that can't take the mark is
    /// logged once a fork; the fork stays told in memory meanwhile.
    async fn mark_fork(&self, holding: &mut Holding, id: ForkId) {
        match self.connect.fork_told(id).await {
            // The pin keeps the mark, or no longer keeps the fork: it says
            // from now on whether a fork is told, so a later fork of the
            // same keys and instant is told, and its mark's refusal logged.
            Ok(()) => holding.forget_fork(),
            // Another attempt holds the counter, or the pin didn't read:
            // the next look marks it.
            Err(ForkMarkFailed::Read(_)) => {}
            Err(failed) => {
                if holding.fork_mark_warned != Some(id) {
                    log::warn!(
                        "the pin couldn't keep that this machine's rules were told of two hubs \
                         recovered from one Recovery Kit; a restart tells them once more: \
                         {failed:?}"
                    );
                    holding.fork_mark_warned = Some(id);
                }
            }
        }
    }
}

impl Holding {
    /// Leaves it to the pin to say whether a fork is told, and whether its
    /// mark's refusal was logged.
    fn forget_fork(&mut self) {
        self.fork_told = None;
        self.fork_mark_warned = None;
    }
}

/// What the sync loop keeps from one connection to the next.
#[derive(Default)]
struct Holding {
    /// Whether the outbox couldn't be read at the last look, so a streak
    /// of failed reads is logged once.
    unreadable: bool,
    /// Whether the configuration couldn't be read for the leases at the
    /// last try, so a streak of those is logged once.
    unconfigured: bool,
    /// Whether the hub answered a heartbeat on the connection held now.
    answered: bool,
    /// Whether the scheduler's pulse was stale at the last look; none
    /// before the first.
    stalled: Option<bool>,
    /// Whether a stale pulse was said in the log, so its return is too.
    warned: bool,
    /// When the hub last answered the machine approved, and whether its
    /// outage was told (decision 199).
    contact: HubContact,
    /// What telling `hub.unreachable` last left to report, so a streak of
    /// the same is reported once.
    alert_reports: Vec<Report>,
    /// The fork a rule was sent `hub.forked` of, kept here until the pin
    /// takes the mark, or a look sees the pin keep no untold fork of it, so
    /// a pin that can't take the mark tells it at most once a daemon start
    /// (decision 212).
    fork_told: Option<ForkId>,
    /// What telling `hub.forked` last left to report, so a streak of the
    /// same is reported once.
    fork_reports: Vec<Report>,
    /// The fork whose mark the pin refused, said in the log once while
    /// `fork_told` holds it, and forgotten with it.
    fork_mark_warned: Option<ForkId>,
    /// When the held connection last looked for a fork to tell, so it
    /// looks again only every [`GRANTS_EVERY`].
    fork_looked: Option<Timestamp>,
}

/// Takes what telling `hub.forked` of `id` did: what it left to report is
/// reported when it changed, and once a rule sent it, the fork is told in
/// `holding`. A fork no rule sends stays to tell, so a rule added later
/// tells it. Says whether a rule sent it.
fn fork_sent(
    alerts: &HubAlerts,
    holding: &mut Holding,
    id: ForkId,
    (sent, reports): (Vec<bool>, Vec<Report>),
) -> bool {
    if reports != holding.fork_reports {
        reports
            .iter()
            .for_each(|report| (alerts.report)(report.clone()));
        holding.fork_reports = reports;
    }
    let sent = sent.first() == Some(&true);
    if sent {
        holding.fork_told = Some(id);
    }
    sent
}

/// How long to wait after a failed session that followed a wait of
/// `previous`, none after a session that held: [`FIRST_BACKOFF`], doubled
/// each time up to [`LONGEST_BACKOFF`].
pub fn backoff(previous: Option<SignedDuration>) -> SignedDuration {
    previous.map_or(FIRST_BACKOFF, |previous| {
        previous
            .checked_mul(2)
            .map_or(LONGEST_BACKOFF, |doubled| doubled.min(LONGEST_BACKOFF))
    })
}

/// The machine's own words for a failure of `code`, from its event's
/// arguments: the code's arguments as typed, and the engine's words cut to
/// at most 1 KiB (decision 187). The event carries the masked words, as the
/// operation log holds them.
fn failure_words(code: ErrorCode, args: &[api::MsgArg]) -> FailureWords {
    let error = ErrorDto::from_positional(code, args);
    FailureWords {
        args: (!error.args.is_empty())
            .then(|| serde_json::to_string(&error.args).ok())
            .flatten(),
        detail: error.detail.as_deref().and_then(FailureDetail::cut),
    }
}

/// The wire name of a warning's code: the name it serializes to.
fn warning_name(code: WarningCode) -> Option<WireName> {
    WireName::parse(serde_json::to_value(code).ok()?.as_str()?).ok()
}

#[cfg(test)]
mod tests;
