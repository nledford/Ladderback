//! A run's log (technical design §9 `op_logs`; §16, decision 204, points 1
//! to 3): which operation a line of the daemon log belongs to, the queue the
//! daemon's logger hands each such line to, the writer that keeps the queued
//! lines in the [`RunLogStore`], and the page the API answers.
//!
//! A line belongs to the operation whose run wrote it: [`running`] marks a
//! run's future, and every line logged while it is polled, on whatever
//! thread polls it, names that operation ([`current`]). The `log` facade has
//! no spans; this is the same thing, read by the daemon's logger in the
//! composition root, where each line is already masked (I4).

use std::cell::Cell;
use std::collections::VecDeque;
use std::pin::Pin;
use std::sync::{Arc, Mutex, PoisonError};
use std::task::{Context, Poll};

use api::OperationLogDto;
use domain::daemon_log::LogLine;
use domain::run_log::{RunLines, RunLogPage};
use domain::{OperationId, SignedDuration};
use futures::FutureExt;
use futures::task::AtomicWaker;

use crate::ports::{Clock, RunLogStore, StoreError};
use crate::recent_log::line_dto;

thread_local! {
    /// The operation whose run this thread is polling, if any.
    static RUNNING: Cell<Option<OperationId>> = const { Cell::new(None) };
}

/// The operation whose run is being polled on this thread now, if any: the
/// one a line logged now belongs to.
pub fn current() -> Option<OperationId> {
    RUNNING.with(Cell::get)
}

/// Calls `f` as part of `operation`'s run: a line it logs belongs to it.
pub fn within<T>(operation: OperationId, f: impl FnOnce() -> T) -> T {
    let _marked = Marked::new(operation);
    f()
}

/// `future`, as part of `operation`'s run: every line logged while it is
/// polled belongs to `operation`, an inner run's to that run.
pub fn running<F: Future>(operation: OperationId, future: F) -> Running<F> {
    Running {
        operation: Some(operation),
        future: Box::pin(future),
    }
}

/// `future`, as part of the run being polled now ([`current`]), if any: a
/// task spawned on a run's behalf keeps its mark, so what it logs is in the
/// run's own log too.
pub fn carried<F: Future>(future: F) -> Running<F> {
    Running {
        operation: current(),
        future: Box::pin(future),
    }
}

/// A run's future, marked with its operation, if any, while it is polled.
#[must_use = "a future does nothing unless polled"]
pub struct Running<F> {
    operation: Option<OperationId>,
    future: Pin<Box<F>>,
}

impl<F: Future> Future for Running<F> {
    type Output = F::Output;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let _marked = self.operation.map(Marked::new);
        self.future.as_mut().poll(cx)
    }
}

/// The mark of one run on this thread, put back as it was when dropped, a
/// panic's unwinding included.
struct Marked {
    before: Option<OperationId>,
}

impl Marked {
    fn new(operation: OperationId) -> Self {
        Self {
            before: RUNNING.with(|running| running.replace(Some(operation))),
        }
    }
}

impl Drop for Marked {
    fn drop(&mut self) {
        RUNNING.with(|running| running.set(self.before));
    }
}

/// The most lines the queue holds for the writer: one past them is lost,
/// and counted as lost against its run.
pub const QUEUE_LINES: usize = 10_000;

/// How often the writer lets go of what the caps no longer keep when no
/// line comes.
pub const SWEEP_EVERY: SignedDuration = SignedDuration::from_hours(1);

/// The runs' lines the daemon's logger hands over, waiting for the writer.
/// [`Self::record`] is synchronous and quick: the logger records from
/// whatever thread logs, so it never waits on anything but the queue
/// itself, and never logs.
#[derive(Debug, Default)]
pub struct RunLogQueue {
    waiting: Mutex<Waiting>,
    wake: AtomicWaker,
}

#[derive(Debug, Default)]
struct Waiting {
    lines: VecDeque<(OperationId, LogLine)>,
    /// Each run's lines lost since the writer last took the queue, oldest
    /// run first. A line is lost only while `lines` is full, so every line
    /// lost was written after every line waiting.
    lost: Vec<(OperationId, u64)>,
}

impl RunLogQueue {
    pub fn new() -> Self {
        Self::default()
    }

    /// Queues `line` for `operation`'s log, or counts it as lost when
    /// [`QUEUE_LINES`] are waiting already.
    pub fn record(&self, operation: OperationId, line: LogLine) {
        {
            let mut waiting = self.waiting.lock().unwrap_or_else(PoisonError::into_inner);
            if waiting.lines.len() < QUEUE_LINES {
                waiting.lines.push_back((operation, line));
            } else {
                match waiting.lost.iter_mut().find(|(id, _)| *id == operation) {
                    Some((_, count)) => *count = count.saturating_add(1),
                    None => waiting.lost.push((operation, 1)),
                }
            }
        }
        self.wake.wake();
    }

    /// Every line waiting, taken from the queue, by run: first the runs
    /// with lines waiting, in the order each first wrote one, then the runs
    /// that only lost lines. Each run's lines are in the order written, and
    /// its count of lines lost came after them.
    pub fn take(&self) -> Vec<RunLines> {
        let Waiting { lines, lost } =
            std::mem::take(&mut *self.waiting.lock().unwrap_or_else(PoisonError::into_inner));
        let mut runs: Vec<RunLines> = Vec::new();
        for (operation, line) in lines {
            match runs.iter_mut().find(|run| run.operation == operation) {
                Some(run) => run.lines.push(line),
                None => runs.push(RunLines {
                    operation,
                    lines: vec![line],
                    lost: 0,
                }),
            }
        }
        for (operation, count) in lost {
            match runs.iter_mut().find(|run| run.operation == operation) {
                Some(run) => run.lost = count,
                None => runs.push(RunLines {
                    operation,
                    lines: Vec::new(),
                    lost: count,
                }),
            }
        }
        runs
    }

    /// Done once a line waits. A line is lost only while the queue is full,
    /// so a count of lines lost never waits without a line.
    async fn waited(&self) {
        futures::future::poll_fn(|cx| {
            self.wake.register(cx.waker());
            let waiting = self.waiting.lock().unwrap_or_else(PoisonError::into_inner);
            if waiting.lines.is_empty() {
                Poll::Pending
            } else {
                Poll::Ready(())
            }
        })
        .await;
    }
}

/// Keeps the queued lines in the store, every line waiting in one write,
/// and lets go of what the caps no longer keep as it starts and every
/// [`SWEEP_EVERY`] that no line comes. A write the store refuses is
/// reported, by its code, and its lines are let go: the daemon log has
/// them still.
pub struct RunLogWriter {
    pub queue: Arc<RunLogQueue>,
    pub store: Arc<dyn RunLogStore>,
    pub clock: Arc<dyn Clock>,
    /// Told of each write the store refused.
    pub refused: Arc<dyn Fn(&StoreError) + Send + Sync>,
}

impl RunLogWriter {
    /// Runs until the daemon stops.
    pub async fn run(self) {
        if let Err(error) = self.store.sweep(self.clock.now()).await {
            (self.refused)(&error);
        }
        loop {
            let waited = futures::select_biased! {
                () = self.queue.waited().fuse() => true,
                () = self.clock.sleep(SWEEP_EVERY).fuse() => false,
            };
            let written = if waited {
                let runs = self.queue.take();
                self.store.keep(&runs, self.clock.now()).await
            } else {
                self.store.sweep(self.clock.now()).await
            };
            if let Err(error) = written {
                (self.refused)(&error);
            }
        }
    }
}

/// `page` as the API answers it.
pub fn answer(page: &RunLogPage) -> OperationLogDto {
    OperationLogDto {
        lines: page.lines.iter().map(line_dto).collect(),
        next: page.next,
        let_go: page.let_go,
        lost: page.lost,
        written: page.written,
    }
}

#[cfg(test)]
mod tests;
