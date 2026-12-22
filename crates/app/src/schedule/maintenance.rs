//! A repository's maintenance on its own schedule (decision 184, #974): the
//! scheduler that runs plans also plans each repository's scheduled check
//! and prune, keyed by the repository's alias and the run's kind, by the
//! same `NextRun` rules, and keeps each planned run in the `ScheduleStore`, so a
//! run missed while the agent was off is made up once when it is back. A
//! schedule is planned only where the repository is maintained here; on
//! any other entry it is passed over, and the log says so once.

use std::collections::{BTreeMap, BTreeSet};

use api::Topic;
use domain::execution::next_run::NextRun;
use domain::execution::skipped::{ScheduledRun, SkipReason, SkippedRun};
use domain::planning::{AgentConfig, Maintenance, NoNextRun, Schedule, ScheduledMaintenance};
use domain::{RepositoryAlias, SignedDuration, Timestamp};

use super::{ScheduleReport, Scheduler, same_runs};
use crate::conditions::{PowerCheck, check_power};
use crate::maintenance::DueMaintenance;
use crate::ports::PlannedMaintenance;

/// A repository's scheduled run of one kind.
pub(super) type MaintenanceKey = (RepositoryAlias, ScheduledMaintenance);

/// A repository's maintenance schedule, as the loop holds it.
#[derive(Clone, Debug)]
struct HeldMaintenance {
    schedule: Schedule,
    /// `None` once the schedule has no run after its last one.
    next: Option<NextRun>,
    /// A catch-up the agent decided on as it woke: it waits for the network.
    after_wake: bool,
}

/// What the loop holds of the repositories' maintenance schedules between
/// its turns.
#[derive(Default)]
pub(super) struct MaintenancePlans {
    planned: BTreeMap<MaintenanceKey, HeldMaintenance>,
    /// The planned runs kept from before the start, until the configuration
    /// has been read: each is resumed for its schedule, and dropped for one
    /// that is no longer planned here.
    kept: Option<BTreeMap<MaintenanceKey, Timestamp>>,
    /// The schedules passed over, as the log said: each is said once, and
    /// again only after it was planned here, or gone, in between.
    passed_over: BTreeSet<MaintenanceKey>,
}

impl MaintenancePlans {
    /// When the first planned maintenance run is due.
    pub(super) fn next_at(&self) -> impl Iterator<Item = Timestamp> + '_ {
        self.planned
            .values()
            .filter_map(|held| held.next.as_ref().map(|next| next.at))
    }

    /// Whether a catch-up decided on after a wake is due at `now`: it waits
    /// for the network first.
    pub(super) fn due_after_wake(&self, now: Timestamp) -> bool {
        self.planned
            .values()
            .any(|held| held.after_wake && held.next.as_ref().is_some_and(|next| next.at <= now))
    }
}

/// Each maintenance schedule of `config`'s repositories: those maintained
/// here, with their schedules, and those passed over.
fn maintenance_schedules(
    config: &AgentConfig,
) -> (BTreeMap<MaintenanceKey, Schedule>, BTreeSet<MaintenanceKey>) {
    let mut here = BTreeMap::new();
    let mut passed = BTreeSet::new();
    for (alias, repository) in config.repositories() {
        for kind in [ScheduledMaintenance::Check, ScheduledMaintenance::Prune] {
            let Some(schedule) = repository.schedules.schedule(kind) else {
                continue;
            };
            let key = (alias.clone(), kind);
            if repository.maintenance == Maintenance::Local {
                here.insert(key, schedule.clone());
            } else {
                passed.insert(key);
            }
        }
    }
    (here, passed)
}

impl Scheduler {
    /// The maintenance runs kept from before the start.
    pub(super) async fn kept_maintenance(&self) -> BTreeMap<MaintenanceKey, Timestamp> {
        match self.schedules.planned_maintenance().await {
            Ok(runs) => runs
                .into_iter()
                .map(|run| ((run.repository, run.kind), run.at))
                .collect(),
            Err(error) => {
                self.runs.report(ScheduleReport::Store(error));
                BTreeMap::new()
            }
        }
    }

    /// Starts `plans` from the runs kept before the start; the first
    /// [`refresh_maintenance`](Self::refresh_maintenance) resumes them.
    pub(super) async fn maintenance_plans(&self) -> MaintenancePlans {
        MaintenancePlans {
            kept: Some(self.kept_maintenance().await),
            ..MaintenancePlans::default()
        }
    }

    /// Brings the maintenance schedules in line with `config`, read at
    /// `now`, as [`refresh`](Self::refresh) does the plans': one first found
    /// is planned from its kept run on start, else from now; one whose runs
    /// changed is planned again from now; one gone, or no longer maintained
    /// here, is forgotten. One passed over is said once.
    pub(super) async fn refresh_maintenance(
        &self,
        config: &AgentConfig,
        plans: &mut MaintenancePlans,
        now: Timestamp,
    ) {
        let (here, passed) = maintenance_schedules(config);
        let mut kept = plans.kept.take().unwrap_or_default();
        for (key, schedule) in &here {
            // The run the store keeps for the schedule now, which the
            // status reads until the new one is kept.
            let (before, next) = match plans.planned.get_mut(key) {
                Some(held) if same_runs(&held.schedule, schedule, &self.zone) => {
                    held.schedule = schedule.clone();
                    continue;
                }
                Some(held) => (
                    held.next.as_ref().map(|next| next.at),
                    NextRun::after(schedule, self.zone_of(schedule), now, self.random.draw()),
                ),
                None => match kept.remove(key) {
                    Some(at) => (
                        Some(at),
                        NextRun::resume(
                            schedule,
                            self.zone_of(schedule),
                            at,
                            now,
                            self.random.draw(),
                        ),
                    ),
                    None => (
                        None,
                        NextRun::after(schedule, self.zone_of(schedule), now, self.random.draw()),
                    ),
                },
            };
            let next = self.keep_maintenance(key, before, next).await;
            plans.planned.insert(
                key.clone(),
                HeldMaintenance {
                    schedule: schedule.clone(),
                    next,
                    after_wake: false,
                },
            );
        }
        let gone: Vec<MaintenanceKey> = plans
            .planned
            .keys()
            .filter(|key| !here.contains_key(*key))
            .cloned()
            .collect();
        let mut unplanned = false;
        for key in gone.iter().chain(kept.keys()) {
            plans.planned.remove(key);
            unplanned |= self.unplan_maintenance(key).await;
        }
        if unplanned {
            self.hint(Topic::MaintainedRepositories).await;
        }
        plans.passed_over.retain(|key| passed.contains(key));
        for key in passed {
            if plans.passed_over.insert(key.clone()) {
                let (repository, kind) = key;
                self.runs
                    .report(ScheduleReport::MaintenancePassedOver { repository, kind });
            }
        }
    }

    /// After a wake: what becomes of each planned maintenance run is
    /// `NextRun::resume`'s answer, as for the plans' runs.
    pub(super) async fn resume_maintenance(&self, plans: &mut MaintenancePlans) {
        let now = self.clock.now();
        for (key, held) in &mut plans.planned {
            let Some(next) = held.next.clone() else {
                continue;
            };
            let resumed = NextRun::resume(
                &held.schedule,
                self.zone_of(&held.schedule),
                next.at,
                now,
                self.random.draw(),
            );
            held.after_wake = resumed
                .as_ref()
                .is_ok_and(|run| run.trigger == domain::execution::Trigger::CatchUp);
            held.next = self.keep_maintenance(key, Some(next.at), resumed).await;
        }
    }

    /// Starts every maintenance run that is due, in the order of the
    /// repositories' aliases, a repository's check before its prune, which
    /// waits for a check it finds waiting (#1907; [`MaintenanceKey`]'s
    /// order), after its schedule's power condition, in the
    /// maintenance queue, and plans each schedule's following run from the
    /// time it came to start it, before it does, so a held run waits no
    /// later than that following run. A catch-up after a wake has
    /// waited for the network already, with the plans' catch-ups.
    pub(super) async fn start_due_maintenance(&self, plans: &mut MaintenancePlans) {
        let now = self.clock.now();
        let due: Vec<MaintenanceKey> = plans
            .planned
            .iter()
            .filter(|(_, held)| held.next.as_ref().is_some_and(|next| next.at <= now))
            .map(|(key, _)| key.clone())
            .collect();
        for key in &due {
            let Some(held) = plans.planned.get_mut(key) else {
                continue;
            };
            let Some(next) = held.next.clone() else {
                continue;
            };
            held.after_wake = false;
            let (repository, kind) = key;
            // Planned before the run starts, as a held run waits no later
            // than its next occurrence (decision 184, point 5).
            let following = NextRun::after(
                &held.schedule,
                self.zone_of(&held.schedule),
                self.clock.now(),
                self.random.draw(),
            );
            let due = DueMaintenance {
                repository: repository.clone(),
                kind: *kind,
                trigger: next.trigger.clone(),
                due: next.at,
                until: following.as_ref().ok().map(|following| following.at),
            };
            match check_power(&held.schedule, self.power.as_ref()).await {
                PowerCheck::Met => {
                    self.runs.start_scheduled_maintenance(due).await;
                }
                PowerCheck::Unknown(error) => {
                    self.runs.report(ScheduleReport::MaintenancePowerUnknown {
                        repository: repository.clone(),
                        kind: *kind,
                        error,
                    });
                    self.runs.start_scheduled_maintenance(due).await;
                }
                PowerCheck::Unmet(unmet) => {
                    self.record_skipped(&due).await;
                    self.runs.report(ScheduleReport::MaintenanceSkipped {
                        repository: repository.clone(),
                        kind: *kind,
                        unmet,
                    });
                }
            }
            held.next = self.keep_maintenance(key, Some(next.at), following).await;
            // After each run, as the plans' starts do (decision 196).
            self.pulse.passed();
        }
    }

    /// How long the loop sleeps: `within`, or less when a planned
    /// maintenance run is due sooner.
    pub(super) fn until_next_maintenance(
        &self,
        plans: &MaintenancePlans,
        within: SignedDuration,
    ) -> SignedDuration {
        let now = self.clock.now();
        plans
            .next_at()
            .map(|at| now.duration_until(at))
            .fold(within, SignedDuration::min)
            .max(SignedDuration::ZERO)
    }

    /// Keeps `next` as the planned run of `key` and returns it; a schedule
    /// with no run left is reported and forgotten. When the store took it
    /// and it moved from `before`, the run the store kept for `key`, the
    /// maintained repositories' status changed, and a hint says so
    /// (decision 251, rule 4).
    async fn keep_maintenance(
        &self,
        key: &MaintenanceKey,
        before: Option<Timestamp>,
        next: Result<NextRun, NoNextRun>,
    ) -> Option<NextRun> {
        let (repository, kind) = key;
        let kept = match &next {
            Ok(next) => match self
                .schedules
                .plan_maintenance(&PlannedMaintenance {
                    repository: repository.clone(),
                    kind: *kind,
                    at: next.at,
                })
                .await
            {
                Ok(()) => true,
                Err(error) => {
                    self.runs.report(ScheduleReport::Store(error));
                    false
                }
            },
            Err(NoNextRun) => {
                self.runs.report(ScheduleReport::MaintenanceNoNextRun {
                    repository: repository.clone(),
                    kind: *kind,
                });
                self.unplan_maintenance(key).await
            }
        };
        if kept && next.as_ref().ok().map(|next| next.at) != before {
            self.hint(Topic::MaintainedRepositories).await;
        }
        next.ok()
    }

    /// Records `due` as skipped now, as the machine runs on battery and its
    /// schedule asks for AC power (decision 184, point 6): the one
    /// condition a power check holds a run to.
    async fn record_skipped(&self, due: &DueMaintenance) {
        let skipped = SkippedRun {
            run: ScheduledRun::Maintenance {
                repository: due.repository.clone(),
                kind: due.kind,
            },
            due: due.due,
            skipped_at: self.clock.now(),
            reason: SkipReason::OnBattery,
        };
        if let Err(error) = self.schedules.record_skipped(&skipped).await {
            self.runs.report(ScheduleReport::Store(error));
        } else {
            self.hint(Topic::MaintainedRepositories).await;
        }
    }

    /// Forgets the planned run of `key`; whether the store did.
    async fn unplan_maintenance(&self, (repository, kind): &MaintenanceKey) -> bool {
        match self.schedules.unplan_maintenance(repository, *kind).await {
            Ok(()) => true,
            Err(error) => {
                self.runs.report(ScheduleReport::Store(error));
                false
            }
        }
    }
}

#[cfg(test)]
mod tests;
