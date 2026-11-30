//! The Machines tab's unused pairing tokens on a hub (decision 193): the
//! list as the page last read it, or the copy taken when the reader paused
//! live updates (A3), how many changes wait, when the list is asked to be
//! read again, and which refusal of a revoke drops its row. Decided here, on
//! the host; `settings/pairing_tokens.rs` reads the list and draws it, and
//! `settings/machines.rs` pauses and resumes it with the machines' tables.
//!
//! As the machines' tables do (`machines_list.rs`), the page goes on reading
//! the list while it is paused and shows the copy; resuming drops the copy,
//! so the latest list shows at once.

use api::{ErrorCode, UnusedPairingTokenDto};
use leptos::prelude::*;

use crate::components::State;

/// The list as it was when the reader paused it.
#[derive(Clone)]
struct Held {
    tokens: Vec<UnusedPairingTokenDto>,
    state: State,
}

/// The unused tokens as the hub last listed them, whether a read has
/// answered, the copy the page shows while the reader has paused live
/// updates, and the asks to read the list again.
#[derive(Clone, Copy)]
pub(crate) struct UnusedTokens {
    /// The tokens as the hub last listed them.
    pub(crate) tokens: RwSignal<Vec<UnusedPairingTokenDto>>,
    /// Whether a read has answered.
    pub(crate) state: RwSignal<State>,
    held: RwSignal<Option<Held>>,
    asked: RwSignal<u32>,
}

impl UnusedTokens {
    pub(crate) fn new() -> Self {
        todo!("an unread list")
    }

    /// Asks for the list to be read again: a token was made or canceled on
    /// the page, the events stream opened, or a machine started waiting,
    /// which may have used a listed token.
    pub(crate) fn ask(self) {
        todo!("ask for a read")
    }

    /// How many times the list was asked to be read again, followed: what
    /// the list's reader watches.
    pub(crate) fn asks(self) -> u32 {
        todo!("the asks")
    }

    /// Holds the list as it is now. A list already paused keeps the copy it
    /// took then.
    pub(crate) fn pause(self) {
        todo!("pause")
    }

    /// Shows the latest list again.
    pub(crate) fn resume(self) {
        todo!("resume")
    }

    /// The tokens the page shows.
    pub(crate) fn shown(self) -> Signal<Vec<UnusedPairingTokenDto>> {
        todo!("the shown tokens")
    }

    /// Whether a read has answered, as the page shows it.
    pub(crate) fn shown_state(self) -> Signal<State> {
        todo!("the shown state")
    }

    /// How many changes wait for the resume: each token that came or went,
    /// and one when whether a read has answered changed. A token's time
    /// left, which every read changes, is none. None when not paused.
    pub(crate) fn pending(self) -> usize {
        todo!("the changes waiting")
    }

    /// Drops `token_id` at once, from the copy too: the revoke answers the
    /// reader's own press, so its row leaves before the review closes,
    /// paused or not.
    pub(crate) fn revoked(self, token_id: &str) {
        let _ = token_id;
        todo!("drop a revoked token")
    }
}

/// Whether the hub's refusal `code` of a revoke means the token is gone, so
/// its row goes too: a machine used it or it lapsed since the list was read.
pub(crate) fn gone_on_refusal(code: ErrorCode) -> bool {
    let _ = code;
    todo!("which refusal drops the row")
}

#[cfg(test)]
mod tests;
