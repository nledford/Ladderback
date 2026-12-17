//! A paired machine's leases from its hub and its epoch floors, each with
//! the hub's proof of it when the machine keeps one (technical design
//! §7.3, I1; tables `machine_leases`, `machine_epoch_floors` and
//! `machine_maintenance_paused`): the `LeaseCache` port on the store's own file.
//! A save replaces both tables in one
//! transaction, and a save of the pauses replaces the pauses alone, so a load
//! never sees half of one. Leaving a hub empties them all and keeps the hold
//! after leaving (`machine_hold_after_leaving`) in one transaction, so the
//! machine never holds a lease of the hub it left without the hold
//! (decision 213). Ending the hold deletes it and keeps the person's
//! statement that the hub left is gone (`machine_old_hub_gone`) in one
//! transaction, so neither is ever kept without the other (#2078). Numbers
//! past `i64::MAX` are refused where they enter, on the wire, so each fits
//! its column.

use app::ports::{HoldEnded, LeaseCache, StoreError};
use async_trait::async_trait;
use domain::fleet::{Hostname, KEY_BYTES, PublicKey, SIGNATURE_BYTES, Signature};
use domain::maintenance::{
    EpochFloor, FloorProof, HeldLease, HeldLeases, HoldAfterLeaving, HoldEnding, KeptVerdict,
    LeaseEpoch, OldHubGone, Pause, Verdict,
};
use domain::{RepositoryId, Timestamp};
use sqlx::sqlite::SqliteRow;
use sqlx::{Connection, Row};

use crate::{SqliteStore, unavailable};

const LEASES: &str = "SELECT repo_id, epoch, ends_at FROM machine_leases";

const FLOORS: &str = "SELECT repo_id, recovery_number, generation, epoch, expires_at, signature \
     FROM machine_epoch_floors";

const PAUSES: &str = "SELECT repo_id, since, alerted FROM machine_maintenance_paused";

const KEEP_PAUSE: &str =
    "INSERT INTO machine_maintenance_paused (repo_id, since, alerted) VALUES (?1, ?2, ?3)";

const VERDICTS: &str = "SELECT repo_id, verdict, held_by, told, refused_at FROM machine_verdicts";

const KEEP_VERDICT: &str = "INSERT INTO machine_verdicts \
    (repo_id, verdict, held_by, told, refused_at) VALUES (?1, ?2, ?3, ?4, ?5)";

const HOLD: &str = "SELECT hub_key, left_at, until FROM machine_hold_after_leaving WHERE id = 1";

/// Keeps the hold `leave` worked out from the one kept, in its place.
const KEEP_HOLD: &str = "INSERT INTO machine_hold_after_leaving (id, hub_key, left_at, until) \
     VALUES (1, ?1, ?2, ?3) \
     ON CONFLICT (id) DO UPDATE SET hub_key = excluded.hub_key, left_at = excluded.left_at, \
     until = excluded.until";

/// Deletes the hold shown, only if it is the one kept and still runs at
/// `?4`: `IS` matches a hold naming no hub to one shown naming none.
const END_HOLD: &str = "DELETE FROM machine_hold_after_leaving \
     WHERE id = 1 AND hub_key IS ?1 AND left_at = ?2 AND until = ?3 AND until > ?4";

const OLD_HUB_GONE: &str =
    "SELECT hub_key, stated_at, hold_until FROM machine_old_hub_gone WHERE id = 1";

const KEEP_OLD_HUB_GONE: &str = "INSERT INTO machine_old_hub_gone \
     (id, hub_key, stated_at, hold_until) VALUES (1, ?1, ?2, ?3) \
     ON CONFLICT (id) DO UPDATE SET hub_key = excluded.hub_key, \
     stated_at = excluded.stated_at, hold_until = excluded.hold_until";

const KEEP_LEASE: &str = "INSERT INTO machine_leases (repo_id, epoch, ends_at) VALUES (?1, ?2, ?3)";

const KEEP_FLOOR: &str = "INSERT INTO machine_epoch_floors \
     (repo_id, recovery_number, generation, epoch, expires_at, signature) \
     VALUES (?1, ?2, ?3, ?4, ?5, ?6)";

#[async_trait]
impl LeaseCache for SqliteStore {
    async fn load(&self) -> Result<HeldLeases, StoreError> {
        let _call = self.call().await;
        let mut conn = self.pool.acquire().await.map_err(unavailable)?;
        let mut tx = conn.begin().await.map_err(unavailable)?;
        let leases = sqlx::query(LEASES)
            .fetch_all(&mut *tx)
            .await
            .map_err(unavailable)?
            .iter()
            .map(|row| {
                Ok((
                    repository_of(row)?,
                    HeldLease {
                        epoch: epoch_of(row)?,
                        ends_at: Timestamp::from_millisecond(
                            row.try_get("ends_at").map_err(unavailable)?,
                        )
                        .map_err(|_| corrupt("ends_at"))?,
                    },
                ))
            })
            .collect::<Result<Vec<_>, StoreError>>()?;
        let mut proofs = Vec::new();
        let floors = sqlx::query(FLOORS)
            .fetch_all(&mut *tx)
            .await
            .map_err(unavailable)?
            .iter()
            .map(|row| {
                let repository = repository_of(row)?;
                if let Some(proof) = proof_of(row)? {
                    proofs.push((repository.clone(), proof));
                }
                Ok((
                    repository,
                    EpochFloor {
                        recovery_number: u32::try_from(number_of(row, "recovery_number")?)
                            .map_err(|_| corrupt("recovery_number"))?,
                        generation: number_of(row, "generation")?,
                        epoch: epoch_of(row)?,
                    },
                ))
            })
            .collect::<Result<Vec<_>, StoreError>>()?;
        let pauses = sqlx::query(PAUSES)
            .fetch_all(&mut *tx)
            .await
            .map_err(unavailable)?
            .iter()
            .map(|row| {
                Ok((
                    repository_of(row)?,
                    Pause {
                        since: Timestamp::from_millisecond(
                            row.try_get("since").map_err(unavailable)?,
                        )
                        .map_err(|_| corrupt("since"))?,
                        alerted: row.try_get("alerted").map_err(unavailable)?,
                    },
                ))
            })
            .collect::<Result<Vec<_>, StoreError>>()?;
        let verdicts = sqlx::query(VERDICTS)
            .fetch_all(&mut *tx)
            .await
            .map_err(unavailable)?
            .iter()
            .map(|row| Ok((repository_of(row)?, verdict_of(row)?)))
            .collect::<Result<Vec<_>, StoreError>>()?;
        tx.commit().await.map_err(unavailable)?;
        Ok(HeldLeases::from_parts(leases, floors, proofs)
            .with_pauses(pauses)
            .with_verdicts(verdicts))
    }

    async fn save(&self, leases: &HeldLeases) -> Result<(), StoreError> {
        let _call = self.call().await;
        let mut conn = self.pool.acquire().await.map_err(unavailable)?;
        let mut tx = conn
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(unavailable)?;
        sqlx::query("DELETE FROM machine_leases")
            .execute(&mut *tx)
            .await
            .map_err(unavailable)?;
        sqlx::query("DELETE FROM machine_epoch_floors")
            .execute(&mut *tx)
            .await
            .map_err(unavailable)?;
        sqlx::query("DELETE FROM machine_verdicts")
            .execute(&mut *tx)
            .await
            .map_err(unavailable)?;
        for (repository, kept) in leases.verdicts() {
            let (verdict, held_by) = match &kept.verdict {
                Verdict::Refused { held_by } => ("refused", held_by.as_ref()),
                Verdict::Deferred => ("deferred", None),
            };
            sqlx::query(KEEP_VERDICT)
                .bind(repository.as_str())
                .bind(verdict)
                .bind(held_by.map(Hostname::as_str))
                .bind(kept.told)
                .bind(kept.refused_at.map(Timestamp::as_millisecond))
                .execute(&mut *tx)
                .await
                .map_err(unavailable)?;
        }
        for (repository, lease) in leases.leases() {
            sqlx::query(KEEP_LEASE)
                .bind(repository.as_str())
                .bind(column(lease.epoch.get())?)
                .bind(lease.ends_at.as_millisecond())
                .execute(&mut *tx)
                .await
                .map_err(unavailable)?;
        }
        for (repository, floor) in leases.floors() {
            let proof = leases.proof(repository);
            sqlx::query(KEEP_FLOOR)
                .bind(repository.as_str())
                .bind(i64::from(floor.recovery_number))
                .bind(column(floor.generation)?)
                .bind(column(floor.epoch.get())?)
                .bind(proof.map(|proof| proof.expires_at.as_millisecond()))
                .bind(proof.map(|proof| proof.signature.as_bytes().to_vec()))
                .execute(&mut *tx)
                .await
                .map_err(unavailable)?;
        }
        tx.commit().await.map_err(unavailable)
    }

    async fn save_pauses(&self, leases: &HeldLeases) -> Result<(), StoreError> {
        let _call = self.call().await;
        let mut conn = self.pool.acquire().await.map_err(unavailable)?;
        let mut tx = conn
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(unavailable)?;
        sqlx::query("DELETE FROM machine_maintenance_paused")
            .execute(&mut *tx)
            .await
            .map_err(unavailable)?;
        for (repository, pause) in leases.pauses() {
            sqlx::query(KEEP_PAUSE)
                .bind(repository.as_str())
                .bind(pause.since.as_millisecond())
                .bind(pause.alerted)
                .execute(&mut *tx)
                .await
                .map_err(unavailable)?;
        }
        tx.commit().await.map_err(unavailable)
    }

    async fn hold_after_leaving(&self) -> Result<Option<HoldAfterLeaving>, StoreError> {
        let _call = self.call().await;
        let mut conn = self.pool.acquire().await.map_err(unavailable)?;
        sqlx::query(HOLD)
            .fetch_optional(&mut *conn)
            .await
            .map_err(unavailable)?
            .as_ref()
            .map(hold_of)
            .transpose()
    }

    async fn leave(&self, hold: &HoldAfterLeaving) -> Result<HoldAfterLeaving, StoreError> {
        let _call = self.call().await;
        let mut conn = self.pool.acquire().await.map_err(unavailable)?;
        let mut tx = conn
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(unavailable)?;
        for table in [
            "DELETE FROM machine_leases",
            "DELETE FROM machine_epoch_floors",
            "DELETE FROM machine_verdicts",
            "DELETE FROM machine_maintenance_paused",
            // The statement was about the hub left before (#2078).
            "DELETE FROM machine_old_hub_gone",
        ] {
            sqlx::query(table)
                .execute(&mut *tx)
                .await
                .map_err(unavailable)?;
        }
        // Read under the write lock, so the hold kept is worked out from
        // the one there: a hold that still runs is never shortened, and
        // covers every hub left since (I1). One that can't be read whole
        // is replaced, naming no hub, so leaving is the way out of it,
        // over its times where they still read (#2078).
        let row = sqlx::query(HOLD)
            .fetch_optional(&mut *tx)
            .await
            .map_err(unavailable)?;
        let kept = match row.as_ref().map(hold_of).transpose() {
            Ok(earlier) => hold.after(earlier),
            Err(StoreError::Corrupt { .. }) => {
                hold.over_unreadable(row.as_ref().and_then(times_of))
            }
            Err(error) => return Err(error),
        };
        sqlx::query(KEEP_HOLD)
            .bind(kept.hub.map(|key| key.as_bytes().to_vec()))
            .bind(kept.left_at.as_millisecond())
            .bind(kept.until.as_millisecond())
            .execute(&mut *tx)
            .await
            .map_err(unavailable)?;
        tx.commit().await.map_err(unavailable)?;
        // On macOS the commit's sync can stop in the drive's cache, where
        // a power cut could lose the hold after the pin's removal reached
        // the disk: the drive is flushed before the caller forgets the pin
        // (decision 213).
        app::ports::DriveFlush::flush(self).await?;
        Ok(kept)
    }

    async fn old_hub_gone(&self) -> Result<Option<OldHubGone>, StoreError> {
        let _call = self.call().await;
        let mut conn = self.pool.acquire().await.map_err(unavailable)?;
        sqlx::query(OLD_HUB_GONE)
            .fetch_optional(&mut *conn)
            .await
            .map_err(unavailable)?
            .as_ref()
            .map(old_hub_gone_of)
            .transpose()
    }

    async fn end_hold(&self, ending: &HoldEnding, now: Timestamp) -> Result<HoldEnded, StoreError> {
        let _call = self.call().await;
        let mut conn = self.pool.acquire().await.map_err(unavailable)?;
        let mut tx = conn
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(unavailable)?;
        let ended = match ending {
            HoldEnding::Kept(hold) => {
                sqlx::query(END_HOLD)
                    .bind(hold.hub.map(|key| key.as_bytes().to_vec()))
                    .bind(hold.left_at.as_millisecond())
                    .bind(hold.until.as_millisecond())
                    .bind(now.as_millisecond())
                    .execute(&mut *tx)
                    .await
            }
            // A row that doesn't read can't be matched: the one kept goes.
            HoldEnding::Unreadable => {
                sqlx::query("DELETE FROM machine_hold_after_leaving")
                    .execute(&mut *tx)
                    .await
            }
        }
        .map_err(unavailable)?
        .rows_affected();
        if ended == 0 {
            return Ok(HoldEnded::NotKept);
        }
        let stated = OldHubGone::stated(ending, now);
        sqlx::query(KEEP_OLD_HUB_GONE)
            .bind(stated.hub.map(|key| key.as_bytes().to_vec()))
            .bind(stated.stated_at.as_millisecond())
            .bind(stated.hold_until.map(Timestamp::as_millisecond))
            .execute(&mut *tx)
            .await
            .map_err(unavailable)?;
        // A commit lost from the drive's cache brings the hold back, the
        // safe way, and never one without the other: no flush.
        tx.commit().await.map_err(unavailable)?;
        Ok(HoldEnded::Ended(stated))
    }

    async fn drop_old_hub_gone(&self, hub: &PublicKey) -> Result<(), StoreError> {
        let _call = self.call().await;
        let mut conn = self.pool.acquire().await.map_err(unavailable)?;
        // `=` never matches a statement naming no hub, which stays.
        sqlx::query("DELETE FROM machine_old_hub_gone WHERE hub_key = ?1")
            .bind(hub.as_bytes().to_vec())
            .execute(&mut *conn)
            .await
            .map_err(unavailable)
            .map(|_| ())
    }
}

/// A number as a column holds it. One past `i64::MAX` never reaches here:
/// the wire refuses it.
fn column(number: u64) -> Result<i64, StoreError> {
    i64::try_from(number).map_err(|_| StoreError::Corrupt {
        detail: "agent leases: a number past what the store keeps".to_owned(),
    })
}

fn repository_of(row: &SqliteRow) -> Result<RepositoryId, StoreError> {
    let text: String = row.try_get("repo_id").map_err(unavailable)?;
    RepositoryId::parse(&text).map_err(|_| corrupt("repo_id"))
}

fn number_of(row: &SqliteRow, name: &str) -> Result<u64, StoreError> {
    let number: i64 = row.try_get(name).map_err(unavailable)?;
    u64::try_from(number).map_err(|_| corrupt(name))
}

fn epoch_of(row: &SqliteRow) -> Result<LeaseEpoch, StoreError> {
    LeaseEpoch::new(number_of(row, "epoch")?).ok_or_else(|| corrupt("epoch"))
}

/// The proof a floor's row keeps: its expiry and its signature together,
/// or neither.
fn proof_of(row: &SqliteRow) -> Result<Option<FloorProof>, StoreError> {
    let expires_at: Option<i64> = row.try_get("expires_at").map_err(unavailable)?;
    let signature: Option<Vec<u8>> = row.try_get("signature").map_err(unavailable)?;
    match (expires_at, signature) {
        (None, None) => Ok(None),
        (Some(expires_at), Some(signature)) => {
            let bytes = <[u8; SIGNATURE_BYTES]>::try_from(signature.as_slice())
                .map_err(|_| corrupt("signature"))?;
            Ok(Some(FloorProof {
                expires_at: Timestamp::from_millisecond(expires_at)
                    .map_err(|_| corrupt("expires_at"))?,
                signature: Signature::from_bytes(bytes).map_err(|_| corrupt("signature"))?,
            }))
        }
        _ => Err(corrupt("signature")),
    }
}

fn verdict_of(row: &SqliteRow) -> Result<KeptVerdict, StoreError> {
    let kind: String = row.try_get("verdict").map_err(unavailable)?;
    let held_by: Option<String> = row.try_get("held_by").map_err(unavailable)?;
    let verdict = match kind.as_str() {
        "refused" => Verdict::Refused {
            held_by: held_by
                .map(|name| Hostname::parse(&name).map_err(|_| corrupt("held_by")))
                .transpose()?,
        },
        "deferred" => Verdict::Deferred,
        _ => return Err(corrupt("verdict")),
    };
    Ok(KeptVerdict {
        verdict,
        told: row.try_get("told").map_err(unavailable)?,
        refused_at: row
            .try_get::<Option<i64>, _>("refused_at")
            .map_err(unavailable)?
            .map(|at| Timestamp::from_millisecond(at).map_err(|_| corrupt("refused_at")))
            .transpose()?,
    })
}

fn hold_of(row: &SqliteRow) -> Result<HoldAfterLeaving, StoreError> {
    Ok(HoldAfterLeaving {
        left_at: time_of(row, "left_at")?,
        until: time_of(row, "until")?,
        hub: hub_of(row)?,
    })
}

/// When a hold whose row can't be read whole began and when it ends, if
/// both still read, naming no hub.
fn times_of(row: &SqliteRow) -> Option<HoldAfterLeaving> {
    Some(HoldAfterLeaving {
        left_at: time_of(row, "left_at").ok()?,
        until: time_of(row, "until").ok()?,
        hub: None,
    })
}

fn old_hub_gone_of(row: &SqliteRow) -> Result<OldHubGone, StoreError> {
    let hold_until: Option<i64> = row.try_get("hold_until").map_err(unavailable)?;
    Ok(OldHubGone {
        hub: hub_of(row)?,
        stated_at: time_of(row, "stated_at")?,
        hold_until: hold_until
            .map(|ms| Timestamp::from_millisecond(ms).map_err(|_| corrupt("hold_until")))
            .transpose()?,
    })
}

/// The hub a row names in `hub_key`, if any.
fn hub_of(row: &SqliteRow) -> Result<Option<PublicKey>, StoreError> {
    let hub: Option<Vec<u8>> = row.try_get("hub_key").map_err(unavailable)?;
    hub.map(|bytes| {
        <[u8; KEY_BYTES]>::try_from(bytes.as_slice())
            .ok()
            .and_then(|bytes| PublicKey::from_bytes(bytes).ok())
            .ok_or_else(|| corrupt("hub_key"))
    })
    .transpose()
}

/// The time in milliseconds in the column `name`: one past the last time
/// there is doesn't read.
fn time_of(row: &SqliteRow, name: &str) -> Result<Timestamp, StoreError> {
    row.try_get(name)
        .map_err(unavailable)
        .and_then(|ms| Timestamp::from_millisecond(ms).map_err(|_| corrupt(name)))
}

fn corrupt(name: &str) -> StoreError {
    StoreError::Corrupt {
        detail: format!("agent leases: column {name} doesn't read"),
    }
}
