use std::collections::VecDeque;
use std::sync::Arc;

use api::ErrorCode;
use api::sync::HubFrame;
use domain::fleet::{
    Ack, AgentEnvelope, Binding, CommandId, EpochSeconds, FIRST_SEQUENCE, HubEnvelope,
    MAX_COMMANDS_IN_FLIGHT, Nonce, PayloadDigest, PlansReport, PublicKey, ReadId, ReadRequest,
    ReportedProgress, Shape, ShapesRead, SignedMessage, SigningSeed, Welcome, WireName, ack_kind,
    command_result_kind, fresh_on_hub_time, grants_kind, heartbeat_ack_kind, heartbeat_kind,
    plans_ack_kind, plans_kind, progress_kind, read_result_kind, release_kind, released_kind,
    report_kind, repos_kind, withheld_kind,
};
use domain::maintenance::{LeaseEpoch, RepoGrants, RepositoryReport, RunningBackup};
use domain::{AgentId, RepositoryId, SignedDuration};

use super::wire::{
    HubMessage, PageOf, agent_envelope_frame, command_result_payload, from_an_older_hub,
    heartbeat_payload, hub_message, joined, plans_payload, progress_payload, read_ack,
    read_command, read_grants, read_heartbeat_ack, read_plans_ack, read_read, read_released,
    read_result_payload, read_withheld, release_payload, report_payload, repos_payload,
};
use crate::hub_commands::{CommandAnswer, Heard, ReadAnswer, ReceivedCommand};
use crate::ports::{Clock, HubLink, LinkError, OutboxEntry, Signing, SigningError};

/// The hub's answer to the agent's report of its repositories.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HubGrants {
    /// Its grants, and its verdict on each claim it didn't grant.
    Granted(RepoGrants),
    /// It withholds every grant in recovery mode: the machine keeps what it
    /// holds, which runs out on its own.
    Withheld,
    /// Its grants alone, as a hub older than decision 210 sends them: they
    /// are refused, as they name no verdicts, and the machine keeps what it
    /// holds, which runs out on its own. The connection is still in step.
    FromAnOlderHub,
}

/// Why a connection after the handshake went on no further. None carries a
/// seed (I4).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChannelError {
    /// The connection ended or didn't carry the message.
    Link(LinkError),
    /// A message the hub didn't sign on this connection, or signed out of
    /// sequence: nothing in it is acted on.
    Unsigned,
    /// A message whose expiry has passed on the hub's time, or lies further
    /// ahead than a hub signs.
    Expired,
    /// A message of a kind the agent doesn't take there, or whose payload
    /// isn't the kind's.
    OutOfTurn,
    /// The agent's count of its own messages ran out.
    SequenceSpent,
    Signing(SigningError),
}

impl From<LinkError> for ChannelError {
    fn from(error: LinkError) -> Self {
        Self::Link(error)
    }
}

impl From<SigningError> for ChannelError {
    fn from(error: SigningError) -> Self {
        Self::Signing(error)
    }
}

/// The connection to the hub after its `Welcome` (decision 120, "Signed
/// messages after the handshake"): each message the agent sends is signed
/// for this agent and connection with the next sequence number, and each
/// the hub sends is acted on only once its signature, its sequence number
/// and its expiry, on the hub's time, hold.
pub struct AgentChannel {
    link: Box<dyn HubLink>,
    signing: Arc<dyn Signing>,
    clock: Arc<dyn Clock>,
    seed: SigningSeed,
    bound: Bound,
    /// The sequence number of the agent's next message.
    next_sent: u64,
    /// The sequence number the hub's next message must carry.
    next_received: u64,
    /// When the hub signed its `Welcome`, on its clock.
    welcomed_at: EpochSeconds,
    /// The session's shapes the hub reads, as its signed `Welcome` listed
    /// them (#2212).
    hub_shapes: ShapesRead,
    /// When the agent sent `Hello`, on its monotonic clock.
    hello_sent: SignedDuration,
    /// The hub's commands taken while the agent waited for another message,
    /// which it hasn't answered, at most [`MAX_COMMANDS_IN_FLIGHT`].
    commands: VecDeque<ReceivedCommand>,
    /// The commands dropped unacted to make room for a newer one, which
    /// the agent answers expired, at most [`MAX_COMMANDS_IN_FLIGHT`].
    dropped: VecDeque<CommandId>,
    /// The hub's reads taken while the agent waited for another message,
    /// which it hasn't answered, at most [`MAX_COMMANDS_IN_FLIGHT`].
    reads: VecDeque<ReadRequest>,
    /// The reads that came while [`MAX_COMMANDS_IN_FLIGHT`] were held,
    /// which the agent refuses with [`ErrorCode::ReadBusy`] rather than
    /// drop unanswered, at most [`MAX_COMMANDS_IN_FLIGHT`]: the hub sends
    /// one read at a time, so only a hub that misbehaves sends more.
    busy: VecDeque<ReadId>,
}

/// What every signed message on one connection is bound to.
#[derive(Clone, Copy)]
pub(super) struct Bound {
    pub(super) hub_key: PublicKey,
    pub(super) agent_id: AgentId,
    pub(super) agent_nonce: Nonce,
    pub(super) hub_nonce: Nonce,
    pub(super) binding: Binding,
}

impl std::fmt::Debug for AgentChannel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentChannel")
            .field("next_sent", &self.next_sent)
            .field("next_received", &self.next_received)
            .finish_non_exhaustive()
    }
}

impl AgentChannel {
    /// The connection whose `Hello`, sent at `hello_sent`, the hub answered
    /// with `welcome`; both carried sequence number 1.
    pub(super) fn after_welcome(
        link: Box<dyn HubLink>,
        signing: Arc<dyn Signing>,
        clock: Arc<dyn Clock>,
        seed: SigningSeed,
        bound: Bound,
        welcome: &Welcome,
        hello_sent: SignedDuration,
    ) -> Self {
        let next = FIRST_SEQUENCE.saturating_add(1);
        Self {
            link,
            signing,
            clock,
            seed,
            bound,
            next_sent: next,
            next_received: next,
            welcomed_at: welcome.signed_at,
            hub_shapes: welcome.reads,
            hello_sent,
            commands: VecDeque::new(),
            dropped: VecDeque::new(),
            reads: VecDeque::new(),
            busy: VecDeque::new(),
        }
    }

    /// The key of the hub this connection proved, which every message on
    /// it is bound to, whatever the machine's pin names by now.
    pub const fn hub_key(&self) -> &PublicKey {
        &self.bound.hub_key
    }

    /// The session's shapes the hub reads: none from a hub before the
    /// lists (#2212).
    pub const fn hub_shapes(&self) -> ShapesRead {
        self.hub_shapes
    }

    /// Sends the report `entry`, signed with the next sequence number.
    pub async fn send_report(&mut self, entry: &OutboxEntry) -> Result<(), ChannelError> {
        self.send(report_kind(), report_payload(entry)).await
    }

    /// The hub's next acknowledgement, once it holds. A signed message of
    /// a kind this build doesn't take is counted and passed over.
    pub async fn receive_ack(&mut self) -> Result<Ack, ChannelError> {
        loop {
            let envelope = self.receive().await?;
            if envelope.kind == ack_kind() {
                return read_ack(&envelope.payload).map_err(|_| ChannelError::OutOfTurn);
            }
        }
    }

    /// Sends `pages`, the report's pages, as every repository the agent
    /// uses (`ReposSnapshot`), each signed with the next sequence number:
    /// in pages to a hub whose signed `Welcome` lists them, and to another
    /// only the first page, whole, as a hub before pages would take each
    /// page as the whole report (#2213).
    pub async fn send_repos(
        &mut self,
        pages: &[Vec<RepositoryReport>],
    ) -> Result<(), ChannelError> {
        if !self.hub_shapes.reads(Shape::PagedReports) {
            let first = pages.first().map_or(&[][..], Vec::as_slice);
            return self.send(repos_kind(), repos_payload(first, None)).await;
        }
        let count = pages.len();
        for (at, page) in pages.iter().enumerate() {
            let page_of = at
                .checked_add(1)
                .and_then(|number| PageOf::new(number, count))
                .ok_or(ChannelError::OutOfTurn)?;
            self.send(repos_kind(), repos_payload(page, Some(page_of)))
                .await?;
        }
        Ok(())
    }

    /// The hub's next answer to the agent's report of its repositories,
    /// once it holds: its grants, once every page of them is in, or that it
    /// withholds them in recovery mode (`GrantsWithheld`), so the machine
    /// keeps what it holds, or that it runs an older Ladderback, whose
    /// grants name no verdicts and are refused (decision 210). A page out
    /// of order, of another count, generation or signing time, or naming a
    /// repository an earlier page named, refuses the whole answer, and a
    /// `GrantsWithheld` stands for it whole (#2213). A signed message of
    /// another kind is counted and passed over.
    pub async fn receive_grants(&mut self) -> Result<HubGrants, ChannelError> {
        let mut so_far: Option<(RepoGrants, PageOf)> = None;
        loop {
            let envelope = self.receive().await?;
            if envelope.kind == grants_kind() {
                let (page, page_of) = match read_grants(&envelope.payload) {
                    Ok(read) => read,
                    Err(_) if so_far.is_none() && from_an_older_hub(&envelope.payload) => {
                        return Ok(HubGrants::FromAnOlderHub);
                    }
                    Err(_) => return Err(ChannelError::OutOfTurn),
                };
                let grants = match so_far.take() {
                    None if page_of.is_first() => page,
                    Some((before, last)) if page_of.follows(last) => {
                        joined(before, page).ok_or(ChannelError::OutOfTurn)?
                    }
                    _ => return Err(ChannelError::OutOfTurn),
                };
                if page_of.is_last() {
                    return Ok(HubGrants::Granted(grants));
                }
                so_far = Some((grants, page_of));
                continue;
            }
            if envelope.kind == withheld_kind() {
                return read_withheld(&envelope.payload)
                    .map(|()| HubGrants::Withheld)
                    .map_err(|_| ChannelError::OutOfTurn);
            }
        }
    }

    /// Sends the snapshot of the agent's `plans`, signed with the next
    /// sequence number: a report `ReadPlans` read, which fits one frame.
    pub async fn send_plans(&mut self, plans: &PlansReport) -> Result<(), ChannelError> {
        self.send(plans_kind(), plans_payload(plans)).await
    }

    /// The hub's next `PlansAck`, once it holds. A signed message of a kind
    /// this build doesn't take is counted and passed over.
    pub async fn receive_plans_ack(&mut self) -> Result<(), ChannelError> {
        loop {
            let envelope = self.receive().await?;
            if envelope.kind == plans_ack_kind() {
                return read_plans_ack(&envelope.payload).map_err(|_| ChannelError::OutOfTurn);
            }
        }
    }

    /// Sends the release of the agent's lease on `repository` at `epoch`
    /// (`ReleaseAck`), signed with the next sequence number.
    pub async fn send_release(
        &mut self,
        repository: &RepositoryId,
        epoch: LeaseEpoch,
    ) -> Result<(), ChannelError> {
        self.send(release_kind(), release_payload(repository, epoch))
            .await
    }

    /// The release the hub next says it took, once its answer holds. A
    /// signed message of another kind is counted and passed over.
    pub async fn receive_released(&mut self) -> Result<(RepositoryId, LeaseEpoch), ChannelError> {
        loop {
            let envelope = self.receive().await?;
            if envelope.kind == released_kind() {
                return read_released(&envelope.payload).map_err(|_| ChannelError::OutOfTurn);
            }
        }
    }

    /// Sends `progress`, signed with the next sequence number; the hub
    /// answers it with nothing.
    pub async fn send_progress(&mut self, progress: &ReportedProgress) -> Result<(), ChannelError> {
        self.send(progress_kind(), progress_payload(progress)).await
    }

    /// Sends a heartbeat naming `running`, the backups the machine runs, or
    /// saying it can't tell, signed with the next sequence number (§16,
    /// decisions 159 and 166).
    pub async fn send_heartbeat(
        &mut self,
        running: Option<&[RunningBackup]>,
    ) -> Result<(), ChannelError> {
        self.send(heartbeat_kind(), heartbeat_payload(running))
            .await
    }

    /// The hub's next `HeartbeatAck`, once it holds: the repositories
    /// whose prune the hub holds, or `None` when it can't tell, as for a
    /// list this build can't read, which holds every prune and keeps the
    /// connection. A signed message of a kind this build doesn't take is
    /// counted and passed over.
    pub async fn receive_heartbeat_ack(
        &mut self,
    ) -> Result<Option<Vec<RepositoryId>>, ChannelError> {
        loop {
            let envelope = self.receive().await?;
            if envelope.kind == heartbeat_ack_kind() {
                return Ok(read_heartbeat_ack(&envelope.payload).unwrap_or(None));
            }
        }
    }

    /// The next command the hub sent while the agent waited for another
    /// message, which it hasn't answered; none when there is none.
    pub fn buffered_command(&mut self) -> Option<ReceivedCommand> {
        self.commands.pop_front()
    }

    /// The next command or read the hub sent that the agent hasn't
    /// answered, commands first: one it took while it waited for another
    /// message, or else the hub's next, whenever it comes. Cancel-safe: a
    /// listen given up loses nothing it heard. A signed message of a kind
    /// this build doesn't take is counted and passed over.
    pub async fn listen(&mut self) -> Result<Heard, ChannelError> {
        loop {
            if let Some(command) = self.commands.pop_front() {
                return Ok(Heard::Command(command));
            }
            if let Some(read) = self.reads.pop_front() {
                return Ok(Heard::Read(read));
            }
            let frame = self.link.listen().await?;
            // A message that is neither, unasked, is passed over.
            let _ = self.take(&frame)?;
        }
    }

    /// The next read the hub sent while the agent waited for another
    /// message, which it hasn't answered; none when there is none.
    pub fn buffered_read(&mut self) -> Option<ReadRequest> {
        self.reads.pop_front()
    }

    /// Sends `answer` to the hub's read `id` (`ReadResult`), within one
    /// frame, signed with the next sequence number.
    pub async fn send_read_result(
        &mut self,
        id: ReadId,
        answer: &ReadAnswer,
    ) -> Result<(), ChannelError> {
        self.send(read_result_kind(), read_result_payload(id, answer))
            .await
    }

    /// Answers each command the agent dropped unacted to make room for a
    /// newer one: it came too long before the agent could act on it, so
    /// its answer is [`ErrorCode::CommandExpired`]. Then refuses each read
    /// that came while the agent held as many as it takes, with
    /// [`ErrorCode::ReadBusy`].
    pub async fn answer_dropped(&mut self) -> Result<(), ChannelError> {
        while let Some(id) = self.dropped.pop_front() {
            let expired = CommandAnswer::Refused {
                code: ErrorCode::CommandExpired,
                retry_at: None,
            };
            self.send_command_result(id, &expired).await?;
        }
        while let Some(id) = self.busy.pop_front() {
            self.send_read_result(id, &ReadAnswer::Refused(ErrorCode::ReadBusy))
                .await?;
        }
        Ok(())
    }

    /// Sends `answer` to the hub's command `id` (`CommandResult`), signed
    /// with the next sequence number.
    pub async fn send_command_result(
        &mut self,
        id: CommandId,
        answer: &CommandAnswer,
    ) -> Result<(), ChannelError> {
        self.send(command_result_kind(), command_result_payload(id, answer))
            .await
    }

    /// Sends `payload` as a message of `kind`, signed as any other: for a
    /// test of what the hub does with a message the agent wouldn't write.
    #[cfg(test)]
    pub(crate) async fn send_as_is(
        &mut self,
        kind: WireName,
        payload: Vec<u8>,
    ) -> Result<(), ChannelError> {
        self.send(kind, payload).await
    }

    /// Sends a message of `kind` holding `payload`, signed with the next
    /// sequence number.
    async fn send(&mut self, kind: WireName, payload: Vec<u8>) -> Result<(), ChannelError> {
        let sequence = self.next_sent;
        let next = sequence.checked_add(1).ok_or(ChannelError::SequenceSpent)?;
        let bound = self.bound;
        let said = SignedMessage::AgentMessage {
            hub_key: bound.hub_key,
            agent_id: bound.agent_id,
            agent_nonce: bound.agent_nonce,
            hub_nonce: bound.hub_nonce,
            binding: bound.binding,
            sequence,
            kind: &kind,
            payload: PayloadDigest::of(&payload),
        };
        let signature = self.signing.sign(&self.seed, &said.to_bytes())?;
        self.next_sent = next;
        self.link
            .send(&agent_envelope_frame(&AgentEnvelope {
                kind,
                seq: sequence,
                payload,
                signature,
            }))
            .await?;
        Ok(())
    }

    /// The hub's next signed message other than a command, once it holds;
    /// each command before it is kept to be answered.
    async fn receive(&mut self) -> Result<HubEnvelope, ChannelError> {
        loop {
            let frame = self.link.receive().await?;
            if let Some(envelope) = self.take(&frame)? {
                return Ok(envelope);
            }
        }
    }

    /// The signed message `frame` holds, once it holds; none when it is a
    /// command or a read, which is kept to be answered, a command with the
    /// hub's time it came at. A command that finds
    /// [`MAX_COMMANDS_IN_FLIGHT`] held unanswered makes room by dropping
    /// the oldest, which the hub has stopped waiting for: it waits on no
    /// more at once. A read that finds as many is kept to be refused.
    fn take(&mut self, frame: &HubFrame) -> Result<Option<HubEnvelope>, ChannelError> {
        let since = self.clock.monotonic().saturating_sub(self.hello_sent);
        let Ok(HubMessage::Signed(envelope)) = hub_message(frame) else {
            return Err(ChannelError::OutOfTurn);
        };
        let bound = self.bound;
        let signed = SignedMessage::HubMessage {
            hub_key: bound.hub_key,
            agent_id: bound.agent_id,
            agent_nonce: bound.agent_nonce,
            hub_nonce: bound.hub_nonce,
            binding: bound.binding,
            sequence: envelope.seq,
            expires_at: envelope.expires_at,
            kind: &envelope.kind,
            payload: PayloadDigest::of(&envelope.payload),
        };
        if envelope.seq != self.next_received
            || !self
                .signing
                .verify(&bound.hub_key, &signed.to_bytes(), &envelope.signature)
        {
            return Err(ChannelError::Unsigned);
        }
        self.next_received = self.next_received.saturating_add(1);
        if !fresh_on_hub_time(self.welcomed_at, since, envelope.expires_at) {
            return Err(ChannelError::Expired);
        }
        if let Some(read) =
            read_read(&envelope.kind, &envelope.payload).map_err(|_| ChannelError::OutOfTurn)?
        {
            if self.reads.len() < MAX_COMMANDS_IN_FLIGHT {
                self.reads.push_back(read);
            } else {
                if self.busy.len() >= MAX_COMMANDS_IN_FLIGHT {
                    // Older still: the hub has stopped waiting for it.
                    self.busy.pop_front();
                }
                self.busy.push_back(read.id);
            }
            return Ok(None);
        }
        let request =
            read_command(&envelope.kind, &envelope.payload).map_err(|_| ChannelError::OutOfTurn)?;
        let Some(request) = request else {
            return Ok(Some(envelope));
        };
        if self.commands.len() >= MAX_COMMANDS_IN_FLIGHT
            && let Some(oldest) = self.commands.pop_front()
        {
            if self.dropped.len() >= MAX_COMMANDS_IN_FLIGHT {
                // Older still: no one waits for its answer.
                self.dropped.pop_front();
            }
            self.dropped.push_back(oldest.request.id);
        }
        self.commands.push_back(ReceivedCommand {
            request,
            welcomed_at: self.welcomed_at,
            since,
            hello_sent: self.hello_sent,
        });
        Ok(None)
    }
}
