//! The hub's registry (technical design §7.1, §9 `agents` and
//! `pairing_tokens`; decision 120, "Pairing" and "Pending approval"): the
//! `AgentRegistry` port on the store's own file.

use app::ports::{Added, AgentRegistry, IntakeTaken, KeptSummary, StoreError};
use async_trait::async_trait;
use domain::fleet::{
    AgentRecord, AgentStatus, ApprovalRefused, ApprovalSelection, BindingKind, Fingerprint,
    HostnameKey, IntakeApproval, IntakeApprovalView, IntakeApprovals, IntakeApprovalsView,
    IntakeEntry, IntakeRead, IntakeRequest, IntakeView, KEY_BYTES, Leaving, MachineCheck,
    MachineFingerprint, MachineVersion, MachineZone, PENDING_LIFE, PairRefusal, PairRequest,
    Pairing, PairingSummary, PairingView, ProofRefusal, ProofRequest, ProofView, Proved, PublicKey,
    RemovalRefused, SecondMachine, TokenId, TokenRecord, TokenUse, Tombstone, admits_unused_token,
    decide_approval, decide_intake, decide_intake_approval, decide_intake_approvals,
    decide_pairing, decide_proof, decide_removal, voids_tokens_for_new_key,
};
use domain::maintenance::HeardOldHubGone;
use domain::{AgentId, Timestamp};
use sqlx::sqlite::SqliteRow;
use sqlx::{Connection, SqliteConnection};

use crate::sql::hub as sql;
use crate::{SqliteStore, row, unavailable};

/// `at` cut to the millisecond, as the columns keep it, so a record
/// answered is the record read back.
fn to_the_millisecond(at: Timestamp) -> Timestamp {
    Timestamp::from_millisecond(at.as_millisecond()).unwrap_or(at)
}

/// A token's state as the `state` column keeps it, and the agent it was
/// spent on.
fn state_columns(state: TokenUse) -> (&'static str, Option<String>, Option<PublicKey>) {
    match state {
        TokenUse::Unused => ("unused", None, None),
        TokenUse::Used {
            agent_id,
            agent_key,
        } => ("used", Some(row::agent_id_text(agent_id)), Some(agent_key)),
        TokenUse::Revoked => ("revoked", None, None),
    }
}

/// An agent's status as the `status` and `status_at` columns keep it.
const fn status_columns(status: AgentStatus) -> (&'static str, Timestamp) {
    match status {
        AgentStatus::Pending { since } => ("pending", since),
        AgentStatus::Approved { at } => ("approved", at),
    }
}

async fn count(tx: &mut SqliteConnection, query: &'static str) -> Result<usize, StoreError> {
    let counted: i64 = sqlx::query_scalar(query)
        .fetch_one(&mut *tx)
        .await
        .map_err(unavailable)?;
    Ok(usize::try_from(counted).unwrap_or(usize::MAX))
}

async fn token(
    tx: &mut SqliteConnection,
    pairing_key: &PublicKey,
) -> Result<Option<TokenRecord>, StoreError> {
    let found = sqlx::query(sql::TOKEN)
        .bind(pairing_key.as_bytes().as_slice())
        .fetch_optional(&mut *tx)
        .await
        .map_err(unavailable)?;
    found.as_ref().map(row::pairing_token).transpose()
}

async fn agent(
    tx: &mut SqliteConnection,
    query: &'static str,
    by: String,
) -> Result<Option<AgentRecord>, StoreError> {
    let found = sqlx::query(query)
        .bind(by)
        .fetch_optional(&mut *tx)
        .await
        .map_err(unavailable)?;
    found.as_ref().map(row::agent).transpose()
}

/// Deletes the intake's entry under `agent_id` and `key`.
async fn drop_intake_entry(
    conn: &mut SqliteConnection,
    agent_id: AgentId,
    key: &PublicKey,
) -> Result<(), StoreError> {
    sqlx::query(sql::DROP_INTAKE_ENTRY)
        .bind(row::agent_id_text(agent_id))
        .bind(key.as_bytes().as_slice())
        .execute(conn)
        .await
        .map_err(unavailable)?;
    Ok(())
}

async fn tombstone(
    conn: &mut SqliteConnection,
    agent_id: AgentId,
) -> Result<Option<Tombstone>, StoreError> {
    let found = sqlx::query(sql::TOMBSTONE)
        .bind(row::agent_id_text(agent_id))
        .fetch_optional(&mut *conn)
        .await
        .map_err(unavailable)?;
    found.as_ref().map(row::tombstone).transpose()
}

async fn key_tombstone(
    conn: &mut SqliteConnection,
    key: &PublicKey,
) -> Result<Option<Tombstone>, StoreError> {
    let found = sqlx::query(sql::TOMBSTONE_BY_KEY)
        .bind(key.as_bytes().as_slice())
        .fetch_optional(&mut *conn)
        .await
        .map_err(unavailable)?;
    found.as_ref().map(row::tombstone).transpose()
}

async fn unused_tokens(
    conn: &mut SqliteConnection,
    now: Timestamp,
) -> Result<Vec<TokenRecord>, StoreError> {
    let rows = sqlx::query(sql::UNUSED_TOKENS)
        .bind(now.as_millisecond())
        .fetch_all(&mut *conn)
        .await
        .map_err(unavailable)?;
    rows.iter().map(row::pairing_token).collect()
}

/// Writes `agent` as a new row (`INSERT_AGENT`) or over the one kept under
/// its ID (`UPDATE_AGENT`).
async fn write_agent(
    tx: &mut SqliteConnection,
    agent: &AgentRecord,
    new: bool,
) -> Result<(), StoreError> {
    let (status, status_at) = status_columns(agent.status);
    let id = row::agent_id_text(agent.agent_id);
    let key = agent.key.as_bytes().as_slice();
    let hostname_key = HostnameKey::of(&agent.hostname);
    let query = if new {
        sqlx::query(sql::INSERT_AGENT).bind(id.as_str()).bind(key)
    } else {
        sqlx::query(sql::UPDATE_AGENT).bind(key)
    };
    let query = query
        .bind(agent.hostname.as_str())
        .bind(hostname_key.as_str())
        .bind(status)
        .bind(status_at.as_millisecond())
        .bind(row::counter_text(agent.counter))
        .bind(agent.last_seen.as_millisecond())
        .bind(agent.zone.as_ref().map(MachineZone::as_str))
        .bind(agent.version.as_ref().map(MachineVersion::as_str));
    let query = if new { query } else { query.bind(id.as_str()) };
    query.execute(&mut *tx).await.map_err(unavailable)?;
    Ok(())
}

/// The moment, in Unix milliseconds, at or before which an entry of the
/// intake began waiting if it lapsed at `now` ([`IntakeEntry::lapsed_at`]).
fn intake_cutoff(now: Timestamp) -> i64 {
    now.checked_sub(PENDING_LIFE)
        .map_or(i64::MIN, |cutoff| cutoff.as_millisecond())
}

/// Rows of `hub_intake` as read: the entries that decode, in order, and
/// how many don't, which are skipped rather than failed on, so a row this
/// build can't read never stops the intake (plan review 1).
fn intake_read(rows: &[SqliteRow]) -> IntakeRead {
    let mut read = IntakeRead::default();
    for found in rows {
        match row::intake_entry(found) {
            Ok(entry) => read.entries.push(entry),
            Err(_) => read.unreadable = read.unreadable.saturating_add(1),
        }
    }
    read
}

/// Keeps `entry` over any row under its agent ID and key.
async fn keep_intake(tx: &mut SqliteConnection, entry: &IntakeEntry) -> Result<(), StoreError> {
    sqlx::query(sql::KEEP_INTAKE)
        .bind(row::agent_id_text(entry.agent_id))
        .bind(entry.key.as_bytes().as_slice())
        .bind(entry.hostname.as_str())
        .bind(entry.hostname_key().as_str())
        .bind(i64::from(entry.kind.byte()))
        .bind(entry.from.to_string())
        .bind(row::counter_text(entry.counter))
        .bind(entry.entered_at.as_millisecond())
        .bind(entry.last_seen.as_millisecond())
        .bind(entry.machine.as_ref().map(MachineFingerprint::to_hex))
        .execute(&mut *tx)
        .await
        .map_err(unavailable)?;
    Ok(())
}

async fn spend(tx: &mut SqliteConnection, request: &PairRequest) -> Result<(), StoreError> {
    sqlx::query(sql::SPEND_TOKEN)
        .bind(row::agent_id_text(request.agent_id))
        .bind(request.agent_key.as_bytes().as_slice())
        .bind(request.pairing_key.as_bytes().as_slice())
        .execute(&mut *tx)
        .await
        .map_err(unavailable)?;
    Ok(())
}

/// The pairing summary the waiting entry for `agent_id` and `key` holds,
/// before the entry is dropped (#2218).
async fn intake_summary(
    conn: &mut SqliteConnection,
    agent_id: AgentId,
    key: &PublicKey,
) -> Result<Option<String>, StoreError> {
    let found: Option<Option<String>> = sqlx::query_scalar(sql::INTAKE_SUMMARY)
        .bind(row::agent_id_text(agent_id))
        .bind(key.as_bytes().as_slice())
        .fetch_optional(conn)
        .await
        .map_err(unavailable)?;
    Ok(found.flatten())
}

#[async_trait]
impl AgentRegistry for SqliteStore {
    /// One transaction, the write lock taken up front, so the count and the
    /// insert see the same tokens: of adds racing for the last place, one
    /// is kept.
    async fn add_token(
        &self,
        token: &TokenRecord,
        at_most: usize,
        now: Timestamp,
    ) -> Result<Added, StoreError> {
        let (state, agent_id, agent_key) = state_columns(token.state);
        let _call = self.call().await;
        let mut conn = self.pool.acquire().await.map_err(unavailable)?;
        let mut tx = conn
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(unavailable)?;
        let unused: i64 = sqlx::query_scalar(sql::COUNT_UNUSED_TOKENS)
            .bind(now.as_millisecond())
            .fetch_one(&mut *tx)
            .await
            .map_err(unavailable)?;
        if admits_unused_token(usize::try_from(unused).unwrap_or(usize::MAX), at_most).is_err() {
            tx.rollback().await.map_err(unavailable)?;
            return Ok(Added::Full);
        }
        sqlx::query(sql::INSERT_TOKEN)
            .bind(token.pairing_key.as_bytes().as_slice())
            .bind(token.hub_key.as_bytes().as_slice())
            .bind(i64::from(token.kind.byte()))
            .bind(token.made_at.as_millisecond())
            .bind(token.expires_at.as_millisecond())
            .bind(state)
            .bind(agent_id)
            .bind(agent_key.as_ref().map(|key| key.as_bytes().as_slice()))
            .execute(&mut *tx)
            .await
            .map_err(unavailable)?;
        tx.commit().await.map_err(unavailable)?;
        Ok(Added::Kept)
    }

    async fn unused_tokens(&self, now: Timestamp) -> Result<Vec<TokenRecord>, StoreError> {
        let _call = self.call().await;
        let mut conn = self.pool.acquire().await.map_err(unavailable)?;
        unused_tokens(&mut conn, now).await
    }

    /// One transaction, the write lock taken up front: a token ID is worked
    /// out from the pairing key, which SQL can't, so the unused tokens are
    /// read and the ones with `id` revoked in the same step.
    async fn revoke_token(&self, id: TokenId, now: Timestamp) -> Result<bool, StoreError> {
        let _call = self.call().await;
        let mut conn = self.pool.acquire().await.map_err(unavailable)?;
        let mut tx = conn
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(unavailable)?;
        let mut revoked = false;
        for token in unused_tokens(&mut tx, now).await? {
            if token.id() == id {
                sqlx::query(sql::REVOKE_TOKEN)
                    .bind(token.pairing_key.as_bytes().as_slice())
                    .execute(&mut *tx)
                    .await
                    .map_err(unavailable)?;
                revoked = true;
            }
        }
        tx.commit().await.map_err(unavailable)?;
        Ok(revoked)
    }

    /// One transaction, the write lock taken up front, so no pairing
    /// registers an agent between the count and the revoking.
    async fn void_tokens_for_new_key(&self) -> Result<bool, StoreError> {
        let _call = self.call().await;
        let mut conn = self.pool.acquire().await.map_err(unavailable)?;
        let mut tx = conn
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(unavailable)?;
        if !voids_tokens_for_new_key(count(&mut tx, sql::COUNT_AGENTS).await?) {
            tx.rollback().await.map_err(unavailable)?;
            return Ok(false);
        }
        sqlx::query(sql::REVOKE_UNUSED_TOKENS)
            .execute(&mut *tx)
            .await
            .map_err(unavailable)?;
        tx.commit().await.map_err(unavailable)?;
        Ok(true)
    }

    async fn tls_key(&self) -> Result<Option<Fingerprint>, StoreError> {
        let _call = self.call().await;
        let mut conn = self.pool.acquire().await.map_err(unavailable)?;
        let recorded: Option<Vec<u8>> = sqlx::query_scalar(sql::TLS_KEY)
            .fetch_optional(&mut *conn)
            .await
            .map_err(unavailable)?;
        recorded
            .map(|bytes| {
                <[u8; KEY_BYTES]>::try_from(bytes)
                    .map(Fingerprint::from_digest)
                    .map_err(|bytes| StoreError::Corrupt {
                        detail: format!(
                            "hub_tls_key.fingerprint holds {} bytes, not {KEY_BYTES}",
                            bytes.len()
                        ),
                    })
            })
            .transpose()
    }

    async fn record_tls_key(&self, fingerprint: Fingerprint) -> Result<(), StoreError> {
        let _call = self.call().await;
        let mut conn = self.pool.acquire().await.map_err(unavailable)?;
        sqlx::query(sql::RECORD_TLS_KEY)
            .bind(fingerprint.digest().as_slice())
            .execute(&mut *conn)
            .await
            .map_err(unavailable)?;
        Ok(())
    }

    /// One transaction, the write lock taken up front, so the records the
    /// decision reads are the ones its changes are written over: of two
    /// pairings on one token, the second sees the token spent.
    async fn pair(
        &self,
        request: &PairRequest,
        now: Timestamp,
    ) -> Result<Result<Pairing, PairRefusal>, StoreError> {
        let now = to_the_millisecond(now);
        let hostname_key = HostnameKey::of(&request.hostname);
        let _call = self.call().await;
        let mut conn = self.pool.acquire().await.map_err(unavailable)?;
        let mut tx = conn
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(unavailable)?;
        let token = token(&mut tx, &request.pairing_key).await?;
        let by_id = agent(&mut tx, sql::AGENT, row::agent_id_text(request.agent_id)).await?;
        let by_hostname = agent(
            &mut tx,
            sql::AGENT_BY_HOSTNAME,
            hostname_key.as_str().to_owned(),
        )
        .await?;
        let pending = count(&mut tx, sql::COUNT_PENDING_AGENTS).await?;
        let tombstone = tombstone(&mut tx, request.agent_id).await?;
        let key_tombstone = key_tombstone(&mut tx, &request.agent_key).await?;
        let view = PairingView {
            token: token.as_ref(),
            by_id: by_id.as_ref(),
            by_hostname: by_hostname.as_ref(),
            pending,
            tombstone: tombstone.as_ref(),
            key_tombstone: key_tombstone.as_ref(),
        };
        let decided = decide_pairing(&view, request, now);
        match &decided {
            Ok(Pairing::New(agent)) => {
                write_agent(&mut tx, agent, true).await?;
                spend(&mut tx, request).await?;
            }
            Ok(Pairing::Again(agent)) => {
                write_agent(&mut tx, agent, false).await?;
                spend(&mut tx, request).await?;
            }
            Ok(Pairing::Repeated(_)) | Err(_) => {
                tx.rollback().await.map_err(unavailable)?;
                return Ok(decided);
            }
        }
        // A machine waiting after a recovery under this ID, whatever its
        // key, waits no longer: the token paired it (decision 185). By ID
        // alone, so no row of the intake is read.
        sqlx::query(sql::DROP_INTAKE_OF)
            .bind(row::agent_id_text(request.agent_id))
            .execute(&mut *tx)
            .await
            .map_err(unavailable)?;
        tx.commit().await.map_err(unavailable)?;
        Ok(decided)
    }

    async fn agents(&self) -> Result<Vec<AgentRecord>, StoreError> {
        let _call = self.call().await;
        let rows = sqlx::query(sql::ALL_AGENTS)
            .fetch_all(&self.pool)
            .await
            .map_err(unavailable)?;
        rows.iter().map(row::agent).collect()
    }

    async fn agent(&self, agent_id: AgentId) -> Result<Option<AgentRecord>, StoreError> {
        let _call = self.call().await;
        let found = sqlx::query(sql::AGENT)
            .bind(row::agent_id_text(agent_id))
            .fetch_optional(&self.pool)
            .await
            .map_err(unavailable)?;
        found.as_ref().map(row::agent).transpose()
    }

    /// One transaction, the write lock taken up front, so the record the
    /// decision reads is the one its change is written over: of two proofs
    /// at once, the second sees the first's counter.
    async fn take_proof(
        &self,
        request: &ProofRequest,
        now: Timestamp,
    ) -> Result<Result<Proved, ProofRefusal>, StoreError> {
        let now = to_the_millisecond(now);
        let id = row::agent_id_text(request.agent_id);
        let _call = self.call().await;
        let mut conn = self.pool.acquire().await.map_err(unavailable)?;
        let mut tx = conn
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(unavailable)?;
        let record = agent(&mut tx, sql::AGENT, id.clone()).await?;
        let spent = sqlx::query(sql::SPENT_TOKENS)
            .bind(id.as_str())
            .bind(request.agent_key.as_bytes().as_slice())
            .fetch_all(&mut *tx)
            .await
            .map_err(unavailable)?;
        let mut kinds = spent
            .iter()
            .map(|found| row::pairing_token(found).map(|token| token.kind))
            .collect::<Result<Vec<BindingKind>, StoreError>>()?;
        // A machine approved from the intake spent no token: the kind it
        // came on is kept beside the tokens' (decision 185).
        let binding = sqlx::query(sql::MACHINE_BINDING)
            .bind(id.as_str())
            .fetch_optional(&mut *tx)
            .await
            .map_err(unavailable)?;
        kinds.extend(binding.as_ref().map(row::machine_binding).transpose()?);
        let view = ProofView {
            record: record.as_ref(),
            kinds: &kinds,
        };
        let decided = decide_proof(&view, request, now);
        match &decided {
            Ok(proved) => {
                write_agent(&mut tx, &proved.agent, false).await?;
                tx.commit().await.map_err(unavailable)?;
            }
            Err(_) => tx.rollback().await.map_err(unavailable)?,
        }
        Ok(decided)
    }

    async fn record_zone(
        &self,
        agent_id: AgentId,
        zone: Option<&MachineZone>,
    ) -> Result<(), StoreError> {
        let _call = self.call().await;
        let mut conn = self.pool.acquire().await.map_err(unavailable)?;
        sqlx::query(sql::RECORD_ZONE)
            .bind(zone.map(MachineZone::as_str))
            .bind(row::agent_id_text(agent_id))
            .execute(&mut *conn)
            .await
            .map_err(unavailable)?;
        Ok(())
    }

    async fn record_version(
        &self,
        agent_id: AgentId,
        version: Option<&MachineVersion>,
    ) -> Result<(), StoreError> {
        let _call = self.call().await;
        let mut conn = self.pool.acquire().await.map_err(unavailable)?;
        sqlx::query(sql::RECORD_VERSION)
            .bind(version.map(MachineVersion::as_str))
            .bind(row::agent_id_text(agent_id))
            .execute(&mut *conn)
            .await
            .map_err(unavailable)?;
        Ok(())
    }

    async fn record_summary(
        &self,
        agent_id: AgentId,
        summary: Option<&PairingSummary>,
    ) -> Result<bool, StoreError> {
        let encoded = summary.map(crate::pairing_summary::encode).transpose()?;
        let _call = self.call().await;
        let mut conn = self.pool.acquire().await.map_err(unavailable)?;
        let done = sqlx::query(sql::RECORD_SUMMARY)
            .bind(encoded)
            .bind(row::agent_id_text(agent_id))
            .execute(&mut *conn)
            .await
            .map_err(unavailable)?;
        Ok(done.rows_affected() > 0)
    }

    async fn record_intake_summary(
        &self,
        agent_id: AgentId,
        key: &PublicKey,
        summary: Option<&PairingSummary>,
    ) -> Result<bool, StoreError> {
        let encoded = summary.map(crate::pairing_summary::encode).transpose()?;
        let _call = self.call().await;
        let mut conn = self.pool.acquire().await.map_err(unavailable)?;
        let done = sqlx::query(sql::RECORD_INTAKE_SUMMARY)
            .bind(encoded)
            .bind(row::agent_id_text(agent_id))
            .bind(key.as_bytes().as_slice())
            .execute(&mut *conn)
            .await
            .map_err(unavailable)?;
        Ok(done.rows_affected() > 0)
    }

    async fn summary(
        &self,
        agent_id: AgentId,
        key: &PublicKey,
    ) -> Result<Option<KeptSummary>, StoreError> {
        let _call = self.call().await;
        let row = sqlx::query(sql::SUMMARY)
            .bind(row::agent_id_text(agent_id))
            .bind(key.as_bytes().as_slice())
            .fetch_optional(&self.pool)
            .await
            .map_err(unavailable)?;
        Ok(row.as_ref().map(row::pairing_summary))
    }

    async fn summaries(&self) -> Result<Vec<(AgentId, PublicKey, KeptSummary)>, StoreError> {
        let _call = self.call().await;
        let rows = sqlx::query(sql::SUMMARIES)
            .fetch_all(&self.pool)
            .await
            .map_err(unavailable)?;
        Ok(rows.iter().filter_map(row::pairing_summary_of).collect())
    }

    async fn record_seen(&self, agent_id: AgentId, now: Timestamp) -> Result<(), StoreError> {
        let _call = self.call().await;
        let mut conn = self.pool.acquire().await.map_err(unavailable)?;
        sqlx::query(sql::RECORD_SEEN)
            .bind(now.as_millisecond())
            .bind(row::agent_id_text(agent_id))
            .execute(&mut *conn)
            .await
            .map_err(unavailable)?;
        Ok(())
    }

    /// One transaction, the write lock taken up front, so of two machines'
    /// first `Hello`s at once the second sees the first's fingerprint.
    async fn check_machine(
        &self,
        agent_id: AgentId,
        presented: Option<&MachineFingerprint>,
        now: Timestamp,
    ) -> Result<Option<MachineCheck>, StoreError> {
        let _call = self.call().await;
        let mut conn = self.pool.acquire().await.map_err(unavailable)?;
        let mut tx = conn
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(unavailable)?;
        let id = row::agent_id_text(agent_id);
        let found = sqlx::query(sql::AGENT_MACHINE)
            .bind(id.as_str())
            .fetch_optional(&mut *tx)
            .await
            .map_err(unavailable)?;
        let Some(found) = found else {
            tx.rollback().await.map_err(unavailable)?;
            return Ok(None);
        };
        let held = row::held_machine(&found)?;
        let check = MachineCheck::of(held.as_ref(), presented);
        let write = match (check, presented) {
            (MachineCheck::Claimed, Some(presented)) => {
                Some(sqlx::query(sql::CLAIM_MACHINE).bind(presented.to_hex()))
            }
            (MachineCheck::Second, _) => Some(
                sqlx::query(sql::REFUSE_SECOND_MACHINE)
                    .bind(to_the_millisecond(now).as_millisecond()),
            ),
            _ => None,
        };
        if let Some(write) = write {
            write
                .bind(id.as_str())
                .execute(&mut *tx)
                .await
                .map_err(unavailable)?;
        }
        tx.commit().await.map_err(unavailable)?;
        Ok(Some(check))
    }

    async fn second_machines(&self) -> Result<Vec<SecondMachine>, StoreError> {
        let _call = self.call().await;
        let mut conn = self.pool.acquire().await.map_err(unavailable)?;
        let rows = sqlx::query(sql::SECOND_MACHINES)
            .fetch_all(&mut *conn)
            .await
            .map_err(unavailable)?;
        rows.iter().map(row::second_machine).collect()
    }

    async fn record_old_hub_gone(&self, heard: &HeardOldHubGone) -> Result<bool, StoreError> {
        let _call = self.call().await;
        let mut conn = self.pool.acquire().await.map_err(unavailable)?;
        let said = &heard.statement;
        let done = sqlx::query(sql::RECORD_OLD_HUB_GONE)
            .bind(row::agent_id_text(heard.agent_id))
            .bind(said.hub.as_ref().map(|key| key.as_bytes().to_vec()))
            .bind(to_the_millisecond(said.stated_at).as_millisecond())
            .bind(
                said.hold_until
                    .map(|until| to_the_millisecond(until).as_millisecond()),
            )
            .bind(to_the_millisecond(heard.shown_until).as_millisecond())
            .execute(&mut *conn)
            .await
            .map_err(unavailable)?;
        Ok(done.rows_affected() > 0)
    }

    async fn old_hubs_gone(&self) -> Result<Vec<HeardOldHubGone>, StoreError> {
        let _call = self.call().await;
        let mut conn = self.pool.acquire().await.map_err(unavailable)?;
        let rows = sqlx::query(sql::OLD_HUBS_GONE)
            .fetch_all(&mut *conn)
            .await
            .map_err(unavailable)?;
        rows.iter().map(row::old_hub_gone).collect()
    }

    async fn forget_machine(&self, agent_id: AgentId) -> Result<bool, StoreError> {
        let _call = self.call().await;
        let mut conn = self.pool.acquire().await.map_err(unavailable)?;
        let done = sqlx::query(sql::FORGET_MACHINE)
            .bind(row::agent_id_text(agent_id))
            .execute(&mut *conn)
            .await
            .map_err(unavailable)?;
        Ok(done.rows_affected() > 0)
    }

    /// One transaction, the write lock taken up front, so the record the
    /// decision reads is the one its change is written over: of two
    /// approvals at once, the second sees the agent approved.
    async fn approve(
        &self,
        agent_id: AgentId,
        agent_key: PublicKey,
        now: Timestamp,
    ) -> Result<Result<AgentRecord, ApprovalRefused>, StoreError> {
        let now = to_the_millisecond(now);
        let _call = self.call().await;
        let mut conn = self.pool.acquire().await.map_err(unavailable)?;
        let mut tx = conn
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(unavailable)?;
        let record = agent(&mut tx, sql::AGENT, row::agent_id_text(agent_id)).await?;
        let decided = decide_approval(record.as_ref(), &agent_key, now);
        match &decided {
            Ok(agent) => {
                write_agent(&mut tx, agent, false).await?;
                tx.commit().await.map_err(unavailable)?;
            }
            Err(_) => tx.rollback().await.map_err(unavailable)?,
        }
        Ok(decided)
    }

    /// One transaction, the write lock taken up front, so the record the
    /// decision reads is the one it removes: of two removals at once, the
    /// second finds no agent. The agent's row and its tombstone change
    /// together or not at all.
    async fn remove(
        &self,
        agent_id: AgentId,
        agent_key: PublicKey,
        leaving: Leaving,
        now: Timestamp,
    ) -> Result<Result<Tombstone, RemovalRefused>, StoreError> {
        let now = to_the_millisecond(now);
        let _call = self.call().await;
        let mut conn = self.pool.acquire().await.map_err(unavailable)?;
        let mut tx = conn
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(unavailable)?;
        let id = row::agent_id_text(agent_id);
        let record = agent(&mut tx, sql::AGENT, id.clone()).await?;
        let decided = decide_removal(record.as_ref(), &agent_key, leaving, now);
        match &decided {
            Ok(removed) => {
                sqlx::query(sql::DELETE_AGENT)
                    .bind(id.as_str())
                    .execute(&mut *tx)
                    .await
                    .map_err(unavailable)?;
                sqlx::query(sql::KEEP_TOMBSTONE)
                    .bind(id.as_str())
                    .bind(removed.key.as_bytes().as_slice())
                    .bind(removed.hostname.as_str())
                    .bind(removed.removed_at.as_millisecond())
                    .execute(&mut *tx)
                    .await
                    .map_err(unavailable)?;
                tx.commit().await.map_err(unavailable)?;
            }
            Err(_) => tx.rollback().await.map_err(unavailable)?,
        }
        Ok(decided)
    }

    async fn tombstone(&self, agent_id: AgentId) -> Result<Option<Tombstone>, StoreError> {
        let _call = self.call().await;
        let mut conn = self.pool.acquire().await.map_err(unavailable)?;
        tombstone(&mut conn, agent_id).await
    }

    /// One transaction, the write lock taken up front, so an approval at
    /// the same moment either lands first, and the agent is no longer
    /// pending, or finds the agent dropped.
    async fn drop_lapsed(&self, now: Timestamp) -> Result<Vec<AgentRecord>, StoreError> {
        let Ok(cutoff) = now.checked_sub(PENDING_LIFE) else {
            return Ok(Vec::new());
        };
        let _call = self.call().await;
        let mut conn = self.pool.acquire().await.map_err(unavailable)?;
        let mut tx = conn
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(unavailable)?;
        let rows = sqlx::query(sql::LAPSED_AGENTS)
            .bind(cutoff.as_millisecond())
            .fetch_all(&mut *tx)
            .await
            .map_err(unavailable)?;
        let lapsed = rows.iter().map(row::agent).collect::<Result<Vec<_>, _>>()?;
        for agent in &lapsed {
            sqlx::query(sql::DELETE_AGENT)
                .bind(row::agent_id_text(agent.agent_id))
                .execute(&mut *tx)
                .await
                .map_err(unavailable)?;
        }
        tx.commit().await.map_err(unavailable)?;
        Ok(lapsed)
    }

    async fn used(&self) -> Result<bool, StoreError> {
        let _call = self.call().await;
        let used: bool = sqlx::query_scalar(sql::REGISTRY_USED)
            .fetch_one(&self.pool)
            .await
            .map_err(unavailable)?;
        Ok(used)
    }

    /// One transaction, the write lock taken up front, so the lapse, the
    /// reads of the registry and its tombstones, the count and the keeping
    /// are one step: the rows read as lapsed are the rows dropped, of takes
    /// racing for the last place one is kept, and a pairing, approval or
    /// removal committed since the machine's proof is seen. A refusal keeps
    /// the lapse alone.
    async fn take_intake(
        &self,
        request: &IntakeRequest,
        now: Timestamp,
    ) -> Result<IntakeTaken, StoreError> {
        let now = to_the_millisecond(now);
        let cutoff = intake_cutoff(now);
        let _call = self.call().await;
        let mut conn = self.pool.acquire().await.map_err(unavailable)?;
        let mut tx = conn
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(unavailable)?;
        let lapsed = sqlx::query(sql::LAPSED_INTAKE)
            .bind(cutoff)
            .fetch_all(&mut *tx)
            .await
            .map_err(unavailable)?;
        sqlx::query(sql::DROP_LAPSED_INTAKE)
            .bind(cutoff)
            .execute(&mut *tx)
            .await
            .map_err(unavailable)?;
        let registered: bool = sqlx::query_scalar(sql::AGENT_REGISTERED)
            .bind(row::agent_id_text(request.agent_id))
            .fetch_one(&mut *tx)
            .await
            .map_err(unavailable)?;
        let tombstone = tombstone(&mut tx, request.agent_id).await?;
        let key_tombstone = key_tombstone(&mut tx, &request.key).await?;
        let rows = sqlx::query(sql::INTAKE_SINCE)
            .bind(cutoff)
            .fetch_all(&mut *tx)
            .await
            .map_err(unavailable)?;
        let read = intake_read(&rows);
        let held_under: bool = sqlx::query_scalar(sql::INTAKE_HELD_UNDER)
            .bind(row::agent_id_text(request.agent_id))
            .bind(request.key.as_bytes().as_slice())
            .bind(cutoff)
            .fetch_one(&mut *tx)
            .await
            .map_err(unavailable)?;
        // A row under the request's ID and key that isn't among those read
        // is one it couldn't read.
        let unreadable_own = held_under
            && !read
                .entries
                .iter()
                .any(|entry| entry.agent_id == request.agent_id && entry.key == request.key);
        let view = IntakeView {
            entries: &read.entries,
            unreadable: read.unreadable,
            unreadable_own,
            registered,
            tombstone: tombstone.as_ref(),
            key_tombstone: key_tombstone.as_ref(),
        };
        let decided = decide_intake(&view, request, now);
        if let Ok(intake) = &decided {
            keep_intake(&mut tx, intake.entry()).await?;
        }
        tx.commit().await.map_err(unavailable)?;
        Ok(IntakeTaken {
            lapsed: intake_read(&lapsed),
            decided,
        })
    }

    async fn intake(&self, now: Timestamp) -> Result<IntakeRead, StoreError> {
        let _call = self.call().await;
        let rows = sqlx::query(sql::INTAKE_SINCE)
            .bind(intake_cutoff(now))
            .fetch_all(&self.pool)
            .await
            .map_err(unavailable)?;
        Ok(intake_read(&rows))
    }

    async fn approve_intake(
        &self,
        agent_id: AgentId,
        key: PublicKey,
        now: Timestamp,
    ) -> Result<IntakeApproval, StoreError> {
        let now = to_the_millisecond(now);
        let id = row::agent_id_text(agent_id);
        let _call = self.call().await;
        let mut conn = self.pool.acquire().await.map_err(unavailable)?;
        let mut tx = conn
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(unavailable)?;
        let rows = sqlx::query(sql::INTAKE_SINCE)
            .bind(intake_cutoff(now))
            .fetch_all(&mut *tx)
            .await
            .map_err(unavailable)?;
        let read = intake_read(&rows);
        // The agents the decision weighs: the one under the ID, and the one
        // holding the waiting machine's hostname.
        let name = read
            .entries
            .iter()
            .find(|entry| entry.agent_id == agent_id && entry.key == key)
            .map(IntakeEntry::hostname_key);
        let mut agents = Vec::new();
        agents.extend(agent(&mut tx, sql::AGENT, id.clone()).await?);
        if let Some(name) = name {
            agents.extend(agent(&mut tx, sql::AGENT_BY_HOSTNAME, name.as_str().to_owned()).await?);
        }
        let tombstone = tombstone(&mut tx, agent_id).await?;
        let key_tombstone = key_tombstone(&mut tx, &key).await?;
        let view = IntakeApprovalView {
            entries: &read.entries,
            agents: &agents,
            tombstone: tombstone.as_ref(),
            key_tombstone: key_tombstone.as_ref(),
        };
        let decided = decide_intake_approval(&view, agent_id, &key, now);
        let approved = decided.approved.as_ref().ok();
        let summary = if approved.is_some() {
            intake_summary(&mut tx, agent_id, &key).await?
        } else {
            None
        };
        let gone = approved
            .map(|approved| (approved.record.agent_id, approved.record.key))
            .into_iter()
            .chain(
                decided
                    .dropped
                    .iter()
                    .map(|entry| (entry.agent_id, entry.key)),
            );
        for (agent_id, key) in gone {
            drop_intake_entry(&mut tx, agent_id, &key).await?;
        }
        if let Some(approved) = approved {
            write_agent(&mut tx, &approved.record, true).await?;
            if let Some(summary) = summary {
                sqlx::query(sql::RECORD_SUMMARY)
                    .bind(summary)
                    .bind(id.as_str())
                    .execute(&mut *tx)
                    .await
                    .map_err(unavailable)?;
            }
            sqlx::query(sql::KEEP_MACHINE_BINDING)
                .bind(id.as_str())
                .bind(i64::from(approved.kind.byte()))
                .execute(&mut *tx)
                .await
                .map_err(unavailable)?;
            // The computer the entry held, taken in the same step, so a
            // copy refused while it waited is refused once it is approved.
            if let Some(machine) = &approved.machine {
                sqlx::query(sql::CLAIM_MACHINE)
                    .bind(machine.to_hex())
                    .bind(id.as_str())
                    .execute(&mut *tx)
                    .await
                    .map_err(unavailable)?;
            }
        }
        tx.commit().await.map_err(unavailable)?;
        Ok(decided)
    }

    async fn approve_intake_list(
        &self,
        chosen: &ApprovalSelection,
        now: Timestamp,
    ) -> Result<IntakeApprovals, StoreError> {
        let now = to_the_millisecond(now);
        let _call = self.call().await;
        let mut conn = self.pool.acquire().await.map_err(unavailable)?;
        let mut tx = conn
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(unavailable)?;
        let rows = sqlx::query(sql::INTAKE_SINCE)
            .bind(intake_cutoff(now))
            .fetch_all(&mut *tx)
            .await
            .map_err(unavailable)?;
        let read = intake_read(&rows);
        // What the decision weighs of each machine chosen: the agent under
        // its ID, the one holding its waiting entry's hostname, and the
        // tombstones under its ID and of its key.
        let mut agents = Vec::new();
        let mut tombstoned_ids = Vec::new();
        let mut tombstoned_keys = Vec::new();
        for &(agent_id, key) in chosen.iter() {
            agents.extend(agent(&mut tx, sql::AGENT, row::agent_id_text(agent_id)).await?);
            let name = read
                .entries
                .iter()
                .find(|entry| entry.agent_id == agent_id && entry.key == key)
                .map(IntakeEntry::hostname_key);
            if let Some(name) = name {
                agents.extend(
                    agent(&mut tx, sql::AGENT_BY_HOSTNAME, name.as_str().to_owned()).await?,
                );
            }
            if tombstone(&mut tx, agent_id).await?.is_some() {
                tombstoned_ids.push(agent_id);
            }
            if key_tombstone(&mut tx, &key).await?.is_some() {
                tombstoned_keys.push(key);
            }
        }
        let view = IntakeApprovalsView {
            entries: &read.entries,
            agents: &agents,
            tombstoned_ids: &tombstoned_ids,
            tombstoned_keys: &tombstoned_keys,
        };
        let decided = decide_intake_approvals(&view, chosen, now);
        match &decided {
            IntakeApprovals::Applied { approved, dropped } => {
                for approved in approved {
                    let record = &approved.record;
                    let id = row::agent_id_text(record.agent_id);
                    let summary = intake_summary(&mut tx, record.agent_id, &record.key).await?;
                    drop_intake_entry(&mut tx, record.agent_id, &record.key).await?;
                    write_agent(&mut tx, record, true).await?;
                    if let Some(summary) = summary {
                        sqlx::query(sql::RECORD_SUMMARY)
                            .bind(summary)
                            .bind(id.as_str())
                            .execute(&mut *tx)
                            .await
                            .map_err(unavailable)?;
                    }
                    sqlx::query(sql::KEEP_MACHINE_BINDING)
                        .bind(id.as_str())
                        .bind(i64::from(approved.kind.byte()))
                        .execute(&mut *tx)
                        .await
                        .map_err(unavailable)?;
                    // The computer the entry held, taken in the same step,
                    // as a single approval takes it.
                    if let Some(machine) = &approved.machine {
                        sqlx::query(sql::CLAIM_MACHINE)
                            .bind(machine.to_hex())
                            .bind(id.as_str())
                            .execute(&mut *tx)
                            .await
                            .map_err(unavailable)?;
                    }
                }
                for dropped in dropped {
                    drop_intake_entry(&mut tx, dropped.entry.agent_id, &dropped.entry.key).await?;
                }
            }
            IntakeApprovals::Refused { unapprovable, .. } => {
                for entry in unapprovable {
                    drop_intake_entry(&mut tx, entry.agent_id, &entry.key).await?;
                }
            }
        }
        tx.commit().await.map_err(unavailable)?;
        Ok(decided)
    }

    /// One transaction, so an entry that can't be read is left as it was:
    /// the rejection fails rather than deleting what it can't answer.
    async fn reject_intake(
        &self,
        agent_id: AgentId,
        key: PublicKey,
        now: Timestamp,
    ) -> Result<Option<IntakeEntry>, StoreError> {
        let _call = self.call().await;
        let mut conn = self.pool.acquire().await.map_err(unavailable)?;
        let mut tx = conn
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(unavailable)?;
        let found = sqlx::query(sql::REJECT_INTAKE)
            .bind(row::agent_id_text(agent_id))
            .bind(key.as_bytes().as_slice())
            .bind(intake_cutoff(now))
            .fetch_optional(&mut *tx)
            .await
            .map_err(unavailable)?;
        let rejected = found.as_ref().map(row::intake_entry).transpose()?;
        tx.commit().await.map_err(unavailable)?;
        Ok(rejected)
    }
}
