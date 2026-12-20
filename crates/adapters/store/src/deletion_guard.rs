//! The markers of the prunes that are deleting (I1; §7.3; #2214; table
//! `maintenance_deleting`): the `DeletionGuard` port on the store's own
//! file, which the daemon and `ladderback pair` both open. Each call is one
//! statement, so what a pairing reads is every marker a prune committed before it.
//!
//! A marker counts while its prune's worker may still delete: while the
//! worker holds its deletion hold, the file in the data folder's
//! [`DELETION_HOLDS`] it locks from before it asks until it exits, which
//! the kernel lets go of however it exits. A hold that is there but can't
//! be opened or locked can't be told free, so its marker counts too. A
//! marker whose hold this process could lock is passed over, and dropped,
//! and so is one whose hold isn't there: the worker makes it before it
//! asks, so no worker deletes under a hold that is gone, as after a power
//! cut took the folder's entry for it (CodeRabbit's review of #2555;
//! Rereview2214).

use app::ports::{DeletionGuard, StoreError};
use async_trait::async_trait;
use std::fs::File;
use std::path::PathBuf;

use domain::fleet::{
    DELETION_HOLDS, DeletionMarker, PairBlocked, PairingAttempt, PairingAttemptId, PairingUnderway,
    deletion_hold_file,
};
use domain::{OperationId, RepositoryAlias, Timestamp, Uuid};
use sqlx::Row;

use crate::{SqliteStore, unavailable};

/// A marker begun again for the same operation keeps the first.
const BEGIN: &str = "INSERT INTO maintenance_deleting (op_id, repo_alias, since) \
                     VALUES (?1, ?2, ?3) ON CONFLICT (op_id) DO NOTHING";

const END: &str = "DELETE FROM maintenance_deleting WHERE op_id = ?1";

const DELETING: &str =
    "SELECT op_id, repo_alias, since FROM maintenance_deleting ORDER BY since, op_id";

/// What a prune's deletion hold says of its worker.
enum Hold {
    /// The worker may still delete: it holds the hold, or the hold can't
    /// be opened to tell.
    Kept,
    /// The worker has exited: this process holds the hold now, at its
    /// path, until it is dropped.
    LetGo(File, PathBuf),
    /// There is no hold: no worker took it, so none can be deleting.
    Gone,
}

impl Hold {
    /// Whether the hold's worker may still be deleting.
    fn kept(&self) -> bool {
        matches!(self, Self::Kept)
    }
}

/// The hold at `path`. It is opened for writing, never made: `flock` on a
/// network file system may be emulated by a lock that needs it.
fn hold_at(path: PathBuf) -> Hold {
    match std::fs::OpenOptions::new().write(true).open(&path) {
        Ok(file) if file.try_lock().is_ok() => Hold::LetGo(file, path),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Hold::Gone,
        Ok(_) | Err(_) => Hold::Kept,
    }
}

impl SqliteStore {
    /// The hold of the prune `operation`, in the database's folder.
    fn hold(&self, operation: OperationId) -> Hold {
        match self.holds() {
            Some(folder) => hold_at(folder.join(deletion_hold_file(operation))),
            None => Hold::Kept,
        }
    }

    /// The folder of the prunes' deletion holds, beside the database.
    fn holds(&self) -> Option<PathBuf> {
        self.path.parent().map(|folder| folder.join(DELETION_HOLDS))
    }

    /// Removes the holds whose worker has exited, as the holds of runs that
    /// ended before their worker did. A marker whose hold goes counts no
    /// more, as its worker can't be deleting. Only a file named as a hold
    /// is touched.
    fn tidy_holds(&self) {
        let Some(folder) = self.holds() else {
            return;
        };
        let Ok(entries) = std::fs::read_dir(&folder) else {
            return;
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(operation) = name
                .to_str()
                .and_then(|name| name.strip_suffix(".lock"))
                .and_then(|id| Uuid::parse_str(id).ok())
                .map(OperationId::from_uuid)
            else {
                continue;
            };
            if deletion_hold_file(operation) != name.to_string_lossy() {
                continue;
            }
            if let Hold::LetGo(_file, path) = hold_at(entry.path()) {
                let _ = std::fs::remove_file(path);
            }
        }
    }

    /// Lets go of the hold of the prune `operation` its worker has let go
    /// of, removing it under the lock; one still held is left alone.
    fn remove_hold(&self, operation: OperationId) {
        if let Hold::LetGo(_file, path) = self.hold(operation) {
            // One left behind is only tidied less: its marker is gone.
            let _ = std::fs::remove_file(path);
        }
    }

    async fn markers(&self) -> Result<Vec<DeletionMarker>, StoreError> {
        sqlx::query(DELETING)
            .fetch_all(&self.pool)
            .await
            .map_err(unavailable)?
            .iter()
            .map(|row| {
                let operation: String = row.try_get("op_id").map_err(unavailable)?;
                let alias: String = row.try_get("repo_alias").map_err(unavailable)?;
                let since: i64 = row.try_get("since").map_err(unavailable)?;
                Ok(DeletionMarker {
                    operation: operation_id(&operation)?,
                    repository: RepositoryAlias::parse(&alias)
                        .map_err(|_| corrupt("repo_alias"))?,
                    since: Timestamp::from_millisecond(since).map_err(|_| corrupt("since"))?,
                })
            })
            .collect()
    }
}

#[async_trait]
impl DeletionGuard for SqliteStore {
    async fn begin_deletion(
        &self,
        marker: &DeletionMarker,
    ) -> Result<Result<(), PairingUnderway>, StoreError> {
        let _call = self.call().await;
        sqlx::query(BEGIN)
            .bind(marker.operation.as_uuid().to_string())
            .bind(marker.repository.as_str())
            .bind(marker.since.as_millisecond())
            .execute(&self.pool)
            .await
            .map_err(unavailable)?;
        Ok(Ok(()))
    }

    async fn end_deletion(&self, operation: OperationId) -> Result<(), StoreError> {
        let _call = self.call().await;
        sqlx::query(END)
            .bind(operation.as_uuid().to_string())
            .execute(&self.pool)
            .await
            .map_err(unavailable)?;
        // The run has ended, so its worker has: its hold goes too.
        self.remove_hold(operation);
        Ok(())
    }

    async fn deleting(&self) -> Result<Vec<DeletionMarker>, StoreError> {
        let _call = self.call().await;
        let mut markers = self.markers().await?;
        markers.retain(|marker| self.hold(marker.operation).kept());
        Ok(markers)
    }

    async fn drop_markers(&self) -> Result<u64, StoreError> {
        let _call = self.call().await;
        let mut dropped = 0_u64;
        for marker in self.markers().await? {
            // Held while its marker goes, so no worker of it can be
            // deleting meanwhile; removed under the lock.
            let hold = self.hold(marker.operation);
            if hold.kept() {
                continue;
            }
            dropped = dropped.saturating_add(
                sqlx::query(END)
                    .bind(marker.operation.as_uuid().to_string())
                    .execute(&self.pool)
                    .await
                    .map_err(unavailable)?
                    .rows_affected(),
            );
            if let Hold::LetGo(_file, path) = hold {
                let _ = std::fs::remove_file(path);
            }
        }
        self.tidy_holds();
        Ok(dropped)
    }

    async fn begin_pairing(
        &self,
        attempt: &PairingAttempt,
    ) -> Result<Result<(), PairBlocked>, StoreError> {
        todo!("{attempt:?}")
    }

    async fn end_pairing(&self, holder: PairingAttemptId) -> Result<(), StoreError> {
        todo!("{holder:?}")
    }
}

fn operation_id(text: &str) -> Result<OperationId, StoreError> {
    Uuid::parse_str(text)
        .map(OperationId::from_uuid)
        .map_err(|_| corrupt("op_id"))
}

fn corrupt(name: &str) -> StoreError {
    StoreError::Corrupt {
        detail: format!("maintenance deleting: column {name} doesn't read"),
    }
}
