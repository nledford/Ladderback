//! A person's approval of several machines waiting after a recovery in one
//! list, with one step-up (§16, decision 185, item 4): every machine chosen
//! is approved, or none is. The rules live here; the registry's port reads
//! what they weigh and applies the decision in one step.

use jiff::Timestamp;

use super::{INTAKE_LIMIT, IntakeApproved, IntakeEntry};
use crate::AgentId;
use crate::fleet::hostname::Hostname;
use crate::fleet::keys::PublicKey;
use crate::fleet::registry::AgentRecord;

/// The machines a person chose to approve in one list: from one to
/// [`INTAKE_LIMIT`] pairs of machine ID and key, the key the person
/// compared, each machine ID once, in the order chosen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ApprovalSelection(Vec<(AgentId, PublicKey)>);

/// Why a list of machines is no selection a person can approve.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelectionInvalid {
    /// No machine was chosen.
    Empty,
    /// More machines were chosen than [`INTAKE_LIMIT`], the most that can
    /// wait at once.
    TooMany,
    /// One machine ID and key was chosen twice.
    Repeated,
    /// One machine ID was chosen under two keys: at most one machine is
    /// ever approved under a machine ID, and a refusal names a machine by
    /// its ID.
    SameMachineId,
}

impl ApprovalSelection {
    /// The selection of `chosen`, in its order; refused when it holds no
    /// machine, more than [`INTAKE_LIMIT`], one pair twice, or one machine
    /// ID under two keys.
    pub fn new(chosen: Vec<(AgentId, PublicKey)>) -> Result<Self, SelectionInvalid> {
        todo!("{chosen:?}")
    }

    /// The machines chosen, in the order chosen.
    pub fn iter(&self) -> impl Iterator<Item = &(AgentId, PublicKey)> {
        self.0.iter()
    }
}

/// What the hub holds that bears on a person's approval of a list of
/// waiting machines, read in the step that applies the decision.
#[derive(Clone, Copy, Debug)]
pub struct IntakeApprovalsView<'a> {
    /// The entries waiting.
    pub entries: &'a [IntakeEntry],
    /// The agents the registry holds, pending or approved: at least any
    /// under a chosen machine ID or with a chosen entry's
    /// [`HostnameKey`].
    pub agents: &'a [AgentRecord],
    /// The agent IDs a tombstone is kept under: at least the chosen ones
    /// that have one.
    pub tombstoned_ids: &'a [AgentId],
    /// The keys a tombstone holds, under any agent ID: at least the chosen
    /// ones that have one.
    pub tombstoned_keys: &'a [PublicKey],
}

/// Why a list approves nothing: the first chosen machine that blocks it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ApprovalsRefused {
    /// No entry that hasn't lapsed waits under the machine ID and key, or
    /// the registry holds the ID, or a person removed the ID or the key on
    /// this hub.
    NotWaiting { agent_id: AgentId },
    /// Two machines chosen share a hostname, by its
    /// [`HostnameKey`]: the later one's
    /// hostname.
    Shared { hostname: Hostname },
    /// A registered agent, `holder`, holds the hostname of the machine
    /// chosen under `agent_id`.
    HostnameTaken {
        agent_id: AgentId,
        hostname: Hostname,
        holder: Hostname,
        last_seen: Timestamp,
    },
}

/// An entry an approval in a list drops, and the chosen machine whose
/// machine ID or hostname dropped it: the first, in the order chosen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DroppedBy {
    pub entry: IntakeEntry,
    pub by: AgentId,
}

/// What a person's approval of a list of waiting machines does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IntakeApprovals {
    /// Every machine chosen is approved, in the order chosen, and every
    /// other entry under one's machine ID or hostname is dropped, once.
    Applied {
        approved: Vec<IntakeApproved>,
        dropped: Vec<DroppedBy>,
    },
    /// Nothing is approved, and nothing is dropped but the chosen entries
    /// that can never be approved: their machine ID is registered, or a
    /// person removed their ID or their key on this hub.
    Refused {
        refusal: ApprovalsRefused,
        unapprovable: Vec<IntakeEntry>,
    },
}

/// The decision a person's approval of the machines `chosen` gets at
/// `now` (decision 185, item 4).
pub fn decide_intake_approvals(
    view: &IntakeApprovalsView<'_>,
    chosen: &ApprovalSelection,
    now: Timestamp,
) -> IntakeApprovals {
    todo!("{view:?} {chosen:?} {now}")
}

#[cfg(test)]
mod tests;
