use async_trait::async_trait;
use domain::execution::retry::RetryScheduled;
#[cfg(doc)]
use domain::execution::skipped::MAX_SKIPPED_KEPT;
use domain::execution::skipped::{ScheduledRun, SkippedRun};
use domain::planning::ScheduledMaintenance;
use domain::repository_activity::ResticJudgment;
use domain::updates::Version;
use domain::{OperationId, PlanId, RepositoryAlias, RepositoryId, Timestamp};

use crate::ports::{RepositoryKey, StoreError};

/// A plan's planned run, as the agent keeps it while it is off or asleep
/// (technical design §5, §9 `schedule_state`): when the plan runs next,
/// and when it was first scheduled, which a plan never backed up is
/// counted overdue from (decision 198).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlannedRun {
    pub plan: PlanId,
    /// Kept to the millisecond.
    pub at: Timestamp,
    /// Kept to the millisecond from the first run kept for the plan, until
    /// it is unplanned, or from an edit that moved its runs while it was on
    /// time.
    pub since: Timestamp,
}

/// A plan's retry, planned and not started yet, as the agent keeps it while
/// it is off (§5, §9 `retry_state`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingRetry {
    pub plan: PlanId,
    /// Its times kept to the millisecond.
    pub retry: RetryScheduled,
}

/// A repository's planned maintenance run, as the agent keeps it while it
/// is off or asleep (decision 184, §9 `maintenance_schedule_state`): when
/// its check, or its prune, runs next. Keyed by the repository's alias.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlannedMaintenance {
    pub repository: RepositoryAlias,
    pub kind: ScheduledMaintenance,
    /// Kept to the millisecond.
    pub at: Timestamp,
}

/// A plan whose `backup.overdue` was told in its current episode, as the
/// agent keeps it between its starts (decision 252, point 7; §9
/// `overdue_told`): the instant the plan turned overdue, which the event
/// told, and the plan's last successful backup then, which a success that
/// is another operation ends the episode against.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OverdueTold {
    pub plan: PlanId,
    /// Kept to the millisecond.
    pub at: Timestamp,
    /// `None` when the plan had no successful backup when it was told.
    pub against: Option<OperationId>,
}

/// The agent's last release check, as it keeps it between its starts
/// (§5, §9 `release_check`; decision 107): when it last asked for the newest
/// release, and the available update it knew of then, so that it asks at
/// most once a day and the header shows the update at once after a restart.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReleaseCheck {
    /// Kept to the millisecond.
    pub at: Timestamp,
    pub update: Option<Version>,
}

/// Keeps each scheduled plan's planned run between the agent's starts, so a
/// run that passed while the agent was off is made up for when it comes back
/// (§5, decision 60), and each plan's pending retry, so a retry planned
/// before a restart runs after it (decision 76).
///
/// Contract (checked by `contract::schedule_store`):
/// - [`planned_runs`](Self::planned_runs) returns every planned run kept, one
///   per plan, in the order of the plans' IDs, each as it was last kept but
///   for its `since`, its times cut to the millisecond (never rounded up).
/// - [`plan_run`](Self::plan_run) keeps a run for its plan, replacing the
///   one kept before but keeping the `since` kept with the plan's first
///   run: a plan scheduled anew keeps when it was first scheduled.
/// - [`replan_run`](Self::replan_run) keeps a run for its plan, replacing
///   both when it runs next and its `since`, whether or not a run was kept:
///   an edit that moved the plan's runs decides what its overdue instant
///   counts from (decision 243, point 2; #2472).
/// - [`unplan`](Self::unplan) forgets a plan's planned run, and its
///   `since` with it; a plan with none is no error.
/// - [`pending_retries`](Self::pending_retries),
///   [`keep_retry`](Self::keep_retry) and [`drop_retry`](Self::drop_retry)
///   do the same for each plan's pending retry, its attempt as kept and its
///   times cut to the millisecond, apart from the planned runs: forgetting
///   the one leaves the other.
/// - [`release_check`](Self::release_check) returns the release check last
///   kept, its time cut to the millisecond, or `None` before the first;
///   [`keep_release_check`](Self::keep_release_check) replaces it.
/// - [`planned_maintenance`](Self::planned_maintenance),
///   [`plan_maintenance`](Self::plan_maintenance) and
///   [`unplan_maintenance`](Self::unplan_maintenance) do for each
///   repository's scheduled maintenance, one run per repository and kind,
///   what the first three do for plans, apart from them: forgetting a
///   repository's check leaves a plan of the same name, and the other way.
/// - [`record_skipped`](Self::record_skipped) keeps a skipped run
///   (decision 184, point 6), its times cut to the millisecond, and keeps
///   only the newest [`MAX_SKIPPED_KEPT`] of what was scheduled, by when
///   each was skipped; [`skipped_runs`](Self::skipped_runs) returns those
///   of one scheduled thing, the newest first, apart from every other's: a
///   plan's from a repository's of the same name, a check's from a prune's
///   of the same repository. [`unplan_maintenance`](Self::unplan_maintenance)
///   forgets the repository's skipped runs of that kind too, and only those.
/// - [`overdue_told`](Self::overdue_told),
///   [`keep_overdue_told`](Self::keep_overdue_told) and
///   [`forget_overdue_told`](Self::forget_overdue_told) do for each plan's
///   told overdue episode what the first three do for its planned run, its
///   time cut to the millisecond, apart from every other thing kept.
/// - [`record_restic_judgment`](Self::record_restic_judgment) keeps what a
///   scheduled prune's look at restic found of a repository (decision 255,
///   point 10), its times cut to the millisecond, in place of the last one
///   that found the same of that repository under that alias. Once those
///   kept of the repository, by its ID, no longer say that restic writes
///   ([`restic_writing`](domain::repository_activity::restic_writing)), the
///   same write drops all of them that found it active, under whatever
///   alias, so no later quiet one brings that back;
///   [`restic_judgments`](Self::restic_judgments) returns those kept of one
///   repository, by its ID under whatever alias, or by its alias whatever
///   its ID, in the order they were recorded, whatever their times.
/// - What is kept outlives the handle: a store opened again on the same
///   place returns it.
#[async_trait]
pub trait ScheduleStore: Send + Sync {
    /// Every plan's planned run, in the order of the plans' IDs.
    async fn planned_runs(&self) -> Result<Vec<PlannedRun>, StoreError>;

    /// Keeps `run` as its plan's planned run, in place of any kept before,
    /// and its `since` only when none is kept for the plan.
    async fn plan_run(&self, run: &PlannedRun) -> Result<(), StoreError>;

    /// Keeps `run` as its plan's planned run, replacing both `at` and
    /// `since`, as when its schedule's runs changed.
    async fn replan_run(&self, run: &PlannedRun) -> Result<(), StoreError>;

    /// Forgets `plan`'s planned run: the plan has no schedule any more.
    async fn unplan(&self, plan: &PlanId) -> Result<(), StoreError>;

    /// Every plan's pending retry, in the order of the plans' IDs.
    async fn pending_retries(&self) -> Result<Vec<PendingRetry>, StoreError>;

    /// Keeps `retry` as its plan's pending retry, in place of any kept
    /// before.
    async fn keep_retry(&self, retry: &PendingRetry) -> Result<(), StoreError>;

    /// Forgets `plan`'s pending retry: it started, or the plan's retries
    /// ended. A plan with none is no error.
    async fn drop_retry(&self, plan: &PlanId) -> Result<(), StoreError>;

    /// The last release check kept, or `None` when none was.
    async fn release_check(&self) -> Result<Option<ReleaseCheck>, StoreError>;

    /// Keeps `check` as the last release check, in place of any kept before.
    async fn keep_release_check(&self, check: &ReleaseCheck) -> Result<(), StoreError>;

    /// Every repository's planned maintenance run, in the order of the
    /// aliases, then of the kinds (decision 184).
    async fn planned_maintenance(&self) -> Result<Vec<PlannedMaintenance>, StoreError>;

    /// Keeps `run` as its repository's planned run of its kind, in place of
    /// any kept before.
    async fn plan_maintenance(&self, run: &PlannedMaintenance) -> Result<(), StoreError>;

    /// Forgets `repository`'s planned run of `kind`, and its skipped runs of
    /// `kind`: its schedule is gone, or the repository isn't maintained
    /// here, and a schedule planned again later starts with no skip. One
    /// with none is no error.
    async fn unplan_maintenance(
        &self,
        repository: &RepositoryAlias,
        kind: ScheduledMaintenance,
    ) -> Result<(), StoreError>;

    /// Keeps `skipped`, dropping the oldest skipped runs of what it skipped
    /// beyond [`MAX_SKIPPED_KEPT`].
    async fn record_skipped(&self, skipped: &SkippedRun) -> Result<(), StoreError>;

    /// Removes the operation `queued`, a scheduled run still queued that
    /// never started, from the operation log, and keeps `skipped`, if any,
    /// in its place as [`record_skipped`](Self::record_skipped) does, in
    /// one transaction (decision 184, point 5): a run whose turn finds it
    /// skipped, or no longer scheduled here, leaves the history for the
    /// skipped runs. `false`, with nothing changed, when the operation is
    /// no longer queued: a person canceled it, or it started.
    async fn skip_queued(
        &self,
        queued: OperationId,
        skipped: Option<&SkippedRun>,
    ) -> Result<bool, StoreError>;

    /// The skipped runs kept of `run`, the newest first.
    async fn skipped_runs(&self, run: &ScheduledRun) -> Result<Vec<SkippedRun>, StoreError>;

    /// Every plan whose overdue episode was told, in the order of the
    /// plans' IDs.
    async fn overdue_told(&self) -> Result<Vec<OverdueTold>, StoreError>;

    /// Keeps `told` as its plan's told episode, in place of any kept
    /// before.
    async fn keep_overdue_told(&self, told: &OverdueTold) -> Result<(), StoreError>;

    /// Forgets `plan`'s told episode: it ended, or the plan is gone. A plan
    /// with none is no error.
    async fn forget_overdue_told(&self, plan: &PlanId) -> Result<(), StoreError>;

    /// Keeps `judgment` of the repository `repository`, configured as
    /// `alias` when it was made, in place of the last that found the same.
    async fn record_restic_judgment(
        &self,
        repository: &RepositoryId,
        alias: &RepositoryAlias,
        judgment: &ResticJudgment,
    ) -> Result<(), StoreError>;

    /// The judgments kept of `repository`, in the order recorded.
    async fn restic_judgments(
        &self,
        repository: RepositoryKey<'_>,
    ) -> Result<Vec<ResticJudgment>, StoreError>;
}
