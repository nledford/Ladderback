//! Telling the machine's own rules that its pinned hub refuses its build
//! (technical design §7.2; #2031): once per streak of refused sessions,
//! and again only after a handshake passes. `hub.unreachable` keeps its
//! own count meanwhile.

use domain::Timestamp;
use domain::fleet::PublicKey;
use domain::notifications::Event;

use super::{Holding, SyncWithHub};
use crate::pairing::ConnectFailure;

impl SyncWithHub {
    /// Tells the machine's rules `hub.refused` of the streak of refused
    /// sessions no rule was sent yet, since its first. What telling left to
    /// report is reported when it changed; a streak no rule sent stays to
    /// tell, so a rule added later tells it.
    pub(super) async fn tell_refused(&self, holding: &mut Holding) {
        let Some(alerts) = &self.hub_alerts else {
            return;
        };
        let Some(since) = holding.refusal_due() else {
            return;
        };
        let event = Event::hub_refused(self.hostname.clone(), since);
        let (sent, reports) = alerts.notify.tell_machines(&[event]).await;
        if reports != holding.refused_reports {
            reports
                .iter()
                .for_each(|report| (alerts.report)(report.clone()));
            holding.refused_reports = reports;
        }
        if sent.first() == Some(&true) {
            holding.refusal_told();
        }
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
    ) -> (Result<(), super::SyncFailure>, Option<Timestamp>) {
        let mut holding = Holding::default();
        holding.refused_by(hub_key, since);
        holding.refusal_told();
        let opened = self.open(&mut holding).await.map(|_| ());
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
    /// What a connection's handshake at `at` says of the streak: a refusal
    /// of the machine's build by the hub its `Challenge` proved goes on
    /// with it or starts one; a handshake that passed, the hub's `Welcome`
    /// taken, a signed refusal or a `Welcome` this build read but that
    /// doesn't hold, ends it, whatever the session does after; any other
    /// failure says nothing of it.
    pub(super) fn opened(&mut self, handshake: Result<(), &ConnectFailure>, at: Timestamp) {
        match handshake {
            Err(ConnectFailure::VersionMismatch(mismatch)) => {
                self.refused_by(mismatch.hub_key, at);
            }
            Ok(()) | Err(ConnectFailure::Refused(_) | ConnectFailure::Welcome(_)) => {
                self.read_again();
            }
            Err(_) => {}
        }
    }

    /// A session the hub whose key is `hub_key` refused at `at` for the
    /// machine's build: the streak goes on when the same hub refused the
    /// session before, and starts at `at` otherwise.
    pub(super) fn refused_by(&mut self, hub_key: PublicKey, at: Timestamp) {
        if self
            .refused
            .as_ref()
            .is_none_or(|refused| refused.hub_key != hub_key)
        {
            self.refused = Some(Refused {
                hub_key,
                since: at,
                told: false,
            });
        }
    }

    /// A handshake passed: the builds read each other again, so the
    /// streak ends.
    pub(super) fn read_again(&mut self) {
        self.refused = None;
    }

    /// Since when the streak no rule was sent `hub.refused` of goes on.
    pub(super) fn refusal_due(&self) -> Option<Timestamp> {
        self.refused
            .as_ref()
            .filter(|refused| !refused.told)
            .map(|refused| refused.since)
    }

    /// A rule was sent `hub.refused` of the streak.
    pub(super) fn refusal_told(&mut self) {
        if let Some(refused) = &mut self.refused {
            refused.told = true;
        }
    }
}
