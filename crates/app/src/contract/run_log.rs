//! The `RunLogStore` contract (technical design §9 `op_logs`; §16, decision
//! 204, points 1 and 2): each run's lines, numbered within the run in the
//! order written, read a page at a time newest first, and let go past 5,000
//! a run, 30 days after the run ends and 50 MB in all, each line counted
//! with its row.

use std::sync::Arc;

use async_trait::async_trait;
use domain::daemon_log::{LogLevel, LogLine, MAX_MESSAGE_BYTES};
use domain::execution::{FailureReason, Operation, OperationKind, Target, Trigger};
use domain::run_log::{
    KEPT_FOR, MAX_BYTES, MAX_LINES, PAGE_LINES, RunLines, RunLogPage, line_bytes,
};
use domain::{OperationId, SignedDuration, Timestamp, Uuid};

use crate::ports::{OperationStore, Owing, RunLogStore};

/// Opens a run log: a new, empty one, or the one before opened again on the
/// same place, and the operation log beside it.
#[async_trait]
pub trait RunLogHarness: Send + Sync {
    /// A store that keeps nothing yet.
    async fn empty(&self) -> Arc<dyn RunLogStore>;
    /// The store [`empty`](Self::empty) last gave, opened again, as after a
    /// restart of the daemon.
    async fn reopened(&self) -> Arc<dyn RunLogStore>;
    /// The operation log in the same database as the store
    /// [`empty`](Self::empty) last gave.
    async fn operations(&self) -> Arc<dyn OperationStore>;
}

pub async fn run(harness: &dyn RunLogHarness) {
    a_run_that_wrote_nothing_is_an_empty_page(harness).await;
    a_runs_lines_are_kept_as_written_numbered_from_1_newest_first(harness).await;
    a_later_keep_numbers_on_from_the_lines_before(harness).await;
    lines_lost_while_the_log_was_busy_are_counted_apart_and_never_numbered(harness).await;
    each_run_keeps_its_own_lines(harness).await;
    no_line_is_kept_for_an_operation_the_log_doesnt_hold(harness).await;
    older_pages_are_read_by_before(harness).await;
    past_5000_lines_the_oldest_are_let_go_and_counted(harness).await;
    past_5000_lines_in_one_keep_the_oldest_are_let_go_and_counted(harness).await;
    a_runs_lines_go_30_days_after_it_ends(harness).await;
    a_run_ended_by_recovery_goes_30_days_after_its_newest_line(harness).await;
    a_sweep_lets_go_of_an_ended_runs_lines_with_no_line_coming(harness).await;
    past_50_mb_the_oldest_runs_lines_go_first(harness).await;
    at_exactly_50_mb_every_line_is_kept_and_each_rows_cost_counts(harness).await;
    lines_outlive_the_daemon(harness).await;
}

fn at(seconds: i64) -> Timestamp {
    Timestamp::constant(1_800_000_000 + seconds, 0)
}

fn later(from: Timestamp, by: SignedDuration) -> Timestamp {
    from.checked_add(by).unwrap_or(from)
}

fn operation_id(n: u128) -> OperationId {
    OperationId::from_uuid(Uuid::from_u128(n))
}

fn line(seconds: i64, level: LogLevel, message: &str) -> LogLine {
    LogLine::new(
        at(seconds),
        level,
        "ladderback::worker",
        format_args!("{message}"),
    )
}

fn lines(operation: u128, from: u64, to: u64, message: &str) -> RunLines {
    RunLines {
        operation: operation_id(operation),
        lines: (from..=to)
            .map(|n| line(0, LogLevel::Info, &format!("{message} {n}")))
            .collect(),
        lost: 0,
    }
}

/// Logs the operation `n`, running since the suite's time, or ended at
/// `ended` when given.
async fn log_operation(log: &dyn OperationStore, n: u128, ended: Option<Timestamp>) {
    let mut operation = Operation::queue(
        operation_id(n),
        OperationKind::Fake,
        Trigger::Manual,
        Target {
            plan: None,
            repository: None,
        },
        at(0),
    );
    let started = operation.start(at(0));
    assert!(started.is_ok(), "the operation starts: {started:?}");
    if let Some(ended) = ended {
        let succeeded = operation.succeed(ended);
        assert!(succeeded.is_ok(), "the operation ends: {succeeded:?}");
    }
    let saved = log.save(&operation, None).await;
    assert!(saved.is_ok(), "the log keeps the operation: {saved:?}");
}

async fn keep(store: &dyn RunLogStore, runs: &[RunLines], now: Timestamp) {
    let kept = store.keep(runs, now).await;
    assert!(kept.is_ok(), "the store keeps the lines: {kept:?}");
}

async fn page(store: &dyn RunLogStore, n: u128, before: Option<u64>) -> RunLogPage {
    let read = store.page(operation_id(n), before).await;
    assert!(read.is_ok(), "the store reads the page: {read:?}");
    read.unwrap_or(RunLogPage {
        lines: Vec::new(),
        next: None,
        let_go: 0,
        lost: 0,
        written: 0,
    })
}

fn numbers(page: &RunLogPage) -> Vec<u64> {
    page.lines.iter().map(LogLine::number).collect()
}

/// Every line of `n`'s log, newest first, read page by page.
async fn all_numbers(store: &dyn RunLogStore, n: u128) -> Vec<u64> {
    let mut all = Vec::new();
    let mut before = None;
    loop {
        let read = page(store, n, before).await;
        all.extend(numbers(&read));
        match read.next {
            Some(next) => before = Some(next),
            None => return all,
        }
    }
}

async fn a_run_that_wrote_nothing_is_an_empty_page(harness: &dyn RunLogHarness) {
    let store = harness.empty().await;
    log_operation(harness.operations().await.as_ref(), 1, None).await;
    let read = page(store.as_ref(), 1, None).await;
    assert!(read.lines.is_empty());
    assert_eq!((read.next, read.let_go, read.written), (None, 0, 0));
    assert!(!read.gone());
    assert!(page(store.as_ref(), 2, None).await.lines.is_empty());
}

async fn a_runs_lines_are_kept_as_written_numbered_from_1_newest_first(
    harness: &dyn RunLogHarness,
) {
    let store = harness.empty().await;
    log_operation(harness.operations().await.as_ref(), 1, None).await;
    let written = vec![
        line(1, LogLevel::Info, "opening the repository"),
        line(2, LogLevel::Warn, "a file changed while it was read"),
        line(3, LogLevel::Error, "the repository can't be reached"),
        line(4, LogLevel::Debug, "a detail"),
        line(5, LogLevel::Trace, "a finer detail"),
    ];
    let given = RunLines {
        operation: operation_id(1),
        lines: written.clone(),
        lost: 0,
    };
    keep(store.as_ref(), &[given], at(10)).await;
    let read = page(store.as_ref(), 1, None).await;
    let mut expected: Vec<LogLine> = written
        .into_iter()
        .zip(1..)
        .map(|(line, number)| line.numbered(number))
        .collect();
    expected.reverse();
    assert_eq!(read.lines, expected, "each line as written, newest first");
    assert_eq!((read.next, read.let_go, read.written), (None, 0, 5));
}

async fn a_later_keep_numbers_on_from_the_lines_before(harness: &dyn RunLogHarness) {
    let store = harness.empty().await;
    log_operation(harness.operations().await.as_ref(), 1, None).await;
    keep(store.as_ref(), &[lines(1, 1, 2, "first")], at(10)).await;
    keep(store.as_ref(), &[lines(1, 1, 3, "second")], at(11)).await;
    let read = page(store.as_ref(), 1, None).await;
    assert_eq!(numbers(&read), [5, 4, 3, 2, 1]);
    assert_eq!(
        read.lines.first().map(LogLine::message),
        Some("second 3"),
        "the newest is the last line given"
    );
}

async fn lines_lost_while_the_log_was_busy_are_counted_apart_and_never_numbered(
    harness: &dyn RunLogHarness,
) {
    let store = harness.empty().await;
    let log = harness.operations().await;
    log_operation(log.as_ref(), 1, None).await;
    log_operation(log.as_ref(), 2, None).await;
    keep(store.as_ref(), &[lines(1, 1, 2, "kept")], at(10)).await;
    let mut given = lines(1, 1, 1, "before the loss");
    given.lost = 3;
    keep(store.as_ref(), &[given], at(11)).await;
    keep(store.as_ref(), &[lines(1, 1, 1, "after the loss")], at(12)).await;
    let read = page(store.as_ref(), 1, None).await;
    assert_eq!(
        numbers(&read),
        [4, 3, 2, 1],
        "numbered in the order written"
    );
    assert_eq!(
        read.lines.first().map(LogLine::message),
        Some("after the loss 1")
    );
    assert_eq!((read.let_go, read.lost, read.written), (0, 3, 4));
    assert!(!read.gone());
    let only_lost = RunLines {
        operation: operation_id(2),
        lines: Vec::new(),
        lost: 5,
    };
    keep(store.as_ref(), &[only_lost], at(13)).await;
    let read = page(store.as_ref(), 2, None).await;
    assert!(read.lines.is_empty());
    assert_eq!((read.let_go, read.lost, read.written), (0, 5, 0));
    assert!(!read.gone(), "a run that lost lines kept none to lose");
}

async fn each_run_keeps_its_own_lines(harness: &dyn RunLogHarness) {
    let store = harness.empty().await;
    let log = harness.operations().await;
    log_operation(log.as_ref(), 1, None).await;
    log_operation(log.as_ref(), 2, None).await;
    keep(
        store.as_ref(),
        &[lines(1, 1, 3, "one"), lines(2, 1, 2, "two")],
        at(10),
    )
    .await;
    assert_eq!(numbers(&page(store.as_ref(), 1, None).await), [3, 2, 1]);
    let two = page(store.as_ref(), 2, None).await;
    assert_eq!(numbers(&two), [2, 1]);
    assert!(
        two.lines
            .iter()
            .all(|line| line.message().starts_with("two"))
    );
}

async fn no_line_is_kept_for_an_operation_the_log_doesnt_hold(harness: &dyn RunLogHarness) {
    let store = harness.empty().await;
    log_operation(harness.operations().await.as_ref(), 1, None).await;
    keep(
        store.as_ref(),
        &[lines(9, 1, 2, "nobody's"), lines(1, 1, 1, "one")],
        at(10),
    )
    .await;
    let unknown = page(store.as_ref(), 9, None).await;
    assert!(unknown.lines.is_empty());
    assert_eq!(unknown.written, 0);
    assert_eq!(
        numbers(&page(store.as_ref(), 1, None).await),
        [1],
        "another run's lines in the same keep are kept"
    );
}

async fn older_pages_are_read_by_before(harness: &dyn RunLogHarness) {
    let store = harness.empty().await;
    log_operation(harness.operations().await.as_ref(), 1, None).await;
    let count = u64::try_from(PAGE_LINES).unwrap_or(100) * 2 + 30;
    keep(store.as_ref(), &[lines(1, 1, count, "line")], at(10)).await;
    let first = page(store.as_ref(), 1, None).await;
    assert_eq!(first.lines.len(), PAGE_LINES);
    assert_eq!(numbers(&first).first(), Some(&count));
    assert!(first.next.is_some());
    assert_eq!(
        all_numbers(store.as_ref(), 1).await,
        (1..=count).rev().collect::<Vec<_>>(),
        "the pages hold every line once, newest first"
    );
    let below = page(store.as_ref(), 1, Some(4)).await;
    assert_eq!(numbers(&below), [3, 2, 1]);
    assert_eq!(below.next, None);
}

async fn past_5000_lines_the_oldest_are_let_go_and_counted(harness: &dyn RunLogHarness) {
    let store = harness.empty().await;
    log_operation(harness.operations().await.as_ref(), 1, None).await;
    keep(store.as_ref(), &[lines(1, 1, 4_990, "line")], at(10)).await;
    let read = page(store.as_ref(), 1, None).await;
    assert_eq!(read.let_go, 0);
    keep(store.as_ref(), &[lines(1, 4_991, 5_013, "line")], at(11)).await;
    let read = page(store.as_ref(), 1, None).await;
    assert_eq!((read.let_go, read.written), (13, 5_013));
    let all = all_numbers(store.as_ref(), 1).await;
    assert_eq!(u64::try_from(all.len()).unwrap_or(0), MAX_LINES);
    assert_eq!(all.first(), Some(&5_013));
    assert_eq!(all.last(), Some(&14), "the oldest kept is line 14");
    assert!(!read.gone());
}

async fn past_5000_lines_in_one_keep_the_oldest_are_let_go_and_counted(
    harness: &dyn RunLogHarness,
) {
    let store = harness.empty().await;
    log_operation(harness.operations().await.as_ref(), 1, None).await;
    keep(store.as_ref(), &[lines(1, 1, 5_013, "line")], at(10)).await;
    let read = page(store.as_ref(), 1, None).await;
    assert_eq!((read.let_go, read.written), (13, 5_013));
    assert_eq!(read.lines.first().map(LogLine::message), Some("line 5013"));
    let all = all_numbers(store.as_ref(), 1).await;
    assert_eq!(all, (14..=5_013).rev().collect::<Vec<_>>());
    let oldest = page(store.as_ref(), 1, Some(15)).await;
    assert_eq!(
        oldest
            .lines
            .iter()
            .map(LogLine::message)
            .collect::<Vec<_>>(),
        ["line 14"],
        "line 14 is the 14th line given"
    );
}

async fn a_runs_lines_go_30_days_after_it_ends(harness: &dyn RunLogHarness) {
    let store = harness.empty().await;
    let log = harness.operations().await;
    let ended = at(100);
    log_operation(log.as_ref(), 1, Some(ended)).await;
    log_operation(log.as_ref(), 2, None).await;
    log_operation(log.as_ref(), 3, Some(ended)).await;
    keep(
        store.as_ref(),
        &[lines(1, 1, 3, "ended"), lines(2, 1, 2, "running")],
        at(50),
    )
    .await;
    keep(
        store.as_ref(),
        &[lines(3, 1, 1, "ended")],
        later(ended, KEPT_FOR),
    )
    .await;
    assert_eq!(
        numbers(&page(store.as_ref(), 1, None).await),
        [3, 2, 1],
        "kept 30 days to the millisecond"
    );
    keep(
        store.as_ref(),
        &[lines(2, 3, 3, "running")],
        later(ended, KEPT_FOR + SignedDuration::from_millis(1)),
    )
    .await;
    let gone = page(store.as_ref(), 1, None).await;
    assert!(gone.lines.is_empty());
    assert_eq!((gone.let_go, gone.written), (3, 3));
    assert!(gone.gone(), "the run's lines are gone");
    assert!(page(store.as_ref(), 3, None).await.gone());
    assert_eq!(
        numbers(&page(store.as_ref(), 2, None).await),
        [3, 2, 1],
        "a run still going keeps its lines"
    );
}

async fn a_run_ended_by_recovery_goes_30_days_after_its_newest_line(harness: &dyn RunLogHarness) {
    let store = harness.empty().await;
    let log = harness.operations().await;
    log_operation(log.as_ref(), 1, None).await;
    let newest = at(200);
    let given = RunLines {
        operation: operation_id(1),
        lines: vec![
            line(100, LogLevel::Info, "backing up"),
            line(200, LogLevel::Info, "still backing up"),
        ],
        lost: 0,
    };
    keep(store.as_ref(), &[given], at(200)).await;
    // The daemon crashed: recovery ends the run with no finish time.
    let owed = || operation_id(0x7F00);
    let recovered = log
        .recover(
            &FailureReason::DaemonStopped,
            &Owing {
                at: at(300),
                id: &owed,
            },
        )
        .await;
    assert!(recovered.is_ok(), "recovery ends the run: {recovered:?}");
    let swept = store.sweep(later(newest, KEPT_FOR)).await;
    assert!(swept.is_ok(), "{swept:?}");
    assert_eq!(
        numbers(&page(store.as_ref(), 1, None).await),
        [2, 1],
        "kept 30 days after its newest line, not its start"
    );
    let swept = store
        .sweep(later(newest, KEPT_FOR + SignedDuration::from_millis(1)))
        .await;
    assert!(swept.is_ok(), "{swept:?}");
    assert!(page(store.as_ref(), 1, None).await.gone());
}

async fn a_sweep_lets_go_of_an_ended_runs_lines_with_no_line_coming(harness: &dyn RunLogHarness) {
    let store = harness.empty().await;
    log_operation(harness.operations().await.as_ref(), 1, Some(at(100))).await;
    keep(store.as_ref(), &[lines(1, 1, 2, "ended")], at(50)).await;
    let swept = store.sweep(later(at(100), KEPT_FOR)).await;
    assert!(swept.is_ok(), "{swept:?}");
    assert_eq!(page(store.as_ref(), 1, None).await.lines.len(), 2);
    let swept = store
        .sweep(later(at(100), KEPT_FOR + SignedDuration::from_secs(1)))
        .await;
    assert!(swept.is_ok(), "{swept:?}");
    assert!(page(store.as_ref(), 1, None).await.gone());
}

async fn past_50_mb_the_oldest_runs_lines_go_first(harness: &dyn RunLogHarness) {
    let store = harness.empty().await;
    let log = harness.operations().await;
    // Runs of 4,100 lines of 4 KiB each, about 17.4 MB each with their
    // rows: the third takes the whole past 50 MB.
    let big = "x".repeat(MAX_MESSAGE_BYTES);
    let run_of = |n: u128| RunLines {
        operation: operation_id(n),
        lines: (0..4_100).map(|_| line(0, LogLevel::Info, &big)).collect(),
        lost: 0,
    };
    for n in [1, 2, 3, 4] {
        log_operation(log.as_ref(), n, None).await;
    }
    keep(store.as_ref(), &[run_of(1)], at(10)).await;
    keep(store.as_ref(), &[run_of(2)], at(11)).await;
    keep(store.as_ref(), &[run_of(3)], at(12)).await;
    assert_eq!(
        page(store.as_ref(), 1, None).await.lines.len(),
        0,
        "the oldest run's lines went"
    );
    assert!(page(store.as_ref(), 1, None).await.gone());
    assert!(!page(store.as_ref(), 2, None).await.lines.is_empty());
    assert!(!page(store.as_ref(), 3, None).await.lines.is_empty());
    keep(store.as_ref(), &[run_of(4)], at(13)).await;
    assert!(
        page(store.as_ref(), 2, None).await.gone(),
        "then the next oldest"
    );
    assert!(!page(store.as_ref(), 3, None).await.gone());
    assert!(!page(store.as_ref(), 4, None).await.gone());
}

/// Runs of 3 KB lines that, with the line of the size left, count for
/// exactly `total` bytes, in runs `first`, `first + 1`, … of at most
/// [`MAX_LINES`] lines each.
fn runs_counting(first: u128, total: u64) -> Vec<RunLines> {
    let big = line(0, LogLevel::Info, &"x".repeat(3_000));
    let (big_bytes, empty_bytes) = (line_bytes(&big), line_bytes(&line(0, LogLevel::Info, "")));
    let mut count = total / big_bytes;
    let mut left = total.saturating_sub(count.saturating_mul(big_bytes));
    if left < empty_bytes {
        count = count.saturating_sub(1);
        left = left.saturating_add(big_bytes);
    }
    let rest = usize::try_from(left.saturating_sub(empty_bytes)).unwrap_or(0);
    let mut all = vec![big; usize::try_from(count).unwrap_or(0)];
    all.push(line(0, LogLevel::Info, &"x".repeat(rest)));
    all.chunks(usize::try_from(MAX_LINES).unwrap_or(5_000))
        .zip(first..)
        .map(|(lines, n)| RunLines {
            operation: operation_id(n),
            lines: lines.to_vec(),
            lost: 0,
        })
        .collect()
}

async fn at_exactly_50_mb_every_line_is_kept_and_each_rows_cost_counts(
    harness: &dyn RunLogHarness,
) {
    let store = harness.empty().await;
    let log = harness.operations().await;
    // 5,000 empty lines, which a flood of them would be: each counts for
    // its row, far more than its 18 bytes of text.
    let empty = || line(0, LogLevel::Info, "");
    let empties = 5_000_u64;
    let big = runs_counting(1, MAX_BYTES - empties * line_bytes(&empty()));
    let flood = u128::try_from(big.len()).unwrap_or(0) + 1;
    for n in 1..=flood + 1 {
        log_operation(log.as_ref(), n, None).await;
    }
    for (seconds, run) in (10..).zip(&big) {
        keep(store.as_ref(), std::slice::from_ref(run), at(seconds)).await;
    }
    let flooded = RunLines {
        operation: operation_id(flood),
        lines: (0..empties).map(|_| empty()).collect(),
        lost: 0,
    };
    keep(store.as_ref(), &[flooded], at(30)).await;
    assert!(
        !page(store.as_ref(), 1, None).await.gone(),
        "at exactly 50 MB, every line is kept"
    );
    keep(store.as_ref(), &[lines(flood + 1, 1, 1, "")], at(31)).await;
    assert!(
        page(store.as_ref(), 1, None).await.gone(),
        "one more line's row takes the whole past 50 MB: the oldest run goes"
    );
    assert!(!page(store.as_ref(), 2, None).await.gone());
    assert!(!page(store.as_ref(), flood, None).await.gone());
}

async fn lines_outlive_the_daemon(harness: &dyn RunLogHarness) {
    let store = harness.empty().await;
    log_operation(harness.operations().await.as_ref(), 1, None).await;
    keep(store.as_ref(), &[lines(1, 1, 2, "kept")], at(10)).await;
    let reopened = harness.reopened().await;
    assert_eq!(numbers(&page(reopened.as_ref(), 1, None).await), [2, 1]);
    keep(reopened.as_ref(), &[lines(1, 1, 1, "after")], at(11)).await;
    assert_eq!(
        numbers(&page(reopened.as_ref(), 1, None).await),
        [3, 2, 1],
        "numbering goes on after a restart"
    );
}
