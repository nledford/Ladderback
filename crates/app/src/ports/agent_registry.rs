use async_trait::async_trait;
use domain::fleet::{
    AgentRecord, ApprovalRefused, ApprovalSelection, Fingerprint, Intake, IntakeApproval,
    IntakeApprovals, IntakeEntry, IntakeRead, IntakeRefusal, IntakeRequest, Leaving, MachineCheck,
    MachineFingerprint, MachineVersion, MachineZone, PairRefusal, PairRequest, Pairing,
    PairingSummary, ProofRefusal, ProofRequest, Proved, PublicKey, RemovalRefused, SecondMachine,
    TokenId, TokenRecord, Tombstone,
};
use domain::maintenance::HeardOldHubGone;
use domain::{AgentId, Timestamp};

use super::{Added, StoreError};

/// A pairing summary as its row holds it (#2218).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeptSummary {
    Read(PairingSummary),
    /// One this build can't read, as a later build may have written: it
    /// fails neither the list it is in nor another machine's approval.
    Unreadable,
}

/// The hub's registry (§7.1; §16, decision 120, "Pairing" and "Pending
/// approval"): the agents it has registered and the pairing tokens it has
/// made, kept in its database. It keeps a token's pairing key, never its
/// seed. Times are kept to the millisecond.
#[async_trait]
pub trait AgentRegistry: Send + Sync {
    /// Keeps `token` unless `at_most` tokens are unused at `now`. The count
    /// and the keeping are one step: of adds racing for the last place, one
    /// is kept.
    async fn add_token(
        &self,
        token: &TokenRecord,
        at_most: usize,
        now: Timestamp,
    ) -> Result<Added, StoreError>;

    /// The tokens unused at `now`, oldest first.
    async fn unused_tokens(&self, now: Timestamp) -> Result<Vec<TokenRecord>, StoreError>;

    /// Revokes the tokens unused at `now` whose token ID is `id`, and
    /// answers whether there was one. Two unused tokens share an ID only by
    /// a 4-byte collision; both are revoked then, which keeps the person's
    /// intent.
    async fn revoke_token(&self, id: TokenId, now: Timestamp) -> Result<bool, StoreError>;

    /// Readies the registry for a new hub key: when no agent is
    /// registered, revokes every unused token, since each carries the key
    /// being replaced, and answers `true`; while an agent is registered,
    /// changes nothing and answers `false`, and no key may be made. The
    /// check and the revoking are one step, so no agent pairs between them.
    async fn void_tokens_for_new_key(&self) -> Result<bool, StoreError>;

    /// The fingerprint of the hub's TLS key, recorded when the key was
    /// made (§16, decision 120, "The hub key"), or `None` before then.
    async fn tls_key(&self) -> Result<Option<Fingerprint>, StoreError>;

    /// Records `fingerprint` as the hub's TLS key's, unless one is
    /// recorded, which is kept: the key is made once, and of two first
    /// starts the first record stands.
    async fn record_tls_key(&self, fingerprint: Fingerprint) -> Result<(), StoreError>;

    /// Decides `request` with [`domain::fleet::decide_pairing`] on the
    /// records it holds at `now`, and applies the decision, in one step: a
    /// new agent is kept and the token spent together, so of two pairings
    /// on one token, one is paired and the other refused `token-used`. A
    /// pairing drops, in the same step, every machine waiting after a
    /// recovery under its agent ID, read or not. A refusal changes nothing.
    async fn pair(
        &self,
        request: &PairRequest,
        now: Timestamp,
    ) -> Result<Result<Pairing, PairRefusal>, StoreError>;

    /// Every registered agent, pending or approved, oldest first.
    async fn agents(&self) -> Result<Vec<AgentRecord>, StoreError>;

    /// The agent registered under `agent_id`, pending or approved.
    async fn agent(&self, agent_id: AgentId) -> Result<Option<AgentRecord>, StoreError>;

    /// Decides `request` with [`domain::fleet::decide_proof`] on the
    /// records it holds at `now`, the binding kinds being those of the
    /// tokens spent on the request's agent ID and key, with the kind of a
    /// machine approved from the intake after a recovery, which spent
    /// none (decision 185), and keeps the record
    /// it answers, in one step: whether the proof is the agent's first
    /// since its approval is read from the record that step decided on. A
    /// refusal changes nothing.
    async fn take_proof(
        &self,
        request: &ProofRequest,
        now: Timestamp,
    ) -> Result<Result<Proved, ProofRefusal>, StoreError>;

    /// Keeps `zone` as the machine zone of the agent registered under
    /// `agent_id`, none included, over the one it held: the agent's last
    /// report wins (#114). An ID it doesn't hold changes nothing.
    async fn record_zone(
        &self,
        agent_id: AgentId,
        zone: Option<&MachineZone>,
    ) -> Result<(), StoreError>;

    /// Keeps `version` as the version of Ladderback of the agent
    /// registered under `agent_id`, none included, over the one it held:
    /// the agent's latest `Hello` wins (#1707). An ID it doesn't hold
    /// changes nothing.
    async fn record_version(
        &self,
        agent_id: AgentId,
        version: Option<&MachineVersion>,
    ) -> Result<(), StoreError>;

    /// Keeps `summary` on the row of the agent registered under
    /// `agent_id`, none included, over the one it held: the agent's latest
    /// `Hello` wins (#2218). Whether that changed the row, which is written
    /// only then; an ID it doesn't hold changes nothing.
    async fn record_summary(
        &self,
        agent_id: AgentId,
        summary: Option<&PairingSummary>,
    ) -> Result<bool, StoreError>;

    /// [`record_summary`](Self::record_summary) for the entry of the intake
    /// under `agent_id` and `key`.
    async fn record_intake_summary(
        &self,
        agent_id: AgentId,
        key: &PublicKey,
        summary: Option<&PairingSummary>,
    ) -> Result<bool, StoreError>;

    /// The pairing summary the row under `agent_id` and `key` holds, a
    /// registered agent's or a machine's waiting after a recovery (#2218);
    /// none when it holds none, or there is no such row.
    async fn summary(
        &self,
        agent_id: AgentId,
        key: &PublicKey,
    ) -> Result<Option<KeptSummary>, StoreError>;

    /// Every pairing summary the registry holds, as
    /// [`summary`](Self::summary) reads each, by the machine's ID and key.
    async fn summaries(&self) -> Result<Vec<(AgentId, PublicKey, KeptSummary)>, StoreError>;

    /// Keeps `now` as when the hub last heard from the agent registered
    /// under `agent_id`: when its live connection ended, so a machine that
    /// held one for days shows when it went away, not when it connected
    /// (§16, decision 159). An ID it doesn't hold changes nothing.
    async fn record_seen(&self, agent_id: AgentId, now: Timestamp) -> Result<(), StoreError>;

    /// Compares `presented`, the machine fingerprint the `Hello` of the
    /// agent registered under `agent_id` carried, with the one it holds,
    /// by [`MachineCheck::of`], and keeps what the answer asks in the same
    /// step: a first fingerprint, so of two machines' first `Hello`s at
    /// once one is claimed and the other refused, and a second computer's
    /// refusal at `now`, over the one before (decision 150). `None` for an
    /// ID it doesn't hold, which changes nothing.
    async fn check_machine(
        &self,
        agent_id: AgentId,
        presented: Option<&MachineFingerprint>,
        now: Timestamp,
    ) -> Result<Option<MachineCheck>, StoreError>;

    /// Every agent under whose ID a second computer was refused, oldest
    /// agent first, with when the last one was.
    async fn second_machines(&self) -> Result<Vec<SecondMachine>, StoreError>;

    /// Keeps `heard`, the statement the `Hello` of the agent registered
    /// under its ID carried that the hub that machine left is gone, with
    /// when the hub stops showing it, unless it holds that same statement
    /// for that agent, said at the same time, to the millisecond, naming the
    /// same hub and the same end: hearing one statement again moves
    /// nothing, and another replaces it whole (#2078). `true` when it
    /// kept it; an ID it doesn't hold keeps nothing.
    async fn record_old_hub_gone(&self, heard: &HeardOldHubGone) -> Result<bool, StoreError>;

    /// Every statement it keeps that the hub a machine left is gone, shown
    /// or not, oldest agent first (#2078).
    async fn old_hubs_gone(&self) -> Result<Vec<HeardOldHubGone>, StoreError>;

    /// Forgets the machine fingerprint held under `agent_id`, and when a
    /// second computer was last refused under it, so the next fingerprint a
    /// `Hello` carries is claimed: the way back for a computer refused as a
    /// second one (decision 150). `false` for an ID it doesn't hold.
    async fn forget_machine(&self, agent_id: AgentId) -> Result<bool, StoreError>;

    /// Approves the agent registered under `agent_id` with `agent_key`, the
    /// key the person compared, at `now`, with
    /// [`domain::fleet::decide_approval`] on the record it holds, in one
    /// step: of two approvals at once, one approves and the other is
    /// refused `AlreadyApproved`. A refusal changes nothing.
    async fn approve(
        &self,
        agent_id: AgentId,
        agent_key: PublicKey,
        now: Timestamp,
    ) -> Result<Result<AgentRecord, ApprovalRefused>, StoreError>;

    /// Removes the agent registered under `agent_id` with `agent_key`, the
    /// key the person saw, as `leaving` asks, at `now`, with
    /// [`domain::fleet::decide_removal`] on the record it holds, and keeps
    /// its tombstone in the same step: of two removals at once, one removes
    /// and the other is refused `Unknown`, and a rejection racing an
    /// approval either rejects first or is refused `Approved`. A refusal
    /// changes nothing.
    async fn remove(
        &self,
        agent_id: AgentId,
        agent_key: PublicKey,
        leaving: Leaving,
        now: Timestamp,
    ) -> Result<Result<Tombstone, RemovalRefused>, StoreError>;

    /// The tombstone kept under `agent_id`, if a person removed it.
    async fn tombstone(&self, agent_id: AgentId) -> Result<Option<Tombstone>, StoreError>;

    /// Drops every pending agent that [lapsed](AgentRecord::lapsed_at) at
    /// `now`, keeping no tombstone, and answers them, oldest first. An
    /// approval racing the lapse either approves first, and the agent
    /// stays, or is refused `Unknown`.
    async fn drop_lapsed(&self, now: Timestamp) -> Result<Vec<AgentRecord>, StoreError>;

    /// Whether the hub has ever used its registry: it holds an agent,
    /// pending or approved, or a tombstone, or a token was spent, or a
    /// machine waits after a recovery, its entry read or not. A hub
    /// started on an empty disk that never paired a machine answers
    /// `false`, so `hub-recover` may replace its unused keys from the
    /// Recovery Kit (§16, decision 185, "What counts as empty").
    async fn used(&self) -> Result<bool, StoreError>;

    /// Decides `request`, a waiting machine's `Hello` after a recovery from
    /// the Recovery Kit, with [`domain::fleet::decide_intake`] on what it
    /// holds at `now`, and applies the decision, in one step: entries that
    /// lapsed at `now` are dropped first, by when they began waiting alone,
    /// so an entry it can't read lapses too; then the agent registered
    /// under the request's ID, the tombstone under that ID and one holding
    /// its key under any ID are read, and the entries are counted, those it
    /// can't read among them, and whether one of those is under the
    /// request's ID and key, so of takes racing for the last place one is
    /// kept, and a removal kept after the machine's proof was read is seen
    /// (§16, decision 185). A refusal changes nothing but the lapse. Only
    /// the intake's paths lapse its entries: a registered machine's proof,
    /// a token pairing and the registry's own lapse never read the intake
    /// (plan review 1).
    async fn take_intake(
        &self,
        request: &IntakeRequest,
        now: Timestamp,
    ) -> Result<IntakeTaken, StoreError>;

    /// The machines waiting after a recovery that haven't lapsed at `now`,
    /// oldest first, and how many stored entries it couldn't read, which
    /// it skips rather than fails on.
    async fn intake(&self, now: Timestamp) -> Result<IntakeRead, StoreError>;

    /// Approves the machine waiting after a recovery under `agent_id` with
    /// `key`, the key the person compared, at `now`, with
    /// [`domain::fleet::decide_intake_approval`] on the entries that
    /// haven't lapsed, the registered agents and the tombstones under the
    /// ID and of the key, all read in the same step that applies it: the
    /// agent is kept approved with the binding kind it entered on, which
    /// [`take_proof`](Self::take_proof) then accepts, and the entries the
    /// decision drops are deleted with the approved one. Of two approvals
    /// at once, one approves and the other is refused `Unknown`; a removal
    /// kept before the step is seen. A refusal deletes only what it drops.
    async fn approve_intake(
        &self,
        agent_id: AgentId,
        key: PublicKey,
        now: Timestamp,
    ) -> Result<IntakeApproval, StoreError>;

    /// Approves the machines waiting after a recovery that a person chose
    /// in one list, each under its machine ID and the key they compared, at
    /// `now`, all or none, with [`domain::fleet::decide_intake_approvals`]
    /// on the entries that haven't lapsed, the agents under each chosen ID
    /// and each chosen entry's name, and the tombstones under each chosen
    /// ID and of each chosen key, all read in the same step that applies
    /// it: each machine approved is kept approved with the binding kind it
    /// entered on and the computer its entry held, and its entry and those
    /// the decision drops are deleted. A refusal deletes only its chosen
    /// entries that can never be approved. Of two lists at once that share
    /// a machine, one approves and the other is refused `NotWaiting`; a
    /// removal kept before the step is seen. A write that fails leaves
    /// everything as it was.
    async fn approve_intake_list(
        &self,
        chosen: &ApprovalSelection,
        now: Timestamp,
    ) -> Result<IntakeApprovals, StoreError>;

    /// Deletes the machine waiting after a recovery under `agent_id` with
    /// `key`, the key the person saw, keeping no tombstone (decision 185),
    /// and answers the entry it deleted; none when no entry that hasn't
    /// lapsed at `now` waits under that ID and key, which changes nothing.
    async fn reject_intake(
        &self,
        agent_id: AgentId,
        key: PublicKey,
        now: Timestamp,
    ) -> Result<Option<IntakeEntry>, StoreError>;
}

/// What [`AgentRegistry::take_intake`] did in its one step: the entries
/// that lapsed and were dropped, those it could read oldest first, with how
/// many it couldn't, so the hub logs them; and the decision on the
/// request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IntakeTaken {
    pub lapsed: IntakeRead,
    pub decided: Result<Intake, IntakeRefusal>,
}
