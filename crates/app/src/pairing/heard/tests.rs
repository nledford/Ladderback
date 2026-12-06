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
