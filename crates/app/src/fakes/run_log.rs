use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use async_trait::async_trait;
use domain::daemon_log::LogLine;
use domain::run_log::{self, MAX_BYTES, RunCounts, RunLines, RunLogPage};
use domain::{OperationId, Timestamp};

use crate::fakes::InMemoryOperationStore;
use crate::ports::{OperationStore, RunLogStore, StoreError};

/// Each run's log, kept in memory, for use-case tests and acceptance
/// scenarios. It keeps what the real store keeps, within the same caps.
#[derive(Default)]
pub struct InMemoryRunLog {
    runs: Mutex<BTreeMap<OperationId, Run>>,
    /// The operation log in the same database, whose operations' ends the
    /// retention counts from, and without whose operation no line is kept.
    operations: Arc<InMemoryOperationStore>,
    /// Whether it refuses every call, as a database that fails does.
    failing: AtomicBool,
}

/// One run's log: its kept lines, oldest first, and its counts.
#[derive(Default)]
struct Run {
    lines: Vec<LogLine>,
    counts: RunCounts,
}

impl Run {
    fn bytes(&self) -> u64 {
        self.lines
            .iter()
            .map(run_log::line_bytes)
            .fold(0, u64::saturating_add)
    }

    fn let_all_go(&mut self) {
        self.counts.let_go = self.counts.written;
        self.lines.clear();
    }
}

/// How an operation whose run keeps lines stands, as the retention reads
/// it: whether it has ended, and when it finished and started.
struct Standing {
    finished: bool,
    finished_at: Option<Timestamp>,
    started_at: Option<Timestamp>,
}

impl InMemoryRunLog {
    /// Shares a database with `operations`, as the real stores do.
    pub fn with_operations(operations: Arc<InMemoryOperationStore>) -> Self {
        Self {
            operations,
            ..Self::default()
        }
    }

    /// The operation log in the same database.
    pub fn operations(&self) -> Arc<InMemoryOperationStore> {
        Arc::clone(&self.operations)
    }

    /// From now on, refuses every call.
    pub fn fail(&self) {
        self.failing.store(true, Ordering::SeqCst);
    }

    fn refusing(&self) -> Result<(), StoreError> {
        if self.failing.load(Ordering::SeqCst) {
            return Err(StoreError::Unavailable {
                detail: "the run log is failing".to_owned(),
            });
        }
        Ok(())
    }

    // Each call changes the map under one lock, and nothing in it panics.
    fn runs(&self) -> MutexGuard<'_, BTreeMap<OperationId, Run>> {
        self.runs.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// How each of `ids` stands in the operation log, read before the
    /// lock is taken.
    async fn standings(
        &self,
        ids: impl IntoIterator<Item = OperationId>,
    ) -> Result<BTreeMap<OperationId, Standing>, StoreError> {
        let mut standings = BTreeMap::new();
        for id in ids {
            if let Some(detail) = self.operations.get(id).await? {
                standings.insert(
                    id,
                    Standing {
                        finished: detail.record.status.is_finished(),
                        finished_at: detail.record.finished_at,
                        started_at: detail.record.started_at,
                    },
                );
            }
        }
        Ok(standings)
    }

    /// The runs that keep lines.
    fn held(&self) -> Vec<OperationId> {
        self.runs()
            .iter()
            .filter(|(_, run)| !run.lines.is_empty())
            .map(|(id, _)| *id)
            .collect()
    }

    fn let_go_past_caps(
        runs: &mut BTreeMap<OperationId, Run>,
        standings: &BTreeMap<OperationId, Standing>,
        now: Timestamp,
    ) {
        for (id, run) in runs.iter_mut() {
            let ended = standings.get(id).and_then(|standing| {
                run_log::ended(
                    standing.finished,
                    standing.finished_at,
                    run.lines.last().map(LogLine::at),
                    standing.started_at,
                )
            });
            if ended.is_some_and(|ended| run_log::expired(ended, now)) {
                run.let_all_go();
            }
        }
        // The oldest runs first: their IDs are UUIDv7, in time order.
        let mut total: u64 = runs.values().map(Run::bytes).fold(0, u64::saturating_add);
        for run in runs.values_mut() {
            if total <= MAX_BYTES {
                break;
            }
            total = total.saturating_sub(run.bytes());
            run.let_all_go();
        }
    }
}

#[async_trait]
impl RunLogStore for InMemoryRunLog {
    async fn keep(&self, given: &[RunLines], now: Timestamp) -> Result<(), StoreError> {
        self.refusing()?;
        let mut ids = self.held();
        ids.extend(given.iter().map(|lines| lines.operation));
        let standings = self.standings(ids).await?;
        let mut runs = self.runs();
        for lines in given {
            // An operation the log doesn't hold keeps nothing.
            if !standings.contains_key(&lines.operation) {
                continue;
            }
            let run = runs.entry(lines.operation).or_default();
            for line in &lines.lines {
                run.counts.written = run.counts.written.saturating_add(1);
                run.lines.push(line.clone().numbered(run.counts.written));
            }
            run.counts.lost = run.counts.lost.saturating_add(lines.lost);
            let oldest = run_log::oldest_kept(run.counts.written);
            let before = run.lines.len();
            run.lines.retain(|line| line.number() >= oldest);
            let dropped = u64::try_from(before.saturating_sub(run.lines.len())).unwrap_or(0);
            run.counts.let_go = run.counts.let_go.saturating_add(dropped);
        }
        Self::let_go_past_caps(&mut runs, &standings, now);
        Ok(())
    }

    async fn sweep(&self, now: Timestamp) -> Result<(), StoreError> {
        self.refusing()?;
        let standings = self.standings(self.held()).await?;
        Self::let_go_past_caps(&mut self.runs(), &standings, now);
        Ok(())
    }

    async fn page(
        &self,
        operation: OperationId,
        before: Option<u64>,
    ) -> Result<RunLogPage, StoreError> {
        self.refusing()?;
        let runs = self.runs();
        let Some(run) = runs.get(&operation) else {
            return Ok(run_log::page(&[], before, RunCounts::default()));
        };
        Ok(run_log::page(run.lines.iter().rev(), before, run.counts))
    }
}
