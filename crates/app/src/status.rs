//! The status summary (§3.1, §4.6): "Is everything backed up?" in one
//! reading. For each plan, its last operation, its last successful backup
//! and how long ago, and whether it is overdue for its schedule; for the
//! agent, the operations queued or running and the repositories that couldn't
//! be read at their last attempt; and for each repository maintained here,
//! its last check and its scheduled runs skipped three times in a row
//! (decision 184, points 6 and 7); the repositories whose index is
//! incomplete (#2232; §16, decision 223); and whether the machine is
//! covered, by the rule its hub runs too (decision 198). Plans and
//! repositories are named by their IDs and aliases, never by anything a
//! secret could be in (I4).

use std::collections::BTreeMap;
use std::sync::Arc;

use domain::execution::overdue::OverdueCount;
use domain::execution::plan_state::{BackupEnd, PlanActivity, PlanState, ScheduleStanding};
use domain::execution::skipped::{ScheduledRun, SkippedInARow, skipped_in_a_row};
use domain::execution::{
    FailureReason, OperationKind, OperationStatus, RepositoryReading, Trigger,
};
use domain::fleet::{
    Attention, Coverage, CoveredMachine, CoveredPlan, LastRunOutcome, PlanCadence, ReportedSkips,
    RepositoryAttention, RepositoryCondition, coverage,
};
use domain::notifications::Untold;
use domain::planning::{
    AgentConfig, CountedFrom, DataRead, Maintenance, Plan, ScheduledMaintenance,
};
use domain::repository_activity::{ResticWriting, restic_writing};
use domain::{OperationId, PlanId, RepositoryAlias, SignedDuration, TimeZone, Timestamp};

use crate::ports::{
    Clock, ConfigError, ConfigStore, EngineResult, HistoryPage, HistoryQuery, KeyringPlatform,
    MAX_PAGE_SIZE, Noticed, OperationRecord, OperationStore, PageSize, PlannedRun, RepositoryKey,
    RunsOf, ScheduleStore, StoreError,
};

/// How many operations the summary reads from the log at a time: the
/// history's largest page. The queue is looked for in the agent's newest
/// page only; a plan's last success and each repository's last reading are
/// looked for further back, a page at a time, until they are found.
pub const PAGE: usize = MAX_PAGE_SIZE;

/// How many of a repository's newest checks are read first for its last
/// check: a few, as it is most often the newest, before a page at a time.
const FIRST_CHECKS: usize = 4;

/// How many of a repository's newest prunes are read first to count its
/// skipped prunes from: a few, as the newest most often ran, before a page
/// at a time (#2447).
const FIRST_PRUNES: usize = 4;

/// Reads the status summary.
pub struct ReadStatus {
    config: Arc<dyn ConfigStore>,
    operations: Arc<dyn OperationStore>,
    /// Where the skipped scheduled runs are kept (decision 184, point 6).
    schedules: Arc<dyn ScheduleStore>,
    clock: Arc<dyn Clock>,
    /// The machine's time zone, which a cron schedule that names none is
    /// read in.
    zone: TimeZone,
    /// The hub's leases a paired machine maintains under, when it may be
    /// paired with one (decision 151).
    leases: Option<Arc<crate::leases::MaintenanceLeases>>,
    /// When this machine's service can read the keyring, which a channel's
    /// keyring secrets are judged by (decision 225, point 11).
    keyring: Arc<dyn KeyringPlatform>,
}

/// The status summary.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Status {
    /// Each configured plan, in the order the configuration writes them.
    pub plans: Vec<PlanStanding>,
    /// The operations queued or running among the agent's newest [`PAGE`],
    /// newest first.
    pub queue: Vec<OperationRecord>,
    /// The repositories whose last operation that tells of reading them
    /// couldn't, in the order of their aliases, each with that operation.
    pub unreadable: Vec<UnreadableRepository>,
    /// Each repository whose entry asks this agent to maintain it, in the
    /// order of their aliases (decision 184, points 6 and 7).
    pub maintained: Vec<MaintainedRepository>,
    /// Each configured repository that needs attention for what it holds,
    /// in the order of their aliases, maintained here or not (§16,
    /// decision 231): beside `coverage`, never ranked with it. An index
    /// found incomplete or packs found missing, until a check that began
    /// after finds it whole (decision 223); and restic found writing by a
    /// scheduled prune, until a later one finds it quiet (decision 255).
    /// Nothing else ends one.
    pub repository_attention: Vec<RepositoryAttention>,
    /// Whether this machine is covered (decision 198), on its own clock.
    pub coverage: Coverage,
    /// When it was read, on this machine's clock: what `coverage`'s
    /// `review_at` is counted against.
    pub read_at: Timestamp,
    /// Which scheduled plans no notification rule would tell anyone of a
    /// failed backup (#1730), judged from the configuration alone.
    pub untold_failures: Untold,
}

/// A repository maintained here as the summary shows it: its last check
/// that ran to the end, however far back the log holds it, each kind of its
/// scheduled runs that was skipped three times in a row since a run of that
/// kind, and when each of its scheduled runs is next due, the check before
/// the prune. A kind with no schedule here needs no attention, whatever its
/// skips kept from before, and is due at no time, whatever run the scheduler
/// kept for it; nor is any run of a repository whose maintenance is paused
/// for want of a lease, since each would be refused (decision 151).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MaintainedRepository {
    pub repository: RepositoryAlias,
    pub last_check: Option<LastCheck>,
    pub skipped_in_a_row: Vec<SkippedInARow>,
    pub next_runs: Vec<NextMaintenance>,
}

/// When a repository's scheduled run of `kind` is next due: the run the
/// scheduler planned (decision 184, point 3), jitter included.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NextMaintenance {
    pub kind: ScheduledMaintenance,
    pub at: Timestamp,
}

/// A repository's last check that ran to the end: when it finished, what it
/// read, as it was asked to (a share is the share asked for, not what was
/// read; decision 184, known limits), and the errors and warnings it found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LastCheck {
    pub operation: OperationId,
    pub finished_at: Timestamp,
    pub read: DataRead,
    pub errors: u64,
    pub warnings: u64,
}

/// One plan as the summary shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlanStanding {
    pub plan: PlanId,
    /// Its newest operation, whatever its end.
    pub last: Option<OperationRecord>,
    /// Its newest successful backup, with or without warnings, however far
    /// back the log holds it.
    pub last_success: Option<LastSuccess>,
    /// Whether it is overdue (§3.1): never for a plan without a schedule.
    pub overdue: bool,
    /// Whether it has a schedule, and when it becomes overdue: counted from
    /// its last successful backup, from when it was queued to when it ended,
    /// or, before one or when the plan was first scheduled after it, from
    /// when it was first scheduled (decision 243); with a schedule and
    /// neither, an instant long past, so it counts with no grace.
    pub cadence: PlanCadence,
    /// Its next planned run; none while the scheduler plans none, or its
    /// planned runs can't be read.
    pub next_run: Option<Timestamp>,
    /// How it stands (§3.1, decision 243): from its schedule and its last
    /// backup that ran to an end.
    pub state: PlanState,
    /// Whether a backup of it is running, or waiting its turn, now.
    pub activity: PlanActivity,
}

/// A plan's last successful backup, and how long ago it finished.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LastSuccess {
    pub operation: OperationRecord,
    pub ago: SignedDuration,
}

impl LastSuccess {
    /// When it ended: its end, else its start, else when it was queued, as
    /// a hub is told it.
    pub fn ended_at(&self) -> Timestamp {
        ended_at(&self.operation)
    }

    /// The run its plan's overdue instant counts from.
    pub fn counted_from(&self) -> CountedFrom {
        counted_from(&self.operation)
    }
}

/// When `run` ended: its end, else its start, else when it was queued.
fn ended_at(run: &OperationRecord) -> Timestamp {
    run.finished_at.or(run.started_at).unwrap_or(run.queued_at)
}

/// The successful backup `run` as its plan's overdue instant counts from it:
/// from when it was queued, the instant the scheduler fired it and counts an
/// interval from, to when it ended.
fn counted_from(run: &OperationRecord) -> CountedFrom {
    CountedFrom {
        started: run.queued_at,
        ended: ended_at(run),
    }
}

/// A repository that couldn't be read at its last attempt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnreadableRepository {
    pub repository: RepositoryAlias,
    /// The operation that couldn't read it.
    pub operation: OperationRecord,
}

/// Why the summary couldn't be read.
#[derive(Debug)]
pub enum StatusError {
    /// The configuration can't be read or used.
    Config(Box<ConfigError>),
    /// The operation log can't be read.
    Store(StoreError),
}

#[cfg(test)]
mod tests;

impl ReadStatus {
    pub fn new(
        config: Arc<dyn ConfigStore>,
        operations: Arc<dyn OperationStore>,
        schedules: Arc<dyn ScheduleStore>,
        clock: Arc<dyn Clock>,
        zone: TimeZone,
        keyring: Arc<dyn KeyringPlatform>,
    ) -> Self {
        Self {
            config,
            operations,
            schedules,
            clock,
            zone,
            leases: None,
            keyring,
        }
    }

    /// With `leases`, the hub's leases a paired machine maintains under: a
    /// repository whose maintenance is paused for want of one is next due
    /// at no time (decision 151).
    pub fn with_leases(self, leases: Arc<crate::leases::MaintenanceLeases>) -> Self {
        Self {
            leases: Some(leases),
            ..self
        }
    }

    /// The summary as it stands now.
    pub async fn read(&self) -> Result<Status, StatusError> {
        let config = self
            .config
            .load()
            .await
            .map_err(|error| StatusError::Config(Box::new(error)))?;
        let now = self.clock.now();
        let newest = self.page(None, None).await?;
        let queue = newest
            .operations
            .iter()
            .filter(|record| {
                matches!(
                    record.status,
                    OperationStatus::Queued | OperationStatus::Running
                )
            })
            .cloned()
            .collect();
        let maintained = self.maintained(&config).await?;
        let repository_attention = self.repository_attention(&config).await?;
        let unreadable = self.unreadable(&config, newest).await?;
        let plans = self.standings(&config, now).await?;
        let coverage = own_coverage(&plans, &maintained, now);
        Ok(Status {
            plans,
            queue,
            unreadable,
            maintained,
            repository_attention,
            coverage,
            read_at: now,
            untold_failures: config
                .notifications()
                .untold_failures(config.plans(), self.keyring.reach()),
        })
    }

    /// How each plan of `config` stands at `now`, in the order it writes
    /// them: the summary's plans alone, which the scheduler reads to tell a
    /// plan overdue (decision 252, point 7).
    pub async fn standings(
        &self,
        config: &AgentConfig,
        now: Timestamp,
    ) -> Result<Vec<PlanStanding>, StatusError> {
        // Each plan's next planned run, and when it was first scheduled,
        // which a plan never backed up counts from (decision 198, point 3).
        // Planned runs the store can't read cost only what they tell, not
        // the summary: they are the scheduler's, which reports them too.
        let planned: BTreeMap<PlanId, PlannedRun> = match self.schedules.planned_runs().await {
            Ok(planned) => planned
                .into_iter()
                .map(|run| (run.plan.clone(), run))
                .collect(),
            Err(error) => {
                log::warn!(
                    "the planned runs couldn't be read ({}); the status summary tells no plan's next run",
                    error.code()
                );
                BTreeMap::new()
            }
        };
        let mut plans = Vec::with_capacity(config.plans().len());
        for plan in config.plans() {
            plans.push(self.standing(plan, planned.get(&plan.id), now).await?);
        }
        Ok(plans)
    }

    /// One page, [`PAGE`] operations, of `plan`'s operations or the agent's,
    /// newest first, those older than `after` when it is set.
    async fn page(
        &self,
        plan: Option<&PlanId>,
        after: Option<OperationId>,
    ) -> Result<HistoryPage, StatusError> {
        self.list(HistoryQuery {
            plan: plan.cloned(),
            runs: None,
            after,
            limit: PageSize::new(PAGE),
            since: None,
            until: None,
        })
        .await
    }

    async fn list(&self, query: HistoryQuery) -> Result<HistoryPage, StatusError> {
        self.operations
            .list(&query)
            .await
            .map_err(StatusError::Store)
    }

    /// Each repository maintained here, in alias order, with its last check,
    /// its kinds of scheduled runs skipped three times in a row and when
    /// each of its scheduled runs is next due. Each is read from the
    /// repository's own runs of one kind, so a repository never checked here
    /// costs one small read, however long the log.
    async fn maintained(
        &self,
        config: &AgentConfig,
    ) -> Result<Vec<MaintainedRepository>, StatusError> {
        // Planned runs the store can't read, such as one of a kind a newer
        // version wrote, cost only when each repository is next due, not
        // the summary: they are the scheduler's, which reports them too.
        let planned = match self.schedules.planned_maintenance().await {
            Ok(planned) => planned,
            Err(error) => {
                log::warn!(
                    "the planned maintenance runs couldn't be read ({}); the status summary says of no repository when it is next due",
                    error.code()
                );
                Vec::new()
            }
        };
        let mut maintained = Vec::new();
        for (alias, entry) in config.repositories() {
            if entry.maintenance != Maintenance::Local {
                continue;
            }
            let checks = self.checks(alias).await?;
            let paused = match &self.leases {
                Some(leases) => leases.paused(entry.id.as_ref()).await.is_some(),
                None => false,
            };
            let mut in_a_row = Vec::new();
            let mut next_runs = Vec::new();
            for kind in [ScheduledMaintenance::Check, ScheduledMaintenance::Prune] {
                // A run kept for a schedule just removed is the scheduler's
                // to forget, not a run, as a plan's is.
                if entry.schedules.schedule(kind).is_none() {
                    continue;
                }
                if !paused {
                    next_runs.extend(
                        planned
                            .iter()
                            .filter(|run| run.kind == kind && run.repository == *alias)
                            .map(|run| NextMaintenance { kind, at: run.at }),
                    );
                }
                let run = ScheduledRun::Maintenance {
                    repository: alias.clone(),
                    kind,
                };
                let skips = self
                    .schedules
                    .skipped_runs(&run)
                    .await
                    .map_err(StatusError::Store)?;
                // The skips come newest first: the last is the oldest kept.
                let Some(oldest) = skips.last().map(|skip| skip.skipped_at) else {
                    continue;
                };
                let since = match kind {
                    ScheduledMaintenance::Check => RunsSince {
                        last_run: checks.newest,
                        refused: 0,
                    },
                    ScheduledMaintenance::Prune => self.prunes_since(alias, oldest).await?,
                };
                in_a_row.extend(skipped_in_a_row(&skips, since.refused, since.last_run));
            }
            maintained.push(MaintainedRepository {
                repository: alias.clone(),
                last_check: checks.last,
                skipped_in_a_row: in_a_row,
                next_runs,
            });
        }
        Ok(maintained)
    }

    /// The configured repositories that need attention for what they hold,
    /// in alias order, each one's conditions in their own order: the
    /// operations that noticed each condition are looked up through the
    /// store's own lookup, and only a condition one noticed has the
    /// repository's checks read. Restic writing to it comes from what its
    /// scheduled prunes found, never from the log (decision 255, points 10
    /// to 12).
    async fn repository_attention(
        &self,
        config: &AgentConfig,
    ) -> Result<Vec<RepositoryAttention>, StatusError> {
        let mut attention = Vec::new();
        for (alias, entry) in config.repositories() {
            let key = entry
                .id
                .as_ref()
                .map_or(RepositoryKey::Alias(alias), RepositoryKey::Id);
            for condition in [
                RepositoryCondition::IndexIncomplete,
                RepositoryCondition::PacksMissing,
            ] {
                let noticed = self
                    .operations
                    .noticed(condition, key)
                    .await
                    .map_err(StatusError::Store)?;
                let Some(noticed) = noticed else { continue };
                if !self.ended_since(condition, alias, key, &noticed).await? {
                    attention.push(RepositoryAttention::of(alias, entry, condition));
                }
            }
            // About this machine's scheduled prunes, so only where it runs
            // them: with no schedule, none is refused and none can end it.
            if entry.maintenance == Maintenance::Local && entry.schedules.prune.is_some() {
                let judgments = self
                    .schedules
                    .restic_judgments(key)
                    .await
                    .map_err(StatusError::Store)?;
                attention.extend(restic_writing(&judgments).map(|writing| {
                    let condition = RepositoryCondition::ResticWriting(writing);
                    RepositoryAttention::of(alias, entry, condition)
                }));
            }
        }
        Ok(attention)
    }

    /// Whether a check of `repository` that began after `noticed` ended
    /// `condition` ([`ends`]); never while an operation that noticed it
    /// still runs. Its checks are read newest first, a page
    /// at a time, down to the first that began by `noticed`: a
    /// repository's maintenance runs one at a time, in the order queued
    /// (decision 75, point 8), so each check queued before that one began
    /// earlier still. A check queued before `noticed` that waited its turn
    /// past it counts.
    async fn ended_since(
        &self,
        condition: RepositoryCondition,
        alias: &RepositoryAlias,
        key: RepositoryKey<'_>,
        noticed: &Noticed,
    ) -> Result<bool, StatusError> {
        let Some(noticed_at) = noticed.at else {
            return Ok(false);
        };
        let mut after = None;
        loop {
            let page = self
                .list(HistoryQuery {
                    plan: None,
                    runs: Some(RunsOf {
                        repository: alias.clone(),
                        kind: OperationKind::Check,
                    }),
                    after,
                    limit: PageSize::new(PAGE),
                    since: None,
                    until: None,
                })
                .await?;
            for record in &page.operations {
                if ends(condition, record, key, noticed) {
                    return Ok(true);
                }
                if record
                    .started_at
                    .is_some_and(|started| started <= noticed_at)
                {
                    return Ok(false);
                }
            }
            match page.next {
                Some(next) => after = Some(next),
                None => return Ok(false),
            }
        }
    }

    /// `repository`'s last check that ran to its end, however far back the
    /// log holds it, and when its newest check, whatever its end, was
    /// queued. Only its checks are read: first its newest
    /// [`FIRST_CHECKS`], as the last check is most often among them, then
    /// a page at a time.
    async fn checks(&self, repository: &RepositoryAlias) -> Result<Checks, StatusError> {
        let mut checks = Checks::default();
        let mut after = None;
        loop {
            let rows = if after.is_none() { FIRST_CHECKS } else { PAGE };
            let page = self
                .list(HistoryQuery {
                    plan: None,
                    runs: Some(RunsOf {
                        repository: repository.clone(),
                        kind: OperationKind::Check,
                    }),
                    after,
                    limit: PageSize::new(rows),
                    since: None,
                    until: None,
                })
                .await?;
            if after.is_none() {
                checks.newest = page.operations.first().map(|record| record.queued_at);
            }
            checks.last = page.operations.iter().find_map(ran_to_its_end);
            match page.next {
                Some(next) if checks.last.is_none() => after = Some(next),
                _ => return Ok(checks),
            }
        }
    }

    /// `repository`'s prunes since its oldest skipped scheduled prune kept,
    /// `oldest` (#2447): when the last that wasn't refused before it ran,
    /// whatever its end, was queued, what its skips are counted from, and
    /// how many scheduled prunes were refused before they ran, queued after
    /// it. A person's prune refused before it ran is neither. Nothing
    /// queued before `oldest` counts, so a schedule added again, or
    /// maintenance come back, starts with none (decision 184, point 3).
    ///
    /// Its prunes are read newest ID first, first its newest
    /// [`FIRST_PRUNES`], as the newest most often ran, then a page at a
    /// time. An ID is made before its prune is queued, and a scheduled
    /// prune waits for backups or a run going before it is, so one may be
    /// queued after a person's prune with a later ID: the IDs don't order
    /// the times queued. So the times decide: the last run is the one
    /// queued last on the pages read, a refusal counts when queued after
    /// it, and a refusal queued before `oldest` stops nothing. Reading
    /// stops at the end of the page where a run is met, or of a page all
    /// queued before `oldest`. A prune queued later than one with a later
    /// ID on an earlier page still escapes it: a person's prunes would
    /// have to fill the rest of a page while it waited.
    async fn prunes_since(
        &self,
        repository: &RepositoryAlias,
        oldest: Timestamp,
    ) -> Result<RunsSince, StatusError> {
        let mut last_run = None;
        let mut refusals = Vec::new();
        let mut after = None;
        loop {
            let rows = if after.is_none() { FIRST_PRUNES } else { PAGE };
            let page = self
                .list(HistoryQuery {
                    plan: None,
                    runs: Some(RunsOf {
                        repository: repository.clone(),
                        kind: OperationKind::Prune,
                    }),
                    after,
                    limit: PageSize::new(rows),
                    since: None,
                    until: None,
                })
                .await?;
            for record in &page.operations {
                if !refused_before_it_ran(record) {
                    last_run = last_run.max(Some(record.queued_at));
                } else if record.queued_at >= oldest
                    && matches!(record.trigger, Trigger::Schedule | Trigger::CatchUp)
                {
                    refusals.push(record.queued_at);
                }
            }
            let settled = last_run.is_some()
                || page
                    .operations
                    .iter()
                    .all(|record| record.queued_at < oldest);
            match page.next {
                Some(next) if !settled => after = Some(next),
                _ => break,
            }
        }
        let refused = refusals
            .iter()
            .filter(|at| last_run.is_none_or(|run| **at > run))
            .count();
        Ok(RunsSince { last_run, refused })
    }

    /// `plan` as it stands at `now`; `scheduled` is when it was first
    /// scheduled, when the scheduler keeps it.
    async fn standing(
        &self,
        plan: &Plan,
        planned: Option<&PlannedRun>,
        now: Timestamp,
    ) -> Result<PlanStanding, StatusError> {
        let mut page = self.page(Some(&plan.id), None).await?;
        // A backup that hasn't ended is among the newest: the overlap policy
        // runs one of a plan's backups at a time, with at most one waiting.
        let activity = PlanActivity::of(
            page.operations
                .iter()
                .filter(|record| record.kind == OperationKind::Backup)
                .map(|record| &record.status),
        );
        // A backup waiting on a keyring that stayed locked past a scheduled
        // run's bound makes up for nothing until the keyring is unlocked
        // (decision 135, #1398): it isn't the plan's last run either, so the
        // run refused at that bound is, and the plan needs attention for it
        // as for any failed run, here and on its hub (decision 198).
        let waited_out = activity == PlanActivity::Waiting
            && waited_out_a_locked_keyring(
                page.operations
                    .iter()
                    .filter(|record| record.kind == OperationKind::Backup),
            );
        let last = page
            .operations
            .iter()
            .find(|record| {
                !waited_out
                    || record.kind != OperationKind::Backup
                    || record.status != OperationStatus::Queued
            })
            .cloned();
        // Back through the plan's history, a page at a time, until a
        // successful backup: a run of failures however long doesn't hide it.
        // The newest backup that ran to an end is that one or newer, so it is
        // met on the way.
        let mut last_end = None;
        let found = loop {
            if last_end.is_none() {
                last_end = page
                    .operations
                    .iter()
                    .filter(|record| record.kind == OperationKind::Backup)
                    .find_map(|record| BackupEnd::of(&record.status));
            }
            if let Some(record) = page.operations.iter().find(|record| is_success(record)) {
                break Some(record.clone());
            }
            let Some(next) = page.next else { break None };
            page = self.page(Some(&plan.id), Some(next)).await?;
        };
        let last_success = found.map(|record| LastSuccess {
            ago: now.duration_since(record.finished_at.unwrap_or(record.queued_at)),
            operation: record,
        });
        // Counted from its last successful backup, from when it was queued
        // to when it ended (an interval's moments run on from the first, a
        // run still going at a moment stands in for that moment's run), or
        // from when it was first scheduled, whichever is later: no run was
        // due before the plan had a schedule (decision 243; decision 198,
        // point 3). A scheduled plan with neither, one the scheduler keeps no
        // planned run for yet or whose planned runs can't be read, still
        // counts and fails closed: it has no grace left, so its instant is
        // one long past that never moves, rather than one counted from now
        // that would stay ahead of the clock. It isn't overdue (§3.1), which
        // needs a time to count from.
        let since = OverdueCount {
            succeeded: last_success.as_ref().map(LastSuccess::counted_from),
            scheduled: planned.map(|run| run.since),
        }
        .counted_from();
        let cadence = match (plan.schedule.as_ref(), since) {
            (Some(schedule), Some(since)) => PlanCadence::Scheduled {
                overdue_at: schedule.overdue_at(&self.zone, since),
            },
            (Some(_), None) => PlanCadence::Scheduled {
                overdue_at: Some(Timestamp::UNIX_EPOCH),
            },
            (None, _) => PlanCadence::Unscheduled,
        };
        // A plan whose own backup waits or runs isn't overdue while it does,
        // as coverage holds it off (decision 198, point 3): that run is the
        // one making up for the missed one; one waiting on a keyring past a
        // scheduled run's bound holds it off no longer (above).
        let overdue = since.is_some()
            && (activity == PlanActivity::Idle || waited_out)
            && matches!(
                cadence,
                PlanCadence::Scheduled { overdue_at: Some(at) } if at <= now
            );
        let schedule = match (&plan.schedule, overdue) {
            (None, _) => ScheduleStanding::Unscheduled,
            (Some(_), true) => ScheduleStanding::Overdue,
            (Some(_), false) => ScheduleStanding::OnTime,
        };
        Ok(PlanStanding {
            plan: plan.id.clone(),
            last,
            last_success,
            overdue,
            cadence,
            next_run: planned.map(|run| run.at),
            state: PlanState::of(schedule, last_end),
            activity,
        })
    }

    /// The configured repositories whose newest operation that tells of
    /// reading them couldn't, in alias order. It starts from `newest`, the
    /// agent's newest page, and goes back through the log a page at a time
    /// until every configured repository has been told of, or the log ends.
    async fn unreadable(
        &self,
        config: &AgentConfig,
        newest: HistoryPage,
    ) -> Result<Vec<UnreadableRepository>, StatusError> {
        let mut told = Told::new(config);
        let mut page = newest;
        loop {
            told.take(&page.operations);
            let Some(next) = page.next.filter(|_| !told.complete()) else {
                break;
            };
            page = self.page(None, Some(next)).await?;
        }
        Ok(told.unreadable())
    }
}

/// Whether this machine is covered at `now` (decision 198): its plans, as
/// it tells a hub of them, and its repositories' scheduled runs skipped in
/// a row, read as a machine online with no approval to wait for.
fn own_coverage(
    plans: &[PlanStanding],
    maintained: &[MaintainedRepository],
    now: Timestamp,
) -> Coverage {
    let plans: Vec<CoveredPlan> = plans
        .iter()
        .map(|standing| CoveredPlan {
            plan: standing.plan.clone(),
            cadence: standing.cadence,
            last: standing
                .last
                .as_ref()
                .map(|last| LastRunOutcome::of(&last.status)),
            last_success: standing.last_success.as_ref().map(LastSuccess::ended_at),
        })
        .collect();
    let skips: Vec<ReportedSkips> = maintained
        .iter()
        .flat_map(|repository| repository.skipped_in_a_row.iter().cloned())
        .filter_map(ReportedSkips::of)
        .collect();
    coverage(
        &CoveredMachine {
            approved_at: None,
            online: true,
            plans: Some(&plans),
            skips: &skips,
        },
        now,
    )
}

/// `coverage` on the wire (decision 198), its times RFC 3339: what the
/// status answer and the hub's dashboard carry.
pub fn coverage_dto(coverage: &Coverage) -> api::CoverageDto {
    api::CoverageDto {
        attention: coverage.attention.as_ref().map(attention_dto),
        last_good_backup: coverage
            .last_good_backup
            .as_ref()
            .map(|last| api::LastGoodBackupDto {
                plan: last.plan.as_str().to_owned(),
                at: last.at.map(|at| at.to_string()),
                named: last.named,
            }),
        review_at: coverage.review_at.map(|at| at.to_string()),
    }
}

/// `untold_failures` on the wire (#1730): the plans by their IDs.
pub fn untold_failures_dto(untold: &Untold) -> api::UntoldFailuresDto {
    match untold {
        Untold::NoScheduledPlan => api::UntoldFailuresDto::NoScheduledPlan,
        Untold::Covered => api::UntoldFailuresDto::Covered,
        Untold::Untold { plans, every } => api::UntoldFailuresDto::Untold {
            plans: plans.iter().map(|plan| plan.as_str().to_owned()).collect(),
            every: *every,
        },
        Untold::KeyringWhileLoggedOut { plans } => api::UntoldFailuresDto::KeyringWhileLoggedOut {
            plans: plans.iter().map(|plan| plan.as_str().to_owned()).collect(),
        },
    }
}

/// A plan's state on the wire (decision 243).
pub fn plan_state_dto(state: PlanState) -> api::PlanStateDto {
    match state {
        PlanState::Failed => api::PlanStateDto::Failed,
        PlanState::Overdue => api::PlanStateDto::Overdue,
        PlanState::BackedUpWithWarnings => api::PlanStateDto::BackedUpWithWarnings,
        PlanState::NeverRun => api::PlanStateDto::NeverRun,
        PlanState::NoSchedule => api::PlanStateDto::NoSchedule,
        PlanState::Ok => api::PlanStateDto::Ok,
    }
}

/// Whether a backup of a plan is running or waiting its turn, on the wire.
pub fn plan_activity_dto(activity: PlanActivity) -> api::PlanActivityDto {
    match activity {
        PlanActivity::Idle => api::PlanActivityDto::Idle,
        PlanActivity::Waiting => api::PlanActivityDto::Waiting,
        PlanActivity::Running => api::PlanActivityDto::Running,
    }
}

/// Why a machine needs attention, on the wire.
fn attention_dto(attention: &Attention) -> api::AttentionDto {
    match attention {
        Attention::NotReported => api::AttentionDto::NotReported,
        Attention::NoPlans => api::AttentionDto::NoPlans,
        Attention::Failed { plan } => api::AttentionDto::Failed {
            plan: plan.as_str().to_owned(),
        },
        Attention::NoBackupYet { plan, scheduled } => api::AttentionDto::NoBackupYet {
            plan: plan.as_str().to_owned(),
            scheduled: *scheduled,
        },
        Attention::Overdue {
            plan,
            last_success,
            scheduled,
        } => api::AttentionDto::Overdue {
            plan: plan.as_str().to_owned(),
            last_success: last_success.to_string(),
            scheduled: *scheduled,
        },
        Attention::PastDue { plan, due } => api::AttentionDto::PastDue {
            plan: plan.as_str().to_owned(),
            due: due.to_string(),
        },
        Attention::Skipped(skips) => api::AttentionDto::Skipped {
            repository: skips.repository.as_str().to_owned(),
            kind: match skips.kind {
                ScheduledMaintenance::Check => api::ScheduledMaintenanceDto::Check,
                ScheduledMaintenance::Prune => api::ScheduledMaintenanceDto::Prune,
            },
        },
    }
}

/// The repositories that need attention on the wire (§16, decision 231):
/// what the status answer carries, and the hub's own card reads.
pub fn repository_attention_dto(
    attention: &[RepositoryAttention],
) -> Vec<api::RepositoryAttentionDto> {
    attention
        .iter()
        .map(|attention| api::RepositoryAttentionDto {
            repository: attention.repository.as_str().to_owned(),
            repository_id: attention.id.as_ref().map(|id| id.as_str().to_owned()),
            condition: match attention.condition {
                RepositoryCondition::IndexIncomplete => {
                    api::RepositoryConditionDto::IndexIncomplete
                }
                RepositoryCondition::PacksMissing => api::RepositoryConditionDto::PacksMissing,
                RepositoryCondition::ResticWriting(_) => api::RepositoryConditionDto::ResticWriting,
            },
            clears_here: attention.clears_here,
            restic_locks_unseen: matches!(
                attention.condition,
                RepositoryCondition::ResticWriting(ResticWriting { locks_unseen: true })
            ),
        })
        .collect()
}

/// Whether `record` is a check of `repository` that ended `condition`
/// since `noticed` (§16, decisions 223 and 231): it began after then and
/// ran to its end, and then:
/// - an incomplete index (#2232): it walked every snapshot's tree and
///   found no data no index file lists. A check whose walk stopped read no
///   pack data and may have left damage out, so it never counts, whatever
///   it read;
/// - pack files missing (#2234): it counted none gone from storage or of
///   another size. The pack files are listed before the walk through the
///   trees, so a walk that stopped still counted them all; a check
///   recorded before they were counted says nothing of them.
///
/// A check that failed or was canceled has no result and never counts. A
/// check that names a repository other than the one the noticing
/// operation named, where both named one, checked something else under
/// the alias and never counts. Nothing ends since an operation still
/// running noticed it.
fn ends(
    condition: RepositoryCondition,
    record: &OperationRecord,
    key: RepositoryKey<'_>,
    noticed: &Noticed,
) -> bool {
    let Some(EngineResult::Check(summary)) = &record.result else {
        return false;
    };
    // The repository the check opened, as its result says: a maintenance
    // check of an entry that records no ID names none in its target.
    let same_repository = noticed
        .repository
        .as_ref()
        .is_none_or(|noticed| *noticed == summary.repository);
    record.names(key)
        && same_repository
        && record
            .started_at
            .zip(noticed.at)
            .is_some_and(|(started, noticed)| started > noticed)
        && matches!(
            record.status,
            OperationStatus::Succeeded | OperationStatus::SucceededWithWarnings
        )
        && match condition {
            RepositoryCondition::IndexIncomplete => {
                summary.index.trees_walked && summary.index.incomplete == 0
            }
            RepositoryCondition::PacksMissing => summary.index.packs_missing == Some(0),
            // Only a scheduled prune ends it (decision 255, point 11).
            RepositoryCondition::ResticWriting(_) => false,
        }
}

/// The run `plan`'s overdue instant counts from: its last successful backup,
/// however far back `operations` holds it.
pub(crate) async fn last_success(
    operations: &dyn OperationStore,
    plan: &PlanId,
) -> Result<Option<CountedFrom>, StoreError> {
    let mut after = None;
    loop {
        let page = operations
            .list(&HistoryQuery {
                plan: Some(plan.clone()),
                runs: None,
                after,
                limit: PageSize::new(PAGE),
                since: None,
                until: None,
            })
            .await?;
        if let Some(record) = page.operations.iter().find(|record| is_success(record)) {
            return Ok(Some(counted_from(record)));
        }
        let Some(next) = page.next else {
            return Ok(None);
        };
        after = Some(next);
    }
}

/// Whether `record` is a successful backup, with warnings or without.
fn is_success(record: &OperationRecord) -> bool {
    record.kind == OperationKind::Backup
        && matches!(
            record.status,
            OperationStatus::Succeeded | OperationStatus::SucceededWithWarnings
        )
}

/// What the operations read so far tell of each configured repository: the
/// newest operation that tells of reading it, and whether it couldn't. An
/// operation's repository is the alias it recorded, or else its plan's
/// repository as the configuration names it now.
struct Told<'a> {
    config: &'a AgentConfig,
    told: BTreeMap<RepositoryAlias, Option<OperationRecord>>,
}

impl<'a> Told<'a> {
    fn new(config: &'a AgentConfig) -> Self {
        Self {
            config,
            told: BTreeMap::new(),
        }
    }

    /// Reads `records`, newest first, and older than any read before.
    fn take(&mut self, records: &[OperationRecord]) {
        for record in records {
            let Some(reading) = record.status.repository_reading() else {
                continue;
            };
            let repository = record.repository_alias.as_ref().or_else(|| {
                let plan = record.target.plan.as_ref()?;
                self.config
                    .plans()
                    .iter()
                    .find(|configured| &configured.id == plan)
                    .map(|configured| &configured.repository)
            });
            let Some(repository) = repository else {
                continue;
            };
            if !self.config.repositories().contains_key(repository) {
                continue;
            }
            self.told
                .entry(repository.clone())
                .or_insert((reading == RepositoryReading::Unreadable).then(|| record.clone()));
        }
    }

    /// Whether every configured repository has been told of.
    fn complete(&self) -> bool {
        self.told.len() == self.config.repositories().len()
    }

    fn unreadable(self) -> Vec<UnreadableRepository> {
        self.told
            .into_iter()
            .filter_map(|(repository, operation)| {
                operation.map(|operation| UnreadableRepository {
                    repository,
                    operation,
                })
            })
            .collect()
    }
}

/// A repository's checks as the summary reads them: its last check that ran
/// to its end, and when its newest check, whatever its end, was queued.
#[derive(Default)]
struct Checks {
    last: Option<LastCheck>,
    newest: Option<Timestamp>,
}

/// A repository's runs of one kind since its last that wasn't refused
/// before it ran: when that one was queued, and how many were refused
/// before they ran after it.
#[derive(Default)]
struct RunsSince {
    last_run: Option<Timestamp>,
    refused: usize,
}

/// Whether, among `backups` newest first that ran to an end, one the
/// schedule started — on time, to catch up, or owed by a stop — was refused
/// because the keyring holding its password was locked, with no success of
/// any trigger since. Such a run waited for the keyring until its bound,
/// the plan's next run, or couldn't wait at all (decision 135), so a backup
/// of the plan waiting now waits on the same keyring (#1398). A success,
/// started by hand or not, shows the keyring was unlocked since; a retry or
/// a run started by hand that failed never waits, so it says nothing of a
/// bound and is passed over; a scheduled run that failed otherwise ran.
fn waited_out_a_locked_keyring<'a>(backups: impl IntoIterator<Item = &'a OperationRecord>) -> bool {
    backups
        .into_iter()
        .filter(|record| BackupEnd::of(&record.status).is_some())
        .find(|record| {
            is_success(record)
                || matches!(
                    record.trigger,
                    Trigger::Schedule | Trigger::CatchUp | Trigger::Owed
                )
        })
        .is_some_and(|record| {
            matches!(
                &record.status,
                OperationStatus::Failed {
                    reason: FailureReason::SecretRefused {
                        refusal: domain::execution::refusal::SettingRefusal::SecretKeyringLocked { .. },
                        ..
                    }
                }
            )
        })
}

/// Whether `record` was refused at its turn or, for a prune while restic
/// writes, at its assessment (`TurnRefused`): nothing ran, so it is no run
/// that starts the skips in a row again (decision 184, point 3; #2447).
/// A run that failed before it started under its own code, such as a
/// secret refused or the turn's listing failing, is a failure that does,
/// told by its own notice.
fn refused_before_it_ran(record: &OperationRecord) -> bool {
    matches!(
        record.status,
        OperationStatus::Failed {
            reason: FailureReason::TurnRefused(_)
        }
    )
}

/// The check `record` is, when it ran to its end: what it read and found,
/// as its summary keeps them.
fn ran_to_its_end(record: &OperationRecord) -> Option<LastCheck> {
    // Only a check that succeeded has a summary: one that failed or was
    // canceled read nothing it could vouch for.
    let Some(EngineResult::Check(summary)) = &record.result else {
        return None;
    };
    Some(LastCheck {
        operation: record.id,
        finished_at: record.finished_at.unwrap_or(record.queued_at),
        read: summary.read,
        errors: summary.errors,
        warnings: summary.warnings,
    })
}
