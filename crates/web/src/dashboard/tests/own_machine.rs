//! The hub's own machine and its card.

use super::*;

/// The hub's own machine reads as a paired one does: online, named as the
/// hub names itself, its plans from its status, each one's last run when
/// it ended, its operations that started, newest first and at most ten,
/// and the progress of the one that runs.
#[test]
fn the_hubs_own_machine_reads_as_a_paired_one_does() {
    let status = StatusDto {
        untold_failures: None,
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
            state: Some(api::PlanStateDto::Failed),
            activity: Some(api::PlanActivityDto::Idle),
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
        repository_attention: Vec::new(),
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
        state: Some(api::PlanStateDto::Ok),
        activity: Some(api::PlanActivityDto::Idle),
    };
    let read = |plan: api::PlanStatusDto| {
        let status = StatusDto {
            untold_failures: None,
            read_at: None,
            plans: vec![plan],
            running: Vec::new(),
            unreadable_repositories: Vec::new(),
            full_disk_access: api::FullDiskAccessStateDto::NotApplicable,
            coverage: None,
            maintained: Vec::new(),
            repository_attention: Vec::new(),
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
        untold_failures: None,
        read_at: None,
        plans: Vec::new(),
        running: Vec::new(),
        repository_attention: Vec::new(),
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
    operations.apply(&UiEvent::Changed {
        topics: vec![api::Topic::Plans],
    });
    assert!(
        story.moves_on(&operations),
        "a status hint reads the status again"
    );
    assert!(!story.moves_on(&operations), "the hint was read for");
    operations.apply(&UiEvent::Changed {
        topics: vec![api::Topic::Unknown],
    });
    assert!(
        story.moves_on(&operations),
        "a topic this build doesn't know reads the status again too"
    );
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

/// Decision 231: the hub's own card carries its repositories that need
/// attention from its status, beside its coverage.
#[test]
fn the_hubs_own_card_carries_its_repositories_that_need_attention() {
    let damaged = vec![api::RepositoryAttentionDto {
        repository: "nas".to_owned(),
        repository_id: Some("a".repeat(64)),
        condition: api::RepositoryConditionDto::IndexIncomplete,
        clears_here: true,
        restic_locks_unseen: false,
    }];
    let status = StatusDto {
        repository_attention: damaged.clone(),
        coverage: Some(covered()),
        ..bare_status()
    };
    let own = own_machine(
        &identity(Some("agent-hub")),
        &status,
        &OperationsState::default(),
        None,
    );
    assert_eq!(own.map(|own| own.repository_attention), Some(damaged));
}
