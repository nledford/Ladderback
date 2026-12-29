//! What the log keeps across closing, reopening and a second handle on the
//! same file: the history outlives the process that wrote it.

mod support;

use app::ports::{
    EngineResult, HistoryPage, HistoryQuery, OperationDetail, OperationRecord, OperationStore,
};
use domain::execution::{FailureReason, Operation, OperationKind, Target, Trigger};
use sqlx::Row;
use store::SqliteStore;
use support::*;

/// A queued, a running, a finished, a failed and a canceled operation, with
/// warnings and a result among them, and what each was saved with.
fn a_mix() -> Vec<(Operation, Option<EngineResult>)> {
    let queued_one = queued_backup(0x10);
    let running = with_warnings(started(queued_backup(0x11)), 3);
    let mut finished = with_warnings(started(queued_backup(0x12)), 2);
    finished
        .succeed(at(70))
        .expect("a running operation succeeds");
    let failed_one = failed(
        queued(
            0x13,
            OperationKind::Prune,
            Trigger::Manual,
            Target::default(),
        ),
        FailureReason::EngineFailed {
            detail: "repository not found".to_owned(),
        },
    );
    let mut canceled = queued(
        0x14,
        OperationKind::Check,
        Trigger::Retry,
        Target {
            plan: None,
            repository: Some(repository()),
        },
    );
    canceled.cancel(at(5)).expect("a queued operation cancels");
    vec![
        (queued_one, None),
        (running, None),
        (finished, Some(backup_result())),
        (failed_one, None),
        (canceled, None),
    ]
}

/// What the log must say about `saved`, worked out from the operations alone.
fn expected(saved: &[(Operation, Option<EngineResult>)]) -> (Vec<OperationDetail>, HistoryPage) {
    let mut details: Vec<OperationDetail> = saved
        .iter()
        .map(|(op, result)| OperationDetail {
            record: OperationRecord::of(op, result.as_ref()),
            warnings: op.warnings().to_vec(),
        })
        .collect();
    details.sort_by_key(|detail| std::cmp::Reverse(detail.record.id));
    let page = HistoryPage {
        operations: details.iter().map(|d| d.record.clone()).collect(),
        next: None,
    };
    (details, page)
}

async fn read_back(
    store: &SqliteStore,
    saved: &[(Operation, Option<EngineResult>)],
) -> (Vec<OperationDetail>, HistoryPage) {
    let (details, _) = expected(saved);
    let mut found = Vec::new();
    for detail in &details {
        let one = store.get(detail.record.id).await;
        assert!(one.is_ok(), "reading {:?}: {one:?}", detail.record.id);
        found.push(one.unwrap_or(None).expect("the operation is there"));
    }
    let page = store
        .list(&HistoryQuery::default())
        .await
        .expect("listing works");
    (found, page)
}

#[tokio::test]
async fn operations_survive_closing_and_reopening_the_store() {
    let scratch = Scratch::new();
    let saved = a_mix();
    let store = scratch.open().await;
    for (op, result) in &saved {
        save(&store, op, result.as_ref()).await;
    }
    store.close().await;

    let reopened = scratch.open().await;
    let (details, page) = within(30, "reading back", read_back(&reopened, &saved)).await;
    let (expected_details, expected_page) = expected(&saved);
    assert_eq!(details, expected_details);
    assert_eq!(page, expected_page);
}

#[tokio::test]
async fn a_store_dropped_without_closing_has_lost_nothing() {
    let scratch = Scratch::new();
    let saved = a_mix();
    let store = scratch.open().await;
    for (op, result) in &saved {
        save(&store, op, result.as_ref()).await;
    }
    // The way a killed process leaves it: no `close`, no checkpoint of its own.
    drop(store);

    let reopened = scratch.open().await;
    let (details, page) = within(30, "reading back", read_back(&reopened, &saved)).await;
    let (expected_details, expected_page) = expected(&saved);
    assert_eq!(details, expected_details);
    assert_eq!(page, expected_page);
}

/// The migration rows as the database holds them.
async fn migration_rows(scratch: &Scratch) -> Vec<(i64, String, bool, Vec<u8>, i64, String)> {
    let mut raw = scratch.raw().await;
    let rows = sqlx::query(
        "SELECT version, description, success, checksum, execution_time, CAST(installed_on AS TEXT) AS installed_on
         FROM _sqlx_migrations ORDER BY version",
    )
    .fetch_all(&mut raw)
    .await
    .expect("the migration table is readable");
    rows.iter()
        .map(|row| {
            (
                row.get("version"),
                row.get("description"),
                row.get("success"),
                row.get("checksum"),
                row.get("execution_time"),
                row.get("installed_on"),
            )
        })
        .collect()
}

#[tokio::test]
async fn reopening_does_not_apply_the_migrations_again() {
    let scratch = Scratch::new();
    scratch.open().await.close().await;
    let first = migration_rows(&scratch).await;
    let versions: Vec<i64> = first.iter().map(|row| row.0).collect();
    assert_eq!(
        versions,
        [
            1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24,
            25, 26, 27, 28, 29, 30, 31, 32
        ],
        "the baseline, then each after it: {first:?}"
    );
    assert!(
        first.iter().all(|row| row.2),
        "and each is recorded as applied"
    );

    let store = scratch.open().await;
    let op = queued_backup(0x10);
    save(&store, &op, None).await;
    store.close().await;
    scratch.open().await.close().await;

    assert_eq!(migration_rows(&scratch).await, first);
    let reopened = scratch.open().await;
    let found = reopened.get(id(0x10)).await.expect("reading works");
    assert_eq!(
        found.map(|detail| detail.record),
        Some(OperationRecord::of(&op, None)),
        "what was saved is still there after the second reopening"
    );
}

#[tokio::test]
async fn a_second_handle_on_the_same_file_sees_what_the_first_wrote_and_the_other_way_round() {
    let scratch = Scratch::new();
    let first = scratch.open().await;
    let second = scratch.open().await;

    let by_first = succeeded(queued_backup(0x20));
    let result = backup_result();
    save(&first, &by_first, Some(&result)).await;
    let by_second = with_warnings(started(queued_backup(0x21)), 4);
    save(&second, &by_second, None).await;

    for store in [&first, &second] {
        let one = store.get(id(0x20)).await.expect("reading works");
        assert_eq!(
            one,
            Some(OperationDetail {
                record: OperationRecord::of(&by_first, Some(&result)),
                warnings: Vec::new(),
            })
        );
        let two = store.get(id(0x21)).await.expect("reading works");
        assert_eq!(
            two,
            Some(OperationDetail {
                record: OperationRecord::of(&by_second, None),
                warnings: by_second.warnings().to_vec(),
            })
        );
        let page = store
            .list(&HistoryQuery::default())
            .await
            .expect("listing works");
        assert_eq!(
            page.operations.iter().map(|r| r.id).collect::<Vec<_>>(),
            [id(0x21), id(0x20)],
            "both handles list both operations"
        );
    }

    // A later save through one handle replaces what the other one wrote.
    let mut later = by_second.clone();
    later.succeed(at(90)).expect("a running operation succeeds");
    save(&first, &later, None).await;
    let seen = second.get(id(0x21)).await.expect("reading works");
    assert_eq!(
        seen.map(|detail| detail.record),
        Some(OperationRecord::of(&later, None))
    );
}

/// A 0.6.0 log, the baseline and nothing after it, that holds operations
/// takes migration 0003 with each row kept as it was: a hub run of that
/// release names no session (decision 176).
#[tokio::test]
async fn a_0_6_0_log_holding_operations_takes_the_hub_commands_migration() {
    use std::borrow::Cow;

    use sqlx::migrate::Migrator;
    use sqlx::sqlite::SqliteConnectOptions;
    use sqlx::{ConnectOptions as _, Connection as _};

    static MIGRATOR: Migrator = sqlx::migrate!("../../../migrations");
    let scratch = Scratch::new();
    let baseline = Migrator {
        migrations: Cow::Owned(
            MIGRATOR
                .iter()
                .filter(|migration| migration.version == 1)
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
        .expect("the 0.6.0 database is created");
    baseline
        .run(&mut raw)
        .await
        .expect("the baseline is applied");
    for (n, trigger) in [(0x60, "manual"), (0x61, "hub")] {
        sqlx::query(
            r#"INSERT INTO operations (id, kind, "trigger", status, queued_at)
               VALUES (?, 'backup', ?, 'queued', ?)"#,
        )
        .bind(id_text(n))
        .bind(trigger)
        .bind(ms(0))
        .execute(&mut raw)
        .await
        .expect("a 0.6.0 row is written");
    }
    raw.close().await.expect("the 0.6.0 connection closes");

    let store = scratch.open().await;
    let versions: Vec<i64> = migration_rows(&scratch)
        .await
        .into_iter()
        .map(|(version, ..)| version)
        .collect();
    assert_eq!(
        versions,
        [
            1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24,
            25, 26, 27, 28, 29, 30, 31, 32
        ]
    );
    let trigger = async |n| {
        store
            .get(id(n))
            .await
            .expect("the log is read")
            .map(|detail| detail.record.trigger)
    };
    assert_eq!(trigger(0x60).await, Some(Trigger::Manual));
    assert_eq!(trigger(0x61).await, Some(Trigger::Hub { asked_by: None }));
}

/// Every row of `table`, each column through SQLite's `quote`, in rowid
/// order: what a rebuild must keep, byte for byte.
async fn dump(conn: &mut sqlx::SqliteConnection, table: &str) -> Vec<String> {
    let columns: Vec<String> = sqlx::query_scalar("SELECT name FROM pragma_table_info(?)")
        .bind(table)
        .fetch_all(&mut *conn)
        .await
        .expect("the columns are read");
    let quoted = columns
        .iter()
        .map(|column| format!("quote(\"{column}\")"))
        .collect::<Vec<_>>()
        .join(" || '|' || ");
    // The table names are the test's own and the column names SQLite's.
    let mut rows: Vec<String> = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT {quoted} FROM {table} ORDER BY rowid"
    )))
    .fetch_all(&mut *conn)
    .await
    .expect("the rows are read");
    rows.insert(0, columns.join(","));
    rows
}

/// The indexes on `table`, by name and the statement that made each.
async fn indexes(conn: &mut sqlx::SqliteConnection, table: &str) -> Vec<(String, Option<String>)> {
    sqlx::query_as(
        "SELECT name, sql FROM sqlite_master WHERE type = 'index' AND tbl_name = ? ORDER BY name",
    )
    .bind(table)
    .fetch_all(conn)
    .await
    .expect("the indexes are read")
}

/// A log holding operations of every shape, and the warnings that point at
/// them, takes migration 0006, which rebuilds the operations table to allow
/// the owed trigger (decision 183): every row of both tables reads back as it
/// was, the indexes are the same, the warnings' foreign key still holds and
/// still cascades, and an owed row is now allowed.
#[tokio::test]
async fn a_log_holding_operations_takes_the_owed_trigger_migration_with_every_row_kept() {
    use std::borrow::Cow;

    use sqlx::migrate::Migrator;
    use sqlx::sqlite::SqliteConnectOptions;
    use sqlx::{ConnectOptions as _, Connection as _};

    static MIGRATOR: Migrator = sqlx::migrate!("../../../migrations");
    let scratch = Scratch::new();
    let before_owed = Migrator {
        migrations: Cow::Owned(
            MIGRATOR
                .iter()
                .filter(|migration| migration.version < 6)
                .cloned()
                .collect(),
        ),
        ..Migrator::DEFAULT
    };
    let connect = async || {
        SqliteConnectOptions::new()
            .filename(scratch.path())
            .create_if_missing(true)
            .connect()
            .await
            .expect("the log is opened directly")
    };
    let mut raw = connect().await;
    before_owed
        .run(&mut raw)
        .await
        .expect("the migrations before 0006 are applied");
    for statement in [
        r#"INSERT INTO operations (id, kind, plan_id, repo_uuid, "trigger", status, queued_at,
             started_at, finished_at, snapshot_id, summary_json, warning_count, location_no,
             locations_json)
           VALUES ('01J00000000000000000000060', 'backup', 'p1', 'r1', 'schedule',
             'succeeded_with_warnings', 1, 2, 3, 'snap', '{"files":1}', 2, 1, '[1,2]')"#,
        r#"INSERT INTO operations (id, kind, "trigger", status, queued_at, started_at,
             finished_at, error_code, error_args, error_detail)
           VALUES ('01J00000000000000000000061', 'prune', 'retry', 'failed', 4, 5, 6,
             'daemon-stopped', '{}', 'stopped')"#,
        r#"INSERT INTO operations (id, kind, "trigger", status, queued_at, token_id, token_label,
             repo_alias, entry, restored_to)
           VALUES ('01J00000000000000000000062', 'restore', 'api-token', 'queued', 7, 't1',
             'label', 'alias', '/a', '/b')"#,
        r#"INSERT INTO operations (id, kind, "trigger", status, queued_at, started_at, hub_session)
           VALUES ('01J00000000000000000000063', 'check', 'hub', 'running', 8, 9,
             '0123456789abcdef')"#,
        r#"INSERT INTO op_warnings (op_id, item, during, code, detail)
           VALUES ('01J00000000000000000000060', NULL, 'backup', 'w1', 'd1'),
                  ('01J00000000000000000000060', '', NULL, NULL, NULL)"#,
    ] {
        sqlx::query(statement)
            .execute(&mut raw)
            .await
            .expect("a row of the log before 0006 is written");
    }
    let operations = dump(&mut raw, "operations").await;
    let warnings = dump(&mut raw, "op_warnings").await;
    let operation_indexes = indexes(&mut raw, "operations").await;
    raw.close().await.expect("the direct connection closes");

    scratch.open().await.close().await;

    let mut raw = connect().await;
    let applied: Vec<i64> =
        sqlx::query_scalar("SELECT version FROM _sqlx_migrations ORDER BY version")
            .fetch_all(&mut raw)
            .await
            .expect("the migrations are read");
    assert_eq!(
        applied,
        [
            1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24,
            25, 26, 27, 28, 29, 30, 31, 32
        ],
        "0006 and each after it are applied"
    );
    // 0024 adds `recovered_at`, NULL in each row: none ended with no finish
    // time.
    let operations: Vec<String> = operations
        .iter()
        .enumerate()
        .map(|(n, row)| {
            if n == 0 {
                format!("{row},recovered_at")
            } else {
                format!("{row}|NULL")
            }
        })
        .collect();
    assert_eq!(dump(&mut raw, "operations").await, operations);
    assert_eq!(dump(&mut raw, "op_warnings").await, warnings);
    // 0006 keeps every index; 0010, 0024 and 0028 add one each.
    let mut expected = operation_indexes;
    expected.push((
        "ops_by_repository".to_owned(),
        Some("CREATE INDEX ops_by_repository ON operations (repo_alias, kind, id DESC)".to_owned()),
    ));
    expected.push((
        "ops_index_damage".to_owned(),
        Some(
            "CREATE INDEX ops_index_damage ON operations (repo_uuid) WHERE error_code IN \
             ('repository-index-incomplete', 'prune-refused-repository-damaged')"
                .to_owned(),
        ),
    ));
    expected.push((
        "ops_packs_missing".to_owned(),
        Some(
            "CREATE INDEX ops_packs_missing ON operations (repo_uuid) WHERE error_code = \
             'prune-refused-pack-missing' OR CASE WHEN json_valid(summary_json) THEN \
             json_extract(summary_json, '$.packs_missing') END > 0"
                .to_owned(),
        ),
    ));
    expected.sort();
    assert_eq!(indexes(&mut raw, "operations").await, expected);
    let broken: Vec<String> = sqlx::query_scalar("SELECT \"table\" FROM pragma_foreign_key_check")
        .fetch_all(&mut raw)
        .await
        .expect("the foreign keys are checked");
    assert!(
        broken.is_empty(),
        "no warning lost its operation: {broken:?}"
    );
    sqlx::query(
        r#"INSERT INTO operations (id, kind, "trigger", status, queued_at)
           VALUES ('01J00000000000000000000064', 'backup', 'owed', 'queued', 10)"#,
    )
    .execute(&mut raw)
    .await
    .expect("an owed row is allowed after 0006");
    sqlx::query("PRAGMA foreign_keys = ON")
        .execute(&mut raw)
        .await
        .expect("foreign keys are on");
    sqlx::query("DELETE FROM operations WHERE id = '01J00000000000000000000060'")
        .execute(&mut raw)
        .await
        .expect("an operation is deleted");
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM op_warnings")
        .fetch_one(&mut raw)
        .await
        .expect("the warnings are counted");
    assert_eq!(
        left, 0,
        "the warnings' foreign key still cascades to the rebuilt table"
    );
}

/// A log holding skipped runs, and a hub's skipped maintenance of its
/// machines, takes migration 0011, which rebuilds both tables to allow the
/// reason `restart` (#1810): every row reads back as it was, the indexes are
/// the same, and a `restart` row is now allowed in each.
#[tokio::test]
async fn a_log_holding_skipped_runs_takes_the_restart_reason_migration_with_every_row_kept() {
    use std::borrow::Cow;

    use sqlx::migrate::Migrator;
    use sqlx::sqlite::SqliteConnectOptions;
    use sqlx::{ConnectOptions as _, Connection as _};

    static MIGRATOR: Migrator = sqlx::migrate!("../../../migrations");
    let scratch = Scratch::new();
    let before_restart = Migrator {
        migrations: Cow::Owned(
            MIGRATOR
                .iter()
                .filter(|migration| migration.version < 11)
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
        .expect("the log is opened directly");
    before_restart
        .run(&mut raw)
        .await
        .expect("the migrations before 0011 are applied");
    for statement in [
        "INSERT INTO machines (id, pubkey, hostname, hostname_key, status, status_at, counter,
             last_seen)
           VALUES ('00000000-0000-0000-0000-000000000001', zeroblob(32), 'Laptop', 'laptop',
             'approved', 10, '00000000000000000000', 20)",
        "INSERT INTO skipped_runs (plan_id, alias, kind, due, skipped_at, reason)
           VALUES ('p1', NULL, NULL, 1, 2, 'on-battery')",
        "INSERT INTO skipped_runs (plan_id, alias, kind, due, skipped_at, reason)
           VALUES (NULL, 'nas', 'prune', 3, 4, 'held-by-backups')",
        "INSERT INTO sync_skipped_maintenance (machine_id, place, alias, kind, reason, skipped_at)
           VALUES ('00000000-0000-0000-0000-000000000001', 0, 'nas', 'check', 'run-going', 5)",
    ] {
        sqlx::query(statement)
            .execute(&mut raw)
            .await
            .expect("a row from before 0011 is written");
    }
    let skipped = dump(&mut raw, "skipped_runs").await;
    let synced = dump(&mut raw, "sync_skipped_maintenance").await;
    let skipped_indexes = indexes(&mut raw, "skipped_runs").await;
    let synced_indexes = indexes(&mut raw, "sync_skipped_maintenance").await;

    MIGRATOR.run(&mut raw).await.expect("0011 is applied");

    assert_eq!(dump(&mut raw, "skipped_runs").await, skipped);
    assert_eq!(dump(&mut raw, "sync_skipped_maintenance").await, synced);
    assert_eq!(indexes(&mut raw, "skipped_runs").await, skipped_indexes);
    assert_eq!(
        indexes(&mut raw, "sync_skipped_maintenance").await,
        synced_indexes
    );
    for statement in [
        "INSERT INTO skipped_runs (plan_id, alias, kind, due, skipped_at, reason)
           VALUES (NULL, 'nas', 'check', 6, 7, 'restart')",
        "INSERT INTO sync_skipped_maintenance (machine_id, place, alias, kind, reason, skipped_at)
           VALUES ('00000000-0000-0000-0000-000000000001', 1, 'nas', 'prune', 'restart', 8)",
    ] {
        sqlx::query(statement)
            .execute(&mut raw)
            .await
            .expect("a restart row is allowed");
    }
    raw.close().await.expect("the direct connection closes");
}

/// A plan scheduled before migration 0013 is counted from the migration, as
/// no earlier time is known, never from 1970, which would make a plan never
/// backed up overdue at once (decision 198, point 3); and a hub's plans a
/// machine reported before it tell no overdue instant.
#[tokio::test]
async fn a_plan_scheduled_before_the_overdue_migration_counts_from_the_migration() {
    use std::borrow::Cow;

    use sqlx::migrate::Migrator;
    use sqlx::sqlite::SqliteConnectOptions;
    use sqlx::{ConnectOptions as _, Connection as _};

    static MIGRATOR: Migrator = sqlx::migrate!("../../../migrations");
    let scratch = Scratch::new();
    let before_overdue = Migrator {
        migrations: Cow::Owned(
            MIGRATOR
                .iter()
                .filter(|migration| migration.version < 13)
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
        .expect("the log is opened directly");
    before_overdue
        .run(&mut raw)
        .await
        .expect("the migrations before 0013 are applied");
    for statement in [
        "INSERT INTO schedule_state (plan_id, next_run) VALUES ('home', 1800000000000)",
        "INSERT INTO machines (id, pubkey, hostname, hostname_key, status, status_at, counter,
             last_seen)
           VALUES ('00000000-0000-0000-0000-000000000001', zeroblob(32), 'Laptop', 'laptop',
             'approved', 10, '00000000000000000000', 20)",
        "INSERT INTO sync_plans (machine_id, place, plan_id, next_run)
           VALUES ('00000000-0000-0000-0000-000000000001', 0, 'home', 1800000000)",
    ] {
        sqlx::query(statement)
            .execute(&mut raw)
            .await
            .expect("a row from before 0013 is written");
    }
    let before = domain::Timestamp::now().as_millisecond() / 1000 * 1000;

    MIGRATOR.run(&mut raw).await.expect("0013 is applied");

    let since: i64 = sqlx::query("SELECT since FROM schedule_state WHERE plan_id = 'home'")
        .fetch_one(&mut raw)
        .await
        .expect("the planned run is kept")
        .get("since");
    let after = domain::Timestamp::now().as_millisecond();
    assert!(
        (before..=after).contains(&since),
        "since {since}, migrated between {before} and {after}"
    );
    let told = sqlx::query("SELECT overdue_at, never_overdue FROM sync_plans")
        .fetch_one(&mut raw)
        .await
        .expect("the machine's plan is kept");
    let told: (Option<i64>, i64) = (told.get("overdue_at"), told.get("never_overdue"));
    assert_eq!(told, (None, 0));
    raw.close().await.expect("the direct connection closes");
}

/// An operation a start ended before migration 0024, with no finish time
/// (decision 40), is dated by the migration, the earliest time known to be
/// after it ended, never by its own start, so what it noticed isn't dated
/// before it noticed it (#2232). An operation that finished, or is still
/// running, isn't dated so.
#[tokio::test]
async fn an_operation_a_start_ended_before_the_index_damage_migration_is_dated_by_it() {
    use std::borrow::Cow;

    use sqlx::migrate::Migrator;
    use sqlx::sqlite::SqliteConnectOptions;
    use sqlx::{ConnectOptions as _, Connection as _};

    static MIGRATOR: Migrator = sqlx::migrate!("../../../migrations");
    let scratch = Scratch::new();
    let before_index_damage = Migrator {
        migrations: Cow::Owned(
            MIGRATOR
                .iter()
                .filter(|migration| migration.version < 24)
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
        .expect("the log is opened directly");
    before_index_damage
        .run(&mut raw)
        .await
        .expect("the migrations before 0024 are applied");
    for statement in [
        r#"INSERT INTO operations (id, kind, "trigger", status, queued_at, started_at,
             error_code, error_args)
           VALUES ('01J00000000000000000000070', 'backup', 'manual', 'failed', 1, 2,
             'daemon-stopped', '[]')"#,
        r#"INSERT INTO operations (id, kind, "trigger", status, queued_at, started_at,
             finished_at, error_code, error_args)
           VALUES ('01J00000000000000000000071', 'backup', 'manual', 'failed', 3, 4, 5,
             'repository-index-incomplete', '[]')"#,
        r#"INSERT INTO operations (id, kind, "trigger", status, queued_at, started_at)
           VALUES ('01J00000000000000000000072', 'backup', 'manual', 'running', 6, 7)"#,
    ] {
        sqlx::query(statement)
            .execute(&mut raw)
            .await
            .expect("a row from before 0024 is written");
    }
    let before = domain::Timestamp::now().as_millisecond() / 1000 * 1000;

    MIGRATOR.run(&mut raw).await.expect("0024 is applied");

    let dated: Vec<Option<i64>> =
        sqlx::query_scalar("SELECT recovered_at FROM operations ORDER BY id")
            .fetch_all(&mut raw)
            .await
            .expect("the operations are kept");
    let after = domain::Timestamp::now().as_millisecond();
    assert!(
        matches!(dated.as_slice(), [Some(at), None, None] if (before..=after).contains(at)),
        "{dated:?}, migrated between {before} and {after}"
    );
    raw.close().await.expect("the direct connection closes");
}

/// A hub's registry from before migration 0015 takes it with every machine
/// it already knew of as a reporter: one by its last report, one by the
/// lease it holds with no report, so the hub's own claim, after its start,
/// still waits for both (I1; decision 207, #2027). A lease a removed
/// machine still holds, or one released, makes nobody a reporter, and the
/// upgrade still succeeds.
#[tokio::test]
async fn a_registry_takes_the_reporters_migration_with_each_known_machine_a_reporter() {
    use std::borrow::Cow;
    use std::collections::BTreeSet;

    use app::ports::OwnershipRegistry as _;
    use domain::{AgentId, RepositoryId, Uuid};
    use sqlx::migrate::Migrator;
    use sqlx::sqlite::SqliteConnectOptions;
    use sqlx::{ConnectOptions as _, Connection as _};

    static MIGRATOR: Migrator = sqlx::migrate!("../../../migrations");
    let scratch = Scratch::new();
    let before_reporters = Migrator {
        migrations: Cow::Owned(
            MIGRATOR
                .iter()
                .filter(|migration| migration.version < 15)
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
        .expect("the registry is opened directly");
    before_reporters
        .run(&mut raw)
        .await
        .expect("the migrations before 0015 are applied");
    let reported = "a".repeat(64);
    let held = "b".repeat(64);
    // 64 hexadecimal digits each: `reported`, `held`, and the removed
    // machine's and the released leases' repositories.
    for statement in [
        "INSERT INTO machines (id, pubkey, hostname, hostname_key, status, status_at, counter,
             last_seen)
           VALUES ('00000000-0000-0000-0000-000000000001', zeroblob(32), 'Laptop', 'laptop',
             'approved', 10, '00000000000000000000', 20)",
        "INSERT INTO machines (id, pubkey, hostname, hostname_key, status, status_at, counter,
             last_seen)
           VALUES ('00000000-0000-0000-0000-000000000002', zeroblob(32), 'Desktop', 'desktop',
             'approved', 10, '00000000000000000000', 20)",
        "INSERT INTO ownership_reports (machine_id, repo_id, reported_at)
           VALUES ('00000000-0000-0000-0000-000000000001', replace(hex(zeroblob(32)), '0', 'a'),
             30)",
        "INSERT INTO repository_owners (repo_id, last_epoch, holder, epoch, expires_at)
           VALUES (replace(hex(zeroblob(32)), '0', 'b'), 1,
             '00000000-0000-0000-0000-000000000002', 1, 1800000000000)",
        "INSERT INTO repository_owners (repo_id, last_epoch, holder, epoch, expires_at)
           VALUES (replace(hex(zeroblob(32)), '0', 'c'), 1,
             '00000000-0000-0000-0000-000000000003', 1, 1800000000000)",
        "INSERT INTO repository_owners (repo_id, last_epoch, holder, epoch, expires_at)
           VALUES (replace(hex(zeroblob(32)), '0', 'd'), 2, NULL, NULL, NULL)",
    ] {
        sqlx::query(statement)
            .execute(&mut raw)
            .await
            .expect("a row from before 0015 is written");
    }
    raw.close().await.expect("the direct connection closes");

    let store = scratch.open().await;
    let reporters = async |repository: &str| {
        store
            .reporters(&RepositoryId::parse(repository).expect("a repository ID"))
            .await
            .expect("the reporters are read")
    };
    let machine = |n| AgentId::from_uuid(Uuid::from_u128(n));
    assert_eq!(reporters(&reported).await, BTreeSet::from([machine(1)]));
    assert_eq!(reporters(&held).await, BTreeSet::from([machine(2)]));
    assert_eq!(
        reporters(&"c".repeat(64)).await,
        BTreeSet::new(),
        "a removed machine's lease makes it no reporter"
    );
    assert_eq!(
        reporters(&"d".repeat(64)).await,
        BTreeSet::new(),
        "a released lease names no holder"
    );
}
