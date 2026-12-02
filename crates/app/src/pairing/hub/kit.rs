//! The hub's Recovery Kit on its web page (§16, decisions 120, "The
//! recovery key", and 121, "The Recovery Kit"): the recovery seed shown
//! once a fresh step-up holds, and only while the kit may be shown in a
//! browser. It needs sign-in to be on, on loopback too, since with it off
//! the typed fingerprint that stands in for a password is public; with
//! built-in TLS, a session that negotiated the hybrid key exchange; and a
//! seed made less than 7 days ago. Otherwise the page is refused with
//! `kit-command-only`, and only `ladderback recovery-kit` shows the seed.
//! Every view, on the page, as a download or by the command, is recorded,
//! and the daemon tells each as `hub.recovery_kit_viewed` (§11); a kit
//! whose view can't be recorded isn't shown.

use std::fmt;
use std::net::IpAddr;
use std::sync::Arc;

use domain::Timestamp;
use domain::access::step_up::StepUpConfirmation;
use domain::fleet::{Fingerprint, KitView, OsUserName, SeedText};

use super::{HubPairing, HubPairingError, TokenAskRefused};
use crate::ports::{Clock, Identity, KitViews, Signing};

/// What the kit's page asks for: the kit, confirmed by `confirmation`.
pub struct KitAsk {
    /// The connection's address, whose sign-in waits a wrong password
    /// counts against.
    pub peer: IpAddr,
    /// Whether the request came from beyond loopback.
    pub beyond_loopback: bool,
    /// Whether the connection may carry the seed: one over the hub's
    /// built-in TLS only when it negotiated the hybrid key exchange; one
    /// through a proxy, whose session the hub can't read, or in plain HTTP
    /// on loopback, always (decision 120, "Binding to the TLS session").
    pub hybrid: bool,
    /// The admin password; `None` when nothing was typed, or more than any
    /// password. Never shown (I4).
    pub confirmation: Option<StepUpConfirmation>,
    /// Whether the kit is asked for as the file its Download gives, rather
    /// than for its page.
    pub download: bool,
}

impl fmt::Debug for KitAsk {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let _ = (self, f);
        todo!()
    }
}

/// The Recovery Kit: the seed and what a person needs to use it.
#[derive(Debug)]
pub struct RecoveryKit {
    /// The recovery seed, in 13 groups of four.
    pub seed: SeedText,
    /// The recovery key's fingerprint, which `hub-recover` shows from the
    /// seed for the person to compare.
    pub recovery_key: Fingerprint,
    /// The hub key's fingerprint when the kit was made: a rotation changes
    /// it and keeps the seed.
    pub hub_key: Fingerprint,
    /// When the seed was made.
    pub made_at: Timestamp,
    /// The number of the recovery that made the seed: 0 on a hub's first
    /// kit (decision 185).
    pub recovery_number: u32,
}

/// Why the kit wasn't shown. None carries the confirmation (I4).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KitAskRefused {
    /// Only `ladderback recovery-kit` shows it now: sign-in is off, the
    /// connection didn't negotiate the hybrid key exchange, or 7 days have
    /// passed since the seed was made (`kit-command-only`).
    CommandOnly,
    /// The kit was confirmed: the hub no longer holds the seed and can't
    /// show it.
    NoSeed,
    /// The step-up was refused, or the hub couldn't read its keys.
    Asked(TokenAskRefused),
}

impl From<HubPairingError> for KitAskRefused {
    fn from(error: HubPairingError) -> Self {
        Self::Asked(TokenAskRefused::Hub(error))
    }
}

impl HubPairing {
    /// The Recovery Kit, as the kit's page asks for it with `ask`. The
    /// rules that send it to the command are read before the step-up, so
    /// a refused page counts no password against the peer's waits.
    pub async fn recovery_kit_asked(&self, ask: KitAsk) -> Result<RecoveryKit, KitAskRefused> {
        let _ = (ask, &self.kit_views);
        todo!()
    }
}

/// `ladderback recovery-kit` on the hub's machine: it reads the key files
/// alone, never the hub's database, so it runs beside the daemon.
pub struct RecoveryKitCommand {
    identity: Arc<dyn Identity>,
    signing: Arc<dyn Signing>,
    clock: Arc<dyn Clock>,
    views: Arc<dyn KitViews>,
}

impl RecoveryKitCommand {
    pub fn new(
        identity: Arc<dyn Identity>,
        signing: Arc<dyn Signing>,
        clock: Arc<dyn Clock>,
        views: Arc<dyn KitViews>,
    ) -> Self {
        Self {
            identity,
            signing,
            clock,
            views,
        }
    }

    /// The Recovery Kit, shown to `user`, the operating-system user who
    /// ran the command: at any time, sign-in on or off, while the hub
    /// holds the seed. A hub with no key yet has no kit to show.
    pub async fn show(&self, user: OsUserName) -> Result<RecoveryKit, KitAskRefused> {
        let _ = (
            user,
            &self.identity,
            &self.signing,
            &self.clock,
            &self.views,
        );
        todo!()
    }
}

impl HubPairing {
    /// The last view of the kit, told or not, for Settings.
    pub async fn last_kit_view(&self) -> Result<Option<KitView>, HubPairingError> {
        todo!()
    }
}

#[cfg(test)]
mod tests;
