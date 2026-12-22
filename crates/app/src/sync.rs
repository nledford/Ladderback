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
//!
//! [`HEARTBEAT_EVERY`]: domain::fleet::HEARTBEAT_EVERY

use std::collections::BTreeSet;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, PoisonError};

use domain::fleet::{
    AckRefused, Approval, Fingerprint, Hostname, MachineCheck, MachineZone, PairRefusal,
    PlansReport, PublicKey, ReportedProgress,
};
use domain::{AgentId, RepositoryId, SignedDuration};

use crate::hub_commands::AnswerHubCommands;
use crate::leases::MaintenanceLeases;
use crate::machine::MachineStanding;
use crate::notifications::{Notify, Report};
use crate::others_snapshots::{ListingsDue, OthersSnapshots};
use crate::pairing::{
    AgentChannel, ChannelError, ConnectFailure, ConnectToHub, Connected, Introduction, Takes,
};
use crate::ports::{
    Clock, ConfigError, ConfigStore, DriveFlush, OperationStore, Outbox, StoreError,
};
use crate::pulse::Pulse;
use crate::running::RunningBackups;

mod fork;
mod held;
mod leases;
mod live;
mod refused;
mod reports;

use held::Holding;
use leases::Leasing;
pub use reports::RecordReports;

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
    /// The progress last sent in this session; none since the agent started
    /// or last connected.
    progress: Option<ReportedProgress>,
    /// When the agent last sent a progress, in this session or one before,
    /// so a connection that drops and comes back sends none sooner than
    /// [`PROGRESS_EVERY`] after it.
    progress_sent: Option<SignedDuration>,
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
        let (connected, Some(mut channel)) = self.open(&mut Holding::default()).await? else {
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
    /// and the progress it told, so its first look tells them whatever they
    /// hold, as a hub may have dropped or lost what it was told (§7.2,
    /// #1699, #1703): the progress once [`PROGRESS_EVERY`] passed since the
    /// last sent. What the handshake said of a streak of refusals of the
    /// machine's build goes to `holding`, before the outbox can fail the
    /// session (#2031).
    async fn open(
        &self,
        holding: &mut Holding,
    ) -> Result<(Connected, Option<AgentChannel>), SyncFailure> {
        // An outbox whose position can't be read ends the session with
        // nothing sent, as a new epoch that can't be started does: stated as
        // none, its reports at places the hub took would be let go of.
        let stated = self.outbox.position().await.map_err(SyncFailure::Store)?;
        let takes = match &self.commands {
            Some(answer) => Takes::AnsweredBy(Arc::clone(answer)),
            None => Takes::Said(None),
        };
        let leaving = match &self.leases {
            Some(leasing) => crate::pairing::AfterLeaving {
                old_hub_gone: leasing.leases.old_hub_gone().await,
                held: leasing.leases.reported_hold().await,
            },
            None => crate::pairing::AfterLeaving::default(),
        };
        // Nothing said when it can't be worked out: the hub then shows none.
        let summary = match &self.leases {
            Some(leasing) => {
                crate::pairing::summary_now(leasing.config.as_ref(), &leasing.leases).await
            }
            None => None,
        };
        let connected = self
            .connect
            .connect_introducing(
                self.agent_id,
                Introduction {
                    hostname: self.hostname.clone(),
                    zone: self.zone.clone(),
                    outbox: stated,
                    takes,
                    leaving,
                    summary,
                },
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
        if let Some(heard) = &self.heard {
            match &connected {
                // Shown on the machine's page only, never acted on (#2031).
                Err(ConnectFailure::VersionMismatch(mismatch)) => {
                    heard.refused(mismatch, self.clock.now());
                }
                // The hub's answer to the proof read with this build, a
                // signed refusal or a `Welcome` that doesn't hold: the
                // builds read each other's frames again. A fork is found in
                // the `Challenge`, which every build reads, so says nothing.
                Err(ConnectFailure::Refused(_) | ConnectFailure::Welcome(_)) => heard.read_again(),
                _ => {}
            }
        }
        // A streak of refusals of this build, told once (#2031).
        holding.opened(connected.as_ref().map(|_| ()), self.clock.now());
        let (connected, channel) = connected.map_err(SyncFailure::Connect)?;
        if let Some(heard) = &self.heard {
            heard.connected(&connected);
        }
        // Read and told at the session's first look, unchanged or not.
        {
            let mut told = self.told();
            told.plans = None;
            told.plans_read = None;
            told.progress = None;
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

    fn told(&self) -> std::sync::MutexGuard<'_, Told> {
        self.told.lock().unwrap_or_else(PoisonError::into_inner)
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
    /// (decision 215), and `hub.refused` once for a streak of sessions the
    /// pinned hub refused for the machine's build, again only after a
    /// handshake passes (#2031).
    ///
    /// [`HEARTBEAT_EVERY`]: domain::fleet::HEARTBEAT_EVERY
    pub async fn run(&self) {
        let mut wait = None;
        // Each streak of failures is logged once, at its first.
        let mut failing = false;
        let mut holding = Holding::default();
        let mut told_of = None;
        self.tell_refusing(&mut told_of).await;
        loop {
            if self.stalled(&mut holding) {
                // Let go of on purpose: no outage of the hub to count.
                holding.contact.forget();
                self.clock.sleep(POLL).await;
                continue;
            }
            let mut fresh = false;
            let opened = self.open(&mut holding).await;
            if opened.is_ok() {
                // The connection may have followed a recovery, which drops
                // the consent.
                self.tell_refusing(&mut told_of).await;
            }
            let failure = match opened {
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
}

impl SyncWithHub {
    /// Logs, once for each hub the machine comes to pin (`told_of` is the
    /// last), that it refuses that hub's commands, and how to allow them:
    /// nothing else on the machine says so after an upgrade or a recovery
    /// left its pin with no consent (decision 259). The person may have
    /// refused them on purpose, so it is no warning.
    async fn tell_refusing(&self, told_of: &mut Option<PublicKey>) {
        let Some(answers) = &self.commands else {
            return;
        };
        let Some(pin) = answers.pin().await else {
            return;
        };
        if told_of.replace(pin.hub_key) == Some(pin.hub_key) || pin.consents_to_commands() {
            return;
        }
        log::info!(
            "this machine refuses the commands of its hub {}; if you allowed them before \
             Ladderback was upgraded or the hub was recovered, allow them again with \
             `ladderback pair {} --hub-commands`",
            Fingerprint::of_key(&pin.hub_key),
            pin.given_address.as_ref().unwrap_or(&pin.address).as_str(),
        );
    }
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

#[cfg(test)]
mod tests;
