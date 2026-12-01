use std::sync::Arc;

use api::{PairedHubDto, PairingDto, TokenCertificateDto};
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
        Arc::new(FakeClock::new(
            domain::Timestamp::from_second(1_800_000_000).expect("a moment"),
        )),
    );
    let page = Arc::new(PairFromPage::new(
        PairWithHub::new(agent, Arc::new(LoopbackHubConnector::unanswered())),
        PairingAs {
            agent_id: Box::new(|| Err("none".to_owned())),
            hostname: Box::new(|| "laptop".to_owned()),
            zone: None,
        },
        Arc::new(|| {}),
    ));
    let state = PairingState::new(identity).with_page(Arc::clone(&page));
    assert!(state.page().is_some_and(|held| Arc::ptr_eq(held, &page)));
}
