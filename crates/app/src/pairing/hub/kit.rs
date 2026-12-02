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
use domain::fleet::{
    Fingerprint, KeyFile, KitView, KitViewer, KitWay, OsUserName, SeedFile, SeedText,
    kit_shown_in_browser,
};

use super::{HubKeys, HubPairing, HubPairingError, TokenAskRefused};
use crate::ports::{Clock, Identity, KitViews, KitViewsError, Signing};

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
        f.debug_struct("KitAsk")
            .field("peer", &self.peer)
            .field("beyond_loopback", &self.beyond_loopback)
            .field("hybrid", &self.hybrid)
            .field("download", &self.download)
            .finish_non_exhaustive()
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
        if self.access.is_none() || !ask.hybrid {
            return Err(KitAskRefused::CommandOnly);
        }
        let Some(made_at) = self
            .identity
            .recovery_seed_made()
            .await
            .map_err(|error| KitAskRefused::from(HubPairingError::Identity(error)))?
        else {
            return Err(KitAskRefused::NoSeed);
        };
        if !kit_shown_in_browser(made_at, self.clock.now()) {
            return Err(KitAskRefused::CommandOnly);
        }
        let keys = self
            .stepped_up(ask.beyond_loopback, ask.peer, ask.confirmation)
            .await
            .map_err(KitAskRefused::Asked)?;
        let way = if ask.download {
            KitWay::Download
        } else {
            KitWay::Page
        };
        let view = KitView {
            way,
            at: self.clock.now(),
            viewer: KitViewer::Admin,
            peer: Some(ask.peer),
        };
        let views = self.kit_views()?;
        // The step-up and the files take time: the 7 days are read again
        // just before the kit is shown, as the command alone shows it after.
        let in_browser = || kit_shown_in_browser(made_at, self.clock.now());
        viewed(
            self.identity.as_ref(),
            views,
            &keys_of(&keys),
            made_at,
            view,
            &in_browser,
        )
        .await
    }

    /// Where the kit's views are kept: a hub that keeps none shows no kit.
    fn kit_views(&self) -> Result<&dyn KitViews, HubPairingError> {
        self.kit_views
            .as_deref()
            .ok_or(HubPairingError::KitViews(KitViewsError::NotKept))
    }
}

/// The fingerprints a kit shows: the recovery key's, then the hub key's.
type KitKeys = (Fingerprint, Fingerprint);

fn keys_of(keys: &HubKeys) -> KitKeys {
    (
        Fingerprint::of_key(keys.recovery_key()),
        Fingerprint::of_key(keys.key()),
    )
}

/// The kit of the seed `identity` holds, made at `made_at`, with `keys`,
/// once `view` is recorded in `views`: a view that can't be recorded shows
/// nothing, and a seed confirmed meanwhile, by the command or another
/// page, is none to show. `shown` says whether the kit may still be shown
/// where it was asked for, read last, once the view is recorded: a view
/// recorded and then refused is told, as one that may have been seen,
/// rather than a kit shown out of its time.
async fn viewed(
    identity: &dyn Identity,
    views: &dyn KitViews,
    keys: &KitKeys,
    made_at: Timestamp,
    view: KitView,
    shown: &(dyn Fn() -> bool + Sync),
) -> Result<RecoveryKit, KitAskRefused> {
    let Some(seed) = identity
        .seed(SeedFile::RecoverySeed)
        .await
        .map_err(|error| KitAskRefused::from(HubPairingError::Identity(error)))?
    else {
        return Err(KitAskRefused::NoSeed);
    };
    views
        .record(view)
        .await
        .map_err(|error| KitAskRefused::from(HubPairingError::KitViews(error)))?;
    if !shown() {
        return Err(KitAskRefused::CommandOnly);
    }
    let (recovery_key, hub_key) = *keys;
    Ok(RecoveryKit {
        seed: SeedText::of(&seed),
        recovery_key,
        hub_key,
        made_at,
        // No recovery is made yet (`hub-recover`, #1468), so every kit is
        // a hub's first.
        recovery_number: 0,
    })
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
    /// holds the seed. A machine with no hub key isn't a hub and has no
    /// kit, which is told apart from a hub whose kit was confirmed.
    pub async fn show(&self, user: OsUserName) -> Result<RecoveryKit, KitAskRefused> {
        let identity = |error| KitAskRefused::from(HubPairingError::Identity(error));
        let Some(hub_seed) = self
            .identity
            .seed(SeedFile::HubKey)
            .await
            .map_err(identity)?
        else {
            return Err(KitAskRefused::from(HubPairingError::KeyMissing {
                file: KeyFile::HubKey,
            }));
        };
        let Some(made_at) = self.identity.recovery_seed_made().await.map_err(identity)? else {
            return Err(KitAskRefused::NoSeed);
        };
        let Some(recovery_seed) = self
            .identity
            .seed(SeedFile::RecoverySeed)
            .await
            .map_err(identity)?
        else {
            return Err(KitAskRefused::NoSeed);
        };
        let signing = |error| KitAskRefused::from(HubPairingError::Signing(error));
        let keys = (
            Fingerprint::of_key(&self.signing.public_key(&recovery_seed).map_err(signing)?),
            Fingerprint::of_key(&self.signing.public_key(&hub_seed).map_err(signing)?),
        );
        let view = KitView {
            way: KitWay::Command,
            at: self.clock.now(),
            viewer: KitViewer::OsUser(user),
            peer: None,
        };
        viewed(
            self.identity.as_ref(),
            self.views.as_ref(),
            &keys,
            made_at,
            view,
            &|| true,
        )
        .await
    }
}

impl HubPairing {
    /// The last view of the kit, told or not, for Settings.
    pub async fn last_kit_view(&self) -> Result<Option<KitView>, HubPairingError> {
        self.kit_views()?
            .last()
            .await
            .map_err(HubPairingError::KitViews)
    }

    /// Each view not yet told, oldest first: none on a hub that keeps no
    /// views.
    pub(super) async fn kit_views_due(&self) -> Result<Vec<KitView>, HubPairingError> {
        let Some(kept) = &self.kit_views else {
            return Ok(Vec::new());
        };
        kept.untold().await.map_err(HubPairingError::KitViews)
    }

    /// Each of `views` was told.
    pub(super) async fn kit_views_told(&self, views: &[KitView]) -> Result<(), HubPairingError> {
        self.kit_views()?
            .told(views)
            .await
            .map_err(HubPairingError::KitViews)
    }
}

#[cfg(test)]
mod tests;
