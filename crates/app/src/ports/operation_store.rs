use async_trait::async_trait;
use domain::execution::locations::LocationsRecord;
use domain::execution::logged_entry::{LoggedEntry, RestoredTo};
use domain::execution::{
    FailureReason, Operation, OperationKind, OperationStatus, Target, Trigger, Warning,
    WarningKind, warning_kinds,
};
use domain::fleet::RepositoryCondition;
use domain::{OperationId, PlanId, RepositoryAlias, RepositoryId, Timestamp};

use crate::ports::EngineResult;

/// The most operations one page of history holds.
pub const MAX_PAGE_SIZE: usize = 200;

/// How many operations a page of history holds when the caller doesn't say.
pub const DEFAULT_PAGE_SIZE: usize = 50;

/// Keeps the operation log: every operation as it progresses, and the history
/// read from it (technical design §3.2 and §9).
///
/// Backups never depend on the log, so a store that fails never fails an
/// operation: [`RunOperation`](crate::execution::RunOperation) reports the
/// failure and carries on.
///
/// Contract (checked by `contract::operation_store`):
/// - [`save`](Self::save) stores an operation under its ID: the first call
///   adds it, and every later call replaces what was stored, warnings
///   included, so a save that failed is made good by the next one. It
///   refuses one thing: a running maintenance operation that would be a
///   second on its repository (an [`Unavailable`](StoreError::Unavailable)
///   error, with nothing changed).
/// - [`try_start`](Self::try_start) stores an operation that has just
///   started running as `save` does, and enforces I7: maintenance operations
///   on one repository run one at a time. It decides and stores in one
///   atomic step, so of any number of starts racing for a repository, through
///   any number of handles, exactly one wins; the others store nothing and
///   name the winner. A running maintenance operation that names its
///   repository holds it ([`OperationRecord::maintaining`]); nothing else
///   does, so a queued or finished one, a backup, an identify and a
///   diagnostic job are never refused and never make another operation wait.
///   The operation that holds a repository may start again.
/// - [`get`](Self::get) returns exactly what was last saved, as
///   [`OperationRecord::of`] describes it, with the warnings in the order the
///   operation recorded them. Times are kept to the millisecond.
/// - [`list`](Self::list) returns operations newest first, which is highest
///   ID first, because IDs are UUIDv7 and so ordered by time, only those of
///   the query's plan and of its repository's runs when it names them, at a
///   cost that grows with the operations listed, not with the whole log.
/// - [`ever_succeeded`](Self::ever_succeeded) says whether any operation of a
///   plan the log holds ended [`Succeeded`](OperationStatus::Succeeded) or
///   [`SucceededWithWarnings`](OperationStatus::SucceededWithWarnings), at a
///   cost that doesn't grow with the plan's history.
/// - A call may be dropped before it answers: a run drops the write that says
///   an operation is running when a cancel or the deadline comes first, and
///   one that stalls past [`SAVE_BOUND`](crate::log_write::SAVE_BOUND). Cut
///   short at any point, a call has stored all of what it would have or none
///   of it, and the calls after it work as they would have: nothing the
///   dropped call began holds them up. The contract suite has no runtime to
///   cut a call with, so the SQLite store's `cancellation` tests check this.
///   The caller is not told which of the two it got, so a caller that has no
///   one to end what the call stored doesn't drop it: a cut
///   [`try_start`](Self::try_start) may have stored a running maintenance
///   operation, which holds its repository (I7) with no run to end it.
/// - [`recover`](Self::recover) ends every running operation as failed, for
///   startup recovery, and returns the queued ones, oldest first, as one
///   step: all of the ends or none, nothing ever ended as succeeded, queued
///   and finished operations untouched, and a running maintenance operation
///   stops holding its repository (I7).
#[async_trait]
pub trait OperationStore: Send + Sync {
    /// Stores `operation`, and `result` when the engine reported one.
    async fn save(
        &self,
        operation: &Operation,
        result: Option<&EngineResult>,
    ) -> Result<(), StoreError>;

    /// Stores `operation`, which the caller has just moved to
    /// [`Running`](OperationStatus::Running), as [`save`](Self::save) would,
    /// unless it is a maintenance operation and another one is already
    /// running on its repository (I7): then nothing is stored and the answer
    /// is [`Start::Refused`], naming the one that is. An operation that isn't
    /// running is an [`Unavailable`](StoreError::Unavailable) error, with
    /// nothing stored.
    ///
    /// A use case that runs maintenance calls this before it starts the
    /// engine and fails closed: the engine starts on [`Start::Started`] only,
    /// not on a refusal and not on an error. An operation that names no
    /// repository holds none, so the use case must know the repository's ID
    /// first (an identify reports it). It doesn't drop the call: one dropped
    /// after the store committed it leaves the operation running with no run
    /// to end it, holding the repository until the next start's recovery
    /// ([`RunMaintenance::start`](crate::maintenance::RunMaintenance::start)).
    async fn try_start(&self, operation: &Operation) -> Result<Start, StoreError>;

    /// The maintenance operation running on `repository` that holds its I7
    /// slot, the one [`try_start`](Self::try_start) would refuse a second
    /// one for, or `None` when none is running. `None` for `repository`, one
    /// whose ID isn't known yet, asks about every repository: its ID may be
    /// the one a running operation names.
    async fn running_maintenance(
        &self,
        repository: Option<&RepositoryId>,
    ) -> Result<Option<OperationId>, StoreError>;

    /// The operation with its warnings, or `None` when no such operation was saved.
    async fn get(&self, id: OperationId) -> Result<Option<OperationDetail>, StoreError>;

    /// One page of history, newest first. The page ends at `query.limit`
    /// operations; [`HistoryPage::next`] says whether older ones remain.
    async fn list(&self, query: &HistoryQuery) -> Result<HistoryPage, StoreError>;

    /// Whether any operation of `plan` the log holds succeeded, with
    /// warnings or without. One lookup, whatever the size of the plan's
    /// history: the Repositories page asks it for each plan whose newest
    /// operation found no repository (decision 53).
    async fn ever_succeeded(&self, plan: &PlanId) -> Result<bool, StoreError>;

    /// When the operation that noticed `repository` in `condition` ended,
    /// and the repository ID it named, the one that ended last of those
    /// the log holds, or `None` when none did (§16, decisions 223 and
    /// 231), the operations
    /// [`OperationRecord::notices`] names. What it noticed is dated never
    /// before it noticed it: an operation still running, whose warning
    /// the log keeps before its ending hooks run, hasn't ended, and one
    /// that recovery ended with no finish time ended by the start that
    /// ended it. The status summary asks it of every repository at every
    /// read, so a store answers it from those operations alone, never from
    /// the whole log or its warnings.
    async fn noticed(
        &self,
        condition: RepositoryCondition,
        repository: RepositoryKey<'_>,
    ) -> Result<Option<Noticed>, StoreError>;

    /// The newest backup of `plan` the log shows as queued or running, or
    /// `None` when every backup of it finished. The hub asks it before it
    /// starts a run (#1464), so a store answers it without walking the
    /// plan's whole history when it can; this default pages
    /// [`list`](Self::list).
    async fn unfinished_backup(&self, plan: &PlanId) -> Result<Option<OperationId>, StoreError> {
        let mut after = None;
        loop {
            let query = HistoryQuery {
                plan: Some(plan.clone()),
                runs: None,
                after,
                limit: PageSize::DEFAULT,
                since: None,
                until: None,
            };
            let page = self.list(&query).await?;
            let found = page.operations.iter().find(|record| {
                record.kind == OperationKind::Backup && !record.status.is_finished()
            });
            if let Some(record) = found {
                return Ok(Some(record.id));
            }
            let Some(next) = page.next else {
                return Ok(None);
            };
            after = Some(next);
        }
    }

    /// Ends every operation the log shows as running as
    /// [`Failed`](OperationStatus::Failed) with `reason`, queues the run
    /// each one it ends is owed (decision 183), and returns the IDs of those
    /// it ended and of those owed a run, and the operations the log shows as
    /// queued, the owed runs among them, each oldest first, so that the
    /// caller can announce each one it ended that isn't owed a run. Startup
    /// recovery calls it before anything runs, when whatever still looks
    /// running was left by a process that stopped: a crash, a kill or a
    /// power cut. The queued ones are the persistent queue (§5): they never
    /// started, so the daemon runs them again (decision 73).
    ///
    /// It ends running ones where they stand: a started operation keeps its
    /// start time, warnings and target, and none gets a finish time, because
    /// when it ended is unknown; each keeps `owing.at`, the start's time, as
    /// the latest it can have ended by, which dates what it noticed
    /// ([`noticed`](Self::noticed)). It never ends one as
    /// succeeded, and leaves every queued and finished operation as it
    /// was. A running maintenance operation that held its repository (I7)
    /// stops holding it. A backup
    /// the schedule started that `reason` cuts off is owed a run
    /// ([`OwedRun::of`](domain::execution::owed::OwedRun::of)): it is queued
    /// at `owing.at` under an ID `owing.id` makes. All of it happens or none
    /// of it does, and a second call ends nothing more.
    ///
    /// Unlike every other use of this port, its caller doesn't carry on after
    /// an error: a daemon that can't end the running operations refuses to
    /// start, since a stale running maintenance operation would hold its
    /// repository for good.
    async fn recover(
        &self,
        reason: &FailureReason,
        owing: &Owing<'_>,
    ) -> Result<Recovered, StoreError>;
}

/// When the runs that operations cut off are owed are queued, and what
/// makes each one's ID (decision 183).
#[derive(Clone, Copy)]
pub struct Owing<'a> {
    /// When each owed run is queued: the stop's time, or the start's after
    /// a crash.
    pub at: Timestamp,
    /// Makes the ID of each owed run, in time order.
    pub id: &'a (dyn Fn() -> OperationId + Send + Sync),
}

impl std::fmt::Debug for Owing<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Owing")
            .field("at", &self.at)
            .finish_non_exhaustive()
    }
}

/// The answer of [`OperationStore::noticed`]: when the last operation that
/// noticed a repository's condition ended, and the repository ID it named,
/// if any. Asked by alias, that ID is what tells the noticed repository
/// from another the alias pointed at since (#2232).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Noticed {
    /// Its finish, or, for one recovery ended, when the start that ended
    /// it ran; `None` while one that noticed it still runs, as no check
    /// can be shown to have begun after it noticed it until it ends.
    pub at: Option<Timestamp>,
    pub repository: Option<RepositoryId>,
}

/// The repository a question of the log is about: by the ID its entry
/// recorded, or, for an entry that recorded none, by its alias, which only
/// the operations that record one (maintenance, restores, downloads,
/// backups) carry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RepositoryKey<'a> {
    Id(&'a RepositoryId),
    Alias(&'a RepositoryAlias),
}

/// What [`OperationStore::recover`] did and found.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Recovered {
    /// The operations it ended, by ID, oldest first.
    pub ended: Vec<OperationId>,
    /// The operations among `ended` that are owed a run, which it queued
    /// (decision 183), oldest first: the owed run's outcome is their
    /// report, so none is announced as it ends.
    pub owed: Vec<OperationId>,
    /// The operations the log shows as queued, oldest first.
    pub queued: Vec<OperationRecord>,
    /// Why each running row the log holds but couldn't read was left out of
    /// `ended`: it is ended all the same, but can't be named (§9 reads
    /// strictly), rather than refuse the start.
    pub unreadable_ended: Vec<StoreError>,
    /// Why each queued row the log holds but couldn't read was left out of
    /// `queued`: a queued row this build can't read stays queued as it is.
    pub unreadable_queued: Vec<StoreError>,
}

/// What [`OperationStore::try_start`] decided.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Start {
    /// The operation is stored as running. A maintenance operation now holds
    /// its repository.
    Started,
    /// Another maintenance operation, `running`, is running on the
    /// repository, so nothing was stored.
    Refused { running: OperationId },
}

/// Why the store couldn't do what it was asked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StoreError {
    /// The database couldn't be read or written, or the store refused the
    /// write under I7 (a `save` that would be a second running maintenance
    /// operation, a `try_start` of an operation that isn't running); the
    /// latter can't succeed until the holder ends, so it isn't worth
    /// retrying as is. `detail` is its own message.
    Unavailable { detail: String },
    /// A stored row isn't something this version wrote, so it can't be read
    /// back as an operation. `detail` names what was wrong with it.
    Corrupt { detail: String },
}

impl std::fmt::Display for StoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Debug::fmt(self, f)
    }
}

impl std::error::Error for StoreError {}

impl StoreError {
    /// A short code for the kind of failure, for a line of the daemon's log:
    /// it says what went wrong without the failure's own words, which nobody
    /// has checked for a value (I4).
    pub fn code(&self) -> &'static str {
        match self {
            Self::Unavailable { .. } => "store-unavailable",
            Self::Corrupt { .. } => "store-corrupt",
        }
    }
}

/// How many operations a page of history holds: always between 1 and
/// [`MAX_PAGE_SIZE`], whatever a caller asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PageSize(usize);

impl PageSize {
    pub const DEFAULT: Self = Self(DEFAULT_PAGE_SIZE);

    /// The page size asked for, raised to 1 or cut to [`MAX_PAGE_SIZE`] when
    /// it is outside that range.
    pub fn new(requested: usize) -> Self {
        Self(requested.clamp(1, MAX_PAGE_SIZE))
    }

    pub fn get(self) -> usize {
        self.0
    }
}

impl Default for PageSize {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// Which operations to list, and how many.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HistoryQuery {
    /// Only this plan's operations; `None` lists them all.
    pub plan: Option<PlanId>,
    /// Only one repository's operations of one kind; `None` lists every
    /// kind on every repository.
    pub runs: Option<RunsOf>,
    /// Only operations older than this one (IDs below it). The `next` of the
    /// previous page; it needn't name an operation that still exists.
    pub after: Option<OperationId>,
    pub limit: PageSize,
    /// Only operations queued at or after this instant (`since` is
    /// inclusive); `None` has no lower bound.
    pub since: Option<Timestamp>,
    /// Only operations queued before this instant (`until` is exclusive);
    /// `None` has no upper bound.
    pub until: Option<Timestamp>,
}

/// One repository's operations of one kind, by the alias each recorded:
/// what the status summary looks for a repository's last check and the
/// newest run of a kind in (decision 184, point 7).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunsOf {
    pub repository: RepositoryAlias,
    pub kind: OperationKind,
}

/// One page of history.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HistoryPage {
    /// Newest first.
    pub operations: Vec<OperationRecord>,
    /// Set when older operations remain: the last one of this page, to pass
    /// as [`HistoryQuery::after`].
    pub next: Option<OperationId>,
}

/// An operation as the log keeps it: what history lists.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OperationRecord {
    pub id: OperationId,
    pub kind: OperationKind,
    pub trigger: Trigger,
    pub target: Target,
    pub status: OperationStatus,
    /// Times are kept to the millisecond.
    pub queued_at: Timestamp,
    pub started_at: Option<Timestamp>,
    pub finished_at: Option<Timestamp>,
    /// Every warning the operation recorded, kept or not.
    pub warning_count: u64,
    /// The kinds of the warnings the log keeps (the first
    /// [`MAX_STORED_WARNINGS`](domain::execution::MAX_STORED_WARNINGS), and
    /// past them the first of each kind not kept yet), each once, in the
    /// order the first of each came (#508): every kind the operation met.
    pub warning_kinds: Vec<WarningKind>,
    /// What the engine reported when the operation succeeded.
    pub result: Option<EngineResult>,
    /// The alias of the repository a maintenance operation ran on, or a
    /// restore or a download read, as it stood when the log first wrote the
    /// run ([`Operation::repository_alias`]).
    pub repository_alias: Option<RepositoryAlias>,
    /// Every location of the entry as the run's choice saw it, for a
    /// repository reached at several ([`Operation::locations`], decision 80);
    /// `None` for every other operation.
    pub locations: Option<LocationsRecord>,
    /// The entry of a snapshot a restore or a download read
    /// ([`Operation::entry`], #847); `None` for every other operation.
    pub entry: Option<LoggedEntry>,
    /// Where a restore wrote what it restored ([`Operation::restored_to`],
    /// #813); `None` for every other operation.
    pub restored_to: Option<RestoredTo>,
}

impl OperationRecord {
    /// How the log describes `operation` and the engine's `result`: its
    /// times cut to the millisecond, the precision the log keeps.
    pub fn of(operation: &Operation, result: Option<&EngineResult>) -> Self {
        Self {
            id: operation.id(),
            kind: operation.kind(),
            trigger: operation.trigger().clone(),
            target: operation.target().clone(),
            status: operation.status().clone(),
            queued_at: to_millisecond(operation.queued_at()),
            started_at: operation.started_at().map(to_millisecond),
            finished_at: operation.finished_at().map(to_millisecond),
            warning_count: operation.warning_count(),
            warning_kinds: warning_kinds(operation.warnings()),
            result: result.cloned(),
            repository_alias: operation.repository_alias().cloned(),
            locations: operation.locations().cloned(),
            entry: operation.entry().cloned(),
            restored_to: operation.restored_to().cloned(),
        }
    }

    /// Whether this record is of `repository`: it names that ID, or, asked
    /// by alias, recorded that alias.
    pub fn names(&self, repository: RepositoryKey<'_>) -> bool {
        match repository {
            RepositoryKey::Id(id) => self.target.repository.as_ref() == Some(id),
            RepositoryKey::Alias(alias) => self.repository_alias.as_ref() == Some(alias),
        }
    }

    /// Whether this operation noticed its repository in `condition` (§16,
    /// decisions 223 and 231). An incomplete index: it recorded the warning
    /// `repository-index-incomplete` (a backup, a check), failed with that
    /// code (a restore, a download), or was refused as a prune over it
    /// (`prune-refused-repository-damaged`). Pack files missing (#2234): a
    /// check whose result counts one gone from storage or of another size,
    /// or a prune refused for one (`prune-refused-pack-missing`). Restic
    /// writing: never, as what scheduled prunes find of it is kept apart
    /// (decision 255).
    pub fn notices(&self, condition: RepositoryCondition) -> bool {
        match condition {
            RepositoryCondition::IndexIncomplete => {
                self.warning_kinds
                    .contains(&WarningKind::RepositoryIndexIncomplete)
                    || matches!(
                        &self.status,
                        OperationStatus::Failed {
                            reason: FailureReason::IndexIncomplete { .. }
                                | FailureReason::PruneRefusedDamaged { .. }
                        }
                    )
            }
            RepositoryCondition::PacksMissing => {
                matches!(
                    &self.result,
                    Some(EngineResult::Check(summary))
                        if summary.index.packs_missing.is_some_and(|count| count > 0)
                ) || matches!(
                    &self.status,
                    OperationStatus::Failed {
                        reason: FailureReason::PruneRefusedPackMissing { .. }
                    }
                )
            }
            // Judged by scheduled prunes, not read from the log.
            RepositoryCondition::ResticWriting(_) => false,
        }
    }

    /// The repository this record is running maintenance on: set for a
    /// running maintenance operation that names its repository, and `None`
    /// for everything else. A record that has one holds that repository, and
    /// no other maintenance operation may be running on it (I7).
    pub fn maintaining(&self) -> Option<&RepositoryId> {
        maintained_repository(self.kind, &self.status, &self.target)
    }

    /// The operation this record keeps, when it is queued: a queued
    /// operation has nothing but what the record holds, so it is the
    /// operation as it was queued, to run again after a restart (§5). `None`
    /// for an operation that started.
    pub fn queued_operation(&self) -> Option<Operation> {
        if self.status != OperationStatus::Queued {
            return None;
        }
        let operation = Operation::queue(
            self.id,
            self.kind,
            self.trigger.clone(),
            self.target.clone(),
            self.queued_at,
        );
        let operation = match &self.repository_alias {
            Some(alias) => operation.with_repository_alias(alias.clone()),
            None => operation,
        };
        let operation = match &self.entry {
            Some(entry) => operation.with_entry(entry.clone()),
            None => operation,
        };
        Some(match &self.restored_to {
            Some(restored_to) => operation.with_restored_to(restored_to.clone()),
            None => operation,
        })
    }
}

/// The repository an operation of this kind, status and target holds (I7):
/// the one a running maintenance operation names, and nothing otherwise. It
/// is [`OperationRecord::maintaining`] for a stored record, and lets a store
/// ask the same of an [`Operation`] without copying it into a record.
pub fn maintained_repository<'a>(
    kind: OperationKind,
    status: &OperationStatus,
    target: &'a Target,
) -> Option<&'a RepositoryId> {
    if kind.is_maintenance() && *status == OperationStatus::Running {
        target.repository.as_ref()
    } else {
        None
    }
}

/// `at` cut to the millisecond, never rounded up.
fn to_millisecond(at: Timestamp) -> Timestamp {
    // Every timestamp has a whole-millisecond count that is a timestamp
    // again; the fallback is for a range this can't leave.
    Timestamp::from_millisecond(at.as_millisecond()).unwrap_or(at)
}

/// One operation in full: its record and the warnings it kept.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OperationDetail {
    pub record: OperationRecord,
    /// In the order they were recorded. Only the first
    /// [`MAX_STORED_WARNINGS`](domain::execution::MAX_STORED_WARNINGS) are
    /// kept, and past them the first of each kind not kept yet:
    /// `record.warning_count` has the total.
    pub warnings: Vec<Warning>,
}
