//! Tests of the page of agents: each machine, its operations, its version and its plans.

use super::*;

#[tokio::test]
async fn the_page_lists_each_agent_with_its_key_its_wait_its_lookalike_a_second_computer_and_its_old_hub_gone()
 {
    let daemon = Daemon::hub(false);
    let earlier = Timestamp::from_second(1_799_999_400).unwrap();
    let approved = agent(1, "macbook", true, earlier);
    let waiting = agent(2, "rnacbook", false, earlier);
    daemon.registry.hold(approved.clone());
    daemon.registry.hold(waiting.clone());
    // The hub took one computer under the waiting agent's ID and refused
    // a second.
    for computer in ["a", "b"] {
        let fingerprint = MachineFingerprint::from_hex(&computer.repeat(64)).unwrap();
        daemon
            .registry
            .check_machine(waiting.agent_id, Some(&fingerprint), earlier)
            .await
            .unwrap();
    }
    // The approved machine's person said the hub it left, named, is gone;
    // the waiting one's said so of a hold that couldn't be read (#2078).
    let left = domain::fleet::PublicKey::from_bytes([0x31; 32]).unwrap();
    let stated_at = Timestamp::from_second(1_799_990_000).unwrap();
    let hold_until = Timestamp::from_second(1_800_090_000).unwrap();
    // Shown 100,000 seconds more from the list's read, and a quarter of a
    // second more, which the page is told as one.
    let shown_until = Timestamp::from_second(1_800_100_000).unwrap();
    let a_moment_more = Timestamp::from_millisecond(1_800_000_000_250).unwrap();
    for (agent, hub, until, shown_until) in [
        (&approved, Some(left), Some(hold_until), shown_until),
        (&waiting, None, None, a_moment_more),
    ] {
        let heard = domain::maintenance::HeardOldHubGone {
            agent_id: agent.agent_id,
            statement: domain::maintenance::OldHubGone {
                hub,
                stated_at,
                hold_until: until,
            },
            shown_until,
        };
        assert!(daemon.registry.record_old_hub_gone(&heard).await.unwrap());
    }
    let response = daemon
        .send(build(
            Method::GET,
            api::HUB_MACHINES_PATH,
            LOOPBACK,
            &[],
            "",
        ))
        .await;
    assert_eq!(response.status(), StatusCode::OK);
    let listed: api::HubAgentsDto = serde_json::from_value(json(response).await).unwrap();
    let expected = |record: &AgentRecord, status, looks_like| api::HubAgentDto {
        machine_id: record.agent_id.as_uuid().to_string(),
        hostname: record.hostname.as_str().to_owned(),
        name_key: record.hostname_key().as_str().to_owned(),
        key: record.key.to_hex(),
        fingerprint: Fingerprint::of_key(&record.key).to_string(),
        status,
        since: earlier.to_string(),
        seconds_ago: 600,
        looks_like,
        second_machine_at: None,
        old_hub_gone: None,
        held_after_leaving: None,
        refused_connection: None,
        summary: None,
        recovered: false,
        shares_name: false,
        shares_id: false,
    };
    let mut flagged = expected(
        &waiting,
        api::AgentStatusDto::Pending,
        Some(api::LookalikeDto {
            machine_id: approved.agent_id.as_uuid().to_string(),
            hostname: "macbook".to_owned(),
            last_seen: earlier.to_string(),
        }),
    );
    flagged.second_machine_at = Some(earlier.to_string());
    flagged.old_hub_gone = Some(api::OldHubGoneDto {
        fingerprint: None,
        stated_at: stated_at.to_string(),
        hold_until: None,
        shown_for: 1,
    });
    let mut said = expected(&approved, api::AgentStatusDto::Approved, None);
    said.old_hub_gone = Some(api::OldHubGoneDto {
        fingerprint: Some(Fingerprint::of_key(&left).to_string()),
        stated_at: stated_at.to_string(),
        hold_until: Some(hold_until.to_string()),
        shown_for: 100_000,
    });
    assert_eq!(listed.machines, [said, flagged]);
}

/// A machine held after leaving its previous hub is listed with when its
/// hold ends, on the hub's clock, and how many more seconds that is from
/// the list's read, a part of a second told as a whole one; a machine with
/// no hold running isn't (#2078).
#[tokio::test]
async fn the_page_lists_a_machine_held_after_leaving_and_until_when() {
    use app::ports::OwnershipRegistry as _;
    let daemon = Daemon::hub(false);
    let earlier = Timestamp::from_second(1_799_999_400).unwrap();
    let held = agent(1, "laptop", false, earlier);
    daemon.registry.hold(held.clone());
    daemon.registry.hold(agent(2, "desktop", true, earlier));
    let now = Timestamp::from_second(1_800_000_000).unwrap();
    let until = Timestamp::from_millisecond(1_800_003_600_250).unwrap();
    daemon
        .owners
        .hear_hold_after_leaving(held.agent_id, until, now)
        .await
        .unwrap();
    let response = daemon
        .send(build(
            Method::GET,
            api::HUB_MACHINES_PATH,
            LOOPBACK,
            &[],
            "",
        ))
        .await;
    assert_eq!(response.status(), StatusCode::OK);
    let listed: api::HubAgentsDto = serde_json::from_value(json(response).await).unwrap();
    let mut holds: Vec<_> = listed
        .machines
        .into_iter()
        .map(|machine| (machine.hostname, machine.held_after_leaving))
        .collect();
    holds.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(
        holds,
        [
            ("desktop".to_owned(), None),
            (
                "laptop".to_owned(),
                Some(api::HeldAfterLeavingDto {
                    until: until.to_string(),
                    held_for: 3_601,
                })
            ),
        ]
    );
}

/// The dashboard's route: each approved machine with its latest
/// operations, newest first, a failure's code, a cancel and the count let
/// go of; no waiting machine; and whether it is covered by the hub's clock:
/// one approved 10 minutes ago that hasn't reported its plans needs no
/// attention yet, and is read again 15 minutes after its approval.
#[tokio::test]
async fn the_page_shows_each_approved_machine_with_its_latest_operations() {
    let daemon = Daemon::hub(false);
    let earlier = Timestamp::from_second(1_799_999_400).unwrap();
    let approved = agent(1, "macbook", true, earlier);
    daemon.registry.hold(approved.clone());
    daemon.registry.hold(agent(2, "laptop", false, earlier));
    let failed = Happening::Failed {
        code: WireName::parse("repository-unreachable").unwrap(),
        words: domain::fleet::FailureWords::none(),
    };
    for (seq, n, happening, at) in [
        (1, 1, Happening::Started, 1_799_999_000),
        (2, 1, Happening::Succeeded, 1_799_999_100),
        (3, 2, failed, 1_799_999_200),
        (4, 3, Happening::Canceled, 1_799_999_300),
    ] {
        let entry = OutboxEntry {
            epoch: OutboxEpoch::from_uuid(Uuid::from_u128(0xe1)),
            seq: ReportSeq::new(seq).unwrap(),
            report: AgentReport {
                op_id: OperationId::from_uuid(Uuid::from_u128(n)),
                happening,
                at: EpochSeconds::from_seconds(at),
                warnings: domain::fleet::WarningCounts::none(),
            },
        };
        daemon
            .inbox
            .ingest(approved.agent_id, &entry, now())
            .await
            .unwrap();
    }
    let response = daemon
        .send(build(
            Method::GET,
            api::HUB_DASHBOARD_PATH,
            LOOPBACK,
            &[],
            "",
        ))
        .await;
    assert_eq!(response.status(), StatusCode::OK);
    let shown: api::HubMachinesDto = serde_json::from_value(json(response).await).unwrap();
    let time = |second| Some(Timestamp::from_second(second).unwrap().to_string());
    assert_eq!(
        shown.machines,
        [api::HubMachineDto {
            machine_id: approved.agent_id.as_uuid().to_string(),
            hostname: "macbook".to_owned(),
            last_seen: approved.last_seen.to_string(),
            online: false,
            zone: None,
            version: None,
            reports_dropped: 0,
            operations: vec![
                api::MachineOperationDto {
                    operation: Uuid::from_u128(3).to_string(),
                    started_at: None,
                    ended_at: time(1_799_999_300),
                    outcome: api::MachineOutcomeDto::Canceled,
                    code: None,
                    args: std::collections::BTreeMap::new(),
                    detail: None,
                    warnings: Vec::new(),
                    more_warnings: None,
                },
                api::MachineOperationDto {
                    operation: Uuid::from_u128(2).to_string(),
                    started_at: None,
                    ended_at: time(1_799_999_200),
                    outcome: api::MachineOutcomeDto::Failed,
                    code: Some("repository-unreachable".to_owned()),
                    args: std::collections::BTreeMap::new(),
                    detail: None,
                    warnings: Vec::new(),
                    more_warnings: None,
                },
                api::MachineOperationDto {
                    operation: Uuid::from_u128(1).to_string(),
                    started_at: time(1_799_999_000),
                    ended_at: time(1_799_999_100),
                    outcome: api::MachineOutcomeDto::Succeeded,
                    code: None,
                    args: std::collections::BTreeMap::new(),
                    detail: None,
                    warnings: Vec::new(),
                    more_warnings: None,
                },
            ],
            plans: None,
            progress: None,
            accepts: Vec::new(),
            coverage: Some(api::CoverageDto {
                attention: None,
                last_good_backup: None,
                review_at: time(1_800_000_300),
            }),
            repository_attention: Vec::new(),
            repository_attention_left_out: 0,
            refused_claims: Vec::new(),
            refused_connection: None,
        }]
    );
}

/// `agent`'s report claiming each of `claims`, a repository's digit and
/// whether it holds another machine's snapshots, decided at the hub's now.
async fn claims(daemon: &Daemon, agent: AgentId, claims: &[(char, bool)]) {
    use app::ports::OwnershipRegistry as _;
    use domain::maintenance::{RepositoryReport, RepositoryReports, StartWindow};

    let reports = claims.iter().map(|(digit, shared)| RepositoryReport {
        repository: domain::RepositoryId::parse(&digit.to_string().repeat(64)).unwrap(),
        request: domain::planning::Maintenance::Local,
        holds_other_agents_snapshots: *shared,
        floor: None,
    });
    daemon
        .owners
        .report(
            agent,
            &RepositoryReports::new(reports),
            &[],
            now(),
            &StartWindow::new([], []),
            false,
        )
        .await
        .unwrap();
}

/// The dashboard's route names each claim the hub refused a machine, in
/// order of its repository's name: one another machine holds names it by
/// its full hostname; one a machine removed since holds names none and says
/// when its lease stops binding; one other machines use names none. A
/// machine refused nothing leaves `refused-claims` out (decision 210).
#[tokio::test]
async fn the_dashboard_names_each_claim_the_hub_refused_a_machine() {
    let daemon = Daemon::hub(false);
    let earlier = Timestamp::from_second(1_799_999_400).unwrap();
    let laptop = agent(1, "macbook", true, earlier);
    let nas = agent(2, "nas-in-the-closet-of-the-study", true, earlier);
    daemon.registry.hold(laptop.clone());
    daemon.registry.hold(nas.clone());
    // A machine the hub removed since, which no record names.
    let removed = AgentId::from_uuid(Uuid::from_bytes([3; 16]));
    claims(&daemon, nas.agent_id, &[('a', false)]).await;
    claims(&daemon, removed, &[('c', false)]).await;
    claims(
        &daemon,
        laptop.agent_id,
        &[('a', false), ('b', true), ('c', false)],
    )
    .await;
    let response = daemon
        .send(build(
            Method::GET,
            api::HUB_DASHBOARD_PATH,
            LOOPBACK,
            &[],
            "",
        ))
        .await;
    assert_eq!(response.status(), StatusCode::OK);
    let shown = json(response).await;
    let until = now()
        .checked_add(domain::maintenance::LEASE_LIFE)
        .and_then(|end| end.checked_add(domain::maintenance::LEASE_GRACE))
        .unwrap();
    assert_eq!(
        shown["machines"][0]["refused-claims"],
        serde_json::json!([
            {
                "repository": "aaaaaaaa",
                "reason": "held",
                "holder": "nas-in-the-closet-of-the-study",
            },
            { "repository": "bbbbbbbb", "reason": "shared" },
            { "repository": "cccccccc", "reason": "held", "until": until.to_string() },
        ])
    );
    assert_eq!(
        shown["machines"][1]["hostname"],
        "nas-in-the-closet-of-the-study"
    );
    assert!(
        shown["machines"][1].get("refused-claims").is_none(),
        "{shown}"
    );
}

/// The dashboard's route tells each machine's version as it wrote it, and
/// whether it is older or newer than the hub's own (`0.5.0-hub` here): no
/// note for the hub's release, whatever its build, nor for a version that
/// doesn't read as SemVer, and no version before the machine gave one
/// (#1707).
#[tokio::test]
async fn the_page_shows_each_machines_version_and_how_it_stands_against_the_hubs() {
    let daemon = Daemon::hub(false);
    let earlier = Timestamp::from_second(1_799_999_400).unwrap();
    let versions = [
        Some("0.4.9"),
        Some("0.5.0-hub+3f937cf"),
        Some("0.6.0"),
        Some("nightly"),
        None,
    ];
    for (n, version) in (1..).zip(versions) {
        daemon.registry.hold(AgentRecord {
            version: version.map(|text| MachineVersion::parse(text).unwrap()),
            ..agent(n, &format!("laptop-{n}"), true, earlier)
        });
    }
    let response = daemon
        .send(build(
            Method::GET,
            api::HUB_DASHBOARD_PATH,
            LOOPBACK,
            &[],
            "",
        ))
        .await;
    assert_eq!(response.status(), StatusCode::OK);
    let shown: api::HubMachinesDto = serde_json::from_value(json(response).await).unwrap();
    let told = |version: &str, against_hub| {
        Some(api::MachineVersionDto {
            version: version.to_owned(),
            against_hub,
        })
    };
    assert_eq!(
        shown
            .machines
            .into_iter()
            .map(|machine| machine.version)
            .collect::<Vec<_>>(),
        [
            told("0.4.9", Some(api::AgainstHubDto::Older)),
            told("0.5.0-hub+3f937cf", None),
            told("0.6.0", Some(api::AgainstHubDto::Newer)),
            told("nightly", None),
            None,
        ]
    );
}

/// A machine's plans as the dashboard reads them: each with its last run,
/// when its last successful backup ended, which the card falls back to
/// while a later run waits or runs (#1693), and its next run.
#[test]
fn a_plan_reads_with_its_last_run_its_last_success_and_its_next_run() {
    let seconds = EpochSeconds::from_seconds;
    let plan = |name: &str| domain::PlanId::parse(name).unwrap();
    let report = PlansReport::from_parts(
        vec![
            ReportedPlan {
                plan: plan("home"),
                last: Some(LastRun {
                    at: seconds(1_800_000_000),
                    outcome: LastRunOutcome::Running,
                }),
                last_success: Some(seconds(1_799_990_000)),
                next_run: Some(seconds(1_800_003_600)),
                overdue: None,
            },
            ReportedPlan {
                plan: plan("photos"),
                last: None,
                last_success: None,
                next_run: None,
                overdue: None,
            },
        ],
        2,
    )
    .unwrap();
    let time = |second| Timestamp::from_second(second).unwrap().to_string();
    assert_eq!(
        plans_dto(&report),
        api::MachinePlansDto {
            plans: vec![
                api::MachinePlanDto {
                    plan: "home".to_owned(),
                    last_run: Some(api::MachinePlanRunDto {
                        at: time(1_800_000_000),
                        status: "running".to_owned(),
                    }),
                    last_success: Some(time(1_799_990_000)),
                    next_run: Some(time(1_800_003_600)),
                },
                api::MachinePlanDto {
                    plan: "photos".to_owned(),
                    last_run: None,
                    last_success: None,
                    next_run: None,
                },
            ],
            left_out: 2,
            skipped_in_a_row: Vec::new(),
        }
    );
}

/// A machine's repositories whose scheduled runs were skipped in a row
/// read with its plans, in its order: each alias, its kind and the reason
/// the newest was skipped, and when (decision 184, point 6).
#[test]
fn a_machines_runs_skipped_in_a_row_read_with_its_plans() {
    use domain::execution::skipped::SkipReason;
    use domain::fleet::ReportedSkips;
    use domain::planning::ScheduledMaintenance;

    let skips = |alias: &str, kind, reason, second| ReportedSkips {
        repository: domain::RepositoryAlias::parse(alias).unwrap(),
        kind,
        reason,
        skipped_at: EpochSeconds::from_seconds(second),
    };
    let report = PlansReport::of(Vec::new()).with_skipped(vec![
        skips(
            "nas",
            ScheduledMaintenance::Check,
            SkipReason::OnBattery,
            1_800_000_000,
        ),
        skips(
            "nas",
            ScheduledMaintenance::Prune,
            SkipReason::HeldByBackups,
            1_800_000_060,
        ),
        skips(
            "usb",
            ScheduledMaintenance::Prune,
            SkipReason::RunGoing,
            1_800_000_120,
        ),
    ]);
    let time = |second| Timestamp::from_second(second).unwrap().to_string();
    let told = |alias: &str, kind, reason, second| api::MachineSkippedInARowDto {
        repository: alias.to_owned(),
        kind,
        reason,
        skipped_at: time(second),
    };
    assert_eq!(
        plans_dto(&report).skipped_in_a_row,
        [
            told(
                "nas",
                api::ScheduledMaintenanceDto::Check,
                api::SkipReasonDto::OnBattery,
                1_800_000_000
            ),
            told(
                "nas",
                api::ScheduledMaintenanceDto::Prune,
                api::SkipReasonDto::HeldByBackups,
                1_800_000_060
            ),
            told(
                "usb",
                api::ScheduledMaintenanceDto::Prune,
                api::SkipReasonDto::RunGoing,
                1_800_000_120
            ),
        ]
    );
}

/// The page lists each machine waiting after a recovery beside the
/// registered ones, waiting since it was taken in, marked as recovered and
/// flagged when it shares its name with another machine, waiting or
/// registered, or its machine ID with another waiting machine.
#[tokio::test]
async fn the_page_lists_the_machines_waiting_after_a_recovery_flagged() {
    let daemon = Daemon::hub(false);
    let earlier = Timestamp::from_second(1_799_999_400).unwrap();
    let nas = agent(1, "nas", true, earlier);
    daemon.registry.hold(nas.clone());
    let laptop = agent(2, "laptop", false, earlier);
    let stranger = agent(3, "Laptop", false, earlier);
    let twin = AgentRecord {
        agent_id: laptop.agent_id,
        ..agent(4, "elsewhere", false, earlier)
    };
    let named_as_nas = agent(5, "NAS", false, earlier);
    for record in [&laptop, &stranger, &twin, &named_as_nas] {
        let taken = daemon
            .registry
            .take_intake(
                &domain::fleet::IntakeRequest {
                    agent_id: record.agent_id,
                    key: record.key,
                    hostname: record.hostname.clone(),
                    kind: domain::fleet::BindingKind::TlsExporter,
                    from: domain::fleet::IntakeFrom::Proxied,
                    counter: 1,
                    machine: None,
                },
                earlier,
            )
            .await
            .unwrap();
        assert!(taken.decided.is_ok(), "{taken:?}");
    }
    let response = daemon
        .send(build(
            Method::GET,
            api::HUB_MACHINES_PATH,
            LOOPBACK,
            &[],
            "",
        ))
        .await;
    assert_eq!(response.status(), StatusCode::OK);
    let listed: api::HubAgentsDto = serde_json::from_value(json(response).await).unwrap();
    let rows: Vec<(String, String, bool, bool, bool)> = listed
        .machines
        .iter()
        .map(|row| {
            (
                row.hostname.clone(),
                row.key.clone(),
                row.recovered,
                row.shares_name,
                row.shares_id,
            )
        })
        .collect();
    let row = |record: &AgentRecord, recovered, name, id| {
        (
            record.hostname.as_str().to_owned(),
            record.key.to_hex(),
            recovered,
            name,
            id,
        )
    };
    assert_eq!(
        rows,
        [
            row(&nas, false, false, false),
            row(&laptop, true, true, true),
            row(&stranger, true, true, false),
            row(&twin, true, false, true),
            row(&named_as_nas, true, true, false),
        ]
    );
    let waiting = listed.machines.get(1).expect("the laptop's row");
    assert_eq!(waiting.status, api::AgentStatusDto::Pending);
    assert_eq!(waiting.machine_id, laptop.agent_id.as_uuid().to_string());
    assert_eq!(waiting.since, earlier.to_string());
    assert_eq!(waiting.seconds_ago, 600);
}

/// The hub's view of a machine shows the conditions its plans relay, each
/// as the machine's own status says it, and counts those it left out
/// (decision 231; #2235): the dashboard counts the machine as needing
/// attention while any is counted, named or not (I11).
#[tokio::test]
async fn the_page_shows_the_repository_conditions_a_machines_plans_relay() {
    use domain::fleet::{RepositoryAttention, RepositoryCondition};

    let daemon = Daemon::hub(false);
    let earlier = Timestamp::from_second(1_799_999_400).unwrap();
    let approved = agent(1, "macbook", true, earlier);
    daemon.registry.hold(approved.clone());
    let id = "c".repeat(64);
    let plans = PlansReport::of(Vec::new())
        .with_conditions_parts(
            vec![
                RepositoryAttention {
                    repository: domain::RepositoryAlias::parse("nas").unwrap(),
                    id: Some(domain::RepositoryId::parse(&id).unwrap()),
                    condition: RepositoryCondition::PacksMissing,
                    clears_here: true,
                },
                RepositoryAttention {
                    repository: domain::RepositoryAlias::parse("usb").unwrap(),
                    id: None,
                    condition: RepositoryCondition::IndexIncomplete,
                    clears_here: false,
                },
            ],
            5,
        )
        .unwrap();
    daemon
        .inbox
        .keep_plans(approved.agent_id, &plans)
        .await
        .unwrap();
    let response = daemon
        .send(build(
            Method::GET,
            api::HUB_DASHBOARD_PATH,
            LOOPBACK,
            &[],
            "",
        ))
        .await;
    assert_eq!(response.status(), StatusCode::OK);
    let shown: api::HubMachinesDto = serde_json::from_value(json(response).await).unwrap();
    let machine = shown.machines.first().unwrap();
    assert_eq!(
        machine.repository_attention,
        [
            api::RepositoryAttentionDto {
                repository: "nas".to_owned(),
                repository_id: Some(id),
                condition: api::RepositoryConditionDto::PacksMissing,
                clears_here: true,
                restic_locks_unseen: false,
            },
            api::RepositoryAttentionDto {
                repository: "usb".to_owned(),
                repository_id: None,
                condition: api::RepositoryConditionDto::IndexIncomplete,
                clears_here: false,
                restic_locks_unseen: false,
            },
        ]
    );
    assert_eq!(machine.repository_attention_left_out, 3);
}
