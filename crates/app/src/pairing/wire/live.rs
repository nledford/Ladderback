//! What the agent tells its hub live (§7.2, #1440) between the core's types
//! and their signed payloads: a snapshot of its plans, the hub's answer to
//! it, a running operation's progress, and the heartbeat that holds its
//! connection open and says the backups it runs, and the hub's answer to
//! it, which says the prunes it holds (decisions 159 and 166). A field that
//! doesn't hold what it must refuses the whole payload.

use super::{WireRefused, encoded, uuid};
use api::sync::{
    AgentFrame, ConditionPayload, HeartbeatAckPayload, HeartbeatPayload, LastRunPayload,
    MAX_FRAME_BYTES, PlanPayload, PlansAckPayload, PlansPayload, ProgressPayload, RunningOpPayload,
    SkippedPayload,
};
use domain::execution::skipped::SkipReason;
use domain::fleet::{
    EpochSeconds, LastRun, LastRunOutcome, MAX_CONDITIONS_REPORTED, MAX_PLANS_REPORTED, OverdueAt,
    PlansReport, ReportedPlan, ReportedProgress, ReportedSkips, RepositoryAttention,
    RepositoryCondition, SIGNATURE_BYTES, WireName, plans_kind,
};
use domain::maintenance::{MAX_RUNNING_BACKUPS, RunningBackup};
use domain::planning::ScheduledMaintenance;
use domain::{OperationId, PlanId, RepositoryAlias, RepositoryId, Timestamp};

/// The bytes of `report`'s payload, which the agent signs.
pub fn plans_payload(report: &PlansReport) -> Vec<u8> {
    PlansPayload {
        plans: report
            .plans()
            .iter()
            .map(|plan| PlanPayload {
                plan: plan.plan.as_str().to_owned(),
                last: plan.last.map(|last| LastRunPayload {
                    at: last.at.seconds(),
                    outcome: last.outcome.wire_name().to_owned(),
                }),
                last_success: plan.last_success.map(EpochSeconds::seconds),
                next: plan.next_run.map(EpochSeconds::seconds),
                overdue: plan.overdue.map(|overdue| match overdue {
                    OverdueAt::At(at) => Some(at.seconds()),
                    OverdueAt::Never => None,
                }),
            })
            .collect(),
        left_out: report.left_out(),
        skipped: report
            .skipped()
            .iter()
            .map(|skips| SkippedPayload {
                repo: skips.repository.as_str().to_owned(),
                kind: skips.kind.as_str().to_owned(),
                reason: skips.reason.code().to_owned(),
                at: skips.skipped_at.seconds(),
            })
            .collect(),
        repos: report
            .conditions()
            .iter()
            .map(|attention| ConditionPayload {
                repo: attention.repository.as_str().to_owned(),
                id: attention.id.as_ref().map(|id| id.as_str().to_owned()),
                condition: attention.condition.wire_name().to_owned(),
                here: attention.clears_here,
            })
            .collect(),
        repos_total: report.conditions_total(),
    }
    .to_bytes()
}

/// `report` as one frame carries it: its plans in the configuration's
/// order while the frame that signs them fits [`MAX_FRAME_BYTES`], and the
/// rest counted with those it left out already (#1698); its skips in a row
/// and its repositories' conditions whole, which at their largest leave
/// room for more than half a frame.
pub fn plans_in_one_frame(report: PlansReport) -> PlansReport {
    plans_within(report, MAX_FRAME_BYTES)
}

/// `report`, its last plans left out until its frame, at its longest, is
/// at most `limit` bytes. A report holds at most [`MAX_PLANS_REPORTED`]
/// plans, so this measures it at most once more than that.
fn plans_within(mut report: PlansReport, limit: usize) -> PlansReport {
    for _ in 0..=MAX_PLANS_REPORTED {
        if frame_bytes(&report) <= limit || !report.leave_out_last() {
            break;
        }
    }
    report
}

/// The bytes of the frame that carries `report` at its longest: with the
/// largest sequence number, and a signature, whose encoding is as long
/// whatever its bytes.
fn frame_bytes(report: &PlansReport) -> usize {
    AgentFrame::Signed {
        kind: plans_kind().as_str().to_owned(),
        seq: u64::MAX,
        payload: encoded(&plans_payload(report)),
        signature: encoded(&[0; SIGNATURE_BYTES]),
    }
    .to_text()
    .len()
}

/// The snapshot a payload's bytes hold: more plans, skips in a row or
/// repositories' conditions than a snapshot holds, fewer conditions in all
/// than it names, a plan ID, an alias or a repository ID that isn't one,
/// an outcome, a kind of run or a reason this build doesn't know, a number
/// past `i64::MAX`, which the hub's store can't hold, or a time past year
/// 9999, which no timestamp holds, refuses it. A condition this build
/// doesn't know, from a later release, is counted with those the snapshot
/// left out, so the hub still counts the machine as needing attention for
/// it (I11; #2235).
pub fn read_plans(bytes: &[u8]) -> Result<PlansReport, WireRefused> {
    let payload = PlansPayload::from_bytes(bytes).map_err(|_| WireRefused)?;
    let plans = payload
        .plans
        .into_iter()
        .map(|plan| {
            Ok(ReportedPlan {
                plan: PlanId::parse(&plan.plan).map_err(|_| WireRefused)?,
                last: plan
                    .last
                    .map(|last| {
                        Ok(LastRun {
                            at: time(last.at)?,
                            outcome: LastRunOutcome::from_wire_name(&last.outcome)
                                .ok_or(WireRefused)?,
                        })
                    })
                    .transpose()?,
                last_success: plan.last_success.map(time).transpose()?,
                next_run: plan.next.map(time).transpose()?,
                overdue: plan
                    .overdue
                    .map(|overdue| {
                        overdue.map_or(Ok(OverdueAt::Never), |at| time(at).map(OverdueAt::At))
                    })
                    .transpose()?,
            })
        })
        .collect::<Result<Vec<_>, WireRefused>>()?;
    let skipped = payload
        .skipped
        .iter()
        .map(skips_of)
        .collect::<Result<Vec<_>, WireRefused>>()?;
    if payload.repos.len() > MAX_CONDITIONS_REPORTED {
        return Err(WireRefused);
    }
    let conditions = payload
        .repos
        .iter()
        .map(condition_of)
        .collect::<Result<Vec<_>, WireRefused>>()?;
    PlansReport::from_parts(plans, held(payload.left_out)?)
        .and_then(|report| report.with_skipped_parts(skipped))
        .and_then(|report| {
            let total = held(payload.repos_total).ok()?;
            // Each condition named but not known here still counts, as one
            // left out (the total), so it is never read as cleared.
            if total < u64::try_from(payload.repos.len()).ok()? {
                return None;
            }
            report.with_conditions_parts(conditions.into_iter().flatten().collect(), total)
        })
        .ok_or(WireRefused)
}

/// A repository's condition as a snapshot relays it: none for a condition
/// this build doesn't know.
fn condition_of(relayed: &ConditionPayload) -> Result<Option<RepositoryAttention>, WireRefused> {
    let repository = RepositoryAlias::parse(&relayed.repo).map_err(|_| WireRefused)?;
    let id = relayed
        .id
        .as_deref()
        .map(|id| RepositoryId::parse(id).map_err(|_| WireRefused))
        .transpose()?;
    Ok(
        RepositoryCondition::from_wire_name(&relayed.condition).map(|condition| {
            RepositoryAttention {
                repository,
                id,
                condition,
                clears_here: relayed.here,
            }
        }),
    )
}

/// A repository's runs skipped in a row as a snapshot tells them.
fn skips_of(skips: &SkippedPayload) -> Result<ReportedSkips, WireRefused> {
    Ok(ReportedSkips {
        repository: RepositoryAlias::parse(&skips.repo).map_err(|_| WireRefused)?,
        kind: ScheduledMaintenance::parse(&skips.kind).ok_or(WireRefused)?,
        reason: SkipReason::parse(&skips.reason).ok_or(WireRefused)?,
        skipped_at: time(skips.at)?,
    })
}

/// The bytes of the hub's `PlansAck`, which it signs.
pub fn plans_ack_payload() -> Vec<u8> {
    PlansAckPayload {}.to_bytes()
}

/// Whether a payload's bytes hold a `PlansAck`.
pub fn read_plans_ack(bytes: &[u8]) -> Result<(), WireRefused> {
    PlansAckPayload::from_bytes(bytes)
        .map(|_| ())
        .map_err(|_| WireRefused)
}

/// The bytes of the agent's `Heartbeat`, which it signs: `running`, the
/// backups it runs, or none when it can't tell.
pub fn heartbeat_payload(running: Option<&[RunningBackup]>) -> Vec<u8> {
    HeartbeatPayload {
        running_ops: running.map(|running| {
            running
                .iter()
                .map(|backup| RunningOpPayload {
                    op_id: backup.op_id.as_uuid().to_string(),
                    kind: BACKUP.to_owned(),
                    repo_id: backup
                        .repository
                        .as_ref()
                        .map(|repository| repository.as_str().to_owned()),
                })
                .collect()
        }),
    }
    .to_bytes()
}

/// The kind a `Heartbeat` names a backup by.
const BACKUP: &str = "backup";

/// The backups a `Heartbeat`'s bytes say the agent runs: none when it
/// doesn't say. An operation of another kind is passed over unread, and
/// more than `MAX_RUNNING_BACKUPS` backups or an ID that isn't one refuses
/// it.
pub fn read_heartbeat(bytes: &[u8]) -> Result<Option<Vec<RunningBackup>>, WireRefused> {
    let payload = HeartbeatPayload::from_bytes(bytes).map_err(|_| WireRefused)?;
    let Some(running) = payload.running_ops else {
        return Ok(None);
    };
    let mut backups = Vec::new();
    for op in running.into_iter().filter(|op| op.kind == BACKUP) {
        if backups.len() == MAX_RUNNING_BACKUPS {
            return Err(WireRefused);
        }
        let op_id = OperationId::from_uuid(uuid(&op.op_id)?);
        let repository = op
            .repo_id
            .map(|id| RepositoryId::parse(&id).map_err(|_| WireRefused))
            .transpose()?;
        backups.push(RunningBackup { op_id, repository });
    }
    Ok(Some(backups))
}

/// The bytes of the hub's `HeartbeatAck`, which it signs: `held`, the
/// repositories whose prune it holds, or none when it can't tell.
pub fn heartbeat_ack_payload(held: Option<&[RepositoryId]>) -> Vec<u8> {
    HeartbeatAckPayload {
        prune_held: held.map(|held| {
            held.iter()
                .map(|repository| repository.as_str().to_owned())
                .collect()
        }),
    }
    .to_bytes()
}

/// The repositories a `HeartbeatAck`'s bytes say the hub holds the prune
/// of: none when it doesn't say. More than `MAX_RUNNING_BACKUPS`, or an ID
/// that isn't one, refuses it.
pub fn read_heartbeat_ack(bytes: &[u8]) -> Result<Option<Vec<RepositoryId>>, WireRefused> {
    let payload = HeartbeatAckPayload::from_bytes(bytes).map_err(|_| WireRefused)?;
    let Some(held) = payload.prune_held else {
        return Ok(None);
    };
    if held.len() > MAX_RUNNING_BACKUPS {
        return Err(WireRefused);
    }
    held.iter()
        .map(|id| RepositoryId::parse(id).map_err(|_| WireRefused))
        .collect::<Result<_, _>>()
        .map(Some)
}

/// The bytes of `progress`'s payload, which the agent signs.
pub fn progress_payload(progress: &ReportedProgress) -> Vec<u8> {
    ProgressPayload {
        op_id: progress.op_id.as_uuid().to_string(),
        step: progress.step.as_ref().map(|step| step.as_str().to_owned()),
        unit: progress.unit.as_str().to_owned(),
        current: progress.current,
        total: progress.total,
        at: progress.at.seconds(),
    }
    .to_bytes()
}

/// The progress a payload's bytes hold: an operation ID that isn't a UUID,
/// a step or unit that isn't a wire name, a number past `i64::MAX` or a
/// time past year 9999 refuses it.
pub fn read_progress(bytes: &[u8]) -> Result<ReportedProgress, WireRefused> {
    let payload = ProgressPayload::from_bytes(bytes).map_err(|_| WireRefused)?;
    Ok(ReportedProgress {
        op_id: OperationId::from_uuid(uuid(&payload.op_id)?),
        step: payload
            .step
            .map(|step| WireName::parse(&step).map_err(|_| WireRefused))
            .transpose()?,
        unit: WireName::parse(&payload.unit).map_err(|_| WireRefused)?,
        current: held(payload.current)?,
        total: payload.total.map(held).transpose()?,
        at: time(payload.at)?,
    })
}

/// `number`, when the hub's store can hold it.
fn held(number: u64) -> Result<u64, WireRefused> {
    i64::try_from(number)
        .map(|_| number)
        .map_err(|_| WireRefused)
}

/// `seconds` since the Unix epoch, when they are a timestamp's: the hub
/// shows each time it keeps.
fn time(seconds: u64) -> Result<EpochSeconds, WireRefused> {
    i64::try_from(seconds)
        .ok()
        .filter(|seconds| Timestamp::from_second(*seconds).is_ok())
        .map(|_| EpochSeconds::from_seconds(seconds))
        .ok_or(WireRefused)
}

#[cfg(test)]
mod tests;
