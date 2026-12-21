//! Telling a plan overdue (§11; decision 252, point 7): `backup.overdue`,
//! once per episode, from the plan turning overdue (decision 243) to its
//! next successful backup. The scheduler looks after each pass has handled
//! a wake and started what was due, so a catch-up queued at a wake, which
//! holds its plan off overdue, sends nothing.
//!
//! Tell, then mark, as decision 215 does for `hub.forked`: the episode is
//! kept as told (`overdue_told`, §9) once every rule that sends the event
//! took it, or none sends it. A rule whose channel didn't take it, or a
//! configuration that couldn't be read, is told again on a later look, 5
//! minutes on and twice as long each time, up to 6 hours, and only the
//! rules that didn't take it are. A mark the store refuses is kept in
//! memory, so the rules aren't told again while the daemon runs, and tried
//! again on the same backoff. A crash between telling and marking tells
//! the episode once more at the next start.
//!
//! A look reads the plans' history, so it is skipped while nothing it reads
//! can have changed: no backup ended, the configuration is the one the last
//! look read, no plan's overdue instant, nor a retry, has come since, and
//! no plan is held off overdue past its instant by a backup that waits or
//! runs. A backup that waits or runs doesn't end an episode, nor what it
//! still owes: only a success does. What it owes is held in memory, so a
//! restart while a channel keeps failing tells every rule again (decision
//! 252, known limits).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, PoisonError};

use domain::execution::overdue::OverdueTurn;
use domain::fleet::PlanCadence;
use domain::notifications::RuleName;
use domain::planning::AgentConfig;
use domain::{PlanId, SignedDuration, Timestamp};

use crate::notifications::{Notify, Report};
use crate::ports::{Clock, ConfigStore, OverdueTold, ScheduleStore, StoreError};
use crate::status::{PlanStanding, ReadStatus, StatusError};

#[cfg(test)]
mod tests;

/// How long a first retry of a telling or a mark waits.
const FIRST_RETRY: SignedDuration = SignedDuration::from_mins(5);

/// The longest a retry waits: each waits twice as long as the one before,
/// up to this.
const LONGEST_RETRY: SignedDuration = SignedDuration::from_hours(6);

/// Tells each plan that turned overdue, once per episode.
pub struct TellOverdue {
    /// How each plan stands, by the one overdue rule (decision 243).
    status: ReadStatus,
    /// The configuration whose plans it looks at.
    config: Arc<dyn ConfigStore>,
    /// Where it keeps which episodes were told.
    schedules: Arc<dyn ScheduleStore>,
    /// What tells the rules that send `backup.overdue`, and says which
    /// didn't take it.
    notify: Arc<Notify>,
    clock: Arc<dyn Clock>,
    /// What it holds between its looks.
    memory: Mutex<Memory>,
}

/// What a look leaves for the next.
#[derive(Default)]
struct Memory {
    /// The last look that read everything, if it was the last look.
    looked: Option<Looked>,
    /// The episodes still to tell or to mark, by plan.
    owed: BTreeMap<PlanId, Owed>,
}

/// A look that read everything it reads: the configuration it read, and
/// when the next look is due for the time alone, if ever.
struct Looked {
    config: AgentConfig,
    next: Option<Timestamp>,
}

/// An episode not kept as told yet: told to some rules, or to all and its
/// mark refused.
struct Owed {
    told: OverdueTold,
    stage: Stage,
    /// The tries that failed so far.
    tries: u32,
    /// When it is tried again.
    due: Timestamp,
}

/// What an owed episode still needs.
enum Stage {
    /// Telling to the rules named, or to every rule that sends it when the
    /// configuration couldn't be read.
    Tell(Option<BTreeSet<RuleName>>),
    /// Every rule took it: keeping that it was told.
    Mark,
}

/// What a look couldn't do, for the daemon's log.
#[derive(Debug)]
pub enum OverdueError {
    /// The plans' standing couldn't be read.
    Status(StatusError),
    /// What was told couldn't be read or kept.
    Store(StoreError),
    /// What telling the rules left to report: a channel that didn't take
    /// it, or a configuration that couldn't be read.
    Told(Report),
}

impl TellOverdue {
    pub fn new(
        status: ReadStatus,
        config: Arc<dyn ConfigStore>,
        schedules: Arc<dyn ScheduleStore>,
        notify: Arc<Notify>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            status,
            config,
            schedules,
            notify,
            clock,
            memory: Mutex::default(),
        }
    }

    /// Looks at every configured plan, as the module says: tells
    /// `backup.overdue` of each that turned overdue with nothing told in
    /// its episode, and keeps that it was once every rule took it; forgets
    /// the episode of each whose last success is another backup than the
    /// one it was told against, or that is no longer configured or
    /// scheduled. `ended` says a backup ended since the last look. Returns
    /// what couldn't be done, for the daemon's log.
    pub async fn look(&self, ended: bool) -> Vec<OverdueError> {
        let now = self.clock.now();
        let config = match self.config.load().await {
            Ok(config) => config,
            Err(error) => {
                self.memory().looked = None;
                return vec![OverdueError::Status(StatusError::Config(Box::new(error)))];
            }
        };
        let mut owed = {
            let mut memory = self.memory();
            let unchanged = memory.looked.take().filter(|looked| {
                !ended && looked.config == config && looked.next.is_none_or(|next| now < next)
            });
            if unchanged.is_some() {
                memory.looked = unchanged;
                return Vec::new();
            }
            std::mem::take(&mut memory.owed)
        };
        let mut look = Look {
            tell: self,
            now,
            errors: Vec::new(),
            again: false,
        };
        let next = look.at(&config, &mut owed).await;
        let mut memory = self.memory();
        memory.owed = owed;
        if !look.again {
            memory.looked = Some(Looked { config, next });
        }
        look.errors
    }

    fn memory(&self) -> std::sync::MutexGuard<'_, Memory> {
        self.memory.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// One look, as it goes.
struct Look<'a> {
    tell: &'a TellOverdue,
    now: Timestamp,
    errors: Vec<OverdueError>,
    /// Whether the next pass looks again, whatever changed: something
    /// couldn't be read or forgotten.
    again: bool,
}

impl Look<'_> {
    /// Looks at the plans of `config`, with `owed` the episodes still to
    /// tell or mark. Returns when the next look is due for the time alone:
    /// the earliest instant a plan turns overdue, or an owed episode is
    /// tried again.
    async fn at(
        &mut self,
        config: &AgentConfig,
        owed: &mut BTreeMap<PlanId, Owed>,
    ) -> Option<Timestamp> {
        let tell = self.tell;
        let mut told: BTreeMap<PlanId, OverdueTold> = match tell.schedules.overdue_told().await {
            Ok(told) => told
                .into_iter()
                .map(|told| (told.plan.clone(), told))
                .collect(),
            Err(error) => return self.failed(OverdueError::Store(error)),
        };
        let standings = match tell.status.standings(config, self.now).await {
            Ok(standings) => standings,
            Err(error) => return self.failed(OverdueError::Status(error)),
        };
        // A plan without a schedule is never overdue: an episode told
        // before its schedule was removed is over, as below.
        let scheduled: Vec<&PlanStanding> = standings
            .iter()
            .filter(|standing| matches!(standing.cadence, PlanCadence::Scheduled { .. }))
            .collect();
        owed.retain(|plan, _| scheduled.iter().any(|standing| standing.plan == *plan));
        let mut next = None;
        for standing in &scheduled {
            self.plan(standing, told.remove(&standing.plan), owed).await;
            // A plan held off by a backup that waits or runs, its instant
            // passed, is looked at again at the next pass: that backup can
            // end with no end the scheduler hears of, as a parked run the
            // configuration no longer runs does.
            if let PlanCadence::Scheduled {
                overdue_at: Some(at),
            } = standing.cadence
                && !standing.overdue
            {
                next = earliest(next, at.max(self.now));
            }
        }
        // What is left was told of a plan no longer configured or
        // scheduled.
        for plan in told.into_keys() {
            self.forget(&plan).await;
        }
        owed.values()
            .fold(next, |next, owed| earliest(next, owed.due))
    }

    /// Acts on `standing`'s episode, `stored` as the store keeps it.
    async fn plan(
        &mut self,
        standing: &PlanStanding,
        stored: Option<OverdueTold>,
        owed: &mut BTreeMap<PlanId, Owed>,
    ) {
        let plan = &standing.plan;
        let last = standing
            .last_success
            .as_ref()
            .map(|success| success.operation.id);
        // An episode told to some rules, or to all and its mark refused, is
        // told: a backup that waits or runs, holding the plan off overdue,
        // doesn't end it; only a success does.
        let episode = owed
            .get(plan)
            .map(|owed| owed.told.against)
            .or(stored.as_ref().map(|told| told.against));
        let overdue = overdue_since(standing);
        match OverdueTurn::of(episode, overdue, last) {
            OverdueTurn::Tell(at) => {
                owed.remove(plan);
                let told = OverdueTold {
                    plan: plan.clone(),
                    at,
                    against: last,
                };
                self.tell(told, None, 0, owed).await;
            }
            OverdueTurn::End => {
                owed.remove(plan);
                if stored.is_some() {
                    self.forget(plan).await;
                }
            }
            OverdueTurn::Nothing => {
                let Some(left) = owed.remove(plan) else {
                    return;
                };
                if self.now < left.due {
                    owed.insert(plan.clone(), left);
                    return;
                }
                match (left.stage, overdue) {
                    (Stage::Mark, _) => self.mark(left.told, left.tries, owed).await,
                    // Overdue: only the rules not told yet are, the
                    // instant the episode was first told.
                    (Stage::Tell(rules), Some(_)) => {
                        self.tell(left.told, rules, left.tries, owed).await;
                    }
                    // Held off by a backup that waits or runs: the rules not
                    // told yet are once it is overdue again.
                    (stage, None) => {
                        owed.insert(plan.clone(), Owed { stage, ..left });
                    }
                }
            }
        }
    }

    /// Tells `told` to `rules`, every rule that sends it if `None`, after
    /// `tries` that failed before; keeps it as told once every rule took it,
    /// or owes it to the rules that didn't.
    async fn tell(
        &mut self,
        told: OverdueTold,
        rules: Option<BTreeSet<RuleName>>,
        tries: u32,
        owed: &mut BTreeMap<PlanId, Owed>,
    ) {
        let (untold, reports) = self
            .tell
            .notify
            .tell_overdue(&told.plan, told.at, rules.as_ref())
            .await;
        self.errors
            .extend(reports.into_iter().map(OverdueError::Told));
        match untold {
            Some(untold) if untold.is_empty() => self.mark(told, 0, owed).await,
            untold => {
                let plan = told.plan.clone();
                let stage = Stage::Tell(untold.or(rules));
                owed.insert(plan, self.later(told, stage, tries));
            }
        }
    }

    /// Keeps `told` as its plan's told episode; a refusal is reported, and
    /// the mark tried again later, after `tries` that failed before.
    async fn mark(&mut self, told: OverdueTold, tries: u32, owed: &mut BTreeMap<PlanId, Owed>) {
        if let Err(error) = self.tell.schedules.keep_overdue_told(&told).await {
            self.errors.push(OverdueError::Store(error));
            owed.insert(told.plan.clone(), self.later(told, Stage::Mark, tries));
        }
    }

    /// Forgets `plan`'s told episode; a refusal is reported, and the next
    /// pass looks again.
    async fn forget(&mut self, plan: &PlanId) {
        if let Err(error) = self.tell.schedules.forget_overdue_told(plan).await {
            self.errors.push(OverdueError::Store(error));
            self.again = true;
        }
    }

    /// `told`, owed `stage`, tried again after its backoff, `tries` having
    /// failed before this one.
    fn later(&self, told: OverdueTold, stage: Stage, tries: u32) -> Owed {
        Owed {
            told,
            stage,
            tries: tries.saturating_add(1),
            due: self.now.saturating_add(backoff(tries)).unwrap_or(self.now),
        }
    }

    /// Reports `error`, which kept the look from reading what it needs, and
    /// looks again at the next pass.
    fn failed(&mut self, error: OverdueError) -> Option<Timestamp> {
        self.errors.push(error);
        self.again = true;
        None
    }
}

/// How long the retry after `tries` failed tries waits: 5 minutes,
/// doubling, up to 6 hours.
fn backoff(tries: u32) -> SignedDuration {
    FIRST_RETRY
        .checked_mul(1_i32 << tries.min(7))
        .map_or(LONGEST_RETRY, |wait| wait.min(LONGEST_RETRY))
}

/// The earlier of `next` and `at`.
fn earliest(next: Option<Timestamp>, at: Timestamp) -> Option<Timestamp> {
    Some(next.map_or(at, |next| next.min(at)))
}

/// Since when `standing`'s plan is overdue, if it is now.
fn overdue_since(standing: &PlanStanding) -> Option<Timestamp> {
    match standing.cadence {
        PlanCadence::Scheduled {
            overdue_at: Some(at),
        } if standing.overdue => Some(at),
        _ => None,
    }
}
