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
        read_at: None,
        plans: Vec::new(),
        running: Vec::new(),
        unreadable_repositories: Vec::new(),
        full_disk_access: api::FullDiskAccessStateDto::NotApplicable,
        coverage: None,
        maintained: Vec::new(),
    }
}

fn zone(name: &str) -> IanaZone {
    IanaZone::try_from(name.to_owned()).unwrap()
}

const AT: &str = "2026-11-21T08:00:00Z";
const AT_MS: i64 = 1_795_248_000_000;

/// An approval and a report read the machines again; a machine that waits
/// isn't on the dashboard, and nothing else is the dashboard's.
#[test]
fn an_approval_and_a_report_read_the_machines_again() {
    let agent = || "agent-demo-laptop".to_owned();
    assert!(reads_again(&UiEvent::MachineApproved {
        machine: agent(),
        hostname: "demo-laptop".to_owned(),
        at: AT.to_owned(),
    }));
    assert!(reads_again(&UiEvent::MachineReported {
        machine: agent(),
        operation: "op-1".to_owned(),
        outcome: MachineOutcomeDto::Succeeded,
    }));
    assert!(
        reads_again(&UiEvent::MachineRemoved {
            machine: agent(),
            hostname: "demo-laptop".to_owned(),
            at: AT.to_owned(),
        }),
        "a removed machine leaves the dashboard"
    );
    for other in [
        UiEvent::MachinePending {
            machine: agent(),
            hostname: "demo-laptop".to_owned(),
            token: "3F9A8B21".to_owned(),
            at: AT.to_owned(),
        },
        UiEvent::ProposalChanged {
            proposal: "p1".to_owned(),
            status: api::ProposalStatusDto::Pending,
        },
    ] {
        assert!(!reads_again(&other), "{other:?}");
    }
}

/// The hub taking a machine's plans or its running operation's progress
/// reads the machines again, so both show as they come.
#[test]
fn new_plans_and_new_progress_read_the_machines_again() {
    let agent = || "agent-demo-laptop".to_owned();
    assert!(reads_again(&UiEvent::MachinePlans { machine: agent() }));
    assert!(reads_again(&UiEvent::MachineProgress {
        machine: agent(),
        progress: progress(AT),
    }));
}

/// A machine coming online or going offline reads the machines again, so
/// the page shows whether the hub holds its connection (decision 159).
#[test]
fn a_machine_coming_online_or_going_offline_reads_the_machines_again() {
    let agent = || "agent-demo-laptop".to_owned();
    assert!(reads_again(&UiEvent::MachineOnline {
        machine: agent(),
        at: AT.to_owned(),
    }));
    assert!(reads_again(&UiEvent::MachineOffline {
        machine: agent(),
        at: AT.to_owned(),
    }));
}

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

/// A machine's progress draws as the Operations page's bar does, its last
/// report and the start of its measure both when the hub heard it.
#[test]
fn a_machines_progress_reads_as_the_shared_bar_draws_it() {
    let heard = Some(jiff::Timestamp::from_millisecond(AT_MS).unwrap());
    assert_eq!(
        progress_reading(&progress(AT)),
        Progress {
            step: Some(api::OperationStep::BackingUp),
            unit: api::ProgressUnit::Bytes,
            current: 512,
            total: Some(2048),
            reported_at: heard,
            since: heard,
        }
    );
}

/// A time the page can't read draws the bar with no time, never a wrong one.
#[test]
fn a_progress_heard_at_an_unreadable_time_shows_no_time() {
    let reading = progress_reading(&progress("yesterday"));
    assert_eq!((reading.reported_at, reading.since), (None, None));
    assert_eq!(reading.current, 512);
}

/// Each machine that came, went or reads otherwise is one change, however
/// much of it changed; machines that read the same are none.
#[test]
fn each_machine_that_came_went_or_changed_is_one_change() {
    let held = vec![machine("demo-a", AT), machine("demo-b", AT)];
    assert_eq!(changes_since(&held, &held), 0);
    let mut later = held.clone();
    if let Some(changed) = later.get_mut(0) {
        changed.last_seen = "2026-11-21T09:00:00Z".to_owned();
        changed.reports_dropped = 2;
        changed.operations.push(MachineOperationDto {
            operation: "op-1".to_owned(),
            started_at: Some(AT.to_owned()),
            ended_at: None,
            outcome: MachineOutcomeDto::Running,
            code: None,
            args: std::collections::BTreeMap::new(),
            detail: None,
            warnings: Vec::new(),
            more_warnings: None,
        });
    }
    assert_eq!(changes_since(&held, &later), 1);
    later.remove(1);
    assert_eq!(changes_since(&held, &later), 2, "one went");
    later.push(machine("demo-c", AT));
    assert_eq!(changes_since(&held, &later), 3, "one came");
}

/// A machine whose card reads the same is no change: when its verdict
/// next changes (`review-at`) isn't on its card, but why it needs
/// attention is.
#[test]
fn a_machine_whose_card_reads_the_same_is_no_change() {
    let failed = |review_at: Option<&str>| HubMachineDto {
        coverage: Some(api::CoverageDto {
            attention: Some(api::AttentionDto::Failed {
                plan: "photos".to_owned(),
            }),
            last_good_backup: None,
            review_at: review_at.map(str::to_owned),
        }),
        ..machine("demo-a", AT)
    };
    let held = vec![failed(Some(AT))];
    assert_eq!(changes_since(&held, &[failed(None)]), 0);
    let covered = HubMachineDto {
        coverage: Some(api::CoverageDto {
            attention: None,
            last_good_backup: None,
            review_at: None,
        }),
        ..machine("demo-a", AT)
    };
    assert_eq!(changes_since(&held, &[covered]), 1);
}

/// A paused dashboard shows the copy and counts what waits; the resume
/// shows the latest and says how many machines changed.
#[test]
fn a_paused_dashboard_holds_its_machines_and_the_resume_counts_them() {
    let fleet = Fleet::new();
    fleet.machines.set(vec![machine("demo-a", AT)]);
    fleet.state.set(State::Ready);
    assert!(!fleet.paused());
    fleet.pause();
    assert!(fleet.paused());
    assert_eq!(fleet.pending_untracked(), 0);
    fleet.machines.set(vec![
        machine("demo-a", AT),
        machine("demo-b", AT),
        machine("demo-c", AT),
    ]);
    assert_eq!(fleet.shown().get_untracked().len(), 1);
    assert_eq!(fleet.pending(), 2);
    assert_eq!(fleet.pending_untracked(), 2);
    assert_eq!(fleet.resume(), resumed(2));
    assert_eq!(fleet.shown().get_untracked().len(), 3);
    assert_eq!(fleet.pending(), 0);
    assert_eq!(fleet.pending_untracked(), 0);
    assert!(!fleet.paused());
}

/// Each outcome reads as the operation's own status of that name, in its
/// state's badge.
#[test]
fn each_outcome_reads_as_its_status_badge() {
    assert_eq!(
        outcome_badge(MachineOutcomeDto::Running),
        (BadgeState::Running, msg::UI_STATUS_RUNNING)
    );
    assert_eq!(
        outcome_badge(MachineOutcomeDto::Succeeded),
        (BadgeState::Succeeded, msg::UI_STATUS_SUCCEEDED)
    );
    assert_eq!(
        outcome_badge(MachineOutcomeDto::Failed),
        (BadgeState::Failed, msg::UI_STATUS_FAILED)
    );
    assert_eq!(
        outcome_badge(MachineOutcomeDto::Canceled),
        (BadgeState::Canceled, msg::UI_STATUS_CANCELED)
    );
}

/// A machine that reported its plans and had none says so; one whose plans
/// haven't reached the hub yet says that instead.
#[test]
fn a_machine_with_no_plans_tells_none_reported_from_none_yet() {
    assert_eq!(no_plans(None), msg::UI_DASHBOARD_NO_PLANS);
    let none = MachinePlansDto {
        plans: Vec::new(),
        left_out: 0,
        skipped_in_a_row: Vec::new(),
    };
    assert_eq!(no_plans(Some(&none)), msg::UI_DASHBOARD_PLANS_NONE);
}

/// A machine whose connection the hub holds says it is online now; any
/// other says when it last connected (§16, decision 159).
#[test]
fn a_machine_holding_its_connection_reads_online_now_and_any_other_when_it_last_connected() {
    assert_eq!(connection_line(true), msg::UI_DASHBOARD_ONLINE_NOW);
    assert_eq!(connection_line(false), msg::UI_DASHBOARD_LAST_CONNECTED);
}

/// A machine's time reads in the viewer's zone alone when the zones match
/// or the machine gave none, and in both, the machine's named, when they
/// differ: one message with both times (#115).
#[test]
fn a_machines_time_reads_beside_the_viewers_only_when_their_zones_differ() {
    let viewer = zone("America/New_York");
    let one = |zone: Option<IanaZone>| Words {
        id: msg::UI_INSTANT,
        args: vec![(
            "when",
            MsgArg::Timestamp {
                utc_ms: AT_MS,
                zone,
            },
        )],
    };
    assert_eq!(
        instant(AT, Some(&viewer), Some("America/New_York")),
        Some(one(Some(viewer.clone())))
    );
    assert_eq!(
        instant(AT, Some(&viewer), None),
        Some(one(Some(viewer.clone())))
    );
    assert_eq!(
        instant(AT, Some(&viewer), Some("America/Chicago")),
        Some(Words {
            id: msg::UI_DASHBOARD_TIME_ELSEWHERE,
            args: vec![
                (
                    "time",
                    MsgArg::Timestamp {
                        utc_ms: AT_MS,
                        zone: Some(viewer.clone()),
                    },
                ),
                (
                    "there",
                    MsgArg::Timestamp {
                        utc_ms: AT_MS,
                        zone: Some(zone("America/Chicago")),
                    },
                ),
                ("zone", MsgArg::Text("America/Chicago".to_owned())),
            ],
        })
    );
    assert_eq!(
        instant(AT, None, Some("America/Chicago")),
        Some(Words {
            id: msg::UI_DASHBOARD_TIME_ELSEWHERE,
            args: vec![
                (
                    "time",
                    MsgArg::Timestamp {
                        utc_ms: AT_MS,
                        zone: None,
                    },
                ),
                (
                    "there",
                    MsgArg::Timestamp {
                        utc_ms: AT_MS,
                        zone: Some(zone("America/Chicago")),
                    },
                ),
                ("zone", MsgArg::Text("America/Chicago".to_owned())),
            ],
        }),
        "a viewer without a zone reads UTC, which isn't the machine's"
    );
    assert_eq!(
        instant(AT, Some(&viewer), Some("../not-a-zone")),
        Some(one(Some(viewer.clone()))),
        "a zone that can't be a zone is none"
    );
    assert_eq!(instant("yesterday", Some(&viewer), None), None);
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

/// A card tells the status of the latest run that ended, the earliest next
/// run, how many plans the machine has, those it left out among them, and
/// the last good backup the hub's verdict tells, with its plan when the
/// verdict names it (decision 198, point 7).
#[test]
fn a_card_tells_the_last_backup_the_next_run_and_the_plans() {
    let mut laptop = online(with_plans(
        machine("demo-laptop", AT),
        vec![
            plan("documents", Some(("succeeded", -60)), Some(30)),
            plan("photos", Some(("succeeded-with-warnings", -20)), Some(90)),
            plan("music", None, None),
        ],
        2,
    ));
    laptop.coverage = Some(api::CoverageDto {
        last_good_backup: Some(api::LastGoodBackupDto {
            plan: "documents".to_owned(),
            at: Some(at(-60)),
            named: true,
        }),
        ..covered()
    });
    assert_eq!(
        card_facts(&laptop, AT_MS),
        CardFacts {
            status: CardStatus::Last("succeeded-with-warnings".to_owned()),
            last_good: LastGood {
                at: Some(at(-60)),
                plan: Some("documents".to_owned()),
            },
            last_run: None,
            next_run: NextRun::At(at(30)),
            plans: Some(PlanCount {
                count: 5,
                scheduled: 2,
            }),
            attention: None,
        }
    );
}

/// The last good backup is the verdict's, never the newest of the plans'
/// own: a plan that never backed up reads "None yet" beside a sibling that
/// backed up yesterday, named; the plan goes unnamed when it is the only
/// one that counts.
#[test]
fn the_last_good_backup_is_the_verdicts_naming_its_plan_when_several_count() {
    let with_last = |told: &str, at: Option<String>, named: bool| {
        let mut machine = online(with_plans(
            machine("demo-laptop", AT),
            vec![
                plan_with_success("documents", -1440),
                plan("photos", None, Some(30)),
            ],
            0,
        ));
        machine.coverage = Some(api::CoverageDto {
            last_good_backup: Some(api::LastGoodBackupDto {
                plan: told.to_owned(),
                at,
                named,
            }),
            ..covered()
        });
        card_facts(&machine, AT_MS).last_good
    };
    assert_eq!(
        with_last("photos", None, true),
        LastGood {
            at: None,
            plan: Some("photos".to_owned()),
        },
        "photos never backed up, so documents' yesterday doesn't stand for it"
    );
    assert_eq!(
        with_last("documents", Some(at(-1440)), false),
        LastGood {
            at: Some(at(-1440)),
            plan: None,
        }
    );
    let unjudged = online(with_plans(
        machine("demo-laptop", AT),
        vec![plan_with_success("documents", -1440)],
        0,
    ));
    assert_eq!(
        card_facts(&judged(unjudged, None), AT_MS).last_good,
        LastGood::default(),
        "a verdict that tells no last good backup tells none yet"
    );
}

/// A plan that last backed up `minutes` from `AT`, its last run then.
fn plan_with_success(name: &str, minutes: i64) -> MachinePlanDto {
    MachinePlanDto {
        last_success: Some(at(minutes)),
        ..plan(name, Some(("succeeded", minutes)), Some(30))
    }
}

/// A machine that runs an operation reads Running, whatever its last run
/// said; one that never ran reads Never, and one that hasn't reported its
/// plans has no count of them.
#[test]
fn a_running_machine_reads_running_and_one_that_never_ran_reads_never() {
    let busy = running(online(with_plans(
        machine("demo-desktop", AT),
        vec![plan("documents", Some(("failed", -60)), Some(-10))],
        0,
    )));
    let facts = card_facts(&busy, AT_MS);
    assert_eq!(facts.status, CardStatus::Running);
    let mut progressing = online(machine("demo-desktop", AT));
    progressing.progress = Some(progress(AT));
    assert_eq!(card_facts(&progressing, AT_MS).status, CardStatus::Running);

    let quiet = machine("demo-tablet", AT);
    assert_eq!(
        card_facts(&quiet, AT_MS),
        CardFacts {
            status: CardStatus::Never,
            last_good: LastGood::default(),
            last_run: None,
            next_run: NextRun::NotPlanned,
            plans: None,
            attention: None,
        }
    );
}

/// A machine runs operations side by side, so one queued later can end
/// while one before it still runs: newest first, the one that runs can come
/// second as well as first, and either way the card reads Running, with its
/// run past due as its next run rather than one that was due.
#[test]
fn a_machine_whose_newer_operation_ended_while_an_older_one_runs_reads_running() {
    let busy = running(online(with_plans(
        machine("demo-desktop", AT),
        vec![plan("documents", Some(("succeeded", -60)), Some(-10))],
        0,
    )));
    let ended = MachineOperationDto {
        operation: "op-2".to_owned(),
        started_at: Some(at(-2)),
        ended_at: Some(at(-1)),
        outcome: MachineOutcomeDto::Succeeded,
        code: None,
        args: std::collections::BTreeMap::new(),
        detail: None,
        warnings: Vec::new(),
        more_warnings: None,
    };
    for place in [0, 1] {
        let mut both = busy.clone();
        both.operations.insert(place, ended.clone());
        let facts = card_facts(&both, AT_MS);
        assert_eq!(facts.status, CardStatus::Running, "ended one at {place}");
        assert_eq!(facts.next_run, NextRun::At(at(-10)), "ended one at {place}");
        assert_eq!(facts.attention, None, "ended one at {place}");
    }
}

/// While each plan of a paired machine waits or runs again, its card still
/// tells a status: a plan's last success, as succeeded, where its last run
/// hasn't ended (#1693). A plan whose last run ended and didn't succeed
/// tells that run beside the last good backup (#1726).
#[test]
fn a_card_tells_the_last_success_while_each_plan_waits_or_runs_again() {
    let succeeded = |mut plan: MachinePlanDto, minutes: i64| {
        plan.last_success = Some(at(minutes));
        plan
    };
    let waiting = online(with_plans(
        machine("demo-laptop", AT),
        vec![
            succeeded(plan("documents", Some(("queued", -2)), Some(60)), -90),
            succeeded(plan("photos", Some(("running", -1)), None), -30),
            succeeded(plan("music", Some(("cancelled", -40)), None), -100),
        ],
        0,
    ));
    assert_eq!(
        card_facts(&waiting, AT_MS),
        CardFacts {
            status: CardStatus::Last("succeeded".to_owned()),
            last_good: LastGood::default(),
            last_run: None,
            next_run: NextRun::At(at(60)),
            plans: Some(PlanCount {
                count: 3,
                scheduled: 1,
            }),
            attention: None,
        }
    );
    let busy = card_facts(&running(waiting), AT_MS);
    assert_eq!((busy.status, busy.last_run), (CardStatus::Running, None));
    let ended = online(with_plans(
        machine("demo-laptop", AT),
        vec![succeeded(
            plan("music", Some(("cancelled", -40)), None),
            -100,
        )],
        0,
    ));
    let facts = card_facts(&ended, AT_MS);
    assert_eq!(
        (facts.status, facts.last_run),
        (CardStatus::Last("cancelled".to_owned()), Some(at(-40)))
    );
}

/// A machine whose plan succeeded on Monday and failed on Wednesday tells
/// Wednesday's failure as its last run, beside the last good backup; a
/// failure older than the latest run that succeeded isn't the last run
/// (#1726).
#[test]
fn a_card_tells_the_last_run_beside_its_last_good_backup_when_it_failed() {
    const DAY: i64 = 24 * 60;
    let mut documents = plan("documents", Some(("failed", -60)), Some(30));
    documents.last_success = Some(at(-60 - 2 * DAY));
    let photos = plan("photos", Some(("succeeded", -60 - 3 * DAY)), None);
    let laptop = online(with_plans(
        machine("demo-laptop", AT),
        vec![photos, documents],
        0,
    ));
    let facts = card_facts(&laptop, AT_MS);
    assert_eq!(
        (facts.status, facts.last_run),
        (CardStatus::Last("failed".to_owned()), Some(at(-60)))
    );

    let later = online(with_plans(
        machine("demo-desktop", AT),
        vec![
            plan("documents", Some(("failed", -60)), None),
            plan("photos", Some(("succeeded-with-warnings", -5)), None),
        ],
        0,
    ));
    assert_eq!(
        card_facts(&later, AT_MS).last_run,
        None,
        "a failure older than the run that succeeded isn't the last run"
    );
}

/// Why a machine needs attention is the hub's verdict, reason by reason
/// (decision 198, point 5), whatever its plans say beside it: a plan that
/// failed isn't attention while the verdict says it is covered, and one
/// planned long past is attention only as the verdict says.
#[test]
fn a_card_needs_attention_for_the_reason_the_verdict_names() {
    let plain = |name: &str| name.to_owned();
    let failing = online(with_plans(
        machine("demo-laptop", AT),
        vec![plan("photos", Some(("failed", -120)), Some(-600))],
        0,
    ));
    assert_eq!(
        card_facts(&failing, AT_MS).attention,
        None,
        "the verdict says it is covered"
    );
    for (verdict, read) in [
        (api::AttentionDto::NotReported, Attention::NotReported),
        (api::AttentionDto::NoPlans, Attention::NoPlans),
        (
            api::AttentionDto::Failed {
                plan: plain("photos"),
            },
            Attention::Failed {
                plan: plain("photos"),
            },
        ),
        (
            api::AttentionDto::NoBackupYet {
                plan: plain("photos"),
                scheduled: true,
            },
            Attention::NoBackupYet {
                plan: plain("photos"),
                scheduled: true,
            },
        ),
        (
            api::AttentionDto::NoBackupYet {
                plan: plain("photos"),
                scheduled: false,
            },
            Attention::NoBackupYet {
                plan: plain("photos"),
                scheduled: false,
            },
        ),
        (
            api::AttentionDto::Overdue {
                plan: plain("documents"),
                last_success: at(-3000),
                scheduled: true,
            },
            Attention::Overdue {
                plan: plain("documents"),
                last_success: at(-3000),
                scheduled: true,
            },
        ),
        (
            api::AttentionDto::Overdue {
                plan: plain("documents"),
                last_success: at(-12000),
                scheduled: false,
            },
            Attention::Overdue {
                plan: plain("documents"),
                last_success: at(-12000),
                scheduled: false,
            },
        ),
        (
            api::AttentionDto::PastDue {
                plan: plain("documents"),
                due: at(-60),
            },
            Attention::PastDue {
                plan: plain("documents"),
                due: at(-60),
            },
        ),
        (api::AttentionDto::Unknown, Attention::Unknown),
    ] {
        let machine = judged(failing.clone(), Some(verdict.clone()));
        assert_eq!(
            card_facts(&machine, AT_MS).attention,
            Some(read),
            "{verdict:?}"
        );
    }
}

/// A machine with no verdict, as from a hub or a daemon before decision
/// 198, keeps none of decision 175's reading: it never reads as covered,
/// but needs attention because the hub didn't say, and tells no last good
/// backup, whatever its plans say.
#[test]
fn a_machine_with_no_verdict_needs_attention_as_the_hub_didnt_say() {
    let mut before = online(with_plans(
        machine("demo-laptop", AT),
        vec![plan_with_success("documents", -60)],
        0,
    ));
    before.coverage = None;
    let facts = card_facts(&before, AT_MS);
    assert_eq!(facts.attention, Some(Attention::Unsaid));
    assert_eq!(facts.last_good, LastGood::default());
}

/// The page reads the machines again when the earliest verdict can next
/// change: its `review-at` less the answer's `read-at`, both the hub's
/// clock, so the browser's never enters; not at all when no verdict can
/// change by itself or the hub didn't say when it read.
#[test]
fn the_page_reads_again_when_the_earliest_verdict_can_change() {
    let reviewed = |minutes: Option<i64>| {
        judged(machine("demo-laptop", AT), None)
            .coverage
            .map(|coverage| api::CoverageDto {
                review_at: minutes.map(at),
                ..coverage
            })
    };
    let read = |read_at: Option<String>, reviews: Vec<Option<i64>>| HubMachinesDto {
        machines: reviews
            .into_iter()
            .map(|minutes| HubMachineDto {
                coverage: reviewed(minutes),
                ..machine("demo-laptop", AT)
            })
            .collect(),
        read_at,
    };
    let minutes = |n: u64| Some(std::time::Duration::from_secs(n * 60));
    assert_eq!(
        machines_review(&read(Some(at(-10)), vec![Some(20), None, Some(5)])),
        minutes(15),
        "the earliest, counted from when the hub read"
    );
    assert_eq!(
        machines_review(&read(Some(at(-10)), vec![None, None])),
        None
    );
    assert_eq!(machines_review(&read(None, vec![Some(5)])), None);
    assert_eq!(
        machines_review(&read(Some("soon".to_owned()), vec![Some(5)])),
        None
    );
    assert_eq!(
        machines_review(&read(Some(at(10)), vec![Some(5)])),
        Some(std::time::Duration::ZERO),
        "a review already past reads again at once"
    );

    let status = StatusDto {
        read_at: Some(at(0)),
        coverage: reviewed(Some(90)),
        ..bare_status()
    };
    assert_eq!(status_review(&status), minutes(90));
    assert_eq!(status_review(&bare_status()), None);
}

/// A review further off than a day, as a monthly plan's is, reads again
/// within a day, which brings a fresh `review-at`: never a wait a
/// browser's timer can't hold, which would fire at once, again and again
/// (2^31 ms), or not at all (2^32 ms).
#[test]
fn a_review_further_off_than_a_day_reads_again_within_one() {
    let later = |ms: i64| {
        jiff::Timestamp::from_millisecond(AT_MS + ms)
            .unwrap()
            .to_string()
    };
    let day = Some(std::time::Duration::from_secs(24 * 60 * 60));
    for ms in [1_i64 << 31, 1 << 32, 58 * 24 * 60 * MINUTE_MS] {
        let review = later(ms);
        assert_eq!(review_in(Some(AT), [review.as_str()]), day, "{ms} ms off");
    }
    let sooner = later(23 * 60 * MINUTE_MS);
    assert_eq!(
        review_in(Some(AT), [sooner.as_str()]),
        Some(std::time::Duration::from_secs(23 * 60 * 60)),
        "within a day, it waits for the review"
    );
}

/// A `review-at` that can't be read is passed over: the earliest of the
/// others is when the page reads again.
#[test]
fn a_review_that_cant_be_read_is_passed_over_among_those_that_can() {
    let (soon, later) = (at(30), at(90));
    assert_eq!(
        review_in(Some(AT), ["soon", later.as_str(), soon.as_str(), ""]),
        Some(std::time::Duration::from_secs(30 * 60))
    );
}

/// Each kind of read keeps one review timer: an answer sets it for when
/// it asks to be read again, or stops it when it asks for none, and no
/// answer leaves it while no review is owed, as a read an event asked for
/// may go unanswered with a review still to come. The wait is always one
/// a browser's timer holds.
#[test]
fn each_answer_sets_the_review_timer_and_no_answer_leaves_it() {
    let again = std::time::Duration::from_secs(3);
    let mut review = Review::default();
    assert_eq!(
        review.landed(Some(Some(std::time::Duration::from_secs(90))), false, again),
        Timer::Set(90_000)
    );
    assert_eq!(
        review.landed(Some(None), false, again),
        Timer::Stop,
        "no verdict can change by itself"
    );
    assert_eq!(review.landed(None, false, again), Timer::Keep);
    assert_eq!(
        review.landed(None, true, again),
        Timer::Keep,
        "its tries ran out, with no review owed"
    );
    assert_eq!(
        review.landed(
            Some(Some(std::time::Duration::from_millis(1 << 32))),
            false,
            again
        ),
        Timer::Set(2_147_483_647),
        "within what setTimeout holds"
    );
}

/// A review whose read goes unanswered is tried again once the read's
/// tries run out, after the page's few seconds, and again, until an answer
/// lands: an old verdict never stands with no review to come.
#[test]
fn a_review_whose_read_goes_unanswered_is_tried_again_until_an_answer_lands() {
    let again = std::time::Duration::from_secs(3);
    let mut review = Review::default();
    let _ = review.landed(Some(Some(std::time::Duration::from_secs(60))), false, again);
    review.fired();
    assert_eq!(
        review.landed(None, false, again),
        Timer::Keep,
        "its read tries again"
    );
    assert_eq!(review.landed(None, true, again), Timer::Set(3_000));
    review.fired();
    assert_eq!(
        review.landed(None, true, again),
        Timer::Set(3_000),
        "still owed"
    );
    assert_eq!(review.landed(Some(None), false, again), Timer::Stop);
    assert_eq!(
        review.landed(None, true, again),
        Timer::Keep,
        "an answer landed"
    );
}

/// A running machine's planned run past due is on its way: its card tells
/// when it was planned, not that it fell due. A run reads as was due only
/// once it is more than 5 minutes past, not at 5 minutes exactly.
#[test]
fn a_running_machines_run_past_due_reads_as_its_next_run() {
    let late = online(with_plans(
        machine("demo-laptop", AT),
        vec![plan("documents", Some(("succeeded", -60)), Some(-30))],
        0,
    ));
    assert_eq!(card_facts(&late, AT_MS).next_run, NextRun::WasDue(at(-30)));
    assert_eq!(
        card_facts(&running(late), AT_MS).next_run,
        NextRun::At(at(-30))
    );
    let just = online(with_plans(
        machine("demo-laptop", AT),
        vec![plan("documents", Some(("succeeded", -60)), Some(-5))],
        0,
    ));
    assert_eq!(card_facts(&just, AT_MS).next_run, NextRun::At(at(-5)));
}

/// While a machine backs up the one plan its plans say runs, and the run
/// the bar measures started when that plan's run did, to the second, its
/// progress bar names that plan (#1791), a plan queued beside it no
/// matter. It says its step's own words when it runs another step, reports
/// no step, or runs nothing; when its plans name no plan that runs, or
/// several; and when the run it measures can't be tied to the plan's, as
/// while a machine's plans, read once a minute, still say a plan runs that
/// has ended, the next one backing up, since a name it can't vouch for
/// would be wrong.
#[test]
fn a_backup_of_the_one_running_plan_names_it_and_any_other_run_says_its_step() {
    let started = |minutes: i64| MachineOperationDto {
        operation: "op-1".to_owned(),
        started_at: jiff::Timestamp::from_millisecond(AT_MS + minutes * MINUTE_MS + 400)
            .ok()
            .map(|at| at.to_string()),
        ended_at: None,
        outcome: MachineOutcomeDto::Running,
        code: None,
        args: std::collections::BTreeMap::new(),
        detail: None,
        warnings: Vec::new(),
        more_warnings: None,
    };
    let backing_up = |plans| {
        let mut machine = online(with_plans(machine("demo-desktop", AT), plans, 0));
        machine.progress = Some(progress(AT));
        machine.operations = vec![started(-5)];
        machine
    };
    let one_named = || {
        backing_up(vec![
            plan("documents", Some(("queued", -1)), Some(60)),
            plan("photos", Some(("running", -5)), Some(60)),
            plan("music", Some(("succeeded", -60)), None),
        ])
    };
    let one = one_named();
    assert_eq!(
        progress_words(&one),
        Some(Words {
            id: msg::UI_MACHINE_CARD_BACKING_UP,
            args: vec![("plan", MsgArg::Text("photos".to_owned()))],
        })
    );
    let mut indexing = one.clone();
    if let Some(progress) = indexing.progress.as_mut() {
        progress.step = Some(api::OperationStep::ReadingIndex);
    }
    assert_eq!(progress_words(&indexing), None, "another step says itself");
    let mut unstepped = one.clone();
    if let Some(progress) = unstepped.progress.as_mut() {
        progress.step = None;
    }
    assert_eq!(progress_words(&unstepped), None, "no step says working");
    let mut idle = one;
    idle.progress = None;
    assert_eq!(progress_words(&idle), None, "nothing runs");

    let none = backing_up(vec![plan("photos", Some(("succeeded", -5)), None)]);
    assert_eq!(progress_words(&none), None, "no plan says it runs");
    let unreported = backing_up(Vec::new());
    assert_eq!(progress_words(&unreported), None, "no plan reported");
    let two = backing_up(vec![
        plan("photos", Some(("running", -5)), None),
        plan("documents", Some(("running", -2)), None),
    ]);
    assert_eq!(progress_words(&two), None, "two plans run");
    let mut next = one_named();
    next.operations = vec![started(-1)];
    assert_eq!(
        progress_words(&next),
        None,
        "the run measured started after the plan's: another plan's"
    );
    let mut unlisted = one_named();
    unlisted.operations = Vec::new();
    assert_eq!(
        progress_words(&unlisted),
        None,
        "the run measured isn't listed"
    );
}

/// A card says how many plans its machine has, and how many run on a
/// schedule when not all do (#1882).
#[test]
fn a_card_says_how_many_plans_run_on_a_schedule_when_not_all_do() {
    let words = |count, scheduled| plan_count_words(PlanCount { count, scheduled });
    let said = |id, args: Vec<(&'static str, MsgArg)>| Words { id, args };
    assert_eq!(
        words(2, 2),
        said(
            msg::UI_MACHINE_CARD_PLAN_COUNT,
            vec![("count", MsgArg::Count(2))]
        )
    );
    assert_eq!(
        words(0, 0),
        said(
            msg::UI_MACHINE_CARD_PLAN_COUNT,
            vec![("count", MsgArg::Count(0))]
        )
    );
    assert_eq!(
        words(2, 0),
        said(
            msg::UI_MACHINE_CARD_PLAN_COUNT_NONE_SCHEDULED,
            vec![("count", MsgArg::Count(2))]
        )
    );
    assert_eq!(
        words(2, 1),
        said(
            msg::UI_MACHINE_CARD_PLAN_COUNT_SOME_SCHEDULED,
            vec![("count", MsgArg::Count(2)), ("scheduled", MsgArg::Count(1))]
        )
    );
}

/// The sentence counts the machines and those that need attention, whose
/// links follow it.
#[test]
fn the_sentence_counts_the_machines_and_those_that_need_attention() {
    let said = |count: u64, attention: u64| Words {
        id: msg::UI_DASHBOARD_SUMMARY,
        args: vec![
            ("count", MsgArg::Count(count)),
            ("attention", MsgArg::Count(attention)),
        ],
    };
    assert_eq!(summary(3, 1, false), said(3, 1));
    assert_eq!(summary(1, 0, false), said(1, 0));
    assert_eq!(
        summary(1, 0, true),
        said(2, 1),
        "the hub's own unread, counted as needing attention"
    );
}

/// A card's last good backup reads as its time, "{when} for {plan}" when
/// the verdict names its plan, "None yet for {plan}" while that plan has
/// none, and "None yet" with neither (decision 198, point 7).
#[test]
fn a_cards_last_good_backup_reads_its_time_naming_its_plan_when_told() {
    let shown = |raw: &str| format!("<{raw}>");
    let plan = || ("plan", MsgArg::Text("photos".to_owned()));
    let told = |at: Option<String>, plan: Option<&str>| {
        last_good_told(
            &LastGood {
                at,
                plan: plan.map(str::to_owned),
            },
            shown,
        )
    };
    assert_eq!(
        told(None, None),
        Telling::Words(Words {
            id: msg::UI_MACHINE_CARD_NO_BACKUP,
            args: Vec::new(),
        })
    );
    assert_eq!(told(Some(at(-60)), None), Telling::Time(at(-60)));
    assert_eq!(
        told(None, Some("photos")),
        Telling::Words(Words {
            id: msg::UI_MACHINE_CARD_NO_BACKUP_OF,
            args: vec![plan()],
        })
    );
    assert_eq!(
        told(Some(at(-60)), Some("photos")),
        Telling::Words(Words {
            id: msg::UI_MACHINE_CARD_LAST_BACKUP_OF,
            args: vec![plan(), ("when", MsgArg::Text(shown(&at(-60))))],
        })
    );
}

/// Each reason reads in its own sentence, on the card without the hostname
/// its heading gives, and in the link after the sentence with it, its times
/// as the page writes them.
#[test]
fn each_reason_reads_in_its_own_sentence_on_the_card_and_in_the_link() {
    let shown = |raw: &str| format!("<{raw}>");
    let text = |value: &str| MsgArg::Text(value.to_owned());
    let plan = || ("plan", text("photos"));
    let cases = [
        (
            Attention::NotReported,
            msg::UI_MACHINE_CARD_NOT_REPORTED,
            msg::UI_DASHBOARD_ATTENTION_NOT_REPORTED,
            vec![],
        ),
        (
            Attention::NoPlans,
            msg::UI_MACHINE_CARD_NO_PLANS,
            msg::UI_DASHBOARD_ATTENTION_NO_PLANS,
            vec![],
        ),
        (
            Attention::Failed {
                plan: "photos".to_owned(),
            },
            msg::UI_MACHINE_CARD_FAILED,
            msg::UI_DASHBOARD_ATTENTION_FAILED,
            vec![plan()],
        ),
        (
            Attention::NoBackupYet {
                plan: "photos".to_owned(),
                scheduled: true,
            },
            msg::UI_MACHINE_CARD_NO_BACKUP_YET,
            msg::UI_DASHBOARD_ATTENTION_NO_BACKUP_YET,
            vec![plan()],
        ),
        (
            Attention::NoBackupYet {
                plan: "photos".to_owned(),
                scheduled: false,
            },
            msg::UI_MACHINE_CARD_NO_BACKUP_YET_UNSCHEDULED,
            msg::UI_DASHBOARD_ATTENTION_NO_BACKUP_YET_UNSCHEDULED,
            vec![plan()],
        ),
        (
            Attention::Overdue {
                plan: "photos".to_owned(),
                last_success: at(-3000),
                scheduled: true,
            },
            msg::UI_MACHINE_CARD_OVERDUE,
            msg::UI_DASHBOARD_ATTENTION_OVERDUE,
            vec![plan(), ("when", text(&shown(&at(-3000))))],
        ),
        (
            Attention::Overdue {
                plan: "photos".to_owned(),
                last_success: at(-12000),
                scheduled: false,
            },
            msg::UI_MACHINE_CARD_OVERDUE_UNSCHEDULED,
            msg::UI_DASHBOARD_ATTENTION_OVERDUE_UNSCHEDULED,
            vec![plan(), ("when", text(&shown(&at(-12000))))],
        ),
        (
            Attention::PastDue {
                plan: "photos".to_owned(),
                due: at(-30),
            },
            msg::UI_MACHINE_CARD_DUE,
            msg::UI_DASHBOARD_ATTENTION_DUE,
            vec![plan(), ("due", text(&shown(&at(-30))))],
        ),
        (
            Attention::Unknown,
            msg::UI_MACHINE_CARD_UNKNOWN_REASON,
            msg::UI_DASHBOARD_ATTENTION_UNKNOWN_REASON,
            vec![],
        ),
        (
            Attention::Unsaid,
            msg::UI_MACHINE_CARD_NO_VERDICT,
            msg::UI_DASHBOARD_ATTENTION_NO_VERDICT,
            vec![],
        ),
    ];
    for (attention, card, link, args) in cases {
        assert_eq!(
            attention_words(&attention, shown),
            Words {
                id: card,
                args: args.clone(),
            },
            "{attention:?}"
        );
        assert_eq!(
            attention_link("demo-laptop", &attention, shown),
            Words {
                id: link,
                args: [("hostname", text("demo-laptop"))]
                    .into_iter()
                    .chain(args)
                    .collect(),
            },
            "{attention:?}"
        );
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

/// A verdict that a repository's scheduled runs were skipped in a row
/// reads why the last was skipped from the skips the machine's plans list
/// beside it, by repository and kind (decision 184, point 6); unsaid when
/// they list none of that repository and kind.
#[test]
fn runs_skipped_in_a_row_read_why_from_the_skips_beside_the_verdict() {
    let skipping = with_skipped(
        online(with_plans(
            machine("demo-laptop", AT),
            vec![plan("documents", Some(("succeeded", -60)), Some(30))],
            0,
        )),
        vec![
            skipped(
                "nas",
                ScheduledMaintenanceDto::Check,
                SkipReasonDto::OnBattery,
            ),
            skipped(
                "usb",
                ScheduledMaintenanceDto::Prune,
                SkipReasonDto::HeldByBackups,
            ),
            skipped(
                "nas",
                ScheduledMaintenanceDto::Prune,
                SkipReasonDto::Restart,
            ),
        ],
    );
    let attention = |repository: &str, kind| {
        card_facts(
            &judged(
                skipping.clone(),
                Some(api::AttentionDto::Skipped {
                    repository: repository.to_owned(),
                    kind,
                }),
            ),
            AT_MS,
        )
        .attention
    };
    let read = |repository: &str, kind, reason| {
        Some(Attention::Skipped {
            repository: repository.to_owned(),
            kind,
            reason,
        })
    };
    assert_eq!(
        attention("nas", ScheduledMaintenanceDto::Prune),
        read(
            "nas",
            ScheduledMaintenanceDto::Prune,
            Some(SkipReasonDto::Restart)
        ),
        "the skips of that repository and that kind"
    );
    assert_eq!(
        attention("usb", ScheduledMaintenanceDto::Prune),
        read(
            "usb",
            ScheduledMaintenanceDto::Prune,
            Some(SkipReasonDto::HeldByBackups)
        )
    );
    assert_eq!(
        attention("usb", ScheduledMaintenanceDto::Check),
        read("usb", ScheduledMaintenanceDto::Check, None),
        "no skips of that kind listed"
    );
    assert_eq!(
        attention("disk", ScheduledMaintenanceDto::Prune),
        read("disk", ScheduledMaintenanceDto::Prune, None),
        "no skips of that repository listed"
    );
    let planless = judged(
        machine("demo-laptop", AT),
        Some(api::AttentionDto::Skipped {
            repository: "nas".to_owned(),
            kind: ScheduledMaintenanceDto::Prune,
        }),
    );
    assert_eq!(
        card_facts(&planless, AT_MS).attention,
        read("nas", ScheduledMaintenanceDto::Prune, None),
        "no plans reported, so no skips listed"
    );
}

/// The runs skipped in a row read in their own sentence, naming the
/// repository, the kind of run and why the last was skipped by their
/// codes, which the catalog turns into words; the link names the machine
/// too.
#[test]
fn runs_skipped_in_a_row_read_in_their_own_sentence_on_the_card_and_in_the_link() {
    let shown = |raw: &str| format!("<{raw}>");
    let text = |value: &str| MsgArg::Text(value.to_owned());
    for (kind, kind_code) in [
        (ScheduledMaintenanceDto::Check, "check"),
        (ScheduledMaintenanceDto::Prune, "prune"),
    ] {
        for (reason, reason_code) in [
            (Some(SkipReasonDto::HeldByBackups), "held-by-backups"),
            (Some(SkipReasonDto::RunGoing), "run-going"),
            (Some(SkipReasonDto::OnBattery), "on-battery"),
            (Some(SkipReasonDto::Restart), "restart"),
            (None, "unsaid"),
        ] {
            let attention = Attention::Skipped {
                repository: "nas".to_owned(),
                kind,
                reason,
            };
            assert_eq!(
                attention_words(&attention, shown),
                Words {
                    id: msg::UI_MACHINE_CARD_SKIPPED,
                    args: vec![
                        ("repository", text("nas")),
                        ("kind", text(kind_code)),
                        ("reason", text(reason_code)),
                    ],
                }
            );
            assert_eq!(
                attention_link("demo-laptop", &attention, shown),
                Words {
                    id: msg::UI_DASHBOARD_ATTENTION_SKIPPED,
                    args: vec![
                        ("hostname", text("demo-laptop")),
                        ("repository", text("nas")),
                        ("kind", text(kind_code)),
                        ("reason", text(reason_code)),
                    ],
                }
            );
        }
    }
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
    }
}

/// The hub's own machine reads as a paired one does: online, named as the
/// hub names itself, its plans from its status, each one's last run when
/// it ended, its operations that started, newest first and at most ten,
/// and the progress of the one that runs.
#[test]
fn the_hubs_own_machine_reads_as_a_paired_one_does() {
    let status = StatusDto {
        read_at: None,
        plans: vec![api::PlanStatusDto {
            plan: api::PlanSummaryDto {
                id: "documents".to_owned(),
                repository: "demo".to_owned(),
                scheduled: true,
                next_run: Some(at(30)),
                warnings: Vec::new(),
            },
            last: Some(summary_of("op-2", "documents", "failed", -60)),
            last_success: None,
            overdue: false,
        }],
        running: Vec::new(),
        unreadable_repositories: Vec::new(),
        full_disk_access: api::FullDiskAccessStateDto::NotApplicable,
        coverage: Some(api::CoverageDto {
            attention: Some(api::AttentionDto::Failed {
                plan: "documents".to_owned(),
            }),
            last_good_backup: None,
            review_at: None,
        }),
        maintained: Vec::new(),
    };
    let mut operations = OperationsState::from_history(
        [
            vec![
                summary_of("op-q", "documents", "queued", 0),
                summary_of("op-r", "documents", "running", -2),
                summary_of("op-2", "documents", "failed", -60),
            ],
            (3..15)
                .map(|n| summary_of(&format!("op-{n}"), "documents", "succeeded", -100 - n))
                .collect(),
        ]
        .concat(),
        None,
    );
    let reading = progress_reading(&progress(AT));
    if let Some(row) = operations.rows.get_mut(1) {
        row.progress = Some(reading);
    }
    let Some(own) = own_machine(
        &identity(Some("agent-hub")),
        &status,
        &operations,
        Some("0.6.0+3f937cf"),
    ) else {
        panic!("the hub's own machine isn't shown");
    };
    assert_eq!(own.machine_id, "agent-hub");
    assert_eq!(own.hostname, "demo-hub");
    assert!(own.online);
    assert_eq!(own.zone.as_deref(), Some("Europe/Berlin"));
    assert_eq!(
        own.version,
        Some(MachineVersionDto {
            version: "0.6.0+3f937cf".to_owned(),
            against_hub: None,
        }),
        "the hub's own build, with no note"
    );
    assert_eq!(own.coverage, status.coverage, "its status's verdict");
    assert_eq!(own.reports_dropped, 0);
    assert_eq!(
        own.plans,
        Some(MachinePlansDto {
            plans: vec![plan("documents", Some(("failed", -59)), Some(30))],
            left_out: 0,
            skipped_in_a_row: Vec::new(),
        })
    );
    assert_eq!(own.operations.len(), 10, "at most ten, and none queued");
    assert_eq!(
        own.operations.first(),
        Some(&MachineOperationDto {
            operation: "op-r".to_owned(),
            started_at: Some(at(-2)),
            ended_at: None,
            outcome: MachineOutcomeDto::Running,
            code: None,
            args: std::collections::BTreeMap::new(),
            detail: None,
            warnings: Vec::new(),
            more_warnings: None,
        })
    );
    assert_eq!(
        own.operations.get(1),
        Some(&MachineOperationDto {
            operation: "op-2".to_owned(),
            started_at: Some(at(-60)),
            ended_at: Some(at(-59)),
            outcome: MachineOutcomeDto::Failed,
            code: Some("daemon-unreachable".to_owned()),
            args: std::collections::BTreeMap::new(),
            detail: None,
            warnings: Vec::new(),
            more_warnings: None,
        })
    );
    assert_eq!(
        own.progress
            .as_ref()
            .map(|progress| (progress.operation.as_str(), progress.current)),
        Some(("op-r", 512))
    );
    // Without a machine ID, it has no card.
    assert_eq!(
        own_machine(&identity(None), &status, &operations, None),
        None
    );
}

/// A plan of the hub's own tells its last run as it is, queued or running
/// too, and its last success beside it, as a paired machine's plan does,
/// so its card and its page read it as they read a paired one's (#1693).
#[test]
fn the_hubs_own_plan_tells_its_last_run_and_its_last_success() {
    let standing = |status: &str, success: Option<i64>| api::PlanStatusDto {
        plan: api::PlanSummaryDto {
            id: "documents".to_owned(),
            repository: "demo".to_owned(),
            scheduled: true,
            next_run: None,
            warnings: Vec::new(),
        },
        last: Some(summary_of("op-3", "documents", status, -2)),
        last_success: success.map(|minutes| api::LastSuccessDto {
            operation: "op-1".to_owned(),
            finished_at: at(minutes),
            ago_seconds: 0,
        }),
        overdue: false,
    };
    let read = |plan: api::PlanStatusDto| {
        let status = StatusDto {
            read_at: None,
            plans: vec![plan],
            running: Vec::new(),
            unreadable_repositories: Vec::new(),
            full_disk_access: api::FullDiskAccessStateDto::NotApplicable,
            coverage: None,
            maintained: Vec::new(),
        };
        own_machine(
            &identity(Some("agent-hub")),
            &status,
            &OperationsState::default(),
            None,
        )
        .and_then(|own| own.plans)
        .map(|plans| plans.plans)
    };
    let documents = |last: (&str, i64), success: Option<i64>| MachinePlanDto {
        last_success: success.map(at),
        ..plan("documents", Some(last), None)
    };
    assert_eq!(
        read(standing("running", Some(-1500))),
        Some(vec![documents(("running", -2), Some(-1500))])
    );
    assert_eq!(
        read(standing("queued", None)),
        Some(vec![documents(("queued", -3), None)]),
        "never succeeded: no last success yet"
    );
    assert_eq!(
        read(standing("failed", Some(-1500))),
        Some(vec![documents(("failed", -1), Some(-1500))])
    );
}

/// The hub's own repositories whose scheduled runs were skipped in a row,
/// as its status tells them, read on its card as a paired machine's plans
/// tell theirs: each repository's, in the status's order, the check before
/// the prune, so its card needs attention as a paired one's does.
#[test]
fn the_hubs_own_runs_skipped_in_a_row_read_as_a_paired_machines() {
    let in_a_row = |kind, reason, minutes| api::SkippedInARowDto {
        kind,
        reason,
        skipped_at: at(minutes),
    };
    let maintained = |repository: &str, skips| api::MaintainedRepositoryDto {
        repository: repository.to_owned(),
        last_check: None,
        skipped_in_a_row: skips,
        next_runs: Vec::new(),
    };
    let status = StatusDto {
        read_at: None,
        plans: Vec::new(),
        running: Vec::new(),
        unreadable_repositories: Vec::new(),
        full_disk_access: api::FullDiskAccessStateDto::NotApplicable,
        coverage: Some(api::CoverageDto {
            attention: Some(api::AttentionDto::Skipped {
                repository: "nas".to_owned(),
                kind: ScheduledMaintenanceDto::Check,
            }),
            ..covered()
        }),
        maintained: vec![
            maintained("demo", Vec::new()),
            maintained(
                "nas",
                vec![
                    in_a_row(ScheduledMaintenanceDto::Check, SkipReasonDto::RunGoing, -90),
                    in_a_row(
                        ScheduledMaintenanceDto::Prune,
                        SkipReasonDto::HeldByBackups,
                        -30,
                    ),
                ],
            ),
            maintained(
                "usb",
                vec![in_a_row(
                    ScheduledMaintenanceDto::Prune,
                    SkipReasonDto::OnBattery,
                    -60,
                )],
            ),
        ],
    };
    let own = own_machine(
        &identity(Some("agent-hub")),
        &status,
        &OperationsState::default(),
        None,
    );
    let told = |repository: &str, kind, reason, minutes| api::MachineSkippedInARowDto {
        repository: repository.to_owned(),
        kind,
        reason,
        skipped_at: at(minutes),
    };
    assert_eq!(
        own.as_ref()
            .and_then(|own| own.plans.as_ref())
            .map(|plans| plans.skipped_in_a_row.clone()),
        Some(vec![
            told(
                "nas",
                ScheduledMaintenanceDto::Check,
                SkipReasonDto::RunGoing,
                -90
            ),
            told(
                "nas",
                ScheduledMaintenanceDto::Prune,
                SkipReasonDto::HeldByBackups,
                -30
            ),
            told(
                "usb",
                ScheduledMaintenanceDto::Prune,
                SkipReasonDto::OnBattery,
                -60
            ),
        ])
    );
    assert_eq!(
        own.map(|own| card_facts(&own, AT_MS).attention),
        Some(Some(Attention::Skipped {
            repository: "nas".to_owned(),
            kind: ScheduledMaintenanceDto::Check,
            reason: Some(SkipReasonDto::RunGoing),
        }))
    );
}

/// An operation of the hub's own that was canceled reads Canceled on its
/// card, as a paired machine's does.
#[test]
fn the_hubs_own_canceled_operation_reads_canceled() {
    let operations = OperationsState::from_history(
        vec![summary_of("op-1", "documents", "cancelled", -10)],
        None,
    );
    let own = own_machine(
        &identity(Some("agent-hub")),
        &bare_status(),
        &operations,
        None,
    );
    assert_eq!(
        own.map(|own| own.operations),
        Some(vec![MachineOperationDto {
            operation: "op-1".to_owned(),
            started_at: Some(at(-10)),
            ended_at: Some(at(-9)),
            outcome: MachineOutcomeDto::Canceled,
            code: None,
            args: std::collections::BTreeMap::new(),
            detail: None,
            warnings: Vec::new(),
            more_warnings: None,
        }])
    );
}

/// The page reads the hub's plans' status on opening, then again for each
/// operation that comes and each status that changes, the end above all,
/// which the card's status and last backup tell; never for progress, nor
/// for a story it has read for.
#[test]
fn a_new_operation_or_a_changed_status_reads_the_hubs_status_again() {
    let mut story = OwnStory::default();
    let mut operations = OperationsState::default();
    assert!(story.moves_on(&operations), "the first read");
    assert!(!story.moves_on(&operations), "nothing changed");
    operations =
        OperationsState::from_history(vec![summary_of("op-1", "documents", "queued", 0)], None);
    assert!(story.moves_on(&operations), "an operation came");
    operations.apply(&UiEvent::OperationStarted {
        operation: "op-1".to_owned(),
        repository: None,
        started_at: at(1),
    });
    assert!(story.moves_on(&operations), "it started");
    operations.apply(&UiEvent::OperationProgress {
        operation: "op-1".to_owned(),
        step: Some(api::OperationStep::BackingUp),
        unit: api::ProgressUnit::Bytes,
        current: 512,
        total: Some(2048),
        at: Some(at(2)),
    });
    assert!(!story.moves_on(&operations), "progress changes no status");
    operations.apply(&UiEvent::OperationSucceeded {
        operation: "op-1".to_owned(),
        finished_at: at(3),
        warnings: Vec::new(),
    });
    assert!(story.moves_on(&operations), "it ended");
    assert!(!story.moves_on(&operations), "the end was read for");
}

/// The hub's own card comes first, then each approved machine in the order
/// the hub lists them; until the hub's own is read, the page waits for it.
#[test]
fn the_hubs_own_card_comes_first_and_the_page_waits_for_it() {
    let fleet = Fleet::new();
    fleet
        .machines
        .set(vec![machine("demo-a", AT), machine("demo-b", AT)]);
    fleet.state.set(State::Ready);
    assert_eq!(fleet.shown_state().get_untracked(), State::Loading);
    fleet
        .own
        .set(Own::Read(Some(Box::new(machine("demo-hub", AT)))));
    assert_eq!(fleet.shown_state().get_untracked(), State::Ready);
    let names: Vec<String> = fleet
        .shown()
        .get_untracked()
        .into_iter()
        .map(|machine| machine.hostname)
        .collect();
    assert_eq!(names, ["demo-hub", "demo-a", "demo-b"]);
    assert_eq!(
        fleet.own_id().get_untracked().as_deref(),
        Some("agent-demo-hub")
    );
    fleet.own.set(Own::Read(None));
    assert_eq!(fleet.shown().get_untracked().len(), 2);
    assert_eq!(fleet.own_id().get_untracked(), None);
}

/// A pause holds the hub's own card and the time the cards are read at as
/// it holds the machines; a change to the hub's own counts as one.
#[test]
fn a_pause_holds_the_hubs_own_card_and_the_time() {
    let fleet = Fleet::new();
    fleet.state.set(State::Ready);
    fleet
        .own
        .set(Own::Read(Some(Box::new(machine("demo-hub", AT)))));
    fleet.now.set(AT_MS);
    fleet.pause();
    fleet
        .own
        .set(Own::Read(Some(Box::new(online(machine("demo-hub", AT))))));
    fleet.now.set(AT_MS + MINUTE_MS);
    assert_eq!(fleet.shown_now().get_untracked(), AT_MS);
    assert_eq!(
        fleet.shown().get_untracked().first().map(|own| own.online),
        Some(false)
    );
    assert_eq!(fleet.pending(), 1);
    assert_eq!(fleet.resume(), resumed(1));
    assert_eq!(fleet.shown_now().get_untracked(), AT_MS + MINUTE_MS);
}

/// A page paused once the hub's own machine was read stays ready; one
/// paused before it was read still waits for it.
#[test]
fn a_paused_page_stays_ready_once_the_hubs_own_was_read() {
    let fleet = Fleet::new();
    fleet.state.set(State::Ready);
    fleet
        .own
        .set(Own::Read(Some(Box::new(machine("demo-hub", AT)))));
    fleet.pause();
    assert_eq!(fleet.shown_state().get_untracked(), State::Ready);

    let waiting = Fleet::new();
    waiting.state.set(State::Ready);
    waiting.pause();
    waiting
        .own
        .set(Own::Read(Some(Box::new(machine("demo-hub", AT)))));
    assert_eq!(
        waiting.shown_state().get_untracked(),
        State::Loading,
        "the pause holds the page as it was: waiting"
    );
}

/// A card's version reads as its machine wrote it, with the note "Older
/// than the hub." or "Newer than the hub." after it when it is, none when
/// it is the hub's release or doesn't read as one, and "Not reported yet"
/// before the machine gave one (#1707).
#[test]
fn a_cards_version_reads_as_written_with_a_note_when_older_or_newer() {
    let version = |against_hub| MachineVersionDto {
        version: "0.6.0+3f937cf".to_owned(),
        against_hub,
    };
    let written = || vec![("version", MsgArg::Text("0.6.0+3f937cf".to_owned()))];
    for (told, id) in [
        (None, msg::UI_MACHINE_CARD_VERSION_SHOWN),
        (
            Some(AgainstHubDto::Older),
            msg::UI_MACHINE_CARD_VERSION_OLDER,
        ),
        (
            Some(AgainstHubDto::Newer),
            msg::UI_MACHINE_CARD_VERSION_NEWER,
        ),
    ] {
        assert_eq!(
            version_words(Some(&version(told))),
            Words {
                id,
                args: written()
            },
            "{told:?}"
        );
    }
    assert_eq!(
        version_words(None),
        Words {
            id: msg::UI_MACHINE_CARD_VERSION_UNREPORTED,
            args: Vec::new()
        }
    );
}

/// The read of the hub's own machine unanswered past its patience shows
/// the approved machines without it and says so, until the read answers
/// (#1692).
#[test]
fn an_unanswered_read_of_the_hubs_own_shows_the_approved_machines_until_it_answers() {
    let fleet = Fleet::new();
    fleet.machines.set(vec![machine("demo-a", AT)]);
    fleet.state.set(State::Ready);
    assert_eq!(fleet.own_unread().get_untracked(), None);
    fleet.own_unanswered(false);
    assert_eq!(fleet.shown_state().get_untracked(), State::Ready);
    assert_eq!(
        fleet.own_unread().get_untracked(),
        Some(msg::UI_DASHBOARD_OWN_UNANSWERED)
    );
    assert_eq!(fleet.own_id().get_untracked(), None);
    let names: Vec<String> = fleet
        .shown()
        .get_untracked()
        .into_iter()
        .map(|machine| machine.hostname)
        .collect();
    assert_eq!(names, ["demo-a"]);
    fleet
        .own
        .set(Own::Read(Some(Box::new(machine("demo-hub", AT)))));
    assert_eq!(fleet.own_unread().get_untracked(), None);
    assert_eq!(fleet.shown().get_untracked().len(), 2);
}

/// A later unanswered read never takes back the hub's own machine once it
/// was read, nor its absence when the hub didn't say who it is.
#[test]
fn an_unanswered_read_keeps_the_hubs_own_once_read() {
    let fleet = Fleet::new();
    fleet.state.set(State::Ready);
    fleet
        .own
        .set(Own::Read(Some(Box::new(machine("demo-hub", AT)))));
    fleet.own_unanswered(true);
    assert_eq!(fleet.own_unread().get_untracked(), None);
    assert_eq!(fleet.shown().get_untracked().len(), 1);

    let nameless = Fleet::new();
    nameless.own.set(Own::Read(None));
    nameless.own_unanswered(false);
    assert_eq!(nameless.own.get_untracked(), Own::Read(None));
}

/// Once the hub said which machine it is, a read of its status unanswered
/// says that, not that the hub didn't say which machine it is; who it is
/// unanswered says so whatever came before.
#[test]
fn an_unanswered_status_of_the_hubs_own_says_so_once_it_said_which_machine_it_is() {
    let fleet = Fleet::new();
    fleet.state.set(State::Ready);
    fleet.own_unanswered(true);
    assert_eq!(
        fleet.own_unread().get_untracked(),
        Some(msg::UI_DASHBOARD_OWN_STATUS_UNANSWERED)
    );
    fleet.own_unanswered(false);
    assert_eq!(
        fleet.own_unread().get_untracked(),
        Some(msg::UI_DASHBOARD_OWN_UNANSWERED)
    );
    fleet.own_unanswered(true);
    assert_eq!(
        fleet.own_unread().get_untracked(),
        Some(msg::UI_DASHBOARD_OWN_STATUS_UNANSWERED),
        "who it is answered since, and its status didn't"
    );
}

/// The hub's own machine unread counts as one machine needing attention,
/// on the dashboard, in its sentence and in the header on every page, as
/// its verdict is missing (decision 200, point 4); once read and covered,
/// it no longer does.
#[test]
fn the_hubs_own_unread_counts_as_needing_attention() {
    let fleet = Fleet::new();
    fleet.machines.set(vec![machine("demo-laptop", AT)]);
    fleet.state.set(State::Ready);
    fleet.now.set(AT_MS);
    let attention = fleet.attention();
    let live = fleet.header_attention(RwSignal::new("/".to_owned()).into());
    let elsewhere = fleet.header_attention(RwSignal::new("/operations".to_owned()).into());
    assert_eq!(attention.get_untracked(), 0);
    fleet.own_unanswered(true);
    assert_eq!(attention.get_untracked(), 1);
    assert_eq!(live.get_untracked(), 1);
    assert_eq!(elsewhere.get_untracked(), 1);
    fleet.pause();
    fleet
        .own
        .set(Own::Read(Some(Box::new(machine("demo-hub", AT)))));
    assert_eq!(attention.get_untracked(), 1, "paused, it holds");
    let _ = fleet.resume();
    assert_eq!(attention.get_untracked(), 0, "read, and covered");
}

/// A paused page shows what it held of the hub's own machine: unread, or
/// still waiting.
#[test]
fn a_paused_page_holds_whether_the_hubs_own_was_unread() {
    let fleet = Fleet::new();
    fleet.state.set(State::Ready);
    fleet.own_unanswered(false);
    fleet.pause();
    fleet
        .own
        .set(Own::Read(Some(Box::new(machine("demo-hub", AT)))));
    assert!(fleet.own_unread().get_untracked().is_some());
    let _ = fleet.resume();
    assert_eq!(fleet.own_unread().get_untracked(), None);
}

/// The hub's own read going unanswered, or answering that it names no
/// machine, changes no card, so a pause counts no change for it; its card
/// coming counts one.
#[test]
fn a_pause_counts_the_hubs_own_by_its_card() {
    let fleet = Fleet::new();
    fleet.state.set(State::Ready);
    fleet.pause();
    fleet.own_unanswered(false);
    assert_eq!(fleet.pending(), 0);
    fleet.own.set(Own::Read(None));
    assert_eq!(fleet.pending(), 0);
    assert_eq!(fleet.resume(), resumed(0));

    fleet.pause();
    fleet
        .own
        .set(Own::Read(Some(Box::new(machine("demo-hub", AT)))));
    assert_eq!(fleet.resume(), resumed(1));
}

/// A machine's page is a page not found only once the machines and the
/// hub's own are read and it is neither: while the hub's own is unread, it
/// may be the hub's (#1692).
#[test]
fn a_machines_page_is_not_found_only_once_the_hubs_own_was_read() {
    assert!(not_found(State::Ready, false, false));
    assert!(!not_found(State::Ready, false, true));
    assert!(!not_found(State::Ready, true, false));
    assert!(!not_found(State::Loading, false, false));
    assert!(!not_found(State::Unreachable, false, false));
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

/// The count is the machines the hub's verdict says need attention, as
/// the cards read it: a run falling due counts once the hub reads it so
/// (decision 198).
#[test]
fn the_count_is_the_machines_the_hubs_verdict_says_need_attention() {
    assert_eq!(attention_count(&[]), 0);
    let mut machines = [
        failing("demo-a"),
        falls_due("demo-b"),
        machine("demo-c", AT),
        failing("demo-d"),
    ];
    assert_eq!(attention_count(&machines), 2);
    if let Some(due) = machines.get_mut(1) {
        *due = fell_due("demo-b");
    }
    assert_eq!(attention_count(&machines), 3);
}

/// The link is "Machines" alone while no machine needs attention, and says
/// how many do in words, by its plural, while some do.
#[test]
fn the_machines_link_says_how_many_need_attention_only_while_some_do() {
    assert_eq!(
        machines_link(0),
        Words {
            id: msg::UI_NAV_MACHINES,
            args: Vec::new(),
        }
    );
    for (attention, said) in [(1, 1), (2, 2)] {
        assert_eq!(
            machines_link(attention),
            Words {
                id: msg::UI_NAV_MACHINES_ATTENTION,
                args: vec![("attention", MsgArg::Count(said))],
            }
        );
    }
}

/// A pause holds the count with the cards; the resume counts the latest.
#[test]
fn a_paused_fleets_count_holds_until_it_resumes() {
    let fleet = read_fleet(vec![falls_due("demo-desktop")]);
    let attention = fleet.attention();
    assert_eq!(attention.get_untracked(), 0);
    fleet.machines.set(vec![fell_due("demo-desktop")]);
    assert_eq!(attention.get_untracked(), 1, "live, it follows the reads");
    fleet.pause();
    fleet
        .machines
        .update(|machines| machines.push(failing("demo-laptop")));
    assert_eq!(attention.get_untracked(), 1, "paused, it holds");
    fleet.resume();
    assert_eq!(attention.get_untracked(), 2);
}

/// A pause ends with the page that took it: the fleet shows the latest
/// again, saying nothing.
#[test]
fn a_released_pause_shows_the_latest_again() {
    let fleet = read_fleet(vec![machine("demo-a", AT)]);
    fleet.pause();
    fleet
        .machines
        .update(|machines| machines.push(machine("demo-b", AT)));
    fleet.release();
    assert!(!fleet.paused());
    assert_eq!(fleet.shown().get_untracked().len(), 2);
    fleet.release();
    assert!(!fleet.paused(), "a fleet not paused stays so");
}

/// Once following stops, the fleet forgets what it read: the next session
/// shows "Loading…" until its own read lands, never the last one's cards.
#[test]
fn a_reset_fleet_waits_for_its_first_read_as_a_new_one_does() {
    let fleet = read_fleet(vec![failing("demo-a")]);
    fleet
        .own
        .set(Own::Read(Some(Box::new(machine("demo-hub", AT)))));
    fleet.pause();
    fleet.reset();
    assert!(fleet.machines.get_untracked().is_empty());
    assert_eq!(fleet.state.get_untracked(), State::Loading);
    assert_eq!(fleet.own.get_untracked(), Own::Waiting);
    assert_eq!(fleet.now.get_untracked(), 0);
    assert!(!fleet.paused());
    assert_eq!(fleet.shown_state().get_untracked(), State::Loading);
    assert!(fleet.shown().get_untracked().is_empty());
}

/// The header's count follows the fleet live where the Machines link is
/// current: the dashboard and each machine's page, below `/machines`.
#[test]
fn the_count_is_live_on_the_dashboard_and_each_machines_page_alone() {
    for live in ["/", "/machines", "/machines/agent-demo-laptop"] {
        assert!(counts_live(live), "{live}");
    }
    for fixed in [
        "/operations",
        "/plans",
        "/machinesx",
        "/settings/machines",
        "",
    ] {
        assert!(!counts_live(fixed), "{fixed}");
    }
}

/// On the dashboard and a machine's page the header's count follows the
/// fleet live, and their pause holds it as it holds the cards.
#[test]
fn the_headers_count_follows_the_fleet_live_on_the_dashboard_held_by_its_pause() {
    let fleet = read_fleet(vec![falls_due("demo-desktop")]);
    let page = RwSignal::new("/".to_owned());
    let count = fleet.header_attention(page.into());
    assert_eq!(count.get_untracked(), 0);
    fleet.machines.set(vec![fell_due("demo-desktop")]);
    assert_eq!(count.get_untracked(), 1);
    fleet.pause();
    fleet
        .machines
        .update(|machines| machines.push(failing("demo-laptop")));
    assert_eq!(count.get_untracked(), 1, "paused, it holds");
    fleet.resume();
    assert_eq!(count.get_untracked(), 2);
    page.set("/machines/agent-demo-desktop".to_owned());
    fleet
        .machines
        .update(|machines| machines.push(failing("demo-nas")));
    assert_eq!(count.get_untracked(), 3, "a machine's page is live too");
}

/// On any other page the header's count is read as the page opens and holds
/// while the reader is there, whatever the fleet reads meanwhile; the next
/// page opened reads it again (decision 200).
#[test]
fn elsewhere_the_headers_count_is_read_as_the_page_opens_and_holds_until_another_opens() {
    let fleet = read_fleet(vec![falls_due("demo-desktop")]);
    let page = RwSignal::new("/operations".to_owned());
    let count = fleet.header_attention(page.into());
    assert_eq!(count.get_untracked(), 0);
    fleet.machines.set(vec![fell_due("demo-desktop")]);
    assert_eq!(count.get_untracked(), 0, "a run falling due");
    fleet
        .machines
        .update(|machines| machines.push(failing("demo-laptop")));
    fleet
        .own
        .set(Own::Read(Some(Box::new(failing("demo-hub")))));
    fleet.state.set(State::Unreachable);
    assert_eq!(count.get_untracked(), 0, "reads landing");
    page.set("/plans".to_owned());
    assert_eq!(count.get_untracked(), 3);
    page.set("/operations".to_owned());
    assert_eq!(count.get_untracked(), 3);
    fleet
        .machines
        .update(|machines| machines.push(failing("demo-nas")));
    assert_eq!(count.get_untracked(), 3, "another page opened, it holds");
}

/// A page opened before the fleet's first read has landed counts once it
/// lands, the hub's own machine with it, then holds.
#[test]
fn a_page_opened_before_the_first_read_counts_once_it_lands() {
    let fleet = Fleet::new();
    fleet.now.set(AT_MS);
    let page = RwSignal::new("/operations".to_owned());
    let count = fleet.header_attention(page.into());
    fleet.machines.set(vec![failing("demo-laptop")]);
    assert_eq!(count.get_untracked(), 0, "the machines still loading");
    fleet.state.set(State::Ready);
    assert_eq!(count.get_untracked(), 0, "the hub's own still waited for");
    fleet
        .own
        .set(Own::Read(Some(Box::new(failing("demo-hub")))));
    assert_eq!(count.get_untracked(), 2);
    fleet
        .machines
        .update(|machines| machines.push(failing("demo-nas")));
    assert_eq!(count.get_untracked(), 2);
}

/// Signed out and in again on the same page, the count the page read is the
/// last session's: it is read again once the new session's first read
/// lands.
#[test]
fn a_reset_fleet_counts_again_on_the_same_page_once_its_first_read_lands() {
    let fleet = read_fleet(vec![failing("demo-laptop")]);
    let page = RwSignal::new("/operations".to_owned());
    let count = fleet.header_attention(page.into());
    assert_eq!(count.get_untracked(), 1);
    fleet.reset();
    assert_eq!(count.get_untracked(), 0, "nothing read yet");
    fleet.now.set(AT_MS);
    fleet
        .machines
        .set(vec![failing("demo-laptop"), failing("demo-nas")]);
    fleet.own.set(Own::Read(None));
    fleet.state.set(State::Ready);
    assert_eq!(count.get_untracked(), 2);
}

/// The hub's own status is read again at a tick that finds its card's
/// next run past due (#1689): a plan's next run can move on with no
/// operation, and the read brings it. Not before it falls due, nor for a
/// card with none planned. While no read answers after it fell due, the
/// next tick tries again, a few times and no more for that run, so a hub
/// that never answers isn't read forever; a later run past due gets its
/// own tries.
#[test]
fn a_next_run_past_due_reads_the_hubs_status_again_until_a_read_answers() {
    let mut due = OwnDue::default();
    assert!(!due.falls(&NextRun::NotPlanned));
    assert!(!due.falls(&NextRun::At(at(0))));
    for tick in 1..=3 {
        assert!(due.falls(&NextRun::WasDue(at(0))), "try {tick}");
    }
    assert!(!due.falls(&NextRun::WasDue(at(0))), "its tries ran out");
    assert!(due.falls(&NextRun::WasDue(at(60))), "the next one past due");
    due.answered(AT_MS + 65 * MINUTE_MS);
    assert!(
        due.falls(&NextRun::WasDue(at(60))),
        "answered as it fell due, not after"
    );
    due.answered(AT_MS + 65 * MINUTE_MS + 1);
    assert!(
        !due.falls(&NextRun::WasDue(at(60))),
        "a read answered since it fell due"
    );
}

/// A read that answered once the next run had fallen due brought what the
/// hub says of it, as the opening page's first read does: no tick reads
/// again for it. One that answered before it fell due didn't.
#[test]
fn a_read_answered_after_the_next_run_fell_due_is_not_followed_by_another() {
    let mut due = OwnDue::default();
    due.answered(AT_MS + 10 * MINUTE_MS);
    assert!(!due.falls(&NextRun::WasDue(at(0))), "the opening read");
    assert!(due.falls(&NextRun::WasDue(at(30))), "fell due since");
}

/// The next run alone reads as the card tells it: was due once past due,
/// at its time while the machine runs, and none with no plan.
#[test]
fn the_next_run_alone_reads_as_the_card_tells_it() {
    let late = online(with_plans(
        machine("demo-laptop", AT),
        vec![plan("documents", Some(("succeeded", -60)), Some(-30))],
        0,
    ));
    assert_eq!(next_run(&late, AT_MS), NextRun::WasDue(at(-30)));
    assert_eq!(next_run(&running(late), AT_MS), NextRun::At(at(-30)));
    assert_eq!(
        next_run(&online(machine("demo-laptop", AT)), AT_MS),
        NextRun::NotPlanned
    );
}
