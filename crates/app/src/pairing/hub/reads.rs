//! The hub's reads of its machines (§16, decision 204, points 4 to 7): a
//! person on the hub opens a run's log on a machine's page, and the hub
//! sends a `Read` of it on the machine's live connection, when the machine
//! named that kind of read in its `accepts`. The hub has one read in
//! flight to a machine at a time and one more waiting for its turn; a
//! third is refused as busy. Each ask waits at most [`READ_ANSWER_WITHIN`]
//! from when it was made, its turn included, for the answer, matched by
//! the read's ID, used once. It passes the page on to the person who asked
//! and never keeps, logs or announces its lines (I4): they live on the
//! machine.

use std::collections::HashMap;
use std::sync::{Arc, PoisonError};

use api::ErrorCode;
use domain::AgentId;
use domain::fleet::{AgentStatus, HubRead, READ_ANSWER_WITHIN, ReadId, WireName, needs_sign_in};
use futures::channel::oneshot;
use futures::future::{Either, select};

use super::presence::OutgoingCommand;
use super::{Answered, HubPairing, MessageRefused};
use crate::pairing::wire::{ReadPage, read_payload, read_read, read_read_result};

/// How many random bytes a read's ID holds.
const ID_RANDOM_BYTES: usize = 16;

/// How many asks of one machine the hub holds at once: the read in flight
/// and one waiting for its turn.
const ASKS_HELD: usize = 2;

/// A read a person on the hub asks of a machine: the machine, what to
/// read, and whether the ask came from beyond loopback.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReadAsk {
    pub agent: AgentId,
    pub read: HubRead,
    pub beyond_loopback: bool,
}

/// Why the hub has no page of the machine's to pass on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadAskRefused {
    /// Asked from beyond loopback with sign-in off: nothing was sent.
    NeedsSignIn,
    /// The hub has no approved machine of that ID.
    MachineUnknown,
    /// The machine isn't connected: the log is on the machine, and nothing
    /// was sent.
    OnMachine,
    /// The machine runs a release that doesn't name this read in its
    /// `accepts`: nothing was sent.
    Unsupported,
    /// The machine turned its hub's commands off, which leaves every read
    /// out of its `accepts`, or refused the read so.
    NotSent,
    /// The hub already holds a read in flight to the machine and one
    /// waiting for its turn: nothing was sent.
    Busy,
    /// The machine didn't answer within [`READ_ANSWER_WITHIN`] of the ask,
    /// its turn included, or its connection ended first.
    NoAnswer,
    /// The machine refused the read with `code`: an operation it never
    /// ran, or a kind it doesn't answer.
    Refused(ErrorCode),
    /// The hub couldn't read its machines or make the read's ID.
    Unavailable,
}

impl ReadAskRefused {
    /// The code a person asking is answered with.
    pub const fn code(self) -> ErrorCode {
        match self {
            Self::NeedsSignIn => ErrorCode::PairingNeedsSignIn,
            Self::MachineUnknown => ErrorCode::MachineUnknown,
            Self::OnMachine => ErrorCode::RunLogOnMachine,
            Self::Unsupported => ErrorCode::RunLogUnsupported,
            Self::NotSent => ErrorCode::RunLogNotSent,
            Self::Busy => ErrorCode::ReadBusy,
            Self::NoAnswer => ErrorCode::RunLogNoAnswer,
            Self::Refused(code) => code,
            Self::Unavailable => ErrorCode::HubUnavailable,
        }
    }
}

/// A read the hub waits for a machine to answer: the machine, the
/// connection the read went out on, and where its answer goes.
pub(super) struct AwaitedRead {
    pub(super) agent: AgentId,
    pub(super) connection: u64,
    pub(super) answer: oneshot::Sender<Result<ReadPage, ErrorCode>>,
}

/// A machine's turn to be read, which one read holds at a time, and how
/// many asks of it the hub holds: the one in flight and those waiting.
#[derive(Default)]
struct Turn {
    held: Arc<futures::lock::Mutex<()>>,
    asks: usize,
}

/// The reads the hub sent and waits on, and each machine's turn to be
/// read: one read in flight to a machine at a time.
#[derive(Default)]
pub(super) struct Reads {
    pub(super) awaited: std::sync::Mutex<HashMap<ReadId, AwaitedRead>>,
    turns: std::sync::Mutex<HashMap<AgentId, Turn>>,
}

/// An ask of the machine `agent` the hub holds until it is dropped.
struct Asking<'a> {
    reads: &'a Reads,
    agent: AgentId,
}

impl Drop for Asking<'_> {
    fn drop(&mut self) {
        let mut turns = self
            .reads
            .turns
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(turn) = turns.get_mut(&self.agent) {
            turn.asks = turn.asks.saturating_sub(1);
            if turn.asks == 0 {
                turns.remove(&self.agent);
            }
        }
    }
}

impl Reads {
    /// The machine `agent`'s turn to be read, and the ask held until it
    /// ends; none when the hub already holds [`ASKS_HELD`] asks of it.
    fn ask(&self, agent: AgentId) -> Option<(Arc<futures::lock::Mutex<()>>, Asking<'_>)> {
        let mut turns = self.turns.lock().unwrap_or_else(PoisonError::into_inner);
        let turn = turns.entry(agent).or_default();
        if turn.asks >= ASKS_HELD {
            return None;
        }
        turn.asks = turn.asks.saturating_add(1);
        Some((Arc::clone(&turn.held), Asking { reads: self, agent }))
    }

    /// Lets go of the reads awaited of `agent` on its connection
    /// `connection`, or on any when none is given: their askers hear none.
    pub(super) fn forget(&self, agent: AgentId, connection: Option<u64>) {
        self.awaited
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .retain(|_, awaited| {
                awaited.agent != agent || connection.is_some_and(|on| on != awaited.connection)
            });
    }
}

impl HubPairing {
    /// Whether the command of `kind` holding `payload`, taken from a
    /// connection's queue, is still worth sending: any but a read, and a
    /// read someone still waits for. A read whose asker stopped waiting
    /// while it sat in the queue is passed over, so the machine isn't kept
    /// busy with it before the read after it; it takes no sequence number.
    pub fn still_asked(&self, kind: &WireName, payload: &[u8]) -> bool {
        match read_read(kind, payload) {
            Ok(Some(request)) => self
                .reads
                .awaited
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .contains_key(&request.id),
            Ok(None) | Err(_) => true,
        }
    }

    /// Reads what `ask` names from its machine, once the machine's read
    /// before it, if any, has its answer, and waits up to
    /// [`READ_ANSWER_WITHIN`] from the ask for this one's, its looks at
    /// the registry included. An ask from beyond loopback with sign-in
    /// off, of a machine unknown, offline or that doesn't name the read in
    /// its `accepts`, or of one the hub already holds two asks of, one in
    /// flight and one waiting, is refused without sending anything.
    pub async fn read_asked(&self, ask: ReadAsk) -> Result<ReadPage, ReadAskRefused> {
        let ReadAsk {
            agent,
            read,
            beyond_loopback,
        } = ask;
        if needs_sign_in(self.access.is_some(), beyond_loopback) {
            return Err(ReadAskRefused::NeedsSignIn);
        }
        let mut within = std::pin::pin!(self.clock.sleep(READ_ANSWER_WITHIN));
        self.approved_within(agent, &mut within).await?;
        let Some((turn, _asking)) = self.reads.ask(agent) else {
            return Err(ReadAskRefused::Busy);
        };
        let _turn = match select(turn.lock(), within.as_mut()).await {
            Either::Left((held, _)) => held,
            Either::Right(_) => return Err(ReadAskRefused::NoAnswer),
        };
        // Read once the turn is this read's: the machine may have gone, or
        // been removed, while the read before waited.
        let Some((connection, accepts, mut line)) = self.command_line(agent) else {
            self.approved_within(agent, &mut within).await?;
            return Err(ReadAskRefused::OnMachine);
        };
        match accepts {
            Some(accepts) if accepts.reads(read.kind()) => {}
            Some(accepts) if accepts.is_empty() => return Err(ReadAskRefused::NotSent),
            _ => return Err(ReadAskRefused::Unsupported),
        }
        let id = self.read_id()?;
        let (kind, payload) = read_payload(id, &read);
        let (answer, answered) = oneshot::channel();
        {
            let mut awaited = self
                .reads
                .awaited
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            // A sender of its own always has room for one message, so the
            // send fails only on a line already closed.
            line.try_send(OutgoingCommand { kind, payload })
                .map_err(|_| ReadAskRefused::OnMachine)?;
            awaited.insert(
                id,
                AwaitedRead {
                    agent,
                    connection,
                    answer,
                },
            );
        }
        // Waited on until this ask ends, however it ends: an asker that
        // stops waiting, as a page closed, leaves no read awaited.
        let _waiting = WaitingRead { pairing: self, id };
        match select(answered, within).await {
            Either::Left((Ok(Ok(page)), _)) => Ok(page),
            Either::Left((Ok(Err(ErrorCode::RunLogNotSent)), _)) => Err(ReadAskRefused::NotSent),
            Either::Left((Ok(Err(ErrorCode::RunLogNoAnswer)), _) | (Err(_), _))
            | Either::Right(_) => Err(ReadAskRefused::NoAnswer),
            Either::Left((Ok(Err(code)), _)) => Err(ReadAskRefused::Refused(code)),
        }
    }

    /// [`Self::approved_to_read`], before `within` ends: a registry that
    /// doesn't answer by then is as one that can't be read.
    async fn approved_within(
        &self,
        agent: AgentId,
        within: &mut (impl Future<Output = ()> + Unpin),
    ) -> Result<(), ReadAskRefused> {
        let approved = std::pin::pin!(self.approved_to_read(agent));
        match select(approved, within).await {
            Either::Left((approved, _)) => approved,
            Either::Right(((), _)) => {
                log::warn!("the hub's registry didn't say in time whether it may read a machine");
                Err(ReadAskRefused::Unavailable)
            }
        }
    }

    /// Whether the hub holds `agent` as an approved machine, to read from.
    async fn approved_to_read(&self, agent: AgentId) -> Result<(), ReadAskRefused> {
        match self.registry.agent(agent).await {
            Ok(Some(record)) if matches!(record.status, AgentStatus::Approved { .. }) => Ok(()),
            Ok(_) => Err(ReadAskRefused::MachineUnknown),
            Err(error) => {
                log::warn!("the hub couldn't read the machine it was asked to read: {error:?}");
                Err(ReadAskRefused::Unavailable)
            }
        }
    }

    /// The machine `agent`'s `ReadResult` holding `payload`: the answer
    /// goes to whoever waits for it, and is answered with nothing; its ID
    /// is then spent. One to a read no one waits for, as one answered too
    /// late or a second time, is passed over. An answer the hub can't read
    /// is said in the log, without what it holds, and heard as no answer:
    /// the connection stays.
    pub(super) fn take_read_result(&self, agent: AgentId, payload: &[u8]) -> Answered {
        let Ok((id, answer)) = read_read_result(payload) else {
            return Err(MessageRefused::Unexpected);
        };
        if answer == Err(ErrorCode::RunLogNoAnswer) {
            log::warn!("the hub couldn't read a machine's answer to its read of a run's log");
        }
        let awaited = {
            let mut awaited = self
                .reads
                .awaited
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if awaited.get(&id).is_some_and(|held| held.agent == agent) {
                awaited.remove(&id)
            } else {
                None
            }
        };
        if let Some(awaited) = awaited {
            // The asker may have stopped waiting: then no one hears it.
            let _ = awaited.answer.send(answer);
        }
        Ok(None)
    }

    /// A new read's ID, from the hub's `Random` port.
    fn read_id(&self) -> Result<ReadId, ReadAskRefused> {
        let token = self.random.token().map_err(|error| {
            log::warn!("the hub couldn't make its read's ID: {error:?}");
            ReadAskRefused::Unavailable
        })?;
        let random: [u8; ID_RANDOM_BYTES] = token
            .get(..ID_RANDOM_BYTES)
            .and_then(|bytes| bytes.try_into().ok())
            .ok_or(ReadAskRefused::Unavailable)?;
        Ok(ReadId::random(random))
    }
}

/// The hub waiting for the answer to the read `id`: dropped, it stops,
/// whether the answer came, the wait timed out or the asker went away.
struct WaitingRead<'a> {
    pairing: &'a HubPairing,
    id: ReadId,
}

impl Drop for WaitingRead<'_> {
    fn drop(&mut self) {
        self.pairing
            .reads
            .awaited
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&self.id);
    }
}

#[cfg(test)]
mod tests;
