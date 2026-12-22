use api::{MachineHeardDto, PairedHubDto, TokenCertificateDto};
use l10n::msg;

use super::*;

fn hub() -> PairedHubDto {
    PairedHubDto {
        address: "https://hub.example:9443".to_owned(),
        fingerprint: "AAAA-BBBB-CCCC-DDDD-EEEE".to_owned(),
        certificate: None,
    }
}

fn heard(approved: bool, held_as: Option<&str>) -> Option<MachineHeardDto> {
    Some(MachineHeardDto {
        approved,
        fingerprint: "FFFF-GGGG-HHHH-JJJJ-KKKK".to_owned(),
        held_as: held_as.map(str::to_owned),
    })
}

/// The review says, of this machine, what pauses, whether it takes the
/// hub's commands and what its report leaves out, each list with none, all
/// or the first of it; or that it can't tell (#2219).
#[test]
fn a_review_says_what_pairing_changes_on_this_machine_or_that_it_cant_tell() {
    let said = |id, args: &[(&'static str, MsgArg)]| Words {
        id,
        args: args.to_vec(),
    };
    let names = |names: &str| ("names", MsgArg::Text(names.to_owned()));
    let mut summary = PairingSummaryDto {
        pausing: vec!["photos".to_owned(), "docs".to_owned()],
        pausing_more: 0,
        hub_commands: true,
        left_out: vec!["spare".to_owned()],
        left_out_more: 0,
        consent: false,
    };
    assert_eq!(
        summary_said(Some(&summary)),
        [
            said(
                msg::UI_PAIR_WITH_HUB_SUMMARY_PAUSES,
                &[names("photos, docs")]
            ),
            said(msg::UI_PAIR_WITH_HUB_SUMMARY_COMMANDS_ON, &[]),
            said(msg::UI_PAIR_WITH_HUB_SUMMARY_LEFT_OUT, &[names("spare")]),
        ]
    );
    summary.pausing_more = 2;
    summary.hub_commands = false;
    summary.left_out_more = 3;
    assert_eq!(
        summary_said(Some(&summary)),
        [
            said(
                msg::UI_PAIR_WITH_HUB_SUMMARY_PAUSES_MORE,
                &[names("photos, docs"), ("more", MsgArg::Count(2))]
            ),
            said(msg::UI_PAIR_WITH_HUB_SUMMARY_COMMANDS_OFF, &[]),
            said(
                msg::UI_PAIR_WITH_HUB_SUMMARY_LEFT_OUT_MORE,
                &[names("spare"), ("more", MsgArg::Count(3))]
            ),
        ]
    );
    let nothing = PairingSummaryDto {
        pausing: vec![],
        pausing_more: 0,
        hub_commands: false,
        left_out: vec![],
        left_out_more: 0,
        consent: false,
    };
    assert_eq!(
        summary_said(Some(&nothing)),
        [
            said(msg::UI_PAIR_WITH_HUB_SUMMARY_PAUSES_NONE, &[]),
            said(msg::UI_PAIR_WITH_HUB_SUMMARY_COMMANDS_OFF, &[]),
            said(msg::UI_PAIR_WITH_HUB_SUMMARY_LEFT_OUT_NONE, &[]),
        ]
    );
    assert_eq!(
        summary_said(None),
        [said(msg::UI_PAIR_WITH_HUB_SUMMARY_UNKNOWN, &[])]
    );
}

/// Pair is offered only once the review says what pairing changes (#2219).
#[test]
fn a_review_that_cant_tell_what_pairing_changes_holds_pair() {
    assert_eq!(held_said(None), Some(msg::UI_PAIR_WITH_HUB_HELD));
    let nothing = PairingSummaryDto {
        pausing: vec![],
        pausing_more: 0,
        hub_commands: false,
        left_out: vec![],
        left_out_more: 0,
        consent: false,
    };
    assert_eq!(held_said(Some(&nothing)), None);
}

/// Confirming the review sends the answer it showed, and none when it
/// couldn't tell (decision 260).
#[test]
fn a_review_consents_to_the_hubs_commands_only_as_it_said() {
    let shown = |hub_commands| PairingSummaryDto {
        pausing: vec![],
        pausing_more: 0,
        hub_commands,
        left_out: vec![],
        left_out_more: 0,
        consent: false,
    };
    assert!(consent_shown(Some(&shown(true))));
    assert!(!consent_shown(Some(&shown(false))));
    assert!(!consent_shown(None));
}

/// What the tab said of its last pairing holds until the machine is read as
/// paired with no hub: a read that hasn't come says nothing of it.
#[test]
fn a_machine_left_its_hub_only_once_it_is_read_as_paired_with_none() {
    let read = |hub| MachinePairingDto {
        hub,
        heard: None,
        fork: None,
        refused: None,
    };
    assert!(left_its_hub(Some(&read(None))));
    assert!(!left_its_hub(Some(&read(Some(hub())))));
    assert!(!left_its_hub(None));
}

/// A consent the machine had no room to keep is said once it paired
/// (decision 260).
#[test]
fn a_consent_that_wasnt_kept_is_said() {
    let done = |consent_not_kept| MachinePairedDto {
        approved: false,
        fingerprint: "FFFF-GGGG-HHHH-JJJJ-KKKK".to_owned(),
        held_as: None,
        hub: hub(),
        consent_not_kept,
    };
    assert_eq!(
        consent_not_kept_said(&done(true)),
        Some(msg::UI_PAIR_WITH_HUB_CONSENT_NOT_KEPT)
    );
    assert_eq!(consent_not_kept_said(&done(false)), None);
}

#[test]
fn a_machine_that_hasnt_paired_is_said_nothing_of() {
    let pairing = MachinePairingDto {
        hub: None,
        heard: None,
        fork: None,
        refused: None,
    };
    assert_eq!(pairing_said(&pairing), None);
}

#[test]
fn a_pairing_says_what_the_hub_said_of_the_machine() {
    for (approved, held_as, said) in [
        (false, None, msg::UI_PAIR_WITH_HUB_WAITING),
        (true, None, msg::UI_PAIR_WITH_HUB_APPROVED),
        (
            false,
            Some("old-laptop"),
            msg::UI_PAIR_WITH_HUB_WAITING_HELD,
        ),
        (
            true,
            Some("old-laptop"),
            msg::UI_PAIR_WITH_HUB_APPROVED_HELD,
        ),
    ] {
        let pairing = MachinePairingDto {
            hub: Some(hub()),
            heard: heard(approved, held_as),
            fork: None,
            refused: None,
        };
        assert_eq!(pairing_said(&pairing), Some(said), "{approved} {held_as:?}");
    }
}

/// Pinned, with nothing heard since the daemon started: paired, and the
/// approval said once the hub speaks.
#[test]
fn a_pinned_hub_that_said_nothing_yet_is_said_paired() {
    let pairing = MachinePairingDto {
        hub: Some(hub()),
        heard: None,
        fork: None,
        refused: None,
    };
    assert_eq!(pairing_said(&pairing), Some(msg::UI_PAIR_WITH_HUB_UNHEARD));
}

/// The tab reads again while the machine is paired and not known to be
/// approved, and stops once it is approved or isn't paired.
#[test]
fn the_tab_reads_again_only_while_the_machine_may_still_wait() {
    for (hub_pinned, heard, waiting) in [
        (false, None, false),
        (true, None, true),
        (true, heard(false, None), true),
        (true, heard(true, None), false),
    ] {
        let pairing = MachinePairingDto {
            hub: hub_pinned.then(hub),
            heard: heard.clone(),
            fork: None,
            refused: None,
        };
        assert_eq!(still_waiting(&pairing), waiting, "{hub_pinned} {heard:?}");
    }
}

/// A failed read retains the last standing; a successful one supersedes it.
#[test]
fn polling_follows_the_latest_successful_read() {
    let waiting = MachinePairingDto {
        hub: Some(hub()),
        heard: heard(false, None),
        fork: None,
        refused: None,
    };
    let approved = MachinePairingDto {
        hub: Some(hub()),
        heard: heard(true, None),
        fork: None,
        refused: None,
    };
    assert!(!read_again(None, None));
    assert!(read_again(None, Some(&waiting)));
    assert!(!read_again(None, Some(&approved)));
    assert!(!read_again(Some(&approved), None));
    assert!(read_again(Some(&waiting), None));
    assert!(!read_again(Some(&approved), Some(&waiting)));
    assert!(read_again(Some(&waiting), Some(&approved)));
}

/// The review says how the hub's certificate is checked, and that a plain
/// `http://` address has none.
#[test]
fn the_review_says_how_the_hubs_certificate_is_checked() {
    for (certificate, said) in [
        (
            Some(TokenCertificateDto::Pinned),
            msg::UI_PAIRING_CERTIFICATE_PINNED,
        ),
        (
            Some(TokenCertificateDto::Ca),
            msg::UI_PAIRING_CERTIFICATE_CA,
        ),
        (None, msg::UI_PAIR_WITH_HUB_CERTIFICATE_NONE),
    ] {
        assert_eq!(certificate_said(certificate), said, "{certificate:?}");
    }
}

/// A refused step-up says what was wrong: the admin password with sign-in
/// on, the hub key fingerprint the review confirmed with it off.
#[test]
fn a_refused_step_up_says_what_was_wrong_whether_sign_in_is_on_or_off() {
    assert_eq!(
        step_up_failed_said(true),
        msg::UI_PAIR_WITH_HUB_STEP_UP_FAILED
    );
    assert_eq!(
        step_up_failed_said(false),
        msg::UI_PAIR_WITH_HUB_CONFIRMATION_FAILED
    );
}

/// A pairing that keeps two hubs recovered from one Recovery Kit.
fn forked(follows_neither: bool, seen_at: &str) -> MachinePairingDto {
    MachinePairingDto {
        hub: Some(hub()),
        heard: heard(true, None),
        fork: Some(api::MachineForkDto {
            hub: "7K3Q-M9XD-2RTV-8HFA-QW5N".to_owned(),
            number: 3,
            other: "4C2B-PX7M-HD9E-6WQR-1T5A".to_owned(),
            other_number: 7,
            seen_at: seen_at.to_owned(),
            follows_neither,
        }),
        refused: None,
    }
}

fn text(value: &str) -> MsgArg {
    MsgArg::Text(value.to_owned())
}

/// The warning names the hub followed, or the first of two followed
/// neither of, by its recovery number, then the other, leaving their
/// fingerprints to the labeled `Fingerprint`s below it (§4.5), and when the
/// machine first saw them, as an instant read in the viewer's zone
/// (decision 212); a pairing with no fork says nothing of one.
#[test]
fn two_hubs_from_one_kit_are_named_each_by_its_recovery_number() {
    let none = MachinePairingDto {
        fork: None,
        refused: None,
        ..forked(false, "2027-01-15T08:00:00Z")
    };
    assert_eq!(fork_said(&none, None), None);
    let zone = IanaZone::new("Europe/Berlin").unwrap();
    let seen = MsgArg::Timestamp {
        utc_ms: 1_800_000_000_000,
        zone: Some(zone.clone()),
    };
    for (follows_neither, id, neither) in [
        (false, msg::UI_PAIR_WITH_HUB_FORKED, "no"),
        (true, msg::UI_PAIR_WITH_HUB_FORKED_NEITHER, "yes"),
    ] {
        assert_eq!(
            fork_said(
                &forked(follows_neither, "2027-01-15T08:00:00Z"),
                Some(&zone)
            ),
            Some((
                id,
                vec![
                    ("number", MsgArg::Count(3)),
                    ("other_number", MsgArg::Count(7)),
                    ("neither", text(neither)),
                    ("dated", text("yes")),
                    ("seen", seen.clone()),
                ]
            ))
        );
    }
}

/// A first sight the page can't read leaves the date out, never a guess.
#[test]
fn two_hubs_seen_at_a_time_the_page_cant_read_are_named_undated() {
    assert_eq!(
        fork_said(&forked(false, "yesterday"), None),
        Some((
            msg::UI_PAIR_WITH_HUB_FORKED,
            vec![
                ("number", MsgArg::Count(3)),
                ("other_number", MsgArg::Count(7)),
                ("neither", text("no")),
                ("dated", text("no")),
            ]
        ))
    );
}

/// The warning and how the pairing stands are told when first shown and
/// each time their words change, never again on a reread that shows the
/// same words, and nothing once a part is gone.
#[test]
fn what_the_tab_shows_is_told_when_new_or_changed_and_not_on_a_reread() {
    let fork = "Two hubs were recovered from one Recovery Kit.";
    assert_eq!(news(None, Some(fork)), Some(fork));
    assert_eq!(news(Some(fork), Some(fork)), None);
    assert_eq!(news(Some("Waiting for approval."), Some(fork)), Some(fork));
    assert_eq!(news(Some(fork), None), None);
    assert_eq!(news::<str>(None, None), None);
}

/// Two hubs recovered from one Recovery Kit that differ only in their keys
/// read the same words, which leave the fingerprints to the list below
/// them, yet are another fork, told anew; a reread of the same fork isn't.
#[test]
fn another_fork_in_the_same_words_is_told_anew() {
    let first = forked(false, "2027-01-15T08:00:00Z");
    let mut second = first.clone();
    if let Some(fork) = second.fork.as_mut() {
        fork.hub = "2M8K-QW4R-7TPD-3XEH-9N6C".to_owned();
        fork.other = "5F1J-ZR8V-6YKC-2HBG-8D3W".to_owned();
    }
    assert_eq!(fork_said(&first, None), fork_said(&second, None));
    assert_eq!(
        news(first.fork.as_ref(), second.fork.as_ref()),
        second.fork.as_ref()
    );
    assert_eq!(news(first.fork.as_ref(), first.fork.as_ref()), None);
}

/// The hub refusing this machine's build is said by
/// `hub-version-mismatch`'s words, naming the older side and both builds,
/// the hub's left out when it named none (#2031).
#[test]
fn a_hub_refusing_the_machines_build_says_which_side_to_upgrade() {
    let refused = |older, named: Option<&str>| MachinePairingDto {
        hub: Some(hub()),
        heard: None,
        fork: None,
        refused: Some(api::MachineRefusedDto {
            older,
            hub: named.map(str::to_owned),
            machine: "0.6.0".to_owned(),
            since: "2027-01-15T08:00:00Z".to_owned(),
        }),
    };
    assert_eq!(
        refused_said(&refused(api::OlderBuildDto::Machine, Some("0.7.0"))),
        Some((
            msg::ERROR_HUB_VERSION_MISMATCH,
            vec![
                ("older", text("machine")),
                ("hub", text("0.7.0")),
                ("machine", text("0.6.0")),
            ]
        ))
    );
    assert_eq!(
        refused_said(&refused(api::OlderBuildDto::UnnamedHub, None)),
        Some((
            msg::ERROR_HUB_VERSION_MISMATCH,
            vec![("older", text("unnamed-hub")), ("machine", text("0.6.0"))]
        ))
    );
    assert_eq!(refused_said(&forked(false, "2027-01-15T08:00:00Z")), None);
}

/// An approved machine whose hub refuses its build is read again, so the
/// refusal goes from the tab once a connection passes (#2031).
#[test]
fn an_approved_machine_whose_hub_refuses_its_build_is_read_again() {
    let refused = MachinePairingDto {
        hub: Some(hub()),
        heard: heard(true, None),
        fork: None,
        refused: Some(api::MachineRefusedDto {
            older: api::OlderBuildDto::Hub,
            hub: Some("0.5.0".to_owned()),
            machine: "0.6.0".to_owned(),
            since: "2027-01-15T08:00:00Z".to_owned(),
        }),
    };
    assert!(still_waiting(&refused));
}

/// A machine paired with `hub()`, approved or waiting.
fn paired(approved: bool) -> MachinePairingDto {
    MachinePairingDto {
        hub: Some(hub()),
        heard: heard(approved, None),
        fork: None,
        refused: None,
    }
}

/// How the pairing stands, as the tab words it.
fn standing_words(approved: bool) -> Words {
    let id = if approved {
        msg::UI_PAIR_WITH_HUB_APPROVED
    } else {
        msg::UI_PAIR_WITH_HUB_WAITING
    };
    Words {
        id,
        args: vec![("held", text(""))],
    }
}

/// What the resume says first: how many parts changed.
fn resumed(count: u64) -> Words {
    Words {
        id: msg::UI_PAIR_WITH_HUB_RESUMED,
        args: vec![("count", MsgArg::Count(count))],
    }
}

/// A machine paired with `hub()` and approved, whose hub refuses its build.
fn refused() -> MachinePairingDto {
    MachinePairingDto {
        refused: Some(api::MachineRefusedDto {
            older: api::OlderBuildDto::Machine,
            hub: Some("0.7.0".to_owned()),
            machine: "0.6.0".to_owned(),
            since: "2027-01-15T08:00:00Z".to_owned(),
        }),
        ..paired(true)
    }
}

/// Unpaused, the tab shows each read and tells each part once, as it
/// changes.
#[test]
fn an_unpaused_tab_shows_each_read_and_tells_it_once() {
    let standing = Standing::new();
    assert_eq!(standing.news(None), Vec::new());
    standing.live().set(Some(paired(false)));
    assert_eq!(standing.shown(), Some(paired(false)));
    assert_eq!(standing.news(None), vec![standing_words(false)]);
    assert_eq!(standing.news(None), Vec::new());
    assert!(!standing.paused());
    assert_eq!(standing.pending(), 0);
}

/// Paused, the approval a read brings changes nothing the tab shows or
/// says, and the banner counts it; the resume shows it, says how many
/// parts changed and then the approval, once, and tells it no more.
#[test]
fn a_paused_tab_holds_the_approval_until_the_resume_says_it_once() {
    let standing = Standing::new();
    standing.live().set(Some(paired(false)));
    let _ = standing.news(None);
    standing.pause();
    assert!(standing.paused());
    assert_eq!(standing.pending(), 0);
    standing.live().set(Some(paired(true)));
    assert_eq!(standing.shown(), Some(paired(false)));
    assert_eq!(standing.pending(), 1);
    assert_eq!(standing.news(None), Vec::new());
    assert_eq!(
        standing.resume(None),
        vec![resumed(1), standing_words(true)]
    );
    assert!(!standing.paused());
    assert_eq!(standing.shown(), Some(paired(true)));
    assert_eq!(standing.pending(), 0);
    assert_eq!(standing.news(None), Vec::new());
}

/// A second press of pause while paused keeps the copy of the first.
#[test]
fn a_tab_paused_twice_keeps_its_first_copy() {
    let standing = Standing::new();
    standing.live().set(Some(paired(false)));
    standing.pause();
    standing.live().set(Some(paired(true)));
    standing.pause();
    assert_eq!(standing.shown(), Some(paired(false)));
    assert_eq!(standing.pending(), 1);
}

/// A resume after nothing changed says so, and nothing more.
#[test]
fn a_resume_after_nothing_changed_says_so() {
    let standing = Standing::new();
    standing.live().set(Some(paired(false)));
    let _ = standing.news(None);
    standing.pause();
    standing.live().set(Some(paired(false)));
    assert_eq!(standing.resume(None), vec![resumed(0)]);
}

/// A resume of a tab that isn't paused says nothing.
#[test]
fn a_resume_of_an_unpaused_tab_says_nothing() {
    let standing = Standing::new();
    standing.live().set(Some(paired(false)));
    let _ = standing.news(None);
    assert_eq!(standing.resume(None), Vec::new());
}

/// Paused, the hub's refusal stays on the tab after a connection passes;
/// the resume counts its going, and says nothing of a part that is gone.
#[test]
fn a_paused_tab_keeps_the_refusal_until_the_resume() {
    let standing = Standing::new();
    standing.live().set(Some(refused()));
    let told = standing.news(None);
    assert_eq!(told.len(), 2, "{told:?}");
    assert_eq!(
        told.first().map(|words| words.id),
        Some(msg::ERROR_HUB_VERSION_MISMATCH)
    );
    standing.pause();
    standing.live().set(Some(paired(true)));
    assert_eq!(standing.shown(), Some(refused()));
    assert_eq!(standing.pending(), 1);
    assert_eq!(standing.resume(None), vec![resumed(1)]);
    assert_eq!(standing.shown(), Some(paired(true)));
}

/// Two hubs from one Recovery Kit seen while paused are counted, then told
/// on the resume, before how the pairing stands.
#[test]
fn a_fork_seen_while_paused_is_told_on_the_resume() {
    let standing = Standing::new();
    standing.live().set(Some(paired(false)));
    let _ = standing.news(None);
    standing.pause();
    let forked = forked(false, "2027-01-15T08:00:00Z");
    standing.live().set(Some(forked.clone()));
    assert_eq!(standing.pending(), 2);
    let fork = fork_said(&forked, None).map(|(id, args)| Words { id, args });
    assert_eq!(
        standing.resume(None),
        [Some(resumed(2)), fork, Some(standing_words(true))]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
    );
}

/// A pause taken before the first read answered holds an empty tab; the
/// resume shows the read and says how the pairing stands.
#[test]
fn a_pause_before_the_first_read_holds_an_empty_tab() {
    let standing = Standing::new();
    standing.pause();
    standing.live().set(Some(paired(false)));
    assert_eq!(standing.shown(), None);
    assert_eq!(standing.pending(), 1);
    assert_eq!(
        standing.resume(None),
        vec![resumed(1), standing_words(false)]
    );
}

/// The reader's own Pair shows its pairing at once even while paused, and
/// says it as the answer to the press, which the resume then neither
/// counts nor says again.
#[test]
fn a_pairing_made_while_paused_shows_at_once_and_is_said_once() {
    let standing = Standing::new();
    standing.pause();
    assert_eq!(
        standing.paired(paired(false), None),
        vec![standing_words(false)]
    );
    assert_eq!(standing.shown(), Some(paired(false)));
    assert_eq!(standing.pending(), 0);
    assert_eq!(standing.news(None), Vec::new());
    assert_eq!(standing.resume(None), vec![resumed(0)]);
}

/// Unpaused, the reader's own Pair shows its pairing, which `news` says,
/// once.
#[test]
fn a_pairing_made_unpaused_is_said_by_the_news() {
    let standing = Standing::new();
    assert_eq!(standing.paired(paired(false), None), Vec::new());
    assert_eq!(standing.shown(), Some(paired(false)));
    assert_eq!(standing.news(None), vec![standing_words(false)]);
}

/// How the pairing stands names the hostname the hub holds the machine
/// under, when it holds it under another than its own.
#[test]
fn how_the_pairing_stands_names_the_hostname_the_hub_holds_it_under() {
    let standing = Standing::new();
    standing.live().set(Some(MachinePairingDto {
        heard: heard(false, Some("old-laptop")),
        ..paired(false)
    }));
    assert_eq!(
        standing.news(None),
        vec![Words {
            id: msg::UI_PAIR_WITH_HUB_WAITING_HELD,
            args: vec![("held", text("old-laptop"))],
        }]
    );
}

/// A machine that isn't paired.
fn unpaired() -> MachinePairingDto {
    MachinePairingDto {
        hub: None,
        heard: None,
        fork: None,
        refused: None,
    }
}

/// The read that answers the reader's Pair, whose own answer was lost,
/// shows at once even while paused and is said as the answer to the
/// press, which the resume then neither counts nor says again.
#[test]
fn a_read_after_a_lost_answer_shows_at_once_while_paused_and_is_said_once() {
    let standing = Standing::new();
    assert_eq!(standing.land(unpaired(), None), Some(Vec::new()));
    assert_eq!(standing.news(None), Vec::new());
    standing.pause();
    standing.await_answer();
    assert_eq!(
        standing.land(paired(false), None),
        Some(vec![standing_words(false)])
    );
    assert_eq!(standing.shown(), Some(paired(false)));
    assert_eq!(standing.pending(), 0);
    assert_eq!(standing.news(None), Vec::new());
    assert_eq!(standing.resume(None), vec![resumed(0)]);
    assert_eq!(standing.news(None), Vec::new());
}

/// Only the first read after a lost answer answers the press: the next
/// one, while paused, is held, counted and said on the resume.
#[test]
fn only_the_first_read_after_a_lost_answer_answers_the_press() {
    let standing = Standing::new();
    standing.pause();
    standing.await_answer();
    assert_eq!(
        standing.land(paired(false), None),
        Some(vec![standing_words(false)])
    );
    assert_eq!(standing.land(paired(true), None), Some(Vec::new()));
    assert_eq!(standing.shown(), Some(paired(false)));
    assert_eq!(standing.pending(), 1);
    assert_eq!(
        standing.resume(None),
        vec![resumed(1), standing_words(true)]
    );
}

/// Unpaused, the read after a lost answer shows as any read does, which
/// `news` says, and answers the press: a pause after it holds the next.
#[test]
fn a_read_after_a_lost_answer_unpaused_is_said_by_the_news() {
    let standing = Standing::new();
    standing.await_answer();
    assert_eq!(standing.land(paired(false), None), Some(Vec::new()));
    assert_eq!(standing.shown(), Some(paired(false)));
    assert_eq!(standing.news(None), vec![standing_words(false)]);
    standing.pause();
    assert_eq!(standing.land(paired(true), None), Some(Vec::new()));
    assert_eq!(standing.shown(), Some(paired(false)));
    assert_eq!(standing.pending(), 1);
}

/// A read no press awaits lands in the last read alone: paused, the tab
/// holds its copy and counts it.
#[test]
fn a_read_no_press_awaits_is_held_while_paused() {
    let standing = Standing::new();
    assert_eq!(standing.land(paired(false), None), Some(Vec::new()));
    assert_eq!(standing.shown(), Some(paired(false)));
    let _ = standing.news(None);
    standing.pause();
    assert_eq!(standing.land(paired(true), None), Some(Vec::new()));
    assert_eq!(standing.shown(), Some(paired(false)));
    assert_eq!(standing.pending(), 1);
}

/// A Pair answered after an earlier one's answer was lost is the answer to
/// the press itself: the read after it, while paused, is held.
#[test]
fn a_pair_answered_after_a_lost_one_leaves_no_read_awaited() {
    let standing = Standing::new();
    standing.pause();
    standing.await_answer();
    let _ = standing.paired(paired(false), None);
    assert_eq!(standing.land(paired(true), None), Some(Vec::new()));
    assert_eq!(standing.shown(), Some(paired(false)));
    assert_eq!(standing.pending(), 1);
}

/// A read that comes once the tab is gone lands nowhere, and says so, so
/// the reads stop.
#[test]
fn a_read_after_the_tab_is_gone_lands_nowhere() {
    let owner = Owner::new();
    let standing = owner.with(Standing::new);
    owner.cleanup();
    assert_eq!(standing.land(paired(false), None), None);
}

/// The machine's own review leaves its commands sentence to the checkbox,
/// whatever the config or the hub's approval summary says (decision 260;
/// #2221).
#[test]
fn the_machines_review_leaves_commands_to_its_checkbox() {
    for (hub_commands, consent) in [(true, false), (false, true), (true, true)] {
        let summary = PairingSummaryDto {
            pausing: vec!["photos".to_owned()],
            pausing_more: 0,
            hub_commands,
            left_out: vec!["spare".to_owned()],
            left_out_more: 0,
            consent,
        };
        assert_eq!(
            review_summary_words(Some(&summary))
                .into_iter()
                .map(|words| words.id)
                .collect::<Vec<_>>(),
            vec![
                msg::UI_PAIR_WITH_HUB_SUMMARY_PAUSES,
                msg::UI_PAIR_WITH_HUB_SUMMARY_LEFT_OUT,
            ],
            "hub_commands {hub_commands}, consent {consent}"
        );
    }
    assert_eq!(review_summary_words(None), []);
}
