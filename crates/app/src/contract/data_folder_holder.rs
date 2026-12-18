use std::sync::Arc;

use domain::desktop::not_answering::{LockHolder, ProcessId};

use crate::ports::DataFolderHolder;

/// Sets up a data folder and its service in a known state: a fake told who
/// holds them, or the real adapter over a scratch folder whose lock the
/// harness holds and a stand-in service manager.
pub trait DataFolderHolderHarness: Send + Sync {
    /// A reader over a data folder no process holds, with no service
    /// installed.
    fn free(&self) -> Arc<dyn DataFolderHolder>;
    /// Takes the lock of the data folder [`free`](Self::free) gave last,
    /// alone, as a daemon starting does: whether it could, which it can't
    /// once a take before it holds the lock.
    fn take_free(&self) -> bool;
    /// A reader over a data folder a process holds, and that process.
    fn held(&self) -> (Arc<dyn DataFolderHolder>, ProcessId);
    /// A reader over a data folder whose lock file can't be read.
    fn unreadable(&self) -> Arc<dyn DataFolderHolder>;
    /// A reader whose installed service runs a process, and that process.
    fn service_running(&self) -> (Arc<dyn DataFolderHolder>, ProcessId);
}

pub async fn run(harness: &dyn DataFolderHolderHarness) {
    a_free_data_folder_stays_free_when_read(harness).await;
    a_held_data_folder_names_its_holder_and_since_when(harness).await;
    a_lock_that_cant_be_read_is_unreadable(harness).await;
    the_service_s_process_is_the_one_it_runs(harness).await;
}

async fn a_free_data_folder_stays_free_when_read(harness: &dyn DataFolderHolderHarness) {
    let reader = harness.free();
    assert_eq!(reader.holder().await, LockHolder::Free);
    assert_eq!(reader.service_process().await, None);
    assert!(
        harness.take_free(),
        "reading the lock doesn't hold it: a daemon starting takes it"
    );
    assert!(
        !harness.take_free(),
        "a held data folder can't be taken by a second daemon starting"
    );
}

async fn a_held_data_folder_names_its_holder_and_since_when(harness: &dyn DataFolderHolderHarness) {
    let (reader, process) = harness.held();
    for _ in 0..2 {
        let holder = reader.holder().await;
        assert!(
            matches!(holder, LockHolder::Held { process: Some(named), since: Some(_) } if named == process),
            "a held data folder names its holder and, by the lock file's time, since when, read after read: {holder:?}"
        );
    }
}

async fn a_lock_that_cant_be_read_is_unreadable(harness: &dyn DataFolderHolderHarness) {
    assert_eq!(harness.unreadable().holder().await, LockHolder::Unreadable);
}

async fn the_service_s_process_is_the_one_it_runs(harness: &dyn DataFolderHolderHarness) {
    let (reader, process) = harness.service_running();
    assert_eq!(reader.service_process().await, Some(process));
}
