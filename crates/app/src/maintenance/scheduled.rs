//! A run a repository's own schedule started (decision 184, points 5 and
//! 6): assessed and queued as a person's run is, but one held by backups
//! to its repository, or by another maintenance run of it, waits rather
//! than ends; a prune waits too while a scheduled check of its repository
//! waits or is queued (#1907). It waits before it takes its place in the
//! maintenance queue,
//! so it holds no place under `maintenance-concurrency` and nothing is
//! stored while it waits: operations stay what ran. It looks again every
//! [`WAIT_LOOK_EVERY`](domain::execution::skipped::WAIT_LOOK_EVERY) without
//! opening the repository again, but reading the configuration again: a
//! run whose schedule is gone here ends with no skip, and one that goes on
//! runs with what its entry says then (#1808). Once its next occurrence
//! comes first it is skipped, and the skip recorded.

use domain::execution::Target;
use domain::execution::skipped::{ScheduledRun, SkipReason, SkippedRun, next_look, skipped_at};
use domain::planning::{Maintenance, MaintenanceSchedules, RepositoryConfig, ScheduledMaintenance};

use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard, PoisonError};

use api::{Topic, UiEvent};
use futures::future::Fuse;

use super::*;
use crate::ports::ScheduleStore;

impl RunMaintenance {
    /// Keeps the scheduled run `due`, the operation `op`, in the agent's
    /// [`ScheduledWaits`] as waiting, from the moment it comes due until
    /// [`Self::queue_scheduled`] or [`Self::run_scheduled`] ends it. The
    /// daemon calls it as it starts the run, before the run's task goes on,
    /// and the scheduler starts a repository's check before its prune: so a
    /// prune that comes due with a check of its repository finds the check
    /// waiting, whichever of their tasks goes on first (#1907).
    pub fn keep_scheduled(&self, op: OperationId, due: &DueMaintenance) {
        self.waits.wait(op, due);
    }

    /// Assesses and queues the scheduled run `due` as `op`, waiting while
    /// it is held: by backups to the repository, for a prune or a check
    /// that reads data, by another maintenance run of it, or, for a prune,
    /// by a scheduled check of it that waits or is queued (#1907). The run is
    /// assessed once, opening the repository once; its slot judges the
    /// configuration, the lease and the hub's hold again when it is taken.
    /// Each try runs with what `admit` gives, kept with the run's place
    /// once it has one, and `admit` gives nothing while a restart holds new
    /// runs: before any wait that ends it with
    /// [`MaintenanceError::RestartPending`], and after one it skips the run
    /// as cut off by the restart ([`SkipReason::Restart`]). The run is kept
    /// in the agent's [`ScheduledWaits`] from
    /// [`Self::keep_scheduled`], which comes first, until it ends, or
    /// starts when its turn came at once, so a stop that cuts it off
    /// records it.
    /// Any other refusal ends it with that refusal, as a person's run would
    /// meet it, but for a prune its assessment refuses while restic still
    /// writes to the repository: that one ends it
    /// [`ScheduledStart::Ended`], recorded as failed, as
    /// [`Self::run_scheduled`] records one its slot refuses so (#2398). At each look the run reads the configuration again: once
    /// it no longer schedules the run here, the run ends
    /// [`ScheduledStart::Unscheduled`], and while it does, the run waits
    /// for backups as its entry says then, and runs with the keep-delete or
    /// the share to read the entry says then. A run its next occurrence
    /// finds still held is skipped, and the skip recorded in `skips`: a
    /// skip the store refuses is told back with the store's error, and the
    /// run is skipped all the same. What a prune finds of restic, at its
    /// assessment and again at its turn, is kept in `skips` too (decision
    /// 255, point 10).
    pub async fn queue_scheduled<G: Send>(
        &self,
        op: OperationId,
        due: &DueMaintenance,
        skips: &dyn ScheduleStore,
        mut admit: impl FnMut() -> Option<G> + Send,
    ) -> Result<ScheduledStart<G>, MaintenanceError> {
        let started = match admit() {
            Some(admitted) => self.wait_scheduled(op, due, skips, admitted, admit).await,
            None => Err(MaintenanceError::RestartPending),
        };
        // A run waiting for its turn stays kept until
        // [`Self::run_scheduled`] ends it.
        match &started {
            Ok(ScheduledStart::Queued { queued, .. }) if matches!(**queued, Queued::Waiting(_)) => {
                self.waits.queued(op);
            }
            _ => self.waits.end(op),
        }
        started
    }

    /// Runs the scheduled run `due`, the operation `op`, once it has its
    /// place (decision 184, point 5). A run whose turn came at once runs as
    /// a person's does, but a prune its slot refuses while restic still
    /// writes to the repository is recorded as failed and announced, as a
    /// queued one's turn records it (#2398); any other refusal of its slot
    /// stores nothing and ends it [`ScheduledEnd::Refused`]. One that waited for its turn is in the history as
    /// queued meanwhile, where a person sees it and may cancel it; at its
    /// turn it reads the configuration again: once it no longer schedules
    /// the run here, its queued row leaves the history, with no skip, and
    /// while it does, the run takes what its entry says then, and backups
    /// to the repository that hold it skip it: its queued row leaves the
    /// history for the skipped runs, in one write to `skips`, rather than
    /// ending as failed or canceled, or running beside them. A person's
    /// cancel that lands before its row leaves ends it canceled all the
    /// same; one after is refused.
    pub async fn run_scheduled(
        &self,
        op: OperationId,
        queued: Queued,
        due: &DueMaintenance,
        skips: &dyn ScheduleStore,
        cancel: impl Future<Output = ()> + Send,
    ) -> ScheduledEnd {
        let ended = match queued {
            Queued::Turn(TurnNow { assessment, place }) => {
                self.waits.end(op);
                let alias = assessment.alias.clone();
                let mut operation = self.queued(&assessment);
                match self
                    .take_slot(assessment, operation.clone(), Some(place), Some(skips))
                    .await
                {
                    Ok(prepared) => {
                        ScheduledEnd::Finished(Box::new(self.execute(prepared, cancel).await))
                    }
                    // Restic may have started while the run waited: that
                    // refusal lasts until restic stops, so it is stored as
                    // failed, as at the assessment (#2398).
                    Err(SlotRefused::ResticActive) => {
                        let reason = TurnRefusal::ResticActive { alias };
                        let _ =
                            operation.fail(FailureReason::TurnRefused(reason), self.clock.now());
                        ScheduledEnd::Finished(Box::new(self.ended(operation).await))
                    }
                    Err(refused) => ScheduledEnd::Refused(refused.into()),
                }
            }
            Queued::Waiting(waiting) => self.scheduled_turn(waiting, due, skips, cancel).await,
        };
        self.waits.end(op);
        ended
    }

    /// [`Self::run_scheduled`] of a run that waits for its turn.
    async fn scheduled_turn(
        &self,
        waiting: WaitingMaintenance,
        due: &DueMaintenance,
        skips: &dyn ScheduleStore,
        cancel: impl Future<Output = ()> + Send,
    ) -> ScheduledEnd {
        let WaitingMaintenance {
            mut assessment,
            operation,
            mut place,
        } = waiting;
        let operation = *operation;
        let mut cancel = pin!(cancel.fuse());
        let turn = {
            let mut turn = pin!(place.turn().fuse());
            select_biased! {
                () = cancel.as_mut() => false,
                () = turn => true,
            }
        };
        if !turn {
            return ScheduledEnd::Finished(Box::new(self.canceled_waiting(operation, place).await));
        }
        // A configuration that can't be read now is the slot's to refuse.
        if let Ok(config) = self.load().await {
            let Some(entry) = scheduled_here(&config, due) else {
                if canceled_by_now(&mut cancel) {
                    return ScheduledEnd::Finished(Box::new(
                        self.canceled_waiting(operation, place).await,
                    ));
                }
                drop(place);
                return match self.leave_queue(&operation, None, skips).await {
                    Ok(_) => {
                        log_unscheduled(due);
                        ScheduledEnd::Unscheduled
                    }
                    Err(error) => ScheduledEnd::Unrecorded(error),
                };
            };
            with_current_values(&mut assessment.job, &entry.schedules);
            let repository = assessment.job.access().and_then(|access| access.id.clone());
            if entry.schedules.waits_for_backups(due.kind)
                && self.held_by_backups(repository.as_ref()).await
            {
                if canceled_by_now(&mut cancel) {
                    return ScheduledEnd::Finished(Box::new(
                        self.canceled_waiting(operation, place).await,
                    ));
                }
                drop(place);
                let skipped = skipped_run(due, self.clock.now(), SkipReason::HeldByBackups);
                return match self.leave_queue(&operation, Some(&skipped), skips).await {
                    Ok(true) => {
                        log_skip(due, skipped.reason);
                        ScheduledEnd::Skipped {
                            skipped,
                            unrecorded: None,
                        }
                    }
                    // Not expected: only this run takes its queued row out
                    // of the queue, a cancel included. Were it gone, the
                    // store kept nothing.
                    Ok(false) => ScheduledEnd::Unscheduled,
                    Err(error) => ScheduledEnd::Skipped {
                        skipped,
                        unrecorded: Some(error),
                    },
                };
            }
        }
        ScheduledEnd::Finished(Box::new(
            self.run_turn(assessment, operation, place, Some(skips), cancel)
                .await,
        ))
    }

    /// Takes `operation`, still queued, out of the history, keeping
    /// `skipped` in its place, and tells live pages it left; `false` when it
    /// was no longer queued.
    async fn leave_queue(
        &self,
        operation: &Operation,
        skipped: Option<&SkippedRun>,
        skips: &dyn ScheduleStore,
    ) -> Result<bool, StoreError> {
        let left = skips.skip_queued(operation.id(), skipped).await?;
        if left {
            if let Some(events) = &self.events {
                events
                    .publish(UiEvent::OperationRemoved {
                        operation: operation.id().as_uuid().hyphenated().to_string(),
                    })
                    .await;
            }
            if skipped.is_some() {
                announce_topics(self.events.as_deref(), &[Topic::MaintainedRepositories]).await;
            }
        }
        Ok(left)
    }

    /// [`Self::queue_scheduled`] once `due` was first `admitted`, kept as
    /// waiting meanwhile.
    async fn wait_scheduled<G: Send>(
        &self,
        op: OperationId,
        due: &DueMaintenance,
        skips: &dyn ScheduleStore,
        mut admitted: G,
        mut admit: impl FnMut() -> Option<G> + Send,
    ) -> Result<ScheduledStart<G>, MaintenanceError> {
        let alias = &due.repository;
        let mut waits = self
            .load()
            .await?
            .repository(alias)
            .is_some_and(|entry| entry.schedules.waits_for_backups(due.kind));
        let mut assessment = match self
            .scheduled_assessment(op, alias, due.kind, due.trigger.clone(), skips)
            .await
        {
            Ok(assessment) => assessment,
            Err(Unassessed::ResticActive { repository }) => {
                // Forgotten before it is recorded, so a stop between the
                // two can't also skip it as cut off.
                self.waits.end(op);
                let ended = self.refused_restic_active(op, due, repository).await;
                return Ok(ScheduledStart::Ended(Box::new(ended)));
            }
            Err(Unassessed::Refused(error)) => return Err(error),
        };
        let repository = assessment.job.access().and_then(|access| access.id.clone());
        loop {
            let mut reason = match self.holding(due, waits, repository.as_ref()).await {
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
            log_wait(due, reason);
            loop {
                self.clock
                    .sleep_until(next_look(self.clock.now(), due.until))
                    .await;
                let now = self.clock.now();
                let config = self.load().await?;
                let Some(entry) = scheduled_here(&config, due) else {
                    return Ok(Self::unscheduled(due));
                };
                waits = entry.schedules.waits_for_backups(due.kind);
                with_current_values(&mut assessment.job, &entry.schedules);
                if skipped_at(now, due.until) {
                    let (skipped, unrecorded) =
                        Self::skip(due, now, reason, skips, self.events.as_deref()).await;
                    return Ok(ScheduledStart::Skipped {
                        skipped,
                        unrecorded,
                    });
                }
                // A skip names what held the run at its last look, and the
                // log says what holds it once each time that changes.
                match self.holding(due, waits, repository.as_ref()).await {
                    Some(holding) => {
                        if holding != reason {
                            log_wait(due, holding);
                        }
                        reason = holding;
                    }
                    None => break,
                }
            }
            // A run that waited and finds the daemon waiting to restart was
            // cut off by the restart, as one its stop finds waiting is.
            admitted = match admit() {
                Some(admitted) => admitted,
                None => {
                    let now = self.clock.now();
                    let (skipped, unrecorded) =
                        Self::skip(due, now, SkipReason::Restart, skips, self.events.as_deref())
                            .await;
                    return Ok(ScheduledStart::Skipped {
                        skipped,
                        unrecorded,
                    });
                }
            };
        }
    }

    /// Records the scheduled prune `due`, the operation `op`, refused at
    /// its assessment while restic still writes to `repository` (#2398):
    /// failed with the refusal a prune queued meanwhile meets at its turn
    /// (#2391), having run nothing, and announced. Unlike a passing hold, it
    /// lasts until restic stops, so it is in the history with its code, not
    /// only in the daemon's log. Only a prune is judged for restic.
    async fn refused_restic_active(
        &self,
        op: OperationId,
        due: &DueMaintenance,
        repository: Option<RepositoryId>,
    ) -> Finished {
        let now = self.clock.now();
        let alias = due.repository.clone();
        let mut operation = Operation::queue(
            op,
            OperationKind::Prune,
            due.trigger.clone(),
            Target {
                plan: None,
                repository,
            },
            now,
        )
        .with_repository_alias(alias.clone());
        let _ = operation.fail(
            FailureReason::TurnRefused(TurnRefusal::ResticActive { alias }),
            now,
        );
        self.ended(operation).await
    }

    /// Ends `due`, which the configuration no longer schedules here, with
    /// no skip, and logs it: its skips went with its planned run.
    fn unscheduled<G>(due: &DueMaintenance) -> ScheduledStart<G> {
        log_unscheduled(due);
        ScheduledStart::Unscheduled
    }

    /// What holds `due`'s scheduled run now, if anything: backups to
    /// `repository` when the run `waits` for them, or another maintenance
    /// run of its repository, for a prune a scheduled check of it that
    /// waits or is queued included (#1907). A read of what the machine
    /// already knows; it opens nothing.
    async fn holding(
        &self,
        due: &DueMaintenance,
        waits: bool,
        repository: Option<&RepositoryId>,
    ) -> Option<SkipReason> {
        if waits && self.held_by_backups(repository).await {
            return Some(SkipReason::HeldByBackups);
        }
        let check_ahead =
            || due.kind == ScheduledMaintenance::Prune && self.waits.checks(&due.repository);
        (self.queue.is_going(&due.repository) || check_ahead()).then_some(SkipReason::RunGoing)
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

    /// Skips `due` at `now` for `reason`, records the skip in `skips`, and
    /// logs it. The skip is told back with why the store couldn't keep it,
    /// if it couldn't.
    async fn skip(
        due: &DueMaintenance,
        now: Timestamp,
        reason: SkipReason,
        skips: &dyn ScheduleStore,
        events: Option<&dyn EventBus>,
    ) -> (SkippedRun, Option<StoreError>) {
        let skipped = skipped_run(due, now, reason);
        let unrecorded = skips.record_skipped(&skipped).await.err();
        if unrecorded.is_none() {
            announce_topics(events, &[Topic::MaintainedRepositories]).await;
        }
        log_skip(due, reason);
        (skipped, unrecorded)
    }
}

/// `due`, skipped at `now` for `reason`.
fn skipped_run(due: &DueMaintenance, now: Timestamp, reason: SkipReason) -> SkippedRun {
    SkippedRun {
        run: ScheduledRun::Maintenance {
            repository: due.repository.clone(),
            kind: due.kind,
        },
        due: due.due,
        skipped_at: now,
        reason,
    }
}

/// Says in the daemon's log that `due` is no longer scheduled here.
fn log_unscheduled(due: &DueMaintenance) {
    log::info!(
        "the scheduled {} of repository {} is no longer scheduled here; its wait ends",
        due.kind.as_str(),
        due.repository.as_str()
    );
}

/// Says in the daemon's log that `due` waits, held for `reason`.
fn log_wait(due: &DueMaintenance, reason: SkipReason) {
    log::info!(
        "the scheduled {} of repository {} waits: {}",
        due.kind.as_str(),
        due.repository.as_str(),
        reason.code()
    );
}

/// Says in the daemon's log that `due` was skipped for `reason`.
fn log_skip(due: &DueMaintenance, reason: SkipReason) {
    log::info!(
        "the scheduled {} of repository {} was skipped: {}; its next one is due",
        due.kind.as_str(),
        due.repository.as_str(),
        reason.code()
    );
}

/// Whether a person's cancel of a run whose turn came landed as it read the
/// configuration and looked at backups. One that didn't is given up here,
/// before the run's queued row leaves the history: its switch is dropped,
/// so a cancel from now on is refused rather than answered and lost.
fn canceled_by_now<F: Future<Output = ()>>(cancel: &mut Pin<&mut Fuse<F>>) -> bool {
    if cancel.as_mut().now_or_never().is_some() {
        return true;
    }
    cancel.set(Fuse::terminated());
    false
}

/// `due`'s repository's entry in `config`, while it still schedules `due`
/// here: maintained here, with a schedule of `due`'s kind.
fn scheduled_here<'a>(
    config: &'a AgentConfig,
    due: &DueMaintenance,
) -> Option<&'a RepositoryConfig> {
    config.repository(&due.repository).filter(|entry| {
        entry.maintenance == Maintenance::Local && entry.schedules.schedule(due.kind).is_some()
    })
}

/// Gives `job` what `schedules` say now (#1808): a prune's keep-delete, a
/// check's share to read.
fn with_current_values(job: &mut Job, schedules: &MaintenanceSchedules) {
    match job {
        Job::Prune(prune) => {
            if let Some(table) = &schedules.prune {
                prune.keep_delete = table.keep_delete;
            }
        }
        Job::Check(check) => {
            if let Some(table) = &schedules.check {
                check.read = table.read;
            }
        }
        _ => {}
    }
}

/// The scheduled runs that wait, which the daemon's stop records as
/// skipped, cut off (decision 184, point 6): each by its operation, from the
/// moment it comes due ([`RunMaintenance::keep_scheduled`]) until it ends,
/// or until it starts when its turn came at once. A run cut off where it
/// stands stays here, as nothing ends it; [`cut_off`](Self::cut_off)
/// records it.
#[derive(Default)]
pub struct ScheduledWaits {
    /// Each run, and whether it is known to be in the history as queued.
    runs: Mutex<BTreeMap<OperationId, (DueMaintenance, bool)>>,
}

impl ScheduledWaits {
    // Each call inserts or removes one entry whole, so a panic elsewhere
    // can't leave the map half-written.
    fn runs(&self) -> MutexGuard<'_, BTreeMap<OperationId, (DueMaintenance, bool)>> {
        self.runs.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Keeps `due`, the run `op`, as waiting.
    fn wait(&self, op: OperationId, due: &DueMaintenance) {
        self.runs().insert(op, (due.clone(), false));
    }

    /// Marks the run `op` as in the history as queued, waiting for its turn.
    fn queued(&self, op: OperationId) {
        if let Some((_, queued)) = self.runs().get_mut(&op) {
            *queued = true;
        }
    }

    /// Forgets the run `op`: it started, its turn having come at once, or
    /// it ended.
    fn end(&self, op: OperationId) {
        self.runs().remove(&op);
    }

    /// Whether a scheduled check of `repository` waits, or is queued
    /// waiting for its turn: a scheduled prune of it waits for that check
    /// (#1907).
    fn checks(&self, repository: &RepositoryAlias) -> bool {
        self.runs().values().any(|(due, _)| {
            due.kind == ScheduledMaintenance::Check && due.repository == *repository
        })
    }

    /// Records each run still waiting as skipped at `now`, cut off by the
    /// stop, in `skips`, and tells each with why the store couldn't keep
    /// it, if it couldn't. A run still queued in the history leaves it for
    /// the skipped runs, as one its turn skips does, even one the stop cut
    /// off as the queue stored its row, before it knew it was queued. One
    /// known to have been queued that no longer is, as a person canceled
    /// it or it started, is left as it is; one never queued is recorded as
    /// skipped alone. A run `config` no longer schedules here, as its look
    /// or its turn would have found, is recorded as nothing: its queued
    /// row, if it has one, leaves the history with no skip. While `config`
    /// can't be read, every run is taken as still scheduled.
    pub async fn cut_off(
        &self,
        now: Timestamp,
        skips: &dyn ScheduleStore,
        config: &dyn ConfigStore,
    ) -> Vec<(SkippedRun, Option<StoreError>)> {
        let runs = std::mem::take(&mut *self.runs());
        let config = config.load().await.ok();
        let mut cut_off = Vec::with_capacity(runs.len());
        for (op, (due, queued)) in &runs {
            if config
                .as_ref()
                .is_some_and(|config| scheduled_here(config, due).is_none())
            {
                if let Err(error) = skips.skip_queued(*op, None).await {
                    log::warn!(
                        "stopping: the scheduled {} of repository {} is no longer scheduled here, \
                         but its queued operation couldn't be taken out of the history: {error}",
                        due.kind.as_str(),
                        due.repository.as_str()
                    );
                }
                log_unscheduled(due);
                continue;
            }
            let skipped = skipped_run(due, now, SkipReason::Restart);
            match skips.skip_queued(*op, Some(&skipped)).await {
                Ok(true) => {
                    log_skip(due, skipped.reason);
                    cut_off.push((skipped, None));
                }
                Ok(false) if *queued => {}
                Ok(false) => {
                    cut_off.push(
                        RunMaintenance::skip(due, now, SkipReason::Restart, skips, None).await,
                    );
                }
                Err(error) => cut_off.push((skipped, Some(error))),
            }
        }
        cut_off
    }
}

/// A scheduled run's queued row that leaves the history is told to live
/// pages, and one no longer queued isn't.
#[cfg(test)]
#[cfg(feature = "fakes")]
mod leave_tests;

/// What the daemon's log says of a scheduled run that ends with no run,
/// and what a stop finds of a run whose turn came at once, or that was
/// refused before it waited.
#[cfg(test)]
#[cfg(feature = "fakes")]
mod log_tests;
