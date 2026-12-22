//! Why a machine needs attention: on its card, in the sentence and its links.

use super::*;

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

/// `repository` of a machine needing attention for its incomplete index,
/// cleared by a check here or by its maintenance owner's.
fn index_incomplete(repository: &str, clears_here: bool) -> api::RepositoryAttentionDto {
    api::RepositoryAttentionDto {
        repository: repository.to_owned(),
        repository_id: None,
        condition: api::RepositoryConditionDto::IndexIncomplete,
        clears_here,
        restic_locks_unseen: false,
    }
}

/// Decision 231: a repository that needs attention makes its machine need
/// it, whatever the coverage verdict says, and is said beside the
/// verdict's reason, never in its place.
#[test]
fn a_repository_that_needs_attention_is_said_beside_the_verdict() {
    let mut covered = machine("demo-hub", AT);
    covered.repository_attention = vec![index_incomplete("nas", true)];
    assert_eq!(
        card_facts(&covered, AT_MS).repositories,
        covered.repository_attention
    );
    assert!(needs_attention(&covered));
    let mut failed = judged(
        covered.clone(),
        Some(api::AttentionDto::Failed {
            plan: "photos".to_owned(),
        }),
    );
    failed.machine_id = "agent-other".to_owned();
    let facts = card_facts(&failed, AT_MS);
    assert_eq!(
        facts.attention,
        Some(Attention::Failed {
            plan: "photos".to_owned()
        })
    );
    assert_eq!(facts.repositories.len(), 1);
    assert_eq!(
        attention_count(&[covered, failed, machine("demo-desktop", AT)]),
        2
    );
}

/// Decision 231: the sentence says who ends the condition, a check here or
/// the maintenance owner's, on the card and in the link; a condition this
/// page can't name is still said.
#[test]
fn a_repositorys_condition_reads_who_ends_it() {
    let text = |value: &str| MsgArg::Text(value.to_owned());
    assert_eq!(
        repository_words(&index_incomplete("nas", true), None),
        Words {
            id: msg::UI_MACHINE_CARD_INDEX_INCOMPLETE,
            args: vec![("repository", text("nas")), ("clears", text("here"))],
        }
    );
    assert_eq!(
        repository_words(&index_incomplete("nas", false), Some("demo-laptop")),
        Words {
            id: msg::UI_DASHBOARD_ATTENTION_INDEX_INCOMPLETE,
            args: vec![
                ("repository", text("nas")),
                ("clears", text("owner")),
                ("hostname", text("demo-laptop")),
            ],
        }
    );
    let packs = |clears_here| api::RepositoryAttentionDto {
        condition: api::RepositoryConditionDto::PacksMissing,
        ..index_incomplete("nas", clears_here)
    };
    assert_eq!(
        repository_words(&packs(true), None),
        Words {
            id: msg::UI_MACHINE_CARD_PACKS_MISSING,
            args: vec![("repository", text("nas")), ("clears", text("here"))],
        }
    );
    assert_eq!(
        repository_words(&packs(false), Some("demo-laptop")),
        Words {
            id: msg::UI_DASHBOARD_ATTENTION_PACKS_MISSING,
            args: vec![
                ("repository", text("nas")),
                ("clears", text("owner")),
                ("hostname", text("demo-laptop")),
            ],
        }
    );
    let unknown = api::RepositoryAttentionDto {
        condition: api::RepositoryConditionDto::Unknown,
        ..index_incomplete("nas", true)
    };
    assert_eq!(
        repository_words(&unknown, None).id,
        msg::UI_MACHINE_CARD_UNKNOWN_CONDITION
    );
    assert_eq!(
        repository_words(&unknown, Some("demo-laptop")).id,
        msg::UI_DASHBOARD_ATTENTION_UNKNOWN_CONDITION
    );
}

/// #2446: restic writing to a repository is said in words of its own, which
/// also tell when restic's locks can't be read, and never of a check.
#[test]
fn restic_writing_says_whether_its_locks_went_unseen_and_names_no_check() {
    let writing = |restic_locks_unseen| api::RepositoryAttentionDto {
        condition: api::RepositoryConditionDto::ResticWriting,
        restic_locks_unseen,
        ..index_incomplete("nas", true)
    };
    let text = |value: &str| MsgArg::Text(value.to_owned());
    assert_eq!(
        repository_words(&writing(false), None),
        Words {
            id: msg::UI_MACHINE_CARD_RESTIC_WRITING,
            args: vec![("repository", text("nas")), ("locks", text("seen"))],
        }
    );
    assert_eq!(
        repository_words(&writing(true), Some("demo-laptop")),
        Words {
            id: msg::UI_DASHBOARD_ATTENTION_RESTIC_WRITING,
            args: vec![
                ("repository", text("nas")),
                ("locks", text("unseen")),
                ("hostname", text("demo-laptop")),
            ],
        }
    );
}

/// `condition` of the repository `repository`, recorded as `id` or not,
/// ended by a check on its machine or not.
fn relayed(
    repository: &str,
    id: Option<&str>,
    condition: api::RepositoryConditionDto,
    clears_here: bool,
) -> api::RepositoryAttentionDto {
    api::RepositoryAttentionDto {
        repository: repository.to_owned(),
        repository_id: id.map(str::to_owned),
        condition,
        clears_here,
        restic_locks_unseen: false,
    }
}

/// #2235: a machine whose plans count conditions they don't name needs
/// attention all the same: a capped report never clears one left out
/// (I11).
#[test]
fn conditions_left_out_of_a_machines_report_make_it_need_attention() {
    let mut capped = machine("demo-laptop", AT);
    capped.repository_attention_left_out = 2;
    assert!(needs_attention(&capped));
    assert_eq!(attention_count(&[capped, machine("demo-desktop", AT)]), 1);
}

/// Decision 231, point 2: a condition two machines report on one
/// repository, by its ID, is named once, where a check ends it, while each
/// machine still needs attention for it.
#[test]
fn a_condition_several_machines_report_on_one_repository_is_named_once() {
    use api::RepositoryConditionDto::{IndexIncomplete, PacksMissing};
    let id = "a".repeat(64);
    let backs_up = [relayed("nas", Some(&id), PacksMissing, false)];
    let maintains = [relayed("cellar", Some(&id), PacksMissing, true)];
    let other = [relayed("usb", Some(&"b".repeat(64)), PacksMissing, false)];
    assert_eq!(
        once_per_repository(&[&backs_up, &maintains, &other]),
        [Vec::new(), maintains.to_vec(), other.to_vec()]
    );
    let first = [relayed("nas", Some(&id), PacksMissing, false)];
    let second = [relayed("nas", Some(&id), PacksMissing, false)];
    assert_eq!(
        once_per_repository(&[&first, &second]),
        [first.to_vec(), Vec::new()],
        "with no machine that ends it, on the first that reports it"
    );
    let index = [relayed("nas", Some(&id), IndexIncomplete, false)];
    assert_eq!(
        once_per_repository(&[&first, &index]),
        [first.to_vec(), index.to_vec()],
        "another condition of the same repository is named too"
    );
    let two_aliases = [
        relayed("nas", Some(&id), PacksMissing, false),
        relayed("cellar", Some(&id), PacksMissing, false),
    ];
    assert_eq!(
        once_per_repository(&[&two_aliases]),
        [two_aliases.get(..1).unwrap().to_vec()],
        "two aliases of one repository on one machine are named once"
    );
    let ends_it_later = [
        relayed("nas", Some(&id), PacksMissing, false),
        relayed("cellar", Some(&id), PacksMissing, true),
    ];
    assert_eq!(
        once_per_repository(&[&first, &ends_it_later]),
        [Vec::new(), ends_it_later.get(..1).unwrap().to_vec()],
        "a machine one of whose aliases ends it is the one that names it"
    );
    let mut both = machine("demo-laptop", AT);
    both.repository_attention = backs_up.to_vec();
    let mut owner = machine("demo-nas", AT);
    owner.repository_attention = maintains.to_vec();
    assert_eq!(attention_count(&[both, owner]), 2);
}

/// Decision 231, point 2: a condition whose entry records no ID is named
/// on each machine that reports it, as nothing says the two aliases name
/// one repository.
#[test]
fn a_condition_with_no_recorded_id_is_named_on_each_machine() {
    let one = [relayed(
        "nas",
        None,
        api::RepositoryConditionDto::PacksMissing,
        false,
    )];
    let two = [relayed(
        "nas",
        None,
        api::RepositoryConditionDto::PacksMissing,
        true,
    )];
    assert_eq!(
        once_per_repository(&[&one, &two]),
        [one.to_vec(), two.to_vec()]
    );
    assert_eq!(once_per_repository(&[&one]), [one.to_vec()]);
    assert_eq!(once_per_repository(&[]), Vec::<Vec<_>>::new());
}

/// #2236: a card says how many conditions its machine's report counts but
/// doesn't name, as more than those it names, or in words of their own
/// where it names none; it says nothing when none is left out.
#[test]
fn a_card_says_how_many_conditions_its_machines_report_left_out() {
    let said = |named: usize, left_out| {
        let mut machine = machine("demo-laptop", AT);
        machine.repository_attention = vec![index_incomplete("nas", true); named];
        machine.repository_attention_left_out = left_out;
        left_out_words(&card_facts(&machine, AT_MS))
    };
    let words = |id, count| {
        Some(Words {
            id,
            args: vec![("count", MsgArg::Count(count))],
        })
    };
    assert_eq!(said(0, 0), None);
    assert_eq!(said(4, 0), None);
    assert_eq!(said(4, 1), words(msg::UI_MACHINE_CARD_CONDITIONS_MORE, 1));
    assert_eq!(said(1, 3), words(msg::UI_MACHINE_CARD_CONDITIONS_MORE, 3));
    assert_eq!(
        said(0, 2),
        words(msg::UI_MACHINE_CARD_CONDITIONS_LEFT_OUT, 2)
    );
}

/// #2236: a machine that counts for conditions the sentence names none of,
/// left out of its report or named on another machine, is still linked, in
/// words that match its card.
#[test]
fn a_machine_none_of_whose_conditions_the_sentence_names_is_still_linked() {
    let id = "a".repeat(64);
    let packs = api::RepositoryConditionDto::PacksMissing;
    let own = vec![relayed("nas", Some(&id), packs, false)];
    let mut merged = machine("demo-laptop", AT);
    merged.repository_attention.clone_from(&own);
    let maintains = [relayed("cellar", Some(&id), packs, true)];
    let named = once_per_repository(&[&own, &maintains]);
    assert_eq!(unnamed(&merged, &named[0]), Some(Unnamed::OnCard(1)));
    merged.repository_attention_left_out = 2;
    assert_eq!(
        unnamed(&merged, &named[0]),
        Some(Unnamed::LeftOut(2)),
        "its card says one of its three conditions, and only counts two"
    );
    assert_eq!(
        unnamed(&merged, &own),
        None,
        "the sentence names one of its conditions"
    );
    let mut left_out = machine("demo-laptop", AT);
    assert_eq!(unnamed(&left_out, &[]), None, "it has no condition");
    left_out.repository_attention_left_out = 2;
    assert_eq!(unnamed(&left_out, &[]), Some(Unnamed::LeftOut(2)));

    let args = |count| {
        vec![
            ("hostname", MsgArg::Text("demo-laptop".to_owned())),
            ("count", MsgArg::Count(count)),
        ]
    };
    assert_eq!(
        unnamed_link("demo-laptop", Unnamed::LeftOut(2)),
        Words {
            id: msg::UI_DASHBOARD_ATTENTION_CONDITIONS_LEFT_OUT,
            args: args(2),
        }
    );
    assert_eq!(
        unnamed_link("demo-laptop", Unnamed::OnCard(1)),
        Words {
            id: msg::UI_DASHBOARD_ATTENTION_CONDITIONS_ON_CARD,
            args: args(1),
        }
    );
}
