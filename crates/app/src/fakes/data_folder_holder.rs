use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};

use async_trait::async_trait;
use domain::desktop::not_answering::{LockHolder, ProcessId};

use crate::ports::DataFolderHolder;

/// A data folder's lock and installed service, told who holds the one and
/// which process the other runs; it counts how often the lock was read.
pub struct FakeDataFolderHolder {
    holder: Mutex<LockHolder>,
    service: Mutex<Option<ProcessId>>,
    reads: AtomicUsize,
}

impl FakeDataFolderHolder {
    /// A lock `holder` holds, with no service running.
    pub fn new(holder: LockHolder) -> Self {
        Self {
            holder: Mutex::new(holder),
            service: Mutex::new(None),
            reads: AtomicUsize::new(0),
        }
    }

    /// `holder` holds the lock from now on.
    pub fn set(&self, holder: LockHolder) {
        let _ = (holder, &self.holder, PoisonError::<()>::into_inner);
        todo!()
    }

    /// The installed service runs `process` from now on; `None` when none
    /// runs.
    pub fn set_service(&self, process: Option<ProcessId>) {
        let _ = (process, &self.service);
        todo!()
    }

    /// How many times the lock was read.
    pub fn reads(&self) -> usize {
        let _ = (&self.reads, Ordering::SeqCst);
        todo!()
    }
}

#[async_trait]
impl DataFolderHolder for FakeDataFolderHolder {
    async fn holder(&self) -> LockHolder {
        todo!()
    }

    async fn service_process(&self) -> Option<ProcessId> {
        todo!()
    }
}
