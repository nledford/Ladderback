use uuid::Uuid;

use super::*;

fn plan(n: usize) -> ReportedPlan {
    ReportedPlan {
        plan: PlanId::parse(&format!("plan-{n}")).unwrap(),
        last: None,
        last_success: None,
        next_run: Some(EpochSeconds::from_seconds(1_800_000_000)),
        overdue: None,
    }
}

fn op(n: u128) -> OperationId {
    OperationId::from_uuid(Uuid::from_u128(n))
}

fn progress_of(n: u128) -> ReportedProgress {
    ReportedProgress {
        op_id: op(n),
        step: None,
        unit: WireName::known("bytes"),
        current: 5,
        total: Some(10),
        at: EpochSeconds::from_seconds(1_800_000_000),
    }
}

fn operation(n: u128, outcome: ReportedOutcome) -> ReportedOperation {
    ReportedOperation {
        op_id: op(n),
        started_at: Some(EpochSeconds::from_seconds(1_800_000_000)),
        ended_at: None,
        outcome,
        warnings: crate::fleet::WarningCounts::none(),
    }
}

#[test]
fn a_report_keeps_the_first_plans_up_to_its_cap_and_counts_the_rest() {
    let all: Vec<_> = (0..MAX_PLANS_REPORTED + 4).map(plan).collect();
    let report = PlansReport::of(all.clone());
    assert_eq!(report.plans(), all.get(..MAX_PLANS_REPORTED).unwrap());
    assert_eq!(report.left_out(), 4);

    let few = PlansReport::of(vec![plan(1), plan(2)]);
    assert_eq!(few.plans(), [plan(1), plan(2)]);
    assert_eq!(few.left_out(), 0);
    let full = PlansReport::of((0..MAX_PLANS_REPORTED).map(plan).collect());
    assert_eq!(full.left_out(), 0);
}

#[test]
fn a_snapshot_with_more_plans_than_the_cap_is_refused() {
    let at_cap: Vec<_> = (0..MAX_PLANS_REPORTED).map(plan).collect();
    assert_eq!(
        PlansReport::from_parts(at_cap.clone(), 3),
        Some(PlansReport {
            plans: at_cap,
            left_out: 3,
            skipped: Vec::new(),
            conditions: Vec::new(),
            conditions_total: 0,
        })
    );
    let over: Vec<_> = (0..=MAX_PLANS_REPORTED).map(plan).collect();
    assert_eq!(PlansReport::from_parts(over, 0), None);
}

/// A report too large for its message gives up its last plan first, so the
/// plans kept are the first in the configuration's order, and the plan
/// left out is counted (#1698).
#[test]
fn leaving_out_the_last_plan_counts_it_with_the_rest() {
    let mut report = PlansReport::of((0..MAX_PLANS_REPORTED + 3).map(plan).collect());
    assert!(report.leave_out_last());
    assert_eq!(
        report.plans(),
        (0..MAX_PLANS_REPORTED - 1).map(plan).collect::<Vec<_>>()
    );
    assert_eq!(report.left_out(), 4);

    let mut none = PlansReport::from_parts(Vec::new(), 2).unwrap();
    assert!(!none.leave_out_last());
    assert_eq!(none, PlansReport::from_parts(Vec::new(), 2).unwrap());

    let mut most = PlansReport::from_parts(vec![plan(1), plan(2)], u64::MAX).unwrap();
    assert!(most.leave_out_last());
    assert_eq!(most.plans(), [plan(1)]);
    assert_eq!(most.left_out(), u64::MAX);
}

fn skips(n: usize) -> ReportedSkips {
    ReportedSkips {
        repository: RepositoryAlias::parse(&format!("repository-{n}")).unwrap(),
        kind: ScheduledMaintenance::Prune,
        reason: SkipReason::HeldByBackups,
        skipped_at: EpochSeconds::from_seconds(1_800_000_000),
    }
}

/// A machine tells its first repositories' runs skipped in a row, in its
/// order, up to the cap, beside its plans (decision 184, point 6).
#[test]
fn a_report_tells_the_first_skips_up_to_their_cap() {
    let all: Vec<_> = (0..MAX_SKIPS_REPORTED + 2).map(skips).collect();
    let report = PlansReport::of(vec![plan(1)]).with_skipped(all.clone());
    assert_eq!(report.skipped(), all.get(..MAX_SKIPS_REPORTED).unwrap());
    assert_eq!(report.plans(), [plan(1)]);
    assert_eq!(report.left_out(), 0, "a skip untold is no plan left out");

    let few = PlansReport::of(Vec::new()).with_skipped(vec![skips(2), skips(1)]);
    assert_eq!(few.skipped(), [skips(2), skips(1)]);
    assert_eq!(PlansReport::of(Vec::new()).skipped(), []);
}

#[test]
fn a_snapshot_with_more_skips_than_the_cap_is_refused() {
    let at_cap: Vec<_> = (0..MAX_SKIPS_REPORTED).map(skips).collect();
    let read = PlansReport::from_parts(vec![plan(1)], 2)
        .unwrap()
        .with_skipped_parts(at_cap.clone());
    assert_eq!(
        read,
        Some(PlansReport {
            plans: vec![plan(1)],
            left_out: 2,
            skipped: at_cap,
            conditions: Vec::new(),
            conditions_total: 0,
        })
    );
    let over: Vec<_> = (0..=MAX_SKIPS_REPORTED).map(skips).collect();
    assert_eq!(PlansReport::of(Vec::new()).with_skipped_parts(over), None);
}

/// A report too large for its message gives up its plans, never the
/// skips it tells, which always fit (#1698).
#[test]
fn leaving_out_the_last_plan_keeps_the_skips() {
    let mut report = PlansReport::of(vec![plan(1)]).with_skipped(vec![skips(1)]);
    assert!(report.leave_out_last());
    assert!(!report.leave_out_last());
    assert_eq!(report.plans(), []);
    assert_eq!(report.skipped(), [skips(1)]);
}

/// A repository's runs skipped in a row are told in whole seconds since
/// 1970, as every time on the wire is; one before 1970 isn't told.
#[test]
fn a_skip_in_a_row_is_reported_in_whole_seconds_since_1970() {
    let in_a_row = |at: Timestamp| SkippedInARow {
        repository: RepositoryAlias::parse("nas").unwrap(),
        kind: ScheduledMaintenance::Check,
        reason: SkipReason::OnBattery,
        skipped_at: at,
    };
    let at = Timestamp::from_millisecond(1_800_000_000_750).unwrap();
    assert_eq!(
        ReportedSkips::of(in_a_row(at)),
        Some(ReportedSkips {
            repository: RepositoryAlias::parse("nas").unwrap(),
            kind: ScheduledMaintenance::Check,
            reason: SkipReason::OnBattery,
            skipped_at: EpochSeconds::from_seconds(1_800_000_000),
        })
    );
    let before = Timestamp::from_second(-1).unwrap();
    assert_eq!(ReportedSkips::of(in_a_row(before)), None);
}

#[test]
fn each_outcome_reads_back_from_its_wire_name_and_no_other_name_reads() {
    for outcome in [
        LastRunOutcome::Queued,
        LastRunOutcome::Running,
        LastRunOutcome::Succeeded,
        LastRunOutcome::SucceededWithWarnings,
        LastRunOutcome::Failed,
        LastRunOutcome::Canceled,
    ] {
        assert_eq!(
            LastRunOutcome::from_wire_name(outcome.wire_name()),
            Some(outcome)
        );
    }
    assert_eq!(LastRunOutcome::from_wire_name("exploded"), None);
    assert_eq!(LastRunOutcome::Succeeded.wire_name(), "succeeded");
    assert_eq!(
        LastRunOutcome::SucceededWithWarnings.wire_name(),
        "succeeded-with-warnings"
    );
    // The wire and the hub's store keep the British spelling: changing it
    // would change the sync protocol and need a migration.
    assert_eq!(LastRunOutcome::Canceled.wire_name(), "cancelled");
}

#[test]
fn progress_shows_only_while_its_operation_runs() {
    let running = [
        operation(2, ReportedOutcome::Succeeded),
        operation(1, ReportedOutcome::Running),
    ];
    assert_eq!(
        progress_shown(&running, Some(progress_of(1))),
        Some(progress_of(1))
    );
    // Its operation ended, or the hub heard nothing of it.
    assert_eq!(progress_shown(&running, Some(progress_of(2))), None);
    assert_eq!(progress_shown(&running, Some(progress_of(3))), None);
    assert_eq!(progress_shown(&running, None), None);
    assert_eq!(progress_shown(&[], Some(progress_of(1))), None);
}

/// A canceled operation's end, as its reports tell it, hides its progress
/// as any other end does.
#[test]
fn a_canceled_operations_progress_is_not_shown() {
    use crate::fleet::{AgentReport, Happening, OPERATIONS_SHOWN, latest_operations};

    let report = |happening, seconds| AgentReport {
        op_id: progress_of(1).op_id,
        happening,
        at: EpochSeconds::from_seconds(seconds),
        warnings: crate::fleet::WarningCounts::none(),
    };
    let reports = [
        report(Happening::Started, 100),
        report(Happening::Canceled, 160),
    ];
    let operations = latest_operations(&reports, OPERATIONS_SHOWN);
    assert_eq!(progress_shown(&operations, Some(progress_of(1))), None);
}

#[test]
fn a_last_run_is_told_at_its_end_else_its_start_else_when_it_was_queued() {
    let at = |second| Timestamp::from_second(second).unwrap();
    let queued = at(100);
    let run = |started, finished| {
        LastRun::of(&OperationStatus::Succeeded, queued, started, finished).map(|last| last.at)
    };
    assert_eq!(
        run(Some(at(200)), Some(at(300))),
        Some(EpochSeconds::from_seconds(300))
    );
    assert_eq!(
        run(Some(at(200)), None),
        Some(EpochSeconds::from_seconds(200))
    );
    assert_eq!(run(None, None), Some(EpochSeconds::from_seconds(100)));
    assert_eq!(
        LastRun::of(&OperationStatus::Queued, at(-1), None, None),
        None
    );
}

#[test]
fn a_last_run_stands_as_its_operation_does() {
    use crate::execution::FailureReason;
    for (status, outcome) in [
        (OperationStatus::Queued, LastRunOutcome::Queued),
        (OperationStatus::Running, LastRunOutcome::Running),
        (OperationStatus::Succeeded, LastRunOutcome::Succeeded),
        (
            OperationStatus::SucceededWithWarnings,
            LastRunOutcome::SucceededWithWarnings,
        ),
        (
            OperationStatus::Failed {
                reason: FailureReason::RepositoryNotFound,
            },
            LastRunOutcome::Failed,
        ),
        (OperationStatus::Canceled, LastRunOutcome::Canceled),
    ] {
        assert_eq!(LastRunOutcome::of(&status), outcome);
    }
}

fn condition(n: usize) -> RepositoryAttention {
    RepositoryAttention {
        repository: RepositoryAlias::parse(&format!("repository-{n}")).unwrap(),
        id: None,
        condition: crate::fleet::RepositoryCondition::PacksMissing,
        clears_here: n.is_multiple_of(2),
    }
}

/// A machine names its first repositories' conditions up to the cap, in
/// its order, and counts them all, so a condition it leaves out still
/// makes its repositories need attention on the hub (I11; #2235).
#[test]
fn a_report_names_the_first_conditions_up_to_their_cap_and_counts_them_all() {
    let all: Vec<_> = (0..MAX_CONDITIONS_REPORTED + 2).map(condition).collect();
    let report = PlansReport::of(vec![plan(1)]).with_conditions(all.clone());
    assert_eq!(
        report.conditions(),
        all.get(..MAX_CONDITIONS_REPORTED).unwrap()
    );
    assert_eq!(report.conditions_left_out(), 2);
    assert_eq!(
        report.conditions_total(),
        MAX_CONDITIONS_REPORTED as u64 + 2
    );
    assert_eq!(report.left_out(), 0, "a condition left out is no plan");

    let one = PlansReport::of(Vec::new()).with_conditions(vec![condition(1)]);
    assert_eq!(one.conditions(), [condition(1)]);
    assert_eq!(one.conditions_left_out(), 0);

    let none = PlansReport::of(vec![plan(1)]).with_conditions(Vec::new());
    assert_eq!(none.conditions(), []);
    assert_eq!(none.conditions_left_out(), 0);
    let bare = PlansReport::of(Vec::new());
    assert_eq!(
        (bare.conditions(), bare.conditions_left_out()),
        (&[][..], 0)
    );
}

/// A snapshot names at most the cap, and never fewer in all than it names;
/// one that names none but counts some needs attention all the same.
#[test]
fn a_snapshot_with_more_conditions_than_the_cap_or_its_total_is_refused() {
    let at_cap: Vec<_> = (0..MAX_CONDITIONS_REPORTED).map(condition).collect();
    let read = PlansReport::of(vec![plan(1)])
        .with_conditions_parts(at_cap.clone(), 9)
        .unwrap();
    assert_eq!(read.conditions(), at_cap.as_slice());
    assert_eq!(read.conditions_left_out(), 5);
    assert_eq!(read.conditions_total(), 9);
    assert_eq!(read.plans(), [plan(1)]);

    let exact = PlansReport::of(Vec::new())
        .with_conditions_parts(at_cap.clone(), 4)
        .unwrap();
    assert_eq!(exact.conditions_left_out(), 0);

    let counted_only = PlansReport::of(Vec::new())
        .with_conditions_parts(Vec::new(), 1)
        .unwrap();
    assert_eq!(counted_only.conditions(), []);
    assert_eq!(counted_only.conditions_left_out(), 1);

    let over: Vec<_> = (0..=MAX_CONDITIONS_REPORTED).map(condition).collect();
    assert_eq!(
        PlansReport::of(Vec::new()).with_conditions_parts(over, 99),
        None
    );
    assert_eq!(
        PlansReport::of(Vec::new()).with_conditions_parts(at_cap, 3),
        None
    );
}

/// A report too large for its message gives up its plans, never the
/// conditions it names or counts.
#[test]
fn leaving_out_the_last_plan_keeps_the_conditions() {
    let mut report = PlansReport::of(vec![plan(1)])
        .with_conditions((0..MAX_CONDITIONS_REPORTED + 1).map(condition).collect());
    assert!(report.leave_out_last());
    assert_eq!(report.conditions().len(), MAX_CONDITIONS_REPORTED);
    assert_eq!(report.conditions_left_out(), 1);
}
