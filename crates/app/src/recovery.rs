//! Startup recovery: ending what an earlier run left running, and running
//! again what it left queued (technical design §5, §9; decisions 40 and 73).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use api::UiEvent;
use domain::execution::owed::{OwedMissed, OwedRun};
use domain::execution::{FailureReason, Operation, OperationKind, PlanLost, Target, Trigger};
use domain::planning::AgentConfig;
use domain::{OperationId, PlanId, Timestamp};

use crate::announce::{self, announce_end};
use crate::ports::{EventBus, OperationRecord, OperationStore, Owing, Recovered, StoreError};
use crate::pulse::Pulse;
use crate::schedule::{PlanRuns, ScheduleReport};
use crate::secrets::UnlockWait;

/// Why the persistent queue can't run a queued operation again at the start,
/// so that it ends as failed with [`FailureReason::DaemonStopped`]
/// (decision 73).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QueuedEnd {
    /// The configuration couldn't be read, so no backup's job can be built.
    ConfigUnreadable,
    /// The backup's plan is no longer configured.
    PlanGone,
    /// The backup's plan now backs up to another repository than the one the
    /// operation was queued for, or the operation was queued before its
    /// repository's ID was known and can't be told to be on it (#1711).
    RepositoryChanged,
    /// An older queued backup of the same plan runs again: a plan never has
    /// two runs waiting (decision 75), and that one backs up the sources as
    /// they are when it starts.
    PlanRunsAgain,
    /// Not a backup: the log doesn't keep the job of any other kind.
    JobNotKept,
    /// A run owed for a scheduled backup a stop or a crash cut off whose
    /// plan's next scheduled run came first, or whose plan doesn't make up
    /// for runs it missed: it ends as failed with
    /// [`FailureReason::OwedRunMissed`], and is reported missed (decision
    /// 183).
    OwedRunMissed(OwedMissed),
}

/// Ends every operation the log still shows as running, as failed with
/// [`FailureReason::DaemonStopped`], and hands back the queued ones. The
/// daemon runs it once at start, before it accepts a request: nothing is
/// running yet, so whatever the log calls running was left by a process
/// that stopped, and a running maintenance operation among it must stop
/// holding its repository (I7).
///
/// It ends running operations as failed, never as succeeded and never by
/// running them again: what an operation did before the process stopped is
/// unknown. It runs no hooks, because they belonged to the process that is
/// gone, and announces each operation it ends as any failed operation is
/// announced (§4.4, §11), once the log has its end: a start that couldn't
/// write the end announces nothing, and the next start, which ends it,
/// announces it then. A queued operation never reached the engine, so it is
/// the persistent queue's (§5): [`resume`](Self::resume) runs it again.
pub struct RecoverOperations {
    store: Arc<dyn OperationStore>,
    events: Option<Arc<dyn EventBus>>,
    pulse: Option<Arc<Pulse>>,
}

impl RecoverOperations {
    pub fn new(store: Arc<dyn OperationStore>) -> Self {
        Self {
            store,
            events: None,
            pulse: None,
        }
    }

    /// Announces on `events` each operation it ends as failed: the
    /// notification rules hear it there (§11).
    #[must_use]
    pub fn with_events(mut self, events: Arc<dyn EventBus>) -> Self {
        self.events = Some(events);
        self
    }

    /// Marks the scheduler's `pulse` after each backup it runs again, as
    /// the scheduler does after each plan it starts, since each resolves
    /// its plan's secrets (decision 196).
    #[must_use]
    pub fn with_pulse(mut self, pulse: Arc<Pulse>) -> Self {
        self.pulse = Some(pulse);
        self
    }

    /// Ends the running operations, queues the run each is owed at `now`
    /// under an ID `id` makes (decision 183), announces each one ended that
    /// isn't owed a run as failed at `now`, and returns them and the queued
    /// ones, the owed runs among them, oldest first. One owed a run reports
    /// by that run's outcome: nothing is announced at the stop. An error
    /// means the log could not be changed and nothing was, so nothing is
    /// announced: the daemon refuses to start rather than serve with a
    /// repository held for good.
    pub async fn recover(
        &self,
        now: Timestamp,
        id: &(dyn Fn() -> OperationId + Send + Sync),
    ) -> Result<Recovered, StoreError> {
        let owing = Owing { at: now, id };
        let recovered = self
            .store
            .recover(&FailureReason::DaemonStopped, &owing)
            .await?;
        if let Some(events) = &self.events {
            for &id in &recovered.ended {
                if !recovered.owed.contains(&id) {
                    events.publish(announce::daemon_stopped(id, now)).await;
                }
            }
        }
        Ok(recovered)
    }

    /// Runs again, oldest first, the oldest queued backup of each plan
    /// `config` still has, on the repository it was queued for, under its
    /// own ID and trigger (decision 73): a plan never has two runs waiting
    /// (decision 75), and that one backs up the sources as they are when it
    /// starts. `config` is `None` when the configuration can't be read. An
    /// owed run whose plan's next scheduled run, as `unlock_of` bounds it,
    /// came first, or whose plan has no schedule or doesn't make up for
    /// runs it missed, ends as failed with [`FailureReason::OwedRunMissed`]
    /// at `now` and is announced as `backup.missed` once the log has its
    /// end (decision 183). A queued operation the queue can't run again, or
    /// a later backup of a plan that runs again, ends as failed with
    /// [`FailureReason::DaemonStopped`] at `now`, as decision 40 ended every
    /// queued one, `runs` is told why ([`QueuedEnd`]), and the end is
    /// announced once the log has it. A write the log refuses is reported
    /// through `runs`, announces nothing and leaves that operation queued.
    pub async fn resume(
        &self,
        queued: Vec<OperationRecord>,
        config: Option<&AgentConfig>,
        unlock_of: &BTreeMap<PlanId, crate::secrets::UnlockWait>,
        runs: &dyn PlanRuns,
        now: Timestamp,
    ) {
        // The plans a backup runs again for: one each.
        let mut resumed = BTreeSet::new();
        for record in queued {
            // Recovery hands back queued rows only; one that isn't is the
            // log's fault, said and left as it is rather than run or ended.
            let Some(operation) = record.queued_operation() else {
                runs.report(ScheduleReport::Store(StoreError::Corrupt {
                    detail: format!("operation {:?} came back as queued and isn't", record.id),
                }));
                continue;
            };
            let why = match (record.kind, config) {
                (OperationKind::Backup, Some(config)) => match record.target.plan_lost(config) {
                    None => {
                        if let Some(missed) = owed_missed(&record, config, unlock_of, now) {
                            self.miss_owed(&record, operation, missed, runs, now).await;
                            continue;
                        }
                        // The oldest that can run is the one kept: a backup
                        // whose repository changed takes no later one with
                        // it.
                        if resumed.insert(record.target.plan.clone()) {
                            let unlock = record
                                .target
                                .plan
                                .as_ref()
                                .and_then(|plan| unlock_of.get(plan))
                                .cloned();
                            runs.resume(operation, unlock).await;
                            if let Some(pulse) = &self.pulse {
                                pulse.passed();
                            }
                            continue;
                        }
                        QueuedEnd::PlanRunsAgain
                    }
                    Some(PlanLost::Gone) => QueuedEnd::PlanGone,
                    Some(PlanLost::Moved) => QueuedEnd::RepositoryChanged,
                },
                (OperationKind::Backup, None) => QueuedEnd::ConfigUnreadable,
                _ => QueuedEnd::JobNotKept,
            };
            runs.report(ScheduleReport::QueuedEnded {
                operation: record.id,
                kind: record.kind,
                why,
            });
            // A queued operation never ends otherwise: fail is allowed. A
            // start whose write is refused leaves it queued for the next. An
            // owed run that doesn't run is withdrawn, never cut off: a run of
            // its plan goes ahead in its place, or the plan was deleted or
            // moved, and its end is told to no one (decision 183, I8).
            let reason = match (&record.trigger, why) {
                (Trigger::Owed, QueuedEnd::PlanRunsAgain) => FailureReason::Superseded,
                (Trigger::Owed, QueuedEnd::PlanGone) => FailureReason::PlanRemoved,
                (Trigger::Owed, QueuedEnd::RepositoryChanged) => FailureReason::PlanMoved,
                _ => FailureReason::DaemonStopped,
            };
            if let Err(error) = self.end_queued(operation, reason, now).await {
                runs.report(ScheduleReport::Store(error));
            }
        }
    }

    /// Ends `operation`, the owed run `record` holds, which `missed` drops
    /// (decision 183): `runs` is told why, it ends as failed with
    /// [`FailureReason::OwedRunMissed`] at `now`, and once the log has the
    /// end, `backup.missed` is announced for its plan at the time it was
    /// owed. A write the log refuses is reported through `runs`, announces
    /// nothing and leaves it queued for the next start.
    async fn miss_owed(
        &self,
        record: &OperationRecord,
        operation: Operation,
        missed: OwedMissed,
        runs: &dyn PlanRuns,
        now: Timestamp,
    ) {
        runs.report(ScheduleReport::QueuedEnded {
            operation: record.id,
            kind: record.kind,
            why: QueuedEnd::OwedRunMissed(missed),
        });
        if let Err(error) = self
            .end_queued(operation, FailureReason::OwedRunMissed, now)
            .await
        {
            runs.report(ScheduleReport::Store(error));
            return;
        }
        if let (Some(events), Some(plan)) = (&self.events, &record.target.plan) {
            events
                .publish(UiEvent::BackupMissed {
                    plan: plan.as_str().to_owned(),
                    at: record.queued_at.to_string(),
                })
                .await;
        }
    }

    /// Ends `operation`, a queued operation that can't run, as failed with
    /// `reason` at `now`, and announces the end once the log has it. An
    /// operation no longer queued is left as it is. A write the log refuses
    /// announces nothing, leaves the operation queued and is the error.
    pub async fn end_queued(
        &self,
        mut operation: Operation,
        reason: FailureReason,
        now: Timestamp,
    ) -> Result<(), StoreError> {
        if operation.fail(reason, now).is_err() {
            return Ok(());
        }
        self.store.save(&operation, None).await?;
        announce_end(self.events.as_deref(), &operation).await;
        Ok(())
    }
}

/// Why the owed run `record` holds is dropped rather than run once the agent
/// serves again at `now` under `config` (decision 183), its plan's next
/// scheduled run being the bound `unlock_of` holds for it: `None` when it
/// runs, or isn't an owed run.
fn owed_missed(
    record: &OperationRecord,
    config: &AgentConfig,
    unlock_of: &BTreeMap<PlanId, UnlockWait>,
    now: Timestamp,
) -> Option<OwedMissed> {
    if record.trigger != Trigger::Owed {
        return None;
    }
    let plan = record.target.plan.as_ref()?;
    let schedule = config
        .plans()
        .iter()
        .find(|held| held.id == *plan)
        .and_then(|held| held.schedule.as_ref());
    let next_run = unlock_of.get(plan).map(UnlockWait::until);
    OwedRun::fate(schedule, next_run, now).err()
}

/// The reason a queued backup on `target`, which a start took up again and
/// which waited for its keyring, ends with once the wait is over, or `None`
/// when it can run under `config`: `config-unusable` when the configuration
/// can't be read or used (`None`), `plan-removed` when its plan was deleted
/// and `plan-moved` when the plan now backs up to another repository than
/// the one the backup was queued for, or one it can't be told to be on
/// ([`Target::plan_lost`], #1711). Never `daemon-stopped`, which would
/// say the daemon stopped during it (decision 135, #1293).
pub fn waited_end(target: &Target, config: Option<&AgentConfig>) -> Option<FailureReason> {
    let Some(config) = config else {
        return Some(FailureReason::ConfigUnusable);
    };
    target.plan_lost(config).map(|lost| match lost {
        PlanLost::Gone => FailureReason::PlanRemoved,
        PlanLost::Moved => FailureReason::PlanMoved,
    })
}

#[cfg(test)]
#[cfg(feature = "fakes")]
mod tests {
    use std::assert_matches;
    use std::sync::{Arc, Mutex, PoisonError};

    use api::{ErrorCode, UiEvent};
    use async_trait::async_trait;
    use domain::execution::{
        FailureReason, Operation, OperationKind, OperationStatus, Target, Trigger,
    };
    use domain::planning::AgentConfig;
    use domain::{OperationId, PlanId, Timestamp, Uuid};

    use super::{QueuedEnd, RecoverOperations};
    use crate::fakes::InMemoryOperationStore;
    use crate::ports::{
        EngineResult, EventBus, EventSubscription, HistoryPage, HistoryQuery, OperationDetail,
        OperationRecord, OperationStore, Recovered, Start, StoreError,
    };
    use crate::schedule::{PlanRuns, ScheduleReport};

    /// A bus that keeps what is published on it.
    #[derive(Default)]
    struct Published(Mutex<Vec<UiEvent>>);

    impl Published {
        fn news(&self) -> Vec<UiEvent> {
            self.0
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone()
        }
    }

    #[async_trait]
    impl EventBus for Published {
        async fn publish(&self, event: UiEvent) {
            self.0
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(event);
        }

        async fn subscribe_from(&self, _after: Option<api::EventCursor>) -> EventSubscription {
            EventSubscription {
                resync: None,
                stream: Box::pin(futures::stream::empty()),
            }
        }

        async fn subscribe(&self) -> futures::stream::BoxStream<'static, UiEvent> {
            Box::pin(futures::stream::empty())
        }
    }

    /// The news that `id` failed because the daemon stopped, told at `at`.
    fn daemon_stopped(id: OperationId, at: Timestamp) -> UiEvent {
        UiEvent::OperationFailed {
            operation: id.as_uuid().hyphenated().to_string(),
            code: ErrorCode::DaemonStopped,
            args: Vec::new(),
            finished_at: at.to_string(),
            warnings: Vec::new(),
        }
    }

    /// The in-memory log, but one that refuses every save.
    struct RefusesSaves(Arc<InMemoryOperationStore>);

    #[async_trait]
    impl OperationStore for RefusesSaves {
        async fn noticed(
            &self,
            _condition: domain::fleet::RepositoryCondition,
            _repository: crate::ports::RepositoryKey<'_>,
        ) -> Result<Option<crate::ports::Noticed>, crate::ports::StoreError> {
            Ok(None)
        }
        async fn save(&self, _: &Operation, _: Option<&EngineResult>) -> Result<(), StoreError> {
            Err(StoreError::Unavailable {
                detail: "disk I/O error".to_owned(),
            })
        }

        async fn try_start(&self, operation: &Operation) -> Result<Start, StoreError> {
            self.0.try_start(operation).await
        }

        async fn get(&self, id: OperationId) -> Result<Option<OperationDetail>, StoreError> {
            self.0.get(id).await
        }

        async fn list(&self, query: &HistoryQuery) -> Result<HistoryPage, StoreError> {
            self.0.list(query).await
        }

        async fn ever_succeeded(&self, plan: &PlanId) -> Result<bool, StoreError> {
            self.0.ever_succeeded(plan).await
        }

        async fn running_maintenance(
            &self,
            repository: Option<&domain::RepositoryId>,
        ) -> Result<Option<domain::OperationId>, StoreError> {
            self.0.running_maintenance(repository).await
        }

        async fn recover(
            &self,
            reason: &FailureReason,
            owing: &crate::ports::Owing<'_>,
        ) -> Result<Recovered, StoreError> {
            self.0.recover(reason, owing).await
        }
    }

    #[derive(Default)]
    struct Recording {
        resumed: Mutex<Vec<Operation>>,
        reports: Mutex<Vec<ScheduleReport>>,
    }

    #[async_trait]
    impl PlanRuns for Recording {
        async fn start(
            &self,
            _: &PlanId,
            _: Trigger,
            _: crate::queue::Place,
            _: Option<crate::secrets::UnlockWait>,
        ) {
        }

        async fn resume(&self, operation: Operation, _: Option<crate::secrets::UnlockWait>) {
            self.resumed
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(operation);
        }

        async fn start_scheduled_maintenance(&self, _: crate::maintenance::DueMaintenance) {}

        fn report(&self, report: ScheduleReport) {
            self.reports
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(report);
        }
    }

    fn at(second: i64) -> Timestamp {
        Timestamp::from_second(1_800_000_000 + second).unwrap()
    }

    #[tokio::test]
    async fn a_record_that_is_not_queued_is_reported_and_left_as_it_is() {
        let id = OperationId::from_uuid(Uuid::from_u128(0x274));
        let mut running = Operation::queue(
            id,
            OperationKind::Prune,
            Trigger::Manual,
            Target {
                plan: None,
                repository: None,
            },
            at(0),
        );
        running.start(at(1)).unwrap();
        let store = Arc::new(InMemoryOperationStore::new());
        store.save(&running, None).await.unwrap();
        let runs = Recording::default();

        RecoverOperations::new(store.clone())
            .resume(
                vec![OperationRecord::of(&running, None)],
                Some(&AgentConfig::default()),
                &std::collections::BTreeMap::new(),
                &runs,
                at(10),
            )
            .await;

        let reports = runs
            .reports
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        assert_matches!(
            reports.as_slice(),
            [ScheduleReport::Store(StoreError::Corrupt { .. })],
            "{reports:?}"
        );
        assert!(
            runs.resumed
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .is_empty()
        );
        let kept = store.get(id).await.unwrap().map(|detail| detail.record);
        assert_eq!(kept, Some(OperationRecord::of(&running, None)));
    }

    /// A queued operation of `kind` on `plan`, saved in `store`.
    async fn queued(
        store: &InMemoryOperationStore,
        n: u128,
        kind: OperationKind,
        plan: Option<&str>,
    ) -> Operation {
        let operation = Operation::queue(
            OperationId::from_uuid(Uuid::from_u128(0x2740 + n)),
            kind,
            Trigger::Schedule,
            Target {
                plan: plan.map(|plan| PlanId::parse(plan).unwrap()),
                repository: None,
            },
            at(0),
        );
        store.save(&operation, None).await.unwrap();
        operation
    }

    /// What `runs` was told of the queued operations that ended.
    fn ended(runs: &Recording) -> Vec<ScheduleReport> {
        runs.reports
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .filter(|report| matches!(report, ScheduleReport::QueuedEnded { .. }))
            .cloned()
            .collect()
    }

    async fn is_failed(store: &InMemoryOperationStore, operation: &Operation) -> bool {
        let status = store
            .get(operation.id())
            .await
            .unwrap()
            .unwrap()
            .record
            .status;
        status
            == OperationStatus::Failed {
                reason: FailureReason::DaemonStopped,
            }
    }

    #[tokio::test]
    async fn every_queued_operation_that_ends_says_why() {
        let store = Arc::new(InMemoryOperationStore::new());
        let backup = queued(&store, 1, OperationKind::Backup, Some("home")).await;
        let check = queued(&store, 2, OperationKind::Check, None).await;
        let runs = Recording::default();

        RecoverOperations::new(store.clone())
            .resume(
                vec![
                    OperationRecord::of(&backup, None),
                    OperationRecord::of(&check, None),
                ],
                Some(&AgentConfig::default()),
                &std::collections::BTreeMap::new(),
                &runs,
                at(10),
            )
            .await;

        assert_eq!(
            ended(&runs),
            vec![
                ScheduleReport::QueuedEnded {
                    operation: backup.id(),
                    kind: OperationKind::Backup,
                    why: QueuedEnd::PlanGone,
                },
                ScheduleReport::QueuedEnded {
                    operation: check.id(),
                    kind: OperationKind::Check,
                    why: QueuedEnd::JobNotKept,
                },
            ]
        );
        assert!(is_failed(&store, &backup).await);
        assert!(is_failed(&store, &check).await);
    }

    #[tokio::test]
    async fn a_configuration_that_cannot_be_read_ends_every_queued_operation() {
        let store = Arc::new(InMemoryOperationStore::new());
        let backup = queued(&store, 3, OperationKind::Backup, Some("home")).await;
        let prune = queued(&store, 4, OperationKind::Prune, None).await;
        let runs = Recording::default();

        RecoverOperations::new(store.clone())
            .resume(
                vec![
                    OperationRecord::of(&backup, None),
                    OperationRecord::of(&prune, None),
                ],
                None,
                &std::collections::BTreeMap::new(),
                &runs,
                at(10),
            )
            .await;

        assert_eq!(
            ended(&runs),
            vec![
                ScheduleReport::QueuedEnded {
                    operation: backup.id(),
                    kind: OperationKind::Backup,
                    why: QueuedEnd::ConfigUnreadable,
                },
                ScheduleReport::QueuedEnded {
                    operation: prune.id(),
                    kind: OperationKind::Prune,
                    why: QueuedEnd::JobNotKept,
                },
            ]
        );
        assert!(
            runs.resumed
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .is_empty()
        );
        assert!(is_failed(&store, &backup).await);
        assert!(is_failed(&store, &prune).await);
    }

    /// An operation of `kind` on `plan`, started and saved in `store`.
    async fn running(
        store: &InMemoryOperationStore,
        n: u128,
        kind: OperationKind,
        plan: Option<&str>,
    ) -> Operation {
        let mut operation = Operation::queue(
            OperationId::from_uuid(Uuid::from_u128(0x2750 + n)),
            kind,
            Trigger::Manual,
            Target {
                plan: plan.map(|plan| PlanId::parse(plan).unwrap()),
                repository: None,
            },
            at(0),
        );
        operation.start(at(1)).unwrap();
        store.save(&operation, None).await.unwrap();
        operation
    }

    #[tokio::test]
    async fn each_running_operation_a_start_ends_is_announced_as_failed_once() {
        let store = Arc::new(InMemoryOperationStore::new());
        let backup = running(&store, 1, OperationKind::Backup, Some("home")).await;
        let check = running(&store, 2, OperationKind::Check, None).await;
        queued(&store, 3, OperationKind::Backup, Some("docs")).await;
        let mut ended = running(&store, 4, OperationKind::Backup, Some("photos")).await;
        ended.succeed(at(5)).unwrap();
        store.save(&ended, None).await.unwrap();
        let bus = Arc::new(Published::default());
        let recovery = RecoverOperations::new(store.clone()).with_events(bus.clone());

        recovery.recover(at(20), &owed_id).await.unwrap();
        recovery.recover(at(30), &owed_id).await.unwrap();

        assert_eq!(
            bus.news(),
            vec![
                daemon_stopped(backup.id(), at(20)),
                daemon_stopped(check.id(), at(20)),
            ],
            "each operation the first start ended, by ID, and nothing the second start found"
        );
    }

    /// The ID of the run a test's recovery owes.
    fn owed_id() -> OperationId {
        OperationId::from_uuid(Uuid::from_u128(0x2790))
    }

    /// Decision 183: a scheduled backup a start ends is owed a run, queued
    /// at the start's time, and is announced at no stop: the owed run's
    /// outcome is its report.
    #[tokio::test]
    async fn a_scheduled_backup_a_start_ends_is_owed_a_run_and_announced_at_no_stop() {
        let store = Arc::new(InMemoryOperationStore::new());
        let mut cut_off = Operation::queue(
            OperationId::from_uuid(Uuid::from_u128(0x2780)),
            OperationKind::Backup,
            Trigger::Schedule,
            Target {
                plan: Some(PlanId::parse("home").unwrap()),
                repository: None,
            },
            at(0),
        );
        cut_off.start(at(1)).unwrap();
        store.save(&cut_off, None).await.unwrap();
        let bus = Arc::new(Published::default());
        let recovery = RecoverOperations::new(store.clone()).with_events(bus.clone());

        let recovered = recovery.recover(at(20), &owed_id).await.unwrap();

        assert_eq!(bus.news(), Vec::new(), "nothing is announced at the stop");
        assert_eq!(recovered.ended, vec![cut_off.id()]);
        assert_eq!(recovered.owed, vec![cut_off.id()]);
        let owed = Operation::queue(
            owed_id(),
            OperationKind::Backup,
            Trigger::Owed,
            cut_off.target().clone(),
            at(20),
        );
        assert_eq!(recovered.queued, vec![OperationRecord::of(&owed, None)]);
    }

    /// An owed run whose plan was deleted while the agent was down is
    /// withdrawn, told to no one: nothing was cut off at this start
    /// (decision 183, I8).
    #[tokio::test]
    async fn an_owed_run_of_a_deleted_plan_is_withdrawn_and_told_to_no_one() {
        let store = Arc::new(InMemoryOperationStore::new());
        let owed = Operation::queue(
            owed_id(),
            OperationKind::Backup,
            Trigger::Owed,
            Target {
                plan: Some(PlanId::parse("home").unwrap()),
                repository: None,
            },
            at(0),
        );
        store.save(&owed, None).await.unwrap();
        let bus = Arc::new(Published::default());

        RecoverOperations::new(store.clone())
            .with_events(bus.clone())
            .resume(
                vec![OperationRecord::of(&owed, None)],
                Some(&AgentConfig::default()),
                &std::collections::BTreeMap::new(),
                &Recording::default(),
                at(10),
            )
            .await;

        let status = store.get(owed.id()).await.unwrap().unwrap().record.status;
        assert_eq!(
            status,
            OperationStatus::Failed {
                reason: FailureReason::PlanRemoved
            }
        );
        assert!(
            !bus.news().contains(&daemon_stopped(owed.id(), at(10))),
            "it isn't told as cut off: {:?}",
            bus.news()
        );
    }

    /// The repository a test's configured plan `home` backs up to.
    fn nas_id() -> domain::RepositoryId {
        domain::RepositoryId::parse(&"ab".repeat(32)).unwrap()
    }

    /// A configuration with the plan `home`, scheduled daily and making up
    /// the runs it missed, backing up to the repository [`nas_id`].
    fn home_on_nas() -> AgentConfig {
        use domain::planning::{
            AgentSettings, CronExpression, Hooks, Plan, RepositoryConfig, RepositorySettings,
            Schedule, Source,
        };
        use domain::secrets::{FileRead, SecretRef};
        let nas = domain::RepositoryAlias::parse("nas").unwrap();
        let repository = RepositoryConfig {
            locations: Default::default(),
            id: Some(nas_id()),
            settings: RepositorySettings {
                repository: "/srv/demo-repo".to_owned(),
                repo_hot: None,
                password: SecretRef::File {
                    path: "/srv/demo-password".to_owned(),
                    read: FileRead::FirstLine,
                },
                options: std::collections::BTreeMap::new(),
                options_hot: std::collections::BTreeMap::new(),
                options_cold: std::collections::BTreeMap::new(),
            },
            maintenance: Default::default(),
            group_by: Default::default(),
            hooks: Hooks::default(),
            schedules: Default::default(),
        };
        let mut home = Plan::new(
            PlanId::parse("home").unwrap(),
            nas.clone(),
            vec![Source::parse("/home/demo").unwrap()],
        );
        home.schedule =
            Some(Schedule::new(CronExpression::parse("0 3 * * *").unwrap()).with_catch_up(true));
        AgentConfig::new(
            AgentSettings::default(),
            Hooks::default(),
            std::collections::BTreeMap::from([(nas, repository)]),
            vec![home],
        )
        .unwrap()
    }

    /// A backup of `home` on `repository`, queued by `trigger` and saved
    /// in `store`.
    async fn home_backup(
        store: &InMemoryOperationStore,
        id: OperationId,
        trigger: Trigger,
        repository: Option<domain::RepositoryId>,
    ) -> Operation {
        let operation = Operation::queue(
            id,
            OperationKind::Backup,
            trigger,
            Target {
                plan: Some(PlanId::parse("home").unwrap()),
                repository,
            },
            at(0),
        );
        store.save(&operation, None).await.unwrap();
        operation
    }

    /// An owed run behind a backup of its plan a person queued is
    /// withdrawn as superseded, told to no one: the queued backup runs in
    /// its place (decision 183, I8).
    #[tokio::test]
    async fn an_owed_run_behind_a_queued_backup_of_its_plan_is_superseded() {
        let store = Arc::new(InMemoryOperationStore::new());
        let manual = home_backup(
            &store,
            OperationId::from_uuid(Uuid::from_u128(0x27a0)),
            Trigger::Manual,
            Some(nas_id()),
        )
        .await;
        let owed = home_backup(&store, owed_id(), Trigger::Owed, Some(nas_id())).await;
        let bus = Arc::new(Published::default());

        RecoverOperations::new(store.clone())
            .with_events(bus.clone())
            .resume(
                vec![
                    OperationRecord::of(&manual, None),
                    OperationRecord::of(&owed, None),
                ],
                Some(&home_on_nas()),
                &std::collections::BTreeMap::new(),
                &Recording::default(),
                at(10),
            )
            .await;

        let status = store.get(owed.id()).await.unwrap().unwrap().record.status;
        assert_eq!(
            status,
            OperationStatus::Failed {
                reason: FailureReason::Superseded
            }
        );
        assert!(
            !bus.news().contains(&daemon_stopped(owed.id(), at(10))),
            "it isn't told as cut off: {:?}",
            bus.news()
        );
    }

    /// An owed run whose plan now backs up to another repository is
    /// withdrawn as moved, told to no one (decision 183, I8).
    #[tokio::test]
    async fn an_owed_run_of_a_moved_plan_is_withdrawn_and_told_to_no_one() {
        let store = Arc::new(InMemoryOperationStore::new());
        let other = domain::RepositoryId::parse(&"cd".repeat(32)).unwrap();
        let owed = home_backup(&store, owed_id(), Trigger::Owed, Some(other)).await;
        let bus = Arc::new(Published::default());

        RecoverOperations::new(store.clone())
            .with_events(bus.clone())
            .resume(
                vec![OperationRecord::of(&owed, None)],
                Some(&home_on_nas()),
                &std::collections::BTreeMap::new(),
                &Recording::default(),
                at(10),
            )
            .await;

        let status = store.get(owed.id()).await.unwrap().unwrap().record.status;
        assert_eq!(
            status,
            OperationStatus::Failed {
                reason: FailureReason::PlanMoved
            }
        );
        assert!(
            !bus.news().contains(&daemon_stopped(owed.id(), at(10))),
            "it isn't told as cut off: {:?}",
            bus.news()
        );
    }

    /// Each backup run again marks the scheduler's pulse, as each plan the
    /// scheduler starts does (decision 196).
    #[tokio::test]
    async fn each_backup_run_again_marks_the_pulse() {
        let store = Arc::new(InMemoryOperationStore::new());
        let manual = home_backup(
            &store,
            OperationId::from_uuid(Uuid::from_u128(0x27b0)),
            Trigger::Manual,
            Some(nas_id()),
        )
        .await;
        let pulse = Arc::new(crate::pulse::Pulse::new(Arc::new(
            crate::fakes::FakeClock::new(at(0)),
        )));
        let runs = Recording::default();

        RecoverOperations::new(store.clone())
            .with_pulse(Arc::clone(&pulse))
            .resume(
                vec![OperationRecord::of(&manual, None)],
                Some(&home_on_nas()),
                &std::collections::BTreeMap::new(),
                &runs,
                at(10),
            )
            .await;

        assert_eq!(
            runs.resumed
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .len(),
            1
        );
        assert!(!pulse.stale(), "the backup run again marked it");
    }

    #[tokio::test]
    async fn a_queued_operation_resume_ends_is_announced_once_the_log_has_its_end() {
        let store = Arc::new(InMemoryOperationStore::new());
        let backup = queued(&store, 5, OperationKind::Backup, Some("home")).await;
        let bus = Arc::new(Published::default());

        RecoverOperations::new(store.clone())
            .with_events(bus.clone())
            .resume(
                vec![OperationRecord::of(&backup, None)],
                Some(&AgentConfig::default()),
                &std::collections::BTreeMap::new(),
                &Recording::default(),
                at(10),
            )
            .await;

        assert!(is_failed(&store, &backup).await);
        assert_eq!(bus.news(), vec![daemon_stopped(backup.id(), at(10))]);
    }

    #[tokio::test]
    async fn a_queued_end_is_announced_only_by_the_start_whose_write_the_log_took() {
        let log = Arc::new(InMemoryOperationStore::new());
        let backup = queued(&log, 6, OperationKind::Backup, Some("home")).await;
        let bus = Arc::new(Published::default());
        let runs = Recording::default();
        let resume = |store: Arc<dyn OperationStore>, now| {
            let queued = vec![OperationRecord::of(&backup, None)];
            let recovery = RecoverOperations::new(store).with_events(bus.clone());
            let runs = &runs;
            async move {
                recovery
                    .resume(
                        queued,
                        Some(&AgentConfig::default()),
                        &std::collections::BTreeMap::new(),
                        runs,
                        now,
                    )
                    .await;
            }
        };

        resume(Arc::new(RefusesSaves(log.clone())), at(10)).await;
        assert_eq!(bus.news(), Vec::new(), "the log still shows it queued");
        assert_matches!(
            runs.reports
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .as_slice(),
            [
                ScheduleReport::QueuedEnded { .. },
                ScheduleReport::Store(StoreError::Unavailable { .. })
            ]
        );

        resume(log.clone(), at(20)).await;
        assert!(is_failed(&log, &backup).await);
        assert_eq!(bus.news(), vec![daemon_stopped(backup.id(), at(20))]);
    }
}
