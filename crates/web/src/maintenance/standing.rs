//! The repository as the status summary tells it, while this agent
//! maintains it (technical design §4.4; decision 184).

use api::MaintainedRepositoryDto;

/// The repository as the status summary read last tells it, while this
/// agent maintains it: its last check and its scheduled runs skipped at
/// least three times in a row (decision 184, points 6 and 7). Each read is
/// numbered when it is sent, and only the newest one's answer is shown, so
/// an older answer that arrives last never replaces a newer one, as the
/// stats' looks do.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Standing {
    /// `None` until read, and for a repository the summary doesn't show.
    pub(crate) shown: Option<MaintainedRepositoryDto>,
    /// How many reads were sent.
    looks: u64,
}

impl Standing {
    /// A read of the status summary is sent: its number, which its answer
    /// comes back with.
    pub(crate) fn look(&mut self) -> u64 {
        self.looks = self.looks.saturating_add(1);
        self.looks
    }

    /// The read numbered `look` was answered with the repositories this
    /// agent `maintains`: `alias`'s is shown, unless a newer read was sent
    /// since, whose own answer then tells.
    pub(crate) fn looked(
        &mut self,
        look: u64,
        alias: &str,
        maintains: Vec<MaintainedRepositoryDto>,
    ) {
        if look != self.looks {
            return;
        }
        self.shown = maintains
            .into_iter()
            .find(|maintained| maintained.repository == alias);
    }
}
