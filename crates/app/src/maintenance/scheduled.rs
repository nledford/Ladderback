//! A run a repository's own schedule started (decision 184, points 5 and
//! 6): assessed and queued as a person's run is, but one held by backups
//! to its repository, or by another maintenance run of it, waits rather
//! than ends. It waits before it takes its place in the maintenance queue,
//! so it holds no place under `maintenance-concurrency` and nothing is
//! stored while it waits: operations stay what ran. It looks again every
//! [`WAIT_LOOK_EVERY`](domain::execution::skipped::WAIT_LOOK_EVERY) without
//! opening the repository again, and once its next occurrence comes first
//! it is skipped, and the skip recorded.

use domain::execution::skipped::{ScheduledRun, SkipReason, SkippedRun, next_look, skipped_at};
use domain::planning::Maintenance;

use super::*;
use crate::ports::ScheduleStore;

impl RunMaintenance {
    /// Assesses and queues the scheduled run `due` as `op`, waiting while
    /// it is held: by backups to the repository, for a prune or a check
    /// that reads data, or by another maintenance run of it. The run is
    /// assessed once, opening the repository once; its slot judges the
    /// configuration, the lease and the hub's hold again when it is taken.
    /// Each try runs with what `admit` gives, kept with the run's place
    /// once it has one, and `admit` gives nothing while a restart holds new
    /// runs, which ends the wait with [`MaintenanceError::RestartPending`].
    /// Any other refusal ends it with that refusal, as a person's run would
    /// meet it. A run its next occurrence finds still held is skipped, and
    /// the skip recorded in `skips` unless the configuration no longer
    /// schedules the run here by then: a skip the store refuses is told back
    /// with the store's error, and the run is skipped all the same.
    pub async fn queue_scheduled<G: Send>(
        &self,
        op: OperationId,
        due: &DueMaintenance,
        skips: &dyn ScheduleStore,
        mut admit: impl FnMut() -> Option<G> + Send,
    ) -> Result<ScheduledStart<G>, MaintenanceError> {
        let alias = &due.repository;
        let mut admitted = admit().ok_or(MaintenanceError::RestartPending)?;
        let waits = self
            .load()
            .await?
            .repository(alias)
            .is_some_and(|entry| entry.schedules.waits_for_backups(due.kind));
        let assessment = self
            .assess_scheduled(op, alias, due.kind, due.trigger.clone())
            .await?;
        let repository = assessment.job.access().and_then(|access| access.id.clone());
        loop {
            let mut reason = match self.holding(alias, waits, repository.as_ref()).await {
                Some(reason) => reason,
                None => {
                    let queued = self.queue(assessment).await?;
                    return Ok(ScheduledStart::Queued {
                        queued: Box::new(queued),
                        admitted,
                    });
                }
            };
            drop(admitted);
            log::info!(
                "the scheduled {} of repository {} waits: {}",
                due.kind.as_str(),
                alias.as_str(),
                reason.code()
            );
            loop {
                self.clock
                    .sleep_until(next_look(self.clock.now(), due.until))
                    .await;
                let now = self.clock.now();
                if skipped_at(now, due.until) {
                    let scheduled = self.load().await?.repository(alias).is_some_and(|entry| {
                        entry.maintenance == Maintenance::Local
                            && entry.schedules.schedule(due.kind).is_some()
                    });
                    let (skipped, unrecorded) =
                        Self::skip(due, now, reason, scheduled.then_some(skips)).await;
                    return Ok(ScheduledStart::Skipped {
                        skipped,
                        unrecorded,
                    });
                }
                // A skip names what held the run at its last look.
                match self.holding(alias, waits, repository.as_ref()).await {
                    Some(holding) => reason = holding,
                    None => break,
                }
            }
            admitted = admit().ok_or(MaintenanceError::RestartPending)?;
        }
    }

    /// What holds `alias`'s scheduled run now, if anything: backups to
    /// `repository` when the run `waits` for them, or another maintenance
    /// run of it. A read of what the machine already knows; it opens
    /// nothing.
    async fn holding(
        &self,
        alias: &RepositoryAlias,
        waits: bool,
        repository: Option<&RepositoryId>,
    ) -> Option<SkipReason> {
        if waits && self.held_by_backups(repository).await {
            return Some(SkipReason::HeldByBackups);
        }
        self.queue.is_going(alias).then_some(SkipReason::RunGoing)
    }

    /// Whether backups to `repository` hold a prune of it: the hub holds
    /// it, as another machine may be backing up to it (decision 166), or
    /// this machine backs up to it itself.
    async fn held_by_backups(&self, repository: Option<&RepositoryId>) -> bool {
        let hub_holds = match &self.leases {
            Some(leases) => leases.prune_held(repository).await,
            None => false,
        };
        hub_holds || self.running.backing_up_to(repository)
    }

    /// Skips `due` at `now` for `reason`, and logs it; records the skip in
    /// `skips`, when given: a run no longer scheduled here by then is
    /// skipped unrecorded, as the skips of a schedule gone are forgotten
    /// with its planned run. The skip is told back with why the store
    /// couldn't keep it, if it couldn't.
    async fn skip(
        due: &DueMaintenance,
        now: Timestamp,
        reason: SkipReason,
        skips: Option<&dyn ScheduleStore>,
    ) -> (SkippedRun, Option<StoreError>) {
        let skipped = SkippedRun {
            run: ScheduledRun::Maintenance {
                repository: due.repository.clone(),
                kind: due.kind,
            },
            due: due.due,
            skipped_at: now,
            reason,
        };
        let unrecorded = match skips {
            Some(skips) => skips.record_skipped(&skipped).await.err(),
            None => {
                log::info!(
                    "the scheduled {} of repository {} is no longer scheduled here; its skip \
                     isn't recorded",
                    due.kind.as_str(),
                    due.repository.as_str()
                );
                None
            }
        };
        log::info!(
            "the scheduled {} of repository {} was skipped: {}; its next one is due",
            due.kind.as_str(),
            due.repository.as_str(),
            reason.code()
        );
        (skipped, unrecorded)
    }
}

/// The scheduled runs that wait, which the daemon's stop records as
/// skipped, cut off (decision 184, point 6).
#[derive(Default)]
pub struct ScheduledWaits;

impl ScheduledWaits {
    /// Records each run still waiting as skipped at `now`, cut off by the
    /// stop, in `skips`, and tells each with why the store couldn't keep
    /// it, if it couldn't.
    pub async fn cut_off(
        &self,
        now: Timestamp,
        skips: &dyn ScheduleStore,
    ) -> Vec<(SkippedRun, Option<StoreError>)> {
        let _ = (now, skips);
        todo!()
    }
}
