use super::*;
use crate::RepositoryAlias;
use crate::execution::skipped::SkipReason;
use crate::fleet::{EpochSeconds, LastRun};
use crate::planning::ScheduledMaintenance;

fn at(text: &str) -> Timestamp {
    text.parse().unwrap()
}

fn id(name: &str) -> PlanId {
    PlanId::parse(name).unwrap()
}

const NOW: &str = "2027-01-15T12:00:00Z";

fn scheduled(name: &str, overdue_at: &str, last_success: Option<&str>) -> CoveredPlan {
    CoveredPlan {
        plan: id(name),
        cadence: PlanCadence::Scheduled {
            overdue_at: Some(at(overdue_at)),
        },
        last: last_success.map(|_| LastRunOutcome::Succeeded),
        last_success: last_success.map(at),
    }
}

fn unscheduled(name: &str, last_success: Option<&str>) -> CoveredPlan {
    CoveredPlan {
        plan: id(name),
        cadence: PlanCadence::Unscheduled,
        last: last_success.map(|_| LastRunOutcome::Succeeded),
        last_success: last_success.map(at),
    }
}

fn planned(name: &str, next_run: &str) -> CoveredPlan {
    CoveredPlan {
        plan: id(name),
        cadence: PlanCadence::Planned {
            next_run: at(next_run),
        },
        last: Some(LastRunOutcome::Succeeded),
        last_success: Some(at("2027-01-15T10:00:00Z")),
    }
}

fn with_last(mut plan: CoveredPlan, last: LastRunOutcome) -> CoveredPlan {
    plan.last = Some(last);
    plan
}

fn skip() -> ReportedSkips {
    ReportedSkips {
        repository: RepositoryAlias::parse("nas").unwrap(),
        kind: ScheduledMaintenance::Check,
        reason: SkipReason::RunGoing,
        skipped_at: EpochSeconds::from_seconds(1_800_000_000),
    }
}

fn of(plans: &[CoveredPlan], now: &str) -> Coverage {
    coverage(
        &CoveredMachine {
            approved_at: Some(at("2027-01-01T00:00:00Z")),
            online: true,
            plans: Some(plans),
            skips: &[],
        },
        at(now),
    )
}

#[test]
fn a_machine_that_hasnt_reported_is_given_fifteen_minutes_from_its_approval() {
    let machine = |approved_at| CoveredMachine {
        approved_at: Some(at(approved_at)),
        online: true,
        plans: None,
        skips: &[],
    };
    let waiting = coverage(&machine("2027-01-15T11:45:01Z"), at(NOW));
    assert_eq!(waiting.attention, None);
    assert_eq!(waiting.review_at, Some(at("2027-01-15T12:00:01Z")));
    assert_eq!(waiting.last_good_backup, None);
    let late = coverage(&machine("2027-01-15T11:45:00Z"), at(NOW));
    assert_eq!(late.attention, Some(Attention::NotReported));
    assert_eq!(late.review_at, None);
}

#[test]
fn the_hub_itself_unreported_needs_attention_at_once() {
    let hub = CoveredMachine {
        approved_at: None,
        online: true,
        plans: None,
        skips: &[],
    };
    assert_eq!(
        coverage(&hub, at(NOW)).attention,
        Some(Attention::NotReported)
    );
}

#[test]
fn a_machine_that_reported_no_plans_needs_attention() {
    let answer = of(&[], NOW);
    assert_eq!(answer.attention, Some(Attention::NoPlans));
    assert_eq!(answer.last_good_backup, None);
}

#[test]
fn a_scheduled_plan_never_backed_up_is_held_off_until_it_is_overdue() {
    let plans = [scheduled("photos", "2027-01-15T12:00:01Z", None)];
    let early = of(&plans, NOW);
    assert_eq!(early.attention, None);
    assert_eq!(early.review_at, Some(at("2027-01-15T12:00:01Z")));
    assert_eq!(
        of(&plans, "2027-01-15T12:00:01Z").attention,
        Some(Attention::NoBackupYet {
            plan: id("photos"),
            scheduled: true
        })
    );
}

#[test]
fn a_scheduled_plan_is_overdue_from_its_instant_on() {
    let plans = [scheduled(
        "photos",
        "2027-01-15T12:00:00Z",
        Some("2027-01-15T10:00:00Z"),
    )];
    assert_eq!(of(&plans, "2027-01-15T11:59:59Z").attention, None);
    assert_eq!(
        of(&plans, NOW).attention,
        Some(Attention::Overdue {
            plan: id("photos"),
            last_success: at("2027-01-15T10:00:00Z"),
            scheduled: true
        })
    );
}

#[test]
fn a_schedule_with_no_moment_left_is_never_overdue() {
    let plans = [CoveredPlan {
        cadence: PlanCadence::Scheduled { overdue_at: None },
        ..scheduled("photos", NOW, None)
    }];
    let answer = of(&plans, NOW);
    assert_eq!(answer.attention, None);
    assert_eq!(answer.review_at, None);
}

#[test]
fn a_plans_own_run_holds_it_off_until_it_ends() {
    for last in [LastRunOutcome::Queued, LastRunOutcome::Running] {
        let plans = [with_last(
            scheduled("photos", "2027-01-15T11:00:00Z", None),
            last,
        )];
        let answer = of(&plans, NOW);
        assert_eq!(answer.attention, None, "{last:?}");
        assert_eq!(answer.review_at, None, "{last:?}");
    }
    for last in [
        LastRunOutcome::Canceled,
        LastRunOutcome::SucceededWithWarnings,
    ] {
        let plans = [with_last(
            scheduled("photos", "2027-01-15T11:00:00Z", None),
            last,
        )];
        assert!(of(&plans, NOW).attention.is_some(), "{last:?}");
    }
}

/// A run reported by a machine that has since gone away may never end, so
/// it holds its plan off only while the machine is online.
#[test]
fn an_offline_machines_run_doesnt_hold_its_plan_off() {
    for last in [LastRunOutcome::Queued, LastRunOutcome::Running] {
        let plans = [with_last(
            scheduled("photos", "2027-01-15T11:00:00Z", None),
            last,
        )];
        let answer = coverage(
            &CoveredMachine {
                approved_at: None,
                online: false,
                plans: Some(&plans),
                skips: &[],
            },
            at(NOW),
        );
        assert_eq!(
            answer.attention,
            Some(Attention::NoBackupYet {
                plan: id("photos"),
                scheduled: true
            }),
            "{last:?}"
        );
    }
}

#[test]
fn the_overdue_plan_named_is_the_one_backed_up_longest_ago() {
    let plans = [
        scheduled(
            "documents",
            "2027-01-15T11:00:00Z",
            Some("2027-01-14T09:00:00Z"),
        ),
        scheduled(
            "photos",
            "2027-01-15T11:30:00Z",
            Some("2027-01-14T08:00:00Z"),
        ),
        scheduled(
            "music",
            "2027-01-15T11:40:00Z",
            Some("2027-01-14T08:30:00Z"),
        ),
    ];
    assert_eq!(
        of(&plans, NOW).attention,
        Some(Attention::Overdue {
            plan: id("photos"),
            last_success: at("2027-01-14T08:00:00Z"),
            scheduled: true
        })
    );
}

#[test]
fn of_two_overdue_plans_backed_up_at_once_the_first_is_named() {
    let plans = [
        scheduled(
            "documents",
            "2027-01-15T11:00:00Z",
            Some("2027-01-14T09:00:00Z"),
        ),
        scheduled(
            "photos",
            "2027-01-15T11:00:00Z",
            Some("2027-01-14T09:00:00Z"),
        ),
    ];
    assert!(matches!(
        of(&plans, NOW).attention,
        Some(Attention::Overdue { plan, .. }) if plan == id("documents")
    ));
}

#[test]
fn no_backup_yet_comes_before_overdue_and_names_the_first_such_plan() {
    let plans = [
        scheduled(
            "documents",
            "2027-01-15T11:00:00Z",
            Some("2027-01-14T09:00:00Z"),
        ),
        scheduled("photos", "2027-01-15T11:00:00Z", None),
        scheduled("music", "2027-01-15T11:00:00Z", None),
    ];
    assert_eq!(
        of(&plans, NOW).attention,
        Some(Attention::NoBackupYet {
            plan: id("photos"),
            scheduled: true
        })
    );
}

#[test]
fn a_failed_last_run_comes_first_counted_or_not() {
    let plans = [
        scheduled("documents", "2027-01-15T11:00:00Z", None),
        with_last(
            unscheduled("photos", Some("2027-01-10T00:00:00Z")),
            LastRunOutcome::Failed,
        ),
        with_last(unscheduled("music", None), LastRunOutcome::Failed),
    ];
    assert_eq!(
        of(&plans, NOW).attention,
        Some(Attention::Failed { plan: id("photos") })
    );
}

#[test]
fn unscheduled_plans_beside_a_scheduled_one_dont_count() {
    let plans = [
        scheduled(
            "documents",
            "2027-01-16T00:00:00Z",
            Some("2027-01-15T02:00:00Z"),
        ),
        unscheduled("before-upgrade", None),
    ];
    let answer = of(&plans, NOW);
    assert_eq!(answer.attention, None);
    assert_eq!(
        answer.last_good_backup,
        Some(LastGoodBackup {
            plan: id("documents"),
            at: Some(at("2027-01-15T02:00:00Z")),
            named: false
        })
    );
}

#[test]
fn with_nothing_scheduled_a_plan_never_backed_up_has_no_grace() {
    let plans = [unscheduled("photos", None)];
    assert_eq!(
        of(&plans, NOW).attention,
        Some(Attention::NoBackupYet {
            plan: id("photos"),
            scheduled: false
        })
    );
}

#[test]
fn with_nothing_scheduled_each_plan_is_held_to_seven_days() {
    let plans = [unscheduled("photos", Some("2027-01-08T12:00:01Z"))];
    let within = of(&plans, NOW);
    assert_eq!(within.attention, None);
    assert_eq!(within.review_at, Some(at("2027-01-15T12:00:01Z")));
    assert_eq!(
        of(&plans, "2027-01-15T12:00:01Z").attention,
        Some(Attention::Overdue {
            plan: id("photos"),
            last_success: at("2027-01-08T12:00:01Z"),
            scheduled: false
        })
    );
}

#[test]
fn a_plan_of_a_machine_before_the_rule_is_past_due_five_minutes_after_its_next_run() {
    let plans = [planned("photos", "2027-01-15T11:55:01Z")];
    let early = of(&plans, NOW);
    assert_eq!(early.attention, None);
    assert_eq!(early.review_at, Some(at("2027-01-15T12:00:01Z")));
    assert_eq!(
        of(&plans, "2027-01-15T12:00:01Z").attention,
        Some(Attention::PastDue {
            plan: id("photos"),
            due: at("2027-01-15T11:55:01Z")
        })
    );
}

#[test]
fn past_due_names_the_earliest_run() {
    let plans = [
        planned("documents", "2027-01-15T11:00:00Z"),
        planned("photos", "2027-01-15T10:00:00Z"),
        planned("music", "2027-01-15T10:30:00Z"),
    ];
    assert!(matches!(
        of(&plans, NOW).attention,
        Some(Attention::PastDue { plan, .. }) if plan == id("photos")
    ));
    let tied = [
        planned("photos", "2027-01-15T10:00:00Z"),
        planned("documents", "2027-01-15T10:00:00Z"),
    ];
    assert!(matches!(
        of(&tied, NOW).attention,
        Some(Attention::PastDue { plan, .. }) if plan == id("photos")
    ));
}

#[test]
fn past_due_waits_while_an_online_machine_runs_anything_but_not_offline() {
    let plans = [
        planned("photos", "2027-01-15T11:00:00Z"),
        with_last(
            unscheduled("documents", Some("2027-01-15T10:00:00Z")),
            LastRunOutcome::Running,
        ),
    ];
    assert_eq!(of(&plans, NOW).attention, None);
    let offline = coverage(
        &CoveredMachine {
            approved_at: None,
            online: false,
            plans: Some(&plans),
            skips: &[],
        },
        at(NOW),
    );
    assert!(matches!(offline.attention, Some(Attention::PastDue { .. })));
}

#[test]
fn overdue_comes_before_past_due() {
    let plans = [
        planned("photos", "2027-01-15T10:00:00Z"),
        scheduled(
            "documents",
            "2027-01-15T11:00:00Z",
            Some("2027-01-14T09:00:00Z"),
        ),
    ];
    assert!(matches!(
        of(&plans, NOW).attention,
        Some(Attention::Overdue { .. })
    ));
}

#[test]
fn skipped_maintenance_is_the_last_reason() {
    let covered = [scheduled(
        "photos",
        "2027-01-16T00:00:00Z",
        Some("2027-01-15T10:00:00Z"),
    )];
    let overdue = [scheduled(
        "photos",
        "2027-01-15T11:00:00Z",
        Some("2027-01-14T10:00:00Z"),
    )];
    let skips = [skip()];
    let machine = |plans| CoveredMachine {
        approved_at: None,
        online: true,
        plans: Some(plans),
        skips: &skips,
    };
    assert_eq!(
        coverage(&machine(&covered), at(NOW)).attention,
        Some(Attention::Skipped(skip()))
    );
    assert!(matches!(
        coverage(&machine(&overdue), at(NOW)).attention,
        Some(Attention::Overdue { .. })
    ));
}

#[test]
fn the_last_good_backup_is_the_oldest_counted_one() {
    let plans = [
        scheduled(
            "documents",
            "2027-01-16T00:00:00Z",
            Some("2027-01-15T09:00:00Z"),
        ),
        scheduled(
            "photos",
            "2027-01-16T00:00:00Z",
            Some("2027-01-15T08:00:00Z"),
        ),
        scheduled(
            "music",
            "2027-01-16T00:00:00Z",
            Some("2027-01-15T08:30:00Z"),
        ),
    ];
    assert_eq!(
        of(&plans, NOW).last_good_backup,
        Some(LastGoodBackup {
            plan: id("photos"),
            at: Some(at("2027-01-15T08:00:00Z")),
            named: true
        })
    );
}

#[test]
fn the_last_good_backup_is_none_yet_while_a_counted_plan_has_none() {
    let plans = [
        scheduled(
            "documents",
            "2027-01-16T00:00:00Z",
            Some("2027-01-14T09:00:00Z"),
        ),
        scheduled("photos", "2027-01-16T00:00:00Z", None),
    ];
    assert_eq!(
        of(&plans, NOW).last_good_backup,
        Some(LastGoodBackup {
            plan: id("photos"),
            at: None,
            named: true
        })
    );
}

#[test]
fn the_answer_is_reviewed_at_the_earliest_instant_still_to_come() {
    let plans = [
        scheduled(
            "documents",
            "2027-01-15T14:00:00Z",
            Some("2027-01-15T10:00:00Z"),
        ),
        scheduled(
            "photos",
            "2027-01-15T13:00:00Z",
            Some("2027-01-15T10:00:00Z"),
        ),
        scheduled(
            "music",
            "2027-01-15T13:30:00Z",
            Some("2027-01-15T10:00:00Z"),
        ),
    ];
    assert_eq!(of(&plans, NOW).review_at, Some(at("2027-01-15T13:00:00Z")));
}

#[test]
fn an_instant_past_the_last_time_never_comes() {
    let plans = [unscheduled("photos", Some(&Timestamp::MAX.to_string()))];
    let answer = of(&plans, NOW);
    assert_eq!(answer.attention, None);
    assert_eq!(answer.review_at, None);
}

/// The instant `seconds` after 1970 names.
fn instant(seconds: u64) -> Timestamp {
    Timestamp::from_second(i64::try_from(seconds).unwrap()).unwrap()
}

/// The plan "photos" as its machine told its hub, never run.
fn reported(overdue: Option<OverdueAt>, next_run: Option<u64>) -> ReportedPlan {
    ReportedPlan {
        plan: id("photos"),
        last: None,
        last_success: None,
        next_run: next_run.map(EpochSeconds::from_seconds),
        overdue,
    }
}

#[test]
fn a_reported_plan_is_scheduled_when_its_machine_tells_when_it_becomes_overdue() {
    let told = OverdueAt::At(EpochSeconds::from_seconds(1_800_007_200));
    assert_eq!(
        PlanCadence::reported(&reported(Some(told), Some(1_800_003_600))),
        PlanCadence::Scheduled {
            overdue_at: Some(instant(1_800_007_200))
        }
    );
    // A schedule with no moment left still counts, and is never overdue,
    // where a plan without one wouldn't count beside a scheduled one.
    assert_eq!(
        PlanCadence::reported(&reported(Some(OverdueAt::Never), None)),
        PlanCadence::Scheduled { overdue_at: None }
    );
}

/// A machine before decision 198 tells only a plan's next run, which keeps
/// decision 175's rule; a plan it tells none of reads as unscheduled.
#[test]
fn an_older_machines_plan_is_planned_by_its_next_run_or_else_unscheduled() {
    assert_eq!(
        PlanCadence::reported(&reported(None, Some(1_800_003_600))),
        PlanCadence::Planned {
            next_run: instant(1_800_003_600)
        }
    );
    assert_eq!(
        PlanCadence::reported(&reported(None, None)),
        PlanCadence::Unscheduled
    );
}

/// An instant past the last second a timestamp holds, in year 9999, never
/// comes: such an overdue instant is none, and such a next run is no run.
#[test]
fn a_reported_instant_past_the_last_time_never_comes() {
    let past = u64::try_from(Timestamp::MAX.as_second()).unwrap() + 1;
    assert_eq!(
        EpochSeconds::from_seconds(past - 1).timestamp(),
        Some(instant(past - 1))
    );
    assert_eq!(EpochSeconds::from_seconds(past).timestamp(), None);
    assert_eq!(EpochSeconds::from_seconds(u64::MAX).timestamp(), None);
    let told = OverdueAt::At(EpochSeconds::from_seconds(past));
    assert_eq!(
        PlanCadence::reported(&reported(Some(told), None)),
        PlanCadence::Scheduled { overdue_at: None }
    );
    assert_eq!(
        PlanCadence::reported(&reported(None, Some(past))),
        PlanCadence::Unscheduled
    );
}

/// A 0.6.0 machine tells no last good backup, so a plan's last run that
/// succeeded, with warnings or not, stands in for it; a machine that tells
/// one is read by it, whatever its last run.
#[test]
fn a_0_6_0_machines_good_last_run_stands_in_for_its_last_good_backup() {
    let ran = |outcome| ReportedPlan {
        last: Some(LastRun {
            at: EpochSeconds::from_seconds(1_800_000_000),
            outcome,
        }),
        ..reported(None, Some(1_800_003_600))
    };
    for outcome in [
        LastRunOutcome::Succeeded,
        LastRunOutcome::SucceededWithWarnings,
    ] {
        assert_eq!(
            CoveredPlan::reported(&ran(outcome)),
            CoveredPlan {
                plan: id("photos"),
                cadence: PlanCadence::Planned {
                    next_run: instant(1_800_003_600)
                },
                last: Some(outcome),
                last_success: Some(instant(1_800_000_000)),
            },
            "{outcome:?}"
        );
    }
    for outcome in [
        LastRunOutcome::Queued,
        LastRunOutcome::Running,
        LastRunOutcome::Failed,
        LastRunOutcome::Canceled,
    ] {
        let covered = CoveredPlan::reported(&ran(outcome));
        assert_eq!(
            (covered.last, covered.last_success),
            (Some(outcome), None),
            "{outcome:?}"
        );
    }
    let told = ReportedPlan {
        last_success: Some(EpochSeconds::from_seconds(1_799_990_000)),
        overdue: Some(OverdueAt::Never),
        ..ran(LastRunOutcome::Succeeded)
    };
    assert_eq!(
        CoveredPlan::reported(&told),
        CoveredPlan {
            plan: id("photos"),
            cadence: PlanCadence::Scheduled { overdue_at: None },
            last: Some(LastRunOutcome::Succeeded),
            last_success: Some(instant(1_799_990_000)),
        }
    );
}

/// A machine that tells `overdue` tells its last good backup too, so a
/// good last run that backed nothing up (an adopt, a forget) never stands
/// in for one.
#[test]
fn a_machine_that_tells_overdue_has_no_backup_yet_without_telling_one() {
    let plan = ReportedPlan {
        last: Some(LastRun {
            at: EpochSeconds::from_seconds(1_800_000_000),
            outcome: LastRunOutcome::Succeeded,
        }),
        ..reported(
            Some(OverdueAt::At(EpochSeconds::from_seconds(1_800_003_600))),
            None,
        )
    };
    let covered = CoveredPlan::reported(&plan);
    assert_eq!(covered.last_success, None);
    let answer = coverage(
        &CoveredMachine {
            approved_at: None,
            online: true,
            plans: Some(&[covered]),
            skips: &[],
        },
        instant(1_800_003_600),
    );
    assert_eq!(
        answer.attention,
        Some(Attention::NoBackupYet {
            plan: id("photos"),
            scheduled: true
        })
    );
}
