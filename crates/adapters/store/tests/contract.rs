//! The SQLite store against the operation store's, the schedule store's,
//! the API token store's, the session store's, the stats store's and the
//! proposal store's contract suites, the ones the in-memory fakes pass too,
//! so the fakes can't drift from the real thing.

mod support;

use std::sync::{Arc, Mutex};

use app::contract;
use app::ports::{ApiTokenStore, ProposalStore, ScheduleStore, SessionStore, StatsStore};
use async_trait::async_trait;
use support::*;

#[tokio::test]
async fn sqlite_store_meets_the_operation_store_contract() {
    let scratch = Scratch::new();
    let store = scratch.open().await;
    within(
        120,
        "the contract suite",
        contract::operation_store::run(&store),
    )
    .await;
    store.close().await;
}

#[tokio::test]
async fn sqlite_store_recovers_its_unfinished_operations() {
    let scratch = Scratch::new();
    let store = scratch.open().await;
    within(
        120,
        "the recovery contract suite",
        contract::operation_store::run_recovery(&store),
    )
    .await;
    store.close().await;
}

/// A new scratch database for each `empty`, and the last one opened again
/// for `reopened`, as the daemon opens its file on a restart.
#[derive(Default)]
struct SqliteFiles(Mutex<Vec<Scratch>>);

impl SqliteFiles {
    async fn new_store(&self) -> store::SqliteStore {
        let scratch = Scratch::new();
        let store = scratch.open().await;
        self.0.lock().unwrap().push(scratch);
        store
    }

    /// A new scratch database, on a hub that has registered `machines`.
    async fn new_store_knowing(
        &self,
        machines: impl IntoIterator<Item = domain::AgentId>,
    ) -> store::SqliteStore {
        let store = self.new_store().await;
        let path = self
            .0
            .lock()
            .unwrap()
            .last()
            .expect("a store was opened")
            .path();
        let mut raw = raw_connection(&path).await;
        for machine in machines {
            register_machine(&mut raw, machine).await;
        }
        store
    }

    /// Where the prune `operation`'s worker takes its hold, beside the last
    /// database, its folder made.
    fn hold_path(&self, operation: domain::OperationId) -> std::path::PathBuf {
        let path = self
            .0
            .lock()
            .unwrap()
            .last()
            .expect("a store was opened")
            .path();
        let holds = path
            .parent()
            .expect("the database is in a folder")
            .join(domain::fleet::DELETION_HOLDS);
        std::fs::create_dir_all(&holds).expect("the holds' folder");
        holds.join(domain::fleet::deletion_hold_file(operation))
    }

    async fn last_store(&self) -> store::SqliteStore {
        let path = self
            .0
            .lock()
            .unwrap()
            .last()
            .expect("a store was opened")
            .path();
        store::SqliteStore::open(&path)
            .await
            .expect("the scratch database opens again")
    }
}

#[async_trait]
impl contract::schedule_store::ScheduleHarness for SqliteFiles {
    async fn empty(&self) -> Arc<dyn ScheduleStore> {
        Arc::new(self.new_store().await)
    }

    async fn reopened(&self) -> Arc<dyn ScheduleStore> {
        Arc::new(self.last_store().await)
    }

    async fn operations(&self) -> Arc<dyn app::ports::OperationStore> {
        Arc::new(self.last_store().await)
    }
}

#[async_trait]
impl contract::api_token_store::ApiTokenHarness for SqliteFiles {
    async fn empty(&self) -> Arc<dyn ApiTokenStore> {
        Arc::new(self.new_store().await)
    }

    async fn reopened(&self) -> Arc<dyn ApiTokenStore> {
        Arc::new(self.last_store().await)
    }
}

#[async_trait]
impl contract::session_store::SessionHarness for SqliteFiles {
    async fn empty(&self) -> Arc<dyn SessionStore> {
        Arc::new(self.new_store().await)
    }

    async fn reopened(&self) -> Arc<dyn SessionStore> {
        Arc::new(self.last_store().await)
    }
}

#[async_trait]
impl contract::stats_store::StatsHarness for SqliteFiles {
    async fn empty(&self) -> Arc<dyn StatsStore> {
        Arc::new(self.new_store().await)
    }

    async fn reopened(&self) -> Arc<dyn StatsStore> {
        Arc::new(self.last_store().await)
    }
}

#[async_trait]
impl contract::run_log::RunLogHarness for SqliteFiles {
    async fn empty(&self) -> Arc<dyn app::ports::RunLogStore> {
        Arc::new(self.new_store().await)
    }

    async fn reopened(&self) -> Arc<dyn app::ports::RunLogStore> {
        Arc::new(self.last_store().await)
    }

    async fn operations(&self) -> Arc<dyn app::ports::OperationStore> {
        Arc::new(self.last_store().await)
    }
}

#[tokio::test]
async fn sqlite_store_meets_the_run_log_contract() {
    within(
        120,
        "the run log contract suite",
        contract::run_log::run(&SqliteFiles::default()),
    )
    .await;
}

#[tokio::test]
async fn sqlite_store_meets_the_schedule_store_contract() {
    within(
        120,
        "the schedule store contract suite",
        contract::schedule_store::run(&SqliteFiles::default()),
    )
    .await;
}

#[tokio::test]
async fn sqlite_store_replans_a_changed_schedule() {
    within(
        120,
        "the replanned schedule contract suite",
        contract::schedule_store::run_replan(&SqliteFiles::default()),
    )
    .await;
}

#[tokio::test]
async fn sqlite_store_keeps_each_plans_pending_retry() {
    within(
        120,
        "the pending retry contract suite",
        contract::schedule_store::run_retries(&SqliteFiles::default()),
    )
    .await;
}

#[tokio::test]
async fn sqlite_store_keeps_the_last_release_check() {
    within(
        120,
        "the release check contract suite",
        contract::schedule_store::run_release_check(&SqliteFiles::default()),
    )
    .await;
}

#[tokio::test]
async fn sqlite_store_keeps_each_repositorys_planned_maintenance() {
    within(
        120,
        "the planned maintenance contract suite",
        contract::schedule_store::run_maintenance(&SqliteFiles::default()),
    )
    .await;
}

#[tokio::test]
async fn sqlite_store_keeps_the_newest_skipped_runs() {
    within(
        120,
        "the skipped runs contract suite",
        contract::schedule_store::run_skipped(&SqliteFiles::default()),
    )
    .await;
}

#[tokio::test]
async fn sqlite_store_meets_the_schedule_store_contract_for_told_overdue_episodes() {
    within(
        120,
        "the told overdue episodes contract suite",
        contract::schedule_store::run_overdue_told(&SqliteFiles::default()),
    )
    .await;
}

#[tokio::test]
async fn sqlite_store_keeps_what_scheduled_prunes_found_of_restic() {
    within(
        120,
        "the judgments of restic contract suite",
        contract::schedule_store::run_restic_judgments(&SqliteFiles::default()),
    )
    .await;
}

#[tokio::test]
async fn sqlite_store_lets_no_later_look_bring_back_restic_writing() {
    within(
        120,
        "the quiet judgments of restic contract suite",
        contract::schedule_store::run_restic_quiet(&SqliteFiles::default()),
    )
    .await;
}

#[tokio::test]
async fn sqlite_store_meets_the_schedule_store_contract_for_queued_runs() {
    within(
        120,
        "the queued runs contract suite",
        contract::schedule_store::run_skip_queued(&SqliteFiles::default()),
    )
    .await;
}

#[tokio::test]
async fn sqlite_store_meets_the_api_token_store_contract() {
    within(
        120,
        "the API token store contract suite",
        contract::api_token_store::run(&SqliteFiles::default()),
    )
    .await;
}

#[tokio::test]
async fn sqlite_store_meets_the_session_store_contract() {
    within(
        120,
        "the session store contract suite",
        contract::session_store::run(&SqliteFiles::default()),
    )
    .await;
}

#[tokio::test]
async fn sqlite_store_meets_the_stats_store_contract() {
    within(
        120,
        "the stats store contract suite",
        contract::stats_store::run(&SqliteFiles::default()),
    )
    .await;
}

#[async_trait]
impl contract::proposal_store::ProposalHarness for SqliteFiles {
    async fn empty(&self) -> Arc<dyn ProposalStore> {
        Arc::new(self.new_store().await)
    }

    async fn reopened(&self) -> Arc<dyn ProposalStore> {
        Arc::new(self.last_store().await)
    }
}

#[tokio::test]
async fn sqlite_store_meets_the_proposal_store_contract() {
    within(
        120,
        "the proposal store contract suite",
        contract::proposal_store::run(&SqliteFiles::default()),
    )
    .await;
}

#[async_trait]
impl contract::agent_registry::AgentRegistryHarness for SqliteFiles {
    async fn empty(&self) -> Arc<dyn app::ports::AgentRegistry> {
        Arc::new(self.new_store().await)
    }

    async fn reopened(&self) -> Arc<dyn app::ports::AgentRegistry> {
        Arc::new(self.last_store().await)
    }
    /// A row of `hub_intake` in the last store opened that this build can't
    /// read: its address names no bucket, though every `CHECK` holds.
    async fn plant_unreadable_intake(&self, entered_at: domain::Timestamp) {
        self.plant_intake_row(
            "ffffffff-ffff-4fff-bfff-ffffffffffff",
            &[0xee; 32],
            entered_at,
        )
        .await;
    }

    async fn plant_unreadable_intake_under(
        &self,
        agent_id: domain::AgentId,
        key: domain::fleet::PublicKey,
        entered_at: domain::Timestamp,
    ) {
        let id = agent_id.as_uuid().hyphenated().to_string();
        self.plant_intake_row(&id, key.as_bytes(), entered_at).await;
    }

    async fn plant_agent(&self, agent: &domain::fleet::AgentRecord) {
        let (status, status_at) = match agent.status {
            domain::fleet::AgentStatus::Pending { since } => ("pending", since),
            domain::fleet::AgentStatus::Approved { at } => ("approved", at),
        };
        let path = self
            .0
            .lock()
            .unwrap()
            .last()
            .expect("a store was opened")
            .path();
        let mut raw = raw_connection(&path).await;
        sqlx::query(
            "INSERT INTO machines (id, pubkey, hostname, hostname_key, status, status_at, \
             counter, last_seen) VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(agent.agent_id.as_uuid().hyphenated().to_string())
        .bind(agent.key.as_bytes().as_slice())
        .bind(agent.hostname.as_str())
        .bind(
            domain::fleet::HostnameKey::of(&agent.hostname)
                .as_str()
                .to_owned(),
        )
        .bind(status)
        .bind(status_at.as_millisecond())
        .bind(format!("{:020}", agent.counter))
        .bind(agent.last_seen.as_millisecond())
        .execute(&mut raw)
        .await
        .expect("the agent is planted");
    }

    async fn plant_unreadable_summary(
        &self,
        agent_id: domain::AgentId,
        key: domain::fleet::PublicKey,
    ) {
        let path = self
            .0
            .lock()
            .unwrap()
            .last()
            .expect("a store was opened")
            .path();
        let mut raw = raw_connection(&path).await;
        let mut planted = 0;
        for update in [
            "UPDATE machines SET summary_json = '{\"pausing\":7}' WHERE id = ? AND pubkey = ?",
            "UPDATE hub_intake SET summary_json = '{\"pausing\":7}' \
             WHERE machine_id = ? AND pubkey = ?",
        ] {
            planted += sqlx::query(update)
                .bind(agent_id.as_uuid().hyphenated().to_string())
                .bind(key.as_bytes().as_slice())
                .execute(&mut raw)
                .await
                .expect("the summary is planted")
                .rows_affected();
        }
        assert_eq!(planted, 1, "one row holds the machine");
    }
}

impl SqliteFiles {
    /// A row of `hub_intake` under `machine_id` and `pubkey` in the last
    /// store opened that this build can't read: its address names no
    /// bucket, though every `CHECK` holds.
    async fn plant_intake_row(
        &self,
        machine_id: &str,
        pubkey: &[u8],
        entered_at: domain::Timestamp,
    ) {
        let path = self
            .0
            .lock()
            .unwrap()
            .last()
            .expect("a store was opened")
            .path();
        let mut raw = raw_connection(&path).await;
        sqlx::query(
            "INSERT INTO hub_intake (machine_id, pubkey, hostname, hostname_key, kind, address, \
             counter, entered_at, last_seen) VALUES (?, ?, 'planted', 'planted', 1, 'junk', \
             '00000000000000000000', ?, ?)",
        )
        .bind(machine_id)
        .bind(pubkey)
        .bind(entered_at.as_millisecond())
        .bind(entered_at.as_millisecond())
        .execute(&mut raw)
        .await
        .expect("the unreadable entry is planted");
    }
}

#[tokio::test]
async fn sqlite_store_meets_the_agent_registry_contract() {
    within(
        120,
        "the agent registry contract suite",
        contract::agent_registry::run(&SqliteFiles::default()),
    )
    .await;
}

#[async_trait]
impl contract::outbox::OutboxHarness for SqliteFiles {
    async fn empty(&self) -> Arc<dyn app::ports::Outbox> {
        Arc::new(self.new_store().await)
    }

    async fn reopened(&self) -> Arc<dyn app::ports::Outbox> {
        Arc::new(self.last_store().await)
    }
}

#[tokio::test]
async fn sqlite_store_meets_the_outbox_contract() {
    within(
        120,
        "the outbox contract suite",
        contract::outbox::run(&SqliteFiles::default()),
    )
    .await;
}

#[async_trait]
impl contract::outbox::ReportInboxHarness for SqliteFiles {
    async fn empty(&self) -> Arc<dyn app::ports::ReportInbox> {
        Arc::new(self.new_store_knowing(contract::outbox::MACHINES).await)
    }

    async fn reopened(&self) -> Arc<dyn app::ports::ReportInbox> {
        Arc::new(self.last_store().await)
    }
}

#[tokio::test]
async fn sqlite_store_meets_the_report_inbox_contract() {
    within(
        120,
        "the report inbox contract suite",
        contract::outbox::run_inbox(&SqliteFiles::default()),
    )
    .await;
}

#[async_trait]
impl contract::ownership_registry::OwnershipRegistryHarness for SqliteFiles {
    async fn empty(&self) -> Arc<dyn app::ports::OwnershipRegistry> {
        Arc::new(
            self.new_store_knowing(contract::ownership_registry::machines())
                .await,
        )
    }

    async fn reopened(&self) -> Arc<dyn app::ports::OwnershipRegistry> {
        Arc::new(self.last_store().await)
    }

    async fn remove(&self, agent: domain::AgentId) {
        let path = self
            .0
            .lock()
            .unwrap()
            .last()
            .expect("a store was opened")
            .path();
        let mut raw = raw_connection(&path).await;
        sqlx::query("DELETE FROM machines WHERE id = ?")
            .bind(agent.as_uuid().to_string())
            .execute(&mut raw)
            .await
            .expect("the machine is removed");
    }

    async fn pend(&self, agent: domain::AgentId) {
        let path = self
            .0
            .lock()
            .unwrap()
            .last()
            .expect("a store was opened")
            .path();
        let mut raw = raw_connection(&path).await;
        sqlx::query("UPDATE machines SET status = 'pending' WHERE id = ?")
            .bind(agent.as_uuid().to_string())
            .execute(&mut raw)
            .await
            .expect("the machine waits for approval");
    }
}

#[tokio::test]
async fn sqlite_store_meets_the_ownership_registry_contract() {
    within(
        120,
        "the ownership registry contract suite",
        contract::ownership_registry::run(&SqliteFiles::default()),
    )
    .await;
}

#[async_trait]
impl contract::lease_cache::LeaseCacheHarness for SqliteFiles {
    async fn empty(&self) -> Arc<dyn app::ports::LeaseCache> {
        Arc::new(self.new_store().await)
    }

    async fn reopened(&self) -> Arc<dyn app::ports::LeaseCache> {
        Arc::new(self.last_store().await)
    }

    async fn damage_hold(&self, damage: app::fakes::HoldDamage) {
        // A key of 31 bytes, past the schema's CHECKs, as damage leaves
        // it; and, damaged whole, an end past any time.
        let path = self
            .0
            .lock()
            .unwrap()
            .last()
            .expect("a store was opened")
            .path();
        let mut conn = raw_connection(&path).await;
        sqlx::query("PRAGMA ignore_check_constraints = ON")
            .execute(&mut conn)
            .await
            .unwrap();
        let update = match damage {
            app::fakes::HoldDamage::Key => {
                "UPDATE machine_hold_after_leaving SET hub_key = zeroblob(31)"
            }
            app::fakes::HoldDamage::Whole => {
                "UPDATE machine_hold_after_leaving SET hub_key = zeroblob(31), until = 9223372036854775807"
            }
        };
        sqlx::query(update).execute(&mut conn).await.unwrap();
    }
}

#[tokio::test]
async fn sqlite_store_meets_the_lease_cache_contract() {
    within(
        120,
        "the lease cache contract suite",
        contract::lease_cache::run(&SqliteFiles::default()),
    )
    .await;
}

#[async_trait]
impl contract::daily_copy::DailyCopyHarness for SqliteFiles {
    async fn empty(&self) -> Arc<dyn app::ports::DailyCopy> {
        Arc::new(self.new_store().await)
    }

    async fn reopened(&self) -> Arc<dyn app::ports::DailyCopy> {
        Arc::new(self.last_store().await)
    }
}

#[async_trait]
impl contract::command_ledger::CommandLedgerHarness for SqliteFiles {
    async fn empty(&self) -> Arc<dyn app::ports::CommandLedger> {
        Arc::new(self.new_store().await)
    }

    async fn reopened(&self) -> Arc<dyn app::ports::CommandLedger> {
        Arc::new(self.last_store().await)
    }
}

#[tokio::test]
async fn sqlite_store_meets_the_daily_copy_contract() {
    within(
        120,
        "the daily copy contract suite",
        contract::daily_copy::run(&SqliteFiles::default()),
    )
    .await;
}

#[async_trait]
impl contract::drive_flush::DriveFlushHarness for SqliteFiles {
    async fn open(&self) -> Arc<dyn app::ports::DriveFlush> {
        Arc::new(self.new_store().await)
    }

    async fn closed(&self) -> Arc<dyn app::ports::DriveFlush> {
        let store = self.new_store().await;
        store.close().await;
        Arc::new(store)
    }
}

#[tokio::test]
async fn sqlite_store_meets_the_drive_flush_contract() {
    within(
        120,
        "the drive flush contract suite",
        contract::drive_flush::run(&SqliteFiles::default()),
    )
    .await;
}

#[async_trait]
impl contract::deletion_guard::DeletionGuardHarness for SqliteFiles {
    async fn empty(&self) -> Arc<dyn app::ports::DeletionGuard> {
        Arc::new(self.new_store().await)
    }

    async fn reopened(&self) -> Arc<dyn app::ports::DeletionGuard> {
        Arc::new(self.last_store().await)
    }

    /// Creates the prune's hold beside the last database, as its worker
    /// does, and locks it through a file of its own: a lock on another
    /// open file of the same file conflicts, as another process's does.
    async fn worker_holds(&self, operation: domain::OperationId) -> Box<dyn Send> {
        let file = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(self.hold_path(operation))
            .expect("the hold opens");
        file.try_lock().expect("the hold is free");
        Box::new(file)
    }

    /// Leaves the hold readable but not writable: the store opens it for
    /// writing, as `flock` on some network file systems needs, so it can't
    /// lock it.
    async fn unopenable_hold(&self, operation: domain::OperationId) {
        use std::os::unix::fs::PermissionsExt as _;

        let path = self.hold_path(operation);
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o400))
            .expect("the hold's permissions change");
    }
}

#[tokio::test]
async fn sqlite_store_meets_the_deletion_guard_contract() {
    within(
        120,
        "the deletion guard contract suite",
        contract::deletion_guard::run(&SqliteFiles::default()),
    )
    .await;
}

#[tokio::test]
async fn sqlite_store_meets_the_pairing_attempt_contract() {
    within(
        120,
        "the pairing attempt contract suite",
        contract::deletion_guard::run_attempts(&SqliteFiles::default()),
    )
    .await;
}

#[tokio::test]
async fn sqlite_store_meets_the_command_ledger_contract() {
    within(
        120,
        "the command ledger contract suite",
        contract::command_ledger::run(&SqliteFiles::default()),
    )
    .await;
}

/// The SQLite store keeps a hold after leaving whose end can't be read as
/// a fault, refusing the hub's own claim rather than granting it, until the
/// machine's next `Hello` replaces the end, which then counts as a new hold
/// (I1; #2078, plan D12).
#[tokio::test]
async fn i1_a_hold_after_leaving_whose_end_cant_be_read_is_replaced_by_the_next() {
    use app::ports::OwnershipRegistry as _;
    use domain::maintenance::{ClaimRefused, Heard, StartWindow};

    let files = SqliteFiles::default();
    let store = files
        .new_store_knowing(contract::ownership_registry::machines())
        .await;
    let laptop = domain::AgentId::from_uuid(domain::Uuid::from_u128(1));
    let hub = domain::AgentId::from_uuid(domain::Uuid::from_u128(100));
    let photos = domain::RepositoryId::parse(&"a".repeat(64)).unwrap();
    let at = |seconds: i64| domain::Timestamp::from_second(1_800_000_000 + seconds).unwrap();
    assert_eq!(
        store
            .hear_hold_after_leaving(laptop, at(100), at(0))
            .await
            .unwrap(),
        Heard::New
    );
    let path = files.0.lock().unwrap().last().expect("a store").path();
    let mut raw = raw_connection(&path).await;
    sqlx::query("UPDATE hub_holds_after_leaving SET until = ?1 WHERE machine_id = ?2")
        .bind(i64::MAX)
        .bind(laptop.as_uuid().to_string())
        .execute(&mut raw)
        .await
        .expect("the end is made unreadable");
    let claimed = store
        .claim_own(hub, &photos, at(10), &StartWindow::default(), false)
        .await;
    assert!(
        matches!(claimed, Err(app::ports::StoreError::Corrupt { .. })),
        "{claimed:?}"
    );
    assert_eq!(
        store
            .hear_hold_after_leaving(laptop, at(200), at(20))
            .await
            .unwrap(),
        Heard::New,
        "an end that can't be read is replaced"
    );
    let refused = store
        .claim_own(hub, &photos, at(30), &StartWindow::default(), false)
        .await
        .unwrap();
    assert_eq!(
        refused,
        Err(ClaimRefused::HeldAfterLeaving {
            machine: laptop,
            until: at(200)
        }),
        "the new hold awaits the machine's report, so it refuses every repository"
    );
    assert!(
        store
            .claim_own(hub, &photos, at(200), &StartWindow::default(), false)
            .await
            .unwrap()
            .is_ok(),
        "granted at the new end"
    );
}

/// An end below the times the hub reads is a fault too, not an end long
/// past: the SQLite store refuses the hub's own claim and the holds read
/// rather than drop the hold unread (I1; #2078, plan D12).
#[tokio::test]
async fn i1_a_hold_after_leaving_whose_end_is_below_any_time_isnt_taken_as_ended() {
    use app::ports::OwnershipRegistry as _;
    use domain::maintenance::{Heard, StartWindow};

    let files = SqliteFiles::default();
    let store = files
        .new_store_knowing(contract::ownership_registry::machines())
        .await;
    let laptop = domain::AgentId::from_uuid(domain::Uuid::from_u128(1));
    let hub = domain::AgentId::from_uuid(domain::Uuid::from_u128(100));
    let photos = domain::RepositoryId::parse(&"a".repeat(64)).unwrap();
    let at = |seconds: i64| domain::Timestamp::from_second(1_800_000_000 + seconds).unwrap();
    assert_eq!(
        store
            .hear_hold_after_leaving(laptop, at(100), at(0))
            .await
            .unwrap(),
        Heard::New
    );
    let path = files.0.lock().unwrap().last().expect("a store").path();
    let mut raw = raw_connection(&path).await;
    sqlx::query("UPDATE hub_holds_after_leaving SET until = ?1 WHERE machine_id = ?2")
        .bind(i64::MIN)
        .bind(laptop.as_uuid().to_string())
        .execute(&mut raw)
        .await
        .expect("the end is made unreadable");
    let claimed = store
        .claim_own(hub, &photos, at(10), &StartWindow::default(), false)
        .await;
    assert!(
        matches!(claimed, Err(app::ports::StoreError::Corrupt { .. })),
        "{claimed:?}"
    );
    let read = store.holds_after_leaving(at(10)).await;
    assert!(
        matches!(read, Err(app::ports::StoreError::Corrupt { .. })),
        "{read:?}"
    );
}

/// Another machine's report fails whole while a hold after leaving's end
/// can't be read, granting nothing, until the held machine's next `Hello`
/// replaces the end; the claim is then refused for the new hold (I1;
/// #2078).
#[tokio::test]
async fn i1_a_report_fails_while_a_hold_after_leavings_end_cant_be_read() {
    use app::ports::OwnershipRegistry as _;
    use domain::maintenance::{
        ClaimOutcome, ClaimRefused, Heard, RepositoryReport, RepositoryReports, StartWindow,
    };
    use domain::planning::Maintenance;

    let files = SqliteFiles::default();
    let store = files
        .new_store_knowing(contract::ownership_registry::machines())
        .await;
    let laptop = domain::AgentId::from_uuid(domain::Uuid::from_u128(1));
    let desktop = domain::AgentId::from_uuid(domain::Uuid::from_u128(2));
    let photos = domain::RepositoryId::parse(&"a".repeat(64)).unwrap();
    let at = |seconds: i64| domain::Timestamp::from_second(1_800_000_000 + seconds).unwrap();
    let naming = |request| {
        RepositoryReports::new(vec![RepositoryReport {
            repository: photos.clone(),
            request,
            holds_other_agents_snapshots: false,
            floor: None,
        }])
    };
    assert_eq!(
        store
            .hear_hold_after_leaving(laptop, at(100), at(0))
            .await
            .unwrap(),
        Heard::New
    );
    let path = files.0.lock().unwrap().last().expect("a store").path();
    let mut raw = raw_connection(&path).await;
    sqlx::query("UPDATE hub_holds_after_leaving SET until = ?1 WHERE machine_id = ?2")
        .bind(i64::MAX)
        .bind(laptop.as_uuid().to_string())
        .execute(&mut raw)
        .await
        .expect("the end is made unreadable");
    let claimed = store
        .report(
            desktop,
            &naming(Maintenance::Local),
            &[],
            at(10),
            &StartWindow::default(),
            false,
        )
        .await;
    assert!(
        matches!(claimed, Err(app::ports::StoreError::Corrupt { .. })),
        "{claimed:?}"
    );
    assert_eq!(
        store.ownership(&photos).await.unwrap().lease,
        None,
        "no lease is written"
    );
    assert_eq!(
        store
            .hear_hold_after_leaving(laptop, at(200), at(20))
            .await
            .unwrap(),
        Heard::New,
        "an end that can't be read is replaced"
    );
    store
        .report(
            laptop,
            &naming(Maintenance::Hub),
            &[],
            at(30),
            &StartWindow::default(),
            false,
        )
        .await
        .unwrap();
    let refused = store
        .report(
            desktop,
            &naming(Maintenance::Local),
            &[],
            at(40),
            &StartWindow::default(),
            false,
        )
        .await
        .unwrap();
    let app::ports::ReportKept::Stored(_, refused) = refused else {
        panic!("the report is stored: {refused:?}");
    };
    assert_eq!(
        refused
            .into_iter()
            .map(|decision| decision.outcome)
            .collect::<Vec<_>>(),
        vec![ClaimOutcome::Refused(ClaimRefused::HeldAfterLeaving {
            machine: laptop,
            until: at(200)
        })],
        "refused for the new hold"
    );
    assert_eq!(store.ownership(&photos).await.unwrap().lease, None);
}
