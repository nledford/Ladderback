//! A pairing token asked for, and a waiting agent approved, on the hub's
//! web page (§16, decision 121, "The hub's dialog", "Waiting for
//! approval"): high-impact actions, each confirmed by a fresh step-up every
//! time and refused beyond loopback while sign-in is off (decision 120,
//! "Who may make a token, approve or re-key"). A machine rejected or
//! removed, and an unused token revoked, only lose authority: the session
//! alone does each, refused beyond loopback while sign-in is off like the
//! rest (decisions 154 and 193).

use std::fmt;
use std::net::IpAddr;

use domain::access::Token;
use domain::access::step_up::{StepUpConfirmation, StepUpFor};
use domain::fleet::{
    AgentRecord, ApprovalRefused, ApprovalSelection, ApprovalsRefused, Fingerprint, HubAddress,
    Leaving, ListedAgent, PairingToken, PublicKey, RemovalRefused, TokenId, TokenRecord, TokenTls,
    needs_sign_in,
};
use domain::{AgentId, SignedDuration, Timestamp};

use super::{HubKeys, HubPairing, HubPairingError};
use crate::access::{StepUpRefused, confirm_step_up};
use crate::ownership::RecoveryEnd;

/// What the page asks for: a token for `address`, of `tls`'s kind, living
/// `life` or 15 minutes, confirmed by `confirmation`.
pub struct TokenAsk {
    pub address: HubAddress,
    /// The certificate the address shows: the hub's own, pinned, or one a
    /// certificate authority signed, as a proxy's is.
    pub tls: TokenTls,
    pub life: Option<SignedDuration>,
    /// The connection's address, whose sign-in waits a wrong password
    /// counts against.
    pub peer: IpAddr,
    /// Whether the request came from beyond loopback: its `Host` isn't a
    /// loopback name, or its peer isn't a loopback address.
    pub beyond_loopback: bool,
    /// The admin password with sign-in on, the hub key's fingerprint otherwise;
    /// `None` when nothing was typed, or more than any password. Never shown
    /// (I4).
    pub confirmation: Option<StepUpConfirmation>,
    /// The session that asked, with sign-in on: the approval of the machine
    /// that pairs with the token is that session's too (decision 193).
    /// Never shown (I4).
    pub session: Option<Token>,
}

impl fmt::Debug for TokenAsk {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TokenAsk")
            .field("address", &self.address)
            .field("tls", &self.tls)
            .field("life", &self.life)
            .field("beyond_loopback", &self.beyond_loopback)
            .finish_non_exhaustive()
    }
}

/// A token made for the page, shown once: its text, its token ID, the hub
/// key it carries, when it lapses, and how much of its life is left once
/// the hub has kept it, which the page counts down from.
#[derive(Clone, Debug)]
pub struct MadeToken {
    pub token: PairingToken,
    pub id: TokenId,
    pub hub_key: PublicKey,
    pub expires_at: Timestamp,
    pub left: SignedDuration,
}

/// Why no token was made. None carries the confirmation (I4).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TokenAskRefused {
    /// The request came from beyond loopback while sign-in is off: the
    /// person sets an admin password first (`pairing-needs-sign-in`).
    NeedsSignIn,
    /// The confirmation wasn't the admin password, or the hub key's fingerprint
    /// with sign-in off.
    StepUpFailed,
    /// The address's wait after failed sign-ins has `seconds` left: the
    /// password wasn't checked.
    StepUpWait { seconds: u64 },
    /// The admin password couldn't be checked: the platform's own words.
    StepUpUnavailable(String),
    /// The hub couldn't make it.
    Hub(HubPairingError),
}

impl From<HubPairingError> for TokenAskRefused {
    fn from(error: HubPairingError) -> Self {
        Self::Hub(error)
    }
}

/// What the page asks for: the agent `agent_id`, under the key
/// `agent_key` the person compared with the machine's own screen, approved,
/// confirmed by `confirmation`.
pub struct ApprovalAsk {
    pub agent_id: AgentId,
    pub agent_key: PublicKey,
    /// The connection's address, whose sign-in waits a wrong password
    /// counts against.
    pub peer: IpAddr,
    /// Whether the request came from beyond loopback.
    pub beyond_loopback: bool,
    /// As [`TokenAsk::confirmation`]. Never shown (I4). With none, the
    /// approval stands on the step-up that made the agent's token, when
    /// `session` made it (decision 193).
    pub confirmation: Option<StepUpConfirmation>,
    /// The session that asked, with sign-in on. Never shown (I4).
    pub session: Option<Token>,
}

impl fmt::Debug for ApprovalAsk {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ApprovalAsk")
            .field("agent_id", &self.agent_id)
            .field("agent_key", &self.agent_key)
            .field("peer", &self.peer)
            .field("beyond_loopback", &self.beyond_loopback)
            .finish_non_exhaustive()
    }
}

/// What the page asks for: the machines waiting after the hub's recovery
/// from its Recovery Kit that a person chose, each under the key they
/// compared, approved together or not at all, confirmed by one step-up
/// (decision 185, item 4). No token was made for any of them, so no
/// sitting stands for it: the step-up is always asked.
pub struct ApprovalsAsk {
    pub chosen: ApprovalSelection,
    /// The connection's address, whose sign-in waits a wrong password
    /// counts against.
    pub peer: IpAddr,
    /// Whether the request came from beyond loopback.
    pub beyond_loopback: bool,
    /// As [`TokenAsk::confirmation`]. Never shown (I4).
    pub confirmation: Option<StepUpConfirmation>,
}

impl fmt::Debug for ApprovalsAsk {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ApprovalsAsk")
            .field("chosen", &self.chosen)
            .field("peer", &self.peer)
            .field("beyond_loopback", &self.beyond_loopback)
            .finish_non_exhaustive()
    }
}

/// What the page asks for when a person ends recovery mode: the old hub is
/// stopped or gone (decision 137).
pub struct RecoveryAsk {
    /// The connection's address, whose sign-in waits a wrong password
    /// counts against.
    pub peer: IpAddr,
    /// Whether the request came from beyond loopback.
    pub beyond_loopback: bool,
    /// As [`TokenAsk::confirmation`]. Never shown (I4).
    pub confirmation: Option<StepUpConfirmation>,
}

impl fmt::Debug for RecoveryAsk {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RecoveryAsk")
            .field("peer", &self.peer)
            .field("beyond_loopback", &self.beyond_loopback)
            .finish_non_exhaustive()
    }
}

/// What the page asks for: the agent `agent_id`, under the key `agent_key`
/// the person saw in its row, rejected while it waits or removed, as
/// `leaving` says.
#[derive(Clone, Copy, Debug)]
pub struct RemovalAsk {
    pub agent_id: AgentId,
    pub agent_key: PublicKey,
    pub leaving: Leaving,
    /// Whether the request came from beyond loopback.
    pub beyond_loopback: bool,
}

/// Every agent the hub has registered, as [`HubPairing::agents`] lists them,
/// and when they were read: how long each has waited is counted from `at`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentsListed {
    pub agents: Vec<ListedAgent>,
    pub at: Timestamp,
}

/// The tokens unused when they were read, oldest first, as the page lists
/// them, and when that was: how long each has left is counted from `at`.
/// A token's record holds its pairing key's public half, never its seed
/// (I4).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnusedTokens {
    pub tokens: Vec<TokenRecord>,
    pub at: Timestamp,
}

impl HubPairing {
    /// The hub key every agent pins, made while no agent is registered.
    pub async fn hub_key(&self) -> Result<PublicKey, HubPairingError> {
        Ok(*self.keys().await?.key())
    }

    /// A token for `ask`, made only once its step-up is confirmed: the
    /// admin password, in the peer's sign-in waits, with sign-in on; with it
    /// off, the hub key's fingerprint, and only on loopback. Beyond loopback with
    /// sign-in off, no confirmation helps, so none is read. Of the token the
    /// hub keeps only its pairing key's public half. The password that made
    /// it also stands for the approval of the machine that pairs with it, in
    /// the session that asked, until it lapses (decision 193, answer 1).
    pub async fn make_token_asked(&self, ask: TokenAsk) -> Result<MadeToken, TokenAskRefused> {
        let keys = self
            .stepped_up(ask.beyond_loopback, ask.peer, ask.confirmation)
            .await?;
        let (token, record) = self.mint(&keys, ask.address, ask.tls, ask.life).await?;
        if let Some(session) = &ask.session {
            self.sittings()
                .made(session.digest(), &record, self.clock.now());
        }
        // Counted once the token is kept, so the time keeping it took is
        // never shown as life it has left.
        let left = self
            .clock
            .now()
            .duration_until(record.expires_at)
            .max(SignedDuration::ZERO);
        Ok(MadeToken {
            token,
            id: TokenId::of_pairing_key(&record.pairing_key),
            hub_key: record.hub_key,
            expires_at: record.expires_at,
            left,
        })
    }

    /// The agent `ask` names approved, once its step-up is confirmed as a
    /// token's is, or, with no confirmation, once the step-up that made the
    /// agent's token stands for it (`in_same_sitting`): only that
    /// agent ID with that key, never another key the agent holds now
    /// (decision 120, "Pending approval"). Nothing about the agent is read
    /// before the step-up holds, so a wrong one learns nothing.
    pub async fn approve_asked(
        &self,
        ask: ApprovalAsk,
    ) -> Result<Result<AgentRecord, ApprovalRefused>, TokenAskRefused> {
        if ask.confirmation.is_some() {
            self.stepped_up(ask.beyond_loopback, ask.peer, ask.confirmation)
                .await?;
        } else {
            self.in_same_sitting(&ask)?;
        }
        Ok(self.approve_now(ask.agent_id, ask.agent_key).await?)
    }

    /// The machines `ask` chose approved together, or none, once its
    /// step-up is confirmed as a token's is: nothing about them is read
    /// before it holds. Each machine approved is logged and told as a
    /// single approval is; a refusal names the first machine that blocks
    /// the list (decision 185, item 4).
    pub async fn approve_list_asked(
        &self,
        ask: ApprovalsAsk,
    ) -> Result<Result<Vec<AgentRecord>, ApprovalsRefused>, TokenAskRefused> {
        self.stepped_up(ask.beyond_loopback, ask.peer, ask.confirmation)
            .await?;
        Ok(self.approve_list_now(&ask.chosen).await?)
    }

    /// Whether the admin password that made a token in the session `ask`
    /// names stands for the approval of the agent `ask` names (decision 193,
    /// answer 1): the session is still live, the agent paired with that
    /// token under that key, and the token hasn't lapsed; it stands once.
    /// With sign-in off no session made a token, and nothing stands for an
    /// approval: it is refused as a step-up that failed, as nothing typed
    /// is, and beyond loopback as needing sign-in.
    fn in_same_sitting(&self, ask: &ApprovalAsk) -> Result<(), TokenAskRefused> {
        if needs_sign_in(self.access.is_some(), ask.beyond_loopback) {
            return Err(TokenAskRefused::NeedsSignIn);
        }
        let (Some(access), Some(session)) = (&self.access, &ask.session) else {
            return Err(TokenAskRefused::StepUpFailed);
        };
        // A session that ended, signed out, idle or under an earlier
        // password, stands for nothing; looking doesn't keep it.
        let stands = access.peek(session).is_some()
            && self.sittings().take(
                &session.digest(),
                ask.agent_id,
                &ask.agent_key,
                self.clock.now(),
            );
        if stands {
            Ok(())
        } else {
            Err(TokenAskRefused::StepUpFailed)
        }
    }

    /// Ends recovery mode once the step-up is confirmed as an approval's
    /// is: a person says the old hub is stopped or gone, and the hub may
    /// grant again above the floors its machines proved (decision 137). On
    /// another machine than the one its data folder records, only the
    /// recovery handover ends it, so the confirmation changes nothing
    /// there.
    pub async fn end_recovery_asked(
        &self,
        ask: RecoveryAsk,
    ) -> Result<RecoveryEnd, TokenAskRefused> {
        self.stepped_up(ask.beyond_loopback, ask.peer, ask.confirmation)
            .await?;
        Ok(self.end_recovery().await?)
    }

    /// The agent `ask` names rejected while it waits, or removed, pending
    /// or approved: only that agent ID with that key, the one the person
    /// saw, and a rejection only while the agent still waits. It only
    /// takes authority away, so no step-up is asked, as revoking a token
    /// asks none (decision 120, "Who may make a token, approve or
    /// re-key"); beyond loopback, sign-in must be on.
    pub async fn remove_asked(
        &self,
        ask: RemovalAsk,
    ) -> Result<Result<domain::fleet::Removal, RemovalRefused>, TokenAskRefused> {
        if needs_sign_in(self.access.is_some(), ask.beyond_loopback) {
            return Err(TokenAskRefused::NeedsSignIn);
        }
        Ok(self
            .remove_now(ask.agent_id, ask.agent_key, ask.leaving)
            .await?)
    }

    /// The tokens unused now, as the page lists them, with the time they
    /// were read (decision 193). Listing changes nothing and shows no
    /// token's text: like the agents listed, it needs a session alone.
    pub async fn unused_tokens_listed(&self) -> Result<UnusedTokens, HubPairingError> {
        let at = self.clock.now();
        let tokens = self.registry.unused_tokens(at).await?;
        Ok(UnusedTokens { tokens, at })
    }

    /// Revokes the unused token `id`, as the page asks, and answers whether
    /// there was one. It only takes authority away, so no step-up is asked
    /// (decision 120, "Who may make a token, approve or re-key"); beyond
    /// loopback, sign-in must be on.
    pub async fn revoke_token_asked(
        &self,
        id: TokenId,
        beyond_loopback: bool,
    ) -> Result<bool, TokenAskRefused> {
        if needs_sign_in(self.access.is_some(), beyond_loopback) {
            return Err(TokenAskRefused::NeedsSignIn);
        }
        Ok(self.revoke_token(id).await?)
    }

    /// [`HubPairing::agents`], with the time they were read.
    pub async fn agents_listed(&self) -> Result<AgentsListed, HubPairingError> {
        let agents = self.agents().await?;
        Ok(AgentsListed {
            agents,
            at: self.clock.now(),
        })
    }

    /// The hub's keys, once the step-up `confirmation` holds: the admin
    /// password, in the peer's sign-in waits, with sign-in on; with it off,
    /// the hub key's fingerprint, and only on loopback. Beyond loopback with
    /// sign-in off, no confirmation helps, so none is read.
    pub(super) async fn stepped_up(
        &self,
        beyond_loopback: bool,
        peer: IpAddr,
        confirmation: Option<StepUpConfirmation>,
    ) -> Result<HubKeys, TokenAskRefused> {
        if needs_sign_in(self.access.is_some(), beyond_loopback) {
            return Err(TokenAskRefused::NeedsSignIn);
        }
        // Nothing typed, or more than any password, is no confirmation:
        // refused as a wrong one, in no sign-in wait.
        let Some(confirmation) = confirmation else {
            return Err(TokenAskRefused::StepUpFailed);
        };
        let keys = self.keys().await?;
        let fingerprint = Fingerprint::of_key(keys.key());
        confirm_step_up(
            self.access.as_deref(),
            peer,
            &confirmation,
            StepUpFor::HubKey(&fingerprint),
        )
        .await
        .map_err(|refused| match refused {
            StepUpRefused::Failed => TokenAskRefused::StepUpFailed,
            StepUpRefused::Wait { seconds } => TokenAskRefused::StepUpWait { seconds },
            StepUpRefused::Unavailable(text) => TokenAskRefused::StepUpUnavailable(text),
        })?;
        Ok(keys)
    }
}
