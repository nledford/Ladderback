//! A repository that needs attention for what it holds (§16, decision
//! 231): its own answer beside a machine's coverage, never ranked with
//! it. Coverage asks whether this machine's plans back up; a repository's
//! condition is about the repository and lasts until a check finds it
//! gone, or, for restic writing to it, a scheduled prune does (decision
//! 255). It is shown on the machine whose own operation met it, and that
//! machine's plans report relays it to its hub (#2235); relaying it to
//! every machine that backs up to the repository is a later slice. A
//! machine needs attention when its coverage says so or one of its
//! repositories does, neither hiding the other; nothing dismisses a
//! repository's condition. Rules only.

use crate::planning::{Maintenance, RepositoryConfig};
use crate::repository_activity::ResticWriting;
use crate::{RepositoryAlias, RepositoryId};

/// What a repository needs attention for. Each condition M17 adds is a
/// variant here, never a rank among a machine's reasons.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum RepositoryCondition {
    /// Its index lists nowhere data a snapshot uses, from the first
    /// operation that noticed it until a check that began after it walked
    /// every tree and found the index whole (§16, decisions 223 and 231).
    IndexIncomplete,
    /// Packs the index lists as live or marked for recovery are gone from
    /// the repository's storage or of another size, from the first check
    /// that counted one or prune refused for one until a check that began
    /// after it ran to its end and counted none (#2234; §16, decisions 223
    /// and 231).
    PacksMissing,
    /// Restic still writes to it, so its scheduled prunes are refused, from
    /// the first one that found so until a later one finds restic quiet
    /// (#2446; §16, decision 255).
    ResticWriting(ResticWriting),
}

impl RepositoryCondition {
    /// Its name on the wire, in a machine's report to its hub and in the
    /// hub's store, as the status summary names it.
    pub const fn wire_name(self) -> &'static str {
        match self {
            Self::IndexIncomplete => "index-incomplete",
            Self::PacksMissing => "packs-missing",
            Self::ResticWriting(_) => "restic-writing",
        }
    }

    /// The condition `name` names; none for a name this build doesn't
    /// know. The name doesn't say whether restic's locks went unseen, so
    /// restic writing reads as its general case.
    pub fn from_wire_name(name: &str) -> Option<Self> {
        [
            Self::IndexIncomplete,
            Self::PacksMissing,
            Self::ResticWriting(ResticWriting {
                locks_unseen: false,
            }),
        ]
        .into_iter()
        .find(|condition| condition.wire_name() == name)
    }
}

/// A configured repository and what it needs attention for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepositoryAttention {
    pub repository: RepositoryAlias,
    /// The ID its entry records, `None` before one is recorded.
    pub id: Option<RepositoryId>,
    pub condition: RepositoryCondition,
    /// Whether this machine's settings say it maintains the repository
    /// (maintenance `local`), so a check it runs, or a scheduled prune where
    /// restic writes, ends the condition. When not (`hub`, `none`), no other
    /// machine's check ends it yet: only one this machine runs once its
    /// maintenance is `local`.
    pub clears_here: bool,
}

impl RepositoryAttention {
    /// `condition` of the repository `alias`, configured as `entry`.
    pub fn of(
        alias: &RepositoryAlias,
        entry: &RepositoryConfig,
        condition: RepositoryCondition,
    ) -> Self {
        Self {
            repository: alias.clone(),
            id: entry.id.clone(),
            condition,
            clears_here: entry.maintenance == Maintenance::Local,
        }
    }
}

#[cfg(test)]
mod tests;
