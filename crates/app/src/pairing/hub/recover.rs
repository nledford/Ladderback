//! `ladderback hub-recover` on the hub's machine (§16, decisions 120,
//! "Rotation, recovery and the handover chain", and 137, "Recovery is the
//! move when the old hub is gone"; #1468): the hub moved to a new hub key
//! and a new recovery key with the recovery seed, after its key leaked or
//! was lost. The seed's key is compared with the recovery key the hub keeps
//! before anything changes, so a mistyped seed can't move the hub onto a
//! chain no machine follows. The old recovery key then signs a
//! `recovery-handover` to the new hub key and a `recovery-rotation` to the
//! new recovery key, under the next recovery number, and the hub keeps the
//! two in `hub-recoveries`. The old seed is forgotten, never stored; the
//! new one waits in `hub-recovery-seed` for the person to confirm its kit.
//!
//! The order is crash-safe, as decision 120 fixes a rotation's: both new
//! seeds are staged beside their files, then the recovery is kept, which
//! is the moment it is made, then each staged seed takes its file's place
//! and the recovery key is replaced. A recovery cut short before it was
//! kept never happened, and one cut short after is finished at the hub's
//! next start or the next `hub-recover` ([`finish_recovery`]).

use std::sync::Arc;

use domain::fleet::{
    EpochSeconds, Fingerprint, KeyFile, KitAct, KitView, KitViewer, KitWay, OsUserName, Recovery,
    SeedFile, SeedText, SignedMessage, SigningSeed,
};

use super::HubPairingError;
use super::kit::RecoveryKit;
use crate::ports::{
    Clock, Identity, IdentityError, KitViews, Random, RandomUnavailable, Signing, SigningError,
};

/// Why the hub wasn't recovered: nothing changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RecoverRefused {
    /// The data folder holds no recovery key to compare the seed with: the
    /// machine isn't a hub, or its data folder is empty (decision 185's
    /// recovery onto an empty disk isn't built).
    NoRecoveryKey,
    /// The seed isn't the hub's recovery seed: `seed` is the fingerprint of
    /// the key it makes, `kept` the one of the recovery key the hub keeps.
    WrongSeed {
        seed: Fingerprint,
        kept: Fingerprint,
    },
    /// The recovery number is at the most it holds.
    NumberExhausted,
    /// The hub's clock reads before 1970, which no statement can carry.
    ClockBeforeEpoch,
    /// The key files, the kit's views, the signing or the randomness
    /// failed.
    Hub(HubPairingError),
    /// The recovery was kept, so the hub is recovered, but its files
    /// failed while they were put in place: the hub's next start finishes
    /// it, and `ladderback recovery-kit` then shows the new kit.
    KeptNotFinished(HubPairingError),
}

impl From<HubPairingError> for RecoverRefused {
    fn from(error: HubPairingError) -> Self {
        Self::Hub(error)
    }
}

impl From<IdentityError> for RecoverRefused {
    fn from(error: IdentityError) -> Self {
        Self::Hub(HubPairingError::Identity(error))
    }
}

impl From<SigningError> for RecoverRefused {
    fn from(error: SigningError) -> Self {
        Self::Hub(HubPairingError::Signing(error))
    }
}

impl From<RandomUnavailable> for RecoverRefused {
    fn from(error: RandomUnavailable) -> Self {
        Self::Hub(HubPairingError::Random(error))
    }
}

/// The recovery, on the key files of the hub's data folder alone: it
/// opens no database, and runs only while the daemon is stopped.
pub struct HubRecovery {
    identity: Arc<dyn Identity>,
    signing: Arc<dyn Signing>,
    clock: Arc<dyn Clock>,
    views: Arc<dyn KitViews>,
    random: Arc<dyn Random>,
}

impl HubRecovery {
    pub fn new(
        identity: Arc<dyn Identity>,
        signing: Arc<dyn Signing>,
        clock: Arc<dyn Clock>,
        views: Arc<dyn KitViews>,
        random: Arc<dyn Random>,
    ) -> Self {
        Self {
            identity,
            signing,
            clock,
            views,
            random,
        }
    }

    /// The fingerprint of the recovery key `seed` makes: the one its
    /// Recovery Kit shows, for the person to compare.
    pub fn fingerprint(&self, seed: &SigningSeed) -> Result<Fingerprint, RecoverRefused> {
        todo!()
    }

    /// Recovers the hub with `seed`, run by `user`, and answers the new
    /// Recovery Kit, whose view is recorded before anything changes, as
    /// `ladderback recovery-kit` records one. A seed that isn't the hub's
    /// recovery seed changes nothing.
    pub async fn recover(
        &self,
        seed: SigningSeed,
        user: OsUserName,
    ) -> Result<RecoveryKit, RecoverRefused> {
        todo!()
    }
}

/// Finishes a recovery cut short after it was kept: each seed staged for
/// the last recovery kept takes its file's place, and the recovery key
/// becomes that recovery's new one. A seed staged for no recovery kept is
/// from one cut short before it was made, and is deleted.
pub(super) async fn finish_recovery(
    identity: &dyn Identity,
    signing: &dyn Signing,
) -> Result<(), HubPairingError> {
        todo!()
    }

#[cfg(test)]
mod tests;
