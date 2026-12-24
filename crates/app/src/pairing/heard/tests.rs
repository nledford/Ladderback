use domain::fleet::{Approval, Fingerprint, HubAddress, HubPin, PublicKey, TokenTls};

use super::*;

fn key(byte: u8) -> PublicKey {
    PublicKey::from_bytes([byte; 32]).unwrap()
}

fn pin_of(hub: u8) -> HubPin {
    HubPin::new(
        key(hub),
        TokenTls::Ca,
        key(9),
        HubAddress::parse("https://hub.example:9443").unwrap(),
    )
}

fn paired(hub: u8, agent: u8, approved: bool, held_as: Option<&str>) -> PairedHub {
    PairedHub {
        consent_not_kept: false,
        pin: pin_of(hub),
        agent_key: key(agent),
        held_as: held_as.map(|name| Hostname::parse(name).unwrap()),
        approved,
    }
}

fn connected(hub: u8, agent: u8, approval: Approval) -> Connected {
    Connected {
        approval,
        pin: pin_of(hub),
        agent_key: key(agent),
        new_epoch: false,
    }
}

fn heard(approved: bool, agent: u8, held_as: Option<&str>) -> api::MachineHeardDto {
    api::MachineHeardDto {
        approved,
        fingerprint: Fingerprint::of_key(&key(agent)).to_string(),
        held_as: held_as.map(str::to_owned),
    }
}

/// Before the hub has said anything, nothing is shown of it.
#[test]
fn nothing_is_heard_before_the_hub_speaks() {
    assert_eq!(HeardFromHub::default().of(&key(1)), None);
}

/// A pairing tells all the hub said: approval, the machine's key and the
/// hostname held, for that hub only.
#[test]
fn a_pairing_tells_what_its_hub_said_of_the_machine() {
    let from_hub = HeardFromHub::default();
    from_hub.paired(&paired(1, 2, false, Some("old-laptop")));
    assert_eq!(
        from_hub.of(&key(1)),
        Some(heard(false, 2, Some("old-laptop")))
    );
    assert_eq!(from_hub.of(&key(3)), None, "another hub said nothing");
    from_hub.paired(&paired(1, 2, true, None));
    assert_eq!(from_hub.of(&key(1)), Some(heard(true, 2, None)));
}

/// Whether the hub holds the machine approved is unknown until it speaks,
/// then what it said last, which a paired machine's standing reads first
/// (decision 210).
#[test]
fn the_approval_is_unknown_until_the_hub_speaks_then_its_last_word() {
    let from_hub = HeardFromHub::default();
    assert_eq!(from_hub.approved(), None);
    from_hub.paired(&paired(1, 2, false, None));
    assert_eq!(from_hub.approved(), Some(false));
    from_hub.connected(&connected(1, 2, Approval::Approved));
    assert_eq!(from_hub.approved(), Some(true));
}

/// A connection tells the approval and keeps the hostname held while the
/// hub and the machine's key stay the same.
#[test]
fn a_connection_tells_the_approval_and_keeps_the_hostname_held() {
    let from_hub = HeardFromHub::default();
    from_hub.paired(&paired(1, 2, false, Some("old-laptop")));
    from_hub.connected(&connected(1, 2, Approval::Approved));
    assert_eq!(
        from_hub.of(&key(1)),
        Some(heard(true, 2, Some("old-laptop")))
    );
    from_hub.connected(&connected(1, 2, Approval::Pending));
    assert_eq!(
        from_hub.of(&key(1)),
        Some(heard(false, 2, Some("old-laptop")))
    );
}

/// A connection after a restart tells what a pairing would have, but the
/// hostname held, which only a pairing says.
#[test]
fn a_first_connection_tells_the_approval_and_the_machines_key() {
    let from_hub = HeardFromHub::default();
    from_hub.connected(&connected(1, 2, Approval::Pending));
    assert_eq!(from_hub.of(&key(1)), Some(heard(false, 2, None)));
}

/// A connection under another key, the machine's or the hub's, says nothing
/// of the hostname an earlier pairing heard.
#[test]
fn a_connection_under_another_key_forgets_the_hostname_held() {
    for (hub, agent) in [(3, 2), (1, 4)] {
        let from_hub = HeardFromHub::default();
        from_hub.paired(&paired(1, 2, false, Some("old-laptop")));
        from_hub.connected(&connected(hub, agent, Approval::Approved));
        assert_eq!(from_hub.of(&key(hub)), Some(heard(true, agent, None)));
        if hub != 1 {
            assert_eq!(
                from_hub.of(&key(1)),
                None,
                "the first hub is no longer heard"
            );
        }
    }
}

fn version(text: &str) -> domain::fleet::MachineVersion {
    domain::fleet::MachineVersion::parse(text).unwrap()
}

fn mismatch(hub: super::super::proven::HubBuild) -> BuildMismatch {
    BuildMismatch {
        hub_key: key(1),
        hub,
        machine: version("0.6.0"),
    }
}

fn moment(second: i64) -> Timestamp {
    Timestamp::from_second(second).unwrap()
}

/// A refusal of the machine's build says which side is older, both
/// builds, and when the streak began: a later refusal names the builds it
/// saw but keeps the streak's first moment.
#[test]
fn a_refusal_names_the_older_side_and_dates_the_streak_from_its_first() {
    use super::super::proven::HubBuild;
    use api::{MachineRefusedDto, OlderBuildDto};

    let from_hub = HeardFromHub::default();
    assert_eq!(from_hub.refusal(&key(1)), None, "nothing refused yet");
    from_hub.refused(
        &mismatch(HubBuild::Named(version("0.7.0"))),
        moment(1_800_000_000),
    );
    from_hub.refused(
        &mismatch(HubBuild::Named(version("0.5.0"))),
        moment(1_800_000_600),
    );
    assert_eq!(
        from_hub.refusal(&key(1)),
        Some(MachineRefusedDto {
            older: OlderBuildDto::Hub,
            hub: Some("0.5.0".to_owned()),
            machine: "0.6.0".to_owned(),
            since: "2027-01-15T08:00:00Z".to_owned(),
        })
    );
    from_hub.refused(&mismatch(HubBuild::Unnamed), moment(1_800_000_900));
    assert_eq!(
        from_hub
            .refusal(&key(1))
            .map(|refused| (refused.older, refused.hub)),
        Some((OlderBuildDto::UnnamedHub, None))
    );
}

/// A connection the hub took, or a pairing, ends the refusal: the builds
/// read each other's frames again.
#[test]
fn a_connection_or_a_pairing_ends_the_refusal() {
    use super::super::proven::HubBuild;

    let from_hub = HeardFromHub::default();
    from_hub.refused(&mismatch(HubBuild::Unknown), moment(1_800_000_000));
    from_hub.connected(&connected(1, 2, Approval::Approved));
    assert_eq!(from_hub.refusal(&key(1)), None, "a connection passed");
    from_hub.refused(&mismatch(HubBuild::Unknown), moment(1_800_000_000));
    from_hub.paired(&paired(1, 2, true, None));
    assert_eq!(from_hub.refusal(&key(1)), None, "the machine paired again");
}

/// A refusal is shown only for the hub that refused: not under another
/// hub's pin, and a refusal recorded after the machine paired with another
/// hub, from a connection opened before, never shows under the new one.
/// Another hub's refusal starts a streak of its own.
#[test]
fn a_refusal_is_shown_only_for_the_hub_that_refused() {
    use super::super::proven::HubBuild;

    let from_hub = HeardFromHub::default();
    from_hub.refused(&mismatch(HubBuild::Unknown), moment(1_800_000_000));
    assert_eq!(from_hub.refusal(&key(2)), None, "hub 2 refused nothing");
    // The page pairs with hub 2; hub 1's connection, opened before, then
    // fails.
    from_hub.paired(&paired(2, 3, true, None));
    from_hub.refused(&mismatch(HubBuild::Unknown), moment(1_800_000_600));
    assert_eq!(from_hub.refusal(&key(2)), None, "hub 1's late refusal");
    from_hub.refused(
        &BuildMismatch {
            hub_key: key(2),
            ..mismatch(HubBuild::Unknown)
        },
        moment(1_800_000_900),
    );
    assert_eq!(
        from_hub.refusal(&key(2)).map(|refused| refused.since),
        Some("2027-01-15T08:15:00Z".to_owned()),
        "hub 2's streak starts at its own first refusal"
    );
}
