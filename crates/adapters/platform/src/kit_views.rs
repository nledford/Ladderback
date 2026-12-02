//! The views of the hub's Recovery Kit, in the data folder (§11; §16,
//! decision 120, "The recovery key"), behind the `KitViews` port. The
//! daemon's kit page and `ladderback recovery-kit`, which runs beside the
//! daemon, both record a view, so each change is made under a lock on
//! [`LOCK_FILE`] and the file is replaced whole by a rename. One line per
//! view, oldest first: `told` or `untold`, the way, the time, the peer
//! address or `-`, and `admin` or `user:<name>`. It holds nothing of the
//! seed.

#[cfg(test)]
use std::fs;
#[cfg(test)]
use std::net::IpAddr;
use std::path::{Path, PathBuf};

use app::ports::{KitViews, KitViewsError};
use async_trait::async_trait;
#[cfg(test)]
use domain::Timestamp;
use domain::fleet::KitView;
#[cfg(test)]
use domain::fleet::{KitViewer, KitWay, OsUserName};

/// The file of views in the data folder.
pub const VIEWS_FILE: &str = "hub-recovery-kit-views";

/// The file whose lock each change of the views holds.
pub const LOCK_FILE: &str = "hub-recovery-kit-views.lock";

/// The most bytes the file may have: a line is under 200 bytes, and the
/// file holds at most [`MAX_UNTOLD_KIT_VIEWS`](domain::fleet::MAX_UNTOLD_KIT_VIEWS)
/// and one told.
#[cfg(test)]
const MAX_FILE_BYTES: usize = 64 * 1024;

/// The views of the kit in one data folder.
#[derive(Debug)]
pub struct FileKitViews {
    folder: PathBuf,
}

impl FileKitViews {
    /// The views in `data_dir`, which is made when they are first written.
    pub fn in_data_dir(data_dir: &Path) -> Self {
        Self {
            folder: data_dir.to_owned(),
        }
    }
}

#[async_trait]
impl KitViews for FileKitViews {
    async fn record(&self, view: KitView) -> Result<(), KitViewsError> {
        let _ = (&self.folder, view);
        todo!()
    }

    async fn untold(&self) -> Result<Vec<KitView>, KitViewsError> {
        todo!()
    }

    async fn told(&self, views: &[KitView]) -> Result<(), KitViewsError> {
        let _ = views;
        todo!()
    }

    async fn last(&self) -> Result<Option<KitView>, KitViewsError> {
        todo!()
    }
}

#[cfg(test)]
mod tests;
