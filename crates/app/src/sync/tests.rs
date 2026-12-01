use std::sync::Arc;

use api::{ErrorCode, MsgArg, UiEvent, WarningCode};
use domain::fleet::{
    AgentReport, EpochSeconds, Happening, MAX_OUTBOX_REPORTS, OutboxEpoch, ReportSeq, WireName,
};
use domain::{OperationId, SignedDuration, Uuid};

use super::*;
use crate::fakes::InMemoryOutbox;
use crate::ports::Outbox;

const OP: &str = "0190f3a0-0000-7000-8000-000000000001";

fn op() -> OperationId {
    OperationId::from_uuid(Uuid::parse_str(OP).unwrap())
}

fn at(seconds: u64) -> EpochSeconds {
    EpochSeconds::from_seconds(seconds)
}

#[test]
fn the_wait_after_a_failure_doubles_from_a_second_up_to_five_minutes() {
    assert_eq!(backoff(None), SignedDuration::from_secs(1));
    assert_eq!(
        backoff(Some(SignedDuration::from_secs(1))),
        SignedDuration::from_secs(2)
    );
    assert_eq!(
        backoff(Some(SignedDuration::from_secs(64))),
        SignedDuration::from_secs(128)
    );
    assert_eq!(
        backoff(Some(SignedDuration::from_secs(256))),
        LONGEST_BACKOFF
    );
    assert_eq!(backoff(Some(LONGEST_BACKOFF)), LONGEST_BACKOFF);
    assert_eq!(backoff(Some(SignedDuration::MAX)), LONGEST_BACKOFF);
}

#[test]
fn an_operations_start_and_end_are_reports() {
    let started = UiEvent::OperationStarted {
        operation: OP.to_owned(),
        repository: Some("nas".to_owned()),
        started_at: "2027-01-15T08:00:00Z".to_owned(),
    };
    assert_eq!(
        RecordReports::report_of(&started),
        Some(AgentReport {
            op_id: op(),
            happening: Happening::Started,
            at: at(1_800_000_000),
            warnings: domain::fleet::WarningCounts::none(),
        })
    );
    let succeeded = UiEvent::OperationSucceeded {
        operation: OP.to_owned(),
        finished_at: "2027-01-15T08:00:09.5Z".to_owned(),
        warnings: Vec::new(),
    };
    assert_eq!(
        RecordReports::report_of(&succeeded),
        Some(AgentReport {
            op_id: op(),
            happening: Happening::Succeeded,
            at: at(1_800_000_009),
            warnings: domain::fleet::WarningCounts::none(),
        })
    );
}

/// A cancel is an end too, which the outbox keeps however full it is.
#[test]
fn a_cancel_is_an_end_report() {
    let canceled = UiEvent::OperationCanceled {
        operation: OP.to_owned(),
        finished_at: "2027-01-15T08:00:09Z".to_owned(),
        warnings: Vec::new(),
    };
    let report = RecordReports::report_of(&canceled);
    assert_eq!(
        report,
        Some(AgentReport {
            op_id: op(),
            happening: Happening::Canceled,
            at: at(1_800_000_009),
            warnings: domain::fleet::WarningCounts::none(),
        })
    );
    assert!(report.is_some_and(|report| report.kept()));
}

/// A failure reports its code in the machine's own words: the code's
/// arguments as typed, and the engine's words as the event carries them,
/// masked as the operation log holds them (decision 187).
#[test]
fn a_failure_reports_its_code_in_the_machines_own_words() {
    let failed = UiEvent::OperationFailed {
        operation: OP.to_owned(),
        code: ErrorCode::HookFailed,
        args: vec![
            MsgArg::Text("plan".to_owned()),
            MsgArg::Text("2".to_owned()),
            MsgArg::Text("exit".to_owned()),
            MsgArg::Text("3".to_owned()),
            MsgArg::Text("hook said no".to_owned()),
        ],
        finished_at: "2027-01-15T08:01:00Z".to_owned(),
        warnings: Vec::new(),
    };
    let report = RecordReports::report_of(&failed).expect("a report");
    let Happening::Failed { code, words } = &report.happening else {
        panic!("{report:?}")
    };
    assert_eq!(code.as_str(), "hook-failed");
    let args: std::collections::BTreeMap<String, MsgArg> =
        serde_json::from_str(words.args.as_deref().expect("its arguments")).unwrap();
    assert_eq!(args.get("position"), Some(&MsgArg::Text("2".to_owned())));
    assert_eq!(args.get("exit_code"), Some(&MsgArg::Text("3".to_owned())));
    assert_eq!(
        words
            .detail
            .as_ref()
            .map(domain::fleet::FailureDetail::as_str),
        Some("hook said no")
    );
    assert_eq!(report.at, at(1_800_000_060));
    // A code that takes no arguments, from a program that sent none.
    let bare = UiEvent::OperationFailed {
        operation: OP.to_owned(),
        code: ErrorCode::Unknown,
        args: Vec::new(),
        finished_at: "2027-01-15T08:01:00Z".to_owned(),
        warnings: Vec::new(),
    };
    assert_eq!(
        RecordReports::report_of(&bare).map(|report| report.happening),
        Some(Happening::Failed {
            code: WireName::parse("unknown").unwrap(),
            words: domain::fleet::FailureWords::none(),
        })
    );
}

/// Every end's report counts the warnings its event carries, by code, a
/// cancel's and a failure's as a success's; a start carries none
/// (decision 187).
#[test]
fn each_ends_report_counts_the_warnings_its_end_carries() {
    let at = "2027-01-15T08:00:09Z".to_owned();
    let warnings = || {
        vec![
            api::WarningCount {
                code: WarningCode::HookWarning,
                count: 2,
            },
            api::WarningCount {
                code: WarningCode::SourceUnreadable,
                count: 1,
            },
        ]
    };
    let ends = [
        UiEvent::OperationSucceeded {
            operation: OP.to_owned(),
            finished_at: at.clone(),
            warnings: warnings(),
        },
        UiEvent::OperationCanceled {
            operation: OP.to_owned(),
            finished_at: at.clone(),
            warnings: warnings(),
        },
        UiEvent::OperationFailed {
            operation: OP.to_owned(),
            code: ErrorCode::OperationFailed,
            args: Vec::new(),
            finished_at: at,
            warnings: warnings(),
        },
    ];
    for end in ends {
        let report = RecordReports::report_of(&end).expect("an end is a report");
        let counts: Vec<(&str, u64)> = report
            .warnings
            .counts()
            .iter()
            .map(|count| (count.code.as_str(), count.count.get()))
            .collect();
        assert_eq!(
            counts,
            [("hook-warning", 2), ("source-unreadable", 1)],
            "{end:?}"
        );
        assert_eq!(report.warnings.more(), 0);
    }
    let warned = UiEvent::OperationWarning {
        operation: OP.to_owned(),
        code: WarningCode::HookWarning,
        args: Vec::new(),
    };
    assert_eq!(RecordReports::report_of(&warned), None);
}

/// A backup's warnings reach its end's report as the operation keeps them,
/// whether or not a page was told of them: a secret file others can read,
/// handed with the queued run and met twice more by its job, is one warning
/// (#386, decision 187).
#[tokio::test]
async fn an_ends_report_counts_the_warnings_the_operation_kept() {
    use domain::execution::{Trigger, Warning, WarningKind};
    use futures::{FutureExt, StreamExt};

    use crate::execution::RunOperation;
    use crate::fakes::{FakeClock, InMemoryEventBus, InMemoryOperationStore, SimulatedEngine};
    use crate::ports::{EventBus, FakeEnd, FakeJob, Job};

    let readable = Warning {
        kind: WarningKind::SecretFileReadable,
        item: Some("/home/demo/nas-password".to_owned()),
        during: "secret".to_owned(),
        detail: "0644".to_owned(),
    };
    let clock = Arc::new(FakeClock::new(
        domain::Timestamp::from_second(1_800_000_000).unwrap(),
    ));
    let bus = Arc::new(InMemoryEventBus::new());
    let mut heard = bus.subscribe().await;
    let use_case = RunOperation::new(
        Arc::new(SimulatedEngine::new(clock.clone())),
        clock,
        Arc::new(InMemoryOperationStore::new()),
    )
    .with_events(bus);
    let job = Job::Fake(FakeJob {
        steps: 0,
        step_delay: std::time::Duration::ZERO,
        warnings: vec![readable.clone(), readable.clone()],
        end: FakeEnd::Succeed,
        deadline_budget: None,
    });
    let queued = use_case
        .queue(op(), Trigger::Manual, job)
        .await
        .with_warnings(vec![readable]);
    use_case
        .run_queued(queued, std::future::pending::<()>())
        .await;
    let outbox = Arc::new(InMemoryOutbox::new(OutboxEpoch::from_uuid(
        Uuid::from_u128(8),
    )));
    let record = RecordReports::new(outbox.clone());
    while let Some(Some(event)) = heard.next().now_or_never() {
        record.record(&event).await.unwrap();
    }
    let held = outbox.unacknowledged(None, 10).await.unwrap();
    let Some(end) = held.last() else {
        panic!("no report was kept")
    };
    let counts: Vec<(&str, u64)> = end
        .report
        .warnings
        .counts()
        .iter()
        .map(|count| (count.code.as_str(), count.count.get()))
        .collect();
    assert_eq!(end.report.happening, Happening::Succeeded);
    assert_eq!(counts, [("secret-file-readable", 1)]);
}

#[test]
fn progress_warnings_and_unreadable_events_are_no_reports() {
    let progress = UiEvent::OperationProgress {
        operation: OP.to_owned(),
        step: None,
        unit: api::ProgressUnit::default(),
        current: 1,
        total: None,
        at: None,
    };
    assert_eq!(RecordReports::report_of(&progress), None);
    let other_id = UiEvent::OperationSucceeded {
        operation: "not-an-id".to_owned(),
        finished_at: "2027-01-15T03:00:00Z".to_owned(),
        warnings: Vec::new(),
    };
    assert_eq!(RecordReports::report_of(&other_id), None);
    let other_time = UiEvent::OperationSucceeded {
        operation: OP.to_owned(),
        finished_at: "yesterday".to_owned(),
        warnings: Vec::new(),
    };
    assert_eq!(RecordReports::report_of(&other_time), None);
    let before_1970 = UiEvent::OperationSucceeded {
        operation: OP.to_owned(),
        finished_at: "1969-12-31T23:59:59Z".to_owned(),
        warnings: Vec::new(),
    };
    assert_eq!(RecordReports::report_of(&before_1970), None);
}

#[tokio::test]
async fn a_recorded_event_is_kept_in_order_and_an_event_with_no_report_keeps_nothing() {
    let outbox = Arc::new(InMemoryOutbox::new(OutboxEpoch::from_uuid(
        Uuid::from_u128(3),
    )));
    let record = RecordReports::new(outbox.clone());
    let started = UiEvent::OperationStarted {
        operation: OP.to_owned(),
        repository: None,
        started_at: "2027-01-15T03:00:00Z".to_owned(),
    };
    let progress = UiEvent::OperationProgress {
        operation: OP.to_owned(),
        step: None,
        unit: api::ProgressUnit::default(),
        current: 1,
        total: None,
        at: None,
    };
    assert_eq!(
        record.record(&started).await,
        Ok(Some(Appended::Kept(ReportSeq::FIRST)))
    );
    assert_eq!(record.record(&progress).await, Ok(None));
    let held = outbox.unacknowledged(None, 10).await.unwrap();
    assert_eq!(held.len(), 1);
}

fn event(happening: &Happening) -> UiEvent {
    let at = "2027-01-15T03:00:00Z".to_owned();
    match happening {
        Happening::Started => UiEvent::OperationStarted {
            operation: OP.to_owned(),
            repository: None,
            started_at: at,
        },
        _ => UiEvent::OperationSucceeded {
            operation: OP.to_owned(),
            finished_at: at,
            warnings: Vec::new(),
        },
    }
}

/// A full outbox gives up its oldest start for a new report, and says so
/// in the log, with the place it gave up and the operation it kept a
/// report of, never silently.
#[tokio::test]
async fn a_full_outbox_gives_up_its_oldest_start_and_says_so() {
    let outbox = Arc::new(InMemoryOutbox::new(OutboxEpoch::from_uuid(
        Uuid::from_u128(3),
    )));
    let record = RecordReports::new(outbox.clone());
    crate::test_log::capture_the_log();
    for _ in 0..MAX_OUTBOX_REPORTS {
        record.record(&event(&Happening::Started)).await.unwrap();
    }
    assert_eq!(crate::test_log::logged_by("app::sync"), []);
    let kept = record.record(&event(&Happening::Succeeded)).await.unwrap();
    assert_eq!(
        kept,
        Some(Appended::KeptGivingUp {
            seq: ReportSeq::new(MAX_OUTBOX_REPORTS + 1).unwrap(),
            gave_up: ReportSeq::FIRST,
        })
    );
    let first = outbox.unacknowledged(None, 1).await.unwrap();
    assert_eq!(first.first().map(|entry| entry.seq.get()), Some(2));
    assert_eq!(
        crate::test_log::logged_by("app::sync"),
        [(
            log::Level::Warn,
            format!(
                "the outbox holds 10000 reports the hub hasn't acknowledged: it gave up its \
                 oldest start, at place 1, to keep a report of operation {OP}"
            )
        )]
    );
}

/// An outbox full of ends refuses a new report, and says so in the log.
#[tokio::test]
async fn an_outbox_full_of_ends_refuses_a_report_and_says_so() {
    let outbox = Arc::new(InMemoryOutbox::new(OutboxEpoch::from_uuid(
        Uuid::from_u128(3),
    )));
    let record = RecordReports::new(outbox.clone());
    crate::test_log::capture_the_log();
    for _ in 0..MAX_OUTBOX_REPORTS {
        record.record(&event(&Happening::Succeeded)).await.unwrap();
    }
    let refused = record.record(&event(&Happening::Started)).await.unwrap();
    assert_eq!(refused, Some(Appended::Refused));
    assert_eq!(
        crate::test_log::logged_by("app::sync"),
        [(
            log::Level::Warn,
            format!(
                "the outbox holds 10000 ends the hub hasn't acknowledged, or ran out of \
                 places: a report of operation {OP} wasn't kept"
            )
        )]
    );
}

/// A schedule store the agent's database can't read.
struct UnreadableSchedules;

fn locked() -> StoreError {
    StoreError::Unavailable {
        detail: "the database is locked".to_owned(),
    }
}

#[async_trait::async_trait]
impl crate::ports::ScheduleStore for UnreadableSchedules {
    async fn planned_runs(&self) -> Result<Vec<crate::ports::PlannedRun>, StoreError> {
        Err(locked())
    }

    async fn plan_run(&self, _: &crate::ports::PlannedRun) -> Result<(), StoreError> {
        Err(locked())
    }

    async fn unplan(&self, _: &domain::PlanId) -> Result<(), StoreError> {
        Err(locked())
    }

    async fn skip_queued(
        &self,
        _: domain::OperationId,
        _: Option<&domain::execution::skipped::SkippedRun>,
    ) -> Result<bool, StoreError> {
        Err(locked())
    }

    async fn pending_retries(&self) -> Result<Vec<crate::ports::PendingRetry>, StoreError> {
        Err(locked())
    }

    async fn keep_retry(&self, _: &crate::ports::PendingRetry) -> Result<(), StoreError> {
        Err(locked())
    }

    async fn drop_retry(&self, _: &domain::PlanId) -> Result<(), StoreError> {
        Err(locked())
    }

    async fn release_check(&self) -> Result<Option<crate::ports::ReleaseCheck>, StoreError> {
        Err(locked())
    }

    async fn keep_release_check(&self, _: &crate::ports::ReleaseCheck) -> Result<(), StoreError> {
        Err(locked())
    }

    async fn planned_maintenance(
        &self,
    ) -> Result<Vec<crate::ports::PlannedMaintenance>, StoreError> {
        Err(locked())
    }

    async fn plan_maintenance(
        &self,
        _: &crate::ports::PlannedMaintenance,
    ) -> Result<(), StoreError> {
        Err(locked())
    }

    async fn unplan_maintenance(
        &self,
        _: &domain::RepositoryAlias,
        _: domain::planning::ScheduledMaintenance,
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
}

/// A sync on `clock` that never reaches a hub, reading its plans from
/// `schedules` when given them.
fn sync_reading(
    clock: Arc<crate::fakes::FakeClock>,
    schedules: Option<Arc<dyn crate::ports::ScheduleStore>>,
) -> SyncWithHub {
    use crate::fakes::{
        FakeSigning, InMemoryConfigStore, InMemoryIdentity, InMemoryOperationStore,
        LoopbackHubConnector, SeededRandom,
    };

    let connect = ConnectToHub::new(
        Arc::new(InMemoryIdentity::default()),
        Arc::new(FakeSigning),
        Arc::new(SeededRandom::new(77)),
        clock.clone(),
        Arc::new(LoopbackHubConnector::unanswered()),
        "0.5.0-agent".to_owned(),
        None,
    );
    let sync = SyncWithHub::new(
        connect,
        Arc::new(InMemoryOutbox::new(OutboxEpoch::from_uuid(
            Uuid::from_u128(3),
        ))),
        clock.clone(),
        AgentId::from_uuid(Uuid::from_u128(1)),
        Hostname::parse("laptop-1").unwrap(),
        None,
    );
    match schedules {
        Some(schedules) => sync.with_plans(ReadPlans::new(
            crate::status::ReadStatus::new(
                Arc::new(InMemoryConfigStore::new()),
                Arc::new(InMemoryOperationStore::new()),
                Arc::new(crate::fakes::InMemoryScheduleStore::new()),
                clock,
                domain::TimeZone::UTC,
            ),
            schedules,
        )),
        None => sync,
    }
}

fn a_clock() -> Arc<crate::fakes::FakeClock> {
    Arc::new(crate::fakes::FakeClock::new(
        Timestamp::from_second(1_800_000_030).unwrap(),
    ))
}

/// A sync given no plans never reads them, and so never tells of them.
#[tokio::test]
async fn a_sync_given_no_plans_has_none_due() {
    let sync = sync_reading(a_clock(), None);
    assert!(!sync.plans_due());
    assert!(!sync.live_due().await);
}

/// Plans are due at once, then again only once [`PLANS_CHECK`] passed
/// since they were read: not a millisecond before.
#[tokio::test]
async fn plans_are_due_at_first_and_then_every_plans_check() {
    let clock = a_clock();
    let sync = sync_reading(
        clock.clone(),
        Some(Arc::new(crate::fakes::InMemoryScheduleStore::new())),
    );
    assert!(sync.plans_due(), "never read yet");
    assert!(sync.plans_to_tell().await.is_some(), "the hub holds none");
    assert!(!sync.plans_due(), "just read");
    clock.advance(PLANS_CHECK - SignedDuration::from_millis(1));
    assert!(!sync.plans_due(), "a millisecond short");
    clock.advance(SignedDuration::from_millis(1));
    assert!(sync.plans_due());
}

/// Plans the hub doesn't hold yet make no live session before
/// [`PLANS_CHECK`] passed since they were read.
#[tokio::test]
async fn changed_plans_wait_for_the_plans_check_before_a_live_session() {
    let clock = a_clock();
    let sync = sync_reading(
        clock.clone(),
        Some(Arc::new(crate::fakes::InMemoryScheduleStore::new())),
    );
    assert!(sync.live_due().await, "plans never told");
    assert!(!sync.live_due().await, "read just now");
    clock.advance(PLANS_CHECK);
    assert!(sync.live_due().await);
}

/// A streak of plans that don't read is logged once, at its first.
#[tokio::test]
async fn plans_that_dont_read_are_logged_once_a_streak() {
    let sync = sync_reading(a_clock(), Some(Arc::new(UnreadableSchedules)));
    crate::test_log::capture_the_log();
    for _ in 0..3 {
        assert!(sync.plans_to_tell().await.is_none());
    }
    let logged = crate::test_log::logged_by("app::sync");
    assert_eq!(logged.len(), 1, "{logged:?}");
    assert!(
        logged
            .first()
            .is_some_and(|(_, line)| line.starts_with("the plans for the hub couldn't be read")),
        "{logged:?}"
    );
}

/// A pulse that goes stale after it was fresh is said in the log once, and
/// its return once; one stale from the start, before the scheduler's first
/// pass, is said nothing of (decision 196).
#[tokio::test]
async fn a_pulse_going_stale_and_its_return_are_logged_once_each() {
    let clock = a_clock();
    let pulse = Arc::new(crate::pulse::Pulse::new(clock.clone()));
    let sync = sync_reading(clock.clone(), None).with_pulse(Arc::clone(&pulse));
    let mut holding = Holding::default();
    crate::test_log::capture_the_log();

    assert!(sync.stalled(&mut holding), "never passed yet");
    pulse.passed();
    assert!(!sync.stalled(&mut holding));
    assert_eq!(
        crate::test_log::logged_by("app::sync"),
        [],
        "stale before the first pass, then fresh: nothing to say"
    );

    clock.advance(SignedDuration::from_secs(331));
    assert!(sync.stalled(&mut holding));
    let warned = crate::test_log::logged_by("app::sync");
    assert_eq!(warned.len(), 1, "{warned:?}");
    assert!(
        warned
            .first()
            .is_some_and(|(level, line)| *level == log::Level::Warn
                && line
                    .starts_with("the scheduler hasn't passed for over 5 minutes and 30 seconds")),
        "{warned:?}"
    );

    assert!(sync.stalled(&mut holding));
    assert_eq!(
        crate::test_log::logged_by("app::sync"),
        [],
        "staying stale says nothing more"
    );

    pulse.passed();
    assert!(!sync.stalled(&mut holding));
    assert_eq!(
        crate::test_log::logged_by("app::sync"),
        [(
            log::Level::Info,
            "the scheduler passes again: connecting to the hub".to_owned()
        )]
    );
    assert!(!sync.stalled(&mut holding));
    assert_eq!(crate::test_log::logged_by("app::sync"), []);
}

/// A configuration store that can't read its file.
struct ConfigUnreadable;

fn config_error() -> crate::ports::ConfigError {
    crate::ports::ConfigError::Unavailable {
        file: "/home/demo/.config/ladderback/config.toml".to_owned(),
        detail: "permission denied".to_owned(),
    }
}

#[async_trait::async_trait]
impl crate::ports::ConfigStore for ConfigUnreadable {
    async fn load(&self) -> Result<domain::planning::AgentConfig, crate::ports::ConfigError> {
        Err(config_error())
    }

    async fn save(
        &self,
        _config: &domain::planning::AgentConfig,
    ) -> Result<(), crate::ports::ConfigError> {
        Err(config_error())
    }

    async fn record_id(
        &self,
        _alias: &domain::RepositoryAlias,
        _read: &domain::planning::RepositoryConfig,
        _id: &domain::RepositoryId,
    ) -> Result<(), crate::ports::RecordError> {
        Err(crate::ports::RecordError::Store(config_error()))
    }
}

/// While `hub.unreachable` stays due because the configuration can't be
/// read, each retry tells it again, but the report of the configuration
/// is made only when it changes, so a long outage logs it once
/// (decision 199).
#[tokio::test]
async fn an_unreadable_configuration_is_reported_once_while_an_alert_stays_due() {
    use std::sync::Mutex;

    use crate::fakes::{FakeSecrets, InMemoryOperationStore, RecordingNotifier};
    use crate::notifications::{Notify, Report};

    let clock = a_clock();
    let reports: Arc<Mutex<Vec<Report>>> = Arc::default();
    let heard = Arc::clone(&reports);
    let sync = sync_reading(clock.clone(), None).with_hub_alerts(
        Arc::new(Notify::new(
            Arc::new(ConfigUnreadable),
            Arc::new(InMemoryOperationStore::new()),
            Arc::new(FakeSecrets::new()),
            Arc::new(RecordingNotifier::new()),
        )),
        Arc::new(move |report| heard.lock().unwrap().push(report)),
    );
    let mut holding = Holding::default();
    holding.contact.reached(conditions::sample(clock.as_ref()));
    clock.advance(SignedDuration::from_mins(15));
    assert_eq!(sync.alert_unreachable(&mut holding).await, None);
    clock.advance(LONGEST_BACKOFF);
    assert_eq!(sync.alert_unreachable(&mut holding).await, None);
    assert_eq!(
        *reports.lock().unwrap(),
        [Report::ConfigUnavailable(config_error())]
    );
}
