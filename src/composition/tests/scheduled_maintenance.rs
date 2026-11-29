//! A repository's maintenance run on its own schedule, as the daemon's
//! scheduler starts it (decision 184): recorded as the schedule's, reading
//! what the entry's check sets, and when refused, a line in the daemon's log
//! naming the repository and why.

use app::fakes::{InMemoryIdentity, InMemoryLeaseCache};
use app::ports::Identity as _;
use domain::fleet::{HubAddress, HubPin, PublicKey, TokenTls};
use domain::planning::{DataRead, ScheduledCheck, ScheduledMaintenance};
use platform::SystemClock;

use super::captured_log;
use super::support::*;
use super::*;

fn demo() -> RepositoryAlias {
    RepositoryAlias::parse("demo").expect("a repository alias")
}

/// The demo repository's entry, with a check on a daily schedule that
/// reads `read` of the data.
async fn with_a_scheduled_check(runner: &PlanRunner, read: DataRead) {
    let config = runner.config.load().await.expect("the config loads");
    let mut repositories = config.repositories().clone();
    let entry = repositories.get_mut(&demo()).expect("the demo entry");
    entry.schedules.check = Some(ScheduledCheck {
        schedule: domain::planning::Schedule::new(
            domain::planning::Interval::parse("1d").expect("an interval"),
        ),
        read,
    });
    let config = config
        .replacing(
            config.agent().clone(),
            config.hooks().clone(),
            repositories,
            config.plans().to_vec(),
        )
        .expect("a valid configuration");
    runner.config.save(&config).await.expect("the config saves");
}

/// An engine whose check succeeds and says it read what its job asked it
/// to; every other job runs as [`Completes`] runs it.
struct EchoesItsRead;

#[async_trait]
impl Engine for EchoesItsRead {
    async fn run(&self, op: OperationId, job: Job) -> Result<RunningJob, EngineError> {
        match job {
            Job::Check(check) => {
                let summary = app::ports::CheckSummary {
                    repository: demo_repository(),
                    errors: 0,
                    warnings: 0,
                    read: check.read,
                };
                Answers(vec![
                    started(),
                    EngineEvent::Succeeded(EngineResult::Check(summary)),
                ])
                .run(op, Job::Check(check))
                .await
            }
            other => Completes.run(op, other).await,
        }
    }
}

/// The one line the daemon's log has saying the demo repository's
/// scheduled check didn't start, once the task that refused it has said
/// so.
async fn the_line_saying_the_scheduled_check_didnt_start() -> String {
    let said = async {
        loop {
            let lines: Vec<String> = captured_log::infos()
                .into_iter()
                .filter(|line| {
                    line.starts_with("the scheduled check of repository demo didn't start: ")
                })
                .collect();
            match lines.as_slice() {
                [] => tokio::time::sleep(std::time::Duration::from_millis(10)).await,
                [line] => return line.clone(),
                _ => panic!("one line says the check didn't start: {lines:?}"),
            }
        }
    };
    tokio::time::timeout(std::time::Duration::from_secs(10), said)
        .await
        .expect("the log says the scheduled check didn't start")
}

/// A check the schedule starts runs, recorded as the schedule's, and reads
/// the share of the data the entry's `read-data-subset` names.
#[tokio::test]
async fn a_scheduled_check_is_recorded_as_the_schedules_and_reads_the_configured_subset() {
    let (mut runner, _entered, _gate, _scratch) = runner_at_a_gate().await;
    let read: DataRead = "40%".parse().expect("a read-data-subset");
    with_a_scheduled_check(&runner, read).await;
    let log = Arc::clone(&runner.store);
    let mut heard = listen(&mut runner, EchoesItsRead, log).await;

    runner
        .start_scheduled_maintenance(&demo(), ScheduledMaintenance::Check, Trigger::Schedule)
        .await;

    let UiEvent::OperationSucceeded { operation, .. } = next_end(&mut heard).await else {
        panic!("the scheduled check failed");
    };
    let record = history_of(&runner, &operation).await.record;
    assert_eq!(record.kind, OperationKind::Check);
    assert_eq!(record.trigger, Trigger::Schedule);
    assert_eq!(record.repository_alias, Some(demo()));
    let Some(EngineResult::Check(summary)) = record.result else {
        panic!("the check recorded no summary: {:?}", record.result);
    };
    assert_eq!(
        summary.read, read,
        "the check read other than its entry sets"
    );
}

/// A check the schedule starts while a person's check of the repository
/// runs is skipped, not waited for, and the daemon's log says why, naming
/// the repository and the run it was refused for, and no secret.
#[tokio::test]
async fn a_scheduled_check_refused_while_another_check_runs_says_why_in_the_log() {
    captured_log::capture();
    let (mut runner, _entered, _gate, _scratch) = runner_at_a_gate().await;
    with_a_scheduled_check(&runner, DataRead::All).await;
    let log = Arc::clone(&runner.store);
    let mut heard = listen(&mut runner, IdentifiesThenParks, log).await;
    let running = runner
        .start_maintenance("demo".into(), http_adapter::MaintenanceRequest::Check, None)
        .await
        .expect("the person's check starts")
        .operation;

    runner
        .start_scheduled_maintenance(&demo(), ScheduledMaintenance::Check, Trigger::Schedule)
        .await;

    let line = the_line_saying_the_scheduled_check_didnt_start().await;
    assert!(line.contains("Busy"), "{line}");
    assert!(line.contains(&running), "{line}");
    assert!(!line.contains("demo-password"), "{line}");
    runner
        .cancel(running, http_adapter::Canceller::Session)
        .await
        .expect("the person's check is canceled");
    assert_eq!(
        ends_heard(&mut heard),
        [],
        "the skipped check was announced as a run that ended"
    );
}

/// A paired machine that holds no lease from its hub for the repository
/// doesn't run its scheduled check, and the daemon's log says why.
#[tokio::test]
async fn a_scheduled_check_refused_for_want_of_a_lease_says_why_in_the_log() {
    captured_log::capture();
    let (mut runner, _entered, _gate, _scratch) = runner_at_a_gate().await;
    with_a_scheduled_check(&runner, DataRead::All).await;
    let identity = InMemoryIdentity::default();
    let key = PublicKey::from_bytes([7; 32]).expect("a key");
    let hub = HubAddress::parse("https://hub.example:9898").expect("an address");
    identity
        .write_pin(&HubPin::new(key, TokenTls::Ca, key, hub))
        .await
        .expect("the machine is paired");
    runner.leases = Some(Arc::new(app::leases::MaintenanceLeases::new(
        Arc::new(identity),
        Arc::new(InMemoryLeaseCache::default()),
        Arc::new(SystemClock),
    )));
    let log = Arc::clone(&runner.store);
    let _heard = listen(&mut runner, Completes, log).await;

    runner
        .start_scheduled_maintenance(&demo(), ScheduledMaintenance::Check, Trigger::Schedule)
        .await;

    let line = the_line_saying_the_scheduled_check_didnt_start().await;
    assert!(line.contains("NoLease"), "{line}");
    assert!(!line.contains("demo-password"), "{line}");
}
