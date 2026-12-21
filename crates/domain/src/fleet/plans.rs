//! What a machine tells its hub of its plans and of a running operation's
//! progress (technical design §7.2; #1440): a snapshot of its plans, each
//! with its last run and its next, bounded so it fits one sync frame, and
//! the latest progress of an operation it runs, which is sent live and
//! never stored on the machine. The hub keeps the latest of each per
//! machine, and shows a progress only while the operation it measures
//! runs, as the machine's reports tell it.

use super::reported::{ReportedOperation, ReportedOutcome};
use super::repository_attention::RepositoryAttention;
use super::{EpochSeconds, WireName};
use crate::execution::OperationStatus;
use crate::execution::skipped::{SkipReason, SkippedInARow};
use crate::planning::ScheduledMaintenance;
use crate::{OperationId, PlanId, RepositoryAlias, Timestamp};

/// The most plans one `PlansSnapshot` holds; a hub refuses a snapshot with
/// more. A machine with more says how many it left out, and one whose
/// plans don't all fit one frame of the sync (`api::sync::MAX_FRAME_BYTES`)
/// leaves out its last plans until they do, counted the same way (#1698).
pub const MAX_PLANS_REPORTED: usize = 16;

/// The most of a machine's repositories' scheduled runs skipped in a row
/// (decision 184, point 6) one `PlansSnapshot` tells, each a repository and
/// a kind of run; a hub refuses a snapshot with more. A machine with more
/// tells its first. A card names one reason it needs attention, so a few
/// tell the hub all it shows, and they always fit one frame of the sync:
/// its plans are left out first (#1698).
pub const MAX_SKIPS_REPORTED: usize = 4;

/// The most of a machine's repositories' conditions (§16, decision 231)
/// one `PlansSnapshot` names; a hub refuses a snapshot naming more. A
/// machine with more names its first, in its status summary's order, and
/// counts them all, so the hub counts the machine as needing attention
/// for one it left out too (I11; #2235). They always fit one frame of the
/// sync: its plans are left out first.
pub const MAX_CONDITIONS_REPORTED: usize = 4;

/// How a plan's last run stands, as the machine's operation log tells it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LastRunOutcome {
    /// Waiting its turn in the machine's queue.
    Queued,
    Running,
    Succeeded,
    SucceededWithWarnings,
    Failed,
    Canceled,
}

impl LastRunOutcome {
    /// Its name on the wire and in the hub's store.
    pub const fn wire_name(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Running => "running",
            Self::Succeeded => "succeeded",
            Self::SucceededWithWarnings => "succeeded-with-warnings",
            Self::Failed => "failed",
            Self::Canceled => "cancelled",
        }
    }

    /// The outcome `name` names; none for a name this build doesn't know.
    pub fn from_wire_name(name: &str) -> Option<Self> {
        [
            Self::Queued,
            Self::Running,
            Self::Succeeded,
            Self::SucceededWithWarnings,
            Self::Failed,
            Self::Canceled,
        ]
        .into_iter()
        .find(|outcome| outcome.wire_name() == name)
    }

    /// How an operation of `status` stands.
    pub const fn of(status: &OperationStatus) -> Self {
        match status {
            OperationStatus::Queued => Self::Queued,
            OperationStatus::Running => Self::Running,
            OperationStatus::Succeeded => Self::Succeeded,
            OperationStatus::SucceededWithWarnings => Self::SucceededWithWarnings,
            OperationStatus::Failed { .. } => Self::Failed,
            OperationStatus::Canceled => Self::Canceled,
        }
    }
}

/// A plan's last run: when it last changed (its end, else its start, else
/// when it was queued), on the machine's clock, and how it stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LastRun {
    pub at: EpochSeconds,
    pub outcome: LastRunOutcome,
}

impl LastRun {
    /// A plan's last run, of `status`, queued at `queued`, started at
    /// `started` and finished at `finished` when it did: told at its end,
    /// else its start, else when it was queued. None for a time before
    /// 1970, which the wire doesn't hold.
    pub fn of(
        status: &OperationStatus,
        queued: Timestamp,
        started: Option<Timestamp>,
        finished: Option<Timestamp>,
    ) -> Option<Self> {
        Some(Self {
            at: EpochSeconds::from_timestamp(finished.or(started).unwrap_or(queued))?,
            outcome: LastRunOutcome::of(status),
        })
    }
}

/// One plan as its machine reports it: its ID; its last run, none when it
/// never ran; when its last successful backup, with or without warnings,
/// ended, however far back, none when it has had none (#1693), so the hub
/// still tells it while a later run waits or runs; its next planned run,
/// none when it has no schedule or the scheduler planned none; and, for a
/// plan with a schedule, when it becomes overdue (decision 198), none for
/// a plan without one and from a machine before decision 198, which tells
/// only its next run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReportedPlan {
    pub plan: PlanId,
    pub last: Option<LastRun>,
    pub last_success: Option<EpochSeconds>,
    pub next_run: Option<EpochSeconds>,
    pub overdue: Option<OverdueAt>,
}

/// When a plan with a schedule becomes overdue (§3.1), as its machine
/// works it out from the schedule ([`Schedule::overdue_at`]), counting from
/// its last successful backup or, before one or when the plan was first
/// scheduled after it, from when it was first scheduled.
///
/// [`Schedule::overdue_at`]: crate::planning::Schedule::overdue_at
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OverdueAt {
    /// At this instant, on the machine's clock.
    At(EpochSeconds),
    /// Never: its schedule has no moment left.
    Never,
}

/// A machine's repository whose scheduled runs of one kind were skipped in
/// a row, as it reports it ([`SkippedInARow`]): its alias, the kind of
/// run, why the newest of them was skipped, and when, on the machine's
/// clock.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReportedSkips {
    pub repository: RepositoryAlias,
    pub kind: ScheduledMaintenance,
    pub reason: SkipReason,
    pub skipped_at: EpochSeconds,
}

impl ReportedSkips {
    /// `skipped` as its machine reports it: none for a skip before 1970,
    /// which the wire doesn't hold.
    pub fn of(skipped: SkippedInARow) -> Option<Self> {
        Some(Self {
            skipped_at: EpochSeconds::from_timestamp(skipped.skipped_at)?,
            repository: skipped.repository,
            kind: skipped.kind,
            reason: skipped.reason,
        })
    }
}

/// A machine's plans, in the order its configuration writes them: at most
/// [`MAX_PLANS_REPORTED`], and how many more it has, past that cap or left
/// out to fit the message that carries the report; and at most
/// [`MAX_SKIPS_REPORTED`] of its repositories' scheduled runs skipped in a
/// row, in the machine's order: by alias, the check before the prune; and
/// at most [`MAX_CONDITIONS_REPORTED`] of its repositories' conditions, in
/// its status summary's order, with how many it has in all (#2235).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlansReport {
    plans: Vec<ReportedPlan>,
    left_out: u64,
    skipped: Vec<ReportedSkips>,
    conditions: Vec<RepositoryAttention>,
    conditions_total: u64,
}

impl PlansReport {
    /// The report of `plans`: the first [`MAX_PLANS_REPORTED`], and the
    /// count of the rest.
    pub fn of(mut plans: Vec<ReportedPlan>) -> Self {
        let rest = plans.split_off(plans.len().min(MAX_PLANS_REPORTED));
        Self {
            plans,
            left_out: u64::try_from(rest.len()).unwrap_or(u64::MAX),
            skipped: Vec::new(),
            conditions: Vec::new(),
            conditions_total: 0,
        }
    }

    /// The report a snapshot holds: none for one with more than
    /// [`MAX_PLANS_REPORTED`] plans, which no machine sends.
    pub fn from_parts(plans: Vec<ReportedPlan>, left_out: u64) -> Option<Self> {
        (plans.len() <= MAX_PLANS_REPORTED).then_some(Self {
            plans,
            left_out,
            skipped: Vec::new(),
            conditions: Vec::new(),
            conditions_total: 0,
        })
    }

    /// The report telling the first [`MAX_SKIPS_REPORTED`] of `skipped`, in
    /// the machine's order; the rest go untold.
    pub fn with_skipped(mut self, mut skipped: Vec<ReportedSkips>) -> Self {
        skipped.truncate(MAX_SKIPS_REPORTED);
        self.skipped = skipped;
        self
    }

    /// The report telling `skipped`, as a snapshot holds them: none for
    /// more than [`MAX_SKIPS_REPORTED`], which no machine sends.
    pub fn with_skipped_parts(mut self, skipped: Vec<ReportedSkips>) -> Option<Self> {
        if skipped.len() > MAX_SKIPS_REPORTED {
            return None;
        }
        self.skipped = skipped;
        Some(self)
    }

    /// The report naming the first [`MAX_CONDITIONS_REPORTED`] of
    /// `conditions`, the machine's repositories' conditions in its status
    /// summary's order, and counting them all.
    pub fn with_conditions(mut self, mut conditions: Vec<RepositoryAttention>) -> Self {
        self.conditions_total = u64::try_from(conditions.len()).unwrap_or(u64::MAX);
        conditions.truncate(MAX_CONDITIONS_REPORTED);
        self.conditions = conditions;
        self
    }

    /// The report naming `conditions` of `total`, as a snapshot holds
    /// them: none for more than [`MAX_CONDITIONS_REPORTED`], or for a total
    /// below those named, which no machine sends.
    pub fn with_conditions_parts(
        mut self,
        conditions: Vec<RepositoryAttention>,
        total: u64,
    ) -> Option<Self> {
        let named = u64::try_from(conditions.len()).ok()?;
        if conditions.len() > MAX_CONDITIONS_REPORTED || total < named {
            return None;
        }
        self.conditions = conditions;
        self.conditions_total = total;
        Some(self)
    }

    /// The repositories' conditions it names, in the machine's order.
    pub fn conditions(&self) -> &[RepositoryAttention] {
        &self.conditions
    }

    /// How many repositories' conditions the machine has in all, named or
    /// not.
    pub const fn conditions_total(&self) -> u64 {
        self.conditions_total
    }

    /// How many of the machine's repositories' conditions it counts but
    /// doesn't name.
    pub fn conditions_left_out(&self) -> u64 {
        let named = u64::try_from(self.conditions.len()).unwrap_or(u64::MAX);
        self.conditions_total.saturating_sub(named)
    }

    /// The plans reported, in the machine's order.
    pub fn plans(&self) -> &[ReportedPlan] {
        &self.plans
    }

    /// How many of the machine's plans the report leaves out.
    pub const fn left_out(&self) -> u64 {
        self.left_out
    }

    /// The repositories' scheduled runs skipped in a row it tells.
    pub fn skipped(&self) -> &[ReportedSkips] {
        &self.skipped
    }

    /// Leaves out the last plan reported, counted with the rest, as when
    /// the report doesn't fit the message that carries it: false, and the
    /// report unchanged, when it reports no plan.
    pub fn leave_out_last(&mut self) -> bool {
        if self.plans.pop().is_none() {
            return false;
        }
        self.left_out = self.left_out.saturating_add(1);
        true
    }
}

/// The latest progress of an operation a machine runs: the step it is in,
/// by its wire name, when the machine names one; what it counts (`bytes`
/// or `count`); how far it came of its total, when it has one; and when the
/// machine heard it, on its own clock.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReportedProgress {
    pub op_id: OperationId,
    pub step: Option<WireName>,
    pub unit: WireName,
    pub current: u64,
    pub total: Option<u64>,
    pub at: EpochSeconds,
}

/// The progress the hub shows of a machine: its latest, only while the
/// operation it measures runs among the machine's latest `operations`, as
/// its reports tell them. A progress whose operation ended, or that the
/// hub knows nothing of, shows nothing.
pub fn progress_shown(
    operations: &[ReportedOperation],
    progress: Option<ReportedProgress>,
) -> Option<ReportedProgress> {
    progress.filter(|progress| {
        operations.iter().any(|operation| {
            operation.op_id == progress.op_id
                && matches!(operation.outcome, ReportedOutcome::Running)
        })
    })
}

/// The kind of the agent's snapshot of its plans.
pub fn plans_kind() -> WireName {
    WireName::known("PlansSnapshot")
}

/// The kind of the hub's answer to a snapshot of plans: it keeps it.
pub fn plans_ack_kind() -> WireName {
    WireName::known("PlansAck")
}

/// The kind of the agent's progress of a running operation.
pub fn progress_kind() -> WireName {
    WireName::known("Progress")
}

#[cfg(test)]
mod tests;
