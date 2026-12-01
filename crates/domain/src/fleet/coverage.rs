//! Whether a machine is covered: the one rule the hub's dashboard, the
//! status summary and later alerts read for "needs attention" and a
//! machine's last good backup (decision 198, amending decision 175;
//! technical design §3.1; #1880). Times come in, never from a clock: the
//! caller passes its own `now`, and the answer says when to ask again.

use super::plans::{LastRunOutcome, ReportedSkips};
use crate::{PlanId, SignedDuration, Timestamp};

/// How long after its approval a machine may go without reporting its
/// plans: it asks every 5 seconds for 15 minutes after pairing, then at
/// most every 300 seconds (#1665).
pub const REPORT_GRACE: SignedDuration = SignedDuration::from_mins(15);

/// How old a plan's last good backup may grow on a machine none of whose
/// plans runs on a schedule.
pub const UNSCHEDULED_LIMIT: SignedDuration = SignedDuration::from_hours(7 * 24);

/// How far past its next planned run a plan of a machine before decision
/// 198 may go (decision 175's rule, which such a machine keeps).
pub const PAST_DUE_AFTER: SignedDuration = SignedDuration::from_mins(5);

/// What a plan's machine says of its schedule.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlanCadence {
    /// No schedule: it runs only when asked.
    Unscheduled,
    /// A schedule, and the instant the plan becomes overdue (§3.1), from
    /// its last good backup or, before one, from when it was first
    /// scheduled; none when its schedule has no moment left.
    Scheduled { overdue_at: Option<Timestamp> },
    /// A machine before decision 198, which tells only its next planned
    /// run.
    Planned { next_run: Timestamp },
}

/// One plan as the rule reads it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CoveredPlan {
    pub plan: PlanId,
    pub cadence: PlanCadence,
    /// How its last run stands; none when it never ran.
    pub last: Option<LastRunOutcome>,
    /// When its last good backup was; none before it had one.
    pub last_success: Option<Timestamp>,
}

impl CoveredPlan {
    /// Whether its own run waits or runs, which holds its age off until it
    /// ends.
    fn runs(&self) -> bool {
        matches!(
            self.last,
            Some(LastRunOutcome::Queued | LastRunOutcome::Running)
        )
    }
}

/// A machine as the rule reads it.
#[derive(Clone, Copy, Debug)]
pub struct CoveredMachine<'a> {
    /// When the hub approved it; none for the hub itself.
    pub approved_at: Option<Timestamp>,
    /// Whether it is connected now; read only for a plan of a machine
    /// before decision 198 (decision 175's rule).
    pub online: bool,
    /// Its plans, as it last reported them; none before its first report.
    pub plans: Option<&'a [CoveredPlan]>,
    /// Its repositories' scheduled runs skipped three times in a row
    /// (decision 184, point 6), in the order it reported them.
    pub skips: &'a [ReportedSkips],
}

/// Why a machine needs attention: the first that holds, in this order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Attention {
    /// It hasn't reported its plans, [`REPORT_GRACE`] after its approval.
    NotReported,
    /// It reported no plans.
    NoPlans,
    /// A plan's last run failed, counted or not; the first in its order.
    Failed { plan: PlanId },
    /// A counted plan has no good backup and is past its grace; the first
    /// in its order. `scheduled` is false when none of the machine's plans
    /// runs on a schedule.
    NoBackupYet { plan: PlanId, scheduled: bool },
    /// A counted plan is overdue: the one with the oldest last good backup.
    Overdue {
        plan: PlanId,
        last_success: Timestamp,
        scheduled: bool,
    },
    /// A plan of a machine before decision 198 is more than
    /// [`PAST_DUE_AFTER`] past its next planned run, while the machine is
    /// offline or nothing of its runs: the earliest such run.
    PastDue { plan: PlanId, due: Timestamp },
    /// A repository's scheduled runs were skipped three times in a row:
    /// the first the machine reported.
    Skipped(ReportedSkips),
}

/// A machine's last good backup: the oldest of its counted plans' last good
/// backups, or the first counted plan that has none (`at` none).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LastGoodBackup {
    pub plan: PlanId,
    pub at: Option<Timestamp>,
    /// Whether more than one plan counts, so the plan is named beside it.
    pub named: bool,
}

/// The rule's answer for one machine at one instant.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Coverage {
    /// Why it needs attention; none when it is covered.
    pub attention: Option<Attention>,
    /// None while it has reported no plan.
    pub last_good_backup: Option<LastGoodBackup>,
    /// The next instant at which the answer can change with nothing else
    /// changing; none when only a new report can change it.
    pub review_at: Option<Timestamp>,
}

/// Whether `machine` is covered at `now`. The counted plans are those
/// with a schedule, or every plan when none has one; a counted plan whose
/// own run waits or runs is held off until it ends.
pub fn coverage(machine: &CoveredMachine<'_>, now: Timestamp) -> Coverage {
    let _ = (machine, now);
    todo!()
}

/// The oldest of `counted`'s last good backups, or the first that has
/// none.
fn last_good_backup(counted: &[&CoveredPlan]) -> Option<LastGoodBackup> {
    let oldest = counted
        .iter()
        .find(|plan| plan.last_success.is_none())
        .or_else(|| counted.iter().min_by_key(|plan| plan.last_success))?;
    Some(LastGoodBackup {
        plan: oldest.plan.clone(),
        at: oldest.last_success,
        named: counted.len() > 1,
    })
}

/// The earliest instant still to come at which an answer changes.
struct Review {
    now: Timestamp,
    at: Option<Timestamp>,
}

impl Review {
    /// Whether `due` has come; one still to come is kept when it is the
    /// earliest. None never comes.
    fn reached(&mut self, due: Option<Timestamp>) -> bool {
        let Some(due) = due else { return false };
        if due <= self.now {
            return true;
        }
        if self.at.is_none_or(|earliest| due < earliest) {
            self.at = Some(due);
        }
        false
    }
}

#[cfg(test)]
mod tests;
