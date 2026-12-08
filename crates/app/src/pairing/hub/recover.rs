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
    EpochSeconds, Fingerprint, HubRecoveries, KeyFile, KitAct, KitView, KitViewer, KitWay,
    MachineIdentifier, OsUserName, PublicKey, Recovery, RecoveryHold, SeedFile, SeedText,
    SignedMessage, SigningSeed, TypedFingerprint,
};

use super::HubPairingError;
use super::kit::RecoveryKit;
use crate::ports::{
    AgentRegistry, Clock, Identity, IdentityError, KitViews, MachineError, Random,
    RandomUnavailable, Signing, SigningError, ThisMachine,
};

/// The fewest recovery numbers a recovery onto an empty data folder leaves
/// above its own. The number is a `u32`, and a recovery at its most leaves
/// none for the next, so no later recovery could be followed and every
/// machine would pair again with a token (§16, decision 185, amended
/// 2026-12-04). The number typed from the kit is the only one known on an
/// empty data folder, so the room is counted above it; 1000 is far more
/// recoveries than a hub's life holds, and the maintainer may change it.
pub const MIN_NUMBERS_LEFT: u32 = 1000;

/// The recovery number a recovery from a kit that shows `typed` takes:
/// `typed` plus one, refused when fewer than [`MIN_NUMBERS_LEFT`] numbers
/// would stay above it.
pub fn kit_recovery_number(typed: u32) -> Result<u32, RecoverRefused> {
    let highest = u32::MAX.saturating_sub(MIN_NUMBERS_LEFT);
    typed
        .checked_add(1)
        .filter(|number| *number <= highest)
        .ok_or(RecoverRefused::NumberTooHigh {
            most: highest.saturating_sub(1),
        })
}

/// What the data folder holds, which decides how `hub-recover` checks the
/// seed (§16, decision 185, "What counts as empty").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Folder {
    /// The folder of a hub that has been used, or of a machine paired with
    /// a hub: the seed is compared with the recovery key it keeps, if any,
    /// and the kit's path is refused.
    Used,
    /// No recovery key, and nothing used: the kit's path, on which the
    /// person checks the seed's fingerprint against the kit.
    Empty,
    /// The keys of a hub that has never been used, whose recovery key's
    /// fingerprint is `recovery_key`, as when the daemon started as a hub
    /// on the new disk first: the kit's path replaces them, which the
    /// command says before it asks for the confirmation.
    Unused { recovery_key: Fingerprint },
}

/// What the person read from the Recovery Kit, for a recovery onto an
/// empty data folder: its recovery number, and the fingerprint of its
/// recovery key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KitClaim {
    pub number: u32,
    pub fingerprint: KitFingerprint,
}

/// How the person matched the seed's fingerprint with the kit's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KitFingerprint {
    /// They typed the kit's fingerprint (`--fingerprint`), which the
    /// recovery compares with the seed's key.
    Typed(TypedFingerprint),
    /// They were shown the seed's fingerprint beside the number, at a
    /// terminal, and said both match the kit.
    Confirmed,
}

/// Why `hub-recover` failed: nothing changed, but for
/// [`KeptNotFinished`](Self::KeptNotFinished).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RecoverRefused {
    /// The data folder holds no recovery key to compare the seed with, and
    /// has been used, so it doesn't take the kit's path: it is moved aside
    /// first (decision 185, "What counts as empty").
    NoRecoveryKey,
    /// The seed isn't the hub's recovery seed: `seed` is the fingerprint of
    /// the key it makes, `kept` the one of the recovery key the hub keeps.
    /// The folder has been used, so the kit's path isn't taken.
    WrongSeed {
        seed: Fingerprint,
        kept: Fingerprint,
    },
    /// The recovery number is at the most it holds.
    NumberExhausted,
    /// The hub's clock reads before 1970, which no statement can carry.
    ClockBeforeEpoch,
    /// The kit's path was asked for on a data folder that has been used:
    /// its registry or its recoveries would be lost, so it is
    /// moved aside first (decision 185, "What counts as empty").
    FolderUsed,
    /// The kit's path was asked for on a data folder holding a recovery
    /// cut short after it was kept: it was finished first, as
    /// `finish_recovery` does, so the folder is now used, and the kit
    /// that recovery made is the one to store, which `ladderback
    /// recovery-kit` shows (decision 185).
    EarlierRecoveryFinished,
    /// The fingerprint the person typed from the kit isn't the one of the
    /// recovery key the seed makes, `seed`: a mistyped seed or another
    /// kit, which would move the hub onto a chain no machine follows.
    FingerprintMismatch { seed: Fingerprint },
    /// The number typed from the kit leaves fewer than
    /// [`MIN_NUMBERS_LEFT`] recovery numbers above the recovery it makes;
    /// `most` is the highest it takes.
    NumberTooHigh { most: u32 },
    /// This machine's identifier, or the one the data folder records,
    /// couldn't be read, so nothing changed: the recovery records this
    /// machine's, so the hub's next start on it isn't in recovery mode, and
    /// asks first whether the old hub is gone when the record is another
    /// machine's (decision 137).
    MachineUnread(MachineError),
    /// The data folder records another machine than this one, and nobody
    /// said the old hub is stopped or gone ([`HubRecovery::old_hub_gone`]),
    /// so nothing changed: two hubs with one data folder would both grant
    /// (decision 137).
    OldHubNotGone,
    /// The key files, the kit's views, the signing or the randomness
    /// failed.
    Hub(HubPairingError),
    /// The recovery was kept, so the hub is recovered, but its files
    /// failed while they were put in place: the hub's next start finishes
    /// it, and `ladderback recovery-kit` then shows the new kit. This
    /// machine's identifier isn't recorded.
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

/// The recovery, on the key files of the hub's data folder, the machine
/// identifier it records and, when the folder holds a database, its
/// registry opened to read alone: it runs only while the daemon is
/// stopped.
pub struct HubRecovery {
    identity: Arc<dyn Identity>,
    signing: Arc<dyn Signing>,
    clock: Arc<dyn Clock>,
    views: Arc<dyn KitViews>,
    random: Arc<dyn Random>,
    machine: Arc<dyn ThisMachine>,
    /// The hub's registry, read to tell whether it was ever used; `None`
    /// when the data folder holds no database.
    registry: Option<Arc<dyn AgentRegistry>>,
    /// Whether the person said the old hub is stopped or gone, which a
    /// recovery on another machine than the data folder records needs, and
    /// every recovery from the kit.
    old_hub_gone: bool,
}

impl HubRecovery {
    pub fn new(
        identity: Arc<dyn Identity>,
        signing: Arc<dyn Signing>,
        clock: Arc<dyn Clock>,
        views: Arc<dyn KitViews>,
        random: Arc<dyn Random>,
        machine: Arc<dyn ThisMachine>,
    ) -> Self {
        Self {
            identity,
            signing,
            clock,
            views,
            random,
            machine,
            registry: None,
            old_hub_gone: false,
        }
    }

    /// The recovery of a data folder that holds the hub's database, whose
    /// registry `registry` reads.
    #[must_use]
    pub fn with_registry(self, registry: Arc<dyn AgentRegistry>) -> Self {
        Self {
            registry: Some(registry),
            ..self
        }
    }

    /// The recovery, once the person said the old hub is stopped or gone:
    /// on another machine than the data folder records, it goes ahead only
    /// then (decision 137).
    #[must_use]
    pub fn old_hub_gone(self) -> Self {
        Self {
            old_hub_gone: true,
            ..self
        }
    }

    /// Whether this machine is another than the one the data folder
    /// records, as a hub copied from another machine runs: the person is
    /// then asked whether the old hub is stopped or gone before the seed is
    /// read. Refused when this machine's identifier, or the one recorded,
    /// can't be read, so no seed is read and nothing changes (decision 137).
    pub fn elsewhere(&self) -> Result<bool, RecoverRefused> {
        let (here, recorded) = self.machine_check()?;
        Ok(recorded.is_some_and(|recorded| recorded != here))
    }

    /// Whether the data folder holds a recovery key to compare the seed
    /// with, or keeps a recovery whose new key becomes it once that
    /// recovery is finished. A used folder with neither, as a paired
    /// machine's, is refused before the seed is read (decision 185).
    pub async fn holds_recovery_key(&self) -> Result<bool, RecoverRefused> {
        let identity = self.identity.as_ref();
        Ok(identity.recovery_key().await?.is_some()
            || identity.recoveries().await?.last().is_some())
    }

    /// The fingerprint of the recovery key `seed` makes: the one its
    /// Recovery Kit shows, for the person to compare.
    pub fn fingerprint(&self, seed: &SigningSeed) -> Result<Fingerprint, RecoverRefused> {
        Ok(Fingerprint::of_key(&self.signing.public_key(seed)?))
    }

    /// What the data folder holds: used when it keeps a recovery, pins a
    /// hub as a paired machine's does, or its registry was ever used;
    /// otherwise empty, or the unused keys of a hub started on the new disk
    /// (decision 185, "What counts as empty").
    pub async fn folder(&self) -> Result<Folder, RecoverRefused> {
        let registry_used = match &self.registry {
            Some(registry) => registry.used().await.map_err(HubPairingError::Registry)?,
            None => false,
        };
        let identity = self.identity.as_ref();
        if registry_used
            || identity.recoveries().await?.last().is_some()
            || identity.pin().await?.is_some()
        {
            return Ok(Folder::Used);
        }
        Ok(match identity.recovery_key().await? {
            Some(key) => Folder::Unused {
                recovery_key: Fingerprint::of_key(&key),
            },
            None => Folder::Empty,
        })
    }

    /// Recovers the hub onto an empty data folder from its Recovery Kit:
    /// `seed`, and the number and fingerprint the person read from the kit
    /// in `claim`, run by `user`. Refused, changing nothing, unless the
    /// person said the old hub is stopped or gone, the folder isn't used,
    /// the fingerprint is the seed's, and the number leaves
    /// [`MIN_NUMBERS_LEFT`] above it. The recovery handover and rotation
    /// take the kit's number plus one. The recovery hold is written before
    /// the recovery is kept, so a hold that can't be written keeps nothing,
    /// and this machine's identifier is recorded last (decisions 137 and
    /// 185).
    pub async fn recover_from_kit(
        &self,
        seed: SigningSeed,
        claim: KitClaim,
        user: OsUserName,
    ) -> Result<Recovered, RecoverRefused> {
        if !self.old_hub_gone {
            return Err(RecoverRefused::OldHubNotGone);
        }
        let (here, recorded) = self.machine_check()?;
        let identity = self.identity.as_ref();
        let finished = finish_recovery(identity, self.signing.as_ref()).await?;
        if self.folder().await? == Folder::Used {
            // Finishing the earlier recovery changed the folder, so it
            // can't say nothing changed.
            return Err(match finished {
                Finished::Changed => RecoverRefused::EarlierRecoveryFinished,
                Finished::Nothing => RecoverRefused::FolderUsed,
            });
        }
        let old_recovery_key = self.signing.public_key(&seed)?;
        if let KitFingerprint::Typed(typed) = &claim.fingerprint {
            let made = Fingerprint::of_key(&old_recovery_key);
            if !made.is(typed) {
                return Err(RecoverRefused::FingerprintMismatch { seed: made });
            }
        }
        let number = kit_recovery_number(claim.number)?;
        let now = self.clock.now();
        let signed = self.sign(seed, old_recovery_key, number, now)?;
        // The keys an unused hub made signed nothing a machine holds.
        let kept_recoveries = HubRecoveries::default()
            .with(signed.recovery.clone(), None)
            .map_err(|_| IdentityError::Damaged {
                file: KeyFile::HubRecoveries,
            })?;
        self.record_view(now, user).await?;
        self.stage(&signed).await?;
        // The hold before the recovery is kept: a recovery the hub could
        // serve without it would grant while the dead hub's leases still
        // run (I1). One cut short between the two only delays grants.
        identity
            .write_recovery_hold(&RecoveryHold::new(now))
            .await?;
        identity.write_recoveries(&kept_recoveries).await?;
        let kit = self.finish(signed, now).await?;
        Ok(Recovered {
            kit,
            replaced_hub_key_known: false,
            machine: self.record(&here, recorded.as_ref()),
        })
    }

    /// Recovers the hub with `seed`, run by `user`, and answers the new
    /// Recovery Kit, whose view is recorded before anything changes, as
    /// `ladderback recovery-kit` records one. A seed that isn't the hub's
    /// recovery seed changes nothing. This machine's identifier and the
    /// one recorded are read before anything changes; on another machine
    /// than the record's, nothing changes unless the person said the old
    /// hub is gone. This machine's is recorded only once the recovery is
    /// kept and its files are in place, so a recovery cut short leaves a
    /// hub copied from another machine in recovery mode, never one that
    /// records this machine with no recovery handover (decision 137).
    pub async fn recover(
        &self,
        seed: SigningSeed,
        user: OsUserName,
    ) -> Result<Recovered, RecoverRefused> {
        let (here, recorded) = self.machine_check()?;
        if recorded.as_ref().is_some_and(|recorded| *recorded != here) && !self.old_hub_gone {
            return Err(RecoverRefused::OldHubNotGone);
        }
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
        let signed = self.sign(seed, old_recovery_key, number, now)?;
        let old_hub_key = self.replaced_hub_key().await?;
        // A recovery after another replaced the key that one handed over
        // to, which the hub knows without reading `hub-key`.
        let replaced_hub_key_known = old_hub_key.is_some() || recoveries.last().is_some();
        // The recovery key the hub keeps is the last recovery's new one,
        // once [`finish_recovery`] has run, so the recovery follows.
        let kept_recoveries = recoveries
            .with(signed.recovery.clone(), old_hub_key)
            .map_err(|_| IdentityError::Damaged {
                file: KeyFile::HubRecoveries,
            })?;
        self.record_view(now, user).await?;
        self.stage(&signed).await?;
        identity.write_recoveries(&kept_recoveries).await?;
        let kit = self.finish(signed, now).await?;
        Ok(Recovered {
            kit,
            replaced_hub_key_known,
            machine: self.record(&here, recorded.as_ref()),
        })
    }

    /// Makes the new hub key and recovery key, and signs with `seed`, the
    /// recovery key `old_recovery_key`, the recovery handover and rotation
    /// to them under `number` at `now`. The seed is dropped once used.
    fn sign(
        &self,
        seed: SigningSeed,
        old_recovery_key: PublicKey,
        number: u32,
        now: Timestamp,
    ) -> Result<Signed, RecoverRefused> {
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
        Ok(Signed {
            recovery,
            hub_seed,
            recovery_seed,
        })
    }

    /// Records the view of the new kit by `user` at `now`, before anything
    /// changes, as `ladderback recovery-kit` records one.
    async fn record_view(&self, now: Timestamp, user: OsUserName) -> Result<(), RecoverRefused> {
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
        Ok(())
    }

    /// Stages the new seeds of `signed` beside their files.
    async fn stage(&self, signed: &Signed) -> Result<(), RecoverRefused> {
        let identity = self.identity.as_ref();
        identity
            .stage_seed(SeedFile::HubKey, &signed.hub_seed)
            .await?;
        identity
            .stage_seed(SeedFile::RecoverySeed, &signed.recovery_seed)
            .await?;
        Ok(())
    }

    /// Puts the seeds of the recovery just kept in place, and answers its
    /// new kit.
    async fn finish(&self, signed: Signed, now: Timestamp) -> Result<RecoveryKit, RecoverRefused> {
        let recovery = signed.recovery;
        let made_at = finish_kept(self.identity.as_ref(), recovery.new_recovery_key)
            .await
            .map_err(RecoverRefused::KeptNotFinished)?;
        Ok(RecoveryKit {
            seed: SeedText::of(&signed.recovery_seed),
            recovery_key: Fingerprint::of_key(&recovery.new_recovery_key),
            hub_key: Fingerprint::of_key(&recovery.new_hub_key),
            made_at: made_at.unwrap_or(now),
            recovery_number: recovery.number,
        })
    }

    /// The identifier the operating system gives this machine, and the
    /// one the data folder records, if any.
    fn machine_check(
        &self,
    ) -> Result<(MachineIdentifier, Option<MachineIdentifier>), RecoverRefused> {
        let here = self
            .machine
            .identifier()
            .map_err(RecoverRefused::MachineUnread)?;
        let recorded = self
            .machine
            .recorded()
            .map_err(RecoverRefused::MachineUnread)?;
        Ok((here, recorded))
    }

    /// Records `here` as this hub's machine, once its recovery is done,
    /// where the data folder recorded `recorded` before it began.
    fn record(
        &self,
        here: &MachineIdentifier,
        recorded: Option<&MachineIdentifier>,
    ) -> MachineRecorded {
        if recorded == Some(here) {
            return MachineRecorded::Already;
        }
        match self.machine.record(here) {
            Ok(()) => MachineRecorded::Recorded,
            Err(error) => MachineRecorded::Failed(error),
        }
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

/// A recovery done: its new Recovery Kit, whether the hub knows the hub
/// key it replaced, and whether it recorded this machine's identifier.
/// When it doesn't know the key, the floors that key signed prove nothing,
/// and each holder waits out its lease (#2005).
#[derive(Debug)]
pub struct Recovered {
    pub kit: RecoveryKit,
    pub replaced_hub_key_known: bool,
    pub machine: MachineRecorded,
}

/// A recovery signed but not yet kept, and the seeds of the keys it hands
/// over to.
struct Signed {
    recovery: Recovery,
    hub_seed: SigningSeed,
    recovery_seed: SigningSeed,
}

/// What became of this machine's identifier once the recovery was done
/// (decision 137).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MachineRecorded {
    /// The data folder already recorded it: the hub was on this machine.
    Already,
    /// The data folder recorded another machine's, or none, and records
    /// this one's now: a hub copied from another machine is no longer in
    /// recovery mode from its next start.
    Recorded,
    /// It couldn't be recorded: the hub's next start, when the data folder
    /// records another machine's, is still in recovery mode.
    Failed(MachineError),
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
/// from one cut short before it was made, and is deleted. Answers whether
/// the kept recovery's seeds or recovery key were put in place.
pub(super) async fn finish_recovery(
    identity: &dyn Identity,
    signing: &dyn Signing,
) -> Result<Finished, HubPairingError> {
    let mut finished = Finished::Nothing;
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
            finished = Finished::Changed;
        } else {
            identity.discard_staged_seed(file).await?;
        }
    }
    if let Some(last) = last
        && identity.recovery_key().await? != Some(last.new_recovery_key)
    {
        identity.replace_recovery_key(last.new_recovery_key).await?;
        finished = Finished::Changed;
    }
    Ok(finished)
}

/// Whether [`finish_recovery`] put a kept recovery's files in place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Finished {
    /// A staged seed or the recovery key was put in place.
    Changed,
    /// Nothing was left to finish, or only a seed staged for no recovery
    /// kept was deleted.
    Nothing,
}

#[cfg(test)]
mod tests;
