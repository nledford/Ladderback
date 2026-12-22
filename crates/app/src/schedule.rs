//! The scheduler (technical design §5): the loop in `serve` that runs each
//! scheduled plan at its next run, made up for once when the agent comes
//! back, after the plan's conditions. It is driven by the `Clock` port, and
//! keeps each plan's planned run through the `ScheduleStore` port, so a run
//! that passed while the agent was off or asleep is found when it is back.
//!
//! When a plan runs is the domain's `NextRun` (decision 60); whether it may
//! run is `crate::conditions`. What this loop adds is the order (decision
//! 73): it samples the clocks for a wake before it starts any run that is
//! due, so a run missed while the machine slept is decided by `NextRun`'s
//! rules for a missed run whichever of its timers fires first.
//!
//! It also retries a failed backup (§5, decision 76): each run says how it
//! ended through the [`RunEnds`], and when a backup of a plan with a retry
//! policy failed, `RetrySchedule` decides when it runs again. A retry not
//! started yet is kept in the `ScheduleStore`, so it outlives a restart.

use std::collections::BTreeMap;
use std::pin::pin;
use std::sync::{Arc, Mutex, PoisonError};

use api::{Topic, UiEvent};
use async_trait::async_trait;
use domain::execution::OperationKind;
use domain::execution::Trigger;
use domain::execution::conditions::UnmetCondition;
use domain::execution::next_run::NextRun;
use domain::execution::overdue::OverdueCount;
use domain::execution::queue::Overlapping;
use domain::execution::retry::{NoRetry, RetrySchedule, RetryScheduled};
use domain::execution::wake::WAKE_CHECK_EVERY;
use domain::planning::{
    AgentConfig, Cadence, LocationRule, NoNextRun, Overlap, RetryPolicy, Schedule, ScheduleZone,
    ScheduledMaintenance,
};
use domain::{OperationId, PlanId, RepositoryAlias, SignedDuration, TimeZone, Timestamp};
use futures::StreamExt;
use futures::channel::mpsc;
use futures::future::{Either, select};

use crate::announce::announce_topics;
use crate::conditions::{
    LinkReading, NetworkWait, PowerCheck, WakeWatch, check_location_rules, check_power,
    wait_for_network,
};
use crate::maintenance::DueMaintenance;
use crate::notifications::Report;
use crate::overdue::{OverdueError, TellOverdue};
use crate::ports::{
    Clock, ConfigError, ConfigStore, EventBus, Network, NetworkLink, OperationStore, PendingRetry,
    PlannedRun, PlatformError, PowerSupply, Random, ScheduleStore, StoreError,
};
use crate::pulse::Pulse;
use crate::queue::{MaintenanceQueue, Place, RunQueue};
use crate::recovery::QueuedEnd;
use crate::retry::{RunEnd, RunEnds, RunOutcome};
use crate::secrets::UnlockWait;
use crate::status::{StatusError, last_success};

mod maintenance;

use maintenance::MaintenancePlans;

/// What starts the runs the scheduler and the queue decide on: the
/// composition root's backups of a plan, each on a task of its own. Not a
/// port: it is the use cases the root wires. Which runs may start when is
/// the [`RunQueue`]'s (the overlap policy and the concurrency limit, §5).
#[async_trait]
pub trait PlanRuns: Send + Sync {
    /// Starts a backup of `plan`, started by `trigger`, as a new operation,
    /// and returns once the operation log has it queued. It runs once
    /// `place`'s turn comes, and holds the place until it ends — unless it
    /// parks waiting for its keyring to be unlocked, when it gives the
    /// place up and takes another once the keyring is (#1221). `unlock` is
    /// the plan's next due run: one whose repository password is in a
    /// locked keyring waits for the keyring to be unlocked in a task of its
    /// own, never past it (#1221); `None`, it is refused at once. A run
    /// refused for a setting of its repository that can't be resolved (a
    /// secret missing or unreadable, §10.2) drops its place and is recorded
    /// as a failed backup that never started, with the refusal as its reason
    /// (§5), whose end the scheduler hears as any failed run's. Any other
    /// run that can't start (the configuration can't be read) is the
    /// implementation's to say in the daemon's log, and drops its place.
    async fn start(
        &self,
        plan: &PlanId,
        trigger: Trigger,
        place: Place,
        unlock: Option<UnlockWait>,
    );

    /// Runs `operation`, a backup the log holds as queued from before the
    /// daemon started, under its own ID, and returns once it is on its way.
    /// `unlock` is the plan's next due run, as the planner kept it: a
    /// queued run nobody waited on whose repository password is in a locked
    /// keyring waits for the keyring to be unlocked in a task of its own —
    /// its operation shows as queued while it waits — never past that run,
    /// and is refused at once at it, or with no bound (#1221).
    async fn resume(&self, operation: domain::execution::Operation, unlock: Option<UnlockWait>);

    /// Starts the scheduled maintenance run `due` as a new operation in the
    /// maintenance queue, on a task of its own, and returns at once
    /// (decision 184). It is held to what a run a person starts is held to
    /// (I7, the lease, the configuration's write lock); a run refused for
    /// any of them stores nothing, and is the implementation's to say in
    /// the daemon's log, naming the repository and the reason. One held by
    /// backups or by another run of the repository waits, no later than
    /// `due.until`, and is recorded as skipped then (decision 184, points
    /// 5 and 6).
    async fn start_scheduled_maintenance(&self, due: DueMaintenance);

    /// Says what the scheduler did that no operation records.
    fn report(&self, report: ScheduleReport);
}

/// What the scheduler did that no operation records, for the daemon's log.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ScheduleReport {
    /// A plan's run didn't start: a condition it sets wasn't met.
    Skipped { plan: PlanId, unmet: UnmetCondition },
    /// A plan's run didn't start: its last run is still going, running or
    /// waiting for its turn, and its overlap policy skips it (§5).
    Overlapped {
        plan: PlanId,
        overlapping: Overlapping,
    },
    /// A plan's run started, though the platform couldn't say what powers
    /// the machine.
    PowerUnknown { plan: PlanId, error: PlatformError },
    /// The catch-up runs after a wake waited for the network, and how that
    /// ended.
    NetworkWaited(NetworkWait),
    /// A plan's schedule has no run after now: it isn't run again.
    NoNextRun { plan: PlanId },
    /// The planned runs couldn't be read or kept, or a queued operation
    /// couldn't be ended; the scheduler goes on with what it holds.
    Store(StoreError),
    /// The configuration couldn't be read; the scheduler goes on with the
    /// plans it last read.
    Config(ConfigError),
    /// An operation queued before the start can't run again, and ended as
    /// failed because the daemon stopped (decision 73).
    QueuedEnded {
        operation: OperationId,
        kind: OperationKind,
        why: QueuedEnd,
    },
    /// A plan's backup failed, and the plan retries it as `retry` says.
    Retrying { plan: PlanId, retry: RetryScheduled },
    /// A plan's retries ended without a success: the failed backup isn't
    /// retried, or a retry planned didn't run, and why.
    RetriesEnded { plan: PlanId, why: NoRetry },
    /// A repository's maintenance schedule isn't planned here: the
    /// repository isn't maintained here (decision 184). Said once.
    MaintenancePassedOver {
        repository: RepositoryAlias,
        kind: ScheduledMaintenance,
    },
    /// A repository's scheduled maintenance run didn't start: its
    /// schedule's power condition wasn't met.
    MaintenanceSkipped {
        repository: RepositoryAlias,
        kind: ScheduledMaintenance,
        unmet: UnmetCondition,
    },
    /// A repository's scheduled maintenance run started, though the
    /// platform couldn't say what powers the machine.
    MaintenancePowerUnknown {
        repository: RepositoryAlias,
        kind: ScheduledMaintenance,
        error: PlatformError,
    },
    /// A repository's maintenance schedule has no run after now: it isn't
    /// run again.
    MaintenanceNoNextRun {
        repository: RepositoryAlias,
        kind: ScheduledMaintenance,
    },
    /// Telling a plan overdue left this to report: a channel that didn't
    /// take `backup.overdue`, which is told again later, or a configuration
    /// that couldn't be read for it (decision 252, point 7).
    Overdue(Report),
}

/// Tells the scheduler that the configuration changed, so it reads it again
/// now rather than at its next wake check (scheduling-and-config §5): a plan
/// created or changed on the Plans page shows its next run at once. Told
/// again before the scheduler has heard it, it is still one change, read
/// once.
pub struct ConfigChanged(Mutex<mpsc::Sender<()>>);

impl ConfigChanged {
    pub fn tell(&self) {
        // Full when a change is told and not yet heard, which this one joins;
        // gone only once the scheduler is, and nobody is left to plan.
        let _ = self
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .try_send(());
    }

    /// Another teller of the same changes, for another writer of the
    /// configuration: the scheduler hears either.
    pub fn another(&self) -> Self {
        Self(Mutex::new(
            self.0
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone(),
        ))
    }
}

/// The changes told, which the scheduler hears.
pub struct ConfigChanges(Mutex<mpsc::Receiver<()>>);

impl ConfigChanges {
    /// Waits for a change told; `None` once its teller is gone.
    pub(crate) async fn next(&self) -> Option<()> {
        futures::future::poll_fn(|context| {
            self.0
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .poll_next_unpin(context)
        })
        .await
    }
}

/// A teller of configuration changes, and the changes the scheduler hears.
pub fn config_changes() -> (ConfigChanged, ConfigChanges) {
    // Room for one change: the sender's own place in the channel.
    let (sender, receiver) = mpsc::channel(0);
    (
        ConfigChanged(Mutex::new(sender)),
        ConfigChanges(Mutex::new(receiver)),
    )
}

/// The loop that runs scheduled plans (§5). It owns nothing but its ports;
/// the composition root spawns [`run`](Self::run) once the daemon serves and
/// drops it when the daemon stops.
pub struct Scheduler {
    pub clock: Arc<dyn Clock>,
    pub random: Arc<dyn Random>,
    pub schedules: Arc<dyn ScheduleStore>,
    pub config: Arc<dyn ConfigStore>,
    pub power: Arc<dyn PowerSupply>,
    pub network: Arc<dyn Network>,
    /// The machine's network link, which the rules of a plan's locations
    /// are evaluated against, read once for the plans due together.
    pub link: Arc<dyn NetworkLink>,
    pub runs: Arc<dyn PlanRuns>,
    /// The agent's one queue of backups, which the routes share.
    pub queue: Arc<RunQueue>,
    /// The agent's one queue of maintenance runs, which the routes share:
    /// it takes `maintenance-concurrency` from each configuration read, as
    /// the backup queue takes `concurrency` (decision 75, points 2 and 8).
    pub maintenance: Arc<MaintenanceQueue>,
    /// The machine's time zone, which a cron schedule that names none is
    /// read in.
    pub zone: TimeZone,
    /// How each backup ended, as its run says it: the scheduler retries a
    /// failed one (§5).
    pub ends: RunEnds,
    /// Where the scheduler announces a retry it plans (`backup.retrying`).
    pub events: Arc<dyn EventBus>,
    /// The configuration changes the daemon makes, each of which wakes the
    /// scheduler to read the configuration again.
    pub changes: ConfigChanges,
    /// The pulse the loop marks at each pass, which the sync with a hub
    /// reads (§16, decision 196).
    pub pulse: Arc<Pulse>,
    /// What tells a plan overdue, once per episode, at each pass after the
    /// due runs started (decision 252, point 7); none tells nothing.
    pub overdue: Option<Arc<TellOverdue>>,
    /// The operation log, whose last success of a plan says whether the plan
    /// was overdue when an edit moved its runs (decision 243, point 2).
    pub operations: Arc<dyn OperationStore>,
}

/// A scheduled plan, as the loop holds it.
#[derive(Clone, Debug)]
struct Planned {
    schedule: Schedule,
    /// What the plan does with a run that comes due while its last one is
    /// still going.
    overlap: Overlap,
    /// The rule of each location of the plan's repository, in order: a run
    /// is skipped when every one is known not to hold (decision 80).
    rules: Vec<Option<LocationRule>>,
    /// `None` once the schedule has no run after its last one.
    next: Option<NextRun>,
    /// A catch-up the agent decided on as it woke: it waits for the network.
    after_wake: bool,
    /// The edits that moved the plan's runs and that the store hasn't taken
    /// yet, oldest first: each pass tries them again (#2472).
    edits: Vec<Edit>,
}

/// An edit of a plan's schedule that moved its runs, as the loop read it.
#[derive(Clone, Debug)]
struct Edit {
    /// The schedule the plan had until then.
    held: Schedule,
    at: Timestamp,
}

/// A plan's retry, as the loop holds it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Retrying {
    /// Planned and not started yet: the store keeps it until it starts.
    Pending(RetryScheduled),
    /// Started, in a place of the queue: how its run ends decides what
    /// follows.
    Started(RetryScheduled),
    /// Started, and its series ended since by another run of the plan that
    /// succeeded or was canceled: its run's end plans nothing more.
    Stopped,
}

/// What the loop holds between its turns.
#[derive(Default)]
struct Plans {
    planned: BTreeMap<PlanId, Planned>,
    /// The planned runs kept from before the start, until the configuration
    /// has been read: each is resumed for its plan, and dropped for a plan
    /// that is no longer scheduled.
    kept: Option<BTreeMap<PlanId, Timestamp>>,
    /// The retry policy of each plan that has one, scheduled or not.
    policies: BTreeMap<PlanId, RetryPolicy>,
    /// Each plan's retry, pending, started or stopped.
    retries: BTreeMap<PlanId, Retrying>,
    /// The repositories' maintenance schedules (decision 184).
    maintenance: MaintenancePlans,
}

impl Scheduler {
    /// Runs scheduled plans until the future is dropped. On start it asks
    /// `NextRun` what becomes of each planned run kept from before, and
    /// takes up each retry kept pending; then, at least every
    /// [`WAKE_CHECK_EVERY`], whenever a run or a retry is due, whenever a
    /// backup ends and whenever a configuration change is told, it reads
    /// the configuration again, checks for a wake, hears how the backups
    /// ended, and starts the runs and retries that are due.
    pub async fn run(&self) {
        let mut watch = WakeWatch::new(Arc::clone(&self.clock));
        let mut plans = Plans {
            kept: Some(self.kept_runs().await),
            retries: self.kept_retries().await,
            maintenance: self.maintenance_plans().await,
            ..Plans::default()
        };
        self.refresh(&mut plans).await;
        let mut heard = None;
        loop {
            let mut ended = false;
            // In the order the runs ended: the one that woke the loop first.
            for end in heard
                .take()
                .into_iter()
                .chain(std::iter::from_fn(|| self.ends.try_next()))
            {
                self.ended(&mut plans, end).await;
                ended = true;
            }
            self.wait_after_wake(&plans).await;
            let due = self.start_due(&mut plans.planned).await;
            self.give_way(&mut plans.retries, &due).await;
            self.start_retries(&mut plans.retries).await;
            self.start_due_maintenance(&mut plans.maintenance).await;
            // After a wake's catch-ups were queued, which hold their plans
            // off overdue: a plan made up for as it woke isn't told.
            self.tell_overdue(ended).await;
            let until = self.until_next(&plans.planned, &plans.retries);
            // Each pass ends here, before its wait: what reads the pulse
            // sees a loop that hung in any of its steps (decision 196).
            self.pulse.passed();
            heard = self
                .sleep(self.until_next_maintenance(&plans.maintenance, until))
                .await;
            self.refresh(&mut plans).await;
            // Before anything due starts: a run missed while the machine
            // slept is `NextRun::resume`'s to decide, not a run on time.
            if watch.check().is_some() {
                self.resume_all(&mut plans.planned).await;
                self.resume_maintenance(&mut plans.maintenance).await;
            }
        }
    }

    /// Tells each plan that turned overdue, once per episode, and reports
    /// what couldn't be read, kept or told. `ended` says a backup ended
    /// since the last pass.
    async fn tell_overdue(&self, ended: bool) {
        let Some(overdue) = &self.overdue else {
            return;
        };
        for error in overdue.look(ended).await {
            self.runs.report(overdue_report(error));
        }
    }

    /// Sleeps for `duration`, until a backup ends, which it returns, or
    /// until a configuration change is told. Once every run's sender is
    /// gone, and the teller of changes, only the sleep ends it.
    async fn sleep(&self, duration: SignedDuration) -> Option<RunEnd> {
        let ended = async {
            match self.ends.next().await {
                Some(end) => end,
                None => std::future::pending().await,
            }
        };
        let changed = async {
            if self.changes.next().await.is_none() {
                std::future::pending::<()>().await;
            }
        };
        let (clock, changed) = (pin!(self.clock.sleep(duration)), pin!(changed));
        let slept = select(clock, changed);
        match select(pin!(slept), pin!(ended)).await {
            Either::Left(_) => None,
            Either::Right((end, _)) => Some(end),
        }
    }

    async fn kept_runs(&self) -> BTreeMap<PlanId, Timestamp> {
        match self.schedules.planned_runs().await {
            Ok(runs) => runs.into_iter().map(|run| (run.plan, run.at)).collect(),
            Err(error) => {
                self.runs.report(ScheduleReport::Store(error));
                BTreeMap::new()
            }
        }
    }

    /// The retries kept pending from before the start, each as it was
    /// planned.
    async fn kept_retries(&self) -> BTreeMap<PlanId, Retrying> {
        match self.schedules.pending_retries().await {
            Ok(retries) => retries
                .into_iter()
                .map(|pending| (pending.plan, Retrying::Pending(pending.retry)))
                .collect(),
            Err(error) => {
                self.runs.report(ScheduleReport::Store(error));
                BTreeMap::new()
            }
        }
    }

    /// Reads the configuration and brings the plans in line with it: a plan
    /// first found is planned (from its kept run on start, else from now), a
    /// plan whose cadence, time zone or jitter changed is planned again from
    /// now, and a plan no longer scheduled is forgotten. A plan that no
    /// longer retries a failed backup drops its pending retry and stops one
    /// already going, and one whose attempts went down drops a pending retry
    /// past them: its series ran out. The backup queue runs as many backups
    /// at once as it says from then on, and the maintenance queue as many
    /// maintenance runs, the runs already waiting included. A configuration
    /// that can't be read changes nothing.
    async fn refresh(&self, plans: &mut Plans) {
        let config = match self.config.load().await {
            Ok(config) => config,
            Err(error) => {
                self.runs.report(ScheduleReport::Config(error));
                return;
            }
        };
        let now = self.clock.now();
        self.queue.set_limit(config.agent().concurrency);
        self.maintenance
            .set_limit(config.agent().maintenance_concurrency);
        let scheduled = scheduled(&config);
        let mut kept = plans.kept.take().unwrap_or_default();
        for (plan, (schedule, overlap, rules)) in &scheduled {
            if let Some(held) = plans.planned.get_mut(plan) {
                // Its conditions, overlap policy and locations' rules may
                // have changed, whether or not its runs have.
                held.overlap = *overlap;
                held.rules.clone_from(rules);
                let old = std::mem::replace(&mut held.schedule, schedule.clone());
                if !same_runs(&old, schedule, &self.zone) {
                    let before = held.next.as_ref().map(|next| next.at);
                    held.next = match NextRun::after(
                        schedule,
                        self.zone_of(schedule),
                        now,
                        self.random.draw(),
                    ) {
                        Ok(next) => Some(next),
                        none => self.keep(plan, before, none).await,
                    };
                    held.after_wake = false;
                    held.edits.push(Edit { held: old, at: now });
                }
                self.keep_edits(plan, held).await;
                continue;
            }
            // The run the store keeps for the plan now, which the status
            // reads until the new one is kept. An edit made while the agent
            // was stopped isn't seen as one (decision 243, known limits).
            let (before, next) = match kept.remove(plan) {
                Some(at) => {
                    self.tell_missed(plan, schedule, at, now).await;
                    (
                        Some(at),
                        NextRun::resume(
                            schedule,
                            self.zone_of(schedule),
                            at,
                            now,
                            self.random.draw(),
                        ),
                    )
                }
                None => (
                    None,
                    NextRun::after(schedule, self.zone_of(schedule), now, self.random.draw()),
                ),
            };
            let next = self.keep(plan, before, next).await;
            plans.planned.insert(
                plan.clone(),
                Planned {
                    schedule: schedule.clone(),
                    overlap: *overlap,
                    rules: rules.clone(),
                    next,
                    after_wake: false,
                    edits: Vec::new(),
                },
            );
        }
        let gone: Vec<PlanId> = plans
            .planned
            .keys()
            .filter(|plan| !scheduled.contains_key(*plan))
            .cloned()
            .collect();
        let mut unplanned = false;
        for plan in gone.iter().chain(kept.keys()) {
            plans.planned.remove(plan);
            match self.schedules.unplan(plan).await {
                Ok(()) => unplanned = true,
                Err(error) => self.runs.report(ScheduleReport::Store(error)),
            }
        }
        if unplanned {
            self.hint(Topic::Plans).await;
        }
        self.refresh_maintenance(&config, &mut plans.maintenance, now)
            .await;
        plans.policies = config
            .plans()
            .iter()
            .filter_map(|plan| Some((plan.id.clone(), plan.retry.clone()?)))
            .collect();
        let unretried: Vec<PlanId> = plans
            .retries
            .keys()
            .filter(|plan| !plans.policies.contains_key(*plan))
            .cloned()
            .collect();
        // A pending retry is dropped; one already going is stopped, so its
        // end plans nothing more even when `retry` is set again before it.
        for plan in unretried {
            if let Some(Retrying::Pending(_)) = plans.retries.get(&plan) {
                plans.retries.remove(&plan);
                self.drop_retry(&plan).await;
            } else {
                plans.retries.insert(plan, Retrying::Stopped);
            }
        }
        let spent: Vec<PlanId> = plans
            .retries
            .iter()
            .filter(
                |(plan, retrying)| match (retrying, plans.policies.get(*plan)) {
                    (Retrying::Pending(retry), Some(policy)) => RetrySchedule::spent(policy, retry),
                    _ => false,
                },
            )
            .map(|(plan, _)| plan.clone())
            .collect();
        for plan in spent {
            plans.retries.remove(&plan);
            self.drop_retry(&plan).await;
            self.runs.report(ScheduleReport::RetriesEnded {
                plan,
                why: NoRetry::Exhausted,
            });
        }
    }

    /// After a wake: what becomes of each planned run is `NextRun::resume`'s
    /// answer, a catch-up it decides on waits for the network, and one it
    /// doesn't make up for is announced missed (#415).
    async fn resume_all(&self, planned: &mut BTreeMap<PlanId, Planned>) {
        let now = self.clock.now();
        for (plan, held) in planned.iter_mut() {
            let Some(next) = held.next.clone() else {
                continue;
            };
            self.tell_missed(plan, &held.schedule, next.at, now).await;
            let resumed = NextRun::resume(
                &held.schedule,
                self.zone_of(&held.schedule),
                next.at,
                now,
                self.random.draw(),
            );
            held.after_wake = resumed
                .as_ref()
                .is_ok_and(|run| run.trigger == Trigger::CatchUp);
            held.next = self.keep(plan, Some(next.at), resumed).await;
        }
    }

    /// Announces `backup.missed` for `plan`'s run planned for `planned`,
    /// found passed at `now` as the agent starts or wakes, when `schedule`
    /// doesn't make up for it (#415). The retries of a series that ended at
    /// it announce nothing more, so it is told once.
    async fn tell_missed(
        &self,
        plan: &PlanId,
        schedule: &Schedule,
        planned: Timestamp,
        now: Timestamp,
    ) {
        if NextRun::missed(schedule, planned, now) {
            self.events
                .publish(UiEvent::BackupMissed {
                    plan: plan.as_str().to_owned(),
                    at: planned.to_string(),
                })
                .await;
        }
    }

    /// After a wake, the catch-up runs due now, the plans' and the
    /// maintenance schedules' alike, wait for the network first, once for
    /// all of them.
    async fn wait_after_wake(&self, plans: &Plans) {
        let now = self.clock.now();
        let plan_waits = plans
            .planned
            .values()
            .any(|held| held.after_wake && held.next.as_ref().is_some_and(|next| next.at <= now));
        if plan_waits || plans.maintenance.due_after_wake(now) {
            let waited = wait_for_network(self.clock.as_ref(), self.network.as_ref()).await;
            self.runs.report(ScheduleReport::NetworkWaited(waited));
        }
    }

    /// Starts every run that is due, in the order of the plans' IDs, each
    /// after the plan's conditions and as its overlap policy says, in a place
    /// of the queue, and plans each plan's following run from the time its
    /// run started (or was skipped). Returns the plans whose run came due,
    /// started or not.
    async fn start_due(&self, planned: &mut BTreeMap<PlanId, Planned>) -> Vec<PlanId> {
        let now = self.clock.now();
        let due: Vec<PlanId> = planned
            .iter()
            .filter(|(_, held)| held.next.as_ref().is_some_and(|next| next.at <= now))
            .map(|(plan, _)| plan.clone())
            .collect();
        // One reading of the network link for every plan due now, so their
        // rules all see one network.
        let mut reading = LinkReading::new(Arc::clone(&self.link));
        for plan in &due {
            let Some(held) = planned.get_mut(plan) else {
                continue;
            };
            let Some(next) = held.next.clone() else {
                continue;
            };
            held.after_wake = false;
            let power = match check_power(&held.schedule, self.power.as_ref()).await {
                PowerCheck::Met => Ok(None),
                PowerCheck::Unknown(error) => Ok(Some(error)),
                PowerCheck::Unmet(unmet) => Err(unmet),
            };
            let checked = match power {
                Ok(unknown) => check_location_rules(&held.rules, &mut reading)
                    .await
                    .map(|()| unknown),
                Err(unmet) => Err(unmet),
            };
            let started = self.clock.now();
            let following = NextRun::after(
                &held.schedule,
                self.zone_of(&held.schedule),
                started,
                self.random.draw(),
            );
            match checked {
                Ok(unknown) => {
                    // The following run is planned before this one starts,
                    // so the run can be told it: one that waits for its
                    // keyring to be unlocked never waits past it (#1221).
                    let unlock = following
                        .as_ref()
                        .ok()
                        .map(|next| UnlockWait::new(Arc::clone(&self.clock), next.at));
                    self.start(plan, held, next.trigger, unknown, unlock).await;
                }
                Err(unmet) => self.runs.report(ScheduleReport::Skipped {
                    plan: plan.clone(),
                    unmet,
                }),
            }
            // A start that outlasted the following run — one that waited
            // for the keyring service at startup — plans it again from now,
            // as it was planned before runs were told their bound, so it
            // isn't due the moment it is kept.
            let now = self.clock.now();
            let following = match following {
                Ok(next) if next.at <= now => NextRun::after(
                    &held.schedule,
                    self.zone_of(&held.schedule),
                    now,
                    self.random.draw(),
                ),
                other => other,
            };
            held.next = self.keep(plan, Some(next.at), following).await;
            // After each plan, as a plan's start resolves its secrets: a long
            // pass that keeps starting plans stays fresh (decision 196).
            self.pulse.passed();
        }
        due
    }

    /// The retries pending for the plans in `due`, whose scheduled run came
    /// due, are dropped: the series stops at that run (§5).
    async fn give_way(&self, retries: &mut BTreeMap<PlanId, Retrying>, due: &[PlanId]) {
        for plan in due {
            if let Some(Retrying::Pending(_)) = retries.get(plan) {
                retries.remove(plan);
                self.drop_retry(plan).await;
                self.runs.report(ScheduleReport::RetriesEnded {
                    plan: plan.clone(),
                    why: NoRetry::NextRun,
                });
            }
        }
    }

    /// Starts every pending retry that is due, in the order of the plans'
    /// IDs, in a place of the queue, where it waits its turn under the
    /// concurrency limit. A retry whose series' end has come is dropped, and
    /// so is one whose plan has a run going, running or waiting, whatever
    /// its overlap policy: that run takes the retry's place. The store
    /// forgets a retry that starts once its run is recorded, so a stop
    /// before then leaves it pending.
    async fn start_retries(&self, retries: &mut BTreeMap<PlanId, Retrying>) {
        let now = self.clock.now();
        let due: Vec<(PlanId, RetryScheduled)> = retries
            .iter()
            .filter_map(|(plan, retrying)| match retrying {
                Retrying::Pending(retry) if retry.at <= now => Some((plan.clone(), *retry)),
                Retrying::Pending(_) | Retrying::Started(_) | Retrying::Stopped => None,
            })
            .collect();
        for (plan, retry) in due {
            let place = if RetrySchedule::superseded(&retry, now) {
                Err(NoRetry::NextRun)
            } else {
                self.queue
                    .due(&plan, Overlap::Skip)
                    .map_err(|_| NoRetry::RunGoing)
            };
            match place {
                Ok(place) => {
                    retries.insert(plan.clone(), Retrying::Started(retry));
                    // A retry's next try is planned once this one ends, so
                    // there is no bound to wait within: it is refused at
                    // once, and its retry comes (#1221).
                    self.runs.start(&plan, Trigger::Retry, place, None).await;
                    self.drop_retry(&plan).await;
                }
                Err(why) => {
                    retries.remove(&plan);
                    self.drop_retry(&plan).await;
                    self.runs.report(ScheduleReport::RetriesEnded { plan, why });
                }
            }
        }
    }

    /// What follows a backup of `end.plan` that ended (§5). A success or a
    /// cancel ends the plan's retries; one of another run while the plan's
    /// retry is going stops that retry, whose end then plans nothing more.
    /// A failure of a run the schedule started is retried when the plan has
    /// a retry policy and no run of it is going: the next retry of the
    /// series after its own retry, else the first of a new series. A
    /// failure of a run a person or another program asked for leaves the
    /// plan's retries as they were.
    async fn ended(&self, plans: &mut Plans, end: RunEnd) {
        let failed = end.outcome == RunOutcome::Failed;
        if failed && !RetrySchedule::retried(&end.trigger) {
            return;
        }
        let series = match plans.retries.remove(&end.plan) {
            Some(Retrying::Started(retry)) if end.trigger == Trigger::Retry => Some(retry),
            Some(Retrying::Stopped) if end.trigger == Trigger::Retry => return,
            Some(Retrying::Started(_) | Retrying::Stopped) if !failed => {
                plans.retries.insert(end.plan, Retrying::Stopped);
                return;
            }
            Some(Retrying::Pending(_)) => {
                self.drop_retry(&end.plan).await;
                None
            }
            Some(Retrying::Started(_) | Retrying::Stopped) | None => None,
        };
        if !failed {
            return;
        }
        let Some(policy) = plans.policies.get(&end.plan) else {
            return;
        };
        let now = self.clock.now();
        let planned = if self.queue.is_going(&end.plan) {
            Err(NoRetry::RunGoing)
        } else if let Some(failed) = series {
            RetrySchedule::after(policy, &failed, now)
        } else {
            let next_run = plans
                .planned
                .get(&end.plan)
                .and_then(|held| held.next.as_ref())
                .map(|next| next.at);
            RetrySchedule::first(policy, now, next_run)
        };
        let retry = match planned {
            Ok(retry) => retry,
            Err(why) => {
                self.runs.report(ScheduleReport::RetriesEnded {
                    plan: end.plan,
                    why,
                });
                return;
            }
        };
        let attempts = policy.attempts();
        if let Err(error) = self
            .schedules
            .keep_retry(&PendingRetry {
                plan: end.plan.clone(),
                retry,
            })
            .await
        {
            self.runs.report(ScheduleReport::Store(error));
        }
        plans
            .retries
            .insert(end.plan.clone(), Retrying::Pending(retry));
        self.events
            .publish(UiEvent::BackupRetrying {
                operation: end.operation.as_uuid().hyphenated().to_string(),
                plan: end.plan.as_str().to_owned(),
                attempt: retry.attempt,
                attempts,
                at: retry.at.to_string(),
            })
            .await;
        self.runs.report(ScheduleReport::Retrying {
            plan: end.plan,
            retry,
        });
    }

    /// Forgets `plan`'s pending retry in the store.
    async fn drop_retry(&self, plan: &PlanId) {
        if let Err(error) = self.schedules.drop_retry(plan).await {
            self.runs.report(ScheduleReport::Store(error));
        }
    }

    /// Starts `plan`'s due run in a place of the queue, or says why its
    /// overlap policy skips it: its last run is still going (§5). A run that
    /// starts though the power source is `unknown` says so first; a skipped
    /// one says only why it was skipped.
    async fn start(
        &self,
        plan: &PlanId,
        held: &Planned,
        trigger: Trigger,
        unknown: Option<PlatformError>,
        unlock: Option<UnlockWait>,
    ) {
        match self.queue.due(plan, held.overlap) {
            Ok(place) => {
                if let Some(error) = unknown {
                    self.runs.report(ScheduleReport::PowerUnknown {
                        plan: plan.clone(),
                        error,
                    });
                }
                self.runs.start(plan, trigger, place, unlock).await;
            }
            Err(overlapping) => self.runs.report(ScheduleReport::Overlapped {
                plan: plan.clone(),
                overlapping,
            }),
        }
    }

    /// Keeps the next run of `plan` as its edits left it, with what they
    /// make its overdue instant count from (decision 243, point 2), and says
    /// so with a hint, though the run may not have moved: its status did
    /// (decision 251, rule 4). What the store refuses is reported, and tried
    /// again at the next pass.
    async fn keep_edits(&self, plan: &PlanId, held: &mut Planned) {
        let (Some(next), Some((first, later))) = (&held.next, held.edits.split_first()) else {
            return;
        };
        let judged = self.judge_edits(plan, first, later).await;
        let run = |since| PlannedRun {
            plan: plan.clone(),
            at: next.at,
            since,
        };
        let kept = match &judged {
            Ok(since) => self.schedules.replan_run(&run(*since)).await,
            // The next run waits for nothing: it is what a start resumes.
            Err(_) => self.schedules.plan_run(&run(first.at)).await,
        };
        if kept.is_ok() {
            self.hint(Topic::Plans).await;
        }
        match judged.and(kept) {
            Ok(()) => held.edits.clear(),
            Err(error) => self.runs.report(ScheduleReport::Store(error)),
        }
    }

    /// When `plan` counts as scheduled since, after the edits `first` and
    /// `later`, each judged by the schedule it replaced, at the instant it
    /// was read.
    async fn judge_edits(
        &self,
        plan: &PlanId,
        first: &Edit,
        later: &[Edit],
    ) -> Result<Timestamp, StoreError> {
        let count = OverdueCount {
            succeeded: last_success(self.operations.as_ref(), plan).await?,
            scheduled: self
                .schedules
                .planned_runs()
                .await?
                .iter()
                .find(|run| run.plan == *plan)
                .map(|run| run.since),
        };
        let edited =
            |count: OverdueCount, edit: &Edit| count.edited(&edit.held, &self.zone, edit.at);
        Ok(later.iter().fold(edited(count, first), |scheduled, edit| {
            let scheduled = Some(scheduled);
            edited(OverdueCount { scheduled, ..count }, edit)
        }))
    }

    /// Keeps `next` as `plan`'s planned run and returns it; a schedule with
    /// no run left is reported and forgotten. When the store took it and it
    /// moved from `before`, the run the store kept for the plan, the plans'
    /// status changed, and a hint says so (decision 251, rule 4).
    async fn keep(
        &self,
        plan: &PlanId,
        before: Option<Timestamp>,
        next: Result<NextRun, NoNextRun>,
    ) -> Option<NextRun> {
        let kept = match &next {
            Ok(next) => {
                self.schedules
                    .plan_run(&PlannedRun {
                        plan: plan.clone(),
                        at: next.at,
                        since: self.clock.now(),
                    })
                    .await
            }
            Err(NoNextRun) => {
                self.runs
                    .report(ScheduleReport::NoNextRun { plan: plan.clone() });
                self.schedules.unplan(plan).await
            }
        };
        match kept {
            Ok(()) => {
                if next.as_ref().ok().map(|next| next.at) != before {
                    self.hint(Topic::Plans).await;
                }
            }
            Err(error) => self.runs.report(ScheduleReport::Store(error)),
        }
        next.ok()
    }

    /// Tells the daemon's clients that `topic` of its status changed, once
    /// the store has the change (decision 251).
    async fn hint(&self, topic: Topic) {
        announce_topics(Some(self.events.as_ref()), &[topic]).await;
    }

    /// How long the loop sleeps: until the first planned run or pending
    /// retry, and at most [`WAKE_CHECK_EVERY`], so that it samples the
    /// clocks that often.
    fn until_next(
        &self,
        planned: &BTreeMap<PlanId, Planned>,
        retries: &BTreeMap<PlanId, Retrying>,
    ) -> SignedDuration {
        let now = self.clock.now();
        let runs = planned
            .values()
            .filter_map(|held| held.next.as_ref())
            .map(|next| next.at);
        let pending = retries.values().filter_map(|retrying| match retrying {
            Retrying::Pending(retry) => Some(retry.at),
            Retrying::Started(_) | Retrying::Stopped => None,
        });
        runs.chain(pending)
            .map(|at| now.duration_until(at))
            .fold(WAKE_CHECK_EVERY, SignedDuration::min)
            .max(SignedDuration::ZERO)
    }

    /// The zone `schedule` is read in: the one it names, else the machine's.
    fn zone_of<'a>(&'a self, schedule: &'a Schedule) -> &'a TimeZone {
        zone_of(schedule, &self.zone)
    }
}

/// The plans of `config` that have a schedule, each with its overlap policy
/// and the rule of each location of its repository.
fn scheduled(
    config: &AgentConfig,
) -> BTreeMap<PlanId, (Schedule, Overlap, Vec<Option<LocationRule>>)> {
    config
        .plans()
        .iter()
        .filter_map(|plan| {
            let rules = config
                .repository(&plan.repository)
                .map_or_default(|repository| {
                    repository
                        .location_rules()
                        .into_iter()
                        .map(Option::<&LocationRule>::cloned)
                        .collect()
                });
            Some((
                plan.id.clone(),
                (plan.schedule.clone()?, plan.overlap, rules),
            ))
        })
        .collect()
}

/// The zone a cron schedule is read in (§5): the one `schedule` names, else
/// `machine`, the machine's local zone.
fn zone_of<'a>(schedule: &'a Schedule, machine: &'a TimeZone) -> &'a TimeZone {
    schedule.zone().map_or(machine, ScheduleZone::zone)
}

/// Whether two schedules put runs at the same times on a machine in the zone
/// `machine`: the same cadence and jitter, none being a jitter of no time,
/// and, for a cron expression, the same zone it is read in. Two expressions
/// are compared as written, so `@daily` and `0 0 * * *` differ (decision
/// 243, known limits). Catch-up and the AC power condition don't move a
/// planned run.
fn same_runs(held: &Schedule, read: &Schedule, machine: &TimeZone) -> bool {
    held.cadence() == read.cadence()
        && held.jitter().unwrap_or_default() == read.jitter().unwrap_or_default()
        && (matches!(read.cadence(), Cadence::Every(_))
            || same_zone(zone_of(held, machine), zone_of(read, machine)))
}

/// Whether two zones are one: by name, as [`ScheduleZone`]s are, when both
/// have one.
fn same_zone(held: &TimeZone, read: &TimeZone) -> bool {
    match (held.iana_name(), read.iana_name()) {
        (Some(held), Some(read)) => held == read,
        _ => held == read,
    }
}

/// What a look for plans overdue couldn't do, as the daemon's log says it.
fn overdue_report(error: OverdueError) -> ScheduleReport {
    match error {
        OverdueError::Status(StatusError::Config(error)) => ScheduleReport::Config(*error),
        OverdueError::Status(StatusError::Store(error)) | OverdueError::Store(error) => {
            ScheduleReport::Store(error)
        }
        OverdueError::Told(report) => ScheduleReport::Overdue(report),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::{Arc, Mutex, PoisonError};

    use api::Topic;
    use async_trait::async_trait;
    use domain::execution::next_run::NextRun;
    use domain::execution::queue::Overlapping;
    use domain::execution::retry::RetryScheduled;
    use domain::execution::wake::WAKE_CHECK_EVERY;
    use domain::execution::{Operation, Trigger};
    use domain::planning::{
        AgentConfig, AgentSettings, Concurrency, CronExpression, Hooks, Interval, Overlap, Plan,
        RepositoryConfig, RepositorySettings, RetryPolicy, Schedule, ScheduleZone, Source,
    };
    use domain::secrets::{FileRead, SecretRef};
    use domain::{OperationId, PlanId, RepositoryAlias, SignedDuration, TimeZone, Timestamp};

    use futures::FutureExt;

    use super::{
        PlanRuns, Planned, Plans, Retrying, ScheduleReport, Scheduler, UnlockWait, overdue_report,
        same_runs, zone_of,
    };
    use crate::fakes::{
        FakeClock, FakeNetwork, FakePower, InMemoryConfigStore, InMemoryOperationStore,
        InMemoryScheduleStore, SeededRandom,
    };
    use crate::ports::{Clock as _, PendingRetry, PlatformError, ScheduleStore as _, StoreError};
    use crate::pulse::Pulse;
    use crate::queue::{MaintenanceQueue, Place, RunQueue};
    use crate::retry::{RunEnd, RunOutcome};

    /// The runs the scheduler starts, in order, each holding its place as a
    /// run that never ends, and what it said.
    #[derive(Default)]
    struct Started {
        runs: Mutex<Vec<(PlanId, Trigger)>>,
        unlocks: Mutex<Vec<Option<Timestamp>>>,
        places: Mutex<Vec<Place>>,
        reports: Mutex<Vec<ScheduleReport>>,
    }

    impl Started {
        fn runs(&self) -> Vec<(PlanId, Trigger)> {
            self.runs
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone()
        }

        fn unlocks(&self) -> Vec<Option<Timestamp>> {
            self.unlocks
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone()
        }
        fn reports(&self) -> Vec<ScheduleReport> {
            self.reports
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone()
        }
    }

    #[async_trait]
    impl PlanRuns for Started {
        async fn start(
            &self,
            plan: &PlanId,
            trigger: Trigger,
            place: Place,
            unlock: Option<UnlockWait>,
        ) {
            self.runs
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push((plan.clone(), trigger));
            self.unlocks
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(unlock.as_ref().map(UnlockWait::until));
            self.places
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(place);
        }

        async fn resume(&self, _: Operation, _: Option<UnlockWait>) {}

        async fn start_scheduled_maintenance(&self, _: crate::maintenance::DueMaintenance) {}

        fn report(&self, report: ScheduleReport) {
            self.reports
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(report);
        }
    }

    fn at(text: &str) -> Timestamp {
        text.parse().unwrap()
    }

    fn home() -> PlanId {
        PlanId::parse("home").unwrap()
    }

    fn scheduler(now: &str, runs: Arc<Started>) -> Scheduler {
        let clock = Arc::new(FakeClock::new(at(now)));
        Scheduler {
            clock: clock.clone(),
            random: Arc::new(SeededRandom::new(7)),
            schedules: Arc::new(InMemoryScheduleStore::new()),
            config: Arc::new(InMemoryConfigStore::new()),
            power: Arc::new(FakePower::new()),
            network: Arc::new(FakeNetwork::new()),
            link: Arc::new(crate::fakes::FakeNetworkLink::new()),
            runs,
            queue: Arc::new(RunQueue::new()),
            maintenance: Arc::new(MaintenanceQueue::new()),
            zone: TimeZone::UTC,
            ends: crate::retry::run_ends().1,
            events: Arc::new(crate::fakes::InMemoryEventBus::new()),
            changes: super::config_changes().1,
            pulse: Arc::new(Pulse::new(clock)),
            overdue: None,
            operations: Arc::new(InMemoryOperationStore::new()),
        }
    }

    /// The loop marks its pulse at each pass, so it stays fresh while the
    /// loop passes at least every [`WAKE_CHECK_EVERY`] (decision 196).
    #[tokio::test]
    async fn the_loop_marks_its_pulse_at_each_pass() {
        let clock = Arc::new(FakeClock::new(at("2026-06-10T02:40:00Z")));
        let scheduler = Scheduler {
            clock: clock.clone(),
            pulse: Arc::new(Pulse::new(clock.clone())),
            ..scheduler("2026-06-10T02:40:00Z", Arc::new(Started::default()))
        };
        let pulse = Arc::clone(&scheduler.pulse);
        assert!(pulse.stale(), "the loop hasn't passed yet");
        let mut serving = std::pin::pin!(scheduler.run());
        assert!(futures::poll!(serving.as_mut()).is_pending());
        assert!(!pulse.stale(), "the first pass marks it");
        for _ in 0..40 {
            clock.advance(WAKE_CHECK_EVERY);
            assert!(futures::poll!(serving.as_mut()).is_pending());
        }
        assert!(!pulse.stale(), "20 minutes on, each pass marked it");
    }

    /// The plan `home`, scheduled daily at 03:00, with its next run at `next`.
    fn home_planned_for(next: &str) -> BTreeMap<PlanId, Planned> {
        home_planned_with(next, Overlap::Skip)
    }

    /// The same, with `overlap` as its overlap policy.
    fn home_planned_with(next: &str, overlap: Overlap) -> BTreeMap<PlanId, Planned> {
        BTreeMap::from([(
            home(),
            Planned {
                schedule: daily(),
                overlap,
                rules: Vec::new(),
                next: Some(NextRun {
                    at: at(next),
                    trigger: Trigger::Schedule,
                }),
                after_wake: false,
                edits: Vec::new(),
            },
        )])
    }

    fn one() -> Concurrency {
        Concurrency::default()
    }

    // These three would otherwise be asserted only by the scheduler
    // scenarios, where a loop that never sleeps spins inside one poll: a
    // mutant there hangs the acceptance run instead of failing it.

    #[tokio::test]
    async fn a_run_planned_for_now_starts_now_and_plans_the_one_after() {
        let runs = Arc::new(Started::default());
        let scheduler = scheduler("2026-06-10T03:00:00Z", runs.clone());
        let mut planned = home_planned_for("2026-06-10T03:00:00Z");
        scheduler.start_due(&mut planned).await;
        assert_eq!(runs.runs(), vec![(home(), Trigger::Schedule)]);
        assert_eq!(
            planned[&home()].next.as_ref().map(|next| next.at),
            Some(at("2026-06-11T03:00:00Z"))
        );
    }

    #[tokio::test]
    async fn a_run_the_schedule_starts_is_told_its_plan_s_next_run() {
        let runs = Arc::new(Started::default());
        let scheduler = scheduler("2026-06-10T03:00:00Z", runs.clone());
        let mut planned = home_planned_for("2026-06-10T03:00:00Z");
        scheduler.start_due(&mut planned).await;
        // A run that waits for its keyring to be unlocked never waits past
        // the plan's following run (#1221).
        assert_eq!(runs.unlocks(), vec![Some(at("2026-06-11T03:00:00Z"))]);
    }

    /// A start that takes `.1` on the clock, as one waiting for the
    /// keyring service at startup does.
    struct SlowStart(Arc<FakeClock>, SignedDuration);

    #[async_trait]
    impl PlanRuns for SlowStart {
        async fn start(&self, _: &PlanId, _: Trigger, _: Place, _: Option<UnlockWait>) {
            self.0.advance(self.1);
        }

        async fn resume(&self, _: Operation, _: Option<UnlockWait>) {}

        async fn start_scheduled_maintenance(&self, _: crate::maintenance::DueMaintenance) {}

        fn report(&self, _: ScheduleReport) {}
    }

    #[tokio::test]
    async fn a_start_that_outlasts_the_following_run_plans_it_from_when_it_ended() {
        let clock = Arc::new(FakeClock::new(at("2026-06-10T03:00:00Z")));
        let mut scheduler = scheduler("2026-06-10T03:00:00Z", Arc::new(Started::default()));
        scheduler.clock = clock.clone();
        scheduler.runs = Arc::new(SlowStart(clock, SignedDuration::from_hours(24)));
        let mut planned = home_planned_for("2026-06-10T03:00:00Z");
        scheduler.start_due(&mut planned).await;
        // The following run, due at 03:00 the next day, came due as the
        // run started: it isn't kept due at once (#1221).
        assert_eq!(
            planned[&home()].next.as_ref().map(|next| next.at),
            Some(at("2026-06-12T03:00:00Z"))
        );
    }

    #[tokio::test]
    async fn a_start_that_ends_before_the_following_run_keeps_it_as_planned() {
        // A run due at 02:59:30 whose start takes a minute ends at 03:00:30,
        // before the following run, 03:00 and its share of the jitter (a
        // quarter of the hour): that run stays as planned, not planned
        // again from 03:00:30.
        let clock = Arc::new(FakeClock::new(at("2026-06-10T02:59:30Z")));
        let mut scheduler = scheduler("2026-06-10T02:59:30Z", Arc::new(Started::default()));
        scheduler.clock = clock.clone();
        scheduler.random = Arc::new(SeededRandom::new(1 << 62));
        scheduler.runs = Arc::new(SlowStart(clock, SignedDuration::from_mins(1)));
        let mut planned = home_planned_for("2026-06-10T02:59:30Z");
        if let Some(held) = planned.get_mut(&home()) {
            held.schedule = daily().with_jitter(SignedDuration::from_hours(1)).unwrap();
        }
        scheduler.start_due(&mut planned).await;
        assert_eq!(
            planned[&home()].next.as_ref().map(|next| next.at),
            Some(at("2026-06-10T03:15:00Z"))
        );
    }

    /// Plans whose starts each take [`Marking::TAKES`] on the clock, as one
    /// whose `command` secrets wait out a locked password manager does, and
    /// whether the scheduler's pulse was stale as each began.
    pub(crate) struct Marking {
        pub(crate) clock: Arc<FakeClock>,
        pub(crate) pulse: Arc<Pulse>,
        stale: Mutex<Vec<bool>>,
    }

    impl Marking {
        /// 4 minutes: three such starts outlast the pulse's grace.
        pub(crate) const TAKES: SignedDuration = SignedDuration::from_mins(4);

        /// On `clock`, with a pulse that just passed.
        pub(crate) fn new(clock: Arc<FakeClock>) -> Self {
            let pulse = Arc::new(Pulse::new(clock.clone()));
            pulse.passed();
            Self {
                clock,
                pulse,
                stale: Mutex::new(Vec::new()),
            }
        }

        /// Whether the pulse was stale as each start began, in order.
        pub(crate) fn stale(&self) -> Vec<bool> {
            self.stale
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone()
        }

        fn slow(&self) {
            self.stale
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(self.pulse.stale());
            self.clock.advance(Self::TAKES);
        }
    }

    #[async_trait]
    impl PlanRuns for Marking {
        async fn start(&self, _: &PlanId, _: Trigger, _: Place, _: Option<UnlockWait>) {
            self.slow();
        }

        async fn resume(&self, _: Operation, _: Option<UnlockWait>) {
            self.slow();
        }

        async fn start_scheduled_maintenance(&self, _: crate::maintenance::DueMaintenance) {
            self.slow();
        }

        fn report(&self, _: ScheduleReport) {}
    }

    /// A pass whose plans each take minutes to start marks the pulse after
    /// each, so it never goes stale while the pass keeps starting plans
    /// (decision 196).
    #[tokio::test]
    async fn a_pass_of_several_slow_plans_keeps_its_pulse_fresh() {
        let clock = Arc::new(FakeClock::new(at("2026-06-10T03:00:00Z")));
        let marking = Arc::new(Marking::new(clock.clone()));
        let mut scheduler = scheduler("2026-06-10T03:00:00Z", Arc::new(Started::default()));
        scheduler.clock = clock;
        scheduler.pulse = Arc::clone(&marking.pulse);
        scheduler.runs = marking.clone();
        let held = home_planned_for("2026-06-10T03:00:00Z")
            .remove(&home())
            .unwrap();
        let mut planned: BTreeMap<PlanId, Planned> = ["home", "photos", "work"]
            .into_iter()
            .map(|plan| (PlanId::parse(plan).unwrap(), held.clone()))
            .collect();
        scheduler.start_due(&mut planned).await;
        assert_eq!(marking.stale(), vec![false, false, false]);
        assert!(
            !marking.pulse.stale(),
            "12 minutes on, the last plan marked it"
        );
    }

    #[tokio::test]
    async fn a_run_a_second_away_waits() {
        let runs = Arc::new(Started::default());
        let scheduler = scheduler("2026-06-10T02:59:59Z", runs.clone());
        let mut planned = home_planned_for("2026-06-10T03:00:00Z");
        scheduler.start_due(&mut planned).await;
        assert_eq!(runs.runs(), vec![]);
        assert_eq!(
            planned[&home()].next.as_ref().map(|next| next.at),
            Some(at("2026-06-10T03:00:00Z"))
        );
    }

    /// `home` runs at 03:00 and is still going (its place is held) when a
    /// run of it comes due again; what became of the run, and of the plan's
    /// next run.
    async fn due_again_while_running(overlap: Overlap) -> (Arc<Started>, Option<Timestamp>) {
        let runs = Arc::new(Started::default());
        let scheduler = scheduler("2026-06-10T03:00:00Z", runs.clone());
        let mut planned = home_planned_with("2026-06-10T03:00:00Z", overlap);
        scheduler.start_due(&mut planned).await;
        if let Some(held) = planned.get_mut(&home()) {
            held.next = Some(NextRun {
                at: at("2026-06-10T03:00:00Z"),
                trigger: Trigger::Schedule,
            });
        }
        scheduler.start_due(&mut planned).await;
        let next = planned[&home()].next.as_ref().map(|next| next.at);
        (runs, next)
    }

    #[tokio::test]
    async fn a_run_due_while_the_plan_s_last_one_runs_is_skipped_and_said_so() {
        let (runs, next) = due_again_while_running(Overlap::Skip).await;
        assert_eq!(runs.runs(), vec![(home(), Trigger::Schedule)]);
        assert_eq!(
            runs.reports(),
            vec![ScheduleReport::Overlapped {
                plan: home(),
                overlapping: Overlapping::Running
            }]
        );
        // The run after it is planned as for a run that started.
        assert_eq!(next, Some(at("2026-06-11T03:00:00Z")));
    }

    #[tokio::test]
    async fn a_plan_that_queues_starts_its_run_due_while_its_last_one_runs() {
        let (runs, next) = due_again_while_running(Overlap::Queue).await;
        assert_eq!(
            runs.runs(),
            vec![(home(), Trigger::Schedule), (home(), Trigger::Schedule)]
        );
        assert_eq!(runs.reports(), vec![]);
        assert_eq!(next, Some(at("2026-06-11T03:00:00Z")));
    }

    /// A run that would start though the power source is unknown, but that
    /// its overlap policy skips, is said as skipped only, never as starting.
    #[tokio::test]
    async fn a_run_skipped_for_overlap_on_unknown_power_says_only_the_skip() {
        let runs = Arc::new(Started::default());
        let mut scheduler = scheduler("2026-06-10T03:00:00Z", runs.clone());
        let power = Arc::new(FakePower::new());
        power.set(Err(PlatformError::TimedOut {
            from: "demo power".to_owned(),
        }));
        scheduler.power = power;
        let mut planned = home_planned_for("2026-06-10T03:00:00Z");
        let place = scheduler
            .queue
            .due(&home(), Overlap::Skip)
            .expect("an idle plan takes a place");
        if let Some(held) = planned.get_mut(&home()) {
            held.schedule = daily().with_on_ac_power(true);
        }
        scheduler.start_due(&mut planned).await;
        assert_eq!(runs.runs(), vec![]);
        assert_eq!(
            runs.reports(),
            vec![ScheduleReport::Overlapped {
                plan: home(),
                overlapping: Overlapping::Running
            }]
        );
        drop(place);
    }

    /// The limit the configuration says applies to the runs already waiting
    /// as soon as the scheduler reads it: a raised one starts them, a
    /// lowered one holds them back.
    #[tokio::test]
    async fn the_limit_read_from_the_configuration_applies_to_the_waiting_runs() {
        let scheduler = scheduler("2026-06-10T03:00:00Z", Arc::new(Started::default()));
        let docs = PlanId::parse("docs").unwrap();
        let photos = PlanId::parse("photos").unwrap();
        let running = scheduler.queue.push(&docs, one());
        let mut waiting = scheduler.queue.push(&home(), one());
        let save = |limit: i64| {
            let config = AgentConfig::new(
                AgentSettings {
                    concurrency: Concurrency::new(limit).unwrap(),
                    ..AgentSettings::default()
                },
                Hooks::default(),
                BTreeMap::new(),
                Vec::new(),
            )
            .unwrap();
            let store = scheduler.config.clone();
            async move { store.save(&config).await.unwrap() }
        };
        save(2).await;
        scheduler.refresh(&mut Plans::default()).await;
        assert!(waiting.turn().now_or_never().is_some(), "a raised limit");

        let mut third = scheduler.queue.push(&photos, Concurrency::new(2).unwrap());
        save(1).await;
        scheduler.refresh(&mut Plans::default()).await;
        drop(running);
        assert!(third.turn().now_or_never().is_none(), "a lowered limit");
        drop(waiting);
        assert!(third.turn().now_or_never().is_some());
    }

    /// `maintenance-concurrency`, read by the scheduler, applies to the
    /// maintenance runs already waiting, as `concurrency` does to backups:
    /// a raised limit gives a waiting run its turn without another start
    /// asking for a place (decision 75, points 2 and 8).
    #[tokio::test]
    async fn a_raised_maintenance_limit_read_from_the_configuration_starts_a_waiting_run() {
        let scheduler = scheduler("2026-06-10T03:00:00Z", Arc::new(Started::default()));
        let operation = |n| OperationId::from_uuid(domain::Uuid::from_u128(n));
        let _running = scheduler
            .maintenance
            .unless_going_as(&RepositoryAlias::parse("nas").unwrap(), operation(1), one())
            .unwrap();
        let mut waiting = scheduler
            .maintenance
            .unless_going_as(
                &RepositoryAlias::parse("laptop").unwrap(),
                operation(2),
                one(),
            )
            .unwrap();
        assert!(waiting.turn().now_or_never().is_none(), "the limit is 1");
        let config = AgentConfig::new(
            AgentSettings {
                maintenance_concurrency: Concurrency::new(2).unwrap(),
                ..AgentSettings::default()
            },
            Hooks::default(),
            BTreeMap::new(),
            Vec::new(),
        )
        .unwrap();
        scheduler.config.save(&config).await.unwrap();
        scheduler.refresh(&mut Plans::default()).await;
        assert!(
            waiting.turn().now_or_never().is_some(),
            "a raised maintenance limit"
        );
    }

    #[test]
    fn the_loop_sleeps_until_the_first_planned_run_and_at_most_until_its_wake_check() {
        let scheduler = scheduler("2026-06-10T02:59:50Z", Arc::new(Started::default()));
        let none = BTreeMap::new();
        assert_eq!(
            scheduler.until_next(&home_planned_for("2026-06-10T03:00:00Z"), &none),
            SignedDuration::from_secs(10)
        );
        assert_eq!(
            scheduler.until_next(&home_planned_for("2026-06-10T04:00:00Z"), &none),
            WAKE_CHECK_EVERY
        );
        assert_eq!(
            scheduler.until_next(&BTreeMap::new(), &none),
            WAKE_CHECK_EVERY
        );
        assert_eq!(
            scheduler.until_next(&home_planned_for("2026-06-10T02:00:00Z"), &none),
            SignedDuration::ZERO
        );
    }

    fn retry_at(text: &str) -> RetryScheduled {
        RetryScheduled {
            attempt: 1,
            at: at(text),
            until: None,
        }
    }

    #[test]
    fn the_loop_sleeps_until_a_pending_retry_that_comes_first() {
        let scheduler = scheduler("2026-06-10T02:59:50Z", Arc::new(Started::default()));
        let planned = home_planned_for("2026-06-10T04:00:00Z");
        let pending = BTreeMap::from([(
            PlanId::parse("docs").unwrap(),
            Retrying::Pending(retry_at("2026-06-10T03:00:00Z")),
        )]);
        assert_eq!(
            scheduler.until_next(&planned, &pending),
            SignedDuration::from_secs(10)
        );
        let started = BTreeMap::from([(
            PlanId::parse("docs").unwrap(),
            Retrying::Started(retry_at("2026-06-10T02:59:55Z")),
        )]);
        assert_eq!(
            scheduler.until_next(&planned, &started),
            WAKE_CHECK_EVERY,
            "a retry that started has nothing left to wait for"
        );
    }

    /// A configuration with the plans `home`, which retries a failed
    /// backup, and `docs`, which doesn't.
    fn home_retries_docs_does_not() -> AgentConfig {
        let nas = RepositoryAlias::parse("nas").unwrap();
        let repository = RepositoryConfig {
            locations: Default::default(),
            id: None,
            settings: RepositorySettings {
                repository: "/srv/demo-repo".to_owned(),
                repo_hot: None,
                password: SecretRef::File {
                    path: "/srv/demo-password".to_owned(),
                    read: FileRead::FirstLine,
                },
                options: BTreeMap::new(),
                options_hot: BTreeMap::new(),
                options_cold: BTreeMap::new(),
            },
            maintenance: Default::default(),
            group_by: Default::default(),
            hooks: Hooks::default(),
            schedules: Default::default(),
        };
        let plan = |id: PlanId| {
            let source = Source::parse(&format!("/home/demo/{}", id.as_str())).unwrap();
            Plan::new(id, nas.clone(), vec![source])
        };
        let mut home = plan(home());
        home.retry = Some(RetryPolicy::new(3, SignedDuration::from_mins(10)).unwrap());
        AgentConfig::new(
            AgentSettings::default(),
            Hooks::default(),
            BTreeMap::from([(nas.clone(), repository)]),
            vec![home, plan(PlanId::parse("docs").unwrap())],
        )
        .unwrap()
    }

    #[tokio::test]
    async fn a_plan_that_no_longer_retries_forgets_its_pending_retry() {
        let scheduler = scheduler("2026-06-10T03:00:00Z", Arc::new(Started::default()));
        let docs = PlanId::parse("docs").unwrap();
        let pending = |plan: PlanId| PendingRetry {
            plan,
            retry: retry_at("2026-06-10T03:10:00Z"),
        };
        for plan in [home(), docs.clone()] {
            scheduler
                .schedules
                .keep_retry(&pending(plan))
                .await
                .unwrap();
        }
        scheduler
            .config
            .save(&home_retries_docs_does_not())
            .await
            .unwrap();
        let mut plans = Plans {
            retries: scheduler.kept_retries().await,
            ..Plans::default()
        };
        scheduler.refresh(&mut plans).await;
        assert_eq!(
            plans.retries.keys().cloned().collect::<Vec<_>>(),
            vec![home()]
        );
        assert_eq!(
            scheduler.schedules.pending_retries().await.unwrap(),
            vec![pending(home())]
        );
    }

    /// How a run of `home` that `trigger` started ended.
    fn home_ended(trigger: Trigger, outcome: RunOutcome) -> RunEnd {
        RunEnd {
            operation: OperationId::from_uuid(uuid::Uuid::from_u128(1)),
            plan: home(),
            trigger,
            outcome,
        }
    }

    /// What the loop holds: `home` retries a failed backup 3 times, 10
    /// minutes apart at first, and its retry is `retrying`.
    fn home_retrying(retrying: Retrying) -> Plans {
        Plans {
            policies: BTreeMap::from([(
                home(),
                RetryPolicy::new(3, SignedDuration::from_mins(10)).unwrap(),
            )]),
            retries: BTreeMap::from([(home(), retrying)]),
            ..Plans::default()
        }
    }

    // A sleep that never waits spins the loop inside one poll, so the
    // retry scenarios would hang instead of failing. The fake clock never
    // ends the sleep, so an end that never arrives (a sender that drops it,
    // a reader that never hears it) would hang this test too: five real
    // seconds bound the wait, so that fails instead.
    #[tokio::test]
    async fn a_backup_that_ends_before_the_sleep_does_wakes_the_loop_with_its_end() {
        let (sender, ends) = crate::retry::run_ends();
        let scheduler = Scheduler {
            ends,
            ..scheduler("2026-06-10T03:20:00Z", Arc::new(Started::default()))
        };
        let end = home_ended(Trigger::Schedule, RunOutcome::Failed);
        sender.send(end.clone());
        let woke = tokio::time::timeout(
            std::time::Duration::from_secs(5),
            scheduler.sleep(SignedDuration::from_hours(1)),
        )
        .await;
        assert_eq!(woke, Ok(Some(end)), "the end never woke the sleep");
    }

    #[tokio::test]
    async fn a_change_told_wakes_the_sleep_and_two_told_before_it_heard_are_one() {
        let (changed, changes) = super::config_changes();
        let scheduler = Scheduler {
            changes,
            ..scheduler("2026-06-10T03:20:00Z", Arc::new(Started::default()))
        };
        assert_eq!(
            scheduler
                .sleep(SignedDuration::from_hours(1))
                .now_or_never(),
            None,
            "nothing told, the sleep goes on"
        );
        changed.tell();
        changed.tell();
        assert_eq!(
            scheduler
                .sleep(SignedDuration::from_hours(1))
                .now_or_never(),
            Some(None)
        );
        assert_eq!(
            scheduler
                .sleep(SignedDuration::from_hours(1))
                .now_or_never(),
            None,
            "two changes told before the scheduler heard are one"
        );
    }

    // A loop that never sleeps spins inside one poll, which no timeout in
    // its own task can end, so the test binary would hang rather than fail.
    // The loop runs on a thread of its own, and five real seconds bound the
    // wait for it, as the sleep's own test does.
    #[test]
    fn a_plan_saved_while_the_loop_sleeps_is_planned_once_the_change_is_told() {
        let (sender, finished) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let checked = std::panic::catch_unwind(|| {
                tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .unwrap()
                    .block_on(plan_saved_while_the_loop_sleeps())
            });
            let _ = sender.send(checked);
        });
        match finished.recv_timeout(std::time::Duration::from_secs(5)) {
            Ok(Ok(())) => {}
            Ok(Err(panic)) => std::panic::resume_unwind(panic),
            Err(_) => panic!("the loop never slept: it spins inside one poll"),
        }
    }

    /// Each write of a plan's planned run is announced on the daemon's
    /// coalesced bus once the store has it, and only when it moved
    /// (decision 251, rule 4): a plan first scheduled, its run fired and
    /// planned again, and its schedule removed. A refresh that changes
    /// nothing, and a wake that keeps the same run, say nothing.
    #[tokio::test]
    async fn each_write_of_a_planned_run_announces_the_plans() {
        let clock = Arc::new(FakeClock::new(at("2026-06-10T02:40:00Z")));
        let mut hints = crate::event_bus::HeardHints::on(clock.clone()).await;
        let scheduler = Scheduler {
            clock: clock.clone(),
            events: hints.bus.clone(),
            ..scheduler("2026-06-10T02:40:00Z", Arc::new(Started::default()))
        };
        let unscheduled = home_retries_docs_does_not();
        let mut scheduled = unscheduled.plan(&home()).unwrap().clone();
        scheduled.schedule = Some(daily());
        scheduler
            .config
            .save(&unscheduled.change_plan(scheduled).unwrap())
            .await
            .unwrap();
        let mut plans = Plans::default();

        scheduler.refresh(&mut plans).await;
        assert_eq!(hints.told().await, vec![vec![Topic::Plans]], "planned");
        scheduler.refresh(&mut plans).await;
        assert_eq!(hints.told().await, Vec::<Vec<Topic>>::new(), "the same");
        scheduler.resume_all(&mut plans.planned).await;
        assert_eq!(
            hints.told().await,
            Vec::<Vec<Topic>>::new(),
            "a wake before the run keeps it"
        );

        clock.advance(SignedDuration::from_mins(20));
        scheduler.start_due(&mut plans.planned).await;
        assert_eq!(hints.told().await, vec![vec![Topic::Plans]], "fired");

        scheduler.config.save(&unscheduled).await.unwrap();
        scheduler.refresh(&mut plans).await;
        assert_eq!(hints.told().await, vec![vec![Topic::Plans]], "unplanned");
        assert_eq!(scheduler.schedules.planned_runs().await.unwrap(), vec![]);
        scheduler.refresh(&mut plans).await;
        assert_eq!(hints.told().await, Vec::<Vec<Topic>>::new(), "gone");
    }

    /// The configuration, with the plan `home` run on `cron`.
    fn home_on(cron: &str) -> AgentConfig {
        let config = home_retries_docs_does_not();
        let mut plan = config.plan(&home()).unwrap().clone();
        plan.schedule = Some(Schedule::new(CronExpression::parse(cron).unwrap()));
        config.change_plan(plan).unwrap()
    }

    /// The scheduler as a person edits the schedule of `home`, never backed
    /// up, while the agent serves.
    struct Edited {
        scheduler: Scheduler,
        clock: Arc<FakeClock>,
        schedules: Arc<InMemoryScheduleStore>,
        hints: crate::event_bus::HeardHints,
        said: Arc<Started>,
        plans: Plans,
    }

    impl Edited {
        /// `home` was first scheduled on `cron` at `since`, and it is `now`.
        async fn scheduled(cron: &str, since: &str, now: &str) -> Self {
            let clock = Arc::new(FakeClock::new(at(since)));
            let schedules = Arc::new(InMemoryScheduleStore::new());
            let said = Arc::new(Started::default());
            let mut hints = crate::event_bus::HeardHints::on(clock.clone()).await;
            let scheduler = Scheduler {
                clock: clock.clone(),
                schedules: schedules.clone(),
                events: hints.bus.clone(),
                ..scheduler(since, said.clone())
            };
            let mut plans = Plans::default();
            scheduler.config.save(&home_on(cron)).await.unwrap();
            scheduler.refresh(&mut plans).await;
            hints.told().await;
            clock.advance(clock.now().duration_until(at(now)));
            Self {
                scheduler,
                clock,
                schedules,
                hints,
                said,
                plans,
            }
        }

        /// The scheduler reads `home` on `cron`, and returns when it did.
        async fn to(&mut self, cron: &str) -> Timestamp {
            self.scheduler.config.save(&home_on(cron)).await.unwrap();
            let read = self.clock.now();
            self.pass().await;
            read
        }

        async fn pass(&mut self) {
            self.scheduler.refresh(&mut self.plans).await;
        }

        /// What the store keeps for `home`: its next run, and since when it
        /// counts as scheduled.
        async fn kept(&self) -> (Timestamp, Timestamp) {
            let runs = self.schedules.planned_runs().await.unwrap();
            let [run] = runs.as_slice() else {
                panic!("one planned run: {runs:?}");
            };
            (run.at, run.since)
        }
    }

    /// An edit the store refuses is kept and tried again at each pass, so a
    /// database locked during it doesn't keep the plan's old overdue count
    /// for good (#2472). Clients hear of it once the store took it.
    #[tokio::test]
    async fn an_edit_the_store_refuses_is_tried_again_until_it_takes_it() {
        let scheduled = "2026-06-09T12:00:00Z";
        let mut home = Edited::scheduled("0 3 * * *", scheduled, "2026-06-10T02:40:00Z").await;
        let locked = ScheduleReport::Store(StoreError::Unavailable {
            detail: "the database is locked".to_owned(),
        });
        let before = (at("2026-06-10T03:00:00Z"), at(scheduled));

        home.schedules.refuse_planned_runs();
        let edit = home.to("0 4 * * *").await;
        assert_eq!(home.said.reports(), vec![locked.clone()]);
        assert_eq!(home.kept().await, before);
        assert_eq!(home.hints.told().await, Vec::<Vec<Topic>>::new());

        home.pass().await;
        assert_eq!(home.said.reports(), vec![locked.clone(), locked.clone()]);
        assert_eq!(home.kept().await, before);
        assert_eq!(home.hints.told().await, Vec::<Vec<Topic>>::new());

        home.schedules.accept_planned_runs();
        home.pass().await;
        assert_eq!(
            home.kept().await,
            (at("2026-06-10T04:00:00Z"), edit),
            "counted from the edit, not from when the store took it"
        );
        assert_eq!(home.hints.told().await, vec![vec![Topic::Plans]]);

        home.pass().await;
        assert_eq!(home.hints.told().await, Vec::<Vec<Topic>>::new(), "done");
        assert_eq!(home.said.reports().len(), 2);
    }

    /// The daily run of 03:00 is overdue at 04:00: edited at 03:50, the plan
    /// was on time, though the store takes the edit after 04:00.
    #[tokio::test]
    async fn a_refused_edit_is_judged_by_when_it_was_made() {
        let mut home =
            Edited::scheduled("0 3 * * *", "2026-06-09T12:00:00Z", "2026-06-10T03:50:00Z").await;
        home.schedules.refuse_planned_runs();
        let edit = home.to("0 2 * * 0").await;
        home.clock.advance(SignedDuration::from_mins(20));
        home.schedules.accept_planned_runs();
        home.pass().await;
        assert_eq!(home.kept().await, (at("2026-06-14T02:00:00Z"), edit));
    }

    /// The first edit, on time, makes the plan hourly from 02:00, so it is
    /// overdue at 04:00; the second, at 05:00, finds it so.
    #[tokio::test]
    async fn edits_the_store_refuses_are_judged_one_after_the_other() {
        let mut home =
            Edited::scheduled("0 3 * * *", "2026-06-09T12:00:00Z", "2026-06-10T02:00:00Z").await;
        home.schedules.refuse_planned_runs();
        let first = home.to("0 * * * *").await;
        home.clock.advance(SignedDuration::from_hours(3));
        home.to("0 2 * * 0").await;
        home.schedules.accept_planned_runs();
        home.pass().await;
        assert_eq!(
            home.kept().await,
            (at("2026-06-14T02:00:00Z"), first),
            "overdue at the second edit, it counts from the first"
        );
    }

    /// The status changed though the next run stays Sunday's: the plan
    /// counts from the edit (decision 251, rule 4).
    #[tokio::test]
    async fn an_edit_that_keeps_the_next_run_announces_the_plans() {
        let mut home =
            Edited::scheduled("0 2 * * 0", "2026-06-08T12:00:00Z", "2026-06-11T12:00:00Z").await;
        let sunday = at("2026-06-14T02:00:00Z");
        assert_eq!(home.kept().await.0, sunday);
        let edit = home.to("0 2 * * 0,3").await;
        assert_eq!(home.kept().await, (sunday, edit));
        assert_eq!(home.hints.told().await, vec![vec![Topic::Plans]]);
    }

    /// Without the plan's last success the edit can't be judged: its new
    /// next run is kept at once, the rest once the log can be read.
    #[tokio::test]
    async fn an_edit_while_the_log_can_t_be_read_keeps_the_next_run_and_is_judged_later() {
        let scheduled = "2026-06-09T12:00:00Z";
        let mut home = Edited::scheduled("0 3 * * *", scheduled, "2026-06-10T02:40:00Z").await;
        let unreadable = InMemoryOperationStore::new();
        unreadable.fails_to_list();
        home.scheduler.operations = Arc::new(unreadable);
        let next = at("2026-06-10T04:00:00Z");
        let edit = home.to("0 4 * * *").await;
        assert_eq!(
            home.said.reports(),
            vec![ScheduleReport::Store(StoreError::Unavailable {
                detail: "the operation log can't be read".to_owned(),
            })]
        );
        assert_eq!(home.kept().await, (next, at(scheduled)));
        assert_eq!(home.hints.told().await, vec![vec![Topic::Plans]]);

        home.scheduler.operations = Arc::new(InMemoryOperationStore::new());
        home.pass().await;
        assert_eq!(home.kept().await, (next, edit));
        assert_eq!(home.said.reports().len(), 1);
    }

    /// A planned run the store can't keep is not announced: the status
    /// still reads the run before it.
    #[tokio::test]
    async fn a_planned_run_the_store_refuses_announces_nothing() {
        let clock = Arc::new(FakeClock::new(at("2026-06-10T02:40:00Z")));
        let mut hints = crate::event_bus::HeardHints::on(clock.clone()).await;
        let schedules = Arc::new(InMemoryScheduleStore::new());
        schedules.refuse_planned_runs();
        let scheduler = Scheduler {
            clock: clock.clone(),
            events: hints.bus.clone(),
            schedules,
            ..scheduler("2026-06-10T02:40:00Z", Arc::new(Started::default()))
        };
        let unscheduled = home_retries_docs_does_not();
        let mut scheduled = unscheduled.plan(&home()).unwrap().clone();
        scheduled.schedule = Some(daily());
        scheduler
            .config
            .save(&unscheduled.change_plan(scheduled).unwrap())
            .await
            .unwrap();
        scheduler.refresh(&mut Plans::default()).await;
        assert_eq!(hints.told().await, Vec::<Vec<Topic>>::new());
    }

    /// A wake that resumes a missed run isn't an edit: the plan counts from
    /// when it was first scheduled.
    #[tokio::test]
    async fn a_wake_keeps_since_when_a_plan_counts() {
        let scheduled = "2026-06-10T02:00:00Z";
        let mut home = Edited::scheduled("0 3 * * *", scheduled, "2026-06-10T05:00:00Z").await;
        home.scheduler.resume_all(&mut home.plans.planned).await;
        assert_eq!(home.kept().await.1, at(scheduled));
    }

    /// Nor is a start that resumes the run kept from before it.
    #[tokio::test]
    async fn a_start_keeps_since_when_a_plan_counts() {
        let scheduled = "2026-06-10T02:00:00Z";
        let mut home = Edited::scheduled("0 3 * * *", scheduled, "2026-06-10T05:00:00Z").await;
        home.plans = Plans {
            kept: Some(home.scheduler.kept_runs().await),
            ..Plans::default()
        };
        home.pass().await;
        assert_eq!(home.kept().await.1, at(scheduled));
    }

    async fn plan_saved_while_the_loop_sleeps() {
        let (changed, changes) = super::config_changes();
        let scheduler = Scheduler {
            changes,
            ..scheduler("2026-06-10T02:40:00Z", Arc::new(Started::default()))
        };
        let (config, schedules) = (scheduler.config.clone(), scheduler.schedules.clone());
        let mut serving = std::pin::pin!(scheduler.run());
        assert!(futures::poll!(serving.as_mut()).is_pending());
        let unscheduled = home_retries_docs_does_not();
        let mut scheduled = unscheduled.plan(&home()).unwrap().clone();
        scheduled.schedule = Some(daily());
        config
            .save(&unscheduled.change_plan(scheduled).unwrap())
            .await
            .unwrap();
        assert!(futures::poll!(serving.as_mut()).is_pending());
        assert_eq!(
            schedules.planned_runs().await.unwrap(),
            vec![],
            "the loop sleeps until its wake check"
        );
        changed.tell();
        assert!(futures::poll!(serving.as_mut()).is_pending());
        assert_eq!(
            schedules.planned_runs().await.unwrap(),
            vec![crate::ports::PlannedRun {
                plan: home(),
                at: at("2026-06-10T03:00:00Z"),
                since: at("2026-06-10T02:40:00Z"),
            }]
        );
    }

    #[tokio::test]
    async fn another_run_that_ends_the_series_stops_its_started_retry() {
        let scheduler = scheduler("2026-06-10T03:20:00Z", Arc::new(Started::default()));
        for trigger in [Trigger::Manual, Trigger::Schedule] {
            for outcome in [RunOutcome::Succeeded, RunOutcome::Canceled] {
                for retrying in [
                    Retrying::Started(retry_at("2026-06-10T03:10:00Z")),
                    Retrying::Stopped,
                ] {
                    let mut plans = home_retrying(retrying);
                    scheduler
                        .ended(&mut plans, home_ended(trigger.clone(), outcome))
                        .await;
                    assert_eq!(
                        plans.retries.get(&home()),
                        Some(&Retrying::Stopped),
                        "{retrying:?} after a {trigger:?} run ended {outcome:?}"
                    );
                }
            }
        }
    }

    #[tokio::test]
    async fn a_stopped_retry_that_ends_plans_nothing_more() {
        let runs = Arc::new(Started::default());
        let scheduler = scheduler("2026-06-10T03:20:00Z", Arc::clone(&runs));
        for outcome in [
            RunOutcome::Failed,
            RunOutcome::Succeeded,
            RunOutcome::Canceled,
        ] {
            let mut plans = home_retrying(Retrying::Stopped);
            scheduler
                .ended(&mut plans, home_ended(Trigger::Retry, outcome))
                .await;
            assert_eq!(plans.retries.get(&home()), None, "{outcome:?}");
        }
        assert_eq!(scheduler.schedules.pending_retries().await.unwrap(), vec![]);
        assert_eq!(runs.reports(), vec![]);
    }

    #[tokio::test]
    async fn a_failed_scheduled_run_begins_a_series_after_a_stopped_retry() {
        let scheduler = scheduler("2026-06-10T03:20:00Z", Arc::new(Started::default()));
        let mut plans = home_retrying(Retrying::Stopped);
        scheduler
            .ended(
                &mut plans,
                home_ended(Trigger::Schedule, RunOutcome::Failed),
            )
            .await;
        assert_eq!(
            plans.retries.get(&home()),
            Some(&Retrying::Pending(RetryScheduled {
                attempt: 1,
                at: at("2026-06-10T03:30:00Z"),
                until: None,
            }))
        );
    }

    /// Runs whose start never returns, as when the daemon stops while it
    /// records one.
    struct NeverRecorded;

    #[async_trait]
    impl PlanRuns for NeverRecorded {
        async fn start(&self, _: &PlanId, _: Trigger, _: Place, _: Option<UnlockWait>) {
            std::future::pending::<()>().await;
        }

        async fn resume(&self, _: Operation, _: Option<UnlockWait>) {}

        async fn start_scheduled_maintenance(&self, _: crate::maintenance::DueMaintenance) {}

        fn report(&self, _: ScheduleReport) {}
    }

    #[tokio::test]
    async fn a_retry_stays_pending_until_its_run_is_recorded() {
        let mut scheduler = scheduler("2026-06-10T03:10:00Z", Arc::new(Started::default()));
        scheduler.runs = Arc::new(NeverRecorded);
        let pending = PendingRetry {
            plan: home(),
            retry: retry_at("2026-06-10T03:10:00Z"),
        };
        scheduler.schedules.keep_retry(&pending).await.unwrap();
        let mut retries = BTreeMap::from([(home(), Retrying::Pending(pending.retry))]);
        // The daemon stops while the retry's run is being recorded.
        assert_eq!(scheduler.start_retries(&mut retries).now_or_never(), None);
        assert_eq!(
            scheduler.schedules.pending_retries().await.unwrap(),
            vec![pending]
        );
    }

    fn daily() -> Schedule {
        Schedule::new(CronExpression::parse("0 3 * * *").unwrap())
    }

    fn named(name: &str) -> ScheduleZone {
        ScheduleZone::new(name, TimeZone::get(name).unwrap()).unwrap()
    }

    #[test]
    fn a_schedule_is_read_in_the_zone_it_names() {
        let berlin = daily().with_zone(named("Europe/Berlin"));
        let machine = TimeZone::get("Asia/Tokyo").unwrap();
        assert_eq!(
            zone_of(&berlin, &machine).iana_name(),
            Some("Europe/Berlin")
        );
    }

    #[test]
    fn a_schedule_that_names_no_zone_is_read_in_the_machine_s() {
        let machine = TimeZone::get("Asia/Tokyo").unwrap();
        assert_eq!(zone_of(&daily(), &machine).iana_name(), Some("Asia/Tokyo"));
    }

    #[test]
    fn a_change_of_time_zone_moves_the_runs() {
        let berlin = daily().with_zone(named("Europe/Berlin"));
        assert!(!same_runs(&daily(), &berlin, &TimeZone::UTC));
        assert!(!same_runs(
            &berlin,
            &daily().with_zone(named("Asia/Tokyo")),
            &TimeZone::UTC
        ));
        assert!(same_runs(
            &berlin,
            &daily().with_zone(named("Europe/Berlin")),
            &TimeZone::UTC
        ));
    }

    #[test]
    fn naming_the_machine_s_own_time_zone_keeps_the_runs() {
        let machine = TimeZone::get("Europe/Berlin").unwrap();
        let berlin = daily().with_zone(named("Europe/Berlin"));
        assert!(same_runs(&daily(), &berlin, &machine));
        assert!(same_runs(&berlin, &daily(), &machine));
        assert!(!same_runs(
            &daily(),
            &daily().with_zone(named("Asia/Tokyo")),
            &machine
        ));
    }

    /// The machine's copy of the time zone database and the one built in can
    /// hold different rules for a zone: it is the same zone all the same.
    #[test]
    fn a_time_zone_s_other_copy_of_its_rules_is_the_same_zone() {
        // One type of local time, UTC+1, named CET, and no change ever.
        let mut rules = b"TZif".to_vec();
        rules.extend([0; 16]);
        for count in [0_u32, 0, 0, 0, 1, 4] {
            rules.extend(count.to_be_bytes());
        }
        rules.extend(3_600_i32.to_be_bytes());
        rules.extend([0, 0]);
        rules.extend(b"CET\0");
        let machine = TimeZone::tzif("Europe/Berlin", &rules).unwrap();
        let berlin = named("Europe/Berlin");
        assert_ne!(&machine, berlin.zone(), "the rules differ");
        assert!(same_runs(&daily(), &daily().with_zone(berlin), &machine));
    }

    /// A machine whose zone has no name, as one set by a POSIX rule, reads
    /// a schedule that names none in that zone.
    #[test]
    fn a_machine_s_time_zone_with_no_name_is_none_a_schedule_names() {
        let machine = TimeZone::posix("JST-9").unwrap();
        let tokyo = daily().with_zone(named("Asia/Tokyo"));
        assert!(same_runs(&daily(), &daily(), &machine));
        assert!(!same_runs(&daily(), &tokyo, &machine));
    }

    #[test]
    fn a_time_zone_plays_no_part_in_an_interval_s_runs() {
        let every =
            |hours| Schedule::new(Interval::new(SignedDuration::from_hours(hours)).unwrap());
        let berlin = every(6).with_zone(named("Europe/Berlin"));
        assert!(same_runs(&every(6), &berlin, &TimeZone::UTC));
        assert!(!same_runs(&every(8), &berlin, &TimeZone::UTC));
        assert!(!same_runs(&daily(), &berlin, &TimeZone::UTC));
    }

    #[test]
    fn a_jitter_of_no_time_is_no_jitter() {
        let none = daily().with_jitter(SignedDuration::ZERO).unwrap();
        assert!(same_runs(&daily(), &none, &TimeZone::UTC));
        assert!(same_runs(&none, &daily(), &TimeZone::UTC));
    }

    #[test]
    fn a_change_of_catch_up_or_power_keeps_the_runs() {
        let changed = daily().with_catch_up(false).with_on_ac_power(true);
        assert!(same_runs(&daily(), &changed, &TimeZone::UTC));
    }

    #[test]
    fn a_change_of_jitter_moves_the_runs() {
        let spread = daily().with_jitter(SignedDuration::from_mins(10)).unwrap();
        assert!(!same_runs(&daily(), &spread, &TimeZone::UTC));
    }

    #[test]
    fn what_a_look_for_plans_overdue_couldn_t_do_is_said_as_its_cause() {
        use crate::notifications::Report;
        use crate::overdue::OverdueError;
        use crate::ports::{ConfigError, StoreError};
        use crate::status::StatusError;

        let config = ConfigError::SchemaMissing {
            file: "config.toml".to_owned(),
        };
        let store = || StoreError::Unavailable {
            detail: "locked".to_owned(),
        };
        assert_eq!(
            overdue_report(OverdueError::Status(StatusError::Config(Box::new(
                config.clone()
            )))),
            ScheduleReport::Config(config.clone())
        );
        assert_eq!(
            overdue_report(OverdueError::Status(StatusError::Store(store()))),
            ScheduleReport::Store(store())
        );
        assert_eq!(
            overdue_report(OverdueError::Store(store())),
            ScheduleReport::Store(store())
        );
        assert_eq!(
            overdue_report(OverdueError::Told(Report::ConfigUnavailable(
                config.clone()
            ))),
            ScheduleReport::Overdue(Report::ConfigUnavailable(config))
        );
    }
}
