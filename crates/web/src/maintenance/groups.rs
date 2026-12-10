//! Which group of a repository's history can be adopted, and what the area
//! of the history shows (technical design §4.4).

use api::{
    AdoptionFromDto, MaintenanceRequestDto, OrphanedGroupDto, SnapshotGroupsDto, UnmanagedGroupDto,
};

use super::request::adoption;

/// How an orphaned group names the plan and agent that owned it: by both
/// tags, by one, or by neither. The daemon leaves out a tag the group's
/// snapshots carry none of, or two of that disagree, so neither is a group
/// whose owner tags of each kind are absent or disagree.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Owner<'a> {
    Both { agent: &'a str, plan: &'a str },
    Plan(&'a str),
    Agent(&'a str),
    Neither,
}

impl<'a> Owner<'a> {
    pub(crate) fn of(group: &'a OrphanedGroupDto) -> Owner<'a> {
        match (group.machine.as_deref(), group.plan.as_deref()) {
            (Some(agent), Some(plan)) => Owner::Both { agent, plan },
            (None, Some(plan)) => Owner::Plan(plan),
            (Some(agent), None) => Owner::Agent(agent),
            (None, None) => Owner::Neither,
        }
    }
}

/// The request that adopts the orphaned `group` into the plan `into`. The
/// daemon finds the group by both its tags, so a group that lacks one cannot
/// be named, and has none.
pub(crate) fn adopt_orphaned(
    group: &OrphanedGroupDto,
    into: &str,
) -> Option<MaintenanceRequestDto> {
    match Owner::of(group) {
        Owner::Both { agent, plan } => Some(adoption(
            into,
            AdoptionFromDto::Orphaned {
                machine: agent.to_owned(),
                plan: plan.to_owned(),
            },
        )),
        Owner::Plan(_) | Owner::Agent(_) | Owner::Neither => None,
    }
}

/// Why a group of history is offered no adoption.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Stuck {
    /// The group lacks the tag of an agent or of a plan, which an adoption
    /// names.
    Untagged,
    /// No plan of this agent could take the group.
    NoPlan,
}

/// Why the orphaned `group` is offered no adoption; nothing when it is
/// offered one. A missing tag comes first: no plan could make up for it.
pub(crate) fn orphaned_stuck(group: &OrphanedGroupDto) -> Option<Stuck> {
    if !matches!(Owner::of(group), Owner::Both { .. }) {
        Some(Stuck::Untagged)
    } else if group.adopt_into.is_empty() {
        Some(Stuck::NoPlan)
    } else {
        None
    }
}

/// Whether no plan of this agent could take the unmanaged `group`. It carries
/// no tag for an adoption to lack, so a plan is all that could be missing.
pub(crate) fn unmanaged_stuck(group: &UnmanagedGroupDto) -> bool {
    group.adopt_into.is_empty()
}

/// Adoption is offered only while this agent maintains the repository.
/// Keep the original indices for the controls' stable IDs.
pub(crate) fn adoption_targets(
    maintained: bool,
    targets: &[String],
) -> impl Iterator<Item = (usize, &String)> {
    targets.iter().enumerate().filter(move |_| maintained)
}

/// What the area of the repository's history shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Shown {
    /// The history is being read, and none has been read yet.
    Loading,
    /// None was read and none is being read: a refusal or the page's heading
    /// says why.
    Nothing,
    /// The repository has no plan of this agent and holds no snapshots.
    Empty,
    /// The groups of the history.
    Lists,
}

/// What shows of the `groups` read so far, while the history is being read
/// again or not (`reading`): the groups already read stay until the new ones
/// come.
pub(crate) fn shown(groups: Option<&SnapshotGroupsDto>, reading: bool) -> Shown {
    match groups {
        Some(groups)
            if groups.plans.is_empty()
                && groups.orphaned.is_empty()
                && groups.unmanaged.is_empty() =>
        {
            Shown::Empty
        }
        Some(_) => Shown::Lists,
        None if reading => Shown::Loading,
        None => Shown::Nothing,
    }
}
