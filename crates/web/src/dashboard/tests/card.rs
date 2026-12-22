//! What a machine's card tells.

use super::*;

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
            repositories: Vec::new(),
            left_out: 0,
            refused: None,
            connection_refused: false,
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
            repositories: Vec::new(),
            left_out: 0,
            refused: None,
            connection_refused: false,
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
            repositories: Vec::new(),
            left_out: 0,
            refused: None,
            connection_refused: false,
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

/// A claim the hub refused a machine, on `repository`.
fn refused(repository: &str, reason: RefusedClaimReasonDto) -> RefusedClaimDto {
    RefusedClaimDto {
        repository: repository.to_owned(),
        reason,
        holder: None,
        until: None,
    }
}

/// A card counts the claims the hub refused its machine (decision 210),
/// and tells none when it refused none.
#[test]
fn a_card_counts_the_claims_the_hub_refused_its_machine_and_tells_none_without_one() {
    let mut laptop = machine("demo-laptop", AT);
    assert_eq!(card_facts(&laptop, AT_MS).refused, None);
    laptop.refused_claims = vec![
        refused("photos", RefusedClaimReasonDto::Held),
        refused("aaaaaaaa", RefusedClaimReasonDto::Shared),
    ];
    assert_eq!(card_facts(&laptop, AT_MS).refused, Some(2));
}

/// A claim another machine's lease holds names that machine; one a
/// machine removed since holds says when its lease runs out, in the
/// viewer's zone, or that it runs out, when the hub gave no time it can
/// read; one other machines use says so. Each names the repository and
/// this machine, the way out.
#[test]
fn a_refused_claim_names_its_holder_its_leases_end_or_that_others_use_it() {
    let viewer = zone("America/New_York");
    let text = |value: &str| MsgArg::Text(value.to_owned());
    let held = RefusedClaimDto {
        holder: Some("demo-desktop".to_owned()),
        ..refused("photos", RefusedClaimReasonDto::Held)
    };
    assert_eq!(
        refused_claim_words(&held, "demo-laptop", Some(&viewer)),
        Words {
            id: msg::UI_MACHINE_CLAIM_REFUSED_HELD,
            args: vec![
                ("repository", text("photos")),
                ("holder", text("demo-desktop")),
                ("hostname", text("demo-laptop")),
            ],
        }
    );
    let removed = |until: Option<&str>| RefusedClaimDto {
        until: until.map(str::to_owned),
        ..refused("photos", RefusedClaimReasonDto::Held)
    };
    assert_eq!(
        refused_claim_words(&removed(Some(AT)), "demo-laptop", Some(&viewer)),
        Words {
            id: msg::UI_MACHINE_CLAIM_REFUSED_HELD_REMOVED,
            args: vec![
                ("repository", text("photos")),
                ("hostname", text("demo-laptop")),
                (
                    "until",
                    MsgArg::Timestamp {
                        utc_ms: AT_MS,
                        zone: Some(viewer.clone()),
                    },
                ),
            ],
        }
    );
    let undated = Words {
        id: msg::UI_MACHINE_CLAIM_REFUSED_HELD_REMOVED_UNDATED,
        args: vec![
            ("repository", text("photos")),
            ("hostname", text("demo-laptop")),
        ],
    };
    assert_eq!(
        refused_claim_words(&removed(None), "demo-laptop", Some(&viewer)),
        undated
    );
    assert_eq!(
        refused_claim_words(&removed(Some("soon")), "demo-laptop", Some(&viewer)),
        undated
    );
    assert_eq!(
        refused_claim_words(
            &refused("aaaaaaaa", RefusedClaimReasonDto::Shared),
            "demo-laptop",
            Some(&viewer)
        ),
        Words {
            id: msg::UI_MACHINE_CLAIM_REFUSED_SHARED,
            args: vec![
                ("repository", text("aaaaaaaa")),
                ("hostname", text("demo-laptop")),
            ],
        }
    );
}

/// A machine whose refused claims changed reads as changed while the
/// dashboard is paused, and the hub deciding a machine's claims reads the
/// machines again, so the card and the page show them as they come.
#[test]
fn refused_claims_that_changed_read_as_a_change_and_their_event_reads_again() {
    let held = vec![machine("demo-a", AT)];
    let refusing = HubMachineDto {
        refused_claims: vec![refused("photos", RefusedClaimReasonDto::Shared)],
        ..machine("demo-a", AT)
    };
    assert_eq!(changes_since(&held, &[refusing]), 1);
    assert!(reads_again(&UiEvent::MachineClaims {
        machine: "agent-demo-a".to_owned(),
    }));
}

/// A machine whose connection the hub started or stopped refusing reads as
/// changed while the dashboard is paused, the hub's word of it reads the
/// machines again, and the card says it (#2031).
#[test]
fn a_refused_connection_reads_as_a_change_and_its_event_reads_again() {
    let held = vec![machine("demo-a", AT)];
    let refusing = HubMachineDto {
        refused_connection: Some(refused_connection(
            api::RefusedOlderDto::Machine,
            Some("0.6.0"),
        )),
        ..machine("demo-a", AT)
    };
    assert_eq!(changes_since(&held, std::slice::from_ref(&refusing)), 1);
    assert!(card_facts(&refusing, 0).connection_refused);
    assert!(!card_facts(&held[0], 0).connection_refused);
    assert!(reads_again(&UiEvent::MachineRefused {
        machine: "agent-demo-a".to_owned(),
    }));
}

fn refused_connection(
    older: api::RefusedOlderDto,
    machine: Option<&str>,
) -> api::RefusedConnectionDto {
    api::RefusedConnectionDto {
        at: AT.to_owned(),
        hub_version: Some("0.7.0".to_owned()),
        machine_version: machine.map(str::to_owned),
        older,
    }
}

/// What the hub's pages say of a refused connection names both builds and
/// the side to upgrade, for each side; a machine that named no build is
/// older than the check, whatever the hub decided (#2031).
#[test]
fn a_refused_connection_says_which_side_to_upgrade() {
    use api::RefusedOlderDto::{AnotherBuild, BeforeTheCheck, Hub, Machine};

    let said = |older, machine| {
        let words = crate::dashboard::refused_connection_words(
            "demo-a",
            &refused_connection(older, machine),
        );
        (words.id, format!("{:?}", words.args))
    };
    let args = |machine: &str| {
        format!(
            "{:?}",
            vec![
                ("hostname", MsgArg::Text("demo-a".to_owned())),
                ("machine", MsgArg::Text(machine.to_owned())),
                ("hub", MsgArg::Text("0.7.0".to_owned())),
            ]
        )
    };
    assert_eq!(
        said(Machine, Some("0.6.0")),
        (msg::UI_MACHINE_REFUSED_MACHINE_OLDER, args("0.6.0"))
    );
    assert_eq!(
        said(Hub, Some("0.8.0")),
        (msg::UI_MACHINE_REFUSED_HUB_OLDER, args("0.8.0"))
    );
    assert_eq!(
        said(AnotherBuild, Some("0.7.0+a1b2c3d")),
        (msg::UI_MACHINE_REFUSED_ANOTHER_BUILD, args("0.7.0+a1b2c3d"))
    );
    assert_eq!(
        said(BeforeTheCheck, None),
        (msg::UI_MACHINE_REFUSED_BEFORE_THE_CHECK, args(""))
    );
    assert_eq!(
        said(AnotherBuild, None),
        (msg::UI_MACHINE_REFUSED_BEFORE_THE_CHECK, args(""))
    );
}
