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
