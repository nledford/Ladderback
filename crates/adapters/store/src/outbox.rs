//! The agent's outbox and the hub's reports of its agents (technical design
//! §7.2, tables `sync_outbox` to `sync_report_tallies`): the `Outbox` and `ReportInbox`
//! ports on the store's own file.

use app::ports::{Appended, Ingested, LatestReports, Outbox, OutboxEntry, ReportInbox, StoreError};
use std::num::NonZeroU64;

use async_trait::async_trait;
use domain::fleet::{
    AgentReport, EpochSeconds, FailureDetail, FailureWords, Happening, Ingest, MAX_EPOCHS_HELD,
    MAX_REPORTS_HELD, OutboxAdmission, OutboxEpoch, OutboxPosition, PlansReport, ReportSeq,
    ReportedProgress, WarningCount, WarningCounts, WireName, admit, diverges, ingest,
};
use domain::{AgentId, OperationId, Timestamp, Uuid};
use serde::{Deserialize, Serialize};
use sqlx::sqlite::SqliteRow;
use sqlx::{Connection, Row, SqliteConnection};

use crate::row::agent_id_text;
use crate::{SqliteStore, unavailable};

const META: &str = "SELECT epoch, last_seq FROM sync_outbox_meta WHERE id = 1";
/// A random UUID (version 4) in SQL, as a new epoch's, which only has to
/// differ from the epoch of any outbox the machine had before.
macro_rules! random_uuid {
    () => {
        "lower(hex(randomblob(4))) || '-' || lower(hex(randomblob(2))) || '-4' || \
         substr(lower(hex(randomblob(2))), 2) || '-' || \
         substr('89ab', 1 + abs(random() % 4), 1) || substr(lower(hex(randomblob(2))), 2) || \
         '-' || lower(hex(randomblob(6)))"
    };
}
/// A new outbox, of a random epoch.
const NEW_META: &str = concat!(
    "INSERT INTO sync_outbox_meta (id, epoch, last_seq) VALUES (1, ",
    random_uuid!(),
    ", 0)"
);
/// A new epoch in place of the one named, keeping the places given and the
/// reports waiting (decision 177).
const NEW_EPOCH: &str = concat!(
    "UPDATE sync_outbox_meta SET epoch = ",
    random_uuid!(),
    " WHERE id = 1 AND epoch = ? RETURNING epoch"
);
const HELD: &str = "SELECT (SELECT COUNT(*) FROM sync_outbox), \
     (SELECT MIN(seq) FROM sync_outbox WHERE kept = 0)";
const EVICT: &str = "DELETE FROM sync_outbox WHERE seq = ?";
const APPEND: &str = "INSERT INTO sync_outbox (seq, op_id, happening, code, args, detail, warnings, more_warnings, \
     at, kept) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)";
const GIVEN: &str = "UPDATE sync_outbox_meta SET last_seq = ? WHERE id = 1";
const WAITING: &str = "SELECT seq, op_id, happening, code, args, detail, warnings, more_warnings, \
     at FROM sync_outbox \
     WHERE seq > ? ORDER BY seq LIMIT ?";
const CLEAR: &str = "DELETE FROM sync_outbox";
const FORGET_META: &str = "DELETE FROM sync_outbox_meta";
const ACKNOWLEDGE: &str = "DELETE FROM sync_outbox WHERE seq <= ?";
const WATERMARK: &str = "SELECT seq FROM sync_watermarks WHERE machine_id = ? AND epoch = ?";
/// The report the hub took at a place of an agent's epoch, the last taken
/// there should the epoch have been forgotten and taken again.
const AT_PLACE: &str = "SELECT op_id, happening, code, args, detail, warnings, more_warnings, at \
     FROM sync_reports \
     WHERE machine_id = ? AND epoch = ? AND seq = ? ORDER BY id DESC LIMIT 1";
/// Whether the hub holds an operation's happening, from whichever machine
/// ID (`sync_reports_once`).
const HELD_ANYWHERE: &str = "SELECT 1 FROM sync_reports WHERE op_id = ? AND happening = ?";
const MARK_DIVERGED: &str =
    "UPDATE sync_watermarks SET diverged = 1 WHERE machine_id = ? AND epoch = ?";
const DIVERGED: &str = "SELECT diverged FROM sync_watermarks WHERE machine_id = ? AND epoch = ?";
const RAISE: &str = "INSERT INTO sync_watermarks (machine_id, epoch, seq, ingested_at) \
     VALUES (?, ?, ?, ?) ON CONFLICT (machine_id, epoch) \
     DO UPDATE SET seq = excluded.seq, ingested_at = excluded.ingested_at";
/// A report the hub already holds of the operation, from whichever machine
/// ID, is not taken again (#1513).
const TAKE: &str = "INSERT INTO sync_reports (machine_id, epoch, seq, op_id, happening, code, \
     args, detail, warnings, more_warnings, at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?) \
     ON CONFLICT (op_id, happening) DO NOTHING";
/// The agent's newest epochs by when the hub last took one of each, the
/// one just taken always among them, however the hub's clock moved.
const FORGET_EPOCHS: &str = "DELETE FROM sync_watermarks WHERE machine_id = ?1 AND epoch NOT IN \
     (SELECT epoch FROM sync_watermarks WHERE machine_id = ?1 \
      ORDER BY (epoch = ?3) DESC, ingested_at DESC, rowid DESC LIMIT ?2)";
const TALLY: &str = "INSERT INTO sync_report_tallies (machine_id, held, dropped) \
     VALUES (?, 1, 0) ON CONFLICT (machine_id) DO UPDATE SET held = held + 1 RETURNING held";
const FORGET_OLDEST: &str = "DELETE FROM sync_reports WHERE id IN \
     (SELECT id FROM sync_reports WHERE machine_id = ?1 ORDER BY id LIMIT ?2)";
const COUNT_DROPS: &str = "UPDATE sync_report_tallies \
     SET held = held - ?2, dropped = dropped + ?2 WHERE machine_id = ?1 RETURNING dropped";
const REPORTS: &str = "SELECT epoch, seq, op_id, happening, code, args, detail, warnings, \
     more_warnings, at FROM sync_reports \
     WHERE machine_id = ? ORDER BY id";
/// An agent's newest reports, newest first; the caller turns them round.
const LATEST: &str = "SELECT op_id, happening, code, args, detail, warnings, more_warnings, at \
     FROM sync_reports \
     WHERE machine_id = ? ORDER BY id DESC LIMIT ?";
const DROPPED: &str = "SELECT dropped FROM sync_report_tallies WHERE machine_id = ?";

#[async_trait]
impl Outbox for SqliteStore {
    /// One transaction, the write lock taken up front, so two reports at
    /// once take two places.
    async fn append(&self, report: &AgentReport) -> Result<Appended, StoreError> {
        let _call = self.call().await;
        let mut conn = self.pool.acquire().await.map_err(unavailable)?;
        let mut tx = conn
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(unavailable)?;
        let last = match meta(&mut tx).await? {
            Some((_, last)) => last,
            None => {
                sqlx::query(NEW_META)
                    .execute(&mut *tx)
                    .await
                    .map_err(unavailable)?;
                0
            }
        };
        let next = match ReportSeq::new(last) {
            None => Some(ReportSeq::FIRST),
            Some(last) => last.next(),
        }
        .filter(|next| i64::try_from(next.get()).is_ok());
        let held = sqlx::query(HELD)
            .fetch_one(&mut *tx)
            .await
            .map_err(unavailable)?;
        let count: i64 = held.try_get(0).map_err(unavailable)?;
        let oldest: Option<i64> = held.try_get(1).map_err(unavailable)?;
        let oldest_start = oldest.and_then(|seq| ReportSeq::new(u64::try_from(seq).ok()?));
        let admitted = admit(u64::try_from(count).unwrap_or(0), oldest_start, next);
        let Some(next) = next.filter(|_| admitted != OutboxAdmission::Refuse) else {
            return Ok(Appended::Refused);
        };
        let gave_up = match admitted {
            OutboxAdmission::EvictThenAppend(seq) => {
                sqlx::query(EVICT)
                    .bind(place(seq))
                    .execute(&mut *tx)
                    .await
                    .map_err(unavailable)?;
                Some(seq)
            }
            OutboxAdmission::Append | OutboxAdmission::Refuse => None,
        };
        let (happening, code) = happening_text(&report.happening);
        let words = WordsColumns::of(report);
        sqlx::query(APPEND)
            .bind(place(next))
            .bind(report.op_id.as_uuid().to_string())
            .bind(happening)
            .bind(code)
            .bind(words.args)
            .bind(words.detail)
            .bind(words.warnings)
            .bind(words.more_warnings)
            .bind(i64::try_from(report.at.seconds()).unwrap_or(i64::MAX))
            .bind(i64::from(report.kept()))
            .execute(&mut *tx)
            .await
            .map_err(unavailable)?;
        sqlx::query(GIVEN)
            .bind(place(next))
            .execute(&mut *tx)
            .await
            .map_err(unavailable)?;
        tx.commit().await.map_err(unavailable)?;
        Ok(match gave_up {
            None => Appended::Kept(next),
            Some(gave_up) => Appended::KeptGivingUp { seq: next, gave_up },
        })
    }

    async fn unacknowledged(
        &self,
        after: Option<ReportSeq>,
        limit: usize,
    ) -> Result<Vec<OutboxEntry>, StoreError> {
        let _call = self.call().await;
        let mut conn = self.pool.acquire().await.map_err(unavailable)?;
        let Some((epoch, _)) = meta(&mut conn).await? else {
            return Ok(Vec::new());
        };
        let rows = sqlx::query(WAITING)
            .bind(after.map_or(0, place))
            .bind(i64::try_from(limit).unwrap_or(i64::MAX))
            .fetch_all(&mut *conn)
            .await
            .map_err(unavailable)?;
        rows.iter()
            .map(|row| {
                Ok(OutboxEntry {
                    epoch,
                    seq: seq_of(row, "seq")?,
                    report: report_of(row)?,
                })
            })
            .collect()
    }

    async fn acknowledge(&self, epoch: OutboxEpoch, through: ReportSeq) -> Result<(), StoreError> {
        let _call = self.call().await;
        let mut conn = self.pool.acquire().await.map_err(unavailable)?;
        let mut tx = conn
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(unavailable)?;
        if meta(&mut tx).await?.is_some_and(|(held, _)| held == epoch) {
            sqlx::query(ACKNOWLEDGE)
                .bind(place(through))
                .execute(&mut *tx)
                .await
                .map_err(unavailable)?;
        }
        tx.commit().await.map_err(unavailable)
    }

    async fn position(&self) -> Result<Option<OutboxPosition>, StoreError> {
        let _call = self.call().await;
        let mut conn = self.pool.acquire().await.map_err(unavailable)?;
        Ok(meta(&mut conn).await?.and_then(|(epoch, last)| {
            ReportSeq::new(last)
                .and_then(ReportSeq::next)
                .filter(|next| i64::try_from(next.get()).is_ok())
                .map(|next| OutboxPosition { epoch, next })
        }))
    }

    /// One statement, so a crash leaves the old epoch or the new, never
    /// half of either.
    async fn start_epoch(&self, from: OutboxEpoch) -> Result<Option<OutboxEpoch>, StoreError> {
        let _call = self.call().await;
        let mut conn = self.pool.acquire().await.map_err(unavailable)?;
        sqlx::query(NEW_EPOCH)
            .bind(from.as_uuid().to_string())
            .fetch_optional(&mut *conn)
            .await
            .map_err(unavailable)?
            .map(|row| epoch_of(&row, "epoch"))
            .transpose()
    }

    /// One transaction, so a crash keeps the outbox whole or leaves it
    /// empty; with the meta row gone, the next append makes a new random
    /// epoch (`NEW_META`).
    async fn clear(&self) -> Result<(), StoreError> {
        let _call = self.call().await;
        let mut conn = self.pool.acquire().await.map_err(unavailable)?;
        let mut tx = conn
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(unavailable)?;
        sqlx::query(CLEAR)
            .execute(&mut *tx)
            .await
            .map_err(unavailable)?;
        sqlx::query(FORGET_META)
            .execute(&mut *tx)
            .await
            .map_err(unavailable)?;
        tx.commit().await.map_err(unavailable)
    }
}

#[async_trait]
impl ReportInbox for SqliteStore {
    /// One transaction, the write lock taken up front, so of two deliveries
    /// of one report at once, the second finds the first's watermark.
    async fn ingest(
        &self,
        agent: AgentId,
        entry: &OutboxEntry,
        received_at: Timestamp,
    ) -> Result<Ingested, StoreError> {
        let agent = agent_id_text(agent);
        let epoch = entry.epoch.as_uuid().to_string();
        let _call = self.call().await;
        let mut conn = self.pool.acquire().await.map_err(unavailable)?;
        let mut tx = conn
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(unavailable)?;
        let held = sqlx::query(WATERMARK)
            .bind(&agent)
            .bind(&epoch)
            .fetch_optional(&mut *tx)
            .await
            .map_err(unavailable)?
            .map(|row| seq_of(&row, "seq"))
            .transpose()?;
        let verdict = ingest(held, entry.seq);
        if verdict != Ingest::New {
            let diverged = check_content(&mut tx, &agent, &epoch, entry).await?;
            if diverged {
                sqlx::query(MARK_DIVERGED)
                    .bind(&agent)
                    .bind(&epoch)
                    .execute(&mut *tx)
                    .await
                    .map_err(unavailable)?;
                tx.commit().await.map_err(unavailable)?;
            }
            return Ok(Ingested {
                ingest: verdict,
                dropped: None,
                diverged,
            });
        }
        sqlx::query(RAISE)
            .bind(&agent)
            .bind(&epoch)
            .bind(place(entry.seq))
            .bind(received_at.as_millisecond())
            .execute(&mut *tx)
            .await
            .map_err(unavailable)?;
        let (happening, code) = happening_text(&entry.report.happening);
        let words = WordsColumns::of(&entry.report);
        let taken = sqlx::query(TAKE)
            .bind(&agent)
            .bind(&epoch)
            .bind(place(entry.seq))
            .bind(entry.report.op_id.as_uuid().to_string())
            .bind(happening)
            .bind(code)
            .bind(words.args)
            .bind(words.detail)
            .bind(words.warnings)
            .bind(words.more_warnings)
            .bind(i64::try_from(entry.report.at.seconds()).unwrap_or(i64::MAX))
            .execute(&mut *tx)
            .await
            .map_err(unavailable)?
            .rows_affected();
        sqlx::query(FORGET_EPOCHS)
            .bind(&agent)
            .bind(i64::try_from(MAX_EPOCHS_HELD).unwrap_or(i64::MAX))
            .bind(&epoch)
            .execute(&mut *tx)
            .await
            .map_err(unavailable)?;
        if taken == 0 {
            // Its place is taken, so the machine moves on; the report is
            // held once, under the ID that sent it first.
            tx.commit().await.map_err(unavailable)?;
            return Ok(Ingested {
                ingest: Ingest::Duplicate,
                dropped: None,
                diverged: false,
            });
        }
        let held: i64 = sqlx::query(TALLY)
            .bind(&agent)
            .fetch_one(&mut *tx)
            .await
            .map_err(unavailable)?
            .try_get("held")
            .map_err(unavailable)?;
        let over = held.saturating_sub(i64::try_from(MAX_REPORTS_HELD).unwrap_or(i64::MAX));
        let mut dropped = None;
        if over > 0 {
            let let_go = sqlx::query(FORGET_OLDEST)
                .bind(&agent)
                .bind(over)
                .execute(&mut *tx)
                .await
                .map_err(unavailable)?
                .rows_affected();
            let in_all: i64 = sqlx::query(COUNT_DROPS)
                .bind(&agent)
                .bind(i64::try_from(let_go).unwrap_or(i64::MAX))
                .fetch_one(&mut *tx)
                .await
                .map_err(unavailable)?
                .try_get("dropped")
                .map_err(unavailable)?;
            dropped = Some(u64::try_from(in_all).map_err(|_| corrupt("dropped"))?);
        }
        tx.commit().await.map_err(unavailable)?;
        Ok(Ingested {
            ingest: Ingest::New,
            dropped,
            diverged: false,
        })
    }

    async fn reports(&self, agent: AgentId) -> Result<Vec<OutboxEntry>, StoreError> {
        let _call = self.call().await;
        let mut conn = self.pool.acquire().await.map_err(unavailable)?;
        let rows = sqlx::query(REPORTS)
            .bind(agent_id_text(agent))
            .fetch_all(&mut *conn)
            .await
            .map_err(unavailable)?;
        rows.iter()
            .map(|row| {
                Ok(OutboxEntry {
                    epoch: epoch_of(row, "epoch")?,
                    seq: seq_of(row, "seq")?,
                    report: report_of(row)?,
                })
            })
            .collect()
    }

    async fn latest(&self, agent: AgentId, limit: usize) -> Result<LatestReports, StoreError> {
        let agent = agent_id_text(agent);
        let _call = self.call().await;
        let mut conn = self.pool.acquire().await.map_err(unavailable)?;
        let rows = sqlx::query(LATEST)
            .bind(&agent)
            .bind(i64::try_from(limit).unwrap_or(i64::MAX))
            .fetch_all(&mut *conn)
            .await
            .map_err(unavailable)?;
        let mut reports = rows.iter().map(report_of).collect::<Result<Vec<_>, _>>()?;
        reports.reverse();
        let dropped: Option<i64> = sqlx::query(DROPPED)
            .bind(&agent)
            .fetch_optional(&mut *conn)
            .await
            .map_err(unavailable)?
            .map(|row| row.try_get("dropped"))
            .transpose()
            .map_err(unavailable)?;
        Ok(LatestReports {
            reports,
            dropped: u64::try_from(dropped.unwrap_or(0)).map_err(|_| corrupt("dropped"))?,
        })
    }

    async fn taken_through(
        &self,
        agent: AgentId,
        epoch: OutboxEpoch,
    ) -> Result<Option<ReportSeq>, StoreError> {
        let _call = self.call().await;
        let mut conn = self.pool.acquire().await.map_err(unavailable)?;
        sqlx::query(WATERMARK)
            .bind(agent_id_text(agent))
            .bind(epoch.as_uuid().to_string())
            .fetch_optional(&mut *conn)
            .await
            .map_err(unavailable)?
            .map(|row| seq_of(&row, "seq"))
            .transpose()
    }

    async fn diverged(&self, agent: AgentId, epoch: OutboxEpoch) -> Result<bool, StoreError> {
        let _call = self.call().await;
        let mut conn = self.pool.acquire().await.map_err(unavailable)?;
        let marked: Option<i64> = sqlx::query_scalar(DIVERGED)
            .bind(agent_id_text(agent))
            .bind(epoch.as_uuid().to_string())
            .fetch_optional(&mut *conn)
            .await
            .map_err(unavailable)?;
        Ok(marked.is_some_and(|marked| marked != 0))
    }

    async fn keep_plans(&self, agent: AgentId, plans: &PlansReport) -> Result<(), StoreError> {
        live::keep_plans(self, agent, plans).await
    }

    async fn plans(&self, agent: AgentId) -> Result<Option<PlansReport>, StoreError> {
        live::plans(self, agent).await
    }

    async fn keep_progress(
        &self,
        agent: AgentId,
        progress: &ReportedProgress,
    ) -> Result<(), StoreError> {
        live::keep_progress(self, agent, progress).await
    }

    async fn progress(&self, agent: AgentId) -> Result<Option<ReportedProgress>, StoreError> {
        live::progress(self, agent).await
    }
}

mod live;

/// The outbox's epoch and the last place it gave, none before its first
/// report.
async fn meta(conn: &mut SqliteConnection) -> Result<Option<(OutboxEpoch, u64)>, StoreError> {
    let Some(row) = sqlx::query(META)
        .fetch_optional(&mut *conn)
        .await
        .map_err(unavailable)?
    else {
        return Ok(None);
    };
    let last: i64 = row.try_get("last_seq").map_err(unavailable)?;
    let last = u64::try_from(last).map_err(|_| corrupt("last_seq"))?;
    Ok(Some((epoch_of(&row, "epoch")?, last)))
}

/// Whether `entry`, at a place of `agent`'s `epoch` the hub took, diverges
/// from the report taken there (`domain::fleet::diverges`), read in the
/// ingest's transaction.
async fn check_content(
    conn: &mut SqliteConnection,
    agent: &str,
    epoch: &str,
    entry: &OutboxEntry,
) -> Result<bool, StoreError> {
    let at_place = sqlx::query(AT_PLACE)
        .bind(agent)
        .bind(epoch)
        .bind(place(entry.seq))
        .fetch_optional(&mut *conn)
        .await
        .map_err(unavailable)?
        .map(|row| report_of(&row))
        .transpose()?;
    let held_anywhere = match at_place {
        Some(_) => true,
        None => {
            let (happening, _) = happening_text(&entry.report.happening);
            sqlx::query(HELD_ANYWHERE)
                .bind(entry.report.op_id.as_uuid().to_string())
                .bind(happening)
                .fetch_optional(&mut *conn)
                .await
                .map_err(unavailable)?
                .is_some()
        }
    };
    Ok(diverges(&entry.report, at_place.as_ref(), held_anywhere))
}

/// A place as the store keeps it: every place the outbox gives fits, and
/// the hub reads none that doesn't (`read_report`).
fn place(seq: ReportSeq) -> i64 {
    i64::try_from(seq.get()).unwrap_or(i64::MAX)
}

fn happening_text(happening: &Happening) -> (&'static str, Option<&str>) {
    match happening {
        Happening::Started => ("started", None),
        Happening::Succeeded => ("succeeded", None),
        Happening::Failed { code, .. } => ("failed", Some(code.as_str())),
        Happening::Canceled => ("cancelled", None),
    }
}

/// One warning code and its count, as the `warnings` column holds them: a
/// JSON array of these, most frequent first (decision 187).
#[derive(Serialize, Deserialize)]
struct WarningColumn {
    code: String,
    count: u64,
}

/// A report's failure words and warnings as the store's columns hold them.
struct WordsColumns<'a> {
    args: Option<&'a str>,
    detail: Option<&'a str>,
    warnings: Option<String>,
    more_warnings: i64,
}

impl<'a> WordsColumns<'a> {
    fn of(report: &'a AgentReport) -> Self {
        let (args, detail) = match &report.happening {
            Happening::Failed { words, .. } => (
                words.args.as_deref(),
                words.detail.as_ref().map(FailureDetail::as_str),
            ),
            Happening::Started | Happening::Succeeded | Happening::Canceled => (None, None),
        };
        let counts = report.warnings.counts();
        let warnings = (!counts.is_empty())
            .then(|| {
                let columns: Vec<WarningColumn> = counts
                    .iter()
                    .map(|count| WarningColumn {
                        code: count.code.as_str().to_owned(),
                        count: count.count.get(),
                    })
                    .collect();
                serde_json::to_string(&columns).ok()
            })
            .flatten();
        Self {
            args,
            detail,
            warnings,
            more_warnings: i64::try_from(report.warnings.more()).unwrap_or(i64::MAX),
        }
    }
}

/// The warnings a row's columns hold.
fn warnings_of(row: &SqliteRow) -> Result<WarningCounts, StoreError> {
    let warnings: Option<String> = row.try_get("warnings").map_err(unavailable)?;
    let more: i64 = row.try_get("more_warnings").map_err(unavailable)?;
    let more = u64::try_from(more).map_err(|_| corrupt("more_warnings"))?;
    let columns: Vec<WarningColumn> = match warnings {
        Some(text) => serde_json::from_str(&text).map_err(|_| corrupt("warnings"))?,
        None => Vec::new(),
    };
    let counts = columns
        .into_iter()
        .map(|column| {
            Some(WarningCount {
                code: WireName::parse(&column.code).ok()?,
                count: NonZeroU64::new(column.count)?,
            })
        })
        .collect::<Option<Vec<_>>>()
        .ok_or_else(|| corrupt("warnings"))?;
    WarningCounts::from_parts(counts, more).ok_or_else(|| corrupt("warnings"))
}

fn corrupt(column: &str) -> StoreError {
    StoreError::Corrupt {
        detail: format!("sync outbox: column {column} doesn't read"),
    }
}

fn seq_of(row: &SqliteRow, column: &str) -> Result<ReportSeq, StoreError> {
    let seq: i64 = row.try_get(column).map_err(unavailable)?;
    u64::try_from(seq)
        .ok()
        .and_then(ReportSeq::new)
        .ok_or_else(|| corrupt(column))
}

fn epoch_of(row: &SqliteRow, column: &str) -> Result<OutboxEpoch, StoreError> {
    let text: String = row.try_get(column).map_err(unavailable)?;
    Uuid::try_parse(&text)
        .map(OutboxEpoch::from_uuid)
        .map_err(|_| corrupt(column))
}

fn report_of(row: &SqliteRow) -> Result<AgentReport, StoreError> {
    let op_id: String = row.try_get("op_id").map_err(unavailable)?;
    let happening: String = row.try_get("happening").map_err(unavailable)?;
    let code: Option<String> = row.try_get("code").map_err(unavailable)?;
    let at: i64 = row.try_get("at").map_err(unavailable)?;
    let happening = match (happening.as_str(), code) {
        ("started", None) => Happening::Started,
        ("succeeded", None) => Happening::Succeeded,
        ("failed", Some(code)) => {
            let args: Option<String> = row.try_get("args").map_err(unavailable)?;
            let detail: Option<String> = row.try_get("detail").map_err(unavailable)?;
            Happening::Failed {
                code: WireName::parse(&code).map_err(|_| corrupt("code"))?,
                words: FailureWords {
                    args,
                    detail: match detail {
                        Some(detail) => {
                            Some(FailureDetail::cut(&detail).ok_or_else(|| corrupt("detail"))?)
                        }
                        None => None,
                    },
                },
            }
        }
        ("cancelled", None) => Happening::Canceled,
        _ => return Err(corrupt("happening")),
    };
    Ok(AgentReport {
        op_id: OperationId::from_uuid(Uuid::try_parse(&op_id).map_err(|_| corrupt("op_id"))?),
        happening,
        at: EpochSeconds::from_seconds(u64::try_from(at).map_err(|_| corrupt("at"))?),
        warnings: warnings_of(row)?,
    })
}
