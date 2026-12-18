//! A plan's state (§3.1, decision 243; #1456): how a plan stands for the
//! person, from its schedule and its last backups, worked out once in the
//! daemon so that the overviews, the tray and scripts that read the status
//! (#2457, #1457) never work it out again.
//!
//! The state has two parts: what the plan's backups came to (its
//! [`PlanState`]) and whether one is running or waiting its turn now (its
//! [`PlanActivity`]), so "running, and the last run failed" is one answer,
//! not a choice between two. Nothing here reads a clock: whether the plan is
//! overdue comes in, worked out on the caller's clock from
//! [`Schedule::overdue_at`](crate::planning::Schedule::overdue_at).

use super::{FailureReason, OperationStatus};

/// How a plan stands, from its schedule and the backups that ran to an end.
/// The first that holds, in this order:
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PlanState {
    /// Its last backup that ran to an end failed.
    Failed,
    /// It has a schedule and is overdue (§3.1): it missed a run, and no
    /// backup has made up for it within the grace.
    Overdue,
    /// Its last backup that ran to an end succeeded with warnings.
    BackedUpWithWarnings,
    /// No backup of it has run to an end yet.
    NeverRun,
    /// It has no schedule, so it runs only when someone starts it; its last
    /// backup succeeded.
    NoSchedule,
    /// It has a schedule, isn't overdue, and its last backup succeeded.
    Ok,
}

/// How a plan's last backup that ran to an end came out. A canceled backup
/// didn't run to an end: someone stopped it, which says nothing of the plan.
/// Nor did one that gave way or was dropped before it ran (superseded by a
/// newer run, its plan removed or moved, an owed run dropped), or that a
/// stop of the daemon cut off: the plan's next run, or the run it is owed
/// (decision 183), answers for those.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BackupEnd {
    Succeeded,
    SucceededWithWarnings,
    Failed,
}

impl BackupEnd {
    /// How a backup in `status` ran to an end; `None` while it is queued or
    /// running, when it was canceled, and when it gave way, was dropped or
    /// was cut off by a stop. A failure before the engine started, such as
    /// a repository that couldn't be opened, did run to an end.
    pub fn of(status: &OperationStatus) -> Option<Self> {
        use FailureReason as Why;
        match status {
            OperationStatus::Succeeded => Some(Self::Succeeded),
            OperationStatus::SucceededWithWarnings => Some(Self::SucceededWithWarnings),
            OperationStatus::Failed {
                reason:
                    Why::Superseded
                    | Why::PlanRemoved
                    | Why::PlanMoved
                    | Why::OwedRunMissed
                    | Why::DaemonStopped
                    | Why::DaemonShutDown,
            } => None,
            OperationStatus::Failed { .. } => Some(Self::Failed),
            OperationStatus::Queued | OperationStatus::Running | OperationStatus::Canceled => None,
        }
    }
}

/// Where a plan stands with its schedule, on the caller's clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ScheduleStanding {
    /// It has no schedule.
    Unscheduled,
    /// It has a schedule and isn't overdue.
    OnTime,
    /// It has a schedule and is overdue (§3.1).
    Overdue,
}

impl PlanState {
    /// How a plan stands: `schedule` where it stands with its schedule, and
    /// `last` how its last backup that ran to an end came out, if one has.
    pub fn of(schedule: ScheduleStanding, last: Option<BackupEnd>) -> Self {
        match (schedule, last) {
            (_, Some(BackupEnd::Failed)) => Self::Failed,
            (ScheduleStanding::Overdue, _) => Self::Overdue,
            (_, Some(BackupEnd::SucceededWithWarnings)) => Self::BackedUpWithWarnings,
            (_, None) => Self::NeverRun,
            (ScheduleStanding::Unscheduled, Some(BackupEnd::Succeeded)) => Self::NoSchedule,
            (ScheduleStanding::OnTime, Some(BackupEnd::Succeeded)) => Self::Ok,
        }
    }
}

/// Whether a backup of the plan is running, or waiting its turn, now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum PlanActivity {
    /// No backup of it is queued or running.
    #[default]
    Idle,
    /// A backup of it is queued, waiting its turn.
    Waiting,
    /// A backup of it is running.
    Running,
}

impl PlanActivity {
    /// The plan's activity from the statuses of its backups that haven't
    /// ended: running when one runs, else waiting when one is queued.
    pub fn of<'a>(statuses: impl IntoIterator<Item = &'a OperationStatus>) -> Self {
        statuses
            .into_iter()
            .fold(Self::Idle, |found, status| match status {
                OperationStatus::Running => Self::Running,
                OperationStatus::Queued if found == Self::Idle => Self::Waiting,
                _ => found,
            })
    }
}

#[cfg(test)]
mod tests;
