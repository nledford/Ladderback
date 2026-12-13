//! Telling the machine's own rules that its pinned hub refuses its build
//! (technical design §7.2; #2031): once per streak of refused sessions,
//! and again only after a handshake passes. `hub.unreachable` keeps its
//! own count meanwhile.

use domain::Timestamp;
use domain::fleet::PublicKey;

use super::{Holding, SyncFailure, SyncWithHub};

impl SyncWithHub {
    /// Tells the machine's rules `hub.refused` of the streak of refused
    /// sessions no rule was sent yet, since its first.
    pub(super) async fn tell_refused(&self, holding: &mut Holding) {
        let _ = holding;
        todo!()
    }
}

#[cfg(test)]
impl SyncWithHub {
    /// What a session opened at `again` says of a told streak of refusals
    /// by `hub_key`, the hub refusing the machine's build again after it:
    /// whether the session opened, and since when a streak is due.
    pub(crate) async fn refusal_due_after_open(
        &self,
        hub_key: PublicKey,
        since: Timestamp,
        again: Timestamp,
    ) -> (Result<(), SyncFailure>, Option<Timestamp>) {
        let mut holding = Holding::default();
        holding.refused_by(hub_key, since);
        holding.refusal_told();
        let opened = self.open().await.map(|_| ());
        holding.opened(opened.as_ref().map(|()| ()), again);
        holding.refused_by(hub_key, again);
        (opened, holding.refusal_due())
    }
}

/// A streak of sessions the pinned hub refused for the machine's build:
/// the hub key its `Challenge` proved, since when, and whether a rule was
/// sent `hub.refused` of it.
pub(super) struct Refused {
    hub_key: PublicKey,
    since: Timestamp,
    told: bool,
}

impl Holding {
    /// What the session opened at `at` says of the streak.
    pub(super) fn opened(&mut self, opened: Result<(), &SyncFailure>, at: Timestamp) {
        let _ = (opened, at);
        todo!()
    }

    /// A session the hub whose key is `hub_key` refused at `at` for the
    /// machine's build: the streak goes on when the same hub refused the
    /// session before, and starts at `at` otherwise.
    pub(super) fn refused_by(&mut self, hub_key: PublicKey, at: Timestamp) {
        let _ = (hub_key, at);
        todo!()
    }

    /// A handshake passed: the builds read each other again, so the
    /// streak ends.
    pub(super) fn read_again(&mut self) {
        todo!()
    }

    /// Since when the streak no rule was sent `hub.refused` of goes on.
    pub(super) fn refusal_due(&self) -> Option<Timestamp> {
        todo!()
    }

    /// A rule was sent `hub.refused` of the streak.
    pub(super) fn refusal_told(&mut self) {
        todo!()
    }
}
