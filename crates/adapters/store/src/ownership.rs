//! The hub's registry of maintenance owners (technical design §7.3, I1;
//! tables `repository_owners`, `ownership_reports`, `repository_reporters`
//! and `hub_recovery_floors`): the `OwnershipRegistry` port on the store's
//! own file. A whole report, with the floors it proved, is decided in one
//! `BEGIN IMMEDIATE` transaction, so of claims that race, the first to
//! write is granted and the others see its lease. Times are kept in
//! milliseconds, and `now` is cut to a millisecond before anything is
//! decided, so a lease reads back as it was given.

use std::collections::BTreeSet;

use app::ports::{ClaimDecision, KeptRefusal, OwnershipRegistry, StoreError};
use async_trait::async_trait;
use domain::maintenance::{
    ClaimRefused, HubRecovery, Lease, LeaseEpoch, ProvenFloor, ReleaseRefused, RepositoryOwnership,
    RepositoryReports, StartWindow, held_epoch, report_counts,
};
use domain::{AgentId, RepositoryId, Timestamp, Uuid};
use sqlx::sqlite::SqliteRow;
use sqlx::{Connection, Row, SqliteConnection};

use crate::row::agent_id_text;
use crate::{SqliteStore, machine_gone, unavailable};

const FORGET_REPORT: &str = "DELETE FROM ownership_reports WHERE machine_id = ?1";

const TAKE_REPORT: &str =
    "INSERT INTO ownership_reports (machine_id, repo_id, reported_at) VALUES (?1, ?2, ?3)";

const OTHERS_REPORTS: &str =
    "SELECT reported_at FROM ownership_reports WHERE repo_id = ?1 AND machine_id <> ?2";

const USES: &str = "SELECT machine_id, repo_id FROM ownership_reports";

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
    ) -> Result<Vec<ClaimDecision>, StoreError> {
        let now = Timestamp::from_millisecond(now.as_millisecond()).unwrap_or(now);
        let agent_text = agent_id_text(agent);
        let _call = self.call().await;
        let mut conn = self.pool.acquire().await.map_err(unavailable)?;
        let mut tx = conn
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(unavailable)?;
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
        sqlx::query(FORGET_REPORT)
            .bind(&agent_text)
            .execute(&mut *tx)
            .await
            .map_err(unavailable)?;
        let mut decided = Vec::with_capacity(reports.entries().len());
        for entry in reports.entries() {
            let repo = entry.repository.as_str();
            let taken = sqlx::query(TAKE_REPORT)
                .bind(&agent_text)
                .bind(repo)
                .bind(now.as_millisecond())
                .execute(&mut *tx)
                .await;
            match taken {
                // Removed since the hub read it: the transaction rolls back
                // and nothing is decided.
                Err(error) if machine_gone(&error) => return Ok(Vec::new()),
                taken => taken.map_err(unavailable)?,
            };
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
                let mut after = before.clone();
                let outcome = after.claim_proving(
                    window,
                    agent,
                    entry.request,
                    entry.shared(others_report),
                    held_epoch(proven, &entry.repository),
                    now,
                );
                if after != before {
                    keep(&mut tx, &after).await?;
                }
                outcome
            };
            decided.push(ClaimDecision {
                repository: entry.repository.clone(),
                outcome,
            });
        }
        tx.commit().await.map_err(unavailable)?;
        Ok(decided)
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
        let mut after = before.clone();
        let decided = after.claim_by_hub(window, &reporters, hub, now);
        if after != before {
            keep(&mut tx, &after).await?;
        }
        tx.commit().await.map_err(unavailable)?;
        Ok(decided)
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
        todo!()
    }

    async fn refusals_told(&self, told: &[u64]) -> Result<(), StoreError> {
        todo!()
    }

    async fn reporters(&self, repository: &RepositoryId) -> Result<BTreeSet<AgentId>, StoreError> {
        let _call = self.call().await;
        let mut conn = self.pool.acquire().await.map_err(unavailable)?;
        reporters(&mut conn, repository).await
    }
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
