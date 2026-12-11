//! The intake of a hub recovered onto an empty data folder from its
//! Recovery Kit (§7.1; §16, decision 185): while its recovery hold runs, a
//! machine that follows the recovery handover and that the registry doesn't
//! know waits for approval under its own machine ID and key, with no
//! pairing token. The hub keeps it as an intake entry, at most
//! [`INTAKE_LIMIT`] of them and at most [`INTAKE_PER_ADDRESS`] from one
//! address, and drops it [`PENDING_LIFE`] after it began waiting. The rules
//! live here; the registry's port keeps the entries and applies a decision
//! in the step that read them.

use std::fmt;

use jiff::Timestamp;

use super::handshake::BindingKind;
use super::hostname::Hostname;
use super::keys::PublicKey;
use super::machine::MachineFingerprint;
use super::registry::{AgentRecord, HostnameKey, PENDING_LIFE, Tombstone};
use crate::AgentId;
use crate::access::Client;

/// The most machines that may wait after a recovery at once, apart from
/// the [`PENDING_LIMIT`](super::registry::PENDING_LIMIT) that pairing with
/// tokens may hold.
pub const INTAKE_LIMIT: usize = 20;

/// The most machines from one address that may wait after a recovery at
/// once; every machine behind a proxy shares one address.
pub const INTAKE_PER_ADDRESS: usize = 4;

/// Where a waiting machine connected from, as the intake counts it: one
/// client, as sign-in waits count one, over the hub's built-in TLS, or
/// any machine behind a proxy, which all share the proxy's address. Its
/// text, which the hub's database keeps, is `v4:<n>`, `v6:<n>` or
/// `proxied`, one text for each bucket.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum IntakeFrom {
    Client(Client),
    Proxied,
}

/// Text that names no address an intake counts by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvalidIntakeFrom;

impl IntakeFrom {
    /// The address `text` names, as [`IntakeFrom`]'s `Display` writes it.
    pub fn parse(text: &str) -> Result<Self, InvalidIntakeFrom> {
        let _ = text;
        todo!()
    }
}

impl fmt::Display for IntakeFrom {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let _ = f;
        todo!()
    }
}

/// A machine waiting for approval after a recovery: the `Agent` it may
/// become, as the hub holds it until a person approves or rejects it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IntakeEntry {
    pub agent_id: AgentId,
    /// The key the machine's proof held under, which it sent in its `Proof`.
    pub key: PublicKey,
    /// The hostname its first `Hello` named, which the hub keeps while it
    /// waits.
    pub hostname: Hostname,
    /// The binding kind of the connection it entered on: the kind it may
    /// use once approved.
    pub kind: BindingKind,
    pub from: IntakeFrom,
    /// The highest connection counter the hub has taken from it.
    pub counter: u64,
    /// When it began waiting, which its lapse counts from.
    pub entered_at: Timestamp,
    /// When the hub last heard from it.
    pub last_seen: Timestamp,
    /// The machine fingerprint its `Hello` carried, when it carried one.
    pub machine: Option<MachineFingerprint>,
}

impl IntakeEntry {
    pub fn hostname_key(&self) -> HostnameKey {
        HostnameKey::of(&self.hostname)
    }

    /// Whether the entry waited [`PENDING_LIFE`] or longer at `now`: a
    /// lapsed entry is dropped.
    pub fn lapsed_at(&self, now: Timestamp) -> bool {
        let _ = (now, PENDING_LIFE);
        todo!()
    }
}

/// What a waiting machine's `Hello` asks of the intake, once its proof
/// held under `key`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IntakeRequest {
    pub agent_id: AgentId,
    pub key: PublicKey,
    pub hostname: Hostname,
    /// The binding kind the machine named in `Connect`.
    pub kind: BindingKind,
    pub from: IntakeFrom,
    pub counter: u64,
    pub machine: Option<MachineFingerprint>,
}

/// What the intake does with a waiting machine's `Hello`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Intake {
    /// A new entry, waiting from now.
    Entered(IntakeEntry),
    /// The same machine again: its entry as it now is, with its hostname
    /// and the time it began waiting kept.
    Again(IntakeEntry),
}

impl Intake {
    pub const fn entry(&self) -> &IntakeEntry {
        match self {
            Self::Entered(entry) | Self::Again(entry) => entry,
        }
    }
}

/// Why the intake takes no entry for a machine's `Hello`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IntakeRefusal {
    /// [`INTAKE_LIMIT`] machines wait, or [`INTAKE_PER_ADDRESS`] from the
    /// machine's address: it tries again on its backoff.
    Full,
    /// Another computer than the one waiting under the machine ID and key,
    /// as a copied data folder makes (decision 150).
    SecondComputer,
    /// The registry holds the machine ID: an approval, or a token pairing,
    /// landed since the machine's proof was read.
    Registered,
    /// A person removed a machine on this hub under the ID, or one that
    /// held the key under any ID, and the hub keeps its tombstone.
    /// `this_key` when the tombstone under the ID holds the presented key.
    Removed { this_key: bool },
}

/// What the hub holds that bears on one intake, read in the step that
/// applies the decision.
#[derive(Clone, Copy, Debug)]
pub struct IntakeView<'a> {
    /// The entries waiting.
    pub entries: &'a [IntakeEntry],
    /// How many stored entries couldn't be read: each holds a place.
    pub unreadable: usize,
    /// Whether the registry holds the request's agent ID.
    pub registered: bool,
    /// The tombstone kept under the request's agent ID.
    pub tombstone: Option<&'a Tombstone>,
    /// A tombstone kept with the request's key, under any agent ID.
    pub key_tombstone: Option<&'a Tombstone>,
}

/// The decision a waiting machine's `Hello` gets at `now` (decision 185).
pub fn decide_intake(
    view: &IntakeView<'_>,
    request: &IntakeRequest,
    now: Timestamp,
) -> Result<Intake, IntakeRefusal> {
    let _ = (view, request, now);
    todo!()
}

/// The entries the intake holds, as read: those it could read, oldest
/// first, and how many it couldn't, which it skipped.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct IntakeRead {
    pub entries: Vec<IntakeEntry>,
    pub unreadable: usize,
}

/// What the hub flags on a waiting machine's row, for the person to compare
/// its key fingerprint with the machine's own before approving it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct IntakeFlags {
    /// Another waiting machine, or a registered one, has its hostname's
    /// [`HostnameKey`].
    pub shares_name: bool,
    /// Another waiting machine has its machine ID.
    pub shares_id: bool,
}

/// The flags of each of `entries`, in order, beside the other entries and
/// `registered`, the agents the registry holds.
pub fn intake_flags(entries: &[IntakeEntry], registered: &[AgentRecord]) -> Vec<IntakeFlags> {
    let _ = (entries, registered);
    todo!()
}

#[cfg(test)]
mod tests;
