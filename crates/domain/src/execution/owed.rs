//! The backup a stop or a crash owes (decision 183), and how each way a
//! backup can fail is reported (invariant I8, technical design §0). A
//! backup the schedule started that an orderly stop or a crash cut off is
//! owed once: the stop, or the start after the crash, queues the run it owes
//! in the same write that ends it, and the persistent queue runs it once the
//! agent serves again (decision 73). Its outcome is the one report the
//! backup makes. Nothing here writes or runs anything: the operation store
//! queues what [`OwedRun::of`] says, and the queue asks [`OwedRun::fate`]
//! whether an owed run still runs.

use crate::execution::{FailureReason, Operation, OperationKind, Target, Trigger};
use crate::planning::Schedule;
use crate::{OperationId, Timestamp};

/// How a backup that failed for a reason is reported (I8): every backup a
/// plan's schedule owes ends in exactly one reported outcome.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FailureReport {
    /// As `backup.failed`, followed by the retries its plan makes when the
    /// schedule started it (decision 76).
    Failed,
    /// A stop or a crash cut it off. A run the schedule started is owed
    /// once ([`OwedRun::owed`]), and the owed run's outcome is its report;
    /// any other is announced as `backup.failed` when a crash cut it off
    /// (decision 91), and not at all when an orderly stop did: whoever
    /// stopped the agent knows (decision 92).
    CutOff,
    /// As `backup.missed`, which the queue tells as it drops the run.
    Missed,
    /// Not at all: it gave way to a later run of its plan, which reports
    /// its own (#1245), or a person deleted its plan or moved it to another
    /// repository while it waited (#1293).
    Withdrawn,
}

impl FailureReason {
    /// How a backup that failed for this reason is reported (I8). The match
    /// names every reason, so a new one is classified before it compiles.
    pub fn report(&self) -> FailureReport {
        match self {
            Self::DaemonStopped | Self::DaemonShutDown => FailureReport::CutOff,
            Self::Superseded | Self::PlanRemoved | Self::PlanMoved => FailureReport::Withdrawn,
            Self::OwedRunMissed => FailureReport::Missed,
            Self::EngineUnavailable { .. }
            | Self::JobRejected { .. }
            | Self::EngineExited { .. }
            | Self::EngineFailed { .. }
            | Self::ProtocolViolated { .. }
            | Self::DeadlinePassed
            | Self::RepositoryExists
            | Self::RepositoryReplaced
            | Self::RepositoryNotFound
            | Self::RepositoryConfigNotFound { .. }
            | Self::CredentialsRefused { .. }
            | Self::EngineStartTimedOut
            | Self::EngineExitTimedOut
            | Self::HookFailed { .. }
            | Self::SecretsTooLargeToMask { .. }
            | Self::ConfigUnusable
            | Self::KeyFilesNotLeftOut
            | Self::NoLocationUsable
            | Self::RestoreTargetUnwritable
            | Self::IndexIncomplete { .. }
            | Self::DataAwaitingRecovery { .. }
            | Self::PruneRefusedDamaged { .. }
            | Self::PruneRefusedPackMissing { .. }
            | Self::NoLocationRuleHolds
            | Self::PasswordNotAccepted
            | Self::SecretRefused { .. }
            | Self::LeaseLapsed
            | Self::DeletionUnmarked
            | Self::DeletionUnheld { .. }
            | Self::PairingUnderway
            | Self::HubLeaseLapsed
            | Self::DeletionUnanswered
            | Self::TurnRefused(_) => FailureReport::Failed,
        }
    }
}

/// Why an owed run doesn't run once the agent serves again, and is
/// reported missed instead.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OwedMissed {
    /// The plan has no schedule any more, so nothing owes it a run.
    Unscheduled,
    /// The plan doesn't make up for runs it missed (§5).
    NoCatchUp,
    /// The plan's next scheduled run came first: it takes the owed run's
    /// place, as it ends a retry series (decision 76, point 2).
    NextRunFirst,
}

/// The domain service of the run a stop or a crash owes (decision 183).
pub struct OwedRun;

impl OwedRun {
    /// Whether a run of `kind` that `trigger` started, ended for `reason`,
    /// is owed a run: a backup the schedule started (on time, to catch up,
    /// or as a retry) that an orderly stop or a crash cut off. An owed run
    /// an orderly stop cuts off is owed again, until the plan's next
    /// scheduled run comes ([`Self::fate`]); one a crash cuts off isn't, so
    /// a crash loop never runs a backup without end: its failure is
    /// announced (decision 91). A run a person, the hub or another program
    /// asked for is theirs (decision 76, point 4).
    pub fn owed(kind: OperationKind, trigger: &Trigger, reason: &FailureReason) -> bool {
        kind == OperationKind::Backup
            && match trigger {
                Trigger::Schedule | Trigger::CatchUp | Trigger::Retry => {
                    reason.report() == FailureReport::CutOff
                }
                Trigger::Owed => *reason == FailureReason::DaemonShutDown,
                Trigger::Manual | Trigger::Hub { .. } | Trigger::Mcp | Trigger::ApiToken { .. } => {
                    false
                }
            }
    }

    /// The owed run, queued at `at` under the ID `id` makes, of a run of
    /// `kind` on `target` that `trigger` started and that ended for
    /// `reason`, when it is owed one: a backup of the same plan on the same
    /// repository. `None` when it isn't owed, or names no plan.
    pub fn of(
        kind: OperationKind,
        trigger: &Trigger,
        target: &Target,
        reason: &FailureReason,
        id: impl FnOnce() -> OperationId,
        at: Timestamp,
    ) -> Option<Operation> {
        if !Self::owed(kind, trigger, reason) {
            return None;
        }
        target.plan.as_ref()?;
        Some(Operation::queue(
            id(),
            OperationKind::Backup,
            Trigger::Owed,
            target.clone(),
            at,
        ))
    }

    /// Whether an owed run of a plan on `schedule` runs when the agent
    /// serves again at `now`, the plan's next scheduled run kept from
    /// before being `next_run`: it does unless the plan has no schedule,
    /// doesn't make up for runs it missed, or its next scheduled run came
    /// first. An owed run is bounded as a retry is (decision 76, point 2).
    pub fn fate(
        schedule: Option<&Schedule>,
        next_run: Option<Timestamp>,
        now: Timestamp,
    ) -> Result<(), OwedMissed> {
        let schedule = schedule.ok_or(OwedMissed::Unscheduled)?;
        if !schedule.catch_up() {
            return Err(OwedMissed::NoCatchUp);
        }
        match next_run {
            Some(next) if next <= now => Err(OwedMissed::NextRunFirst),
            _ => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests;
