//! The intake of a hub recovered onto an empty data folder from its
//! Recovery Kit (§7.1; §16, decision 185): while its recovery hold runs, a
//! machine that follows the recovery handover and that the registry doesn't
//! know waits for approval under its own machine ID and key, with no
//! pairing token. The hub keeps it as an intake entry, at most
//! [`INTAKE_LIMIT`] of them and at most [`INTAKE_PER_ADDRESS`] from one
//! address, and drops it [`PENDING_LIFE`] after it began waiting. The rules
//! live here; the registry's port keeps the entries and applies a decision
//! in the step that read them.

use std::collections::HashMap;
use std::fmt;
use std::str::FromStr;

use jiff::Timestamp;

use super::handshake::BindingKind;
use super::hostname::Hostname;
use super::keys::PublicKey;
use super::machine::{MachineCheck, MachineFingerprint};
use super::registry::{
    AgentRecord, AgentStatus, ApprovalRefused, HostnameKey, HostnameSkeleton, Lookalike,
    PENDING_LIFE, PairRefusal, Tombstone,
};
use super::signed::WireName;
use crate::AgentId;
use crate::access::Client;

mod approvals;

pub use approvals::{
    ApprovalSelection, ApprovalsRefused, DroppedBy, IntakeApprovals, IntakeApprovalsView,
    SelectionInvalid, decide_intake_approvals,
};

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
    /// Where a connection from `peer` counts: its own client when the hub
    /// sees its address, over its built-in TLS, and the proxy's one bucket
    /// when it sees none.
    pub fn of(peer: Option<std::net::IpAddr>) -> Self {
        peer.map_or(Self::Proxied, |address| Self::Client(Client::of(address)))
    }

    /// The address `text` names, as [`IntakeFrom`]'s `Display` writes it.
    pub fn parse(text: &str) -> Result<Self, InvalidIntakeFrom> {
        if text == "proxied" {
            return Ok(Self::Proxied);
        }
        match text.split_once(':').ok_or(InvalidIntakeFrom)? {
            ("v4", digits) => decimal(digits).map(|n| Self::Client(Client::V4(n))),
            ("v6", digits) => decimal(digits).map(|n| Self::Client(Client::V6Network(n))),
            _ => Err(InvalidIntakeFrom),
        }
    }
}

/// The number `digits` spells in canonical decimal: digits alone, with no
/// sign and no leading zero, so each number has one spelling.
fn decimal<N: FromStr>(digits: &str) -> Result<N, InvalidIntakeFrom> {
    let canonical =
        digits == "0" || (!digits.starts_with('0') && digits.bytes().all(|b| b.is_ascii_digit()));
    if !canonical {
        return Err(InvalidIntakeFrom);
    }
    digits.parse().map_err(|_| InvalidIntakeFrom)
}

impl fmt::Display for IntakeFrom {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Client(Client::V4(n)) => write!(f, "v4:{n}"),
            Self::Client(Client::V6Network(n)) => write!(f, "v6:{n}"),
            Self::Proxied => f.write_str("proxied"),
        }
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
        now.duration_since(self.entered_at) >= PENDING_LIFE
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
    /// An entry the hub can't read waits under the machine ID and key: the
    /// hub can't tell the machine from a copy by the fingerprint it holds,
    /// so it refuses as it refuses a second computer, until that entry
    /// lapses.
    Unreadable,
    /// The registry holds the machine ID: an approval, or a token pairing,
    /// landed since the machine's proof was read.
    Registered,
    /// A person removed a machine on this hub under the ID, or one that
    /// held the key under any ID, and the hub keeps its tombstone.
    /// `this_key` when the tombstone under the ID holds the presented key.
    Removed { this_key: bool },
}

impl IntakeRefusal {
    /// The code of the signed refusal the machine is told: decision 150's
    /// for a second computer, pairing's for a removed machine, as a proof
    /// under a removed ID or key is refused (decision 154), and
    /// `waiting-list-full` for a full list, which says the machine tries
    /// again, never that it pairs again. None for a machine registered
    /// since its proof: the hub closes unanswered, and the machine's next
    /// connection takes the registry's path.
    pub fn code(self) -> Option<WireName> {
        match self {
            Self::Full => Some(WireName::known("waiting-list-full")),
            Self::SecondComputer | Self::Unreadable => Some(MachineCheck::refusal()),
            Self::Removed { this_key: true } => Some(PairRefusal::AgentRemoved.code()),
            Self::Removed { this_key: false } => Some(PairRefusal::ProofRefused.code()),
            Self::Registered => None,
        }
    }
}

/// What the hub holds that bears on one intake, read in the step that
/// applies the decision. A second computer is told from the fingerprint
/// the waiting entry holds, so the view needs no machine check of its own.
#[derive(Clone, Copy, Debug)]
pub struct IntakeView<'a> {
    /// The entries waiting.
    pub entries: &'a [IntakeEntry],
    /// How many stored entries couldn't be read: each holds a place.
    pub unreadable: usize,
    /// Whether one of the entries that couldn't be read is under the
    /// request's agent ID and key.
    pub unreadable_own: bool,
    /// Whether the registry holds the request's agent ID.
    pub registered: bool,
    /// The tombstone kept under the request's agent ID.
    pub tombstone: Option<&'a Tombstone>,
    /// A tombstone kept with the request's key, under any agent ID.
    pub key_tombstone: Option<&'a Tombstone>,
}

/// The decision a waiting machine's `Hello` gets at `now` (decision 185),
/// its checks in [`decide_pairing`](super::registry::decide_pairing)'s
/// order: the registry, the tombstone under the ID, a tombstone of the key
/// under any ID, then an entry it can't read under the ID and key, a
/// second computer under a waiting ID and key (decision 150), and the
/// bounds last, so a machine already waiting keeps
/// its place in a full list. Lapsed entries hold no place.
pub fn decide_intake(
    view: &IntakeView<'_>,
    request: &IntakeRequest,
    now: Timestamp,
) -> Result<Intake, IntakeRefusal> {
    if view.registered {
        return Err(IntakeRefusal::Registered);
    }
    if let Some(tombstone) = view.tombstone {
        return Err(IntakeRefusal::Removed {
            this_key: tombstone.key == request.key,
        });
    }
    if view.key_tombstone.is_some() {
        return Err(IntakeRefusal::Removed { this_key: false });
    }
    // Its own row unread, the machine would take its place over with a
    // fingerprint never compared (decision 150), so it is refused, and
    // never told the list is full for its own row.
    if view.unreadable_own {
        return Err(IntakeRefusal::Unreadable);
    }
    let waiting = || view.entries.iter().filter(|entry| !entry.lapsed_at(now));
    if let Some(entry) =
        waiting().find(|entry| entry.agent_id == request.agent_id && entry.key == request.key)
    {
        if !MachineCheck::of(entry.machine.as_ref(), request.machine.as_ref()).takes() {
            return Err(IntakeRefusal::SecondComputer);
        }
        // The first fingerprint heard under the ID and key is the one the
        // entry holds from then on, as the registry claims one (decision
        // 150).
        return Ok(Intake::Again(IntakeEntry {
            counter: entry.counter.max(request.counter),
            last_seen: now,
            machine: entry.machine.or(request.machine),
            ..entry.clone()
        }));
    }
    if waiting().count().saturating_add(view.unreadable) >= INTAKE_LIMIT
        || waiting().filter(|entry| entry.from == request.from).count() >= INTAKE_PER_ADDRESS
    {
        return Err(IntakeRefusal::Full);
    }
    Ok(Intake::Entered(IntakeEntry {
        agent_id: request.agent_id,
        key: request.key,
        hostname: request.hostname.clone(),
        kind: request.kind,
        from: request.from,
        counter: request.counter,
        entered_at: now,
        last_seen: now,
        machine: request.machine,
    }))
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
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct IntakeFlags {
    /// Another waiting machine, or a registered one, has its hostname's
    /// [`HostnameKey`].
    pub shares_name: bool,
    /// Another waiting machine has its machine ID.
    pub shares_id: bool,
    /// The machine, registered or waiting, whose hostname looks like this
    /// one's, if one does.
    pub looks_like: Option<Lookalike>,
}

/// The flags of each of `entries`, in order, beside the other entries and
/// `registered`, the agents the registry holds. An entry looks like the
/// first machine, of `registered` in the order given and then of the other
/// entries, whose hostname has its [`HostnameSkeleton`] but not its
/// [`HostnameKey`]: one under its own key already shares its name, as the
/// entry itself does (decision 120, "Hostnames"; decision 185).
pub fn intake_flags(entries: &[IntakeEntry], registered: &[AgentRecord]) -> Vec<IntakeFlags> {
    let names: Vec<HostnameKey> = entries.iter().map(IntakeEntry::hostname_key).collect();
    let mut by_name: HashMap<&HostnameKey, usize> = HashMap::new();
    for name in &names {
        let count = by_name.entry(name).or_default();
        *count = count.saturating_add(1);
    }
    let held: Vec<HostnameKey> = registered
        .iter()
        .map(|record| HostnameKey::of(&record.hostname))
        .collect();
    let mut by_id: HashMap<AgentId, usize> = HashMap::new();
    for entry in entries {
        let count = by_id.entry(entry.agent_id).or_default();
        *count = count.saturating_add(1);
    }
    // Each machine an entry may look like, registered first: its ID,
    // hostname, when last seen, name key and skeleton.
    let machines: Vec<(
        AgentId,
        &Hostname,
        Timestamp,
        &HostnameKey,
        HostnameSkeleton,
    )> = registered
        .iter()
        .zip(&held)
        .map(|(record, name)| (record.agent_id, &record.hostname, record.last_seen, name))
        .chain(
            entries
                .iter()
                .zip(&names)
                .map(|(entry, name)| (entry.agent_id, &entry.hostname, entry.last_seen, name)),
        )
        .map(|(agent_id, hostname, last_seen, name)| {
            (
                agent_id,
                hostname,
                last_seen,
                name,
                HostnameSkeleton::of(hostname),
            )
        })
        .collect();
    let waiting = machines.get(registered.len()..).unwrap_or_default();
    entries
        .iter()
        .zip(waiting)
        .map(|(entry, (_, _, _, name, own))| IntakeFlags {
            shares_name: by_name.get(name).is_some_and(|count| *count > 1) || held.contains(name),
            shares_id: by_id.get(&entry.agent_id).is_some_and(|count| *count > 1),
            looks_like: machines
                .iter()
                .find(|(_, _, _, theirs, skeleton)| theirs != name && skeleton == own)
                .map(|(agent_id, hostname, last_seen, _, _)| Lookalike {
                    agent_id: *agent_id,
                    hostname: (*hostname).clone(),
                    last_seen: *last_seen,
                }),
        })
        .collect()
}

/// What the hub holds that bears on a person's approval of one waiting
/// machine, read in the step that applies the decision.
#[derive(Clone, Copy, Debug)]
pub struct IntakeApprovalView<'a> {
    /// The entries waiting.
    pub entries: &'a [IntakeEntry],
    /// The agents the registry holds, pending or approved: at least any
    /// under the approved machine's agent ID or with its hostname's
    /// [`HostnameKey`].
    pub agents: &'a [AgentRecord],
    /// The tombstone kept under the approved machine's agent ID.
    pub tombstone: Option<&'a Tombstone>,
    /// A tombstone kept with the approved machine's key, under any agent
    /// ID.
    pub key_tombstone: Option<&'a Tombstone>,
}

/// A waiting machine a person approved: the agent it becomes, the binding
/// kind of the connection it entered on, the one it may connect with from
/// then on, since it spent no token (decision 185), and the computer the
/// entry held, which the registry takes under the machine ID in the same
/// step, so a copy of its data folder on another computer stays the
/// second computer it was while it waited (decision 150).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IntakeApproved {
    pub record: AgentRecord,
    pub kind: BindingKind,
    pub machine: Option<MachineFingerprint>,
}

/// What a person's approval of a waiting machine does: the approval, or
/// why it approves nothing, and the entries it drops, which the hub logs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IntakeApproval {
    pub approved: Result<IntakeApproved, ApprovalRefused>,
    /// The entries the decision drops: on an approval, every other entry
    /// under its machine ID or its hostname; on a refusal because the
    /// machine ID is registered or a person removed the ID or the key on
    /// this hub, the entry itself; none otherwise.
    pub dropped: Vec<IntakeEntry>,
}

/// The decision a person's approval of the machine waiting under
/// `agent_id` and `key`, the key they compared, gets at `now` (decision
/// 185): it becomes an approved agent at `now`, keeping its hostname,
/// counter and when the hub last heard from it, and every other entry
/// under its machine ID or its hostname is dropped, so at most one is
/// approved under each. Refused `Unknown` when no entry that hasn't
/// lapsed waits under that ID and key, or when the registry holds the ID
/// or a person removed the ID or the key on this hub, which drops the
/// entry; refused `HostnameTaken` when a registered agent holds its
/// hostname, the entry waiting on.
pub fn decide_intake_approval(
    view: &IntakeApprovalView<'_>,
    agent_id: AgentId,
    key: &PublicKey,
    now: Timestamp,
) -> IntakeApproval {
    let refused = |refusal, dropped| IntakeApproval {
        approved: Err(refusal),
        dropped,
    };
    let barred = view.agents.iter().any(|agent| agent.agent_id == agent_id)
        || view.tombstone.is_some()
        || view.key_tombstone.is_some();
    let entry = match standing(view.entries, agent_id, key, barred, now) {
        Standing::Missing => return refused(ApprovalRefused::Unknown, Vec::new()),
        Standing::Unapprovable(entry) => {
            return refused(ApprovalRefused::Unknown, vec![entry.clone()]);
        }
        Standing::Waiting(entry) => entry,
    };
    let name = entry.hostname_key();
    if let Some(holder) = view
        .agents
        .iter()
        .find(|agent| HostnameKey::of(&agent.hostname) == name)
    {
        return refused(
            ApprovalRefused::HostnameTaken {
                holder: holder.hostname.clone(),
                last_seen: holder.last_seen,
            },
            Vec::new(),
        );
    }
    let dropped = view
        .entries
        .iter()
        .filter(|other| !other.lapsed_at(now))
        .filter(|other| other.agent_id != agent_id || other.key != *key)
        .filter(|other| other.agent_id == agent_id || other.hostname_key() == name)
        .cloned()
        .collect();
    IntakeApproval {
        approved: Ok(approved(entry, now)),
        dropped,
    }
}

/// How a machine a person chose to approve stands among the entries.
enum Standing<'a> {
    /// No entry that hasn't lapsed waits under its machine ID and key.
    Missing,
    /// Its entry waits, but can never be approved: the registry holds its
    /// machine ID, or a person removed its ID or its key on this hub.
    Unapprovable(&'a IntakeEntry),
    /// Its entry waits, and may be approved.
    Waiting(&'a IntakeEntry),
}

/// How the machine under `agent_id` and `key` stands at `now` among
/// `entries`, `barred` when the registry holds its ID or a tombstone its ID
/// or key: the registry and the tombstones weigh only an entry found, as
/// `decide_pairing` reads them, and an entry under an ID or key barred can
/// never be approved.
fn standing<'a>(
    entries: &'a [IntakeEntry],
    agent_id: AgentId,
    key: &PublicKey,
    barred: bool,
    now: Timestamp,
) -> Standing<'a> {
    match entries
        .iter()
        .find(|entry| entry.agent_id == agent_id && entry.key == *key && !entry.lapsed_at(now))
    {
        None => Standing::Missing,
        Some(entry) if barred => Standing::Unapprovable(entry),
        Some(entry) => Standing::Waiting(entry),
    }
}

/// The agent the waiting `entry` becomes once approved at `now`, keeping
/// its hostname, counter and when the hub last heard from it, with the
/// binding kind and the computer it waited with.
fn approved(entry: &IntakeEntry, now: Timestamp) -> IntakeApproved {
    IntakeApproved {
        record: AgentRecord {
            agent_id: entry.agent_id,
            key: entry.key,
            hostname: entry.hostname.clone(),
            status: AgentStatus::Approved { at: now },
            counter: entry.counter,
            last_seen: entry.last_seen,
            zone: None,
            version: None,
        },
        kind: entry.kind,
        machine: entry.machine,
    }
}

#[cfg(test)]
mod tests;
