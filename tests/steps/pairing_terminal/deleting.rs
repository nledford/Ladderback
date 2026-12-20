//! A prune's marker left in the machine's database when its daemon stopped
//! mid-deletion, and `ladderback pair` with or without the data folder's
//! lock (I1, #2214).

use app::ports::DeletionGuard as _;
use cucumber::{given, then};
use domain::fleet::DeletionMarker;
use domain::{OperationId, RepositoryAlias, Timestamp, Uuid};
use platform::data_dir_lock::DataDirLock;
use store::SqliteStore;

use super::machine_root;
use crate::Agent;

/// The operation of the prune that stopped mid-deletion.
pub(super) fn stopped_prune() -> OperationId {
    OperationId::from_uuid(Uuid::from_u128(0x0190_0000_0000_7000_8000_0000_0000_00cc))
}

async fn machine_store(agent: &Agent) -> SqliteStore {
    let data_dir = testkit::daemon::data_dir(&machine_root(agent));
    std::fs::create_dir_all(&data_dir).expect("the machine's data folder");
    SqliteStore::open(&data_dir.join("ladderback.db"))
        .await
        .expect("the machine's store opens")
}

#[given(
    "the machine's database holds the marker of a prune of \"demo\" that was deleting when its daemon stopped"
)]
async fn marker_left(agent: &mut Agent) {
    let store = machine_store(agent).await;
    store
        .begin_deletion(&DeletionMarker {
            operation: stopped_prune(),
            repository: RepositoryAlias::parse("demo").expect("an alias"),
            since: Timestamp::now(),
        })
        .await
        .expect("the marker is kept");
    store.close().await;
}

#[given("another Ladderback holds the machine's data folder")]
fn folder_held(agent: &mut Agent) {
    let data_dir = testkit::daemon::data_dir(&machine_root(agent));
    std::fs::create_dir_all(&data_dir).expect("the machine's data folder");
    agent.pairing_terminal.folder_held =
        Some(DataDirLock::acquire(&data_dir).expect("the data folder is free"));
}

#[then(expr = "the machine's database holds no prune's marker")]
async fn no_marker(agent: &mut Agent) {
    let store = machine_store(agent).await;
    let markers = store.deleting().await.expect("the markers read");
    store.close().await;
    assert_eq!(markers, Vec::new());
}

#[then("the machine isn't paired, as a prune of \"demo\" is deleting, naming its operation")]
fn refused_while_deleting(agent: &mut Agent) {
    let said = super::said(agent);
    assert!(!said.success, "{said:?}");
    let expected = format!(
        "A prune of demo (operation {}) is deleting",
        stopped_prune().as_uuid()
    );
    assert!(said.stderr.contains(&expected), "{expected}: {said:?}");
}
