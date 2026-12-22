//! What the daemon's log says of a scheduled run that ends with no run: one
//! no longer scheduled here, and one skipped, at each place that ends it
//! so (decision 184, points 5 and 6); and what a stop finds of a run whose
//! turn came at once, or that was refused before it waited.

use std::collections::BTreeMap;
use std::sync::Arc;

use async_trait::async_trait;
use domain::execution::Trigger;
use domain::execution::skipped::WAIT_LOOK_EVERY;
use domain::planning::{
    AgentSettings, Concurrency, CronExpression, GroupBy, Hooks, RepositorySettings, Schedule,
    ScheduledPrune, parse_keep_delete,
};
use domain::secrets::{SecretRef, SecretValue};
use domain::{AgentId, RepositoryAlias, RepositoryId, SignedDuration, Timestamp, Uuid};
use futures::stream;

use super::*;
use crate::fakes::{
    FakeClock, FakeRetention, FakeSecrets, FakeSources, InMemoryConfigStore, InMemoryEventBus,
    InMemoryOperationStore, InMemoryScheduleStore,
};
use crate::ports::{EventBus, EventSubscription, JobControl};
use crate::running::RunningBackups;
use domain::execution::OperationStatus;
use futures::stream::BoxStream;

/// An engine that reads `nas`'s ID and lists no snapshots: all a run asks
/// of it before it runs, which these tests never come to.
struct Opening;

struct Nothing;

#[async_trait]
impl JobControl for Nothing {
    async fn stop(&mut self) {}
}

#[async_trait]
impl Engine for Opening {
    async fn run(&self, _op: OperationId, job: Job) -> Result<RunningJob, EngineError> {
        let result = match job {
            Job::Identify(_) => EngineResult::Repository { id: nas_id() },
            Job::Ls(_) => EngineResult::Snapshots(Vec::new()),
            _ => {
                return Err(EngineError::Unavailable {
                    detail: "these tests run no job".to_owned(),
                });
            }
        };
        let started = EngineEvent::Started {
            index_read_at: due_at(),
            repository: None,
        };
        Ok(RunningJob {
            events: stream::iter([started, EngineEvent::Succeeded(result)]).boxed(),
            control: Box::new(Nothing),
        })
    }
}

/// [`Opening`], but each listing finds a lock restic refreshed just now:
/// restic writes to `nas`.
struct ResticWriting;

#[async_trait]
impl Engine for ResticWriting {
    async fn run(&self, op: OperationId, job: Job) -> Result<RunningJob, EngineError> {
        let listing = matches!(job, Job::Ls(_));
        let mut running = Opening.run(op, job).await?;
        if listing {
            running.events = stream::once(async {
                EngineEvent::Locks(domain::repository_activity::LockCheck::Fresh)
            })
            .chain(running.events)
            .boxed();
        }
        Ok(running)
    }
}

/// A bus whose publish never ends: what a run announces holds it there,
/// as a stop may find it. Its subscriptions are a bus's of its own.
#[derive(Default)]
struct Stuck(crate::event_bus::BroadcastEventBus);

#[async_trait]
impl EventBus for Stuck {
    async fn publish(&self, event: api::UiEvent) {
        if !matches!(event, UiEvent::Changed { .. }) {
            futures::future::pending::<()>().await;
        }
    }

    async fn subscribe_from(&self, after: Option<api::EventCursor>) -> EventSubscription {
        self.0.subscribe_from(after).await
    }

    async fn subscribe(&self) -> BoxStream<'static, api::UiEvent> {
        self.0.subscribe().await
    }
}

fn nas() -> RepositoryAlias {
    RepositoryAlias::parse("nas").expect("an alias")
}

fn nas_id() -> RepositoryId {
    RepositoryId::parse(&"07".repeat(32)).expect("a repository ID")
}

fn due_at() -> Timestamp {
    Timestamp::from_second(1_800_000_000).expect("a time")
}

/// The scheduled run's operation.
fn scheduled_operation() -> OperationId {
    OperationId::from_uuid(Uuid::from_u128(0xaa))
}

/// The configuration with `nas` maintained here, pruned on a schedule
/// when `pruned`.
fn config(pruned: bool) -> AgentConfig {
    let prune = pruned.then(|| ScheduledPrune {
        schedule: Schedule::new(CronExpression::parse("0 3 * * 0").expect("a cron expression")),
        keep_delete: parse_keep_delete("7d").expect("a keep-delete"),
    });
    let entry = RepositoryConfig {
        locations: Default::default(),
        id: Some(nas_id()),
        settings: RepositorySettings {
            repository: "/srv/nas/repo".to_owned(),
            repo_hot: None,
            password: SecretRef::Inline(SecretValue::new("demo-password")),
            options: BTreeMap::new(),
            options_hot: BTreeMap::new(),
            options_cold: BTreeMap::new(),
        },
        maintenance: Maintenance::Local,
        group_by: GroupBy::default(),
        hooks: Hooks::default(),
        schedules: MaintenanceSchedules { check: None, prune },
    };
    AgentConfig::new(
        AgentSettings::default(),
        Hooks::default(),
        BTreeMap::from([(nas(), entry)]),
        Vec::new(),
    )
    .expect("the configuration is valid")
}

/// `nas`'s scheduled prune, its next one due `until` after it came due.
fn due(until: SignedDuration) -> DueMaintenance {
    DueMaintenance {
        repository: nas(),
        kind: ScheduledMaintenance::Prune,
        trigger: Trigger::Schedule,
        due: due_at(),
        until: due_at().checked_add(until).ok(),
    }
}

/// This machine, `nas` pruned here on its schedule.
struct Machine {
    clock: Arc<FakeClock>,
    config: Arc<InMemoryConfigStore>,
    skips: Arc<InMemoryScheduleStore>,
    queue: Arc<MaintenanceQueue>,
    running: Arc<RunningBackups>,
    waits: Arc<ScheduledWaits>,
}

impl Machine {
    async fn new(clock: FakeClock) -> Self {
        let machine = Self {
            clock: Arc::new(clock),
            config: Arc::new(InMemoryConfigStore::new()),
            skips: Arc::new(InMemoryScheduleStore::with_operations(Arc::new(
                InMemoryOperationStore::new(),
            ))),
            queue: Arc::new(MaintenanceQueue::new()),
            running: Arc::new(RunningBackups::new()),
            waits: Arc::default(),
        };
        machine.configure(true).await;
        machine
    }

    /// Saves the configuration, `nas` pruned on a schedule when `pruned`.
    async fn configure(&self, pruned: bool) {
        self.config
            .save(&config(pruned))
            .await
            .expect("the configuration saves");
    }

    fn use_case(&self) -> RunMaintenance {
        self.use_case_on(Arc::new(Opening))
    }

    fn use_case_on(&self, engine: Arc<dyn Engine>) -> RunMaintenance {
        RunMaintenance::new(
            engine,
            self.clock.clone(),
            self.skips.operations(),
            ResolveRepository::new(Arc::new(FakeSecrets::default())),
            Arc::new(FakeRetention),
            self.config.clone(),
            Arc::default(),
            AgentId::from_uuid(Uuid::from_u128(1)),
            "demo-host".to_owned(),
            Arc::new(FakeSources),
        )
        .with_queue(Arc::clone(&self.queue))
        .with_running(Arc::clone(&self.running))
        .with_waits(Arc::clone(&self.waits))
    }

    /// A maintenance run of `alias` going, which holds its place.
    fn run_going(&self, alias: &str, n: u128) -> Place {
        let mut place = self
            .queue
            .unless_going_as(
                &RepositoryAlias::parse(alias).expect("an alias"),
                OperationId::from_uuid(Uuid::from_u128(n)),
                Concurrency::default(),
            )
            .expect("the repository has no run going yet");
        assert!(
            place.turn().now_or_never().is_some(),
            "the run takes the one turn at once"
        );
        place
    }

    /// Queues `due` as the scheduled run, waiting for its turn as another
    /// repository's run takes the one turn there is: that run's place, and
    /// the scheduled run's.
    async fn queued_waiting(
        &self,
        use_case: &RunMaintenance,
        due: &DueMaintenance,
    ) -> (Place, Queued) {
        let other = self.run_going("laptop", 0xee);
        use_case.keep_scheduled(scheduled_operation(), due);
        let started = at_once(use_case.queue_scheduled(
            scheduled_operation(),
            due,
            self.skips.as_ref(),
            || Some(()),
        ))
        .await;
        match started {
            Ok(ScheduledStart::Queued { queued, .. }) if matches!(*queued, Queued::Waiting(_)) => {
                (other, *queued)
            }
            _ => panic!("the run waits for its turn"),
        }
    }

    async fn cut_off(&self) -> Vec<(SkippedRun, Option<StoreError>)> {
        self.waits
            .cut_off(self.clock.now(), self.skips.as_ref(), self.config.as_ref())
            .await
    }
}

/// What `started` answers, which it does at once as nothing holds the run,
/// or a failed test rather than a wait on a clock that never moves.
async fn at_once<T>(started: impl Future<Output = T>) -> T {
    tokio::time::timeout(std::time::Duration::from_secs(5), started)
        .await
        .expect("nothing holds the run, so it doesn't wait")
}

/// What `started` answers on an auto-advancing clock, which moves on to
/// each sleep's end at once, or a failed test rather than a wait that never
/// ends: the clock gives way to the runtime now and then, so the bound can
/// fire.
async fn on_its_clock<T>(started: impl Future<Output = T>) -> T {
    tokio::time::timeout(std::time::Duration::from_secs(5), started)
        .await
        .expect("the clock moves on to the run's next look at once")
}

/// What `app::maintenance` logged since the log was last read.
fn logged() -> Vec<String> {
    crate::test_log::logged_by("app::maintenance")
        .into_iter()
        .map(|(_, line)| line)
        .collect()
}

const UNSCHEDULED: &str =
    "the scheduled prune of repository nas is no longer scheduled here; its wait ends";

fn skipped(reason: &str) -> String {
    format!("the scheduled prune of repository nas was skipped: {reason}; its next one is due")
}

/// A run whose turn came at once is no longer the stop's to record, even
/// cut off before it ran: had it been kept, a stop that couldn't move it to
/// the skipped runs would report a skip of a run that took its turn.
#[tokio::test]
async fn a_stop_records_nothing_of_a_run_whose_turn_came_at_once() {
    let machine = Machine::new(FakeClock::new(due_at())).await;
    let use_case = machine.use_case();
    let due = due(SignedDuration::from_hours(24 * 7));
    use_case.keep_scheduled(scheduled_operation(), &due);
    let started = at_once(use_case.queue_scheduled(
        scheduled_operation(),
        &due,
        machine.skips.as_ref(),
        || Some(()),
    ))
    .await;
    let Ok(ScheduledStart::Queued { queued, .. }) = started else {
        panic!("the run has its place");
    };
    assert!(matches!(*queued, Queued::Turn(_)), "its turn came at once");
    drop(queued);
    machine.skips.refuse_skips();

    let cut_off = machine.cut_off().await;
    assert!(cut_off.is_empty(), "{cut_off:?}");
}

/// Decision 255, point 10: a prune whose turn comes at once looks for
/// restic again as it takes its slot, and that look is kept too.
#[tokio::test]
async fn the_look_at_a_turn_that_came_at_once_is_kept() {
    let machine = Machine::new(FakeClock::new(due_at())).await;
    let use_case = machine.use_case();
    let due = due(SignedDuration::from_hours(24));
    use_case.keep_scheduled(scheduled_operation(), &due);
    let started = at_once(use_case.queue_scheduled(
        scheduled_operation(),
        &due,
        machine.skips.as_ref(),
        || Some(()),
    ))
    .await;
    let Ok(ScheduledStart::Queued { queued, .. }) = started else {
        panic!("the run has its place");
    };
    assert!(matches!(*queued, Queued::Turn(_)), "its turn came at once");
    machine.clock.advance(SignedDuration::from_mins(1));
    let _ = at_once(use_case.run_scheduled(
        scheduled_operation(),
        *queued,
        &due,
        machine.skips.as_ref(),
        std::future::pending(),
    ))
    .await;
    let began: Vec<_> = machine
        .skips
        .restic_judgments(crate::ports::RepositoryKey::Alias(&nas()))
        .await
        .expect("the judgments are read")
        .into_iter()
        .map(|judgment| judgment.began)
        .collect();
    assert_eq!(began, [machine.clock.now()]);
}

/// A prune refused for restic at its assessment is no longer the stop's
/// to record once its failed row is saved, even cut off as it is
/// announced: had it been kept, the stop would skip, as cut off by the
/// restart, a run already failed in the history (#2398).
#[tokio::test]
async fn a_stop_records_nothing_of_a_prune_refused_for_restic_as_it_is_announced() {
    let machine = Machine::new(FakeClock::new(due_at())).await;
    let use_case = machine
        .use_case_on(Arc::new(ResticWriting))
        .with_events(Arc::new(Stuck::default()));
    let due = due(SignedDuration::from_hours(24));
    use_case.keep_scheduled(scheduled_operation(), &due);
    {
        let mut started = pin!(use_case.queue_scheduled(
            scheduled_operation(),
            &due,
            machine.skips.as_ref(),
            || Some(()),
        ));
        assert!(futures::poll!(&mut started).is_pending(), "it is announced");
    }
    let stored = machine
        .skips
        .operations()
        .get(scheduled_operation())
        .await
        .expect("the log answers")
        .expect("the refusal is stored");
    assert!(matches!(
        stored.record.status,
        OperationStatus::Failed { .. }
    ));

    let cut_off = machine.cut_off().await;
    assert!(cut_off.is_empty(), "{cut_off:?}");
}

/// A run the daemon kept as it came due, then refused as the daemon waits
/// to restart, stored nothing and never waited: no stop records it.
#[tokio::test]
async fn a_stop_records_nothing_of_a_run_refused_as_the_daemon_waits_to_restart() {
    let machine = Machine::new(FakeClock::new(due_at())).await;
    let use_case = machine.use_case();
    let due = due(SignedDuration::from_hours(24));
    use_case.keep_scheduled(scheduled_operation(), &due);
    let started = at_once(use_case.queue_scheduled(
        scheduled_operation(),
        &due,
        machine.skips.as_ref(),
        || None::<()>,
    ))
    .await;
    assert!(matches!(started, Err(MaintenanceError::RestartPending)));

    let cut_off = machine.cut_off().await;
    assert!(cut_off.is_empty(), "{cut_off:?}");
}

#[tokio::test]
async fn a_stop_logs_a_waiting_run_no_longer_scheduled_here() {
    let machine = Machine::new(FakeClock::new(due_at())).await;
    machine
        .waits
        .wait(scheduled_operation(), &due(SignedDuration::from_hours(24)));
    machine.configure(false).await;
    crate::test_log::capture_the_log();

    let cut_off = machine.cut_off().await;
    assert!(cut_off.is_empty(), "{cut_off:?}");
    assert_eq!(logged(), vec![UNSCHEDULED.to_owned()]);
}

#[tokio::test]
async fn a_run_whose_schedule_is_gone_at_a_look_is_logged() {
    let machine = Machine::new(FakeClock::new(due_at())).await;
    let use_case = machine.use_case();
    let _going = machine.run_going("nas", 0xcc);
    let due = due(SignedDuration::from_hours(24));
    crate::test_log::capture_the_log();
    let mut started = pin!(use_case.queue_scheduled(
        scheduled_operation(),
        &due,
        machine.skips.as_ref(),
        || Some(())
    ));
    assert!(
        started.as_mut().now_or_never().is_none(),
        "the run waits for the other run of its repository"
    );
    machine.configure(false).await;
    machine.clock.advance(WAIT_LOOK_EVERY);

    // Taken at the look the clock wakes, so a run that waits on fails the
    // test rather than hanging it.
    assert!(matches!(
        started.now_or_never(),
        Some(Ok(ScheduledStart::Unscheduled))
    ));
    assert_eq!(
        logged(),
        vec![
            "the scheduled prune of repository nas waits: run-going".to_owned(),
            UNSCHEDULED.to_owned()
        ]
    );
}

/// A run whose hold changes as it waits says what holds it now, once, so
/// the log doesn't name backups through a whole check that holds it.
#[tokio::test]
async fn a_run_whose_hold_changes_logs_its_wait_again() {
    let machine = Machine::new(FakeClock::new(due_at())).await;
    let use_case = machine.use_case();
    let backup = machine.running.begin(
        OperationId::from_uuid(Uuid::from_u128(0xbb)),
        Some(nas_id()),
    );
    let due = due(SignedDuration::from_hours(24));
    use_case.keep_scheduled(scheduled_operation(), &due);
    crate::test_log::capture_the_log();
    let mut started = pin!(use_case.queue_scheduled(
        scheduled_operation(),
        &due,
        machine.skips.as_ref(),
        || Some(())
    ));
    assert!(
        started.as_mut().now_or_never().is_none(),
        "the backup holds the run"
    );
    let check = DueMaintenance {
        kind: ScheduledMaintenance::Check,
        ..due.clone()
    };
    use_case.keep_scheduled(OperationId::from_uuid(Uuid::from_u128(0xcd)), &check);
    drop(backup);

    for _ in 0..2 {
        machine.clock.advance(WAIT_LOOK_EVERY);
        assert!(
            started.as_mut().now_or_never().is_none(),
            "the check holds the run"
        );
    }
    assert_eq!(
        logged(),
        vec![
            "the scheduled prune of repository nas waits: held-by-backups".to_owned(),
            "the scheduled prune of repository nas waits: run-going".to_owned()
        ]
    );
}

#[tokio::test]
async fn a_run_whose_schedule_is_gone_at_its_turn_is_logged() {
    let machine = Machine::new(FakeClock::new(due_at())).await;
    let use_case = machine.use_case();
    let due = due(SignedDuration::from_hours(24));
    let (other, queued) = machine.queued_waiting(&use_case, &due).await;
    machine.configure(false).await;
    drop(other);
    crate::test_log::capture_the_log();

    let ended = at_once(use_case.run_scheduled(
        scheduled_operation(),
        queued,
        &due,
        machine.skips.as_ref(),
        std::future::pending(),
    ))
    .await;
    assert!(matches!(ended, ScheduledEnd::Unscheduled));
    assert_eq!(logged(), vec![UNSCHEDULED.to_owned()]);
}

#[tokio::test]
async fn queueing_a_waiting_run_names_operation_queued() {
    use futures::FutureExt;

    let machine = Machine::new(FakeClock::new(due_at())).await;
    let events = Arc::new(InMemoryEventBus::new());
    let mut told = events.subscribe().await;
    let use_case = machine.use_case().with_events(events);
    let due = due(SignedDuration::from_hours(24));
    let _going = machine.run_going("laptop", 0xee);
    use_case.keep_scheduled(scheduled_operation(), &due);
    let started = at_once(use_case.queue_scheduled(
        scheduled_operation(),
        &due,
        machine.skips.as_ref(),
        || Some(()),
    ))
    .await;
    assert!(matches!(
        started,
        Ok(ScheduledStart::Queued { queued, .. }) if matches!(*queued, Queued::Waiting(_))
    ));
    assert_eq!(
        told.next().now_or_never().flatten(),
        Some(UiEvent::OperationQueued {
            operation: scheduled_operation().as_uuid().hyphenated().to_string(),
            kind: "prune".to_owned(),
            plan: None,
            repository: Some("nas".to_owned()),
            queued_at: due_at().to_string(),
        })
    );
}

#[tokio::test]
async fn a_run_its_next_occurrence_finds_held_is_logged_skipped() {
    use futures::{FutureExt, StreamExt};

    let machine = Machine::new(FakeClock::auto_advancing(due_at())).await;
    let events = Arc::new(InMemoryEventBus::new());
    let mut told = events.subscribe().await;
    let use_case = machine.use_case().with_events(events);
    let _going = machine.run_going("nas", 0xcc);
    crate::test_log::capture_the_log();

    let started = on_its_clock(use_case.queue_scheduled(
        scheduled_operation(),
        &due(SignedDuration::from_mins(1)),
        machine.skips.as_ref(),
        || Some(()),
    ))
    .await;
    assert!(matches!(started, Ok(ScheduledStart::Skipped { .. })));
    assert_eq!(
        logged(),
        vec![
            "the scheduled prune of repository nas waits: run-going".to_owned(),
            skipped("run-going")
        ]
    );
    assert_eq!(
        told.next().now_or_never().flatten(),
        Some(UiEvent::Changed {
            topics: vec![Topic::MaintainedRepositories],
        })
    );
}

#[tokio::test]
async fn a_run_backups_hold_at_its_turn_is_logged_skipped() {
    let machine = Machine::new(FakeClock::new(due_at())).await;
    let use_case = machine.use_case();
    let due = due(SignedDuration::from_hours(24));
    let (other, queued) = machine.queued_waiting(&use_case, &due).await;
    let _backup = machine.running.begin(
        OperationId::from_uuid(Uuid::from_u128(0xbb)),
        Some(nas_id()),
    );
    drop(other);
    crate::test_log::capture_the_log();

    let ended = at_once(use_case.run_scheduled(
        scheduled_operation(),
        queued,
        &due,
        machine.skips.as_ref(),
        std::future::pending(),
    ))
    .await;
    assert!(matches!(
        ended,
        ScheduledEnd::Skipped {
            unrecorded: None,
            ..
        }
    ));
    assert_eq!(logged(), vec![skipped("held-by-backups")]);
}

#[tokio::test]
async fn a_stop_logs_a_queued_run_it_skips() {
    let machine = Machine::new(FakeClock::new(due_at())).await;
    let use_case = machine.use_case();
    let due = due(SignedDuration::from_hours(24));
    let (_other, _queued) = machine.queued_waiting(&use_case, &due).await;
    crate::test_log::capture_the_log();

    let cut_off = machine.cut_off().await;
    assert_eq!(cut_off.len(), 1, "{cut_off:?}");
    assert_eq!(logged(), vec![skipped("restart")]);
}

#[tokio::test]
async fn a_stop_logs_a_run_it_skips_before_it_was_queued() {
    let machine = Machine::new(FakeClock::new(due_at())).await;
    machine
        .waits
        .wait(scheduled_operation(), &due(SignedDuration::from_hours(24)));
    crate::test_log::capture_the_log();

    let cut_off = machine.cut_off().await;
    assert_eq!(cut_off.len(), 1, "{cut_off:?}");
    assert_eq!(logged(), vec![skipped("restart")]);
}
