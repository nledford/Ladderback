//! Steps for the untagged rule of `features/execution/run_log.feature`: a
//! run's own log (§16, decision 204, points 1 and 2), its lines handed over
//! as the daemon's logger hands them ([`RunLogQueue`]) and kept as the
//! daemon's writer keeps them, in the in-memory store, at the scenario's
//! fake clock.

use std::sync::Arc;

use app::fakes::{InMemoryOperationStore, InMemoryRunLog};
use app::ports::{Clock, OperationStore, RunLogStore};
use app::run_log::RunLogQueue;
use cucumber::{given, then, when};
use domain::daemon_log::{LogLevel, LogLine, MAX_MESSAGE_BYTES};
use domain::execution::{Operation, OperationKind, Target, Trigger};
use domain::run_log::RunLogPage;
use domain::{OperationId, SignedDuration, Timestamp, Uuid};

use super::Agent;

pub struct RunLogWorld {
    operations: Arc<InMemoryOperationStore>,
    store: Arc<InMemoryRunLog>,
    queue: RunLogQueue,
    /// The operations of the scenario, oldest first.
    runs: Vec<OperationId>,
    /// When the scenario's runs ended, once they have.
    ended: Option<Timestamp>,
}

impl Default for RunLogWorld {
    fn default() -> Self {
        let operations = Arc::new(InMemoryOperationStore::default());
        Self {
            store: Arc::new(InMemoryRunLog::with_operations(Arc::clone(&operations))),
            operations,
            queue: RunLogQueue::new(),
            runs: Vec::new(),
            ended: None,
        }
    }
}

impl std::fmt::Debug for RunLogWorld {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RunLogWorld").finish_non_exhaustive()
    }
}

/// Logs a new operation, running, or ended at `ended`.
async fn new_run(agent: &mut Agent, ended: Option<Timestamp>) -> OperationId {
    let id = OperationId::from_uuid(Uuid::from_u128(
        0x1725_0000 + u128::try_from(agent.run_log.runs.len()).unwrap_or(0),
    ));
    let now = agent.clock.now();
    let mut operation = Operation::queue(
        id,
        OperationKind::Fake,
        Trigger::Manual,
        Target {
            plan: None,
            repository: None,
        },
        now,
    );
    operation.start(now).expect("the operation starts");
    if let Some(ended) = ended {
        operation.succeed(ended).expect("the operation ends");
    }
    agent
        .run_log
        .operations
        .save(&operation, None)
        .await
        .expect("the operation log keeps the operation");
    agent.run_log.runs.push(id);
    id
}

fn the_run(agent: &Agent) -> OperationId {
    *agent.run_log.runs.last().expect("the scenario has a run")
}

/// The run `run` writes `message`, as the daemon's logger hands a line over.
fn writes(agent: &Agent, run: OperationId, message: &str) {
    let line = LogLine::new(
        agent.clock.now(),
        LogLevel::Info,
        "ladderback::worker",
        format_args!("{message}"),
    );
    agent.run_log.queue.record(run, line);
}

/// Keeps what waits, at `now`, as the daemon's writer does.
async fn kept_at(agent: &Agent, now: Timestamp) {
    let runs = agent.run_log.queue.take();
    agent
        .run_log
        .store
        .keep(&runs, now)
        .await
        .expect("the store keeps the lines");
}

async fn page(agent: &Agent, run: OperationId, before: Option<u64>) -> RunLogPage {
    agent
        .run_log
        .store
        .page(run, before)
        .await
        .expect("the store reads the page")
}

/// Every line of `run`'s log, newest first, read page by page.
async fn all_lines(agent: &Agent, run: OperationId) -> Vec<LogLine> {
    let mut all = Vec::new();
    let mut before = None;
    loop {
        let read = page(agent, run, before).await;
        all.extend(read.lines);
        match read.next {
            Some(next) => before = Some(next),
            None => return all,
        }
    }
}

#[given("an operation that is running")]
async fn running(agent: &mut Agent) {
    new_run(agent, None).await;
}

#[given("an operation that has ended")]
async fn ended(agent: &mut Agent) {
    let ended = agent.clock.now();
    agent.run_log.ended = Some(ended);
    new_run(agent, Some(ended)).await;
}

#[given(expr = "its run has written {string}, {string} and {string}, in that order")]
#[when(expr = "its run writes {string}, {string} and {string}, in that order")]
async fn writes_three(agent: &mut Agent, first: String, second: String, third: String) {
    let run = the_run(agent);
    for message in [first, second, third] {
        writes(agent, run, &message);
    }
    kept_at(agent, agent.clock.now()).await;
}

#[when(expr = "its run writes {int} lines, numbered from 1")]
async fn writes_numbered(agent: &mut Agent, count: u64) {
    let run = the_run(agent);
    for n in 1..=count {
        writes(agent, run, &format!("line {n}"));
        // The writer takes what waits as it comes, a batch at a time.
        if n % 1_000 == 0 {
            kept_at(agent, agent.clock.now()).await;
        }
    }
    kept_at(agent, agent.clock.now()).await;
}

#[then(expr = "its log lists {string}, {string} and {string}, numbered {int}, {int} and {int}")]
async fn lists(
    agent: &mut Agent,
    first: String,
    second: String,
    third: String,
    one: u64,
    two: u64,
    three: u64,
) {
    let read = page(agent, the_run(agent), None).await;
    let listed: Vec<(u64, String)> = read
        .lines
        .iter()
        .map(|line| (line.number(), line.message().to_owned()))
        .collect();
    assert_eq!(listed, [(one, first), (two, second), (three, third)]);
}

#[then(expr = "another run's log holds none of them")]
async fn another_holds_none(agent: &mut Agent) {
    let other = new_run(agent, None).await;
    assert!(page(agent, other, None).await.lines.is_empty());
}

#[then(
    expr = "its log keeps {int} lines, from line {int} to line {int}, and says {int} were let go"
)]
async fn keeps(agent: &mut Agent, count: usize, oldest: u64, newest: u64, let_go: u64) {
    let run = the_run(agent);
    let all = all_lines(agent, run).await;
    assert_eq!(all.len(), count);
    assert_eq!(all.first().map(LogLine::number), Some(newest));
    assert_eq!(all.last().map(LogLine::number), Some(oldest));
    assert_eq!(page(agent, run, None).await.let_go, let_go);
}

#[when(expr = "{int} days have passed since it ended")]
async fn days_passed(agent: &mut Agent, days: i64) {
    sweep_after(agent, SignedDuration::from_hours(24 * days)).await;
}

#[when(expr = "{int} days and {int} second(s) have passed since it ended")]
async fn days_and_seconds_passed(agent: &mut Agent, days: i64, seconds: i64) {
    sweep_after(
        agent,
        SignedDuration::from_hours(24 * days) + SignedDuration::from_secs(seconds),
    )
    .await;
}

/// Lets go of what the caps no longer keep, `since` after the run ended, as
/// the writer does every hour.
async fn sweep_after(agent: &Agent, since: SignedDuration) {
    let ended = agent.run_log.ended.expect("the run has ended");
    let now = ended.checked_add(since).expect("a time");
    agent
        .run_log
        .store
        .sweep(now)
        .await
        .expect("the store sweeps");
}

#[then(expr = "its log still lists its {int} lines")]
async fn still_lists(agent: &mut Agent, count: usize) {
    let read = page(agent, the_run(agent), None).await;
    assert_eq!(read.lines.len(), count);
    assert!(!read.gone());
}

#[then("its log says its lines are gone")]
async fn gone(agent: &mut Agent) {
    let read = page(agent, the_run(agent), None).await;
    assert!(read.lines.is_empty(), "{read:?}");
    assert!(read.gone(), "the run's lines are gone: {read:?}");
}

#[when(expr = "{int} runs, one after the other, each write {int} lines of 4 KiB")]
async fn runs_write_big(agent: &mut Agent, runs: usize, lines: usize) {
    let big = "x".repeat(MAX_MESSAGE_BYTES);
    for _ in 0..runs {
        let run = new_run(agent, None).await;
        for _ in 0..lines {
            writes(agent, run, &big);
        }
        kept_at(agent, agent.clock.now()).await;
    }
}

#[then(expr = "the first run's lines are gone, and the {int} newer runs' lines are kept")]
async fn oldest_gone(agent: &mut Agent, newer: usize) {
    let runs = agent.run_log.runs.clone();
    let (first, rest) = runs.split_first().expect("runs");
    assert!(
        page(agent, *first, None).await.gone(),
        "the oldest run's lines went first"
    );
    assert_eq!(rest.len(), newer);
    for run in rest {
        let read = page(agent, *run, None).await;
        assert!(
            !read.lines.is_empty() && !read.gone(),
            "a newer run keeps its lines"
        );
    }
}
