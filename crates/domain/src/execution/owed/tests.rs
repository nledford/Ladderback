use super::*;
use crate::access::api_token::{ApiTokenId, ApiTokenLabel};
use crate::execution::refusal::SettingRefusal;
use crate::execution::{OperationStatus, Transition, TurnRefusal};
use crate::planning::CronExpression;
use crate::{PlanId, RepositoryAlias, RepositoryId, Uuid};

fn at(text: &str) -> Timestamp {
    text.parse().unwrap()
}

fn nightly() -> Schedule {
    Schedule::new(CronExpression::parse("0 3 * * *").unwrap())
}

fn target() -> Target {
    Target {
        plan: Some(PlanId::parse("home").unwrap()),
        repository: Some(RepositoryId::parse(&"ab".repeat(32)).unwrap()),
    }
}

fn id() -> OperationId {
    OperationId::from_uuid(Uuid::from_u128(42))
}

/// The triggers of runs the schedule started, the owed run's apart.
fn scheduled() -> [Trigger; 3] {
    [Trigger::Schedule, Trigger::CatchUp, Trigger::Retry]
}

/// The triggers of runs someone asked for.
fn asked() -> [Trigger; 4] {
    [
        Trigger::Manual,
        Trigger::Hub { asked_by: None },
        Trigger::Mcp,
        Trigger::ApiToken {
            id: ApiTokenId::from_bytes(&[7; crate::access::TOKEN_BYTES]),
            label: ApiTokenLabel::new("nightly-mcp".to_owned()).unwrap(),
        },
    ]
}

/// Every failure reason, with the report I8 gives it.
fn every_reason() -> Vec<(FailureReason, FailureReport)> {
    use FailureReason as Why;
    use FailureReport::{CutOff, Failed, Missed, Withdrawn};
    let alias = RepositoryAlias::parse("nas").unwrap();
    vec![
        (Why::EngineUnavailable { detail: "x".into() }, Failed),
        (Why::JobRejected { detail: "x".into() }, Failed),
        (Why::EngineExited { exit_code: None }, Failed),
        (Why::EngineFailed { detail: "x".into() }, Failed),
        (
            Why::ProtocolViolated {
                transition: Transition::Start,
            },
            Failed,
        ),
        (Why::DeadlinePassed, Failed),
        (Why::RepositoryExists, Failed),
        (Why::RepositoryReplaced, Failed),
        (Why::RepositoryNotFound, Failed),
        (Why::RepositoryConfigNotFound { detail: "x".into() }, Failed),
        (Why::CredentialsRefused { half: None }, Failed),
        (Why::EngineStartTimedOut, Failed),
        (Why::EngineExitTimedOut, Failed),
        (
            Why::HookFailed {
                hook: None,
                ended: None,
            },
            Failed,
        ),
        (
            Why::SecretsTooLargeToMask {
                field: None,
                limit: 1,
            },
            Failed,
        ),
        (Why::DaemonStopped, CutOff),
        (Why::DaemonShutDown, CutOff),
        (Why::Superseded, Withdrawn),
        (Why::PlanRemoved, Withdrawn),
        (Why::PlanMoved, Withdrawn),
        (Why::OwedRunMissed, Missed),
        (Why::ConfigUnusable, Failed),
        (Why::KeyFilesNotLeftOut, Failed),
        (Why::NoLocationUsable, Failed),
        (Why::RestoreTargetUnwritable, Failed),
        (
            Why::IndexIncomplete {
                detail: String::new(),
            },
            Failed,
        ),
        (
            Why::DataAwaitingRecovery {
                detail: String::new(),
            },
            Failed,
        ),
        (
            Why::PruneRefusedDamaged {
                detail: String::new(),
            },
            Failed,
        ),
        (
            Why::PruneRefusedPackMissing {
                what: crate::execution::PackFault::Size,
                pack: String::new(),
                detail: String::new(),
            },
            Failed,
        ),
        (Why::NoLocationRuleHolds, Failed),
        (Why::PasswordNotAccepted, Failed),
        (
            Why::SecretRefused {
                field: "password".into(),
                refusal: SettingRefusal::SecretMissing {
                    source: "env:X".into(),
                },
            },
            Failed,
        ),
        (Why::LeaseLapsed, Failed),
        (Why::DeletionUnanswered, Failed),
        (
            Why::TurnRefused(TurnRefusal::RepositoryUnknown { alias }),
            Failed,
        ),
    ]
}

/// I8: each way a backup can fail is reported one way, and only the stop's
/// and the crash's are owed a run.
#[test]
fn each_failure_reason_is_reported_one_way() {
    for (reason, report) in every_reason() {
        assert_eq!(reason.report(), report, "{reason:?}");
    }
}

#[test]
fn a_scheduled_backup_a_stop_or_a_crash_cut_off_is_owed() {
    for trigger in scheduled() {
        for reason in [FailureReason::DaemonShutDown, FailureReason::DaemonStopped] {
            assert!(
                OwedRun::owed(OperationKind::Backup, &trigger, &reason),
                "{trigger:?} {reason:?}"
            );
        }
    }
}

#[test]
fn a_backup_that_failed_otherwise_is_owed_nothing() {
    let triggers = scheduled().into_iter().chain([Trigger::Owed]);
    for trigger in triggers {
        for (reason, report) in every_reason() {
            if report != FailureReport::CutOff {
                assert!(
                    !OwedRun::owed(OperationKind::Backup, &trigger, &reason),
                    "{trigger:?} {reason:?}"
                );
            }
        }
    }
}

#[test]
fn a_backup_someone_asked_for_is_owed_nothing() {
    for trigger in asked() {
        for reason in [FailureReason::DaemonShutDown, FailureReason::DaemonStopped] {
            assert!(
                !OwedRun::owed(OperationKind::Backup, &trigger, &reason),
                "{trigger:?} {reason:?}"
            );
        }
    }
}

/// An orderly stop owes an owed run again, its next scheduled run bounding
/// it; a crash doesn't, so a crash loop never runs a backup without end.
#[test]
fn an_owed_run_a_stop_cut_off_is_owed_again_and_one_a_crash_did_is_not() {
    let backup = OperationKind::Backup;
    assert!(OwedRun::owed(
        backup,
        &Trigger::Owed,
        &FailureReason::DaemonShutDown
    ));
    assert!(!OwedRun::owed(
        backup,
        &Trigger::Owed,
        &FailureReason::DaemonStopped
    ));
}

#[test]
fn only_a_backup_is_owed() {
    for kind in [
        OperationKind::Fake,
        OperationKind::Identify,
        OperationKind::Init,
        OperationKind::Forget,
        OperationKind::Adopt,
        OperationKind::Prune,
        OperationKind::Check,
        OperationKind::Ls,
        OperationKind::Restore,
        OperationKind::Download,
    ] {
        assert!(
            !OwedRun::owed(kind, &Trigger::Schedule, &FailureReason::DaemonShutDown),
            "{kind:?}"
        );
    }
}

#[test]
fn the_owed_run_is_a_queued_backup_of_the_same_plan_and_repository() {
    let owed = OwedRun::of(
        OperationKind::Backup,
        &Trigger::Retry,
        &target(),
        &FailureReason::DaemonStopped,
        id,
        at("2026-06-10T03:10Z"),
    )
    .expect("a cut-off scheduled backup is owed a run");
    assert_eq!(owed.id(), id());
    assert_eq!(owed.kind(), OperationKind::Backup);
    assert_eq!(owed.trigger(), &Trigger::Owed);
    assert_eq!(owed.target(), &target());
    assert_eq!(owed.status(), &OperationStatus::Queued);
    assert_eq!(owed.queued_at(), at("2026-06-10T03:10Z"));
}

#[test]
fn no_run_is_queued_for_what_is_owed_nothing_or_names_no_plan() {
    let never = || -> OperationId { panic!("no ID is made for a run not owed") };
    assert_eq!(
        OwedRun::of(
            OperationKind::Backup,
            &Trigger::Manual,
            &target(),
            &FailureReason::DaemonStopped,
            never,
            at("2026-06-10T03:10Z"),
        ),
        None
    );
    let planless = Target {
        plan: None,
        ..target()
    };
    assert_eq!(
        OwedRun::of(
            OperationKind::Backup,
            &Trigger::Schedule,
            &planless,
            &FailureReason::DaemonStopped,
            never,
            at("2026-06-10T03:10Z"),
        ),
        None
    );
}

#[test]
fn an_owed_run_runs_before_the_plan_s_next_scheduled_run() {
    let now = at("2026-06-10T03:12Z");
    let schedule = nightly();
    assert_eq!(
        OwedRun::fate(Some(&schedule), Some(at("2026-06-11T03:00Z")), now),
        Ok(())
    );
    assert_eq!(OwedRun::fate(Some(&schedule), None, now), Ok(()));
}

#[test]
fn an_owed_run_the_next_scheduled_run_came_before_is_missed() {
    let schedule = nightly();
    for next in ["2026-06-11T03:00Z", "2026-06-11T04:00Z"] {
        assert_eq!(
            OwedRun::fate(Some(&schedule), Some(at(next)), at("2026-06-11T04:00Z")),
            Err(OwedMissed::NextRunFirst),
            "{next}"
        );
    }
}

#[test]
fn an_owed_run_of_a_plan_that_does_not_catch_up_is_missed() {
    let schedule = nightly().with_catch_up(false);
    assert_eq!(
        OwedRun::fate(
            Some(&schedule),
            Some(at("2026-06-11T03:00Z")),
            at("2026-06-10T03:12Z")
        ),
        Err(OwedMissed::NoCatchUp)
    );
}

#[test]
fn an_owed_run_of_a_plan_with_no_schedule_any_more_is_missed() {
    assert_eq!(
        OwedRun::fate(None, None, at("2026-06-10T03:12Z")),
        Err(OwedMissed::Unscheduled)
    );
}
