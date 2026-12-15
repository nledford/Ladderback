//! Which repositories a machine's report to its hub names, page by page,
//! and which it leaves out (technical design §7.3; #2046, #2213). The
//! repositories the machine maintains itself come first, then those it
//! gives to the hub, then those nobody maintains, each by ID, filled into
//! at most a given number of pages while each page fits. The report the
//! machine sends and the pause its page shows for a claim left out both
//! come from one [`ReportPlan`].
//!
//! Claims come first so that a repository the machine maintains is never
//! left out for one that asks for no lease: a claim left out only pauses
//! its maintenance. The cost is on the other side. A `hub` or `none`
//! repository left out is one the hub doesn't know this machine uses, so
//! the hub's refusal of another machine's claim on it, as shared, rests on
//! that machine's own listing alone (decision 156). The prune guard
//! (decision 166) and I6 still bound what that other machine's maintenance
//! can remove meanwhile; the sync logs each such repository once.

use std::collections::BTreeSet;

use crate::RepositoryId;
use crate::planning::{AgentConfig, Maintenance};

/// The most pages one report, and the hub's answer to it, comes in: a
/// sender pages only to a peer that reads pages, and a reader refuses a
/// report or an answer of more (#2213).
pub const MAX_REPORT_PAGES: usize = 8;

/// One repository a report names, and what it asks of its maintenance.
type Reported = (RepositoryId, Maintenance);

/// The repositories one report names, page by page, in the order they are
/// named, with what each asks of its maintenance, and those it leaves out.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReportPlan {
    pages: Vec<Vec<Reported>>,
    left_out: BTreeSet<RepositoryId>,
}

impl ReportPlan {
    /// The plan for a machine whose configuration is `config`, naming the
    /// repositories whose entries record an ID, `local` first, then `hub`,
    /// then `none`, each by ID, in at most `most_pages` pages, each filled
    /// while `fits` holds of it: the first that fits no page, and every one
    /// after it, is left out. A configuration never keeps two entries of
    /// one ID (decision 49), so each comes once. With a page at all, the
    /// plan has at least one, empty when nothing is named, since even a
    /// report of nothing is sent.
    pub fn of(
        config: &AgentConfig,
        most_pages: usize,
        mut fits: impl FnMut(&[(RepositoryId, Maintenance)]) -> bool,
    ) -> Self {
        let mut ordered: Vec<Reported> = config
            .repositories()
            .values()
            .filter_map(|entry| Some((entry.id.clone()?, entry.maintenance)))
            .collect();
        ordered.sort_by(|(id, request), (other_id, other)| {
            rank(*request)
                .cmp(&rank(*other))
                .then_with(|| id.cmp(other_id))
        });
        let mut pages: Vec<Vec<Reported>> = Vec::new();
        if most_pages > 0 {
            pages.push(Vec::new());
        }
        let mut left_out = BTreeSet::new();
        let mut entries = ordered.into_iter();
        for entry in entries.by_ref() {
            let id = entry.0.clone();
            if !placed(&mut pages, entry, most_pages, &mut fits) {
                left_out.insert(id);
                break;
            }
        }
        left_out.extend(entries.map(|(repository, _)| repository));
        Self { pages, left_out }
    }

    /// The pages of the report, in order, each naming its repositories in
    /// order with what each asks.
    pub fn pages(&self) -> &[Vec<(RepositoryId, Maintenance)>] {
        &self.pages
    }

    /// Whether the report leaves `repository` out.
    pub fn leaves_out(&self, repository: &RepositoryId) -> bool {
        self.left_out.contains(repository)
    }
}

/// Puts `entry` on the last of `pages` when it fits there, or on a new page
/// while there are fewer than `most_pages` and it fits one alone; false
/// when it fits nowhere.
fn placed(
    pages: &mut Vec<Vec<Reported>>,
    entry: Reported,
    most_pages: usize,
    fits: &mut impl FnMut(&[Reported]) -> bool,
) -> bool {
    let Some(page) = pages.last_mut() else {
        return false;
    };
    page.push(entry);
    if fits(page) {
        return true;
    }
    let Some(entry) = page.pop() else {
        return false;
    };
    if pages.len() >= most_pages {
        return false;
    }
    let page = vec![entry];
    if !fits(&page) {
        return false;
    }
    pages.push(page);
    true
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
