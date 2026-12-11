//! The hub's pairing tokens, made and revoked, and the agents waiting for
//! a person's approval, found by hostname and approved (§16, decision 120,
//! "Pending approval", "Hostnames"; #1342).

use domain::fleet::{
    AgentRecord, ApprovalRefused, BindingKind, Hostname, HostnameKey, HubAddress, PairingToken,
    PublicKey, TokenId, TokenRecord, TokenTls, TokenUse, UNUSED_TOKEN_LIMIT, token_life,
};
use domain::{AgentId, SignedDuration};

use super::{HubKeys, HubPairing, HubPairingError, fleet, logged};
use crate::ports::Added;

/// The machine a hostname names for an approval at the hub's terminal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NamedForApproval {
    /// No agent is registered and no machine waits under the hostname.
    Nobody,
    /// The agent registered under it, pending or approved, or the one
    /// machine waiting under it after a recovery, as the agent it would
    /// become, pending since it began waiting.
    One(AgentRecord),
    /// Two or more machines wait under it after a recovery: they are told
    /// apart only on the hub's page.
    Shared,
}

impl HubPairing {
    /// A pairing token for `address`, of `tls`'s kind, living `life` or 15
    /// minutes. The hub keeps its pairing key's public half, never the
    /// seed, which only the token's text holds.
    pub async fn make_token(
        &self,
        keys: &HubKeys,
        address: HubAddress,
        tls: TokenTls,
        life: Option<SignedDuration>,
    ) -> Result<PairingToken, HubPairingError> {
        Ok(self.mint(keys, address, tls, life).await?.0)
    }

    /// A pairing token, and the record the hub keeps of it.
    pub(super) async fn mint(
        &self,
        keys: &HubKeys,
        address: HubAddress,
        tls: TokenTls,
        life: Option<SignedDuration>,
    ) -> Result<(PairingToken, TokenRecord), HubPairingError> {
        let life = token_life(life).map_err(|_| HubPairingError::TokenLife)?;
        let now = self.clock.now();
        let expires_at = now
            .checked_add(life)
            .map_err(|_| HubPairingError::TokenLife)?;
        let pairing_seed = self.fresh_seed()?;
        let record = TokenRecord {
            pairing_key: self.signing.public_key(&pairing_seed)?,
            hub_key: keys.key,
            kind: BindingKind::of_token(tls),
            made_at: now,
            expires_at,
            state: TokenUse::Unused,
        };
        match self
            .registry
            .add_token(&record, UNUSED_TOKEN_LIMIT, now)
            .await?
        {
            Added::Kept => Ok((
                PairingToken::new(keys.key, tls, pairing_seed, address),
                record,
            )),
            Added::Full => Err(HubPairingError::TooManyUnusedTokens),
        }
    }

    /// Revokes the unused token `id`, and answers whether there was one.
    pub async fn revoke_token(&self, id: TokenId) -> Result<bool, HubPairingError> {
        let revoked = self.registry.revoke_token(id, self.clock.now()).await?;
        if revoked {
            self.sittings().revoked(id);
        }
        Ok(revoked)
    }

    /// The agents waiting for a person's approval, in the registry's order.
    pub async fn pending(&self) -> Result<Vec<AgentRecord>, HubPairingError> {
        let mut agents = self.registered().await?;
        agents.retain(AgentRecord::is_pending);
        Ok(agents)
    }

    /// The agent registered under `hostname`, pending or approved: the one
    /// whose hostname compares equal to it on the hub (decision 120,
    /// "Hostnames").
    pub async fn agent_named(
        &self,
        hostname: &Hostname,
    ) -> Result<Option<AgentRecord>, HubPairingError> {
        let key = HostnameKey::of(hostname);
        Ok(self
            .registered()
            .await?
            .into_iter()
            .find(|agent| agent.hostname_key() == key))
    }

    /// The machine a person at the hub's terminal names by `hostname` to
    /// approve it (`ladderback pairing-token --approve`): the agent
    /// registered under it, pending or approved, else the one machine
    /// waiting after a recovery under it, as the agent it waits to become;
    /// two waiting under it are refused, since only the hub's page shows
    /// the machine ID and key that tell them apart (§5, Q7).
    pub async fn named_for_approval(
        &self,
        hostname: &Hostname,
    ) -> Result<NamedForApproval, HubPairingError> {
        let _ = hostname;
        todo!()
    }

    /// A person approves `agent`, as they compared it: its agent ID and
    /// key (decision 120, "Pending approval").
    pub async fn approve(
        &self,
        agent: &AgentRecord,
    ) -> Result<Result<AgentRecord, ApprovalRefused>, HubPairingError> {
        self.approve_now(agent.agent_id, agent.key).await
    }

    /// Approves the agent `agent_id` registered with `agent_key`, now, and
    /// logs the approval, whichever way the person approved it (#1342).
    pub(super) async fn approve_now(
        &self,
        agent_id: AgentId,
        agent_key: PublicKey,
    ) -> Result<Result<AgentRecord, ApprovalRefused>, HubPairingError> {
        self.drop_lapsed().await?;
        let approved = self
            .registry
            .approve(agent_id, agent_key, self.clock.now())
            .await?;
        if let Ok(agent) = &approved {
            log::info!("{}", logged::approved(agent));
            self.tell(fleet::approved(agent, self.clock.now())).await;
        }
        Ok(approved)
    }
}
