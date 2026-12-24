use std::fmt;
use std::sync::Arc;

use domain::fleet::{
    Approval, Binding, BindingKind, Challenge, Connect, HANDSHAKES, Hostname, HubPin, KEY_BYTES,
    MachineZone, Nonce, Pair, PairAnswer, PairBlocked, Paired, PairingAttempt, PairingAttemptId,
    PairingToken, PinPresence, PublicKey, Recovery, Refused, SeedFile, ShapesRead, SignedMessage,
    SigningSeed, decide_one_hub,
};
use domain::maintenance::{HeldLeases, HoldAfterLeaving};
use domain::{AgentId, Uuid};

use super::machine::AskedName;
use crate::ports::{
    Attempt, Clock, DeletionGuard, DriveFlush, Identity, IdentityError, LeaseCache, Outbox,
    PinHold, Random, RandomUnavailable, Signing, SigningError, StoreError,
};

/// The agent's side of pairing: it checks the hub against the token before
/// it sends anything of the token, and pins the hub once it is paired,
/// with when it paired on `clock`. A machine serving as a hub pairs with
/// no hub (I10).
pub struct AgentPairing {
    pub(super) identity: Arc<dyn Identity>,
    signing: Arc<dyn Signing>,
    random: Arc<dyn Random>,
    pub(super) leases: Arc<dyn LeaseCache>,
    /// The reports kept for the hub, dropped as the machine leaves it.
    outbox: Arc<dyn Outbox>,
    pub(super) clock: Arc<dyn Clock>,
    /// The drive the leases are kept on, flushed before a pin is written
    /// that depends on what they dropped.
    drive: Arc<dyn DriveFlush>,
    serving_as_hub: bool,
    /// The markers of the prunes on this machine that are deleting: a
    /// pairing starts only while none is (I1, #2214).
    deletions: Option<Arc<dyn DeletionGuard>>,
}

/// Why this machine may not serve as a hub: it is paired with one, or its
/// pin of a hub can't be read, so it can't tell (I10).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HubModeRefused {
    /// It pins a hub, and reports to it.
    Paired,
    /// Its pin can't be read.
    Unreadable(IdentityError),
}

/// Whether the machine whose key files `identity` keeps may serve as a
/// hub: only while it is paired with none, as a hub reports to no other
/// hub (I10; decisions 120 and 207). It leaves its hub with
/// `ladderback unpair` first (decision 169).
pub async fn hub_mode_allowed(identity: &dyn Identity) -> Result<(), HubModeRefused> {
    let pin = identity.pin().await;
    let presence = match &pin {
        Ok(None) => PinPresence::Unpaired,
        Ok(Some(_)) => PinPresence::Paired,
        Err(_) => PinPresence::Unreadable,
    };
    decide_one_hub(true, presence).map_err(|_| match pin {
        Err(error) => HubModeRefused::Unreadable(error),
        Ok(_) => HubModeRefused::Paired,
    })
}

/// [`AgentPairing::pins_no_other`] of the machine whose key files
/// `identity` keeps, by those alone: `ladderback pair` says a refusal
/// before it asks the person, when it hasn't opened the database (#2219).
pub async fn may_pair(
    identity: &dyn Identity,
    serving_as_hub: bool,
    token: &PairingToken,
) -> Result<(), AgentPairingError> {
    // The pairing would leave this machine paired.
    decide_one_hub(serving_as_hub, PinPresence::Paired)
        .map_err(|_| AgentPairingError::ServingAsHub)?;
    match identity.pin().await? {
        Some(pin) if !pin.pairs_with(token.hub_key()) => {
            Err(AgentPairingError::PinnedToAnotherHub {
                pinned: pin.hub_key,
                token: *token.hub_key(),
            })
        }
        _ => Ok(()),
    }
}

/// What the agent keeps of a pairing between its `Connect` and the hub's
/// `Challenge`: the token, its ID, hostname and machine zone, and its nonce.
pub struct AgentHandshake {
    token: PairingToken,
    agent_id: AgentId,
    hostname: Hostname,
    /// Whether the person chose `hostname`, which a pin of the same hub
    /// then keeps in place of the name it holds (#2179).
    chosen: bool,
    zone: Option<MachineZone>,
    agent_nonce: Nonce,
    kind: BindingKind,
    /// Whether the person lets this hub run commands on this machine
    /// (#2220), bound to the hub key when the pin is written.
    consent: bool,
    /// The pairing attempt this pairing keeps on the deletion guard until
    /// it ends, when there is a guard (I1, #2215).
    attempt: Option<PairingAttemptId>,
}

impl AgentHandshake {
    /// The pairing attempt this pairing keeps, when there is a guard.
    pub fn attempt(&self) -> Option<PairingAttemptId> {
        self.attempt
    }
}

impl fmt::Debug for AgentHandshake {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AgentHandshake")
            .field("agent_id", &self.agent_id)
            .field("hostname", &self.hostname)
            .field("zone", &self.zone)
            .field("kind", &self.kind)
            .finish_non_exhaustive()
    }
}

/// What the agent keeps between its `Pair` and the hub's answer, with the
/// connection attempt whose counter `Pair` carries, and the recoveries the
/// hub's `Challenge` listed.
#[derive(Debug)]
pub struct AwaitingPaired {
    handshake: AgentHandshake,
    agent_key: PublicKey,
    hub_nonce: Nonce,
    binding: Binding,
    attempt: Attempt,
    recoveries: Vec<Recovery>,
}

/// A pairing the hub accepted: the pin the agent keeps, and its own key,
/// whose fingerprint it shows beside the hub's so the person can compare
/// them before approving.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PairedHub {
    pub pin: HubPin,
    pub agent_key: PublicKey,
    /// The hostname the hub holds this machine under, when that isn't the
    /// one the pairing asked for: a pending machine keeps the hostname it
    /// first paired under. `None` when they are the same, and from a hub
    /// that doesn't say.
    pub held_as: Option<Hostname>,
    /// Whether the hub holds this machine approved already, as a machine
    /// that pairs again may be (#1341). `false` from a hub that doesn't
    /// say, so the machine says it is pending, as it did before hubs said.
    pub approved: bool,
    /// Whether the person let the hub run commands on this machine but the
    /// pin has no room to keep it, so the machine refuses them all the same
    /// (decision 259).
    pub consent_not_kept: bool,
}

/// Why the agent stopped a pairing. None carries a seed or the token's text
/// (I4).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AgentPairingError {
    /// The agent pins another hub, and pairs with no other until it leaves
    /// that one with `ladderback unpair` (decision 169).
    PinnedToAnotherHub {
        pinned: PublicKey,
        token: PublicKey,
    },
    /// This machine serves as a hub, and a hub pairs with no other hub
    /// (I10). Nothing was sent.
    ServingAsHub,
    /// The hub that answered has another key than the token's: nothing of
    /// the token was sent.
    HubKeyMismatch,
    /// The hub's proof isn't the token's hub key's signature over this
    /// connection: nothing of the token was sent.
    HubProofInvalid,
    /// The hub speaks no handshake this build speaks.
    NoCommonHandshake,
    /// The token's address is the hub's own TLS, and this session has no
    /// exporter to bind to.
    BindingUnavailable,
    /// An answer the hub didn't sign: treated as a dropped connection, and
    /// nothing in it is acted on.
    Unsigned,
    /// A prune of `repository`, the operation `operation`, is deleting on
    /// this machine: the pairing waits for it to end, since the new hub
    /// may grant the repository to another machine meanwhile (I1, #2214).
    /// Nothing was sent.
    MaintenanceDeleting {
        operation: domain::OperationId,
        repository: domain::RepositoryAlias,
    },
    /// The markers of the prunes that are deleting couldn't be read, so
    /// the machine can't tell whether one is: nothing was sent.
    Deletions(StoreError),
    /// Another pairing of this machine is under way: one pairs at a time,
    /// so a prune deletes only while none is (I1, #2215). Nothing was sent.
    Underway,
    /// After its `Pair` was sent, the pairing couldn't hold the guard to
    /// write its pin: a prune began deleting, another pairing took its
    /// place, or the database couldn't be read (#2215). No pin was
    /// written, but the hub may list this machine already.
    StoppedAfterPair,
    /// After its `Pair` was sent, whether a prune is deleting couldn't be
    /// read, so the pairing wrote no pin (#2215). The hub may list this
    /// machine already.
    StoppedAfterPairUnreadable,
    /// The hub refused the pairing, signed.
    Refused(Refused),
    Identity(IdentityError),
    Signing(SigningError),
    Random(RandomUnavailable),
    /// The machine couldn't forget the leases and epoch floors of the hub
    /// it paired with before: it pins the new hub only once they are gone.
    Leases(StoreError),
    /// The machine couldn't drop the reports it kept for the hub it leaves,
    /// or left before: it keeps its pin as it leaves, and pins no new hub
    /// as it pairs, until they are gone (#2078).
    Outbox(StoreError),
    /// The machine kept the hold after leaving, which ends at `until`, but
    /// `cause` stopped it before it forgot its pin: it is held, and still
    /// paired, until `unpair` runs again (#2078).
    HeldStillPaired {
        until: domain::Timestamp,
        cause: Box<AgentPairingError>,
    },
}

/// Why the agent stops at the hub's `Challenge`, having sent nothing after
/// its `Connect`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChallengeRefused {
    /// The hub that answered has another key than the one the agent
    /// expects.
    HubKeyMismatch,
    /// The hub's proof isn't that key's signature over this connection.
    HubProofInvalid,
    /// The hub speaks no handshake this build speaks.
    NoCommonHandshake,
    /// The agent names the hub's own TLS, and this session has no exporter
    /// to bind to.
    BindingUnavailable,
}

impl From<IdentityError> for AgentPairingError {
    fn from(error: IdentityError) -> Self {
        Self::Identity(error)
    }
}

impl From<SigningError> for AgentPairingError {
    fn from(error: SigningError) -> Self {
        Self::Signing(error)
    }
}

impl From<RandomUnavailable> for AgentPairingError {
    fn from(error: RandomUnavailable) -> Self {
        Self::Random(error)
    }
}

impl From<StoreError> for AgentPairingError {
    fn from(error: StoreError) -> Self {
        Self::Leases(error)
    }
}

impl From<ChallengeRefused> for AgentPairingError {
    fn from(refused: ChallengeRefused) -> Self {
        match refused {
            ChallengeRefused::HubKeyMismatch => Self::HubKeyMismatch,
            ChallengeRefused::HubProofInvalid => Self::HubProofInvalid,
            ChallengeRefused::NoCommonHandshake => Self::NoCommonHandshake,
            ChallengeRefused::BindingUnavailable => Self::BindingUnavailable,
        }
    }
}

/// The binding of a connection on which `challenge` proves the hub holds
/// `hub_key`, answering the agent's `connect` on a session whose
/// `tls-exporter` value is `exporter`; otherwise why the agent sends
/// nothing more on it.
pub(super) fn check_challenge(
    signing: &dyn Signing,
    hub_key: PublicKey,
    connect: &Connect,
    challenge: &Challenge,
    exporter: Option<[u8; KEY_BYTES]>,
) -> Result<Binding, ChallengeRefused> {
    if challenge.hub_key != hub_key {
        return Err(ChallengeRefused::HubKeyMismatch);
    }
    let binding = connect
        .binding_kind
        .binding(exporter)
        .ok_or(ChallengeRefused::BindingUnavailable)?;
    let proof = SignedMessage::HubProof {
        hub_key,
        agent_id: connect.agent_id,
        agent_nonce: connect.agent_nonce,
        hub_nonce: challenge.hub_nonce,
        binding,
        handshakes: challenge.hub_handshakes,
    };
    if !signing.verify(&hub_key, &proof.to_bytes(), &challenge.hub_proof) {
        return Err(ChallengeRefused::HubProofInvalid);
    }
    if challenge.hub_handshakes.bits() & HANDSHAKES.bits() == 0 {
        return Err(ChallengeRefused::NoCommonHandshake);
    }
    Ok(binding)
}

/// Whether `refused` is signed by `hub_key` over the connection the
/// agent's `connect` opened, the hub's `hub_nonce` and `binding`.
pub(super) fn refusal_holds(
    signing: &dyn Signing,
    hub_key: PublicKey,
    connect: &Connect,
    hub_nonce: Nonce,
    binding: Binding,
    refused: &Refused,
) -> bool {
    let signed = SignedMessage::Refusal {
        hub_key,
        agent_id: connect.agent_id,
        agent_nonce: connect.agent_nonce,
        hub_nonce,
        binding,
        code: &refused.code,
    };
    signing.verify(&hub_key, &signed.to_bytes(), &refused.signature)
}

impl AgentHandshake {
    /// The `Connect` this handshake sent.
    const fn connect(&self) -> Connect {
        Connect {
            agent_id: self.agent_id,
            agent_nonce: self.agent_nonce,
            binding_kind: self.kind,
            reads: ShapesRead::OWN_HANDSHAKE,
        }
    }
}

impl AgentPairing {
    pub fn new(
        identity: Arc<dyn Identity>,
        signing: Arc<dyn Signing>,
        random: Arc<dyn Random>,
        leases: Arc<dyn LeaseCache>,
        outbox: Arc<dyn Outbox>,
        clock: Arc<dyn Clock>,
        drive: Arc<dyn DriveFlush>,
    ) -> Self {
        Self {
            identity,
            signing,
            random,
            leases,
            outbox,
            clock,
            drive,
            serving_as_hub: false,
            deletions: None,
        }
    }

    /// This pairing on a machine whose prunes mark on `guard` that they
    /// delete: it starts only while none is deleting (I1, #2214).
    #[must_use]
    pub fn with_deletion_guard(self, guard: Arc<dyn DeletionGuard>) -> Self {
        Self {
            deletions: Some(guard),
            ..self
        }
    }

    /// This pairing on a machine that serves as a hub, which pairs with no
    /// hub (I10).
    #[must_use]
    pub fn serving_as_hub(self) -> Self {
        Self {
            serving_as_hub: true,
            ..self
        }
    }

    /// The agent's `Connect` for a pairing with `token` as `agent_id` under
    /// `hostname`, in the machine zone `zone` (none when its zone has no
    /// IANA name). It names the binding kind of the token's address, and
    /// carries nothing of the token.
    pub async fn connect(
        &self,
        token: PairingToken,
        agent_id: AgentId,
        hostname: impl Into<AskedName>,
        zone: Option<MachineZone>,
    ) -> Result<(Connect, AgentHandshake), AgentPairingError> {
        self.connect_consenting(token, agent_id, hostname, zone, false)
            .await
    }

    /// [`Self::connect`], recording whether the person lets this hub run
    /// commands on this machine (#2220).
    pub async fn connect_consenting(
        &self,
        token: PairingToken,
        agent_id: AgentId,
        hostname: impl Into<AskedName>,
        zone: Option<MachineZone>,
        consent: bool,
    ) -> Result<(Connect, AgentHandshake), AgentPairingError> {
        self.pins_no_other(&token).await?;
        let asked = hostname.into();
        let agent_nonce = Nonce::from_bytes(self.random.token()?);
        let attempt = self.begin_attempt().await?;
        let handshake = AgentHandshake {
            kind: BindingKind::of_token(token.tls()),
            token,
            agent_id,
            chosen: matches!(asked, AskedName::Chosen(_)),
            hostname: asked.into_hostname(),
            zone,
            agent_nonce,
            consent,
            attempt,
        };
        let connect = handshake.connect();
        Ok((connect, handshake))
    }

    /// Begins this pairing's attempt on the guard, when there is one: only
    /// while no prune on this machine is deleting and no other pairing is
    /// under way (I1, #2214, #2215). From then on, a prune deletes nothing
    /// until the attempt ends or lapses.
    async fn begin_attempt(&self) -> Result<Option<PairingAttemptId>, AgentPairingError> {
        if self.deletions.is_none() {
            return Ok(None);
        }
        let mut drawn = [0; 16];
        for (byte, token) in drawn.iter_mut().zip(self.random.token()?) {
            *byte = token;
        }
        let holder = PairingAttemptId::from_uuid(Uuid::from_bytes(drawn));
        self.keep_attempt(holder).await?;
        Ok(Some(holder))
    }

    /// Keeps the attempt `holder` on the guard, renewed now, unless a prune
    /// is deleting or another pairing is under way.
    async fn keep_attempt(&self, holder: PairingAttemptId) -> Result<(), AgentPairingError> {
        let Some(guard) = &self.deletions else {
            return Ok(());
        };
        let attempt = PairingAttempt {
            holder,
            renewed: self.clock.now(),
        };
        match guard.begin_pairing(&attempt).await {
            Ok(Ok(())) => Ok(()),
            Ok(Err(PairBlocked::Deleting {
                operation,
                repository,
            })) => Err(AgentPairingError::MaintenanceDeleting {
                operation,
                repository,
            }),
            // Beginning or renewing an attempt is refused only as under way:
            // only a pin's check says lapsed.
            Ok(Err(PairBlocked::Underway | PairBlocked::Lapsed)) => {
                Err(AgentPairingError::Underway)
            }
            Err(error) => Err(AgentPairingError::Deletions(error)),
        }
    }

    /// Renews `handshake`'s attempt before the pairing waits again, so it
    /// stays live however long the pairing takes; refused as beginning it
    /// is, should it have lapsed meanwhile (#2215).
    pub async fn renew_attempt(&self, handshake: &AgentHandshake) -> Result<(), AgentPairingError> {
        match handshake.attempt {
            Some(holder) => self.keep_attempt(holder).await,
            None => Ok(()),
        }
    }

    /// Writes `pin` holding the guard. The answer may come long after the
    /// last renewal, as to a machine that slept, and the write may stall:
    /// the guard is held, a lock rather than a lease, from a last check to
    /// the pin on disk, so no prune starts deleting under it, whatever the
    /// clock does meanwhile (I1, #2215). Nothing else is written to the
    /// store under it, which would wait on the hold itself.
    async fn write_pin_held(
        &self,
        handshake: &AgentHandshake,
        pin: &HubPin,
    ) -> Result<(), AgentPairingError> {
        let hold = self.hold_for_pin(handshake).await?;
        let written = self.identity.write_pin(pin).await;
        drop(hold);
        Ok(written?)
    }

    /// Holds the guard while this pairing writes its pin, after its `Pair`
    /// was sent: refused, the pairing stops, and the hub may list this
    /// machine already (#2215).
    async fn hold_for_pin(
        &self,
        handshake: &AgentHandshake,
    ) -> Result<Option<Box<dyn PinHold>>, AgentPairingError> {
        let (Some(guard), Some(holder)) = (&self.deletions, handshake.attempt) else {
            return Ok(None);
        };
        let attempt = PairingAttempt {
            holder,
            renewed: self.clock.now(),
        };
        match guard.hold_for_pin(&attempt).await {
            Ok(Ok(hold)) => Ok(Some(hold)),
            Ok(Err(blocked)) => {
                log::warn!(
                    "this pairing stopped after its request reached the hub, as {}: the hub \
                     may list this machine already",
                    match blocked {
                        PairBlocked::Deleting { .. } => "a prune began deleting",
                        PairBlocked::Underway => "another pairing took its place",
                        PairBlocked::Lapsed => "it waited longer than its attempt lasts",
                    }
                );
                Err(AgentPairingError::StoppedAfterPair)
            }
            Err(error) => {
                log::warn!(
                    "this pairing stopped after its request reached the hub, as whether a prune \
                     is deleting couldn't be read ({}): the hub may list this machine already",
                    error.code()
                );
                Err(AgentPairingError::StoppedAfterPairUnreadable)
            }
        }
    }

    /// Ends the attempt `attempt`, however its pairing ended. One that
    /// can't be ended is logged: it lapses ten minutes after its last
    /// renewal, and keeps prunes from deleting until then (#2215).
    pub async fn end_attempt(&self, attempt: Option<PairingAttemptId>) {
        let (Some(guard), Some(holder)) = (&self.deletions, attempt) else {
            return;
        };
        if let Err(error) = guard.end_pairing(holder).await {
            log::warn!(
                "couldn't end this pairing's attempt ({}): prunes delete nothing until it \
                 lapses, ten minutes after its last renewal",
                error.code()
            );
        }
    }

    /// Whether this machine may pair with `token`'s hub: it pins none, or
    /// that one, or, while its pin keeps a forked recovery, either hub of
    /// it (decision 212). It pairs with no other until it leaves its own
    /// with `ladderback unpair` (decision 169), and with none while it
    /// serves as a hub (I10).
    pub async fn pins_no_other(&self, token: &PairingToken) -> Result<(), AgentPairingError> {
        may_pair(self.identity.as_ref(), self.serving_as_hub, token).await
    }

    /// The agent's `Pair`, once the hub's `Challenge` proves it holds the
    /// token's hub key on this connection. Nothing signed with the token's
    /// pairing key leaves the agent before that.
    pub async fn answer_challenge(
        &self,
        handshake: AgentHandshake,
        challenge: &Challenge,
        exporter: Option<[u8; KEY_BYTES]>,
    ) -> Result<(Pair, AwaitingPaired), AgentPairingError> {
        // The `Pair` goes out next, and the hub's answer is waited for.
        self.renew_attempt(&handshake).await?;
        let hub_key = *handshake.token.hub_key();
        let binding = check_challenge(
            self.signing.as_ref(),
            hub_key,
            &handshake.connect(),
            challenge,
            exporter,
        )?;
        let agent_seed = self.agent_seed().await?;
        let agent_key = self.signing.public_key(&agent_seed)?;
        let attempt = self.identity.begin_attempt().await?;
        let counter = attempt.counter().get();
        let message = SignedMessage::Pair {
            hub_key,
            agent_id: handshake.agent_id,
            agent_key,
            agent_nonce: handshake.agent_nonce,
            hub_nonce: challenge.hub_nonce,
            binding,
            counter,
            hostname: &handshake.hostname,
            zone: handshake.zone.as_ref(),
        }
        .to_bytes();
        let pairing_seed = handshake.token.pairing_seed();
        let pair = Pair {
            pairing_key: self.signing.public_key(pairing_seed)?,
            agent_key,
            counter,
            hostname: handshake.hostname.clone(),
            zone: handshake.zone.clone(),
            pairing_signature: self.signing.sign(pairing_seed, &message)?,
            agent_signature: self.signing.sign(&agent_seed, &message)?,
        };
        let awaiting = AwaitingPaired {
            handshake,
            agent_key,
            hub_nonce: challenge.hub_nonce,
            binding,
            attempt,
            recoveries: challenge.recoveries.clone(),
        };
        Ok((pair, awaiting))
    }

    /// The hub's answer, checked against the token's hub key. A signed
    /// `Paired` pins the hub, with when it paired on the agent's clock,
    /// unless the agent pins it already, whose pin is kept as it is but for
    /// when it paired; a signed refusal is the hub's; anything else is a
    /// dropped connection. An agent that pins no hub forgets its leases and
    /// epoch floors before it pins this one: they were another hub's, or
    /// this one's from before the agent lost its pin, whose epochs this
    /// hub's only passed (§7.3, #1481). One that pins this hub already keeps
    /// them, so they still catch a rewound copy of it (decision 137). One
    /// whose pin keeps a forked recovery, paired by a token from the other
    /// hub of it, moves to that hub as to a new one (decision 212). The pin
    /// learns the recovery key its own came from out of the recoveries the
    /// hub listed, the one session a hub proved the token's key in.
    /// However it ends, the pairing's attempt ends with it (#2215).
    pub async fn take_answer(
        &self,
        awaiting: AwaitingPaired,
        answer: &PairAnswer,
    ) -> Result<PairedHub, AgentPairingError> {
        let attempt = awaiting.handshake.attempt;
        let taken = self.took_answer(awaiting, answer).await;
        self.end_attempt(attempt).await;
        taken
    }

    async fn took_answer(
        &self,
        awaiting: AwaitingPaired,
        answer: &PairAnswer,
    ) -> Result<PairedHub, AgentPairingError> {
        let AwaitingPaired {
            handshake,
            agent_key,
            hub_nonce,
            binding,
            attempt,
            recoveries,
        } = awaiting;
        let hub_key = *handshake.token.hub_key();
        let paired = match answer {
            PairAnswer::Paired(paired) => paired,
            PairAnswer::Refused(refused) => {
                return Err(
                    if refusal_holds(
                        self.signing.as_ref(),
                        hub_key,
                        &handshake.connect(),
                        hub_nonce,
                        binding,
                        refused,
                    ) {
                        AgentPairingError::Refused(refused.clone())
                    } else {
                        AgentPairingError::Unsigned
                    },
                );
            }
        };
        let signed = SignedMessage::Paired {
            hub_key,
            agent_id: handshake.agent_id,
            agent_key,
            recovery_key: paired.recovery_key,
            agent_nonce: handshake.agent_nonce,
            hub_nonce,
            binding,
        };
        if !self
            .signing
            .verify(&hub_key, &signed.to_bytes(), &paired.signature)
        {
            return Err(AgentPairingError::Unsigned);
        }
        // Checked before anything is changed, so a pairing refused here
        // leaves the pin, leases, floors, pauses and reports as they were;
        // the pin's own write checks again, under the lock (#2215).
        drop(self.hold_for_pin(&handshake).await?);
        let pin = self
            .write_answer(&handshake, paired, hub_key, &recoveries)
            .await?;
        drop(attempt);
        let consent_not_kept = handshake.consent && !pin.consents_to_commands_of(&hub_key);
        let held_as = paired
            .hostname
            .as_ref()
            .filter(|held| **held != handshake.hostname)
            .cloned();
        Ok(PairedHub {
            pin,
            agent_key,
            held_as,
            approved: paired.approval == Some(Approval::Approved),
            consent_not_kept,
        })
    }

    /// The pin the hub's signed answer `paired` leaves this machine with,
    /// written.
    async fn write_answer(
        &self,
        handshake: &AgentHandshake,
        paired: &Paired,
        hub_key: PublicKey,
        recoveries: &[Recovery],
    ) -> Result<HubPin, AgentPairingError> {
        let now = self.clock.now();
        let pin = match self.identity.pin().await? {
            // A token paired it again: the pin says so. Pairing again at
            // another address of the same kind, as `ladderback pair
            // <address>` does for a machine the hub no longer knows, keeps
            // that address beside the token's. When it paired goes in after
            // it, where there is room: the address reaches the hub, and a
            // pin without when it paired only asks it less often. A pin
            // with no room for either pairs all the same.
            Some(mut kept) if kept.hub_key == hub_key => {
                let given = kept.tls == handshake.token.tls()
                    && kept
                        .give_address(handshake.token.address().clone())
                        .unwrap_or(false);
                let marked = kept.mark_paired(now).is_ok();
                // Pairing again with a token from the pinned hub says the
                // person keeps it, of two hubs recovered from one Recovery
                // Kit (decision 212).
                let ended = kept.end_fork();
                let learned = kept.learn_followed_from(recoveries).unwrap_or(false);
                // The name the machine asked for in its own signed `Pair`,
                // which its `Hello` carries from now on (#2179), never the
                // `Paired` answer's, which the hub's signature doesn't cover
                // (decision 120). The computer's own name, which nobody
                // chose, leaves a name the pin keeps as it is, one this
                // build can't read included, for a release that can.
                let unnamed = kept.paired_as().is_none() && kept.paired_as_unread().is_none();
                let named = (handshake.chosen || unnamed)
                    && kept.pair_as(handshake.hostname.clone()).unwrap_or(false);
                // One it has no room for is told in the outcome
                // (`PairedHub::consent_not_kept`).
                let consented = kept
                    .set_commands_consent(handshake.consent)
                    .unwrap_or(false);
                if given || marked || ended || learned || named || consented {
                    self.write_pin_held(handshake, &kept).await?;
                }
                kept
            }
            Some(other) if !other.pairs_with(&hub_key) => {
                return Err(AgentPairingError::PinnedToAnotherHub {
                    pinned: other.hub_key,
                    token: hub_key,
                });
            }
            // No pin, or one whose forked recovery the token's hub is the
            // other hub of: the person keeps that one, and the machine
            // moves to it, remembering the hub it leaves (decision 212).
            before => {
                // Forgotten first: a failure here leaves the pin as it
                // was, so the floors never stay under the new hub's. The
                // pauses go too: a next hub's pauses count from its own.
                self.leases.save(&HeldLeases::default()).await?;
                self.leases.save_pauses(&HeldLeases::default()).await?;
                // The hub its person said is gone answered: it isn't, and
                // is never told it is (#2078).
                self.leases.drop_old_hub_gone(&hub_key).await?;
                // On macOS the drop's commit can stop in the drive's
                // cache, where a power cut could lose it after the pin
                // reached the disk, and that hub be told it is gone: the
                // drive is flushed first, as `leave` does for the hold.
                self.drive.flush().await?;
                // A machine that left its hub on a release that kept its
                // reports sends none of them to this one (#2078).
                self.outbox
                    .clear()
                    .await
                    .map_err(AgentPairingError::Outbox)?;
                let mut pin = HubPin::new(
                    hub_key,
                    handshake.token.tls(),
                    paired.recovery_key,
                    handshake.token.address().clone(),
                );
                // A new pin has room for these.
                pin.paired_at = Some(now);
                pin.set_commands_consent(handshake.consent).unwrap_or(false);
                pin.learn_followed_from(recoveries).unwrap_or(false);
                pin.pair_as(handshake.hostname.clone()).unwrap_or(false);
                if let Some(before) = &before {
                    pin.moved_from(before);
                }
                self.write_pin_held(handshake, &pin).await?;
                pin
            }
        };
        Ok(pin)
    }

    /// Leaves the hub this machine pins, as `ladderback unpair` does
    /// (decision 169): in one step, drops every lease, epoch floor and
    /// maintenance pause it took and keeps the hold after leaving, named
    /// for the hub when its pin can be read, then forgets the pin, so the
    /// machine stands alone and maintains nothing until every lease that
    /// hub could have granted has run out (decision 213), and a next hub's
    /// pauses count from its own. The leases go first: a machine that can't
    /// drop them keeps its pin, so it never stands alone with a lease of the
    /// hub it left (I1). Then it drops the reports it kept for that hub, so
    /// no next hub gets them, and its next report starts a new epoch
    /// (#2078). Done when it pins no hub: a failure keeps the pin, and one
    /// after the hold was kept says until when it holds, and
    /// leaving again redoes each step, never shortening the hold. Returns
    /// the hold kept.
    pub async fn leave(&self) -> Result<HoldAfterLeaving, AgentPairingError> {
        let hub = self
            .identity
            .pin()
            .await
            .ok()
            .flatten()
            .map(|pin| pin.hub_key);
        let hold = self
            .leases
            .leave(&HoldAfterLeaving::on_leaving(hub, self.clock.now()))
            .await?;
        let still_paired = |cause| AgentPairingError::HeldStillPaired {
            until: hold.until,
            cause: Box::new(cause),
        };
        self.outbox
            .clear()
            .await
            .map_err(|error| still_paired(AgentPairingError::Outbox(error)))?;
        self.identity
            .forget_pin()
            .await
            .map_err(|error| still_paired(AgentPairingError::Identity(error)))?;
        Ok(hold)
    }

    /// The agent key's seed, made the first time the agent pairs.
    async fn agent_seed(&self) -> Result<SigningSeed, AgentPairingError> {
        if let Some(seed) = self.identity.seed(SeedFile::AgentKey).await? {
            return Ok(seed);
        }
        let fresh = SigningSeed::from_bytes(self.random.token()?);
        Ok(self.identity.keep_seed(SeedFile::AgentKey, fresh).await?)
    }
}
