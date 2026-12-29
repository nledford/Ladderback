//! Store adapter: the SQLite database behind the operation log and history
//! (technical design §8.3 and §9). Queries are checked at run time by the
//! contract suite, not at compile time (§8.2).

#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unimplemented,
    clippy::todo,
    clippy::unreachable
)]

mod agent_registry;
mod api_tokens;
mod baseline_copy;
mod codec;
mod commands;
mod copy;
mod daily_copy;
mod deletion_guard;
mod drive_flush;
mod error_args;
mod leases;
mod locations;
mod outbox;
mod ownership;
mod pairing_summary;
mod pre_update_copy;
mod proposals;
mod report;
mod row;
mod run_log;
mod sessions;
mod sql;
mod stats;
mod summary;

#[cfg(test)]
mod pool_tests;

use std::fmt::Display;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use app::ports::{
    EngineResult, HistoryPage, HistoryQuery, Noticed, OperationDetail, OperationStore, OverdueTold,
    Owing, PendingRetry, PlannedMaintenance, PlannedRun, Recovered, ReleaseCheck, RepositoryKey,
    ScheduleStore, Start, StoreError, maintained_repository,
};
use async_trait::async_trait;
use domain::execution::locations::LocationsRecord;
use domain::execution::logged_entry::{LoggedEntry, RestoredTo};
use domain::execution::owed::OwedRun;
use domain::execution::retry::RetryScheduled;
use domain::execution::skipped::{MAX_SKIPPED_KEPT, ScheduledRun, SkippedRun};
use domain::execution::{
    FailureReason, MAX_STORED_WARNINGS, Operation, OperationStatus, Trigger, warning_kinds,
};
use domain::fleet::RepositoryCondition;
use domain::planning::ScheduledMaintenance;
use domain::repository_activity::{ResticActivity, ResticJudgment, restic_writing};
use domain::{OperationId, PlanId, RepositoryAlias, RepositoryId, Timestamp};
use sqlx::migrate::{MigrateError, Migrator};
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous};
use sqlx::{Connection, SqliteConnection, SqlitePool};
use tokio::sync::{Mutex, RwLock, RwLockReadGuard};

pub use crate::baseline_copy::{BaselineCopy, CopyFailure, Dropped};
use crate::report::cap;
use crate::summary::Summary;

/// The migrations this build ships, embedded when the crate is compiled (§8.3).
static MIGRATOR: Migrator = sqlx::migrate!("../../../migrations");

/// The last migration a database holds of the set before the baseline
/// schema (§16, decision 165), found by the checksum sqlx recorded for that
/// set's first: `None` for a new database, or one the baseline made. It only
/// reads, so a database it finds is left as it was.
async fn old_set(pool: &SqlitePool) -> Result<Option<i64>, sqlx::Error> {
    let recorded: bool = sqlx::query_scalar(sql::HAS_MIGRATIONS)
        .fetch_one(pool)
        .await?;
    if !recorded {
        return Ok(None);
    }
    sqlx::query_scalar(sql::OLD_SET_VERSION)
        .bind(sql::OLD_SET_FIRST_CHECKSUM)
        .fetch_one(pool)
        .await
}

/// The highest migration the database records that this build doesn't
/// ship, as a newer version leaves: `None` when it records none. It only
/// reads, so the database is left as it was.
async fn newer(pool: &SqlitePool) -> Result<Option<i64>, sqlx::Error> {
    let recorded: bool = sqlx::query_scalar(sql::HAS_MIGRATIONS)
        .fetch_one(pool)
        .await?;
    if !recorded {
        return Ok(None);
    }
    let applied: Vec<i64> = sqlx::query_scalar(sql::APPLIED_MIGRATIONS)
        .fetch_all(pool)
        .await?;
    Ok(applied
        .into_iter()
        .rev()
        .find(|version| !MIGRATOR.iter().any(|shipped| shipped.version == *version)))
}

/// How long a statement waits for another connection's write lock.
const BUSY_TIMEOUT: Duration = Duration::from_secs(5);

/// How long a call waits for a free connection.
const ACQUIRE_TIMEOUT: Duration = Duration::from_secs(10);

/// Connections in the pool: enough for readers beside a writer, few enough
/// that a burst of calls queues instead of piling locks on the file.
const MAX_CONNECTIONS: u32 = 4;

/// The most warnings the log stores for one operation: the first
/// [`MAX_STORED_WARNINGS`], then the first of each kind past them, every
/// kind and [`WarningKind::Other`](domain::execution::WarningKind::Other),
/// as the operation keeps them (invariant I11, decision 223).
const MOST_STORED_WARNINGS: usize = MAX_STORED_WARNINGS + codec::WARNING_KINDS.len() + 1;

/// Why the database couldn't be opened.
#[derive(Debug)]
pub enum OpenError {
    /// The file can't be created or opened as a database. `detail` is SQLite's own message.
    Database { detail: String },
    /// The database was written by a newer version: it holds a migration this
    /// build doesn't know. Opening it would risk its data. `copy` is the
    /// newest copy a newer version kept beside it before its update that
    /// this build can open, if there is one (#1474).
    NewerSchema { version: i64, copy: Option<PathBuf> },
    /// The copy of the database kept before this build's migrations
    /// (#1474), at `copy`, couldn't be written, for the `detail` said, in
    /// SQLite's or the operating system's words. No migration was applied,
    /// so the database is left as it was.
    PreUpdateCopy { copy: PathBuf, detail: String },
    /// The database was written by a version before the baseline schema
    /// (§16, decision 165), and its migrations are not ones a release
    /// shipped (decision 170): a checksum that doesn't match, a gap, or one
    /// that never finished, through `version`. The store can't copy it into
    /// the baseline, so it is left as it was.
    OldSchema { version: i64 },
    /// A migration this build ships failed or doesn't match the one applied.
    Migration { detail: String },
    /// A log the migrations before the baseline left at `version`, one of
    /// those a release shipped, that couldn't be copied into the baseline,
    /// for the `cause` said. The log is left as it was (decision 170).
    BaselineCopy { version: i64, cause: CopyFailure },
    /// A log the migrations before the baseline left at `version`, which
    /// [`SqliteStore::open`] never copies: only
    /// [`SqliteStore::copy_into_baseline`] does, for a process that holds
    /// the data folder (decision 170). It is left as it was.
    BeforeBaseline { version: i64 },
    /// A log the migrations before the baseline left at `version` that
    /// another program was reading when the copy began, so its
    /// write-ahead log couldn't be checkpointed into it (decision 170). It
    /// is left as it was, and the next copy tries again.
    LogInUse { version: i64 },
}

impl std::fmt::Display for OpenError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Debug::fmt(self, f)
    }
}

impl std::error::Error for OpenError {}

/// The operation log in one SQLite file, in WAL mode.
///
/// A few connections serve concurrent calls, and readers never wait for a
/// writer. A write takes the database's write lock first and waits up to five
/// seconds for it; a call that can't get a connection or the lock in time is
/// [`StoreError::Unavailable`], never a hang. A commit is on the disk before
/// the call returns (`synchronous = FULL`), so what a caller acts on, a
/// lease the hub grants or one a machine lets go of, survives an
/// operating-system crash, and a power cut except on macOS, where it can
/// still be in the drive's own cache (I1; §16, decision 164).
#[derive(Debug)]
pub struct SqliteStore {
    pool: SqlitePool,
    /// The database's file, which the daily copy is taken beside (§9).
    path: PathBuf,
    /// Held shared by each call for as long as it uses the database, and
    /// alone by [`SqliteStore::close`], which so waits for the calls in flight.
    calls: Arc<RwLock<()>>,
    /// Held by each copy of the database for as long as it runs, so copies
    /// asked for at once, by the daily copy's loop and the backups of the
    /// data folder, are taken one after the other: they share one work
    /// file (§16, decisions 174 and 192).
    /// Each copy runs on a task of its own that holds it, and its call,
    /// to its end, even once its caller stops waiting.
    copies: Arc<Mutex<()>>,
}

impl SqliteStore {
    /// Opens the database at `path`, creating it when missing, and brings its
    /// schema up to date.
    ///
    /// The directory must exist: the data directory is the caller's to create.
    /// A database that holds a migration this build doesn't ship, because a
    /// newer version wrote it, is refused with [`OpenError::NewerSchema`] and
    /// left as it was, naming the newest copy a newer version kept before
    /// its update that this build can open. So is one the migrations before
    /// the baseline schema left, with [`OpenError::BeforeBaseline`]: the
    /// open never copies it (decision 170). Before it applies a migration to
    /// a database that holds one, it keeps a copy of the database as it was
    /// beside it, and applies none when it can't, with
    /// [`OpenError::PreUpdateCopy`] (#1474). A failed open leaves no
    /// connection behind.
    pub async fn open(path: &Path) -> Result<Self, OpenError> {
        let pool = connect(path).await?;
        match old_set(&pool).await {
            Ok(None) => {}
            Ok(Some(version)) => {
                pool.close().await;
                return Err(OpenError::BeforeBaseline { version });
            }
            Err(error) => {
                pool.close().await;
                return Err(OpenError::Migration {
                    detail: cap(error.to_string()),
                });
            }
        }
        let migrated = match pre_update_copy::keep(&pool, path).await {
            Ok(()) => migrate(&pool, path).await,
            Err(error) => Err(error),
        };
        if let Err(error) = migrated {
            pool.close().await;
            return Err(error);
        }
        Ok(Self {
            pool,
            path: path.to_owned(),
            calls: Arc::new(RwLock::new(())),
            copies: Arc::new(Mutex::new(())),
        })
    }

    /// Opens the database at `path` without migrating it: `ladderback
    /// pair` while another Ladderback holds the data folder, which may be
    /// an older daemon reading the schema it knows (I1, #2214). A database
    /// a newer version wrote, or one from before the baseline, is refused
    /// as [`open_read_only`](Self::open_read_only) refuses it; one from an
    /// older version opens as it is, and a table it lacks fails to read.
    pub async fn open_unmigrated(path: &Path) -> Result<Self, OpenError> {
        let pool = connect(path).await?;
        if let Some(refused) = refused(&pool, path).await {
            pool.close().await;
            return Err(refused);
        }
        Ok(Self {
            pool,
            path: path.to_owned(),
            calls: Arc::new(RwLock::new(())),
            copies: Arc::new(Mutex::new(())),
        })
    }

    /// Opens the database at `path` to read alone: it is never created,
    /// migrated or written, and a write through it fails. `hub-recover`
    /// reads with it whether the hub's registry was ever used, under the
    /// data folder's lock, before it decides how to check the seed (§16,
    /// decision 185, "What counts as empty"). A log the migrations before
    /// the baseline left is refused with [`OpenError::BeforeBaseline`], and
    /// one a newer version wrote, which holds a migration this build
    /// doesn't ship, with [`OpenError::NewerSchema`], as [`open`](Self::open)
    /// refuses it: its tables may not be the ones this build reads.
    pub async fn open_read_only(path: &Path) -> Result<Self, OpenError> {
        let options = SqliteConnectOptions::new()
            .filename(path)
            .read_only(true)
            .busy_timeout(BUSY_TIMEOUT);
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(options)
            .await
            .map_err(|error| OpenError::Database {
                detail: cap(error.to_string()),
            })?;
        let refused = refused(&pool, path).await;
        if let Some(refused) = refused {
            pool.close().await;
            return Err(refused);
        }
        Ok(Self {
            pool,
            path: path.to_owned(),
            calls: Arc::new(RwLock::new(())),
            copies: Arc::new(Mutex::new(())),
        })
    }

    /// Whether the database at `path` is one the migrations before the
    /// baseline schema left, which [`copy_into_baseline`] would copy or
    /// refuse: `false` when there is no file. It only reads, so a command
    /// that runs without the data folder's lock asks it before it takes
    /// the lock (decision 170).
    ///
    /// [`copy_into_baseline`]: Self::copy_into_baseline
    pub async fn needs_copy(path: &Path) -> Result<bool, OpenError> {
        if !path.try_exists().map_err(database)? {
            return Ok(false);
        }
        baseline_copy::is_old(path).await.map_err(database)
    }

    /// Copies the database at `path` into the baseline schema when the
    /// migrations before the baseline left it at ones a release shipped,
    /// keeping the old one beside it, and says what it did; `None` when
    /// there is no such database (§16, decision 170). Any other log of
    /// that set is refused with [`OpenError::OldSchema`], and one that
    /// can't be copied with [`OpenError::BaselineCopy`]; either is left as
    /// it was.
    ///
    /// The copy replaces the file, so only a caller that holds the data
    /// folder's lock calls it: no other process may have the log open.
    pub async fn copy_into_baseline(path: &Path) -> Result<Option<BaselineCopy>, OpenError> {
        if !path.try_exists().map_err(database)? {
            return Ok(None);
        }
        baseline_copy::copy(path).await
    }

    /// Closes the pool once the calls in flight, reads and writes, have
    /// ended: a write that was in flight has committed or failed by the time
    /// it returns, and no connection to the file is left open, short of one
    /// sqlx gave up on closing: a close that took over five seconds, or a
    /// connection it found broken. A call made after it, or while it waits,
    /// is [`StoreError::Unavailable`].
    ///
    /// sqlx hands a connection back to the pool in a task of its own once
    /// its call has ended, and its `Pool::close` waits for those tasks too,
    /// so none outlives `close` (#174). The store still waits for its calls
    /// itself rather than leave that to the pool: a call made before `close`
    /// that is still waiting for a free connection ends as it would have,
    /// where the pool alone would refuse it once closing began.
    pub async fn close(&self) {
        let _alone = self.calls.write().await;
        self.pool.close().await;
    }

    /// Ends every operation the log shows as running as failed with
    /// `reason`, finished at `at`, and closes as [`close`](Self::close)
    /// does: the daemon's orderly stop, once its workers have stopped
    /// (decision 92). It returns how many it ended.
    ///
    /// It waits for the calls in flight first, so an end a run was writing
    /// lands before it and is kept; a call made after it is refused, so no
    /// write lands between the ends and the close. The ends are one
    /// transaction, as recovery's are: all or none. On an error none was
    /// ended, the log is closed all the same, and the next start ends them
    /// as after a crash. A future dropped before it returns, as a stop
    /// given up at its bound drops it, ends none unless the transaction had
    /// committed. Queued and finished operations are left as they were, and
    /// a running maintenance operation stops holding its repository (I7).
    /// A backup the schedule started that the stop cuts off is owed a run,
    /// queued in the same transaction at `owing.at`, the stop's time, under
    /// an ID `owing.id` makes (decision 183).
    pub async fn close_ending_running(
        &self,
        reason: &FailureReason,
        owing: &Owing<'_>,
    ) -> Result<usize, StoreError> {
        let _alone = self.calls.write().await;
        let ended = self.end_running_alone(reason, owing).await;
        self.pool.close().await;
        ended
    }

    /// The ends of [`close_ending_running`](Self::close_ending_running),
    /// committed or rolled back, for a caller that holds the store alone.
    async fn end_running_alone(
        &self,
        reason: &FailureReason,
        owing: &Owing<'_>,
    ) -> Result<usize, StoreError> {
        let mut conn = self.pool.acquire().await.map_err(unavailable)?;
        let mut tx = conn
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(unavailable)?;
        let (ended, _) = fail_running_owing(&mut tx, reason, Some(owing.at), owing).await?;
        tx.commit().await.map_err(unavailable)?;
        Ok(ended.len())
    }

    /// The store, held for one call until it has done with the database.
    /// Once `close` waits, a new call waits behind it and then finds the
    /// pool closed: the lock is fair, so calls can't keep `close` waiting.
    async fn call(&self) -> RwLockReadGuard<'_, ()> {
        self.calls.read().await
    }
}

/// A database that can't be read, in SQLite's or the system's words.
fn database(error: impl Display) -> OpenError {
    OpenError::Database {
        detail: cap(error.to_string()),
    }
}

/// Brings the schema of the database at `path` up to date (§8.3), and
/// records that an update's migrations are through (#1474).
async fn migrate(pool: &SqlitePool, path: &Path) -> Result<(), OpenError> {
    MIGRATOR.run(pool).await.map_err(|error| match error {
        MigrateError::VersionMissing(version) => OpenError::NewerSchema {
            version,
            copy: pre_update_copy::readable(path),
        },
        other => OpenError::Migration {
            detail: cap(other.to_string()),
        },
    })?;
    pre_update_copy::migrated(path);
    Ok(())
}

/// The pool on the database at `path`, created when missing.
/// Why the database `pool` opened, at `path`, is not one this build reads
/// unmigrated: one the migrations before the baseline left, or one a newer
/// version wrote, which holds a migration this build doesn't ship.
async fn refused(pool: &SqlitePool, path: &Path) -> Option<OpenError> {
    match old_set(pool).await {
        Ok(None) => newer(pool).await.map_or_else(
            |error| {
                Some(OpenError::Migration {
                    detail: cap(error.to_string()),
                })
            },
            |newer| {
                newer.map(|version| OpenError::NewerSchema {
                    version,
                    copy: pre_update_copy::readable(path),
                })
            },
        ),
        Ok(Some(version)) => Some(OpenError::BeforeBaseline { version }),
        Err(error) => Some(OpenError::Migration {
            detail: cap(error.to_string()),
        }),
    }
}

async fn connect(path: &Path) -> Result<SqlitePool, OpenError> {
    let options = SqliteConnectOptions::new()
        .filename(path)
        .create_if_missing(true)
        .journal_mode(SqliteJournalMode::Wal)
        // NORMAL would let a power cut take back a commit the hub has
        // already sent as a lease. On macOS this still leaves a commit
        // in the drive's own cache: `fullfsync` on every commit would
        // flush it, at a cost decision 164 weighs, so only a new grant
        // and a release are flushed (`DriveFlush`, decision 178).
        .synchronous(SqliteSynchronous::Full)
        .busy_timeout(BUSY_TIMEOUT)
        .foreign_keys(true);
    // On macOS a checkpoint flushes the drive's cache too, so it can't
    // reuse the log's flushed frames while the database file's copy of
    // them is still in that cache (decision 178).
    #[cfg(target_os = "macos")]
    let options = options.pragma("checkpoint_fullfsync", "ON");
    SqlitePoolOptions::new()
        .max_connections(MAX_CONNECTIONS)
        .acquire_timeout(ACQUIRE_TIMEOUT)
        .connect_with(options)
        .await
        .map_err(|error| OpenError::Database {
            detail: cap(error.to_string()),
        })
}

/// Ends every running row of the log as failed with `reason`, finished at
/// `at` or with no finish time, then recovered at `start`, the time of the
/// start that ends it, inside the caller's transaction, and returns the
/// rows it ended, each with its `id`.
async fn fail_running(
    conn: &mut SqliteConnection,
    reason: &FailureReason,
    at: Option<Timestamp>,
    start: Timestamp,
) -> Result<Vec<sqlx::sqlite::SqliteRow>, StoreError> {
    let failure = codec::encode_failure(reason).map_err(encoding)?;
    sqlx::query(sql::FAIL_RUNNING)
        .bind(codec::FAILED)
        .bind(failure.code)
        .bind(failure.args.as_str())
        .bind(failure.detail)
        .bind(at.map(Timestamp::as_millisecond))
        .bind(start.as_millisecond())
        .bind(codec::status_text(&OperationStatus::Running))
        .fetch_all(conn)
        .await
        .map_err(unavailable)
}

/// Ends every running operation as [`fail_running`] does, and queues, in the
/// caller's transaction, the run each one it ends is owed (decision 183), at
/// `owing.at` under an ID `owing.id` makes. Returns the rows it ended, and
/// the IDs of those owed a run, oldest first. A row that can't be read is
/// ended all the same and owed nothing: what it was is unknown.
async fn fail_running_owing(
    conn: &mut SqliteConnection,
    reason: &FailureReason,
    at: Option<Timestamp>,
    owing: &Owing<'_>,
) -> Result<(Vec<sqlx::sqlite::SqliteRow>, Vec<OperationId>), StoreError> {
    let ended = fail_running(conn, reason, at, owing.at).await?;
    let mut owed = Vec::new();
    for row in &ended {
        let Ok(was) = row::ended(row) else {
            continue;
        };
        let run = OwedRun::of(
            was.kind,
            &was.trigger,
            &was.target,
            reason,
            owing.id,
            owing.at,
        );
        if let Some(run) = run {
            let encoded = Encoded::new(&run, None)?;
            write(conn, &run, &encoded).await?;
            owed.push(was.id);
        }
    }
    // RETURNING follows no order; IDs sort in time order (UUIDv7).
    owed.sort_unstable();
    Ok((ended, owed))
}

/// A database or connection failure.
fn unavailable(error: sqlx::Error) -> StoreError {
    StoreError::Unavailable {
        detail: cap(error.to_string()),
    }
}

/// Whether `error` is SQLite refusing a row of a machine `machines` no
/// longer holds: the hub removed it while its message was on its way. The
/// removal deletes the machine's current state (decision 165), so a write
/// refused this way leaves what one just before the removal would have.
fn machine_gone(error: &sqlx::Error) -> bool {
    matches!(
        error,
        sqlx::Error::Database(db) if db.kind() == sqlx::error::ErrorKind::ForeignKeyViolation
    )
}

/// An operation that can't be put in its columns: not expected of any
/// operation, but reported rather than assumed.
fn encoding(error: impl Display) -> StoreError {
    StoreError::Unavailable {
        detail: cap(format!("the operation can't be encoded: {error}")),
    }
}

/// An operation as its columns hold it, worked out before the write lock is
/// taken: whatever can fail to encode fails before the database is touched.
struct Encoded<'a> {
    id: String,
    failure: Option<codec::FailureColumns<'a>>,
    summary: Option<String>,
    snapshot: Option<&'a str>,
    locations: Option<String>,
}

impl<'a> Encoded<'a> {
    fn new(operation: &'a Operation, result: Option<&'a EngineResult>) -> Result<Self, StoreError> {
        let failure = match operation.status() {
            OperationStatus::Failed { reason } => {
                Some(codec::encode_failure(reason).map_err(encoding)?)
            }
            _ => None,
        };
        let summary = result
            .map(|result| serde_json::to_string(&Summary::from(result)))
            .transpose()
            .map_err(encoding)?;
        let snapshot = match result {
            Some(EngineResult::Backup(backup)) => Some(backup.snapshot.as_str()),
            _ => None,
        };
        let locations = operation
            .locations()
            .map(locations::encode)
            .transpose()
            .map_err(encoding)?;
        Ok(Self {
            id: operation.id().as_uuid().to_string(),
            failure,
            summary,
            snapshot,
            locations,
        })
    }
}

/// Writes the operation, replacing what an earlier save left of it, and its
/// warnings, on a connection that is inside a write transaction.
async fn write(
    conn: &mut SqliteConnection,
    operation: &Operation,
    encoded: &Encoded<'_>,
) -> Result<(), StoreError> {
    let id = encoded.id.as_str();
    let target = operation.target();
    sqlx::query(sql::UPSERT_OPERATION)
        .bind(id)
        .bind(codec::kind_text(operation.kind()))
        .bind(target.plan.as_ref().map(PlanId::as_str))
        .bind(target.repository.as_ref().map(RepositoryId::as_str))
        .bind(codec::trigger_text(operation.trigger()))
        .bind(codec::status_text(operation.status()))
        .bind(operation.queued_at().as_millisecond())
        .bind(operation.started_at().map(Timestamp::as_millisecond))
        .bind(operation.finished_at().map(Timestamp::as_millisecond))
        .bind(encoded.snapshot)
        .bind(encoded.summary.as_deref())
        .bind(encoded.failure.as_ref().map(|failure| failure.code))
        .bind(
            encoded
                .failure
                .as_ref()
                .map(|failure| failure.args.as_str()),
        )
        .bind(encoded.failure.as_ref().and_then(|failure| failure.detail))
        .bind(i64::try_from(operation.warning_count()).unwrap_or(i64::MAX))
        .bind(operation.repository_alias().map(RepositoryAlias::as_str))
        .bind(
            operation
                .locations()
                .and_then(LocationsRecord::used)
                .map(i64::from),
        )
        .bind(encoded.locations.as_deref())
        .bind(match operation.trigger() {
            Trigger::ApiToken { id, .. } => Some(id.as_str()),
            _ => None,
        })
        .bind(match operation.trigger() {
            Trigger::ApiToken { label, .. } => Some(label.as_str()),
            _ => None,
        })
        .bind(operation.entry().map(LoggedEntry::as_str))
        .bind(
            operation
                .restored_to()
                .map(|restored_to| match restored_to {
                    RestoredTo::InPlace => "",
                    RestoredTo::Folder(path) => path.as_str(),
                }),
        )
        .bind(match operation.trigger() {
            Trigger::Hub {
                asked_by: Some(tag),
            } => Some(tag.as_str()),
            _ => None,
        })
        .execute(&mut *conn)
        .await
        .map_err(unavailable)?;
    sqlx::query(sql::DELETE_WARNINGS)
        .bind(id)
        .execute(&mut *conn)
        .await
        .map_err(unavailable)?;
    for warning in operation.warnings().iter().take(MOST_STORED_WARNINGS) {
        sqlx::query(sql::INSERT_WARNING)
            .bind(id)
            .bind(warning.item.as_deref())
            .bind(warning.during.as_str())
            .bind(warning.kind.code())
            .bind(warning.detail.as_str())
            .execute(&mut *conn)
            .await
            .map_err(unavailable)?;
    }
    Ok(())
}

/// One save, as one transaction. The write lock is taken up front, so the
/// busy timeout covers the wait for it, and the whole save is one
/// transaction: it all happens or none of it does. The one-maintenance index
/// is the backstop for I7: a save that would make a second running
/// maintenance operation fails here and stores nothing.
///
/// A write is cut short when its future is dropped before it ends: a run
/// does that to the write that says an operation is running when a cancel or
/// the deadline comes first (§9). sqlx rolls back what such a write began, so
/// its connection goes back to the pool outside any transaction: the
/// connection's own thread rolls back a `BEGIN` whose answer nobody took, and
/// a dropped `Transaction` queues its rollback, which runs before the pool
/// takes the connection back. sqlx 0.8 left a write dropped between those two
/// points inside its transaction, holding the database's write lock, and
/// every write after it failed (#123); `tests/cancellation.rs` cuts a save
/// and a start at each of their await points.
async fn save_in_transaction(
    conn: &mut SqliteConnection,
    operation: &Operation,
    encoded: &Encoded<'_>,
) -> Result<(), StoreError> {
    let mut tx = conn
        .begin_with("BEGIN IMMEDIATE")
        .await
        .map_err(unavailable)?;
    write(&mut tx, operation, encoded).await?;
    tx.commit().await.map_err(unavailable)
}

/// One start, as one transaction: the lookup of the repository's holder and
/// the write. The lock is taken before the lookup, so no other handle can
/// start a maintenance operation between the lookup and the write.
async fn start_in_transaction(
    conn: &mut SqliteConnection,
    operation: &Operation,
    encoded: &Encoded<'_>,
) -> Result<Start, StoreError> {
    let mut tx = conn
        .begin_with("BEGIN IMMEDIATE")
        .await
        .map_err(unavailable)?;
    if let Some(repository) =
        maintained_repository(operation.kind(), operation.status(), operation.target())
    {
        let holder = sqlx::query(sql::FIND_RUNNING_MAINTENANCE)
            .bind(repository.as_str())
            .bind(encoded.id.as_str())
            .fetch_optional(&mut *tx)
            .await
            .map_err(unavailable)?;
        if let Some(holder) = holder {
            // A holder that can't be read is an error, never a way in: a
            // return here drops the transaction, which rolls it back.
            let running = row::operation_id(&holder)?;
            tx.rollback().await.map_err(unavailable)?;
            return Ok(Start::Refused { running });
        }
    }
    write(&mut tx, operation, encoded).await?;
    tx.commit().await.map_err(unavailable)?;
    Ok(Start::Started)
}

/// `at` rounded up to the whole millisecond the operations table keeps.
/// `since` is inclusive and `until` exclusive, so a bound below the next
/// millisecond belongs with the next row in the store's millisecond column;
/// truncating it would move either edge the wrong way.
fn ceiling_millisecond(at: Timestamp) -> i64 {
    let nanos = at.as_nanosecond();
    let millis = nanos.div_euclid(1_000_000)
        + i128::from(nanos.rem_euclid(1_000_000) != 0);
    i64::try_from(millis).unwrap_or(if millis < 0 { i64::MIN } else { i64::MAX })
}

#[async_trait]
impl OperationStore for SqliteStore {
    async fn save(
        &self,
        operation: &Operation,
        result: Option<&EngineResult>,
    ) -> Result<(), StoreError> {
        let encoded = Encoded::new(operation, result)?;
        let _call = self.call().await;
        let mut conn = self.pool.acquire().await.map_err(unavailable)?;
        save_in_transaction(&mut conn, operation, &encoded).await
    }

    async fn try_start(&self, operation: &Operation) -> Result<Start, StoreError> {
        if !matches!(operation.status(), OperationStatus::Running) {
            return Err(StoreError::Unavailable {
                detail: cap(format!(
                    "only a running operation can be started, not a {} one",
                    codec::status_text(operation.status())
                )),
            });
        }
        let encoded = Encoded::new(operation, None)?;
        let _call = self.call().await;
        let mut conn = self.pool.acquire().await.map_err(unavailable)?;
        start_in_transaction(&mut conn, operation, &encoded).await
    }

    async fn running_maintenance(
        &self,
        repository: Option<&domain::RepositoryId>,
    ) -> Result<Option<domain::OperationId>, StoreError> {
        let _call = self.call().await;
        let query = match repository {
            Some(repository) => {
                sqlx::query(sql::FIND_MAINTENANCE_RUNNING_ON).bind(repository.as_str())
            }
            None => sqlx::query(sql::FIND_ANY_MAINTENANCE_RUNNING),
        };
        let found = query
            .fetch_optional(&self.pool)
            .await
            .map_err(unavailable)?;
        // A row whose ID can't be read is an error, never "none runs".
        found.as_ref().map(row::operation_id).transpose()
    }

    async fn get(&self, id: OperationId) -> Result<Option<OperationDetail>, StoreError> {
        let id = id.as_uuid().to_string();
        let _call = self.call().await;
        // One read transaction: the row and its warnings are one snapshot, so
        // a save that lands in between can't be seen half done.
        let mut tx = self.pool.begin().await.map_err(unavailable)?;
        let found = sqlx::query(sql::GET_OPERATION)
            .bind(id.as_str())
            .fetch_optional(&mut *tx)
            .await
            .map_err(unavailable)?;
        let warning_rows = match found {
            Some(_) => {
                let most = i64::try_from(MOST_STORED_WARNINGS).unwrap_or(i64::MAX);
                sqlx::query(sql::GET_WARNINGS)
                    .bind(id.as_str())
                    .bind(most)
                    .fetch_all(&mut *tx)
                    .await
                    .map_err(unavailable)?
            }
            None => Vec::new(),
        };
        tx.commit().await.map_err(unavailable)?;

        let Some(found) = found else {
            return Ok(None);
        };
        let mut record = row::record(&found)?;
        let warnings = warning_rows
            .iter()
            .enumerate()
            .map(|(position, warning)| row::warning(&id, position, warning))
            .collect::<Result<Vec<_>, _>>()?;
        record.warning_kinds = warning_kinds(&warnings);
        Ok(Some(OperationDetail { record, warnings }))
    }

    async fn list(&self, query: &HistoryQuery) -> Result<HistoryPage, StoreError> {
        let limit = query.limit.get();
        // One row more than the page holds, only to learn whether another
        // page follows; it is never read.
        let fetch = i64::try_from(limit.saturating_add(1)).unwrap_or(i64::MAX);
        let after = query.after.map(|after| after.as_uuid().to_string());
        let plan = query.plan.as_ref().map(PlanId::as_str);
        let since = query.since.map(ceiling_millisecond);
        let until = query.until.map(ceiling_millisecond);
        let _call = self.call().await;
        // One read transaction: the rows and their warning codes are one
        // snapshot, so a save that lands in between can't be seen half done.
        let mut tx = self.pool.begin().await.map_err(unavailable)?;
        let rows = match (&query.runs, plan, after.as_deref()) {
            (Some(runs), plan, None) => {
                sqlx::query(sql::LIST_RUNS_FIRST_PAGE)
                    .bind(runs.repository.as_str())
                    .bind(codec::kind_text(runs.kind))
                    .bind(plan)
                    .bind(plan)
                    .bind(since)
                    .bind(since)
                    .bind(until)
                    .bind(until)
                    .bind(fetch)
                    .fetch_all(&mut *tx)
                    .await
            }
            (Some(runs), plan, Some(after)) => {
                sqlx::query(sql::LIST_RUNS_AFTER)
                    .bind(runs.repository.as_str())
                    .bind(codec::kind_text(runs.kind))
                    .bind(plan)
                    .bind(plan)
                    .bind(after)
                    .bind(since)
                    .bind(since)
                    .bind(until)
                    .bind(until)
                    .bind(fetch)
                    .fetch_all(&mut *tx)
                    .await
            }
            (None, None, None) => {
                sqlx::query(sql::LIST_FIRST_PAGE)
                    .bind(since)
                    .bind(since)
                    .bind(until)
                    .bind(until)
                    .bind(fetch)
                    .fetch_all(&mut *tx)
                    .await
            }
            (None, None, Some(after)) => {
                sqlx::query(sql::LIST_AFTER)
                    .bind(after)
                    .bind(since)
                    .bind(since)
                    .bind(until)
                    .bind(until)
                    .bind(fetch)
                    .fetch_all(&mut *tx)
                    .await
            }
            (None, Some(plan), None) => {
                sqlx::query(sql::LIST_PLAN_FIRST_PAGE)
                    .bind(plan)
                    .bind(since)
                    .bind(since)
                    .bind(until)
                    .bind(until)
                    .bind(fetch)
                    .fetch_all(&mut *tx)
                    .await
            }
            (None, Some(plan), Some(after)) => {
                sqlx::query(sql::LIST_PLAN_AFTER)
                    .bind(plan)
                    .bind(after)
                    .bind(since)
                    .bind(since)
                    .bind(until)
                    .bind(until)
                    .bind(fetch)
                    .fetch_all(&mut *tx)
                    .await
            }
        }
        .map_err(unavailable)?;
        let more = rows.len() > limit;
        let mut operations = rows
            .iter()
            .take(limit)
            .map(row::record)
            .collect::<Result<Vec<_>, _>>()?;
        let ids: Vec<String> = operations
            .iter()
            .map(|record| record.id.as_uuid().to_string())
            .collect();
        let kind_rows = if ids.is_empty() {
            Vec::new()
        } else {
            sqlx::query(sql::LIST_WARNING_KINDS)
                .bind(serde_json::to_string(&ids).map_err(encoding)?)
                .fetch_all(&mut *tx)
                .await
                .map_err(unavailable)?
        };
        tx.commit().await.map_err(unavailable)?;

        // Each code is once per operation in the rows; an unknown code reads
        // as one kind, so two of them name it once.
        for kind_row in &kind_rows {
            let (operation, kind) = row::warning_kind(kind_row)?;
            let record = ids
                .iter()
                .position(|id| *id == operation)
                .and_then(|position| operations.get_mut(position));
            if let Some(record) = record
                && !record.warning_kinds.contains(&kind)
            {
                record.warning_kinds.push(kind);
            }
        }
        let next = if more {
            operations.last().map(|record| record.id)
        } else {
            None
        };
        Ok(HistoryPage { operations, next })
    }

    async fn ever_succeeded(&self, plan: &PlanId) -> Result<bool, StoreError> {
        let _call = self.call().await;
        sqlx::query_scalar::<_, bool>(sql::EVER_SUCCEEDED)
            .bind(plan.as_str())
            .fetch_one(&self.pool)
            .await
            .map_err(unavailable)
    }

    async fn noticed(
        &self,
        condition: RepositoryCondition,
        repository: RepositoryKey<'_>,
    ) -> Result<Option<Noticed>, StoreError> {
        let _call = self.call().await;
        let (by_id, by_alias) = match condition {
            RepositoryCondition::IndexIncomplete => {
                (sql::INDEX_NOTICED_BY_ID, sql::INDEX_NOTICED_BY_ALIAS)
            }
            RepositoryCondition::PacksMissing => {
                (sql::PACKS_NOTICED_BY_ID, sql::PACKS_NOTICED_BY_ALIAS)
            }
            // Judged by scheduled prunes, not read from the log.
            RepositoryCondition::ResticWriting(_) => return Ok(None),
        };
        let (ended, named) = match repository {
            RepositoryKey::Id(id) => {
                let ended = sqlx::query_scalar::<_, Option<i64>>(by_id)
                    .bind(id.as_str())
                    .fetch_one(&self.pool)
                    .await
                    .map_err(unavailable)?;
                (ended, Some(id.clone()))
            }
            RepositoryKey::Alias(alias) => {
                let (ended, named) = sqlx::query_as::<_, (Option<i64>, Option<String>)>(by_alias)
                    .bind(alias.as_str())
                    .fetch_one(&self.pool)
                    .await
                    .map_err(unavailable)?;
                let named = named
                    .map(|id| {
                        RepositoryId::parse(&id).map_err(|_| StoreError::Corrupt {
                            detail: format!("an operation's repository ID {id:?} isn't one"),
                        })
                    })
                    .transpose()?;
                (ended, named)
            }
        };
        let Some(millisecond) = ended else {
            return Ok(None);
        };
        let at = if millisecond == sql::STILL_RUNNING {
            None
        } else {
            Some(
                Timestamp::from_millisecond(millisecond).map_err(|_| StoreError::Corrupt {
                    detail: format!("an operation's end {millisecond} isn't a time"),
                })?,
            )
        };
        Ok(Some(Noticed {
            at,
            repository: named,
        }))
    }

    async fn unfinished_backup(&self, plan: &PlanId) -> Result<Option<OperationId>, StoreError> {
        let _call = self.call().await;
        let found = sqlx::query(sql::UNFINISHED_BACKUP)
            .bind(plan.as_str())
            .fetch_optional(&self.pool)
            .await
            .map_err(unavailable)?;
        found.as_ref().map(row::operation_id).transpose()
    }

    async fn recover(
        &self,
        reason: &FailureReason,
        owing: &Owing<'_>,
    ) -> Result<Recovered, StoreError> {
        let _call = self.call().await;
        let mut conn = self.pool.acquire().await.map_err(unavailable)?;
        // One transaction under the write lock: every running row ends and
        // each owed run is queued, or none is, and no save lands between
        // the ends and the read of the queue. Dropped before the commit, it
        // rolls back.
        let mut tx = conn
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(unavailable)?;
        // When the daemon stopped is unknown: no finish time (decision 40).
        let (ended, owed) = fail_running_owing(&mut tx, reason, None, owing).await?;
        let rows = sqlx::query(sql::LIST_QUEUED)
            .persistent(true)
            .fetch_all(&mut *tx)
            .await
            .map_err(unavailable)?;
        tx.commit().await.map_err(unavailable)?;
        // A row that can't be read is no reason to refuse the start: it is
        // reported, a running one ended all the same and a queued one left
        // queued as it is.
        let mut recovered = Recovered {
            owed,
            ..Recovered::default()
        };
        for row in &ended {
            match row::operation_id(row) {
                Ok(id) => recovered.ended.push(id),
                Err(error) => recovered.unreadable_ended.push(error),
            }
        }
        // RETURNING follows no order; IDs sort in time order (UUIDv7).
        recovered.ended.sort_unstable();
        for row in &rows {
            match row::record(row) {
                Ok(record) => recovered.queued.push(record),
                Err(error) => recovered.unreadable_queued.push(error),
            }
        }
        Ok(recovered)
    }
}

impl SqliteStore {
    /// Keeps a plan's planned run with `statement`, in one statement.
    async fn write_run(&self, statement: &'static str, run: &PlannedRun) -> Result<(), StoreError> {
        let _call = self.call().await;
        sqlx::query(statement)
            .bind(run.plan.as_str())
            .bind(run.at.as_millisecond())
            .bind(run.since.as_millisecond())
            .execute(&self.pool)
            .await
            .map_err(unavailable)?;
        Ok(())
    }
}

#[async_trait]
impl ScheduleStore for SqliteStore {
    async fn planned_runs(&self) -> Result<Vec<PlannedRun>, StoreError> {
        let _call = self.call().await;
        let rows = sqlx::query(sql::PLANNED_RUNS)
            .fetch_all(&self.pool)
            .await
            .map_err(unavailable)?;
        rows.iter().map(row::planned_run).collect()
    }

    async fn plan_run(&self, run: &PlannedRun) -> Result<(), StoreError> {
        self.write_run(sql::PLAN_RUN, run).await
    }

    async fn replan_run(&self, run: &PlannedRun) -> Result<(), StoreError> {
        self.write_run(sql::REPLAN_RUN, run).await
    }

    async fn unplan(&self, plan: &PlanId) -> Result<(), StoreError> {
        let _call = self.call().await;
        sqlx::query(sql::UNPLAN)
            .bind(plan.as_str())
            .execute(&self.pool)
            .await
            .map_err(unavailable)?;
        Ok(())
    }

    async fn pending_retries(&self) -> Result<Vec<PendingRetry>, StoreError> {
        let _call = self.call().await;
        let rows = sqlx::query(sql::PENDING_RETRIES)
            .fetch_all(&self.pool)
            .await
            .map_err(unavailable)?;
        rows.iter().map(row::pending_retry).collect()
    }

    async fn keep_retry(&self, retry: &PendingRetry) -> Result<(), StoreError> {
        let _call = self.call().await;
        let RetryScheduled { attempt, at, until } = retry.retry;
        sqlx::query(sql::KEEP_RETRY)
            .bind(retry.plan.as_str())
            .bind(i64::from(attempt))
            .bind(at.as_millisecond())
            .bind(until.map(|until| until.as_millisecond()))
            .execute(&self.pool)
            .await
            .map_err(unavailable)?;
        Ok(())
    }

    async fn drop_retry(&self, plan: &PlanId) -> Result<(), StoreError> {
        let _call = self.call().await;
        sqlx::query(sql::DROP_RETRY)
            .bind(plan.as_str())
            .execute(&self.pool)
            .await
            .map_err(unavailable)?;
        Ok(())
    }

    async fn release_check(&self) -> Result<Option<ReleaseCheck>, StoreError> {
        let _call = self.call().await;
        let found = sqlx::query(sql::RELEASE_CHECK)
            .fetch_optional(&self.pool)
            .await
            .map_err(unavailable)?;
        found.as_ref().map(row::release_check).transpose()
    }

    async fn keep_release_check(&self, check: &ReleaseCheck) -> Result<(), StoreError> {
        let _call = self.call().await;
        sqlx::query(sql::KEEP_RELEASE_CHECK)
            .bind(check.at.as_millisecond())
            .bind(check.update.as_ref().map(ToString::to_string))
            .execute(&self.pool)
            .await
            .map_err(unavailable)?;
        Ok(())
    }

    async fn planned_maintenance(&self) -> Result<Vec<PlannedMaintenance>, StoreError> {
        let _call = self.call().await;
        let rows = sqlx::query(sql::PLANNED_MAINTENANCE)
            .fetch_all(&self.pool)
            .await
            .map_err(unavailable)?;
        rows.iter().map(row::planned_maintenance).collect()
    }

    async fn plan_maintenance(&self, run: &PlannedMaintenance) -> Result<(), StoreError> {
        let _call = self.call().await;
        sqlx::query(sql::PLAN_MAINTENANCE)
            .bind(run.repository.as_str())
            .bind(run.kind.as_str())
            .bind(run.at.as_millisecond())
            .execute(&self.pool)
            .await
            .map_err(unavailable)?;
        Ok(())
    }

    async fn unplan_maintenance(
        &self,
        repository: &RepositoryAlias,
        kind: ScheduledMaintenance,
    ) -> Result<(), StoreError> {
        let _call = self.call().await;
        // One transaction: the planned run and its skips go together, so a
        // schedule added again never starts with the skips of the one
        // before.
        let mut tx = self.pool.begin().await.map_err(unavailable)?;
        for statement in [sql::UNPLAN_MAINTENANCE, sql::FORGET_SKIPPED_MAINTENANCE] {
            sqlx::query(statement)
                .bind(repository.as_str())
                .bind(kind.as_str())
                .execute(&mut *tx)
                .await
                .map_err(unavailable)?;
        }
        tx.commit().await.map_err(unavailable)?;
        Ok(())
    }

    async fn record_skipped(&self, skipped: &SkippedRun) -> Result<(), StoreError> {
        let _call = self.call().await;
        // One transaction: the new row and the trim of the oldest land
        // together, so no reader sees more than the newest few.
        let mut tx = self.pool.begin().await.map_err(unavailable)?;
        record_skipped(&mut tx, skipped).await?;
        tx.commit().await.map_err(unavailable)?;
        Ok(())
    }

    async fn skip_queued(
        &self,
        queued: OperationId,
        skipped: Option<&SkippedRun>,
    ) -> Result<bool, StoreError> {
        let _call = self.call().await;
        // One transaction: the queued row goes and its skip comes together,
        // and a row no longer queued keeps no skip.
        let mut tx = self.pool.begin().await.map_err(unavailable)?;
        let dropped = sqlx::query(sql::DROP_QUEUED)
            .bind(queued.as_uuid().to_string())
            .execute(&mut *tx)
            .await
            .map_err(unavailable)?
            .rows_affected();
        if dropped == 0 {
            return Ok(false);
        }
        if let Some(skipped) = skipped {
            record_skipped(&mut tx, skipped).await?;
        }
        tx.commit().await.map_err(unavailable)?;
        Ok(true)
    }

    async fn skipped_runs(&self, run: &ScheduledRun) -> Result<Vec<SkippedRun>, StoreError> {
        let _call = self.call().await;
        let rows = match run {
            ScheduledRun::Plan(plan) => {
                sqlx::query(sql::SKIPPED_OF_PLAN)
                    .bind(plan.as_str())
                    .fetch_all(&self.pool)
                    .await
            }
            ScheduledRun::Maintenance { repository, kind } => {
                sqlx::query(sql::SKIPPED_OF_REPOSITORY)
                    .bind(repository.as_str())
                    .bind(kind.as_str())
                    .fetch_all(&self.pool)
                    .await
            }
        }
        .map_err(unavailable)?;
        rows.iter()
            .map(|found| row::skipped_run(run, found))
            .collect()
    }

    async fn overdue_told(&self) -> Result<Vec<OverdueTold>, StoreError> {
        let _call = self.call().await;
        let rows = sqlx::query(sql::OVERDUE_TOLD)
            .fetch_all(&self.pool)
            .await
            .map_err(unavailable)?;
        rows.iter().map(row::overdue_told).collect()
    }

    async fn keep_overdue_told(&self, told: &OverdueTold) -> Result<(), StoreError> {
        let _call = self.call().await;
        sqlx::query(sql::KEEP_OVERDUE_TOLD)
            .bind(told.plan.as_str())
            .bind(told.at.as_millisecond())
            .bind(told.against.map(|id| id.as_uuid().to_string()))
            .execute(&self.pool)
            .await
            .map_err(unavailable)?;
        Ok(())
    }

    async fn forget_overdue_told(&self, plan: &PlanId) -> Result<(), StoreError> {
        let _call = self.call().await;
        sqlx::query(sql::FORGET_OVERDUE_TOLD)
            .bind(plan.as_str())
            .execute(&self.pool)
            .await
            .map_err(unavailable)?;
        Ok(())
    }

    async fn record_restic_judgment(
        &self,
        repository: &RepositoryId,
        alias: &RepositoryAlias,
        judgment: &ResticJudgment,
    ) -> Result<(), StoreError> {
        let _call = self.call().await;
        let mut conn = self.pool.acquire().await.map_err(unavailable)?;
        // One transaction: a judgment that ends restic writing is kept and
        // those that found it active dropped, or neither. Dropped before the
        // commit, it rolls back.
        let mut tx = conn
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(unavailable)?;
        sqlx::query(sql::RECORD_RESTIC_JUDGMENT)
            .bind(repository.as_str())
            .bind(alias.as_str())
            .bind(judgment.activity.as_str())
            .bind(judgment.began.as_millisecond())
            .bind(judgment.ended.as_millisecond())
            .execute(&mut *tx)
            .await
            .map_err(unavailable)?;
        let rows = sqlx::query(sql::RESTIC_JUDGMENTS_BY_ID)
            .bind(repository.as_str())
            .fetch_all(&mut *tx)
            .await
            .map_err(unavailable)?;
        let known = rows
            .iter()
            .map(row::restic_judgment)
            .collect::<Result<Vec<_>, _>>()?;
        if restic_writing(&known).is_none() {
            sqlx::query(sql::FORGET_RESTIC_JUDGMENTS)
                .bind(repository.as_str())
                .bind(ResticActivity::Active.as_str())
                .execute(&mut *tx)
                .await
                .map_err(unavailable)?;
        }
        tx.commit().await.map_err(unavailable)
    }

    async fn restic_judgments(
        &self,
        repository: RepositoryKey<'_>,
    ) -> Result<Vec<ResticJudgment>, StoreError> {
        let _call = self.call().await;
        let (query, key) = match repository {
            RepositoryKey::Id(id) => (sql::RESTIC_JUDGMENTS_BY_ID, id.as_str()),
            RepositoryKey::Alias(alias) => (sql::RESTIC_JUDGMENTS_BY_ALIAS, alias.as_str()),
        };
        let rows = sqlx::query(query)
            .bind(key)
            .fetch_all(&self.pool)
            .await
            .map_err(unavailable)?;
        rows.iter().map(row::restic_judgment).collect()
    }
}

/// Keeps `skipped` in `tx`, dropping the oldest skipped runs of what it
/// skipped beyond [`MAX_SKIPPED_KEPT`].
async fn record_skipped(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    skipped: &SkippedRun,
) -> Result<(), StoreError> {
    let (plan, alias, kind) = match &skipped.run {
        ScheduledRun::Plan(plan) => (Some(plan.as_str()), None, None),
        ScheduledRun::Maintenance { repository, kind } => {
            (None, Some(repository.as_str()), Some(kind.as_str()))
        }
    };
    let kept = i64::try_from(MAX_SKIPPED_KEPT).unwrap_or(i64::MAX);
    sqlx::query(sql::RECORD_SKIPPED)
        .bind(plan)
        .bind(alias)
        .bind(kind)
        .bind(skipped.due.as_millisecond())
        .bind(skipped.skipped_at.as_millisecond())
        .bind(skipped.reason.code())
        .execute(&mut **tx)
        .await
        .map_err(unavailable)?;
    sqlx::query(sql::TRIM_SKIPPED)
        .bind(plan)
        .bind(alias)
        .bind(kind)
        .bind(kept)
        .execute(&mut **tx)
        .await
        .map_err(unavailable)?;
    Ok(())
}
