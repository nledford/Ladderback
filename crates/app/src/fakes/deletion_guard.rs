//! A [`DeletionGuard`] in memory.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use async_trait::async_trait;
use domain::OperationId;
use domain::fleet::{
    DeletionMarker, PairBlocked, PairingAttempt, PairingAttemptId, PairingUnderway,
    decide_deletion, decide_pairing_start, decide_pin,
};

use crate::ports::{DeletionGuard, PinHold, StoreError};

/// The markers of the prunes that are deleting, in memory, for use-case
/// tests and acceptance scenarios: one instance stands for one database,
/// so a use case built again on it stands for one after a restart.
#[derive(Debug, Default)]
pub struct InMemoryDeletionGuard {
    markers: Mutex<Vec<DeletionMarker>>,
    /// What every call fails with, while it is set.
    failing: Mutex<Option<StoreError>>,
    /// The deletion holds there are, by prune. A marker counts while its
    /// hold is held or can't be opened; one with no hold doesn't.
    holds: Mutex<HashMap<OperationId, Hold>>,
    /// The pairing attempt kept, if any. Read and written only under the
    /// markers' lock, as one transaction.
    attempt: Mutex<Option<PairingAttempt>>,
    /// Whether a pin hold is held: no deletion is begun meanwhile.
    pinning: Arc<AtomicBool>,
}

/// A pin hold on the fake: it lets go when released or dropped.
struct FakePinHold(Arc<AtomicBool>);

#[async_trait]
impl PinHold for FakePinHold {
    async fn release(self: Box<Self>) {}
}

impl Drop for FakePinHold {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

/// A prune's deletion hold, as the store finds it on disk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hold {
    /// Its worker holds it.
    Held,
    /// Its worker exited.
    LetGo,
    /// It is there but can't be opened.
    Unopenable,
}

impl InMemoryDeletionGuard {
    /// Every call from now on fails with `error`, as on a database that
    /// can't be read or written.
    pub fn fail(&self, error: StoreError) {
        *self.failing.lock().unwrap_or_else(PoisonError::into_inner) = Some(error);
    }

    /// Every marker kept, those whose worker let go of its hold too: what
    /// a drop has left.
    pub fn kept(&self) -> Vec<DeletionMarker> {
        self.markers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// The worker of the prune `operation` takes its deletion hold, as it
    /// does before it asks to delete.
    pub fn hold(&self, operation: OperationId) {
        self.holds().insert(operation, Hold::Held);
    }

    /// The worker of the prune `operation` let go of its deletion hold:
    /// it exited.
    pub fn release(&self, operation: OperationId) {
        self.holds().insert(operation, Hold::LetGo);
    }

    /// The deletion hold of the prune `operation` is there, but can't be
    /// opened.
    pub fn unopenable(&self, operation: OperationId) {
        self.holds().insert(operation, Hold::Unopenable);
    }

    fn attempt(&self) -> MutexGuard<'_, Option<PairingAttempt>> {
        self.attempt.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn holds(&self) -> MutexGuard<'_, HashMap<OperationId, Hold>> {
        self.holds.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether no worker of the prune `operation` can be deleting: its
    /// hold is free, or gone.
    fn let_go(&self, operation: OperationId) -> bool {
        !matches!(
            self.holds().get(&operation),
            Some(Hold::Held | Hold::Unopenable)
        )
    }

    /// The markers, or the error a test set.
    fn markers(&self) -> Result<MutexGuard<'_, Vec<DeletionMarker>>, StoreError> {
        if let Some(error) = self
            .failing
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
        {
            return Err(error);
        }
        Ok(self.markers.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

#[async_trait]
impl DeletionGuard for InMemoryDeletionGuard {
    async fn begin_deletion(
        &self,
        marker: &DeletionMarker,
    ) -> Result<Result<(), PairingUnderway>, StoreError> {
        let mut markers = self.markers()?;
        if self.pinning.load(Ordering::SeqCst) {
            return Err(StoreError::Unavailable {
                detail: "database is locked: a pairing is writing its pin".to_owned(),
            });
        }
        if let Err(underway) = decide_deletion(self.attempt().as_ref(), marker.since) {
            return Ok(Err(underway));
        }
        if !markers
            .iter()
            .any(|kept| kept.operation == marker.operation)
        {
            markers.push(marker.clone());
        }
        Ok(Ok(()))
    }

    async fn end_deletion(&self, operation: OperationId) -> Result<(), StoreError> {
        self.markers()?.retain(|kept| kept.operation != operation);
        Ok(())
    }

    async fn deleting(&self) -> Result<Vec<DeletionMarker>, StoreError> {
        let mut markers = self.markers()?.clone();
        markers.retain(|marker| !self.let_go(marker.operation));
        markers.sort_by_key(|marker| (marker.since, marker.operation));
        Ok(markers)
    }

    async fn drop_markers(&self) -> Result<u64, StoreError> {
        let mut markers = self.markers()?;
        let before = markers.len();
        markers.retain(|marker| !self.let_go(marker.operation));
        let dropped = before.saturating_sub(markers.len());
        Ok(u64::try_from(dropped).unwrap_or(u64::MAX))
    }

    async fn begin_pairing(
        &self,
        attempt: &PairingAttempt,
    ) -> Result<Result<(), PairBlocked>, StoreError> {
        let markers = self.markers()?;
        let counting: Vec<DeletionMarker> = markers
            .iter()
            .filter(|marker| !self.let_go(marker.operation))
            .cloned()
            .collect();
        let mut kept = self.attempt();
        if let Err(blocked) =
            decide_pairing_start(&counting, kept.as_ref(), attempt.holder, attempt.renewed)
        {
            return Ok(Err(blocked));
        }
        *kept = Some(*attempt);
        Ok(Ok(()))
    }

    async fn end_pairing(&self, holder: PairingAttemptId) -> Result<(), StoreError> {
        let _markers = self.markers()?;
        let mut kept = self.attempt();
        if kept.is_some_and(|attempt| attempt.holder == holder) {
            *kept = None;
        }
        Ok(())
    }

    async fn hold_for_pin(
        &self,
        attempt: &PairingAttempt,
    ) -> Result<Result<Box<dyn PinHold>, PairBlocked>, StoreError> {
        let markers = self.markers()?;
        let counting: Vec<DeletionMarker> = markers
            .iter()
            .filter(|marker| !self.let_go(marker.operation))
            .cloned()
            .collect();
        if let Err(blocked) = decide_pin(
            &counting,
            self.attempt().as_ref(),
            attempt.holder,
            attempt.renewed,
        ) {
            return Ok(Err(blocked));
        }
        self.pinning.store(true, Ordering::SeqCst);
        Ok(Ok(Box::new(FakePinHold(Arc::clone(&self.pinning)))))
    }
}
