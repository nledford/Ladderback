//! The connections the hub refuses because a machine's build and its own
//! don't read each other's frames (#2031): a frame that doesn't read closes
//! `version-mismatch` naming the hub's build when the machine's `Connect`
//! named another build or none, and `protocol-error` when it named the
//! hub's own. While the handshake goes on, the hub keeps the refusal of a
//! machine it registered, which its pages show, until a later connection of
//! that machine gets past the handshake or a person removes it. Kept in
//! memory only: a restart lets them go, and the next attempt sets each
//! again.

use domain::AgentId;
use domain::fleet::RefusedConnection;

use super::HubPairing;
use crate::pairing::{CloseReason, HubSession};

impl HubPairing {
    /// How the hub closes `session` on a frame whose `text` doesn't read as
    /// one: as [`Self::refused_close`] does, the `Connect`'s machine ID and
    /// build read leniently from `text` when it was the first frame.
    pub async fn unreadable(&self, session: &mut HubSession, text: &str) -> CloseReason {
        let _ = (session, text);
        todo!()
    }

    /// The connection of `agent` the hub last refused while it said who it
    /// was, until one of its connections gets past the handshake.
    pub fn refused_connection(&self, agent: AgentId) -> Option<RefusedConnection> {
        let _ = agent;
        todo!()
    }
}
