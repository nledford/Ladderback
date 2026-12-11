//! Steps for the untagged scenarios of `features/fleet/following_the_hub.feature`
//! and `features/fleet/following_a_new_tls_key.feature`: an agent following
//! its hub to a new address or a new TLS key (§7.2; §16, decision 120).

use app::pairing::ConnectFailure;
use app::ports::{Identity, LinkError};
use cucumber::{given, then, when};
use domain::fleet::{Fingerprint, TokenTls};

use super::{Agent, Hub};

/// The hub's new address in `following_the_hub.feature`; the token's is
/// `https://hub.example:9443`.
pub(super) const NEW_ADDRESS: &str = "https://hub-new.example:9443";

#[given("the hub answers only at a new address")]
fn answers_at_new(agent: &mut Agent) {
    agent.pairing.only_at = Some(("hub-new.example", 9443));
}

/// The certificate key of a hub rebuilt with a new TLS key.
const NEW_TLS_KEY: Fingerprint = Fingerprint::from_digest([0x6b; 32]);

#[given("the hub was rebuilt with a new TLS key, its hub key intact")]
fn rebuilt_with_new_tls_key(agent: &mut Agent) {
    agent.pairing.tls_key = Some(NEW_TLS_KEY);
}

#[given("the hub's address presents a new TLS key")]
fn address_presents_new_tls_key(agent: &mut Agent) {
    agent.pairing.tls_key = Some(NEW_TLS_KEY);
}

#[given(
    "someone at the hub's address presents a new TLS key and relays the hub's proof from a session of its own"
)]
fn relays_the_hubs_proof(agent: &mut Agent) {
    agent.pairing.tls_key = Some(NEW_TLS_KEY);
    agent.pairing.relaying = true;
}

#[then("the agent tried the address in its token again without the pin, once")]
fn retried_once(agent: &mut Agent) {
    let world = &agent.pairing;
    let connector = world.connector.as_ref().expect("a connector");
    let token = world.token.as_ref().expect("a token");
    let retried: Vec<_> = connector
        .any_key_routes()
        .into_iter()
        .map(|route| (route.host, route.port, route.session))
        .collect();
    let TokenTls::Pinned(pinned) = token.tls() else {
        panic!("the token pins no certificate");
    };
    assert_eq!(
        retried,
        [(
            "hub.example".to_owned(),
            9443,
            domain::fleet::RouteSession::Pinned(pinned)
        )]
    );
}

#[then("the agent pins the hub's new TLS key at the address in its token")]
async fn pins_new_tls_key(agent: &mut Agent) {
    let world = &agent.pairing;
    let token = world.token.as_ref().expect("a token");
    let pin = world.first().identity.pin().await.unwrap().expect("a pin");
    assert_eq!(pin.tls_at(token.address()), TokenTls::Pinned(NEW_TLS_KEY));
}

#[then("the agent stops because the hub's certificate isn't the one it pinned")]
fn stops_on_another_certificate(agent: &mut Agent) {
    assert_eq!(
        agent.pairing.connect_failure(),
        &ConnectFailure::Link(LinkError::PinMismatch)
    );
}

#[then("the agent keeps the TLS key it pinned")]
async fn keeps_tls_key(agent: &mut Agent) {
    let world = &agent.pairing;
    let token = world.token.as_ref().expect("a token");
    let pin = world.first().identity.pin().await.unwrap().expect("a pin");
    assert_eq!(pin.tls_at(token.address()), token.tls());
}

#[given("the hub answers only at the address in its token")]
fn answers_at_token(agent: &mut Agent) {
    agent.pairing.only_at = Some(("hub.example", 9443));
}

#[when("the person gives the agent the hub's new address")]
async fn gives_new_address(agent: &mut Agent) {
    let world = &mut agent.pairing;
    let machine = world.first().clone();
    world.give_address(&machine, NEW_ADDRESS, None).await;
}

#[given("the person gave the agent the hub's new address")]
async fn gave_new_address(agent: &mut Agent) {
    gives_new_address(agent).await;
    agent.pairing.connected();
}

#[when("the person gives the agent an address where another hub that has another key answers")]
async fn gives_other_hubs_address(agent: &mut Agent) {
    let world = &mut agent.pairing;
    let other = Hub::new(500).await;
    let machine = world.first().clone();
    world
        .give_address(&machine, NEW_ADDRESS, Some(&other))
        .await;
}

#[then("the agent keeps the hub's new address")]
async fn keeps_new_address(agent: &mut Agent) {
    let world = &agent.pairing;
    world.connected();
    assert_eq!(
        world.addresses().await,
        [NEW_ADDRESS, "https://hub.example:9443"]
    );
}

#[then("the agent keeps only the address in its token")]
async fn keeps_token_address(agent: &mut Agent) {
    assert_eq!(
        agent.pairing.addresses().await,
        ["https://hub.example:9443"]
    );
}

#[then("the agent tried the hub's new address first")]
fn tried_new_first(agent: &mut Agent) {
    // The token's address after it only for a recovery to follow.
    assert_eq!(
        agent.pairing.tried().first().map(String::as_str),
        Some("hub-new.example:9443")
    );
}

#[then("the agent tried the hub's new address, then the address in its token")]
fn tried_new_then_token(agent: &mut Agent) {
    assert_eq!(
        agent.pairing.tried(),
        ["hub-new.example:9443", "hub.example:9443"]
    );
}
