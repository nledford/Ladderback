//! A repository that needs attention for what it holds (§16, decision
//! 231): its own answer beside a machine's coverage, never ranked with
//! it. Coverage asks whether this machine's plans back up; a repository's
//! condition is about the repository, lasts until a check the repository's
//! maintenance owner runs, and is shown for every machine that backs up to
//! it. A machine needs attention when its coverage says so or one of its
//! repositories does, neither hiding the other; nothing dismisses a
//! repository's condition. Rules only.

use crate::planning::{Maintenance, RepositoryConfig};
use crate::{RepositoryAlias, RepositoryId};

/// What a repository needs attention for. Each condition M17 adds is a
/// variant here, never a rank among a machine's reasons.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum RepositoryCondition {
    /// Its index lists nowhere data a snapshot uses, from the first
    /// operation that noticed it until a check that began after it walked
    /// every tree and found the index whole (§16, decisions 223 and 231).
    IndexIncomplete,
}

/// A configured repository and what it needs attention for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepositoryAttention {
    pub repository: RepositoryAlias,
    /// The ID its entry records, `None` before one is recorded.
    pub id: Option<RepositoryId>,
    pub condition: RepositoryCondition,
    /// Whether this machine maintains the repository, and so can run the
    /// check that ends the condition; otherwise its maintenance owner's
    /// check does.
    pub clears_here: bool,
}

impl RepositoryAttention {
    /// `condition` of the repository `alias`, configured as `entry`.
    pub fn of(
        alias: &RepositoryAlias,
        entry: &RepositoryConfig,
        condition: RepositoryCondition,
    ) -> Self {
        let _ = (alias, entry, condition);
        todo!("#2232")
    }
}

#[cfg(test)]
mod tests;
