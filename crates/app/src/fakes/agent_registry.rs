use std::collections::HashMap;
use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use async_trait::async_trait;
use domain::fleet::{
    AgentRecord, AgentStatus, ApprovalRefused, ApprovalSelection, BindingKind, Fingerprint,
    HostnameKey, Intake, IntakeApproval, IntakeApprovalView, IntakeApprovals, IntakeApprovalsView,
    IntakeEntry, IntakeRead, IntakeRequest, IntakeView, Leaving, MachineCheck, MachineFingerprint,
    MachineVersion, MachineZone, PENDING_LIFE, PairRefusal, PairRequest, Pairing, PairingSummary,
    PairingView, ProofRefusal, ProofRequest, ProofView, Proved, PublicKey, RemovalRefused,
    SecondMachine, TokenId, TokenRecord, TokenUse, Tombstone, admits_unused_token, decide_approval,
    decide_intake, decide_intake_approval, decide_intake_approvals, decide_pairing, decide_proof,
    decide_removal, voids_tokens_for_new_key,
};
use domain::maintenance::{HeardOldHubGone, OldHubGone};
use domain::{AgentId, SignedDuration, Timestamp};
use futures::channel::oneshot;

use super::FakeClock;
use crate::ports::{Added, AgentRegistry, IntakeTaken, KeptSummary, StoreError};

/// The hub's registry in memory, for use-case tests and acceptance
/// scenarios. It keeps times to the millisecond, as the real store does.
#[derive(Debug, Default)]
pub struct InMemoryAgentRegistry {
    kept: Mutex<Kept>,
    keeping: Mutex<Option<Keeping>>,
    approving: Mutex<Option<Timestamp>>,
    /// What the next approval of a list waits for before it reads anything.
    list_hold: Mutex<Option<oneshot::Receiver<()>>>,
    /// Whether a held approval of a list has begun to wait.
    list_waits: AtomicBool,
    /// Whether the next approval of a list panics.
    list_panics: AtomicBool,
    /// The error listing the agents fails with, as a database that can't
    /// be read does.
    unlisted: Mutex<Option<StoreError>>,
    /// The error reading one agent fails with.
    unread: Mutex<Option<StoreError>>,
    /// How long reading one agent waits on its clock, as a store slow to
    /// answer does.
    slow_reads: Mutex<Option<Keeping>>,
    /// The gate the next read of one agent waits on: it reads once the
    /// test lets the gate's lock go.
    held_read: Mutex<Option<Arc<futures::lock::Mutex<()>>>>,
}

/// How long a call takes on `clock`, as a real store's reads and writes
/// take time: keeping a token moves `clock` on by `by`, and reading an
/// agent waits `by` on it.
struct Keeping {
    clock: Arc<FakeClock>,
    by: SignedDuration,
}

impl fmt::Debug for Keeping {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Keeping").field("by", &self.by).finish()
    }
}

#[derive(Debug, Default)]
struct Kept {
    tokens: Vec<TokenRecord>,
    agents: Vec<AgentRecord>,
    tls_key: Option<Fingerprint>,
    /// Per agent ID, the machine fingerprint held and when a second
    /// computer was last refused.
    machines: HashMap<AgentId, (Option<MachineFingerprint>, Option<Timestamp>)>,
    tombstones: Vec<Tombstone>,
    /// Per agent ID, what its machine said of the hub it left (#2078).
    old_hubs_gone: HashMap<AgentId, HeardOldHubGone>,
    /// The machines waiting after a recovery (decision 185).
    intake: Vec<IntakeEntry>,
    /// The entries of the intake that can't be read.
    unreadable_intake: Vec<UnreadableIntake>,
    /// Per agent ID approved from the intake, the binding kind it came on,
    /// dropped with the agent.
    bindings: HashMap<AgentId, BindingKind>,
    /// What a machine's `Hello` said pairing changes on it (#2218), by the
    /// machine ID and key of its row.
    summaries: HashMap<(AgentId, PublicKey), KeptSummary>,
}

/// An entry of the intake that can't be read: when it began waiting, and
/// the agent ID and key it is kept under, when it is under a request's.
#[derive(Debug)]
struct UnreadableIntake {
    under: Option<(AgentId, PublicKey)>,
    entered_at: Timestamp,
}

impl UnreadableIntake {
    /// Whether it lapsed at `now`, by when it began waiting alone.
    fn lapsed_at(&self, now: Timestamp) -> bool {
        now.duration_since(self.entered_at) >= PENDING_LIFE
    }
}

impl InMemoryAgentRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    fn kept(&self) -> MutexGuard<'_, Kept> {
        self.kept.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The registry holds `agent`, as if it had paired; nothing else
    /// changes.
    pub fn hold(&self, agent: AgentRecord) {
        self.kept().agents.push(agent);
    }

    /// The registry holds the agent `agent_id` pending since `since`, as
    /// a hub restored from a copy taken before its approval holds it.
    pub fn hold_pending(&self, agent_id: AgentId, since: Timestamp) {
        for agent in &mut self.kept().agents {
            if agent.agent_id == agent_id {
                agent.status = AgentStatus::Pending { since };
            }
        }
    }

    /// The registry holds an entry of the intake that can't be read, which
    /// began waiting at `entered_at`, as a damaged database holds one: it
    /// holds a place and lapses, and is never answered (plan review 1).
    pub fn plant_unreadable_intake(&self, entered_at: Timestamp) {
        self.kept().unreadable_intake.push(UnreadableIntake {
            under: None,
            entered_at: to_the_millisecond(entered_at),
        });
    }

    /// [`Self::plant_unreadable_intake`], the entry kept under `agent_id`
    /// and `key`, as a damaged row of a machine waiting holds them.
    pub fn plant_unreadable_intake_under(
        &self,
        agent_id: AgentId,
        key: PublicKey,
        entered_at: Timestamp,
    ) {
        self.kept().unreadable_intake.push(UnreadableIntake {
            under: Some((agent_id, key)),
            entered_at: to_the_millisecond(entered_at),
        });
    }

    /// The summary the row under `agent_id` and `key` holds can't be read,
    /// as one a later build wrote (#2218).
    pub fn plant_unreadable_summary(&self, agent_id: AgentId, key: PublicKey) {
        self.kept()
            .summaries
            .insert((agent_id, key), KeptSummary::Unreadable);
    }

    /// Keeping a token takes `by` from now on: `clock`, the hub's, moves on
    /// by that much as each one is kept.
    pub fn takes_to_keep(&self, clock: Arc<FakeClock>, by: SignedDuration) {
        *self.keeping.lock().unwrap_or_else(PoisonError::into_inner) = Some(Keeping { clock, by });
    }

    /// A person approves the agent the next proof names at `at`, in that
    /// proof's step before it is decided on: as an approval that lands after
    /// the hub read the agent to check its proof and before it kept it.
    pub fn approves_before_next_proof(&self, at: Timestamp) {
        *self
            .approving
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(at);
    }

    /// Listing the agents fails with `error` from now on.
    pub fn fails_to_list(&self, error: StoreError) {
        *self.unlisted.lock().unwrap_or_else(PoisonError::into_inner) = Some(error);
    }

    /// Reading one agent fails with `error` from now on.
    pub fn fails_to_read(&self, error: StoreError) {
        *self.unread.lock().unwrap_or_else(PoisonError::into_inner) = Some(error);
    }

    /// The next read of one agent waits until `gate`, which the test holds
    /// locked, is let go; the reads after it don't.
    pub fn hold_next_read(&self, gate: Arc<futures::lock::Mutex<()>>) {
        *self
            .held_read
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(gate);
    }

    /// The next approval of a list waits, before it reads anything, until
    /// the sender answered is used or dropped, as a store slow to answer
    /// does.
    pub fn holds_next_list_approval(&self) -> oneshot::Sender<()> {
        let (release, held) = oneshot::channel();
        *self
            .list_hold
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(held);
        release
    }

    /// Whether a held approval of a list has begun to wait.
    pub fn list_approval_waits(&self) -> bool {
        self.list_waits.load(Ordering::SeqCst)
    }

    /// The next approval of a list panics before it reads anything, as a
    /// fault of Ladderback's own does.
    pub fn panics_at_next_list_approval(&self) {
        self.list_panics.store(true, Ordering::SeqCst);
    }

    /// Reading one agent waits `by` on `clock` from now on, as a store
    /// slow to answer does.
    pub fn takes_to_read(&self, clock: Arc<FakeClock>, by: SignedDuration) {
        *self
            .slow_reads
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(Keeping { clock, by });
    }
}

/// `at` cut to the millisecond, as the real store keeps it.
fn to_the_millisecond(at: Timestamp) -> Timestamp {
    Timestamp::from_millisecond(at.as_millisecond()).unwrap_or(at)
}

fn kept_agent(mut agent: AgentRecord) -> AgentRecord {
    agent.status = match agent.status {
        AgentStatus::Pending { since } => AgentStatus::Pending {
            since: to_the_millisecond(since),
        },
        AgentStatus::Approved { at } => AgentStatus::Approved {
            at: to_the_millisecond(at),
        },
    };
    agent.last_seen = to_the_millisecond(agent.last_seen);
    agent
}

impl Kept {
    /// Keeps `summary`, none included, as the one of the row under
    /// `agent_id` and `key`: whether that changed it.
    fn keep_summary(
        &mut self,
        agent_id: AgentId,
        key: PublicKey,
        summary: Option<&PairingSummary>,
    ) -> bool {
        let row = (agent_id, key);
        let told = summary.cloned().map(KeptSummary::Read);
        if self.summaries.get(&row) == told.as_ref() {
            return false;
        }
        match told {
            Some(told) => self.summaries.insert(row, told),
            None => self.summaries.remove(&row),
        };
        true
    }

    /// Drops the entries of the intake that lapsed at `now`, those it
    /// can't read by when they began waiting alone, and answers those it
    /// could read, oldest first, with how many it couldn't.
    fn drop_lapsed_intake(&mut self, now: Timestamp) -> IntakeRead {
        let (mut lapsed, waiting): (Vec<IntakeEntry>, Vec<IntakeEntry>) = self
            .intake
            .drain(..)
            .partition(|entry| entry.lapsed_at(now));
        let lapsed_keys: Vec<(AgentId, PublicKey)> = lapsed
            .iter()
            .map(|entry| (entry.agent_id, entry.key))
            .collect();
        self.intake = waiting;
        self.summaries
            .retain(|(id, key), _| !lapsed_keys.contains(&(*id, *key)));
        lapsed.sort_by_key(|entry| entry.entered_at);
        let before = self.unreadable_intake.len();
        self.unreadable_intake
            .retain(|unreadable| !unreadable.lapsed_at(now));
        IntakeRead {
            entries: lapsed,
            unreadable: before.saturating_sub(self.unreadable_intake.len()),
        }
    }

    fn spend(&mut self, request: &PairRequest) {
        for token in &mut self.tokens {
            if token.pairing_key == request.pairing_key {
                token.state = TokenUse::Used {
                    agent_id: request.agent_id,
                    agent_key: request.agent_key,
                };
            }
        }
    }
}

#[async_trait]
impl AgentRegistry for InMemoryAgentRegistry {
    async fn add_token(
        &self,
        token: &TokenRecord,
        at_most: usize,
        now: Timestamp,
    ) -> Result<Added, StoreError> {
        let mut kept = self.kept();
        let unused = kept.tokens.iter().filter(|t| t.is_unused_at(now)).count();
        if admits_unused_token(unused, at_most).is_err() {
            return Ok(Added::Full);
        }
        if kept
            .tokens
            .iter()
            .any(|t| t.pairing_key == token.pairing_key)
        {
            return Err(StoreError::Unavailable {
                detail: format!("pairing token {} is kept already", token.id()),
            });
        }
        let mut token = *token;
        token.made_at = to_the_millisecond(token.made_at);
        token.expires_at = to_the_millisecond(token.expires_at);
        kept.tokens.push(token);
        if let Some(keeping) = &*self.keeping.lock().unwrap_or_else(PoisonError::into_inner) {
            keeping.clock.advance(keeping.by);
        }
        Ok(Added::Kept)
    }

    async fn unused_tokens(&self, now: Timestamp) -> Result<Vec<TokenRecord>, StoreError> {
        let kept = self.kept();
        let mut unused: Vec<_> = kept
            .tokens
            .iter()
            .filter(|t| t.is_unused_at(now))
            .copied()
            .collect();
        unused.sort_by_key(|t| t.made_at);
        Ok(unused)
    }

    async fn revoke_token(&self, id: TokenId, now: Timestamp) -> Result<bool, StoreError> {
        let mut kept = self.kept();
        let mut revoked = false;
        for token in &mut kept.tokens {
            if token.id() == id && token.is_unused_at(now) {
                token.state = TokenUse::Revoked;
                revoked = true;
            }
        }
        Ok(revoked)
    }

    async fn void_tokens_for_new_key(&self) -> Result<bool, StoreError> {
        let mut kept = self.kept();
        if !voids_tokens_for_new_key(kept.agents.len()) {
            return Ok(false);
        }
        for token in &mut kept.tokens {
            if token.state == TokenUse::Unused {
                token.state = TokenUse::Revoked;
            }
        }
        Ok(true)
    }

    async fn tls_key(&self) -> Result<Option<Fingerprint>, StoreError> {
        Ok(self.kept().tls_key)
    }

    async fn record_tls_key(&self, fingerprint: Fingerprint) -> Result<(), StoreError> {
        self.kept().tls_key.get_or_insert(fingerprint);
        Ok(())
    }

    async fn pair(
        &self,
        request: &PairRequest,
        now: Timestamp,
    ) -> Result<Result<Pairing, PairRefusal>, StoreError> {
        let now = to_the_millisecond(now);
        let mut kept = self.kept();
        let key = HostnameKey::of(&request.hostname);
        let decided = {
            let view = PairingView {
                token: kept
                    .tokens
                    .iter()
                    .find(|t| t.pairing_key == request.pairing_key),
                by_id: kept.agents.iter().find(|a| a.agent_id == request.agent_id),
                by_hostname: kept.agents.iter().find(|a| a.hostname_key() == key),
                pending: kept.agents.iter().filter(|a| a.is_pending()).count(),
                tombstone: kept
                    .tombstones
                    .iter()
                    .find(|t| t.agent_id == request.agent_id),
                key_tombstone: kept.tombstones.iter().find(|t| t.key == request.agent_key),
            };
            decide_pairing(&view, request, now)
        };
        match &decided {
            Ok(Pairing::New(agent)) => {
                kept.agents.push(kept_agent(agent.clone()));
                kept.spend(request);
                // Nothing waits under a registered ID, so only a new agent
                // has entries to drop.
                let dropped: Vec<(AgentId, PublicKey)> = kept
                    .intake
                    .iter()
                    .filter(|entry| entry.agent_id == request.agent_id)
                    .map(|entry| (entry.agent_id, entry.key))
                    .collect();
                kept.intake
                    .retain(|entry| entry.agent_id != request.agent_id);
                kept.summaries
                    .retain(|(id, key), _| !dropped.contains(&(*id, *key)));
            }
            Ok(Pairing::Again(agent)) => {
                for kept_one in &mut kept.agents {
                    if kept_one.agent_id == agent.agent_id {
                        *kept_one = kept_agent(agent.clone());
                    }
                }
                kept.spend(request);
            }
            Ok(Pairing::Repeated(_)) | Err(_) => {}
        }
        Ok(decided)
    }

    async fn agents(&self) -> Result<Vec<AgentRecord>, StoreError> {
        if let Some(error) = &*self.unlisted.lock().unwrap_or_else(PoisonError::into_inner) {
            return Err(error.clone());
        }
        Ok(self.kept().agents.clone())
    }

    async fn agent(&self, agent_id: AgentId) -> Result<Option<AgentRecord>, StoreError> {
        let held = self
            .held_read
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(gate) = held {
            drop(gate.lock().await);
        }
        let slow = self
            .slow_reads
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .map(|reading| (reading.clock.clone(), reading.by));
        if let Some((clock, by)) = slow {
            crate::ports::Clock::sleep(&*clock, by).await;
        }
        if let Some(error) = &*self.unread.lock().unwrap_or_else(PoisonError::into_inner) {
            return Err(error.clone());
        }
        Ok(self
            .kept()
            .agents
            .iter()
            .find(|agent| agent.agent_id == agent_id)
            .cloned())
    }

    async fn take_proof(
        &self,
        request: &ProofRequest,
        now: Timestamp,
    ) -> Result<Result<Proved, ProofRefusal>, StoreError> {
        let now = to_the_millisecond(now);
        let mut kept = self.kept();
        let approving = self
            .approving
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(at) = approving {
            for kept_one in &mut kept.agents {
                if kept_one.agent_id == request.agent_id {
                    kept_one.status = AgentStatus::Approved {
                        at: to_the_millisecond(at),
                    };
                }
            }
        }
        let kinds: Vec<BindingKind> = kept
            .tokens
            .iter()
            .filter(|token| {
                token.state
                    == TokenUse::Used {
                        agent_id: request.agent_id,
                        agent_key: request.agent_key,
                    }
            })
            .map(|token| token.kind)
            .chain(kept.bindings.get(&request.agent_id).copied())
            .collect();
        let decided = decide_proof(
            &ProofView {
                record: kept.agents.iter().find(|a| a.agent_id == request.agent_id),
                kinds: &kinds,
            },
            request,
            now,
        );
        if let Ok(proved) = &decided {
            for kept_one in &mut kept.agents {
                if kept_one.agent_id == proved.agent.agent_id {
                    *kept_one = kept_agent(proved.agent.clone());
                }
            }
        }
        Ok(decided)
    }

    async fn record_zone(
        &self,
        agent_id: AgentId,
        zone: Option<&MachineZone>,
    ) -> Result<(), StoreError> {
        if let Some(agent) = self
            .kept()
            .agents
            .iter_mut()
            .find(|agent| agent.agent_id == agent_id)
        {
            agent.zone = zone.cloned();
        }
        Ok(())
    }

    async fn record_version(
        &self,
        agent_id: AgentId,
        version: Option<&MachineVersion>,
    ) -> Result<(), StoreError> {
        if let Some(agent) = self
            .kept()
            .agents
            .iter_mut()
            .find(|agent| agent.agent_id == agent_id)
        {
            agent.version = version.cloned();
        }
        Ok(())
    }

    async fn record_summary(
        &self,
        agent_id: AgentId,
        summary: Option<&PairingSummary>,
    ) -> Result<bool, StoreError> {
        let mut kept = self.kept();
        let key = kept
            .agents
            .iter()
            .find(|agent| agent.agent_id == agent_id)
            .map(|agent| agent.key);
        Ok(key.is_some_and(|key| kept.keep_summary(agent_id, key, summary)))
    }

    async fn record_intake_summary(
        &self,
        agent_id: AgentId,
        key: &PublicKey,
        summary: Option<&PairingSummary>,
    ) -> Result<bool, StoreError> {
        let mut kept = self.kept();
        let waits = kept
            .intake
            .iter()
            .any(|entry| entry.agent_id == agent_id && entry.key == *key);
        Ok(waits && kept.keep_summary(agent_id, *key, summary))
    }

    async fn summary(
        &self,
        agent_id: AgentId,
        key: &PublicKey,
    ) -> Result<Option<KeptSummary>, StoreError> {
        Ok(self.kept().summaries.get(&(agent_id, *key)).cloned())
    }

    async fn summaries(&self) -> Result<Vec<(AgentId, PublicKey, KeptSummary)>, StoreError> {
        let kept = self.kept();
        Ok(kept
            .summaries
            .iter()
            .map(|((id, key), summary)| (*id, *key, summary.clone()))
            .collect())
    }

    async fn record_seen(&self, agent_id: AgentId, now: Timestamp) -> Result<(), StoreError> {
        if let Some(agent) = self
            .kept()
            .agents
            .iter_mut()
            .find(|agent| agent.agent_id == agent_id)
        {
            agent.last_seen = now;
        }
        Ok(())
    }

    async fn check_machine(
        &self,
        agent_id: AgentId,
        presented: Option<&MachineFingerprint>,
        now: Timestamp,
    ) -> Result<Option<MachineCheck>, StoreError> {
        let mut kept = self.kept();
        if !kept.agents.iter().any(|agent| agent.agent_id == agent_id) {
            return Ok(None);
        }
        let (held, refused) = kept.machines.entry(agent_id).or_default();
        let check = MachineCheck::of(held.as_ref(), presented);
        match check {
            MachineCheck::Claimed => *held = presented.copied(),
            MachineCheck::Second => *refused = Some(now),
            MachineCheck::Same | MachineCheck::Untold => {}
        }
        Ok(Some(check))
    }

    async fn second_machines(&self) -> Result<Vec<SecondMachine>, StoreError> {
        let kept = self.kept();
        Ok(kept
            .agents
            .iter()
            .filter_map(|agent| {
                let (_, refused) = kept.machines.get(&agent.agent_id)?;
                refused.map(|at| SecondMachine {
                    agent_id: agent.agent_id,
                    at,
                })
            })
            .collect())
    }

    async fn record_old_hub_gone(&self, heard: &HeardOldHubGone) -> Result<bool, StoreError> {
        let mut kept = self.kept();
        if !kept
            .agents
            .iter()
            .any(|agent| agent.agent_id == heard.agent_id)
        {
            return Ok(false);
        }
        let said = heard.statement;
        let keeping = HeardOldHubGone {
            statement: OldHubGone {
                stated_at: to_the_millisecond(said.stated_at),
                hold_until: said.hold_until.map(to_the_millisecond),
                ..said
            },
            shown_until: to_the_millisecond(heard.shown_until),
            ..*heard
        };
        if kept
            .old_hubs_gone
            .get(&heard.agent_id)
            .is_some_and(|held| held.statement == keeping.statement)
        {
            return Ok(false);
        }
        kept.old_hubs_gone.insert(heard.agent_id, keeping);
        Ok(true)
    }

    async fn old_hubs_gone(&self) -> Result<Vec<HeardOldHubGone>, StoreError> {
        let kept = self.kept();
        Ok(kept
            .agents
            .iter()
            .filter_map(|agent| kept.old_hubs_gone.get(&agent.agent_id).copied())
            .collect())
    }

    async fn forget_machine(&self, agent_id: AgentId) -> Result<bool, StoreError> {
        let mut kept = self.kept();
        kept.machines.remove(&agent_id);
        Ok(kept.agents.iter().any(|agent| agent.agent_id == agent_id))
    }

    async fn approve(
        &self,
        agent_id: AgentId,
        agent_key: PublicKey,
        now: Timestamp,
    ) -> Result<Result<AgentRecord, ApprovalRefused>, StoreError> {
        let now = to_the_millisecond(now);
        let mut kept = self.kept();
        let decided = decide_approval(
            kept.agents.iter().find(|a| a.agent_id == agent_id),
            &agent_key,
            now,
        );
        if let Ok(agent) = &decided {
            for kept_one in &mut kept.agents {
                if kept_one.agent_id == agent.agent_id {
                    *kept_one = kept_agent(agent.clone());
                }
            }
        }
        Ok(decided)
    }

    async fn remove(
        &self,
        agent_id: AgentId,
        agent_key: PublicKey,
        leaving: Leaving,
        now: Timestamp,
    ) -> Result<Result<Tombstone, RemovalRefused>, StoreError> {
        let now = to_the_millisecond(now);
        let mut kept = self.kept();
        let decided = decide_removal(
            kept.agents.iter().find(|a| a.agent_id == agent_id),
            &agent_key,
            leaving,
            now,
        );
        if let Ok(tombstone) = &decided {
            kept.agents.retain(|a| a.agent_id != agent_id);
            kept.bindings.remove(&agent_id);
            kept.machines.remove(&agent_id);
            kept.old_hubs_gone.remove(&agent_id);
            kept.summaries.remove(&(agent_id, agent_key));
            kept.tombstones.retain(|t| t.agent_id != agent_id);
            kept.tombstones.push(tombstone.clone());
        }
        Ok(decided)
    }

    async fn tombstone(&self, agent_id: AgentId) -> Result<Option<Tombstone>, StoreError> {
        let kept = self.kept();
        Ok(kept
            .tombstones
            .iter()
            .find(|t| t.agent_id == agent_id)
            .cloned())
    }

    async fn drop_lapsed(&self, now: Timestamp) -> Result<Vec<AgentRecord>, StoreError> {
        let mut kept = self.kept();
        let (mut lapsed, left): (Vec<_>, Vec<_>) = std::mem::take(&mut kept.agents)
            .into_iter()
            .partition(|a| a.lapsed_at(now));
        kept.agents = left;
        for agent in &lapsed {
            kept.bindings.remove(&agent.agent_id);
            kept.machines.remove(&agent.agent_id);
            kept.old_hubs_gone.remove(&agent.agent_id);
            kept.summaries.remove(&(agent.agent_id, agent.key));
        }
        lapsed.sort_by_key(|a| match a.status {
            AgentStatus::Pending { since } | AgentStatus::Approved { at: since } => since,
        });
        Ok(lapsed)
    }

    async fn used(&self) -> Result<bool, StoreError> {
        let kept = self.kept();
        Ok(!kept.agents.is_empty()
            || !kept.tombstones.is_empty()
            || !kept.intake.is_empty()
            || !kept.unreadable_intake.is_empty()
            || kept
                .tokens
                .iter()
                .any(|token| matches!(token.state, TokenUse::Used { .. })))
    }

    async fn take_intake(
        &self,
        request: &IntakeRequest,
        now: Timestamp,
    ) -> Result<IntakeTaken, StoreError> {
        let now = to_the_millisecond(now);
        let mut kept = self.kept();
        let lapsed = kept.drop_lapsed_intake(now);
        let decided = {
            let view = IntakeView {
                entries: &kept.intake,
                unreadable: kept.unreadable_intake.len(),
                unreadable_own: kept
                    .unreadable_intake
                    .iter()
                    .any(|unreadable| unreadable.under == Some((request.agent_id, request.key))),
                registered: kept.agents.iter().any(|a| a.agent_id == request.agent_id),
                tombstone: kept
                    .tombstones
                    .iter()
                    .find(|t| t.agent_id == request.agent_id),
                key_tombstone: kept.tombstones.iter().find(|t| t.key == request.key),
            };
            decide_intake(&view, request, now)
        };
        match &decided {
            Ok(Intake::Entered(entry)) => kept.intake.push(entry.clone()),
            Ok(Intake::Again(entry)) => {
                for kept_one in &mut kept.intake {
                    if kept_one.agent_id == entry.agent_id && kept_one.key == entry.key {
                        *kept_one = entry.clone();
                    }
                }
            }
            Err(_) => {}
        }
        Ok(IntakeTaken { lapsed, decided })
    }

    async fn intake(&self, now: Timestamp) -> Result<IntakeRead, StoreError> {
        let kept = self.kept();
        let mut entries: Vec<IntakeEntry> = kept
            .intake
            .iter()
            .filter(|entry| !entry.lapsed_at(now))
            .cloned()
            .collect();
        entries.sort_by_key(|entry| entry.entered_at);
        Ok(IntakeRead {
            entries,
            unreadable: kept
                .unreadable_intake
                .iter()
                .filter(|unreadable| !unreadable.lapsed_at(now))
                .count(),
        })
    }

    async fn approve_intake(
        &self,
        agent_id: AgentId,
        key: PublicKey,
        now: Timestamp,
    ) -> Result<IntakeApproval, StoreError> {
        let now = to_the_millisecond(now);
        let mut kept = self.kept();
        let decided = {
            let view = IntakeApprovalView {
                entries: &kept.intake,
                agents: &kept.agents,
                tombstone: kept.tombstones.iter().find(|t| t.agent_id == agent_id),
                key_tombstone: kept.tombstones.iter().find(|t| t.key == key),
            };
            decide_intake_approval(&view, agent_id, &key, now)
        };
        let approved = decided.approved.as_ref().ok();
        let dropped: Vec<(AgentId, PublicKey)> = decided
            .dropped
            .iter()
            .map(|dropped| (dropped.agent_id, dropped.key))
            .collect();
        let gone: Vec<(AgentId, PublicKey)> = approved
            .map(|approved| (approved.record.agent_id, approved.record.key))
            .into_iter()
            .chain(dropped.iter().copied())
            .collect();
        kept.intake
            .retain(|entry| !gone.contains(&(entry.agent_id, entry.key)));
        kept.summaries
            .retain(|(id, key), _| !dropped.contains(&(*id, *key)));
        if let Some(approved) = approved {
            kept.agents.push(kept_agent(approved.record.clone()));
            kept.bindings.insert(agent_id, approved.kind);
            kept.machines.insert(agent_id, (approved.machine, None));
        }
        Ok(decided)
    }

    async fn approve_intake_list(
        &self,
        chosen: &ApprovalSelection,
        now: Timestamp,
    ) -> Result<IntakeApprovals, StoreError> {
        let held = self
            .list_hold
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(held) = held {
            self.list_waits.store(true, Ordering::SeqCst);
            // Released or dropped, the approval goes on alike.
            let _ = held.await;
        }
        assert!(
            !self.list_panics.swap(false, Ordering::SeqCst),
            "the approval of a list panicked, as asked"
        );
        let now = to_the_millisecond(now);
        let mut kept = self.kept();
        let tombstoned_ids: Vec<AgentId> = kept.tombstones.iter().map(|t| t.agent_id).collect();
        let tombstoned_keys: Vec<PublicKey> = kept.tombstones.iter().map(|t| t.key).collect();
        let decided = decide_intake_approvals(
            &IntakeApprovalsView {
                entries: &kept.intake,
                agents: &kept.agents,
                tombstoned_ids: &tombstoned_ids,
                tombstoned_keys: &tombstoned_keys,
            },
            chosen,
            now,
        );
        let dropped: Vec<(AgentId, PublicKey)> = match &decided {
            IntakeApprovals::Applied { dropped, .. } => dropped
                .iter()
                .map(|dropped| (dropped.entry.agent_id, dropped.entry.key))
                .collect(),
            IntakeApprovals::Refused { unapprovable, .. } => unapprovable
                .iter()
                .map(|entry| (entry.agent_id, entry.key))
                .collect(),
        };
        let gone: Vec<(AgentId, PublicKey)> = match &decided {
            IntakeApprovals::Applied { approved, .. } => approved
                .iter()
                .map(|approved| (approved.record.agent_id, approved.record.key))
                .chain(dropped.iter().copied())
                .collect(),
            IntakeApprovals::Refused { .. } => dropped.clone(),
        };
        kept.intake
            .retain(|entry| !gone.contains(&(entry.agent_id, entry.key)));
        kept.summaries
            .retain(|(id, key), _| !dropped.contains(&(*id, *key)));
        if let IntakeApprovals::Applied { approved, .. } = &decided {
            for approved in approved {
                let agent_id = approved.record.agent_id;
                kept.agents.push(kept_agent(approved.record.clone()));
                kept.bindings.insert(agent_id, approved.kind);
                kept.machines.insert(agent_id, (approved.machine, None));
            }
        }
        Ok(decided)
    }

    async fn reject_intake(
        &self,
        agent_id: AgentId,
        key: PublicKey,
        now: Timestamp,
    ) -> Result<Option<IntakeEntry>, StoreError> {
        let mut kept = self.kept();
        // An entry it can't read under the ID and key fails the rejection,
        // which deletes nothing, as the store's rolls back.
        if kept.unreadable_intake.iter().any(|unreadable| {
            unreadable.under == Some((agent_id, key)) && !unreadable.lapsed_at(now)
        }) {
            return Err(StoreError::Corrupt {
                detail: "an entry of the intake under the machine ID and key can't be read"
                    .to_owned(),
            });
        }
        let at = kept.intake.iter().position(|entry| {
            entry.agent_id == agent_id && entry.key == key && !entry.lapsed_at(now)
        });
        let removed = at.map(|at| kept.intake.remove(at));
        if removed.is_some() {
            kept.summaries.remove(&(agent_id, key));
        }
        Ok(removed)
    }
}
