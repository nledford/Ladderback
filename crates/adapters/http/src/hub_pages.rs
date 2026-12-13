//! The hub's own routes under `/api/v1/hub` (§16, decisions 120, 121 and
//! 193): the key its page shows, the pairing tokens the page makes, lists
//! and cancels (revoking one from the list is the same cancel), the agents
//! it lists, approves, rejects and removes, and its recovery mode, which the
//! page reads and a person ends (decision 137). A daemon not serving as a
//! hub answers them as it does any unknown path.
//!
//! Making a token, approving an agent and ending recovery mode are
//! high-impact actions: a session's only (no API token permission opens
//! them, so a token is refused before it gets here), confirmed by a fresh
//! step-up each time, and refused from beyond loopback while sign-in is off
//! (decision 120, "Who may make a token, approve or re-key"). Canceling a
//! token, rejecting or removing an agent only take authority away: a
//! session's only too, and refused beyond loopback while sign-in is off,
//! but with no step-up (decisions 154 and 193). Listing the unused tokens,
//! as listing the agents, changes nothing and needs a session alone.

mod agents;
mod commands;
mod kit;
mod machines;
mod recovery;
mod tokens;

use std::net::IpAddr;
use std::sync::Arc;

use api::ErrorCode;
use app::pairing::{HubPairing, HubPairingError};
use axum::Router;
use axum::extract::{ConnectInfo, Request};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;

use crate::AppState;

use agents::{agents, approve, approve_list, reject, remove};
#[cfg(test)]
use commands::read_refused;
use commands::{cancel_operation, operation_log, run_plan};
#[cfg(test)]
use kit::kit_view_dto;
use kit::{confirm_kit, kit_download, kit_group, kit_state, recovery_kit};
use machines::machines;
#[cfg(test)]
use machines::plans_dto;
use recovery::{end_recovery, recovery};
use tokens::{cancel_token, hub, make_token, unused_tokens};

/// The path of one pairing token the page cancels: `DELETE`.
const PAIRING_TOKEN_PATH: &str = "/api/v1/hub/pairing-tokens/{id}";

/// The path the page approves one waiting machine at: `POST`, as
/// [`api::machine_approval_path`] names it.
const MACHINE_APPROVAL_PATH: &str = "/api/v1/hub/machines/{id}/approval";

/// The path the page removes one machine at, waiting or approved: `POST`,
/// as [`api::machine_removal_path`] names it.
const MACHINE_REMOVAL_PATH: &str = "/api/v1/hub/machines/{id}/removal";

/// The path the page rejects one waiting machine at: `POST`, as
/// [`api::machine_rejection_path`] names it.
const MACHINE_REJECTION_PATH: &str = "/api/v1/hub/machines/{id}/rejection";

/// The path the page runs a plan on one machine at: `POST`, as
/// [`api::machine_runs_path`] names it.
const MACHINE_RUNS_PATH: &str = "/api/v1/hub/machines/{id}/runs";

/// The path the page cancels one machine's backup at: `POST`, as
/// [`api::machine_cancel_path`] names it.
const MACHINE_CANCEL_PATH: &str = "/api/v1/hub/machines/{id}/operations/{operation}/cancel";

/// The path the page reads a page of one machine's run's log at: `GET`, as
/// [`api::machine_operation_log_path`] names it.
const MACHINE_OPERATION_LOG_PATH: &str = "/api/v1/hub/machines/{id}/operations/{operation}/log";

/// `routes` with the hub's own.
pub(crate) fn routes(routes: Router<AppState>) -> Router<AppState> {
    routes
        .route(api::HUB_PATH, axum::routing::get(hub))
        .route(
            api::PAIRING_TOKENS_PATH,
            axum::routing::post(make_token).get(unused_tokens),
        )
        .route(PAIRING_TOKEN_PATH, axum::routing::delete(cancel_token))
        .route(api::HUB_MACHINES_PATH, axum::routing::get(agents))
        .route(api::HUB_DASHBOARD_PATH, axum::routing::get(machines))
        .route(MACHINE_APPROVAL_PATH, axum::routing::post(approve))
        .route(
            api::MACHINE_APPROVALS_PATH,
            axum::routing::post(approve_list),
        )
        .route(MACHINE_REMOVAL_PATH, axum::routing::post(remove))
        .route(MACHINE_REJECTION_PATH, axum::routing::post(reject))
        .route(MACHINE_RUNS_PATH, axum::routing::post(run_plan))
        .route(MACHINE_CANCEL_PATH, axum::routing::post(cancel_operation))
        .route(
            MACHINE_OPERATION_LOG_PATH,
            axum::routing::get(operation_log),
        )
        .route(api::HUB_RECOVERY_PATH, axum::routing::get(recovery))
        .route(
            api::HUB_RECOVERY_CONFIRMATION_PATH,
            axum::routing::post(end_recovery),
        )
        .route(
            api::HUB_RECOVERY_KIT_PATH,
            axum::routing::get(kit_state).post(recovery_kit),
        )
        .route(
            api::HUB_RECOVERY_KIT_DOWNLOAD_PATH,
            axum::routing::post(kit_download),
        )
        .route(
            api::HUB_RECOVERY_KIT_GROUP_PATH,
            axum::routing::post(kit_group),
        )
        .route(
            api::HUB_RECOVERY_KIT_CONFIRMATION_PATH,
            axum::routing::post(confirm_kit),
        )
}

/// The hub's pairing, or none when this daemon doesn't serve as a hub.
fn pairing_of(state: &AppState) -> Option<Arc<HubPairing>> {
    state.sync.pairing().cloned()
}

/// The answer a daemon not serving as a hub gives the hub's routes: the
/// one an unknown path gets.
fn not_a_hub() -> Response {
    crate::refused(StatusCode::NOT_FOUND, ErrorCode::RouteUnknown)
}

/// The connection's address: a wrong password counts in its waits, as a
/// sign-in's does. Without it, refused as a sign-in is.
pub(crate) fn peer_of(request: &Request) -> Result<IpAddr, Box<Response>> {
    match request
        .extensions()
        .get::<ConnectInfo<crate::PeerAddr>>()
        .copied()
    {
        Some(ConnectInfo(crate::PeerAddr(peer))) => Ok(peer.ip()),
        None => {
            log::error!(
                "a request that counts its connection's address came without it; the server must be served with its connect info"
            );
            Err(Box::new(crate::unavailable(
                ErrorCode::SignInUnavailable,
                Vec::new(),
                None,
            )))
        }
    }
}

/// The session that asked, with sign-in on: none with it off.
fn session_of(request: &Request) -> Option<domain::access::Token> {
    request
        .extensions()
        .get::<crate::sign_in::SessionOf>()
        .map(|session| session.token.clone())
}

/// What the hub couldn't do, by its kind; what it couldn't read or keep is
/// told in the daemon's log, not to whoever asked.
fn hub_refusal(error: &HubPairingError) -> Response {
    match error {
        HubPairingError::TokenLife => {
            crate::refused(StatusCode::BAD_REQUEST, ErrorCode::PairingTokenLife)
        }
        HubPairingError::TooManyUnusedTokens => {
            crate::refused(StatusCode::CONFLICT, ErrorCode::PairingTokenLimit)
        }
        other => {
            log::error!("the hub could not make, list or cancel a pairing token: {other:?}");
            crate::unavailable(ErrorCode::HubUnavailable, Vec::new(), None)
        }
    }
}

/// Whether a request came from beyond loopback: its `Host` isn't a loopback
/// name, or its connection's peer isn't a loopback address. A proxy on
/// this machine forwarding a remote browser shows a loopback peer, so the
/// `Host` it forwards counts too.
pub(crate) fn beyond_loopback(headers: &HeaderMap, peer: std::net::IpAddr) -> bool {
    !(peer.is_loopback() && crate::request_checks::host_is_loopback(headers))
}

#[cfg(test)]
mod tests;
