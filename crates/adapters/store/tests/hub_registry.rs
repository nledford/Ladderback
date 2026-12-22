//! The hub's registry as the store reads it back (§16, decision 120): a row
//! this version couldn't have written is reported as corrupt, naming the
//! column, never read as an agent or a token that pairs or proves more than
//! it was given.

mod support;

use app::ports::{AgentRegistry, StoreError};
use domain::fleet::{
    AgentRecord, AgentStatus, ApprovalSelection, BindingKind, Hostname, IntakeFrom, IntakeRefusal,
    IntakeRequest, KEY_BYTES, PENDING_LIFE, PublicKey, SMALL_ORDER_KEYS, TokenRecord, TokenUse,
};
use domain::{AgentId, Uuid};
use sqlx::{Connection, SqliteConnection};
use store::SqliteStore;
use support::*;

const AGENT_ID: &str = "00000000-0000-0000-0000-000000000001";

fn good_key(byte: u8) -> PublicKey {
    PublicKey::from_bytes([byte; KEY_BYTES]).expect("a key a pairing accepts")
}

async fn insert_agent(raw: &mut SqliteConnection, counter: &str) {
    sqlx::query(
        "INSERT INTO machines (id, pubkey, hostname, hostname_key, status, status_at, counter, \
         last_seen) VALUES (?, ?, 'Laptop', 'laptop', 'approved', ?, ?, ?)",
    )
    .bind(AGENT_ID)
    .bind([9_u8; KEY_BYTES].as_slice())
    .bind(ms(10))
    .bind(counter)
    .bind(ms(20))
    .execute(raw)
    .await
    .expect("the agent row is written");
}

async fn insert_token(raw: &mut SqliteConnection) {
    sqlx::query(
        "INSERT INTO pairing_tokens (pairing_key, hub_key, kind, made_at, expires_at, state) \
         VALUES (?, ?, 1, ?, ?, 'unused')",
    )
    .bind([1_u8; KEY_BYTES].as_slice())
    .bind([2_u8; KEY_BYTES].as_slice())
    .bind(ms(0))
    .bind(ms(900))
    .execute(raw)
    .await
    .expect("the token row is written");
}

fn corrupt<T: std::fmt::Debug>(outcome: Result<T, StoreError>, what: &str) -> String {
    match outcome {
        Err(StoreError::Corrupt { detail }) => detail,
        other => panic!("{what}: expected a corrupt row, got {other:?}"),
    }
}

#[tokio::test]
async fn the_rows_the_cases_start_from_are_good() {
    let scratch = Scratch::new();
    let store = scratch.open().await;
    let mut raw = scratch.raw().await;
    insert_agent(&mut raw, "18446744073709551615").await;
    insert_token(&mut raw).await;

    assert_eq!(
        store.agents().await,
        Ok(vec![AgentRecord {
            agent_id: AgentId::from_uuid(Uuid::from_u128(1)),
            key: good_key(9),
            hostname: Hostname::parse("Laptop").expect("a hostname"),
            status: AgentStatus::Approved { at: at(10) },
            counter: u64::MAX,
            last_seen: at(20),
            zone: None,
            version: None,
        }])
    );
    assert_eq!(
        store.unused_tokens(at(1)).await,
        Ok(vec![TokenRecord {
            pairing_key: good_key(1),
            hub_key: good_key(2),
            kind: BindingKind::TlsExporter,
            made_at: at(0),
            expires_at: at(900),
            state: TokenUse::Unused,
        }])
    );
}

#[tokio::test]
async fn a_pairing_summary_past_its_bounds_is_refused_as_corrupt() {
    let scratch = Scratch::new();
    let store = scratch.open().await;
    let mut raw = scratch.raw().await;
    insert_agent(&mut raw, "00000000000000000001").await;
    sqlx::query(
        "UPDATE machines SET summary_json = '{\"pausing\":[\"a\",\"b\",\"c\",\"d\",\"e\"],\
         \"pausing_more\":0,\"hub_commands\":true,\"left_out\":[],\"left_out_more\":0}' \
         WHERE id = ?",
    )
    .bind(AGENT_ID)
    .execute(&mut raw)
    .await
    .expect("the summary is changed");
    let detail = corrupt(store.summaries().await, "a summary past its bounds");
    assert!(detail.contains("summary_json"), "{detail}");
}

async fn write_counter(raw: &mut SqliteConnection, counter: &str) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO machines (id, pubkey, hostname, hostname_key, status, status_at, counter, \
         last_seen) VALUES (?, ?, 'laptop', 'laptop', 'pending', 0, ?, 0)",
    )
    .bind(AGENT_ID)
    .bind([9_u8; KEY_BYTES].as_slice())
    .bind(counter)
    .execute(raw)
    .await
    .map(drop)
}

#[tokio::test]
async fn a_counter_the_column_cant_hold_is_refused_when_written() {
    let scratch = Scratch::new();
    let _store = scratch.open().await;
    let mut raw = scratch.raw().await;
    for counter in [
        "7",
        "1844674407370955161",
        "-0000000000000000001",
        "0000000000000000000x",
    ] {
        let written = write_counter(&mut raw, counter).await;
        assert!(written.is_err(), "counter {counter:?} was kept");
    }
    let written = write_counter(&mut raw, "00000000000000000000").await;
    assert!(written.is_ok(), "counter 0 was refused: {written:?}");
}

/// A key no pairing accepts, as an SQL literal: the first small-order key.
fn small_order_literal() -> String {
    let hex: String = SMALL_ORDER_KEYS[0]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    format!("X'{hex}'")
}

/// Each damage done to a good row: its name, the column the report must
/// name, and the statement that does it.
fn agent_cases() -> Vec<(&'static str, &'static str, String)> {
    vec![
        (
            "an ID in upper case",
            "id",
            "UPDATE machines SET id = '00000000-0000-0000-0000-00000000000A'".to_owned(),
        ),
        (
            "an ID that isn't a UUID",
            "id",
            "UPDATE machines SET id = 'laptop'".to_owned(),
        ),
        (
            "a key no pairing accepts",
            "pubkey",
            format!("UPDATE machines SET pubkey = {}", small_order_literal()),
        ),
        (
            "an empty hostname",
            "hostname",
            "UPDATE machines SET hostname = ''".to_owned(),
        ),
        (
            "a counter past the largest a u64 holds",
            "counter",
            "UPDATE machines SET counter = '18446744073709551616'".to_owned(),
        ),
        (
            "a zone not shaped like a zone name",
            "zone",
            "UPDATE machines SET zone = '../etc/localtime'".to_owned(),
        ),
        (
            "a version not shaped like a version",
            "version",
            "UPDATE machines SET version = '0.6.0 beta'".to_owned(),
        ),
    ]
}

fn token_cases() -> Vec<(&'static str, &'static str, String)> {
    vec![
        (
            "a binding kind this version doesn't know",
            "kind",
            "UPDATE pairing_tokens SET kind = 7".to_owned(),
        ),
        (
            "a kind no byte holds",
            "kind",
            "UPDATE pairing_tokens SET kind = 256".to_owned(),
        ),
        (
            "a hub key no pairing accepts",
            "hub_key",
            format!(
                "UPDATE pairing_tokens SET hub_key = {}",
                small_order_literal()
            ),
        ),
    ]
}

async fn damage(raw: &mut SqliteConnection, statement: String, name: &str) {
    let done = sqlx::query(sqlx::AssertSqlSafe(statement))
        .execute(&mut *raw)
        .await
        .unwrap_or_else(|error| panic!("{name}: the damage is done: {error}"));
    assert_eq!(done.rows_affected(), 1, "{name}: one row is damaged");
}

async fn start_over(raw: &mut SqliteConnection) {
    for statement in ["DELETE FROM machines", "DELETE FROM pairing_tokens"] {
        sqlx::query(statement)
            .execute(&mut *raw)
            .await
            .expect("the registry is emptied");
    }
    insert_agent(raw, "00000000000000000007").await;
    insert_token(raw).await;
}

#[tokio::test]
async fn a_registry_row_this_version_didnt_write_is_reported_as_corrupt() {
    let scratch = Scratch::new();
    let store = scratch.open().await;
    let mut raw = scratch.raw().await;
    for (name, column, statement) in agent_cases() {
        start_over(&mut raw).await;
        damage(&mut raw, statement, name).await;
        let report = corrupt(store.agents().await, name);
        assert!(
            report.contains(&format!("column {column}:")),
            "{name}: the report names the column {column}: {report}"
        );
    }
    for (name, column, statement) in token_cases() {
        start_over(&mut raw).await;
        damage(&mut raw, statement, name).await;
        let report = corrupt(store.unused_tokens(at(1)).await, name);
        assert!(
            report.contains(&format!("column {column}:")),
            "{name}: the report names the column {column}: {report}"
        );
    }
}

/// `hub-recover` reads whether the registry was used without changing the
/// hub's database: a read-only open reads it, refuses every write, and
/// makes no database where there is none (§16, decision 185).
#[tokio::test]
async fn a_read_only_open_reads_whether_the_registry_was_used_and_writes_nothing() {
    let scratch = Scratch::new();
    let store = scratch.open().await;
    assert_eq!(store.used().await, Ok(false));
    let mut raw = scratch.raw().await;
    insert_agent(&mut raw, "00000000000000000001").await;
    raw.close()
        .await
        .expect("our connection closes, its checkpoint written");
    store.close().await;

    let read = SqliteStore::open_read_only(&scratch.path())
        .await
        .expect("the database opens to read");
    assert_eq!(read.used().await, Ok(true));
    let written = read
        .record_tls_key(domain::fleet::Fingerprint::from_digest([7; 32]))
        .await;
    assert!(written.is_err(), "a read-only store wrote: {written:?}");
    read.close().await;

    let missing = scratch.dir().join("none.db");
    assert!(SqliteStore::open_read_only(&missing).await.is_err());
    assert!(!missing.exists(), "a read-only open made a database");
}

/// A database a newer Ladderback wrote holds migrations this build doesn't
/// ship, and its registry may be kept in tables this build can't read: its
/// empty tables prove nothing, so the read-only open refuses it as `open`
/// does, and leaves it as it was (§16, decision 185).
#[tokio::test]
async fn a_read_only_open_refuses_a_database_a_newer_version_wrote() {
    let scratch = Scratch::new();
    let store = scratch.open().await;
    let mut raw = scratch.raw().await;
    sqlx::query(
        "INSERT INTO _sqlx_migrations (version, description, success, checksum, execution_time)
         VALUES (9999, 'from the future', 1, X'00', 0)",
    )
    .execute(&mut raw)
    .await
    .expect("the newer migration is recorded");
    raw.close()
        .await
        .expect("our connection closes, its checkpoint written");
    store.close().await;
    let before = std::fs::read(scratch.path()).expect("the database reads");

    let opened = SqliteStore::open_read_only(&scratch.path()).await;

    assert!(
        matches!(
            opened,
            Err(store::OpenError::NewerSchema {
                version: 9999,
                copy: None
            })
        ),
        "{opened:?}"
    );
    assert_eq!(
        std::fs::read(scratch.path()).expect("the database reads"),
        before,
        "the refused database is left as it was"
    );
}

/// A take drops the entries of the intake that lapsed before it decides,
/// a row it can't read among them, and keeps the drop when it refuses the
/// machine, so the table never holds what lapsed once a machine comes
/// (§16, decision 185).
#[tokio::test]
async fn a_take_drops_what_lapsed_even_when_it_refuses() {
    let scratch = Scratch::new();
    let store = scratch.open().await;
    let mut raw = scratch.raw().await;
    insert_agent(&mut raw, "00000000000000000001").await;
    sqlx::query(
        "INSERT INTO hub_intake (machine_id, pubkey, hostname, hostname_key, kind, address, \
         counter, entered_at, last_seen) VALUES ('00000000-0000-0000-0000-000000000002', ?, \
         'nas', 'nas', 1, 'junk', '00000000000000000000', ?, ?)",
    )
    .bind([3_u8; KEY_BYTES].as_slice())
    .bind(ms(0))
    .bind(ms(0))
    .execute(&mut raw)
    .await
    .expect("the lapsing entry is written");
    let registered = IntakeRequest {
        agent_id: AgentId::from_uuid(Uuid::from_u128(1)),
        key: good_key(9),
        hostname: Hostname::parse("Laptop").expect("a hostname"),
        kind: BindingKind::TlsExporter,
        from: IntakeFrom::Proxied,
        counter: 2,
        machine: None,
    };

    let taken = store.take_intake(&registered, at(0) + PENDING_LIFE).await;

    assert_eq!(
        taken.map(|taken| (taken.lapsed.unreadable, taken.decided)),
        Ok((1, Err(IntakeRefusal::Registered)))
    );
    let left: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM hub_intake")
        .fetch_one(&mut raw)
        .await
        .expect("the intake is counted");
    assert_eq!(left, 0, "the lapsed entry is dropped");
}

/// A write that fails in the middle of a list's approval, as a full disk
/// fails one, leaves nothing behind: the machine approved before it is no
/// agent, and every entry still waits (§16, decision 185, item 4).
#[tokio::test]
async fn a_list_whose_write_fails_midway_approves_none() {
    let scratch = Scratch::new();
    let store = scratch.open().await;
    let mut raw = scratch.raw().await;
    let waiting = |n: u8, hostname: &str| IntakeRequest {
        agent_id: AgentId::from_uuid(Uuid::from_u128(u128::from(n))),
        key: good_key(n),
        hostname: Hostname::parse(hostname).expect("a hostname"),
        kind: BindingKind::TlsExporter,
        from: IntakeFrom::Proxied,
        counter: 2,
        machine: None,
    };
    let (laptop, nas) = (waiting(4, "laptop"), waiting(5, "nas"));
    for machine in [&laptop, &nas] {
        let taken = store.take_intake(machine, at(0)).await;
        assert!(
            matches!(&taken, Ok(taken) if taken.decided.is_ok()),
            "{taken:?}"
        );
    }
    // The binding of the second machine chosen fails, after the first's
    // row, binding and entry were written.
    let refuse = format!(
        "CREATE TRIGGER refuse_second BEFORE INSERT ON machine_bindings
         WHEN NEW.machine_id = '{}'
         BEGIN SELECT RAISE(ABORT, 'boom'); END",
        nas.agent_id.as_uuid()
    );
    sqlx::query(sqlx::AssertSqlSafe(refuse))
        .execute(&mut raw)
        .await
        .expect("the fault is set up");
    let chosen =
        ApprovalSelection::new(vec![(laptop.agent_id, laptop.key), (nas.agent_id, nas.key)])
            .expect("a selection");

    let approved = store.approve_intake_list(&chosen, at(10)).await;

    assert!(
        matches!(approved, Err(StoreError::Unavailable { .. })),
        "{approved:?}"
    );
    assert_eq!(store.agents().await, Ok(Vec::new()));
    let waiting = store.intake(at(10)).await.expect("the intake is read");
    assert_eq!(
        waiting
            .entries
            .iter()
            .map(|entry| entry.agent_id)
            .collect::<Vec<_>>(),
        [laptop.agent_id, nas.agent_id]
    );
    let bound: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM machine_bindings")
        .fetch_one(&mut raw)
        .await
        .expect("the bindings are counted");
    assert_eq!(bound, 0, "no binding is left");
}
