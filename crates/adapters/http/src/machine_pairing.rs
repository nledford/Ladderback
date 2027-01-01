//! This machine's pairing from its own page (§16, decisions 120, 121 and
//! 193): `POST /api/v1/pairing/token` reads a pasted token and answers the
//! hub it names before anything is sent, `POST /api/v1/pairing` pairs with
//! it once the person confirmed, and `GET /api/v1/pairing/machine` says how
//! the pairing stands, so the page shows it after a reload. The routes
//! aren't in the API tokens' scope table, so only a session (or anyone on
//! loopback, with sign-in off) reaches them, and the request checks hold
//! them to the page's own origin. The token goes in the body only, never
//! the address, and nothing here logs it (I4). A daemon that can't pair
//! from its page, as one serving as a hub, answers them as it does any
//! unknown path.

use api::{ErrorCode, MsgArg};
use app::pairing::{NotAHostname, PageAsk, PageRefused, Refusal, Unpaired, paired_shown};
use axum::extract::{Request, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use domain::access::step_up::StepUpConfirmation;
use domain::fleet::{PairingToken, TokenRefused};

use crate::AppState;

/// `routes` with this machine's pairing from its page.
pub(crate) fn routes(routes: axum::Router<AppState>) -> axum::Router<AppState> {
    routes
        .route(
            api::PAIRING_PATH,
            axum::routing::get(crate::read_pairing).post(pair),
        )
        .route(api::PAIRING_TOKEN_PATH, axum::routing::post(read_token))
        .route(api::MACHINE_PAIRING_PATH, axum::routing::get(read_machine))
}

/// How this machine's pairing stands, as its page shows it, a
/// [`api::MachinePairingDto`].
async fn read_machine(State(state): State<AppState>) -> Response {
    match state.pairing.machine().await {
        Ok(Some(pairing)) => (StatusCode::OK, axum::Json(pairing)).into_response(),
        Ok(None) => crate::refused(StatusCode::NOT_FOUND, ErrorCode::RouteUnknown),
        Err(error) => {
            log::error!("could not read this machine's pin of its hub: {error:?}");
            crate::unavailable(ErrorCode::Unknown, Vec::new(), None)
        }
    }
}

/// The hub a [`api::PairingTokenTextDto`]'s token names, what pairing
/// changes on this machine, and the default consent offered, as a
/// [`api::PairingTokenReadDto`], once this machine would pair with it.
async fn read_token(State(state): State<AppState>, request: Request) -> Response {
    let Some(page) = state.pairing.page() else {
        return crate::refused(StatusCode::NOT_FOUND, ErrorCode::RouteUnknown);
    };
    let Some(body) = body_of(request).await else {
        return crate::refused(StatusCode::BAD_REQUEST, ErrorCode::InvalidBody);
    };
    let Ok(api::PairingTokenTextDto { token }) = serde_json::from_slice(&body) else {
        return crate::refused(StatusCode::BAD_REQUEST, ErrorCode::InvalidBody);
    };
    let token = match PairingToken::parse_pasted(&token) {
        Ok(token) => token,
        Err(refused) => return token_refusal(refused),
    };
    match page.read(&token).await {
        Ok(read) => (StatusCode::OK, axum::Json(read)).into_response(),
        Err(unpaired) => unpaired_refusal(unpaired),
    }
}

/// This machine paired by a [`api::PairWithHubDto`], answered 201 with a
/// [`api::MachinePairedDto`].
async fn pair(State(state): State<AppState>, request: Request) -> Response {
    let Some(page) = state.pairing.page() else {
        return crate::refused(StatusCode::NOT_FOUND, ErrorCode::RouteUnknown);
    };
    let peer = match crate::hub_pages::peer_of(&request) {
        Ok(peer) => peer,
        Err(refused) => return *refused,
    };
    let beyond_loopback = crate::hub_pages::beyond_loopback(request.headers(), peer);
    let Some(body) = body_of(request).await else {
        return crate::refused(StatusCode::BAD_REQUEST, ErrorCode::InvalidBody);
    };
    let Ok(api::PairWithHubDto {
        token,
        confirmation,
        consent,
    }) = serde_json::from_slice(&body)
    else {
        return crate::refused(StatusCode::BAD_REQUEST, ErrorCode::InvalidBody);
    };
    let token = match PairingToken::parse_pasted(&token) {
        Ok(token) => token,
        Err(refused) => return token_refusal(refused),
    };
    let ask = PageAsk {
        token,
        peer,
        beyond_loopback,
        // Checked after the sign-in rule: beyond loopback with sign-in off,
        // no confirmation helps.
        confirmation: StepUpConfirmation::parse(confirmation).ok(),
        consent,
    };
    // Run on its own task: a browser that goes away midway, as on a
    // reload, drops this request, and by then the hub may have the token,
    // so the pairing goes on to its end and the page reads it after.
    let page = std::sync::Arc::clone(page);
    match tokio::spawn(async move { page.pair(ask).await }).await {
        Ok(Ok(paired)) => (StatusCode::CREATED, axum::Json(paired_shown(&paired))).into_response(),
        Ok(Err(refused)) => page_refusal(refused),
        Err(stopped) => {
            log::error!("the pairing from the page stopped before its end: {stopped}");
            crate::refused(StatusCode::INTERNAL_SERVER_ERROR, ErrorCode::InternalError)
        }
    }
}

/// The request's body. The body limit has already read it, bounded by the
/// API's limit (`body_limit`), so this only takes the bytes it holds.
async fn body_of(request: Request) -> Option<axum::body::Bytes> {
    axum::body::to_bytes(request.into_body(), usize::MAX)
        .await
        .ok()
}

/// A pasted text that isn't a token this build reads.
fn token_refusal(refused: TokenRefused) -> Response {
    let code = match refused {
        TokenRefused::Malformed => ErrorCode::TokenMalformed,
        TokenRefused::Unsupported => ErrorCode::TokenUnsupported,
    };
    crate::refused(StatusCode::BAD_REQUEST, code)
}

/// The answer to a pairing the page asked for that didn't pair.
fn page_refusal(refused: PageRefused) -> Response {
    match refused {
        PageRefused::NeedsSignIn => {
            crate::refused(StatusCode::FORBIDDEN, ErrorCode::PairingNeedsSignIn)
        }
        PageRefused::StepUpFailed => crate::refused(StatusCode::FORBIDDEN, ErrorCode::StepUpFailed),
        PageRefused::StepUpWait { seconds } => crate::sign_in::wait_refused(seconds),
        PageRefused::StepUpUnavailable(detail) => {
            // The platform's words name files of the data folder: the log
            // keeps them for whoever runs the daemon, not for whoever asked.
            log::warn!("the admin password could not be checked: {detail}");
            crate::unavailable(ErrorCode::SignInUnavailable, Vec::new(), None)
        }
        PageRefused::NoMachineId(detail) => {
            log::error!("the machine ID could not be read or made: {detail}");
            crate::unavailable(ErrorCode::Unknown, Vec::new(), None)
        }
        PageRefused::NotAHostname(NotAHostname(name)) => crate::refused_with(
            StatusCode::CONFLICT,
            ErrorCode::HostnameUnusable,
            vec![("name", MsgArg::Text(name))],
        ),
        PageRefused::Unpaired(unpaired) => unpaired_refusal(unpaired),
    }
}

/// A pairing that failed, as `pair` says it.
fn unpaired_refusal(unpaired: Unpaired) -> Response {
    match unpaired {
        Unpaired::KeyFileExposed { file, mode } => crate::unavailable(
            ErrorCode::KeyFileExposed,
            vec![
                ("file", MsgArg::Text(file.to_string())),
                ("mode", MsgArg::Text(format!("{mode:04o}"))),
            ],
            None,
        ),
        // This machine's own failure, not a gateway's: its detail names
        // what the daemon holds, so the log keeps it for whoever runs the
        // daemon, not for whoever asked.
        Unpaired::Refused(Refusal {
            code: ErrorCode::Unknown,
            detail,
            ..
        }) => {
            log::error!(
                "the pairing from the page failed on this machine: {}",
                detail.as_deref().unwrap_or("no detail")
            );
            crate::unavailable(ErrorCode::Unknown, Vec::new(), None)
        }
        Unpaired::Refused(Refusal { code, args, detail }) => {
            let status = match code {
                // This machine's own state refuses it, before anything
                // is sent (#2214), or after its request reached the hub,
                // before it wrote its pin (#2215): no failure at the hub.
                ErrorCode::PinnedToAnotherHub
                | ErrorCode::PairMaintenanceDeleting
                | ErrorCode::PairUnderway
                | ErrorCode::PairStoppedAfterSending => StatusCode::CONFLICT,
                ErrorCode::PairMaintenanceUnreadable | ErrorCode::PairStoppedUnreadable => {
                    StatusCode::SERVICE_UNAVAILABLE
                }
                ErrorCode::PlainAddress => StatusCode::BAD_REQUEST,
                _ => StatusCode::BAD_GATEWAY,
            };
            crate::refused_detailed(status, code, args, detail)
        }
    }
}

#[cfg(test)]
mod tests;
