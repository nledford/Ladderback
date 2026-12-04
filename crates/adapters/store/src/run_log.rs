//! Each run's own log (technical design §9 `op_logs`; §16, decision 204,
//! points 1 and 2): the `RunLogStore` port on the store's own file.
//!
//! The caps cost a few statements a write, never a scan of the lines: a
//! run's counts are its own row in `op_log_runs`, so its oldest lines past
//! 5,000 go by one ranged delete on the primary key, and the 30 days and the
//! 50 MB are read from the runs' rows, the oldest run first.

use app::ports::{RunLogStore, StoreError};
use async_trait::async_trait;
use domain::daemon_log::{LogLevel, LogLine};
use domain::run_log::{
    self, KEPT_FOR, MAX_BYTES, PAGE_LINES, RunCounts, RunLines, RunLogPage, line_bytes, row_bytes,
};
use domain::{OperationId, Timestamp};
use sqlx::{Connection, Row, SqliteConnection};

use crate::report::cap;
use crate::{SqliteStore, row, sql, unavailable};

#[async_trait]
impl RunLogStore for SqliteStore {
    /// One transaction, so a crash keeps every line given and lets go of
    /// what the caps no longer keep, or does neither.
    async fn keep(&self, runs: &[RunLines], now: Timestamp) -> Result<(), StoreError> {
        let _call = self.call().await;
        let mut conn = self.pool.acquire().await.map_err(unavailable)?;
        let mut tx = conn
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(unavailable)?;
        for lines in runs {
            keep_run(&mut tx, lines).await?;
        }
        let_go_past_caps(&mut tx, now).await?;
        tx.commit().await.map_err(unavailable)
    }

    async fn sweep(&self, now: Timestamp) -> Result<(), StoreError> {
        let _call = self.call().await;
        let mut conn = self.pool.acquire().await.map_err(unavailable)?;
        let mut tx = conn
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(unavailable)?;
        let_go_past_caps(&mut tx, now).await?;
        tx.commit().await.map_err(unavailable)
    }

    async fn page(
        &self,
        operation: OperationId,
        before: Option<u64>,
    ) -> Result<RunLogPage, StoreError> {
        let _call = self.call().await;
        let id = operation.as_uuid().to_string();
        let mut conn = self.pool.acquire().await.map_err(unavailable)?;
        // One read transaction, so the counts and the lines agree.
        let mut tx = conn.begin().await.map_err(unavailable)?;
        let Some(counts) = counts(&mut tx, &id).await? else {
            return Ok(run_log::page(&[], before, RunCounts::default()));
        };
        let below = before.map_or(i64::MAX, |before| i64::try_from(before).unwrap_or(i64::MAX));
        // One past the page, so the page knows whether more are left.
        let limit = i64::try_from(PAGE_LINES.saturating_add(1)).unwrap_or(i64::MAX);
        let rows = sqlx::query(sql::RUN_LOG_PAGE)
            .bind(&id)
            .bind(below)
            .bind(limit)
            .fetch_all(&mut *tx)
            .await
            .map_err(unavailable)?;
        let lines = rows
            .iter()
            .map(row::run_log_line)
            .collect::<Result<Vec<LogLine>, StoreError>>()?;
        Ok(run_log::page(&lines, before, counts.counts))
    }
}

/// Keeps one run's lines, numbered after the run's lines before, and lets go
/// of its oldest past `MAX_LINES`. An operation the log doesn't hold keeps
/// nothing.
async fn keep_run(conn: &mut SqliteConnection, lines: &RunLines) -> Result<(), StoreError> {
    let id = lines.operation.as_uuid().to_string();
    let held = sqlx::query(sql::OPERATION_HELD)
        .bind(&id)
        .fetch_optional(&mut *conn)
        .await
        .map_err(unavailable)?;
    if held.is_none() {
        return Ok(());
    }
    sqlx::query(sql::START_RUN_LOG)
        .bind(&id)
        .execute(&mut *conn)
        .await
        .map_err(unavailable)?;
    let Some(mut counts) = counts(conn, &id).await? else {
        return Err(StoreError::Unavailable {
            detail: "a run's log was not started".to_owned(),
        });
    };
    let counted = &mut counts.counts;
    counted.lost = counted.lost.saturating_add(lines.lost);
    // Only the newest `MAX_LINES` of the batch can be kept: the older are
    // numbered and let go without being written.
    let given = u64::try_from(lines.lines.len()).unwrap_or(u64::MAX);
    let written_after = counted.written.saturating_add(given);
    let oldest = run_log::oldest_kept(written_after);
    for line in &lines.lines {
        counted.written = counted.written.saturating_add(1);
        if counted.written < oldest {
            counted.let_go = counted.let_go.saturating_add(1);
            continue;
        }
        sqlx::query(sql::INSERT_RUN_LOG_LINE)
            .bind(&id)
            .bind(stored(counted.written)?)
            .bind(line.at().as_millisecond())
            .bind(level(line.level()))
            .bind(line.source())
            .bind(line.message())
            .execute(&mut *conn)
            .await
            .map_err(unavailable)?;
        counts.bytes = counts.bytes.saturating_add(line_bytes(line));
    }
    let dropped = sqlx::query(sql::LET_GO_OLDEST_LINES)
        .bind(&id)
        .bind(stored(oldest)?)
        .fetch_all(&mut *conn)
        .await
        .map_err(unavailable)?;
    for text in &dropped {
        let text: i64 = text.try_get(0).map_err(unavailable)?;
        counts.bytes = counts
            .bytes
            .saturating_sub(row_bytes(u64::try_from(text).unwrap_or(0)));
        counts.counts.let_go = counts.counts.let_go.saturating_add(1);
    }
    set_counts(conn, &id, &counts).await
}

/// Lets go of every line of the runs that ended more than `KEPT_FOR` before
/// `now`, then of the oldest runs' lines while all of them pass `MAX_BYTES`.
async fn let_go_past_caps(conn: &mut SqliteConnection, now: Timestamp) -> Result<(), StoreError> {
    let kept_for = i64::try_from(KEPT_FOR.as_millis()).unwrap_or(i64::MAX);
    let ended_before = now.as_millisecond().saturating_sub(kept_for);
    let expired = sqlx::query(sql::EXPIRED_RUN_LOGS)
        .bind(ended_before)
        .fetch_all(&mut *conn)
        .await
        .map_err(unavailable)?;
    for row in &expired {
        let id: String = row.try_get("op_id").map_err(unavailable)?;
        let_all_go(conn, &id).await?;
    }
    let total: i64 = sqlx::query(sql::RUN_LOG_BYTES)
        .fetch_one(&mut *conn)
        .await
        .map_err(unavailable)?
        .try_get(0)
        .map_err(unavailable)?;
    let mut total = u64::try_from(total).unwrap_or(0);
    while total > MAX_BYTES {
        let Some(oldest) = sqlx::query(sql::OLDEST_HELD_RUN_LOG)
            .fetch_optional(&mut *conn)
            .await
            .map_err(unavailable)?
        else {
            break;
        };
        let id: String = oldest.try_get("op_id").map_err(unavailable)?;
        let bytes: i64 = oldest.try_get("bytes").map_err(unavailable)?;
        let_all_go(conn, &id).await?;
        total = total.saturating_sub(u64::try_from(bytes).unwrap_or(0));
    }
    Ok(())
}

async fn let_all_go(conn: &mut SqliteConnection, id: &str) -> Result<(), StoreError> {
    sqlx::query(sql::LET_GO_RUN_LOG_LINES)
        .bind(id)
        .execute(&mut *conn)
        .await
        .map_err(unavailable)?;
    sqlx::query(sql::RUN_LOG_ALL_LET_GO)
        .bind(id)
        .execute(&mut *conn)
        .await
        .map_err(unavailable)?;
    Ok(())
}

async fn counts(
    conn: &mut SqliteConnection,
    id: &str,
) -> Result<Option<row::RunLogCounts>, StoreError> {
    let found = sqlx::query(sql::RUN_LOG_COUNTS)
        .bind(id)
        .fetch_optional(&mut *conn)
        .await
        .map_err(unavailable)?;
    found.as_ref().map(row::run_log_counts).transpose()
}

async fn set_counts(
    conn: &mut SqliteConnection,
    id: &str,
    counts: &row::RunLogCounts,
) -> Result<(), StoreError> {
    sqlx::query(sql::SET_RUN_LOG_COUNTS)
        .bind(stored(counts.counts.written)?)
        .bind(stored(counts.counts.let_go)?)
        .bind(stored(counts.counts.lost)?)
        .bind(stored(counts.bytes)?)
        .bind(id)
        .execute(&mut *conn)
        .await
        .map_err(unavailable)?;
    Ok(())
}

/// A count as its column keeps it: one past a signed 64-bit integer is
/// refused, never wrapped.
fn stored(count: u64) -> Result<i64, StoreError> {
    i64::try_from(count).map_err(|_| StoreError::Unavailable {
        detail: cap(format!("a run's log: {count} is more than the store keeps")),
    })
}

fn level(level: LogLevel) -> &'static str {
    match level {
        LogLevel::Error => "error",
        LogLevel::Warn => "warn",
        LogLevel::Info => "info",
        LogLevel::Debug => "debug",
        LogLevel::Trace => "trace",
    }
}
