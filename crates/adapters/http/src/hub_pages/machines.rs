//! The hub's dashboard of approved machines, their operations and plans
//! (#2075).

use app::pairing::{Machine, RefusedBecause, RefusedClaim, progress_dto, time_of};
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use domain::execution::skipped::SkipReason;
use domain::fleet::{PlansReport, ReportedOutcome};
use domain::planning::ScheduledMaintenance;

use super::{hub_refusal, not_a_hub, pairing_of};
use crate::AppState;

/// Every approved machine, oldest first, with its latest operations, and
/// when the hub read them, as a [`api::HubMachinesDto`]: the page's
/// dashboard shows them.
pub(super) async fn machines(State(state): State<AppState>) -> Response {
    let Some(pairing) = pairing_of(&state) else {
        return not_a_hub();
    };
    match pairing.machines_read().await {
        Ok(read) => axum::Json(api::HubMachinesDto {
            machines: read.machines.iter().map(machine_dto).collect(),
            read_at: Some(read.at.to_string()),
        })
        .into_response(),
        Err(error) => hub_refusal(&error),
    }
}

fn machine_dto(machine: &Machine) -> api::HubMachineDto {
    let record = &machine.record;
    api::HubMachineDto {
        refused_connection: machine
            .refused_connection
            .as_ref()
            .map(refused_connection_dto),
        machine_id: record.agent_id.as_uuid().to_string(),
        hostname: record.hostname.as_str().to_owned(),
        last_seen: record.last_seen.to_string(),
        online: machine.online,
        zone: record.zone.as_ref().map(|zone| zone.as_str().to_owned()),
        version: record
            .version
            .as_ref()
            .map(|version| api::MachineVersionDto {
                version: version.as_str().to_owned(),
                against_hub: match machine.against_hub {
                    Some(std::cmp::Ordering::Less) => Some(api::AgainstHubDto::Older),
                    Some(std::cmp::Ordering::Greater) => Some(api::AgainstHubDto::Newer),
                    Some(std::cmp::Ordering::Equal) | None => None,
                },
            }),
        reports_dropped: machine.reports_dropped,
        operations: machine
            .operations
            .iter()
            .map(|operation| {
                let (outcome, failure) = match &operation.outcome {
                    ReportedOutcome::Running => (api::MachineOutcomeDto::Running, None),
                    ReportedOutcome::Succeeded => (api::MachineOutcomeDto::Succeeded, None),
                    ReportedOutcome::Failed { code, words } => {
                        (api::MachineOutcomeDto::Failed, Some((code, words)))
                    }
                    ReportedOutcome::Canceled => (api::MachineOutcomeDto::Canceled, None),
                };
                let words = failure.map(|(_, words)| words);
                api::MachineOperationDto {
                    operation: operation.op_id.as_uuid().to_string(),
                    started_at: operation.started_at.and_then(time_of),
                    ended_at: operation.ended_at.and_then(time_of),
                    outcome,
                    code: failure.map(|(code, _)| code.as_str().to_owned()),
                    // The store keeps the arguments as the wire read them:
                    // arguments that don't read show the code alone.
                    args: words
                        .and_then(|words| words.args.as_deref())
                        .and_then(|args| serde_json::from_str(args).ok())
                        .unwrap_or_default(),
                    detail: words
                        .and_then(|words| words.detail.as_ref())
                        .map(|detail| detail.as_str().to_owned()),
                    warnings: operation
                        .warnings
                        .counts()
                        .iter()
                        .map(|count| api::MachineWarningDto {
                            code: count.code.as_str().to_owned(),
                            count: count.count.get(),
                        })
                        .collect(),
                    more_warnings: Some(operation.warnings.more()).filter(|more| *more > 0),
                }
            })
            .collect(),
        plans: machine.plans.as_ref().map(plans_dto),
        progress: machine.progress.as_ref().map(progress_dto),
        accepts: machine
            .accepts
            .kinds()
            .map(|kind| match kind {
                domain::fleet::CommandKind::RunPlan => api::MachineCommandDto::RunPlan,
                domain::fleet::CommandKind::CancelOp => api::MachineCommandDto::CancelOp,
            })
            .collect(),
        coverage: Some(app::status::coverage_dto(&machine.coverage)),
        // Its repositories' conditions as its plans relay them (#2235); a
        // machine before them relays none, and its coverage reads as before.
        repository_attention: machine
            .plans
            .as_ref()
            .map(|plans| app::status::repository_attention_dto(plans.conditions()))
            .unwrap_or_default(),
        repository_attention_left_out: machine
            .plans
            .as_ref()
            .map_or(0, PlansReport::conditions_left_out),
        refused_claims: machine.refused.iter().map(refused_claim_dto).collect(),
    }
}

/// A refused claim as the dashboard shows it (decision 210): the holder by
/// its full hostname, or, removed since, until when its lease binds.
fn refused_claim_dto(claim: &RefusedClaim) -> api::RefusedClaimDto {
    let (reason, holder, until) = match &claim.why {
        RefusedBecause::HeldBy(holder) => (
            api::RefusedClaimReasonDto::Held,
            Some(holder.as_str().to_owned()),
            None,
        ),
        RefusedBecause::HeldByRemoved { until } => (
            api::RefusedClaimReasonDto::Held,
            None,
            until.map(|until| until.to_string()),
        ),
        RefusedBecause::Shared => (api::RefusedClaimReasonDto::Shared, None, None),
    };
    api::RefusedClaimDto {
        repository: claim.repository.as_str().to_owned(),
        reason,
        holder,
        until,
    }
}

/// A machine's plans as the dashboard shows them, with its repositories'
/// scheduled runs skipped in a row (decision 184, point 6).
pub(super) fn plans_dto(plans: &PlansReport) -> api::MachinePlansDto {
    api::MachinePlansDto {
        plans: plans
            .plans()
            .iter()
            .map(|plan| api::MachinePlanDto {
                plan: plan.plan.as_str().to_owned(),
                last_run: plan.last.and_then(|last| {
                    time_of(last.at).map(|at| api::MachinePlanRunDto {
                        at,
                        status: last.outcome.wire_name().to_owned(),
                    })
                }),
                last_success: plan.last_success.and_then(time_of),
                next_run: plan.next_run.and_then(time_of),
            })
            .collect(),
        left_out: plans.left_out(),
        skipped_in_a_row: plans
            .skipped()
            .iter()
            .filter_map(|skips| {
                Some(api::MachineSkippedInARowDto {
                    repository: skips.repository.as_str().to_owned(),
                    kind: match skips.kind {
                        ScheduledMaintenance::Check => api::ScheduledMaintenanceDto::Check,
                        ScheduledMaintenance::Prune => api::ScheduledMaintenanceDto::Prune,
                    },
                    reason: match skips.reason {
                        SkipReason::HeldByBackups => api::SkipReasonDto::HeldByBackups,
                        SkipReason::RunGoing => api::SkipReasonDto::RunGoing,
                        SkipReason::OnBattery => api::SkipReasonDto::OnBattery,
                        SkipReason::Restart => api::SkipReasonDto::Restart,
                    },
                    skipped_at: time_of(skips.skipped_at)?,
                })
            })
            .collect(),
    }
}

/// A machine's refused connection as the hub's pages show it (#2031).
pub(super) fn refused_connection_dto(
    refused: &domain::fleet::RefusedConnection,
) -> api::RefusedConnectionDto {
    use domain::fleet::Older;
    let shown = |version: Option<&domain::fleet::MachineVersion>| {
        version.map(|version| version.as_str().to_owned())
    };
    api::RefusedConnectionDto {
        at: refused.at.to_string(),
        hub_version: shown(refused.mismatch.hub.as_ref()),
        machine_version: shown(refused.mismatch.machine.as_ref()),
        older: match refused.mismatch.older() {
            Older::Machine => api::RefusedOlderDto::Machine,
            Older::Hub => api::RefusedOlderDto::Hub,
            Older::AnotherBuild => api::RefusedOlderDto::AnotherBuild,
            Older::BeforeTheCheck => api::RefusedOlderDto::BeforeTheCheck,
        },
    }
}
