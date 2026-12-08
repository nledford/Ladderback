//! The hub's Recovery Kit: its state, opening it, its Download, and its
//! confirmation (decisions 120 and 121; #2075).
//!
//! The Recovery Kit and its confirmation are a session's only too, under
//! the kit's rules: sign-in on, and a connection that may carry the seed.
//! Opening the kit and confirming it each take a step-up of their own; the
//! kit's Download is covered by the step-up that opened it, for a while.

use api::ErrorCode;
use app::pairing::{
    HubPairingError, KitAsk, KitAskRefused, KitConfirmRefused, KitConfirmation, KitDownload,
    KitGroupAsk, KitShown, TokenAskRefused,
};
use app::ports::KitViewsError;
use axum::extract::{Request, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use domain::access::step_up::StepUpConfirmation;
use domain::fleet::{KitView, KitViewer, KitWay, SEED_GROUPS, TypedGroup};

use super::tokens::ask_refusal;
use super::{beyond_loopback, not_a_hub, pairing_of, peer_of, session_of};
use crate::AppState;

/// The Recovery Kit for an [`api::OpenRecoveryKitDto`], answered with a
/// [`api::RecoveryKitDto`] (decisions 120 and 121, "The Recovery Kit"),
/// only over a connection [`kit_protected`] allows.
pub(super) async fn recovery_kit(State(state): State<AppState>, request: Request) -> Response {
    let Some(pairing) = pairing_of(&state) else {
        return not_a_hub();
    };
    let peer = match peer_of(&request) {
        Ok(peer) => peer,
        Err(refused) => return *refused,
    };
    let beyond = beyond_loopback(request.headers(), peer);
    let protected = kit_protected(&request, beyond);
    let session = session_of(&request);
    // Bounded by the API's body limit, as a token's ask is.
    let Ok(body) = axum::body::to_bytes(request.into_body(), usize::MAX).await else {
        return crate::refused(StatusCode::BAD_REQUEST, ErrorCode::InvalidBody);
    };
    let Ok(api::OpenRecoveryKitDto { confirmation }) = serde_json::from_slice(&body) else {
        return crate::refused(StatusCode::BAD_REQUEST, ErrorCode::InvalidBody);
    };
    let ask = KitAsk {
        peer,
        beyond_loopback: beyond,
        hybrid: protected,
        confirmation: StepUpConfirmation::parse(confirmation).ok(),
        session,
    };
    match pairing.recovery_kit_asked(ask).await {
        // These copies of the seed, and the body serde writes, aren't wiped
        // when dropped: only `SeedText` is (I4).
        Ok(kit) => axum::Json(api::RecoveryKitDto {
            seed: kit.seed.groups().map(str::to_owned).collect(),
            recovery_key: kit.recovery_key.to_string(),
            hub_key: kit.hub_key.to_string(),
            made_at: kit.made_at.to_string(),
            recovery_number: kit.recovery_number,
        })
        .into_response(),
        Err(refused) => kit_ask_refusal(refused),
    }
}

/// How the kit stands for the page that asks, answered with a
/// [`api::RecoveryKitStateDto`] that holds none of the seed (I4): whether
/// the page may show and confirm it over this connection, and its last view.
pub(super) async fn kit_state(State(state): State<AppState>, request: Request) -> Response {
    let Some(pairing) = pairing_of(&state) else {
        return not_a_hub();
    };
    let peer = match peer_of(&request) {
        Ok(peer) => peer,
        Err(refused) => return *refused,
    };
    let beyond = beyond_loopback(request.headers(), peer);
    match pairing
        .recovery_kit_state(kit_protected(&request, beyond))
        .await
    {
        Ok(kit) => axum::Json(api::RecoveryKitStateDto {
            shown: match kit.shown {
                KitShown::Here => api::KitShownDto::Here,
                KitShown::SignInOff => api::KitShownDto::SignInOff,
                KitShown::Connection => api::KitShownDto::Connection,
                KitShown::Lapsed => api::KitShownDto::Lapsed,
                KitShown::Confirmed => api::KitShownDto::Confirmed,
            },
            confirms: kit.confirms,
            last_view: kit.last_view.as_ref().map(kit_view_dto),
            views_damaged: kit.views_damaged,
        })
        .into_response(),
        Err(error) => kit_refusal(&error),
    }
}

/// Whether `request`, from beyond loopback or not as `beyond` says, came
/// over a connection the kit may cross: one over the built-in TLS only
/// when it negotiated the hybrid key exchange. Without it, a request from
/// beyond loopback, as through a proxy on this machine, only from a page
/// served over HTTPS, so the seed never crosses plain HTTP; on loopback it
/// stays on this machine. A session's request is judged by its session,
/// signed in from a page served over HTTPS or not, whose `Secure` cookie a
/// browser sends over HTTPS alone: the state's GET carries no `Origin`, so
/// the kit's reads and asks are judged alike. Without a session, only with
/// sign-in off, by the request's `Origin`.
fn kit_protected(request: &Request, beyond: bool) -> bool {
    if let Some(tls) = request.extensions().get::<crate::BuiltInTls>() {
        return tls.exporter.is_some();
    }
    !beyond
        || match request.extensions().get::<crate::sign_in::SessionOf>() {
            Some(session) => session.secure,
            None => crate::sign_in::over_https(request.headers()),
        }
}

/// The answer to a refused kit, or a refused ask of its confirmation.
fn kit_ask_refusal(refused: KitAskRefused) -> Response {
    match refused {
        KitAskRefused::CommandOnly => {
            crate::refused(StatusCode::FORBIDDEN, ErrorCode::KitCommandOnly)
        }
        KitAskRefused::NoSeed => crate::refused(StatusCode::GONE, ErrorCode::RecoveryKitConfirmed),
        KitAskRefused::Asked(TokenAskRefused::Hub(error)) => kit_refusal(&error),
        KitAskRefused::Asked(refused) => ask_refusal(refused),
        KitAskRefused::NotOpened => {
            crate::refused(StatusCode::FORBIDDEN, ErrorCode::RecoveryKitNotOpen)
        }
    }
}

/// The kit's Download, recorded as a view of the kit and answered `204 No
/// Content`, with none of the seed: the page then makes the file from the
/// kit it shows (decision 121, "The Recovery Kit"). No file is sent, so
/// the answer has no `Content-Disposition`. It asks for no password: the
/// step-up that opened the kit covers it in that session, for a while.
pub(super) async fn kit_download(State(state): State<AppState>, request: Request) -> Response {
    let Some(pairing) = pairing_of(&state) else {
        return not_a_hub();
    };
    let peer = match peer_of(&request) {
        Ok(peer) => peer,
        Err(refused) => return *refused,
    };
    let beyond = beyond_loopback(request.headers(), peer);
    let ask = KitDownload {
        peer,
        hybrid: kit_protected(&request, beyond),
        session: session_of(&request),
    };
    match pairing.recovery_kit_downloaded(ask).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(refused) => kit_ask_refusal(refused),
    }
}

/// The group of the seed the kit's confirmation asks for, answered with a
/// [`api::KitGroupDto`] that holds its number alone (decision 120, "The
/// recovery key"). The hub picks it and keeps it for the session, so the
/// confirmation never names which group it checks. It is refused under
/// the kit's rules, but not after the 7 days, since it shows no seed.
pub(super) async fn kit_group(State(state): State<AppState>, request: Request) -> Response {
    let Some(pairing) = pairing_of(&state) else {
        return not_a_hub();
    };
    let peer = match peer_of(&request) {
        Ok(peer) => peer,
        Err(refused) => return *refused,
    };
    let beyond = beyond_loopback(request.headers(), peer);
    let ask = KitGroupAsk {
        hybrid: kit_protected(&request, beyond),
        session: session_of(&request),
    };
    match pairing.kit_group_asked(ask).await {
        Ok(group) => axum::Json(api::KitGroupDto {
            group: group.number(),
            groups: u8::try_from(SEED_GROUPS).unwrap_or(u8::MAX),
        })
        .into_response(),
        Err(refused) => kit_ask_refusal(refused),
    }
}

/// The kit confirmed by the [`api::ConfirmRecoveryKitDto`]: the group its
/// session was asked for, typed back, with the admin password entered
/// again, whatever step-up opened the kit. Answered `204 No Content` once
/// the hub deleted its copy of the seed; a wrong group deletes nothing and
/// counts against the address's sign-in waits.
pub(super) async fn confirm_kit(State(state): State<AppState>, request: Request) -> Response {
    let Some(pairing) = pairing_of(&state) else {
        return not_a_hub();
    };
    let peer = match peer_of(&request) {
        Ok(peer) => peer,
        Err(refused) => return *refused,
    };
    let beyond = beyond_loopback(request.headers(), peer);
    let hybrid = kit_protected(&request, beyond);
    let session = session_of(&request);
    // Bounded by the API's body limit, as a token's ask is.
    let Ok(body) = axum::body::to_bytes(request.into_body(), usize::MAX).await else {
        return crate::refused(StatusCode::BAD_REQUEST, ErrorCode::InvalidBody);
    };
    let Ok(api::ConfirmRecoveryKitDto {
        confirmation,
        group,
    }) = serde_json::from_slice(&body)
    else {
        return crate::refused(StatusCode::BAD_REQUEST, ErrorCode::InvalidBody);
    };
    let confirmation = KitConfirmation {
        peer,
        hybrid,
        session,
        confirmation: StepUpConfirmation::parse(confirmation).ok(),
        group: TypedGroup::parse(group),
    };
    match pairing.recovery_kit_confirmed(confirmation).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(KitConfirmRefused::Kit(refused)) => kit_ask_refusal(refused),
        Err(KitConfirmRefused::NotAsked) => {
            crate::refused(StatusCode::CONFLICT, ErrorCode::RecoveryKitGroupLapsed)
        }
        Err(KitConfirmRefused::WrongGroup) => {
            crate::refused(StatusCode::FORBIDDEN, ErrorCode::RecoveryKitGroupWrong)
        }
    }
}

/// What kept the hub from showing or confirming the kit. A damaged file
/// of views is the person's to move aside, so the page says so; the rest
/// is told in the daemon's log.
fn kit_refusal(error: &HubPairingError) -> Response {
    if let HubPairingError::KitViews(KitViewsError::Damaged) = error {
        log::error!(
            "the hub didn't show or confirm the Recovery Kit: the file hub-recovery-kit-views in its data folder holds no views; move it aside"
        );
        return crate::unavailable(ErrorCode::RecoveryKitViewsDamaged, Vec::new(), None);
    }
    log::error!("the hub couldn't show or confirm the Recovery Kit: {error:?}");
    crate::unavailable(ErrorCode::HubUnavailable, Vec::new(), None)
}

/// A view of the kit as Settings reads it: how, when, by which
/// operating-system user for the command, and from which address.
pub(super) fn kit_view_dto(view: &KitView) -> api::KitViewDto {
    api::KitViewDto {
        way: match view.way {
            KitWay::Page => api::KitWayDto::Page,
            KitWay::Download => api::KitWayDto::Download,
            KitWay::Command => api::KitWayDto::Command,
        },
        at: view.at.to_string(),
        user: match &view.viewer {
            KitViewer::Admin => None,
            KitViewer::OsUser(user) => Some(user.as_str().to_owned()),
        },
        peer: view.peer.map(|peer| peer.to_string()),
    }
}
