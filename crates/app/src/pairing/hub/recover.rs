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
//! kept never happened, and one cut short after is finished before
//! anything reads the hub's keys: at its next start, by `pairing-token`,
//! `recovery-kit` or the next `hub-recover` ([`finish_recovery`]).

use std::sync::Arc;

use domain::Timestamp;
use domain::fleet::{
    EpochSeconds, Fingerprint, KeyFile, KitAct, KitView, KitViewer, KitWay, OsUserName, PublicKey,
    Recovery, SeedFile, SeedText, SignedMessage, SigningSeed,
};

use super::HubPairingError;
use super::kit::RecoveryKit;
use crate::ports::{
    Clock, Identity, IdentityError, KitViews, Random, RandomUnavailable, Signing, SigningError,
};

/// Why `hub-recover` failed: nothing changed, but for
/// [`KeptNotFinished`](Self::KeptNotFinished).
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
        Ok(Fingerprint::of_key(&self.signing.public_key(seed)?))
    }

    /// Recovers the hub with `seed`, run by `user`, and answers the new
    /// Recovery Kit, whose view is recorded before anything changes, as
    /// `ladderback recovery-kit` records one. A seed that isn't the hub's
    /// recovery seed changes nothing.
    pub async fn recover(
        &self,
        seed: SigningSeed,
        user: OsUserName,
    ) -> Result<Recovered, RecoverRefused> {
        let identity = self.identity.as_ref();
        finish_recovery(identity, self.signing.as_ref()).await?;
        let kept = identity
            .recovery_key()
            .await?
            .ok_or(RecoverRefused::NoRecoveryKey)?;
        let old_recovery_key = self.signing.public_key(&seed)?;
        if old_recovery_key != kept {
            return Err(RecoverRefused::WrongSeed {
                seed: Fingerprint::of_key(&old_recovery_key),
                kept: Fingerprint::of_key(&kept),
            });
        }
        let recoveries = identity.recoveries().await?;
        let number = recoveries
            .next_number()
            .ok_or(RecoverRefused::NumberExhausted)?;
        let now = self.clock.now();
        let made_at = EpochSeconds::from_timestamp(now).ok_or(RecoverRefused::ClockBeforeEpoch)?;
        let hub_seed = SigningSeed::from_bytes(self.random.token()?);
        let recovery_seed = SigningSeed::from_bytes(self.random.token()?);
        let new_hub_key = self.signing.public_key(&hub_seed)?;
        let new_recovery_key = self.signing.public_key(&recovery_seed)?;
        let handover = SignedMessage::RecoveryHandover {
            recovery_key: old_recovery_key,
            new_hub_key,
            recovery_number: number,
            made_at,
        };
        let rotation = SignedMessage::RecoveryRotation {
            old_recovery_key,
            new_recovery_key,
            recovery_number: number,
            made_at,
        };
        let recovery = Recovery {
            number,
            made_at,
            old_recovery_key,
            new_recovery_key,
            new_hub_key,
            handover_signature: self.signing.sign(&seed, &handover.to_bytes())?,
            rotation_signature: self.signing.sign(&seed, &rotation.to_bytes())?,
        };
        drop(seed);
        let old_hub_key = self.replaced_hub_key().await?;
        // A recovery after another replaced the key that one handed over
        // to, which the hub knows without reading `hub-key`.
        let replaced_hub_key_known = old_hub_key.is_some() || recoveries.last().is_some();
        // The recovery key the hub keeps is the last recovery's new one,
        // once [`finish_recovery`] has run, so the recovery follows.
        let kept_recoveries =
            recoveries
                .with(recovery, old_hub_key)
                .map_err(|_| IdentityError::Damaged {
                    file: KeyFile::HubRecoveries,
                })?;
        self.views
            .record(KitView {
                act: KitAct::Viewed,
                way: KitWay::Command,
                at: now,
                viewer: KitViewer::OsUser(user),
                peer: None,
            })
            .await
            .map_err(HubPairingError::KitViews)?;
        identity.stage_seed(SeedFile::HubKey, &hub_seed).await?;
        identity
            .stage_seed(SeedFile::RecoverySeed, &recovery_seed)
            .await?;
        identity.write_recoveries(&kept_recoveries).await?;
        let made_at = finish_kept(identity, new_recovery_key)
            .await
            .map_err(RecoverRefused::KeptNotFinished)?;
        Ok(Recovered {
            kit: RecoveryKit {
                seed: SeedText::of(&recovery_seed),
                recovery_key: Fingerprint::of_key(&new_recovery_key),
                hub_key: Fingerprint::of_key(&new_hub_key),
                made_at: made_at.unwrap_or(now),
                recovery_number: number,
            },
            replaced_hub_key_known,
        })
    }

    /// The public half of the hub key this recovery replaces, so the
    /// floors it signed still prove a lease for a while (decision 194);
    /// `None` when `hub-key` is gone, damaged or exposed, as on a lost or
    /// leaked key, which is what recovery is for and mustn't stop it. A
    /// read the operating system refused is refused before anything
    /// changes, so the person can try again.
    async fn replaced_hub_key(&self) -> Result<Option<PublicKey>, RecoverRefused> {
        match self.identity.seed(SeedFile::HubKey).await {
            Ok(Some(seed)) => Ok(Some(self.signing.public_key(&seed)?)),
            Ok(None) | Err(IdentityError::Damaged { .. } | IdentityError::Exposed { .. }) => {
                Ok(None)
            }
            Err(error) => Err(error.into()),
        }
    }
}

/// A recovery done: its new Recovery Kit, and whether the hub knows the
/// hub key it replaced. When it doesn't, the floors that key signed prove
/// nothing, and each holder waits out its lease (#2005).
#[derive(Debug)]
pub struct Recovered {
    pub kit: RecoveryKit,
    pub replaced_hub_key_known: bool,
}

/// Puts the seeds of the recovery just kept in place and its new recovery
/// key, and answers when its recovery seed was made.
async fn finish_kept(
    identity: &dyn Identity,
    new_recovery_key: PublicKey,
) -> Result<Option<Timestamp>, HubPairingError> {
    identity.promote_seed(SeedFile::HubKey).await?;
    identity.promote_seed(SeedFile::RecoverySeed).await?;
    identity.replace_recovery_key(new_recovery_key).await?;
    Ok(identity.recovery_seed_made().await?)
}

/// Finishes a recovery cut short after it was kept: each seed staged for
/// the last recovery kept takes its file's place, and the recovery key
/// becomes that recovery's new one. A seed staged for no recovery kept is
/// from one cut short before it was made, and is deleted.
pub(super) async fn finish_recovery(
    identity: &dyn Identity,
    signing: &dyn Signing,
) -> Result<(), HubPairingError> {
    let recoveries = identity.recoveries().await?;
    let last = recoveries.last();
    for (file, made) in [
        (SeedFile::HubKey, last.map(|recovery| recovery.new_hub_key)),
        (
            SeedFile::RecoverySeed,
            last.map(|recovery| recovery.new_recovery_key),
        ),
    ] {
        let Some(staged) = identity.staged_seed(file).await? else {
            continue;
        };
        if Some(signing.public_key(&staged)?) == made {
            identity.promote_seed(file).await?;
        } else {
            identity.discard_staged_seed(file).await?;
        }
    }
    if let Some(last) = last
        && identity.recovery_key().await? != Some(last.new_recovery_key)
    {
        identity.replace_recovery_key(last.new_recovery_key).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
