use std::sync::Arc;

use domain::fleet::{
    Accepts, AgentEnvelope, Approval, Binding, BindingKind, Challenge, Connect, EpochSeconds,
    FIRST_SEQUENCE, Fingerprint, Followed, ForkId, ForkedHubs, Hello, Hostname, HubAddress,
    HubEnvelope, HubPin, HubRoute, MachineFingerprint, MachineIdentifier, MachineVersion,
    MachineZone, Nonce, OutboxPosition, PROTOCOLS, PairAnswer, PairingSummary, PayloadDigest,
    PinRefused, Proof, PublicKey, Recovery, Refused, RouteRefused, RouteSession, SeedFile,
    ShapesRead, SignedMessage, SigningSeed, Welcome, WelcomeRefused, follow_recoveries,
    fork_between, hello_kind, welcome_kind,
};
use domain::maintenance::OldHubGone;
use domain::{AgentId, SignedDuration};
use futures::future::{self, Either};

use super::agent::{ChallengeRefused, check_challenge, refusal_holds};
use super::channel::{AgentChannel, Bound};
use super::proven::{BuildMismatch, HubBuild, ProvenBuilds};
use super::session::CloseReason;
use super::wire::{
    self, HubMessage, agent_envelope_frame, connect_frame, hello_payload, hub_message, proof_frame,
    read_welcome,
};
use crate::hub_commands::AnswerHubCommands;
use crate::ports::{
    Clock, HubConnector, HubLink, Identity, IdentityError, LinkError, Random, RandomUnavailable,
    Signing, SigningError,
};

/// How long a machine probes its other addresses, all of them together,
/// once one address proved its hub and the connection there is held
/// (decision 120, "Addresses and the transport statement"). It is well
/// below the 15 s the hub gives a connection to finish its handshake, so
/// the held connection can still prove itself after an address that never
/// answers, and well above a slow local network's round trip, so a hub that
/// answers isn't passed over. An address it runs out on counts as failed.
pub const PROBE_WITHIN: SignedDuration = SignedDuration::from_secs(5);

/// A paired agent connecting to its hub (§7.1, §7.2; §16, decision 120,
/// "The handshake" and "Signed messages after the handshake"): it checks the
/// hub against its pin before it proves anything, proves itself with its
/// agent key and connection counter, says `Hello`, and takes the hub's
/// signed `Welcome`. The connection then carries the agent's reports
/// ([`Self::connect_channel`]).
pub struct ConnectToHub {
    pub(super) identity: Arc<dyn Identity>,
    signing: Arc<dyn Signing>,
    random: Arc<dyn Random>,
    clock: Arc<dyn Clock>,
    connector: Arc<dyn HubConnector>,
    /// The agent's build, as `--version` names it, which `Hello` carries.
    version: String,
    /// The identifier the operating system gives this computer, whose
    /// fingerprint `Hello` carries; none when it can't be read
    /// (decision 150).
    machine: Option<MachineIdentifier>,
}

/// A connection both sides proved, and what the hub's `Welcome` said.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Connected {
    /// Whether a person has approved this agent on the hub.
    pub approval: Approval,
    /// The pin the agent holds, its generation raised to the hub's.
    pub pin: HubPin,
    /// The agent's own key, whose fingerprint the person compares with the
    /// one the hub shows.
    pub agent_key: PublicKey,
    /// The hub took the place the outbox position the agent's `Hello`
    /// stated gives next: the agent starts a new epoch (§16, decision 177).
    pub new_epoch: bool,
}

/// Why the agent didn't connect. None carries a seed (I4).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConnectFailure {
    /// The agent holds no pin or no agent key: it never paired.
    NotPaired,
    /// The pinned address can't be connected to; nothing was sent.
    Route(RouteRefused),
    /// The connection didn't open or ended.
    Link(LinkError),
    /// The hub sent a message out of turn, or one that doesn't read: the
    /// connection is treated as dropped, and nothing in it is acted on.
    OutOfTurn,
    /// The hub's `Challenge` didn't prove the pinned hub: the agent sent
    /// no proof.
    Challenge(ChallengeRefused),
    /// An answer the hub didn't sign on this connection, or signed out of
    /// sequence: treated as a dropped connection, and nothing in it is
    /// acted on.
    Unsigned,
    /// The hub refused the agent's proof, signed.
    Refused(Refused),
    /// The hub's `Welcome` doesn't hold, and the agent acts on none of it.
    Welcome(WelcomeRefused),
    /// The pin has no room for the address the person gave or the
    /// recovery followed: written with it, it would be past the most a pin
    /// may hold, and it is kept as it was. The agent proved nothing.
    PinFull,
    /// Another connection on this data folder moved the pin to another hub
    /// key or recovery while this one was opening: it proved nothing and
    /// ended, and the next connection tries again against the new pin.
    PinChanged,
    /// Two hubs were recovered from one Recovery Kit, a forked recovery:
    /// the machine proved itself to neither of them here, and its pin keeps
    /// the other recovery (decision 212).
    Forked(Box<Forked>),
    /// Once the hub's `Challenge` proved the pinned hub, the hub closed the
    /// connection `version-mismatch`, or sent a frame this build can't
    /// read: the two builds don't read each other's frames (#2031).
    VersionMismatch(BuildMismatch),
    Identity(IdentityError),
    Signing(SigningError),
    Random(RandomUnavailable),
}

/// A forked recovery as a connection found it: the hub the machine stays
/// with or reached first, by its hub key and the number of the recovery
/// that led to it, and the other recovery, signed by the recovery key both
/// came from (decision 212). `beside` is the recovery of the hub reached
/// first, when the machine follows neither.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Forked {
    pub hub_key: PublicKey,
    pub number: u32,
    pub other: Recovery,
    pub beside: Option<Recovery>,
}

/// Why marking a fork told in the pin failed (decision 212). Never a
/// failure of the connection: the sync tries again at its next look.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ForkMarkFailed {
    /// Another attempt holds the connection counter, a pairing from the
    /// page or `hub-status`, or the counter or the pin couldn't be read.
    Read(IdentityError),
    /// The pin has no room for the mark.
    Pin(PinRefused),
    /// The pin couldn't be written.
    Write(IdentityError),
}

impl From<LinkError> for ConnectFailure {
    fn from(error: LinkError) -> Self {
        Self::Link(error)
    }
}

impl From<IdentityError> for ConnectFailure {
    fn from(error: IdentityError) -> Self {
        Self::Identity(error)
    }
}

impl From<SigningError> for ConnectFailure {
    fn from(error: SigningError) -> Self {
        Self::Signing(error)
    }
}

impl From<RandomUnavailable> for ConnectFailure {
    fn from(error: RandomUnavailable) -> Self {
        Self::Random(error)
    }
}

/// A connection whose hub proved the pinned key, before the agent proved
/// anything.
struct Opened {
    link: Box<dyn HubLink>,
    connect: Connect,
    challenge: Challenge,
    binding: Binding,
    /// The recovery the chain from the pinned recovery key reaches, whose
    /// hub key proved the challenge; kept only once the `Welcome` holds.
    followed: Option<Followed>,
    /// The address dialed and the certificate key its session presented,
    /// when it was opened to any key: pinned before the agent's proof
    /// (§16, decision 186).
    presented: Option<(HubAddress, Fingerprint)>,
    /// The build the hub's `Challenge` named (#2031).
    hub_version: HubBuild,
}

/// What a machine's `Hello` tells its hub of the hub it left (#2078).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AfterLeaving {
    /// The person's statement that the hub it left is gone, while it
    /// stands.
    pub old_hub_gone: Option<OldHubGone>,
    /// The machine's hold after leaving, while it runs.
    pub held: Option<domain::maintenance::ReportedHold>,
}

/// What the agent's `Hello` says it takes from its hub.
pub(crate) enum Takes {
    /// As given; none said when the caller takes none.
    Said(Option<Accepts>),
    /// What these answers take from the hub the connection proves, asked
    /// once it has: the pin's consent is to one hub (decision 259).
    AnsweredBy(Arc<AnswerHubCommands>),
}

/// What the agent's `Hello` says of the machine: its hostname, its machine
/// zone, none when its zone has no IANA name, and where its outbox stands,
/// none when the connection carries no reports or the outbox holds none
/// yet.
pub(crate) struct Introduction {
    pub(crate) hostname: Hostname,
    pub(crate) zone: Option<MachineZone>,
    pub(crate) outbox: Option<OutboxPosition>,
    /// The commands it takes from its hub (decision 176).
    pub(crate) takes: Takes,
    /// What it tells of the hub the machine left (#2078).
    pub(crate) leaving: AfterLeaving,
    /// What pairing changes on the machine (#2218).
    pub(crate) summary: Option<PairingSummary>,
}

impl ConnectToHub {
    pub fn new(
        identity: Arc<dyn Identity>,
        signing: Arc<dyn Signing>,
        random: Arc<dyn Random>,
        clock: Arc<dyn Clock>,
        connector: Arc<dyn HubConnector>,
        version: String,
        machine: Option<MachineIdentifier>,
    ) -> Self {
        Self {
            identity,
            signing,
            random,
            clock,
            connector,
            version,
            machine,
        }
    }

    /// Connects this machine, as `agent_id` under `hostname` in the machine
    /// zone `zone`, to the hub it pinned at pairing, and says where the hub
    /// holds it. It probes the address the person gave, then the token's
    /// (decision 120, "Addresses and the transport statement"), and proves
    /// itself only to the one whose hub follows the pinned recovery key to
    /// the highest recovery, the first on a tie; when none follows one, to
    /// the first that proved the pinned key. So someone with a leaked hub
    /// key, who answers first or with a shorter chain, can't keep the
    /// machine from the recovered hub ("What recovery can't do"). Once one
    /// address proved its hub, the rest share `PROBE_WITHIN`, and the
    /// connection to it is held meanwhile. When no hub proves itself, the
    /// failure is the first address's. `Hello` carries the zone, so a
    /// machine that moved tells its hub at its next connection.
    pub async fn connect(
        &self,
        agent_id: AgentId,
        hostname: Hostname,
        zone: Option<MachineZone>,
    ) -> Result<Connected, ConnectFailure> {
        self.connect_with_summary(agent_id, hostname, zone, None)
            .await
    }

    /// [`Self::connect`], its `Hello` carrying `summary` of what pairing
    /// changes on the machine (#2218).
    pub async fn connect_with_summary(
        &self,
        agent_id: AgentId,
        hostname: Hostname,
        zone: Option<MachineZone>,
        summary: Option<PairingSummary>,
    ) -> Result<Connected, ConnectFailure> {
        self.connect_introducing(
            agent_id,
            Introduction {
                hostname,
                zone,
                outbox: None,
                takes: Takes::Said(None),
                leaving: AfterLeaving::default(),
                summary,
            },
        )
        .await
        .map(|(connected, _)| connected)
    }

    /// [`Self::connect`], keeping the connection after the `Welcome` for
    /// the signed messages that follow it, its `Hello` saying where the
    /// agent's outbox stands when `outbox` says it, so the hub can tell it
    /// to start a new epoch (§16, decision 177).
    pub async fn connect_channel(
        &self,
        agent_id: AgentId,
        hostname: Hostname,
        zone: Option<MachineZone>,
        outbox: Option<OutboxPosition>,
    ) -> Result<(Connected, AgentChannel), ConnectFailure> {
        self.connect_accepting(agent_id, hostname, zone, outbox, None)
            .await
    }

    /// [`Self::connect_channel`], its `Hello` saying the machine takes
    /// `accepts` from its hub (decision 176).
    pub async fn connect_accepting(
        &self,
        agent_id: AgentId,
        hostname: Hostname,
        zone: Option<MachineZone>,
        outbox: Option<OutboxPosition>,
        accepts: Option<Accepts>,
    ) -> Result<(Connected, AgentChannel), ConnectFailure> {
        self.connect_stating(
            agent_id,
            hostname,
            zone,
            outbox,
            accepts,
            AfterLeaving::default(),
        )
        .await
    }

    /// [`Self::connect_accepting`], its `Hello` carrying what `leaving`
    /// says of the hub the machine left: the person's statement that it is
    /// gone, so the hub it pins now shows it, and the hold after leaving
    /// it, so that hub honors it (#2078).
    pub async fn connect_stating(
        &self,
        agent_id: AgentId,
        hostname: Hostname,
        zone: Option<MachineZone>,
        outbox: Option<OutboxPosition>,
        accepts: Option<Accepts>,
        leaving: AfterLeaving,
    ) -> Result<(Connected, AgentChannel), ConnectFailure> {
        self.connect_introducing(
            agent_id,
            Introduction {
                hostname,
                zone,
                outbox,
                takes: Takes::Said(accepts),
                leaving,
                summary: None,
            },
        )
        .await
    }

    /// [`Self::connect_stating`], its `Hello` saying what `introduction`
    /// gives, including what pairing changes on the machine (#2218).
    pub(crate) async fn connect_introducing(
        &self,
        agent_id: AgentId,
        introduction: Introduction,
    ) -> Result<(Connected, AgentChannel), ConnectFailure> {
        let Introduction {
            hostname,
            zone,
            outbox,
            takes,
            leaving,
            summary,
        } = introduction;
        let (pin, seed) = self.paired().await?;
        let mut first = None;
        let mut chosen: Option<Opened> = None;
        let mut deadline = None;
        for address in pin.addresses() {
            let opening = std::pin::pin!(self.open(&pin, address, agent_id));
            let opened = match deadline.as_mut() {
                None => opening.await,
                Some(deadline) => match future::select(opening, deadline).await {
                    Either::Left((opened, _)) => opened,
                    // The probing ran out: this address and any after it
                    // count as failed.
                    Either::Right(_) => break,
                },
            };
            match opened {
                Ok(opened) => {
                    if let Some(chosen) = &chosen
                        && let Some(forked) = self.forked_between(&pin, chosen, &opened)
                    {
                        // Two hubs recovered from one Recovery Kit: the
                        // machine follows neither (decision 212).
                        self.keep_fork(&forked, &pin).await?;
                        return Err(ConnectFailure::Forked(Box::new(forked)));
                    }
                    if chosen
                        .as_ref()
                        .is_none_or(|chosen| reached(&opened) > reached(chosen))
                    {
                        chosen = Some(opened);
                    }
                    deadline.get_or_insert_with(|| self.clock.sleep(PROBE_WITHIN));
                }
                Err(failure) => {
                    first.get_or_insert(failure);
                }
            }
        }
        let Some(opened) = chosen else {
            // A pin always has its token's address, so `first` is set here.
            return Err(first.unwrap_or(ConnectFailure::NotPaired));
        };
        self.prove(
            &pin,
            &seed,
            opened,
            agent_id,
            Introduction {
                hostname,
                zone,
                outbox,
                takes,
                leaving,
                summary,
            },
            None,
        )
        .await
    }

    /// Connects this machine to its hub at `address`, the one the person
    /// gave it (`ladderback pair <address>`), and keeps the address in the
    /// pin only once the hub there proved the key the machine pinned and
    /// its `Welcome` holds. It tries no other address. Its `Hello` carries
    /// `summary` of what pairing changes on the machine: one without it
    /// would clear the one the hub keeps (#2218).
    pub async fn connect_at(
        &self,
        agent_id: AgentId,
        hostname: Hostname,
        zone: Option<MachineZone>,
        address: HubAddress,
        summary: Option<PairingSummary>,
    ) -> Result<Connected, ConnectFailure> {
        let (pin, seed) = self.paired().await?;
        let opened = self.open(&pin, &address, agent_id).await?;
        self.prove(
            &pin,
            &seed,
            opened,
            agent_id,
            Introduction {
                hostname,
                zone,
                outbox: None,
                takes: Takes::Said(None),
                leaving: AfterLeaving::default(),
                summary,
            },
            Some(address),
        )
        .await
        .map(|(connected, _)| connected)
    }

    /// The pin and agent key seed of a paired machine.
    async fn paired(&self) -> Result<(HubPin, SigningSeed), ConnectFailure> {
        match (
            self.identity.pin().await?,
            self.identity.seed(SeedFile::AgentKey).await?,
        ) {
            (Some(pin), Some(seed)) => Ok((pin, seed)),
            _ => Err(ConnectFailure::NotPaired),
        }
    }

    /// Opens a connection at `address` and checks the hub's `Challenge`
    /// against the pin: until it holds, no hub there proved the pinned key,
    /// or the hub key the hub's recoveries hand over to from the pinned
    /// recovery key, and the agent has sent nothing it couldn't send to
    /// anyone. Recoveries that don't follow from the pinned recovery key
    /// are passed over, and the pinned hub key must prove the challenge
    /// (§16, decision 203).
    async fn open(
        &self,
        pin: &HubPin,
        address: &HubAddress,
        agent_id: AgentId,
    ) -> Result<Opened, ConnectFailure> {
        let tls = pin.tls_at(address);
        let route = HubRoute::of(address, tls).map_err(ConnectFailure::Route)?;
        let connect = Connect {
            agent_id,
            agent_nonce: Nonce::from_bytes(self.random.token()?),
            binding_kind: BindingKind::of_token(tls),
            reads: ShapesRead::OWN_HANDSHAKE,
        };
        match self.connector.connect(&route).await {
            Ok(link) => self.challenged(pin, link, connect, None).await,
            Err(LinkError::PinMismatch) if matches!(route.session, RouteSession::Pinned(_)) => {
                self.retried(pin, address, &route, connect).await
            }
            Err(error) => Err(error.into()),
        }
    }

    /// Opens `route`, a pinned one whose certificate wasn't the pinned
    /// key, once more to any key (§16, decision 186), and checks the hub's
    /// `Challenge` there as on any connection: its proof, bound to this
    /// session's exporter, must show the pinned hub key or one the pinned
    /// recovery key's chain reaches. Only then is the key the session
    /// presented to be pinned at `address`. Every failure is the pinned
    /// connection's, a certificate that isn't the pinned one, and the
    /// agent sent nothing but its `Connect`, but for a forked recovery the
    /// hub showed, which is told as one; why the retry failed is logged,
    /// as a closed code.
    async fn retried(
        &self,
        pin: &HubPin,
        address: &HubAddress,
        route: &HubRoute,
        connect: Connect,
    ) -> Result<Opened, ConnectFailure> {
        let retry = async {
            let (link, presented) = self
                .connector
                .connect_any_key(route)
                .await
                .map_err(ConnectFailure::Link)?;
            self.challenged(pin, link, connect, Some((address.clone(), presented)))
                .await
        };
        retry.await.map_err(|failure| {
            log::warn!(
                "the hub's address presented a certificate key other than the pinned one, \
                 and trying it once more open to any key failed (decision 186): {}",
                retry_failure(&failure)
            );
            // Two hubs recovered from one Recovery Kit are told as such:
            // the other recovery proves it, whichever key the session
            // presented (decision 212).
            if matches!(failure, ConnectFailure::Forked(_)) {
                return failure;
            }
            pin_mismatch()
        })
    }

    /// Sends `connect` on `link` and checks the hub's `Challenge` against
    /// `pin`. `presented` is the address and the certificate key of a
    /// connection opened to any key, pinned once the proof holds.
    async fn challenged(
        &self,
        pin: &HubPin,
        mut link: Box<dyn HubLink>,
        connect: Connect,
        presented: Option<(HubAddress, Fingerprint)>,
    ) -> Result<Opened, ConnectFailure> {
        let version = MachineVersion::parse(&self.version).ok();
        link.send(&connect_frame(&connect, version.as_ref()))
            .await?;
        let frame = link.receive().await?;
        let hub_version = wire::hub_version(&frame);
        let HubMessage::Challenge(challenge) = read(frame)? else {
            return Err(ConnectFailure::OutOfTurn);
        };
        let verifies =
            |key: &PublicKey, bytes: &_, signature: &_| self.signing.verify(key, bytes, signature);
        if let Some(other) = pin.fork_in(&challenge.recoveries, verifies) {
            let forked = Forked {
                hub_key: pin.hub_key,
                number: pin.followed_number().unwrap_or(pin.recovery_number),
                other,
                beside: None,
            };
            self.keep_fork(&forked, pin).await?;
            return Err(ConnectFailure::Forked(Box::new(forked)));
        }
        let followed = follow_recoveries(
            pin.recovery_key,
            pin.recovery_number,
            &challenge.recoveries,
            verifies,
        )
        .ok()
        .flatten();
        let binding = check_challenge(
            self.signing.as_ref(),
            followed.map_or(pin.hub_key, |followed| followed.hub_key),
            &connect,
            &challenge,
            link.exporter(),
        )
        .map_err(ConnectFailure::Challenge)?;
        Ok(Opened {
            link,
            connect,
            challenge,
            binding,
            followed,
            presented,
            hub_version,
        })
    }

    /// Proves the agent on a connection whose hub proved `checked`, the pin
    /// it was opened against, or the recovery it follows from it, says
    /// `Hello`, and takes the hub's signed `Welcome`. `given` is the
    /// address the person gave this connection, kept once the `Welcome`
    /// holds, as a followed recovery is.
    async fn prove(
        &self,
        checked: &HubPin,
        seed: &SigningSeed,
        opened: Opened,
        agent_id: AgentId,
        introduction: Introduction,
        given: Option<HubAddress>,
    ) -> Result<(Connected, AgentChannel), ConnectFailure> {
        let Opened {
            mut link,
            connect,
            challenge,
            binding,
            followed,
            presented,
            hub_version,
        } = opened;
        let agent_key = self.signing.public_key(seed)?;
        // The counter is held until the hub has answered the proof, and the
        // pin written after it: one attempt at a time, in every process on
        // this data folder, reads and writes the pin.
        let attempt = self.identity.begin_attempt().await?;
        let (pin, changed) = self
            .moved_on(checked, followed, given, presented, &challenge.recoveries)
            .await?;
        // The `Challenge` proved the hub `pin` names: on a bound connection
        // what follows is the hub's; on an unbound one it rests on TLS or
        // loopback, and the builds are only shown (`proven`).
        let builds = ProvenBuilds {
            hub_key: pin.hub_key,
            hub: hub_version,
            machine: MachineVersion::parse(&self.version).ok(),
        };
        let counter = attempt.counter().get();
        let proved = SignedMessage::AgentProof {
            hub_key: pin.hub_key,
            agent_id,
            agent_key,
            agent_nonce: connect.agent_nonce,
            hub_nonce: challenge.hub_nonce,
            binding,
            counter,
        };
        let agent_proof = self.signing.sign(seed, &proved.to_bytes())?;
        link.send(&proof_frame(&Proof {
            counter,
            agent_key,
            agent_proof,
        }))
        .await?;
        // Asked of the hub the `Challenge` proved. A recovery this
        // connection follows isn't in the pin on disk yet, so its hub is
        // told the machine takes nothing.
        let accepts = match &introduction.takes {
            Takes::Said(accepts) => accepts.clone(),
            Takes::AnsweredBy(answers) => Some(answers.accepts(&pin.hub_key).await),
        };
        let hello = Hello {
            agent_version: self.version.clone(),
            // The name the machine paired under; the computer's own for a
            // pin kept before it was (#2179).
            hostname: pin.paired_as().cloned().unwrap_or(introduction.hostname),
            protocols: PROTOCOLS,
            clock: EpochSeconds::from_timestamp(self.clock.now())
                .unwrap_or(EpochSeconds::from_seconds(0)),
            zone: introduction.zone,
            machine: self
                .machine
                .as_ref()
                .map(|identifier| MachineFingerprint::of(agent_id, identifier)),
            outbox: introduction.outbox,
            accepts,
            old_hub_gone: introduction.leaving.old_hub_gone,
            held_after_leaving: introduction.leaving.held,
            reads: ShapesRead::OWN_SESSION,
            // The answer the pin keeps for this hub, never the
            // configuration's: an older hub shows it as what the machine
            // takes (decision 259).
            summary: introduction.summary.map(|summary| PairingSummary {
                hub_commands: pin.consents_to_commands(),
                ..summary
            }),
        };
        let payload = hello_payload(&hello);
        let kind = hello_kind();
        let said = SignedMessage::AgentMessage {
            hub_key: pin.hub_key,
            agent_id,
            agent_nonce: connect.agent_nonce,
            hub_nonce: challenge.hub_nonce,
            binding,
            sequence: FIRST_SEQUENCE,
            kind: &kind,
            payload: PayloadDigest::of(&payload),
        };
        let signature = self.signing.sign(seed, &said.to_bytes())?;
        // A refused proof is answered before `Hello` reaches the hub, which
        // may have closed the connection: its refusal is still read.
        let hello_sent = self.clock.monotonic();
        let sent = link
            .send(&agent_envelope_frame(&AgentEnvelope {
                kind,
                seq: FIRST_SEQUENCE,
                payload,
                signature,
            }))
            .await;
        let read = match link.receive().await {
            Ok(frame) => hub_message(&frame).map_err(|_| {
                builds
                    .unreadable()
                    .map_or(ConnectFailure::OutOfTurn, ConnectFailure::VersionMismatch)
            }),
            // The hub's close with its reason says more than a send that
            // failed on the closed connection, which the transport gives
            // none; the hub closed, so there is nothing to tell it.
            Err(error @ LinkError::Closed { reason: Some(_) }) => return Err(lost(&builds, error)),
            Err(error) => Err(lost(&builds, sent.err().unwrap_or(error))),
        };
        let answer = match read {
            Ok(answer) => answer,
            Err(failure) => return Err(told(link.as_mut(), failure).await),
        };
        let welcome = match answer {
            HubMessage::Signed(envelope) => envelope,
            HubMessage::Answer(PairAnswer::Refused(refused)) => {
                return Err(
                    if refusal_holds(
                        self.signing.as_ref(),
                        pin.hub_key,
                        &connect,
                        challenge.hub_nonce,
                        binding,
                        &refused,
                    ) {
                        ConnectFailure::Refused(refused)
                    } else {
                        ConnectFailure::Unsigned
                    },
                );
            }
            HubMessage::Challenge(_) | HubMessage::Answer(PairAnswer::Paired(_)) => {
                return Err(ConnectFailure::OutOfTurn);
            }
        };
        let signed = SignedMessage::HubMessage {
            hub_key: pin.hub_key,
            agent_id,
            agent_nonce: connect.agent_nonce,
            hub_nonce: challenge.hub_nonce,
            binding,
            sequence: welcome.seq,
            expires_at: welcome.expires_at,
            kind: &welcome.kind,
            payload: PayloadDigest::of(&welcome.payload),
        };
        if welcome.seq != FIRST_SEQUENCE
            || !self
                .signing
                .verify(&pin.hub_key, &signed.to_bytes(), &welcome.signature)
        {
            return Err(ConnectFailure::Unsigned);
        }
        let waited = self.clock.monotonic().saturating_sub(hello_sent);
        let (connected, read) = match self
            .take_welcome(pin, agent_key, &welcome, waited, changed, &builds)
            .await
        {
            Ok(taken) => taken,
            Err(failure) => return Err(told(link.as_mut(), failure).await),
        };
        drop(attempt);
        let bound = Bound {
            hub_key: connected.pin.hub_key,
            agent_id,
            agent_nonce: connect.agent_nonce,
            hub_nonce: challenge.hub_nonce,
            binding,
        };
        let channel = AgentChannel::after_welcome(
            link,
            self.signing.clone(),
            self.clock.clone(),
            seed.clone(),
            bound,
            &read,
            hello_sent,
        );
        Ok((connected, channel))
    }

    /// The pin this connection writes once its `Welcome` holds, and whether
    /// it changed: the pin on disk, read again while the attempt is held,
    /// with only this connection's own changes, the recovery it `followed`
    /// and the address the person `given`. Another process may have
    /// written the pin since `checked` was read; when it moved to another
    /// hub key or recovery, this connection proved a hub it no longer pins,
    /// and it ends for the next to try again. The certificate key
    /// `presented` at an address the pin holds is written at once, before
    /// the agent proves anything (§16, decision 186); at the address the
    /// person gave, which the pin holds only once the `Welcome` does, it is
    /// kept with it.
    async fn moved_on(
        &self,
        checked: &HubPin,
        followed: Option<Followed>,
        given: Option<HubAddress>,
        presented: Option<(HubAddress, Fingerprint)>,
        recoveries: &[Recovery],
    ) -> Result<(HubPin, bool), ConnectFailure> {
        let mut pin = self
            .identity
            .pin()
            .await?
            .filter(|held| {
                held.hub_key == checked.hub_key && held.recovery_number == checked.recovery_number
            })
            .ok_or(ConnectFailure::PinChanged)?;
        if let Some((address, key)) = &presented
            && pin
                .repin(address, *key)
                .map_err(|_| ConnectFailure::PinFull)?
        {
            self.identity.write_pin(&pin).await?;
        }
        let mut changed = match followed {
            Some(followed) => {
                pin.follow(followed).map_err(|_| ConnectFailure::PinFull)?;
                // Of two hubs it followed neither of, the one it now
                // follows is no longer the fork it keeps (decision 212).
                pin.settle_fork(recoveries);
                true
            }
            None => false,
        };
        if let Some(address) = given {
            changed |= pin
                .give_address(address)
                .map_err(|_| ConnectFailure::PinFull)?;
        }
        if let Some((address, key)) = presented {
            changed |= pin
                .repin(&address, key)
                .map_err(|_| ConnectFailure::PinFull)?;
        }
        Ok((pin, changed))
    }

    /// The agent's pin and approval after the hub's signed `welcome`,
    /// which reached it `waited` after it sent `Hello` and which it acts on
    /// only once the welcome holds, with the welcome as read. The
    /// welcome is checked against `pin`'s generation floor, and the pin is
    /// written when the hub's generation raises it or it `changed` on this
    /// connection. `builds` are the connection's, which a payload that
    /// doesn't read tells apart.
    async fn take_welcome(
        &self,
        mut pin: HubPin,
        agent_key: PublicKey,
        welcome: &HubEnvelope,
        waited: SignedDuration,
        changed: bool,
        builds: &ProvenBuilds,
    ) -> Result<(Connected, Welcome), ConnectFailure> {
        if welcome.kind != welcome_kind() {
            return Err(ConnectFailure::OutOfTurn);
        }
        // Signed by the hub, so a payload this build can't read is the
        // hub's other build.
        let read = read_welcome(&welcome.payload).map_err(|_| {
            builds
                .unreadable()
                .map_or(ConnectFailure::Unsigned, ConnectFailure::VersionMismatch)
        })?;
        read.check(welcome.expires_at, waited, PROTOCOLS, pin.generation)
            .map_err(ConnectFailure::Welcome)?;
        let raised = read.generation > pin.generation;
        if raised {
            pin.generation = read.generation;
        }
        if raised || changed {
            self.identity.write_pin(&pin).await?;
        }
        Ok((
            Connected {
                approval: read.approval,
                pin,
                agent_key,
                new_epoch: read.new_epoch,
            },
            read,
        ))
    }
}

impl ConnectToHub {
    /// The forked recovery between `chosen` and `opened`, two connections
    /// one probe opened against `pin`, each following a recovery from its
    /// recovery key: one hub's list forks from the other's (decision 212).
    /// The fork is told against `chosen`'s recovery from the same key, which
    /// is kept beside the other, so a token from either hub ends it.
    fn forked_between(&self, pin: &HubPin, chosen: &Opened, opened: &Opened) -> Option<Forked> {
        let (Some(ours), Some(_)) = (chosen.followed, opened.followed) else {
            return None;
        };
        let other = fork_between(
            pin.recovery_key,
            &chosen.challenge.recoveries,
            &opened.challenge.recoveries,
            |key, bytes, signature| self.signing.verify(key, bytes, signature),
        )?;
        let beside = chosen
            .challenge
            .recoveries
            .iter()
            .find(|recovery| recovery.old_recovery_key == other.old_recovery_key)
            .cloned();
        // Named by the recovery that forked when the chosen hub's list
        // holds it, as the pin's `forked_hubs` names it, so the failure,
        // the log, the page and `hub-status` name the same two hubs.
        let (hub_key, number) = beside
            .as_ref()
            .map_or((ours.hub_key, ours.number), |beside| {
                (beside.new_hub_key, beside.number)
            });
        Some(Forked {
            hub_key,
            number,
            other,
            beside,
        })
    }

    /// Keeps `forked`'s other recovery in the pin, read again while the
    /// attempt is held, unless it keeps one already, when it was first
    /// seen, and logs it once, naming both hubs (decision 212). Nothing is
    /// written when the pin is no longer `against`, the one the fork was
    /// found against: a token may have ended the fork meanwhile, and the
    /// next connection looks again.
    async fn keep_fork(&self, forked: &Forked, against: &HubPin) -> Result<(), ConnectFailure> {
        let attempt = self.identity.begin_attempt().await?;
        let pin = self.identity.pin().await?;
        let Some(mut pin) = pin.filter(|held| held == against) else {
            return Err(ConnectFailure::PinChanged);
        };
        let kept = pin
            .keep_fork_beside(
                forked.other.clone(),
                forked.beside.clone(),
                self.clock.now(),
            )
            .map_err(|_| ConnectFailure::PinFull)?;
        if kept {
            self.identity.write_pin(&pin).await?;
            log::warn!(
                "two hubs were recovered from one Recovery Kit: the hub {} under recovery {} and \
                 the hub {} under recovery {}; this machine runs nothing but checks until a token \
                 pairs it again (maintenance-hub-forked)",
                Fingerprint::of_key(&forked.hub_key),
                forked.number,
                Fingerprint::of_key(&forked.other.new_hub_key),
                forked.other.number,
            );
        }
        drop(attempt);
        Ok(())
    }

    /// The fork the pin keeps and hasn't marked told, with its two hubs;
    /// none when it keeps none, or keeps one marked told.
    pub async fn fork_to_tell(&self) -> Result<Option<(ForkId, ForkedHubs)>, IdentityError> {
        Ok(self
            .identity
            .pin()
            .await?
            .and_then(|pin| pin.fork_to_tell()))
    }

    /// Marks `id`, the fork the machine told its rules of, in the pin, read
    /// again while the attempt is held, and only while it still keeps that
    /// fork: a token may have ended it meanwhile, and another fork been
    /// kept.
    pub async fn fork_told(&self, id: ForkId) -> Result<(), ForkMarkFailed> {
        let attempt = self
            .identity
            .begin_attempt()
            .await
            .map_err(ForkMarkFailed::Read)?;
        let Some(mut pin) = self.identity.pin().await.map_err(ForkMarkFailed::Read)? else {
            return Ok(());
        };
        if pin.mark_fork_told(id).map_err(ForkMarkFailed::Pin)? {
            self.identity
                .write_pin(&pin)
                .await
                .map_err(ForkMarkFailed::Write)?;
        }
        drop(attempt);
        Ok(())
    }
}

/// The number of the recovery an opened connection's hub follows to, none
/// when it proved the pinned key: the higher is chosen.
fn reached(opened: &Opened) -> Option<u32> {
    opened.followed.map(|followed| followed.number)
}

/// A certificate that isn't the pinned one, as a pinned connection says.
fn pin_mismatch() -> ConnectFailure {
    ConnectFailure::Link(LinkError::PinMismatch)
}

/// Why a retry open to any key failed, as the closed code its log line
/// ends with: nothing of a key, and none of the system's own text (I4).
fn retry_failure(failure: &ConnectFailure) -> &'static str {
    match failure {
        ConnectFailure::Link(error) => match error {
            LinkError::Unreachable { .. } => "unreachable",
            LinkError::PinMismatch => "pin-mismatch",
            LinkError::Untrusted { .. } => "untrusted",
            LinkError::TlsRefused { .. } => "tls-refused",
            LinkError::Closed { .. } => "closed",
            LinkError::Unreadable => "unreadable",
        },
        ConnectFailure::Challenge(refused) => match refused {
            ChallengeRefused::HubKeyMismatch => "hub-key-mismatch",
            ChallengeRefused::HubProofInvalid => "hub-proof-invalid",
            ChallengeRefused::NoCommonHandshake => "no-common-handshake",
            ChallengeRefused::BindingUnavailable => "binding-unavailable",
        },
        ConnectFailure::OutOfTurn => "out-of-turn",
        ConnectFailure::NotPaired => "not-paired",
        ConnectFailure::Route(_) => "route",
        ConnectFailure::Unsigned => "unsigned",
        ConnectFailure::Refused(_) => "refused",
        ConnectFailure::Welcome(_) => "welcome",
        ConnectFailure::PinFull => "pin-full",
        ConnectFailure::PinChanged => "pin-changed",
        ConnectFailure::Forked(_) => "hub-forked",
        ConnectFailure::VersionMismatch(_) => "version-mismatch",
        ConnectFailure::Identity(_) => "identity",
        ConnectFailure::Signing(_) => "signing",
        ConnectFailure::Random(_) => "random",
    }
}

fn read(frame: api::sync::HubFrame) -> Result<HubMessage, ConnectFailure> {
    hub_message(&frame).map_err(|_| ConnectFailure::OutOfTurn)
}

/// `failure`, told to the hub when it is a mismatch: the machine closes
/// `link` `version-mismatch` naming its own build, which the hub keeps as
/// refused (#2210). Only a frame of a hub whose `Challenge` proved it
/// makes a mismatch, so no build goes to a hub that proved nothing.
async fn told(link: &mut dyn HubLink, failure: ConnectFailure) -> ConnectFailure {
    if let ConnectFailure::VersionMismatch(mismatch) = &failure {
        let reason = CloseReason::version_mismatch(Some(&mismatch.machine));
        // The connection ends either way: a close the hub doesn't hear,
        // as on a link it already closed, changes nothing here.
        let _ = link.close(reason.as_str()).await;
    }
    failure
}

/// `error` on a connection whose hub proved itself with `builds`: a
/// version mismatch when it shows one, the link's failure otherwise.
fn lost(builds: &ProvenBuilds, error: LinkError) -> ConnectFailure {
    builds
        .refused(&error)
        .map_or(ConnectFailure::Link(error), ConnectFailure::VersionMismatch)
}

#[cfg(test)]
mod tests;
