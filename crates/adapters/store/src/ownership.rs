//! The hub's registry of maintenance owners (technical design §7.3, I1;
//! tables `repository_owners`, `ownership_reports`, `repository_reporters`,
//! `hub_recovery_floors` and `hub_holds_after_leaving`): the
//! `OwnershipRegistry` port on the store's
//! own file. A whole report, with the floors it proved, is decided in one
//! `BEGIN IMMEDIATE` transaction, so of claims that race, the first to
//! write is granted and the others see its lease. Times are kept in
//! milliseconds, and `now` is cut to a millisecond before anything is
//! decided, so a lease reads back as it was given.

use std::collections::{BTreeMap, BTreeSet};

use app::ports::{
    ClaimDecision, KeptRefusal, OwnershipRegistry, ReportKept, ReportReceipt, StoreError,
};
use async_trait::async_trait;
use domain::maintenance::{
    ClaimRefused, Heard, HeardHoldAfterLeaving, HubRecovery, Lease, LeaseEpoch, Others,
    ProvenFloor, RefusedFor, ReleaseRefused, RepositoryOwnership, RepositoryReports, StartWindow,
    held_epoch, held_over, latest_among, report_counts,
};
use domain::{AgentId, RepositoryId, Timestamp, Uuid};
use sqlx::sqlite::SqliteRow;
use sqlx::{Connection, Row, SqliteConnection};

use crate::row::agent_id_text;
use crate::{SqliteStore, unavailable};

const MACHINE_KNOWN: &str = "SELECT 1 FROM machines WHERE id = ?1";

const FORGET_REPORT: &str = "DELETE FROM ownership_reports WHERE machine_id = ?1";

const TAKE_REPORT: &str =
    "INSERT INTO ownership_reports (machine_id, repo_id, reported_at) VALUES (?1, ?2, ?3)";

const OTHERS_REPORTS: &str =
    "SELECT reported_at FROM ownership_reports WHERE repo_id = ?1 AND machine_id <> ?2";

const USES: &str = "SELECT machine_id, repo_id FROM ownership_reports";

const REFUSALS_BEFORE: &str = "SELECT repo_id, refused, held_by, told, refusal \
     FROM ownership_reports WHERE machine_id = ?1 AND refused IS NOT NULL";

const KEEP_REFUSAL: &str = "UPDATE ownership_reports \
     SET refused = ?3, held_by = ?4, told = ?5, refusal = ?6 \
     WHERE machine_id = ?1 AND repo_id = ?2";

const NEXT_REFUSAL: &str =
    "UPDATE ownership_refusal_numbers SET last = last + 1 WHERE id = 1 RETURNING last";

const REFUSALS: &str = "SELECT machine_id, repo_id, refused, held_by, told, refusal \
     FROM ownership_reports WHERE refused IS NOT NULL ORDER BY machine_id, repo_id";

const REFUSAL_TOLD: &str = "UPDATE ownership_reports SET told = 1 WHERE refusal = ?1";

const KEEP_REPORTER: &str =
    "INSERT OR IGNORE INTO repository_reporters (repo_id, machine_id) VALUES (?1, ?2)";

const REPORTERS: &str = "SELECT machine_id FROM repository_reporters WHERE repo_id = ?1";

const OWNER: &str = "SELECT last_epoch, holder, epoch, expires_at \
     FROM repository_owners WHERE repo_id = ?1";

const KEEP_OWNER: &str = "INSERT INTO repository_owners \
     (repo_id, last_epoch, holder, epoch, expires_at) VALUES (?1, ?2, ?3, ?4, ?5) \
     ON CONFLICT (repo_id) DO UPDATE SET last_epoch = excluded.last_epoch, \
     holder = excluded.holder, epoch = excluded.epoch, expires_at = excluded.expires_at";

const RECOVERY: &str = "SELECT repo_id, holder, epoch, expires_at, held FROM hub_recovery_floors";

const KEEP_FLOOR: &str = "INSERT INTO hub_recovery_floors \
     (repo_id, holder, epoch, expires_at, held) VALUES (?1, ?2, ?3, ?4, ?5) \
     ON CONFLICT (repo_id) DO UPDATE SET holder = excluded.holder, epoch = excluded.epoch, \
     expires_at = excluded.expires_at, held = excluded.held";

const HOLD_AFTER_LEAVING: &str = "SELECT until FROM hub_holds_after_leaving WHERE machine_id = ?1";

/// A new hold, or one replacing an end that ran out or can't be read: the
/// hub awaits the machine's next report.
const KEEP_NEW_HOLD: &str = "INSERT INTO hub_holds_after_leaving (machine_id, until, reported) \
     VALUES (?1, ?2, 0) \
     ON CONFLICT (machine_id) DO UPDATE SET until = excluded.until, reported = 0";

const EXTEND_HOLD: &str = "UPDATE hub_holds_after_leaving SET until = ?2 WHERE machine_id = ?1";

const END_HOLD: &str = "DELETE FROM hub_holds_after_leaving WHERE machine_id = ?1";

const HOLD_REPORTED: &str = "UPDATE hub_holds_after_leaving SET reported = 1 WHERE machine_id = ?1";

/// Every hold kept, with whether its machine is approved now: a removed
/// machine has no row in `machines`, so it isn't (D8, D11). Which still
/// run is decided once each end is read, so an end that doesn't read
/// fails rather than being taken as past (D12).
const HOLDS_AFTER_LEAVING: &str = "SELECT h.machine_id, h.until, h.reported, \
     m.status IS 'approved' AS approved \
     FROM hub_holds_after_leaving h LEFT JOIN machines m ON m.id = h.machine_id";

#[async_trait]
impl OwnershipRegistry for SqliteStore {
    async fn report(
        &self,
        agent: AgentId,
        reports: &RepositoryReports,
        proven: &[ProvenFloor],
        now: Timestamp,
        window: &StartWindow,
        elsewhere: bool,
    ) -> Result<ReportKept, StoreError> {
        let now = Timestamp::from_millisecond(now.as_millisecond()).unwrap_or(now);
        let agent_text = agent_id_text(agent);
        let _call = self.call().await;
        let mut conn = self.pool.acquire().await.map_err(unavailable)?;
        let mut tx = conn
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(unavailable)?;
        // Removed since the hub read it: nothing is kept, its floors
        // included, whatever the report names (#1710). The write lock
        // `BEGIN IMMEDIATE` took keeps a removal out until the commit.
        let known = sqlx::query(MACHINE_KNOWN)
            .bind(&agent_text)
            .fetch_optional(&mut *tx)
            .await
            .map_err(unavailable)?;
        if known.is_none() {
            return Ok(ReportKept::MachineGone);
        }
        // The agent's report ends the hub's wait for it, its hold after
        // leaving's, whatever it names (#2078, D11).
        sqlx::query(HOLD_REPORTED)
            .bind(&agent_text)
            .execute(&mut *tx)
            .await
            .map_err(unavailable)?;
        // The holds after leaving are read in the report's transaction, as
        // each repository's reporters are below, so a held machine's
        // `Hello` or report can't land between the reads (#2078).
        let holds = holds_after_leaving(&mut tx, now).await?;
        let mut recovery = recovery(&mut tx).await?;
        // Elsewhere, every repository is decided as in recovery mode, and
        // no floor is kept for it (decision 137).
        let heard = if elsewhere { &[][..] } else { proven };
        for floor in heard {
            let ownership = owner(&mut tx, &floor.repository).await?;
            if recovery.hear(&ownership, floor) {
                keep_floor(&mut tx, floor).await?;
            }
        }
        // A claim refused again keeps its refusal's number and whether it
        // was told, and one the hub put off keeps its refusal as it was
        // (decision 210).
        let before = refusals_before(&mut tx, &agent_text).await?;
        sqlx::query(FORGET_REPORT)
            .bind(&agent_text)
            .execute(&mut *tx)
            .await
            .map_err(unavailable)?;
        let mut decided = Vec::with_capacity(reports.entries().len());
        for entry in reports.entries() {
            let repo = entry.repository.as_str();
            sqlx::query(TAKE_REPORT)
                .bind(&agent_text)
                .bind(repo)
                .bind(now.as_millisecond())
                .execute(&mut *tx)
                .await
                .map_err(unavailable)?;
            sqlx::query(KEEP_REPORTER)
                .bind(repo)
                .bind(&agent_text)
                .execute(&mut *tx)
                .await
                .map_err(unavailable)?;
            let others = sqlx::query(OTHERS_REPORTS)
                .bind(repo)
                .bind(&agent_text)
                .fetch_all(&mut *tx)
                .await
                .map_err(unavailable)?;
            let mut others_report = false;
            for row in &others {
                others_report |= report_counts(time_of(row, "reported_at")?, now);
            }
            let outcome = if elsewhere || recovery.is_on() {
                recovery.decide(entry.request)
            } else {
                let before = owner(&mut tx, &entry.repository).await?;
                let reporters = reporters(&mut tx, &entry.repository).await?;
                let mut after = before.clone();
                let outcome = after.claim_proving(
                    window,
                    agent,
                    entry.request,
                    Others {
                        shared: entry.shared(others_report),
                        held: held_over(&holds, &reporters, agent, now),
                    },
                    held_epoch(proven, &entry.repository),
                    now,
                );
                if after != before {
                    keep(&mut tx, &after).await?;
                }
                outcome
            };
            let kept = match (outcome.refused_for(), before.get(repo)) {
                (Some(refused), Some(was)) => Some(Stored::of(refused, was.told, was.refusal)),
                (Some(refused), None) => {
                    Some(Stored::of(refused, false, next_refusal(&mut tx).await?))
                }
                (None, Some(was)) if outcome.put_off_by_the_hub() => Some(was.clone()),
                (None, _) => None,
            };
            if let Some(kept) = kept {
                keep_refusal(&mut tx, &agent_text, repo, &kept).await?;
            }
            decided.push(ClaimDecision {
                repository: entry.repository.clone(),
                outcome,
            });
        }
        tx.commit().await.map_err(unavailable)?;
        Ok(ReportKept::Stored(ReportReceipt::committed(), decided))
    }

    async fn claim_own(
        &self,
        hub: AgentId,
        repository: &RepositoryId,
        now: Timestamp,
        window: &StartWindow,
        elsewhere: bool,
    ) -> Result<Result<Lease, ClaimRefused>, StoreError> {
        let now = Timestamp::from_millisecond(now.as_millisecond()).unwrap_or(now);
        let _call = self.call().await;
        let mut conn = self.pool.acquire().await.map_err(unavailable)?;
        let mut tx = conn
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(unavailable)?;
        // In recovery mode, or elsewhere, a machine may hold a lease the
        // registry can't see, so the hub claims nothing (decision 137).
        if elsewhere || recovery(&mut tx).await?.is_on() {
            return Ok(Err(ClaimRefused::Recovering));
        }
        let before = owner(&mut tx, repository).await?;
        let reporters = reporters(&mut tx, repository).await?;
        let holds = holds_after_leaving(&mut tx, now).await?;
        let held = latest_among(&holds, &reporters, hub, now);
        let mut after = before.clone();
        let decided = after.claim_by_hub(window, &reporters, held, hub, now);
        if after != before {
            keep(&mut tx, &after).await?;
        }
        tx.commit().await.map_err(unavailable)?;
        Ok(decided)
    }

    async fn hear_hold_after_leaving(
        &self,
        agent: AgentId,
        until: Timestamp,
        now: Timestamp,
    ) -> Result<Heard, StoreError> {
        let now = Timestamp::from_millisecond(now.as_millisecond()).unwrap_or(now);
        let until = until.as_millisecond();
        let agent_text = agent_id_text(agent);
        let _call = self.call().await;
        let mut conn = self.pool.acquire().await.map_err(unavailable)?;
        let mut tx = conn
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(unavailable)?;
        let kept = sqlx::query(HOLD_AFTER_LEAVING)
            .bind(&agent_text)
            .fetch_optional(&mut *tx)
            .await
            .map_err(unavailable)?;
        // An end that can't be read is replaced, as one that ran out is,
        // rather than kept for good (D12).
        let running = kept
            .and_then(|row| time_of(&row, "until").ok())
            .filter(|end| now < *end);
        let heard = match running {
            Some(end) if until > end.as_millisecond() => Heard::Extended,
            Some(_) => Heard::Unchanged,
            None => Heard::New,
        };
        let write = match heard {
            Heard::New => KEEP_NEW_HOLD,
            Heard::Extended => EXTEND_HOLD,
            Heard::Unchanged => return Ok(heard),
        };
        sqlx::query(write)
            .bind(&agent_text)
            .bind(until)
            .execute(&mut *tx)
            .await
            .map_err(unavailable)?;
        tx.commit().await.map_err(unavailable)?;
        Ok(heard)
    }

    async fn end_hold_after_leaving(&self, agent: AgentId) -> Result<bool, StoreError> {
        let _call = self.call().await;
        let mut conn = self.pool.acquire().await.map_err(unavailable)?;
        let ended = sqlx::query(END_HOLD)
            .bind(agent_id_text(agent))
            .execute(&mut *conn)
            .await
            .map_err(unavailable)?;
        Ok(ended.rows_affected() > 0)
    }

    async fn holds_after_leaving(
        &self,
        now: Timestamp,
    ) -> Result<Vec<HeardHoldAfterLeaving>, StoreError> {
        let now = Timestamp::from_millisecond(now.as_millisecond()).unwrap_or(now);
        let _call = self.call().await;
        let mut conn = self.pool.acquire().await.map_err(unavailable)?;
        holds_after_leaving(&mut conn, now).await
    }

    async fn hold_after_leaving_over(
        &self,
        hub: AgentId,
        repository: &RepositoryId,
        now: Timestamp,
    ) -> Result<Option<HeardHoldAfterLeaving>, StoreError> {
        let now = Timestamp::from_millisecond(now.as_millisecond()).unwrap_or(now);
        let _call = self.call().await;
        let mut conn = self.pool.acquire().await.map_err(unavailable)?;
        // One transaction, so both reads see the same committed state: a
        // held machine's `Hello` and its report can't land between them.
        let mut tx = conn.begin().await.map_err(unavailable)?;
        let reporters = reporters(&mut tx, repository).await?;
        let holds = holds_after_leaving(&mut tx, now).await?;
        tx.commit().await.map_err(unavailable)?;
        Ok(latest_among(&holds, &reporters, hub, now))
    }

    async fn recovery(&self) -> Result<HubRecovery, StoreError> {
        let _call = self.call().await;
        let mut conn = self.pool.acquire().await.map_err(unavailable)?;
        recovery(&mut conn).await
    }

    async fn end_recovery(&self) -> Result<bool, StoreError> {
        let _call = self.call().await;
        let mut conn = self.pool.acquire().await.map_err(unavailable)?;
        let mut tx = conn
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(unavailable)?;
        let recovery = recovery(&mut tx).await?;
        for floor in recovery.floors() {
            let before = owner(&mut tx, &floor.repository).await?;
            let mut after = before.clone();
            after.recover(floor);
            if after != before {
                keep(&mut tx, &after).await?;
            }
        }
        sqlx::query("DELETE FROM hub_recovery_floors")
            .execute(&mut *tx)
            .await
            .map_err(unavailable)?;
        tx.commit().await.map_err(unavailable)?;
        Ok(recovery.is_on())
    }

    async fn reported_uses(&self) -> Result<Vec<(AgentId, RepositoryId)>, StoreError> {
        let _call = self.call().await;
        let mut conn = self.pool.acquire().await.map_err(unavailable)?;
        let rows = sqlx::query(USES)
            .fetch_all(&mut *conn)
            .await
            .map_err(unavailable)?;
        rows.iter()
            .map(|row| {
                let agent: String = row.try_get("machine_id").map_err(unavailable)?;
                let repository: String = row.try_get("repo_id").map_err(unavailable)?;
                Ok((
                    Uuid::try_parse(&agent)
                        .map(AgentId::from_uuid)
                        .map_err(|_| corrupt("machine_id"))?,
                    RepositoryId::parse(&repository).map_err(|_| corrupt("repo_id"))?,
                ))
            })
            .collect()
    }

    async fn release(
        &self,
        agent: AgentId,
        repository: &RepositoryId,
        epoch: LeaseEpoch,
    ) -> Result<Result<(), ReleaseRefused>, StoreError> {
        let _call = self.call().await;
        let mut conn = self.pool.acquire().await.map_err(unavailable)?;
        let mut tx = conn
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(unavailable)?;
        let mut ownership = owner(&mut tx, repository).await?;
        let released = ownership.release(agent, epoch);
        if released.is_ok() {
            keep(&mut tx, &ownership).await?;
        }
        tx.commit().await.map_err(unavailable)?;
        Ok(released)
    }

    async fn ownership(
        &self,
        repository: &RepositoryId,
    ) -> Result<RepositoryOwnership, StoreError> {
        let _call = self.call().await;
        let mut conn = self.pool.acquire().await.map_err(unavailable)?;
        owner(&mut conn, repository).await
    }

    async fn refusals(&self) -> Result<Vec<KeptRefusal>, StoreError> {
        let _call = self.call().await;
        let mut conn = self.pool.acquire().await.map_err(unavailable)?;
        let rows = sqlx::query(REFUSALS)
            .fetch_all(&mut *conn)
            .await
            .map_err(unavailable)?;
        rows.iter().map(kept_refusal).collect()
    }

    async fn refusals_told(&self, told: &[u64]) -> Result<(), StoreError> {
        let _call = self.call().await;
        let mut conn = self.pool.acquire().await.map_err(unavailable)?;
        let mut tx = conn
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(unavailable)?;
        for number in told {
            // A number past what a column holds was never given.
            let Ok(number) = i64::try_from(*number) else {
                continue;
            };
            sqlx::query(REFUSAL_TOLD)
                .bind(number)
                .execute(&mut *tx)
                .await
                .map_err(unavailable)?;
        }
        tx.commit().await.map_err(unavailable)
    }

    async fn reporters(&self, repository: &RepositoryId) -> Result<BTreeSet<AgentId>, StoreError> {
        let _call = self.call().await;
        let mut conn = self.pool.acquire().await.map_err(unavailable)?;
        reporters(&mut conn, repository).await
    }
}

/// A refusal as its row keeps it.
#[derive(Clone, Debug)]
struct Stored {
    refused: &'static str,
    held_by: Option<String>,
    told: bool,
    refusal: i64,
}

impl Stored {
    /// A refusal for `refused`, told or not, numbered `refusal`.
    fn of(refused: RefusedFor, told: bool, refusal: i64) -> Self {
        let (refused, held_by) = match refused {
            RefusedFor::HeldBy(holder) => ("held", Some(agent_id_text(holder))),
            RefusedFor::Shared => ("shared", None),
        };
        Self {
            refused,
            held_by,
            told,
            refusal,
        }
    }
}

/// The refusals `agent`'s last report kept, by repository.
async fn refusals_before(
    conn: &mut SqliteConnection,
    agent: &str,
) -> Result<BTreeMap<String, Stored>, StoreError> {
    let rows = sqlx::query(REFUSALS_BEFORE)
        .bind(agent)
        .fetch_all(conn)
        .await
        .map_err(unavailable)?;
    rows.iter()
        .map(|row| {
            let refused: String = row.try_get("refused").map_err(unavailable)?;
            Ok((
                row.try_get("repo_id").map_err(unavailable)?,
                Stored {
                    refused: match refused.as_str() {
                        "held" => "held",
                        "shared" => "shared",
                        _ => return Err(corrupt("refused")),
                    },
                    held_by: row.try_get("held_by").map_err(unavailable)?,
                    told: row.try_get("told").map_err(unavailable)?,
                    refusal: row.try_get("refusal").map_err(unavailable)?,
                },
            ))
        })
        .collect()
}

/// The number the next refusal entered is given.
async fn next_refusal(conn: &mut SqliteConnection) -> Result<i64, StoreError> {
    sqlx::query_scalar(NEXT_REFUSAL)
        .fetch_one(conn)
        .await
        .map_err(unavailable)
}

/// Keeps `kept` as the refusal of `agent`'s claim of `repo` with the report
/// just taken.
async fn keep_refusal(
    conn: &mut SqliteConnection,
    agent: &str,
    repo: &str,
    kept: &Stored,
) -> Result<(), StoreError> {
    sqlx::query(KEEP_REFUSAL)
        .bind(agent)
        .bind(repo)
        .bind(kept.refused)
        .bind(kept.held_by.as_deref())
        .bind(kept.told)
        .bind(kept.refusal)
        .execute(conn)
        .await
        .map_err(unavailable)?;
    Ok(())
}

/// A refusal as kept.
fn kept_refusal(row: &SqliteRow) -> Result<KeptRefusal, StoreError> {
    let machine: String = row.try_get("machine_id").map_err(unavailable)?;
    let repository: String = row.try_get("repo_id").map_err(unavailable)?;
    let refused: String = row.try_get("refused").map_err(unavailable)?;
    let held_by: Option<String> = row.try_get("held_by").map_err(unavailable)?;
    let refusal: i64 = row.try_get("refusal").map_err(unavailable)?;
    let refused_for = match (refused.as_str(), held_by) {
        ("held", Some(holder)) => RefusedFor::HeldBy(
            Uuid::try_parse(&holder)
                .map(AgentId::from_uuid)
                .map_err(|_| corrupt("held_by"))?,
        ),
        ("shared", None) => RefusedFor::Shared,
        _ => return Err(corrupt("refused")),
    };
    Ok(KeptRefusal {
        machine: Uuid::try_parse(&machine)
            .map(AgentId::from_uuid)
            .map_err(|_| corrupt("machine_id"))?,
        repository: RepositoryId::parse(&repository).map_err(|_| corrupt("repo_id"))?,
        refused_for,
        told: row.try_get("told").map_err(unavailable)?,
        number: u64::try_from(refusal).map_err(|_| corrupt("refusal"))?,
    })
}

/// Every machine whose reports ever named `repository` or held a lease on
/// it, a removed one included.
async fn reporters(
    conn: &mut SqliteConnection,
    repository: &RepositoryId,
) -> Result<BTreeSet<AgentId>, StoreError> {
    let rows = sqlx::query(REPORTERS)
        .bind(repository.as_str())
        .fetch_all(conn)
        .await
        .map_err(unavailable)?;
    rows.iter()
        .map(|row| {
            let agent: String = row.try_get("machine_id").map_err(unavailable)?;
            Uuid::try_parse(&agent)
                .map(AgentId::from_uuid)
                .map_err(|_| corrupt("machine_id"))
        })
        .collect()
}

/// Every hold after leaving that runs at `now`, each awaited while its
/// machine is approved and hasn't reported since it began. A row that
/// doesn't read is a fault, so a claim decided on it fails closed (I1):
/// every row is read before those ended are left out.
async fn holds_after_leaving(
    conn: &mut SqliteConnection,
    now: Timestamp,
) -> Result<Vec<HeardHoldAfterLeaving>, StoreError> {
    let rows = sqlx::query(HOLDS_AFTER_LEAVING)
        .fetch_all(conn)
        .await
        .map_err(unavailable)?;
    let mut running = Vec::new();
    for row in &rows {
        let agent: String = row.try_get("machine_id").map_err(unavailable)?;
        let reported: bool = row.try_get("reported").map_err(unavailable)?;
        let approved: bool = row.try_get("approved").map_err(unavailable)?;
        let hold = HeardHoldAfterLeaving {
            agent_id: Uuid::try_parse(&agent)
                .map(AgentId::from_uuid)
                .map_err(|_| corrupt("machine_id"))?,
            until: time_of(row, "until")?,
            awaited: !reported && approved,
        };
        if now < hold.until {
            running.push(hold);
        }
    }
    Ok(running)
}

/// The ownership kept of `repository`, or a new one when none is.
async fn owner(
    conn: &mut SqliteConnection,
    repository: &RepositoryId,
) -> Result<RepositoryOwnership, StoreError> {
    let Some(row) = sqlx::query(OWNER)
        .bind(repository.as_str())
        .fetch_optional(conn)
        .await
        .map_err(unavailable)?
    else {
        return Ok(RepositoryOwnership::new(repository.clone()));
    };
    let holder: Option<String> = row.try_get("holder").map_err(unavailable)?;
    let lease = match holder {
        None => None,
        Some(holder) => Some(Lease {
            holder: Uuid::try_parse(&holder)
                .map(AgentId::from_uuid)
                .map_err(|_| corrupt("holder"))?,
            epoch: epoch_of(&row, "epoch")?,
            expires_at: time_of(&row, "expires_at")?,
        }),
    };
    Ok(RepositoryOwnership {
        repository: repository.clone(),
        last_epoch: Some(epoch_of(&row, "last_epoch")?),
        lease,
    })
}

/// Writes `ownership` over the one kept of its repository. One with no
/// epoch given was never granted anything, so it has nothing to keep.
async fn keep(
    conn: &mut SqliteConnection,
    ownership: &RepositoryOwnership,
) -> Result<(), StoreError> {
    let Some(last_epoch) = ownership.last_epoch else {
        return Ok(());
    };
    let lease = ownership.lease;
    sqlx::query(KEEP_OWNER)
        .bind(ownership.repository.as_str())
        .bind(epoch_column(last_epoch)?)
        .bind(lease.map(|lease| agent_id_text(lease.holder)))
        .bind(lease.map(|lease| epoch_column(lease.epoch)).transpose()?)
        .bind(lease.map(|lease| lease.expires_at.as_millisecond()))
        .execute(conn)
        .await
        .map_err(unavailable)?;
    Ok(())
}

/// An epoch as the store keeps it. One past what a column holds is never
/// given: only a tampered database could come that near the last.
fn epoch_column(epoch: LeaseEpoch) -> Result<i64, StoreError> {
    i64::try_from(epoch.get()).map_err(|_| StoreError::Corrupt {
        detail: "repository owners: an epoch past what the store keeps".to_owned(),
    })
}

fn epoch_of(row: &SqliteRow, column: &str) -> Result<LeaseEpoch, StoreError> {
    let epoch: i64 = row.try_get(column).map_err(unavailable)?;
    u64::try_from(epoch)
        .ok()
        .and_then(LeaseEpoch::new)
        .ok_or_else(|| corrupt(column))
}

fn time_of(row: &SqliteRow, column: &str) -> Result<Timestamp, StoreError> {
    let millis: i64 = row.try_get(column).map_err(unavailable)?;
    Timestamp::from_millisecond(millis).map_err(|_| corrupt(column))
}

fn corrupt(column: &str) -> StoreError {
    StoreError::Corrupt {
        detail: format!("repository owners: column {column} doesn't read"),
    }
}

/// The floors that hold the hub in recovery mode, as kept.
async fn recovery(conn: &mut SqliteConnection) -> Result<HubRecovery, StoreError> {
    let rows = sqlx::query(RECOVERY)
        .fetch_all(conn)
        .await
        .map_err(unavailable)?;
    let floors = rows
        .iter()
        .map(|row| {
            let repository: String = row.try_get("repo_id").map_err(unavailable)?;
            let holder: String = row.try_get("holder").map_err(unavailable)?;
            Ok(ProvenFloor {
                repository: RepositoryId::parse(&repository).map_err(|_| corrupt("repo_id"))?,
                holder: Uuid::try_parse(&holder)
                    .map(AgentId::from_uuid)
                    .map_err(|_| corrupt("holder"))?,
                epoch: epoch_of(row, "epoch")?,
                expires_at: time_of(row, "expires_at")?,
                held: row.try_get("held").map_err(unavailable)?,
                outranked: false,
            })
        })
        .collect::<Result<Vec<_>, StoreError>>()?;
    Ok(HubRecovery::from_floors(floors))
}

/// Writes `floor` over the one kept of its repository.
async fn keep_floor(conn: &mut SqliteConnection, floor: &ProvenFloor) -> Result<(), StoreError> {
    sqlx::query(KEEP_FLOOR)
        .bind(floor.repository.as_str())
        .bind(agent_id_text(floor.holder))
        .bind(epoch_column(floor.epoch)?)
        .bind(floor.expires_at.as_millisecond())
        .bind(floor.held)
        .execute(conn)
        .await
        .map_err(unavailable)?;
    Ok(())
}
