//! A person's approval of several machines waiting after a recovery in one
//! list, with one step-up (§16, decision 185, item 4): every machine chosen
//! is approved, or none is. The rules live here; the registry's port reads
//! what they weigh and applies the decision in one step.

use jiff::Timestamp;

use super::{INTAKE_LIMIT, IntakeApproved, IntakeEntry, Standing, standing};
use crate::AgentId;
use crate::fleet::hostname::Hostname;
use crate::fleet::keys::PublicKey;
use crate::fleet::registry::{AgentRecord, HostnameKey};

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
        if chosen.is_empty() {
            return Err(SelectionInvalid::Empty);
        }
        if chosen.len() > INTAKE_LIMIT {
            return Err(SelectionInvalid::TooMany);
        }
        for (index, (agent_id, key)) in chosen.iter().enumerate() {
            if let Some((_, earlier_key)) = chosen
                .iter()
                .take(index)
                .find(|(earlier_id, _)| earlier_id == agent_id)
            {
                return Err(if earlier_key == key {
                    SelectionInvalid::Repeated
                } else {
                    SelectionInvalid::SameMachineId
                });
            }
        }
        Ok(Self(chosen))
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
/// `now` (decision 185, item 4), each machine weighed as
/// [`decide_intake_approval`](super::decide_intake_approval) weighs one.
/// The list is checked in this order, and refused for the first chosen
/// machine that fails a check:
///
/// 1. every machine chosen waits, under a machine ID the registry doesn't
///    hold and an ID and key no tombstone holds, else `NotWaiting`, the
///    chosen entries that can never be approved gathered to be dropped;
/// 2. no two share a hostname key, else `Shared` (the selection holds each
///    machine ID once);
/// 3. no registered agent holds a chosen hostname, else `HostnameTaken`.
///
/// An approved list approves every machine at `now` and drops every other
/// entry under one's machine ID or hostname key, each by the first chosen
/// machine it falls under.
pub fn decide_intake_approvals(
    view: &IntakeApprovalsView<'_>,
    chosen: &ApprovalSelection,
    now: Timestamp,
) -> IntakeApprovals {
    let mut found = Vec::new();
    let mut first_missing = None;
    let mut unapprovable = Vec::new();
    for &(agent_id, key) in chosen.iter() {
        let barred = view.agents.iter().any(|agent| agent.agent_id == agent_id)
            || view.tombstoned_ids.contains(&agent_id)
            || view.tombstoned_keys.contains(&key);
        match standing(view.entries, agent_id, &key, barred, now) {
            Standing::Waiting(entry) => found.push((entry, entry.hostname_key())),
            Standing::Missing => {
                first_missing.get_or_insert(agent_id);
            }
            Standing::Unapprovable(entry) => {
                first_missing.get_or_insert(agent_id);
                unapprovable.push(entry.clone());
            }
        }
    }
    if let Some(agent_id) = first_missing {
        return IntakeApprovals::Refused {
            refusal: ApprovalsRefused::NotWaiting { agent_id },
            unapprovable,
        };
    }
    let refused = |refusal| IntakeApprovals::Refused {
        refusal,
        unapprovable: Vec::new(),
    };
    for (index, (entry, name)) in found.iter().enumerate() {
        if found
            .iter()
            .take(index)
            .any(|(_, earlier_name)| earlier_name == name)
        {
            return refused(ApprovalsRefused::Shared {
                hostname: entry.hostname.clone(),
            });
        }
    }
    for (entry, name) in &found {
        if let Some(holder) = view
            .agents
            .iter()
            .find(|agent| HostnameKey::of(&agent.hostname) == *name)
        {
            return refused(ApprovalsRefused::HostnameTaken {
                agent_id: entry.agent_id,
                hostname: entry.hostname.clone(),
                holder: holder.hostname.clone(),
                last_seen: holder.last_seen,
            });
        }
    }
    let dropped = view
        .entries
        .iter()
        .filter(|other| !other.lapsed_at(now))
        .filter(|other| {
            !found
                .iter()
                .any(|(entry, _)| entry.agent_id == other.agent_id && entry.key == other.key)
        })
        .filter_map(|other| {
            let name = other.hostname_key();
            found
                .iter()
                .find(|(entry, chosen_name)| {
                    entry.agent_id == other.agent_id || *chosen_name == name
                })
                .map(|(entry, _)| DroppedBy {
                    entry: other.clone(),
                    by: entry.agent_id,
                })
        })
        .collect();
    IntakeApprovals::Applied {
        approved: found
            .iter()
            .map(|(entry, _)| super::approved(entry, now))
            .collect(),
        dropped,
    }
}

#[cfg(test)]
mod tests;
