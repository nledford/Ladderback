//! The copy of the database an open keeps before it applies this build's
//! migrations (§9; #1474): to come.
#![allow(dead_code, unused_imports)]

use std::fs;
use std::path::{Path, PathBuf};

use sqlx::sqlite::SqliteConnectOptions;
use sqlx::{ConnectOptions as _, Connection as _, SqlitePool};

use crate::copy::beside;
use crate::{MIGRATOR, OpenError};

/// The copy before an update of `database` when it held `version`.
fn name(database: &Path, version: i64) -> PathBuf {
    beside(database, &format!(".pre-update-{version}"))
}

/// Takes the copy of the database at `database`, read to hold `held`.
async fn take(_pool: &SqlitePool, _database: &Path, _held: i64) -> Result<(), OpenError> {
    todo!("#1474")
}

#[cfg(test)]
mod tests {
    use std::borrow::Cow;

    use sqlx::migrate::Migrator;

    use super::*;

    /// This build's last migration.
    fn last() -> i64 {
        MIGRATOR
            .iter()
            .map(|migration| migration.version)
            .max()
            .expect("the build ships migrations")
    }

    /// Applies this build's migrations up to `version` to the database
    /// behind `pool`.
    async fn migrate_to(pool: &SqlitePool, version: i64) {
        Migrator {
            migrations: Cow::Owned(
                MIGRATOR
                    .iter()
                    .filter(|migration| migration.version <= version)
                    .cloned()
                    .collect(),
            ),
            ..Migrator::DEFAULT
        }
        .run(pool)
        .await
        .expect("the migrations are applied");
    }

    /// The last migration the file at `path` records, read alone.
    async fn recorded_in(path: &Path) -> i64 {
        let mut conn = SqliteConnectOptions::new()
            .filename(path)
            .read_only(true)
            .connect()
            .await
            .expect("the copy opens to read");
        let version = sqlx::query_scalar("SELECT MAX(version) FROM _sqlx_migrations")
            .fetch_one(&mut conn)
            .await
            .expect("the copy records its migrations");
        conn.close().await.expect("the connection closes");
        version
    }

    /// An open that read the database's migration while another open
    /// migrated it, as `pair` beside a starting daemon, takes its copy
    /// after: the copy is named for the migration it holds itself, so it
    /// never takes the place of the copy of the migration the open read.
    /// One that holds every migration this build ships isn't kept.
    #[tokio::test]
    async fn a_copy_taken_after_another_open_migrated_is_named_for_what_it_holds() {
        let folder = tempfile::tempdir().expect("a scratch folder");
        let database = folder.path().join("ladderback.db");
        let pool = crate::connect(&database).await.expect("the database opens");
        let read = last() - 2;
        migrate_to(&pool, read).await;
        let theirs = name(&database, read);
        fs::write(&theirs, "the other open's copy").expect("its copy");

        // Read at `read`, then another open applied one more migration.
        migrate_to(&pool, read + 1).await;
        take(&pool, &database, read)
            .await
            .expect("the copy is taken");

        assert_eq!(
            fs::read(&theirs).expect("its copy reads"),
            b"the other open's copy"
        );
        assert_eq!(recorded_in(&name(&database, read + 1)).await, read + 1);

        // Read at `read + 1`, then another open applied the rest.
        let before = fs::read(name(&database, read + 1)).expect("the copy reads");
        migrate_to(&pool, last()).await;
        take(&pool, &database, read + 1)
            .await
            .expect("nothing is left to keep");
        pool.close().await;

        assert_eq!(
            fs::read(name(&database, read + 1)).expect("the copy reads"),
            before
        );
        assert!(!name(&database, last()).exists(), "no copy of the last");
        let left: Vec<String> = fs::read_dir(folder.path())
            .expect("the folder lists")
            .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
            .filter(|file| file.contains("-new"))
            .collect();
        assert_eq!(left, Vec::<String>::new(), "no work file is left");
    }
}
