//! What a machine tells its hub pairing changes on it (#2218): the
//! repositories whose maintenance from it pauses until its hub approves it
//! and grants leases, whether it takes its hub's commands, and the
//! repositories its report to its hub leaves out. The hub keeps it on the
//! waiting machine's row and shows it before a person approves the machine.

use serde::{Deserialize, Serialize};

use crate::RepositoryAlias;

/// The most repository names a summary carries for each of its lists.
/// A machine with more carries this many and counts the rest, so a `Hello`
/// stays within its frame limit.
pub const MAX_SUMMARY_REPOSITORIES: usize = 4;

/// What pairing changes on a machine, as its `Hello` tells its hub.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PairingSummary {
    /// Repositories whose maintenance from this machine pauses, in alias
    /// order: at most [`MAX_SUMMARY_REPOSITORIES`], the first named.
    pub pausing: Vec<RepositoryAlias>,
    /// How many more repositories pause beyond those named.
    #[serde(default)]
    pub pausing_more: u64,
    /// Whether this machine's configuration would offer taking its hub's
    /// commands: old machines' summaries are shown with it, while a machine
    /// listing `consent` asks first instead.
    pub hub_commands: bool,
    /// Repositories the machine's report to its hub leaves out: those with
    /// no recorded ID and those past the most pages a report may take, in
    /// alias order, at most [`MAX_SUMMARY_REPOSITORIES`] named.
    pub left_out: Vec<RepositoryAlias>,
    /// How many more repositories are left out beyond those named.
    #[serde(default)]
    pub left_out_more: u64,
    /// Whether the machine lists `consent` in its `Hello` (set by the hub
    /// from the machine's `reads`): it asks first before consenting.
    #[serde(default)]
    pub consent: bool,
}

impl PairingSummary {
    /// The summary of `pausing` repositories, whether `hub_commands` are
    /// on, and `left_out` repositories, keeping the first
    /// [`MAX_SUMMARY_REPOSITORIES`] of each list and counting the rest.
    pub fn new(
        pausing: Vec<RepositoryAlias>,
        hub_commands: bool,
        left_out: Vec<RepositoryAlias>,
    ) -> Self {
        let (pausing, pausing_more) = bounded(pausing);
        let (left_out, left_out_more) = bounded(left_out);
        Self {
            pausing,
            pausing_more,
            hub_commands,
            left_out,
            left_out_more,
            consent: false,
        }
    }

    /// Whether the machine lists `consent` in its `Hello`: it asks first
    /// for consent to this hub's commands, so the hub cannot show the old
    /// on/off answer from its configuration.
    pub fn asks_consent(&self) -> bool {
        self.consent
    }

    /// The same summary, marked whether the machine asks first for consent
    /// to this hub's commands.
    #[must_use]
    pub fn with_consent(mut self, asks: bool) -> Self {
        self.consent = asks;
        self
    }

    /// Whether both lists are within [`MAX_SUMMARY_REPOSITORIES`]: what a
    /// frame and a stored row must hold.
    pub fn within_bounds(&self) -> bool {
        self.pausing.len() <= MAX_SUMMARY_REPOSITORIES
            && self.left_out.len() <= MAX_SUMMARY_REPOSITORIES
    }
}

fn bounded(mut names: Vec<RepositoryAlias>) -> (Vec<RepositoryAlias>, u64) {
    if names.len() <= MAX_SUMMARY_REPOSITORIES {
        return (names, 0);
    }
    let more = names.len().saturating_sub(MAX_SUMMARY_REPOSITORIES);
    names.truncate(MAX_SUMMARY_REPOSITORIES);
    (names, u64::try_from(more).unwrap_or(u64::MAX))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn aliases(names: &[&str]) -> Vec<RepositoryAlias> {
        names
            .iter()
            .map(|name| RepositoryAlias::parse(name).unwrap())
            .collect()
    }

    #[test]
    fn new_keeps_the_first_four_and_counts_the_rest() {
        let summary = PairingSummary::new(
            aliases(&["a", "b", "c", "d", "e", "f"]),
            true,
            aliases(&["g", "h", "i", "j", "k"]),
        );
        assert!(!summary.asks_consent());
        assert_eq!(summary.pausing, aliases(&["a", "b", "c", "d"]));
        assert_eq!(summary.pausing_more, 2);
        assert_eq!(summary.left_out, aliases(&["g", "h", "i", "j"]));
        assert_eq!(summary.left_out_more, 1);
        assert!(summary.within_bounds());
    }

    #[test]
    fn consent_is_stored_only_when_marked_and_reads_back() {
        let summary = PairingSummary::new(aliases(&[]), true, aliases(&[]));
        assert!(!summary.asks_consent());
        let asking = summary.with_consent(true);
        assert!(asking.asks_consent());
        assert!(!asking.clone().with_consent(false).asks_consent());
        let stored = serde_json::to_string(&asking).unwrap();
        let read: PairingSummary = serde_json::from_str(&stored).unwrap();
        assert!(read.asks_consent());
    }

    #[test]
    fn within_bounds_checks_both_lists() {
        let mut summary = PairingSummary::new(aliases(&["a", "b", "c", "d"]), false, aliases(&[]));
        assert!(summary.within_bounds());
        summary.pausing.push(RepositoryAlias::parse("e").unwrap());
        assert!(!summary.within_bounds());
        summary.pausing.truncate(MAX_SUMMARY_REPOSITORIES);
        summary.left_out = aliases(&["a", "b", "c", "d", "e"]);
        assert!(!summary.within_bounds());
    }
}
