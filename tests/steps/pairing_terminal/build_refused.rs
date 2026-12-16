//! The `@e2e` scenario of `features/fleet/hub_status_from_a_terminal.feature`
//! where the machine can't read its hub's answer (#2031): a stand-in at
//! the address the machine pinned relays its connection to the real hub,
//! says the hub runs another build in the hub's `Challenge`, which the
//! hub's proof doesn't sign, and hands on the hub's answer to the
//! machine's proof as a frame of a later shape.

use std::net::SocketAddr;

use api::sync::{HubFrame, PATH};
use cucumber::{given, then};
use futures::{SinkExt as _, StreamExt as _};
use tokio::net::{TcpListener, TcpStream};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{accept_async, connect_async};

use super::hub::{restartable_port, serve_hub};
use super::{hub_address, hub_root, said};
use crate::Agent;

/// A frame of a shape this build doesn't know.
const LATER_SHAPE: &str = r#"{"type":"welcome-of-a-later-shape"}"#;

/// The stand-in's listener, which stops taking connections once the
/// scenario ends.
#[derive(Debug)]
pub(super) struct StandIn(tokio::task::JoinHandle<()>);

impl Drop for StandIn {
    fn drop(&mut self) {
        self.0.abort();
    }
}

#[given(
    expr = "the hub serves behind a stand-in that says it runs Ladderback {string} and garbles its answer to the machine's proof"
)]
async fn behind_stand_in(agent: &mut Agent, version: String) {
    let front = hub_address(agent);
    // Dropping the daemon ends it and waits for it, so its address is free
    // for the stand-in.
    agent.pairing_terminal.hub = None;
    let reservation = restartable_port();
    let listen = reservation.address().to_string();
    agent.pairing_terminal.restartable_ports.push(reservation);
    let (child, behind, log) = serve_hub(agent, hub_root(agent), &listen).await;
    agent.pairing_terminal.hub = Some(child);
    agent.pairing_terminal.hub_log = Some(log);
    let listener = TcpListener::bind(front)
        .await
        .expect("the stand-in takes the hub's old address");
    agent.pairing_terminal.stand_in =
        Some(StandIn(tokio::spawn(stand_in(listener, behind, version))));
}

/// Takes each connection on `listener` and relays it to the hub `behind`.
async fn stand_in(listener: TcpListener, behind: SocketAddr, version: String) {
    while let Ok((stream, _)) = listener.accept().await {
        tokio::spawn(relay(stream, behind, version.clone()));
    }
}

/// Relays the machine's connection on `stream` to the hub `behind`: the
/// hub's first answer, its `Challenge`, naming `version`, and each answer
/// after it as a frame of a later shape.
async fn relay(stream: TcpStream, behind: SocketAddr, version: String) {
    let Ok(mut machine) = accept_async(stream).await else {
        return;
    };
    let Ok((mut hub, _)) = connect_async(format!("ws://{behind}{PATH}")).await else {
        return;
    };
    let mut answers = 0_usize;
    loop {
        tokio::select! {
            sent = machine.next() => match sent {
                Some(Ok(message)) if !message.is_close() => {
                    if hub.send(message).await.is_err() {
                        return;
                    }
                }
                _ => return,
            },
            answered = hub.next() => {
                let message = match answered {
                    Some(Ok(Message::Text(text))) => {
                        answers += 1;
                        Message::text(if answers == 1 {
                            naming(text.as_str(), &version)
                        } else {
                            LATER_SHAPE.to_owned()
                        })
                    }
                    Some(Ok(message)) => message,
                    _ => return,
                };
                if machine.send(message).await.is_err() {
                    return;
                }
            }
        }
    }
}

/// The hub's `Challenge` in `text`, naming `version` as the hub's build.
fn naming(text: &str, version: &str) -> String {
    match HubFrame::from_text(text).expect("the hub's first answer reads") {
        HubFrame::Challenge {
            hub_nonce,
            hub_key,
            hub_handshakes,
            hub_proof,
            handovers,
            recoveries,
            reads,
            ..
        } => HubFrame::Challenge {
            reads,
            hub_nonce,
            hub_key,
            hub_handshakes,
            hub_proof,
            handovers,
            recoveries,
            hub_version: Some(version.to_owned()),
        }
        .to_text(),
        other => panic!("the hub's first answer is its Challenge: {other:?}"),
    }
}

#[then(expr = "the machine says to upgrade itself to the hub's {string}, naming its own build")]
fn says_upgrade_itself(agent: &mut Agent, hub: String) {
    let said = said(agent);
    assert!(!said.success, "{said:?}");
    assert!(
        said.stderr
            .contains(&format!("Upgrade this machine to {hub}.")),
        "{said:?}"
    );
    assert!(
        said.stderr
            .contains(&format!("Ladderback {}", env!("CARGO_PKG_VERSION"))),
        "{said:?}"
    );
}
