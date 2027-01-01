use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

use async_trait::async_trait;
use domain::execution::owed::OwedRun;
use domain::execution::{FailureReason, Operation, OperationStatus};
use domain::{OperationId, PlanId, Timestamp, Uuid};

use crate::ports::{
    EngineResult, HistoryPage, HistoryQuery, OperationDetail, OperationRecord, OperationStore,
    Owing, Recovered, RepositoryKey, Start, StoreError,
};

/// An operation log that lives in memory, for use-case tests and acceptance
/// scenarios. It keeps what the real stores keep, and nothing else.
#[derive(Default)]
pub struct InMemoryOperationStore {
    stored: Mutex<BTreeMap<OperationId, OperationDetail>>,
    /// When the start that ended each operation it ended with no finish
    /// time ran, as the real store keeps it (#2232).
    recovered: Mutex<BTreeMap<OperationId, Timestamp>>,
    /// Whether `get` fails, as a database that can't be read does.
    failing_get: AtomicBool,
    /// Whether `list` fails, as a database that can't be read does.
    failing_list: AtomicBool,
    /// Whether `save` refuses, as a locked database does.
    refusing_saves: AtomicBool,
}

impl InMemoryOperationStore {
    pub fn new() -> Self {
        Self::default()
    }

    /// Makes each `get` fail from now on, as a database that can't be read
    /// does.
    pub fn fails_to_get(&self) {
        self.failing_get.store(true, Ordering::SeqCst);
    }

    /// Makes each `list` fail from now on, as a database that can't be read
    /// does.
    pub fn fails_to_list(&self) {
        self.failing_list.store(true, Ordering::SeqCst);
    }

    /// Makes each `save` refuse from now on, as a locked database does.
    pub fn refuses_saves(&self) {
        self.refusing_saves.store(true, Ordering::SeqCst);
    }

    /// Removes `op` while it is queued, as the real store does when a
    /// scheduled run's turn finds it skipped; `false` when it isn't.
    pub fn drop_queued(&self, op: OperationId) -> bool {
        let mut stored = self.stored();
        let queued = stored
            .get(&op)
            .is_some_and(|detail| detail.record.status == OperationStatus::Queued);
        if queued {
            stored.remove(&op);
        }
        queued
    }

    // Each change is an insert or a plain assignment that cannot panic partway,
    // so a panic elsewhere can't leave the map half-written.
    fn stored(&self) -> MutexGuard<'_, BTreeMap<OperationId, OperationDetail>> {
        self.stored.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn recovered(&self) -> MutexGuard<'_, BTreeMap<OperationId, Timestamp>> {
        self.recovered
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
}

/// The ID of a running maintenance operation, other than `record`, on the
/// repository `record` maintains: the one that would make `record` a second.
fn holder_other_than(
    stored: &BTreeMap<OperationId, OperationDetail>,
    record: &OperationRecord,
) -> Option<OperationId> {
    let repository = record.maintaining()?;
    stored
        .values()
        .map(|detail| &detail.record)
        .find(|other| other.id != record.id && other.maintaining() == Some(repository))
        .map(|other| other.id)
}

#[async_trait]
impl OperationStore for InMemoryOperationStore {
    async fn save(
        &self,
        operation: &Operation,
        result: Option<&EngineResult>,
    ) -> Result<(), StoreError> {
        if self.refusing_saves.load(Ordering::SeqCst) {
            return Err(StoreError::Unavailable {
                detail: "the database is locked".to_owned(),
            });
        }
        let record = OperationRecord::of(operation, result);
        let mut stored = self.stored();
        // The backstop: a second running maintenance operation never gets in
        // by `save` either.
        if holder_other_than(&stored, &record).is_some() {
            return Err(StoreError::Unavailable {
                detail: "another maintenance operation is running on the repository".to_owned(),
            });
        }
        let detail = OperationDetail {
            record,
            warnings: operation.warnings().to_vec(),
        };
        stored.insert(operation.id(), detail);
        Ok(())
    }

    async fn try_start(&self, operation: &Operation) -> Result<Start, StoreError> {
        let record = OperationRecord::of(operation, None);
        if record.status != OperationStatus::Running {
            return Err(StoreError::Unavailable {
                detail: "only a running operation can be started".to_owned(),
            });
        }
        let mut stored = self.stored();
        if let Some(running) = holder_other_than(&stored, &record) {
            return Ok(Start::Refused { running });
        }
        let detail = OperationDetail {
            record,
            warnings: operation.warnings().to_vec(),
        };
        stored.insert(operation.id(), detail);
        Ok(Start::Started)
    }

    async fn running_maintenance(
        &self,
        repository: Option<&domain::RepositoryId>,
    ) -> Result<Option<OperationId>, StoreError> {
        Ok(self
            .stored()
            .values()
            .map(|detail| &detail.record)
            .find(|record| {
                record
                    .maintaining()
                    .is_some_and(|held| repository.is_none_or(|asked| asked == held))
            })
            .map(|record| record.id))
    }

    async fn get(&self, id: OperationId) -> Result<Option<OperationDetail>, StoreError> {
        if self.failing_get.load(Ordering::SeqCst) {
            return Err(StoreError::Unavailable {
                detail: "the operation log is failing".to_owned(),
            });
        }
        Ok(self.stored().get(&id).cloned())
    }

    async fn list(&self, query: &HistoryQuery) -> Result<HistoryPage, StoreError> {
        if self.failing_list.load(Ordering::SeqCst) {
            return Err(StoreError::Unavailable {
                detail: "the operation log can't be read".to_owned(),
            });
        }
        let stored = self.stored();
        let since = query.since.map(ceiling_millisecond);
        let until = query.until.map(ceiling_millisecond);
        let mut matching = stored
            .iter()
            .rev()
            .filter(|(id, _)| query.after.is_none_or(|after| **id < after))
            .map(|(_, detail)| &detail.record)
            .filter(|record| {
                let queued = record.queued_at.as_millisecond();
                since.is_none_or(|since| queued >= since)
                    && until.is_none_or(|until| queued < until)
            })
            .filter(|record| {
                query
                    .plan
                    .as_ref()
                    .is_none_or(|plan| record.target.plan.as_ref() == Some(plan))
            })
            .filter(|record| {
                query.runs.as_ref().is_none_or(|runs| {
                    record.kind == runs.kind
                        && record.repository_alias.as_ref() == Some(&runs.repository)
                })
            });
        let operations: Vec<OperationRecord> =
            matching.by_ref().take(query.limit.get()).cloned().collect();
        let more_remain = matching.next().is_some();
        let next = operations
            .last()
            .filter(|_| more_remain)
            .map(|last| last.id);
        Ok(HistoryPage { operations, next })
    }

    async fn ever_succeeded(&self, plan: &PlanId) -> Result<bool, StoreError> {
        Ok(self.stored().values().any(|detail| {
            detail.record.target.plan.as_ref() == Some(plan)
                && matches!(
                    detail.record.status,
                    OperationStatus::Succeeded | OperationStatus::SucceededWithWarnings
                )
        }))
    }

    async fn noticed(
        &self,
        condition: domain::fleet::RepositoryCondition,
        repository: RepositoryKey<'_>,
    ) -> Result<Option<crate::ports::Noticed>, StoreError> {
        // Locked in the order `end_owing` locks them.
        let stored = self.stored();
        let recovered = self.recovered();
        // `None`, still running, ends after every time.
        let ended = |record: &OperationRecord| {
            record
                .finished_at
                .or_else(|| recovered.get(&record.id).copied())
        };
        Ok(stored
            .values()
            .map(|detail| &detail.record)
            .filter(|record| record.names(repository) && record.notices(condition))
            .max_by_key(|record| {
                let at = ended(record);
                (at.is_none(), at)
            })
            .map(|record| crate::ports::Noticed {
                at: ended(record),
                repository: record.target.repository.clone(),
            }))
    }

    async fn recover(
        &self,
        reason: &FailureReason,
        owing: &Owing<'_>,
    ) -> Result<Recovered, StoreError> {
        // When the daemon stopped is unknown: no finish time (decision 40).
        Ok(self.end_owing(reason, None, owing))
    }
}

impl InMemoryOperationStore {
    /// Ends every running operation as failed with `reason`, finished at
    /// `owing.at`, and queues the run each one it ends is owed (decision
    /// 183), as the daemon's orderly stop ends them in its log (decision
    /// 92). Returns what it did, as [`OperationStore::recover`] does.
    pub fn end_running(&self, reason: &FailureReason, owing: &Owing<'_>) -> Recovered {
        self.end_owing(reason, Some(owing.at), owing)
    }

    /// Ends the running operations as failed with `reason`, finished at
    /// `finished_at`, and queues each one's owed run, in one change.
    fn end_owing(
        &self,
        reason: &FailureReason,
        finished_at: Option<Timestamp>,
        owing: &Owing<'_>,
    ) -> Recovered {
        let mut stored = self.stored();
        let mut ended_with_no_finish = self.recovered();
        let mut recovered = Recovered::default();
        let mut owed_runs = Vec::new();
        // The map is in ID order, which is time order: the oldest first.
        for detail in stored.values_mut() {
            let record = &mut detail.record;
            if record.status != OperationStatus::Running {
                continue;
            }
            record.status = OperationStatus::Failed {
                reason: reason.clone(),
            };
            record.finished_at = finished_at;
            if finished_at.is_none() {
                ended_with_no_finish.insert(record.id, owing.at);
            }
            recovered.ended.push(record.id);
            let owed = OwedRun::of(
                record.kind,
                &record.trigger,
                &record.target,
                reason,
                owing.id,
                owing.at,
            );
            if let Some(owed) = owed {
                recovered.owed.push(record.id);
                owed_runs.push(owed);
            }
        }
        for owed in owed_runs {
            let detail = OperationDetail {
                record: OperationRecord::of(&owed, None),
                warnings: Vec::new(),
            };
            stored.insert(owed.id(), detail);
        }
        recovered.queued = stored
            .values()
            .filter(|detail| detail.record.status == OperationStatus::Queued)
            .map(|detail| detail.record.clone())
            .collect();
        recovered
    }
}

/// Owing at `at`, each owed run under the ID [`next_owed_id`] makes: for
/// tests that cut off no run the schedule started, or don't name the owed
/// run's ID.
pub fn owing_at(at: Timestamp) -> Owing<'static> {
    Owing {
        at,
        id: &next_owed_id,
    }
}

/// An ID for a run a stop or a crash owes, made in turn, after every ID a
/// test names by a small number.
pub fn next_owed_id() -> OperationId {
    static MADE: AtomicU64 = AtomicU64::new(0);
    let made = MADE.fetch_add(1, Ordering::Relaxed);
    OperationId::from_uuid(Uuid::from_u128((1 << 120) + u128::from(made)))
}

/// `at` rounded up to the whole millisecond, as the SQLite store compares
/// its millisecond `queued_at` column.
fn ceiling_millisecond(at: Timestamp) -> i64 {
    let nanos = at.as_nanosecond();
    let millis = nanos.div_euclid(1_000_000) + i128::from(nanos.rem_euclid(1_000_000) != 0);
    i64::try_from(millis).unwrap_or(if millis < 0 { i64::MIN } else { i64::MAX })
}

#[cfg(test)]
mod tests {
    use super::next_owed_id;

    /// Each owed run's ID is new, later than the last, and after every ID
    /// a test names by a small number.
    #[test]
    fn owed_ids_are_made_in_turn_after_the_small_ones() {
        let first = next_owed_id().as_uuid().as_u128();
        let second = next_owed_id().as_uuid().as_u128();

        assert!(first >= 1 << 120, "{first:#x}");
        assert!(second > first, "{first:#x} then {second:#x}");
        assert!(second - first < 1 << 64, "{first:#x} then {second:#x}");
    }
}
