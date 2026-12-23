//! The hub's dashboard (technical design §4.3, §4.4; #569): each approved
//! machine as the hub last listed it, or the copy taken when the reader
//! paused live updates (A3, decision 65), how many changes wait, what the
//! resume says, which events read the machines again, and how a machine's
//! times read beside the viewer's (#115). Decided here, on the host;
//! `dashboard_page.rs` reads the machines and draws them.
//!
//! As on the Machines tab (`machines_list.rs`), the page goes on reading
//! while it is paused and shows the copy; resuming drops it.

use api::{
    AgainstHubDto, AttentionDto, HubMachineDto, HubMachinesDto, IanaZone, MachineDto,
    MachineOperationDto, MachineOutcomeDto, MachinePlanDto, MachinePlanRunDto, MachinePlansDto,
    MachineProgressDto, MachineVersionDto, MsgArg, RefusedClaimDto, RefusedClaimReasonDto,
    RepositoryAttentionDto, RepositoryConditionDto, ScheduledMaintenanceDto, SkipReasonDto,
    StatusDto, UiEvent, UntoldFailuresDto,
};
use l10n::{MessageId, msg};
use leptos::prelude::*;

use crate::backend::{OperationsState, Progress};
use crate::components::State;
use crate::components::status_badge::rules::BadgeState;
use crate::wording::{Words, kind_code, reason_code};

/// The machines as they were when the reader paused them, the hub's own
/// and the time the cards were read at with them.
#[derive(Clone)]
struct Held {
    machines: Vec<HubMachineDto>,
    state: State,
    own: Own,
    now: i64,
}

/// What the page has read of the hub's own machine: nothing yet, its
/// card's machine, none when the hub didn't say who it is (decision 175),
/// or nothing, a read of it gone unanswered past its patience while the
/// page asks again (#1692). Boxed so that a `Waiting` doesn't take a whole
/// machine's room.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum Own {
    #[default]
    Waiting,
    Read(Option<Box<HubMachineDto>>),
    Unanswered(Unread),
}

/// Which read of the hub's own machine went unanswered: who it is, or,
/// once that is known, its status, which holds its verdict.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Unread {
    Identity,
    Status,
}

impl Own {
    /// The card the hub's own machine shows, if any: a pause counts a
    /// change of it, not of a read that changes no card.
    pub(crate) fn card(&self) -> Option<&HubMachineDto> {
        match self {
            Self::Read(Some(machine)) => Some(machine),
            Self::Read(None) | Self::Waiting | Self::Unanswered(_) => None,
        }
    }

    /// How many machines this counts as needing attention beside the
    /// cards: the hub's own, once its read went unanswered, as its verdict
    /// is missing and never reads as covered (decision 200, point 4).
    fn unread(&self) -> usize {
        usize::from(matches!(self, Self::Unanswered(_)))
    }
}

/// The machines as the hub last listed them, whether a read has answered,
/// and the copy the page shows while the reader has paused it.
#[derive(Clone, Copy)]
pub(crate) struct Fleet {
    /// The approved machines as the hub last listed them, oldest first.
    pub(crate) machines: RwSignal<Vec<HubMachineDto>>,
    /// Whether a read has answered.
    pub(crate) state: RwSignal<State>,
    /// The hub's own machine, as the page reads it.
    pub(crate) own: RwSignal<Own>,
    /// The time the cards are read at (ms since the Unix epoch).
    pub(crate) now: RwSignal<i64>,
    /// Which scheduled plans' failed backups no notification rule on the
    /// hub would tell (#1730), from its status as last read, so the
    /// dashboard's warning follows each read again.
    pub(crate) untold: RwSignal<Option<UntoldFailuresDto>>,
    held: RwSignal<Option<Held>>,
}

impl Fleet {
    pub(crate) fn new() -> Self {
        Self {
            machines: RwSignal::new(Vec::new()),
            state: RwSignal::new(State::Loading),
            own: RwSignal::new(Own::Waiting),
            now: RwSignal::new(0),
            untold: RwSignal::new(None),
            held: RwSignal::new(None),
        }
    }

    /// The machine ID of the hub's own card, as the page shows it.
    pub(crate) fn own_id(self) -> Signal<Option<String>> {
        let own = self.shown_own();
        Signal::derive(move || own.with(|own| own.card().map(|machine| machine.machine_id.clone())))
    }

    /// The time the cards the page shows are read at.
    pub(crate) fn shown_now(self) -> Signal<i64> {
        Signal::derive(move || {
            self.held
                .with(|held| held.as_ref().map(|held| held.now))
                .unwrap_or_else(|| self.now.get())
        })
    }

    /// The hub's own machine, as the page shows it.
    fn shown_own(self) -> Signal<Own> {
        Signal::derive(move || {
            self.held
                .with(|held| held.as_ref().map(|held| held.own.clone()))
                .unwrap_or_else(|| self.own.get())
        })
    }

    /// Notes that a read of the hub's own machine went unanswered past its
    /// patience: who it is, or its status once `identity_known`. A page
    /// still waiting for it shows the approved machines without it, and
    /// one that has read it keeps it. A page gone already takes no note.
    pub(crate) fn own_unanswered(self, identity_known: bool) {
        let unread = if identity_known {
            Unread::Status
        } else {
            Unread::Identity
        };
        if self
            .own
            .try_with_untracked(|own| matches!(own, Own::Waiting | Own::Unanswered(_)))
            == Some(true)
        {
            let _ = self.own.try_set(Own::Unanswered(unread));
        }
    }

    /// What the page says while it shows that the hub's own machine
    /// couldn't be read: that the hub didn't say which machine it is, or
    /// that its status went unanswered; none while it could be.
    pub(crate) fn own_unread(self) -> Signal<Option<MessageId>> {
        let own = self.shown_own();
        Signal::derive(move || {
            own.with(|own| match own {
                Own::Unanswered(Unread::Identity) => Some(msg::UI_DASHBOARD_OWN_UNANSWERED),
                Own::Unanswered(Unread::Status) => Some(msg::UI_DASHBOARD_OWN_STATUS_UNANSWERED),
                Own::Waiting | Own::Read(_) => None,
            })
        })
    }

    /// Holds the machines as they are now; a page already paused keeps the
    /// copy it took then.
    pub(crate) fn pause(self) {
        if self.held.with_untracked(Option::is_some) {
            return;
        }
        self.held.set(Some(Held {
            machines: self.machines.get_untracked(),
            state: self.state.get_untracked(),
            own: self.own.get_untracked(),
            now: self.now.get_untracked(),
        }));
    }

    /// Shows the latest machines again, and what is said of it: how many
    /// changed while the page was paused.
    pub(crate) fn resume(self) -> Words {
        let changed = self.pending_untracked();
        self.held.set(None);
        resumed(changed)
    }

    /// Whether the reader has paused the page.
    pub(crate) fn paused(self) -> bool {
        self.held.with(Option::is_some)
    }

    /// Drops the copy the reader paused, saying nothing: the page that
    /// paused it is gone, and a pause ends with its page (decision 65), as
    /// the fleet the header counts outlives it.
    pub(crate) fn release(self) {
        let _ = self.held.try_set(None);
    }

    /// Forgets all the fleet has read, as a fleet new: once following it
    /// stops (signing out, or the daemon no longer a hub), what it read
    /// was another session's, and the next shows "Loading…" until its own
    /// read lands.
    pub(crate) fn reset(self) {
        let _ = self.machines.try_set(Vec::new());
        let _ = self.state.try_set(State::Loading);
        let _ = self.own.try_set(Own::Waiting);
        let _ = self.held.try_set(None);
        let _ = self.now.try_set(0);
        let _ = self.untold.try_set(None);
    }

    /// How many machines the page shows need attention: held while paused,
    /// as the cards are (#1894), the hub's own among them while its read
    /// goes unanswered.
    pub(crate) fn attention(self) -> Signal<usize> {
        let shown = self.shown();
        let own = self.shown_own();
        Signal::derive(move || {
            shown.with(|machines| attention_count(machines)) + own.with(Own::unread)
        })
    }

    /// How many machines the header's Machines link says need attention on
    /// the page at `path` (decision 200): on the dashboard and a machine's
    /// page, live, held by their pause as the cards are; on any other page,
    /// as the fleet read them when the page opened, or once its first read
    /// landed, unchanged until another page opens.
    pub(crate) fn header_attention(self, path: Signal<String>) -> Signal<usize> {
        let live = self.attention();
        let counted = Memo::new(move |before: Option<&(String, Option<usize>)>| {
            let path = path.get();
            if counts_live(&path) {
                return (path, Some(live.get()));
            }
            // Held while the reader stays on the page, unless the fleet has
            // been reset since (signed out and in again).
            if let Some((opened, Some(count))) = before
                && *opened == path
                && self.state.with(|state| *state != State::Loading)
            {
                return (path, Some(*count));
            }
            // Tracked until the first read lands, the hub's own with it;
            // untracked after, so what the fleet reads meanwhile waits for
            // the next page.
            let read = self.state.with(|state| *state != State::Loading)
                && self.own.with(|own| *own != Own::Waiting);
            let count = read.then(|| {
                let own = self.own.get_untracked();
                let unread = own.unread();
                attention_count(&with_own(self.machines.get_untracked(), own)) + unread
            });
            (path, count)
        });
        Signal::derive(move || counted.with(|(_, count)| count.unwrap_or(0)))
    }

    /// Whether a read has answered, as the page shows it: the page waits
    /// for the hub's own machine too.
    pub(crate) fn shown_state(self) -> Signal<State> {
        Signal::derive(move || {
            let (state, own_read) = self
                .held
                .with(|held| {
                    held.as_ref()
                        .map(|held| (held.state, held.own != Own::Waiting))
                })
                .unwrap_or_else(|| (self.state.get(), self.own.with(|own| *own != Own::Waiting)));
            if state == State::Ready && !own_read {
                State::Loading
            } else {
                state
            }
        })
    }

    /// The machines the page shows: the hub's own first, then each
    /// approved one, oldest first.
    pub(crate) fn shown(self) -> Signal<Vec<HubMachineDto>> {
        let own = self.shown_own();
        Signal::derive(move || {
            let machines = self.held.with(|held| match held {
                Some(held) => held.machines.clone(),
                None => self.machines.get(),
            });
            with_own(machines, own.get())
        })
    }

    /// How many changes wait for the resume, the hub's own machine's among
    /// them; none when not paused.
    pub(crate) fn pending(self) -> usize {
        self.held.with(|held| {
            held.as_ref().map_or(0, |held| {
                self.machines
                    .with(|machines| changes_since(&held.machines, machines))
                    + self
                        .own
                        .with(|own| usize::from(own.card() != held.own.card()))
            })
        })
    }

    fn pending_untracked(self) -> usize {
        self.held.with_untracked(|held| {
            held.as_ref().map_or(0, |held| {
                self.machines
                    .with_untracked(|machines| changes_since(&held.machines, machines))
                    + self
                        .own
                        .with_untracked(|own| usize::from(own.card() != held.own.card()))
            })
        })
    }
}

/// Whether a machine's page is a page not found: the machines are read,
/// the machine its address names isn't among them, and the hub's own
/// machine, which it may be, was read too, not left unanswered (#1692).
pub(crate) fn not_found(state: State, found: bool, own_unread: bool) -> bool {
    state == State::Ready && !found && !own_unread
}

/// Whether `event` asks the dashboard to read its machines again: a
/// machine was approved or removed, came online or went offline, or the
/// hub took one of a machine's reports, its plans or its running
/// operation's progress, or decided its claims (decision 210), or a
/// machine's refused connection started, changed or cleared (#2031).
pub(crate) fn reads_again(event: &UiEvent) -> bool {
    matches!(
        event,
        UiEvent::MachineApproved { .. }
            | UiEvent::MachineRemoved { .. }
            | UiEvent::MachineOnline { .. }
            | UiEvent::MachineOffline { .. }
            | UiEvent::MachineReported { .. }
            | UiEvent::MachinePlans { .. }
            | UiEvent::MachineProgress { .. }
            | UiEvent::MachineClaims { .. }
            | UiEvent::MachineRefused { .. }
    )
}

/// What the shared progress bar draws of a machine's latest `progress`
/// (decision 83): heard at its `at`, which starts its measure too, since
/// the hub keeps only the latest; no time for an `at` that can't be read.
/// Of its operation's run, since that latest can be of another operation
/// than the one before it (#2330).
pub(crate) fn progress_reading(progress: &MachineProgressDto) -> Progress {
    let at = progress.at.parse::<jiff::Timestamp>().ok();
    Progress {
        step: progress.step,
        unit: progress.unit,
        current: progress.current,
        total: progress.total,
        reported_at: at,
        since: at,
        run: crate::backend::run_of(&progress.operation),
    }
}

/// What a running machine's progress bar says it does in place of its
/// step's words, and is named by (#1791): backing up the plan that runs,
/// while its step is backing up, its plans name one plan whose last run is
/// running, and the run the bar measures started when that plan's run did,
/// to the second. None otherwise, as when its plans haven't said yet, name
/// several, or still name a run that has ended while the next one backs
/// up (a machine's plans are read once a minute), so the bar says its step.
pub(crate) fn progress_words(machine: &HubMachineDto) -> Option<Words> {
    let progress = machine.progress.as_ref()?;
    if progress.step != Some(api::OperationStep::BackingUp) {
        return None;
    }
    let second = |at: &str| Some(at.parse::<jiff::Timestamp>().ok()?.as_second());
    let started = machine
        .operations
        .iter()
        .find(|operation| operation.operation == progress.operation)?
        .started_at
        .as_deref()
        .and_then(second)?;
    let mut running = machine.plans.as_ref()?.plans.iter().filter(|plan| {
        plan.last_run
            .as_ref()
            .is_some_and(|run| run.status == "running")
    });
    let plan = running.next()?;
    if running.next().is_some() {
        return None;
    }
    let run = plan.last_run.as_ref()?;
    (second(&run.at)? == started).then(|| Words {
        id: msg::UI_MACHINE_CARD_BACKING_UP,
        args: vec![("plan", MsgArg::Text(plan.plan.clone()))],
    })
}

/// How many machines read otherwise in `now` than in `held`: each that
/// came, went or changed what its card shows counts once.
pub(crate) fn changes_since(held: &[HubMachineDto], now: &[HubMachineDto]) -> usize {
    let went_or_changed = held
        .iter()
        .filter(|before| !now.iter().any(|machine| reads_the_same(before, machine)))
        .count();
    let came = now
        .iter()
        .filter(|machine| {
            !held
                .iter()
                .any(|before| before.machine_id == machine.machine_id)
        })
        .count();
    went_or_changed + came
}

/// Whether `a` and `b` read the same on a card: in all but when the
/// verdict next changes (`review-at`), which a card doesn't show.
fn reads_the_same(a: &HubMachineDto, b: &HubMachineDto) -> bool {
    fn shown(
        coverage: Option<&api::CoverageDto>,
    ) -> Option<(&Option<api::AttentionDto>, &Option<api::LastGoodBackupDto>)> {
        coverage.map(|coverage| (&coverage.attention, &coverage.last_good_backup))
    }
    let HubMachineDto {
        machine_id,
        hostname,
        last_seen,
        online,
        zone,
        version,
        reports_dropped,
        operations,
        plans,
        progress,
        accepts,
        coverage,
        repository_attention,
        repository_attention_left_out,
        refused_claims,
        refused_connection,
    } = a;
    *machine_id == b.machine_id
        && *hostname == b.hostname
        && *last_seen == b.last_seen
        && *online == b.online
        && *zone == b.zone
        && *version == b.version
        && *reports_dropped == b.reports_dropped
        && *operations == b.operations
        && *plans == b.plans
        && *progress == b.progress
        && *accepts == b.accepts
        && *repository_attention == b.repository_attention
        && *repository_attention_left_out == b.repository_attention_left_out
        && *refused_claims == b.refused_claims
        && *refused_connection == b.refused_connection
        && shown(coverage.as_ref()) == shown(b.coverage.as_ref())
}

/// What the resume says, with `changed` machines changed meanwhile.
pub(crate) fn resumed(changed: usize) -> Words {
    Words {
        id: msg::UI_DASHBOARD_RESUMED,
        args: vec![(
            "count",
            MsgArg::Count(u64::try_from(changed).unwrap_or(u64::MAX)),
        )],
    }
}

/// How an operation's outcome reads in its badge: its state, and its words.
pub(crate) fn outcome_badge(outcome: MachineOutcomeDto) -> (BadgeState, MessageId) {
    match outcome {
        MachineOutcomeDto::Running => (BadgeState::Running, msg::UI_STATUS_RUNNING),
        MachineOutcomeDto::Succeeded => (BadgeState::Succeeded, msg::UI_STATUS_SUCCEEDED),
        MachineOutcomeDto::Failed => (BadgeState::Failed, msg::UI_STATUS_FAILED),
        MachineOutcomeDto::Canceled => (BadgeState::Canceled, msg::UI_STATUS_CANCELED),
    }
}

/// What a machine's table of plans says while it lists none: that the
/// machine reported no plans, or, before its first report reached the
/// hub, that it hasn't reported them yet.
pub(crate) fn no_plans(plans: Option<&MachinePlansDto>) -> MessageId {
    match plans {
        Some(_) => msg::UI_DASHBOARD_PLANS_NONE,
        None => msg::UI_DASHBOARD_NO_PLANS,
    }
}

/// What a machine's section says of its connection: that it is online now,
/// while the hub holds its connection, or when it last connected (§16,
/// decision 159).
pub(crate) fn connection_line(online: bool) -> MessageId {
    if online {
        msg::UI_DASHBOARD_ONLINE_NOW
    } else {
        msg::UI_DASHBOARD_LAST_CONNECTED
    }
}

/// How the instant `at` (RFC 3339) reads on the dashboard: in the viewer's
/// zone, and after it in the machine's own `zone` when the machine gave one
/// and it differs from the viewer's (#115). `None` when `at` can't be read.
pub(crate) fn instant(at: &str, viewer: Option<&IanaZone>, zone: Option<&str>) -> Option<Words> {
    let utc_ms = at.parse::<jiff::Timestamp>().ok()?.as_millisecond();
    let time = MsgArg::Timestamp {
        utc_ms,
        zone: viewer.cloned(),
    };
    let there = zone
        .and_then(|zone| IanaZone::new(zone).ok())
        .filter(|zone| Some(zone) != viewer);
    Some(match there {
        None => Words {
            id: msg::UI_INSTANT,
            args: vec![("when", time)],
        },
        Some(there) => {
            let name = MsgArg::Text(there.as_str().to_owned());
            Words {
                id: msg::UI_DASHBOARD_TIME_ELSEWHERE,
                args: vec![
                    ("time", time),
                    (
                        "there",
                        MsgArg::Timestamp {
                            utc_ms,
                            zone: Some(there),
                        },
                    ),
                    ("zone", name),
                ],
            }
        }
    })
}

/// How long past its time a planned run may stand before **Next run** says
/// it was due: a machine reads its plans every 60 seconds and sends them
/// when they change (§7.2), and its clock and the viewer's may be a few
/// minutes apart. Whether the machine needs attention for it is the hub's
/// verdict (decision 198), not this.
pub(crate) const DUE_AFTER_MS: i64 = 5 * 60 * 1000;

/// Why a machine needs attention, as the hub's verdict names it (decision
/// 198, point 5), the first reason that holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Attention {
    /// It hasn't reported its plans 15 minutes after its approval.
    NotReported,
    /// It reported no plans.
    NoPlans,
    /// The plan's last run failed.
    Failed { plan: String },
    /// A counted plan has no good backup and is past its grace; `scheduled`
    /// is false when none of the machine's plans runs on a schedule.
    NoBackupYet { plan: String, scheduled: bool },
    /// A counted plan is overdue, its last good backup `last_success`.
    Overdue {
        plan: String,
        last_success: String,
        scheduled: bool,
    },
    /// A plan of a machine before decision 198 is more than 5 minutes past
    /// its planned run `due` (decision 175's rule, which it keeps).
    PastDue { plan: String, due: String },
    /// The repository's scheduled runs of `kind` were skipped in a row
    /// (decision 184, point 6), the last of them for `reason`, none when
    /// the machine's plans don't list the skips.
    Skipped {
        repository: String,
        kind: ScheduledMaintenanceDto,
        reason: Option<SkipReasonDto>,
    },
    /// A reason this page can't name: one the hub, of a newer build than
    /// the page, names.
    Unknown,
    /// The hub gave no verdict on the machine, as a hub before decision 198
    /// doesn't: it never reads as covered.
    Unsaid,
}

/// What a card says of its machine's last good backup (decision 198,
/// point 7): when it was, none while the plan it is told for has none, and
/// that plan when more than one plan counts.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct LastGood {
    pub(crate) at: Option<String>,
    pub(crate) plan: Option<String>,
}

/// What a card's status badge says: an operation runs, how the latest run
/// that ended came out (its status as the history names it), or that none
/// has run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum CardStatus {
    Running,
    Last(String),
    Never,
}

/// When a card's machine runs next: not at all, at the earliest of its
/// plans' next runs, or that run fell due and hasn't run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum NextRun {
    NotPlanned,
    At(String),
    WasDue(String),
}

/// What a machine's card tells (decision 175, as decision 198 amends it),
/// each time in RFC 3339.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CardFacts {
    pub(crate) status: CardStatus,
    /// Its last good backup, as the hub's verdict tells it.
    pub(crate) last_good: LastGood,
    /// When the latest run that ended did, where it didn't succeed: the
    /// failure beside the last good backup (#1726).
    pub(crate) last_run: Option<String>,
    pub(crate) next_run: NextRun,
    /// How many plans it has, and how many run on a schedule; none before
    /// it reported them.
    pub(crate) plans: Option<PlanCount>,
    pub(crate) attention: Option<Attention>,
    /// Its repositories that need attention for what they hold, each said
    /// beside `attention`, never in its place (§16, decision 231).
    pub(crate) repositories: Vec<RepositoryAttentionDto>,
    /// How many more conditions of its repositories its report counts than
    /// `repositories` names (#2236).
    pub(crate) left_out: u64,
    /// How many of its claims the hub refused (decision 210); none when it
    /// refused none, so the card leaves the fact out.
    pub(crate) refused: Option<u64>,
    /// Whether the hub refuses its machine's connections because their
    /// builds don't read each other's messages (#2031).
    pub(crate) connection_refused: bool,
}

/// What the hub's pages say of `refused`, a connection of the machine
/// `hostname` the hub refused because their builds don't read each other's
/// messages (#2031): both builds, and which side to upgrade. A side that
/// named no build is said as older than the check.
pub(crate) fn refused_connection_words(
    hostname: &str,
    refused: &api::RefusedConnectionDto,
) -> Words {
    use api::RefusedOlderDto;
    let hub = refused.hub_version.clone().unwrap_or_default();
    let machine = refused.machine_version.clone().unwrap_or_default();
    let id = match (refused.older, refused.machine_version.is_some()) {
        (RefusedOlderDto::BeforeTheCheck, _) | (_, false) => {
            msg::UI_MACHINE_REFUSED_BEFORE_THE_CHECK
        }
        (RefusedOlderDto::Machine, true) => msg::UI_MACHINE_REFUSED_MACHINE_OLDER,
        (RefusedOlderDto::Hub, true) => msg::UI_MACHINE_REFUSED_HUB_OLDER,
        (RefusedOlderDto::AnotherBuild, true) => msg::UI_MACHINE_REFUSED_ANOTHER_BUILD,
    };
    Words {
        id,
        args: vec![
            ("hostname", MsgArg::Text(hostname.to_owned())),
            ("machine", MsgArg::Text(machine)),
            ("hub", MsgArg::Text(hub)),
        ],
    }
}

/// What a machine's page says of `claim`, a claim the hub refused the
/// machine `hostname` (decision 210): who holds the repository, a machine
/// removed since with its lease's end in the `viewer`'s zone while that
/// lease binds, or that other machines use it; and the way out.
pub(crate) fn refused_claim_words(
    claim: &RefusedClaimDto,
    hostname: &str,
    viewer: Option<&IanaZone>,
) -> Words {
    let text = |value: &str| MsgArg::Text(value.to_owned());
    let repository = ("repository", text(&claim.repository));
    let on = ("hostname", text(hostname));
    match (claim.reason, claim.holder.as_deref()) {
        (RefusedClaimReasonDto::Held, Some(holder)) => Words {
            id: msg::UI_MACHINE_CLAIM_REFUSED_HELD,
            args: vec![repository, ("holder", text(holder)), on],
        },
        (RefusedClaimReasonDto::Held, None) => match claim.until.as_deref().and_then(millis) {
            Some(utc_ms) => Words {
                id: msg::UI_MACHINE_CLAIM_REFUSED_HELD_REMOVED,
                args: vec![
                    repository,
                    on,
                    (
                        "until",
                        MsgArg::Timestamp {
                            utc_ms,
                            zone: viewer.cloned(),
                        },
                    ),
                ],
            },
            // No lease of it binds any more, or another's does: say what
            // held when the machine last reported.
            None => Words {
                id: msg::UI_MACHINE_CLAIM_REFUSED_HELD_REMOVED_UNDATED,
                args: vec![repository, on],
            },
        },
        (RefusedClaimReasonDto::Shared, _) => Words {
            id: msg::UI_MACHINE_CLAIM_REFUSED_SHARED,
            args: vec![repository, on],
        },
    }
}

/// How many plans a card's machine has, those it left out of its report
/// among them, and how many of those it reported run on a schedule, having
/// a next run; one it left out is never counted as scheduled, since the hub
/// can't know.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PlanCount {
    pub(crate) count: u64,
    pub(crate) scheduled: u64,
}

/// What a card says of its plans (#1882): how many, and when not all of
/// them run on a schedule, how many do: "2", "2, none scheduled", "2, 1
/// scheduled".
pub(crate) fn plan_count_words(PlanCount { count, scheduled }: PlanCount) -> Words {
    let counted = ("count", MsgArg::Count(count));
    match scheduled {
        _ if scheduled >= count => Words {
            id: msg::UI_MACHINE_CARD_PLAN_COUNT,
            args: vec![counted],
        },
        0 => Words {
            id: msg::UI_MACHINE_CARD_PLAN_COUNT_NONE_SCHEDULED,
            args: vec![counted],
        },
        _ => Words {
            id: msg::UI_MACHINE_CARD_PLAN_COUNT_SOME_SCHEDULED,
            args: vec![counted, ("scheduled", MsgArg::Count(scheduled))],
        },
    }
}

/// How many of `listed` run on a schedule: those with a next run.
fn scheduled(listed: &[MachinePlanDto]) -> u64 {
    let scheduled = listed.iter().filter(|plan| plan.next_run.is_some()).count();
    u64::try_from(scheduled).unwrap_or(u64::MAX)
}

/// The instant `at` (RFC 3339) in ms since the Unix epoch; none when it
/// can't be read.
fn millis(at: &str) -> Option<i64> {
    Some(at.parse::<jiff::Timestamp>().ok()?.as_millisecond())
}

/// Whether a run in `status` has ended: one queued or running hasn't.
fn ended(status: &str) -> bool {
    !matches!(status, "queued" | "running")
}

/// Whether a run in `status` backed up: it succeeded, with warnings or not.
fn good(status: &str) -> bool {
    matches!(status, "succeeded" | "succeeded-with-warnings")
}

/// Why `machine` needs attention, as the hub's verdict says (decision 198):
/// none when it is covered. A machine without a verdict, as from a hub or
/// a daemon before decision 198, needs attention because the hub didn't
/// say, never reading as covered. Skips name why the last of them was
/// skipped from the machine's plans.
fn attention_of(machine: &HubMachineDto) -> Option<Attention> {
    let Some(coverage) = machine.coverage.as_ref() else {
        return Some(Attention::Unsaid);
    };
    Some(match coverage.attention.as_ref()? {
        AttentionDto::NotReported => Attention::NotReported,
        AttentionDto::NoPlans => Attention::NoPlans,
        AttentionDto::Failed { plan } => Attention::Failed { plan: plan.clone() },
        AttentionDto::NoBackupYet { plan, scheduled } => Attention::NoBackupYet {
            plan: plan.clone(),
            scheduled: *scheduled,
        },
        AttentionDto::Overdue {
            plan,
            last_success,
            scheduled,
        } => Attention::Overdue {
            plan: plan.clone(),
            last_success: last_success.clone(),
            scheduled: *scheduled,
        },
        AttentionDto::PastDue { plan, due } => Attention::PastDue {
            plan: plan.clone(),
            due: due.clone(),
        },
        AttentionDto::Skipped { repository, kind } => Attention::Skipped {
            repository: repository.clone(),
            kind: *kind,
            reason: machine.plans.as_ref().and_then(|plans| {
                plans
                    .skipped_in_a_row
                    .iter()
                    .find(|skips| skips.repository == *repository && skips.kind == *kind)
                    .map(|skips| skips.reason)
            }),
        },
        AttentionDto::Unknown => Attention::Unknown,
    })
}

/// The last good backup the hub's verdict tells of `machine`, the plan
/// named when more than one counts; none without a verdict.
fn last_good_of(machine: &HubMachineDto) -> LastGood {
    machine
        .coverage
        .as_ref()
        .and_then(|coverage| coverage.last_good_backup.as_ref())
        .map(|last| LastGood {
            at: last.at.clone(),
            plan: last.named.then(|| last.plan.clone()),
        })
        .unwrap_or_default()
}

/// The longest the page waits to read again for a verdict (decision 198):
/// a day, as a page left open reads at least daily. A review further off,
/// such as a monthly plan's, reads early and finds its `review-at` again;
/// and the wait stays within what a browser's timer holds (`setTimeout`
/// takes at most 2^31 − 1 ms).
pub(crate) const REVIEW_AT_MOST: std::time::Duration = std::time::Duration::from_secs(24 * 60 * 60);

/// How long after an answer read at `read_at` the page reads again: at the
/// earliest of `reviews`, each a verdict's `review-at`, when it can next
/// change with nothing else changing (decision 198), and never later than
/// [`REVIEW_AT_MOST`]. Both are the hub's clock, so the browser's never
/// enters; none when no verdict can change by itself, or the hub didn't
/// say when it read. A `review-at` that can't be read is passed over.
pub(crate) fn review_in<'a>(
    read_at: Option<&str>,
    reviews: impl IntoIterator<Item = &'a str>,
) -> Option<std::time::Duration> {
    let read = millis(read_at?)?;
    let review = reviews.into_iter().filter_map(millis).min()?;
    let wait = u64::try_from(review.saturating_sub(read)).unwrap_or(0);
    Some(std::time::Duration::from_millis(wait).min(REVIEW_AT_MOST))
}

/// When the hub's answer `read` asks to be read again (`review_in`): at a
/// verdict's `review-at`, or when the lease of a machine removed since,
/// which holds a refused claim, stops binding (decision 210).
pub(crate) fn machines_review(read: &HubMachinesDto) -> Option<std::time::Duration> {
    review_in(
        read.read_at.as_deref(),
        read.machines.iter().flat_map(|machine| {
            let review = machine
                .coverage
                .as_ref()
                .and_then(|c| c.review_at.as_deref());
            let ends = machine
                .refused_claims
                .iter()
                .filter_map(|claim| claim.until.as_deref());
            review.into_iter().chain(ends)
        }),
    )
}

/// When the hub's own status `read` asks to be read again (`review_in`).
pub(crate) fn status_review(read: &StatusDto) -> Option<std::time::Duration> {
    review_in(
        read.read_at.as_deref(),
        read.coverage
            .as_ref()
            .and_then(|coverage| coverage.review_at.as_deref()),
    )
}

/// The most a browser's timer waits, in ms: `setTimeout` takes a signed
/// 32-bit delay, and fires at once for a longer one.
const TIMER_AT_MOST_MS: u32 = 2_147_483_647;

/// What a read landing does to its kind's one review timer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Timer {
    /// Leave it as it is.
    Keep,
    /// Stop it: no verdict can change by itself.
    Stop,
    /// Set it, in place of the one it had, to fire in this many ms.
    Set(u32),
}

/// Whether one kind of read owes the review its timer fired for (decision
/// 198): from the timer firing until an answer lands. A review whose read
/// goes unanswered is tried again, so an old verdict never stands
/// indefinitely.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Review {
    owed: bool,
}

impl Review {
    /// The timer fired: its read is owed until an answer lands.
    pub(crate) fn fired(&mut self) {
        self.owed = true;
    }

    /// What a read landing does to the timer. An `answer` sets it for when
    /// the answer asks to be read again (`machines_review`,
    /// `status_review`), or stops it when it doesn't ask. No answer, once
    /// the read `gave_up` trying (`Rereads::gives_up`) while a review is
    /// owed, sets it to try the review again after `ask_again`; otherwise
    /// it leaves the timer, as a read an event asked for may go unanswered
    /// with a review still to come.
    pub(crate) fn landed(
        &mut self,
        answer: Option<Option<std::time::Duration>>,
        gave_up: bool,
        ask_again: std::time::Duration,
    ) -> Timer {
        let set = |wait: std::time::Duration| {
            Timer::Set(
                u32::try_from(wait.as_millis())
                    .unwrap_or(TIMER_AT_MOST_MS)
                    .min(TIMER_AT_MOST_MS),
            )
        };
        match answer {
            Some(wait) => {
                self.owed = false;
                wait.map_or(Timer::Stop, set)
            }
            None if gave_up && self.owed => set(ask_again),
            None => Timer::Keep,
        }
    }
}

/// What the card of `machine` tells at `now_ms`: its status, from its
/// latest run that ended, a plan's last success standing in for its last
/// run while that waits or runs (#1693), the run that ended last where it
/// didn't succeed (#1726), its earliest next run, how many plans it has,
/// and, from the hub's verdict (decision 198), its last good backup and
/// why it needs attention. A run reads as was due once it is more than
/// [`DUE_AFTER_MS`] past while nothing runs.
pub(crate) fn card_facts(machine: &HubMachineDto, now_ms: i64) -> CardFacts {
    let listed = listed(machine);
    let running = runs(machine);
    let last = listed
        .iter()
        .filter_map(|plan| match plan.last_run.as_ref() {
            Some(run) if ended(&run.status) => Some((run.at.as_str(), run.status.as_str())),
            _ => plan.last_success.as_deref().map(|at| (at, "succeeded")),
        })
        .max_by_key(|(at, _)| millis(at));
    let status = if running {
        CardStatus::Running
    } else {
        last.map_or(CardStatus::Never, |(_, status)| {
            CardStatus::Last(status.to_owned())
        })
    };
    CardFacts {
        status,
        last_good: last_good_of(machine),
        last_run: last
            .filter(|(_, status)| !good(status))
            .map(|(at, _)| at.to_owned()),
        next_run: next_of(listed, running, now_ms),
        plans: machine.plans.as_ref().map(|plans| PlanCount {
            count: u64::try_from(plans.plans.len())
                .unwrap_or(u64::MAX)
                .saturating_add(plans.left_out),
            scheduled: scheduled(listed),
        }),
        attention: attention_of(machine),
        repositories: machine.repository_attention.clone(),
        left_out: machine.repository_attention_left_out,
        refused: u64::try_from(machine.refused_claims.len())
            .ok()
            .filter(|count| *count > 0),
        connection_refused: machine.refused_connection.is_some(),
    }
}

/// The plans `machine` reported; none before it reported them.
fn listed(machine: &HubMachineDto) -> &[MachinePlanDto] {
    machine
        .plans
        .as_ref()
        .map_or(&[], |plans| plans.plans.as_slice())
}

/// Whether `machine` runs something: an operation's progress, or an
/// operation running.
fn runs(machine: &HubMachineDto) -> bool {
    machine.progress.is_some()
        || machine
            .operations
            .iter()
            .any(|operation| operation.outcome == MachineOutcomeDto::Running)
}

/// When the card of `machine` says it runs next at `now_ms`, as
/// [`card_facts`] tells it, computed alone (#1689).
pub(crate) fn next_run(machine: &HubMachineDto, now_ms: i64) -> NextRun {
    next_of(listed(machine), runs(machine), now_ms)
}

/// The earliest next run of the plans `listed`, past due once it is more
/// than [`DUE_AFTER_MS`] past while nothing is `running`.
fn next_of(listed: &[MachinePlanDto], running: bool, now_ms: i64) -> NextRun {
    let next = listed
        .iter()
        .filter_map(|plan| {
            let at = plan.next_run.as_deref()?;
            Some((at, millis(at)?))
        })
        .min_by_key(|(_, ms)| *ms);
    match next {
        None => NextRun::NotPlanned,
        Some((at, ms)) if !running && ms.saturating_add(DUE_AFTER_MS) < now_ms => {
            NextRun::WasDue(at.to_owned())
        }
        Some((at, _)) => NextRun::At(at.to_owned()),
    }
}

/// How a card's **Last good backup** reads (decision 198, point 7): a
/// time the card writes as its age, or words, its time as `shown` writes
/// it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Telling {
    Time(String),
    Words(Words),
}

/// What a card tells of `last`, its last good backup: when it was, alone
/// or "{when} for {plan}" when it names its plan, "None yet for {plan}"
/// while that plan has none, and "None yet" with neither.
pub(crate) fn last_good_told(last: &LastGood, shown: impl Fn(&str) -> String) -> Telling {
    let plan = |plan: &String| ("plan", MsgArg::Text(plan.clone()));
    match (&last.at, &last.plan) {
        (None, None) => Telling::Words(Words {
            id: msg::UI_MACHINE_CARD_NO_BACKUP,
            args: Vec::new(),
        }),
        (Some(at), None) => Telling::Time(at.clone()),
        (None, Some(named)) => Telling::Words(Words {
            id: msg::UI_MACHINE_CARD_NO_BACKUP_OF,
            args: vec![plan(named)],
        }),
        (Some(at), Some(named)) => Telling::Words(Words {
            id: msg::UI_MACHINE_CARD_LAST_BACKUP_OF,
            args: vec![plan(named), ("when", MsgArg::Text(shown(at)))],
        }),
    }
}

/// What a card says of its machine's version (#1707): as the machine
/// wrote it, with a quiet note after it when it is older or newer than the
/// hub's own; that it hasn't given one yet.
pub(crate) fn version_words(version: Option<&MachineVersionDto>) -> Words {
    let Some(version) = version else {
        return Words {
            id: msg::UI_MACHINE_CARD_VERSION_UNREPORTED,
            args: Vec::new(),
        };
    };
    Words {
        id: match version.against_hub {
            None => msg::UI_MACHINE_CARD_VERSION_SHOWN,
            Some(AgainstHubDto::Older) => msg::UI_MACHINE_CARD_VERSION_OLDER,
            Some(AgainstHubDto::Newer) => msg::UI_MACHINE_CARD_VERSION_NEWER,
        },
        args: vec![("version", MsgArg::Text(version.version.clone()))],
    }
}

/// A count as a message's number.
fn count(n: usize) -> MsgArg {
    MsgArg::Count(u64::try_from(n).unwrap_or(u64::MAX))
}

/// What the sentence above the cards says of `machines` shown, `attention`
/// of which need it, and the hub's own, unshown but counted as needing
/// attention while it is `own_unread` (decision 200, point 4).
pub(crate) fn summary(machines: usize, attention: usize, own_unread: bool) -> Words {
    let unread = usize::from(own_unread);
    Words {
        id: msg::UI_DASHBOARD_SUMMARY,
        args: vec![
            ("count", count(machines + unread)),
            ("attention", count(attention + unread)),
        ],
    }
}

/// How many of `machines` need attention by the hub's verdict, as their
/// cards read it (`card_facts`, decision 198): the count the dashboard's
/// sentence says and the header's Machines link carries (#1894).
pub(crate) fn attention_count(machines: &[HubMachineDto]) -> usize {
    machines
        .iter()
        .filter(|machine| needs_attention(machine))
        .count()
}

/// Whether `machine` needs attention (§16, decision 231): its coverage
/// names a reason, or one of its repositories needs attention. Neither
/// stands for the other.
pub(crate) fn needs_attention(machine: &HubMachineDto) -> bool {
    attention_of(machine).is_some()
        || !machine.repository_attention.is_empty()
        || machine.repository_attention_left_out > 0
}

/// Of each machine's repositories that need attention, in `listed`'s
/// order, the ones the dashboard's sentence links to and its news tells
/// (§16, decision 231, point 2): a condition several machines report on
/// one repository, by the ID its entries record, once, on the first
/// machine whose check ends it (`clears-here`), else on the first that
/// reports it; one whose entry records no ID on each machine, as nothing
/// says two aliases name one repository. Each machine still needs
/// attention for its own, and its card says it.
pub(crate) fn once_per_repository(
    listed: &[&[RepositoryAttentionDto]],
) -> Vec<Vec<RepositoryAttentionDto>> {
    // Where each (ID, condition) is named: the machine and its entry.
    let same = |a: &RepositoryAttentionDto, b: &RepositoryAttentionDto| {
        a.repository_id.is_some()
            && a.repository_id == b.repository_id
            && a.condition == b.condition
    };
    let named_on = |attention: &RepositoryAttentionDto| {
        // A machine ends it when any of its entries naming it does.
        let mut reporting = listed.iter().enumerate().filter_map(|(machine, own)| {
            let mut matching = own.iter().filter(|other| same(other, attention)).peekable();
            matching.peek()?;
            Some((machine, matching.any(|other| other.clears_here)))
        });
        let first = reporting.clone().next().map(|(machine, _)| machine);
        reporting
            .find(|(_, clears_here)| *clears_here)
            .map(|(machine, _)| machine)
            .or(first)
    };
    listed
        .iter()
        .enumerate()
        .map(|(machine, own)| {
            own.iter()
                .filter(|attention| {
                    attention.repository_id.is_none()
                        || (named_on(attention) == Some(machine)
                            // One entry of the machine's own, when two of its
                            // aliases name the repository.
                            && own
                                .iter()
                                .find(|other| same(other, attention))
                                .is_some_and(|first| std::ptr::eq(first, *attention)))
                })
                .cloned()
                .collect()
        })
        .collect()
}

/// Why the repository of `attention` needs attention, in words: on its
/// machine's card, or in the link to the page of `hostname` when it names
/// it (§16, decision 231).
pub(crate) fn repository_words(
    attention: &RepositoryAttentionDto,
    hostname: Option<&str>,
) -> Words {
    let text = |value: &str| MsgArg::Text(value.to_owned());
    let pick = |card, link| if hostname.is_some() { link } else { card };
    let mut args = vec![("repository", text(&attention.repository))];
    let clears = text(if attention.clears_here {
        "here"
    } else {
        "owner"
    });
    let id = match attention.condition {
        RepositoryConditionDto::IndexIncomplete => {
            args.push(("clears", clears));
            pick(
                msg::UI_MACHINE_CARD_INDEX_INCOMPLETE,
                msg::UI_DASHBOARD_ATTENTION_INDEX_INCOMPLETE,
            )
        }
        RepositoryConditionDto::PacksMissing => {
            args.push(("clears", clears));
            pick(
                msg::UI_MACHINE_CARD_PACKS_MISSING,
                msg::UI_DASHBOARD_ATTENTION_PACKS_MISSING,
            )
        }
        RepositoryConditionDto::ResticWriting => {
            let locks = if attention.restic_locks_unseen {
                "unseen"
            } else {
                "seen"
            };
            args.push(("locks", text(locks)));
            pick(
                msg::UI_MACHINE_CARD_RESTIC_WRITING,
                msg::UI_DASHBOARD_ATTENTION_RESTIC_WRITING,
            )
        }
        RepositoryConditionDto::Unknown => pick(
            msg::UI_MACHINE_CARD_UNKNOWN_CONDITION,
            msg::UI_DASHBOARD_ATTENTION_UNKNOWN_CONDITION,
        ),
    };
    args.extend(hostname.map(|hostname| ("hostname", text(hostname))));
    Words { id, args }
}

/// What a card says of the conditions its machine's report counts but
/// doesn't name (#2236; §16, decision 231), after those it names: how many
/// more there are, or, where it names none, that its repositories need
/// attention; nothing when the report leaves none out.
pub(crate) fn left_out_words(facts: &CardFacts) -> Option<Words> {
    (facts.left_out > 0).then(|| Words {
        id: if facts.repositories.is_empty() {
            msg::UI_MACHINE_CARD_CONDITIONS_LEFT_OUT
        } else {
            msg::UI_MACHINE_CARD_CONDITIONS_MORE
        },
        args: vec![("count", MsgArg::Count(facts.left_out))],
    })
}

/// The conditions of a machine's repositories while the dashboard's
/// sentence names none of them, though the machine counts as needing
/// attention for them (#2236), and how many they are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Unnamed {
    /// So many its card only counts, whatever it names beside them.
    LeftOut(u64),
    /// The sentence names them on another machine (decision 231, point 2);
    /// this one's card says every one.
    OnCard(u64),
}

/// What the sentence leaves unnamed of `machine`, whose conditions it names
/// are `named` ([`once_per_repository`]'s); nothing while it names one, or
/// the machine has none.
pub(crate) fn unnamed(
    machine: &HubMachineDto,
    named: &[RepositoryAttentionDto],
) -> Option<Unnamed> {
    let left_out = machine.repository_attention_left_out;
    let on_card = machine.repository_attention.len();
    if !named.is_empty() {
        None
    } else if left_out > 0 {
        Some(Unnamed::LeftOut(left_out))
    } else {
        (on_card > 0).then(|| Unnamed::OnCard(u64::try_from(on_card).unwrap_or(u64::MAX)))
    }
}

/// The words of the link after the sentence to the page of `hostname`,
/// whose repositories' conditions the sentence leaves `unnamed`, as its
/// card says them.
pub(crate) fn unnamed_link(hostname: &str, unnamed: Unnamed) -> Words {
    let (id, count) = match unnamed {
        Unnamed::LeftOut(count) => (msg::UI_DASHBOARD_ATTENTION_CONDITIONS_LEFT_OUT, count),
        Unnamed::OnCard(count) => (msg::UI_DASHBOARD_ATTENTION_CONDITIONS_ON_CARD, count),
    };
    Words {
        id,
        args: vec![
            ("hostname", MsgArg::Text(hostname.to_owned())),
            ("count", MsgArg::Count(count)),
        ],
    }
}

/// The words of a hub's Machines link in the header (decision 200): its
/// name alone while no machine needs attention, and with how many do in
/// words while some do, never a bare number.
pub(crate) fn machines_link(attention: usize) -> Words {
    if attention == 0 {
        Words {
            id: msg::UI_NAV_MACHINES,
            args: Vec::new(),
        }
    } else {
        Words {
            id: msg::UI_NAV_MACHINES_ATTENTION,
            args: vec![("attention", count(attention))],
        }
    }
}

/// Whether the header's count follows the fleet live on the page at `path`
/// (decision 200): the dashboard's and each machine's, whose own pause
/// holds it, where the Machines link is current.
pub(crate) fn counts_live(path: &str) -> bool {
    path == "/"
        || path
            .strip_prefix("/machines")
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

/// `machines` as a page shows them, with the hub's own card first when it
/// has one; never twice, should the hub list itself among its machines.
fn with_own(mut machines: Vec<HubMachineDto>, own: Own) -> Vec<HubMachineDto> {
    if let Own::Read(Some(own)) = own {
        machines.retain(|machine| machine.machine_id != own.machine_id);
        machines.insert(0, *own);
    }
    machines
}

/// Why a card needs attention, in words, its times as `shown` writes them.
pub(crate) fn attention_words(attention: &Attention, shown: impl Fn(&str) -> String) -> Words {
    reason_words(attention, None, shown)
}

/// The words of the link after the sentence to the page of `hostname`,
/// which needs `attention`, its times as `shown` writes them.
pub(crate) fn attention_link(
    hostname: &str,
    attention: &Attention,
    shown: impl Fn(&str) -> String,
) -> Words {
    reason_words(attention, Some(hostname), shown)
}

/// Why a machine needs attention, in words: on its card, or in the link
/// to its page when `hostname` names it, which the link's words name first.
fn reason_words(
    attention: &Attention,
    hostname: Option<&str>,
    shown: impl Fn(&str) -> String,
) -> Words {
    let text = |value: &str| MsgArg::Text(value.to_owned());
    let pick = |card, link| if hostname.is_some() { link } else { card };
    let (id, args) = match attention {
        Attention::NotReported => (
            pick(
                msg::UI_MACHINE_CARD_NOT_REPORTED,
                msg::UI_DASHBOARD_ATTENTION_NOT_REPORTED,
            ),
            Vec::new(),
        ),
        Attention::NoPlans => (
            pick(
                msg::UI_MACHINE_CARD_NO_PLANS,
                msg::UI_DASHBOARD_ATTENTION_NO_PLANS,
            ),
            Vec::new(),
        ),
        Attention::Failed { plan } => (
            pick(
                msg::UI_MACHINE_CARD_FAILED,
                msg::UI_DASHBOARD_ATTENTION_FAILED,
            ),
            vec![("plan", text(plan))],
        ),
        Attention::NoBackupYet { plan, scheduled } => (
            if *scheduled {
                pick(
                    msg::UI_MACHINE_CARD_NO_BACKUP_YET,
                    msg::UI_DASHBOARD_ATTENTION_NO_BACKUP_YET,
                )
            } else {
                pick(
                    msg::UI_MACHINE_CARD_NO_BACKUP_YET_UNSCHEDULED,
                    msg::UI_DASHBOARD_ATTENTION_NO_BACKUP_YET_UNSCHEDULED,
                )
            },
            vec![("plan", text(plan))],
        ),
        Attention::Overdue {
            plan,
            last_success,
            scheduled,
        } => (
            if *scheduled {
                pick(
                    msg::UI_MACHINE_CARD_OVERDUE,
                    msg::UI_DASHBOARD_ATTENTION_OVERDUE,
                )
            } else {
                pick(
                    msg::UI_MACHINE_CARD_OVERDUE_UNSCHEDULED,
                    msg::UI_DASHBOARD_ATTENTION_OVERDUE_UNSCHEDULED,
                )
            },
            vec![("plan", text(plan)), ("when", text(&shown(last_success)))],
        ),
        Attention::PastDue { plan, due } => (
            pick(msg::UI_MACHINE_CARD_DUE, msg::UI_DASHBOARD_ATTENTION_DUE),
            vec![("plan", text(plan)), ("due", text(&shown(due)))],
        ),
        Attention::Skipped {
            repository,
            kind,
            reason,
        } => (
            pick(
                msg::UI_MACHINE_CARD_SKIPPED,
                msg::UI_DASHBOARD_ATTENTION_SKIPPED,
            ),
            vec![
                ("repository", text(repository)),
                ("kind", text(kind_code(*kind))),
                ("reason", text(reason.map_or("unsaid", reason_code))),
            ],
        ),
        Attention::Unknown => (
            pick(
                msg::UI_MACHINE_CARD_UNKNOWN_REASON,
                msg::UI_DASHBOARD_ATTENTION_UNKNOWN_REASON,
            ),
            Vec::new(),
        ),
        Attention::Unsaid => (
            pick(
                msg::UI_MACHINE_CARD_NO_VERDICT,
                msg::UI_DASHBOARD_ATTENTION_NO_VERDICT,
            ),
            Vec::new(),
        ),
    };
    Words {
        id,
        args: hostname
            .map(|hostname| ("hostname", text(hostname)))
            .into_iter()
            .chain(args)
            .collect(),
    }
}

/// How many of the hub's own operations its card's machine lists, as a
/// paired machine's report holds at most.
const OWN_OPERATIONS: usize = 10;

/// A status of the hub's own history as a machine's outcome; none for one
/// that hasn't started, or that this build doesn't know.
fn own_outcome(status: &str) -> Option<MachineOutcomeDto> {
    match status {
        "running" => Some(MachineOutcomeDto::Running),
        "succeeded" | "succeeded-with-warnings" => Some(MachineOutcomeDto::Succeeded),
        "failed" => Some(MachineOutcomeDto::Failed),
        "cancelled" => Some(MachineOutcomeDto::Canceled),
        _ => None,
    }
}

/// The hub's own machine as a card shows one (decision 175): who
/// `identity` says it is, online, since the page reads it from the hub
/// itself; its `version`, the hub's own build as the footer shows it, with
/// no note, since it is the hub's; its plans from its `status`, each one's
/// last run when it ended, or else started or was queued, and its last
/// success, as a paired machine reports them, with its repositories'
/// scheduled runs skipped in a row, in its status's order, and whether it
/// is covered, as the status decides (decision 198); its latest
/// `operations` that started, newest first, and the progress of the one
/// that runs. None without a machine ID or a hostname.
pub(crate) fn own_machine(
    identity: &MachineDto,
    status: &StatusDto,
    operations: &OperationsState,
    version: Option<&str>,
) -> Option<HubMachineDto> {
    let machine_id = identity.machine_id.clone()?;
    let hostname = identity.hostname.clone()?;
    let plans = Some(MachinePlansDto {
        plans: status
            .plans
            .iter()
            .map(|plan| MachinePlanDto {
                plan: plan.plan.id.clone(),
                last_run: plan.last.as_ref().map(|last| MachinePlanRunDto {
                    at: last
                        .finished_at
                        .as_ref()
                        .or(last.started_at.as_ref())
                        .unwrap_or(&last.queued_at)
                        .clone(),
                    status: last.status.clone(),
                }),
                last_success: plan
                    .last_success
                    .as_ref()
                    .map(|success| success.finished_at.clone()),
                next_run: plan.plan.next_run.clone(),
            })
            .collect(),
        left_out: 0,
        skipped_in_a_row: status
            .maintained
            .iter()
            .flat_map(|maintained| {
                maintained
                    .skipped_in_a_row
                    .iter()
                    .map(|skips| api::MachineSkippedInARowDto {
                        repository: maintained.repository.clone(),
                        kind: skips.kind,
                        reason: skips.reason,
                        skipped_at: skips.skipped_at.clone(),
                    })
            })
            .collect(),
    });
    let listed = operations
        .rows
        .iter()
        .filter_map(|row| {
            let summary = &row.summary;
            Some(MachineOperationDto {
                operation: summary.id.clone(),
                started_at: summary.started_at.clone(),
                ended_at: summary.finished_at.clone(),
                outcome: own_outcome(&summary.status)?,
                code: summary
                    .failure_code
                    .and_then(|code| serde_json::to_value(code).ok())
                    .and_then(|code| code.as_str().map(str::to_owned)),
                args: std::collections::BTreeMap::new(),
                detail: None,
                warnings: Vec::new(),
                more_warnings: None,
            })
        })
        .take(OWN_OPERATIONS)
        .collect();
    let progress = operations.rows.iter().find_map(|row| {
        let progress = row.progress?;
        Some(MachineProgressDto {
            operation: row.summary.id.clone(),
            step: progress.step,
            unit: progress.unit,
            current: progress.current,
            total: progress.total,
            at: progress
                .reported_at
                .or(progress.since)
                .map(|at| at.to_string())
                .unwrap_or_default(),
        })
    });
    Some(HubMachineDto {
        machine_id,
        hostname,
        last_seen: String::new(),
        online: true,
        zone: identity.zone.clone(),
        version: version.map(|version| MachineVersionDto {
            version: version.to_owned(),
            against_hub: None,
        }),
        reports_dropped: 0,
        operations: listed,
        plans,
        progress,
        accepts: Vec::new(),
        coverage: status.coverage.clone(),
        repository_attention: status.repository_attention.clone(),
        // The hub's own status names every condition it has.
        repository_attention_left_out: 0,
        refused_claims: Vec::new(),
        refused_connection: None,
    })
}

/// Each of the hub's own operations and its status, as its plans' status
/// was last read for (decision 175). The card's status and last good
/// backup come from that status, so the page reads it on opening, and
/// again each time an operation comes or its status changes, or a status
/// hint arrives; progress changes none of them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct OwnStory(Option<(u64, Vec<(String, String)>)>);

impl OwnStory {
    /// Whether `operations` tells another story than the one the status
    /// was last read for, always so before the first read, which it then
    /// becomes: whether to read the status again.
    pub(crate) fn moves_on(&mut self, operations: &OperationsState) -> bool {
        let same = self.0.as_ref().is_some_and(|(hints, read)| {
            *hints == operations.status_hints
                && read.len() == operations.rows.len()
                && read
                    .iter()
                    .zip(&operations.rows)
                    .all(|((id, status), row)| {
                        *id == row.summary.id && *status == row.summary.status
                    })
        });
        if same {
            return false;
        }
        self.0 = Some((
            operations.status_hints,
            operations
                .rows
                .iter()
                .map(|row| (row.summary.id.clone(), row.summary.status.clone()))
                .collect(),
        ));
        true
    }
}

/// How many times the page reads the hub's own status again for one next
/// run found past due while no read answers (#1689): a hub that never
/// answers gets these tries, one a tick, and no more.
const DUE_TRIES: u32 = 3;

/// When the page should read the hub's own status again because its
/// card's next run fell past due (#1689): a plan's next run can move on
/// with no operation coming or changing its status, as when a scheduled
/// run is skipped, which [`OwnStory`] would never read again for. A read
/// that answered after the run fell past due already brought what the hub
/// says of it, so only one that didn't, or none, is followed by another.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct OwnDue {
    /// When a read of the status last answered, on the page's clock (ms
    /// since the Unix epoch).
    answered: Option<i64>,
    /// The next run past due last read again for, and how many times.
    tried: Option<(String, u32)>,
}

impl OwnDue {
    /// A read of the hub's own status answered at `now_ms`.
    pub(crate) fn answered(&mut self, now_ms: i64) {
        self.answered = Some(now_ms);
    }

    /// Whether to read the status again for `next`, the hub's own card's
    /// next run as it reads at a tick: once it is past due and no read has
    /// answered since it fell due, at most [`DUE_TRIES`] times for it.
    pub(crate) fn falls(&mut self, next: &NextRun) -> bool {
        let NextRun::WasDue(at) = next else {
            return false;
        };
        let read_since = self.answered.is_some_and(|answered| {
            millis(at).is_some_and(|due| answered > due.saturating_add(DUE_AFTER_MS))
        });
        if read_since {
            return false;
        }
        let tries = match &self.tried {
            Some((tried, tries)) if tried == at => *tries,
            _ => 0,
        };
        if tries >= DUE_TRIES {
            return false;
        }
        self.tried = Some((at.clone(), tries.saturating_add(1)));
        true
    }
}

pub(crate) mod back_up;
pub(crate) mod news;

#[cfg(test)]
mod tests;
