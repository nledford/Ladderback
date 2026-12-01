//! This machine's pairing from its own page (§16, decisions 120, 121 and
//! 193): `POST /api/v1/pairing/token` reads a pasted token and answers the
//! hub it names before anything is sent, and `POST /api/v1/pairing` pairs
//! with it once the person confirmed. The routes aren't in the API tokens'
//! scope table, so only a session (or anyone on loopback, with sign-in
//! off) reaches them, and the request checks hold them to the page's own
//! origin. The token goes in the body only, never the address, and nothing
//! here logs it (I4). A daemon that can't pair from its page, as one
//! serving as a hub, answers them as it does any unknown path.

use axum::extract::{Request, State};
use axum::response::Response;

use crate::AppState;

/// `routes` with this machine's pairing from its page.
pub(crate) fn routes(routes: axum::Router<AppState>) -> axum::Router<AppState> {
    routes
        .route(
            api::PAIRING_PATH,
            axum::routing::get(crate::read_pairing).post(pair),
        )
        .route(api::PAIRING_TOKEN_PATH, axum::routing::post(read_token))
}

/// The hub a [`api::PairingTokenTextDto`]'s token names, as a
/// [`api::PairedHubDto`], once this machine would pair with it.
async fn read_token(State(state): State<AppState>, request: Request) -> Response {
    let _ = (state, request);
    todo!()
}

/// This machine paired by a [`api::PairWithHubDto`], answered 201 with a
/// [`api::MachinePairedDto`].
async fn pair(State(state): State<AppState>, request: Request) -> Response {
    let _ = (state, request);
    todo!()
}

#[cfg(test)]
mod tests;
