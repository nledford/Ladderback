//! Same-sitting approval (§16, decision 193, answer 1, amending decision
//! 120, "Who may make a token, approve or re-key"): the step-up that made a
//! pairing token on the hub's page also stands for the approval of the
//! machine that pairs with that token, in the same session, before the
//! token lapses, once. The person still compares the machine's fingerprint
//! and presses Approve; only the second password goes.

use jiff::Timestamp;

use super::{TokenId, UNUSED_TOKEN_LIMIT};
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
    /// lapses. What lapsed by `now` is let go, and no more sittings are
    /// kept than the hub keeps unused tokens: the oldest goes first.
    pub fn made(&mut self, session: SessionDigest, token: &TokenRecord, now: Timestamp) {
        self.let_go(now);
        let over = self
            .sittings
            .len()
            .saturating_add(1)
            .saturating_sub(UNUSED_TOKEN_LIMIT);
        self.sittings.drain(..over);
        self.sittings.push(Sitting {
            session,
            pairing_key: token.pairing_key,
            lapses_at: token.expires_at,
            machine: None,
        });
    }

    /// The agent `agent_id` with `agent_key` paired with the token whose
    /// pairing key is `pairing_key`: that token's step-up approves that
    /// agent with that key alone. The first pairing on a token is kept, and
    /// one again on it changes nothing.
    pub fn paired(&mut self, pairing_key: &PublicKey, agent_id: AgentId, agent_key: PublicKey) {
        if let Some(sitting) = self
            .sittings
            .iter_mut()
            .find(|sitting| sitting.pairing_key == *pairing_key)
        {
            sitting.machine.get_or_insert((agent_id, agent_key));
        }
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
        self.let_go(now);
        let machine = Some((agent_id, *agent_key));
        let found = self
            .sittings
            .iter()
            .position(|sitting| sitting.session == *session && sitting.machine == machine);
        // Removed in place, so the sittings stay in the order they were made.
        found.map(|at| self.sittings.remove(at)).is_some()
    }

    /// The token `id` was revoked or canceled: its step-up stands for
    /// nothing, and is let go at once.
    pub fn revoked(&mut self, id: TokenId) {
        self.sittings
            .retain(|sitting| TokenId::of_pairing_key(&sitting.pairing_key) != id);
    }

    /// Lets go of every sitting whose token lapsed by `now`.
    fn let_go(&mut self, now: Timestamp) {
        self.sittings.retain(|sitting| now < sitting.lapses_at);
    }
}

#[cfg(test)]
mod tests;
