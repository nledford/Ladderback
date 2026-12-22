//! The events the daemon sends a page over its events stream.

use serde::{Deserialize, Serialize};

use crate::{ErrorCode, MsgArg, OperationStep, ProgressUnit, ProposalStatusDto, WarningCode};

/// A group of what the daemon's status shows, named by a [`UiEvent::Changed`]
/// hint so a client knows what to read again (decision 251). Topics are only
/// ever added, never renamed or removed; an older client reads `Unknown` as
/// every topic, and a daemon this build is older than sends topics only this
/// build can read as `Unknown` too.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Topic {
    /// The plans, their states and each plan's last operation.
    Plans,
    /// The operations queued or running.
    Operations,
    /// The repositories that couldn't be read at their last attempt.
    UnreadableRepositories,
    /// What the Full Disk Access probe found.
    FullDiskAccess,
    /// Each maintained repository's scheduled maintenance, skips included.
    MaintainedRepositories,
    /// The repositories that need attention for what they hold.
    RepositoryAttention,
    /// Which failed scheduled backups a notification rule wouldn't tell.
    UntoldFailures,
    /// A topic a later daemon added; a client reads it as every topic and
    /// never sends it.
    #[serde(other)]
    Unknown,
}

/// One live update the daemon pushes to a connected page over the events
/// WebSocket (technical design §4.4): what an operation reported, or that an
/// agent came or went. Identifiers are text, counts are numbers, and times
/// are RFC 3339 strings. The daemon forwards an operation's progress and
/// warning events unchanged: coalescing is the worker's, once (§4.1). How an
/// operation started and how it ended are announced by the run that recorded
/// them, once the history has each (§4.4): a page that reads the history on
/// hearing either finds it there. A read that is no operation tells nothing:
/// no start, end, progress or warning.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum UiEvent {
    /// An operation was queued and the history now has its queued row. A page
    /// that shows the history merges it as it does the other operation events;
    /// `plan` names the plan it belongs to, when it has one, and `repository`
    /// the alias the log recorded, for a maintenance, restore or download
    /// operation, or a backup a job named one for. Either is absent when the
    /// operation has none.
    OperationQueued {
        operation: String,
        kind: String,
        plan: Option<String>,
        repository: Option<String>,
        queued_at: String,
    },
    /// An operation left the queue and is running, and the history says so.
    /// `started_at` is the history's start time.
    OperationStarted {
        operation: String,
        repository: Option<String>,
        started_at: String,
    },
    /// A running operation moved forward: in `step`, `current` of `total`,
    /// when it says, counted in `unit`. What a page is shown is one progress
    /// bar, the one the engine began last and still has open (§4.4), so its
    /// numbers are that step's. `step` is `null` when the engine names no
    /// step this build knows, and is left out by a daemon older than the
    /// field; `unit` is left out by a daemon older than its field, and then
    /// reads as a count. `at` is when the daemon heard the report, in its
    /// own clock, the one `started_at` is in, so a page can say when a run
    /// without a total last reported (§4.5); a daemon older than the field
    /// leaves it out. Progress is transient: it is never stored, and a
    /// subscriber whose buffer fills loses the oldest of these first.
    OperationProgress {
        operation: String,
        #[serde(default)]
        step: Option<OperationStep>,
        #[serde(default)]
        unit: ProgressUnit,
        current: u64,
        total: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        at: Option<String>,
    },
    /// A problem with one item that doesn't fail the operation. `args`, the
    /// item and the engine's own words, are empty for a program without the
    /// permission Snapshot contents: either can name a file.
    OperationWarning {
        operation: String,
        code: WarningCode,
        args: Vec<MsgArg>,
    },
    /// The operation ended well. The run that recorded it announces this once,
    /// after its ending hooks and its last write to the operation log, so a
    /// page that reads the history on hearing it finds the end there, unless
    /// the log lost that write. `warnings` counts the warnings the operation
    /// recorded by code, as each end's does: left out when there were none,
    /// and by a daemon older than the field.
    OperationSucceeded {
        operation: String,
        finished_at: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        warnings: Vec<WarningCount>,
    },
    /// The operation ended badly: announced like [`Self::OperationSucceeded`],
    /// for a failure the run found out itself as well as the engine's own.
    /// `args` are the failure's arguments by position, then the engine's own
    /// words ([`ErrorDto::positional`](crate::ErrorDto::positional)): empty
    /// for a program without the permission Snapshot contents, as either can
    /// name a file.
    OperationFailed {
        operation: String,
        code: ErrorCode,
        args: Vec<MsgArg>,
        finished_at: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        warnings: Vec<WarningCount>,
    },
    /// The operation was canceled: announced like
    /// [`Self::OperationSucceeded`], once the run recorded the cancel. A
    /// paired machine reports it to its hub as the operation's end (§7.2).
    // The wire keeps the British spelling: the event type is part of the API.
    #[serde(rename = "operation-cancelled")]
    OperationCanceled {
        operation: String,
        finished_at: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        warnings: Vec<WarningCount>,
    },
    /// The queued operation `operation`, which never started, left the
    /// history: a scheduled maintenance run whose turn found it held by
    /// backups, and moved it to the skipped runs, or no longer scheduled
    /// here (decision 184, point 5). A page that shows it reads the history
    /// again on hearing it.
    OperationRemoved { operation: String },
    /// Something the status shows may have changed, named by `topics`: one of
    /// each group of facts listed in [`Topic`]. The event carries no state, and
    /// an event with no topics, or with [`Topic::Unknown`], means every topic:
    /// a client reads what it shows again. Hints are coalesced by the daemon
    /// for up to 100 ms per topic. A hint with no `topics` field reads as
    /// one with none.
    Changed {
        #[serde(default)]
        topics: Vec<Topic>,
    },
    /// A plan's backup failed, and the agent retries it (`backup.retrying`,
    /// §5, §11): `operation` is the run that failed, `attempt` which of the
    /// plan's `attempts` retries this is, and `at` when it runs. Told once,
    /// when the retry is planned.
    BackupRetrying {
        operation: String,
        plan: String,
        attempt: u32,
        attempts: u32,
        at: String,
    },
    /// A backup the plan `plan`'s schedule owed didn't run and won't be
    /// made up for (`backup.missed`, §11): a planned run the agent found
    /// passed when it started or woke, on a plan that doesn't catch up
    /// (#415), or a run a stop or a crash cut off that the queue dropped
    /// (decision 183). `at` is when the run was to run: the planned run's
    /// moment, or when the stop or the crash's start owed the run. Told
    /// once per run missed.
    BackupMissed { plan: String, at: String },
    /// The machine `machine` came online at `at` (RFC 3339): the hub holds
    /// its sync connection (§7.2; §16, decision 159). A page that shows the
    /// hub's machines reads them again on hearing it.
    MachineOnline { machine: String, at: String },
    /// The machine `machine` went offline at `at`: the hub let go of its
    /// sync connection, which closed or sent nothing for 90 seconds.
    MachineOffline { machine: String, at: String },
    /// A machine paired with this hub and waits for a person's approval
    /// (§16, decision 121, "Waiting for approval"). `token` is the token ID
    /// of the pairing token it used, so the dialog that shows that token
    /// follows it, and no other (decision 193); it is left out for a
    /// machine that waits after the hub's recovery from its Recovery Kit,
    /// which used none (decision 185). Told only to a browser that sees the
    /// hub's machines; a page that lists them reads them again on hearing
    /// it.
    MachinePending {
        machine: String,
        hostname: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        token: Option<String>,
        at: String,
    },
    /// A person approved the machine `machine`.
    MachineApproved {
        machine: String,
        hostname: String,
        at: String,
    },
    /// A person removed the machine `machine`, or rejected it while it
    /// waited (§16, decision 120, "Removing, re-keying and recovering an
    /// agent"). A page that lists the hub's machines reads them again on
    /// hearing it.
    MachineRemoved {
        machine: String,
        hostname: String,
        at: String,
    },
    /// The hub took a report of the machine `machine`'s operation
    /// `operation` (§7.2): that it started, or how it ended. A page that
    /// shows the machine's operations reads them again on hearing it.
    MachineReported {
        machine: String,
        operation: String,
        outcome: crate::MachineOutcomeDto,
    },
    /// The hub took a snapshot of the machine `machine`'s plans (§7.2). A
    /// page that shows the machine's plans reads them again on hearing it.
    MachinePlans { machine: String },
    /// The hub took the latest progress of the machine `machine`'s running
    /// operation (§7.2), which a page that shows it shows as it comes.
    MachineProgress {
        machine: String,
        progress: crate::MachineProgressDto,
    },
    /// The hub decided the claims of the machine `machine`'s report of its
    /// repositories, which may have changed which of them it refused
    /// (decision 210). A page that shows the machine's refused claims
    /// reads them again on hearing it.
    MachineClaims { machine: String },
    /// The hub kept something the machine `machine` said that its row's
    /// note on the hub's list shows: that its person said its old hub is
    /// gone (#2078), or what pairing changes on it (#2218). Told only when
    /// what the hub keeps changed, never when it hears the same again. A
    /// page that lists the hub's machines reads
    /// them again on hearing it.
    MachineNoted { machine: String },
    /// The hub refused the machine `machine`'s connection because their
    /// builds don't read each other's frames, or a later connection cleared
    /// that refusal: it went live or sent a frame after its `Welcome`, or,
    /// waiting, got its `Welcome` (#2031, #2210). A page that shows the
    /// hub's machines reads them again on hearing it.
    MachineRefused { machine: String },
    /// A proposal's status changed (decision 89, point 14): facts only,
    /// never its rationale, its changes or its proposer's label. A page
    /// that shows proposals reads them again on hearing it.
    ProposalChanged {
        proposal: String,
        status: ProposalStatusDto,
    },
}

/// How many warnings of one code an operation recorded, as its end tells.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WarningCount {
    pub code: WarningCode,
    pub count: u64,
}

/// A position in one daemon start's live-events stream. The epoch changes
/// when the daemon starts, and `seq` rises for each event it publishes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EventCursor {
    /// The daemon start that numbered the event.
    pub epoch: String,
    /// The event's position within `epoch`.
    pub seq: u64,
}

impl EventCursor {
    /// The longest epoch a cursor can name: a daemon's is 64 hex digits.
    pub const MAX_EPOCH_LEN: usize = 64;

    /// Makes a cursor from the daemon epoch and its event sequence.
    pub const fn new(epoch: String, seq: u64) -> Self {
        Self { epoch, seq }
    }

    /// Reads the compact `epoch.seq` form an events WebSocket query carries:
    /// an epoch of 1 to [`Self::MAX_EPOCH_LEN`] ASCII letters and digits, and
    /// a sequence of ASCII digits that fits a `u64`. Anything else names no
    /// position a daemon gave.
    pub fn parse(value: &str) -> Option<Self> {
        let (epoch, seq) = value.rsplit_once('.')?;
        let epoch_is_one = !epoch.is_empty()
            && epoch.len() <= Self::MAX_EPOCH_LEN
            && epoch.bytes().all(|byte| byte.is_ascii_alphanumeric());
        if !epoch_is_one || !seq.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        Some(Self::new(epoch.to_owned(), seq.parse().ok()?))
    }
}

/// One UI event with its position in the daemon's live-events stream.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SequencedEvent {
    /// The daemon start that published this event.
    pub epoch: String,
    /// The event's increasing position within `epoch`.
    pub seq: u64,
    /// The event's user-visible change.
    #[serde(flatten)]
    pub event: UiEvent,
}

/// Why the daemon cannot replay a page's requested event position.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum EventResyncReason {
    /// The requested event has fallen out of the bounded replay ring.
    TooOld,
    /// The requested event belongs to an earlier daemon start.
    OtherEpoch,
}

/// A WebSocket message that tells a page to read its history before merging
/// subsequent live events.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum EventStreamControl {
    /// No replay is available; this cursor is the new stream's baseline.
    #[serde(rename = "events-resync")]
    Resync {
        /// Why the daemon could not replay the requested position.
        reason: EventResyncReason,
        /// The current daemon epoch.
        epoch: String,
        /// The last event sequence in `epoch`.
        seq: u64,
    },
}

#[cfg(test)]
mod tests;
