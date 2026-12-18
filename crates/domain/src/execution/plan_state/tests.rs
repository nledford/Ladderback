use super::*;
use crate::execution::FailureReason;

use BackupEnd::{Failed, Succeeded, SucceededWithWarnings};
use ScheduleStanding::{OnTime, Overdue, Unscheduled};

#[test]
fn a_failed_last_backup_comes_before_everything_else() {
    for schedule in [Unscheduled, OnTime, Overdue] {
        assert_eq!(PlanState::of(schedule, Some(Failed)), PlanState::Failed);
    }
}

#[test]
fn an_overdue_plan_is_overdue_whatever_its_last_success_was() {
    assert_eq!(PlanState::of(Overdue, Some(Succeeded)), PlanState::Overdue);
    assert_eq!(
        PlanState::of(Overdue, Some(SucceededWithWarnings)),
        PlanState::Overdue
    );
    assert_eq!(PlanState::of(Overdue, None), PlanState::Overdue);
}

#[test]
fn warnings_come_before_a_plan_being_on_time_or_unscheduled() {
    for schedule in [Unscheduled, OnTime] {
        assert_eq!(
            PlanState::of(schedule, Some(SucceededWithWarnings)),
            PlanState::BackedUpWithWarnings
        );
    }
}

#[test]
fn a_plan_no_backup_of_which_ran_to_an_end_has_never_run_unless_overdue() {
    assert_eq!(PlanState::of(OnTime, None), PlanState::NeverRun);
    assert_eq!(PlanState::of(Unscheduled, None), PlanState::NeverRun);
}

#[test]
fn a_successful_plan_is_ok_on_a_schedule_and_unscheduled_without_one() {
    assert_eq!(PlanState::of(OnTime, Some(Succeeded)), PlanState::Ok);
    assert_eq!(
        PlanState::of(Unscheduled, Some(Succeeded)),
        PlanState::NoSchedule
    );
}

#[test]
fn only_a_backup_that_ran_to_an_end_has_an_end() {
    assert_eq!(BackupEnd::of(&OperationStatus::Succeeded), Some(Succeeded));
    assert_eq!(
        BackupEnd::of(&OperationStatus::SucceededWithWarnings),
        Some(SucceededWithWarnings)
    );
    for unended in [
        OperationStatus::Queued,
        OperationStatus::Running,
        OperationStatus::Canceled,
    ] {
        assert_eq!(BackupEnd::of(&unended), None, "{unended:?}");
    }
}

#[test]
fn a_failure_before_or_after_the_engine_started_is_an_end() {
    for reason in [
        FailureReason::DeadlinePassed,
        FailureReason::RepositoryConfigNotFound {
            detail: "no config file at the location".to_owned(),
        },
        FailureReason::EngineStartTimedOut,
        FailureReason::ConfigUnusable,
    ] {
        assert_eq!(
            BackupEnd::of(&OperationStatus::Failed {
                reason: reason.clone()
            }),
            Some(Failed),
            "{reason:?}"
        );
    }
}

#[test]
fn a_backup_that_gave_way_was_dropped_or_was_cut_off_by_a_stop_has_no_end() {
    for reason in [
        FailureReason::Superseded,
        FailureReason::PlanRemoved,
        FailureReason::PlanMoved,
        FailureReason::OwedRunMissed,
        FailureReason::DaemonStopped,
        FailureReason::DaemonShutDown,
    ] {
        assert_eq!(
            BackupEnd::of(&OperationStatus::Failed {
                reason: reason.clone()
            }),
            None,
            "{reason:?}"
        );
    }
}

#[test]
fn a_running_backup_comes_before_a_waiting_one() {
    use OperationStatus::{Queued, Running, Succeeded as Done};
    assert_eq!(
        PlanActivity::of([] as [&OperationStatus; 0]),
        PlanActivity::Idle
    );
    assert_eq!(PlanActivity::of([&Done]), PlanActivity::Idle);
    assert_eq!(PlanActivity::of([&Queued]), PlanActivity::Waiting);
    assert_eq!(PlanActivity::of([&Running]), PlanActivity::Running);
    assert_eq!(PlanActivity::of([&Queued, &Running]), PlanActivity::Running);
    assert_eq!(PlanActivity::of([&Running, &Queued]), PlanActivity::Running);
}
