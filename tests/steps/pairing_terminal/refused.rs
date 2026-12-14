//! The `@e2e` scenario of `features/fleet/refused_connections_e2e.feature`:
//! a raw client on the real hub's `/sync/v1` names an older build in its
//! `Connect` and sends a `Proof` this build can't read, and the hub closes
//! `version-mismatch` naming its own build and shows the machine refused on
//! its page (#2031).

use std::time::Duration;

use api::sync::{AgentFrame, PATH};
use cucumber::{then, when};
use futures::{SinkExt as _, StreamExt as _};
use tokio_tungstenite::connect_async;
use tokio_tungstenite::tungstenite::Message;

use super::hub_address;
use super::hub_commands::machine_id;
use super::hub_page::page_asks;
use crate::Agent;

/// How long the hub has to answer each frame.
const WITHIN: Duration = Duration::from_secs(5);

/// A `Proof` without `machine_key`, as a build before decision 203 sends
/// it.
const PROOF_WITHOUT_KEY: &str = r#"{"type":"proof","counter":1,"machine_proof":"AAAA"}"#;

#[when(
    expr = "{string}, running Ladderback {string}, connects to the hub and sends a proof the hub can't read"
)]
async fn sends_unreadable_proof(agent: &mut Agent, hostname: String, version: String) {
    let machine = machine_id(agent, &hostname).await;
    let address = hub_address(agent);
    let (mut socket, _) = connect_async(format!("ws://{address}{PATH}"))
        .await
        .expect("the hub's sync route upgrades");
    let connect = AgentFrame::Connect {
        reads: None,
        machine_id: machine,
        machine_nonce: "A".repeat(43),
        binding_kind: 0,
        machine_version: Some(version),
    };
    socket
        .send(Message::text(connect.to_text()))
        .await
        .expect("the Connect is sent");
    let challenge = tokio::time::timeout(WITHIN, socket.next())
        .await
        .expect("the hub challenges in time");
    assert!(
        matches!(&challenge, Some(Ok(Message::Text(text))) if text.contains("\"challenge\"")),
        "{challenge:?}"
    );
    socket
        .send(Message::text(PROOF_WITHOUT_KEY))
        .await
        .expect("the proof is sent");
    let reason = loop {
        match tokio::time::timeout(WITHIN, socket.next())
            .await
            .expect("the hub closes in time")
        {
            Some(Ok(Message::Close(Some(frame)))) => break frame.reason.as_str().to_owned(),
            Some(Ok(Message::Ping(_) | Message::Pong(_))) => {}
            other => panic!("the hub didn't close with a reason: {other:?}"),
        }
    };
    agent.pairing_terminal.refused_close = Some(reason);
}

/// The hub's own build, as its close named it after `code`.
fn closed_naming(agent: &Agent, code: &str) -> String {
    let reason = agent
        .pairing_terminal
        .refused_close
        .as_deref()
        .expect("the hub closed the connection");
    reason
        .strip_prefix(code)
        .and_then(|rest| rest.strip_prefix(' '))
        .unwrap_or_else(|| panic!("closed {reason:?}, not {code:?} and a build"))
        .to_owned()
}

#[then(expr = "the hub closes that connection with {string} and its own build")]
fn closes_naming_its_build(agent: &mut Agent, code: String) {
    let hub = closed_naming(agent, &code);
    assert!(
        hub.starts_with(env!("CARGO_PKG_VERSION")),
        "the hub named {hub:?}, not its build"
    );
}

#[then(expr = "the hub's page shows {string} refused, its build {string} older than the hub's")]
async fn page_shows_refused(agent: &mut Agent, hostname: String, version: String) {
    let hub = closed_naming(agent, "version-mismatch");
    let (status, body) = page_asks(agent, "GET", api::HUB_DASHBOARD_PATH, String::new()).await;
    assert_eq!(status, 200, "{body}");
    let machines: api::HubMachinesDto =
        serde_json::from_str(&body).unwrap_or_else(|error| panic!("{error}: {body}"));
    let refused = machines
        .machines
        .into_iter()
        .find(|machine| machine.hostname == hostname)
        .unwrap_or_else(|| panic!("the hub lists no {hostname}: {body}"))
        .refused_connection
        .unwrap_or_else(|| panic!("{hostname} isn't shown refused: {body}"));
    assert_eq!(refused.machine_version.as_deref(), Some(version.as_str()));
    // The close named the hub's release; its page names its whole build.
    let shown = refused.hub_version.unwrap_or_default();
    assert!(
        shown.starts_with(hub.as_str()),
        "{shown:?} isn't of {hub:?}"
    );
    assert_eq!(refused.older, api::RefusedOlderDto::Machine);
}
