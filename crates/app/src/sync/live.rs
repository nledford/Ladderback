//! What an agent tells its hub besides its reports (technical design §7.2;
//! #1440): a snapshot of its plans, each with its last run and its next,
//! sent when it changed, and the latest progress of the operation it runs,
//! sent at most every [`PROGRESS_EVERY`] and never kept on the machine.

use std::sync::{Mutex, PoisonError};

use api::UiEvent;
use domain::fleet::{
    EpochSeconds, LastRun, OverdueAt, PlanCadence, PlansReport, ReportedPlan, ReportedProgress,
    ReportedSkips, WireName,
};
use domain::{OperationId, SignedDuration, Timestamp, Uuid};

use crate::pairing::plans_in_one_frame;
use crate::status::{PlanStanding, ReadStatus, StatusError};

/// How often the agent reads its plans again to see whether they changed
/// since it last told its hub: a next run planned anew, a run queued.
pub const PLANS_CHECK: SignedDuration = SignedDuration::from_secs(60);
/// The shortest time between two progresses the agent sends its hub.
pub const PROGRESS_EVERY: SignedDuration = SignedDuration::from_secs(5);

/// Reads the agent's plans as its hub is told them: each plan's last run
/// and its next planned run, as the status summary tells them; and its
/// repositories' scheduled runs skipped three times in a row, as the
/// summary tells them (decision 184, point 6); and its repositories'
/// conditions, as the summary lists them (decision 231; #2235).
pub struct ReadPlans {
    status: ReadStatus,
}

impl ReadPlans {
    pub fn new(status: ReadStatus) -> Self {
        Self { status }
    }

    /// The agent's plans as they stand now, in its configuration's order:
    /// as many as one report holds and its frame fits, the rest left out;
    /// the first skips in a row one report holds, by alias, the check
    /// before the prune; and the first repositories' conditions one report
    /// names, in the summary's order, counted all.
    pub async fn read(&self) -> Result<PlansReport, StatusError> {
        let status = self.status.read().await?;
        let plans = status.plans.into_iter().map(reported_plan).collect();
        let skipped = status
            .maintained
            .into_iter()
            .flat_map(|maintained| maintained.skipped_in_a_row)
            .filter_map(ReportedSkips::of)
            .collect();
        Ok(plans_in_one_frame(
            PlansReport::of(plans)
                .with_skipped(skipped)
                .with_conditions(status.repository_attention),
        ))
    }
}

/// `standing` as its hub is told it.
fn reported_plan(standing: PlanStanding) -> ReportedPlan {
    ReportedPlan {
        last: standing.last.as_ref().and_then(|last| {
            LastRun::of(
                &last.status,
                last.queued_at,
                last.started_at,
                last.finished_at,
            )
        }),
        last_success: standing
            .last_success
            .as_ref()
            .and_then(|success| EpochSeconds::from_timestamp(success.ended_at())),
        next_run: standing.next_run.and_then(EpochSeconds::from_timestamp),
        overdue: match standing.cadence {
            PlanCadence::Scheduled {
                overdue_at: Some(at),
            } => Some(OverdueAt::At(second_from(at))),
            PlanCadence::Scheduled { overdue_at: None } => Some(OverdueAt::Never),
            PlanCadence::Unscheduled | PlanCadence::Planned { .. } => None,
        },
        plan: standing.plan,
    }
}

/// The first whole second at or after `at`, so the hub never flags a plan
/// before its machine would; an instant before 1970 is told as 1970, which
/// has come.
fn second_from(at: Timestamp) -> EpochSeconds {
    let second = at
        .as_second()
        .saturating_add(i64::from(at.subsec_nanosecond() > 0));
    u64::try_from(second).map_or(EpochSeconds::from_seconds(0), EpochSeconds::from_seconds)
}

/// The latest progress of the operation the agent runs, as its events tell
/// it: kept from its progress events, and let go of when it ends.
#[derive(Debug, Default)]
pub struct LiveProgress {
    latest: Mutex<Option<ReportedProgress>>,
}

impl LiveProgress {
    pub fn new() -> Self {
        Self::default()
    }

    /// Keeps the progress `event` tells, in place of the one before; lets
    /// it go when `event` ends its operation. An event whose ID, time,
    /// step or unit doesn't read changes nothing.
    pub fn hear(&self, event: &UiEvent) {
        let mut latest = self.latest.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(progress) = progress_of(event) {
            *latest = Some(progress);
        } else if let UiEvent::OperationSucceeded { operation, .. }
        | UiEvent::OperationFailed { operation, .. }
        | UiEvent::OperationCanceled { operation, .. } = event
            && latest
                .as_ref()
                .is_some_and(|progress| Some(progress.op_id) == operation_id(operation))
        {
            *latest = None;
        }
    }

    /// The progress kept now, none between operations.
    pub fn latest(&self) -> Option<ReportedProgress> {
        self.latest
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

/// The progress an `OperationProgress` event tells.
fn progress_of(event: &UiEvent) -> Option<ReportedProgress> {
    let UiEvent::OperationProgress {
        operation,
        step,
        unit,
        current,
        total,
        at,
    } = event
    else {
        return None;
    };
    Some(ReportedProgress {
        op_id: operation_id(operation)?,
        step: match step {
            Some(step) => Some(wire_name(step)?),
            None => None,
        },
        unit: wire_name(unit)?,
        current: *current,
        total: *total,
        at: EpochSeconds::from_timestamp(at.as_deref()?.parse::<Timestamp>().ok()?)?,
    })
}

fn operation_id(operation: &str) -> Option<OperationId> {
    Uuid::try_parse(operation).ok().map(OperationId::from_uuid)
}

/// The kebab-case name `value` has on the API's wire.
fn wire_name<T: serde::Serialize>(value: &T) -> Option<WireName> {
    match serde_json::to_value(value).ok()? {
        serde_json::Value::String(name) => WireName::parse(&name).ok(),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
