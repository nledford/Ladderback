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

use std::collections::VecDeque;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};

use api::OperationLogDto;
use domain::daemon_log::LogLine;
use domain::run_log::{RunLines, RunLogPage};
use domain::{OperationId, SignedDuration};

use crate::ports::{Clock, RunLogStore, StoreError};

/// The operation whose run is being polled on this thread now, if any: the
/// one a line logged now belongs to.
pub fn current() -> Option<OperationId> {
    None
}

/// Calls `f` as part of `operation`'s run: a line it logs belongs to it.
pub fn within<T>(_operation: OperationId, f: impl FnOnce() -> T) -> T {
    f()
}

/// `future`, as part of `operation`'s run: every line logged while it is
/// polled belongs to `operation`, an inner run's to that run.
pub fn running<F: Future>(_operation: OperationId, future: F) -> Running<F> {
    Running {
        future: Box::pin(future),
    }
}

/// `future`, as part of the run being polled now ([`current`]), if any: a
/// task spawned on a run's behalf keeps its mark, so what it logs is in the
/// run's own log too.
pub fn carried<F: Future>(future: F) -> Running<F> {
    Running {
        future: Box::pin(future),
    }
}

/// A run's future, marked with its operation, if any, while it is polled.
#[must_use = "a future does nothing unless polled"]
pub struct Running<F> {
    future: Pin<Box<F>>,
}

impl<F: Future> Future for Running<F> {
    type Output = F::Output;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        self.future.as_mut().poll(cx)
    }
}

/// The most lines the queue holds for the writer: one past them is lost,
/// and counted as lost against its run.
pub const QUEUE_LINES: usize = 10_000;

/// How often the writer lets go of what the caps no longer keep when no
/// line comes.
pub const SWEEP_EVERY: SignedDuration = SignedDuration::from_hours(1);

/// The runs' lines the daemon's logger hands over, waiting for the writer.
#[derive(Debug, Default)]
pub struct RunLogQueue {
    waiting: Mutex<Waiting>,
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
    pub fn record(&self, _operation: OperationId, _line: LogLine) {
        todo!()
    }

    /// Every line waiting, taken from the queue, by run: first the runs
    /// with lines waiting, in the order each first wrote one, then the runs
    /// that only lost lines. Each run's lines are in the order written, and
    /// its count of lines lost came after them.
    pub fn take(&self) -> Vec<RunLines> {
        todo!()
    }

    /// Done once a line waits.
    async fn waited(&self) {
        todo!()
    }
}

/// Keeps the queued lines in the store, every line waiting in one write,
/// and lets go of what the caps no longer keep as it starts and every
/// [`SWEEP_EVERY`] that no line comes.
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
        todo!()
    }
}

/// `page` as the API answers it.
pub fn answer(_page: &RunLogPage) -> OperationLogDto {
    todo!()
}

#[cfg(test)]
mod tests;
