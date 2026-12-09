//! Events route handlers.

use std::sync::Arc;

use api::EventCursor;
use app::ports::EventSubscription;
use axum::extract::State;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::response::Response;
use domain::access::permissions::{Permission, Permissions};
use futures::StreamExt;
use serde::Deserialize;

use crate::{AppState, EVENTS_CLIENT_MAX_MESSAGE, SESSION_RECHECK, api_tokens, sign_in};

/// What a reconnecting page asks of the events stream: `after`, the last
/// position it read, as `epoch.seq`.
#[derive(Deserialize, Default)]
pub(crate) struct EventParams {
    after: Option<String>,
}

/// The live-updates WebSocket (technical design §4.4): one per tab, carrying
/// numbered [`api::UiEvent`]s. It sends nothing until an event arrives — the
/// first state comes over REST — but to a page that resumes after a position
/// the bus can no longer replay, which is told `events-resync` first
/// (decision 179); and the client is dropped when a send fails. The
/// request checks have already allowed this handshake: a foreign `Origin`
/// never reaches here. The stream ends when the session that opened it
/// does, or when the program that opened it may no longer see backups, and
/// shows a program only what its permissions allow, read again as often.
pub(crate) async fn events(
    upgrade: WebSocketUpgrade,
    State(state): State<AppState>,
    axum::extract::Query(params): axum::extract::Query<EventParams>,
    session: Option<axum::Extension<sign_in::SessionOf>>,
    token: Option<axum::Extension<api_tokens::TokenOf>>,
    granted: Option<axum::Extension<api_tokens::Granted>>,
) -> Response {
    // A position that doesn't parse is none the bus gave, so it is one of
    // no epoch, which the bus answers with a resync like any other's.
    let after = params.after.map(|after| {
        EventCursor::parse(&after).unwrap_or_else(|| EventCursor::new(String::new(), 0))
    });
    let subscription = state.events.subscribe_from(after).await;
    let shown = granted
        .as_ref()
        .map_or_else(api_tokens::every, |axum::Extension(granted)| granted.0);
    let opener = match (session, token, granted) {
        (Some(axum::Extension(session)), _, _) => Some(Opener::Session(session)),
        (None, Some(axum::Extension(token)), _) => Some(Opener::Token(token)),
        (None, None, Some(_)) => Some(Opener::AiAgent(Arc::clone(&state.without_token))),
        (None, None, None) => None,
    };
    upgrade
        .max_message_size(EVENTS_CLIENT_MAX_MESSAGE)
        .max_frame_size(EVENTS_CLIENT_MAX_MESSAGE)
        .on_upgrade(move |socket| async move {
            let from_proxy = matches!(&opener, Some(Opener::Session(session)) if session.proxy);
            let stream = forward(socket, subscription, opener, shown);
            if from_proxy {
                // The proxy can check its own session on a new handshake,
                // not on frames of a connection that is already open.
                let _ = tokio::time::timeout(std::time::Duration::from_secs(60), stream).await;
            } else {
                stream.await;
            }
        })
}

/// What opened an events stream: a session, an API token, or, with sign-in
/// off, a request marked as an AI agent's.
enum Opener {
    Session(sign_in::SessionOf),
    Token(api_tokens::TokenOf),
    AiAgent(Arc<app::without_token::WithoutToken>),
}

impl Opener {
    /// What the stream may show now: everything while the session is
    /// live; the permissions the token holds now, while it is kept (not
    /// revoked, and of the admin password kept now); what AI agents may do
    /// without a token now. `None` once there is none of these.
    async fn permissions(&self) -> Option<Permissions> {
        match self {
            Self::Session(session) => session
                .access
                .peek(&session.token)
                .map(|_| api_tokens::every()),
            Self::Token(token) => token.access.api_token_permissions(&token.grant.id).await,
            Self::AiAgent(without_token) => without_token.permissions().await.ok(),
        }
    }

    /// Whether the stream tells of the hub's machines, which only a
    /// session sees, as it alone reaches the hub's routes.
    const fn sees_machines(&self) -> bool {
        matches!(self, Self::Session(_))
    }
}

/// Reads the bus and writes each event to the client, as `shown` lets it
/// see it, until the client goes, the daemon does, or what opened the
/// stream no longer has Backups, which the events route needs. A client's
/// `Ping` is answered with a `Pong`: the events stream never waits on the
/// client, so the reply races fairly with the next event.
async fn forward(
    mut socket: WebSocket,
    subscription: EventSubscription,
    opener: Option<Opener>,
    mut shown: Permissions,
) {
    if let Some(resync) = subscription.resync {
        let Ok(text) = serde_json::to_string(&resync) else {
            return;
        };
        if socket.send(Message::Text(text.into())).await.is_err() {
            return;
        }
    }
    let mut stream = subscription.stream;
    let mut recheck = tokio::time::interval(SESSION_RECHECK);
    loop {
        tokio::select! {
            _ = recheck.tick(), if opener.is_some() => {
                if let Some(opener) = &opener {
                    match opener.permissions().await {
                        Some(now) if now.grants(Permission::Backups) => shown = now,
                        _ => break,
                    }
                }
            }
            event = stream.next() => {
                let Some(api::SequencedEvent { epoch, seq, event }) = event else { break };
                // An event that cannot be written is not retryable here: the
                // client is gone, so the connection ends rather than falling
                // behind.
                let machines = opener.as_ref().is_none_or(Opener::sees_machines);
                let Some(event) = api_tokens::event_shown(shown, machines, event) else {
                    continue;
                };
                let event = api::SequencedEvent { epoch, seq, event };
                let Ok(text) = serde_json::to_string(&event) else {
                    break;
                };
                if socket.send(Message::Text(text.into())).await.is_err() {
                    break;
                }
            }
            message = socket.recv() => {
                match message {
                    Some(Ok(Message::Ping(payload))) => {
                        if socket.send(Message::Pong(payload)).await.is_err() {
                            break;
                        }
                    }
                    Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                    Some(Ok(_)) => {}
                }
            }
        }
    }
}
