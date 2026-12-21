use std::sync::Arc;

use api::{ErrorCode, MsgArg, UiEvent, WarningCode};
use domain::fleet::{
    AgentReport, EpochSeconds, Happening, MAX_OUTBOX_REPORTS, OutboxEpoch, ReportSeq, WireName,
};
use domain::{OperationId, SignedDuration, Timestamp, Uuid};

use super::*;
use crate::conditions;
use crate::fakes::InMemoryOutbox;
use crate::ports::{Appended, Outbox};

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

/// An operation log the agent's database can't read.
struct UnreadableOperations;

fn locked() -> StoreError {
    StoreError::Unavailable {
        detail: "the database is locked".to_owned(),
    }
}

#[async_trait::async_trait]
impl crate::ports::OperationStore for UnreadableOperations {
    async fn noticed(
        &self,
        _condition: domain::fleet::RepositoryCondition,
        _repository: crate::ports::RepositoryKey<'_>,
    ) -> Result<Option<crate::ports::Noticed>, crate::ports::StoreError> {
        Ok(None)
    }
    async fn save(
        &self,
        _: &domain::execution::Operation,
        _: Option<&crate::ports::EngineResult>,
    ) -> Result<(), StoreError> {
        Err(locked())
    }

    async fn try_start(
        &self,
        _: &domain::execution::Operation,
    ) -> Result<crate::ports::Start, StoreError> {
        Err(locked())
    }

    async fn running_maintenance(
        &self,
        _: Option<&domain::RepositoryId>,
    ) -> Result<Option<OperationId>, StoreError> {
        Err(locked())
    }

    async fn get(
        &self,
        _: OperationId,
    ) -> Result<Option<crate::ports::OperationDetail>, StoreError> {
        Err(locked())
    }

    async fn list(
        &self,
        _: &crate::ports::HistoryQuery,
    ) -> Result<crate::ports::HistoryPage, StoreError> {
        Err(locked())
    }

    async fn ever_succeeded(&self, _: &domain::PlanId) -> Result<bool, StoreError> {
        Err(locked())
    }

    async fn recover(
        &self,
        _: &domain::execution::FailureReason,
        _: &crate::ports::Owing<'_>,
    ) -> Result<crate::ports::Recovered, StoreError> {
        Err(locked())
    }
}

/// A sync on `clock` that never reaches a hub, reading its plans from
/// `operations` when given them.
fn sync_reading(
    clock: Arc<crate::fakes::FakeClock>,
    operations: Option<Arc<dyn crate::ports::OperationStore>>,
) -> SyncWithHub {
    use crate::fakes::{
        FakeSigning, InMemoryConfigStore, InMemoryIdentity, LoopbackHubConnector, SeededRandom,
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
    match operations {
        Some(operations) => sync.with_plans(ReadPlans::new(crate::status::ReadStatus::new(
            Arc::new(InMemoryConfigStore::new()),
            operations,
            Arc::new(crate::fakes::InMemoryScheduleStore::new()),
            clock,
            domain::TimeZone::UTC,
            Arc::new(crate::fakes::FakeKeyringPlatform::new(
                domain::secrets::KeyringReach::WhileLoggedIn,
            )),
        ))),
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
        Some(Arc::new(crate::fakes::InMemoryOperationStore::new())),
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
        Some(Arc::new(crate::fakes::InMemoryOperationStore::new())),
    );
    assert!(sync.live_due().await, "plans never told");
    assert!(!sync.live_due().await, "read just now");
    clock.advance(PLANS_CHECK);
    assert!(sync.live_due().await);
}

/// Planned runs that can't be read don't keep the plans from the hub: they
/// tell no next run.
#[tokio::test]
async fn plans_are_told_when_their_planned_runs_cant_be_read() {
    let schedules = Arc::new(crate::fakes::InMemoryScheduleStore::new());
    schedules.fail_planned_runs();
    let plans = ReadPlans::new(crate::status::ReadStatus::new(
        Arc::new(crate::fakes::InMemoryConfigStore::new()),
        Arc::new(crate::fakes::InMemoryOperationStore::new()),
        schedules,
        a_clock(),
        domain::TimeZone::UTC,
        Arc::new(crate::fakes::FakeKeyringPlatform::new(
            domain::secrets::KeyringReach::WhileLoggedIn,
        )),
    ));
    assert!(plans.read().await.is_ok());
}

/// A streak of plans that don't read is logged once, at its first.
#[tokio::test]
async fn plans_that_dont_read_are_logged_once_a_streak() {
    let sync = sync_reading(a_clock(), Some(Arc::new(UnreadableOperations)));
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

mod hub_forked {
    //! Telling the machine's rules `hub.forked` once of the fork its pin
    //! keeps, and marking it told there (decision 212).

    use std::collections::{BTreeMap, BTreeSet};

    use domain::fleet::{
        EpochSeconds, HubAddress, HubPin, MAX_PIN_BYTES, PublicKey, Recovery, Signature, TokenTls,
    };
    use domain::notifications::{
        Channel, ChannelKind, ChannelName, EventKind, Notifications, Rule, RuleName,
    };
    use domain::planning::{AgentConfig, AgentSettings, Hooks};
    use domain::secrets::SecretRef;

    use super::*;
    use crate::fakes::{
        FakeSecrets, FakeSigning, InMemoryConfigStore, InMemoryIdentity, InMemoryOperationStore,
        LoopbackHubConnector, RecordingNotifier, SeededRandom,
    };
    use crate::notifications::Notify;
    use crate::ports::{Identity as _, IdentityError};

    fn key(byte: u8) -> PublicKey {
        PublicKey::from_hex(&format!("{byte:02x}").repeat(32)).unwrap()
    }

    /// Recovery `number` from the recovery key `0x31`, handing the hub to
    /// `hub`'s key and the recovery key to `next`'s.
    fn recovery(number: u32, hub: u8, next: u8) -> Recovery {
        Recovery {
            number,
            made_at: EpochSeconds::from_seconds(1_800_000_000),
            old_recovery_key: key(0x31),
            new_recovery_key: key(next),
            new_hub_key: key(hub),
            handover_signature: Signature::from_bytes([0; 64]).unwrap(),
            rotation_signature: Signature::from_bytes([0; 64]).unwrap(),
        }
    }

    /// A pin that followed recovery 3 from `0x31` and keeps the fork of
    /// recovery `number`, to the hub `hub`, first seen at `seen`.
    fn forked(number: u32, hub: u8, seen: Timestamp) -> HubPin {
        let mut pin = HubPin::new(
            key(0x11),
            TokenTls::Ca,
            key(0x31),
            HubAddress::parse("https://hub.example:9898").unwrap(),
        );
        pin.follow(domain::fleet::Followed {
            number: 3,
            hub_key: key(0x12),
            recovery_key: key(0x32),
            from: key(0x31),
        })
        .unwrap();
        pin.keep_fork(recovery(number, hub, hub), seen).unwrap();
        pin
    }

    fn seen() -> Timestamp {
        Timestamp::from_second(1_800_000_000).unwrap()
    }

    /// A configuration whose one rule sends `events` to a webhook.
    fn rules(events: &[EventKind]) -> AgentConfig {
        let channel = ChannelName::parse("home").unwrap();
        let notifications = Notifications::new(
            BTreeMap::from([(
                channel.clone(),
                Channel::new(
                    ChannelKind::Webhook,
                    SecretRef::Env("DEMO_OPS_URL".to_owned()),
                    None,
                )
                .unwrap(),
            )]),
            BTreeMap::from([(
                RuleName::parse("machines").unwrap(),
                Rule::new(
                    events.iter().copied().collect::<BTreeSet<_>>(),
                    channel,
                    BTreeSet::new(),
                    None,
                )
                .unwrap(),
            )]),
        )
        .unwrap();
        AgentConfig::new(
            AgentSettings::default(),
            Hooks::default(),
            BTreeMap::new(),
            vec![],
        )
        .unwrap()
        .with_notifications(notifications)
        .unwrap()
    }

    /// A machine's sync whose pin is `identity`'s, telling its rules, which
    /// send `hub.forked`, through `notifier`; what telling left to report
    /// goes to `reports`.
    struct Telling {
        sync: SyncWithHub,
        clock: Arc<crate::fakes::FakeClock>,
        identity: Arc<InMemoryIdentity>,
        notifier: Arc<RecordingNotifier>,
        config: Arc<InMemoryConfigStore>,
        reports: Arc<Mutex<Vec<Report>>>,
    }

    async fn telling(pin: &HubPin, events: &[EventKind]) -> Telling {
        let identity = Arc::new(InMemoryIdentity::default());
        identity.write_pin(pin).await.unwrap();
        telling_on(identity, events).await
    }

    /// [`telling`] on `identity` as it is.
    async fn telling_on(identity: Arc<InMemoryIdentity>, events: &[EventKind]) -> Telling {
        use crate::ports::ConfigStore as _;

        let clock = a_clock();
        let connect = ConnectToHub::new(
            identity.clone(),
            Arc::new(FakeSigning),
            Arc::new(SeededRandom::new(77)),
            clock.clone(),
            Arc::new(LoopbackHubConnector::unanswered()),
            "0.9.0-agent".to_owned(),
            None,
        );
        let config = Arc::new(InMemoryConfigStore::new());
        config.save(&rules(events)).await.unwrap();
        let secrets = Arc::new(FakeSecrets::new());
        secrets.set_env("DEMO_OPS_URL", "https://ops.example/hook");
        let notifier = Arc::new(RecordingNotifier::new());
        let reports: Arc<Mutex<Vec<Report>>> = Arc::default();
        let heard = Arc::clone(&reports);
        let sync = SyncWithHub::new(
            connect,
            Arc::new(InMemoryOutbox::new(OutboxEpoch::from_uuid(
                Uuid::from_u128(3),
            ))),
            clock.clone(),
            AgentId::from_uuid(Uuid::from_u128(1)),
            Hostname::parse("laptop-1").unwrap(),
            None,
        )
        .with_hub_alerts(
            Arc::new(Notify::new(
                config.clone(),
                Arc::new(InMemoryOperationStore::new()),
                secrets,
                notifier.clone(),
            )),
            Arc::new(move |report| heard.lock().unwrap().push(report)),
        );
        Telling {
            sync,
            clock,
            identity,
            notifier,
            config,
            reports,
        }
    }

    impl Telling {
        fn sent(&self) -> usize {
            self.notifier.delivered().len()
        }

        async fn pin(&self) -> HubPin {
            self.identity.pin().await.unwrap().unwrap()
        }
    }

    /// The fork is told once, naming the machine, and marked in the pin, so
    /// the next look, and a restart's, tell nothing.
    #[tokio::test]
    async fn a_kept_fork_is_told_once_and_marked_in_the_pin() {
        let pin = forked(7, 0x51, seen());
        let id = pin.fork_id().unwrap();
        let told = telling(&pin, &[EventKind::HubForked]).await;
        let mut holding = Holding::default();
        told.sync.tell_fork(&mut holding).await;
        let delivered = told.notifier.delivered();
        assert_eq!(delivered.len(), 1);
        assert!(
            delivered
                .first()
                .is_some_and(|sent| sent.event.kind == EventKind::HubForked
                    && sent.event.machine == Some(Hostname::parse("laptop-1").unwrap())
                    && sent.event.fork.is_some()),
            "{delivered:?}"
        );
        assert_eq!(told.pin().await.fork_to_tell(), None, "marked");
        told.sync.tell_fork(&mut holding).await;
        told.sync.tell_fork(&mut Holding::default()).await;
        assert_eq!(told.sent(), 1);
        assert_eq!(told.pin().await.fork_id(), Some(id));
    }

    /// A fork no rule sends stays to tell, unmarked; once a rule sends it,
    /// it is told.
    #[tokio::test]
    async fn a_fork_no_rule_sent_stays_to_tell() {
        use crate::ports::ConfigStore as _;

        let pin = forked(7, 0x51, seen());
        let told = telling(&pin, &[EventKind::HubUnreachable]).await;
        let mut holding = Holding::default();
        told.sync.tell_fork(&mut holding).await;
        assert_eq!(told.sent(), 0);
        assert!(told.pin().await.fork_to_tell().is_some(), "unmarked");
        told.config
            .save(&rules(&[EventKind::HubForked]))
            .await
            .unwrap();
        told.sync.tell_fork(&mut holding).await;
        assert_eq!(told.sent(), 1);
    }

    /// Finding 2: a fork read untold while the channel is slow, then ended
    /// by a token as another is kept at the same instant, isn't marked by
    /// the first's telling: the second is told at the next look.
    #[tokio::test]
    async fn a_fork_kept_at_the_same_instant_after_the_one_told_is_told_too() {
        let first = forked(7, 0x51, seen());
        let told = telling(&first, &[EventKind::HubForked]).await;
        let mut second = first.clone();
        assert!(second.end_fork());
        assert!(second.keep_fork(recovery(8, 0x61, 0x61), seen()).unwrap());
        assert_ne!(second.fork_id(), first.fork_id());
        let gate = told.notifier.gate();
        let closed = gate.lock().await;
        let mut holding = Holding::default();
        let identity = Arc::clone(&told.identity);
        futures::join!(told.sync.tell_fork(&mut holding), async move {
            identity.write_pin(&second).await.unwrap();
            drop(closed);
        });
        assert_eq!(told.sent(), 1);
        let pin = told.pin().await;
        assert!(pin.fork_to_tell().is_some(), "the second is untold");
        told.sync.tell_fork(&mut holding).await;
        assert_eq!(told.sent(), 2);
        assert_eq!(told.pin().await.fork_to_tell(), None);
    }

    /// A fork told and marked, then a pin keeping the same fork, of the
    /// same two keys first seen at the same instant, untold, as a token's
    /// new pin under a clock set back can: the later fork is told too, as
    /// the pin says (decision 215).
    #[tokio::test]
    async fn a_later_fork_of_the_same_keys_and_instant_is_told() {
        let first = forked(7, 0x51, seen());
        let told = telling(&first, &[EventKind::HubForked]).await;
        let mut holding = Holding::default();
        told.sync.tell_fork(&mut holding).await;
        assert_eq!(told.sent(), 1);
        assert_eq!(told.pin().await.fork_to_tell(), None, "marked");
        let later = forked(7, 0x51, seen());
        assert_eq!(later.fork_id(), first.fork_id());
        told.identity.write_pin(&later).await.unwrap();
        told.sync.tell_fork(&mut holding).await;
        assert_eq!(told.sent(), 2, "the later fork is told");
        assert_eq!(told.pin().await.fork_to_tell(), None, "and marked");
    }

    /// The pin refusing a write, as a read-only file system does.
    fn unwritable() -> Option<IdentityError> {
        Some(IdentityError::Unavailable {
            file: domain::fleet::KeyFile::HubPin,
            detail: "read-only file system".to_owned(),
        })
    }

    /// A fork told whose mark the pin refused, then a pin keeping no fork,
    /// as a token's: a later fork of the same keys and instant is told,
    /// since the pin, which keeps no fork, says the one told is gone.
    #[tokio::test]
    async fn a_later_fork_after_a_pin_with_none_is_told_though_the_first_mark_failed() {
        let first = forked(7, 0x51, seen());
        let told = telling(&first, &[EventKind::HubForked]).await;
        told.identity.refuse_pin_write(unwritable());
        let mut holding = Holding::default();
        told.sync.tell_fork(&mut holding).await;
        assert_eq!(told.sent(), 1);
        told.identity.refuse_pin_write(None);
        let mut ended = first.clone();
        assert!(ended.end_fork());
        told.identity.write_pin(&ended).await.unwrap();
        told.sync.tell_fork(&mut holding).await;
        assert_eq!(told.sent(), 1, "no fork to tell");
        let later = forked(7, 0x51, seen());
        assert_eq!(later.fork_id(), first.fork_id());
        told.identity.write_pin(&later).await.unwrap();
        told.sync.tell_fork(&mut holding).await;
        assert_eq!(told.sent(), 2, "the later fork is told");
        assert_eq!(told.pin().await.fork_to_tell(), None, "and marked");
    }

    /// A mark refused, then taken, then a later fork of the same keys and
    /// instant whose mark is refused too: that refusal is logged, as each
    /// fork's is (decision 215).
    #[tokio::test]
    async fn a_later_fork_whose_mark_is_refused_is_logged_again() {
        let first = forked(7, 0x51, seen());
        let told = telling(&first, &[EventKind::HubForked]).await;
        crate::test_log::capture_the_log();
        told.identity.refuse_pin_write(unwritable());
        let mut holding = Holding::default();
        told.sync.tell_fork(&mut holding).await;
        assert_eq!(crate::test_log::logged_by("app::sync").len(), 1);
        told.identity.refuse_pin_write(None);
        told.sync.tell_fork(&mut holding).await;
        assert_eq!(told.pin().await.fork_to_tell(), None, "marked");
        told.identity
            .write_pin(&forked(7, 0x51, seen()))
            .await
            .unwrap();
        told.identity.refuse_pin_write(unwritable());
        told.sync.tell_fork(&mut holding).await;
        assert_eq!(told.sent(), 2, "the later fork is told");
        let logged = crate::test_log::logged_by("app::sync");
        assert_eq!(logged.len(), 1, "its refusal is logged: {logged:?}");
    }

    /// A fork told whose mark the pin refused, then a look whose pin
    /// doesn't read: the fork stays told in memory, so the next look that
    /// reads it marks it and sends nothing again.
    #[tokio::test]
    async fn a_pin_that_doesnt_read_keeps_the_fork_told() {
        let pin = forked(7, 0x51, seen());
        let told = telling(&pin, &[EventKind::HubForked]).await;
        told.identity.refuse_pin_write(unwritable());
        let mut holding = Holding::default();
        told.sync.tell_fork(&mut holding).await;
        assert_eq!(told.sent(), 1);
        let unread = telling_on(
            Arc::new(InMemoryIdentity::unreadable(unwritable().unwrap())),
            &[EventKind::HubForked],
        )
        .await;
        unread.sync.tell_fork(&mut holding).await;
        told.identity.refuse_pin_write(None);
        told.sync.tell_fork(&mut holding).await;
        assert_eq!(told.sent(), 1, "not told again");
        assert_eq!(told.pin().await.fork_to_tell(), None, "marked");
    }

    /// After a session that failed, a due `hub.unreachable` is told before
    /// `hub.forked`, so a channel slow to take the fork doesn't hold up the
    /// alert (decision 215).
    #[tokio::test]
    async fn a_due_alert_is_told_before_the_fork_after_a_failed_session() {
        let pin = forked(7, 0x51, seen());
        let told = telling(&pin, &[EventKind::HubForked, EventKind::HubUnreachable]).await;
        let mut holding = Holding::default();
        holding
            .contact
            .reached(conditions::sample(told.clock.as_ref()));
        told.clock.advance(SignedDuration::from_mins(15));
        let clock = Arc::clone(&told.clock);
        futures::join!(
            told.sync.after_session(&mut holding, FIRST_BACKOFF),
            async move {
                let next = clock.next_sleeper().await;
                clock.advance(next);
            }
        );
        let kinds: Vec<_> = told
            .notifier
            .delivered()
            .iter()
            .map(|sent| sent.event.kind)
            .collect();
        assert_eq!(kinds, [EventKind::HubUnreachable, EventKind::HubForked]);
    }

    /// After a session that failed, the wait before the next connection
    /// runs while a slow channel takes `hub.forked`, so the telling holds
    /// up the next connection only by what it outlasts the wait
    /// (decision 215).
    #[tokio::test]
    async fn the_wait_after_a_failed_session_runs_while_the_fork_is_told() {
        let pin = forked(7, 0x51, seen());
        let told = telling(&pin, &[EventKind::HubForked]).await;
        let gate = told.notifier.gate();
        let closed = gate.lock().await;
        let mut holding = Holding::default();
        let clock = Arc::clone(&told.clock);
        let notifier = Arc::clone(&told.notifier);
        futures::join!(
            told.sync.after_session(&mut holding, FIRST_BACKOFF),
            async move {
                // Both bounded, so code that tells then waits fails at
                // once, saying why, rather than hanging on the gate.
                let next = tokio::time::timeout(std::time::Duration::from_secs(2), async {
                    while notifier.waiting() == 0 {
                        tokio::task::yield_now().await;
                    }
                    clock.next_sleeper().await
                })
                .await
                .expect("the wait began while hub.forked was being told");
                assert_eq!(next, FIRST_BACKOFF);
                assert!(notifier.delivered().is_empty(), "not told yet");
                clock.advance(next);
                drop(closed);
            }
        );
        assert_eq!(told.sent(), 1);
        assert_eq!(told.pin().await.fork_to_tell(), None, "marked");
    }

    /// Finding 3: a pin at exactly the most bytes can't take the mark: the
    /// fork is told once and the refusal logged once in this process; a
    /// restart tells it once more.
    #[tokio::test]
    async fn a_pin_with_no_room_for_the_mark_tells_once_a_start_and_logs_once() {
        let mut text = forked(7, 0x51, seen()).to_text();
        text.push_str(&"x".repeat(MAX_PIN_BYTES - text.len() - 4));
        text.push_str(" = \n");
        let full = HubPin::parse(&text).unwrap();
        let told = telling(&full, &[EventKind::HubForked]).await;
        crate::test_log::capture_the_log();
        let mut holding = Holding::default();
        told.sync.tell_fork(&mut holding).await;
        assert_eq!(told.sent(), 1);
        let logged = crate::test_log::logged_by("app::sync");
        assert_eq!(logged.len(), 1, "{logged:?}");
        assert!(
            logged
                .first()
                .is_some_and(|(level, line)| *level == log::Level::Warn
                    && line.contains("restart tells them once more")),
            "{logged:?}"
        );
        told.sync.tell_fork(&mut holding).await;
        assert_eq!(told.sent(), 1);
        assert_eq!(crate::test_log::logged_by("app::sync"), []);
        assert_eq!(told.pin().await, full, "unchanged");
        let mut restarted = Holding::default();
        told.sync.tell_fork(&mut restarted).await;
        told.sync.tell_fork(&mut restarted).await;
        assert_eq!(told.sent(), 2);
        assert_eq!(crate::test_log::logged_by("app::sync").len(), 1);
    }

    /// A pin that can't be written: told once, logged once, never a failure
    /// of the sync.
    #[tokio::test]
    async fn a_pin_that_cant_be_written_tells_once_and_logs_once() {
        let pin = forked(7, 0x51, seen());
        let told = telling(&pin, &[EventKind::HubForked]).await;
        told.identity
            .refuse_pin_write(Some(IdentityError::Unavailable {
                file: domain::fleet::KeyFile::HubPin,
                detail: "read-only file system".to_owned(),
            }));
        crate::test_log::capture_the_log();
        let mut holding = Holding::default();
        told.sync.tell_fork(&mut holding).await;
        told.sync.tell_fork(&mut holding).await;
        assert_eq!(told.sent(), 1);
        assert_eq!(crate::test_log::logged_by("app::sync").len(), 1);
        told.identity.refuse_pin_write(None);
        told.sync.tell_fork(&mut holding).await;
        assert_eq!(told.sent(), 1);
        assert_eq!(told.pin().await.fork_to_tell(), None, "marked at last");
    }

    /// The mark meeting another attempt in flight sends nothing again, logs
    /// nothing, and is written at the next look.
    #[tokio::test]
    async fn a_mark_that_meets_another_attempt_is_written_at_the_next_look() {
        let pin = forked(7, 0x51, seen());
        let told = telling(&pin, &[EventKind::HubForked]).await;
        crate::test_log::capture_the_log();
        let held = told.identity.begin_attempt().await.unwrap();
        let mut holding = Holding::default();
        told.sync.tell_fork(&mut holding).await;
        assert_eq!(told.sent(), 1);
        assert!(told.pin().await.fork_to_tell().is_some(), "not marked yet");
        drop(held);
        told.sync.tell_fork(&mut holding).await;
        assert_eq!(told.sent(), 1);
        assert_eq!(told.pin().await.fork_to_tell(), None);
        assert_eq!(crate::test_log::logged_by("app::sync"), []);
    }

    /// A channel that fails is tried once (decision 74): the fork is marked
    /// told, and what the failure left to report is reported.
    #[tokio::test]
    async fn a_channel_that_fails_is_tried_once_and_the_fork_marked() {
        let pin = forked(7, 0x51, seen());
        let told = telling(&pin, &[EventKind::HubForked]).await;
        told.notifier.fail_at(
            "https://ops.example/hook",
            crate::ports::NotifyError::Unreachable,
        );
        let mut holding = Holding::default();
        told.sync.tell_fork(&mut holding).await;
        told.sync.tell_fork(&mut Holding::default()).await;
        assert_eq!(told.reports.lock().unwrap().len(), 1);
        assert_eq!(told.pin().await.fork_to_tell(), None, "marked");
    }

    /// A configuration that can't be read sends nothing: the fork stays to
    /// tell, and the configuration is reported once a streak.
    #[tokio::test]
    async fn an_unreadable_configuration_leaves_the_fork_to_tell_and_is_reported_once() {
        let pin = forked(7, 0x51, seen());
        let Telling { sync, identity, .. } = telling(&pin, &[EventKind::HubForked]).await;
        let reports: Arc<Mutex<Vec<Report>>> = Arc::default();
        let heard = Arc::clone(&reports);
        let sync = sync.with_hub_alerts(
            Arc::new(Notify::new(
                Arc::new(super::ConfigUnreadable),
                Arc::new(InMemoryOperationStore::new()),
                Arc::new(FakeSecrets::new()),
                Arc::new(RecordingNotifier::new()),
            )),
            Arc::new(move |report| heard.lock().unwrap().push(report)),
        );
        let mut holding = Holding::default();
        sync.tell_fork(&mut holding).await;
        sync.tell_fork(&mut holding).await;
        assert_eq!(
            *reports.lock().unwrap(),
            [Report::ConfigUnavailable(super::config_error())]
        );
        let kept = identity.pin().await.unwrap().unwrap();
        assert!(kept.fork_to_tell().is_some(), "still to tell");
    }
}

fn hub_key(byte: u8) -> domain::fleet::PublicKey {
    domain::fleet::PublicKey::from_bytes([byte; 32]).unwrap()
}

/// A streak of refusals by one hub is due once, since its first; told, it
/// isn't due again until a handshake passes, after which the next refusal
/// starts a streak of its own (#2031).
#[test]
fn a_streak_of_refusals_is_due_once_and_again_after_a_handshake_passes() {
    let mut holding = Holding::default();
    assert_eq!(holding.refusal_due(), None);
    holding.refused_by(hub_key(1), Timestamp::from_second(100).unwrap());
    holding.refused_by(hub_key(1), Timestamp::from_second(200).unwrap());
    assert_eq!(
        holding.refusal_due(),
        Some(Timestamp::from_second(100).unwrap())
    );
    holding.refusal_told();
    holding.refused_by(hub_key(1), Timestamp::from_second(300).unwrap());
    assert_eq!(holding.refusal_due(), None);
    holding.read_again();
    assert_eq!(holding.refusal_due(), None);
    holding.refused_by(hub_key(1), Timestamp::from_second(400).unwrap());
    assert_eq!(
        holding.refusal_due(),
        Some(Timestamp::from_second(400).unwrap())
    );
}

/// A refusal by another hub, as after the machine paired again, is a
/// streak of its own, not the told one going on (#2031).
#[test]
fn a_refusal_by_another_hub_starts_a_streak_of_its_own() {
    let mut holding = Holding::default();
    holding.refused_by(hub_key(1), Timestamp::from_second(100).unwrap());
    holding.refusal_told();
    holding.refused_by(hub_key(2), Timestamp::from_second(200).unwrap());
    assert_eq!(
        holding.refusal_due(),
        Some(Timestamp::from_second(200).unwrap())
    );
}

/// After a streak was told, a signed refusal or a `Welcome` this build
/// read ends it, as a passed handshake does: the next refusal is told
/// again, while a failure before the handshake keeps the streak (#2031).
#[test]
fn a_signed_refusal_or_a_read_welcome_ends_a_streak_and_a_dropped_link_doesnt() {
    use crate::pairing::ConnectFailure;
    use domain::fleet::{MachineCheck, Refused, Signature, WelcomeRefused};

    let mismatch = ConnectFailure::VersionMismatch(crate::pairing::BuildMismatch {
        hub_key: hub_key(1),
        hub: crate::pairing::HubBuild::Unnamed,
        machine: domain::fleet::MachineVersion::parse("0.6.0").unwrap(),
    });
    let at = |second| Timestamp::from_second(second).unwrap();
    let signed = ConnectFailure::Refused(Refused {
        code: MachineCheck::refusal(),
        holder: None,
        signature: Signature::from_bytes([0; 64]).unwrap(),
    });
    let welcome = ConnectFailure::Welcome(WelcomeRefused::Expiry);
    for ended in [Ok(()), Err(&signed), Err(&welcome)] {
        let mut holding = Holding::default();
        holding.opened(Err(&mismatch), at(100));
        holding.refusal_told();
        holding.opened(ended, at(200));
        holding.opened(Err(&mismatch), at(300));
        assert_eq!(holding.refusal_due(), Some(at(300)), "{ended:?}");
    }
    let mut holding = Holding::default();
    holding.opened(Err(&mismatch), at(100));
    holding.opened(Err(&ConnectFailure::OutOfTurn), at(200));
    holding.opened(Err(&mismatch), at(300));
    assert_eq!(holding.refusal_due(), Some(at(100)));
}

/// While `hub.refused` stays to tell because the configuration can't be
/// read, each session tells it again, but the report of the configuration
/// is made only when it changes (#2031).
#[tokio::test]
async fn an_unreadable_configuration_is_reported_once_while_a_refusal_stays_to_tell() {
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
    holding.refused_by(hub_key(1), Timestamp::from_second(100).unwrap());
    sync.tell_refused(&mut holding).await;
    sync.tell_refused(&mut holding).await;
    assert_eq!(
        *reports.lock().unwrap(),
        [Report::ConfigUnavailable(config_error())]
    );
    assert_eq!(
        holding.refusal_due(),
        Some(Timestamp::from_second(100).unwrap())
    );
}
