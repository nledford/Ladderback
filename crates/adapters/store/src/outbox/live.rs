//! The hub's latest plans and progress of each agent (technical design
//! §7.2, tables `sync_plans`, `sync_plan_snapshots` and `sync_progress`),
//! and the repositories' scheduled runs skipped in a row its plans tell
//! (decision 184, point 6; `sync_skipped_maintenance`), and the
//! repositories' conditions they relay (decision 231, #2235;
//! `sync_repository_conditions`): each kept in place of the one before;
//! nothing of a machine removed meanwhile.

use app::ports::StoreError;
use domain::execution::skipped::SkipReason;
use domain::fleet::{
    EpochSeconds, LastRun, LastRunOutcome, OverdueAt, PlansReport, ReportedPlan, ReportedProgress,
    ReportedSkips, RepositoryAttention, RepositoryCondition, WireName,
};
use domain::planning::ScheduledMaintenance;
use domain::{AgentId, OperationId, PlanId, RepositoryAlias, RepositoryId, Uuid};
use sqlx::sqlite::{SqliteConnection, SqliteRow};
use sqlx::{Connection, Row};

use super::corrupt;
use crate::row::agent_id_text;
use crate::{SqliteStore, machine_gone, unavailable};

const FORGET_PLANS: &str = "DELETE FROM sync_plans WHERE machine_id = ?";
const KEEP_PLAN: &str = "INSERT INTO sync_plans \
     (machine_id, place, plan_id, last_at, last_outcome, last_success_at, next_run, \
     overdue_at, never_overdue) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)";
const KEEP_SNAPSHOT: &str = "INSERT INTO sync_plan_snapshots \
     (machine_id, left_out, conditions_total) VALUES (?, ?, ?) \
     ON CONFLICT (machine_id) DO UPDATE SET left_out = excluded.left_out, \
     conditions_total = excluded.conditions_total";
const SNAPSHOT: &str =
    "SELECT left_out, conditions_total FROM sync_plan_snapshots WHERE machine_id = ?";
const FORGET_CONDITIONS: &str = "DELETE FROM sync_repository_conditions WHERE machine_id = ?";
const KEEP_CONDITION: &str = "INSERT INTO sync_repository_conditions \
     (machine_id, place, alias, repo_uuid, condition, clears_here) VALUES (?, ?, ?, ?, ?, ?)";
const CONDITIONS: &str = "SELECT alias, repo_uuid, condition, clears_here \
     FROM sync_repository_conditions WHERE machine_id = ? ORDER BY place";
const PLANS: &str = "SELECT plan_id, last_at, last_outcome, last_success_at, next_run, \
     overdue_at, never_overdue FROM sync_plans WHERE machine_id = ? ORDER BY place";
const FORGET_SKIPS: &str = "DELETE FROM sync_skipped_maintenance WHERE machine_id = ?";
const KEEP_SKIPS: &str = "INSERT INTO sync_skipped_maintenance \
     (machine_id, place, alias, kind, reason, skipped_at) VALUES (?, ?, ?, ?, ?, ?)";
const SKIPS: &str = "SELECT alias, kind, reason, skipped_at \
     FROM sync_skipped_maintenance WHERE machine_id = ? ORDER BY place";
const KEEP_PROGRESS: &str = "INSERT INTO sync_progress \
     (machine_id, op_id, step, unit, current, total, at) VALUES (?, ?, ?, ?, ?, ?, ?) \
     ON CONFLICT (machine_id) DO UPDATE SET op_id = excluded.op_id, step = excluded.step, \
     unit = excluded.unit, current = excluded.current, total = excluded.total, at = excluded.at";
const PROGRESS: &str =
    "SELECT op_id, step, unit, current, total, at FROM sync_progress WHERE machine_id = ?";

/// One transaction, so a reader finds the snapshot before or after, whole.
pub(super) async fn keep_plans(
    store: &SqliteStore,
    agent: AgentId,
    plans: &PlansReport,
) -> Result<(), StoreError> {
    let agent = agent_id_text(agent);
    let _call = store.call().await;
    let mut conn = store.pool.acquire().await.map_err(unavailable)?;
    kept(replace_plans(&mut conn, &agent, plans).await)
}

async fn replace_plans(
    conn: &mut SqliteConnection,
    agent: &str,
    plans: &PlansReport,
) -> Result<(), sqlx::Error> {
    let mut tx = conn.begin_with("BEGIN IMMEDIATE").await?;
    sqlx::query(FORGET_PLANS)
        .bind(agent)
        .execute(&mut *tx)
        .await?;
    for (place, plan) in (0_i64..).zip(plans.plans()) {
        sqlx::query(KEEP_PLAN)
            .bind(agent)
            .bind(place)
            .bind(plan.plan.as_str())
            .bind(plan.last.map(|last| number(last.at.seconds())))
            .bind(plan.last.map(|last| last.outcome.wire_name()))
            .bind(plan.last_success.map(|at| number(at.seconds())))
            .bind(plan.next_run.map(|next| number(next.seconds())))
            .bind(match plan.overdue {
                Some(OverdueAt::At(at)) => Some(number(at.seconds())),
                _ => None,
            })
            .bind(plan.overdue == Some(OverdueAt::Never))
            .execute(&mut *tx)
            .await?;
    }
    sqlx::query(FORGET_SKIPS)
        .bind(agent)
        .execute(&mut *tx)
        .await?;
    for (place, skips) in (0_i64..).zip(plans.skipped()) {
        sqlx::query(KEEP_SKIPS)
            .bind(agent)
            .bind(place)
            .bind(skips.repository.as_str())
            .bind(skips.kind.as_str())
            .bind(skips.reason.code())
            .bind(number(skips.skipped_at.seconds()))
            .execute(&mut *tx)
            .await?;
    }
    sqlx::query(FORGET_CONDITIONS)
        .bind(agent)
        .execute(&mut *tx)
        .await?;
    for (place, attention) in (0_i64..).zip(plans.conditions()) {
        sqlx::query(KEEP_CONDITION)
            .bind(agent)
            .bind(place)
            .bind(attention.repository.as_str())
            .bind(attention.id.as_ref().map(RepositoryId::as_str))
            .bind(attention.condition.wire_name())
            .bind(attention.clears_here)
            .execute(&mut *tx)
            .await?;
    }
    sqlx::query(KEEP_SNAPSHOT)
        .bind(agent)
        .bind(number(plans.left_out()))
        .bind(number(plans.conditions_total()))
        .execute(&mut *tx)
        .await?;
    tx.commit().await
}

/// A write of a machine's current state, or none of a machine removed
/// while it was on its way ([`machine_gone`]).
fn kept(written: Result<(), sqlx::Error>) -> Result<(), StoreError> {
    match written {
        Err(error) if machine_gone(&error) => Ok(()),
        written => written.map_err(unavailable),
    }
}

pub(super) async fn plans(
    store: &SqliteStore,
    agent: AgentId,
) -> Result<Option<PlansReport>, StoreError> {
    let agent = agent_id_text(agent);
    let _call = store.call().await;
    // One read transaction: the snapshot's counts, its plans, its skips
    // and its conditions are one snapshot, so a report kept in between
    // can't be seen half done.
    let mut tx = store.pool.begin().await.map_err(unavailable)?;
    let Some(snapshot) = sqlx::query(SNAPSHOT)
        .bind(&agent)
        .fetch_optional(&mut *tx)
        .await
        .map_err(unavailable)?
    else {
        tx.commit().await.map_err(unavailable)?;
        return Ok(None);
    };
    let rows = sqlx::query(PLANS)
        .bind(&agent)
        .fetch_all(&mut *tx)
        .await
        .map_err(unavailable)?;
    let skips = sqlx::query(SKIPS)
        .bind(&agent)
        .fetch_all(&mut *tx)
        .await
        .map_err(unavailable)?;
    let conditions = sqlx::query(CONDITIONS)
        .bind(&agent)
        .fetch_all(&mut *tx)
        .await
        .map_err(unavailable)?;
    tx.commit().await.map_err(unavailable)?;
    let left_out = held(&snapshot, "left_out")?;
    let conditions_total = held(&snapshot, "conditions_total")?;
    let plans = rows.iter().map(plan_of).collect::<Result<Vec<_>, _>>()?;
    let skipped = skips.iter().map(skips_of).collect::<Result<Vec<_>, _>>()?;
    let conditions = conditions
        .iter()
        .map(condition_of)
        .collect::<Result<Vec<_>, _>>()?;
    PlansReport::from_parts(plans, left_out)
        .and_then(|report| report.with_skipped_parts(skipped))
        .and_then(|report| report.with_conditions_parts(conditions, conditions_total))
        .map(Some)
        .ok_or_else(|| corrupt("place"))
}

/// A repository's condition as the hub keeps it.
fn condition_of(row: &SqliteRow) -> Result<RepositoryAttention, StoreError> {
    let alias: String = row.try_get("alias").map_err(unavailable)?;
    let id: Option<String> = row.try_get("repo_uuid").map_err(unavailable)?;
    let condition: String = row.try_get("condition").map_err(unavailable)?;
    Ok(RepositoryAttention {
        repository: RepositoryAlias::parse(&alias).map_err(|_| corrupt("alias"))?,
        id: id
            .map(|id| RepositoryId::parse(&id).map_err(|_| corrupt("repo_uuid")))
            .transpose()?,
        condition: RepositoryCondition::from_wire_name(&condition)
            .ok_or_else(|| corrupt("condition"))?,
        clears_here: row.try_get("clears_here").map_err(unavailable)?,
    })
}

pub(super) async fn keep_progress(
    store: &SqliteStore,
    agent: AgentId,
    progress: &ReportedProgress,
) -> Result<(), StoreError> {
    let _call = store.call().await;
    let mut conn = store.pool.acquire().await.map_err(unavailable)?;
    let written = sqlx::query(KEEP_PROGRESS)
        .bind(agent_id_text(agent))
        .bind(progress.op_id.as_uuid().to_string())
        .bind(progress.step.as_ref().map(WireName::as_str))
        .bind(progress.unit.as_str())
        .bind(number(progress.current))
        .bind(progress.total.map(number))
        .bind(number(progress.at.seconds()))
        .execute(&mut *conn)
        .await;
    kept(written.map(drop))
}

pub(super) async fn progress(
    store: &SqliteStore,
    agent: AgentId,
) -> Result<Option<ReportedProgress>, StoreError> {
    let _call = store.call().await;
    let mut conn = store.pool.acquire().await.map_err(unavailable)?;
    sqlx::query(PROGRESS)
        .bind(agent_id_text(agent))
        .fetch_optional(&mut *conn)
        .await
        .map_err(unavailable)?
        .map(|row| progress_of(&row))
        .transpose()
}

/// A number as the store keeps it: the hub reads none past `i64::MAX`
/// (`app::pairing::wire::read_plans`, `read_progress`).
fn number(value: u64) -> i64 {
    i64::try_from(value).unwrap_or(i64::MAX)
}

fn held(row: &SqliteRow, column: &str) -> Result<u64, StoreError> {
    let value: i64 = row.try_get(column).map_err(unavailable)?;
    u64::try_from(value).map_err(|_| corrupt(column))
}

fn held_if_any(row: &SqliteRow, column: &str) -> Result<Option<u64>, StoreError> {
    let value: Option<i64> = row.try_get(column).map_err(unavailable)?;
    value
        .map(|value| u64::try_from(value).map_err(|_| corrupt(column)))
        .transpose()
}

fn wire_name(text: &str, column: &str) -> Result<WireName, StoreError> {
    WireName::parse(text).map_err(|_| corrupt(column))
}

fn plan_of(row: &SqliteRow) -> Result<ReportedPlan, StoreError> {
    let plan: String = row.try_get("plan_id").map_err(unavailable)?;
    let outcome: Option<String> = row.try_get("last_outcome").map_err(unavailable)?;
    let last = match (held_if_any(row, "last_at")?, outcome) {
        (Some(at), Some(outcome)) => Some(LastRun {
            at: EpochSeconds::from_seconds(at),
            outcome: LastRunOutcome::from_wire_name(&outcome)
                .ok_or_else(|| corrupt("last_outcome"))?,
        }),
        (None, None) => None,
        _ => return Err(corrupt("last_at")),
    };
    let never_overdue: bool = row.try_get("never_overdue").map_err(unavailable)?;
    let overdue = match (held_if_any(row, "overdue_at")?, never_overdue) {
        (Some(at), false) => Some(OverdueAt::At(EpochSeconds::from_seconds(at))),
        (None, true) => Some(OverdueAt::Never),
        (None, false) => None,
        (Some(_), true) => return Err(corrupt("never_overdue")),
    };
    Ok(ReportedPlan {
        plan: PlanId::parse(&plan).map_err(|_| corrupt("plan_id"))?,
        last,
        last_success: held_if_any(row, "last_success_at")?.map(EpochSeconds::from_seconds),
        next_run: held_if_any(row, "next_run")?.map(EpochSeconds::from_seconds),
        overdue,
    })
}

fn skips_of(row: &SqliteRow) -> Result<ReportedSkips, StoreError> {
    let alias: String = row.try_get("alias").map_err(unavailable)?;
    let kind: String = row.try_get("kind").map_err(unavailable)?;
    let reason: String = row.try_get("reason").map_err(unavailable)?;
    Ok(ReportedSkips {
        repository: RepositoryAlias::parse(&alias).map_err(|_| corrupt("alias"))?,
        kind: ScheduledMaintenance::parse(&kind).ok_or_else(|| corrupt("kind"))?,
        reason: SkipReason::parse(&reason).ok_or_else(|| corrupt("reason"))?,
        skipped_at: EpochSeconds::from_seconds(held(row, "skipped_at")?),
    })
}

fn progress_of(row: &SqliteRow) -> Result<ReportedProgress, StoreError> {
    let op_id: String = row.try_get("op_id").map_err(unavailable)?;
    let step: Option<String> = row.try_get("step").map_err(unavailable)?;
    let unit: String = row.try_get("unit").map_err(unavailable)?;
    Ok(ReportedProgress {
        op_id: OperationId::from_uuid(Uuid::try_parse(&op_id).map_err(|_| corrupt("op_id"))?),
        step: step.map(|step| wire_name(&step, "step")).transpose()?,
        unit: wire_name(&unit, "unit")?,
        current: held(row, "current")?,
        total: held_if_any(row, "total")?,
        at: EpochSeconds::from_seconds(held(row, "at")?),
    })
}
