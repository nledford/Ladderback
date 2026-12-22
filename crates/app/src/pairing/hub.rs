use std::collections::HashSet;
use std::fmt;
use std::sync::{Arc, Mutex, PoisonError};

use domain::fleet::{
    Accepts, Ack, AgentEnvelope, AgentRecord, Approval, Binding, BindingKind, EpochSeconds,
    FIRST_SEQUENCE, Holder, HubEnvelope, HubRecoveries, Ingest, KeyFile, KitGroupAsks, KitOpenings,
    MESSAGE_LIFE, MachineZone, Nonce, PairRefusal, PayloadDigest, PublicKey, Refused, SameSittings,
    SeedFile, Shape, ShapesRead, SignedMessage, SigningSeed, WireName, ack_kind, grants_kind,
    heartbeat_kind, plans_kind, progress_kind, release_kind, released_kind, report_kind,
    repos_kind, withheld_kind,
};
use domain::maintenance::RepositoryReports;
use domain::{AgentId, TimeZoneDatabase, Timestamp};

use super::wire::{
    ack_payload, grant_pages, grants_payload, read_release, read_report, released_payload,
    withheld_payload,
};
use crate::access::Access;
use crate::ownership::{Granting, RecoveryEnd, RepositoryOwners};
use crate::ports::{
    AgentRegistry, Clock, ConfigStore, EventBus, Identity, IdentityError, KitViews, KitViewsError,
    Random, RandomUnavailable, ReportInbox, Signing, SigningError, StoreError,
};

mod approval;
mod commands;
mod connections_refused;
mod dialog;
mod fleet;
mod kit;
mod lease_proof;
mod live;
mod logged;
mod offline;
mod pages_in;
mod presence;
mod proof;
mod reads;
mod recover;
mod refused;
mod removal;
#[cfg(test)]
mod tests;
mod welcome;

pub use approval::NamedForApproval;
pub use commands::{CommandAsk, CommandAskRefused};
pub use dialog::{
    AgentsListed, ApprovalAsk, ApprovalsAsk, MadeToken, RecoveryAsk, RemovalAsk, TokenAsk,
    TokenAskRefused, UnusedTokens,
};
pub use fleet::Machine;
pub use kit::{
    KitAsk, KitAskRefused, KitConfirmRefused, KitConfirmation, KitDownload, KitGroupAsk, KitShown,
    KitState, RecoveryKit, RecoveryKitCommand,
};
pub use lease_proof::{proven_floors, signed_grants};
pub use live::{progress_dto, time_of};
pub use offline::{MACHINES_WATCHED_EVERY, WatchMachines};
use pages_in::PagesIn;
pub use presence::{CloseConnection, CommandQueue, OutgoingCommand};
pub use reads::{ReadAsk, ReadAskRefused};
pub use recover::{
    Folder, HubRecovery, KitClaim, KitFingerprint, MIN_NUMBERS_LEFT, MachineRecorded,
    RecoverRefused, Recovered, kit_recovery_number,
};
pub use refused::{RefusedBecause, RefusedClaim};

/// The hub's side of pairing: its keys, its tokens, and its answers to an
/// agent's `Connect` and `Pair`.
pub struct HubPairing {
    registry: Arc<dyn AgentRegistry>,
    identity: Arc<dyn Identity>,
    signing: Arc<dyn Signing>,
    random: Arc<dyn Random>,
    clock: Arc<dyn Clock>,
    /// The hub's build, as `--version` names it, which `Welcome` carries.
    version: String,
    /// The sign-in by the admin password, when it is on: a token asked for
    /// on the web is confirmed by that password, entered again.
    access: Option<Arc<Access>>,
    /// Where the hub keeps its agents' reports, when it takes them: with
    /// none, it closes each connection after `Welcome`.
    inbox: Option<Arc<dyn ReportInbox>>,
    /// Who maintains each repository, when the hub decides it: with none,
    /// it counts an agent's `ReposSnapshot` and `ReleaseAck` and answers
    /// neither.
    owners: Option<Arc<RepositoryOwners>>,
    /// The hub's own configuration, which names the repositories its
    /// dashboard shows refused claims on: with none, each goes by its
    /// short ID (decision 210).
    config: Option<Arc<dyn ConfigStore>>,
    /// The agents whose oldest reports the hub let go of past the cap since
    /// it started: it warns of each once.
    warned_full: Mutex<HashSet<AgentId>>,
    /// The agents that sent a report far behind the last the hub took of
    /// them since it started: it warns of each once (#1387).
    warned_behind: Mutex<HashSet<AgentId>>,
    /// Where the hub tells its browsers that a machine started waiting,
    /// was approved or reported (#569).
    events: Option<Arc<dyn EventBus>>,
    /// The machine IDs under which the hub refused a computer since it
    /// started, and why: it warns of each once for each reason (decisions
    /// 150 and 185).
    warned: Mutex<HashSet<(Warned, AgentId)>>,
    /// How many entries of machines waiting after a recovery the hub
    /// couldn't read the last time it listed them: it warns of them again
    /// only once the count changes.
    warned_unreadable: Mutex<usize>,
    /// Whether the hub warned it is in recovery mode since it entered it.
    warned_recovering: Mutex<bool>,
    /// Whether the hub warned, since its start, that its recovery hold
    /// withholds a machine's grants.
    warned_held: Mutex<bool>,
    /// Serializes ownership decisions and grant signing, so recovery cannot
    /// begin between the recovery check and the signed answer.
    granting: futures::lock::Mutex<()>,
    /// The approved machines whose sync connection the hub holds.
    presence: presence::Presence,
    /// The reads sent to machines and waited on (decision 204).
    reads: reads::Reads,
    /// The approvals the passwords that made this run's tokens still stand
    /// for (decision 193, answer 1): kept in memory, so a restart lets them
    /// go and an approval asks for the step-up again.
    sittings: Mutex<SameSittings>,
    /// Where the views of the Recovery Kit are kept: a hub that keeps none
    /// shows no kit.
    kit_views: Option<Arc<dyn KitViews>>,
    /// The group of the seed the kit's confirmation asked each session
    /// for: kept in memory, so a restart lets them go and the page asks
    /// again.
    kit_groups: Mutex<KitGroupAsks>,
    /// The sessions whose step-up opened the kit's page, which covers its
    /// Download for a while: kept in memory, so a restart lets them go and
    /// the page asks for the password again.
    kit_openings: Mutex<KitOpenings>,
    /// The connections the hub refused of its registered machines, by
    /// machine, until an approved machine's connection goes live or sends
    /// any frame after the `Welcome`, or the hub sends a waiting machine's
    /// its `Welcome` (#2031, #2210).
    refused_connections:
        Mutex<std::collections::BTreeMap<AgentId, domain::fleet::RefusedConnection>>,
}

/// The hub's answer to a proved agent's `Hello`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HelloAnswer {
    /// The signed `Welcome`, and whether the `Hello` stated where the
    /// agent's outbox stands: an agent that did can start a new epoch, so
    /// the hub refuses its report at a place taken that isn't the one taken
    /// there (decision 177).
    Welcome {
        envelope: HubEnvelope,
        outbox_stated: bool,
    },
    /// A signed refusal: another computer holds the agent's ID (decision
    /// 150); or, to a machine waiting after a recovery, the intake is full
    /// or a person removed it (decision 185).
    Refused(Refused),
}

/// Why the hub refused a computer under a machine ID, as it warns of each
/// once: the warnings of a registered machine and of one waiting after a
/// recovery are apart, so a copy refused while the machine waited leaves
/// the warning of a copy refused once it is approved.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Warned {
    /// A second computer under a registered agent's ID (decision 150).
    SecondComputer,
    /// A second computer under a waiting machine's ID and key (decision
    /// 185).
    SecondWaiting,
    /// A machine whose own waiting entry the hub can't read (decision 185).
    UnreadableWaiting,
    /// A machine whose pairing summary the hub can't read (#2218).
    UnreadableSummary,
}

/// The hub's answer to an agent's proof.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProofAnswer {
    /// The proof holds: the agent's record as the registry now keeps it.
    Proved(AgentRecord),
    /// The proof was refused, signed.
    Refused(Refused),
    /// The proof holds under the key the machine sent, a machine the
    /// registry doesn't know, while the hub's recovery from its Recovery
    /// Kit holds: its `Hello` is taken to the intake (§16, decision 185).
    Waiting(PublicKey),
}

/// Why the hub takes no message from a proved agent. Each closes the
/// connection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MessageRefused {
    /// The signature doesn't hold under the agent's key on this connection.
    Unsigned,
    /// Not the sequence number the hub expects next.
    OutOfSequence,
    /// A payload that doesn't read as its kind's, or a first message that
    /// isn't a `Hello`: as from a build whose frames the hub can't read, so
    /// the transport closes it by the builds (#2031).
    Unexpected,
    /// A message the hub read and won't take: from a machine removed or
    /// registered since its proof, of a kind this hub keeps nothing of, or
    /// a report's page out of order or holding more than a page can
    /// (#2213). The hub closes `protocol-error` and records nothing
    /// (#2031).
    NotTaken,
    /// A report at a place the hub took that isn't the report it took
    /// there, from an agent whose `Hello` stated its outbox: the hub
    /// acknowledges nothing, so the agent keeps the report, and the agent's
    /// next `Hello` is told to start a new epoch (decision 177).
    Diverged,
}

/// The hub key, with its seed, the recovery key's public half and the
/// recoveries the hub keeps, read once at the hub's start.
pub struct HubKeys {
    seed: SigningSeed,
    key: PublicKey,
    recovery_key: PublicKey,
    /// Sent in every `Challenge`, so a paired machine follows them
    /// (decision 203).
    recoveries: HubRecoveries,
}

impl HubKeys {
    /// The hub key every agent pins.
    pub const fn key(&self) -> &PublicKey {
        &self.key
    }

    /// The hub key's seed, which the loopback connector signs a hub's
    /// answer it changes with.
    #[cfg(feature = "fakes")]
    pub(crate) const fn seed(&self) -> &SigningSeed {
        &self.seed
    }

    /// The recoveries the hub keeps, oldest first.
    #[cfg(test)]
    pub(crate) fn recoveries(&self) -> &[domain::fleet::Recovery] {
        self.recoveries.as_slice()
    }

    /// The recovery key's public half, which `Paired` gives the agent.
    pub const fn recovery_key(&self) -> &PublicKey {
        &self.recovery_key
    }
}

impl fmt::Debug for HubKeys {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HubKeys")
            .field("key", &self.key)
            .field("recovery_key", &self.recovery_key)
            .finish_non_exhaustive()
    }
}

/// What the hub's keys came to at its start.
#[derive(Debug)]
pub enum HubStart {
    /// The keys are read from the data folder, or made on a first start.
    Keys(HubKeys),
    /// A key file is gone while agents are registered. No new key is made,
    /// which would lock every agent out; the hub runs, and every agent's
    /// session is refused, until the file is restored (§16, decision 120,
    /// "The hub key").
    Unserved(KeyFile),
}

/// What the hub keeps of one connection between its `Challenge` and the
/// agent's next message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HubHandshake {
    agent_id: AgentId,
    agent_nonce: Nonce,
    hub_nonce: Nonce,
    kind: BindingKind,
    binding: Binding,
}

/// Why the hub couldn't take a step. None carries a key, a seed or a
/// token's text (I4); the transport drops the connection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HubPairingError {
    /// A key file is gone while agents are registered: a new key would
    /// lock out every agent that pinned the old one, so none is made.
    KeyMissing {
        file: KeyFile,
    },
    /// A token's life outside 5 minutes to 24 hours was asked for.
    TokenLife,
    /// As many tokens as the limit allows are unused; one must be used,
    /// lapse or be revoked first.
    TooManyUnusedTokens,
    /// The agent named binding kind 1 on a session that has no exporter.
    BindingUnavailable,
    Identity(IdentityError),
    Registry(StoreError),
    Signing(SigningError),
    Random(RandomUnavailable),
    /// The views of the Recovery Kit couldn't be read or written.
    KitViews(KitViewsError),
}

impl From<IdentityError> for HubPairingError {
    fn from(error: IdentityError) -> Self {
        Self::Identity(error)
    }
}

impl From<StoreError> for HubPairingError {
    fn from(error: StoreError) -> Self {
        Self::Registry(error)
    }
}

impl From<SigningError> for HubPairingError {
    fn from(error: SigningError) -> Self {
        Self::Signing(error)
    }
}

impl From<RandomUnavailable> for HubPairingError {
    fn from(error: RandomUnavailable) -> Self {
        Self::Random(error)
    }
}

impl HubPairing {
    pub fn new(
        registry: Arc<dyn AgentRegistry>,
        identity: Arc<dyn Identity>,
        signing: Arc<dyn Signing>,
        random: Arc<dyn Random>,
        clock: Arc<dyn Clock>,
        version: String,
    ) -> Self {
        Self {
            registry,
            identity,
            signing,
            random,
            clock,
            version,
            access: None,
            inbox: None,
            owners: None,
            config: None,
            warned_full: Mutex::default(),
            warned_behind: Mutex::default(),
            events: None,
            warned: Mutex::default(),
            warned_unreadable: Mutex::default(),
            warned_recovering: Mutex::default(),
            warned_held: Mutex::default(),
            granting: futures::lock::Mutex::new(()),
            presence: presence::Presence::default(),
            reads: reads::Reads::default(),
            sittings: Mutex::default(),
            kit_views: None,
            kit_groups: Mutex::default(),
            kit_openings: Mutex::default(),
            refused_connections: Mutex::default(),
        }
    }

    /// This pairing with sign-in by the admin password on, which a token
    /// asked for on the web is then confirmed by ([`Self::make_token_asked`]).
    #[must_use]
    pub fn with_access(mut self, access: Arc<Access>) -> Self {
        self.access = Some(access);
        self
    }

    /// This pairing taking an approved agent's reports into `inbox` after
    /// `Welcome`, on the same connection (§7.2).
    #[must_use]
    pub fn with_inbox(mut self, inbox: Arc<dyn ReportInbox>) -> Self {
        self.inbox = Some(inbox);
        self
    }

    /// This pairing keeping the views of its Recovery Kit in `views`.
    #[must_use]
    pub fn with_kit_views(mut self, views: Arc<dyn KitViews>) -> Self {
        self.kit_views = Some(views);
        self
    }

    /// This pairing telling `events` of its machines (#569).
    #[must_use]
    pub fn with_events(mut self, events: Arc<dyn EventBus>) -> Self {
        self.events = Some(events);
        self
    }

    /// This pairing deciding, by `owners`, which agent maintains each
    /// repository its approved agents report, and answering each
    /// `ReposSnapshot` with signed `RepoGrants` and each `ReleaseAck` with
    /// `Released` (§7.2, §7.3).
    #[must_use]
    pub fn with_owners(mut self, owners: Arc<RepositoryOwners>) -> Self {
        self.owners = Some(owners);
        self
    }

    /// This pairing naming each repository its dashboard shows a refused
    /// claim on by the alias `config`, the hub's own configuration, gives
    /// it (decision 210).
    #[must_use]
    pub fn with_config(mut self, config: Arc<dyn ConfigStore>) -> Self {
        self.config = Some(config);
        self
    }

    /// The approvals the passwords that made tokens still stand for.
    fn sittings(&self) -> std::sync::MutexGuard<'_, SameSittings> {
        self.sittings.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A seed no one can guess.
    fn fresh_seed(&self) -> Result<SigningSeed, HubPairingError> {
        Ok(SigningSeed::from_bytes(self.random.token()?))
    }

    /// A new hub key's seed, kept in its file: made only while no agent is
    /// registered, and only once every unused token, each of which carries
    /// the key it replaces, is voided (§16, decision 120, "Rotation,
    /// recovery and the handover chain"). The tokens are voided first, so
    /// a start cut short between the two leaves no token of the old key
    /// usable, and the next start makes the key.
    async fn new_hub_seed(&self) -> Result<SigningSeed, HubPairingError> {
        if !self.registry.void_tokens_for_new_key().await? {
            return Err(HubPairingError::KeyMissing {
                file: KeyFile::HubKey,
            });
        }
        let seed = self.fresh_seed()?;
        Ok(self.identity.keep_seed(SeedFile::HubKey, seed).await?)
    }

    /// The recovery seed its file holds, or a new one kept in it while no
    /// agent is registered.
    async fn recovery_seed(&self) -> Result<SigningSeed, HubPairingError> {
        if let Some(seed) = self.identity.seed(SeedFile::RecoverySeed).await? {
            return Ok(seed);
        }
        if !self.registry.agents().await?.is_empty() {
            return Err(HubPairingError::KeyMissing {
                file: KeyFile::RecoveryKey,
            });
        }
        let seed = self.fresh_seed()?;
        Ok(self
            .identity
            .keep_seed(SeedFile::RecoverySeed, seed)
            .await?)
    }

    /// The hub's keys: the hub key and the recovery key, made while no
    /// agent is registered and read from the data folder after that (§16,
    /// decision 120, "The key's life"). A new hub key voids every unused
    /// token. The recovery seed is kept before its public half, so a start
    /// cut short between the two makes the same recovery key the next
    /// time; once the Recovery Kit is confirmed only the public half is
    /// left, and it is enough.
    pub async fn keys(&self) -> Result<HubKeys, HubPairingError> {
        // A recovery cut short once it was kept is finished first, so no
        // key it replaced is read (§16, decision 120).
        recover::finish_recovery(self.identity.as_ref(), self.signing.as_ref()).await?;
        let seed = match self.identity.seed(SeedFile::HubKey).await? {
            Some(seed) => seed,
            None => self.new_hub_seed().await?,
        };
        let key = self.signing.public_key(&seed)?;
        let recovery_key = match self.identity.recovery_key().await? {
            Some(kept) => kept,
            None => {
                let public = self.signing.public_key(&self.recovery_seed().await?)?;
                self.identity.keep_recovery_key(public).await?
            }
        };
        let recoveries = self.identity.recoveries().await?;
        Ok(HubKeys {
            seed,
            key,
            recovery_key,
            recoveries,
        })
    }

    /// The hub's start: its start window opened, so it waits for every
    /// agent approved before now (§16, decision 178), and its keys made on
    /// a first start and read after that, so a key file that can't be read
    /// is found here, and not by the first agent or token that asks
    /// (decision 120, "The key's life"). A key file gone while agents are
    /// registered isn't a failed start: the hub runs without a key, makes
    /// none, and refuses every agent's session ([`HubStart::Unserved`], "The
    /// hub key").
    pub async fn start(&self) -> Result<HubStart, HubPairingError> {
        if let Some(owners) = &self.owners {
            owners.open().await?;
        }
        match self.keys().await {
            Ok(keys) => Ok(HubStart::Keys(keys)),
            Err(HubPairingError::KeyMissing { file }) => Ok(HubStart::Unserved(file)),
            Err(error) => Err(error),
        }
    }

    /// Drops every agent that waited for approval
    /// [`PENDING_LIFE`](domain::fleet::PENDING_LIFE) or
    /// longer, now, and logs each: the lapse is taken whenever the hub
    /// reads its agents, so no timer is needed (decision 154).
    async fn drop_lapsed(&self) -> Result<(), HubPairingError> {
        for agent in self.registry.drop_lapsed(self.clock.now()).await? {
            log::info!("{}", logged::lapsed(&agent));
        }
        Ok(())
    }

    /// Whether a machine the registry doesn't know may wait for approval
    /// under its own machine ID and key: while the recovery hold runs on a
    /// hub that keeps a recovery, as one recovered from its Recovery Kit
    /// does (§16, decision 185). A hold without a recovery is a recovery
    /// cut short, which no machine can follow, and one the hub can't read
    /// can't tell it was recovered from a kit: neither opens it.
    fn intake_open(&self, keys: &HubKeys) -> bool {
        matches!(
            self.hold(),
            crate::recovery_hold::HoldStanding::Running { .. }
        ) && !keys.recoveries.as_slice().is_empty()
    }

    /// Every agent the registry holds once the lapsed ones are dropped.
    async fn registered(&self) -> Result<Vec<AgentRecord>, HubPairingError> {
        self.drop_lapsed().await?;
        Ok(self.registry.agents().await?)
    }

    /// The connection's state after the `Welcome` to `agent`, when the hub
    /// takes its reports: none for a pending agent, whose reports wait in
    /// its outbox, nor on a hub that keeps no reports, which closes after
    /// the `Welcome` (§7.2). `outbox_stated` says the agent's `Hello`
    /// stated where its outbox stands, so it can start a new epoch.
    pub(super) fn syncing(
        &self,
        handshake: HubHandshake,
        agent: &AgentRecord,
        outbox_stated: bool,
        accepts: Option<Accepts>,
        reads: ShapesRead,
    ) -> Option<Syncing> {
        let approved = Approval::of(agent.status) == Approval::Approved;
        (approved && self.inbox.is_some()).then(|| {
            let next = FIRST_SEQUENCE.saturating_add(1);
            Syncing {
                handshake,
                agent_id: agent.agent_id,
                agent_key: agent.key,
                outbox_stated,
                next_received: next,
                next_sent: next,
                accepts,
                paged: reads.reads(Shape::PagedReports),
                report: None,
            }
        })
    }

    /// The hub's answer to `message`, the agent's next after its `Hello`,
    /// when it holds: signed by the agent's key on this connection with the
    /// next sequence number. A report is kept unless the hub took it
    /// before, and acknowledged either way; a `ReposSnapshot` is answered,
    /// once its last page is in, with the agent's grants, in pages to an
    /// agent that reads them, and a `ReleaseAck` with `Released`; a
    /// snapshot of plans is kept and acknowledged; a progress is kept and
    /// not answered; a message of another kind is counted and acted on in
    /// no way. A message between the pages of a report refuses the report
    /// (#2213).
    pub(super) async fn take_message(
        &self,
        keys: &HubKeys,
        syncing: &mut Syncing,
        message: &AgentEnvelope,
    ) -> Result<Result<Vec<HubEnvelope>, MessageRefused>, HubPairingError> {
        let handshake = &syncing.handshake;
        let signed = SignedMessage::AgentMessage {
            hub_key: keys.key,
            agent_id: handshake.agent_id,
            agent_nonce: handshake.agent_nonce,
            hub_nonce: handshake.hub_nonce,
            binding: handshake.binding,
            sequence: message.seq,
            kind: &message.kind,
            payload: PayloadDigest::of(&message.payload),
        };
        if !self
            .signing
            .verify(&syncing.agent_key, &signed.to_bytes(), &message.signature)
        {
            return Ok(Err(MessageRefused::Unsigned));
        }
        if message.seq != syncing.next_received {
            return Ok(Err(MessageRefused::OutOfSequence));
        }
        syncing.next_received = syncing.next_received.saturating_add(1);
        if message.kind == repos_kind() {
            let answers = match self.take_repos(keys, syncing, &message.payload).await? {
                Ok(answers) => answers,
                Err(refused) => return Ok(Err(refused)),
            };
            return answers
                .into_iter()
                .map(|(kind, payload)| self.signed_for(keys, syncing, kind, payload))
                .collect::<Result<Vec<_>, _>>()
                .map(Ok);
        }
        if syncing.report.is_some() {
            return Ok(Err(MessageRefused::NotTaken));
        }
        let now = self.clock.now();
        let answered = if message.kind == report_kind() {
            self.take_report(
                syncing.agent_id,
                syncing.outbox_stated,
                &message.payload,
                now,
            )
            .await?
        } else if message.kind == release_kind() {
            self.take_release(syncing.agent_id, &message.payload, now)
                .await?
        } else if message.kind == plans_kind() {
            self.take_plans(syncing.agent_id, &message.payload).await?
        } else if message.kind == progress_kind() {
            self.take_progress(syncing.agent_id, &message.payload)
                .await?
        } else if message.kind == heartbeat_kind() {
            self.take_heartbeat(syncing.agent_id, &message.payload)
        } else if message.kind == domain::fleet::command_result_kind() {
            self.take_command_result(syncing.agent_id, &message.payload)
        } else if message.kind == domain::fleet::read_result_kind() {
            self.take_read_result(syncing.agent_id, &message.payload)
        } else {
            return Ok(Ok(Vec::new()));
        };
        let (kind, payload) = match answered {
            Ok(Some(answer)) => answer,
            Ok(None) => return Ok(Ok(Vec::new())),
            Err(refused) => return Ok(Err(refused)),
        };
        Ok(Ok(vec![self.signed_for(keys, syncing, kind, payload)?]))
    }

    /// `kind` holding `payload`, the hub's next message to the agent
    /// `syncing` holds, signed for its connection with the hub's next
    /// sequence number, expiring [`MESSAGE_LIFE`] from now.
    pub(super) fn signed_for(
        &self,
        keys: &HubKeys,
        syncing: &mut Syncing,
        kind: WireName,
        payload: Vec<u8>,
    ) -> Result<HubEnvelope, HubPairingError> {
        let handshake = &syncing.handshake;
        let sequence = syncing.next_sent;
        let expires_at = EpochSeconds::from_seconds(
            EpochSeconds::from_timestamp(self.clock.now())
                .unwrap_or(EpochSeconds::from_seconds(0))
                .seconds()
                .saturating_add(MESSAGE_LIFE),
        );
        let answer = SignedMessage::HubMessage {
            hub_key: keys.key,
            agent_id: handshake.agent_id,
            agent_nonce: handshake.agent_nonce,
            hub_nonce: handshake.hub_nonce,
            binding: handshake.binding,
            sequence,
            expires_at,
            kind: &kind,
            payload: PayloadDigest::of(&payload),
        };
        let signature = self.signing.sign(&keys.seed, &answer.to_bytes())?;
        syncing.next_sent = sequence.saturating_add(1);
        Ok(HubEnvelope {
            kind,
            seq: sequence,
            expires_at,
            payload,
            signature,
        })
    }

    /// Keeps `agent`'s report unless the hub took it before, and answers
    /// with its acknowledgement either way, but for a report that diverged
    /// from the one taken at its place from an agent whose `Hello` stated
    /// its outbox (`outbox_stated`): that one is refused, unacknowledged,
    /// and the agent starts a new epoch at its next `Hello` (decision 177).
    /// An agent that stated nothing, as 0.6.0's, can't: its report is
    /// acknowledged as taken, and the hub warns once.
    async fn take_report(
        &self,
        agent: AgentId,
        outbox_stated: bool,
        payload: &[u8],
        now: Timestamp,
    ) -> Result<Answered, HubPairingError> {
        let Some(inbox) = &self.inbox else {
            return Ok(Err(MessageRefused::NotTaken));
        };
        let Ok(entry) = read_report(payload) else {
            return Ok(Err(MessageRefused::Unexpected));
        };
        let taken = inbox.ingest(agent, &entry, now).await?;
        if taken.diverged && outbox_stated {
            return Ok(Err(MessageRefused::Diverged));
        }
        if let Some(dropped) = taken.dropped {
            self.warn_full(agent, dropped);
        }
        if taken.ingest == Ingest::New {
            self.tell(fleet::reported(agent, &entry.report)).await;
        }
        if taken.ingest == Ingest::Behind {
            self.warn_behind(agent, || logged::reports_behind(agent, entry.seq));
        } else if taken.diverged {
            self.warn_behind(agent, || logged::reports_diverged(agent, entry.seq));
        }
        let payload = ack_payload(Ack {
            epoch: entry.epoch,
            seq: entry.seq,
        });
        Ok(Ok(Some((ack_kind(), payload))))
    }

    /// Decides the repositories `agent`'s report names, every page of it,
    /// with the floors whose proof holds, and answers with every lease it
    /// holds, each entry signed apart as well, at the hub's time, in pages
    /// when `paged`; in recovery mode, with `GrantsWithheld`. An agent no
    /// longer approved is answered with nothing and the connection ends.
    async fn grant(
        &self,
        owners: &RepositoryOwners,
        keys: &HubKeys,
        agent: AgentId,
        reports: &RepositoryReports,
        paged: bool,
    ) -> Result<Result<Vec<(WireName, Vec<u8>)>, MessageRefused>, HubPairingError> {
        let _granting = self.granting.lock().await;
        let proven = proven_floors(
            self.signing.as_ref(),
            keys,
            agent,
            reports,
            self.clock.now(),
        );
        let granting = owners.grant(agent, reports, &proven).await;
        // Decision 210: told before the answer is signed or sent, and even
        // when a step after the report's transaction fails, since that
        // transaction may have changed the claims it refused; only a
        // machine not approved had nothing stored. An error before the
        // transaction tells too: a page reads its machines again for
        // nothing.
        if !matches!(granting, Ok(Granting::NotApproved)) {
            self.tell_claims(agent).await;
        }
        match granting? {
            Granting::Leases {
                generation,
                signed_at,
                leases,
                verdicts,
            } => {
                let grants = signed_grants(
                    self.signing.as_ref(),
                    keys,
                    agent,
                    generation,
                    signed_at,
                    leases,
                )?
                .with_verdicts(verdicts);
                if !paged {
                    return Ok(Ok(vec![(grants_kind(), grants_payload(&grants, None))]));
                }
                // Unreachable today: a report's pages hold at most
                // `page_fits` claims each, and an answer entry is never
                // larger than a claim at its largest, so the answer fits
                // as many pages. Should a change break that, it is said.
                let Some(pages) = grant_pages(&grants) else {
                    log::warn!(
                        "{}",
                        logged::answer_past_pages(
                            agent,
                            grants.grants.len(),
                            grants.refused.len(),
                            grants.deferred.len(),
                        )
                    );
                    return Ok(Err(MessageRefused::NotTaken));
                };
                Ok(Ok(pages
                    .into_iter()
                    .map(|page| (grants_kind(), page))
                    .collect()))
            }
            Granting::Held => {
                {
                    let mut warned = self
                        .warned_held
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner);
                    if !*warned {
                        *warned = true;
                        log::warn!("{}", logged::held(agent));
                    }
                }
                Ok(Ok(vec![(withheld_kind(), withheld_payload())]))
            }
            Granting::Withheld => {
                self.warn_recovering(agent);
                Ok(Ok(vec![(withheld_kind(), withheld_payload())]))
            }
            Granting::NotApproved => Ok(Err(MessageRefused::NotTaken)),
        }
    }

    /// Tells the browsers `agent`'s refused claims may have changed, as
    /// its report's transaction ran (decision 210).
    async fn tell_claims(&self, agent: AgentId) {
        self.tell(api::UiEvent::MachineClaims {
            machine: agent.as_uuid().to_string(),
        })
        .await;
    }

    /// Whether the hub is in recovery mode; a hub that keeps no owners
    /// never is.
    pub async fn recovering(&self) -> Result<bool, HubPairingError> {
        match &self.owners {
            Some(owners) => Ok(owners.recovering().await?),
            None => Ok(false),
        }
    }

    /// Whether only the recovery handover, `hub-recover`, ends the hub's
    /// recovery mode, as on another machine than its data folder records
    /// (decision 137); a hub that keeps no owners never needs it.
    pub fn needs_handover(&self) -> bool {
        self.owners
            .as_ref()
            .is_some_and(|owners| owners.needs_handover())
    }

    /// How the hub's recovery hold stands now: none on a hub that keeps no
    /// owners (decision 185).
    pub fn hold(&self) -> crate::recovery_hold::HoldStanding {
        self.owners
            .as_ref()
            .map_or(crate::recovery_hold::HoldStanding::None, |owners| {
                owners.hold()
            })
    }

    /// Ends recovery mode, once a person's step-up holds; a hub that keeps
    /// no owners was never in it.
    async fn end_recovery(&self) -> Result<RecoveryEnd, HubPairingError> {
        let Some(owners) = &self.owners else {
            return Ok(RecoveryEnd::NotRecovering);
        };
        let ended = owners.end_recovery().await?;
        if ended == RecoveryEnd::Ended {
            *self
                .warned_recovering
                .lock()
                .unwrap_or_else(PoisonError::into_inner) = false;
            log::warn!("{}", logged::recovered());
        }
        Ok(ended)
    }

    /// Warns, once each time the hub enters recovery mode while it runs,
    /// that `agent`'s report found it there.
    fn warn_recovering(&self, agent: AgentId) {
        let mut warned = self
            .warned_recovering
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if !*warned {
            *warned = true;
            log::warn!("{}", logged::recovering(agent));
        }
    }

    /// Ends the lease `agent`'s `ReleaseAck` names, and answers with
    /// `Released`. A release the hub refuses names a lease the agent no
    /// longer holds, so the agent may let go of it all the same: it is
    /// answered alike.
    async fn take_release(
        &self,
        agent: AgentId,
        payload: &[u8],
        now: Timestamp,
    ) -> Result<Answered, HubPairingError> {
        let Some(owners) = &self.owners else {
            return Ok(Ok(None));
        };
        let Ok((repository, epoch)) = read_release(payload) else {
            return Ok(Err(MessageRefused::Unexpected));
        };
        // Either way the agent holds no lease at that epoch any more.
        let _ended = owners.release(agent, &repository, epoch).await?;
        Ok(Ok(Some((
            released_kind(),
            released_payload(&repository, epoch, now),
        ))))
    }

    /// Warns, once per agent while the hub runs, that it lets go of the
    /// agent's oldest reports past the cap, with how many it let go of so
    /// far; the ones after are counted and not logged. Nothing waits
    /// between marking the agent warned and logging, so a step cut short
    /// can't leave it marked unlogged.
    fn warn_full(&self, agent: AgentId, dropped: u64) {
        let first = self
            .warned_full
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(agent);
        if first {
            log::warn!("{}", logged::reports_dropped(agent, dropped));
        }
    }

    /// Warns with `line`, once per agent while the hub runs, that `agent`
    /// sent a report its outbox numbered again from an older place: far
    /// behind the last the hub took of its epoch, or other than the one
    /// taken at its place from an agent that can't start a new epoch; the
    /// ones after are acknowledged as held and not logged (#1387).
    fn warn_behind(&self, agent: AgentId, line: impl FnOnce() -> String) {
        let first = self
            .warned_behind
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(agent);
        if first {
            log::warn!("{}", line());
        }
    }

    /// `refusal`, signed over its code and the connection. A taken
    /// hostname names its holder beside the signed code.
    fn refuse(
        &self,
        keys: &HubKeys,
        handshake: &HubHandshake,
        refusal: &PairRefusal,
    ) -> Result<Refused, HubPairingError> {
        let holder = match refusal {
            PairRefusal::HostnameTaken { holder, last_seen } => Some(Holder {
                hostname: holder.clone(),
                last_seen: EpochSeconds::from_timestamp(*last_seen)
                    .unwrap_or(EpochSeconds::from_seconds(0)),
            }),
            _ => None,
        };
        self.signed_refusal(keys, handshake, refusal.code(), holder)
    }

    /// The refusal `code`, signed over the code and the connection, with
    /// `holder` beside it unsigned.
    fn signed_refusal(
        &self,
        keys: &HubKeys,
        handshake: &HubHandshake,
        code: WireName,
        holder: Option<Holder>,
    ) -> Result<Refused, HubPairingError> {
        let signed = SignedMessage::Refusal {
            hub_key: keys.key,
            agent_id: handshake.agent_id,
            agent_nonce: handshake.agent_nonce,
            hub_nonce: handshake.hub_nonce,
            binding: handshake.binding,
            code: &code,
        };
        let signature = self.signing.sign(&keys.seed, &signed.to_bytes())?;
        Ok(Refused {
            code,
            holder,
            signature,
        })
    }
}

/// `zone` as the hub's copy of the zone database spells it; none for a zone
/// it doesn't know, which the hub holds as unknown rather than guess.
fn known(zone: Option<&MachineZone>) -> Option<MachineZone> {
    zone.and_then(|zone| zone.known_in(&TimeZoneDatabase::bundled()))
}

/// What the hub holds of a connection that carries an approved agent's
/// signed messages after its `Welcome`.
#[derive(Debug)]
pub(super) struct Syncing {
    handshake: HubHandshake,
    agent_id: AgentId,
    agent_key: PublicKey,
    /// Whether the agent's `Hello` stated where its outbox stands, so it can
    /// start a new epoch (decision 177).
    outbox_stated: bool,
    /// The sequence number the agent's next message must carry.
    next_received: u64,
    /// The sequence number of the hub's next message.
    next_sent: u64,
    /// The commands the agent's `Hello` said it takes, `None` when it
    /// didn't say (decision 176).
    accepts: Option<Accepts>,
    /// Whether the agent's signed `Hello` lists `paged-reports`, so the
    /// hub's grants go to it in pages (#2213).
    paged: bool,
    /// The pages of the agent's report taken so far, until its last
    /// (#2213).
    report: Option<PagesIn>,
}

impl Syncing {
    /// The agent whose messages the connection carries.
    pub(super) fn agent_id(&self) -> AgentId {
        self.agent_id
    }

    /// The commands the agent takes on this connection.
    pub(super) fn accepts(&self) -> Option<&Accepts> {
        self.accepts.as_ref()
    }
}

/// The kind and payload the hub answers a message with, when it answers.
type Answered = Result<Option<(WireName, Vec<u8>)>, MessageRefused>;
