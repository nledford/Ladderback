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
        };
        assert_eq!(still_waiting(&pairing), waiting, "{hub_pinned} {heard:?}");
    }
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
