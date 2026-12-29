use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard, PoisonError};

use async_trait::async_trait;
use domain::execution::retry::RetryScheduled;
use domain::execution::skipped::{MAX_SKIPPED_KEPT, ScheduledRun, SkippedRun};
use domain::planning::ScheduledMaintenance;
use domain::repository_activity::{ResticActivity, ResticJudgment, restic_writing};
use domain::{OperationId, PlanId, RepositoryAlias, RepositoryId, Timestamp};

use crate::fakes::InMemoryOperationStore;
use crate::ports::{
    OverdueTold, PendingRetry, PlannedMaintenance, PlannedRun, ReleaseCheck, RepositoryKey,
    ScheduleStore, StoreError,
};

/// The planned runs and pending retries, kept in memory, for use-case tests
/// and acceptance scenarios. It keeps what the real store keeps, to the
/// millisecond.
#[derive(Default)]
pub struct InMemoryScheduleStore {
    /// Each plan's planned run and when it was first scheduled.
    kept: Mutex<BTreeMap<PlanId, (Timestamp, Timestamp)>>,
    retries: Mutex<BTreeMap<PlanId, RetryScheduled>>,
    release_check: Mutex<Option<ReleaseCheck>>,
    maintenance: Mutex<BTreeMap<(RepositoryAlias, ScheduledMaintenance), Timestamp>>,
    /// Each scheduled thing's skipped runs, the newest first.
    skipped: Mutex<BTreeMap<ScheduledRun, Vec<SkippedRun>>>,
    /// Each plan's told overdue episode (decision 252, point 7).
    overdue_told: Mutex<BTreeMap<PlanId, (Timestamp, Option<OperationId>)>>,
    /// Whether its told overdue episodes can't be read, as a database that
    /// fails does.
    unreadable_told: std::sync::atomic::AtomicBool,
    /// Whether it refuses to keep a skipped run, as a locked database does.
    refusing_skips: std::sync::atomic::AtomicBool,
    /// Whether it refuses to keep or forget a planned run, a plan's or a
    /// repository's, or a plan's told overdue episode, as a locked database
    /// does.
    refusing_plans: std::sync::atomic::AtomicBool,
    /// Whether its planned maintenance holds a row it can't read, as one a
    /// newer version wrote.
    unreadable_maintenance: std::sync::atomic::AtomicBool,
    /// Whether its planned runs can't be read, as a database that fails
    /// does.
    unreadable_runs: std::sync::atomic::AtomicBool,
    /// What scheduled prunes found of restic, in the order recorded.
    restic_judgments: Mutex<Vec<(RepositoryId, RepositoryAlias, ResticJudgment)>>,
    /// Whether it refuses to keep a judgment of restic, as a locked database
    /// does.
    refusing_judgments: std::sync::atomic::AtomicBool,
    /// The operation log in the same database, whose queued scheduled runs
    /// a skip at their turn removes: one of its own, unless it shares one.
    operations: std::sync::Arc<InMemoryOperationStore>,
}

impl InMemoryScheduleStore {
    pub fn new() -> Self {
        Self::default()
    }

    /// Shares a database with `operations`, as the real stores do.
    pub fn with_operations(operations: std::sync::Arc<InMemoryOperationStore>) -> Self {
        Self {
            operations,
            ..Self::default()
        }
    }

    /// The operation log in the same database.
    pub fn operations(&self) -> std::sync::Arc<InMemoryOperationStore> {
        std::sync::Arc::clone(&self.operations)
    }

    /// From now on, refuses to keep a skipped run.
    pub fn refuse_skips(&self) {
        self.refusing_skips
            .store(true, std::sync::atomic::Ordering::SeqCst);
    }

    /// From now on, refuses to keep a judgment of restic.
    pub fn refuse_restic_judgments(&self) {
        self.refusing_judgments
            .store(true, std::sync::atomic::Ordering::SeqCst);
    }

    /// From now on, refuses to keep or forget a planned run, a plan's or a
    /// repository's, or a plan's told overdue episode.
    pub fn refuse_planned_runs(&self) {
        self.refusing_plans
            .store(true, std::sync::atomic::Ordering::SeqCst);
    }

    /// From now on, keeps and forgets planned runs again, as a database
    /// that was unlocked.
    pub fn accept_planned_runs(&self) {
        self.refusing_plans
            .store(false, std::sync::atomic::Ordering::SeqCst);
    }

    /// The refusal of a write of planned runs, while the store refuses them.
    fn refusing_planned(&self) -> Result<(), StoreError> {
        if self
            .refusing_plans
            .load(std::sync::atomic::Ordering::SeqCst)
        {
            return Err(StoreError::Unavailable {
                detail: "the database is locked".to_owned(),
            });
        }
        Ok(())
    }

    /// From now on, reports its planned maintenance corrupt, as a row of a
    /// kind a newer version wrote makes the real store do.
    pub fn corrupt_planned_maintenance(&self) {
        self.unreadable_maintenance
            .store(true, std::sync::atomic::Ordering::SeqCst);
    }

    /// From now on, fails to read its planned runs.
    pub fn fail_planned_runs(&self) {
        self.unreadable_runs
            .store(true, std::sync::atomic::Ordering::SeqCst);
    }

    /// From now on, fails to read its told overdue episodes.
    pub fn fail_overdue_told(&self) {
        self.unreadable_told
            .store(true, std::sync::atomic::Ordering::SeqCst);
    }

    // Each call changes one entry whole, so a panic elsewhere can't leave
    // one half-written.
    fn kept(&self) -> MutexGuard<'_, BTreeMap<PlanId, (Timestamp, Timestamp)>> {
        self.kept.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn retries(&self) -> MutexGuard<'_, BTreeMap<PlanId, RetryScheduled>> {
        self.retries.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn maintenance(
        &self,
    ) -> MutexGuard<'_, BTreeMap<(RepositoryAlias, ScheduledMaintenance), Timestamp>> {
        self.maintenance
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// The refusal of a write of skipped runs, while the store refuses them.
    fn refusing(&self) -> Result<(), StoreError> {
        if self
            .refusing_skips
            .load(std::sync::atomic::Ordering::SeqCst)
        {
            return Err(StoreError::Unavailable {
                detail: "the database is locked".to_owned(),
            });
        }
        Ok(())
    }

    /// Keeps `skipped`, as the real store does once its write may go
    /// ahead.
    fn keep_skipped(&self, skipped: &SkippedRun) {
        let mut all = self.skipped.lock().unwrap_or_else(PoisonError::into_inner);
        let kept = all.entry(skipped.run.clone()).or_default();
        let skipped = SkippedRun {
            due: to_the_millisecond(skipped.due),
            skipped_at: to_the_millisecond(skipped.skipped_at),
            ..skipped.clone()
        };
        // Newest first, by when each was skipped; one skipped at the same
        // moment as another, after it, as the real store orders them.
        let at = kept
            .iter()
            .position(|other| other.skipped_at <= skipped.skipped_at)
            .unwrap_or(kept.len());
        kept.insert(at, skipped);
        kept.truncate(MAX_SKIPPED_KEPT);
    }
}

/// `at` cut to the millisecond, as the real store keeps it.
fn to_the_millisecond(at: Timestamp) -> Timestamp {
    Timestamp::from_millisecond(at.as_millisecond()).unwrap_or(at)
}

#[async_trait]
impl ScheduleStore for InMemoryScheduleStore {
    async fn planned_runs(&self) -> Result<Vec<PlannedRun>, StoreError> {
        if self
            .unreadable_runs
            .load(std::sync::atomic::Ordering::SeqCst)
        {
            return Err(StoreError::Corrupt {
                detail: "the planned run of home: column at: not a time".to_owned(),
            });
        }
        Ok(self
            .kept()
            .iter()
            .map(|(plan, (at, since))| PlannedRun {
                plan: plan.clone(),
                at: *at,
                since: *since,
            })
            .collect())
    }

    async fn plan_run(&self, run: &PlannedRun) -> Result<(), StoreError> {
        self.refusing_planned()?;
        let at = to_the_millisecond(run.at);
        self.kept()
            .entry(run.plan.clone())
            .and_modify(|(next, _)| *next = at)
            .or_insert((at, to_the_millisecond(run.since)));
        Ok(())
    }

    async fn replan_run(&self, run: &PlannedRun) -> Result<(), StoreError> {
        self.refusing_planned()?;
        self.kept().insert(
            run.plan.clone(),
            (to_the_millisecond(run.at), to_the_millisecond(run.since)),
        );
        Ok(())
    }

    async fn unplan(&self, plan: &PlanId) -> Result<(), StoreError> {
        self.refusing_planned()?;
        self.kept().remove(plan);
        Ok(())
    }

    async fn pending_retries(&self) -> Result<Vec<PendingRetry>, StoreError> {
        Ok(self
            .retries()
            .iter()
            .map(|(plan, retry)| PendingRetry {
                plan: plan.clone(),
                retry: *retry,
            })
            .collect())
    }

    async fn keep_retry(&self, retry: &PendingRetry) -> Result<(), StoreError> {
        let RetryScheduled { attempt, at, until } = retry.retry;
        self.retries().insert(
            retry.plan.clone(),
            RetryScheduled {
                attempt,
                at: to_the_millisecond(at),
                until: until.map(to_the_millisecond),
            },
        );
        Ok(())
    }

    async fn drop_retry(&self, plan: &PlanId) -> Result<(), StoreError> {
        self.retries().remove(plan);
        Ok(())
    }

    async fn release_check(&self) -> Result<Option<ReleaseCheck>, StoreError> {
        Ok(self
            .release_check
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone())
    }

    async fn keep_release_check(&self, check: &ReleaseCheck) -> Result<(), StoreError> {
        *self
            .release_check
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(ReleaseCheck {
            at: to_the_millisecond(check.at),
            update: check.update.clone(),
        });
        Ok(())
    }

    async fn planned_maintenance(&self) -> Result<Vec<PlannedMaintenance>, StoreError> {
        if self
            .unreadable_maintenance
            .load(std::sync::atomic::Ordering::SeqCst)
        {
            return Err(StoreError::Corrupt {
                detail: "the planned maintenance of nas: column kind: \"defrag\" is not a scheduled maintenance".to_owned(),
            });
        }
        Ok(self
            .maintenance()
            .iter()
            .map(|((repository, kind), at)| PlannedMaintenance {
                repository: repository.clone(),
                kind: *kind,
                at: *at,
            })
            .collect())
    }

    async fn plan_maintenance(&self, run: &PlannedMaintenance) -> Result<(), StoreError> {
        self.refusing_planned()?;
        self.maintenance().insert(
            (run.repository.clone(), run.kind),
            to_the_millisecond(run.at),
        );
        Ok(())
    }

    async fn unplan_maintenance(
        &self,
        repository: &RepositoryAlias,
        kind: ScheduledMaintenance,
    ) -> Result<(), StoreError> {
        self.refusing_planned()?;
        self.maintenance().remove(&(repository.clone(), kind));
        self.skipped
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&ScheduledRun::Maintenance {
                repository: repository.clone(),
                kind,
            });
        Ok(())
    }

    async fn skip_queued(
        &self,
        queued: OperationId,
        skipped: Option<&SkippedRun>,
    ) -> Result<bool, StoreError> {
        // Refused before anything changes, as the real store's one
        // transaction is: once the row goes, its skip is kept.
        if skipped.is_some() {
            self.refusing()?;
        }
        if !self.operations.drop_queued(queued) {
            return Ok(false);
        }
        if let Some(skipped) = skipped {
            self.keep_skipped(skipped);
        }
        Ok(true)
    }

    async fn record_skipped(&self, skipped: &SkippedRun) -> Result<(), StoreError> {
        self.refusing()?;
        self.keep_skipped(skipped);
        Ok(())
    }

    async fn skipped_runs(&self, run: &ScheduledRun) -> Result<Vec<SkippedRun>, StoreError> {
        Ok(self
            .skipped
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(run)
            .cloned()
            .unwrap_or_default())
    }

    async fn overdue_told(&self) -> Result<Vec<OverdueTold>, StoreError> {
        if self
            .unreadable_told
            .load(std::sync::atomic::Ordering::SeqCst)
        {
            return Err(StoreError::Unavailable {
                detail: "the database can't be read".to_owned(),
            });
        }
        Ok(self
            .overdue_told
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .map(|(plan, (at, against))| OverdueTold {
                plan: plan.clone(),
                at: *at,
                against: *against,
            })
            .collect())
    }

    async fn keep_overdue_told(&self, told: &OverdueTold) -> Result<(), StoreError> {
        self.refusing_planned()?;
        self.overdue_told
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(
                told.plan.clone(),
                (to_the_millisecond(told.at), told.against),
            );
        Ok(())
    }

    async fn forget_overdue_told(&self, plan: &PlanId) -> Result<(), StoreError> {
        self.refusing_planned()?;
        self.overdue_told
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(plan);
        Ok(())
    }

    async fn record_restic_judgment(
        &self,
        repository: &RepositoryId,
        alias: &RepositoryAlias,
        judgment: &ResticJudgment,
    ) -> Result<(), StoreError> {
        if self
            .refusing_judgments
            .load(std::sync::atomic::Ordering::SeqCst)
        {
            return Err(StoreError::Unavailable {
                detail: "the database is locked".to_owned(),
            });
        }
        let kept = ResticJudgment {
            activity: judgment.activity,
            began: to_the_millisecond(judgment.began),
            ended: to_the_millisecond(judgment.ended),
        };
        let mut all = self
            .restic_judgments
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        all.retain(|(id, named, before)| {
            (id, named, before.activity) != (repository, alias, kept.activity)
        });
        all.push((repository.clone(), alias.clone(), kept));
        let known: Vec<_> = all
            .iter()
            .filter(|(id, _, _)| id == repository)
            .map(|(_, _, judgment)| *judgment)
            .collect();
        if restic_writing(&known).is_none() {
            all.retain(|(id, _, judgment)| {
                id != repository || judgment.activity != ResticActivity::Active
            });
        }
        Ok(())
    }

    async fn restic_judgments(
        &self,
        repository: RepositoryKey<'_>,
    ) -> Result<Vec<ResticJudgment>, StoreError> {
        Ok(self
            .restic_judgments
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .filter(|(id, alias, _)| match repository {
                RepositoryKey::Id(asked) => id == asked,
                RepositoryKey::Alias(asked) => alias == asked,
            })
            .map(|(_, _, judgment)| *judgment)
            .collect())
    }
}
