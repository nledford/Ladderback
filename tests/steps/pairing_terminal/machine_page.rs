//! The `@e2e` scenarios of
//! `features/fleet/pairing_from_the_machines_page.feature`: a machine's
//! daemon reading a token and pairing through the routes its own page uses
//! (`/api/v1/pairing/token`, `/api/v1/pairing`) with a real hub, and a
//! hub's daemon, which pairs with none, answering them as unknown (§16,
//! decision 193).

use cucumber::{given, then, when};

use super::hub_page::page_asks;
use super::{hub_address, hub_key_printed, token};
use crate::Agent;
use crate::blocking;
use crate::operations_steps::exchange_at;

/// The machine's daemon's answer to its own page's `method` on `path`.
async fn machine_page_asks(agent: &Agent, path: &'static str, body: String) -> (u16, String) {
    let address = agent
        .pairing_terminal
        .machine_address
        .expect("the machine's daemon serves");
    blocking(move || exchange_at(address, "POST", path, &body)).await
}

fn answer(agent: &Agent) -> &(u16, String) {
    agent
        .pairing_terminal
        .page_answer
        .as_ref()
        .expect("a page asked")
}

#[given("the hub's page made a pairing token for the address the hub serves on")]
async fn page_made_token(agent: &mut Agent) {
    let (status, body) = page_asks(agent, "GET", api::HUB_PATH, String::new()).await;
    assert_eq!(status, 200, "{body}");
    let hub: serde_json::Value =
        serde_json::from_str(&body).unwrap_or_else(|error| panic!("{error}: {body}"));
    let fingerprint = hub["fingerprint"]
        .as_str()
        .expect("the hub's key")
        .to_owned();
    let ask = serde_json::json!({
        "address": format!("http://{}", hub_address(agent)),
        "confirmation": fingerprint,
    })
    .to_string();
    let (status, body) = page_asks(agent, "POST", api::PAIRING_TOKENS_PATH, ask).await;
    assert_eq!(status, 201, "{body}");
    let made: serde_json::Value =
        serde_json::from_str(&body).unwrap_or_else(|error| panic!("{error}: {body}"));
    agent.pairing_terminal.token = Some(made["token"].as_str().expect("a token").to_owned());
    agent.pairing_terminal.hub_key = Some(fingerprint);
}

#[when("the machine's page reads the token")]
async fn page_reads(agent: &mut Agent) {
    let body = serde_json::json!({ "token": token(agent) }).to_string();
    let answer = machine_page_asks(agent, api::PAIRING_TOKEN_PATH, body).await;
    agent.pairing_terminal.page_answer = Some(answer);
}

#[when("the machine's page pairs with the token, confirming the hub's key")]
async fn page_pairs(agent: &mut Agent) {
    let body = serde_json::json!({
        "token": token(agent),
        "confirmation": hub_key_printed(agent),
        "consent": true,
    })
    .to_string();
    let answer = machine_page_asks(agent, api::PAIRING_PATH, body).await;
    agent.pairing_terminal.page_answer = Some(answer);
}

#[when("the hub's page asks to read the token as a machine's page does")]
async fn hub_page_reads(agent: &mut Agent) {
    let body = serde_json::json!({ "token": token(agent) }).to_string();
    let answer = page_asks(agent, "POST", api::PAIRING_TOKEN_PATH, body).await;
    agent.pairing_terminal.page_answer = Some(answer);
}

#[then("the machine's page shows the hub's address and the hub's key")]
fn page_shows_hub(agent: &mut Agent) {
    let (status, body) = answer(agent);
    assert_eq!(*status, 200, "{body}");
    let api::PairingTokenReadDto {
        hub: shown,
        consent_default,
        ..
    } = serde_json::from_str(body).unwrap_or_else(|error| panic!("{error}: {body}"));
    assert_eq!(shown.address, format!("http://{}", hub_address(agent)));
    assert_eq!(shown.fingerprint, hub_key_printed(agent));
    assert_eq!(shown.certificate, None);
    assert!(consent_default);
}

#[then("the machine's page says it waits for approval, with the key the hub holds for it")]
async fn page_says_waiting(agent: &mut Agent) {
    let (status, body) = answer(agent).clone();
    assert_eq!(status, 201, "{body}");
    let paired: api::MachinePairedDto =
        serde_json::from_str(&body).unwrap_or_else(|error| panic!("{error}: {body}"));
    assert!(!paired.approved, "{body}");
    assert_eq!(paired.hub.fingerprint, hub_key_printed(agent));
    let (status, listed) = page_asks(agent, "GET", api::HUB_MACHINES_PATH, String::new()).await;
    assert_eq!(status, 200, "{listed}");
    let listed: api::HubAgentsDto =
        serde_json::from_str(&listed).unwrap_or_else(|error| panic!("{error}: {listed}"));
    let [machine] = listed.machines.as_slice() else {
        panic!("one machine: {listed:?}");
    };
    assert_eq!(machine.fingerprint, paired.fingerprint);
}

// What the review of a machine waiting after a recovery sends the person
// to compare: the fingerprint the machine's own page shows, waiting, once
// the rebuilt hub has said so (decision 185).
#[then("the machine's page says it waits for approval, with the fingerprint the hub's page shows")]
async fn page_says_waiting_after_recovery(agent: &mut Agent) {
    let (status, listed) = page_asks(agent, "GET", api::HUB_MACHINES_PATH, String::new()).await;
    assert_eq!(status, 200, "{listed}");
    let listed: api::HubAgentsDto =
        serde_json::from_str(&listed).unwrap_or_else(|error| panic!("{error}: {listed}"));
    let [machine] = listed.machines.as_slice() else {
        panic!("one machine: {listed:?}");
    };
    let address = agent
        .pairing_terminal
        .machine_address
        .expect("the machine's daemon serves");
    let started = std::time::Instant::now();
    let within = super::staying_connected::SHOWN_WITHIN;
    let mut last = None;
    while started.elapsed() < within {
        let (status, body) =
            blocking(move || exchange_at(address, "GET", api::MACHINE_PAIRING_PATH, "")).await;
        assert_eq!(status, 200, "{body}");
        let pairing: api::MachinePairingDto =
            serde_json::from_str(&body).unwrap_or_else(|error| panic!("{error}: {body}"));
        // The old hub's approval stands until the rebuilt hub has answered.
        if let Some(heard) = pairing.heard.as_ref().filter(|heard| !heard.approved) {
            assert_eq!(heard.fingerprint, machine.fingerprint, "{body}");
            return;
        }
        last = Some(body);
        tokio::time::sleep(std::time::Duration::from_millis(250)).await;
    }
    panic!("the machine's page said nothing of the hub within {within:?}: {last:?}");
}

// The machine's daemon took the token in its page's requests, so its log,
// not only the hub's, holds nothing of it (I4).
#[then("the machine's log holds nothing of the token")]
fn machine_log_holds_no_token(agent: &mut Agent) {
    let log = agent
        .pairing_terminal
        .machine_log
        .as_ref()
        .expect("the machine's daemon started");
    let text = std::fs::read_to_string(log).expect("the machine's log");
    let token = token(agent);
    assert!(!text.contains(token), "{text}");
    assert!(!text.contains("ladderback_pair_"), "{text}");
}

#[then(expr = "the hub answers {int} {string}")]
fn hub_answers(agent: &mut Agent, status: u16, code: String) {
    let (got, body) = answer(agent);
    assert_eq!(*got, status, "{body}");
    let refused: serde_json::Value =
        serde_json::from_str(body).unwrap_or_else(|error| panic!("{error}: {body}"));
    assert_eq!(refused["code"], code, "{body}");
}
