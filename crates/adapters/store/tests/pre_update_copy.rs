//! The copy of the database an open keeps before it applies this build's
//! migrations (§9; #1474): taken whole before the first migration, named for
//! the migration it holds, the last two kept, and named by a build that
//! refuses a database a newer version migrated.

mod support;

use std::borrow::Cow;
use std::fs;
use std::path::{Path, PathBuf};

use app::ports::OperationStore as _;
use sqlx::migrate::Migrator;
use sqlx::sqlite::SqliteConnectOptions;
use sqlx::{ConnectOptions as _, Connection as _};
use store::{OpenError, SqliteStore};
use support::*;

/// The migrations this build ships, as the store embeds them.
static MIGRATOR: Migrator = sqlx::migrate!("../../../migrations");

/// This build's last migration.
fn last() -> i64 {
    MIGRATOR
        .iter()
        .map(|migration| migration.version)
        .max()
        .expect("the build ships migrations")
}

/// The copy taken before an update, beside the scratch database, of one
/// that held migration `version`.
fn pre_update(scratch: &Scratch, version: i64) -> PathBuf {
    scratch
        .dir()
        .join(format!("ladderback.db.pre-update-{version}"))
}

/// The versions of the copies taken before an update beside the scratch
/// database, by their names, in order.
fn copies(scratch: &Scratch) -> Vec<i64> {
    let mut versions: Vec<i64> = fs::read_dir(scratch.dir())
        .expect("the folder lists")
        .filter_map(|entry| {
            let name = entry.expect("an entry").file_name();
            let suffix = name.to_str()?.strip_prefix("ladderback.db.pre-update-")?;
            let version: i64 = suffix.parse().ok()?;
            (version >= 0 && version.to_string() == suffix).then_some(version)
        })
        .collect();
    versions.sort_unstable();
    versions
}

/// The database as the release before this one left it: every migration
/// but this build's last, with the operation `0x70` queued in it. Answers
/// the migration it holds.
async fn one_migration_behind(scratch: &Scratch) -> i64 {
    let behind = Migrator {
        migrations: Cow::Owned(
            MIGRATOR
                .iter()
                .filter(|migration| migration.version < last())
                .cloned()
                .collect(),
        ),
        ..Migrator::DEFAULT
    };
    let mut raw = SqliteConnectOptions::new()
        .filename(scratch.path())
        .create_if_missing(true)
        .connect()
        .await
        .expect("the earlier database is created");
    behind
        .run(&mut raw)
        .await
        .expect("the earlier migrations are applied");
    sqlx::query(
        r#"INSERT INTO operations (id, kind, "trigger", status, queued_at)
           VALUES (?, 'backup', 'manual', 'queued', ?)"#,
    )
    .bind(id_text(0x70))
    .bind(ms(0))
    .execute(&mut raw)
    .await
    .expect("an earlier row is written");
    raw.close().await.expect("the earlier connection closes");
    migration_of(&scratch.path()).await
}

/// The last migration the database at `path` holds, read alone.
async fn migration_of(path: &Path) -> i64 {
    let mut raw = SqliteConnectOptions::new()
        .filename(path)
        .read_only(true)
        .connect()
        .await
        .expect("the database opens to read");
    let version: i64 = sqlx::query_scalar("SELECT MAX(version) FROM _sqlx_migrations")
        .fetch_one(&mut raw)
        .await
        .expect("the database records its migrations");
    raw.close().await.expect("the connection closes");
    version
}

/// Whether the copy at `copy` holds the operation `0x70`, read by the store
/// itself from a copy of that file, opened as a database of its own: the
/// copy must open as one.
async fn holds_the_earlier_row(copy: &Path) -> bool {
    let elsewhere = Scratch::new();
    fs::copy(copy, elsewhere.path()).expect("the copy can be read");
    let store = elsewhere.open().await;
    let held = store.get(id(0x70)).await.expect("the copy reads").is_some();
    store.close().await;
    held
}

/// An open that applies a migration first keeps the database as it was,
/// whole and as private as it, named for the migration it holds; a later
/// open with nothing to apply takes none and leaves it as it is.
#[tokio::test]
async fn an_open_that_migrates_keeps_a_copy_of_the_database_as_it_was() {
    let scratch = Scratch::new();
    let behind = one_migration_behind(&scratch).await;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        fs::set_permissions(scratch.path(), fs::Permissions::from_mode(0o600))
            .expect("the database is its owner's alone");
    }

    let store = scratch.open().await;
    store.close().await;

    let copy = pre_update(&scratch, behind);
    assert_eq!(copies(&scratch), [behind], "one copy, named for {behind}");
    assert_eq!(migration_of(&copy).await, behind, "the copy is unmigrated");
    assert_eq!(migration_of(&scratch.path()).await, last());
    assert!(
        holds_the_earlier_row(&copy).await,
        "the copy holds the rows"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = fs::metadata(&copy).expect("the copy").permissions().mode();
        assert_eq!(mode & 0o777, 0o600, "the copy is its owner's alone");
    }

    let before = fs::read(&copy).expect("the copy reads");
    let again = scratch.open().await;
    again.close().await;
    assert_eq!(copies(&scratch), [behind], "an open with nothing to apply");
    assert_eq!(fs::read(&copy).expect("the copy reads"), before);
}

/// Each copy holds the whole history, so an open keeps the copy it took
/// and the newest other one, and removes the rest; the store's other
/// copies are not among them. A copy past the migration the database holds
/// is from before the database was put back from an earlier copy, so it
/// lacks the history since: the open removes it.
#[tokio::test]
async fn an_open_keeps_the_copy_it_took_and_the_newest_other_one() {
    let scratch = Scratch::new();
    let behind = one_migration_behind(&scratch).await;
    for version in [3, behind - 1, behind + 1, 99] {
        fs::write(pre_update(&scratch, version), "an earlier copy").expect("a copy");
    }
    for other in ["ladderback.db.daily", "ladderback.db.before-baseline"] {
        fs::write(scratch.dir().join(other), "another copy").expect("a copy");
    }

    let store = scratch.open().await;
    store.close().await;

    assert_eq!(copies(&scratch), [behind - 1, behind]);
    for other in ["ladderback.db.daily", "ladderback.db.before-baseline"] {
        assert!(scratch.dir().join(other).exists(), "{other} is kept");
    }
}

/// A copy that can't be written stops the open before any migration: the
/// database is never migrated without the way back.
#[tokio::test]
async fn a_copy_that_cant_be_written_refuses_the_open_and_migrates_nothing() {
    let scratch = Scratch::new();
    let behind = one_migration_behind(&scratch).await;
    // A copy's name the copy can't take, as a folder with a file in it.
    let in_the_way = pre_update(&scratch, behind);
    fs::create_dir(&in_the_way).expect("a folder in the way");
    fs::write(in_the_way.join("held"), "").expect("a file in it");

    let error = open_error(&scratch.path()).await;

    match error {
        OpenError::PreUpdateCopy { copy, detail } => {
            assert_eq!(copy, pre_update(&scratch, behind));
            assert!(!detail.is_empty(), "the system's words");
        }
        other => panic!("not a failed copy: {other:?}"),
    }
    assert_eq!(migration_of(&scratch.path()).await, behind, "unmigrated");
    assert!(in_the_way.join("held").exists(), "the folder is as it was");
    assert_eq!(work_files(&scratch), Vec::<String>::new());
}

/// A record of the update's first copy that can't be written stops the open
/// before any migration too: without it, a later start cut off part way
/// could take a copy from within the update for the first, and remove the
/// one the release before it opens.
#[tokio::test]
async fn a_record_of_the_first_copy_that_cant_be_written_migrates_nothing() {
    let scratch = Scratch::new();
    let behind = one_migration_behind(&scratch).await;
    let record = scratch.dir().join("ladderback.db.pre-update-run");
    fs::create_dir(&record).expect("a folder in the way");
    fs::write(record.join("held"), "").expect("a file in it");

    let error = open_error(&scratch.path()).await;

    assert!(
        matches!(&error, OpenError::PreUpdateCopy { detail, .. } if detail.contains("pre-update-run")),
        "{error:?}"
    );
    assert_eq!(migration_of(&scratch.path()).await, behind, "unmigrated");
}

/// The names of the work files of copies before an update beside the
/// scratch database.
fn work_files(scratch: &Scratch) -> Vec<String> {
    fs::read_dir(scratch.dir())
        .expect("the folder lists")
        .filter_map(|entry| {
            let name = entry.expect("an entry").file_name().into_string().ok()?;
            (name.starts_with("ladderback.db.pre-update-") && name.contains("-new")).then_some(name)
        })
        .collect()
}

/// Opens that share the database but not the data folder's lock, as `pair`
/// beside a running daemon, each write their copy to a work file of their
/// own: neither is refused over its copy, and the copy kept is whole and as
/// private as the database. A work file a stopped copy left long ago is removed, and one
/// another copy may be writing is left to it.
#[tokio::test]
async fn opens_beside_each_other_each_copy_through_a_work_file_of_their_own() {
    let scratch = Scratch::new();
    let behind = one_migration_behind(&scratch).await;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        fs::set_permissions(scratch.path(), fs::Permissions::from_mode(0o600))
            .expect("the database is its owner's alone");
    }
    // A work file at the name every copy once shared, left by a copy that
    // stopped a day ago, and one another copy is writing now.
    let stale = scratch
        .dir()
        .join(format!("ladderback.db.pre-update-{behind}-new"));
    fs::write(&stale, "a stopped copy").expect("a stale work file");
    fs::File::options()
        .write(true)
        .open(&stale)
        .and_then(|file| {
            file.set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(86_400))
        })
        .expect("the work file is a day old");
    let live = scratch
        .dir()
        .join(format!("ladderback.db.pre-update-{behind}-new-1-0"));
    fs::write(&live, "another copy, now").expect("a live work file");

    let database = scratch.path();
    let (first, second) = tokio::join!(SqliteStore::open(&database), SqliteStore::open(&database));
    // Two migrations at once may race in the migrations' own table, which
    // refuses one open with nothing changed; neither is refused over its copy.
    let mut started = 0;
    for opened in [first, second] {
        match opened {
            Ok(store) => {
                started += 1;
                store.close().await;
            }
            Err(error) => assert!(
                !matches!(error, OpenError::PreUpdateCopy { .. }),
                "{error:?}"
            ),
        }
    }
    assert!(started >= 1, "an open starts");

    let copy = pre_update(&scratch, behind);
    assert_eq!(copies(&scratch), [behind]);
    assert!(holds_the_earlier_row(&copy).await, "the copy is whole");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = fs::metadata(&copy).expect("the copy").permissions().mode();
        assert_eq!(mode & 0o777, 0o600, "the copy is its owner's alone");
    }
    assert!(!stale.exists(), "the stale work file is removed");
    assert!(live.exists(), "another copy's work file is left to it");
}

/// Names beside the database that only look like a copy's, with a sign, a
/// minus or a leading zero, are not copies: none is counted, removed or
/// named, and the real copies stay.
#[tokio::test]
async fn names_not_in_a_copy_s_form_are_not_copies() {
    let scratch = Scratch::new();
    let behind = one_migration_behind(&scratch).await;
    let strays = [
        format!("ladderback.db.pre-update-+{}", behind - 1),
        format!("ladderback.db.pre-update-0{}", behind - 1),
        "ladderback.db.pre-update--1".to_owned(),
    ];
    for name in &strays {
        fs::write(scratch.dir().join(name), "not a copy").expect("a stray");
    }
    fs::write(pre_update(&scratch, behind - 1), "a copy").expect("a copy");

    let store = scratch.open().await;
    store.close().await;

    assert_eq!(copies(&scratch), [behind - 1, behind]);
    for name in &strays {
        assert!(scratch.dir().join(name).exists(), "{name} is left");
    }

    // A build that refuses the database names a real copy, never a stray.
    let mut raw = scratch.raw().await;
    sqlx::query(
        "INSERT INTO _sqlx_migrations (version, description, success, checksum, execution_time)
         VALUES (9999, 'from the future', 1, X'00', 0)",
    )
    .execute(&mut raw)
    .await
    .expect("a newer migration is recorded");
    raw.close().await.expect("the connection closes");
    fs::remove_file(pre_update(&scratch, behind)).expect("the newest copy goes");
    fs::write(
        scratch
            .dir()
            .join(format!("ladderback.db.pre-update-0{}", last())),
        "not a copy",
    )
    .expect("a stray");
    let error = open_error(&scratch.path()).await;
    let expected = pre_update(&scratch, behind - 1);
    assert!(
        matches!(&error, OpenError::NewerSchema { copy: Some(copy), .. } if *copy == expected),
        "{error:?}"
    );
}

/// The SQL of migration `version`, as this build ships it.
fn sql_of(version: i64) -> &'static str {
    MIGRATOR
        .iter()
        .find(|migration| migration.version == version)
        .expect("the build ships the migration")
        .sql
        .as_ref()
}

/// What gets in the way of migration `version`, by its own SQL, and what
/// clears it again: a table of the name of the first table or index it
/// creates, as SQLite's tables and indexes share their names, or, for a
/// migration that only adds a column, that column already there.
fn obstacle(version: i64) -> (String, String) {
    let sql = sql_of(version);
    let created = ["CREATE TABLE ", "CREATE INDEX "]
        .iter()
        .filter_map(|create| sql.split_once(create).map(|(_, rest)| rest))
        .min_by_key(|rest| std::cmp::Reverse(rest.len()))
        .and_then(|rest| rest.split_whitespace().next());
    if let Some(name) = created {
        return (
            format!("CREATE TABLE {name} (x)"),
            format!("DROP TABLE {name}"),
        );
    }
    let words: Vec<&str> = sql
        .split_once("ALTER TABLE ")
        .expect("the migration creates a table or an index, or adds a column")
        .1
        .split_whitespace()
        .map(|word| word.trim_end_matches(';'))
        .collect();
    let [table, "ADD", "COLUMN", column, kind, ..] = words.as_slice() else {
        panic!("the migration adds a column: {words:?}");
    };
    (
        format!("ALTER TABLE {table} ADD COLUMN {column} {kind}"),
        format!("ALTER TABLE {table} DROP COLUMN {column}"),
    )
}

/// Undoes what migration `version` did, by its own SQL: each table and
/// index it creates is dropped, and each column it adds.
async fn undo(raw: &mut sqlx::SqliteConnection, version: i64) {
    for statement in sql_of(version).split(';') {
        let words: Vec<&str> = statement
            .lines()
            .filter(|line| !line.trim_start().starts_with("--"))
            .flat_map(str::split_whitespace)
            .collect();
        let undo = match words.as_slice() {
            ["CREATE", "TABLE", table, ..] => format!("DROP TABLE {table}"),
            ["CREATE", "INDEX", index, ..] => format!("DROP INDEX {index}"),
            ["ALTER", "TABLE", table, "ADD", "COLUMN", column, ..] => {
                format!("ALTER TABLE {table} DROP COLUMN {column}")
            }
            _ => continue,
        };
        sqlx::query(sqlx::AssertSqlSafe(undo))
            .execute(&mut *raw)
            .await
            .expect("the migration is undone");
    }
}

/// Has the next open fail at migration `version`, after those before it
/// commit, with an [`obstacle`] in its way; returns what clears it.
async fn block(scratch: &Scratch, version: i64) -> String {
    let (obstacle, clear) = obstacle(version);
    let mut raw = scratch.raw().await;
    sqlx::query(sqlx::AssertSqlSafe(obstacle))
        .execute(&mut raw)
        .await
        .expect("an obstacle in the way");
    raw.close().await.expect("the connection closes");
    clear
}

async fn unblock(scratch: &Scratch, clear: &str) {
    let mut raw = scratch.raw().await;
    sqlx::query(sqlx::AssertSqlSafe(clear.to_owned()))
        .execute(&mut raw)
        .await
        .expect("the obstacle is out of the way");
    raw.close().await.expect("the connection closes");
}

/// The database as a release three migrations behind this one left it.
async fn three_migrations_behind(scratch: &Scratch) -> i64 {
    let behind = Migrator {
        migrations: Cow::Owned(
            MIGRATOR
                .iter()
                .filter(|migration| migration.version <= last() - 3)
                .cloned()
                .collect(),
        ),
        ..Migrator::DEFAULT
    };
    let mut raw = SqliteConnectOptions::new()
        .filename(scratch.path())
        .create_if_missing(true)
        .connect()
        .await
        .expect("the earlier database is created");
    behind
        .run(&mut raw)
        .await
        .expect("the earlier migrations are applied");
    raw.close().await.expect("the earlier connection closes");
    migration_of(&scratch.path()).await
}

/// An update whose migrations are cut off part way, more than once, keeps
/// the copy from before the first of them: the release before the update
/// can still go back, though each start after a cut takes a copy of its own.
#[tokio::test]
async fn migrations_cut_off_part_way_keep_the_copy_from_before_the_update() {
    let scratch = Scratch::new();
    let start = three_migrations_behind(&scratch).await;
    fs::write(pre_update(&scratch, start - 1), "an older copy").expect("a copy");

    let clear = block(&scratch, start + 2).await;
    open_error(&scratch.path()).await;
    unblock(&scratch, &clear).await;
    assert_eq!(
        migration_of(&scratch.path()).await,
        start + 1,
        "cut after one"
    );

    let clear = block(&scratch, start + 3).await;
    open_error(&scratch.path()).await;
    unblock(&scratch, &clear).await;
    assert_eq!(migration_of(&scratch.path()).await, start + 2, "cut again");

    let store = scratch.open().await;
    store.close().await;

    assert_eq!(migration_of(&scratch.path()).await, last());
    assert_eq!(copies(&scratch), [start, start + 2]);
    assert_eq!(migration_of(&pre_update(&scratch, start)).await, start);

    // The next update keeps the copy it takes and the newest other one.
    let mut raw = scratch.raw().await;
    sqlx::query("DELETE FROM _sqlx_migrations WHERE version = ?")
        .bind(last())
        .execute(&mut raw)
        .await
        .expect("the last migration is forgotten");
    undo(&mut raw, last()).await;
    raw.close().await.expect("the connection closes");
    let store = scratch.open().await;
    store.close().await;
    assert_eq!(copies(&scratch), [start, last() - 1]);
}

/// A folder that can't be listed or synced, though its files can be read
/// and written, still lets the update start: the copy is taken and counts
/// as taken unsynced, none is removed, and a build that refuses the
/// database names none.
#[cfg(unix)]
#[tokio::test]
async fn a_folder_that_cant_be_listed_takes_the_copy_and_names_none() {
    use std::os::unix::fs::PermissionsExt as _;

    let scratch = Scratch::new();
    let behind = one_migration_behind(&scratch).await;
    fs::write(pre_update(&scratch, 3), "an earlier copy").expect("a copy");
    fs::write(pre_update(&scratch, 5), "an earlier copy").expect("a copy");
    fs::set_permissions(scratch.dir(), fs::Permissions::from_mode(0o300))
        .expect("the folder can't be listed");

    let opened = SqliteStore::open(&scratch.path()).await;
    let newer = match opened {
        Ok(store) => {
            store.close().await;
            let mut raw = scratch.raw().await;
            sqlx::query(
                "INSERT INTO _sqlx_migrations (version, description, success, checksum, execution_time)
                 VALUES (9999, 'from the future', 1, X'00', 0)",
            )
            .execute(&mut raw)
            .await
            .expect("a newer migration is recorded");
            raw.close().await.expect("the connection closes");
            SqliteStore::open(&scratch.path()).await.err()
        }
        Err(error) => Some(error),
    };
    fs::set_permissions(scratch.dir(), fs::Permissions::from_mode(0o700))
        .expect("the folder lists again");

    assert!(
        matches!(newer, Some(OpenError::NewerSchema { copy: None, .. })),
        "{newer:?}"
    );
    assert_eq!(copies(&scratch), [3, 5, behind]);
}

/// A build that refuses a database a newer version migrated names the
/// newest copy from before an update it can open itself: none past its
/// own last migration, and never a work file. It takes no copy of that
/// database and removes none, even when it lacks one of this build's
/// migrations, as a database a build of another branch migrated does.
#[tokio::test]
async fn a_newer_database_is_refused_naming_the_newest_copy_this_build_reads() {
    let scratch = Scratch::new();
    one_migration_behind(&scratch).await;
    let mut raw = scratch.raw().await;
    sqlx::query(
        "INSERT INTO _sqlx_migrations (version, description, success, checksum, execution_time)
         VALUES (9999, 'from the future', 1, X'00', 0)",
    )
    .execute(&mut raw)
    .await
    .expect("a newer migration is recorded");
    raw.close().await.expect("the connection closes");
    for version in [5, last(), last() + 1] {
        fs::write(pre_update(&scratch, version), "a copy").expect("a copy");
    }
    fs::write(
        scratch
            .dir()
            .join(format!("ladderback.db.pre-update-{}-new", last() + 1)),
        "a work file",
    )
    .expect("a work file");
    let expected = pre_update(&scratch, last());

    let error = open_error(&scratch.path()).await;
    assert!(
        matches!(&error, OpenError::NewerSchema { version: 9999, copy: Some(copy) } if *copy == expected),
        "{error:?}"
    );
    let read_only = SqliteStore::open_read_only(&scratch.path())
        .await
        .expect_err("a newer database is refused to read too");
    assert!(
        matches!(&read_only, OpenError::NewerSchema { version: 9999, copy: Some(copy) } if *copy == expected),
        "{read_only:?}"
    );
    assert_eq!(copies(&scratch), [5, last(), last() + 1]);
}
