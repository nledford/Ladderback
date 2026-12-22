use std::sync::Arc;

use api::{MachinePairingDto, PairedHubDto, PairingDto, TokenCertificateDto};
use domain::fleet::{Fingerprint, HubAddress, HubPin, PublicKey, TokenTls};

use super::*;
use crate::fakes::{
    FakeClock, FakeSigning, InMemoryIdentity, InMemoryLeaseCache, LoopbackHubConnector,
    SeededRandom,
};
use crate::pairing::{AgentPairing, PairWithHub, PairingAs};

fn key(byte: u8) -> PublicKey {
    PublicKey::from_bytes([byte; 32]).expect("a public key")
}

fn pin(tls: TokenTls) -> HubPin {
    pin_at("https://hub.example:9898", tls)
}

fn pin_at(address: &str, tls: TokenTls) -> HubPin {
    HubPin::new(
        key(7),
        tls,
        key(9),
        HubAddress::parse(address).expect("an address"),
    )
}

async fn state_of(pin: Option<HubPin>) -> PairingState {
    let identity = Arc::new(InMemoryIdentity::default());
    if let Some(pin) = pin {
        identity.write_pin(&pin).await.expect("the pin is kept");
    }
    PairingState::new(identity)
}

#[tokio::test]
async fn a_machine_without_a_pin_isnt_paired() {
    let read = state_of(None).await.read().await.expect("an answer");
    assert_eq!(
        read,
        PairingDto {
            paired: false,
            hub: None,
        }
    );
}

#[tokio::test]
async fn a_pinned_hub_is_named_by_its_address_and_the_fingerprint_of_its_key() {
    let read = state_of(Some(pin(TokenTls::Ca)))
        .await
        .read()
        .await
        .expect("an answer");
    assert_eq!(
        read,
        PairingDto {
            paired: true,
            hub: Some(PairedHubDto {
                address: "https://hub.example:9898".to_owned(),
                fingerprint: Fingerprint::of_key(&key(7)).to_string(),
                certificate: Some(TokenCertificateDto::Ca),
                summary: None,
            }),
        }
    );
}

#[tokio::test]
async fn a_hub_whose_own_certificate_is_pinned_says_so() {
    let tls = TokenTls::Pinned(Fingerprint::of_key(&key(3)));
    let read = state_of(Some(pin(tls)))
        .await
        .read()
        .await
        .expect("an answer");
    let hub = read.hub.expect("a hub");
    assert_eq!(hub.certificate, Some(TokenCertificateDto::Pinned));
}

/// A plain `http://` address isn't encrypted and shows no certificate, so
/// none is named, whatever the pin's TLS says (#1372).
#[tokio::test]
async fn a_hub_at_a_plain_http_address_names_no_certificate() {
    for tls in [TokenTls::Ca, TokenTls::Pinned(Fingerprint::of_key(&key(3)))] {
        let read = state_of(Some(pin_at("http://hub.example:9898", tls)))
            .await
            .read()
            .await
            .expect("an answer");
        let hub = read.hub.expect("a hub");
        assert_eq!(hub.address, "http://hub.example:9898");
        assert_eq!(hub.certificate, None);
    }
}

/// A machine's state holds the page's pairing it was given, and none
/// otherwise, as on a daemon serving as a hub, whose page pairs with none.
#[test]
fn the_page_pairs_only_where_its_pairing_was_given() {
    let identity = Arc::new(InMemoryIdentity::default());
    assert!(PairingState::new(identity.clone()).page().is_none());
    let agent = AgentPairing::new(
        identity.clone(),
        Arc::new(FakeSigning),
        Arc::new(SeededRandom::new(1)),
        Arc::new(InMemoryLeaseCache::default()),
        Arc::new(crate::fakes::InMemoryOutbox::new(
            domain::fleet::OutboxEpoch::from_uuid(domain::Uuid::nil()),
        )),
        Arc::new(FakeClock::new(
            domain::Timestamp::from_second(1_800_000_000).expect("a moment"),
        )),
        Arc::new(crate::fakes::InMemoryDriveFlush::default()),
    );
    let page = Arc::new(PairFromPage::new(
        PairWithHub::new(agent, Arc::new(LoopbackHubConnector::unanswered())),
        PairingAs {
            agent_id: Box::new(|| Err("none".to_owned())),
            hostname: Box::new(|| crate::pairing::own_name(None, || "laptop".to_owned())),
            zone: None,
            config: None,
        },
        Arc::new(|| {}),
    ));
    let state = PairingState::new(identity).with_page(Arc::clone(&page));
    assert!(state.page().is_some_and(|held| Arc::ptr_eq(held, &page)));
}

/// The page that pairs this machine, on `identity`, telling `heard`.
fn page_on(
    identity: Arc<InMemoryIdentity>,
    heard: Arc<crate::pairing::HeardFromHub>,
) -> Arc<PairFromPage> {
    let agent = AgentPairing::new(
        identity,
        Arc::new(FakeSigning),
        Arc::new(SeededRandom::new(1)),
        Arc::new(InMemoryLeaseCache::default()),
        Arc::new(crate::fakes::InMemoryOutbox::new(
            domain::fleet::OutboxEpoch::from_uuid(domain::Uuid::nil()),
        )),
        Arc::new(FakeClock::new(
            domain::Timestamp::from_second(1_800_000_000).expect("a moment"),
        )),
        Arc::new(crate::fakes::InMemoryDriveFlush::default()),
    );
    Arc::new(
        PairFromPage::new(
            PairWithHub::new(agent, Arc::new(LoopbackHubConnector::unanswered())),
            PairingAs {
                agent_id: Box::new(|| Err("none".to_owned())),
                hostname: Box::new(|| crate::pairing::own_name(None, || "laptop".to_owned())),
                zone: None,
                config: None,
            },
            Arc::new(|| {}),
        )
        .hearing(heard),
    )
}

fn heard_from(hub_key: PublicKey, approved: bool) -> crate::pairing::PairedHub {
    crate::pairing::PairedHub {
        pin: HubPin::new(
            hub_key,
            TokenTls::Ca,
            key(9),
            HubAddress::parse("https://hub.example:9898").expect("an address"),
        ),
        agent_key: key(4),
        held_as: Some(domain::fleet::Hostname::parse("old-laptop").expect("a hostname")),
        approved,
    }
}

/// A daemon whose page can't pair, as a hub's, says nothing of a pairing
/// from its page.
#[tokio::test]
async fn a_daemon_that_cant_pair_from_its_page_shows_no_machines_pairing() {
    let state = state_of(Some(pin(TokenTls::Ca))).await;
    assert_eq!(state.machine().await.expect("an answer"), None);
}

/// The page shows the hub this machine pins and what that hub last said
/// of it; nothing before it paired.
#[tokio::test]
async fn the_page_shows_the_pinned_hub_and_what_it_said_of_the_machine() {
    let identity = Arc::new(InMemoryIdentity::default());
    let heard = Arc::new(crate::pairing::HeardFromHub::default());
    let state =
        PairingState::new(identity.clone()).with_page(page_on(identity.clone(), heard.clone()));
    assert_eq!(
        state.machine().await.expect("an answer"),
        Some(MachinePairingDto {
            hub: None,
            heard: None,
            fork: None,
            refused: None,
        })
    );
    identity
        .write_pin(&pin(TokenTls::Ca))
        .await
        .expect("the pin is kept");
    let pinned = PairedHubDto {
        address: "https://hub.example:9898".to_owned(),
        fingerprint: Fingerprint::of_key(&key(7)).to_string(),
        certificate: Some(TokenCertificateDto::Ca),
        summary: None,
    };
    assert_eq!(
        state.machine().await.expect("an answer"),
        Some(MachinePairingDto {
            hub: Some(pinned.clone()),
            heard: None,
            fork: None,
            refused: None,
        }),
        "pinned, and nothing heard since the daemon started"
    );
    heard.paired(&heard_from(key(7), true));
    assert_eq!(
        state.machine().await.expect("an answer"),
        Some(MachinePairingDto {
            hub: Some(pinned.clone()),
            heard: Some(api::MachineHeardDto {
                approved: true,
                fingerprint: Fingerprint::of_key(&key(4)).to_string(),
                held_as: Some("old-laptop".to_owned()),
            }),
            fork: None,
            refused: None,
        })
    );
    heard.paired(&heard_from(key(3), true));
    assert_eq!(
        state.machine().await.expect("an answer"),
        Some(MachinePairingDto {
            hub: Some(pinned),
            heard: None,
            fork: None,
            refused: None,
        }),
        "what a hub the machine doesn't pin said isn't shown"
    );
}

/// The page names the two hubs of a forked recovery the pin keeps, by
/// their key fingerprints and numbers, with when the machine first saw
/// them (decision 212).
#[tokio::test]
async fn the_page_names_the_two_hubs_of_a_forked_recovery() {
    let identity = Arc::new(InMemoryIdentity::default());
    let heard = Arc::new(crate::pairing::HeardFromHub::default());
    let state = PairingState::new(identity.clone()).with_page(page_on(identity.clone(), heard));
    let mut pin = pin(TokenTls::Ca);
    pin.recovery_number = 3;
    let beside = |number, hub| domain::fleet::Recovery {
        number,
        made_at: domain::fleet::EpochSeconds::from_seconds(1_800_000_000),
        old_recovery_key: key(2),
        new_recovery_key: key(hub),
        new_hub_key: key(hub),
        handover_signature: domain::fleet::Signature::from_bytes([0; 64]).expect("a signature"),
        rotation_signature: domain::fleet::Signature::from_bytes([0; 64]).expect("a signature"),
    };
    let seen = domain::Timestamp::from_second(1_800_000_000).expect("a moment");
    let mut neither = pin.clone();
    pin.keep_fork(beside(8, 5), seen).expect("room for it");
    identity.write_pin(&pin).await.expect("the pin is kept");
    let fork = |hub, number, other, other_number, follows_neither| {
        Some(api::MachineForkDto {
            hub: Fingerprint::of_key(&key(hub)).to_string(),
            number,
            other: Fingerprint::of_key(&key(other)).to_string(),
            other_number,
            seen_at: "2027-01-15T08:00:00Z".to_owned(),
            follows_neither,
        })
    };
    let read = state.machine().await.expect("an answer").expect("a page");
    assert_eq!(read.fork, fork(7, 3, 5, 8, false));
    neither
        .keep_fork_beside(beside(9, 5), Some(beside(4, 6)), seen)
        .expect("room for it");
    identity.write_pin(&neither).await.expect("the pin is kept");
    let read = state.machine().await.expect("an answer").expect("a page");
    assert_eq!(read.fork, fork(6, 4, 5, 9, true));
}

/// The page says the hub refuses this machine's build while it pins that
/// hub: not before it pins one, and not under another hub's pin (#2031).
#[tokio::test]
async fn the_page_says_the_pinned_hub_refuses_the_machines_build() {
    let identity = Arc::new(InMemoryIdentity::default());
    let heard = Arc::new(crate::pairing::HeardFromHub::default());
    let state =
        PairingState::new(identity.clone()).with_page(page_on(identity.clone(), heard.clone()));
    heard.refused(
        &crate::pairing::BuildMismatch {
            hub_key: key(7),
            hub: crate::pairing::HubBuild::Named(
                domain::fleet::MachineVersion::parse("0.7.0").expect("a version"),
            ),
            machine: domain::fleet::MachineVersion::parse("0.6.0").expect("a version"),
        },
        domain::Timestamp::from_second(1_800_000_000).expect("a moment"),
    );
    let read = state.machine().await.expect("an answer").expect("a page");
    assert_eq!(read.refused, None, "no hub pinned");
    identity
        .write_pin(&pin(TokenTls::Ca))
        .await
        .expect("the pin is kept");
    let read = state.machine().await.expect("an answer").expect("a page");
    assert_eq!(
        read.refused,
        Some(api::MachineRefusedDto {
            older: api::OlderBuildDto::Machine,
            hub: Some("0.7.0".to_owned()),
            machine: "0.6.0".to_owned(),
            since: "2027-01-15T08:00:00Z".to_owned(),
        })
    );
    identity
        .write_pin(&HubPin::new(
            key(8),
            TokenTls::Ca,
            key(9),
            HubAddress::parse("https://other.example:9898").expect("an address"),
        ))
        .await
        .expect("the pin is kept");
    let read = state.machine().await.expect("an answer").expect("a page");
    assert_eq!(read.refused, None, "another hub is pinned");
}
