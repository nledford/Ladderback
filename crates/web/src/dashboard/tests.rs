mod attention;
mod card;
mod fleet_count;
mod own_machine;
mod pause;
mod progress;
mod rereads;

use api::{MachineOperationDto, MachineOutcomeDto};

use super::*;

fn machine(hostname: &str, last_seen: &str) -> HubMachineDto {
    HubMachineDto {
        machine_id: format!("agent-{hostname}"),
        hostname: hostname.to_owned(),
        last_seen: last_seen.to_owned(),
        online: false,
        zone: None,
        version: None,
        reports_dropped: 0,
        operations: Vec::new(),
        plans: None,
        progress: None,
        accepts: Vec::new(),
        coverage: Some(covered()),
        repository_attention: Vec::new(),
        repository_attention_left_out: 0,
        refused_claims: Vec::new(),
        refused_connection: None,
    }
}

/// The hub's verdict on a machine that is covered, with nothing to tell
/// of its last good backup and nothing to read again for.
fn covered() -> api::CoverageDto {
    api::CoverageDto {
        attention: None,
        last_good_backup: None,
        review_at: None,
    }
}

/// `machine` as the hub judges it: needing `attention`, or covered.
fn judged(mut machine: HubMachineDto, attention: Option<api::AttentionDto>) -> HubMachineDto {
    machine.coverage = Some(api::CoverageDto {
        attention,
        ..covered()
    });
    machine
}

/// A status of the hub's own with no plans, nothing maintained and no
/// verdict.
fn bare_status() -> StatusDto {
    StatusDto {
        untold_failures: None,
        read_at: None,
        plans: Vec::new(),
        running: Vec::new(),
        unreadable_repositories: Vec::new(),
        full_disk_access: api::FullDiskAccessStateDto::NotApplicable,
        coverage: None,
        maintained: Vec::new(),
        repository_attention: Vec::new(),
    }
}

fn zone(name: &str) -> IanaZone {
    IanaZone::try_from(name.to_owned()).unwrap()
}

const AT: &str = "2026-11-21T08:00:00Z";

const AT_MS: i64 = 1_795_248_000_000;

fn progress(at: &str) -> MachineProgressDto {
    MachineProgressDto {
        operation: "op-1".to_owned(),
        step: Some(api::OperationStep::BackingUp),
        unit: api::ProgressUnit::Bytes,
        current: 512,
        total: Some(2048),
        at: at.to_owned(),
    }
}

/// One minute in milliseconds, for times around `AT`.
const MINUTE_MS: i64 = 60_000;

/// The instant `minutes` from `AT`, in RFC 3339.
fn at(minutes: i64) -> String {
    jiff::Timestamp::from_millisecond(AT_MS + minutes * MINUTE_MS)
        .unwrap()
        .to_string()
}

/// A plan that last ran `last` (its status and minutes from `AT`) and runs
/// next `next` minutes from `AT`.
fn plan(name: &str, last: Option<(&str, i64)>, next: Option<i64>) -> MachinePlanDto {
    MachinePlanDto {
        plan: name.to_owned(),
        last_run: last.map(|(status, minutes)| MachinePlanRunDto {
            at: at(minutes),
            status: status.to_owned(),
        }),
        last_success: None,
        next_run: next.map(at),
    }
}

/// `machine` with these plans, and `left_out` more it didn't report.
fn with_plans(
    mut machine: HubMachineDto,
    plans: Vec<MachinePlanDto>,
    left_out: u64,
) -> HubMachineDto {
    machine.plans = Some(MachinePlansDto {
        plans,
        left_out,
        skipped_in_a_row: Vec::new(),
    });
    machine
}

fn online(mut machine: HubMachineDto) -> HubMachineDto {
    machine.online = true;
    machine
}

fn running(mut machine: HubMachineDto) -> HubMachineDto {
    machine.operations = vec![MachineOperationDto {
        operation: "op-1".to_owned(),
        started_at: Some(at(-3)),
        ended_at: None,
        outcome: MachineOutcomeDto::Running,
        code: None,
        args: std::collections::BTreeMap::new(),
        detail: None,
        warnings: Vec::new(),
        more_warnings: None,
    }];
    machine
}

/// A plan that last backed up `minutes` from `AT`, its last run then.
fn plan_with_success(name: &str, minutes: i64) -> MachinePlanDto {
    MachinePlanDto {
        last_success: Some(at(minutes)),
        ..plan(name, Some(("succeeded", minutes)), Some(30))
    }
}

/// A repository's scheduled runs of one kind skipped in a row, as a
/// machine's plans tell them.
fn skipped(
    repository: &str,
    kind: ScheduledMaintenanceDto,
    reason: SkipReasonDto,
) -> api::MachineSkippedInARowDto {
    api::MachineSkippedInARowDto {
        repository: repository.to_owned(),
        kind,
        reason,
        skipped_at: at(-600),
    }
}

/// `machine` telling these runs skipped in a row beside its plans.
fn with_skipped(
    mut machine: HubMachineDto,
    skips: Vec<api::MachineSkippedInARowDto>,
) -> HubMachineDto {
    if let Some(plans) = machine.plans.as_mut() {
        plans.skipped_in_a_row = skips;
    }
    machine
}

/// An operation of the hub's own, as its history lists one.
fn summary_of(id: &str, plan: &str, status: &str, minutes: i64) -> api::OperationSummaryDto {
    api::OperationSummaryDto {
        id: id.to_owned(),
        plan: plan.to_owned(),
        kind: "backup".to_owned(),
        status: status.to_owned(),
        queued_at: at(minutes - 1),
        started_at: (status != "queued").then(|| at(minutes)),
        finished_at: matches!(status, "succeeded" | "failed" | "cancelled")
            .then(|| at(minutes + 1)),
        warning_codes: Vec::new(),
        failure_code: (status == "failed").then_some(api::ErrorCode::DaemonUnreachable),
        failure: None,
        result: None,
        repository: None,
        locations: Vec::new(),
        entry: None,
        restored_to: None,
    }
}

fn identity(machine_id: Option<&str>) -> MachineDto {
    MachineDto {
        standing: api::MachineStandingDto::Same,
        machine_id: machine_id.map(str::to_owned),
        hostname: Some("demo-hub".to_owned()),
        zone: Some("Europe/Berlin".to_owned()),
        hub: false,
    }
}

/// An offline machine whose planned run is a minute away at `AT`: it needs
/// attention once the run is more than five minutes past.
fn falls_due(hostname: &str) -> HubMachineDto {
    with_plans(
        machine(hostname, AT),
        vec![plan("documents", Some(("succeeded", -60)), Some(1))],
        0,
    )
}

/// A machine whose last run failed, as the hub judges it: it needs
/// attention at any time.
fn failing(hostname: &str) -> HubMachineDto {
    judged(
        with_plans(
            machine(hostname, AT),
            vec![plan("photos", Some(("failed", -120)), None)],
            0,
        ),
        Some(api::AttentionDto::Failed {
            plan: "photos".to_owned(),
        }),
    )
}

/// `falls_due(hostname)` read again once its plan fell overdue, as the
/// hub judges it.
fn fell_due(hostname: &str) -> HubMachineDto {
    judged(
        falls_due(hostname),
        Some(api::AttentionDto::Overdue {
            plan: "documents".to_owned(),
            last_success: at(-60),
            scheduled: true,
        }),
    )
}

/// A fleet that has read `machines`, and the hub's own machine as none, at
/// `AT`.
fn read_fleet(machines: Vec<HubMachineDto>) -> Fleet {
    let fleet = Fleet::new();
    fleet.machines.set(machines);
    fleet.state.set(State::Ready);
    fleet.own.set(Own::Read(None));
    fleet.now.set(AT_MS);
    fleet
}
