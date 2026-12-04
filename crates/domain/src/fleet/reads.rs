//! What a hub reads from a machine (technical design §7.2; §16, decision
//! 204, points 4 to 8): a page of a run's log, for now. A read changes
//! nothing on the machine (I9). The hub sends a `Read` of a kind the
//! machine named in its `Hello`'s `accepts`, and the machine answers it
//! with a `ReadResult` that fits one frame. The hub has one read in flight
//! to a machine at a time, waits [`READ_ANSWER_WITHIN`] for its answer and
//! matches it by its [`ReadId`], used once.

use super::WireName;
use crate::{OperationId, SignedDuration, Uuid};

/// How long a hub waits for a machine's answer to a read, as long as for
/// any answer on the link (decision 204, "Bounds on a read").
pub const READ_ANSWER_WITHIN: SignedDuration = SignedDuration::from_secs(15);

/// The kind of the hub's read.
pub fn read_kind() -> WireName {
    WireName::known("Read")
}

/// The kind of the machine's answer to a read.
pub fn read_result_kind() -> WireName {
    WireName::known("ReadResult")
}

/// A kind of read a hub may send.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ReadKind {
    /// A page of an operation's own log.
    OpLog,
}

impl ReadKind {
    /// Every kind of read this build answers.
    pub const ALL: [Self; 1] = [Self::OpLog];

    /// Its name in a `Read`'s `kind`.
    pub const fn wire_name(self) -> &'static str {
        todo!()
    }

    /// Its name in a `Hello`'s `accepts`.
    pub const fn accepts_name(self) -> &'static str {
        todo!()
    }

    /// The kind a `Read`'s `kind` names; none for one this build doesn't
    /// know.
    pub fn from_wire_name(name: &str) -> Option<Self> {
        todo!()
    }

    /// The kind a name in `accepts` stands for; none for one that isn't a
    /// read's this build knows.
    pub fn from_accepts_name(name: &str) -> Option<Self> {
        todo!()
    }
}

/// The ID a hub gives a read: a random UUID, used once.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ReadId(Uuid);

impl ReadId {
    pub const fn from_uuid(uuid: Uuid) -> Self {
        Self(uuid)
    }

    /// The random UUID of `random`, bytes from the hub's `Random` port.
    pub fn random(random: [u8; 16]) -> Self {
        todo!()
    }

    pub const fn as_uuid(&self) -> Uuid {
        self.0
    }
}

/// What a hub reads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HubRead {
    /// The page of the operation `op`'s log below the line numbered
    /// `before`, when given: the newest page otherwise.
    OpLog {
        op: OperationId,
        before: Option<u64>,
    },
}

impl HubRead {
    pub const fn kind(&self) -> ReadKind {
        todo!()
    }
}

/// One read as the machine takes it: its ID, and what it reads, or none
/// when its kind is one this build doesn't know, which the machine refuses.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReadRequest {
    pub id: ReadId,
    pub read: Option<HubRead>,
}

#[cfg(test)]
mod tests;
