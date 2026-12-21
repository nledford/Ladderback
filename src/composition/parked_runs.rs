//! The backups parked waiting for their keyring to be unlocked, one per
//! plan (decision 75, point 4; decision 135; #1398).

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};

use app::secrets::UnlockWait;
use domain::{OperationId, PlanId};

/// The backups parked for their keyring, by plan. A parked run holds no
/// place in the queue while it waits, so the queue's overlap rule doesn't
/// see it, yet it is in the log as queued: this keeps a plan to one run
/// waiting, as a place in the queue would (decision 75, point 4). A run
/// whose bound, its plan's next run, has passed no longer counts: the run
/// due at that bound parks in its stead.
#[derive(Default)]
pub(super) struct ParkedRuns {
    by_plan: Mutex<BTreeMap<PlanId, (OperationId, UnlockWait)>>,
}

impl ParkedRuns {
    /// Parks `operation`, a run of `plan` waiting within `unlock`; `None`
    /// when a run of the plan parked already waits within a bound that
    /// hasn't passed, which stays the plan's one waiting run.
    pub(super) fn park(
        self: &Arc<Self>,
        plan: &PlanId,
        operation: OperationId,
        unlock: UnlockWait,
    ) -> Option<Parked> {
        let mut by_plan = self.by_plan.lock().unwrap_or_else(PoisonError::into_inner);
        if by_plan
            .get(plan)
            .is_some_and(|(_, waiting)| !waiting.has_passed())
        {
            return None;
        }
        by_plan.insert(plan.clone(), (operation, unlock.clone()));
        Some(self.parked(plan, operation, unlock))
    }

    /// Parks `operation`, a run of `plan` waiting within `unlock`, whatever
    /// else of the plan is parked: a backup the queue held from before the
    /// start is in the log as queued already, and takes its place whatever
    /// else waits, as the queue gives it one (decision 75, point 4).
    pub(super) fn hold(
        self: &Arc<Self>,
        plan: &PlanId,
        operation: OperationId,
        unlock: UnlockWait,
    ) -> Parked {
        self.by_plan
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(plan.clone(), (operation, unlock.clone()));
        self.parked(plan, operation, unlock)
    }

    fn parked(
        self: &Arc<Self>,
        plan: &PlanId,
        operation: OperationId,
        unlock: UnlockWait,
    ) -> Parked {
        Parked {
            runs: Arc::clone(self),
            plan: plan.clone(),
            operation,
            unlock,
        }
    }
}

/// A parked run's entry, given up when dropped: however its wait ends, or
/// when the daemon's stop drops its task. A newer run of the plan that
/// parked in its stead, past its bound, keeps its own.
pub(super) struct Parked {
    runs: Arc<ParkedRuns>,
    plan: PlanId,
    operation: OperationId,
    unlock: UnlockWait,
}

impl Parked {
    /// The bound the run waits within: its plan's next run.
    pub(super) fn unlock(&self) -> &UnlockWait {
        &self.unlock
    }
}

impl Drop for Parked {
    fn drop(&mut self) {
        let mut by_plan = self
            .runs
            .by_plan
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if by_plan
            .get(&self.plan)
            .is_some_and(|(operation, _)| *operation == self.operation)
        {
            by_plan.remove(&self.plan);
        }
    }
}
