//! A backup of the data folder (technical design §9; §16, decision 192):
//! a backup whose sources walk the data folder takes a fresh copy of the
//! database at its start, by the daily copy's own routine (decision 174),
//! so its snapshot holds the database as it stood then, whole, and never
//! the live file the daemon is writing, which the backup leaves out. A copy
//! that can't be taken leaves the last daily copy as it was, which the
//! snapshot holds instead, and the backup warns.

use std::sync::Arc;

use domain::execution::data_folder::DataFolder;
use domain::execution::{Warning, WarningKind};
use domain::planning::Source;

use crate::ports::{DailyCopy, DailyCopyError, NormalizeSources};

/// Whether a backup of `sources` walks the data folder at `folder`: one
/// of them, as `walked` resolves it the way the backup walks it, holds the
/// folder. The one rule that decides both the fresh copy a backup takes
/// and what a plan says its backups leave out (§16, decision 192).
pub async fn walks_data_folder(
    folder: &DataFolder,
    walked: &dyn NormalizeSources,
    sources: &[Source],
) -> bool {
    let _ = (folder, walked, sources);
    todo!("#1770, slice 2")
}

/// What every backup checks at its start: whether it walks the data
/// folder, and so takes a fresh copy of the database.
pub struct CopyBeforeBackup {
    /// The data folder, as given and as it resolves.
    pub folder: DataFolder,
    /// The daily copy of the database, which the fresh copy replaces.
    pub copies: Arc<dyn DailyCopy>,
    /// Resolves each source as the backup walks it.
    pub sources: Arc<dyn NormalizeSources>,
    /// Where it says that a copy in place may not survive a power loss,
    /// for the daemon's log, as the daily copy's loop says it (§16,
    /// decision 174, point 6).
    pub reports: Arc<dyn Fn(DailyCopyError) + Send + Sync>,
}

impl CopyBeforeBackup {
    /// Takes a fresh copy of the database when a backup of `sources` walks
    /// the data folder: one of them, as the backup walks it, holds the
    /// folder. What the backup warns of: that the copy couldn't be taken,
    /// so the last one stands; `None` when it was taken or none was due. A
    /// copy in place whose folder couldn't be synced counts as taken: the
    /// snapshot holds it all the same, and the daemon's log says so.
    pub async fn before_backup(&self, sources: &[Source]) -> Option<Warning> {
        let walked = self.sources.walked(sources).await;
        if !walked
            .iter()
            .any(|source| self.folder.is_walked_from(source))
        {
            return None;
        }
        match self.copies.take().await {
            Ok(()) => None,
            Err(unsynced @ DailyCopyError::Unsynced { .. }) => {
                (self.reports)(unsynced);
                None
            }
            Err(DailyCopyError::Unavailable { detail } | DailyCopyError::Failed { detail }) => {
                Some(Warning {
                    kind: WarningKind::DatabaseCopyNotTaken,
                    item: None,
                    during: "copy".to_owned(),
                    detail,
                })
            }
        }
    }
}

#[cfg(test)]
mod tests;
