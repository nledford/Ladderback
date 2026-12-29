//! A row this version didn't write is reported as corrupt, naming the column
//! and the operation: never read as a default, never a panic. The rows are
//! inserted with a connection of our own, the way damage or another program
//! would put them there, past the schema's CHECKs (as a later version that
//! relaxed one could). A value of another type the STRICT tables refuse
//! themselves (decision 165), so no case here writes one.

mod support;

use app::ports::{
    BackupSummary, EngineResult, HistoryQuery, OperationRecord, OperationStore, PageSize,
    ScheduleStore, StoreError,
};
use domain::Timestamp;
use domain::execution::{FailureReason, HookEnd, OperationKind, OperationStatus, Target, Trigger};
use domain::execution::{Warning, WarningKind};
use sqlx::sqlite::SqliteConnection;
use support::*;

/// One value of one column.
#[derive(Clone, Debug)]
enum Cell {
    Null,
    Int(i64),
    Real(f64),
    Text(String),
}

impl From<&str> for Cell {
    fn from(text: &str) -> Self {
        Self::Text(text.to_owned())
    }
}

impl From<String> for Cell {
    fn from(text: String) -> Self {
        Self::Text(text)
    }
}

impl From<i64> for Cell {
    fn from(number: i64) -> Self {
        Self::Int(number)
    }
}

impl From<f64> for Cell {
    fn from(number: f64) -> Self {
        Self::Real(number)
    }
}

/// Milliseconds since the Unix epoch, for `seconds` after the tests' instant.
fn ms(seconds: i64) -> i64 {
    (1_800_000_000 + seconds) * 1000
}

/// One row of `operations`, column by column.
#[derive(Clone, Debug)]
struct RawRow {
    cells: Vec<(&'static str, Cell)>,
}

impl RawRow {
    /// The row this version writes for a succeeded backup with its result:
    /// one rule away from every row the cases below break.
    fn succeeded_backup(id: &str) -> Self {
        let summary = format!(
            r#"{{"type":"backup","repository":"{REPOSITORY_HEX}","snapshot":"{SNAPSHOT_HEX}","parent":null,"files_new":1,"files_changed":2,"files_unmodified":3,"data_added":4,"data_added_packed":5,"error_count":6}}"#
        );
        Self {
            cells: vec![
                ("id", id.into()),
                ("kind", "backup".into()),
                ("plan_id", "demo-home".into()),
                ("repo_uuid", REPOSITORY_HEX.into()),
                ("trigger", "schedule".into()),
                ("status", "succeeded".into()),
                ("queued_at", ms(0).into()),
                ("started_at", ms(10).into()),
                ("finished_at", ms(70).into()),
                ("snapshot_id", SNAPSHOT_HEX.into()),
                ("summary_json", summary.into()),
                ("error_code", Cell::Null),
                ("error_args", Cell::Null),
                ("error_detail", Cell::Null),
                ("warning_count", 0_i64.into()),
            ],
        }
    }

    /// The row this version writes for a backup that failed with a message
    /// from the engine.
    fn failed(id: &str) -> Self {
        Self::succeeded_backup(id)
            .with("status", "failed")
            .null("snapshot_id")
            .null("summary_json")
            .with("error_code", "operation-failed")
            .with("error_args", "[]")
            .with("error_detail", "repository not found")
    }

    /// The row with `column` set to `cell`. A column the row doesn't fill
    /// yet, one it leaves to its default as a row of a backup does
    /// (`repo_alias`), is added.
    fn with(mut self, column: &'static str, cell: impl Into<Cell>) -> Self {
        let cell = cell.into();
        match self.cells.iter_mut().find(|(name, _)| *name == column) {
            Some(slot) => slot.1 = cell,
            None => self.cells.push((column, cell)),
        }
        self
    }

    fn null(self, column: &'static str) -> Self {
        self.with(column, Cell::Null)
    }

    /// A backup whose `summary_json` is `summary` and which has no snapshot
    /// column of its own, so only the summary can be wrong.
    fn summarized(id: &str, summary: impl Into<Cell>) -> Self {
        Self::succeeded_backup(id)
            .null("snapshot_id")
            .with("summary_json", summary)
    }

    async fn insert(&self, conn: &mut SqliteConnection) {
        let columns: Vec<String> = self
            .cells
            .iter()
            .map(|(name, _)| format!("\"{name}\""))
            .collect();
        let marks = vec!["?"; self.cells.len()];
        let sql = format!(
            "INSERT INTO operations ({}) VALUES ({})",
            columns.join(", "),
            marks.join(", ")
        );
        let mut query = sqlx::query(sqlx::AssertSqlSafe(sql));
        for (_, cell) in &self.cells {
            query = match cell {
                Cell::Null => query.bind(None::<i64>),
                Cell::Int(number) => query.bind(*number),
                Cell::Real(number) => query.bind(*number),
                Cell::Text(text) => query.bind(text.clone()),
            };
        }
        query
            .execute(&mut *conn)
            .await
            .expect("the raw row is inserted");
    }
}

/// A row, and the one rule it breaks.
struct Case {
    name: &'static str,
    row: RawRow,
    /// The column the report must name.
    column: &'static str,
    /// Whether `get` can address the row: one whose ID isn't the text this
    /// version writes for any ID can only be met by listing.
    found_by_id: bool,
}

/// The ID the cases' rows have, and the neighbor's, which is newer.
const BAD: u128 = 0x01;
const GOOD: u128 = 0x7f;

fn broken(name: &'static str, column: &'static str, row: RawRow) -> Case {
    Case {
        name,
        row,
        column,
        found_by_id: true,
    }
}

fn unaddressable(name: &'static str, row: RawRow) -> Case {
    Case {
        name,
        row,
        column: "id",
        found_by_id: false,
    }
}

/// A failed backup whose error columns are `code`, `args` and `detail`.
fn error_of(code: &str, args: Cell, detail: Cell) -> RawRow {
    RawRow::failed(&id_text(BAD))
        .with("error_code", code)
        .with("error_args", args)
        .with("error_detail", detail)
}

fn bad_summary(summary: &str) -> RawRow {
    RawRow::summarized(&id_text(BAD), summary)
}

fn good() -> RawRow {
    RawRow::succeeded_backup(&id_text(BAD))
}

fn cases() -> Vec<Case> {
    let text = |value: &str| Cell::from(value);
    let wrong_args = |exit_code: &str| {
        text(&format!(
            r#"[["exit_code",{{"type":"text","value":"{exit_code}"}}]]"#
        ))
    };
    vec![
        // What the operation is and where it stands.
        broken(
            "an unknown status",
            "status",
            good().with("status", "paused"),
        ),
        broken(
            "a status in the wrong case",
            "status",
            good().with("status", "Succeeded"),
        ),
        broken("an empty status", "status", good().with("status", "")),
        broken("an unknown kind", "kind", good().with("kind", "copy")),
        broken(
            "an unknown trigger",
            "trigger",
            good().with("trigger", "cron"),
        ),
        broken(
            "an API token trigger with no token ID",
            "token_id",
            good()
                .with("trigger", "api-token")
                .with("token_label", "nightly-mcp"),
        ),
        broken(
            "an API token trigger with no token label",
            "token_label",
            good()
                .with("trigger", "api-token")
                .with("token_id", "abcdefghijkl"),
        ),
        broken(
            "an API token trigger whose ID is no token ID",
            "token_id",
            good()
                .with("trigger", "api-token")
                .with("token_id", "ABCDEFGHIJKL")
                .with("token_label", "nightly-mcp"),
        ),
        broken(
            "an API token trigger whose label is blank",
            "token_label",
            good()
                .with("trigger", "api-token")
                .with("token_id", "abcdefghijkl")
                .with("token_label", "   "),
        ),
        broken(
            "a token ID on an operation no token started",
            "token_id",
            good().with("token_id", "abcdefghijkl"),
        ),
        broken(
            "a token label on an operation no token started",
            "token_label",
            good().with("token_label", "nightly-mcp"),
        ),
        // Why it failed.
        broken(
            "a failed operation with no error code",
            "error_code",
            RawRow::failed(&id_text(BAD)).null("error_code"),
        ),
        broken(
            "an error code from a newer version",
            "error_code",
            error_of("quota-exceeded", text("[]"), text("x")),
        ),
        broken(
            "the unknown error code itself",
            "error_code",
            error_of("unknown", text("[]"), text("x")),
        ),
        broken(
            "a failed operation with no arguments",
            "error_args",
            error_of("deadline-passed", Cell::Null, Cell::Null),
        ),
        broken(
            "arguments that are not JSON",
            "error_args",
            error_of("deadline-passed", text("exit_code=3"), Cell::Null),
        ),
        broken(
            "arguments that are an object, not a list of pairs",
            "error_args",
            error_of("engine-exited", text(r#"{"exit_code":"3"}"#), Cell::Null),
        ),
        broken(
            "an argument that is not a pair",
            "error_args",
            error_of("engine-exited", text(r#"[["exit_code"]]"#), Cell::Null),
        ),
        broken(
            "an exit code that is not text",
            "error_args",
            error_of(
                "engine-exited",
                text(r#"[["exit_code",{"type":"count","value":3}]]"#),
                Cell::Null,
            ),
        ),
        broken(
            "an exit code that is not a number",
            "error_args",
            error_of("engine-exited", wrong_args("three"), Cell::Null),
        ),
        broken(
            "an exit code too large for a process",
            "error_args",
            error_of("engine-exited", wrong_args("2147483648"), Cell::Null),
        ),
        broken(
            "a transition nobody knows",
            "error_args",
            error_of(
                "protocol-violated",
                text(r#"[["transition",{"type":"text","value":"teleport"}]]"#),
                Cell::Null,
            ),
        ),
        broken(
            "a protocol violation that names no transition",
            "error_args",
            error_of("protocol-violated", text("[]"), Cell::Null),
        ),
        broken(
            "a transition that is not text",
            "error_args",
            error_of(
                "protocol-violated",
                text(r#"[["transition",{"type":"count","value":1}]]"#),
                Cell::Null,
            ),
        ),
        broken(
            "a hook level nobody knows",
            "error_args",
            error_of(
                "hook-failed",
                text(
                    r#"[["level",{"type":"text","value":"agent"}],["position",{"type":"text","value":"1"}]]"#,
                ),
                Cell::Null,
            ),
        ),
        broken(
            "a hook level without its place",
            "error_args",
            error_of(
                "hook-failed",
                text(r#"[["level",{"type":"text","value":"plan"}]]"#),
                Cell::Null,
            ),
        ),
        broken(
            "a hook place without its level",
            "error_args",
            error_of(
                "hook-failed",
                text(r#"[["position",{"type":"text","value":"1"}]]"#),
                Cell::Null,
            ),
        ),
        broken(
            "a hook status on an end that is no exit",
            "error_args",
            error_of(
                "hook-failed",
                text(
                    r#"[["ended",{"type":"text","value":"signal"}],["exit_code",{"type":"text","value":"3"}]]"#,
                ),
                Cell::Null,
            ),
        ),
        broken(
            "a hook place counted from 0",
            "error_args",
            error_of(
                "hook-failed",
                text(
                    r#"[["level",{"type":"text","value":"plan"}],["position",{"type":"text","value":"0"}]]"#,
                ),
                Cell::Null,
            ),
        ),
        broken(
            "a hook end nobody knows",
            "error_args",
            error_of(
                "hook-failed",
                text(r#"[["ended",{"type":"text","value":"crashed"}]]"#),
                Cell::Null,
            ),
        ),
        broken(
            "a hook exit without its status",
            "error_args",
            error_of(
                "hook-failed",
                text(r#"[["ended",{"type":"text","value":"exit"}]]"#),
                Cell::Null,
            ),
        ),
        broken(
            "a hook level that is not text",
            "error_args",
            error_of(
                "hook-failed",
                text(
                    r#"[["level",{"type":"count","value":1}],["position",{"type":"text","value":"1"}]]"#,
                ),
                Cell::Null,
            ),
        ),
        broken(
            "a hook place that is not text",
            "error_args",
            error_of(
                "hook-failed",
                text(
                    r#"[["level",{"type":"text","value":"plan"}],["position",{"type":"count","value":1}]]"#,
                ),
                Cell::Null,
            ),
        ),
        broken(
            "a hook end that is not text",
            "error_args",
            error_of(
                "hook-failed",
                text(r#"[["ended",{"type":"count","value":1}]]"#),
                Cell::Null,
            ),
        ),
        broken(
            "a hook place that is no number",
            "error_args",
            error_of(
                "hook-failed",
                text(
                    r#"[["level",{"type":"text","value":"plan"}],["position",{"type":"text","value":"one"}]]"#,
                ),
                Cell::Null,
            ),
        ),
        broken(
            "a hook place past the largest a list can have",
            "error_args",
            error_of(
                "hook-failed",
                text(
                    r#"[["level",{"type":"text","value":"plan"}],["position",{"type":"text","value":"4294967296"}]]"#,
                ),
                Cell::Null,
            ),
        ),
        // The store writes a place as plain digits; a sign or a leading zero
        // is no row it wrote, so it isn't quietly rewritten on the next save.
        broken(
            "a hook place with a sign",
            "error_args",
            error_of(
                "hook-failed",
                text(
                    r#"[["level",{"type":"text","value":"plan"}],["position",{"type":"text","value":"+1"}]]"#,
                ),
                Cell::Null,
            ),
        ),
        broken(
            "a hook place with a leading zero",
            "error_args",
            error_of(
                "hook-failed",
                text(
                    r#"[["level",{"type":"text","value":"plan"}],["position",{"type":"text","value":"01"}]]"#,
                ),
                Cell::Null,
            ),
        ),
        broken(
            "an engine failure without its message",
            "error_detail",
            error_of("operation-failed", text("[]"), Cell::Null),
        ),
        broken(
            "an engine that was unavailable, without its message",
            "error_detail",
            error_of("engine-unavailable", text("[]"), Cell::Null),
        ),
        broken(
            "a rejected job without its message",
            "error_detail",
            error_of("invalid-job-spec", text("[]"), Cell::Null),
        ),
        broken(
            "an error code on an operation that succeeded",
            "error_code",
            good().with("error_code", "deadline-passed"),
        ),
        broken(
            "error arguments on an operation that succeeded",
            "error_args",
            good().with("error_args", "[]"),
        ),
        broken(
            "an error message on an operation that succeeded",
            "error_detail",
            good().with("error_detail", "x"),
        ),
        // What it produced.
        broken(
            "a summary that is not JSON",
            "summary_json",
            bad_summary("{not json"),
        ),
        broken(
            "a summary that is the JSON null",
            "summary_json",
            bad_summary("null"),
        ),
        broken(
            "a summary of an unknown type",
            "summary_json",
            bad_summary(r#"{"type":"copy"}"#),
        ),
        broken(
            "a summary with no type",
            "summary_json",
            bad_summary(r#"{"steps_completed":3}"#),
        ),
        broken(
            "a count that is text",
            "summary_json",
            bad_summary(r#"{"type":"fake","steps_completed":"many"}"#),
        ),
        broken(
            "a count that is negative",
            "summary_json",
            bad_summary(r#"{"type":"fake","steps_completed":-1}"#),
        ),
        broken(
            "a count that is missing",
            "summary_json",
            bad_summary(r#"{"type":"fake"}"#),
        ),
        broken(
            "a backup summary with its fields missing",
            "summary_json",
            bad_summary(r#"{"type":"backup"}"#),
        ),
        broken(
            "a summary with an invalid snapshot ID",
            "summary_json",
            bad_summary(&format!(
                r#"{{"type":"backup","repository":"{REPOSITORY_HEX}","snapshot":"zz","parent":null,"files_new":1,"files_changed":2,"files_unmodified":3,"data_added":4,"data_added_packed":5,"error_count":6}}"#
            )),
        ),
        broken(
            "a check that read a part no check reads",
            "summary_json",
            bad_summary(&format!(
                r#"{{"type":"check","repository":"{REPOSITORY_HEX}","errors":0,"warnings":0,"read":"6/5"}}"#
            )),
        ),
        broken(
            "a check that read something that is no subset",
            "summary_json",
            bad_summary(&format!(
                r#"{{"type":"check","repository":"{REPOSITORY_HEX}","errors":0,"warnings":0,"read":"some"}}"#
            )),
        ),
        broken(
            "a check whose read is a number",
            "summary_json",
            bad_summary(&format!(
                r#"{{"type":"check","repository":"{REPOSITORY_HEX}","errors":0,"warnings":0,"read":5}}"#
            )),
        ),
        broken(
            "a summary with an invalid repository ID",
            "summary_json",
            bad_summary(r#"{"type":"repository","id":"abc"}"#),
        ),
        // The IDs.
        unaddressable(
            "an ID that is not a UUID",
            RawRow::succeeded_backup("not-a-uuid"),
        ),
        unaddressable(
            "an ID in upper case",
            RawRow::succeeded_backup(&id_text(0xab).to_uppercase()),
        ),
        unaddressable(
            "an ID without hyphens",
            RawRow::succeeded_backup(&format!("{BAD:032x}")),
        ),
        unaddressable(
            "an ID in braces",
            RawRow::succeeded_backup(&format!("{{{}}}", id_text(BAD))),
        ),
        broken(
            "an invalid plan ID",
            "plan_id",
            good().with("plan_id", "Demo Plan"),
        ),
        broken(
            "an invalid repository ID",
            "repo_uuid",
            good().with("repo_uuid", "repo"),
        ),
        broken(
            "an invalid repository alias",
            "repo_alias",
            good().with("repo_alias", "Demo Repo"),
        ),
        broken(
            "an invalid snapshot ID",
            "snapshot_id",
            good().with("snapshot_id", "snap"),
        ),
        broken(
            "a snapshot that isn't the backup's",
            "snapshot_id",
            good().with("snapshot_id", PARENT_HEX),
        ),
        broken(
            "a snapshot on an operation with no result",
            "snapshot_id",
            good().null("summary_json"),
        ),
        broken(
            "a backup result on an operation with no snapshot",
            "snapshot_id",
            good().null("snapshot_id"),
        ),
        // The times.
        broken(
            "a queued time past the last timestamp",
            "queued_at",
            good().with("queued_at", i64::MAX),
        ),
        broken(
            "a start in the year 10000",
            "started_at",
            good().with("started_at", 253_402_300_800_000_i64),
        ),
        broken(
            "a finish before the first timestamp",
            "finished_at",
            good().with("finished_at", i64::MIN),
        ),
        // The warning count.
        broken(
            "a negative warning count",
            "warning_count",
            good().with("warning_count", -1_i64),
        ),
        // The locations of a run's choice (decision 80).
        broken(
            "a used location with no locations recorded",
            "location_no",
            good().with("location_no", 1_i64),
        ),
        broken(
            "a used location that isn't the one the record says was used",
            "location_no",
            good()
                .with("location_no", 1_i64)
                .with("locations_json", LOCATIONS_USED_SECOND),
        ),
        broken(
            "a record of locations that used one, with no used location",
            "location_no",
            good().with("locations_json", LOCATIONS_USED_SECOND),
        ),
        broken(
            "a location whose outcome is no outcome",
            "locations_json",
            good().with(
                "locations_json",
                r#"[{"position":1,"address":"/srv/a","outcome":"teleported"}]"#,
            ),
        ),
        broken(
            "locations that aren't a list",
            "locations_json",
            good().with("locations_json", "{}"),
        ),
    ]
}

/// A choice that skipped the first location and used the second.
const LOCATIONS_USED_SECOND: &str = r#"[{"position":1,"address":"/srv/a","outcome":"silent"},{"position":2,"address":"/srv/b","outcome":"used"}]"#;

/// The report of a corrupt row, or a failed test.
fn corrupt<T: std::fmt::Debug>(outcome: Result<T, StoreError>, what: &str) -> String {
    match outcome {
        Err(StoreError::Corrupt { detail }) => detail,
        other => panic!("{what}: expected a corrupt-row report, got {other:?}"),
    }
}

fn expected_good_record() -> OperationRecord {
    OperationRecord {
        id: id(BAD),
        kind: OperationKind::Backup,
        trigger: Trigger::Schedule,
        target: Target {
            plan: Some(plan("demo-home")),
            repository: Some(repository()),
        },
        status: OperationStatus::Succeeded,
        queued_at: at(0),
        started_at: Some(at(10)),
        finished_at: Some(at(70)),
        warning_count: 0,
        warning_kinds: Vec::new(),
        // The raw row keeps no bytes processed, as an earlier build wrote it.
        result: Some(EngineResult::Backup(BackupSummary {
            parent: None,
            bytes_processed: None,
            ..backup_summary()
        })),
        repository_alias: None,
        locations: None,
        entry: None,
        restored_to: None,
    }
}

#[tokio::test]
async fn the_rows_the_cases_start_from_are_good() {
    let scratch = Scratch::new();
    let store = scratch.open().await;
    let mut raw = scratch.unchecked().await;
    RawRow::succeeded_backup(&id_text(BAD))
        .insert(&mut raw)
        .await;
    RawRow::failed(&id_text(0x02)).insert(&mut raw).await;

    let succeeded_one = store.get(id(BAD)).await;
    assert_eq!(
        succeeded_one.map(|found| found.map(|detail| detail.record)),
        Ok(Some(expected_good_record()))
    );
    let failed_one = store.get(id(0x02)).await.expect("reading works");
    assert_eq!(
        failed_one.map(|detail| detail.record.status),
        Some(OperationStatus::Failed {
            reason: FailureReason::EngineFailed {
                detail: "repository not found".to_owned()
            }
        })
    );
    let page = store
        .list(&HistoryQuery::default())
        .await
        .expect("listing works");
    assert_eq!(page.operations.len(), 2);
}

// A hook failure an earlier version kept records no more than the exit
// status, when there was one: it is read as a failure of no known hook,
// that exited with that status or ended without one (#480).
#[tokio::test]
async fn a_hook_failure_an_earlier_version_kept_is_still_read() {
    let scratch = Scratch::new();
    let store = scratch.open().await;
    let mut raw = scratch.unchecked().await;
    for (byte, args) in [
        (0x01, r#"[["exit_code",{"type":"text","value":"3"}]]"#),
        (0x02, "[]"),
    ] {
        RawRow::failed(&id_text(byte))
            .with("error_code", "hook-failed")
            .with("error_args", args)
            .null("error_detail")
            .insert(&mut raw)
            .await;
    }

    let status = async |byte| {
        store
            .get(id(byte))
            .await
            .expect("reading works")
            .map(|detail| detail.record.status)
    };
    assert_eq!(
        status(0x01).await,
        Some(OperationStatus::Failed {
            reason: FailureReason::HookFailed {
                hook: None,
                ended: Some(HookEnd::Exited { code: 3 }),
            }
        })
    );
    assert_eq!(
        status(0x02).await,
        Some(OperationStatus::Failed {
            reason: FailureReason::HookFailed {
                hook: None,
                ended: None,
            }
        })
    );
}

#[tokio::test]
async fn a_row_this_version_didnt_write_is_reported_as_corrupt() {
    let scratch = Scratch::new();
    let store = scratch.open().await;
    let neighbor = succeeded(queued_backup(GOOD));
    save(&store, &neighbor, None).await;
    let mut raw = scratch.unchecked().await;

    for case in cases() {
        case.row.insert(&mut raw).await;

        if case.found_by_id {
            let report = corrupt(store.get(id(BAD)).await, case.name);
            assert!(
                report.contains(&id_text(BAD)),
                "{}: the report names the operation: {report}",
                case.name
            );
            assert!(
                report.contains(case.column),
                "{}: the report names the column {}: {report}",
                case.name,
                case.column
            );
        }
        // The neighbor reads as it was saved, however damaged its neighbor.
        let found = store.get(id(GOOD)).await;
        assert_eq!(
            found.map(|found| found.map(|detail| detail.record)),
            Ok(Some(OperationRecord::of(&neighbor, None))),
            "{}: the neighbor is unaffected",
            case.name
        );
        // A page that holds the row can't be listed.
        let report = corrupt(store.list(&HistoryQuery::default()).await, case.name);
        assert!(
            report.contains(case.column),
            "{}: the listing's report names the column {}: {report}",
            case.name,
            case.column
        );

        sqlx::query("DELETE FROM operations WHERE id <> ?1")
            .bind(id_text(GOOD))
            .execute(&mut raw)
            .await
            .expect("the damaged row is removed");
    }
}

#[tokio::test]
async fn a_row_after_the_page_is_not_read() {
    let scratch = Scratch::new();
    let store = scratch.open().await;
    let newest = succeeded(queued_backup(GOOD));
    save(&store, &newest, None).await;
    let mut raw = scratch.unchecked().await;
    good().with("status", "paused").insert(&mut raw).await;

    // The page ends before the damaged row, which is only looked at to tell
    // that older operations remain.
    let query = HistoryQuery {
        limit: PageSize::new(1),
        ..HistoryQuery::default()
    };
    let page = store
        .list(&query)
        .await
        .expect("a page that stops short of it");
    assert_eq!(
        page.operations,
        [OperationRecord::of(&newest, None)],
        "the newest operation is listed"
    );
    assert_eq!(page.next, Some(id(GOOD)));

    // The next page reaches it.
    let after = HistoryQuery {
        after: page.next,
        ..HistoryQuery::default()
    };
    let report = corrupt(store.list(&after).await, "the page that holds it");
    assert!(report.contains("status"), "{report}");
}

#[tokio::test]
async fn a_warning_row_with_a_field_missing_is_reported_as_corrupt() {
    let scratch = Scratch::new();
    let store = scratch.open().await;
    let mut raw = scratch.unchecked().await;
    RawRow::succeeded_backup(&id_text(BAD))
        .insert(&mut raw)
        .await;

    for column in ["during", "code", "detail"] {
        sqlx::query("DELETE FROM op_warnings")
            .execute(&mut raw)
            .await
            .expect("the warnings are cleared");
        let mut values = [Some("backup"), Some("source-unreadable"), Some("denied")];
        let slot = ["during", "code", "detail"]
            .iter()
            .position(|name| *name == column)
            .expect("a warning column");
        values[slot] = None;
        sqlx::query(
            "INSERT INTO op_warnings (op_id, item, during, code, detail) VALUES (?1, NULL, ?2, ?3, ?4)",
        )
        .bind(id_text(BAD))
        .bind(values[0])
        .bind(values[1])
        .bind(values[2])
        .execute(&mut raw)
        .await
        .expect("the raw warning is inserted");

        let report = corrupt(store.get(id(BAD)).await, column);
        assert!(report.contains(column), "{column}: {report}");
        assert!(report.contains(&id_text(BAD)), "{column}: {report}");
        // The listing reads each warning's code, and nothing else of it
        // (#508): a code it can't read is reported, as the detail reports
        // it, never left out of the page.
        let page = store.list(&HistoryQuery::default()).await;
        if column == "code" {
            let report = corrupt(page, column);
            assert!(report.contains(&id_text(BAD)), "{column}: {report}");
        } else {
            let page = page.expect("listing works");
            assert_eq!(page.operations.len(), 1, "{column}");
        }
    }
}

#[tokio::test]
async fn what_this_version_adds_nothing_to_is_still_read() {
    let scratch = Scratch::new();
    let store = scratch.open().await;
    let mut raw = scratch.unchecked().await;

    // A result with a field this version doesn't know.
    let extra = format!(
        r#"{{"type":"backup","repository":"{REPOSITORY_HEX}","snapshot":"{SNAPSHOT_HEX}","parent":null,"files_new":1,"files_changed":2,"files_unmodified":3,"data_added":4,"data_added_packed":5,"error_count":6,"duration_ms":1500}}"#
    );
    RawRow::succeeded_backup(&id_text(0x01))
        .with("summary_json", extra)
        .insert(&mut raw)
        .await;
    // Error arguments in someone else's formatting, with an argument it doesn't know.
    RawRow::failed(&id_text(0x02))
        .with("error_code", "engine-exited")
        .with(
            "error_args",
            r#" [ ["exit_code", {"type": "text", "value": "3"}], ["signal", {"type": "text", "value": "9"}] ] "#,
        )
        .null("error_detail")
        .insert(&mut raw)
        .await;
    // Times far from now: before the epoch, and in the year 9000.
    let year_9000: Timestamp = "9000-01-01T00:00:00Z".parse().expect("a timestamp");
    RawRow::succeeded_backup(&id_text(0x03))
        .with("queued_at", -1_000_i64)
        .with("finished_at", year_9000.as_millisecond())
        .insert(&mut raw)
        .await;
    // A warning of a kind from a newer version, and one filed as unknown.
    RawRow::succeeded_backup(&id_text(0x04))
        .with("warning_count", 2_i64)
        .insert(&mut raw)
        .await;
    for (item, code) in [
        ("/home/demo/a", "xattr-unreadable"),
        ("/home/demo/b", "unknown"),
    ] {
        sqlx::query(
            "INSERT INTO op_warnings (op_id, item, during, code, detail) VALUES (?1, ?2, 'backup', ?3, 'denied')",
        )
        .bind(id_text(0x04))
        .bind(item)
        .bind(code)
        .execute(&mut raw)
        .await
        .expect("the raw warning is inserted");
    }

    let one = store
        .get(id(0x01))
        .await
        .expect("reading works")
        .expect("found");
    assert_eq!(one.record.result, expected_good_record().result);
    let two = store
        .get(id(0x02))
        .await
        .expect("reading works")
        .expect("found");
    assert_eq!(
        two.record.status,
        OperationStatus::Failed {
            reason: FailureReason::EngineExited { exit_code: Some(3) }
        }
    );
    let three = store
        .get(id(0x03))
        .await
        .expect("reading works")
        .expect("found");
    assert_eq!(
        three.record.queued_at,
        Timestamp::from_second(-1).expect("a timestamp")
    );
    assert_eq!(three.record.finished_at, Some(year_9000));
    let four = store
        .get(id(0x04))
        .await
        .expect("reading works")
        .expect("found");
    let other = |item: &str| Warning {
        kind: WarningKind::Other,
        item: Some(item.to_owned()),
        during: "backup".to_owned(),
        detail: "denied".to_owned(),
    };
    assert_eq!(
        four.warnings,
        [other("/home/demo/a"), other("/home/demo/b")],
        "a code this version doesn't know is a warning of another kind"
    );
}

#[tokio::test]
async fn a_report_of_a_corrupt_row_is_short_however_long_the_stored_value_is() {
    let scratch = Scratch::new();
    let store = scratch.open().await;
    let mut raw = scratch.unchecked().await;
    let huge = "x".repeat(1_000_000);

    for (n, row) in [
        (
            0x01,
            RawRow::succeeded_backup(&id_text(0x01)).with("status", huge.clone()),
        ),
        (
            0x02,
            RawRow::summarized(
                &id_text(0x02),
                format!(r#"{{"type":"fake","steps_completed":"{huge}"}}"#),
            ),
        ),
        (
            0x03,
            RawRow::succeeded_backup(&id_text(0x03)).with("plan_id", huge.clone()),
        ),
        (
            0x04,
            RawRow::failed(&id_text(0x04))
                .with("error_code", "engine-exited")
                .with(
                    "error_args",
                    format!(r#"[["exit_code",{{"type":"text","value":"{huge}"}}]]"#),
                )
                .null("error_detail"),
        ),
    ] {
        row.insert(&mut raw).await;
        let report = corrupt(store.get(id(n)).await, "a huge value");
        assert!(report.len() < 1_000, "{n}: {} bytes", report.len());
    }
}

/// A pending retry this version didn't write is reported, naming its plan
/// and the column, never read as some other retry.
#[tokio::test]
async fn a_pending_retry_this_version_did_not_write_is_reported() {
    for (name, column, attempt, retry_at, until) in [
        (
            "attempt 0",
            "attempt",
            Cell::Int(0),
            Cell::Int(ms(0)),
            Cell::Null,
        ),
        (
            "a negative attempt",
            "attempt",
            Cell::Int(-1),
            Cell::Int(ms(0)),
            Cell::Null,
        ),
        (
            "an attempt past the last one counted",
            "attempt",
            Cell::Int(i64::from(u32::MAX) + 1),
            Cell::Int(ms(0)),
            Cell::Null,
        ),
        (
            "a retry time past the last timestamp",
            "retry_at",
            Cell::Int(1),
            Cell::Int(i64::MAX),
            Cell::Null,
        ),
    ] {
        let scratch = Scratch::new();
        let store = scratch.open().await;
        let mut raw = scratch.unchecked().await;
        let mut query = sqlx::query(
            "INSERT INTO retry_state (plan_id, attempt, retry_at, until) VALUES ('demo-home', ?, ?, ?)",
        );
        for cell in [attempt, retry_at, until] {
            query = match cell {
                Cell::Null => query.bind(None::<i64>),
                Cell::Int(number) => query.bind(number),
                Cell::Real(number) => query.bind(number),
                Cell::Text(text) => query.bind(text),
            };
        }
        query
            .execute(&mut raw)
            .await
            .expect("the raw retry is inserted");
        let report = corrupt(store.pending_retries().await, name);
        assert!(report.contains("demo-home"), "{name}: {report}");
        assert!(report.contains(column), "{name}: {report}");
    }
}

/// A planned maintenance run this version didn't write is reported, naming
/// the column and, where it reads, the repository, never read as some other
/// run (decision 184).
#[tokio::test]
async fn a_planned_maintenance_run_this_version_did_not_write_is_reported() {
    for (name, column, alias, kind, next_run) in [
        (
            "an alias that is no alias",
            "alias",
            "Demo NAS!",
            "check",
            ms(0),
        ),
        (
            "a kind no version knows",
            "kind",
            "demo-nas",
            "verify",
            ms(0),
        ),
        (
            "a time past the last timestamp",
            "next_run",
            "demo-nas",
            "check",
            i64::MAX,
        ),
        (
            "a time before the first timestamp",
            "next_run",
            "demo-nas",
            "check",
            i64::MIN,
        ),
    ] {
        let scratch = Scratch::new();
        let store = scratch.open().await;
        let mut raw = scratch.unchecked().await;
        sqlx::query(
            "INSERT INTO maintenance_schedule_state (alias, kind, next_run) VALUES (?, ?, ?)",
        )
        .bind(alias)
        .bind(kind)
        .bind(next_run)
        .execute(&mut raw)
        .await
        .expect("the raw maintenance run is inserted");
        let report = corrupt(store.planned_maintenance().await, name);
        assert!(report.contains(column), "{name}: {report}");
        if column != "alias" {
            assert!(report.contains("demo-nas"), "{name}: {report}");
        }
    }
}

/// Forgetting a repository's planned check forgets that run alone: a row of
/// another kind is left as it was.
#[tokio::test]
async fn forgetting_a_planned_check_leaves_a_run_of_another_kind() {
    let scratch = Scratch::new();
    let store = scratch.open().await;
    let mut raw = scratch.raw().await;
    sqlx::query(
        "INSERT INTO maintenance_schedule_state (alias, kind, next_run) VALUES ('demo-nas', 'prune', ?), ('demo-nas', 'check', ?)",
    )
    .bind(ms(0))
    .bind(ms(60))
    .execute(&mut raw)
    .await
    .expect("the raw maintenance runs are inserted");
    let nas = domain::RepositoryAlias::parse("demo-nas").expect("a valid alias");
    assert_eq!(
        store
            .unplan_maintenance(&nas, domain::planning::ScheduledMaintenance::Check)
            .await,
        Ok(())
    );
    let kept: Vec<String> = sqlx::query_scalar("SELECT kind FROM maintenance_schedule_state")
        .fetch_all(&mut raw)
        .await
        .expect("the kept runs are read");
    assert_eq!(kept, ["prune"], "the prune's row is left as it was");
}

/// A skipped run this version didn't write is reported, naming the column
/// and what was skipped, never read as a skip of another reason or time
/// (decision 184, point 6).
#[tokio::test]
async fn a_skipped_run_this_version_did_not_write_is_reported() {
    use domain::execution::skipped::ScheduledRun;
    use domain::planning::ScheduledMaintenance;

    for (name, column, plan_id, reason, due, skipped_at) in [
        (
            "a reason no version knows",
            "reason",
            None,
            "bored",
            ms(0),
            ms(60),
        ),
        (
            "a due time past the last timestamp",
            "due",
            None,
            "run-going",
            i64::MAX,
            ms(60),
        ),
        (
            "a skip before the first timestamp",
            "skipped_at",
            None,
            "run-going",
            ms(0),
            i64::MIN,
        ),
        (
            "a plan's skip that is a repository's too",
            "plan_id",
            Some("demo-home"),
            "held-by-backups",
            ms(0),
            ms(60),
        ),
    ] {
        let scratch = Scratch::new();
        let store = scratch.open().await;
        let mut raw = scratch.unchecked().await;
        sqlx::query(
            "INSERT INTO skipped_runs (plan_id, alias, kind, due, skipped_at, reason) \
             VALUES (?, 'demo-nas', 'prune', ?, ?, ?)",
        )
        .bind(plan_id)
        .bind(due)
        .bind(skipped_at)
        .bind(reason)
        .execute(&mut raw)
        .await
        .expect("the raw skipped run is inserted");
        let prune = ScheduledRun::Maintenance {
            repository: domain::RepositoryAlias::parse("demo-nas").expect("a valid alias"),
            kind: ScheduledMaintenance::Prune,
        };
        let report = corrupt(store.skipped_runs(&prune).await, name);
        assert!(report.contains(column), "{name}: {report}");
        assert!(report.contains("demo-nas"), "{name}: {report}");
    }

    // A plan's skip that names a repository too is reported for the plan.
    let scratch = Scratch::new();
    let store = scratch.open().await;
    let mut raw = scratch.unchecked().await;
    sqlx::query(
        "INSERT INTO skipped_runs (plan_id, alias, kind, due, skipped_at, reason) \
         VALUES ('demo-home', 'demo-nas', NULL, ?, ?, 'run-going')",
    )
    .bind(ms(0))
    .bind(ms(60))
    .execute(&mut raw)
    .await
    .expect("the raw skipped run is inserted");
    let plan = ScheduledRun::Plan(domain::PlanId::parse("demo-home").expect("a valid plan ID"));
    let report = corrupt(
        store.skipped_runs(&plan).await,
        "a plan's skip naming a repository",
    );
    assert!(report.contains("alias"), "{report}");
    assert!(report.contains("demo-home"), "{report}");
}

/// What a scheduled prune found of restic that this version didn't write is
/// reported, naming the column, never passed over: a repository restic
/// writes to would then need no attention (decision 255).
#[tokio::test]
async fn a_corrupt_judgment_of_restic_is_reported_with_its_column() {
    for (column, activity, began, ended) in [
        ("activity", "asleep", ms(0), ms(60)),
        ("began_at", "active", i64::MIN, ms(60)),
        ("ended_at", "active", ms(0), i64::MIN),
    ] {
        let scratch = Scratch::new();
        let store = scratch.open().await;
        let mut raw = scratch.unchecked().await;
        sqlx::query(
            "INSERT INTO restic_judgments (repo_uuid, repo_alias, activity, began_at, ended_at) \
             VALUES ('00', 'demo-nas', ?, ?, ?)",
        )
        .bind(activity)
        .bind(began)
        .bind(ended)
        .execute(&mut raw)
        .await
        .expect("the raw judgment is inserted");
        let alias = domain::RepositoryAlias::parse("demo-nas").expect("a valid alias");
        let found = store
            .restic_judgments(app::ports::RepositoryKey::Alias(&alias))
            .await;
        let report = corrupt(found, column);
        assert!(report.contains(column), "{column}: {report}");
    }
}

/// An API token row this version didn't write is reported, naming the token
/// and the column, never read as a token that lets more or less than it was
/// given (§10.1).
#[tokio::test]
async fn an_api_token_this_version_did_not_write_is_reported() {
    let digest = vec![0x5e_u8; 32];
    for (name, column, label, permissions, digest) in [
        (
            "a blank label",
            "label",
            Cell::from(" "),
            Cell::from("backups:read"),
            digest.clone(),
        ),
        (
            "an unknown row",
            "permissions",
            Cell::from("demo"),
            Cell::from("admin:read"),
            digest.clone(),
        ),
        (
            "a level its row doesn't have",
            "permissions",
            Cell::from("demo"),
            Cell::from("daemon-log:start-and-cancel"),
            digest.clone(),
        ),
        (
            "a row twice",
            "permissions",
            Cell::from("demo"),
            Cell::from("backups:read,backups:read"),
            digest.clone(),
        ),
        (
            "a scope from before permissions",
            "permissions",
            Cell::from("demo"),
            Cell::from("read"),
            digest.clone(),
        ),
        (
            "no permission",
            "permissions",
            Cell::from("demo"),
            Cell::from(""),
            digest.clone(),
        ),
        (
            "permissions that are no list",
            "permissions",
            Cell::from("demo"),
            Cell::from("backups:read;previews:preview"),
            digest.clone(),
        ),
        (
            "a short digest",
            "digest",
            Cell::from("demo"),
            Cell::from("backups:read"),
            vec![0x5e; 31],
        ),
        (
            "a long digest",
            "digest",
            Cell::from("demo"),
            Cell::from("backup-runs:start-and-cancel"),
            vec![0x5e; 33],
        ),
    ] {
        let scratch = Scratch::new();
        let store = scratch.open().await;
        let mut raw = scratch.unchecked().await;
        let mut query = sqlx::query(
            "INSERT INTO api_tokens (id, label, digest, permissions, password, created_at) \
             VALUES ('abcdefghijkl', ?, ?, ?, 1, 1800000000000)",
        );
        let text = |cell: Cell| match cell {
            Cell::Text(text) => text,
            other => panic!("a text cell: {other:?}"),
        };
        query = query.bind(text(label)).bind(digest).bind(text(permissions));
        query
            .execute(&mut raw)
            .await
            .expect("the raw token is inserted");
        let id = domain::access::api_token::ApiTokenId::parse("abcdefghijkl").expect("an ID");
        for report in [
            corrupt(app::ports::ApiTokenStore::get(&store, &id).await, name),
            corrupt(app::ports::ApiTokenStore::all(&store).await, name),
        ] {
            assert!(report.contains("abcdefghijkl"), "{name}: {report}");
            assert!(report.contains(column), "{name}: {report}");
        }
    }
}

/// A proposal whose revision this version couldn't have written is
/// reported, naming the proposal and the column, never read as the
/// revision of some other configuration (decision 89).
#[tokio::test]
async fn a_proposal_this_version_did_not_write_is_reported() {
    let short = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b85";
    let upper = "E3B0C44298FC1C149AFBF4C8996FB92427AE41E4649B934CA495991B7852B855";
    for (name, base) in [
        ("a short revision", short),
        ("an upper-case revision", upper),
    ] {
        let scratch = Scratch::new();
        let store = scratch.open().await;
        let mut raw = scratch.unchecked().await;
        sqlx::query(
            "INSERT INTO proposals \
             (id, base, changes, rationale, status, created_at, expires_at) \
             VALUES ('abcdefghijkl', ?, '[]', '', 'pending', 1800000000000, 1800172800000)",
        )
        .bind(base)
        .execute(&mut raw)
        .await
        .expect("the raw proposal is inserted");
        let id = domain::planning::ProposalId::parse("abcdefghijkl").expect("an ID");
        for report in [
            corrupt(app::ports::ProposalStore::get(&store, &id).await, name),
            corrupt(app::ports::ProposalStore::all(&store).await, name),
        ] {
            assert!(report.contains("abcdefghijkl"), "{name}: {report}");
            assert!(report.contains("base"), "{name}: {report}");
        }
    }
}

/// A pairing attempt this version didn't write is reported as corrupt,
/// naming its column, and a prune deletes nothing past it, failing closed
/// (I1, #2215).
#[tokio::test]
async fn a_pairing_attempt_this_version_did_not_write_is_reported() {
    use app::ports::DeletionGuard as _;
    for (column, holder, renewed) in [
        ("holder", "not-an-id", 0_i64),
        (
            "renewed_at",
            "00000000-0000-0000-0000-000000000001",
            i64::MAX,
        ),
    ] {
        let scratch = Scratch::new();
        let store = scratch.open().await;
        let mut raw = scratch.unchecked().await;
        sqlx::query("INSERT INTO pairing_attempt (slot, holder, renewed_at) VALUES (1, ?1, ?2)")
            .bind(holder)
            .bind(renewed)
            .execute(&mut raw)
            .await
            .expect("the attempt is written");
        let marker = domain::fleet::DeletionMarker {
            operation: domain::OperationId::from_uuid(domain::Uuid::from_u128(1)),
            repository: domain::RepositoryAlias::parse("demo").expect("an alias"),
            since: Timestamp::from_second(1_800_000_000).expect("a time"),
        };
        let report = corrupt(store.begin_deletion(&marker).await, column);
        assert!(
            report.contains("pairing attempt") && report.contains(column),
            "{column}: {report}"
        );
    }
}
