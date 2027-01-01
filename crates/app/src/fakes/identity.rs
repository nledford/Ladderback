use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use async_trait::async_trait;
use domain::Timestamp;
use domain::fleet::{
    ConnectionCounter, HubPin, HubRecoveries, PublicKey, RecoveryHold, SeedFile, SigningSeed,
    TlsKey,
};

use crate::ports::{Attempt, Identity, IdentityError};

/// Key files kept in memory, as the data folder would keep them: a key once
/// kept is never replaced, and one attempt holds the counter at a time.
#[derive(Debug, Default)]
pub struct InMemoryIdentity {
    kept: Mutex<Kept>,
    /// Whether an attempt holds the counter's lock.
    attempting: Arc<AtomicBool>,
    /// Why every read of a seed fails, for a data folder that can't be
    /// read.
    unreadable: Option<IdentityError>,
}

#[derive(Debug, Default)]
struct Kept {
    seeds: HashMap<SeedFile, SigningSeed>,
    /// When the recovery seed was kept, while it is.
    recovery_made: Option<Timestamp>,
    /// The time a seed kept from now on is kept at, as a file's time
    /// would say.
    now: Option<Timestamp>,
    recovery_key: Option<PublicKey>,
    tls_key: Option<TlsKey>,
    pin: Option<HubPin>,
    counter: ConnectionCounter,
    /// What deleting the recovery seed fails with, while it does.
    forget_refused: Option<IdentityError>,
    /// The seeds staged beside their files.
    staged: HashMap<SeedFile, SigningSeed>,
    recoveries: HubRecoveries,
    /// What putting a staged seed in place fails with, while it does: a
    /// recovery cut short there.
    promote_refused: Option<IdentityError>,
    /// What reading `hub-recoveries` fails with, while it does, once the
    /// reads still let through are spent.
    recoveries_refused: Option<(usize, IdentityError)>,
    /// What reading one seed fails with, while it does.
    seed_refused: Option<(SeedFile, IdentityError)>,
    /// The recovery hold, when there is one.
    hold: Option<RecoveryHold>,
    /// What reading the recovery hold fails with, while it does: a file
    /// that is there but can't be read, or isn't a hold.
    hold_refused: Option<IdentityError>,
    /// What writing the pin fails with, while it does.
    pin_write_refused: Option<IdentityError>,
    /// What happens as the pin is written, before it is kept: time passing,
    /// as on a drive that stalls, and what runs meanwhile.
    before_pin_write: Option<Arc<dyn BeforePinWrite>>,
}

/// What runs as the pin is written, before it is kept.
pub trait BeforePinWrite: Send + Sync + std::fmt::Debug {
    fn run(&self);
}

/// The counter's lock, let go when the attempt that holds it is dropped.
struct Held(Arc<AtomicBool>);

impl Drop for Held {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

impl InMemoryIdentity {
    /// Key files whose counter stands at `counter`, as a data folder copied
    /// after that many attempts would.
    pub fn with_counter(counter: ConnectionCounter) -> Self {
        let identity = Self::default();
        identity.kept().counter = counter;
        identity
    }

    /// Key files holding `pin` already, as a data folder that paired before
    /// consent was kept would.
    pub fn with_pin(pin: HubPin) -> Self {
        let identity = Self::default();
        identity.kept().pin = Some(pin);
        identity
    }

    /// Key files that can't be read: every seed's read fails with `error`.
    pub fn unreadable(error: IdentityError) -> Self {
        Self {
            unreadable: Some(error),
            ..Self::default()
        }
    }

    /// A seed kept from now on is kept at `now`, as its file's time would
    /// say; before this is called, at the Unix epoch.
    pub fn keeps_at(&self, now: Timestamp) {
        self.kept().now = Some(now);
    }

    /// Deleting the recovery seed fails with `error` from now on, or,
    /// with `None`, succeeds again.
    pub fn refuse_forget(&self, error: Option<IdentityError>) {
        self.kept().forget_refused = error;
    }

    /// Putting a staged seed in place fails with `error` from now on, or,
    /// with `None`, succeeds again.
    pub fn refuse_promote(&self, error: Option<IdentityError>) {
        self.kept().promote_refused = error;
    }

    /// Reading the recoveries kept fails with `error` once `after` more
    /// reads have succeeded, or, with `None`, succeeds again.
    pub fn refuse_recoveries(&self, refused: Option<(usize, IdentityError)>) {
        self.kept().recoveries_refused = refused;
    }

    /// Reading the seed of `file` fails with `error` from now on, or, with
    /// `None`, succeeds again.
    pub fn refuse_seed(&self, file: SeedFile, error: Option<IdentityError>) {
        self.kept().seed_refused = error.map(|error| (file, error));
    }

    /// Reading and writing the recovery hold fail with `error` from now on,
    /// as a file that is there but can't be read or written does, or, with
    /// `None`, succeed again.
    pub fn refuse_hold(&self, error: Option<IdentityError>) {
        self.kept().hold_refused = error;
    }

    /// Runs `hook` as each pin is written, before it is kept, the identity's
    /// own lock not held.
    pub fn before_pin_write(&self, hook: Arc<dyn BeforePinWrite>) {
        self.kept().before_pin_write = Some(hook);
    }

    /// Writing the pin fails with `error` from now on, or, with `None`,
    /// succeeds again.
    pub fn refuse_pin_write(&self, error: Option<IdentityError>) {
        self.kept().pin_write_refused = error;
    }

    /// The seed of `file` is gone, as a lost key's file is.
    pub fn lose_seed(&self, file: SeedFile) {
        self.kept().seeds.remove(&file);
    }

    fn kept(&self) -> std::sync::MutexGuard<'_, Kept> {
        self.kept.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[async_trait]
impl Identity for InMemoryIdentity {
    async fn seed(&self, file: SeedFile) -> Result<Option<SigningSeed>, IdentityError> {
        if let Some(error) = &self.unreadable {
            return Err(error.clone());
        }
        let kept = self.kept();
        if let Some((refused, error)) = &kept.seed_refused
            && *refused == file
        {
            return Err(error.clone());
        }
        Ok(kept.seeds.get(&file).cloned())
    }

    async fn keep_seed(
        &self,
        file: SeedFile,
        seed: SigningSeed,
    ) -> Result<SigningSeed, IdentityError> {
        let mut kept = self.kept();
        if file == SeedFile::RecoverySeed && !kept.seeds.contains_key(&file) {
            kept.recovery_made = Some(kept.now.unwrap_or(Timestamp::UNIX_EPOCH));
        }
        Ok(kept.seeds.entry(file).or_insert(seed).clone())
    }

    async fn forget_recovery_seed(&self) -> Result<(), IdentityError> {
        let mut kept = self.kept();
        if let Some(error) = &kept.forget_refused {
            return Err(error.clone());
        }
        kept.seeds.remove(&SeedFile::RecoverySeed);
        kept.recovery_made = None;
        Ok(())
    }

    async fn recovery_seed_made(&self) -> Result<Option<Timestamp>, IdentityError> {
        if let Some(error) = &self.unreadable {
            return Err(error.clone());
        }
        Ok(self.kept().recovery_made)
    }

    async fn renew_agent_key(&self, seed: SigningSeed) -> Result<(), IdentityError> {
        self.kept().seeds.insert(SeedFile::AgentKey, seed);
        Ok(())
    }

    async fn recovery_key(&self) -> Result<Option<PublicKey>, IdentityError> {
        Ok(self.kept().recovery_key)
    }

    async fn keep_recovery_key(&self, key: PublicKey) -> Result<PublicKey, IdentityError> {
        Ok(*self.kept().recovery_key.get_or_insert(key))
    }

    async fn tls_key(&self) -> Result<Option<TlsKey>, IdentityError> {
        Ok(self.kept().tls_key.clone())
    }

    async fn keep_tls_key(&self, key: TlsKey) -> Result<TlsKey, IdentityError> {
        Ok(self.kept().tls_key.get_or_insert(key).clone())
    }

    async fn pin(&self) -> Result<Option<HubPin>, IdentityError> {
        if let Some(error) = &self.unreadable {
            return Err(error.clone());
        }
        Ok(self.kept().pin.clone())
    }

    async fn write_pin(&self, pin: &HubPin) -> Result<(), IdentityError> {
        let hook = self.kept().before_pin_write.clone();
        if let Some(hook) = hook {
            hook.run();
        }
        let mut kept = self.kept();
        if let Some(error) = &kept.pin_write_refused {
            return Err(error.clone());
        }
        kept.pin = Some(pin.clone());
        Ok(())
    }

    async fn forget_pin(&self) -> Result<(), IdentityError> {
        self.kept().pin = None;
        Ok(())
    }

    async fn begin_attempt(&self) -> Result<Attempt, IdentityError> {
        if self.attempting.swap(true, Ordering::SeqCst) {
            return Err(IdentityError::AttemptInFlight);
        }
        let held = Held(Arc::clone(&self.attempting));
        let mut kept = self.kept();
        let counter = kept.counter.next().ok_or(IdentityError::CounterExhausted)?;
        kept.counter = counter;
        Ok(Attempt::new(counter, Box::new(held)))
    }

    async fn recoveries(&self) -> Result<HubRecoveries, IdentityError> {
        let mut kept = self.kept();
        match &mut kept.recoveries_refused {
            Some((0, error)) => return Err(error.clone()),
            Some((after, _)) => *after -= 1,
            None => {}
        }
        Ok(kept.recoveries.clone())
    }

    async fn write_recoveries(&self, recoveries: &HubRecoveries) -> Result<(), IdentityError> {
        self.kept().recoveries = recoveries.clone();
        Ok(())
    }

    async fn stage_seed(&self, file: SeedFile, seed: &SigningSeed) -> Result<(), IdentityError> {
        self.kept().staged.insert(file, seed.clone());
        Ok(())
    }

    async fn staged_seed(&self, file: SeedFile) -> Result<Option<SigningSeed>, IdentityError> {
        Ok(self.kept().staged.get(&file).cloned())
    }

    async fn promote_seed(&self, file: SeedFile) -> Result<(), IdentityError> {
        let mut kept = self.kept();
        if let Some(error) = &kept.promote_refused {
            return Err(error.clone());
        }
        if let Some(seed) = kept.staged.remove(&file) {
            if file == SeedFile::RecoverySeed {
                kept.recovery_made = Some(kept.now.unwrap_or(Timestamp::UNIX_EPOCH));
            }
            kept.seeds.insert(file, seed);
        }
        Ok(())
    }

    async fn discard_staged_seed(&self, file: SeedFile) -> Result<(), IdentityError> {
        self.kept().staged.remove(&file);
        Ok(())
    }

    async fn replace_recovery_key(&self, key: PublicKey) -> Result<(), IdentityError> {
        self.kept().recovery_key = Some(key);
        Ok(())
    }

    async fn recovery_hold(&self) -> Result<Option<RecoveryHold>, IdentityError> {
        let kept = self.kept();
        match &kept.hold_refused {
            Some(error) => Err(error.clone()),
            None => Ok(kept.hold),
        }
    }

    async fn write_recovery_hold(&self, hold: &RecoveryHold) -> Result<(), IdentityError> {
        let mut kept = self.kept();
        if let Some(error) = &kept.hold_refused {
            return Err(error.clone());
        }
        kept.hold = Some(*hold);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_counter_at_the_most_it_holds_starts_no_attempt() {
        let identity = InMemoryIdentity::with_counter(ConnectionCounter::new(u64::MAX - 1));
        let last = identity.begin_attempt().await.unwrap();
        assert_eq!(last.counter(), ConnectionCounter::new(u64::MAX));
        drop(last);
        assert_eq!(
            identity.begin_attempt().await.unwrap_err(),
            IdentityError::CounterExhausted
        );
        assert_eq!(
            identity.begin_attempt().await.unwrap_err(),
            IdentityError::CounterExhausted,
            "a refused attempt holds no lock"
        );
    }
}
