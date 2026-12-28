use std::sync::atomic::{AtomicUsize, Ordering};

use domain::Timestamp;
use domain::Uuid;
use domain::daemon_log::LogLevel;
use domain::execution::{Operation, OperationKind, Target, Trigger};
use futures::FutureExt;
use futures::task::ArcWake;

use super::*;
use crate::fakes::{FakeClock, InMemoryOperationStore, InMemoryRunLog};
use crate::ports::OperationStore;

fn id(n: u128) -> OperationId {
    OperationId::from_uuid(Uuid::from_u128(n))
}

fn line(message: &str) -> LogLine {
    LogLine::new(
        Timestamp::UNIX_EPOCH,
        LogLevel::Info,
        "ladderback::worker",
        format_args!("{message}"),
    )
}

fn messages(run: &RunLines) -> Vec<&str> {
    run.lines.iter().map(LogLine::message).collect()
}

#[test]
fn a_line_logged_while_a_run_is_polled_belongs_to_it_and_none_after() {
    assert_eq!(current(), None);
    let seen = running(id(1), async { current() }).now_or_never().unwrap();
    assert_eq!(seen, Some(id(1)));
    assert_eq!(current(), None, "the mark goes when the poll ends");
}

#[test]
fn an_inner_run_marks_its_own_lines_and_gives_the_outer_its_back() {
    let seen = running(id(1), async {
        let inner = running(id(2), async { current() }).await;
        (inner, current())
    })
    .now_or_never()
    .unwrap();
    assert_eq!(seen, (Some(id(2)), Some(id(1))));
}

#[test]
fn a_run_that_waits_is_marked_again_each_time_it_is_polled() {
    let (sender, receiver) = futures::channel::oneshot::channel::<()>();
    let mut run = std::pin::pin!(running(id(3), async move {
        let _ = receiver.await;
        current()
    }));
    let waker = futures::task::noop_waker();
    let mut cx = Context::from_waker(&waker);
    assert!(run.as_mut().poll(&mut cx).is_pending());
    assert_eq!(current(), None, "nothing is marked between polls");
    sender.send(()).unwrap();
    assert_eq!(run.as_mut().poll(&mut cx), Poll::Ready(Some(id(3))));
}

#[test]
fn within_marks_what_it_calls_and_nothing_after() {
    assert_eq!(within(id(4), current), Some(id(4)));
    assert_eq!(current(), None);
}

#[test]
fn the_queue_hands_over_each_runs_lines_in_the_order_written() {
    let queue = RunLogQueue::new();
    queue.record(id(1), line("one a"));
    queue.record(id(2), line("two a"));
    queue.record(id(1), line("one b"));
    let runs = queue.take();
    assert_eq!(runs.len(), 2);
    assert_eq!(runs[0].operation, id(1));
    assert_eq!(messages(&runs[0]), ["one a", "one b"]);
    assert_eq!(messages(&runs[1]), ["two a"]);
    assert!(
        queue.take().is_empty(),
        "taken lines are gone from the queue"
    );
}

#[test]
fn past_its_cap_the_queue_counts_each_runs_lines_as_lost_after_the_lines_waiting() {
    let queue = RunLogQueue::new();
    for _ in 0..QUEUE_LINES {
        queue.record(id(1), line("kept"));
    }
    queue.record(id(2), line("lost"));
    queue.record(id(2), line("lost"));
    queue.record(id(1), line("lost"));
    let runs = queue.take();
    let counts: Vec<_> = runs
        .iter()
        .map(|run| (run.operation, run.lines.len(), run.lost))
        .collect();
    assert_eq!(
        counts,
        [(id(1), QUEUE_LINES, 1), (id(2), 0, 2)],
        "a run with lines waiting first, then one that only lost lines"
    );
    assert!(
        messages(&runs[0]).iter().all(|said| *said == "kept"),
        "a line lost is never queued"
    );
}

#[test]
fn the_answer_says_each_line_with_its_number_and_the_counts() {
    let page = RunLogPage {
        lines: vec![line("said").numbered(9)],
        next: Some(9),
        let_go: 3,
        lost: 2,
        written: 12,
    };
    let answer = answer(&page);
    assert_eq!(answer.lines.len(), 1);
    assert_eq!(answer.lines[0].number, 9);
    assert_eq!(answer.lines[0].message, "said");
    assert_eq!(
        (answer.next, answer.let_go, answer.lost, answer.written),
        (Some(9), 3, 2, 12)
    );
}

/// A waker that counts how often it is woken.
#[derive(Default)]
struct Woken(AtomicUsize);

impl ArcWake for Woken {
    fn wake_by_ref(woken: &Arc<Self>) {
        woken.0.fetch_add(1, Ordering::SeqCst);
    }
}

#[test]
fn the_writer_waits_until_a_single_line_comes_and_the_line_wakes_it() {
    let queue = RunLogQueue::new();
    let woken = Arc::new(Woken::default());
    let waker = futures::task::waker(Arc::clone(&woken));
    let mut cx = Context::from_waker(&waker);
    let mut waited = std::pin::pin!(queue.waited());
    assert!(
        waited.as_mut().poll(&mut cx).is_pending(),
        "nothing waits yet"
    );
    queue.record(id(1), line("one"));
    assert_eq!(woken.0.load(Ordering::SeqCst), 1);
    assert!(waited.as_mut().poll(&mut cx).is_ready());
}

fn started() -> Timestamp {
    Timestamp::from_millisecond(1_800_000_000_000).unwrap()
}

/// Operation `n` in `operations`, running, or ended at `ended`.
fn logged(operations: &InMemoryOperationStore, n: u128, ended: Option<Timestamp>) -> OperationId {
    let mut operation = Operation::queue(
        id(n),
        OperationKind::Fake,
        Trigger::Manual,
        Target {
            plan: None,
            repository: None,
        },
        started(),
    );
    operation.start(started()).unwrap();
    if let Some(ended) = ended {
        operation.succeed(ended).unwrap();
    }
    operations
        .save(&operation, None)
        .now_or_never()
        .unwrap()
        .unwrap();
    id(n)
}

/// The most calls a test's writer makes of its store: a writer that does
/// not wait between writes calls it again and again within one poll.
const MOST_CALLS: usize = 10;

/// The store a test's writer writes to, which fails the test once the
/// writer has called it more than [`MOST_CALLS`] times: it spins instead
/// of waiting for a line or for its next sweep.
struct Paced {
    store: Arc<InMemoryRunLog>,
    calls: AtomicUsize,
}

impl Paced {
    fn called(&self) {
        let calls = self.calls.fetch_add(1, Ordering::SeqCst) + 1;
        assert!(calls <= MOST_CALLS, "the writer spins without waiting");
    }
}

#[async_trait::async_trait]
impl RunLogStore for Paced {
    async fn keep(&self, runs: &[RunLines], now: Timestamp) -> Result<(), StoreError> {
        self.called();
        self.store.keep(runs, now).await
    }

    async fn sweep(&self, now: Timestamp) -> Result<(), StoreError> {
        self.called();
        self.store.sweep(now).await
    }

    async fn page(
        &self,
        operation: OperationId,
        before: Option<u64>,
    ) -> Result<RunLogPage, StoreError> {
        self.store.page(operation, before).await
    }
}

/// A writer's world: its queue, its store and the operation log beside
/// it, its clock, and how many writes the store refused.
struct Writing {
    queue: Arc<RunLogQueue>,
    operations: Arc<InMemoryOperationStore>,
    store: Arc<InMemoryRunLog>,
    clock: Arc<FakeClock>,
    refused: Arc<AtomicUsize>,
}

impl Writing {
    fn new() -> Self {
        let operations = Arc::new(InMemoryOperationStore::default());
        Self {
            queue: Arc::new(RunLogQueue::new()),
            store: Arc::new(InMemoryRunLog::with_operations(Arc::clone(&operations))),
            operations,
            clock: Arc::new(FakeClock::new(started())),
            refused: Arc::default(),
        }
    }

    fn writer(&self) -> Pin<Box<dyn Future<Output = ()>>> {
        let refused = Arc::clone(&self.refused);
        Box::pin(
            RunLogWriter {
                queue: Arc::clone(&self.queue),
                store: Arc::new(Paced {
                    store: Arc::clone(&self.store),
                    calls: AtomicUsize::new(0),
                }),
                clock: Arc::clone(&self.clock) as Arc<dyn Clock>,
                refused: Arc::new(move |_: &StoreError| {
                    refused.fetch_add(1, Ordering::SeqCst);
                }),
            }
            .run(),
        )
    }

    fn page(&self, operation: OperationId) -> RunLogPage {
        self.store
            .page(operation, None)
            .now_or_never()
            .unwrap()
            .unwrap()
    }

    fn refused(&self) -> usize {
        self.refused.load(Ordering::SeqCst)
    }
}

/// Runs `writer` until it waits again, which it does until the daemon
/// stops.
fn step(writer: &mut Pin<Box<dyn Future<Output = ()>>>) {
    let waker = futures::task::noop_waker();
    let mut cx = Context::from_waker(&waker);
    assert!(
        writer.as_mut().poll(&mut cx).is_pending(),
        "the writer runs until the daemon stops"
    );
}

#[test]
fn the_writer_moves_each_queued_line_into_its_runs_log() {
    let writing = Writing::new();
    let run = logged(&writing.operations, 1, None);
    let mut writer = writing.writer();
    step(&mut writer);
    writing.queue.record(run, line("said"));
    step(&mut writer);
    let page = writing.page(run);
    let said: Vec<&str> = page.lines.iter().map(LogLine::message).collect();
    assert_eq!(said, ["said"]);
    assert!(
        writing.queue.take().is_empty(),
        "the writer took the line from the queue"
    );
    assert_eq!(writing.refused(), 0);
}

#[test]
fn as_it_starts_the_writer_lets_go_of_the_lines_of_a_run_that_ended_more_than_30_days_ago() {
    let writing = Writing::new();
    let run = logged(&writing.operations, 1, Some(started()));
    let kept = RunLines {
        operation: run,
        lines: vec![line("old")],
        lost: 0,
    };
    writing
        .store
        .keep(&[kept], started())
        .now_or_never()
        .unwrap()
        .unwrap();
    writing.clock.advance(SignedDuration::from_hours(31 * 24));
    let mut writer = writing.writer();
    step(&mut writer);
    assert!(writing.page(run).gone());
}

#[test]
fn with_no_line_coming_the_writer_lets_go_of_what_the_caps_no_longer_keep_every_hour() {
    let writing = Writing::new();
    let run = logged(&writing.operations, 1, Some(started()));
    let kept = RunLines {
        operation: run,
        lines: vec![line("old")],
        lost: 0,
    };
    writing
        .store
        .keep(&[kept], started())
        .now_or_never()
        .unwrap()
        .unwrap();
    writing
        .clock
        .advance(SignedDuration::from_hours(30 * 24) - SignedDuration::from_mins(30));
    let mut writer = writing.writer();
    step(&mut writer);
    assert!(!writing.page(run).gone(), "30 days have not passed yet");
    writing.clock.advance(SWEEP_EVERY);
    step(&mut writer);
    assert!(writing.page(run).gone());
}

#[test]
fn each_write_the_store_refuses_is_reported() {
    let writing = Writing::new();
    let run = logged(&writing.operations, 1, None);
    writing.store.fail();
    let mut writer = writing.writer();
    step(&mut writer);
    assert_eq!(writing.refused(), 1, "the first sweep was refused");
    writing.queue.record(run, line("said"));
    step(&mut writer);
    assert_eq!(writing.refused(), 2, "the write of the line was refused");
}
