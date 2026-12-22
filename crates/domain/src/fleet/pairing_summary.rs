//! What a machine tells its hub pairing changes on it (#2218): the
//! repositories whose maintenance from it is paused until its hub grants it,
//! which the hub does only once a person approved the machine, whether it
//! takes its hub's commands, and the repositories its report to its hub
//! leaves out. The hub keeps it on the waiting machine's row and shows it
//! before a person approves the machine.

use crate::RepositoryAlias;

/// The most repository names a summary carries for each of its lists.
/// A machine with more carries this many and counts the rest, so a `Hello`
/// stays within its frame limit.
pub const MAX_SUMMARY_REPOSITORIES: usize = 4;

/// The most repositories a list counts beyond those it names, more than any
/// machine has: a larger count is a number no person can use, and reads as
/// this one.
pub const MAX_COUNTED: u64 = 9_999;

/// The first repositories of a list, at most [`MAX_SUMMARY_REPOSITORIES`]
/// by name, and how many more the list holds, at most [`MAX_COUNTED`]: none
/// more while it names fewer than it may.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FirstRepositories {
    names: Vec<RepositoryAlias>,
    more: u64,
}

impl FirstRepositories {
    /// The first of `all`, the rest counted.
    pub fn of(mut all: Vec<RepositoryAlias>) -> Self {
        let more = past(all.len()).min(MAX_COUNTED);
        all.truncate(MAX_SUMMARY_REPOSITORIES);
        Self { names: all, more }
    }

    /// The list a machine's message or a stored row gives as `names` and
    /// `more` beyond them. A longer list than this build keeps, as a later
    /// build may give, is cut, the names cut added to the count unread.
    /// None when a name it keeps isn't an alias, or when it counts more
    /// beside fewer names than it may give, which no list does.
    pub fn told(names: &[String], more: u64) -> Option<Self> {
        if more > 0 && names.len() < MAX_SUMMARY_REPOSITORIES {
            return None;
        }
        let kept = names
            .iter()
            .take(MAX_SUMMARY_REPOSITORIES)
            .map(|name| RepositoryAlias::parse(name).ok())
            .collect::<Option<_>>()?;
        Some(Self {
            names: kept,
            more: more.saturating_add(past(names.len())).min(MAX_COUNTED),
        })
    }

    /// The repositories named, in the list's order.
    pub fn names(&self) -> &[RepositoryAlias] {
        &self.names
    }

    /// How many more the list holds.
    pub fn more(&self) -> u64 {
        self.more
    }
}

/// How many of `count` names a list doesn't keep.
fn past(count: usize) -> u64 {
    u64::try_from(count.saturating_sub(MAX_SUMMARY_REPOSITORIES)).unwrap_or(u64::MAX)
}

/// What pairing changes on a machine, as its `Hello` tells its hub.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PairingSummary {
    /// Repositories the machine asks to maintain itself, whose maintenance
    /// from it is paused until its hub grants it, in alias order.
    pub pausing: FirstRepositories,
    /// Whether this machine takes its hub's commands. In a `Hello` it is
    /// the answer the machine's pin keeps for that hub (decision 259), or,
    /// from a release before consent, its configuration's
    /// (`allow-hub-commands`); in the review before it pairs, the answer
    /// the configuration offers. The same `Hello`'s
    /// [`Accepts`](super::Accepts) can't stand for it: that names what the
    /// connection it opens takes, and `ladderback hub-status`, whose
    /// connection takes none, says a summary too.
    pub hub_commands: bool,
    /// Repositories the machine's report to its hub leaves out: those with
    /// no recorded ID and those past the most pages a report may take, in
    /// alias order.
    pub left_out: FirstRepositories,
    /// Whether the machine asks first before it takes a hub's commands, as
    /// its `Hello` lists `consent` among its `reads` (#2220): set by the
    /// hub that heard it, never by the machine's own summary.
    pub consent: bool,
}

impl PairingSummary {
    /// The summary of `pausing` repositories, whether `hub_commands` are
    /// on, and `left_out` repositories.
    pub fn new(
        pausing: Vec<RepositoryAlias>,
        hub_commands: bool,
        left_out: Vec<RepositoryAlias>,
    ) -> Self {
        Self {
            pausing: FirstRepositories::of(pausing),
            hub_commands,
            left_out: FirstRepositories::of(left_out),
            consent: false,
        }
    }

    /// Whether the machine asks its own person first before it takes a
    /// hub's commands.
    pub fn asks_consent(&self) -> bool {
        self.consent
    }

    /// The same summary, marked whether the machine asks first before it
    /// takes a hub's commands.
    #[must_use]
    pub fn with_consent(self, consent: bool) -> Self {
        Self { consent, ..self }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| (*name).to_owned()).collect()
    }

    fn aliases(names: &[&str]) -> Vec<RepositoryAlias> {
        names
            .iter()
            .map(|name| RepositoryAlias::parse(name).unwrap())
            .collect()
    }

    #[test]
    fn a_list_keeps_the_first_four_and_counts_the_rest() {
        for (all, kept, more) in [
            (&["a", "b", "c"][..], &["a", "b", "c"][..], 0),
            (&["a", "b", "c", "d"], &["a", "b", "c", "d"], 0),
            (&["a", "b", "c", "d", "e", "f"], &["a", "b", "c", "d"], 2),
        ] {
            let first = FirstRepositories::of(aliases(all));
            assert_eq!(first.names(), aliases(kept), "{all:?}");
            assert_eq!(first.more(), more, "{all:?}");
        }
    }

    /// A list a later build made longer is cut to what this one keeps, the
    /// rest added to its count, which stops at [`MAX_COUNTED`].
    #[test]
    fn a_longer_list_is_cut_and_the_rest_counted() {
        let longer = names(&["a", "b", "c", "d", "Not An Alias", "f"]);
        for (more, counted) in [
            (0, 2),
            (3, 5),
            (MAX_COUNTED - 2, MAX_COUNTED),
            (MAX_COUNTED - 1, MAX_COUNTED),
            (u64::MAX, MAX_COUNTED),
        ] {
            let told = FirstRepositories::told(&longer, more).unwrap();
            assert_eq!(told.names(), aliases(&["a", "b", "c", "d"]));
            assert_eq!(told.more(), counted);
        }
    }

    #[test]
    fn a_count_beside_fewer_names_than_a_list_gives_is_none() {
        assert_eq!(FirstRepositories::told(&names(&["a", "b", "c"]), 1), None);
        assert_eq!(FirstRepositories::told(&[], 7), None);
        let full = FirstRepositories::told(&names(&["a", "b", "c", "d"]), 1).unwrap();
        assert_eq!(full.more(), 1);
        assert_eq!(
            FirstRepositories::told(&[], 0),
            Some(FirstRepositories::default())
        );
    }

    /// A summary asks first only once it is marked so, and the mark leaves
    /// the rest of what the machine said as it was (#2220).
    #[test]
    fn a_summary_marked_as_asking_first_keeps_what_the_machine_said() {
        let said = PairingSummary::new(aliases(&["photos"]), true, aliases(&["spare"]));
        assert!(!said.asks_consent());
        let asking = said.clone().with_consent(true);
        assert!(asking.asks_consent());
        assert_eq!(asking.pausing, said.pausing);
        assert_eq!(asking.hub_commands, said.hub_commands);
        assert_eq!(asking.left_out, said.left_out);
        assert_eq!(asking.with_consent(false), said);
    }

    #[test]
    fn a_name_that_isnt_an_alias_is_none() {
        assert_eq!(FirstRepositories::told(&names(&["bad/alias"]), 0), None);
    }
}
