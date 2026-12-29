//! The store's SQL. Every statement is a whole static string with bound
//! parameters: the one choice made at run time is which string to run, never
//! a value formatted into one.

/// A `SELECT` of the columns `row::record` reads, from `operations`, followed
/// by `clause`s.
macro_rules! select_operations {
    ($($clause:literal),+ $(,)?) => {
        concat!(
            "SELECT id, kind, plan_id, repo_uuid, \"trigger\", status, queued_at, started_at, ",
            "finished_at, snapshot_id, summary_json, error_code, error_args, error_detail, ",
            "warning_count, repo_alias, location_no, locations_json, token_id, token_label, ",
            "entry, restored_to, hub_session ",
            "FROM operations",
            $($clause),+
        )
    };
}

/// Whether the database holds sqlx's record of the migrations it ran.
pub(crate) const HAS_MIGRATIONS: &str = concat!(
    "SELECT EXISTS (SELECT 1 FROM sqlite_master ",
    "WHERE type = 'table' AND name = '_sqlx_migrations')"
);

/// The last migration recorded, when the first recorded is the first of the
/// set before the baseline schema; NULL otherwise. Parameter: that first
/// migration's checksum, [`OLD_SET_FIRST_CHECKSUM`].
pub(crate) const OLD_SET_VERSION: &str = concat!(
    "SELECT MAX(version) FROM _sqlx_migrations WHERE EXISTS ",
    "(SELECT 1 FROM _sqlx_migrations WHERE version = 1 AND hex(checksum) = ?)"
);

/// The SHA-384 sqlx recorded for `0001_operations.sql`, the first migration
/// of the set the baseline schema replaced (decision 165), in upper-case hex
/// as SQLite's `hex()` gives it.
pub(crate) const OLD_SET_FIRST_CHECKSUM: &str = concat!(
    "27AD56A7416EE4E55FDBC6C7671A82D8783984EE9FA2A95253EF23BD3DB95F03",
    "88E1A69B1048FD42ADB5467C8D808A5F"
);

/// The versions of the migrations the database records, oldest first.
pub(crate) const APPLIED_MIGRATIONS: &str = "SELECT version FROM _sqlx_migrations ORDER BY version";

/// The last migration the database records.
pub(crate) const LAST_MIGRATION: &str = "SELECT MAX(version) FROM _sqlx_migrations";

/// Writes an operation, or replaces the one with its ID: every column, so
/// nothing of an earlier save survives. Parameters, in order: `id`, `kind`,
/// `plan_id`, `repo_uuid`, `trigger`, `status`, `queued_at`, `started_at`,
/// `finished_at`, `snapshot_id`, `summary_json`, `error_code`, `error_args`,
/// `error_detail`, `warning_count`, `repo_alias`, `location_no`,
/// `locations_json`, `token_id`, `token_label`, `entry`, `restored_to`,
/// `hub_session`.
pub(crate) const UPSERT_OPERATION: &str = concat!(
    "INSERT INTO operations (id, kind, plan_id, repo_uuid, \"trigger\", status, ",
    "queued_at, started_at, finished_at, snapshot_id, summary_json, error_code, error_args, ",
    "error_detail, warning_count, repo_alias, location_no, locations_json, token_id, ",
    "token_label, entry, restored_to, hub_session) ",
    "VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?) ",
    "ON CONFLICT(id) DO UPDATE SET ",
    "kind = excluded.kind, plan_id = excluded.plan_id, ",
    "repo_uuid = excluded.repo_uuid, \"trigger\" = excluded.\"trigger\", ",
    "status = excluded.status, queued_at = excluded.queued_at, ",
    "started_at = excluded.started_at, finished_at = excluded.finished_at, ",
    "snapshot_id = excluded.snapshot_id, summary_json = excluded.summary_json, ",
    "error_code = excluded.error_code, error_args = excluded.error_args, ",
    "error_detail = excluded.error_detail, warning_count = excluded.warning_count, ",
    "repo_alias = excluded.repo_alias, location_no = excluded.location_no, ",
    "locations_json = excluded.locations_json, token_id = excluded.token_id, ",
    "token_label = excluded.token_label, entry = excluded.entry, ",
    "restored_to = excluded.restored_to, hub_session = excluded.hub_session"
);

/// Parameter: the operation's ID.
pub(crate) const DELETE_WARNINGS: &str = "DELETE FROM op_warnings WHERE op_id = ?";

/// Parameters: the operation's ID, `item`, `during`, `code`, `detail`.
pub(crate) const INSERT_WARNING: &str =
    "INSERT INTO op_warnings (op_id, item, during, code, detail) VALUES (?, ?, ?, ?, ?)";

/// The ID of a running maintenance operation on a repository, other than the
/// operation being started. Parameters: the repository, the operation's own ID.
/// The literals are those of the `one_maintenance_per_repo` index, so it
/// serves the lookup.
pub(crate) const FIND_RUNNING_MAINTENANCE: &str = concat!(
    "SELECT id FROM operations WHERE repo_uuid = ? AND status = 'running' ",
    "AND kind IN ('forget', 'adopt', 'prune', 'check') AND id <> ? LIMIT 1"
);

/// The ID of the maintenance operation running on a repository, the one that
/// holds its I7 slot. Parameter: the repository. The literals are those of
/// the `one_maintenance_per_repo` index, so it serves the lookup.
pub(crate) const FIND_MAINTENANCE_RUNNING_ON: &str = concat!(
    "SELECT id FROM operations WHERE repo_uuid = ? AND status = 'running' ",
    "AND kind IN ('forget', 'adopt', 'prune', 'check') LIMIT 1"
);

/// The ID of a maintenance operation running on any repository that names
/// one, as the slot is held only by those.
pub(crate) const FIND_ANY_MAINTENANCE_RUNNING: &str = concat!(
    "SELECT id FROM operations WHERE repo_uuid IS NOT NULL AND status = 'running' ",
    "AND kind IN ('forget', 'adopt', 'prune', 'check') LIMIT 1"
);

/// Parameter: the operation's ID.
pub(crate) const GET_OPERATION: &str = select_operations!(" WHERE id = ?");

/// Parameters: the operation's ID, and the most warnings to read.
pub(crate) const GET_WARNINGS: &str =
    "SELECT item, during, code, detail FROM op_warnings WHERE op_id = ? ORDER BY rowid LIMIT ?";

/// The warning codes of a page of operations, each code of each operation
/// once, in the order the first warning of each was recorded (#508): the
/// kept warnings are the stored ones. Parameter: the operations' IDs as a
/// JSON array.
pub(crate) const LIST_WARNING_KINDS: &str = concat!(
    "SELECT op_id, code, MIN(rowid) AS first FROM op_warnings ",
    "WHERE op_id IN (SELECT value FROM json_each(?)) ",
    "GROUP BY op_id, code ORDER BY first"
);

/// Ends every running operation as failed (startup recovery, and the
/// daemon's orderly stop), and nothing else about it but its finish time:
/// not its start, warnings or target, and returns the ID, kind, trigger and
/// target of each it ended, in no set order, so the run each is owed can be
/// queued (decision 183). Parameters: `status`, `error_code`, `error_args`,
/// `error_detail`, `finished_at` (NULL for recovery, which doesn't know when
/// the daemon stopped), the time of the start that ends them, kept as
/// `recovered_at` when `finished_at` is NULL, then the status it ends,
/// running. A running maintenance row stops being one, so the
/// one-maintenance index stops holding its repository.
pub(crate) const FAIL_RUNNING: &str = concat!(
    "UPDATE operations SET status = ?1, error_code = ?2, error_args = ?3, error_detail = ?4, ",
    "finished_at = ?5, recovered_at = CASE WHEN ?5 IS NULL THEN ?6 END WHERE status = ?7 ",
    "RETURNING id, kind, plan_id, repo_uuid, \"trigger\", token_id, token_label, hub_session"
);

/// The persistent queue (§5), oldest first: the queued operations by ID,
/// which is time order. The status is a literal, so SQLite matches the
/// statement to the partial index `ops_queue` when it prepares it, and the
/// read doesn't grow with the history.
pub(crate) const LIST_QUEUED: &str = select_operations!(" WHERE status = 'queued' ORDER BY id");

/// Every plan's planned run, in plan order.
pub(crate) const PLANNED_RUNS: &str =
    "SELECT plan_id, next_run, since FROM schedule_state ORDER BY plan_id";

/// Keeps a plan's planned run, replacing the one kept before but keeping
/// when it was first scheduled. Parameters: `plan_id`, `next_run`, `since`.
pub(crate) const PLAN_RUN: &str = concat!(
    "INSERT INTO schedule_state (plan_id, next_run, since) VALUES (?, ?, ?) ",
    "ON CONFLICT(plan_id) DO UPDATE SET next_run = excluded.next_run"
);

/// Keeps a plan's planned run and when it was first scheduled, replacing both
/// when its schedule's runs changed. Parameters: `plan_id`, `next_run`,
/// `since`.
pub(crate) const REPLAN_RUN: &str = concat!(
    "INSERT INTO schedule_state (plan_id, next_run, since) VALUES (?, ?, ?) ",
    "ON CONFLICT(plan_id) DO UPDATE SET next_run = excluded.next_run, since = excluded.since"
);

/// Forgets a plan's planned run. Parameter: `plan_id`.
pub(crate) const UNPLAN: &str = "DELETE FROM schedule_state WHERE plan_id = ?";

/// Every repository's planned maintenance run, in the order of the aliases,
/// then of the kinds (decision 184).
pub(crate) const PLANNED_MAINTENANCE: &str =
    "SELECT alias, kind, next_run FROM maintenance_schedule_state ORDER BY alias, kind";

/// Keeps a repository's planned maintenance run of a kind, replacing the one
/// kept before. Parameters: `alias`, `kind`, `next_run`.
pub(crate) const PLAN_MAINTENANCE: &str = concat!(
    "INSERT INTO maintenance_schedule_state (alias, kind, next_run) VALUES (?, ?, ?) ",
    "ON CONFLICT(alias, kind) DO UPDATE SET next_run = excluded.next_run"
);

/// Forgets a repository's planned maintenance run of a kind. Parameters:
/// `alias`, `kind`.
pub(crate) const UNPLAN_MAINTENANCE: &str =
    "DELETE FROM maintenance_schedule_state WHERE alias = ? AND kind = ?";

/// Forgets a repository's skipped runs of a kind, with its planned run of
/// that kind. Parameters: `alias`, `kind`.
pub(crate) const FORGET_SKIPPED_MAINTENANCE: &str =
    "DELETE FROM skipped_runs WHERE alias = ? AND kind = ?";

/// Records a scheduled run that was skipped. Parameters: `plan_id`,
/// `alias`, `kind` (a plan's run leaves the last two NULL, a repository's
/// the first), `due`, `skipped_at`, `reason`.
pub(crate) const RECORD_SKIPPED: &str = concat!(
    "INSERT INTO skipped_runs (plan_id, alias, kind, due, skipped_at, reason) ",
    "VALUES (?, ?, ?, ?, ?, ?)"
);

/// Deletes the skips of one scheduled run but the newest few. Parameters:
/// `plan_id`, `alias`, `kind`, as [`RECORD_SKIPPED`] binds them, and how
/// many to keep.
pub(crate) const TRIM_SKIPPED: &str = concat!(
    "DELETE FROM skipped_runs WHERE id IN (SELECT id FROM skipped_runs ",
    "WHERE plan_id IS ? AND alias IS ? AND kind IS ? ",
    "ORDER BY skipped_at DESC, id DESC LIMIT -1 OFFSET ?)"
);

/// Removes an operation still queued, which never started. Parameter: `id`.
pub(crate) const DROP_QUEUED: &str = "DELETE FROM operations WHERE id = ? AND status = 'queued'";

/// A plan's skipped runs, newest first. Parameter: `plan_id`.
pub(crate) const SKIPPED_OF_PLAN: &str = concat!(
    "SELECT plan_id, alias, kind, due, skipped_at, reason FROM skipped_runs ",
    "WHERE plan_id = ? ORDER BY skipped_at DESC, id DESC"
);

/// A repository's skipped runs of one kind, newest first. Parameters:
/// `alias`, `kind`.
pub(crate) const SKIPPED_OF_REPOSITORY: &str = concat!(
    "SELECT plan_id, alias, kind, due, skipped_at, reason FROM skipped_runs ",
    "WHERE alias = ? AND kind = ? ORDER BY skipped_at DESC, id DESC"
);

/// Every plan's told overdue episode, in the order of the plans' IDs
/// (decision 252, point 7).
pub(crate) const OVERDUE_TOLD: &str =
    "SELECT plan_id, overdue_at, against FROM overdue_told ORDER BY plan_id";

/// Keeps a plan's told overdue episode, replacing the one kept before.
/// Parameters: `plan_id`, `overdue_at`, `against`.
pub(crate) const KEEP_OVERDUE_TOLD: &str = concat!(
    "INSERT INTO overdue_told (plan_id, overdue_at, against) VALUES (?, ?, ?) ",
    "ON CONFLICT(plan_id) DO UPDATE SET overdue_at = excluded.overdue_at, ",
    "against = excluded.against"
);

/// Forgets a plan's told overdue episode. Parameter: `plan_id`.
pub(crate) const FORGET_OVERDUE_TOLD: &str = "DELETE FROM overdue_told WHERE plan_id = ?";

/// Keeps what a scheduled prune found of restic (decision 255, point 10),
/// replacing the last that found the same of the repository under the alias:
/// the new row takes the next `id`, so it comes after every one kept.
/// Parameters: `repo_uuid`, `repo_alias`, `activity`, `began_at`,
/// `ended_at`.
pub(crate) const RECORD_RESTIC_JUDGMENT: &str = concat!(
    "INSERT OR REPLACE INTO restic_judgments ",
    "(repo_uuid, repo_alias, activity, began_at, ended_at) VALUES (?, ?, ?, ?, ?)"
);

/// Drops the judgments that found one thing of restic in a repository,
/// under each alias it had. Parameters: `repo_uuid`, `activity`.
pub(crate) const FORGET_RESTIC_JUDGMENTS: &str =
    "DELETE FROM restic_judgments WHERE repo_uuid = ? AND activity = ?";

/// What scheduled prunes found of restic in a repository, in the order
/// recorded. Parameter: `repo_uuid`.
pub(crate) const RESTIC_JUDGMENTS_BY_ID: &str = concat!(
    "SELECT activity, began_at, ended_at FROM restic_judgments ",
    "WHERE repo_uuid = ? ORDER BY id"
);

/// The same of whichever repository an alias named. Parameter: `repo_alias`.
pub(crate) const RESTIC_JUDGMENTS_BY_ALIAS: &str = concat!(
    "SELECT activity, began_at, ended_at FROM restic_judgments ",
    "WHERE repo_alias = ? ORDER BY id"
);

/// Every plan's pending retry, in the order of the plans' IDs.
pub(crate) const PENDING_RETRIES: &str =
    "SELECT plan_id, attempt, retry_at, until FROM retry_state ORDER BY plan_id";

/// Keeps a plan's pending retry, replacing the one kept before. Parameters:
/// `plan_id`, `attempt`, `retry_at`, `until`.
pub(crate) const KEEP_RETRY: &str = concat!(
    "INSERT INTO retry_state (plan_id, attempt, retry_at, until) VALUES (?, ?, ?, ?) ",
    "ON CONFLICT(plan_id) DO UPDATE SET attempt = excluded.attempt, ",
    "retry_at = excluded.retry_at, until = excluded.until"
);

/// Forgets a plan's pending retry. Parameter: `plan_id`.
pub(crate) const DROP_RETRY: &str = "DELETE FROM retry_state WHERE plan_id = ?";

// History, newest first, in six statements: with or without a plan, with or
// without one repository's runs of one kind, and with or without a cursor.
// The cursor is a term of its own, not an `IS NULL OR` alternative, so a
// later page starts at its place in the index rather than reading every
// newer row first. A repository's runs are read through `ops_by_repository`,
// so finding its last check doesn't read the rest of the log; the plan, when
// one is named with them, only filters those.

// Each page query carries the export window as two nullable pairs: `since`
// is inclusive and `until` is exclusive, in Unix milliseconds. A NULL bound
// matches every row, so the six statements keep one shape for every caller.

/// Parameters: since twice, until twice, how many rows.
pub(crate) const LIST_FIRST_PAGE: &str = select_operations!(
    " WHERE (? IS NULL OR queued_at >= ?) AND (? IS NULL OR queued_at < ?)",
    " ORDER BY id DESC LIMIT ?"
);

/// Parameters: the cursor, since twice, until twice, how many rows.
pub(crate) const LIST_AFTER: &str = select_operations!(
    " WHERE id < ? AND (? IS NULL OR queued_at >= ?) AND (? IS NULL OR queued_at < ?)",
    " ORDER BY id DESC LIMIT ?"
);

/// Parameters: the plan, since twice, until twice, how many rows.
pub(crate) const LIST_PLAN_FIRST_PAGE: &str = select_operations!(
    " WHERE plan_id = ? AND (? IS NULL OR queued_at >= ?) AND (? IS NULL OR queued_at < ?)",
    " ORDER BY id DESC LIMIT ?"
);

/// Parameters: the plan, the cursor, since twice, until twice, how many rows.
pub(crate) const LIST_PLAN_AFTER: &str = select_operations!(
    " WHERE plan_id = ? AND id < ? AND (? IS NULL OR queued_at >= ?) ",
    "AND (? IS NULL OR queued_at < ?) ORDER BY id DESC LIMIT ?"
);

/// Parameters: the alias, the kind, the plan or NULL twice, since twice,
/// until twice, how many rows.
pub(crate) const LIST_RUNS_FIRST_PAGE: &str = select_operations!(
    " WHERE repo_alias = ? AND kind = ? AND (? IS NULL OR plan_id = ?) ",
    "AND (? IS NULL OR queued_at >= ?) AND (? IS NULL OR queued_at < ?) ",
    "ORDER BY id DESC LIMIT ?"
);

/// Parameters: the alias, the kind, the plan or NULL twice, the cursor,
/// since twice, until twice, how many rows.
pub(crate) const LIST_RUNS_AFTER: &str = select_operations!(
    " WHERE repo_alias = ? AND kind = ? AND (? IS NULL OR plan_id = ?) AND id < ? ",
    "AND (? IS NULL OR queued_at >= ?) AND (? IS NULL OR queued_at < ?) ",
    "ORDER BY id DESC LIMIT ?"
);

/// Whether any operation of a plan succeeded, with warnings or without.
/// Parameter: the plan. The statuses are literals, not parameters, so SQLite
/// can see when it prepares the statement that they are those of the partial
/// index `ops_succeeded_by_plan`, and answers from it: one probe, however
/// many operations the plan has failed.
pub(crate) const EVER_SUCCEEDED: &str = concat!(
    "SELECT EXISTS (SELECT 1 FROM operations ",
    "WHERE plan_id = ? AND status IN ('succeeded', 'succeeded_with_warnings'))"
);

/// When the operation that noticed a repository's index incomplete ended,
/// the one that ended last (#2232): its finish, else, ended by recovery,
/// when the start that ended it ran, else, still running,
/// [`STILL_RUNNING`], which ends after every time. Parameter: the
/// repository's ID. Each half reads through
/// its partial index of migration 0024, whose literals it repeats, so the
/// read costs the noticing rows alone, never the log or its warnings: the
/// warnings' index drives the join (`CROSS JOIN` keeps SQLite from walking
/// the repository's operations first, as it does without statistics).
pub(crate) const INDEX_NOTICED_BY_ID: &str = concat!(
    "SELECT MAX(ended) FROM (",
    "SELECT COALESCE(o.finished_at, o.recovered_at, 9223372036854775807) AS ended ",
    "FROM op_warnings AS w INDEXED BY op_warnings_index_incomplete ",
    "CROSS JOIN operations AS o ON o.id = w.op_id ",
    "WHERE w.code = 'repository-index-incomplete' AND o.repo_uuid = ?1 ",
    "UNION ALL ",
    "SELECT COALESCE(finished_at, recovered_at, 9223372036854775807) ",
    "FROM operations INDEXED BY ops_index_damage ",
    "WHERE error_code IN ('repository-index-incomplete', 'prune-refused-repository-damaged') ",
    "AND repo_uuid = ?1)"
);

/// [`INDEX_NOTICED_BY_ID`] for an entry that recorded no ID, by the alias
/// the operations recorded, with the repository ID the last to end named,
/// if any (SQLite reads a bare column from the row `MAX` picks). Parameter:
/// the alias.
pub(crate) const INDEX_NOTICED_BY_ALIAS: &str = concat!(
    "SELECT MAX(ended), repo_uuid FROM (",
    "SELECT COALESCE(o.finished_at, o.recovered_at, 9223372036854775807) AS ended, o.repo_uuid ",
    "FROM op_warnings AS w INDEXED BY op_warnings_index_incomplete ",
    "CROSS JOIN operations AS o ON o.id = w.op_id ",
    "WHERE w.code = 'repository-index-incomplete' AND o.repo_alias = ?1 ",
    "UNION ALL ",
    "SELECT COALESCE(finished_at, recovered_at, 9223372036854775807), repo_uuid ",
    "FROM operations INDEXED BY ops_index_damage ",
    "WHERE error_code IN ('repository-index-incomplete', 'prune-refused-repository-damaged') ",
    "AND repo_alias = ?1)"
);

/// When the operation that last noticed packs of a repository missing
/// ended (#2234): a check whose result counts one or more, or a prune
/// refused for one, read through the partial index `ops_packs_missing`
/// alone. [`STILL_RUNNING`] for one still running. Parameter: the
/// repository ID.
pub(crate) const PACKS_NOTICED_BY_ID: &str = concat!(
    "SELECT MAX(COALESCE(finished_at, recovered_at, 9223372036854775807)) ",
    "FROM operations INDEXED BY ops_packs_missing ",
    "WHERE (error_code = 'prune-refused-pack-missing' ",
    "OR CASE WHEN json_valid(summary_json) THEN json_extract(summary_json, '$.packs_missing') END > 0) ",
    "AND repo_uuid = ?1"
);

/// [`PACKS_NOTICED_BY_ID`] for an entry that recorded no ID, by the alias
/// the operations recorded, with the repository ID the last to end named,
/// if any. Parameter: the alias.
pub(crate) const PACKS_NOTICED_BY_ALIAS: &str = concat!(
    "SELECT MAX(COALESCE(finished_at, recovered_at, 9223372036854775807)), repo_uuid ",
    "FROM operations INDEXED BY ops_packs_missing ",
    "WHERE (error_code = 'prune-refused-pack-missing' ",
    "OR CASE WHEN json_valid(summary_json) THEN json_extract(summary_json, '$.packs_missing') END > 0) ",
    "AND repo_alias = ?1"
);

/// What the `*_NOTICED_BY_ID` and `*_NOTICED_BY_ALIAS` lookups read for a
/// noticing operation still running, which has no end yet: the literal
/// they write, the largest integer SQLite holds.
pub(crate) const STILL_RUNNING: i64 = i64::MAX;

/// The newest queued or running backup of a plan. Parameter: the plan.
/// SQLite walks the plan's rows newest first through `ops_by_plan`, and the
/// first unfinished backup ends the walk.
pub(crate) const UNFINISHED_BACKUP: &str = concat!(
    "SELECT id FROM operations WHERE plan_id = ? AND kind = 'backup' ",
    "AND status IN ('queued', 'running') ORDER BY id DESC LIMIT 1"
);

/// The columns `row::api_token` reads.
macro_rules! select_api_tokens {
    ($($clause:literal),+ $(,)?) => {
        concat!(
            "SELECT id, label, digest, permissions, password, created_at, last_used_at ",
            "FROM api_tokens",
            $($clause),+
        )
    };
}

/// How many API tokens are kept.
pub(crate) const COUNT_API_TOKENS: &str = "SELECT COUNT(*) FROM api_tokens";

/// Keeps a new API token. Parameters: `id`, `label`, `digest`,
/// `permissions`, `password`, `created_at`, `last_used_at`.
pub(crate) const INSERT_API_TOKEN: &str = concat!(
    "INSERT INTO api_tokens (id, label, digest, permissions, password, created_at, last_used_at) ",
    "VALUES (?, ?, ?, ?, ?, ?, ?)"
);

/// Gives a kept API token other permissions; it touches no row when the
/// token holds them already, so the count of rows changed says whether
/// they changed. Parameters: the permissions, the token's ID, the
/// permissions again.
pub(crate) const SET_API_TOKEN_PERMISSIONS: &str =
    "UPDATE api_tokens SET permissions = ? WHERE id = ? AND permissions IS NOT ?";

/// Whether an API token is kept. Parameter: the token's ID.
pub(crate) const API_TOKEN_KEPT: &str = "SELECT EXISTS(SELECT 1 FROM api_tokens WHERE id = ?)";

/// Parameter: the token's ID.
pub(crate) const GET_API_TOKEN: &str = select_api_tokens!(" WHERE id = ?");

/// Every API token, oldest first; of two created in the same millisecond,
/// the one kept first.
pub(crate) const ALL_API_TOKENS: &str = select_api_tokens!(" ORDER BY created_at, rowid");

/// Parameter: the token's ID.
pub(crate) const DELETE_API_TOKEN: &str = "DELETE FROM api_tokens WHERE id = ?";

/// Forgets the tokens of every other admin password. Parameter: the
/// fingerprint of the one kept now.
pub(crate) const DELETE_OTHER_PASSWORDS_TOKENS: &str = "DELETE FROM api_tokens WHERE password <> ?";

/// Parameters: the last use, the token's ID.
pub(crate) const RECORD_API_TOKEN_USE: &str = "UPDATE api_tokens SET last_used_at = ? WHERE id = ?";

/// Keeps a session, in place of one of the same digest. Parameters: `digest`,
/// `password`, `started_at`, `last_used_at`, `keep_signed_in`, `secure`.
pub(crate) const INSERT_SESSION: &str = concat!(
    "INSERT OR REPLACE INTO sessions ",
    "(digest, password, started_at, last_used_at, keep_signed_in, secure) ",
    "VALUES (?, ?, ?, ?, ?, ?)"
);

/// Every session, with the `rowid` that names a row whose digest can't be
/// read; the columns `row::kept_session` reads.
pub(crate) const ALL_SESSIONS: &str = concat!(
    "SELECT rowid, digest, password, started_at, last_used_at, keep_signed_in, secure ",
    "FROM sessions"
);

/// Parameter: the session's digest.
pub(crate) const DELETE_SESSION: &str = "DELETE FROM sessions WHERE digest = ?";

/// Parameter: the row's `rowid`.
pub(crate) const DELETE_SESSION_ROW: &str = "DELETE FROM sessions WHERE rowid = ?";

pub(crate) const DELETE_ALL_SESSIONS: &str = "DELETE FROM sessions";

/// Parameters: the last use, the session's digest.
pub(crate) const RECORD_SESSION_USE: &str = "UPDATE sessions SET last_used_at = ? WHERE digest = ?";

/// The session length the admin set; no row while none has been set.
pub(crate) const SESSION_LENGTH: &str = "SELECT session_length FROM sign_in_settings WHERE id = 1";

/// Keeps the session length, in place of the one kept; it touches no row
/// when that one is the same, so the count of rows changed says whether it
/// changed. Parameter: its name.
pub(crate) const SET_SESSION_LENGTH: &str = concat!(
    "INSERT INTO sign_in_settings (id, session_length) VALUES (1, ?) ",
    "ON CONFLICT(id) DO UPDATE SET session_length = excluded.session_length ",
    "WHERE session_length IS NOT excluded.session_length"
);

/// Keeps a reading of a repository's stats. Parameters: `repo_alias`,
/// `repo_uuid`, `taken_at`, `snapshots`, `total_bytes`, `stored_bytes`,
/// `raw_bytes`.
pub(crate) const INSERT_STATS: &str = concat!(
    "INSERT INTO repo_stats ",
    "(repo_alias, repo_uuid, taken_at, snapshots, total_bytes, stored_bytes, raw_bytes) ",
    "VALUES (?, ?, ?, ?, ?, ?, ?)"
);

/// Drops the readings a newer one no longer keeps. Parameters: the alias,
/// the oldest `taken_at` still kept.
pub(crate) const DROP_OLD_STATS: &str =
    "DELETE FROM repo_stats WHERE repo_alias = ? AND taken_at < ?";

/// The columns `row::stats_reading` reads.
macro_rules! select_stats {
    ($tail:literal) => {
        concat!(
            "SELECT id, repo_alias, repo_uuid, taken_at, snapshots, total_bytes, stored_bytes, ",
            "raw_bytes FROM repo_stats WHERE repo_alias = ?",
            $tail
        )
    };
}

/// The reading of an alias taken last, the one kept last among equals.
/// Parameter: the alias.
pub(crate) const LATEST_STATS: &str = select_stats!(" ORDER BY taken_at DESC, id DESC LIMIT 1");

/// Every reading of an alias, oldest first, in the order kept among equals.
/// Parameter: the alias.
pub(crate) const STATS_HISTORY: &str = select_stats!(" ORDER BY taken_at, id");

/// Whether the operation log holds an operation. Parameter: its ID.
pub(crate) const OPERATION_HELD: &str = "SELECT 1 FROM operations WHERE id = ?";

/// Starts a run's log, unless it has one. Parameter: the operation's ID.
pub(crate) const START_RUN_LOG: &str = concat!(
    "INSERT INTO op_log_runs (op_id, written, let_go, lost, bytes) VALUES (?, 0, 0, 0, 0) ",
    "ON CONFLICT(op_id) DO NOTHING"
);

/// A run's counts. Parameter: the operation's ID.
pub(crate) const RUN_LOG_COUNTS: &str =
    "SELECT written, let_go, lost, bytes FROM op_log_runs WHERE op_id = ?";

/// Sets a run's counts. Parameters: `written`, `let_go`, `lost`, `bytes`,
/// the ID.
pub(crate) const SET_RUN_LOG_COUNTS: &str = concat!(
    "UPDATE op_log_runs SET written = ?, let_go = ?, lost = ?, bytes = ? ",
    "WHERE op_id = ?"
);

/// Keeps one line of a run. Parameters: the ID, `seq`, `ts`, `level`,
/// `source`, `line`.
pub(crate) const INSERT_RUN_LOG_LINE: &str = concat!(
    "INSERT INTO op_logs (op_id, seq, ts, level, source, line) ",
    "VALUES (?, ?, ?, ?, ?, ?)"
);

/// Lets go of a run's lines numbered below one, by the primary key, and
/// answers each one's text in bytes. Parameters: the ID, the oldest number
/// kept.
pub(crate) const LET_GO_OLDEST_LINES: &str = concat!(
    "DELETE FROM op_logs WHERE op_id = ? AND seq < ? ",
    "RETURNING length(CAST(source AS BLOB)) + length(CAST(line AS BLOB))"
);

/// The runs that keep lines whose operation ended before a moment: it
/// finished then, or, ended with no finish time (by recovery), its newest
/// line kept was written then, or it started then if it keeps none
/// (`domain::run_log::ended`). A queued or running operation hasn't ended.
/// Parameter: the moment, in Unix milliseconds.
pub(crate) const EXPIRED_RUN_LOGS: &str = concat!(
    "SELECT r.op_id FROM op_log_runs r JOIN operations o ON o.id = r.op_id ",
    "WHERE r.let_go < r.written AND o.status NOT IN ('queued', 'running') AND COALESCE(",
    "o.finished_at, ",
    "(SELECT l.ts FROM op_logs l WHERE l.op_id = r.op_id ORDER BY l.seq DESC LIMIT 1), ",
    "o.started_at) < ?"
);

/// The bytes every run's kept lines take.
pub(crate) const RUN_LOG_BYTES: &str =
    "SELECT COALESCE(SUM(bytes), 0) FROM op_log_runs WHERE let_go < written";

/// The oldest run that keeps lines, and their bytes.
pub(crate) const OLDEST_HELD_RUN_LOG: &str = concat!(
    "SELECT op_id, bytes FROM op_log_runs WHERE let_go < written ",
    "ORDER BY op_id LIMIT 1"
);

/// Lets go of every line of a run. Parameter: the ID.
pub(crate) const LET_GO_RUN_LOG_LINES: &str = "DELETE FROM op_logs WHERE op_id = ?";

/// Counts every line of a run as let go. Parameter: the ID.
pub(crate) const RUN_LOG_ALL_LET_GO: &str =
    "UPDATE op_log_runs SET let_go = written, bytes = 0 WHERE op_id = ?";

/// A page of a run's kept lines below a number, newest first, one past the
/// page so the reader knows whether more are left. Parameters: the ID, the
/// number, the most lines.
pub(crate) const RUN_LOG_PAGE: &str = concat!(
    "SELECT seq, ts, level, source, line FROM op_logs WHERE op_id = ? AND seq < ? ",
    "ORDER BY seq DESC LIMIT ?"
);

/// The last release check; no row before the first.
pub(crate) const RELEASE_CHECK: &str =
    "SELECT checked_at, update_version FROM release_check WHERE id = 1";

/// Keeps the release check, in place of the one kept. Parameters:
/// `checked_at`, `update_version`.
pub(crate) const KEEP_RELEASE_CHECK: &str = concat!(
    "INSERT INTO release_check (id, checked_at, update_version) VALUES (1, ?, ?) ",
    "ON CONFLICT(id) DO UPDATE SET checked_at = excluded.checked_at, ",
    "update_version = excluded.update_version"
);

/// How many proposals one proposer has pending at the moment a new one is
/// made: those past their expiry are left out, though nothing has marked
/// them expired yet. Parameters: the proposer's token ID, NULL for the
/// clients with no token (`IS` matches NULL to NULL), and the new
/// proposal's `created_at`. The status is a literal, so the statement
/// serves from `proposals_by_status`.
pub(crate) const COUNT_PENDING_PROPOSALS: &str = concat!(
    "SELECT COUNT(*) FROM proposals ",
    "WHERE status = 'pending' AND token_id IS ? AND expires_at > ?"
);

/// When one proposer made each of its proposals still kept, for the limit
/// on proposals an hour; the ended ones forgotten beyond the newest few
/// hundred bound it. Parameter: the proposer's token ID, as above.
pub(crate) const PROPOSALS_MADE: &str = "SELECT created_at FROM proposals WHERE token_id IS ?";

/// When a person last rejected one of a proposer's proposals, NULL if
/// never. Parameter: the proposer's token ID, as above.
pub(crate) const LAST_REJECTION: &str = concat!(
    "SELECT MAX(decided_at) FROM proposals ",
    "WHERE status = 'rejected' AND token_id IS ?"
);

/// Keeps a new proposal. Parameters: `id`, `token_id`, `token_label`,
/// `base`, `changes`, `rationale`, `status`, `created_at`, `expires_at`.
pub(crate) const INSERT_PROPOSAL: &str = concat!(
    "INSERT INTO proposals ",
    "(id, token_id, token_label, base, changes, rationale, status, created_at, expires_at) ",
    "VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)"
);

/// Forgets the ended proposals beyond the newest so many, the oldest first
/// and, among those made in the same millisecond, by ID. Parameter: how many
/// ended ones are kept.
pub(crate) const FORGET_OLD_PROPOSALS: &str = concat!(
    "DELETE FROM proposals WHERE id IN (",
    "SELECT id FROM proposals WHERE status NOT IN ('pending', 'applying') ",
    "ORDER BY created_at DESC, id DESC LIMIT -1 OFFSET ?)"
);

/// The columns `row::proposal` reads.
macro_rules! select_proposals {
    ($clause:literal) => {
        concat!(
            "SELECT id, token_id, token_label, base, changes, rationale, status, created_at, ",
            "expires_at, decided_at, reasons, approved_from, applied_as FROM proposals",
            $clause
        )
    };
}

/// Parameter: the proposal's ID.
pub(crate) const GET_PROPOSAL: &str = select_proposals!(" WHERE id = ?");

/// Every proposal, newest first; of two made in the same millisecond, the
/// one kept last.
pub(crate) const ALL_PROPOSALS: &str = select_proposals!(" ORDER BY created_at DESC, rowid DESC");

/// Parameters: the new status, the proposal's ID, the status it must have.
pub(crate) const CHANGE_PROPOSAL_STATUS: &str =
    "UPDATE proposals SET status = ? WHERE id = ? AND status = ?";

/// Rejects a pending proposal. Parameters: `decided_at`, the reasons as a
/// JSON array, the proposal's ID.
pub(crate) const REJECT_PROPOSAL: &str = concat!(
    "UPDATE proposals SET status = 'rejected', decided_at = ?, reasons = ? ",
    "WHERE id = ? AND status = 'pending'"
);

/// Starts applying a pending proposal. Parameters: `decided_at`,
/// `approved_from`, the proposal's ID.
pub(crate) const APPROVE_PROPOSAL: &str = concat!(
    "UPDATE proposals SET status = 'applying', decided_at = ?, approved_from = ? ",
    "WHERE id = ? AND status = 'pending'"
);

/// Marks a proposal being applied applied. Parameters: `applied_as`, the
/// proposal's ID.
pub(crate) const PROPOSAL_APPLIED: &str = concat!(
    "UPDATE proposals SET status = 'applied', applied_as = ? ",
    "WHERE id = ? AND status = 'applying'"
);

/// The hub's registry (`pairing_tokens`, `agents`).
pub(crate) mod hub {
    /// A `SELECT` of the columns `row::pairing_token` reads, followed by
    /// `clause`s.
    macro_rules! select_tokens {
        ($($clause:literal),+ $(,)?) => {
            concat!(
                "SELECT pairing_key, hub_key, kind, made_at, expires_at, state, ",
                "used_machine_id, used_machine_key FROM pairing_tokens",
                $($clause),+
            )
        };
    }

    /// A `SELECT` of the columns `row::agent` reads, followed by `clause`s.
    macro_rules! select_agents {
        ($($clause:literal),+ $(,)?) => {
            concat!(
                "SELECT id, pubkey, hostname, status, status_at, counter, last_seen, zone, version ",
                "FROM machines",
                $($clause),+
            )
        };
    }

    /// How many tokens are unused at a moment. Parameter: the moment.
    pub(crate) const COUNT_UNUSED_TOKENS: &str =
        "SELECT COUNT(*) FROM pairing_tokens WHERE state = 'unused' AND expires_at > ?";

    /// Keeps a token. Parameters, in order: every column of
    /// `select_tokens!`.
    pub(crate) const INSERT_TOKEN: &str = concat!(
        "INSERT INTO pairing_tokens (pairing_key, hub_key, kind, made_at, expires_at, state, ",
        "used_machine_id, used_machine_key) VALUES (?, ?, ?, ?, ?, ?, ?, ?)"
    );

    /// The tokens unused at a moment, oldest first. Parameter: the moment.
    pub(crate) const UNUSED_TOKENS: &str = select_tokens!(
        " WHERE state = 'unused' AND expires_at > ?",
        " ORDER BY made_at, rowid"
    );

    /// The token with a pairing key. Parameter: the key.
    pub(crate) const TOKEN: &str = select_tokens!(" WHERE pairing_key = ?");

    /// Revokes a token still unused. Parameter: its pairing key.
    pub(crate) const REVOKE_TOKEN: &str =
        "UPDATE pairing_tokens SET state = 'revoked' WHERE pairing_key = ? AND state = 'unused'";

    /// Revokes every token still unused, as a new hub key does.
    pub(crate) const REVOKE_UNUSED_TOKENS: &str =
        "UPDATE pairing_tokens SET state = 'revoked' WHERE state = 'unused'";

    /// The recorded fingerprint of the hub's TLS key.
    pub(crate) const TLS_KEY: &str = "SELECT fingerprint FROM hub_tls_key WHERE id = 1";

    /// Records the fingerprint of the hub's TLS key unless one is recorded.
    /// Parameter: the fingerprint.
    pub(crate) const RECORD_TLS_KEY: &str =
        "INSERT INTO hub_tls_key (id, fingerprint) VALUES (1, ?) ON CONFLICT (id) DO NOTHING";

    /// Spends a token on a pairing. Parameters: the agent ID, the agent
    /// key, the token's pairing key.
    pub(crate) const SPEND_TOKEN: &str = concat!(
        "UPDATE pairing_tokens SET state = 'used', used_machine_id = ?, used_machine_key = ? ",
        "WHERE pairing_key = ?"
    );

    /// The tokens spent on an agent ID and key. Parameters: the agent ID,
    /// the agent key.
    pub(crate) const SPENT_TOKENS: &str =
        select_tokens!(" WHERE state = 'used' AND used_machine_id = ? AND used_machine_key = ?");

    /// The agent with an ID. Parameter: the ID.
    pub(crate) const AGENT: &str = select_agents!(" WHERE id = ?");

    /// The agent whose hostname has a key. Parameter: the key.
    pub(crate) const AGENT_BY_HOSTNAME: &str = select_agents!(" WHERE hostname_key = ?");

    /// How many agents wait for approval.
    pub(crate) const COUNT_PENDING_AGENTS: &str =
        "SELECT COUNT(*) FROM machines WHERE status = 'pending'";

    /// How many agents are registered, pending or approved.
    pub(crate) const COUNT_AGENTS: &str = "SELECT COUNT(*) FROM machines";

    /// Every agent, oldest first.
    pub(crate) const ALL_AGENTS: &str = select_agents!(" ORDER BY rowid");

    /// Keeps a new agent. Parameters, in order: `id`, `pubkey`, `hostname`,
    /// `hostname_key`, `status`, `status_at`, `counter`, `last_seen`, `zone`,
    /// `version`.
    pub(crate) const INSERT_AGENT: &str = concat!(
        "INSERT INTO machines (id, pubkey, hostname, hostname_key, status, status_at, counter, ",
        "last_seen, zone, version) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)"
    );

    /// Writes an agent's record over the one kept under its ID, every
    /// column but the ID. Parameters, in order: `pubkey`, `hostname`,
    /// `hostname_key`, `status`, `status_at`, `counter`, `last_seen`,
    /// `zone`, `version`, `id`.
    pub(crate) const UPDATE_AGENT: &str = concat!(
        "UPDATE machines SET pubkey = ?, hostname = ?, hostname_key = ?, status = ?, ",
        "status_at = ?, counter = ?, last_seen = ?, zone = ?, version = ? WHERE id = ?"
    );

    /// Keeps the machine zone an agent reported, NULL for none, over the
    /// one it held. Parameters: the zone, the agent ID.
    pub(crate) const RECORD_ZONE: &str = "UPDATE machines SET zone = ? WHERE id = ?";

    /// Keeps the version of Ladderback an agent's `Hello` named, NULL for
    /// none, over the one it held. Parameters: the version, the agent ID.
    pub(crate) const RECORD_VERSION: &str = "UPDATE machines SET version = ? WHERE id = ?";

    /// Keeps what an agent's `Hello` said pairing changes on it, NULL for
    /// none, over the one it held, only when that changes it. Parameters:
    /// the summary JSON, the agent ID.
    pub(crate) const RECORD_SUMMARY: &str = "UPDATE machines SET summary_json = ?1 \
         WHERE id = ?2 AND summary_json IS NOT ?1";

    /// Keeps what a waiting machine's `Hello` said pairing changes on it,
    /// as [`RECORD_SUMMARY`] does. Parameters: the summary JSON, the machine
    /// ID, the pubkey.
    pub(crate) const RECORD_INTAKE_SUMMARY: &str = "UPDATE hub_intake SET summary_json = ?1 \
         WHERE machine_id = ?2 AND pubkey = ?3 AND summary_json IS NOT ?1";

    /// The pairing summary the row of a registered agent, or of one waiting
    /// after a recovery, holds. Parameters: the machine ID, the pubkey.
    pub(crate) const SUMMARY: &str = concat!(
        "SELECT summary_json FROM machines ",
        "WHERE id = ?1 AND pubkey = ?2 AND summary_json IS NOT NULL UNION ALL ",
        "SELECT summary_json FROM hub_intake ",
        "WHERE machine_id = ?1 AND pubkey = ?2 AND summary_json IS NOT NULL LIMIT 1"
    );

    /// Every machine whose row holds a pairing summary: registered agents
    /// and those waiting after a recovery.
    pub(crate) const SUMMARIES: &str = concat!(
        "SELECT id AS machine_id, pubkey, summary_json FROM machines ",
        "WHERE summary_json IS NOT NULL UNION ALL ",
        "SELECT machine_id, pubkey, summary_json FROM hub_intake ",
        "WHERE summary_json IS NOT NULL"
    );

    /// Keeps when the hub last heard from an agent: when its live
    /// connection ended (decision 159). Parameters: the time in
    /// milliseconds, the agent ID.
    pub(crate) const RECORD_SEEN: &str = "UPDATE machines SET last_seen = ? WHERE id = ?";

    /// The machine fingerprint held under one agent ID (decision 150).
    /// Parameter: the agent ID.
    pub(crate) const AGENT_MACHINE: &str = "SELECT machine FROM machines WHERE id = ?";

    /// Keeps the first machine fingerprint heard under an agent ID.
    /// Parameters: the fingerprint, the agent ID.
    pub(crate) const CLAIM_MACHINE: &str = "UPDATE machines SET machine = ? WHERE id = ?";

    /// Keeps when a second computer was last refused under an agent ID.
    /// Parameters: the time in Unix milliseconds, the agent ID.
    pub(crate) const REFUSE_SECOND_MACHINE: &str =
        "UPDATE machines SET second_machine_at = ? WHERE id = ?";

    /// Every agent under whose ID a second computer was refused, oldest
    /// agent first.
    pub(crate) const SECOND_MACHINES: &str = concat!(
        "SELECT id, second_machine_at FROM machines ",
        "WHERE second_machine_at IS NOT NULL ORDER BY rowid"
    );

    /// Keeps what a machine said in its `Hello`: that the hub it left is
    /// gone (#2078), for an agent the hub holds, unless the one kept is the
    /// same statement: said at the same time, naming the same hub and the
    /// same end. Parameters: the agent ID, the hub key or NULL,
    /// when it was said, when the hold would have run out or NULL, when the
    /// hub stops showing it; times in Unix milliseconds.
    pub(crate) const RECORD_OLD_HUB_GONE: &str = concat!(
        "INSERT INTO hub_old_hubs_gone ",
        "(machine_id, hub_key, stated_at, hold_until, shown_until) ",
        "SELECT ?1, ?2, ?3, ?4, ?5 WHERE EXISTS (SELECT 1 FROM machines WHERE id = ?1) ",
        "ON CONFLICT (machine_id) DO UPDATE SET hub_key = excluded.hub_key, ",
        "stated_at = excluded.stated_at, hold_until = excluded.hold_until, ",
        "shown_until = excluded.shown_until ",
        "WHERE hub_old_hubs_gone.stated_at <> excluded.stated_at ",
        "OR hub_old_hubs_gone.hub_key IS NOT excluded.hub_key ",
        "OR hub_old_hubs_gone.hold_until IS NOT excluded.hold_until"
    );

    /// Every statement kept that the hub a machine left is gone, oldest
    /// agent first.
    pub(crate) const OLD_HUBS_GONE: &str = concat!(
        "SELECT g.machine_id AS id, g.hub_key, g.stated_at, g.hold_until, g.shown_until ",
        "FROM hub_old_hubs_gone g JOIN machines m ON m.id = g.machine_id ORDER BY m.rowid"
    );

    /// Forgets the machine fingerprint held under an agent ID, and its last
    /// refusal. Parameter: the agent ID.
    pub(crate) const FORGET_MACHINE: &str =
        "UPDATE machines SET machine = NULL, second_machine_at = NULL WHERE id = ?";

    /// Drops the agent under an ID. Parameter: the agent ID.
    pub(crate) const DELETE_AGENT: &str = "DELETE FROM machines WHERE id = ?";

    /// Keeps the tombstone of a removed agent, over any kept under its ID.
    /// Parameters, in order: `id`, `pubkey`, `hostname`, `removed_at`.
    pub(crate) const KEEP_TOMBSTONE: &str = concat!(
        "INSERT OR REPLACE INTO machine_tombstones (id, pubkey, hostname, removed_at) ",
        "VALUES (?, ?, ?, ?)"
    );

    /// The tombstone kept under an agent ID. Parameter: the agent ID.
    pub(crate) const TOMBSTONE: &str =
        "SELECT id, pubkey, hostname, removed_at FROM machine_tombstones WHERE id = ?";

    /// A tombstone kept with an agent key, under any agent ID, the oldest
    /// first. Parameter: the agent key's bytes.
    pub(crate) const TOMBSTONE_BY_KEY: &str = concat!(
        "SELECT id, pubkey, hostname, removed_at FROM machine_tombstones ",
        "WHERE pubkey = ? ORDER BY removed_at, rowid LIMIT 1"
    );

    /// The pending agents waiting since a moment or before, oldest first.
    /// Parameter: the moment, in Unix milliseconds.
    pub(crate) const LAPSED_AGENTS: &str =
        select_agents!(" WHERE status = 'pending' AND status_at <= ? ORDER BY status_at, rowid");

    /// Whether the registry was ever used: an agent, a tombstone, a spent
    /// token or a machine waiting after a recovery, its row read or not
    /// (decision 185, "What counts as empty").
    pub(crate) const REGISTRY_USED: &str = concat!(
        "SELECT EXISTS (SELECT 1 FROM machines) ",
        "OR EXISTS (SELECT 1 FROM machine_tombstones) ",
        "OR EXISTS (SELECT 1 FROM pairing_tokens WHERE state = 'used') ",
        "OR EXISTS (SELECT 1 FROM hub_intake)"
    );

    /// A `SELECT` of the columns `row::intake_entry` reads from
    /// `hub_intake`, followed by `clause`s.
    macro_rules! select_intake {
        ($($clause:literal),+ $(,)?) => {
            concat!(
                "SELECT machine_id, pubkey, hostname, kind, address, counter, entered_at, ",
                "last_seen, machine FROM hub_intake",
                $($clause),+
            )
        };
    }

    /// The machines that began waiting after a moment, oldest first.
    /// Parameter: the moment, in Unix milliseconds.
    pub(crate) const INTAKE_SINCE: &str =
        select_intake!(" WHERE entered_at > ? ORDER BY entered_at, rowid");

    /// The machines that began waiting at a moment or before, oldest first.
    /// Parameter: the moment, in Unix milliseconds.
    pub(crate) const LAPSED_INTAKE: &str =
        select_intake!(" WHERE entered_at <= ? ORDER BY entered_at, rowid");

    /// Drops the machines that began waiting at a moment or before, by
    /// `entered_at` alone, so a row that can't be read lapses too.
    /// Parameter: the moment, in Unix milliseconds.
    pub(crate) const DROP_LAPSED_INTAKE: &str = "DELETE FROM hub_intake WHERE entered_at <= ?";

    /// Whether a machine that began waiting after a moment is kept under an
    /// agent ID and key, its row read or not. Parameters, in order: the
    /// agent ID, the key, the moment, in Unix milliseconds.
    pub(crate) const INTAKE_HELD_UNDER: &str = concat!(
        "SELECT EXISTS (SELECT 1 FROM hub_intake WHERE machine_id = ? AND pubkey = ? ",
        "AND entered_at > ?)"
    );

    /// Drops every machine waiting under an agent ID, whatever its key,
    /// with no row read. Parameter: the agent ID.
    pub(crate) const DROP_INTAKE_OF: &str = "DELETE FROM hub_intake WHERE machine_id = ?";

    /// Drops the machine waiting under an agent ID and key. Parameters, in
    /// order: the agent ID, the key.
    pub(crate) const DROP_INTAKE_ENTRY: &str =
        "DELETE FROM hub_intake WHERE machine_id = ? AND pubkey = ?";

    /// The pairing summary a waiting machine's entry holds, or NULL when
    /// it holds none. Parameters, in order: the agent ID, the key.
    pub(crate) const INTAKE_SUMMARY: &str =
        "SELECT summary_json FROM hub_intake WHERE machine_id = ? AND pubkey = ?";

    /// Drops the machine waiting under an agent ID and key that began
    /// waiting after a moment, and answers it in the columns
    /// `row::intake_entry` reads. Parameters, in order: the agent ID, the
    /// key, the moment, in Unix milliseconds.
    pub(crate) const REJECT_INTAKE: &str = concat!(
        "DELETE FROM hub_intake WHERE machine_id = ? AND pubkey = ? AND entered_at > ? ",
        "RETURNING machine_id, pubkey, hostname, kind, address, counter, entered_at, ",
        "last_seen, machine"
    );

    /// The binding kind of an agent approved from the intake, which the
    /// `kind` column of `machine_bindings` keeps. Parameter: the agent ID.
    pub(crate) const MACHINE_BINDING: &str =
        "SELECT kind FROM machine_bindings WHERE machine_id = ?";

    /// Keeps the binding kind of an agent approved from the intake.
    /// Parameters, in order: the agent ID, the kind's byte.
    pub(crate) const KEEP_MACHINE_BINDING: &str =
        "INSERT INTO machine_bindings (machine_id, kind) VALUES (?, ?)";

    /// Whether the registry holds an agent ID. Parameter: the ID.
    pub(crate) const AGENT_REGISTERED: &str = "SELECT EXISTS (SELECT 1 FROM machines WHERE id = ?)";

    /// Keeps a waiting machine's entry, over the row kept under its ID and
    /// key, which the intake read before it decided to keep it again; a
    /// row under them it couldn't read refuses the machine, so none is
    /// overwritten here. Parameters, in order: `machine_id`, `pubkey`, `hostname`,
    /// `hostname_key`, `kind`, `address`, `counter`, `entered_at`,
    /// `last_seen`, `machine`.
    pub(crate) const KEEP_INTAKE: &str = concat!(
        "INSERT INTO hub_intake (machine_id, pubkey, hostname, hostname_key, kind, address, ",
        "counter, entered_at, last_seen, machine) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?) ",
        "ON CONFLICT (machine_id, pubkey) DO UPDATE SET hostname = excluded.hostname, ",
        "hostname_key = excluded.hostname_key, kind = excluded.kind, ",
        "address = excluded.address, counter = excluded.counter, ",
        "entered_at = excluded.entered_at, last_seen = excluded.last_seen, ",
        "machine = excluded.machine"
    );
}
