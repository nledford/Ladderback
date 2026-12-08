//! The hub's recovery mode, which the page reads and a person ends
//! (decision 137; #2075).

use api::ErrorCode;
use app::pairing::RecoveryAsk;
use axum::extract::{Request, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use domain::access::step_up::StepUpConfirmation;

use super::tokens::ask_refusal;
use super::{beyond_loopback, hub_refusal, not_a_hub, pairing_of, peer_of};
use crate::AppState;

/// Whether the hub is in recovery mode, as a [`api::HubRecoveryDto`]: the
/// Machines tab shows its notice while it is, and, when only the recovery
/// handover ends it, says so and offers no confirmation (decision 137).
/// It says how long the hub's recovery hold still runs, too (decision 185).
pub(super) async fn recovery(State(state): State<AppState>) -> Response {
    use app::recovery_hold::HoldStanding;

    let Some(pairing) = pairing_of(&state) else {
        return not_a_hub();
    };
    match pairing.recovering().await {
        Ok(recovering) => {
            let hold = pairing.hold();
            axum::Json(api::HubRecoveryDto {
                recovering,
                needs_handover: pairing.needs_handover(),
                // The hold counts whole seconds run, so what is left is
                // whole seconds too.
                hold_seconds_left: match hold {
                    HoldStanding::Running { left } => Some(left.as_secs().unsigned_abs()),
                    HoldStanding::None | HoldStanding::Unreadable => None,
                },
                hold_unreadable: hold == HoldStanding::Unreadable,
            })
            .into_response()
        }
        Err(error) => hub_refusal(&error),
    }
}

/// Recovery mode ended, once the step-up the [`api::EndRecoveryDto`] holds
/// confirms a person's word that the old hub is stopped or gone: answered
/// `204` whether or not the hub was in recovery mode (decision 137).
pub(super) async fn end_recovery(State(state): State<AppState>, request: Request) -> Response {
    let Some(pairing) = pairing_of(&state) else {
        return not_a_hub();
    };
    let peer = match peer_of(&request) {
        Ok(peer) => peer,
        Err(refused) => return *refused,
    };
    let beyond = beyond_loopback(request.headers(), peer);
    // Bounded by the API's body limit, as a token's ask is.
    let Ok(body) = axum::body::to_bytes(request.into_body(), usize::MAX).await else {
        return crate::refused(StatusCode::BAD_REQUEST, ErrorCode::InvalidBody);
    };
    let Ok(api::EndRecoveryDto { confirmation }) = serde_json::from_slice(&body) else {
        return crate::refused(StatusCode::BAD_REQUEST, ErrorCode::InvalidBody);
    };
    let ask = RecoveryAsk {
        peer,
        beyond_loopback: beyond,
        confirmation: StepUpConfirmation::parse(confirmation).ok(),
    };
    match pairing.end_recovery_asked(ask).await {
        // On another machine than its data folder records, only the
        // recovery handover ends recovery mode (decision 137).
        Ok(app::ownership::RecoveryEnd::NeedsHandover) => {
            crate::refused(StatusCode::CONFLICT, ErrorCode::RecoveryNeedsHandover)
        }
        Ok(_) => StatusCode::NO_CONTENT.into_response(),
        Err(refused) => ask_refusal(refused),
    }
}
