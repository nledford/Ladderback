use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};

use async_trait::async_trait;
use domain::desktop::not_answering::{LockHolder, ProcessId};

use crate::ports::DataFolderHolder;

/// A data folder's lock and installed service, told who holds the one and
/// which process the other runs; it counts how often each was read.
pub struct FakeDataFolderHolder {
    holder: Mutex<LockHolder>,
    service: Mutex<Option<ProcessId>>,
    reads: AtomicUsize,
    service_reads: AtomicUsize,
}

impl FakeDataFolderHolder {
    /// A lock `holder` holds, with no service running.
    pub fn new(holder: LockHolder) -> Self {
        Self {
            holder: Mutex::new(holder),
            service: Mutex::new(None),
            reads: AtomicUsize::new(0),
            service_reads: AtomicUsize::new(0),
        }
    }

    /// `process` takes the lock, as a starting daemon does: whether it
    /// could, which it can't while another holds it.
    pub fn take(&self, process: ProcessId) -> bool {
        let mut holder = self.holder.lock().unwrap_or_else(PoisonError::into_inner);
        if *holder != LockHolder::Free {
            return false;
        }
        *holder = LockHolder::Held {
            process: Some(process),
            since: None,
        };
        true
    }

    /// `holder` holds the lock from now on.
    pub fn set(&self, holder: LockHolder) {
        *self.holder.lock().unwrap_or_else(PoisonError::into_inner) = holder;
    }

    /// The installed service runs `process` from now on; `None` when none
    /// runs.
    pub fn set_service(&self, process: Option<ProcessId>) {
        *self.service.lock().unwrap_or_else(PoisonError::into_inner) = process;
    }

    /// How many times the lock was read.
    pub fn reads(&self) -> usize {
        self.reads.load(Ordering::SeqCst)
    }

    /// How many times the service's process was asked for.
    pub fn service_reads(&self) -> usize {
        self.service_reads.load(Ordering::SeqCst)
    }
}

#[async_trait]
impl DataFolderHolder for FakeDataFolderHolder {
    async fn holder(&self) -> LockHolder {
        self.reads.fetch_add(1, Ordering::SeqCst);
        *self.holder.lock().unwrap_or_else(PoisonError::into_inner)
    }

    async fn service_process(&self) -> Option<ProcessId> {
        self.service_reads.fetch_add(1, Ordering::SeqCst);
        *self.service.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
