//! The hub's reads of its machines (§16, decision 204, points 4 to 7): a
//! person on the hub opens a run's log on a machine's page, and the hub
//! sends a `Read` of it on the machine's live connection, when the machine
//! named that kind of read in its `accepts`. The hub has one read in
//! flight to a machine at a time, a second waiting for the first's answer;
//! it waits at most [`READ_ANSWER_WITHIN`] for the answer, matched by the
//! read's ID, used once. It passes the page on to the person who asked and
//! never keeps, logs or announces its lines (I4): they live on the machine.

use std::collections::HashMap;
use std::sync::{Arc, PoisonError};

use api::ErrorCode;
use domain::AgentId;
use domain::fleet::{AgentStatus, HubRead, READ_ANSWER_WITHIN, ReadId, needs_sign_in};
use futures::channel::oneshot;
use futures::future::{Either, select};

use super::presence::OutgoingCommand;
use super::{Answered, HubPairing, MessageRefused};
use crate::pairing::wire::{ReadPage, read_payload, read_read_result};

/// How many random bytes a read's ID holds.
const ID_RANDOM_BYTES: usize = 16;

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
    /// One read of the machine is in flight and another waits: this one
    /// was refused at once.
    Busy,
    /// The machine didn't answer within [`READ_ANSWER_WITHIN`], or its
    /// connection ended first.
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
        todo!()
    }
}

/// A read the hub waits for a machine to answer: the machine, the
/// connection the read went out on, and where its answer goes.
pub(super) struct AwaitedRead {
    pub(super) agent: AgentId,
    pub(super) connection: u64,
    pub(super) answer: oneshot::Sender<Result<ReadPage, ErrorCode>>,
}

/// The reads the hub sent and waits on, and each machine's turn to be
/// read: one read in flight to a machine at a time.
#[derive(Default)]
pub(super) struct Reads {
    pub(super) awaited: std::sync::Mutex<HashMap<ReadId, AwaitedRead>>,
    turns: std::sync::Mutex<HashMap<AgentId, Arc<futures::lock::Mutex<()>>>>,
}

impl Reads {
    /// The machine `agent`'s turn to be read, which one read holds at a
    /// time.
    fn turn(&self, agent: AgentId) -> Arc<futures::lock::Mutex<()>> {
        Arc::clone(
            self.turns
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .entry(agent)
                .or_default(),
        )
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

    /// Forgets the machine `agent` altogether, as one a person removed.
    pub(super) fn removed(&self, agent: AgentId) {
        self.forget(agent, None);
        self.turns
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&agent);
    }
}

impl HubPairing {
    /// Whether the command of `kind` holding `payload`, taken from a
    /// connection's queue, is still worth sending: any but a read, and a
    /// read someone still waits for.
    pub fn still_asked(&self, _kind: &domain::fleet::WireName, _payload: &[u8]) -> bool {
        todo!()
    }

    /// Reads what `ask` names from its machine, once the machine's read
    /// before it, if any, has its answer, and waits up to
    /// [`READ_ANSWER_WITHIN`] for this one's. An ask from beyond loopback
    /// with sign-in off, or of a machine unknown, offline or that doesn't
    /// name the read in its `accepts`, is refused without sending anything.
    pub async fn read_asked(&self, ask: ReadAsk) -> Result<ReadPage, ReadAskRefused> {
        todo!()
    }

    /// The machine `agent`'s `ReadResult` holding `payload`: the answer
    /// goes to whoever waits for it, and is answered with nothing; its ID
    /// is then spent. One to a read no one waits for, as one answered too
    /// late or a second time, is passed over.
    pub(super) fn take_read_result(&self, agent: AgentId, payload: &[u8]) -> Answered {
        todo!()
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
