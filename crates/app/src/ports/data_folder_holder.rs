//! Who holds the data folder (decision 242, "When the daemon can't serve
//! it"): what tells a stopped Ladderback from one starting, one running
//! without a local socket, and another program holding the data folder.

use async_trait::async_trait;
use domain::desktop::not_answering::{LockHolder, ProcessId};

/// Reads the data folder's lock (§9) without keeping it, and the process
/// of the installed service.
///
/// Contract (checked by `contract::data_folder_holder`):
/// - a data folder no process holds is [`LockHolder::Free`], and reading
///   it doesn't hold it;
/// - a data folder a process holds is [`LockHolder::Held`] by that
///   process, with when it took it, and reading it again doesn't let it
///   go;
/// - a lock file that can't be read is [`LockHolder::Unreadable`], never
///   an error;
/// - the service's process is the one the service manager names, `None`
///   when no service is installed or it runs none.
#[async_trait]
pub trait DataFolderHolder: Send + Sync {
    /// Who holds the data folder's lock now.
    async fn holder(&self) -> LockHolder;

    /// The process of the installed service, when one is installed and
    /// runs. Decision 242 gives this query to `ServiceManager` (#2456); it
    /// is here until that port has it.
    async fn service_process(&self) -> Option<ProcessId>;
}
