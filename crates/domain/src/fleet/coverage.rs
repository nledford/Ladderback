//! Whether a machine is covered: the one rule the hub's dashboard, the
//! status summary and later alerts read for "needs attention" and a
//! machine's last good backup (decision 198, amending decision 175;
//! technical design §3.1; #1880). Times come in, never from a clock: the
//! caller passes its own `now`, and the answer says when to ask again.

use super::plans::{LastRunOutcome, OverdueAt, ReportedPlan, ReportedSkips};
use super::signed::EpochSeconds;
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

impl PlanCadence {
    /// What `plan`'s machine told its hub of its schedule: when it becomes
    /// overdue, from a machine of decision 198; else its next planned run,
    /// from a machine before it; else no schedule.
    pub fn reported(plan: &ReportedPlan) -> Self {
        match plan.overdue {
            Some(OverdueAt::At(at)) => Self::Scheduled {
                overdue_at: at.timestamp(),
            },
            Some(OverdueAt::Never) => Self::Scheduled { overdue_at: None },
            None => plan
                .next_run
                .and_then(EpochSeconds::timestamp)
                .map_or(Self::Unscheduled, |next_run| Self::Planned { next_run }),
        }
    }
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
    /// `plan` as its machine told its hub. Its last good backup is the one
    /// it told. A plan that tells no `overdue` comes from a machine before
    /// decision 198, maybe a 0.6.0 one that tells none, so there its last
    /// run's end stands in when that run succeeded (decision 175, point 3).
    pub fn reported(plan: &ReportedPlan) -> Self {
        let succeeded = plan.last.filter(|last| {
            plan.overdue.is_none()
                && matches!(
                    last.outcome,
                    LastRunOutcome::Succeeded | LastRunOutcome::SucceededWithWarnings
                )
        });
        Self {
            plan: plan.plan.clone(),
            cadence: PlanCadence::reported(plan),
            last: plan.last.map(|last| last.outcome),
            last_success: plan
                .last_success
                .or(succeeded.map(|last| last.at))
                .and_then(EpochSeconds::timestamp),
        }
    }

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
    /// Whether it is connected now: a plan's own run holds it off only
    /// while it is, and a plan of a machine before decision 198 keeps
    /// decision 175's rule.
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
    /// A repository's scheduled runs of one kind didn't run three times in a
    /// row, each skipped or, for a prune, refused before it ran, at least one
    /// skipped: the first the machine reported.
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
/// own run waits or runs is held off until it ends while the machine is
/// online.
pub fn coverage(machine: &CoveredMachine<'_>, now: Timestamp) -> Coverage {
    let mut review = Review { now, at: None };
    let Some(plans) = machine.plans else {
        let due = machine.approved_at.map_or(Some(now), |approved| {
            approved.checked_add(REPORT_GRACE).ok()
        });
        return Coverage {
            attention: review.reached(due).then_some(Attention::NotReported),
            last_good_backup: None,
            review_at: review.at,
        };
    };
    let scheduled = plans
        .iter()
        .any(|plan| plan.cadence != PlanCadence::Unscheduled);
    let counted: Vec<&CoveredPlan> = plans
        .iter()
        .filter(|plan| !scheduled || plan.cadence != PlanCadence::Unscheduled)
        .collect();
    let anything_runs = plans.iter().any(CoveredPlan::runs);
    let mut no_backup: Option<&CoveredPlan> = None;
    let mut overdue: Option<(&CoveredPlan, Timestamp)> = None;
    let mut past_due: Option<(&CoveredPlan, Timestamp)> = None;
    for plan in &counted {
        match plan.cadence {
            PlanCadence::Planned { next_run } => {
                let due = next_run.checked_add(PAST_DUE_AFTER).ok();
                if review.reached(due)
                    && (!machine.online || !anything_runs)
                    && past_due.is_none_or(|(_, earliest)| next_run < earliest)
                {
                    past_due = Some((plan, next_run));
                }
            }
            _ if plan.runs() && machine.online => {}
            cadence => {
                let due = match (cadence, plan.last_success) {
                    (PlanCadence::Scheduled { overdue_at }, _) => overdue_at,
                    (_, None) => Some(now),
                    (_, Some(success)) => success.checked_add(UNSCHEDULED_LIMIT).ok(),
                };
                if !review.reached(due) {
                    continue;
                }
                match plan.last_success {
                    None => {
                        no_backup.get_or_insert(plan);
                    }
                    Some(success) => {
                        if overdue.is_none_or(|(_, oldest)| success < oldest) {
                            overdue = Some((plan, success));
                        }
                    }
                }
            }
        }
    }
    let failed = plans
        .iter()
        .find(|plan| plan.last == Some(LastRunOutcome::Failed));
    let attention = if plans.is_empty() {
        Some(Attention::NoPlans)
    } else if let Some(plan) = failed {
        Some(Attention::Failed {
            plan: plan.plan.clone(),
        })
    } else if let Some(plan) = no_backup {
        Some(Attention::NoBackupYet {
            plan: plan.plan.clone(),
            scheduled,
        })
    } else if let Some((plan, last_success)) = overdue {
        Some(Attention::Overdue {
            plan: plan.plan.clone(),
            last_success,
            scheduled,
        })
    } else if let Some((plan, due)) = past_due {
        Some(Attention::PastDue {
            plan: plan.plan.clone(),
            due,
        })
    } else {
        machine.skips.first().cloned().map(Attention::Skipped)
    };
    Coverage {
        attention,
        last_good_backup: last_good_backup(&counted),
        review_at: review.at,
    }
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
        self.at = Some(self.at.map_or(due, |earliest| earliest.min(due)));
        false
    }
}

#[cfg(test)]
mod tests;
