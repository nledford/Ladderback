//! The maintenance schedules' answers to a schedule store that fails and to
//! a schedule with no run left: each is reported, and the loop goes on with
//! what it holds.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};

use async_trait::async_trait;
use domain::execution::skipped::SkippedRun;
use domain::execution::{Operation, Trigger};
use domain::planning::{
    AgentConfig, AgentSettings, CronExpression, DataRead, Hooks, Maintenance, MaintenanceSchedules,
    RepositoryConfig, RepositorySettings, Schedule, ScheduledCheck, ScheduledMaintenance,
};
use domain::secrets::{FileRead, SecretRef};
use domain::{OperationId, PlanId, RepositoryAlias, TimeZone, Timestamp};

use super::super::{PlanRuns, ScheduleReport, Scheduler};
use crate::fakes::{
    FakeClock, FakeNetwork, FakePower, InMemoryConfigStore, InMemoryEventBus,
    InMemoryScheduleStore, SeededRandom,
};
use crate::ports::{
    Clock as _, PendingRetry, PlannedMaintenance, PlannedRun, ReleaseCheck, ScheduleStore,
    StoreError,
};
use crate::queue::{MaintenanceQueue, Place, RunQueue};
use crate::secrets::UnlockWait;

/// What the scheduler said.
#[derive(Default)]
struct Said(Mutex<Vec<ScheduleReport>>);

impl Said {
    fn reports(&self) -> Vec<ScheduleReport> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

#[async_trait]
impl PlanRuns for Said {
    async fn start(&self, _: &PlanId, _: Trigger, _: Place, _: Option<UnlockWait>) {}

    async fn resume(&self, _: Operation, _: Option<UnlockWait>) {}

    async fn start_scheduled_maintenance(&self, _: crate::maintenance::DueMaintenance) {}

    fn report(&self, report: ScheduleReport) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(report);
    }
}

/// A schedule store whose database is locked: every read and write fails.
struct LockedSchedules;

fn locked() -> StoreError {
    StoreError::Unavailable {
        detail: "the database is locked".to_owned(),
    }
}

#[async_trait]
impl ScheduleStore for LockedSchedules {
    async fn planned_runs(&self) -> Result<Vec<PlannedRun>, StoreError> {
        Err(locked())
    }

    async fn plan_run(&self, _: &PlannedRun) -> Result<(), StoreError> {
        Err(locked())
    }

    async fn replan_run(&self, _: &PlannedRun) -> Result<(), StoreError> {
        Err(locked())
    }

    async fn skip_queued(
        &self,
        _: OperationId,
        _: Option<&SkippedRun>,
    ) -> Result<bool, StoreError> {
        Err(locked())
    }

    async fn unplan(&self, _: &PlanId) -> Result<(), StoreError> {
        Err(locked())
    }

    async fn pending_retries(&self) -> Result<Vec<PendingRetry>, StoreError> {
        Err(locked())
    }

    async fn keep_retry(&self, _: &PendingRetry) -> Result<(), StoreError> {
        Err(locked())
    }

    async fn drop_retry(&self, _: &PlanId) -> Result<(), StoreError> {
        Err(locked())
    }

    async fn release_check(&self) -> Result<Option<ReleaseCheck>, StoreError> {
        Err(locked())
    }

    async fn keep_release_check(&self, _: &ReleaseCheck) -> Result<(), StoreError> {
        Err(locked())
    }

    async fn planned_maintenance(&self) -> Result<Vec<PlannedMaintenance>, StoreError> {
        Err(locked())
    }

    async fn plan_maintenance(&self, _: &PlannedMaintenance) -> Result<(), StoreError> {
        Err(locked())
    }

    async fn unplan_maintenance(
        &self,
        _: &RepositoryAlias,
        _: ScheduledMaintenance,
    ) -> Result<(), StoreError> {
        Err(locked())
    }

    async fn record_skipped(
        &self,
        _: &domain::execution::skipped::SkippedRun,
    ) -> Result<(), StoreError> {
        Err(locked())
    }

    async fn skipped_runs(
        &self,
        _: &domain::execution::skipped::ScheduledRun,
    ) -> Result<Vec<domain::execution::skipped::SkippedRun>, StoreError> {
        Err(locked())
    }

    async fn overdue_told(&self) -> Result<Vec<crate::ports::OverdueTold>, StoreError> {
        Err(locked())
    }

    async fn keep_overdue_told(&self, _: &crate::ports::OverdueTold) -> Result<(), StoreError> {
        Err(locked())
    }

    async fn forget_overdue_told(&self, _: &PlanId) -> Result<(), StoreError> {
        Err(locked())
    }

    async fn record_restic_judgment(
        &self,
        _: &domain::RepositoryId,
        _: &RepositoryAlias,
        _: &domain::repository_activity::ResticJudgment,
    ) -> Result<(), StoreError> {
        Err(locked())
    }

    async fn restic_judgments(
        &self,
        _: crate::ports::RepositoryKey<'_>,
    ) -> Result<Vec<domain::repository_activity::ResticJudgment>, StoreError> {
        Err(locked())
    }
}

fn at(text: &str) -> Timestamp {
    text.parse().unwrap()
}

fn nas() -> RepositoryAlias {
    RepositoryAlias::parse("nas").unwrap()
}

fn scheduler(schedules: Arc<dyn ScheduleStore>, said: Arc<Said>) -> Scheduler {
    let clock = Arc::new(FakeClock::new(at("2026-06-10T00:00:00Z")));
    Scheduler {
        clock: clock.clone(),
        random: Arc::new(SeededRandom::new(7)),
        schedules,
        config: Arc::new(InMemoryConfigStore::new()),
        power: Arc::new(FakePower::new()),
        network: Arc::new(FakeNetwork::new()),
        link: Arc::new(crate::fakes::FakeNetworkLink::new()),
        runs: said,
        queue: Arc::new(RunQueue::new()),
        maintenance: Arc::new(MaintenanceQueue::new()),
        zone: TimeZone::UTC,
        ends: crate::retry::run_ends().1,
        events: Arc::new(crate::fakes::InMemoryEventBus::new()),
        changes: super::super::config_changes().1,
        pulse: Arc::new(crate::pulse::Pulse::new(clock)),
        overdue: None,
        operations: Arc::new(crate::fakes::InMemoryOperationStore::new()),
    }
}

/// A configuration whose repository `nas` is maintained here and checked
/// on `cron`, or not checked on a schedule for `None`.
fn checked_on(cron: Option<&str>) -> AgentConfig {
    let repository = RepositoryConfig {
        locations: Default::default(),
        id: None,
        settings: RepositorySettings {
            repository: "/srv/demo-repo".to_owned(),
            repo_hot: None,
            password: SecretRef::File {
                path: "/srv/demo-password".to_owned(),
                read: FileRead::FirstLine,
            },
            options: BTreeMap::new(),
            options_hot: BTreeMap::new(),
            options_cold: BTreeMap::new(),
        },
        maintenance: Maintenance::Local,
        group_by: Default::default(),
        hooks: Hooks::default(),
        schedules: MaintenanceSchedules {
            check: cron.map(|cron| ScheduledCheck {
                schedule: Schedule::new(CronExpression::parse(cron).unwrap()),
                read: DataRead::Structure,
            }),
            prune: None,
        },
    };
    AgentConfig::new(
        AgentSettings::default(),
        Hooks::default(),
        BTreeMap::from([(nas(), repository)]),
        Vec::new(),
    )
    .unwrap()
}

/// A pass whose maintenance runs each take minutes to start marks the
/// pulse after each, so it never goes stale while the pass keeps starting
/// them (decision 196).
#[tokio::test]
async fn a_pass_of_several_slow_maintenance_runs_keeps_its_pulse_fresh() {
    let clock = Arc::new(FakeClock::new(at("2026-06-10T00:00:00Z")));
    let marking = Arc::new(super::super::tests::Marking::new(clock.clone()));
    let mut scheduler = scheduler(
        Arc::new(InMemoryScheduleStore::new()),
        Arc::new(Said::default()),
    );
    scheduler.clock = clock.clone();
    scheduler.pulse = Arc::clone(&marking.pulse);
    scheduler.runs = marking.clone();
    let checked = checked_on(Some("0 4 * * 0"));
    let repository = checked.repositories()[&nas()].clone();
    let config = AgentConfig::new(
        AgentSettings::default(),
        Hooks::default(),
        ["nas", "usb", "cloud"]
            .into_iter()
            .map(|alias| {
                let mut repository = repository.clone();
                repository.settings.repository = format!("/srv/{alias}");
                (RepositoryAlias::parse(alias).unwrap(), repository)
            })
            .collect(),
        Vec::new(),
    )
    .unwrap();
    let mut plans = super::MaintenancePlans::default();
    scheduler
        .refresh_maintenance(&config, &mut plans, at("2026-06-10T00:00:00Z"))
        .await;
    // A week on, Sunday 04:00 has come for all three checks.
    clock.advance(domain::SignedDuration::from_hours(7 * 24));
    marking.pulse.passed();
    scheduler.start_due_maintenance(&mut plans).await;
    assert_eq!(marking.stale(), vec![false, false, false]);
    assert!(
        !marking.pulse.stale(),
        "12 minutes on, the last run marked it"
    );
}

#[tokio::test]
async fn kept_checks_the_store_cannot_read_are_reported_and_none_is_resumed() {
    let said = Arc::new(Said::default());
    let scheduler = scheduler(Arc::new(LockedSchedules), Arc::clone(&said));

    let plans = scheduler.maintenance_plans().await;

    assert_eq!(plans.kept, Some(BTreeMap::new()));
    assert_eq!(said.reports(), vec![ScheduleReport::Store(locked())]);
}

#[tokio::test]
async fn a_check_the_store_cannot_keep_or_forget_is_reported_and_the_loop_goes_on() {
    let said = Arc::new(Said::default());
    let scheduler = scheduler(Arc::new(LockedSchedules), Arc::clone(&said));
    let mut plans = super::MaintenancePlans::default();

    scheduler
        .refresh_maintenance(
            &checked_on(Some("0 4 * * 0")),
            &mut plans,
            at("2026-06-10T00:00:00Z"),
        )
        .await;
    // Held, though not kept: it still runs on time while the agent serves.
    assert_eq!(
        plans.next_at().collect::<Vec<_>>(),
        vec![at("2026-06-14T04:00:00Z")]
    );
    assert_eq!(said.reports(), vec![ScheduleReport::Store(locked())]);

    scheduler
        .refresh_maintenance(&checked_on(None), &mut plans, at("2026-06-11T00:00:00Z"))
        .await;
    assert_eq!(plans.next_at().count(), 0);
    assert_eq!(
        said.reports(),
        vec![
            ScheduleReport::Store(locked()),
            ScheduleReport::Store(locked())
        ]
    );
}

#[tokio::test]
async fn a_check_with_no_run_left_is_reported_and_forgotten() {
    let said = Arc::new(Said::default());
    let schedules = Arc::new(InMemoryScheduleStore::new());
    let scheduler = scheduler(schedules.clone(), Arc::clone(&said));
    let mut plans = super::MaintenancePlans::default();
    scheduler
        .refresh_maintenance(
            &checked_on(Some("0 4 * * 0")),
            &mut plans,
            at("2026-06-10T00:00:00Z"),
        )
        .await;
    assert_eq!(schedules.planned_maintenance().await.unwrap().len(), 1);

    // Its schedule changes at the last instant there is: no moment follows.
    scheduler
        .refresh_maintenance(&checked_on(Some("0 5 * * *")), &mut plans, Timestamp::MAX)
        .await;

    assert_eq!(
        said.reports(),
        vec![ScheduleReport::MaintenanceNoNextRun {
            repository: nas(),
            kind: ScheduledMaintenance::Check,
        }]
    );
    assert_eq!(plans.next_at().count(), 0);
    assert_eq!(schedules.planned_maintenance().await.unwrap(), Vec::new());
}

/// [`checked_on`], the repository maintained by the hub.
fn checked_by_the_hub(cron: &str) -> AgentConfig {
    let config = checked_on(Some(cron));
    let mut repositories = config.repositories().clone();
    if let Some(entry) = repositories.get_mut(&nas()) {
        entry.maintenance = Maintenance::Hub;
    }
    config
        .replacing(
            config.agent().clone(),
            config.hooks().clone(),
            repositories,
            config.plans().to_vec(),
        )
        .unwrap()
}

/// A check whose schedule is gone, or whose repository is maintained
/// elsewhere now, leaves no skip behind: were it scheduled here again, the
/// skips from before wouldn't make it need attention (decision 184, point
/// 7).
#[tokio::test]
async fn a_check_no_longer_scheduled_here_forgets_its_skips() {
    use domain::execution::skipped::{ScheduledRun, SkipReason, SkippedRun};
    let check = ScheduledRun::Maintenance {
        repository: nas(),
        kind: ScheduledMaintenance::Check,
    };
    for gone in [checked_on(None), checked_by_the_hub("0 4 * * 0")] {
        let schedules = Arc::new(InMemoryScheduleStore::new());
        let scheduler = scheduler(schedules.clone(), Arc::new(Said::default()));
        let mut plans = super::MaintenancePlans::default();
        scheduler
            .refresh_maintenance(
                &checked_on(Some("0 4 * * 0")),
                &mut plans,
                at("2026-06-10T00:00:00Z"),
            )
            .await;
        for day in ["2026-06-01T04:00:00Z", "2026-06-08T04:00:00Z"] {
            schedules
                .record_skipped(&SkippedRun {
                    run: check.clone(),
                    due: at(day),
                    skipped_at: at(day),
                    reason: SkipReason::OnBattery,
                })
                .await
                .unwrap();
        }

        scheduler
            .refresh_maintenance(&gone, &mut plans, at("2026-06-11T00:00:00Z"))
            .await;

        assert_eq!(schedules.skipped_runs(&check).await.unwrap(), Vec::new());
    }
}

/// A run on-ac-power keeps from starting whose skip the store can't keep is
/// reported, and the loop plans the following run all the same.
#[tokio::test]
async fn a_skip_the_store_cannot_keep_is_reported() {
    let said = Arc::new(Said::default());
    let clock = Arc::new(FakeClock::new(at("2026-06-10T00:00:00Z")));
    let power = Arc::new(FakePower::new());
    power.set(Ok(domain::execution::conditions::PowerSource::Battery));
    let mut scheduler = scheduler(Arc::new(LockedSchedules), Arc::clone(&said));
    scheduler.clock = Arc::clone(&clock) as _;
    scheduler.power = Arc::clone(&power) as _;
    let config = checked_on_ac_power("0 4 * * 0");
    let mut plans = super::MaintenancePlans::default();
    scheduler
        .refresh_maintenance(&config, &mut plans, at("2026-06-10T00:00:00Z"))
        .await;
    clock.advance(domain::SignedDuration::from_hours(4 * 24 + 4));
    let before = said.reports().len();

    scheduler.start_due_maintenance(&mut plans).await;

    assert_eq!(
        said.reports()[before..],
        [
            ScheduleReport::Store(locked()),
            ScheduleReport::MaintenanceSkipped {
                repository: nas(),
                kind: ScheduledMaintenance::Check,
                unmet: domain::execution::conditions::UnmetCondition::OnBattery,
            },
            ScheduleReport::Store(locked()),
        ]
    );
}

#[tokio::test]
async fn an_on_battery_skip_names_maintained_repositories() {
    use api::{Topic, UiEvent};
    use futures::{FutureExt, StreamExt};

    use crate::ports::EventBus as _;

    let said = Arc::new(Said::default());
    let clock = Arc::new(FakeClock::new(at("2026-06-10T00:00:00Z")));
    let power = Arc::new(FakePower::new());
    power.set(Ok(domain::execution::conditions::PowerSource::Battery));
    let events = Arc::new(InMemoryEventBus::new());
    let mut told = events.subscribe().await;
    let mut scheduler = scheduler(Arc::new(InMemoryScheduleStore::new()), said);
    scheduler.clock = Arc::clone(&clock) as _;
    scheduler.power = Arc::clone(&power) as _;
    scheduler.events = events;
    let config = checked_on_ac_power("0 4 * * 0");
    let mut plans = super::MaintenancePlans::default();
    scheduler
        .refresh_maintenance(&config, &mut plans, at("2026-06-10T00:00:00Z"))
        .await;
    clock.advance(domain::SignedDuration::from_hours(4 * 24 + 4));

    scheduler.start_due_maintenance(&mut plans).await;

    assert_eq!(
        told.next().now_or_never().flatten(),
        Some(UiEvent::Changed {
            topics: vec![Topic::MaintainedRepositories],
        })
    );
}

/// [`checked_on`], its schedule asking for AC power.
fn checked_on_ac_power(cron: &str) -> AgentConfig {
    let config = checked_on(Some(cron));
    let mut repositories = config.repositories().clone();
    let entry = repositories.get_mut(&nas()).unwrap();
    let check = entry.schedules.check.as_mut().unwrap();
    check.schedule = check.schedule.clone().with_on_ac_power(true);
    config
        .replacing(
            config.agent().clone(),
            config.hooks().clone(),
            repositories,
            config.plans().to_vec(),
        )
        .unwrap()
}

/// Each write of a repository's planned maintenance run is announced on the
/// daemon's coalesced bus once the store has it, and only when it moved
/// (decision 251, rule 4).
#[tokio::test]
async fn each_write_of_a_planned_maintenance_run_announces_the_maintained_repositories() {
    use api::Topic;

    let clock = Arc::new(FakeClock::new(at("2026-06-10T00:00:00Z")));
    let mut hints = crate::event_bus::HeardHints::on(clock.clone()).await;
    let mut scheduler = scheduler(
        Arc::new(InMemoryScheduleStore::new()),
        Arc::new(Said::default()),
    );
    scheduler.clock = Arc::clone(&clock) as _;
    scheduler.events = hints.bus.clone();
    let mut plans = super::MaintenancePlans::default();
    let maintained = || vec![vec![Topic::MaintainedRepositories]];

    let checked = checked_on(Some("0 4 * * 0"));
    scheduler
        .refresh_maintenance(&checked, &mut plans, clock.now())
        .await;
    assert_eq!(hints.told().await, maintained(), "planned");
    scheduler
        .refresh_maintenance(&checked, &mut plans, clock.now())
        .await;
    assert_eq!(hints.told().await, Vec::<Vec<Topic>>::new(), "the same");
    scheduler.resume_maintenance(&mut plans).await;
    assert_eq!(
        hints.told().await,
        Vec::<Vec<Topic>>::new(),
        "a wake before the run keeps it"
    );

    clock.advance(domain::SignedDuration::from_hours(4 * 24 + 4));
    scheduler.start_due_maintenance(&mut plans).await;
    assert_eq!(hints.told().await, maintained(), "fired");

    scheduler
        .refresh_maintenance(&checked_on(None), &mut plans, clock.now())
        .await;
    assert_eq!(hints.told().await, maintained(), "unplanned");
}

/// A planned maintenance run the store can't keep or forget is not
/// announced: the status still reads the run before it.
#[tokio::test]
async fn a_planned_maintenance_run_the_store_refuses_announces_nothing() {
    use api::Topic;

    let clock = Arc::new(FakeClock::new(at("2026-06-10T00:00:00Z")));
    let mut hints = crate::event_bus::HeardHints::on(clock.clone()).await;
    let mut scheduler = scheduler(Arc::new(LockedSchedules), Arc::new(Said::default()));
    scheduler.events = hints.bus.clone();
    let mut plans = super::MaintenancePlans::default();
    scheduler
        .refresh_maintenance(&checked_on(Some("0 4 * * 0")), &mut plans, clock.now())
        .await;
    scheduler
        .refresh_maintenance(&checked_on(None), &mut plans, clock.now())
        .await;
    assert_eq!(hints.told().await, Vec::<Vec<Topic>>::new());
}
