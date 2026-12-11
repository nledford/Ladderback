//! Steps for the untagged scenarios of `features/fleet/pairing.feature`: an
//! agent pairing with its hub's token and waiting for approval, and the
//! pairings the hub refuses (§7.1; §16, decision 120, "Pairing" and "Pending
//! approval").

use std::sync::atomic::Ordering;

use app::fakes::{FakeSigning, LoopbackHubConnector};
use app::pairing::{AgentPairingError, PairFailure};
use app::ports::{AgentRegistry, Clock, Identity, LinkError, Signing};
use cucumber::{given, then, when};
use domain::SignedDuration;
use domain::fleet::{
    AgentStatus, Hostname, HubAddress, PairingToken, RouteRefused, TokenId, TokenTls,
};

use super::{Agent, Hub, Machine};

#[given("a hub with a pairing token that has lapsed")]
async fn a_lapsed_token(agent: &mut Agent) {
    let world = &mut agent.pairing;
    world.new_token().await;
    world.hub().clock.advance(SignedDuration::from_mins(15));
}

#[given(expr = "a hub with a pairing token for the address {string}")]
async fn a_token_for(agent: &mut Agent, address: String) {
    let world = &mut agent.pairing;
    world.ensure_hub().await;
    let hub = world.hub();
    let address = HubAddress::parse(&address).expect("a hub address");
    let token = hub
        .pairing
        .make_token(&hub.keys, address, TokenTls::Ca, None)
        .await
        .expect("a token");
    world.token = Some(token);
}

#[given("an agent that paired but never received the hub's answer")]
async fn paired_but_lost(agent: &mut Agent) {
    let world = &mut agent.pairing;
    world.new_token().await;
    let machine = Machine::new(1, "laptop");
    assert!(world.pair(&machine, None, true).await.is_none());
    world.first = Some(machine);
}

#[given("a hub with 20 agents waiting for approval")]
async fn twenty_waiting(agent: &mut Agent) {
    let world = &mut agent.pairing;
    for n in 1..=20 {
        world.new_token().await;
        let machine = Machine::new(n, &format!("machine-{n}"));
        world.pair_and_keep(&machine).await;
        assert!(matches!(world.outcome, Some(Ok(_))), "{:?}", world.outcome);
    }
}

#[when("an agent pairs with the token")]
async fn an_agent_pairs(agent: &mut Agent) {
    let world = &mut agent.pairing;
    let machine = Machine::new(1, "laptop");
    world.pair_and_keep(&machine).await;
    world.first = Some(machine);
}

#[when("an agent pairs over its connection with the token pasted between quotes")]
async fn pairs_pasted(agent: &mut Agent) {
    let world = &mut agent.pairing;
    let token = world.pasted_token();
    let link = world.hub_link();
    world.pair_over(token, link).await;
}

#[when("an agent pairs over its connection with the token")]
async fn pairs_over(agent: &mut Agent) {
    let world = &mut agent.pairing;
    let token = world.token.clone().expect("a token");
    let link = world.hub_link();
    world.pair_over(token, link).await;
}

#[when("an agent pairs over its connection with the token and nothing answers")]
async fn pairs_unanswered(agent: &mut Agent) {
    let world = &mut agent.pairing;
    let token = world.token.clone().expect("a token");
    world
        .pair_over(token, LoopbackHubConnector::unanswered())
        .await;
}

#[when("the person revokes the token")]
async fn revokes(agent: &mut Agent) {
    let world = &agent.pairing;
    let token = world.token.as_ref().expect("a token");
    let id = TokenId::of_pairing_key(&FakeSigning.public_key(token.pairing_seed()).unwrap());
    assert!(world.hub().pairing.revoke_token(id).await.unwrap());
}

#[when("the hub starts again without its key files and makes new keys")]
async fn new_keys(agent: &mut Agent) {
    let world = &mut agent.pairing;
    world.hub = Some(world.hub().without_key_files().await);
}

#[when("a client that doesn't check the hub's key pairs with the token")]
async fn unchecked_pairs(agent: &mut Agent) {
    let world = &mut agent.pairing;
    let token = world.token.as_ref().expect("a token");
    world.token = Some(PairingToken::new(
        *world.hub().keys.key(),
        token.tls(),
        token.pairing_seed().clone(),
        token.address().clone(),
    ));
    let machine = Machine::new(1, "laptop");
    world.pair_and_keep(&machine).await;
    world.first = Some(machine);
}

#[when("it pairs again with the same token")]
async fn pairs_again(agent: &mut Agent) {
    let world = &mut agent.pairing;
    let machine = world.first.clone().expect("the first agent");
    world.pair_and_keep(&machine).await;
}

#[when(
    regex = r#"^a second agent named "([^"]+)"( in the other Unicode form)? pairs with the token$"#
)]
async fn second_pairs(agent: &mut Agent, hostname: String, other_form: String) {
    let world = &mut agent.pairing;
    let name = if other_form.is_empty() {
        hostname
    } else {
        "cafe\u{301}".to_owned()
    };
    let machine = Machine::new(99, &name);
    world.pair_and_keep(&machine).await;
    world.second = Some(machine);
}

#[when(regex = r#"^another agent pairs as "([^"]+)"( with a Cyrillic letter)?$"#)]
async fn another_pairs_as(agent: &mut Agent, hostname: String, cyrillic: String) {
    if !cyrillic.is_empty() {
        let is_cyrillic = |c: char| ('\u{400}'..='\u{4ff}').contains(&c);
        assert!(hostname.chars().any(is_cyrillic), "{hostname:?}");
    }
    let world = &mut agent.pairing;
    world.new_token().await;
    let machine = Machine::new(99, &hostname);
    world.pair_and_keep(&machine).await;
    assert!(matches!(world.outcome, Some(Ok(_))), "{:?}", world.outcome);
    world.second = Some(machine);
}

#[when(regex = r#"^the second agent is renamed "([^"]+)" and pairs with the same token$"#)]
async fn renamed_pairs(agent: &mut Agent, hostname: String) {
    let world = &mut agent.pairing;
    let mut machine = world.second.clone().expect("the second agent");
    machine.hostname = Hostname::parse(&hostname).unwrap();
    world.pair_and_keep(&machine).await;
}

#[when("another machine pairs with the token under the first agent's ID")]
async fn takes_over(agent: &mut Agent) {
    let world = &mut agent.pairing;
    let first = world.first.clone().expect("the first agent");
    let machine = Machine {
        agent_id: first.agent_id,
        ..Machine::new(99, "desktop")
    };
    world.pair_and_keep(&machine).await;
}

#[when("another hub answers at the token's address and the agent pairs with the token")]
async fn another_hub_answers(agent: &mut Agent) {
    let world = &mut agent.pairing;
    let other = Hub::new(500).await;
    let machine = Machine::new(1, "laptop");
    world.outcome = world.pair(&machine, Some(&other), false).await;
    world.first = Some(machine);
}

#[then("the hub lists the agent under its hostname as waiting for approval")]
async fn listed_pending(agent: &mut Agent) {
    let world = &agent.pairing;
    let first = world.first.as_ref().expect("the agent");
    let agents = world.agents().await;
    let [listed] = agents.as_slice() else {
        panic!("one agent: {agents:?}");
    };
    assert_eq!(listed.hostname, first.hostname);
    assert_eq!(listed.agent_id, first.agent_id);
    assert!(matches!(listed.status, AgentStatus::Pending { .. }));
}

#[then("the token can't be used again")]
async fn token_spent(agent: &mut Agent) {
    let world = &mut agent.pairing;
    world.pair_and_keep(&Machine::new(2, "desktop")).await;
    assert_eq!(world.refusal_code(), "token-used");
}

#[then("the agent pins the hub's key, its certificate and its recovery key")]
async fn pins_the_hub(agent: &mut Agent) {
    let world = &agent.pairing;
    let first = world.first.as_ref().expect("the agent");
    let pin = first.identity.pin().await.unwrap().expect("a pin");
    let hub = world.hub();
    assert_eq!(pin.hub_key, *hub.keys.key());
    assert_eq!(pin.recovery_key, *hub.keys.recovery_key());
    assert_eq!(pin.tls, world.token.as_ref().unwrap().tls());
}

#[then(regex = r"^the pairing is refused (?:as|because) (.+)$")]
fn refused(agent: &mut Agent, reason: String) {
    let code = match reason.as_str() {
        "expired" => "token-expired",
        "revoked" => "token-revoked",
        "the hostname is taken" => "hostname-taken",
        "the ID belongs to another key" => "machine-key-mismatch",
        "the hub's key isn't the token's" => "hub-key-mismatch",
        "too many agents wait for approval" => "pending-limit",
        "the hub removed the agent" => "machine-removed",
        "the hub removed the agent's key" => "machine-key-removed",
        other => panic!("no refusal is named {other:?}"),
    };
    assert_eq!(agent.pairing.refusal_code(), code);
}

#[then("the hub lists no agent")]
async fn no_agent(agent: &mut Agent) {
    assert!(agent.pairing.agents().await.is_empty());
}

#[then("the hub lists no unused token")]
async fn no_unused_token(agent: &mut Agent) {
    let hub = agent.pairing.hub();
    let unused = hub.registry.unused_tokens(hub.clock.now()).await;
    assert_eq!(unused.expect("the unused tokens"), Vec::new());
}

#[then("the hub answers it as before and lists one agent")]
async fn answered_again(agent: &mut Agent) {
    let world = &agent.pairing;
    assert!(matches!(world.outcome, Some(Ok(_))), "{:?}", world.outcome);
    assert_eq!(world.agents().await.len(), 1);
}

#[then("the refusal names the agent that holds it")]
fn names_the_holder(agent: &mut Agent) {
    let world = &agent.pairing;
    let first = world.first.as_ref().expect("the holder");
    let Some(Err(AgentPairingError::Refused(refused))) = &world.outcome else {
        panic!("{:?}", world.outcome);
    };
    let holder = refused.holder.as_ref().expect("a holder");
    assert_eq!(holder.hostname, first.hostname);
}

#[then("the hub lists both agents")]
async fn both_listed(agent: &mut Agent) {
    assert_eq!(agent.pairing.agents().await.len(), 2);
}

#[then("the hub lists it as waiting for approval")]
async fn second_listed_pending(agent: &mut Agent) {
    let listed = agent.pairing.second_listed().await;
    assert!(matches!(listed.record.status, AgentStatus::Pending { .. }));
}

#[then(expr = "the hub says the name looks like {string}")]
async fn looks_like(agent: &mut Agent, hostname: String) {
    let world = &agent.pairing;
    let first = world.first.as_ref().expect("the first agent");
    let looks_like = world.second_listed().await.looks_like.expect("a lookalike");
    assert_eq!(looks_like.hostname.as_str(), hostname);
    assert_eq!(looks_like.agent_id, first.agent_id);
}

#[then("the hub says the name looks like no other")]
async fn looks_like_no_other(agent: &mut Agent) {
    let listed = agent.pairing.second_listed().await;
    assert_eq!(listed.looks_like, None);
}

#[then("the agent stops because the hub's key isn't the token's")]
fn stops_on_another_key(agent: &mut Agent) {
    let outcome = agent.pairing.outcome.as_ref().expect("a pairing");
    assert_eq!(outcome, &Err(AgentPairingError::HubKeyMismatch));
}

#[then("the agent sent nothing signed with the token")]
fn sent_nothing(agent: &mut Agent) {
    assert!(!agent.pairing.sent_pair.load(Ordering::SeqCst));
}

#[then("the agent pins no hub")]
async fn pins_nothing(agent: &mut Agent) {
    let first = agent.pairing.first.as_ref().expect("the agent");
    assert_eq!(first.identity.pin().await.unwrap(), None);
}

#[then("the token is still unused")]
async fn still_unused(agent: &mut Agent) {
    let world = &agent.pairing;
    let token = world.token.as_ref().expect("a token");
    let key = FakeSigning.public_key(token.pairing_seed()).unwrap();
    let hub = world.hub();
    let unused = hub.registry.unused_tokens(hub.clock.now()).await.unwrap();
    assert!(unused.iter().any(|kept| kept.pairing_key == key));
}

#[then("the agent stops because the address would show the token to the network")]
fn stops_on_plain(agent: &mut Agent) {
    assert_eq!(
        agent.pairing.failure,
        Some(PairFailure::Route(RouteRefused::PlainOffLoopback))
    );
}

#[then("the agent stops because the hub can't be reached")]
fn stops_unreached(agent: &mut Agent) {
    let failure = agent.pairing.failure.as_ref();
    assert!(
        matches!(
            failure,
            Some(PairFailure::Link(LinkError::Unreachable { .. }))
        ),
        "{failure:?}"
    );
}

#[then("the agent connected to nothing")]
fn connected_nowhere(agent: &mut Agent) {
    let connector = agent.pairing.connector.as_ref().expect("a connector");
    assert_eq!(connector.routes(), Vec::new());
}

#[when(expr = "the same agent pairs with the token under the hostname {string}")]
async fn pairs_under_another_hostname(agent: &mut Agent, hostname: String) {
    let world = &mut agent.pairing;
    let first = world.first.clone().expect("the first agent");
    let machine = Machine {
        hostname: Hostname::parse(&hostname).unwrap(),
        ..first
    };
    world.pair_and_keep(&machine).await;
}

#[then(expr = "the agent is told the hub holds it under {string}")]
fn told_the_held_hostname(agent: &mut Agent, hostname: String) {
    let Some(Ok(paired)) = &agent.pairing.outcome else {
        panic!("{:?}", agent.pairing.outcome);
    };
    assert_eq!(
        paired.held_as.as_ref().map(Hostname::as_str),
        Some(hostname.as_str())
    );
}

#[then(expr = "the hub lists one agent, under the hostname {string}")]
async fn lists_one_under(agent: &mut Agent, hostname: String) {
    let agents = agent.pairing.agents().await;
    let [listed] = agents.as_slice() else {
        panic!("one agent: {agents:?}");
    };
    assert_eq!(listed.hostname.as_str(), hostname);
}
