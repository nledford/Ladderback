//! The hub's key and the pairing tokens its page makes, lists and cancels
//! (§16, decisions 120, 121 and 193; #2075).

use api::ErrorCode;
use app::pairing::{MadeToken, TokenAsk, TokenAskRefused};
use axum::extract::{Path, Request, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use domain::SignedDuration;
use domain::access::step_up::StepUpConfirmation;
use domain::fleet::{
    Fingerprint, HubAddress, HubRoute, HubScheme, RouteRefused, TokenId, TokenTls,
};

use super::{beyond_loopback, hub_refusal, not_a_hub, pairing_of, peer_of, session_of};
use crate::AppState;

/// The hub key's fingerprint, and the certificate a token is offered
/// first ([`offered_first`]).
pub(super) async fn hub(State(state): State<AppState>, request: Request) -> Response {
    let Some(pairing) = pairing_of(&state) else {
        return not_a_hub();
    };
    let own = state.sync.certificate();
    let certificate = offered_first(&state.sync, &request);
    match pairing.hub_key().await {
        Ok(key) => axum::Json(api::HubDto {
            fingerprint: Fingerprint::of_key(&key).to_string(),
            certificate,
            own_certificate: own.map(|fingerprint| fingerprint.to_string()),
        })
        .into_response(),
        Err(error) => hub_refusal(&error),
    }
}

/// The certificate a token is offered first (decision 195, amending 121):
/// the hub's own only when the page came over its built-in TLS at its own
/// address, the `Host` naming one of its certificate's names and the port
/// it listens on; a certificate authority's otherwise, as through a proxy,
/// whose address can't verify a pinned token (decision 120), and while the
/// hub serves no certificate of its own.
fn offered_first(sync: &crate::SyncHub, request: &Request) -> api::TokenCertificateDto {
    let scheme = if request.extensions().get::<crate::BuiltInTls>().is_some() {
        HubScheme::Https
    } else {
        HubScheme::Http
    };
    // A request without a `Host` names its address in its request line, as
    // the request checks read it.
    let host = match request.headers().get(axum::http::header::HOST) {
        Some(host) => host.to_str().ok(),
        None => request
            .uri()
            .authority()
            .map(|authority| authority.as_str()),
    };
    let own = sync
        .own_address()
        .zip(host)
        .is_some_and(|(address, host)| address.matches(scheme, host));
    if own {
        api::TokenCertificateDto::Pinned
    } else {
        api::TokenCertificateDto::Ca
    }
}

/// A pairing token for a [`api::MakePairingTokenDto`], answered 201 with a
/// [`api::PairingTokenDto`].
pub(super) async fn make_token(State(state): State<AppState>, request: Request) -> Response {
    let Some(pairing) = pairing_of(&state) else {
        return not_a_hub();
    };
    let peer = match peer_of(&request) {
        Ok(peer) => peer,
        Err(refused) => return *refused,
    };
    let beyond = beyond_loopback(request.headers(), peer);
    let session = session_of(&request);
    // The body limit has already read the body, bounded by the API's limit
    // (`body_limit`), so this only takes the bytes it holds.
    let Ok(body) = axum::body::to_bytes(request.into_body(), usize::MAX).await else {
        return crate::refused(StatusCode::BAD_REQUEST, ErrorCode::InvalidBody);
    };
    let Ok(api::MakePairingTokenDto {
        address,
        certificate,
        life_minutes,
        confirmation,
    }) = serde_json::from_slice(&body)
    else {
        return crate::refused(StatusCode::BAD_REQUEST, ErrorCode::InvalidBody);
    };
    // A pinned token names the certificate the hub serves: one that
    // serves none has nothing to pin, so a pinned ask is no ask it reads.
    let tls = match certificate {
        api::TokenCertificateDto::Ca => TokenTls::Ca,
        api::TokenCertificateDto::Pinned => match state.sync.certificate() {
            Some(fingerprint) => TokenTls::Pinned(fingerprint),
            None => return crate::refused(StatusCode::BAD_REQUEST, ErrorCode::InvalidBody),
        },
    };
    // A pinned certificate is served over TLS: an `http://` address has
    // none to pin.
    let Ok(address) = HubAddress::parse(&address) else {
        return crate::refused(StatusCode::BAD_REQUEST, ErrorCode::HubAddressInvalid);
    };
    if matches!(tls, TokenTls::Pinned(_))
        && HubRoute::of(&address, tls) == Err(RouteRefused::Malformed)
    {
        return crate::refused(StatusCode::BAD_REQUEST, ErrorCode::HubAddressInvalid);
    }
    let ask = TokenAsk {
        address,
        tls,
        life: life_minutes.map(|minutes| SignedDuration::from_mins(i64::from(minutes))),
        peer,
        beyond_loopback: beyond,
        // Checked after the sign-in rule: beyond loopback with sign-in off,
        // no confirmation helps.
        confirmation: StepUpConfirmation::parse(confirmation).ok(),
        session,
    };
    match pairing.make_token_asked(ask).await {
        Ok(made) => (StatusCode::CREATED, axum::Json(token_dto(&made))).into_response(),
        Err(refused) => ask_refusal(refused),
    }
}

/// The answer to an ask the hub refused before doing it.
pub(super) fn ask_refusal(refused: TokenAskRefused) -> Response {
    match refused {
        TokenAskRefused::NeedsSignIn => {
            crate::refused(StatusCode::FORBIDDEN, ErrorCode::PairingNeedsSignIn)
        }
        TokenAskRefused::StepUpFailed => {
            crate::refused(StatusCode::FORBIDDEN, ErrorCode::StepUpFailed)
        }
        TokenAskRefused::StepUpWait { seconds } => crate::sign_in::wait_refused(seconds),
        TokenAskRefused::StepUpUnavailable(detail) => {
            // The platform's words name files of the data folder: the log
            // keeps them for whoever runs the daemon, not for whoever asked.
            log::warn!("the admin password could not be checked: {detail}");
            crate::unavailable(ErrorCode::SignInUnavailable, Vec::new(), None)
        }
        TokenAskRefused::Hub(error) => hub_refusal(&error),
    }
}

/// The token as the page shows it, once. Its life left is the hub's own
/// count, which the page counts down on its monotonic clock, so a browser
/// whose clock is wrong still shows it right. A plain address shows no
/// certificate, so its token names none (#1343).
fn token_dto(made: &MadeToken) -> api::PairingTokenDto {
    api::PairingTokenDto {
        token: made.token.to_text().expose().to_owned(),
        token_id: made.id.to_string(),
        fingerprint: Fingerprint::of_key(&made.hub_key).to_string(),
        address: made.token.address().as_str().to_owned(),
        expires_at: made.expires_at.to_string(),
        seconds_left: u64::try_from(made.left.as_secs()).unwrap_or(0),
        certificate: match (made.token.address().scheme(), made.token.tls()) {
            (HubScheme::Http, _) => None,
            (HubScheme::Https, TokenTls::Pinned(_)) => Some(api::TokenCertificateDto::Pinned),
            (HubScheme::Https, TokenTls::Ca) => Some(api::TokenCertificateDto::Ca),
        },
    }
}

/// The unused pairing tokens, oldest first, as a [`api::PairingTokensDto`]:
/// the page's Machines tab lists them, never their text (I4).
pub(super) async fn unused_tokens(State(state): State<AppState>) -> Response {
    let Some(pairing) = pairing_of(&state) else {
        return not_a_hub();
    };
    match pairing.unused_tokens_listed().await {
        Ok(listed) => axum::Json(api::PairingTokensDto {
            tokens: listed
                .tokens
                .iter()
                .map(|token| api::UnusedPairingTokenDto {
                    token_id: token.id().to_string(),
                    made_at: token.made_at.to_string(),
                    expires_at: token.expires_at.to_string(),
                    seconds_left: u64::try_from(
                        token.expires_at.duration_since(listed.at).as_secs(),
                    )
                    .unwrap_or(0),
                })
                .collect(),
        })
        .into_response(),
        Err(error) => hub_refusal(&error),
    }
}

/// Cancels, or revokes, the unused token `id`: 204, or 404
/// `pairing-token-unknown` when none is waiting by that ID. It only takes
/// authority away, so no step-up is asked, but beyond loopback sign-in must
/// be on (decisions 154 and 193).
pub(super) async fn cancel_token(
    State(state): State<AppState>,
    Path(id): Path<String>,
    request: Request,
) -> Response {
    let Some(pairing) = pairing_of(&state) else {
        return not_a_hub();
    };
    let peer = match peer_of(&request) {
        Ok(peer) => peer,
        Err(refused) => return *refused,
    };
    let beyond = beyond_loopback(request.headers(), peer);
    let unknown = || crate::refused(StatusCode::NOT_FOUND, ErrorCode::PairingTokenUnknown);
    let Some(id) = TokenId::parse(&id) else {
        return unknown();
    };
    match pairing.revoke_token_asked(id, beyond).await {
        Ok(true) => StatusCode::NO_CONTENT.into_response(),
        Ok(false) => unknown(),
        Err(refused) => ask_refusal(refused),
    }
}
