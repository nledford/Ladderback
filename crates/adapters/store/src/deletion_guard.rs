//! The markers of the prunes that are deleting (I1; §7.3; #2214; table
//! `maintenance_deleting`): the `DeletionGuard` port on the store's own
//! file, which the daemon and `ladderback pair` both open. Each call is one
//! statement, so what a pairing reads is every marker a prune committed before it.

use app::ports::{DeletionGuard, StoreError};
use async_trait::async_trait;
use domain::fleet::DeletionMarker;
use domain::{OperationId, RepositoryAlias, Timestamp, Uuid};
use sqlx::Row;

use crate::{SqliteStore, unavailable};

/// A marker begun again for the same operation keeps the first.
const BEGIN: &str = "INSERT INTO maintenance_deleting (op_id, repo_alias, since) \
                     VALUES (?1, ?2, ?3) ON CONFLICT (op_id) DO NOTHING";

const END: &str = "DELETE FROM maintenance_deleting WHERE op_id = ?1";

const DELETING: &str =
    "SELECT op_id, repo_alias, since FROM maintenance_deleting ORDER BY since, op_id";

const DROP_ALL: &str = "DELETE FROM maintenance_deleting";

#[async_trait]
impl DeletionGuard for SqliteStore {
    async fn begin_deletion(&self, marker: &DeletionMarker) -> Result<(), StoreError> {
        let _call = self.call().await;
        sqlx::query(BEGIN)
            .bind(marker.operation.as_uuid().to_string())
            .bind(marker.repository.as_str())
            .bind(marker.since.as_millisecond())
            .execute(&self.pool)
            .await
            .map_err(unavailable)?;
        Ok(())
    }

    async fn end_deletion(&self, operation: OperationId) -> Result<(), StoreError> {
        let _call = self.call().await;
        sqlx::query(END)
            .bind(operation.as_uuid().to_string())
            .execute(&self.pool)
            .await
            .map_err(unavailable)?;
        Ok(())
    }

    async fn deleting(&self) -> Result<Vec<DeletionMarker>, StoreError> {
        let _call = self.call().await;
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

    async fn drop_markers(&self) -> Result<u64, StoreError> {
        let _call = self.call().await;
        Ok(sqlx::query(DROP_ALL)
            .execute(&self.pool)
            .await
            .map_err(unavailable)?
            .rows_affected())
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
