//! Steps for `features/execution/data_folder_backup.feature`: a real backup
//! of the daemon's data folder, whose snapshot is read with rustic itself
//! and whose copy of the database is opened as the store opens one (§16,
//! decision 192).

use app::ports::OperationStore;
use cucumber::{given, then};
use domain::execution::OperationStatus;
use domain::{OperationId, Uuid};
use store::SqliteStore;

use super::Agent;
use super::backup_steps::{dump_from_newest, names_in_newest};
use super::events_steps::{Events, save_daemon_config};

/// The copy of the database a backup of the data folder holds.
const COPY: &str = "ladderback.db.daily";

/// The live database's files, which no snapshot holds.
const LIVE: [&str; 3] = ["ladderback.db", "ladderback.db-wal", "ladderback.db-shm"];

#[given("the plan's source is Ladderback's data folder")]
async fn the_data_folder_is_the_source(agent: &mut Agent) {
    agent.backup.source = Some(Events::data_dir(agent));
    save_daemon_config(agent, None).await;
}

/// A copy taken at the backup's start holds the backup's own operation,
/// which the log had queued just before, and as it stood then: no copy
/// the daemon took before the backup was asked for holds it.
#[then("the backup's snapshot holds a copy of the database taken at its start")]
async fn holds_a_copy_taken_at_its_start(agent: &mut Agent) {
    let copy = agent.scratch().join("restored-ladderback.db");
    dump_from_newest(agent, COPY, copy.clone()).await;
    let id = agent.ops.the_operation();
    let id = OperationId::from_uuid(Uuid::parse_str(&id).expect("an operation ID"));
    let store = SqliteStore::open(&copy)
        .await
        .expect("the snapshot's copy of the database opens");
    let held = store.get(id).await.expect("the copy reads");
    store.close().await;
    let held = held.expect("the copy holds the backup's own operation");
    assert_eq!(
        held.record.status,
        OperationStatus::Queued,
        "the copy holds the backup as it stood before it began"
    );
}

#[then("the backup's snapshot holds no live database, write-ahead log or shared-memory file")]
async fn holds_no_live_database(agent: &mut Agent) {
    let names = names_in_newest(agent).await;
    for name in LIVE {
        assert!(
            !names.iter().any(|held| held == name),
            "the snapshot holds {name}: {names:?}"
        );
    }
}
