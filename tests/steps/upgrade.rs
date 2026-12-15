//! Steps for `features/execution/upgrade.feature`: a data folder as an
//! earlier Ladderback left it, its operation log at one of the old
//! migrations and its machine ID and key under their earlier names, started
//! under this build (§16, decision 170). And for
//! `features/execution/going_back.feature`: the copy of the operation log
//! an update keeps before it migrates it, and an earlier release that
//! starts again from it (#1474).

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use api::MsgArg;
use cucumber::{given, then, when};
use l10n::Localizer;
use platform::data_dir_lock::DataDirLock;
use sqlx::{ConnectOptions as _, Connection as _};

use super::Agent;
use super::events_steps::{self, Events};
use super::interop_steps;
use super::operations_steps::{history_page, shows_status, start_backup};

/// What the data folder held before the scenario gave its files their
/// earlier names.
#[derive(Debug, Default)]
pub(crate) struct UpgradeE2e {
    /// The machine ID the daemon kept, as its file held it.
    machine_id: Option<String>,
    /// The migration the earlier operation log was at.
    migration: Option<i64>,
    /// The data folder's lock, held as another Ladderback holds it.
    holder: Option<DataDirLock>,
    /// Every file of the data folder and its bytes, once it was held.
    held_files: Option<BTreeMap<String, Vec<u8>>>,
    /// The backup the daemon ran before a newer release updated its log.
    before_update: Option<String>,
    /// The copy a newer release kept of the log before its update.
    pre_update_copy: Option<PathBuf>,
}

/// This build's migrations, as the store ships them.
static MIGRATOR: sqlx::migrate::Migrator = sqlx::migrate!("./migrations");

/// This build's last migration.
fn last_migration() -> i64 {
    MIGRATOR
        .iter()
        .map(|migration| migration.version)
        .max()
        .expect("the build ships migrations")
}

/// The migration a newer release added, which this build doesn't ship.
const NEWER_MIGRATION: i64 = 9999;

/// The backup a newer release logged after its update.
const LOGGED_SINCE: &str = "00000000-0000-0000-0000-0000000005ce";

/// The copy kept before an update of a log that held `migration`, beside
/// the log in `data`: the name every build from #1474 on writes and looks for.
fn pre_update_copy(data: &Path, migration: i64) -> PathBuf {
    data.join(format!("ladderback.db.pre-update-{migration}"))
}

/// The last migration the database at `path` records.
async fn last_recorded(path: &Path) -> i64 {
    let mut raw = sqlx::sqlite::SqliteConnectOptions::new()
        .filename(path)
        .connect()
        .await
        .expect("the database opens");
    let last: i64 = sqlx::query_scalar("SELECT MAX(version) FROM _sqlx_migrations")
        .fetch_one(&mut raw)
        .await
        .expect("the database records its migrations");
    raw.close().await.expect("the database is closed");
    last
}

/// Every file in `data`, with its bytes.
fn files_of(data: &Path) -> BTreeMap<String, Vec<u8>> {
    fs::read_dir(data)
        .expect("the data folder lists")
        .map(|entry| entry.expect("an entry of the data folder").path())
        .filter(|path| path.is_file())
        .map(|path| {
            let name = path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned());
            let bytes = fs::read(&path).expect("the file reads");
            (name.expect("a file has a name"), bytes)
        })
        .collect()
}

/// A canary, never a real key (§13.9): 64 hex digits, as a machine key's
/// seed is kept.
const KEY_CANARY: &str = "cacacacacacacacacacacacacacacacacacacacacacacacacacacacacacacaca\n";

/// The operations the fixtures' earlier version logged, in the history.
const EARLIER_OPERATIONS: [&str; 4] = [
    "00000000-0000-0000-0000-000000000001",
    "00000000-0000-0000-0000-000000000002",
    "00000000-0000-0000-0000-000000000003",
    "00000000-0000-0000-0000-000000000004",
];

/// The fixture of the operation log the old migrations left at `migration`.
fn earlier_log(migration: i64) -> &'static str {
    match migration {
        16 => include_str!("../../crates/adapters/store/tests/fixtures/at-0016.sql"),
        28 => include_str!("../../crates/adapters/store/tests/fixtures/at-0028.sql"),
        29 => include_str!("../../crates/adapters/store/tests/fixtures/at-0029.sql"),
        other => panic!("no fixture of an operation log at migration {other}"),
    }
}

/// `file` in the data folder, removed when there.
fn remove_if_there(file: &Path) {
    match fs::remove_file(file) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => panic!("{} can't be removed: {error}", file.display()),
    }
}

/// Writes `text` to `path`, readable and writable by its owner only, as
/// every key file is.
fn write_private(path: &Path, text: &str) {
    fs::write(path, text).expect("the key file is written");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))
            .expect("the key file is its owner's alone");
    }
}

#[given(
    expr = "the data folder is as an earlier Ladderback left it: its operation log at migration {int}, its machine ID and key under their earlier names"
)]
async fn an_earlier_data_folder(agent: &mut Agent, migration: i64) {
    let data = Events::data_dir(agent);
    let id = fs::read_to_string(data.join("machine-id")).expect("the daemon kept a machine ID");
    fs::rename(data.join("machine-id"), data.join("agent-id")).expect("the ID's earlier name");
    remove_if_there(&data.join("machine-key"));
    write_private(&data.join("agent-key"), KEY_CANARY);
    agent.upgrade.machine_id = Some(id.trim().to_owned());
    agent.upgrade.migration = Some(migration);

    let log = data.join("ladderback.db");
    for suffix in ["", "-wal", "-shm"] {
        remove_if_there(&PathBuf::from(format!("{}{suffix}", log.display())));
    }
    let mut raw = sqlx::sqlite::SqliteConnectOptions::new()
        .filename(&log)
        .create_if_missing(true)
        .connect()
        .await
        .expect("the earlier operation log is created");
    sqlx::raw_sql(earlier_log(migration))
        .execute(&mut raw)
        .await
        .expect("the earlier operation log is filled");
    // In WAL mode, as every earlier store kept it.
    sqlx::query("PRAGMA journal_mode = WAL")
        .execute(&mut raw)
        .await
        .expect("the earlier operation log is in WAL mode");
    raw.close()
        .await
        .expect("the earlier operation log is closed");
}

#[then("the machine keeps the machine ID and key it had under their earlier names")]
fn keeps_its_id_and_key(agent: &mut Agent) {
    let data = Events::data_dir(agent);
    let id = fs::read_to_string(data.join("machine-id")).expect("the machine ID is kept");
    assert_eq!(
        Some(id.trim()),
        agent.upgrade.machine_id.as_deref(),
        "the machine ID is the one kept as the agent ID"
    );
    let key = fs::read_to_string(data.join("machine-key")).expect("the machine key is kept");
    assert!(key == KEY_CANARY, "the machine key is the agent key it was");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = fs::metadata(data.join("machine-key"))
            .expect("the machine key's metadata")
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600, "the machine key is its owner's alone");
    }
    for earlier in ["agent-id", "agent-key"] {
        assert!(
            !data.join(earlier).exists(),
            "{earlier} is gone: its file is the machine's now"
        );
    }
}

#[then("the history shows the operations the earlier version logged")]
async fn history_shows_the_earlier_operations(agent: &mut Agent) {
    let page = history_page(agent, "limit=50").await;
    let listed: Vec<&str> = page
        .get("operations")
        .and_then(serde_json::Value::as_array)
        .expect("the page lists operations")
        .iter()
        .filter_map(|op| op.get("id").and_then(serde_json::Value::as_str))
        .collect();
    for id in EARLIER_OPERATIONS {
        assert!(listed.contains(&id), "the history lists {id}: {listed:?}");
    }
}

#[then("the earlier operation log is kept beside the new one")]
async fn the_earlier_log_is_kept(agent: &mut Agent) {
    let kept = Events::data_dir(agent).join("ladderback.db.before-baseline");
    let mut raw = sqlx::sqlite::SqliteConnectOptions::new()
        .filename(&kept)
        .read_only(true)
        .connect()
        .await
        .expect("the earlier operation log is kept");
    let last: i64 = sqlx::query_scalar("SELECT MAX(version) FROM _sqlx_migrations")
        .fetch_one(&mut raw)
        .await
        .expect("the kept log records its migrations");
    raw.close().await.expect("the kept log is closed");
    assert_eq!(
        Some(last),
        agent.upgrade.migration,
        "the kept log is the earlier one, as it was"
    );
}

#[then(expr = "a backup of the plan {string} the daemon runs now is tagged with that machine ID")]
async fn a_backup_is_tagged_with_the_id(agent: &mut Agent, plan: String) {
    let id = start_backup(agent, &plan);
    shows_status(agent, &id, "succeeded").await;
    let snapshot = super::backup_steps::newest_snapshot(agent).await;
    let tag = format!(
        "ladderback-machine:{}",
        agent
            .upgrade
            .machine_id
            .as_deref()
            .expect("the machine ID was kept")
    );
    assert!(
        snapshot.tags.iter().any(|each| each.as_str() == tag),
        "the snapshot is tagged {tag}: {:?}",
        snapshot.tags
    );
}

#[given("another Ladderback still holds that data folder")]
fn another_ladderback_holds_it(agent: &mut Agent) {
    let data = Events::data_dir(agent);
    let holder = DataDirLock::acquire(&data).expect("the data folder is free");
    agent.upgrade.holder = Some(holder);
    agent.upgrade.held_files = Some(files_of(&data));
}

#[when(expr = "the owner runs {string} on that data folder")]
async fn runs_on_that_data_folder(agent: &mut Agent, command: String) {
    let data = Events::data_dir(agent);
    agent
        .interop
        .env
        .push(("LADDERBACK_DATA_DIR".to_owned(), data.display().to_string()));
    let args: Vec<&str> = command.split_whitespace().collect();
    interop_steps::run(agent, &args).await;
}

#[then("it is refused, saying Ladderback is running on the folder and must be stopped first")]
fn refused_while_held(agent: &mut Agent) {
    let data = Events::data_dir(agent);
    let ran = interop_steps::ran(agent);
    assert_eq!(ran.code, Some(1), "the command is refused: {}", ran.stderr);
    let refusal = Localizer::new(&[]).message(
        l10n::msg::CLI_UPGRADE_LADDERBACK_RUNNING,
        &[("path", MsgArg::Text(data.display().to_string()))],
    );
    assert!(
        ran.stderr.contains(refusal.text()),
        "the refusal says {:?}:\n{}",
        refusal.text(),
        ran.stderr
    );
}

#[then("every file in the data folder is as it was")]
fn every_file_is_as_it_was(agent: &mut Agent) {
    let data = Events::data_dir(agent);
    let before = agent
        .upgrade
        .held_files
        .as_ref()
        .expect("the folder was held");
    assert_eq!(
        &files_of(&data),
        before,
        "every file is left byte for byte as it was"
    );
}

#[given(
    "the operation log is as the release before this one left it, one migration behind this build"
)]
async fn one_migration_behind(agent: &mut Agent) {
    let log = Events::data_dir(agent).join("ladderback.db");
    for suffix in ["", "-wal", "-shm"] {
        remove_if_there(&PathBuf::from(format!("{}{suffix}", log.display())));
    }
    let behind = sqlx::migrate::Migrator {
        migrations: std::borrow::Cow::Owned(
            MIGRATOR
                .iter()
                .filter(|migration| migration.version < last_migration())
                .cloned()
                .collect(),
        ),
        ..sqlx::migrate::Migrator::DEFAULT
    };
    let mut raw = sqlx::sqlite::SqliteConnectOptions::new()
        .filename(&log)
        .create_if_missing(true)
        .connect()
        .await
        .expect("the earlier operation log is created");
    behind
        .run(&mut raw)
        .await
        .expect("the earlier release's migrations are applied");
    raw.close()
        .await
        .expect("the earlier operation log is closed");
    agent.upgrade.migration = Some(last_recorded(&log).await);
}

#[then(
    "the data folder keeps a copy of the operation log named for that migration, which holds it"
)]
async fn keeps_the_copy(agent: &mut Agent) {
    let behind = agent.upgrade.migration.expect("the log was set behind");
    let copy = pre_update_copy(&Events::data_dir(agent), behind);
    assert!(copy.is_file(), "{} is kept", copy.display());
    assert_eq!(
        last_recorded(&copy).await,
        behind,
        "the copy is the log as it was"
    );
}

#[then("the operation log in use holds this build's last migration")]
async fn the_log_is_migrated(agent: &mut Agent) {
    let log = Events::data_dir(agent).join("ladderback.db");
    assert_eq!(last_recorded(&log).await, last_migration());
}

#[given(expr = "the daemon ran a backup of the plan {string}")]
async fn ran_a_backup(agent: &mut Agent, plan: String) {
    let id = start_backup(agent, &plan);
    shows_status(agent, &id, "succeeded").await;
    agent.upgrade.before_update = Some(id);
}

/// What a newer release does to the log on its first start: its copy of
/// the log, at the name every build from #1474 on keeps it under, then its
/// migration, which this build doesn't ship, then a backup it logs.
#[given(
    "a newer Ladderback updated the operation log, keeping its copy from before the update, and logged a backup since"
)]
async fn a_newer_release_updated_the_log(agent: &mut Agent) {
    let data = Events::data_dir(agent);
    let log = data.join("ladderback.db");
    let copy = pre_update_copy(&data, last_recorded(&log).await);
    let mut raw = sqlx::sqlite::SqliteConnectOptions::new()
        .filename(&log)
        .connect()
        .await
        .expect("the operation log opens");
    sqlx::query("VACUUM INTO ?")
        .bind(copy.display().to_string())
        .execute(&mut raw)
        .await
        .expect("the copy from before the update is kept");
    sqlx::query(
        "INSERT INTO _sqlx_migrations (version, description, success, checksum, execution_time)
         VALUES (?, 'from a newer release', 1, X'00', 0)",
    )
    .bind(NEWER_MIGRATION)
    .execute(&mut raw)
    .await
    .expect("the newer release's migration is recorded");
    sqlx::query(
        r#"INSERT INTO operations (id, kind, "trigger", status, queued_at)
           VALUES (?, 'backup', 'manual', 'queued', 0)"#,
    )
    .bind(LOGGED_SINCE)
    .execute(&mut raw)
    .await
    .expect("the newer release logs a backup");
    raw.close().await.expect("the operation log is closed");
    agent.upgrade.pre_update_copy = Some(copy);
}

#[then(
    "Ladderback refuses to start, naming the copy from before the update and how to put it back"
)]
fn refuses_naming_the_copy(agent: &mut Agent) {
    let log = Events::data_dir(agent).join("ladderback.db");
    let copy = agent
        .upgrade
        .pre_update_copy
        .clone()
        .expect("a newer release kept a copy");
    let (status, said) = events_steps::refusal(agent);
    assert!(!status.success(), "a refusal is a failure: {status}");
    let refusal = Localizer::new(&[]).message(
        l10n::msg::CLI_STORE_NEWER_SCHEMA,
        &[
            ("path", MsgArg::Text(log.display().to_string())),
            ("version", MsgArg::Text(NEWER_MIGRATION.to_string())),
            ("copy", MsgArg::Text(copy.display().to_string())),
        ],
    );
    assert!(
        said.contains(refusal.text()),
        "the refusal says {:?}:\n{said}",
        refusal.text()
    );
}

/// The steps the refusal names: the newer log and its journals moved out
/// of the folder, then the copy renamed to the log's name.
#[when("the copy from before the update is put back as the refusal says")]
fn puts_the_copy_back(agent: &mut Agent) {
    let data = Events::data_dir(agent);
    let log = data.join("ladderback.db");
    let aside = Events::root(agent).join("newer-log");
    fs::create_dir_all(&aside).expect("a folder for the newer log");
    for suffix in ["", "-wal", "-shm"] {
        let file = PathBuf::from(format!("{}{suffix}", log.display()));
        if file.exists() {
            let name = file.file_name().expect("a file has a name");
            fs::rename(&file, aside.join(name)).expect("the newer file is moved aside");
        }
    }
    let copy = agent
        .upgrade
        .pre_update_copy
        .as_ref()
        .expect("a newer release kept a copy");
    fs::rename(copy, &log).expect("the copy is renamed to the log's name");
}

#[then("the history shows the backup from before the update, and not the one logged since")]
async fn history_up_to_the_update(agent: &mut Agent) {
    let before = agent
        .upgrade
        .before_update
        .clone()
        .expect("the daemon ran a backup");
    let page = history_page(agent, "limit=50").await;
    let listed: Vec<&str> = page
        .get("operations")
        .and_then(serde_json::Value::as_array)
        .expect("the page lists operations")
        .iter()
        .filter_map(|op| op.get("id").and_then(serde_json::Value::as_str))
        .collect();
    assert!(listed.contains(&before.as_str()), "{before} in {listed:?}");
    assert!(
        !listed.contains(&LOGGED_SINCE),
        "{LOGGED_SINCE} in {listed:?}"
    );
}
