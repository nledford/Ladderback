//! The hub's pairing tokens, made and revoked, and the agents waiting for
//! a person's approval, found by hostname and approved (§16, decision 120,
//! "Pending approval", "Hostnames"; #1342), the machines waiting after a
//! recovery from the Recovery Kit among them (decision 185).

use std::sync::PoisonError;

use domain::fleet::{
    AgentRecord, AgentStatus, ApprovalRefused, ApprovalSelection, ApprovalsRefused, BindingKind,
    Hostname, HostnameKey, HubAddress, IntakeApproval, IntakeApprovals, IntakeEntry, PairingToken,
    PublicKey, TokenId, TokenRecord, TokenTls, TokenUse, UNUSED_TOKEN_LIMIT, token_life,
};
use domain::{AgentId, SignedDuration, Timestamp};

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
    /// Two or more machines wait under it after a recovery, or one beside
    /// a pending agent registered under it: they are told apart only on
    /// the hub's page.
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

    /// The agents waiting for a person's approval, in the registry's order,
    /// then the machines waiting after a recovery, oldest first, each as
    /// the agent it waits to become (decision 185).
    pub async fn pending(&self) -> Result<Vec<AgentRecord>, HubPairingError> {
        // Read before the registry, as `agents` reads them.
        let waiting = self.waiting().await?;
        let mut agents = self.registered().await?;
        agents.retain(AgentRecord::is_pending);
        agents.extend(waiting.iter().map(waiting_record));
        Ok(agents)
    }

    /// The machines waiting after a recovery that haven't lapsed, oldest
    /// first. The entries the hub can't read are left out and logged by
    /// their count, once for each count, so a page reading the list again
    /// and again warns no more: each still holds a place until it lapses.
    pub(super) async fn waiting(&self) -> Result<Vec<IntakeEntry>, HubPairingError> {
        let read = self.registry.intake(self.clock.now()).await?;
        let last = std::mem::replace(
            &mut *self
                .warned_unreadable
                .lock()
                .unwrap_or_else(PoisonError::into_inner),
            read.unreadable,
        );
        if last != read.unreadable
            && let Some(line) = logged::unreadable_listed(read.unreadable)
        {
            log::warn!("{line}");
        }
        Ok(read.entries)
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
    /// approve it (`ladderback pairing-token --approve`): the one machine
    /// waiting after a recovery under it, as the agent it waits to become,
    /// even beside an approved agent holding the name, whose approval is
    /// then refused naming that agent; else the agent registered under it,
    /// pending or approved. Two waiting under it, or one beside a pending
    /// agent under it, are refused, since only the hub's page shows the
    /// machine ID and key that tell them apart (§5, Q7).
    pub async fn named_for_approval(
        &self,
        hostname: &Hostname,
    ) -> Result<NamedForApproval, HubPairingError> {
        let key = HostnameKey::of(hostname);
        // Read before the registry, as `agents` reads them.
        let waiting = self.waiting().await?;
        let holder = self.agent_named(hostname).await?;
        let mut under = waiting.iter().filter(|entry| entry.hostname_key() == key);
        Ok(match (holder, under.next(), under.next()) {
            (None, None, _) => NamedForApproval::Nobody,
            (Some(holder), None, _) => NamedForApproval::One(holder),
            (None, Some(entry), None) => NamedForApproval::One(waiting_record(entry)),
            (Some(holder), Some(entry), None) if !holder.is_pending() => {
                NamedForApproval::One(waiting_record(entry))
            }
            (_, Some(_), _) => NamedForApproval::Shared,
        })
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
    /// One the registry doesn't hold under that ID and key may be a machine
    /// waiting under them after a recovery: that one is approved from the
    /// intake, dropping the others waiting under its name or ID, each
    /// logged (decision 185).
    pub(super) async fn approve_now(
        &self,
        agent_id: AgentId,
        agent_key: PublicKey,
    ) -> Result<Result<AgentRecord, ApprovalRefused>, HubPairingError> {
        self.drop_lapsed().await?;
        let now = self.clock.now();
        let approved = match self.registry.approve(agent_id, agent_key, now).await? {
            Err(ApprovalRefused::Unknown) => self.approve_waiting(agent_id, agent_key, now).await?,
            approved => approved,
        };
        if let Ok(agent) = &approved {
            log::info!("{}", logged::approved(agent));
            self.tell(fleet::approved(agent, now)).await;
        }
        Ok(approved)
    }

    /// Approves the machine waiting after a recovery under `agent_id` with
    /// `agent_key` at `now`, and logs each entry the decision drops: the
    /// others under its name or ID on an approval, the entry itself when
    /// its ID is registered or a person removed its ID or key here. The
    /// registry leaves lapsed entries out, so a lapsed one approves
    /// nothing.
    async fn approve_waiting(
        &self,
        agent_id: AgentId,
        agent_key: PublicKey,
        now: Timestamp,
    ) -> Result<Result<AgentRecord, ApprovalRefused>, HubPairingError> {
        let IntakeApproval { approved, dropped } = self
            .registry
            .approve_intake(agent_id, agent_key, now)
            .await?;
        let approved = approved.map(|approved| approved.record);
        for entry in &dropped {
            log::info!("{}", logged::dropped_waiting(entry, approved.as_ref().ok()));
        }
        Ok(approved)
    }

    /// Approves the machines waiting after a recovery that a person chose
    /// in one list, each under the key they compared, all or none, now
    /// (decision 185, item 4). Each machine approved is logged and told as
    /// a single approval is, and each entry the list drops is logged
    /// naming the approval that dropped it. A refused list approves
    /// nothing and tells nothing; it logs only the chosen entries it
    /// dropped because they can never be approved.
    pub(super) async fn approve_list_now(
        &self,
        chosen: &ApprovalSelection,
    ) -> Result<Result<Vec<AgentRecord>, ApprovalsRefused>, HubPairingError> {
        self.drop_lapsed().await?;
        let now = self.clock.now();
        let (approved, dropped) = match self.registry.approve_intake_list(chosen, now).await? {
            IntakeApprovals::Applied { approved, dropped } => (approved, dropped),
            IntakeApprovals::Refused {
                refusal,
                unapprovable,
            } => {
                for entry in &unapprovable {
                    log::info!("{}", logged::dropped_waiting(entry, None));
                }
                return Ok(Err(refusal));
            }
        };
        let approved: Vec<AgentRecord> = approved
            .into_iter()
            .map(|approved| approved.record)
            .collect();
        // Every line is logged before the first event is told, with no
        // await between them, so a request cut short while the hub tells
        // its browsers has logged the whole list.
        for agent in &approved {
            log::info!("{}", logged::approved(agent));
        }
        for dropped in &dropped {
            let by = approved.iter().find(|agent| agent.agent_id == dropped.by);
            log::info!("{}", logged::dropped_waiting(&dropped.entry, by));
        }
        for agent in &approved {
            self.tell(fleet::approved(agent, now)).await;
        }
        Ok(Ok(approved))
    }
}

/// `entry`, a machine waiting after a recovery, as the agent it waits to
/// become: pending since it began waiting, under its own machine ID and
/// key, as a person compares it before approving it (decision 185).
pub(super) fn waiting_record(entry: &IntakeEntry) -> AgentRecord {
    AgentRecord {
        agent_id: entry.agent_id,
        key: entry.key,
        hostname: entry.hostname.clone(),
        status: AgentStatus::Pending {
            since: entry.entered_at,
        },
        counter: entry.counter,
        last_seen: entry.last_seen,
        zone: None,
        version: None,
    }
}
