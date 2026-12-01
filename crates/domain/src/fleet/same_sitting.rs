//! Same-sitting approval (§16, decision 193, answer 1, amending decision
//! 120, "Who may make a token, approve or re-key"): the step-up that made a
//! pairing token on the hub's page also stands for the approval of the
//! machine that pairs with that token, in the same session, before the
//! token lapses, once. The person still compares the machine's fingerprint
//! and presses Approve; only the second password goes.

use jiff::Timestamp;

use super::keys::PublicKey;
use super::registry::TokenRecord;
use crate::AgentId;
use crate::access::SessionDigest;

/// What one token's step-up still stands for: the session that made it,
/// the token, when the token lapses, and the machine that paired with it,
/// once one has.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Sitting {
    session: SessionDigest,
    pairing_key: PublicKey,
    lapses_at: Timestamp,
    machine: Option<(AgentId, PublicKey)>,
}

/// The approvals the hub's tokens' step-ups still stand for. A token made
/// with sign-in off has none: no session made it, and the hub key's
/// fingerprint is asked for each approval as before.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SameSittings {
    sittings: Vec<Sitting>,
}

impl SameSittings {
    /// The step-up of `session` made `token` at `now`: the approval of the
    /// machine that pairs with it is that step-up's too, until the token
    /// lapses. What lapsed by `now` is let go, so the hub keeps no more
    /// than the tokens that live.
    pub fn made(&mut self, session: SessionDigest, token: &TokenRecord, now: Timestamp) {
        let _ = (session, token, now);
        todo!()
    }

    /// The agent `agent_id` with `agent_key` paired with the token whose
    /// pairing key is `pairing_key`: that token's step-up approves that
    /// agent with that key alone. The first pairing on a token is kept, and
    /// one again on it changes nothing.
    pub fn paired(&mut self, pairing_key: &PublicKey, agent_id: AgentId, agent_key: PublicKey) {
        let _ = (pairing_key, agent_id, agent_key);
        todo!()
    }

    /// Whether the step-up of a token made by `session` approves the agent
    /// `agent_id` with `agent_key` at `now`: the agent paired with that
    /// token, and the token hasn't lapsed. A sitting that does is spent, so
    /// it approves once; what lapsed by `now` is let go.
    pub fn take(
        &mut self,
        session: &SessionDigest,
        agent_id: AgentId,
        agent_key: &PublicKey,
        now: Timestamp,
    ) -> bool {
        let _ = (session, agent_id, agent_key, now);
        todo!()
    }
}

#[cfg(test)]
mod tests;
