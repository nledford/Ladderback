//! A prune's marker left in the machine's database when its daemon stopped
//! mid-deletion, and `ladderback pair` with or without the data folder's
//! lock (I1, #2214).

use app::ports::DeletionGuard as _;
use cucumber::{given, then, when};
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

pub(super) async fn machine_store(agent: &Agent) -> SqliteStore {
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
        .expect("the marker is kept")
        .expect("no pairing is under way");
    store.close().await;
    // Its worker made its deletion hold before it asked, and has let go of
    // it since, unless a later step says it still holds it.
    std::fs::write(hold_path(agent), b"").expect("the hold is made");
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

/// Where the machine's daemon has each prune's worker hold its deletion
/// hold, as `startup` makes it.
fn hold_path(agent: &Agent) -> std::path::PathBuf {
    let holds = testkit::daemon::data_dir(&machine_root(agent)).join(domain::fleet::DELETION_HOLDS);
    std::fs::create_dir_all(&holds).expect("the holds' folder");
    holds.join(domain::fleet::deletion_hold_file(stopped_prune()))
}

/// The runner holds the hold as the worker would: a lock on its own open
/// file, which `pair`'s lock conflicts with as another process's does.
#[given("the prune's worker still holds its deletion hold")]
fn worker_holds(agent: &mut Agent) {
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(hold_path(agent))
        .expect("the hold opens");
    file.try_lock().expect("the hold is free");
    agent.pairing_terminal.worker_hold = Some(file);
}

#[when("the prune's worker ends")]
fn worker_ends(agent: &mut Agent) {
    assert!(
        agent.pairing_terminal.worker_hold.take().is_some(),
        "a worker held the hold"
    );
}

#[given("the machine's database is from before the deletion guard")]
async fn before_the_guard(agent: &mut Agent) {
    let store = machine_store(agent).await;
    store.close().await;
    let path = testkit::daemon::data_dir(&machine_root(agent)).join("ladderback.db");
    let mut raw = raw(&path).await;
    // The deletion guard's migrations, 0026 and 0027, and any after them.
    sqlx::raw_sql(
        "DROP TABLE maintenance_deleting; DROP TABLE pairing_attempt; \
         DELETE FROM _sqlx_migrations WHERE version >= 26;",
    )
    .execute(&mut raw)
    .await
    .expect("the database goes back to before the deletion guard");
}

#[then("the machine's database is still from before the deletion guard")]
async fn still_before_the_guard(agent: &mut Agent) {
    let path = testkit::daemon::data_dir(&machine_root(agent)).join("ladderback.db");
    let mut raw = raw(&path).await;
    let (applied,): (i64,) =
        sqlx::query_as("SELECT count(*) FROM _sqlx_migrations WHERE version >= 26")
            .fetch_one(&mut raw)
            .await
            .expect("the migrations read");
    assert_eq!(applied, 0, "pair migrated the database");
}

async fn raw(path: &std::path::Path) -> sqlx::SqliteConnection {
    use sqlx::Connection as _;
    sqlx::SqliteConnection::connect(&format!("sqlite://{}", path.display()))
        .await
        .expect("the database opens")
}

#[then(
    "the machine isn't paired, as it can't read whether a prune is deleting, and is told to restart its daemon"
)]
fn refused_unreadable(agent: &mut Agent) {
    let said = super::said(agent);
    assert!(!said.success, "{said:?}");
    assert!(
        said.stderr
            .contains("couldn't read whether a prune is deleting")
            && said.stderr.contains("restart its daemon"),
        "{said:?}"
    );
}

/// A folder where the lock file goes: it opens, but not as a file.
#[given("the machine's data folder's lock file can't be opened")]
fn lock_unopenable(agent: &mut Agent) {
    let data_dir = testkit::daemon::data_dir(&machine_root(agent));
    std::fs::create_dir_all(data_dir.join(platform::data_dir_lock::LOCK_FILE))
        .expect("a folder in the lock file's place");
}

#[then("the machine isn't paired, and is told the data folder can't be locked")]
fn refused_unlockable(agent: &mut Agent) {
    let said = super::said(agent);
    assert!(!said.success, "{said:?}");
    assert!(
        said.stderr.contains("cannot lock the data folder through"),
        "{said:?}"
    );
}

#[then("the machine's data folder holds no database")]
fn no_database(agent: &mut Agent) {
    let data_dir = testkit::daemon::data_dir(&machine_root(agent));
    assert!(!data_dir.join("ladderback.db").exists());
}
