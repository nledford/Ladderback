use app::ports::Signing as _;
use domain::fleet::{Fingerprint, SeedText, SigningSeed};

use super::*;

#[test]
fn the_kit_goes_to_the_file_it_is_given() {
    let path = PathBuf::from("kit.txt");
    for terminal in [true, false] {
        assert_eq!(
            kit_output(terminal, Some(path.clone())),
            Ok(KitOutput::File(path.clone()))
        );
    }
}

#[test]
fn without_a_file_the_kit_goes_only_to_a_terminal() {
    assert_eq!(kit_output(true, None), Ok(KitOutput::Terminal));
    assert_eq!(kit_output(false, None), Err(KitOutputRefused::NotATerminal));
}

fn fingerprint(byte: u8) -> Fingerprint {
    let key = AwsLcSigning
        .public_key(&SigningSeed::from_bytes([byte; 32]))
        .unwrap();
    Fingerprint::of_key(&key)
}

#[test]
fn the_kit_shows_the_seed_in_13_groups_its_fingerprints_when_it_was_made_and_its_number() {
    let seed = SigningSeed::from_bytes([0xa5; 32]);
    let groups: Vec<String> = SeedText::of(&seed).groups().map(str::to_owned).collect();
    let kit = RecoveryKit {
        seed: SeedText::of(&seed),
        recovery_key: fingerprint(1),
        hub_key: fingerprint(2),
        made_at: domain::Timestamp::from_second(1_800_000_000).unwrap(),
        recovery_number: 0,
    };
    let shown = kit_text(&Localizer::new(&[]), &kit, &domain::TimeZone::UTC);
    assert_eq!(
        shown.capacity(),
        shown.len(),
        "made at its full size, so the seed is never left behind in a grown string"
    );
    let lines: Vec<&str> = shown.lines().collect();
    assert_eq!(groups.len(), 13);
    assert_eq!(lines.get(2).copied(), Some(groups.join("-").as_str()));
    assert!(
        shown.contains(&fingerprint(1).to_string()),
        "the recovery key: {}",
        shown.as_str()
    );
    assert!(
        shown.contains(&fingerprint(2).to_string()),
        "the hub key: {}",
        shown.as_str()
    );
    assert!(
        shown.contains("January 15, 2027") && shown.contains("recovery number 0"),
        "{}",
        shown.as_str()
    );
}

/// A damaged file of views is named, with what to do; the not-a-hub and
/// confirmed refusals keep their own words.
#[test]
fn each_refusal_says_why_by_its_own_message() {
    let said = |refusal: KitAskRefused| refusal_said(&refusal).map(|(id, _)| id);
    let hub = |error| KitAskRefused::Asked(TokenAskRefused::Hub(error));
    assert_eq!(
        said(hub(HubPairingError::KitViews(KitViewsError::Damaged))),
        Some(msg::ERROR_RECOVERY_KIT_VIEWS_DAMAGED)
    );
    assert_eq!(
        said(KitAskRefused::NoSeed),
        Some(msg::ERROR_RECOVERY_KIT_CONFIRMED)
    );
    assert_eq!(
        said(hub(HubPairingError::KeyMissing {
            file: KeyFile::HubKey
        })),
        Some(msg::CLI_RECOVERY_KIT_NOT_A_HUB)
    );
    assert_eq!(
        said(hub(HubPairingError::KitViews(KitViewsError::Unavailable {
            detail: "demo".to_owned()
        }))),
        None
    );
    assert_eq!(said(KitAskRefused::CommandOnly), None);
    let text = Localizer::new(&[])
        .message(msg::ERROR_RECOVERY_KIT_VIEWS_DAMAGED, &[])
        .into_text();
    assert!(
        text.contains("hub-recovery-kit-views") && text.contains("Move it aside"),
        "{text}"
    );
}

/// A wrong group, and a kit confirmed already or on a damaged views file,
/// each say why the confirmation was refused; what only the system's words
/// say is told as a failed command.
#[test]
fn each_refused_confirmation_says_why_by_its_own_message() {
    let said = |refusal: KitConfirmRefused| confirm_refusal_said(&refusal).map(|(id, _)| id);
    assert_eq!(
        said(KitConfirmRefused::WrongGroup),
        Some(msg::ERROR_RECOVERY_KIT_GROUP_WRONG)
    );
    assert_eq!(
        said(KitConfirmRefused::Kit(KitAskRefused::NoSeed)),
        Some(msg::ERROR_RECOVERY_KIT_CONFIRMED)
    );
    assert_eq!(
        said(KitConfirmRefused::Kit(KitAskRefused::Asked(
            TokenAskRefused::Hub(HubPairingError::KitViews(KitViewsError::Damaged))
        ))),
        Some(msg::ERROR_RECOVERY_KIT_VIEWS_DAMAGED)
    );
    assert_eq!(said(KitConfirmRefused::NotAsked), None);
}
