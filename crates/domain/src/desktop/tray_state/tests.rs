use super::*;
use crate::Uuid;
use crate::desktop::builds::Older;

fn at(text: &str) -> Timestamp {
    text.parse().unwrap()
}

fn plan(id: &str) -> PlanId {
    PlanId::parse(id).unwrap()
}

fn alias(name: &str) -> RepositoryAlias {
    RepositoryAlias::parse(name).unwrap()
}

fn op(n: u128) -> OperationId {
    OperationId::from_uuid(Uuid::from_u128(n))
}

fn reading(id: &str, state: PlanState) -> PlanReading {
    PlanReading {
        plan: plan(id),
        state: Some(state),
    }
}

fn skipped(repository: &str, kind: ScheduledMaintenance) -> SkippedMaintenance {
    SkippedMaintenance {
        repository: alias(repository),
        kind,
    }
}

fn live(n: u128, kind: OperationKind, live: Live) -> LiveOperation {
    LiveOperation {
        operation: op(n),
        kind,
        live,
    }
}

/// A status with one plan backed up and on time, and nothing else.
fn status() -> DaemonStatus {
    DaemonStatus {
        plans: vec![reading("home", PlanState::Ok)],
        operations: Vec::new(),
        unreadable_repositories: Vec::new(),
        repository_attention: Vec::new(),
        skipped_maintenance: Vec::new(),
        full_disk_access: None,
        review_at: None,
    }
}

fn state(status: &DaemonStatus) -> TrayState {
    TrayState::of(status, &BTreeMap::new())
}

fn outcome(status: &DaemonStatus) -> Outcome {
    state(status).outcome
}

#[test]
fn an_operation_shows_as_the_work_it_does() {
    use OperationKind as K;
    assert_eq!(RunKind::of(K::Backup), Some(RunKind::Backup));
    for kind in [K::Forget, K::Prune, K::Check, K::Adopt] {
        assert_eq!(RunKind::of(kind), Some(RunKind::Maintenance), "{kind:?}");
    }
    assert_eq!(RunKind::of(K::Restore), Some(RunKind::Restore));
    for kind in [K::Download, K::Init, K::Identify, K::Ls, K::Fake] {
        assert_eq!(RunKind::of(kind), None, "{kind:?}");
    }
}

#[test]
fn the_tray_covers_this_machine() {
    assert_eq!(state(&status()).scope, Scope::ThisMachine);
    assert_eq!(
        TrayState::cant_read(CantRead::Stopped).scope,
        Scope::ThisMachine
    );
}

#[test]
fn with_nothing_queued_or_running_the_tray_is_idle() {
    assert_eq!(state(&status()).activity, Activity::Idle);
}

#[test]
fn a_queued_backup_maintenance_or_restore_is_waiting() {
    let mut status = status();
    status.operations = vec![
        live(1, OperationKind::Backup, Live::Queued),
        live(2, OperationKind::Download, Live::Queued),
        live(3, OperationKind::Prune, Live::Queued),
        live(4, OperationKind::Restore, Live::Queued),
    ];
    assert_eq!(
        state(&status).activity,
        Activity::Waiting {
            queued: vec![
                Queued {
                    operation: op(1),
                    kind: RunKind::Backup
                },
                Queued {
                    operation: op(3),
                    kind: RunKind::Maintenance
                },
                Queued {
                    operation: op(4),
                    kind: RunKind::Restore
                },
            ]
        }
    );
}

#[test]
fn only_work_the_tray_shows_makes_it_wait_or_run() {
    let mut status = status();
    status.operations = vec![
        live(1, OperationKind::Download, Live::Running),
        live(2, OperationKind::Ls, Live::Queued),
    ];
    assert_eq!(state(&status).activity, Activity::Idle);
}

#[test]
fn running_work_comes_before_waiting_work_with_its_progress() {
    let mut status = status();
    status.operations = vec![
        live(1, OperationKind::Backup, Live::Queued),
        live(2, OperationKind::Check, Live::Running),
        live(3, OperationKind::Backup, Live::Running),
        live(4, OperationKind::Download, Live::Running),
    ];
    let progress = BTreeMap::from([
        (
            op(3),
            Progress {
                done: 40,
                total: Some(100),
                unit: ProgressUnit::Bytes,
            },
        ),
        (
            op(9),
            Progress {
                done: 1,
                total: None,
                unit: ProgressUnit::Count,
            },
        ),
    ]);
    assert_eq!(
        TrayState::of(&status, &progress).activity,
        Activity::Running {
            runs: vec![
                Run {
                    operation: op(2),
                    kind: RunKind::Maintenance,
                    progress: None
                },
                Run {
                    operation: op(3),
                    kind: RunKind::Backup,
                    progress: Some(Progress {
                        done: 40,
                        total: Some(100),
                        unit: ProgressUnit::Bytes,
                    })
                },
            ]
        }
    );
}

#[test]
fn no_plans_is_nothing_set_up_yet() {
    let mut status = status();
    status.plans.clear();
    assert_eq!(outcome(&status), Outcome::NothingSetUp);
}

#[test]
fn plans_that_backed_up_or_never_ran_need_nothing() {
    let mut status = status();
    status.plans = vec![
        reading("home", PlanState::Ok),
        reading("photos", PlanState::NeverRun),
        reading("music", PlanState::NoSchedule),
    ];
    assert_eq!(outcome(&status), Outcome::None);
}

#[test]
fn failed_plans_are_named_and_come_before_everything_but_cant_read() {
    let mut status = status();
    status.plans = vec![
        reading("home", PlanState::Failed),
        reading("music", PlanState::Overdue),
        reading("photos", PlanState::Failed),
        reading("mail", PlanState::BackedUpWithWarnings),
    ];
    status.full_disk_access = Some(FullDiskAccess::Missing);
    status.unreadable_repositories = vec![alias("nas")];
    status.repository_attention = vec![alias("nas")];
    assert_eq!(
        outcome(&status),
        Outcome::Failed {
            plans: vec![plan("home"), plan("photos")]
        }
    );
}

#[test]
fn every_reason_to_need_attention_is_listed_in_order() {
    let mut status = status();
    status.plans = vec![
        reading("home", PlanState::Overdue),
        reading("mail", PlanState::BackedUpWithWarnings),
        reading("photos", PlanState::Overdue),
    ];
    status.full_disk_access = Some(FullDiskAccess::Missing);
    status.unreadable_repositories = vec![alias("nas"), alias("usb")];
    status.repository_attention = vec![alias("cloud")];
    status.skipped_maintenance = vec![
        skipped("nas", ScheduledMaintenance::Check),
        skipped("nas", ScheduledMaintenance::Prune),
    ];
    assert_eq!(
        outcome(&status),
        Outcome::NeedsAttention {
            reasons: vec![
                Attention::FullDiskAccessMissing,
                Attention::RepositoryUnreadable(alias("nas")),
                Attention::RepositoryUnreadable(alias("usb")),
                Attention::RepositoryNeedsAttention(alias("cloud")),
                Attention::Overdue(plan("home")),
                Attention::Overdue(plan("photos")),
                Attention::MaintenanceSkipped(skipped("nas", ScheduledMaintenance::Check)),
                Attention::MaintenanceSkipped(skipped("nas", ScheduledMaintenance::Prune)),
            ]
        }
    );
}

#[test]
fn each_reason_alone_needs_attention() {
    let needs = |reason: Attention| Outcome::NeedsAttention {
        reasons: vec![reason],
    };

    let mut missing = status();
    missing.full_disk_access = Some(FullDiskAccess::Missing);
    assert_eq!(outcome(&missing), needs(Attention::FullDiskAccessMissing));

    let mut unreadable = status();
    unreadable.unreadable_repositories = vec![alias("nas")];
    assert_eq!(
        outcome(&unreadable),
        needs(Attention::RepositoryUnreadable(alias("nas")))
    );

    let mut attention = status();
    attention.repository_attention = vec![alias("nas")];
    assert_eq!(
        outcome(&attention),
        needs(Attention::RepositoryNeedsAttention(alias("nas")))
    );

    let mut overdue = status();
    overdue.plans = vec![reading("home", PlanState::Overdue)];
    assert_eq!(outcome(&overdue), needs(Attention::Overdue(plan("home"))));

    let mut skips = status();
    skips.skipped_maintenance = vec![skipped("nas", ScheduledMaintenance::Prune)];
    assert_eq!(
        outcome(&skips),
        needs(Attention::MaintenanceSkipped(skipped(
            "nas",
            ScheduledMaintenance::Prune
        )))
    );
}

#[test]
fn a_plan_in_a_state_the_tray_doesnt_know_is_a_plan_with_no_outcome() {
    let mut status = status();
    status.plans = vec![PlanReading {
        plan: plan("home"),
        state: None,
    }];
    assert_eq!(outcome(&status), Outcome::None, "never nothing set up yet");
    status
        .plans
        .push(reading("photos", PlanState::BackedUpWithWarnings));
    assert_eq!(
        outcome(&status),
        Outcome::Warnings {
            plans: vec![plan("photos")]
        }
    );
}

#[test]
fn full_disk_access_needs_attention_only_when_missing() {
    for found in [
        None,
        Some(FullDiskAccess::Granted),
        Some(FullDiskAccess::Unknown),
    ] {
        let mut status = status();
        status.full_disk_access = found;
        assert_eq!(outcome(&status), Outcome::None, "{found:?}");
    }
}

#[test]
fn attention_comes_before_nothing_set_up_yet() {
    let mut status = status();
    status.plans.clear();
    status.full_disk_access = Some(FullDiskAccess::Missing);
    assert_eq!(
        outcome(&status),
        Outcome::NeedsAttention {
            reasons: vec![Attention::FullDiskAccessMissing]
        }
    );
}

#[test]
fn plans_backed_up_with_warnings_are_named() {
    let mut status = status();
    status.plans = vec![
        reading("home", PlanState::BackedUpWithWarnings),
        reading("photos", PlanState::Ok),
        reading("mail", PlanState::BackedUpWithWarnings),
    ];
    assert_eq!(
        outcome(&status),
        Outcome::Warnings {
            plans: vec![plan("home"), plan("mail")]
        }
    );
}

#[test]
fn the_outcome_and_the_activity_are_independent() {
    let mut status = status();
    status.plans = vec![reading("home", PlanState::Failed)];
    status.operations = vec![live(1, OperationKind::Backup, Live::Running)];
    let state = state(&status);
    assert!(matches!(state.activity, Activity::Running { .. }));
    assert_eq!(
        state.outcome,
        Outcome::Failed {
            plans: vec![plan("home")]
        }
    );
}

#[test]
fn the_state_is_reviewed_when_the_status_says() {
    let mut status = status();
    status.review_at = Some(at("2027-01-15T13:00:00Z"));
    assert_eq!(state(&status).review_at, Some(at("2027-01-15T13:00:00Z")));
}

#[test]
fn a_daemon_that_cant_be_read_is_an_outcome_of_its_own_and_idle() {
    for why in [
        CantRead::Stopped,
        CantRead::NoAccess,
        CantRead::DifferentBuild { older: Older::Tray },
    ] {
        let state = TrayState::cant_read(why);
        assert_eq!(state.outcome, Outcome::CantRead(why));
        assert_eq!(state.activity, Activity::Idle);
        assert_eq!(state.review_at, None);
    }
    let since = at("2027-01-15T12:00:00Z");
    assert_eq!(
        TrayState::cant_read(CantRead::Starting { since }).review_at,
        Some(at("2027-01-15T12:01:00Z"))
    );
}
