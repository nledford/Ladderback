mod index_noticed;
mod packs_noticed;
mod recovery;
mod serialization;

use domain::execution::logged_entry::{LoggedEntry, RestoredTo};
use domain::execution::refusal::SettingRefusal;
use domain::execution::{
    FailureReason, HookEnd, HookLevel, HookPlace, LifecycleError, MAX_STORED_WARNINGS, Operation,
    OperationKind, OperationStatus, RepositoryHalf, Target, Transition, Trigger, TurnRefusal,
    Warning, WarningKind,
};
use domain::{OperationId, PlanId, RepositoryAlias, RepositoryId, SnapshotId, Timestamp, Uuid};

use crate::ports::{
    BackupSummary, CheckSummary, EngineResult, HistoryPage, HistoryQuery, OperationDetail,
    OperationRecord, OperationStore, PageSize, PruneSummary, RunsOf,
};

/// Run against an empty store: the first check is that it lists nothing. The
/// suite saves a few hundred operations, so a store behind a network or a
/// disk should be a scratch one.
pub async fn run(store: &dyn OperationStore) {
    let fixtures = Fixtures::new();
    assert!(
        fixtures.is_some(),
        "the suite's own fixture IDs are valid IDs"
    );
    let Some(fx) = fixtures else { return };

    an_empty_log_lists_nothing(store).await;
    an_operation_that_was_never_saved_is_not_found(store).await;
    a_saved_operation_reads_back_as_it_was_saved(store, &fx).await;
    a_later_save_replaces_the_earlier_one(store, &fx).await;
    every_status_and_failure_reason_reads_back(store).await;
    every_kind_and_trigger_reads_back(store, &fx).await;
    every_result_reads_back(store, &fx).await;
    a_maintenance_operation_keeps_the_alias_it_ran_under(store, &fx).await;
    an_operation_keeps_the_entry_it_read(store, &fx).await;
    a_restore_keeps_where_it_went(store, &fx).await;
    an_operation_keeps_the_locations_its_choice_saw(store, &fx).await;
    warnings_read_back_whole_and_in_order(store).await;
    a_later_save_replaces_the_warnings_too(store).await;
    one_operations_warnings_are_not_anothers(store).await;
    warnings_past_the_cap_are_counted_not_stored(store).await;
    a_new_kind_past_the_cap_is_stored(store).await;
    history_names_each_operations_warnings_by_kind(store).await;
    times_are_kept_to_the_millisecond(store).await;
    history_cases(store, &fx).await;
    serialization::run(store, &fx).await;
}

/// The cases for reading the log back as history, page by page and plan by
/// plan.
async fn history_cases(store: &dyn OperationStore, fx: &Fixtures) {
    history_lists_the_newest_operation_first(store, fx).await;
    a_page_ends_at_its_limit_and_says_whether_more_remain(store, fx).await;
    a_page_continues_after_any_cursor(store, fx).await;
    history_can_be_limited_to_one_plan(store, fx).await;
    history_can_be_limited_to_a_queued_at_window(store).await;
    history_can_be_limited_to_a_repositorys_runs_of_one_kind(store).await;
    a_plan_ever_succeeded_only_if_one_of_its_own_operations_did(store).await;
    a_plans_unfinished_backup_is_found_however_far_back(store).await;
    index_noticed::run(store).await;
    packs_noticed::run(store).await;
}

/// The cases for ending what a stopped daemon left behind: every queued or
/// running operation ends failed with `DaemonStopped` and a running
/// maintenance operation stops holding its repository.
///
/// Unlike [`run`], which leaves unfinished operations in the log, this needs
/// its own FRESH, empty store: the cases count exactly the operations they
/// end.
pub async fn run_recovery(store: &dyn OperationStore) {
    recovery::run(store).await;
}

/// IDs the suite can't build without a fallible parse.
struct Fixtures {
    home: PlanId,
    docs: PlanId,
    photos: PlanId,
    music: PlanId,
    videos: PlanId,
    empty: PlanId,
    repository: RepositoryId,
    snapshot: SnapshotId,
    parent: SnapshotId,
    alias: RepositoryAlias,
    /// The alias `repository` goes by after it was renamed.
    renamed: RepositoryAlias,
}

impl Fixtures {
    fn new() -> Option<Self> {
        Some(Self {
            home: PlanId::parse("demo-home").ok()?,
            docs: PlanId::parse("demo-docs").ok()?,
            photos: PlanId::parse("demo-photos").ok()?,
            music: PlanId::parse("demo-music").ok()?,
            videos: PlanId::parse("demo-videos").ok()?,
            empty: PlanId::parse("demo-empty").ok()?,
            repository: RepositoryId::parse(&"ab".repeat(32)).ok()?,
            snapshot: SnapshotId::parse(&"cd".repeat(32)).ok()?,
            parent: SnapshotId::parse(&"ef".repeat(32)).ok()?,
            alias: RepositoryAlias::parse("demo").ok()?,
            renamed: RepositoryAlias::parse("demo-nas").ok()?,
        })
    }
}

fn id(n: u128) -> OperationId {
    OperationId::from_uuid(Uuid::from_u128(n))
}

/// A waiting maintenance run's refused turn, for each refusal, naming the
/// repository's alias or the operation that held it (decision 75, point 8).
fn turn_refusals() -> Vec<FailureReason> {
    let busy = TurnRefusal::Busy { running: id(0x3f) };
    let named = RepositoryAlias::parse("nas").map_or_else(
        |_| Vec::new(),
        |alias| {
            vec![
                TurnRefusal::RepositoryUnknown {
                    alias: alias.clone(),
                },
                TurnRefusal::NotOwner {
                    alias: alias.clone(),
                },
                TurnRefusal::NoLease {
                    alias: alias.clone(),
                },
                TurnRefusal::PruneHeld { alias },
            ]
        },
    );
    named
        .into_iter()
        .chain([busy])
        .map(FailureReason::TurnRefused)
        .collect()
}

/// `seconds` after a fixed instant, on a whole second.
fn at(seconds: i64) -> Timestamp {
    Timestamp::constant(1_800_000_000 + seconds, 0)
}

/// A queued backup of `plan`, or of no plan.
fn queued(n: u128, plan: Option<&PlanId>) -> Operation {
    let target = Target {
        plan: plan.cloned(),
        repository: None,
    };
    Operation::queue(
        id(n),
        OperationKind::Backup,
        Trigger::Schedule,
        target,
        at(0),
    )
}

/// A lifecycle step of the suite's own setup must be allowed.
fn applied(step: Result<(), LifecycleError>) {
    assert!(
        step.is_ok(),
        "the suite broke the operation's lifecycle: {step:?}"
    );
}

fn started(mut op: Operation) -> Operation {
    applied(op.start(at(10)));
    op
}

fn succeeded(op: Operation) -> Operation {
    let mut op = started(op);
    applied(op.succeed(at(70)));
    op
}

fn failed(op: Operation, reason: FailureReason) -> Operation {
    let mut op = started(op);
    applied(op.fail(reason, at(70)));
    op
}

fn unreadable(item: &str) -> Warning {
    Warning {
        kind: WarningKind::SourceUnreadable,
        item: Some(item.to_owned()),
        during: "backup".to_owned(),
        detail: "permission denied".to_owned(),
    }
}

async fn save(store: &dyn OperationStore, op: &Operation, result: Option<&EngineResult>) {
    let saved = store.save(op, result).await;
    assert!(
        saved.is_ok(),
        "saving operation {} failed: {saved:?}",
        op.id().as_uuid()
    );
}

/// The operation as stored; the check that it exists is made here.
async fn read(store: &dyn OperationStore, id: OperationId) -> Option<OperationDetail> {
    let found = store.get(id).await;
    assert!(
        found.is_ok(),
        "reading operation {} failed: {found:?}",
        id.as_uuid()
    );
    found.unwrap_or(None)
}

async fn page(store: &dyn OperationStore, query: &HistoryQuery) -> HistoryPage {
    let listed = store.list(query).await;
    assert!(listed.is_ok(), "listing {query:?} failed: {listed:?}");
    listed.unwrap_or(HistoryPage {
        operations: Vec::new(),
        next: None,
    })
}

fn ids(records: &[OperationRecord]) -> Vec<OperationId> {
    records.iter().map(|record| record.id).collect()
}

fn query(plan: Option<&PlanId>, after: Option<OperationId>, limit: usize) -> HistoryQuery {
    HistoryQuery {
        plan: plan.cloned(),
        runs: None,
        after,
        limit: PageSize::new(limit),
        since: None,
        until: None,
    }
}

/// Every page of one listing, in order, checking each page's shape on the way:
/// no longer than `size`, newest first with no ID twice, entirely below the
/// cursor it continues from, and ending at its `next`.
async fn listing(
    store: &dyn OperationStore,
    plan: Option<&PlanId>,
    size: usize,
) -> Vec<OperationRecord> {
    const MOST_PAGES: usize = 10_000;
    let mut records = Vec::new();
    let mut after = None;
    let mut ended = false;
    for _ in 0..MOST_PAGES {
        let this = page(store, &query(plan, after, size)).await;
        let listed = ids(&this.operations);
        assert!(
            listed.len() <= size,
            "a page holds at most {size}: {listed:?}"
        );
        assert!(
            listed.is_sorted_by(|a, b| a > b),
            "a page lists the newest first, each operation once: {listed:?}"
        );
        if let Some(cursor) = after {
            assert!(
                listed.iter().all(|each| *each < cursor),
                "a page after {} holds only older operations: {listed:?}",
                cursor.as_uuid()
            );
        }
        records.extend(this.operations);
        let Some(next) = this.next else {
            ended = true;
            break;
        };
        assert_eq!(
            listed.last(),
            Some(&next),
            "`next` is the last operation of its page"
        );
        after = Some(next);
    }
    assert!(ended, "a listing ends within {MOST_PAGES} pages");
    records
}

async fn an_empty_log_lists_nothing(store: &dyn OperationStore) {
    assert_eq!(
        page(store, &HistoryQuery::default()).await,
        HistoryPage {
            operations: Vec::new(),
            next: None,
        }
    );
}

async fn an_operation_that_was_never_saved_is_not_found(store: &dyn OperationStore) {
    assert_eq!(read(store, id(0x9999)).await, None);
}

async fn a_saved_operation_reads_back_as_it_was_saved(store: &dyn OperationStore, fx: &Fixtures) {
    let target = Target {
        plan: Some(fx.home.clone()),
        repository: Some(fx.repository.clone()),
    };
    let op = Operation::queue(
        id(0x10),
        OperationKind::Backup,
        Trigger::Schedule,
        target.clone(),
        at(0),
    );
    save(store, &op, None).await;

    let found = read(store, id(0x10)).await;
    assert!(found.is_some(), "a saved operation is found");
    let Some(found) = found else { return };
    assert_eq!(found.record, OperationRecord::of(&op, None));
    assert_eq!(found.warnings, Vec::new());
    // The record field by field, so a wrong `OperationRecord::of` can't hide
    // behind a store that agrees with it.
    let record = found.record;
    assert_eq!(record.id, id(0x10));
    assert_eq!(record.kind, OperationKind::Backup);
    assert_eq!(record.trigger, Trigger::Schedule);
    assert_eq!(record.target, target);
    assert_eq!(record.status, OperationStatus::Queued);
    assert_eq!(record.queued_at, at(0));
    assert_eq!(record.started_at, None);
    assert_eq!(record.finished_at, None);
    assert_eq!(record.warning_count, 0);
    assert_eq!(record.result, None);
}

async fn a_later_save_replaces_the_earlier_one(store: &dyn OperationStore, fx: &Fixtures) {
    let mut op = queued(0x20, Some(&fx.home));
    save(store, &op, None).await;

    applied(op.start(at(10)));
    save(store, &op, None).await;
    let running = read(store, id(0x20)).await.map(|found| found.record);
    assert_eq!(running, Some(OperationRecord::of(&op, None)));
    assert_eq!(
        running.as_ref().map(|record| &record.status),
        Some(&OperationStatus::Running)
    );
    assert_eq!(
        running.and_then(|record| record.started_at),
        Some(at(10)),
        "the start time is kept"
    );

    applied(op.record_warning(unreadable("/home/demo/locked.txt")));
    applied(op.succeed(at(70)));
    let result = EngineResult::Fake { steps_completed: 3 };
    save(store, &op, Some(&result)).await;
    let found = read(store, id(0x20)).await;
    assert!(found.is_some(), "the operation is still there");
    let Some(found) = found else { return };
    assert_eq!(found.record, OperationRecord::of(&op, Some(&result)));
    assert_eq!(found.record.status, OperationStatus::SucceededWithWarnings);
    assert_eq!(found.record.queued_at, at(0));
    assert_eq!(found.record.started_at, Some(at(10)));
    assert_eq!(found.record.finished_at, Some(at(70)));
    assert_eq!(found.record.warning_count, 1);
    assert_eq!(found.record.result, Some(result));
    assert_eq!(found.warnings, vec![unreadable("/home/demo/locked.txt")]);

    let listed = listing(store, Some(&fx.home), 10).await;
    let once = ids(&listed)
        .iter()
        .filter(|listed| **listed == id(0x20))
        .count();
    assert_eq!(once, 1, "an operation saved three times is listed once");
}

async fn every_status_and_failure_reason_reads_back(store: &dyn OperationStore) {
    let awkward = "unknown field `foo` at line 1 column 9\nsecond \"line\", 'single', \\ and ☃ ✓ 日本語\ttab \u{0} nul";
    let reasons = [
        FailureReason::EngineUnavailable {
            detail: "/usr/local/bin/ladderback: No such file or directory (os error 2)".to_owned(),
        },
        FailureReason::EngineUnavailable {
            detail: String::new(),
        },
        FailureReason::JobRejected {
            detail: awkward.to_owned(),
        },
        FailureReason::EngineExited { exit_code: Some(0) },
        FailureReason::EngineExited { exit_code: Some(3) },
        FailureReason::EngineExited {
            exit_code: Some(-1),
        },
        FailureReason::EngineExited { exit_code: None },
        FailureReason::EngineFailed {
            detail: "repository not found".to_owned(),
        },
        FailureReason::EngineFailed {
            detail: "x".repeat(64 * 1024),
        },
        FailureReason::ProtocolViolated {
            transition: Transition::Start,
        },
        FailureReason::ProtocolViolated {
            transition: Transition::ReportProgress,
        },
        FailureReason::ProtocolViolated {
            transition: Transition::RecordWarning,
        },
        FailureReason::ProtocolViolated {
            transition: Transition::Succeed,
        },
        FailureReason::ProtocolViolated {
            transition: Transition::Fail,
        },
        FailureReason::ProtocolViolated {
            transition: Transition::Cancel,
        },
        FailureReason::DeadlinePassed,
        FailureReason::EngineStartTimedOut,
        FailureReason::EngineExitTimedOut,
        FailureReason::SecretsTooLargeToMask {
            field: Some("HTTPS_PROXY".to_owned()),
            limit: 262_144,
        },
        FailureReason::SecretsTooLargeToMask {
            field: None,
            limit: 262_144,
        },
        FailureReason::DaemonStopped,
        // A before-hook that stopped the run, at each level and ended each
        // way, and one an earlier version kept, of no known hook (#480).
        FailureReason::HookFailed {
            hook: Some(HookPlace {
                level: HookLevel::Agent,
                position: std::num::NonZeroU32::MIN,
            }),
            ended: Some(HookEnd::Exited { code: -1 }),
        },
        FailureReason::HookFailed {
            hook: Some(HookPlace {
                level: HookLevel::Repository,
                position: std::num::NonZeroU32::MAX,
            }),
            ended: Some(HookEnd::Signalled),
        },
        FailureReason::HookFailed {
            hook: Some(HookPlace {
                level: HookLevel::Plan,
                position: std::num::NonZeroU32::MIN.saturating_add(1),
            }),
            ended: Some(HookEnd::TimedOut),
        },
        FailureReason::HookFailed {
            hook: Some(HookPlace {
                level: HookLevel::Plan,
                position: std::num::NonZeroU32::MIN,
            }),
            ended: Some(HookEnd::NotStarted),
        },
        FailureReason::HookFailed {
            hook: None,
            ended: Some(HookEnd::Exited { code: 3 }),
        },
        FailureReason::HookFailed {
            hook: None,
            ended: None,
        },
        FailureReason::Superseded,
        FailureReason::PlanRemoved,
        FailureReason::PlanMoved,
        FailureReason::ConfigUnusable,
        FailureReason::KeyFilesNotLeftOut,
        // No repository config at the location, in rustic's words as awkward
        // as they get, and a refused login with and without the half named.
        FailureReason::RepositoryConfigNotFound {
            detail: awkward.to_owned(),
        },
        FailureReason::CredentialsRefused {
            half: Some(RepositoryHalf::Hot),
        },
        FailureReason::CredentialsRefused { half: None },
        // A run the schedule started that was refused for a setting: its
        // source and what was said, as awkward as either gets.
        FailureReason::SecretRefused {
            field: "options-hot.token".to_owned(),
            refusal: SettingRefusal::SecretCommandFailed {
                source: "/home/demo/données ☃/pass".to_owned(),
                detail: Some(awkward.to_owned()),
            },
        },
        FailureReason::SecretRefused {
            field: "repository".to_owned(),
            refusal: SettingRefusal::TemplateInvalid { at: Some(12) },
        },
    ];

    let mut ops = vec![
        queued(0x30, None),
        started(queued(0x31, None)),
        succeeded(queued(0x32, None)),
    ];
    let mut with_warning = started(queued(0x33, None));
    applied(with_warning.record_warning(unreadable("/home/demo/a")));
    applied(with_warning.succeed(at(70)));
    ops.push(with_warning);
    let mut canceled_in_the_queue = queued(0x34, None);
    applied(canceled_in_the_queue.cancel(at(5)));
    ops.push(canceled_in_the_queue);
    let mut canceled_while_running = started(queued(0x35, None));
    applied(canceled_while_running.cancel(at(40)));
    ops.push(canceled_while_running);
    // Failures: one that happened before the operation started, and one for every reason.
    let mut never_started = queued(0x36, None);
    applied(never_started.fail(reasons[0].clone(), at(1)));
    ops.push(never_started);
    for (n, reason) in (0x40..).zip(reasons.into_iter().chain(turn_refusals())) {
        ops.push(failed(queued(n, None), reason));
    }

    for op in &ops {
        save(store, op, None).await;
    }
    for op in &ops {
        let found = read(store, op.id()).await;
        assert!(found.is_some(), "operation {} is found", op.id().as_uuid());
        let Some(found) = found else { return };
        assert_eq!(
            &found.record.status,
            op.status(),
            "operation {} keeps its status",
            op.id().as_uuid()
        );
        assert_eq!(found.record, OperationRecord::of(op, None));
    }
}

async fn every_kind_and_trigger_reads_back(store: &dyn OperationStore, fx: &Fixtures) {
    let kinds = [
        OperationKind::Fake,
        OperationKind::Identify,
        OperationKind::Backup,
        OperationKind::Prune,
        OperationKind::Check,
    ];
    let label = domain::access::api_token::ApiTokenLabel::new("nightly-mcp".to_owned());
    assert!(label.is_ok(), "the suite's label is valid");
    let mut triggers = vec![
        Trigger::Schedule,
        Trigger::Manual,
        Trigger::CatchUp,
        Trigger::Retry,
        Trigger::Hub { asked_by: None },
        Trigger::Hub {
            asked_by: domain::access::SessionTag::parse("0123456789abcdef").ok(),
        },
        Trigger::Mcp,
    ];
    if let Ok(label) = label {
        triggers.push(Trigger::ApiToken {
            id: domain::access::api_token::ApiTokenId::from_bytes(
                &[7; domain::access::TOKEN_BYTES],
            ),
            label,
        });
    }
    let targets = [
        Target::default(),
        Target {
            plan: Some(fx.home.clone()),
            repository: None,
        },
        Target {
            plan: None,
            repository: Some(fx.repository.clone()),
        },
    ];
    let mut n = 0x90;
    let mut targets = targets.iter().cycle();
    for trigger in triggers {
        for (kind, target) in kinds.into_iter().zip(&mut targets) {
            let target = target.clone();
            let op = Operation::queue(id(n), kind, trigger.clone(), target, at(0));
            save(store, &op, None).await;
            let found = read(store, id(n)).await.map(|found| found.record);
            assert_eq!(
                found,
                Some(OperationRecord::of(&op, None)),
                "{kind:?} triggered by {trigger:?} reads back"
            );
            assert_eq!(found.as_ref().map(|record| record.kind), Some(kind));
            assert_eq!(found.as_ref().map(|record| &record.trigger), Some(&trigger));
            assert_eq!(found.map(|record| record.target), Some(op.target().clone()));
            n += 1;
        }
    }
}

async fn every_result_reads_back(store: &dyn OperationStore, fx: &Fixtures) {
    let backup = BackupSummary {
        repository: fx.repository.clone(),
        snapshot: fx.snapshot.clone(),
        parent: Some(fx.parent.clone()),
        files_new: 1,
        files_changed: 2,
        files_unmodified: 3,
        bytes_processed: Some(u64::MAX - 1),
        // Past what a signed 64-bit column holds: a count is never narrowed.
        data_added: u64::MAX,
        data_added_packed: 5,
        error_count: 6,
    };
    let results = [
        EngineResult::Fake {
            steps_completed: u32::MAX,
        },
        EngineResult::Repository {
            id: fx.repository.clone(),
        },
        EngineResult::Backup(BackupSummary {
            parent: None,
            // A result an earlier build logged did not keep it.
            bytes_processed: None,
            ..backup.clone()
        }),
        EngineResult::Backup(backup),
        EngineResult::Prune(PruneSummary {
            repository: fx.repository.clone(),
            packs_marked: 1,
            packs_deleted: 2,
            packs_recovered: 3,
        }),
        EngineResult::Check(CheckSummary {
            index: Default::default(),
            read: domain::planning::DataRead::Structure,
            repository: fx.repository.clone(),
            errors: 4,
            warnings: 5,
        }),
    ];
    for (n, result) in (0xb0..).zip(results) {
        let op = succeeded(queued(n, None));
        save(store, &op, Some(&result)).await;
        let found = read(store, id(n)).await.map(|found| found.record);
        assert_eq!(
            found.as_ref().map(|record| &record.result),
            Some(&Some(result.clone())),
            "{result:?} reads back"
        );
        assert_eq!(found, Some(OperationRecord::of(&op, Some(&result))));
    }
}

async fn a_maintenance_operation_keeps_the_alias_it_ran_under(
    store: &dyn OperationStore,
    fx: &Fixtures,
) {
    let alias = fx.alias.clone();
    let target = Target {
        plan: None,
        repository: Some(fx.repository.clone()),
    };
    let op = Operation::queue(
        id(0xb8),
        OperationKind::Check,
        Trigger::Manual,
        target,
        at(0),
    )
    .with_repository_alias(alias.clone());
    save(store, &op, None).await;
    let found = read(store, id(0xb8)).await.map(|found| found.record);
    assert_eq!(
        found
            .as_ref()
            .map(|record| record.repository_alias.as_ref()),
        Some(Some(&alias)),
        "the log names the repository as the run did"
    );
    assert_eq!(found, Some(OperationRecord::of(&op, None)));

    // The repository renamed, its next run goes by the new alias, and the
    // row of the one before keeps the alias it ran under.
    let target = Target {
        plan: None,
        repository: Some(fx.repository.clone()),
    };
    let after = Operation::queue(
        id(0xba),
        OperationKind::Check,
        Trigger::Manual,
        target,
        at(1),
    )
    .with_repository_alias(fx.renamed.clone());
    save(store, &after, None).await;
    let alias_of =
        |found: Option<OperationRecord>| found.and_then(|record| record.repository_alias);
    assert_eq!(
        alias_of(read(store, id(0xba)).await.map(|found| found.record)),
        Some(fx.renamed.clone())
    );
    assert_eq!(
        alias_of(read(store, id(0xb8)).await.map(|found| found.record)),
        Some(alias),
        "a rename leaves the rows of earlier runs as they were"
    );

    // Every other operation names no repository by its alias.
    let backup = queued(0xb9, Some(&fx.home));
    save(store, &backup, None).await;
    let found = read(store, id(0xb9)).await.map(|found| found.record);
    assert_eq!(found.map(|record| record.repository_alias), Some(None));
}

/// A restore or a download names the entry of a snapshot it read, as the
/// log was given it, already masked (#847); every other operation names none.
async fn an_operation_keeps_the_entry_it_read(store: &dyn OperationStore, fx: &Fixtures) {
    let entries = [
        (0xd0, OperationKind::Restore, "/home/docs"),
        (0xd1, OperationKind::Download, "/"),
        (0xd2, OperationKind::Restore, "…home/ünïcode ␊ [U+202E]/***"),
    ];
    for (n, kind, text) in entries {
        let target = Target {
            plan: None,
            repository: Some(fx.repository.clone()),
        };
        let op = Operation::queue(id(n), kind, Trigger::Manual, target, at(0))
            .with_entry(LoggedEntry::kept(text.to_owned()));
        save(store, &op, None).await;
        let found = read(store, id(n)).await.map(|found| found.record);
        assert_eq!(
            found
                .as_ref()
                .and_then(|record| record.entry.as_ref())
                .map(LoggedEntry::as_str),
            Some(text),
            "the log names the entry as the run did"
        );
        // A queued one a restart ends is saved again from its record: it
        // keeps naming its entry.
        assert_eq!(
            found
                .as_ref()
                .and_then(OperationRecord::queued_operation)
                .as_ref()
                .and_then(Operation::entry)
                .map(LoggedEntry::as_str),
            Some(text),
            "the operation a queued record hands back names its entry"
        );
        assert_eq!(found, Some(OperationRecord::of(&op, None)));
    }

    let backup = queued(0xd3, Some(&fx.home));
    save(store, &backup, None).await;
    let found = read(store, id(0xd3)).await.map(|found| found.record);
    assert_eq!(found.map(|record| record.entry), Some(None));
}

/// A restore names where it wrote, a new folder or in place, as the log was
/// given it (#813), and a queued one hands it back; every other operation
/// names nowhere.
async fn a_restore_keeps_where_it_went(store: &dyn OperationStore, fx: &Fixtures) {
    let places = [
        (0xd8, RestoredTo::InPlace),
        (
            0xd9,
            RestoredTo::Folder("/home/demo/ladderback-restore/laptop-3f2a1b4c".to_owned()),
        ),
        (
            0xda,
            RestoredTo::Folder("…restore/ünïcode ␊ [U+202E]".to_owned()),
        ),
    ];
    for (n, place) in places {
        let target = Target {
            plan: None,
            repository: Some(fx.repository.clone()),
        };
        let op = Operation::queue(
            id(n),
            OperationKind::Restore,
            Trigger::Manual,
            target,
            at(0),
        )
        .with_entry(LoggedEntry::kept("/home/docs".to_owned()))
        .with_restored_to(place.clone());
        save(store, &op, None).await;
        let found = read(store, id(n)).await.map(|found| found.record);
        assert_eq!(
            found
                .as_ref()
                .and_then(|record| record.restored_to.as_ref()),
            Some(&place),
            "the log names where the restore went"
        );
        assert_eq!(
            found
                .as_ref()
                .and_then(OperationRecord::queued_operation)
                .as_ref()
                .and_then(Operation::restored_to),
            Some(&place),
            "the operation a queued record hands back names where it goes"
        );
    }

    let backup = queued(0xdb, Some(&fx.home));
    save(store, &backup, None).await;
    let found = read(store, id(0xdb)).await.map(|found| found.record);
    assert_eq!(found.map(|record| record.restored_to), Some(None));
}

/// The choice of a repository reached at several locations is kept with the
/// operation: every location, in order, with its masked address, its outcome
/// and the source of a skip, whatever the outcome (decision 80). Each choice
/// has at most the four locations an entry may have.
async fn an_operation_keeps_the_locations_its_choice_saw(
    store: &dyn OperationStore,
    fx: &Fixtures,
) {
    use domain::execution::locations::{LocationOutcome::*, LocationTried, LocationsRecord};
    let choices = [
        [Silent, Refused, Used, NotTried],
        [RuleNotMet, RuleUnknown, NotARepository, OtherRepository],
        [
            PasswordNotAccepted,
            SecretUnavailable,
            TemplateInvalid,
            PathRelative,
        ],
        [
            ExpansionTooLong,
            ReferenceInProcessArguments,
            TooManyCredentials,
            Used,
        ],
    ];
    for (n, outcomes) in (0xbb..).zip(choices) {
        let record = LocationsRecord {
            locations: (1u8..)
                .zip(outcomes)
                .map(|(position, outcome)| LocationTried {
                    position,
                    address: format!("rest:https://user:***@host-{position}.example.lan/é"),
                    outcome,
                    source: (outcome == SecretUnavailable).then(|| "env LAN_KEY".to_owned()),
                })
                .collect(),
        };
        let mut op = started(queued(n, Some(&fx.home)));
        let recorded = op.record_locations(record.clone(), |_| false);
        assert!(
            recorded.is_ok(),
            "a running operation records its choice: {recorded:?}"
        );
        save(store, &op, None).await;
        let found = read(store, id(n)).await.map(|found| found.record);
        assert_eq!(
            found.as_ref().and_then(|record| record.locations.as_ref()),
            Some(&record),
            "the log keeps every location the choice saw"
        );
        assert_eq!(found, Some(OperationRecord::of(&op, None)));
    }
}

async fn warnings_read_back_whole_and_in_order(store: &dyn OperationStore) {
    let mut op = started(queued(0xc0, None));
    let odd = [
        Warning {
            kind: WarningKind::Other,
            item: None,
            during: "scan".to_owned(),
            detail: "something new".to_owned(),
        },
        Warning {
            kind: WarningKind::SourceUnreadable,
            item: Some("/home/demo/données ☃/日本語.txt".to_owned()),
            during: String::new(),
            detail: String::new(),
        },
        // An empty item is not a missing one.
        Warning {
            kind: WarningKind::SourceUnreadable,
            item: Some(String::new()),
            during: "backup".to_owned(),
            detail: "line one\nline \"two\"".to_owned(),
        },
    ];
    for warning in odd {
        applied(op.record_warning(warning));
    }
    for n in 0..40 {
        applied(op.record_warning(unreadable(&format!("/home/demo/file-{n}"))));
    }
    applied(op.succeed(at(70)));
    save(store, &op, None).await;

    let found = read(store, id(0xc0)).await;
    assert!(found.is_some(), "the operation is found");
    let Some(found) = found else { return };
    assert_eq!(found.warnings, op.warnings(), "in the order they came");
    assert_eq!(found.record.warning_count, 43);
}

async fn a_later_save_replaces_the_warnings_too(store: &dyn OperationStore) {
    let mut op = started(queued(0xc1, None));
    for n in 0..3 {
        applied(op.record_warning(unreadable(&format!("/home/demo/first-{n}"))));
    }
    save(store, &op, None).await;
    for n in 0..2 {
        applied(op.record_warning(unreadable(&format!("/home/demo/later-{n}"))));
    }
    save(store, &op, None).await;

    let found = read(store, id(0xc1)).await;
    assert!(found.is_some(), "the operation is found");
    let Some(found) = found else { return };
    assert_eq!(found.warnings, op.warnings(), "five warnings, not eight");
    assert_eq!(found.record.warning_count, 5);
}

async fn one_operations_warnings_are_not_anothers(store: &dyn OperationStore) {
    let mut two = started(queued(0xc2, None));
    let mut three = started(queued(0xc3, None));
    let none = started(queued(0xc4, None));
    for n in 0..2 {
        applied(two.record_warning(unreadable(&format!("/home/demo/two-{n}"))));
    }
    for n in 0..3 {
        applied(three.record_warning(unreadable(&format!("/home/demo/three-{n}"))));
    }
    for op in [&two, &three, &none] {
        save(store, op, None).await;
    }
    for op in [&two, &three, &none] {
        let found = read(store, op.id()).await;
        assert_eq!(
            found.map(|found| found.warnings),
            Some(op.warnings().to_vec()),
            "operation {} has its own warnings",
            op.id().as_uuid()
        );
    }
}

async fn warnings_past_the_cap_are_counted_not_stored(store: &dyn OperationStore) {
    let mut op = started(queued(0xc5, None));
    let total = MAX_STORED_WARNINGS + 7;
    for n in 0..total {
        applied(op.record_warning(unreadable(&format!("/home/demo/file-{n}"))));
    }
    applied(op.succeed(at(70)));
    save(store, &op, None).await;

    let found = read(store, id(0xc5)).await;
    assert!(found.is_some(), "the operation is found");
    let Some(found) = found else { return };
    assert_eq!(
        found.record.warning_count, total as u64,
        "the total is kept"
    );
    assert_eq!(found.warnings.len(), MAX_STORED_WARNINGS);
    assert_eq!(found.warnings, op.warnings(), "the first ones are kept");
}

/// Past the cap, the operation keeps the first warning of each kind none
/// kept yet, and the log stores and reads back each of them, with the kinds
/// in the history: a backup's warning that the index lost data is never
/// lost behind ten thousand others (invariant I11, decision 223).
async fn a_new_kind_past_the_cap_is_stored(store: &dyn OperationStore) {
    let mut op = started(queued(0xc9, None));
    for n in 0..MAX_STORED_WARNINGS {
        applied(op.record_warning(unreadable(&format!("/home/demo/file-{n}"))));
    }
    let late = |kind| Warning {
        kind,
        item: None,
        during: "backup".to_owned(),
        detail: "3".to_owned(),
    };
    for warning in [
        late(WarningKind::ParentDataReread),
        late(WarningKind::CheckError),
        unreadable("/home/demo/late"),
        late(WarningKind::ParentDataReread),
    ] {
        applied(op.record_warning(warning));
    }
    applied(op.succeed(at(70)));
    save(store, &op, None).await;

    let found = read(store, id(0xc9)).await;
    assert!(found.is_some(), "the operation is found");
    let Some(found) = found else { return };
    assert_eq!(found.warnings.len(), MAX_STORED_WARNINGS + 2);
    assert_eq!(found.warnings, op.warnings(), "the kept ones are stored");
    assert_eq!(
        found.record.warning_kinds,
        [
            WarningKind::SourceUnreadable,
            WarningKind::ParentDataReread,
            WarningKind::CheckError
        ]
    );
}

/// A page of history names each operation's warnings by kind, each once,
/// in the order the first of each came, without reading the warnings
/// themselves (#508); the operation's detail names them the same way.
async fn history_names_each_operations_warnings_by_kind(store: &dyn OperationStore) {
    let mut warned = started(queued(0xc8, None));
    let check = Warning {
        kind: WarningKind::CheckWarning,
        item: None,
        during: "check".to_owned(),
        detail: "pack not referenced in index".to_owned(),
    };
    applied(warned.record_warning(unreadable("/home/demo/a")));
    applied(warned.record_warning(check.clone()));
    applied(warned.record_warning(unreadable("/home/demo/b")));
    applied(warned.record_warning(check));
    applied(warned.succeed(at(70)));
    let quiet = succeeded(queued(0xc9, None));
    save(store, &warned, None).await;
    save(store, &quiet, None).await;

    let listed = page(store, &query(None, Some(id(0xca)), 2)).await;
    let kinds: Vec<(OperationId, Vec<WarningKind>)> = listed
        .operations
        .into_iter()
        .map(|record| (record.id, record.warning_kinds))
        .collect();
    assert_eq!(
        kinds,
        [
            (id(0xc9), Vec::new()),
            (
                id(0xc8),
                vec![WarningKind::SourceUnreadable, WarningKind::CheckWarning]
            ),
        ]
    );
    let found = read(store, id(0xc8))
        .await
        .map(|found| found.record.warning_kinds);
    assert_eq!(
        found,
        Some(vec![
            WarningKind::SourceUnreadable,
            WarningKind::CheckWarning
        ])
    );
}

async fn times_are_kept_to_the_millisecond(store: &dyn OperationStore) {
    let mut op = Operation::queue(
        id(0xc6),
        OperationKind::Fake,
        Trigger::Manual,
        Target::default(),
        Timestamp::constant(1_800_000_000, 123_456_789),
    );
    applied(op.start(Timestamp::constant(1_800_000_010, 999_999_999)));
    applied(op.succeed(Timestamp::constant(1_800_000_020, 1)));
    save(store, &op, None).await;

    let found = read(store, id(0xc6)).await.map(|found| found.record);
    assert_eq!(
        found.as_ref().map(|record| record.queued_at),
        Some(Timestamp::constant(1_800_000_000, 123_000_000))
    );
    assert_eq!(
        found.as_ref().and_then(|record| record.started_at),
        Some(Timestamp::constant(1_800_000_010, 999_000_000)),
        "milliseconds are cut, never rounded up"
    );
    assert_eq!(
        found.as_ref().and_then(|record| record.finished_at),
        Some(Timestamp::constant(1_800_000_020, 0))
    );
    assert_eq!(found, Some(OperationRecord::of(&op, None)));
}

async fn history_lists_the_newest_operation_first(store: &dyn OperationStore, fx: &Fixtures) {
    // Saved out of order: the order is the IDs', not the order of saving.
    let saved = [0xe3_u128, 0xe6, 0xe1, 0xe5, 0xe2, 0xe4];
    let mut ops = Vec::new();
    for n in saved {
        let op = succeeded(queued(n, Some(&fx.videos)));
        save(store, &op, None).await;
        ops.push(op);
    }

    let everything = listing(store, None, 4).await;
    let ours: Vec<OperationId> = ids(&everything)
        .into_iter()
        .filter(|listed| saved.iter().any(|n| *listed == id(*n)))
        .collect();
    let newest_first: Vec<OperationId> = (0xe1..=0xe6_u128).rev().map(id).collect();
    assert_eq!(ours, newest_first);
    for op in &ops {
        let listed = everything.iter().find(|record| record.id == op.id());
        assert_eq!(listed, Some(&OperationRecord::of(op, None)));
    }
}

async fn a_page_ends_at_its_limit_and_says_whether_more_remain(
    store: &dyn OperationStore,
    fx: &Fixtures,
) {
    for n in 0xf1..=0xf6 {
        save(store, &queued(n, Some(&fx.docs)), None).await;
    }
    let docs = Some(&fx.docs);
    let newest_first: Vec<OperationId> = (0xf1..=0xf6_u128).rev().map(id).collect();

    for (limit, first_page, next) in [
        (1, 1, Some(0xf6)),
        (3, 3, Some(0xf4)),
        (5, 5, Some(0xf2)),
        (6, 6, None),
        (7, 6, None),
    ] {
        let this = page(store, &query(docs, None, limit)).await;
        assert_eq!(
            ids(&this.operations),
            newest_first
                .iter()
                .take(first_page)
                .cloned()
                .collect::<Vec<_>>(),
            "limit {limit}"
        );
        assert_eq!(this.next, next.map(id), "limit {limit}");
    }

    let second = page(store, &query(docs, Some(id(0xf4)), 3)).await;
    assert_eq!(ids(&second.operations), [id(0xf3), id(0xf2), id(0xf1)]);
    assert_eq!(second.next, None, "the last page, filled exactly, ends");
    let rest = page(store, &query(docs, Some(id(0xf2)), 5)).await;
    assert_eq!(ids(&rest.operations), [id(0xf1)]);
    assert_eq!(rest.next, None);

    assert_eq!(ids(&listing(store, docs, 2).await), newest_first);
}

async fn a_page_continues_after_any_cursor(store: &dyn OperationStore, fx: &Fixtures) {
    let docs = Some(&fx.docs);
    // No operation has this ID, and it is above every one the plan has.
    let above = page(store, &query(docs, Some(id(0xff)), 10)).await;
    assert_eq!(above.operations.len(), 6);
    assert_eq!(above.next, None);
    // The cursor itself is excluded, and nothing is older than the oldest.
    let oldest = page(store, &query(docs, Some(id(0xf1)), 10)).await;
    assert_eq!(
        oldest,
        HistoryPage {
            operations: Vec::new(),
            next: None
        }
    );
    let below = page(store, &query(docs, Some(id(0)), 10)).await;
    assert_eq!(
        below,
        HistoryPage {
            operations: Vec::new(),
            next: None
        }
    );
}

async fn history_can_be_limited_to_a_queued_at_window(store: &dyn OperationStore) {
    let Ok(window_plan) = PlanId::parse("demo-window") else {
        return;
    };
    let op = |n: u128, seconds: i64| {
        Operation::queue(
            id(n),
            OperationKind::Backup,
            Trigger::Manual,
            Target {
                plan: Some(window_plan.clone()),
                repository: None,
            },
            at(seconds),
        )
    };
    for (n, seconds) in [(0x301, 10), (0x302, 20), (0x303, 30), (0x304, 40)] {
        save(store, &op(n, seconds), None).await;
    }
    let query = |after, limit| HistoryQuery {
        plan: Some(window_plan.clone()),
        runs: None,
        after,
        limit: PageSize::new(limit),
        since: Some(at(20)),
        until: Some(at(40)),
    };
    let first = page(store, &query(None, 1)).await;
    assert_eq!(ids(&first.operations), [id(0x303)]);
    assert_eq!(first.next, Some(id(0x303)));

    // An operation inserted between pages is newer than the cursor and
    // doesn't duplicate or displace the older rows.
    save(store, &op(0x305, 50), None).await;
    save(store, &op(0x306, 35), None).await;
    let second = page(store, &query(first.next, 1)).await;
    assert_eq!(ids(&second.operations), [id(0x302)]);
    assert_eq!(second.next, None);
    let all = page(store, &query(None, 10)).await;
    assert_eq!(ids(&all.operations), [id(0x306), id(0x303), id(0x302)]);

    // Times are kept to the millisecond, cut; a bound with a fraction of a
    // millisecond rounds up, so both stores keep the same edges.
    let sub_millisecond =
        |seconds: i64, nanos: i32| Timestamp::constant(1_800_000_000 + seconds, nanos);
    // A row at the bound is stored at 20.000 ms, so the bound's rounding up
    // leaves it out, as in the SQLite store.
    save(
        store,
        &Operation::queue(
            id(0x307),
            OperationKind::Backup,
            Trigger::Manual,
            Target {
                plan: Some(window_plan.clone()),
                repository: None,
            },
            sub_millisecond(20, 500_000),
        ),
        None,
    )
    .await;
    let bounded = page(
        store,
        &HistoryQuery {
            plan: Some(window_plan),
            runs: None,
            after: None,
            limit: PageSize::new(10),
            since: Some(sub_millisecond(20, 500_000)),
            until: Some(sub_millisecond(30, 500_000)),
        },
    )
    .await;
    assert_eq!(ids(&bounded.operations), [id(0x303)]);
    assert_eq!(bounded.next, None);
}

async fn history_can_be_limited_to_one_plan(store: &dyn OperationStore, fx: &Fixtures) {
    save(store, &queued(0x101, Some(&fx.photos)), None).await;
    save(store, &queued(0x102, Some(&fx.music)), None).await;
    save(store, &queued(0x103, Some(&fx.photos)), None).await;
    save(store, &queued(0x104, None), None).await;

    let photos = listing(store, Some(&fx.photos), 10).await;
    assert_eq!(ids(&photos), [id(0x103), id(0x101)]);
    assert!(
        photos
            .iter()
            .all(|record| record.target.plan.as_ref() == Some(&fx.photos)),
        "{photos:?}"
    );
    assert_eq!(ids(&listing(store, Some(&fx.music), 10).await), [id(0x102)]);
    let one_at_a_time = page(store, &query(Some(&fx.photos), Some(id(0x103)), 1)).await;
    assert_eq!(ids(&one_at_a_time.operations), [id(0x101)]);
    assert_eq!(one_at_a_time.next, None);
    // A plan nothing ran for lists nothing, and no plan lists another's operations.
    assert_eq!(listing(store, Some(&fx.empty), 10).await, Vec::new());
    assert_eq!(listing(store, Some(&fx.videos), 10).await.len(), 6);
}

/// One repository's runs of one kind, by the alias each recorded, are
/// listed apart from every other operation: another kind on it, the same
/// kind on another repository, a plan's backup to it. They page as the
/// whole log does, and a plan named with them keeps only its own.
async fn history_can_be_limited_to_a_repositorys_runs_of_one_kind(store: &dyn OperationStore) {
    let (Ok(nas), Ok(usb), Ok(plan)) = (
        RepositoryAlias::parse("demo-runs-nas"),
        RepositoryAlias::parse("demo-runs-usb"),
        PlanId::parse("demo-runs-home"),
    ) else {
        return;
    };
    let run = |n, kind, alias: &RepositoryAlias, plan: Option<&PlanId>| {
        let target = Target {
            plan: plan.cloned(),
            repository: None,
        };
        Operation::queue(id(n), kind, Trigger::Manual, target, at(0))
            .with_repository_alias(alias.clone())
    };
    save(store, &run(0xc01, OperationKind::Check, &nas, None), None).await;
    save(store, &run(0xc02, OperationKind::Prune, &nas, None), None).await;
    save(store, &run(0xc03, OperationKind::Check, &usb, None), None).await;
    save(store, &run(0xc04, OperationKind::Check, &nas, None), None).await;
    let home = Some(&plan);
    save(store, &run(0xc05, OperationKind::Backup, &nas, home), None).await;
    save(store, &run(0xc06, OperationKind::Check, &nas, home), None).await;
    let of = |alias: &RepositoryAlias, kind, plan: Option<&PlanId>, after, limit| HistoryQuery {
        plan: plan.cloned(),
        runs: Some(RunsOf {
            repository: alias.clone(),
            kind,
        }),
        after,
        limit: PageSize::new(limit),
        since: None,
        until: None,
    };

    let first = page(store, &of(&nas, OperationKind::Check, None, None, 2)).await;
    assert_eq!(ids(&first.operations), [id(0xc06), id(0xc04)]);
    assert_eq!(first.next, Some(id(0xc04)));
    let rest = page(store, &of(&nas, OperationKind::Check, None, first.next, 2)).await;
    assert_eq!(ids(&rest.operations), [id(0xc01)]);
    assert_eq!(rest.next, None);
    let prunes = page(store, &of(&nas, OperationKind::Prune, None, None, 10)).await;
    assert_eq!(ids(&prunes.operations), [id(0xc02)]);
    let plans = page(store, &of(&nas, OperationKind::Check, home, None, 10)).await;
    assert_eq!(ids(&plans.operations), [id(0xc06)]);
    let older = page(
        store,
        &of(&nas, OperationKind::Check, home, Some(id(0xc06)), 10),
    )
    .await;
    assert_eq!(older.operations, Vec::new());
    let none = page(store, &of(&usb, OperationKind::Prune, None, None, 10)).await;
    assert_eq!(none.operations, Vec::new());
}

/// Whether a plan ever succeeded: the answer is `None` when the store failed.
async fn ever_succeeded(store: &dyn OperationStore, plan: &PlanId) -> Option<bool> {
    let answer = store.ever_succeeded(plan).await;
    assert!(answer.is_ok(), "asking about {plan:?} failed: {answer:?}");
    answer.ok()
}

async fn a_plan_ever_succeeded_only_if_one_of_its_own_operations_did(store: &dyn OperationStore) {
    let plans: Option<Vec<PlanId>> = [
        "demo-never-ran",
        "demo-never-succeeded",
        "demo-succeeded-then-failed",
        "demo-warned",
    ]
    .into_iter()
    .map(|name| PlanId::parse(name).ok())
    .collect();
    assert!(plans.is_some(), "the case's own plan IDs are valid IDs");
    let Some([never_ran, never_succeeded, succeeded_then_failed, warned]) =
        plans.and_then(|plans| <[PlanId; 4]>::try_from(plans).ok())
    else {
        return;
    };

    // Queued, running, canceled and failed: none of them a success.
    save(store, &queued(0x900, Some(&never_succeeded)), None).await;
    save(store, &started(queued(0x901, Some(&never_succeeded))), None).await;
    let mut canceled = started(queued(0x902, Some(&never_succeeded)));
    applied(canceled.cancel(at(40)));
    save(store, &canceled, None).await;
    let not_there = FailureReason::EngineFailed {
        detail: "no repository".to_owned(),
    };
    save(
        store,
        &failed(queued(0x903, Some(&never_succeeded)), not_there.clone()),
        None,
    )
    .await;
    // A success the plan's later failure doesn't undo.
    save(
        store,
        &succeeded(queued(0x910, Some(&succeeded_then_failed))),
        None,
    )
    .await;
    save(
        store,
        &failed(queued(0x911, Some(&succeeded_then_failed)), not_there),
        None,
    )
    .await;
    // A success with warnings is a success.
    let mut with_warning = started(queued(0x920, Some(&warned)));
    applied(with_warning.record_warning(unreadable("/home/demo/a")));
    applied(with_warning.succeed(at(70)));
    save(store, &with_warning, None).await;
    // A success of no plan is no plan's.
    save(store, &succeeded(queued(0x930, None)), None).await;

    assert_eq!(ever_succeeded(store, &never_ran).await, Some(false));
    assert_eq!(ever_succeeded(store, &never_succeeded).await, Some(false));
    assert_eq!(
        ever_succeeded(store, &succeeded_then_failed).await,
        Some(true)
    );
    assert_eq!(ever_succeeded(store, &warned).await, Some(true));
}

/// The plan's unfinished backup, queued or running: the answer is `None`
/// when the store failed.
async fn unfinished_backup(
    store: &dyn OperationStore,
    plan: &PlanId,
) -> Option<Option<OperationId>> {
    let answer = store.unfinished_backup(plan).await;
    assert!(answer.is_ok(), "asking about {plan:?} failed: {answer:?}");
    answer.ok()
}

/// A plan's unfinished backup is found behind more finished ones than a
/// page of history holds, and a plan whose backups all finished, or whose
/// only unfinished operation is no backup, has none (#1464).
async fn a_plans_unfinished_backup_is_found_however_far_back(store: &dyn OperationStore) {
    let plans: Option<Vec<PlanId>> = ["demo-long-running", "demo-all-done", "demo-checking"]
        .into_iter()
        .map(|name| PlanId::parse(name).ok())
        .collect();
    assert!(plans.is_some(), "the case's own plan IDs are valid IDs");
    let Some([long_running, all_done, checking]) =
        plans.and_then(|plans| <[PlanId; 3]>::try_from(plans).ok())
    else {
        return;
    };

    save(store, &started(queued(0xA00, Some(&long_running))), None).await;
    let past_a_page = u128::try_from(PageSize::DEFAULT.get()).unwrap_or(u128::MAX) + 10;
    for n in 1..=past_a_page {
        save(
            store,
            &succeeded(queued(0xA00 + n, Some(&long_running))),
            None,
        )
        .await;
        save(store, &succeeded(queued(0xB00 + n, Some(&all_done))), None).await;
    }
    let check = Operation::queue(
        id(0xC00),
        OperationKind::Check,
        Trigger::Schedule,
        Target {
            plan: Some(checking.clone()),
            repository: None,
        },
        at(0),
    );
    save(store, &check, None).await;
    save(store, &queued(0xC01, None), None).await;

    assert_eq!(
        unfinished_backup(store, &long_running).await,
        Some(Some(id(0xA00)))
    );
    assert_eq!(unfinished_backup(store, &all_done).await, Some(None));
    assert_eq!(unfinished_backup(store, &checking).await, Some(None));
}
