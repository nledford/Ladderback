use api::sync::{AgentFrame, ConnectHead, HubFrame};
use domain::AgentId;
use domain::fleet::{
    Accepts, AgentRecord, IntakeFrom, KEY_BYTES, MachineVersion, PublicKey, ShapesRead,
    VersionMismatch, WireName,
};

use super::hub::{
    HelloAnswer, HubHandshake, HubKeys, HubPairing, HubPairingError, MessageRefused, ProofAnswer,
    Syncing,
};
use super::wire::{
    AgentMessage, agent_message, answer_frame, challenge_frame, hub_envelope_frame, read_hello,
};
use domain::fleet::PairAnswer;

/// The close reason of a message out of turn or one that doesn't read: a
/// second `Connect`, a `Pair` before the `Challenge`, a frame that isn't
/// one, a signed message of a kind the hub doesn't take there (decision
/// 120, "Bounds before the proofs").
pub const PROTOCOL_ERROR: &str = "protocol-error";
/// The close reason of a `Connect` naming the hub's own TLS on a session
/// without it (decision 121, `binding-unavailable`).
pub const BINDING_UNAVAILABLE: &str = "binding-unavailable";
/// The close reason of a signed message that doesn't hold, or whose
/// sequence number isn't the next (decision 120, "Signed messages after
/// the handshake").
pub const SEQUENCE_ERROR: &str = "sequence-error";
/// The close reason of a report at a place the hub took that isn't the
/// report it took there, from an agent whose `Hello` stated its outbox: the
/// agent reconnects, and its next `Hello` is told to start a new epoch
/// (decision 177).
pub const OUTBOX_DIVERGED: &str = "outbox-diverged";
/// The close reason of a frame that doesn't read from a machine whose build
/// isn't the hub's, followed by the hub's build when it reads as one
/// (#2031): the two builds don't read each other's frames, and a person
/// upgrades one of them.
pub const VERSION_MISMATCH: &str = "version-mismatch";

/// Why the hub closes a connection unanswered: one of the codes above, and
/// after `version-mismatch` the hub's build. At most 81 bytes, a code and a
/// build of at most [`MAX_VERSION_BYTES`](domain::fleet::MAX_VERSION_BYTES),
/// within the 123 a WebSocket close frame carries.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CloseReason(String);

impl CloseReason {
    /// `version-mismatch`, naming `hub`'s build when it has one.
    pub(super) fn version_mismatch(hub: Option<&MachineVersion>) -> Self {
        match hub {
            Some(hub) => Self(format!("{VERSION_MISMATCH} {}", hub.as_str())),
            None => Self(VERSION_MISMATCH.to_owned()),
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl From<&'static str> for CloseReason {
    fn from(code: &'static str) -> Self {
        Self(code.to_owned())
    }
}

/// One connection on the hub's `/sync/v1`, from the agent's `Connect` to
/// the hub's answer to its `Pair`, or to its `Welcome` once the agent
/// proved itself, and on through an approved agent's reports.
#[derive(Debug)]
pub struct HubSession {
    keys: HubKeys,
    exporter: Option<[u8; KEY_BYTES]>,
    /// Where the connection came from, as the intake counts it (§16,
    /// decision 185).
    from: IntakeFrom,
    stage: Stage,
    /// The machine ID the agent's `Connect` named, once it read.
    pub(super) machine: Option<AgentId>,
    /// The build the agent's `Connect` named, when it named one that reads
    /// as a version (#2031).
    pub(super) machine_version: Option<MachineVersion>,
    /// The session's shapes the agent reads, as its signed `Hello` listed
    /// them (#2212); never its unsigned `Connect`'s list.
    pub(super) machine_shapes: ShapesRead,
    /// The hub sent this connection its `Welcome`: the handshake is over.
    pub(super) welcomed: bool,
}

impl HubSession {
    /// The approved agent the hub welcomed on this connection, once it
    /// takes its signed messages: the transport then holds the connection
    /// open past the handshake's bounds, as long as the agent isn't idle,
    /// and keeps it as the agent's one live connection (decision 120).
    pub fn syncing_agent(&self) -> Option<AgentId> {
        match &self.stage {
            Stage::Syncing(syncing) => Some(syncing.agent_id()),
            _ => None,
        }
    }

    /// The session's shapes the agent reads: none before its `Hello`, and
    /// from a build before the lists (#2212).
    pub const fn machine_shapes(&self) -> ShapesRead {
        self.machine_shapes
    }

    /// The commands the agent welcomed on this connection takes from the
    /// hub, as its `Hello` said: `None` before then, or when it didn't say
    /// (decision 176).
    pub fn accepts(&self) -> Option<Accepts> {
        match &self.stage {
            Stage::Syncing(syncing) => syncing.accepts().cloned(),
            _ => None,
        }
    }
}

/// How far a connection has come.
#[derive(Debug)]
enum Stage {
    /// Nothing yet: the hub waits for `Connect`.
    Opened,
    /// The hub sent its `Challenge` and waits for `Pair` or `Proof`.
    Challenged(HubHandshake),
    /// The agent proved itself as `AgentRecord`: the hub waits for `Hello`.
    Proved(HubHandshake, AgentRecord),
    /// A machine the registry doesn't know proved, with this counter, that
    /// it holds this key, while the hub's recovery from its Recovery Kit
    /// holds: the hub waits for `Hello` to take it in to wait (§16,
    /// decision 185).
    Waiting(HubHandshake, PublicKey, u64),
    /// The hub welcomed an approved agent and takes its signed messages.
    Syncing(Box<Syncing>),
    /// The hub answered the last message it takes.
    Done,
}

/// What the transport does after a frame.
#[derive(Debug)]
pub enum HubStep {
    /// Send the frame and wait for the agent's next.
    Reply(HubFrame),
    /// Send the frames, in order, and wait for the agent's next: the pages
    /// of the hub's grants (#2213).
    Replies(Vec<HubFrame>),
    /// Send nothing and wait for the agent's next frame.
    Wait,
    /// Send the frame and close: the pairing or the greeting is answered.
    Last(HubFrame),
    /// Close with this reason, unanswered.
    Close(CloseReason),
    /// The agent's frame didn't read as this build's: the transport closes
    /// with what [`HubPairing::unreadable`] decides (#2031).
    Unreadable,
    /// Close: the hub couldn't take the step. The transport logs the error.
    Fail(HubPairingError),
}

impl HubPairing {
    /// A session on a connection whose `tls-exporter` value is `exporter`,
    /// `None` on any but the hub's own TLS, from `from`, which the intake
    /// counts machines waiting after a recovery by. The hub's keys are read
    /// once per connection; they were made at the hub's start
    /// ([`Self::start`]).
    pub async fn session(
        &self,
        exporter: Option<[u8; KEY_BYTES]>,
        from: IntakeFrom,
    ) -> Result<HubSession, HubPairingError> {
        Ok(HubSession {
            keys: self.keys().await?,
            exporter,
            from,
            stage: Stage::Opened,
            machine: None,
            machine_version: None,
            machine_shapes: ShapesRead::NONE,
            welcomed: false,
        })
    }

    /// The hub's step on the agent's next frame: a `Challenge` to its
    /// `Connect`, the answer to its `Pair`, nothing to a `Proof` that holds
    /// and a signed refusal to one that doesn't, a signed `Welcome` to its
    /// `Hello`, and a closed connection for a message out of turn.
    pub async fn step(&self, session: &mut HubSession, frame: &AgentFrame) -> HubStep {
        let Ok(message) = agent_message(frame) else {
            return HubStep::Unreadable;
        };
        let stage = std::mem::replace(&mut session.stage, Stage::Done);
        match (message, stage) {
            (AgentMessage::Connect(connect), Stage::Opened) => {
                session.machine = Some(connect.agent_id);
                if let AgentFrame::Connect {
                    machine_version: Some(version),
                    ..
                } = frame
                {
                    session.machine_version = MachineVersion::parse(version).ok();
                }
                match self.challenge(&session.keys, &connect, session.exporter) {
                    Ok((challenge, handshake)) => {
                        session.stage = Stage::Challenged(handshake);
                        HubStep::Reply(challenge_frame(&challenge, self.own_release().as_ref()))
                    }
                    Err(HubPairingError::BindingUnavailable) => {
                        HubStep::Close(BINDING_UNAVAILABLE.into())
                    }
                    Err(error) => HubStep::Fail(error),
                }
            }
            (AgentMessage::Pair(pair), Stage::Challenged(handshake)) => {
                match self.pair(&session.keys, &handshake, &pair).await {
                    Ok(answer) => {
                        // Its `Pair` read and was taken: the builds read
                        // each other's frames (#2031).
                        if matches!(answer, PairAnswer::Paired(_))
                            && let Some(agent) = session.machine
                        {
                            self.no_longer_refused(agent).await;
                        }
                        HubStep::Last(answer_frame(&answer))
                    }
                    Err(error) => HubStep::Fail(error),
                }
            }
            (AgentMessage::Proof(proof), Stage::Challenged(handshake)) => {
                match self.prove(&session.keys, &handshake, &proof).await {
                    Ok(ProofAnswer::Proved(agent)) => {
                        session.stage = Stage::Proved(handshake, agent);
                        HubStep::Wait
                    }
                    Ok(ProofAnswer::Refused(refused)) => {
                        HubStep::Last(answer_frame(&PairAnswer::Refused(refused)))
                    }
                    Ok(ProofAnswer::Waiting(key)) => {
                        session.stage = Stage::Waiting(handshake, key, proof.counter);
                        HubStep::Wait
                    }
                    Err(error) => HubStep::Fail(error),
                }
            }
            // A waiting machine's session ends at its `Welcome`: it is sent
            // no command and none of its reports is taken (I1, I9).
            (AgentMessage::Signed(hello), Stage::Waiting(handshake, key, counter)) => {
                match self
                    .welcome_waiting(
                        &session.keys,
                        &handshake,
                        key,
                        counter,
                        session.from,
                        &hello,
                    )
                    .await
                {
                    Ok(Ok(HelloAnswer::Welcome { envelope, .. })) => {
                        session.welcomed = true;
                        HubStep::Last(hub_envelope_frame(&envelope))
                    }
                    Ok(Ok(HelloAnswer::Refused(refused))) => {
                        HubStep::Last(answer_frame(&PairAnswer::Refused(refused)))
                    }
                    Ok(Err(refused)) => closed(refused),
                    Err(error) => HubStep::Fail(error),
                }
            }
            (AgentMessage::Signed(hello), Stage::Proved(handshake, agent)) => {
                match self
                    .welcome(&session.keys, &handshake, &agent, &hello)
                    .await
                {
                    Ok(Ok(HelloAnswer::Refused(refused))) => {
                        HubStep::Last(answer_frame(&PairAnswer::Refused(refused)))
                    }
                    Ok(Ok(HelloAnswer::Welcome {
                        envelope,
                        outbox_stated,
                    })) => {
                        session.welcomed = true;
                        // Read again: the `Welcome` read it whole, so it
                        // reads.
                        let read = read_hello(&hello.payload).ok();
                        session.machine_shapes =
                            read.as_ref().map_or(ShapesRead::NONE, |read| read.reads);
                        let accepts = read.and_then(|read| read.accepts);
                        let reads = session.machine_shapes;
                        match self.syncing(handshake, &agent, outbox_stated, accepts, reads) {
                            Some(syncing) => {
                                session.stage = Stage::Syncing(Box::new(syncing));
                                HubStep::Reply(hub_envelope_frame(&envelope))
                            }
                            None => {
                                // A connection that ends at its `Welcome` (a
                                // waiting machine's): no longer refused
                                // (#2031). One that syncs is once it goes
                                // live or sends any frame after the
                                // `Welcome`, as it may not read it (#2210).
                                self.no_longer_refused(agent.agent_id).await;
                                HubStep::Last(hub_envelope_frame(&envelope))
                            }
                        }
                    }
                    Ok(Err(refused)) => closed(refused),
                    Err(error) => HubStep::Fail(error),
                }
            }
            (AgentMessage::Signed(message), Stage::Syncing(mut syncing)) => {
                match self
                    .take_message(&session.keys, &mut syncing, &message)
                    .await
                {
                    Ok(Ok(answers)) => {
                        session.stage = Stage::Syncing(syncing);
                        let mut frames: Vec<HubFrame> =
                            answers.iter().map(hub_envelope_frame).collect();
                        match frames.len() {
                            0 => HubStep::Wait,
                            1 => frames.pop().map_or(HubStep::Wait, HubStep::Reply),
                            _ => HubStep::Replies(frames),
                        }
                    }
                    Ok(Err(refused)) => {
                        // A message after the `Welcome`, even one the hub
                        // refuses, proves the machine read it: an earlier
                        // refusal names builds it no longer runs (#2210).
                        self.no_longer_refused(syncing.agent_id()).await;
                        closed(refused)
                    }
                    Err(error) => HubStep::Fail(error),
                }
            }
            _ => HubStep::Close(PROTOCOL_ERROR.into()),
        }
    }

    /// How the hub closes `session` on a frame that doesn't read as this
    /// build's, whose text is `text`: `version-mismatch` naming the hub's
    /// build when the machine's `Connect` named another build or none, and
    /// `protocol-error` when it named the hub's own, as then the frame is a
    /// fault, not a skew. A first frame that doesn't read is read leniently
    /// for its machine ID and build. Before the `Welcome`, the hub keeps
    /// the refusal of a machine it registered (#2031).
    pub async fn unreadable(&self, session: &mut HubSession, text: &str) -> CloseReason {
        if matches!(session.stage, Stage::Opened)
            && let Some(head) = ConnectHead::from_text(text)
        {
            session.machine = head
                .machine_id
                .and_then(|id| domain::Uuid::try_parse(&id).ok())
                .map(AgentId::from_uuid);
            session.machine_version = head
                .version
                .and_then(|version| MachineVersion::parse(&version).ok());
        }
        // A frame after the `Welcome` that isn't a message proves the
        // machine read it too: an earlier refusal names builds it no
        // longer runs (#2210).
        if let Some(agent) = session.syncing_agent() {
            self.no_longer_refused(agent).await;
        }
        session.stage = Stage::Done;
        let hub = self.own_version();
        let Some(mismatch) = VersionMismatch::between(hub.clone(), session.machine_version.clone())
        else {
            return PROTOCOL_ERROR.into();
        };
        if !session.welcomed
            && let Some(agent) = session.machine
        {
            self.refused(agent, mismatch).await;
        }
        CloseReason::version_mismatch(self.own_release().as_ref())
    }

    /// Takes the agent's close of `session`, whose reason is `reason`: a
    /// machine that can't read a frame of the hub's closes
    /// `version-mismatch` naming its own build, which the hub keeps as the
    /// refusal of a machine it registered, as when it can't read the
    /// machine's, unless the machine's connection is live (#2210). Only a
    /// session past its `Welcome`, whose machine proved itself, takes it:
    /// a machine closes only once its `Hello` is answered, and a close in
    /// the handshake could come from any device naming a machine's ID.
    pub async fn machine_closed(&self, session: &mut HubSession, reason: &str) {
        let Some(agent) = session.syncing_agent() else {
            return;
        };
        let Some(rest) = reason.strip_prefix(VERSION_MISMATCH) else {
            return;
        };
        // A build the close doesn't name, or names unreadably, is the
        // `Connect`'s.
        let named = match rest {
            "" => None,
            rest => match rest.strip_prefix(' ') {
                Some(build) => MachineVersion::parse(build).ok(),
                None => return,
            },
        };
        let machine = named.or_else(|| session.machine_version.clone());
        if let Some(mismatch) = VersionMismatch::between(self.own_version(), machine) {
            self.refused(agent, mismatch).await;
        }
    }

    /// The hub's command of `kind` holding `payload` to the agent it syncs
    /// with on `session`, signed for this connection with the hub's next
    /// sequence number (§16, decision 176); none before the agent's
    /// `Welcome`, or when the hub can't sign.
    pub async fn command_frame(
        &self,
        session: &mut HubSession,
        kind: WireName,
        payload: Vec<u8>,
    ) -> Option<HubFrame> {
        let Stage::Syncing(syncing) = &mut session.stage else {
            return None;
        };
        match self.signed_for(&session.keys, syncing, kind, payload) {
            Ok(envelope) => Some(hub_envelope_frame(&envelope)),
            Err(error) => {
                log::error!("the hub couldn't sign its command: {error:?}");
                None
            }
        }
    }
}

/// How the hub closes on a signed message it refuses: one it can't read
/// is the transport's to decide (#2031).
fn closed(refused: MessageRefused) -> HubStep {
    match refused {
        MessageRefused::Unexpected => HubStep::Unreadable,
        MessageRefused::NotTaken => HubStep::Close(PROTOCOL_ERROR.into()),
        MessageRefused::Unsigned | MessageRefused::OutOfSequence => {
            HubStep::Close(SEQUENCE_ERROR.into())
        }
        MessageRefused::Diverged => HubStep::Close(OUTBOX_DIVERGED.into()),
    }
}

#[cfg(test)]
mod tests;
