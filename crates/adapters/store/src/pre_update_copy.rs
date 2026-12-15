//! The copy of the database an open keeps before it applies this build's
//! migrations (§9; #1474), so the release before an update can start again
//! from it: `<database>.pre-update-<N>` beside the database, `N` the last
//! migration it holds, written by the store's own copy (`copy::write`).
//! The open keeps the copy it took and one other, and removes the rest:
//! each holds the whole history. The other is the newest copy from before
//! the update's first migration, so an update whose migrations are cut off
//! part way, each start after a cut taking a copy of its own, still keeps
//! the copy the release before it can open: `<database>.pre-update-run`
//! holds that first copy's `N` until the migrations are through, written
//! before the copy, and the open applies no migration without it. A copy past
//! the migration the database holds is from before the database was put
//! back from an earlier copy, and lacks the history since, so it goes too.
//! A build that refuses a database a newer version migrated names the
//! newest copy it can open itself, which is how a release from this one on
//! finds the copy a later one kept. Only a name in the form the open writes
//! is a copy: `<N>` a whole number with no sign and no leading zero.
//!
//! The copy is taken through one of the pool's connections before the open
//! hands the store to anyone and before its first write, the migrations.
//! `VACUUM INTO` reads one snapshot, so no writer beside it can tear it:
//! another process's writes are in the copy whole or not at all. Not every
//! process that opens the database holds the data folder's lock (`pair`
//! runs beside a daemon), so each copy is written to a work file of its own,
//! and a work file is removed by a later copy only once it is an hour old:
//! a copy still being written touches it far more often. Another open may
//! migrate the database after this one read its migration, so the copy is
//! named for the migration it holds itself, read from the copy.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime};

use sqlx::sqlite::SqliteConnectOptions;
use sqlx::{ConnectOptions as _, Connection as _, SqlitePool};

use crate::copy::{self, CopyFailed, beside, clear, folder, remove_if_there};
use crate::report::cap;
use crate::{MIGRATOR, OpenError, sql};

/// The suffix of a copy before an update, after the database's name and
/// before the migration it holds.
const PRE_UPDATE: &str = ".pre-update-";

/// What follows a copy's name in the name of its work file, then the
/// process and the count of its copies.
const WORK: &str = "-new";

/// The suffix of the file that holds the migration of the copy taken
/// before an update's first migration, while its migrations aren't through.
const RUN: &str = ".pre-update-run";

/// How old a copy's work file is before a later copy takes it for one a
/// stopped copy left.
const STALE: Duration = Duration::from_secs(60 * 60);

/// The copies this process started, each one's work file named for it.
static STARTED: AtomicU64 = AtomicU64::new(0);

/// Keeps a copy of the database at `database`, through `pool`, when this
/// build has migrations to apply to it, as the module says. A copy, or the
/// record of the update's first copy, that can't be written is
/// [`OpenError::PreUpdateCopy`]: the open applies no migration without it.
pub(crate) async fn keep(pool: &SqlitePool, database: &Path) -> Result<(), OpenError> {
    let Some(held) = due(pool).await.map_err(|error| OpenError::Migration {
        detail: cap(error.to_string()),
    })?
    else {
        return Ok(());
    };
    take(pool, database, held).await
}

/// Takes the copy of the database at `database`, through `pool`, read to
/// hold migration `held`. Another process may have migrated it since, so
/// the copy is named for the migration it holds itself, and none is kept
/// when it holds every one this build ships: nothing is left to go back
/// from, and its copy is the other process's to take.
async fn take(pool: &SqlitePool, database: &Path, held: i64) -> Result<(), OpenError> {
    let failed = |copy: PathBuf, detail: String| OpenError::PreUpdateCopy { copy, detail };
    // On record first, so the copy's rename puts it on the disk too.
    let first =
        first_of_run(database, held).map_err(|detail| failed(name(database, held), detail))?;
    clear_stale(database);
    let work = beside(
        &name(database, held),
        &format!(
            "{WORK}-{}-{}",
            std::process::id(),
            STARTED.fetch_add(1, Ordering::Relaxed)
        ),
    );
    let mut conn = pool
        .acquire()
        .await
        .map_err(|error| failed(name(database, held), cap(error.to_string())))?;
    copy::write(&mut conn, database, &work).await.map_err(
        |(CopyFailed::NotInPlace { detail } | CopyFailed::Unsynced { detail })| {
            failed(name(database, held), detail)
        },
    )?;
    let holds = match migration_of(&work).await {
        Ok(holds) => holds,
        Err(error) => {
            // Best effort: a later copy removes it all the same.
            let _ = clear(&work);
            return Err(failed(name(database, held), cap(error.to_string())));
        }
    };
    if MIGRATOR.iter().all(|shipped| shipped.version <= holds) {
        // Best effort: a later copy removes it all the same.
        let _ = clear(&work);
        return Ok(());
    }
    let copy = name(database, holds);
    match copy::put_in_place(&work, &copy) {
        // In its place, its folder unsynced: a file system that can't sync
        // a folder would otherwise never start on the update.
        Ok(()) | Err(CopyFailed::Unsynced { .. }) => {}
        Err(CopyFailed::NotInPlace { detail }) => return Err(failed(copy, detail)),
    }
    let others: Vec<i64> = copies(database)
        .into_iter()
        .filter(|version| *version != holds)
        .collect();
    let kept = others
        .iter()
        .copied()
        .filter(|version| *version <= first)
        .max();
    for version in others {
        if Some(version) != kept {
            // Best effort: a copy left behind costs only its disk space,
            // and the next update removes it.
            let _ = clear(&name(database, version));
        }
    }
    Ok(())
}

/// The last migration the copy at `copy` holds, read from the copy itself.
async fn migration_of(copy: &Path) -> Result<i64, sqlx::Error> {
    let mut conn = SqliteConnectOptions::new()
        .filename(copy)
        .read_only(true)
        // No lock and no journal beside a file no one else writes.
        .immutable(true)
        .connect()
        .await?;
    let holds = sqlx::query_scalar(sql::LAST_MIGRATION)
        .fetch_one(&mut conn)
        .await;
    conn.close().await?;
    holds
}

/// Records that the update's migrations are through, so the next update's
/// first copy is its own. Best effort: a record left behind is taken for
/// one from before a later copy, which keeps one copy more.
pub(crate) fn migrated(database: &Path) {
    let _ = remove_if_there(&beside(database, RUN));
}

/// The migration the database held before the first migration of the
/// update about to apply its next to a database that holds `held`: the one
/// on record, or `held` itself, put on record. Why it couldn't be put on
/// record, in the system's words, otherwise.
fn first_of_run(database: &Path, held: i64) -> Result<i64, String> {
    let record = beside(database, RUN);
    let recorded = fs::read_to_string(&record)
        .ok()
        .and_then(|text| text.trim().parse::<i64>().ok())
        // One past `held` is from before the database was put back.
        .filter(|first| *first <= held);
    if let Some(first) = recorded {
        return Ok(first);
    }
    fs::File::create(&record)
        .and_then(|mut file| {
            std::io::Write::write_all(&mut file, held.to_string().as_bytes())?;
            file.sync_all()
        })
        .map(|()| held)
        .map_err(|error| {
            cap(format!(
                "the record of the update's first copy, {}, couldn't be written: {error}",
                record.display()
            ))
        })
}

/// Removes the work files beside `database` that copies before an update
/// left, with SQLite's journals, once they are old enough to be stale.
fn clear_stale(database: &Path) {
    let now = SystemTime::now();
    for suffix in names(database) {
        if !suffix.contains(WORK) {
            continue;
        }
        let path = beside(database, &format!("{PRE_UPDATE}{suffix}"));
        let stale = fs::symlink_metadata(&path)
            .and_then(|metadata| metadata.modified())
            .is_ok_and(|modified| now.duration_since(modified).is_ok_and(|age| age >= STALE));
        if stale {
            // Best effort: one left behind costs only its disk space.
            let _ = remove_if_there(&path);
        }
    }
}

/// The newest copy before an update beside `database` that this build can
/// open: one that holds no migration past this build's last.
pub(crate) fn readable(database: &Path) -> Option<PathBuf> {
    let last = MIGRATOR.iter().map(|migration| migration.version).max()?;
    copies(database)
        .into_iter()
        .filter(|version| *version <= last)
        .max()
        .map(|version| name(database, version))
}

/// The last migration the database holds when this build has migrations to
/// apply to it: `None` for a new database, one with none to apply, and one
/// that holds a migration this build doesn't ship, which the open refuses.
async fn due(pool: &SqlitePool) -> Result<Option<i64>, sqlx::Error> {
    let recorded: bool = sqlx::query_scalar(sql::HAS_MIGRATIONS)
        .fetch_one(pool)
        .await?;
    if !recorded {
        return Ok(None);
    }
    let applied: Vec<i64> = sqlx::query_scalar(sql::APPLIED_MIGRATIONS)
        .fetch_all(pool)
        .await?;
    let ships = |version: &i64| MIGRATOR.iter().any(|shipped| shipped.version == *version);
    let pending = MIGRATOR
        .iter()
        .any(|shipped| !applied.contains(&shipped.version));
    Ok(applied
        .last()
        .copied()
        .filter(|_| pending && applied.iter().all(ships)))
}

/// The copy before an update of `database` when it held `version`.
fn name(database: &Path, version: i64) -> PathBuf {
    beside(database, &format!("{PRE_UPDATE}{version}"))
}

/// The migrations of the copies before an update beside `database`, by
/// their names in the form the open writes. None when the folder can't be
/// listed.
fn copies(database: &Path) -> Vec<i64> {
    names(database)
        .into_iter()
        .filter_map(|suffix| {
            let version: i64 = suffix.parse().ok()?;
            (version >= 0 && version.to_string() == suffix).then_some(version)
        })
        .collect()
}

/// What follows `<database>.pre-update-` in the names beside `database`
/// that start with it. None when the folder can't be listed.
fn names(database: &Path) -> Vec<String> {
    let Some(prefix) = database
        .file_name()
        .and_then(|name| name.to_str())
        .map(|name| format!("{name}{PRE_UPDATE}"))
    else {
        return Vec::new();
    };
    let Ok(entries) = fs::read_dir(folder(database)) else {
        return Vec::new();
    };
    entries
        .filter_map(|entry| {
            entry
                .ok()?
                .file_name()
                .to_str()?
                .strip_prefix(&prefix)
                .map(str::to_owned)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::borrow::Cow;

    use sqlx::migrate::Migrator;

    use super::*;

    /// This build's last migration.
    fn last() -> i64 {
        MIGRATOR
            .iter()
            .map(|migration| migration.version)
            .max()
            .expect("the build ships migrations")
    }

    /// Applies this build's migrations up to `version` to the database
    /// behind `pool`.
    async fn migrate_to(pool: &SqlitePool, version: i64) {
        Migrator {
            migrations: Cow::Owned(
                MIGRATOR
                    .iter()
                    .filter(|migration| migration.version <= version)
                    .cloned()
                    .collect(),
            ),
            ..Migrator::DEFAULT
        }
        .run(pool)
        .await
        .expect("the migrations are applied");
    }

    /// The last migration the file at `path` records, read alone.
    async fn recorded_in(path: &Path) -> i64 {
        let mut conn = SqliteConnectOptions::new()
            .filename(path)
            .read_only(true)
            .connect()
            .await
            .expect("the copy opens to read");
        let version = sqlx::query_scalar("SELECT MAX(version) FROM _sqlx_migrations")
            .fetch_one(&mut conn)
            .await
            .expect("the copy records its migrations");
        conn.close().await.expect("the connection closes");
        version
    }

    /// An open that read the database's migration while another open
    /// migrated it, as `pair` beside a starting daemon, takes its copy
    /// after: the copy is named for the migration it holds itself, so it
    /// never takes the place of the copy of the migration the open read.
    /// One that holds every migration this build ships isn't kept.
    #[tokio::test]
    async fn a_copy_taken_after_another_open_migrated_is_named_for_what_it_holds() {
        let folder = tempfile::tempdir().expect("a scratch folder");
        let database = folder.path().join("ladderback.db");
        let pool = crate::connect(&database).await.expect("the database opens");
        let read = last() - 2;
        migrate_to(&pool, read).await;
        let theirs = name(&database, read);
        fs::write(&theirs, "the other open's copy").expect("its copy");

        // Read at `read`, then another open applied one more migration.
        migrate_to(&pool, read + 1).await;
        take(&pool, &database, read)
            .await
            .expect("the copy is taken");

        assert_eq!(
            fs::read(&theirs).expect("its copy reads"),
            b"the other open's copy"
        );
        assert_eq!(recorded_in(&name(&database, read + 1)).await, read + 1);

        // Read at `read + 1`, then another open applied the rest.
        let before = fs::read(name(&database, read + 1)).expect("the copy reads");
        migrate_to(&pool, last()).await;
        take(&pool, &database, read + 1)
            .await
            .expect("nothing is left to keep");
        pool.close().await;

        assert_eq!(
            fs::read(name(&database, read + 1)).expect("the copy reads"),
            before
        );
        assert!(!name(&database, last()).exists(), "no copy of the last");
        let left: Vec<String> = fs::read_dir(folder.path())
            .expect("the folder lists")
            .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
            .filter(|file| file.contains("-new"))
            .collect();
        assert_eq!(left, Vec::<String>::new(), "no work file is left");
    }
}
