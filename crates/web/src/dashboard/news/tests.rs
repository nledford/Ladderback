use api::{AttentionDto, CoverageDto, MachinePlanDto, MachinePlanRunDto, MachinePlansDto, MsgArg};
use l10n::msg;

use super::*;

const EARLIER: &str = "2026-11-21T07:00:00Z";
const AT: &str = "2026-11-21T08:00:00Z";

/// A machine as the hub lists it: online or not, covered, its plans not
/// reported.
fn machine(hostname: &str, online: bool) -> HubMachineDto {
    HubMachineDto {
        machine_id: format!("agent-{hostname}"),
        hostname: hostname.to_owned(),
        last_seen: AT.to_owned(),
        online,
        zone: None,
        version: None,
        reports_dropped: 0,
        operations: Vec::new(),
        plans: None,
        progress: None,
        accepts: Vec::new(),
        coverage: Some(CoverageDto {
            attention: None,
            last_good_backup: None,
            review_at: None,
        }),
        repository_attention: Vec::new(),
        repository_attention_left_out: 0,
        refused_claims: Vec::new(),
        refused_connection: None,
    }
}

/// `machine` needing `attention` by the hub's verdict.
fn needing(mut machine: HubMachineDto, attention: AttentionDto) -> HubMachineDto {
    if let Some(coverage) = machine.coverage.as_mut() {
        coverage.attention = Some(attention);
    }
    machine
}

/// `machine` with its plans, each by its ID and its last run's time and
/// status, none before it ran.
fn with_plans(mut machine: HubMachineDto, plans: &[(&str, Option<(&str, &str)>)]) -> HubMachineDto {
    machine.plans = Some(MachinePlansDto {
        plans: plans
            .iter()
            .map(|(plan, run)| MachinePlanDto {
                plan: (*plan).to_owned(),
                last_run: run.map(|(at, status)| MachinePlanRunDto {
                    at: at.to_owned(),
                    status: status.to_owned(),
                }),
                last_success: None,
                next_run: None,
            })
            .collect(),
        left_out: 0,
        skipped_in_a_row: Vec::new(),
    });
    machine
}

fn text(value: &str) -> MsgArg {
    MsgArg::Text(value.to_owned())
}

fn words(id: l10n::MessageId, args: Vec<(&'static str, MsgArg)>) -> Words {
    Words { id, args }
}

/// What `news` tells of `machines` read now, unpaused, once the reads have
/// settled, times written as they came.
fn tell(news: &mut News, machines: &[HubMachineDto]) -> Option<Told> {
    let due = news.heard(machines, None, false, 0)?;
    told(&news.flush(due, false), false, str::to_owned)
}

/// A news that has taken in `machines` as the page's first read.
fn first(machines: &[HubMachineDto]) -> News {
    let mut news = News::default();
    assert_eq!(news.heard(machines, None, false, 0), None);
    news
}

/// The page's first read is never told, however much it shows: a machine
/// that needs attention, a plan whose backup failed, one offline.
#[test]
fn the_first_read_tells_nothing() {
    let failed = needing(
        with_plans(
            machine("demo-laptop", false),
            &[("documents", Some((AT, "failed")))],
        ),
        AttentionDto::Failed {
            plan: "documents".to_owned(),
        },
    );
    let mut news = News::default();
    assert_eq!(
        news.heard(std::slice::from_ref(&failed), None, false, 0),
        None
    );
    // What it took in is what the next read is told against.
    assert_eq!(tell(&mut news, &[failed]), None);
}

/// A read again that changes nothing the page tells, as the minute's tick
/// or a progress report does, tells nothing.
#[test]
fn a_read_that_changes_nothing_tells_nothing() {
    let laptop = with_plans(
        machine("demo-laptop", true),
        &[("documents", Some((AT, "succeeded")))],
    );
    let mut news = first(std::slice::from_ref(&laptop));
    let mut progressing = laptop.clone();
    progressing.last_seen = "2026-11-21T09:00:00Z".to_owned();
    assert_eq!(tell(&mut news, &[progressing]), None);
    assert_eq!(tell(&mut news, &[laptop]), None);
    assert_eq!(told(&[], false, str::to_owned), None);
}

/// A machine that starts needing attention is told once, politely, by its
/// name and why, the hub's own card among the machines as any other.
#[test]
fn a_machine_that_starts_needing_attention_is_told_once_with_why() {
    let hub = with_plans(
        machine("demo-hub", true),
        &[("documents", Some((EARLIER, "succeeded")))],
    );
    let mut news = first(std::slice::from_ref(&hub));
    let overdue = needing(
        hub,
        AttentionDto::Overdue {
            plan: "documents".to_owned(),
            last_success: EARLIER.to_owned(),
            scheduled: true,
        },
    );
    assert_eq!(
        tell(&mut news, std::slice::from_ref(&overdue)),
        Some(Told {
            politeness: Politeness::Polite,
            sentences: vec![
                words(
                    msg::UI_DASHBOARD_NEWS_ATTENTION,
                    vec![("hostname", text("demo-hub"))]
                ),
                words(
                    msg::UI_DASHBOARD_ATTENTION_OVERDUE,
                    vec![
                        ("hostname", text("demo-hub")),
                        ("plan", text("documents")),
                        ("when", text(EARLIER)),
                    ],
                ),
            ],
        })
    );
    // Once told, it stays untold while it needs attention, for another
    // reason too.
    assert_eq!(tell(&mut news, std::slice::from_ref(&overdue)), None);
    let other = needing(overdue, AttentionDto::NoPlans);
    assert_eq!(tell(&mut news, &[other]), None);
}

/// A plan's backup that fails is told assertively, once, by the failure
/// alone: the attention its failure raises is the same news. A run told at
/// the time it started is told when it ends.
#[test]
fn a_failed_backup_is_told_assertively_once() {
    let before = with_plans(
        machine("demo-laptop", true),
        &[("documents", Some((AT, "running")))],
    );
    let mut news = first(&[before]);
    let failed = needing(
        with_plans(
            machine("demo-laptop", true),
            &[("documents", Some((AT, "failed")))],
        ),
        AttentionDto::Failed {
            plan: "documents".to_owned(),
        },
    );
    let said = Told {
        politeness: Politeness::Assertive,
        sentences: vec![words(
            msg::UI_DASHBOARD_NEWS_BACKUP_FAILED,
            vec![
                ("hostname", text("demo-laptop")),
                ("plan", text("documents")),
            ],
        )],
    };
    assert_eq!(tell(&mut news, std::slice::from_ref(&failed)), Some(said));
    assert_eq!(tell(&mut news, &[failed]), None);
}

/// A machine that needs attention because another plan failed than the
/// one whose failure is told is told both.
#[test]
fn attention_for_another_plans_failure_is_told_beside_the_failure() {
    let before = with_plans(
        machine("demo-laptop", true),
        &[
            ("documents", Some((EARLIER, "succeeded"))),
            ("photos", None),
        ],
    );
    let mut news = first(&[before]);
    let now = needing(
        with_plans(
            machine("demo-laptop", true),
            &[("documents", Some((AT, "failed"))), ("photos", None)],
        ),
        AttentionDto::Failed {
            plan: "photos".to_owned(),
        },
    );
    let said = tell(&mut news, &[now]).map(|told| told.sentences);
    assert_eq!(
        said.map(|sentences| sentences
            .into_iter()
            .map(|words| words.id)
            .collect::<Vec<_>>()),
        Some(vec![
            msg::UI_DASHBOARD_NEWS_BACKUP_FAILED,
            msg::UI_DASHBOARD_NEWS_ATTENTION,
            msg::UI_DASHBOARD_ATTENTION_FAILED,
        ])
    );
}

/// A plan's backup that succeeds, warnings or not, is told politely, once
/// for each run that ended: a new run ending as the last did is told again.
#[test]
fn a_backup_that_succeeds_is_told_politely_once_for_each_run() {
    let ran = |at, status| {
        with_plans(
            machine("demo-laptop", true),
            &[("documents", Some((at, status)))],
        )
    };
    let mut news = first(&[ran(EARLIER, "succeeded")]);
    let succeeded = Some(Told {
        politeness: Politeness::Polite,
        sentences: vec![words(
            msg::UI_DASHBOARD_NEWS_BACKUP_SUCCEEDED,
            vec![
                ("hostname", text("demo-laptop")),
                ("plan", text("documents")),
            ],
        )],
    });
    assert_eq!(tell(&mut news, &[ran(AT, "succeeded")]), succeeded);
    assert_eq!(tell(&mut news, &[ran(AT, "succeeded")]), None);
    assert_eq!(
        tell(
            &mut news,
            &[ran("2026-11-21T09:00:00Z", "succeeded-with-warnings")]
        ),
        Some(Told {
            politeness: Politeness::Polite,
            sentences: vec![words(
                msg::UI_DASHBOARD_NEWS_BACKUP_WARNED,
                vec![
                    ("hostname", text("demo-laptop")),
                    ("plan", text("documents"))
                ],
            )],
        })
    );
}

/// A run that starts, waits or is canceled is no news, nor a plan new to
/// the page or a machine whose plans it hadn't read: the page didn't show
/// a run before them to tell against.
#[test]
fn only_a_run_that_ended_in_success_or_failure_after_another_is_told() {
    let ran = |status| {
        with_plans(
            machine("demo-laptop", true),
            &[("documents", Some((AT, status)))],
        )
    };
    let mut news = first(&[ran("succeeded")]);
    for status in ["queued", "running", "cancelled"] {
        assert_eq!(tell(&mut news, &[ran(status)]), None, "{status}");
    }
    let unreported = machine("demo-desktop", true);
    let mut news = first(std::slice::from_ref(&unreported));
    let reported = with_plans(unreported, &[("documents", Some((AT, "failed")))]);
    assert_eq!(tell(&mut news, std::slice::from_ref(&reported)), None);
    let added = with_plans(
        machine("demo-desktop", true),
        &[
            ("documents", Some((AT, "failed"))),
            ("photos", Some((AT, "failed"))),
        ],
    );
    assert_eq!(tell(&mut news, &[added]), None);
}

/// A plan never run before that backs up is told.
#[test]
fn a_first_backup_is_told() {
    let mut news = first(&[with_plans(
        machine("demo-laptop", true),
        &[("documents", None)],
    )]);
    let ran = with_plans(
        machine("demo-laptop", true),
        &[("documents", Some((AT, "succeeded")))],
    );
    assert_eq!(
        tell(&mut news, &[ran]).map(|told| told.politeness),
        Some(Politeness::Polite)
    );
}

/// A machine going offline, or coming online, is told politely, once.
#[test]
fn a_machine_going_offline_or_coming_online_is_told_politely_once() {
    let mut news = first(&[machine("demo-laptop", true)]);
    let offline = Some(Told {
        politeness: Politeness::Polite,
        sentences: vec![words(
            msg::UI_DASHBOARD_NEWS_OFFLINE,
            vec![("hostname", text("demo-laptop"))],
        )],
    });
    assert_eq!(tell(&mut news, &[machine("demo-laptop", false)]), offline);
    assert_eq!(tell(&mut news, &[machine("demo-laptop", false)]), None);
    assert_eq!(
        tell(&mut news, &[machine("demo-laptop", true)]),
        Some(Told {
            politeness: Politeness::Polite,
            sentences: vec![words(
                msg::UI_DASHBOARD_NEWS_ONLINE,
                vec![("hostname", text("demo-laptop"))],
            )],
        })
    );
}

/// A machine new to the page, as one approved while it is open, and one
/// gone from it are no news.
#[test]
fn a_machine_that_comes_or_goes_is_not_told() {
    let mut news = first(&[machine("demo-laptop", true)]);
    let approved = needing(machine("demo-desktop", false), AttentionDto::NotReported);
    assert_eq!(
        tell(&mut news, &[machine("demo-laptop", true), approved]),
        None
    );
    assert_eq!(tell(&mut news, &[]), None);
}

/// Several changes in one read are one announcement: how many machines
/// changed, then each change, the failures first; assertive as soon as one
/// is a failure.
#[test]
fn several_changes_are_one_announcement_the_failure_first_and_assertive() {
    let laptop = |online| machine("demo-laptop", online);
    let desktop = |status| {
        with_plans(
            machine("demo-desktop", true),
            &[("documents", Some((AT, status)))],
        )
    };
    let mut news = first(&[laptop(true), desktop("running")]);
    let failed = needing(
        desktop("failed"),
        AttentionDto::Failed {
            plan: "documents".to_owned(),
        },
    );
    assert_eq!(
        tell(&mut news, &[laptop(false), failed]),
        Some(Told {
            politeness: Politeness::Assertive,
            sentences: vec![
                words(
                    msg::UI_DASHBOARD_NEWS_MACHINES,
                    vec![("count", MsgArg::Count(2))]
                ),
                words(
                    msg::UI_DASHBOARD_NEWS_BACKUP_FAILED,
                    vec![
                        ("hostname", text("demo-desktop")),
                        ("plan", text("documents"))
                    ],
                ),
                words(
                    msg::UI_DASHBOARD_NEWS_OFFLINE,
                    vec![("hostname", text("demo-laptop"))],
                ),
            ],
        })
    );
    // Polite changes alone stay polite, counted the same way.
    let mut news = first(&[laptop(true), machine("demo-desktop", false)]);
    assert_eq!(
        tell(&mut news, &[laptop(false), machine("demo-desktop", true)])
            .map(|told| (told.politeness, told.sentences.len())),
        Some((Politeness::Polite, 3))
    );
    // Machines are counted once each, however their changes are ordered.
    let both = |online, status| {
        with_plans(
            machine("demo-laptop", online),
            &[
                ("documents", Some((AT, status))),
                ("photos", Some((AT, status))),
            ],
        )
    };
    let mut news = first(&[both(true, "running"), desktop("running")]);
    let said = tell(&mut news, &[both(false, "failed"), desktop("failed")]);
    assert_eq!(
        said.and_then(|told| told.sentences.into_iter().next()),
        Some(words(
            msg::UI_DASHBOARD_NEWS_MACHINES,
            vec![("count", MsgArg::Count(2))]
        ))
    );
}

/// Several changes of one machine are told without a count of machines.
#[test]
fn several_changes_of_one_machine_are_told_without_a_count() {
    let mut news = first(&[with_plans(
        machine("demo-laptop", true),
        &[("documents", Some((EARLIER, "running")))],
    )]);
    let now = with_plans(
        machine("demo-laptop", false),
        &[("documents", Some((AT, "succeeded")))],
    );
    assert_eq!(
        tell(&mut news, &[now]).map(|told| told
            .sentences
            .into_iter()
            .map(|words| words.id)
            .collect::<Vec<_>>()),
        Some(vec![
            msg::UI_DASHBOARD_NEWS_BACKUP_SUCCEEDED,
            msg::UI_DASHBOARD_NEWS_OFFLINE,
        ])
    );
}

/// Past three changes, the rest are counted, so a fleet that changes at
/// once is one short announcement.
#[test]
fn past_three_changes_the_rest_are_counted() {
    let fleet = |online| {
        ["a", "b", "c", "d", "e"]
            .map(|name| machine(&format!("demo-{name}"), online))
            .to_vec()
    };
    let mut news = first(&fleet(true));
    let said = tell(&mut news, &fleet(false)).map(|told| told.sentences);
    let Some(said) = said else {
        panic!("five machines going offline are told");
    };
    assert_eq!(said.len(), 5, "{said:?}");
    assert_eq!(
        said.first(),
        Some(&words(
            msg::UI_DASHBOARD_NEWS_MACHINES,
            vec![("count", MsgArg::Count(5))]
        ))
    );
    assert_eq!(
        said.get(3),
        Some(&words(
            msg::UI_DASHBOARD_NEWS_OFFLINE,
            vec![("hostname", text("demo-c"))]
        ))
    );
    assert_eq!(
        said.get(4),
        Some(&words(
            msg::UI_DASHBOARD_NEWS_MORE,
            vec![("count", MsgArg::Count(2))]
        ))
    );
    // Exactly three are each told, with no count of the rest.
    let mut news = first(&fleet(true).into_iter().take(3).collect::<Vec<_>>());
    let three = fleet(false).into_iter().take(3).collect::<Vec<_>>();
    assert_eq!(
        tell(&mut news, &three).map(|told| told.sentences.len()),
        Some(4)
    );
}

/// While the page is paused nothing is told; the resume tells at once
/// what changed since the pause, and nothing that changed and changed back
/// meanwhile.
#[test]
fn a_pause_tells_nothing_and_the_resume_tells_what_changed_since() {
    let laptop = |online| machine("demo-laptop", online);
    let desktop = |status| {
        with_plans(
            machine("demo-desktop", true),
            &[("documents", Some((AT, status)))],
        )
    };
    let mut news = first(&[laptop(true), desktop("running")]);
    assert_eq!(
        news.heard(&[laptop(false), desktop("running")], None, true, 0),
        None
    );
    assert_eq!(
        news.heard(&[laptop(true), desktop("failed")], None, true, 0),
        None
    );
    assert_eq!(
        told(
            &news.resume(&[laptop(true), desktop("failed")], None, 0),
            true,
            str::to_owned
        ),
        Some(Told {
            politeness: Politeness::Assertive,
            sentences: vec![words(
                msg::UI_DASHBOARD_NEWS_BACKUP_FAILED,
                vec![
                    ("hostname", text("demo-desktop")),
                    ("plan", text("documents"))
                ],
            )],
        })
    );
    assert_eq!(tell(&mut news, &[laptop(true), desktop("failed")]), None);
}

/// The machines of a fleet that changes over several reads, each read
/// changing fewer than the announcement names, as a fleet reconnecting one
/// by one after the hub restarts, `offline` of them offline.
fn fleet(offline: usize) -> Vec<HubMachineDto> {
    ["a", "b", "c", "d", "e"]
        .iter()
        .enumerate()
        .map(|(at, name)| machine(&format!("demo-{name}"), at >= offline))
        .collect()
}

/// What `news` tells of `changes`, unpaused, times written as they came.
fn said(changes: &[Change]) -> Option<Vec<Words>> {
    told(changes, false, str::to_owned).map(|told| told.sentences)
}

/// Two reads that each change fewer than three machines but more together
/// are one announcement once the reads settle, counted past three: the
/// settle window runs from the last read that added something.
#[test]
fn reads_that_together_pass_the_cap_are_one_announcement_once_they_settle() {
    let mut news = first(&fleet(0));
    assert_eq!(news.heard(&fleet(2), None, false, 0), Some(5_000));
    assert_eq!(news.heard(&fleet(5), None, false, 2_000), Some(7_000));
    assert_eq!(news.flush(6_999, false), Vec::new());
    let Some(said) = said(&news.flush(8_000, false)) else {
        panic!("five machines going offline over two reads are told");
    };
    assert_eq!(
        said.first(),
        Some(&words(
            msg::UI_DASHBOARD_NEWS_MACHINES,
            vec![("count", MsgArg::Count(5))]
        ))
    );
    assert_eq!(
        said.last(),
        Some(&words(
            msg::UI_DASHBOARD_NEWS_MORE,
            vec![("count", MsgArg::Count(2))]
        ))
    );
    assert_eq!(said.len(), 5, "{said:?}");
    // Told once.
    assert_eq!(news.flush(9_000, false), Vec::new());
    assert_eq!(news.heard(&fleet(5), None, false, 9_000), None);
}

/// A change undone before the reads settle, as a machine going offline and
/// coming back, tells nothing; a read that adds nothing, as the same
/// machine read again, leaves the window where it was.
#[test]
fn a_change_undone_before_the_reads_settle_tells_nothing() {
    let mut news = first(&[machine("demo-laptop", true)]);
    assert_eq!(
        news.heard(&[machine("demo-laptop", false)], None, false, 0),
        Some(5_000)
    );
    assert_eq!(
        news.heard(&[machine("demo-laptop", true)], None, false, 1_000),
        Some(6_000)
    );
    assert_eq!(news.flush(6_000, false), Vec::new());
    assert_eq!(
        news.heard(&[machine("demo-laptop", true)], None, false, 7_000),
        None
    );
    // A machine that needs attention all along, read again offline.
    let needs = |online| needing(machine("demo-laptop", online), AttentionDto::NoPlans);
    let mut news = first(&[needs(true)]);
    assert_eq!(news.heard(&[needs(false)], None, false, 0), Some(5_000));
    assert_eq!(news.heard(&[needs(false)], None, false, 3_000), Some(5_000));
    assert_eq!(
        said(&news.flush(5_000, false)),
        Some(vec![words(
            msg::UI_DASHBOARD_NEWS_OFFLINE,
            vec![("hostname", text("demo-laptop"))]
        )])
    );
}

/// A steady trickle of changes, each read within the settle window of the
/// last, is told 15 seconds after the first change waiting, a backup's end
/// among them.
#[test]
fn a_steady_trickle_is_told_fifteen_seconds_after_its_first_change() {
    let backed_up = |status| {
        with_plans(
            machine("demo-d", true),
            &[("documents", Some((AT, status)))],
        )
    };
    let trickle = |offline: usize, status| {
        let mut machines = fleet(offline);
        if let Some(d) = machines.get_mut(3) {
            *d = backed_up(status);
        }
        machines
    };
    let mut news = first(&trickle(0, "running"));
    let dues = [(1, 0), (2, 4_000), (3, 8_000)]
        .map(|(offline, at)| news.heard(&trickle(offline, "running"), None, false, at));
    assert_eq!(dues, [Some(5_000), Some(9_000), Some(13_000)]);
    assert_eq!(
        news.heard(&trickle(3, "succeeded"), None, false, 12_000),
        Some(15_000)
    );
    assert_eq!(news.flush(14_999, false), Vec::new());
    let said = said(&news.flush(15_000, false));
    assert_eq!(
        said.as_ref().map(|said| (said.first(), said.last())),
        Some((
            Some(&words(
                msg::UI_DASHBOARD_NEWS_MACHINES,
                vec![("count", MsgArg::Count(4))]
            )),
            Some(&words(
                msg::UI_DASHBOARD_NEWS_MORE,
                vec![("count", MsgArg::Count(1))]
            ))
        ))
    );
}

/// What waits is told in the machines' order, whichever read heard it.
#[test]
fn what_waits_is_told_in_the_machines_order() {
    let ran = |hostname, status| {
        with_plans(
            machine(hostname, true),
            &[("documents", Some((AT, status)))],
        )
    };
    let mut news = first(&[ran("demo-a", "running"), ran("demo-b", "running")]);
    news.heard(
        &[ran("demo-a", "running"), ran("demo-b", "succeeded")],
        None,
        false,
        0,
    );
    let due = news.heard(
        &[ran("demo-a", "succeeded"), ran("demo-b", "succeeded")],
        None,
        false,
        1_000,
    );
    let hostnames = news
        .flush(due.unwrap_or(i64::MAX), false)
        .into_iter()
        .map(|change| change.hostname)
        .collect::<Vec<_>>();
    assert_eq!(hostnames, ["demo-a", "demo-b"]);
}

/// A pause while changes wait holds them, past their time, for the resume,
/// which tells them at once with what changed while it was paused.
#[test]
fn a_pause_while_changes_wait_holds_them_for_the_resume() {
    let both = |laptop, desktop| {
        vec![
            machine("demo-laptop", laptop),
            machine("demo-desktop", desktop),
        ]
    };
    let mut news = first(&both(true, true));
    assert_eq!(news.heard(&both(false, true), None, false, 0), Some(5_000));
    assert_eq!(news.heard(&both(false, false), None, true, 1_000), None);
    assert_eq!(news.flush(5_000, true), Vec::new());
    let offline = |hostname: &str| {
        words(
            msg::UI_DASHBOARD_NEWS_OFFLINE,
            vec![("hostname", text(hostname))],
        )
    };
    assert_eq!(
        told(
            &news.resume(&both(false, false), None, 20_000),
            true,
            str::to_owned
        ),
        Some(Told {
            politeness: Politeness::Polite,
            sentences: vec![offline("demo-laptop"), offline("demo-desktop")],
        })
    );
    assert_eq!(news.flush(20_000, false), Vec::new());
}

/// The resume's own sentence counts the machines that changed, so what it
/// tells after it counts none: a machine that only reported is in the
/// resume's count and no news.
#[test]
fn the_resume_tells_its_changes_without_a_count_of_machines() {
    let fleet = |a, b, seen: &str| {
        let mut c = machine("demo-c", true);
        c.last_seen = seen.to_owned();
        vec![machine("demo-a", a), machine("demo-b", b), c]
    };
    let mut news = first(&fleet(true, false, AT));
    let now = fleet(false, true, "2026-11-21T09:00:00Z");
    assert_eq!(news.heard(&now, None, true, 0), None);
    let changes = news.resume(&now, None, 0);
    assert_eq!(
        told(&changes, true, str::to_owned).map(|told| told.sentences),
        Some(vec![
            words(
                msg::UI_DASHBOARD_NEWS_OFFLINE,
                vec![("hostname", text("demo-a"))]
            ),
            words(
                msg::UI_DASHBOARD_NEWS_ONLINE,
                vec![("hostname", text("demo-b"))]
            ),
        ])
    );
    // Told as the reads settle, the same changes are counted.
    assert_eq!(
        said(&changes).and_then(|said| said.into_iter().next()),
        Some(words(
            msg::UI_DASHBOARD_NEWS_MACHINES,
            vec![("count", MsgArg::Count(2))]
        ))
    );
}

/// A plan's failure the page learns only from the machine's attention, as
/// a plan new to the page whose first run failed, is told assertively.
#[test]
fn a_failure_told_by_attention_alone_is_assertive() {
    let mut news = first(&[with_plans(
        machine("demo-laptop", true),
        &[("documents", Some((EARLIER, "succeeded")))],
    )]);
    let failed = needing(
        with_plans(
            machine("demo-laptop", true),
            &[
                ("documents", Some((EARLIER, "succeeded"))),
                ("photos", Some((AT, "failed"))),
            ],
        ),
        AttentionDto::Failed {
            plan: "photos".to_owned(),
        },
    );
    assert_eq!(
        tell(&mut news, &[failed]),
        Some(Told {
            politeness: Politeness::Assertive,
            sentences: vec![
                words(
                    msg::UI_DASHBOARD_NEWS_ATTENTION,
                    vec![("hostname", text("demo-laptop"))]
                ),
                words(
                    msg::UI_DASHBOARD_ATTENTION_FAILED,
                    vec![("hostname", text("demo-laptop")), ("plan", text("photos"))],
                ),
            ],
        })
    );
}

/// A machine's page tells of its own machine alone, and of none while the
/// hub lists no machine of its ID; a machine it then finds is new to it.
#[test]
fn a_machines_page_tells_of_its_machine_alone() {
    let both = |laptop, desktop| {
        vec![
            machine("demo-laptop", laptop),
            machine("demo-desktop", desktop),
        ]
    };
    let laptop = Some("agent-demo-laptop");
    let mut news = News::default();
    assert_eq!(news.heard(&both(true, true), laptop, false, 0), None);
    assert_eq!(news.heard(&both(true, false), laptop, false, 0), None);
    assert_eq!(
        news.heard(&both(false, false), laptop, false, 0),
        Some(5_000)
    );
    assert_eq!(
        said(&news.flush(5_000, false)),
        Some(vec![words(
            msg::UI_DASHBOARD_NEWS_OFFLINE,
            vec![("hostname", text("demo-laptop"))]
        )])
    );
    let mut news = News::default();
    let unknown = Some("agent-demo-unknown");
    assert_eq!(news.heard(&both(true, true), unknown, false, 0), None);
    assert_eq!(news.heard(&both(false, false), unknown, false, 0), None);
    assert_eq!(news.heard(&both(true, true), laptop, false, 0), None);
}

/// A reason the page can't name is told by its own sentence alone, which
/// says the machine needs attention, never twice.
#[test]
fn a_reason_the_page_cant_name_is_told_once() {
    let mut news = first(&[machine("demo-laptop", true)]);
    let unknown = needing(machine("demo-laptop", true), AttentionDto::Unknown);
    assert_eq!(
        tell(&mut news, &[unknown]).map(|told| told
            .sentences
            .into_iter()
            .map(|words| words.id)
            .collect::<Vec<_>>()),
        Some(vec![msg::UI_DASHBOARD_ATTENTION_UNKNOWN_REASON])
    );
}

/// Decision 231: a repository that starts needing attention is told
/// assertively, on its own merits, beside its machine's reason and while
/// the machine already needed attention; once told, it stays untold.
#[test]
fn a_repository_that_starts_needing_attention_is_told_assertively() {
    let hub = needing(machine("demo-hub", true), AttentionDto::NoPlans);
    let mut news = first(std::slice::from_ref(&hub));
    let mut damaged = hub;
    damaged.repository_attention = vec![api::RepositoryAttentionDto {
        repository: "nas".to_owned(),
        repository_id: None,
        condition: api::RepositoryConditionDto::IndexIncomplete,
        clears_here: false,
        restic_locks_unseen: false,
    }];
    assert_eq!(
        tell(&mut news, std::slice::from_ref(&damaged)),
        Some(Told {
            politeness: Politeness::Assertive,
            sentences: vec![
                words(
                    msg::UI_DASHBOARD_NEWS_ATTENTION,
                    vec![("hostname", text("demo-hub"))]
                ),
                words(
                    msg::UI_DASHBOARD_ATTENTION_INDEX_INCOMPLETE,
                    vec![
                        ("repository", text("nas")),
                        ("clears", text("owner")),
                        ("hostname", text("demo-hub")),
                    ],
                ),
            ],
        })
    );
    assert_eq!(tell(&mut news, &[damaged]), None);
}

/// Decision 231: a repository's condition already told isn't told again
/// when only what else the hub says of it changes: the entry recording its
/// ID, or who ends it.
#[test]
fn a_repository_condition_already_told_isnt_told_again_when_its_details_change() {
    let attention = |repository_id: Option<&str>, clears_here| api::RepositoryAttentionDto {
        repository: "nas".to_owned(),
        repository_id: repository_id.map(str::to_owned),
        condition: api::RepositoryConditionDto::IndexIncomplete,
        clears_here,
        restic_locks_unseen: false,
    };
    let with = |attention| HubMachineDto {
        repository_attention: vec![attention],
        ..machine("demo-hub", true)
    };
    let told = with(attention(None, false));
    let mut news = first(std::slice::from_ref(&told));
    let id = "a".repeat(64);
    assert_eq!(tell(&mut news, &[with(attention(Some(&id), false))]), None);
    assert_eq!(tell(&mut news, &[with(attention(Some(&id), true))]), None);
    let mut cellar = attention(None, true);
    cellar.repository = "cellar".to_owned();
    let both = HubMachineDto {
        repository_attention: vec![attention(Some(&id), true), cellar],
        ..machine("demo-hub", true)
    };
    let told = tell(&mut news, &[both]);
    assert!(
        told.as_ref().is_some_and(|told| told
            .sentences
            .iter()
            .any(|words| words.args.iter().any(|(_, arg)| *arg == text("cellar")))),
        "another repository in the same condition is told: {told:?}"
    );
}

/// Decision 231, point 2: a condition two machines start reporting on one
/// repository, by its ID, is told once, naming the machine whose check
/// ends it; a third machine reporting it later doesn't tell it again, and
/// a condition with no recorded ID is told on each machine.
#[test]
fn a_condition_several_machines_report_on_one_repository_is_told_once() {
    let id = "a".repeat(64);
    let packs = |repository: &str, id: Option<&str>, clears_here| api::RepositoryAttentionDto {
        repository: repository.to_owned(),
        repository_id: id.map(str::to_owned),
        condition: api::RepositoryConditionDto::PacksMissing,
        clears_here,
        restic_locks_unseen: false,
    };
    let with = |hostname: &str, attention: Vec<api::RepositoryAttentionDto>| HubMachineDto {
        repository_attention: attention,
        ..machine(hostname, true)
    };
    let clear = [
        with("demo-laptop", Vec::new()),
        with("demo-nas", Vec::new()),
        with("demo-desktop", Vec::new()),
    ];
    let mut news = first(&clear);
    let reported = [
        with("demo-laptop", vec![packs("nas", Some(&id), false)]),
        with("demo-nas", vec![packs("cellar", Some(&id), true)]),
        with("demo-desktop", Vec::new()),
    ];
    let told = tell(&mut news, &reported).expect("the condition is told");
    let named: Vec<_> = told
        .sentences
        .iter()
        .filter(|words| words.id == msg::UI_DASHBOARD_ATTENTION_PACKS_MISSING)
        .collect();
    assert_eq!(named.len(), 1, "{told:?}");
    assert!(
        named
            .iter()
            .all(|words| words.args.contains(&("hostname", text("demo-nas")))),
        "{told:?}"
    );
    let later = [
        reported[0].clone(),
        reported[1].clone(),
        with("demo-desktop", vec![packs("music", Some(&id), false)]),
    ];
    assert_eq!(tell(&mut news, &later), None);

    let told_index = [
        reported[0].clone(),
        reported[1].clone(),
        with(
            "demo-desktop",
            vec![api::RepositoryAttentionDto {
                condition: api::RepositoryConditionDto::IndexIncomplete,
                ..packs("music", Some(&id), false)
            }],
        ),
    ];
    assert!(
        tell(&mut news, &told_index).is_some(),
        "another condition of the same repository is told"
    );
    let other_id = "b".repeat(64);
    let another = [
        reported[0].clone(),
        reported[1].clone(),
        with("demo-desktop", vec![packs("music", Some(&other_id), false)]),
    ];
    assert!(
        tell(&mut news, &another).is_some(),
        "the same condition of another repository is told"
    );

    let mut news = first(&clear);
    let unrecorded = [
        with("demo-laptop", vec![packs("nas", None, false)]),
        with("demo-nas", vec![packs("nas", None, true)]),
        with("demo-desktop", Vec::new()),
    ];
    let told = tell(&mut news, &unrecorded).expect("the conditions are told");
    assert_eq!(
        told.sentences
            .iter()
            .filter(|words| words.id == msg::UI_DASHBOARD_ATTENTION_PACKS_MISSING)
            .count(),
        2,
        "{told:?}"
    );
}

/// #2236: a machine whose report comes to count conditions and name none is
/// told assertively, by a sentence that already says it needs attention;
/// more of them, ones left out beside a condition it names, or another
/// machine's news while they stand, don't tell them again.
#[test]
fn conditions_a_report_counts_but_doesnt_name_are_told_once() {
    let with = |named: &[&str], left_out| HubMachineDto {
        repository_attention: named
            .iter()
            .map(|repository| api::RepositoryAttentionDto {
                repository: (*repository).to_owned(),
                repository_id: None,
                condition: api::RepositoryConditionDto::PacksMissing,
                clears_here: true,
                restic_locks_unseen: false,
            })
            .collect(),
        repository_attention_left_out: left_out,
        ..machine("demo-laptop", true)
    };
    let left_out = |count| {
        Some(Told {
            politeness: Politeness::Assertive,
            sentences: vec![words(
                msg::UI_DASHBOARD_ATTENTION_CONDITIONS_LEFT_OUT,
                vec![
                    ("hostname", text("demo-laptop")),
                    ("count", MsgArg::Count(count)),
                ],
            )],
        })
    };
    let mut news = first(&[with(&[], 0)]);
    assert_eq!(tell(&mut news, &[with(&[], 2)]), left_out(2));
    assert_eq!(tell(&mut news, &[with(&[], 3)]), None);

    let desktop = |online| machine("demo-desktop", online);
    let mut news = first(&[with(&[], 0), desktop(true)]);
    assert_eq!(tell(&mut news, &[with(&[], 2), desktop(true)]), left_out(2));
    assert_eq!(
        tell(&mut news, &[with(&[], 2), desktop(false)]),
        Some(Told {
            politeness: Politeness::Polite,
            sentences: vec![words(
                msg::UI_DASHBOARD_NEWS_OFFLINE,
                vec![("hostname", text("demo-desktop"))],
            )],
        }),
        "another machine's news doesn't tell them again"
    );

    let mut news = first(&[with(&["nas"], 0)]);
    assert_eq!(tell(&mut news, &[with(&["nas"], 1)]), None);
    assert_eq!(
        tell(&mut news, &[with(&[], 1)]),
        left_out(1),
        "the condition it named ended, and one its report doesn't name stands"
    );
}
