//! Which repositories a machine's report to its hub names, and which it
//! leaves out (technical design §7.3; #2046). A report names at most a
//! page of them: the ones the machine maintains itself come first, then
//! those it gives to the hub, then those nobody maintains, each by ID. The
//! report the machine sends and the pause its page shows for a claim left
//! out both come from one [`ReportPlan`].
//!
//! Claims come first so that a repository the machine maintains is never
//! left out for one that asks for no lease: a claim left out only pauses
//! its maintenance. The cost is on the other side. A `hub` or `none`
//! repository left out is one the hub doesn't know this machine uses, so
//! the hub's refusal of another machine's claim on it, as shared, rests on
//! that machine's own listing alone (decision 156) until #2046's paged
//! reports name every repository. The prune guard (decision 166) and I6
//! still bound what that other machine's maintenance can remove meanwhile;
//! the sync logs each such repository once.

use std::collections::BTreeSet;

use crate::RepositoryId;
use crate::planning::{AgentConfig, Maintenance};

/// The most pages one report, and the hub's answer to it, comes in: a
/// sender pages only to a peer that reads pages, and a reader refuses a
/// report or an answer of more (#2213).
pub const MAX_REPORT_PAGES: usize = 8;

/// The repositories one report names, in the order they are named, with
/// what each asks of its maintenance, and those it leaves out.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReportPlan {
    reported: Vec<(RepositoryId, Maintenance)>,
    left_out: BTreeSet<RepositoryId>,
}

impl ReportPlan {
    /// The plan for a machine whose configuration is `config`, naming at
    /// most `most` of the repositories whose entries record an ID: `local`
    /// first, then `hub`, then `none`, each by ID. A configuration never
    /// keeps two entries of one ID (decision 49), so each comes once.
    pub fn of(config: &AgentConfig, most: usize) -> Self {
        let mut ordered: Vec<(RepositoryId, Maintenance)> = config
            .repositories()
            .values()
            .filter_map(|entry| Some((entry.id.clone()?, entry.maintenance)))
            .collect();
        ordered.sort_by(|(id, request), (other_id, other)| {
            rank(*request)
                .cmp(&rank(*other))
                .then_with(|| id.cmp(other_id))
        });
        let left_out = ordered
            .split_off(most.min(ordered.len()))
            .into_iter()
            .map(|(repository, _)| repository)
            .collect();
        Self {
            reported: ordered,
            left_out,
        }
    }

    /// The repositories the report names, in order, with what each asks.
    pub fn reported(&self) -> &[(RepositoryId, Maintenance)] {
        &self.reported
    }

    /// Whether the report leaves `repository` out.
    pub fn leaves_out(&self, repository: &RepositoryId) -> bool {
        self.left_out.contains(repository)
    }
}

/// Where a request comes in a report: a claim first, then the hub's, then
/// nobody's.
fn rank(request: Maintenance) -> u8 {
    match request {
        Maintenance::Local => 0,
        Maintenance::Hub => 1,
        Maintenance::None => 2,
    }
}

#[cfg(test)]
mod tests;
