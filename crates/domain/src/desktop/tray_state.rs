//! The tray's state (§3.1 "Tray state"; decision 242, "The state"; #1352):
//! three independent parts, so "running, and the last run failed" is one
//! state, not a choice between two. Its **scope** is what it covers, its
//! **activity** what Ladderback does now, and its **outcome** the most
//! urgent result that needs the person. It is a function of the daemon's
//! status, with the progress its events reported, or of why the daemon
//! can't be read. Times are timestamps; how long ago is for the shell to
//! say.

use std::collections::BTreeMap;

use crate::execution::OperationKind;
use crate::execution::full_disk_access::FullDiskAccess;
use crate::execution::plan_state::PlanState;
use crate::planning::ScheduledMaintenance;
use crate::{OperationId, PlanId, RepositoryAlias, SignedDuration, Timestamp};

use super::not_answering::CantRead;

/// How long, at most, the tray goes without reading the status of the
/// daemon it follows. The daemon sends no event when an operation is
/// queued, a plan is added, removed or edited, Full Disk Access is checked
/// again or a scheduled maintenance run is skipped, so a state those change
/// stands until the next read. Five minutes costs one small request on this
/// machine in that time, and bounds how long a person who just acted waits
/// for the tray to agree (decision 244).
pub const STATUS_READ_EVERY: SignedDuration = SignedDuration::from_mins(5);

/// What the tray reads of the daemon's status: the facts its state needs,
/// and nothing else.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DaemonStatus {
    /// Each plan's state, in the order the configuration writes them.
    pub plans: Vec<PlanReading>,
    /// The operations queued or running, newest first.
    pub operations: Vec<LiveOperation>,
    /// The repositories that couldn't be read at their last attempt.
    pub unreadable_repositories: Vec<RepositoryAlias>,
    /// The repositories that need attention for what they hold (decision
    /// 231).
    pub repository_attention: Vec<RepositoryAlias>,
    /// Each kind of a repository's scheduled maintenance skipped three
    /// times in a row (`SkippedInARow`), which makes the machine need
    /// attention in its coverage too (decision 198).
    pub skipped_maintenance: Vec<SkippedMaintenance>,
    /// What the Full Disk Access probe found; `None` where the daemon isn't
    /// on macOS, which has no such grant.
    pub full_disk_access: Option<FullDiskAccess>,
    /// When the status next changes on its own, with no event: a plan
    /// becoming overdue, as the daemon's clock says.
    pub review_at: Option<Timestamp>,
}

/// One plan's state, as the daemon worked it out (decision 243): `None`
/// for a state this build doesn't know, which a later minor added (the
/// wire's `Unknown`, decision 242). Such a plan counts as a plan, and adds
/// no outcome of its own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlanReading {
    pub plan: PlanId,
    pub state: Option<PlanState>,
}

/// A repository's scheduled maintenance of one kind, skipped three times
/// in a row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SkippedMaintenance {
    pub repository: RepositoryAlias,
    pub kind: ScheduledMaintenance,
}

/// An operation queued or running.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LiveOperation {
    pub operation: OperationId,
    pub kind: OperationKind,
    pub live: Live,
}

/// Whether a live operation waits its turn or runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Live {
    Queued,
    Running,
}

/// How far a running operation's step has come, as its last progress
/// event said: `done` of `total`, when it knows one, in its `unit`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Progress {
    pub done: u64,
    pub total: Option<u64>,
    pub unit: ProgressUnit,
}

/// What a progress counts (decision 83): things such as files or packs,
/// which a shell shows as plain numbers, or bytes, which it shows as sizes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ProgressUnit {
    Count,
    Bytes,
}

/// The tray's state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrayState {
    pub scope: Scope,
    pub activity: Activity,
    pub outcome: Outcome,
    /// When the state next changes on its own, with no event, so a shell
    /// knows when to read it again.
    pub review_at: Option<Timestamp>,
}

/// What the tray's state covers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Scope {
    /// This machine's backups: a standalone machine, or one paired with a
    /// hub.
    ThisMachine,
}

/// What Ladderback does now: a backup, maintenance or restore running, else
/// one waiting its turn, else idle. Idle, too, while Ladderback can't be
/// read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Activity {
    Idle,
    /// Each operation waiting its turn, newest first.
    Waiting {
        queued: Vec<Queued>,
    },
    /// Each operation running, newest first, with its progress when it
    /// reported one.
    Running {
        runs: Vec<Run>,
    },
}

/// An operation waiting its turn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Queued {
    pub operation: OperationId,
    pub kind: RunKind,
}

/// An operation running.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Run {
    pub operation: OperationId,
    pub kind: RunKind,
    pub progress: Option<Progress>,
}

/// What kind of work the tray shows an operation as.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RunKind {
    Backup,
    /// A forget, prune, check or adoption.
    Maintenance,
    Restore,
}

impl RunKind {
    /// What an operation of `kind` shows as; `None` for one the tray
    /// doesn't show: a download, which its browser shows, a repository's
    /// setup, a listing and a test's scripted job.
    pub fn of(kind: OperationKind) -> Option<Self> {
        use OperationKind as K;
        match kind {
            K::Backup => Some(Self::Backup),
            K::Forget | K::Prune | K::Check | K::Adopt => Some(Self::Maintenance),
            K::Restore => Some(Self::Restore),
            K::Download | K::Init | K::Identify | K::Ls | K::Fake => None,
        }
    }
}

/// The most urgent result that needs the person, the first that holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The tray can't read Ladderback, and why.
    CantRead(CantRead),
    /// Plans whose state is Failed, in the configuration's order.
    Failed { plans: Vec<PlanId> },
    /// Every reason this machine needs the person, in [`Attention`]'s
    /// order.
    NeedsAttention { reasons: Vec<Attention> },
    /// Plans backed up with warnings, in the configuration's order.
    Warnings { plans: Vec<PlanId> },
    /// No plan is set up yet.
    NothingSetUp,
    /// Nothing needs the person.
    None,
}

/// A reason the machine needs attention, in the order the tray lists them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Attention {
    /// Full Disk Access is missing on macOS.
    FullDiskAccessMissing,
    /// A repository couldn't be read at its last attempt.
    RepositoryUnreadable(RepositoryAlias),
    /// A repository needs attention for what it holds (decision 231).
    RepositoryNeedsAttention(RepositoryAlias),
    /// A plan is overdue.
    Overdue(PlanId),
    /// A repository's scheduled maintenance of one kind was skipped three
    /// times in a row.
    MaintenanceSkipped(SkippedMaintenance),
}

impl TrayState {
    /// The state of a daemon that answered with `status`, the running
    /// operations' `progress` as their last progress events said.
    pub fn of(status: &DaemonStatus, progress: &BTreeMap<OperationId, Progress>) -> Self {
        Self {
            scope: Scope::ThisMachine,
            activity: activity(status, progress),
            outcome: outcome(status),
            review_at: status.review_at,
        }
    }

    /// The state while the tray can't read Ladderback, and `why`.
    pub fn cant_read(why: CantRead) -> Self {
        Self {
            scope: Scope::ThisMachine,
            activity: Activity::Idle,
            outcome: Outcome::CantRead(why),
            review_at: why.review_at(),
        }
    }
}

/// Running work, else waiting work, else idle, each of the kinds the tray
/// shows.
fn activity(status: &DaemonStatus, progress: &BTreeMap<OperationId, Progress>) -> Activity {
    let shown = |live: Live| {
        status
            .operations
            .iter()
            .filter(move |operation| operation.live == live)
            .filter_map(|operation| {
                RunKind::of(operation.kind).map(|kind| (operation.operation, kind))
            })
    };
    let runs: Vec<Run> = shown(Live::Running)
        .map(|(operation, kind)| Run {
            operation,
            kind,
            progress: progress.get(&operation).copied(),
        })
        .collect();
    if !runs.is_empty() {
        return Activity::Running { runs };
    }
    let queued: Vec<Queued> = shown(Live::Queued)
        .map(|(operation, kind)| Queued { operation, kind })
        .collect();
    if queued.is_empty() {
        Activity::Idle
    } else {
        Activity::Waiting { queued }
    }
}

/// The first outcome that holds, most urgent first.
fn outcome(status: &DaemonStatus) -> Outcome {
    let plans_in = |state: PlanState| -> Vec<PlanId> {
        status
            .plans
            .iter()
            .filter(|reading| reading.state == Some(state))
            .map(|reading| reading.plan.clone())
            .collect()
    };
    let failed = plans_in(PlanState::Failed);
    if !failed.is_empty() {
        return Outcome::Failed { plans: failed };
    }
    let reasons: Vec<Attention> = (status.full_disk_access == Some(FullDiskAccess::Missing))
        .then_some(Attention::FullDiskAccessMissing)
        .into_iter()
        .chain(
            status
                .unreadable_repositories
                .iter()
                .cloned()
                .map(Attention::RepositoryUnreadable),
        )
        .chain(
            status
                .repository_attention
                .iter()
                .cloned()
                .map(Attention::RepositoryNeedsAttention),
        )
        .chain(
            plans_in(PlanState::Overdue)
                .into_iter()
                .map(Attention::Overdue),
        )
        .chain(
            status
                .skipped_maintenance
                .iter()
                .cloned()
                .map(Attention::MaintenanceSkipped),
        )
        .collect();
    if !reasons.is_empty() {
        return Outcome::NeedsAttention { reasons };
    }
    let warned = plans_in(PlanState::BackedUpWithWarnings);
    if !warned.is_empty() {
        return Outcome::Warnings { plans: warned };
    }
    if status.plans.is_empty() {
        Outcome::NothingSetUp
    } else {
        Outcome::None
    }
}

#[cfg(test)]
mod tests;
