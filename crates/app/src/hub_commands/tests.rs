use std::sync::Mutex;

use api::ErrorCode;
use async_trait::async_trait;
use domain::Uuid;
use domain::access::SessionTag;
use domain::fleet::{
    Accepts, COMMAND_LIFE, CommandId, HUB_RUN_SPACING, HUB_RUNS_PER_HOUR, HubAddress, HubCommand,
    HubPin, HubRun, KeyFile, MAX_COMMANDS_REMEMBERED, PublicKey, TokenTls,
};

use super::*;
use crate::fakes::{FakeClock, InMemoryCommandLedger, InMemoryIdentity};
use crate::ports::{Identity, IdentityError, Remembered, StoreError};

fn start() -> Timestamp {
    Timestamp::from_second(1_800_000_000).unwrap()
}

fn plan(name: &str) -> PlanId {
    PlanId::parse(name).unwrap()
}

fn operation(number: u128) -> OperationId {
    OperationId::from_uuid(Uuid::from_u128((0x0190_u128 << 112) | number))
}

/// The backups the hub starts, each a new operation, none going before.
#[derive(Default)]
struct Started(Mutex<Vec<(PlanId, Option<SessionTag>)>>);

#[async_trait]
impl HubRuns for Started {
    async fn going(&self, _plan: &PlanId) -> Option<OperationId> {
        None
    }

    async fn queue(
        &self,
        plan: &PlanId,
        asked_by: Option<SessionTag>,
    ) -> Result<OperationId, HubRunRefused> {
        let mut started = self.0.lock().unwrap();
        started.push((plan.clone(), asked_by));
        Ok(operation(started.len() as u128))
    }

    async fn cancel(&self, _operation: &OperationId) -> Result<(), HubCancelRefused> {
        Ok(())
    }
}

/// A database that can't be read.
struct Unreadable;

fn gone() -> StoreError {
    StoreError::Unavailable {
        detail: "the disk is gone".to_owned(),
    }
}

#[async_trait]
impl CommandLedger for Unreadable {
    async fn remember(&self, _id: CommandId, _now: Timestamp) -> Result<Remembered, StoreError> {
        Err(gone())
    }

    async fn ran(&self, _run: &HubRun) -> Result<(), StoreError> {
        Err(gone())
    }

    async fn runs(&self) -> Result<Vec<HubRun>, StoreError> {
        Err(gone())
    }
}

struct Machine {
    identity: Arc<InMemoryIdentity>,
    runs: Arc<Started>,
    clock: Arc<FakeClock>,
    answer: AnswerHubCommands,
}

/// The key of the hub the machine pins, which its connection proved.
fn hub() -> PublicKey {
    PublicKey::from_hex("d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a").unwrap()
}

fn pinned(granted: bool) -> Arc<InMemoryIdentity> {
    let mut pin = HubPin::new(
        hub(),
        TokenTls::Ca,
        PublicKey::from_hex("3d4017c3e843895a92b70aa74d1b7ebc9c982ccf2ec4968cc0cd55f12af4660c")
            .unwrap(),
        HubAddress::parse("https://hub.example:9443").unwrap(),
    );
    pin.set_commands_consent(granted).unwrap();
    Arc::new(InMemoryIdentity::with_pin(pin))
}

fn machine(ledger: Arc<dyn CommandLedger>) -> Machine {
    let identity = pinned(true);
    let runs = Arc::new(Started::default());
    let clock = Arc::new(FakeClock::new(start()));
    let answer = AnswerHubCommands::new(identity.clone(), ledger, runs.clone(), clock.clone());
    Machine {
        identity,
        runs,
        clock,
        answer,
    }
}

/// A command asked now on the hub's time, on a connection welcomed now,
/// whose `Hello` went at the start of the machine's monotonic clock.
fn run_of(name: &str, number: u128) -> ReceivedCommand {
    let now = EpochSeconds::from_timestamp(start()).unwrap();
    ReceivedCommand {
        request: CommandRequest {
            id: CommandId::from_uuid(Uuid::from_u128(number)),
            requested_at: now,
            asked_by: None,
            command: HubCommand::RunPlan { plan: plan(name) },
        },
        welcomed_at: now,
        since: SignedDuration::ZERO,
        hello_sent: SignedDuration::ZERO,
    }
}

/// A command fresh when it arrived, but acted on more than
/// [`COMMAND_LIFE`] after on the hub's time, as one held through a long
/// replay, is refused expired: no backup starts that late.
#[tokio::test]
async fn a_command_held_past_its_life_is_refused_expired() {
    let machine = machine(Arc::new(InMemoryCommandLedger::default()));
    machine
        .clock
        .advance(COMMAND_LIFE + SignedDuration::from_secs(1));
    assert_eq!(
        machine.answer.answer(&hub(), &run_of("photos", 1)).await,
        Some(CommandAnswer::Refused {
            code: ErrorCode::CommandExpired,
            retry_at: None,
        })
    );
    assert!(machine.runs.0.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_machine_takes_commands_only_while_its_pin_consents() {
    let machine = machine(Arc::new(InMemoryCommandLedger::default()));
    assert_eq!(
        machine.answer.accepts(&hub()).await,
        Accepts::commands_only()
    );
    let mut pin = machine.identity.pin().await.unwrap().unwrap();
    pin.set_commands_consent(false).unwrap();
    machine.identity.write_pin(&pin).await.unwrap();
    assert_eq!(machine.answer.accepts(&hub()).await, Accepts::none());
}

/// No pin, or a pin that can't be read, grants no commands or reads:
/// both fail closed with the same refusal as a withdrawn consent.
#[tokio::test]
async fn a_machine_with_no_pin_or_an_unreadable_pin_takes_no_commands() {
    let clock = Arc::new(FakeClock::new(start()));
    let runs = Arc::new(Started::default());
    let missing = AnswerHubCommands::new(
        Arc::new(InMemoryIdentity::default()) as Arc<dyn Identity>,
        Arc::new(InMemoryCommandLedger::default()),
        runs.clone(),
        clock.clone(),
    );
    let unreadable = AnswerHubCommands::new(
        Arc::new(InMemoryIdentity::unreadable(IdentityError::Unavailable {
            file: KeyFile::HubPin,
            detail: "the disk is gone".to_owned(),
        })) as Arc<dyn Identity>,
        Arc::new(InMemoryCommandLedger::default()),
        runs,
        clock,
    );
    for answer in [&missing, &unreadable] {
        assert_eq!(answer.accepts(&hub()).await, Accepts::none());
        assert_eq!(
            answer.answer(&hub(), &run_of("photos", 1)).await,
            Some(CommandAnswer::Refused {
                code: ErrorCode::MachineCommandsOff,
                retry_at: None,
            })
        );
    }
}

/// A machine that can't tell whether it took a command before runs
/// nothing and answers nothing: the hub says it had no answer.
#[tokio::test]
async fn a_ledger_that_cant_be_read_runs_nothing_and_answers_nothing() {
    let machine = machine(Arc::new(Unreadable));
    assert_eq!(
        machine.answer.answer(&hub(), &run_of("photos", 1)).await,
        None
    );
    assert!(machine.runs.0.lock().unwrap().is_empty());
}

/// An expired command isn't remembered: its ID refuses nothing later.
#[tokio::test]
async fn an_expired_command_is_refused_unremembered() {
    let ledger = Arc::new(InMemoryCommandLedger::default());
    let machine = machine(ledger.clone());
    let mut expired = run_of("photos", 1);
    expired.welcomed_at = EpochSeconds::from_seconds(
        expired.request.requested_at.seconds() + COMMAND_LIFE.as_secs().unsigned_abs() + 1,
    );
    assert_eq!(
        machine.answer.answer(&hub(), &expired).await,
        Some(CommandAnswer::Refused {
            code: ErrorCode::CommandExpired,
            retry_at: None,
        })
    );
    assert_eq!(
        ledger.remember(expired.request.id, start()).await,
        Ok(Remembered::New)
    );
}

/// The hub starts at most [`HUB_RUNS_PER_HOUR`] backups an hour, of any
/// plans: the next may start an hour after the oldest of them.
#[tokio::test]
async fn the_hub_starts_at_most_its_runs_an_hour() {
    let ledger = Arc::new(InMemoryCommandLedger::default());
    let machine = machine(ledger.clone());
    for number in 0..HUB_RUNS_PER_HOUR {
        let at = start() - SignedDuration::from_mins(50 - number as i64);
        let run = HubRun {
            plan: plan(&format!("plan-{number}")),
            at,
        };
        ledger.ran(&run).await.unwrap();
    }
    assert_eq!(
        machine.answer.answer(&hub(), &run_of("photos", 1)).await,
        Some(CommandAnswer::Refused {
            code: ErrorCode::CommandRateLimited,
            retry_at: Some(start() + SignedDuration::from_mins(10)),
        })
    );
    assert!(machine.runs.0.lock().unwrap().is_empty());
}

/// A command whose ID the machine took before is refused replayed, and
/// starts nothing more, though it is still fresh and the hub's run limits
/// would admit it.
#[tokio::test]
async fn a_replayed_command_is_refused_and_runs_nothing() {
    let machine = machine(Arc::new(InMemoryCommandLedger::default()));
    let command = run_of("photos", 1);
    assert_eq!(
        machine.answer.answer(&hub(), &command).await,
        Some(CommandAnswer::Started(operation(1)))
    );
    machine.clock.advance(HUB_RUN_SPACING);
    assert_eq!(
        machine.answer.answer(&hub(), &command).await,
        Some(CommandAnswer::Refused {
            code: ErrorCode::CommandReplayed,
            retry_at: None,
        })
    );
    assert_eq!(machine.runs.0.lock().unwrap().len(), 1);
}

/// A ledger holding [`MAX_COMMANDS_REMEMBERED`] IDs refuses every command,
/// a run and a cancel alike, as rate-limited until its oldest is
/// forgotten, and acts on none; once the oldest is forgotten, at the time
/// the refusal named, the next command runs.
#[tokio::test]
async fn a_full_ledger_refuses_each_command_until_its_oldest_is_forgotten() {
    let ledger = Arc::new(InMemoryCommandLedger::default());
    let oldest = start() - SignedDuration::from_hours(1);
    for number in 0..MAX_COMMANDS_REMEMBERED {
        let id = CommandId::from_uuid(Uuid::from_u128((0x0192_u128 << 112) | number as u128));
        assert_eq!(ledger.remember(id, oldest).await, Ok(Remembered::New));
    }
    let machine = machine(ledger);
    let rate_limited = Some(CommandAnswer::Refused {
        code: ErrorCode::CommandRateLimited,
        retry_at: Some(oldest + COMMANDS_REMEMBERED_FOR),
    });
    assert_eq!(
        machine.answer.answer(&hub(), &run_of("photos", 1)).await,
        rate_limited
    );
    let mut cancel = run_of("photos", 2);
    cancel.request.command = HubCommand::CancelOp { op: operation(7) };
    assert_eq!(machine.answer.answer(&hub(), &cancel).await, rate_limited);
    assert!(machine.runs.0.lock().unwrap().is_empty());
    let forgotten = oldest + COMMANDS_REMEMBERED_FOR;
    machine
        .clock
        .advance(machine.clock.now().duration_until(forgotten));
    let at = EpochSeconds::from_timestamp(machine.clock.now()).unwrap();
    let mut later = run_of("photos", 3);
    later.request.requested_at = at;
    later.welcomed_at = at;
    later.hello_sent = machine.clock.monotonic();
    assert_eq!(
        machine.answer.answer(&hub(), &later).await,
        Some(CommandAnswer::Started(operation(1)))
    );
}

/// The machine whose reads answer from `run_log` and its operation log.
fn reading(run_log: &Arc<crate::fakes::InMemoryRunLog>) -> Machine {
    reading_on(run_log, Arc::new(InMemoryCommandLedger::default()))
}

/// The machine whose reads answer from `run_log`, its commands remembered
/// in `ledger`.
fn reading_on(
    run_log: &Arc<crate::fakes::InMemoryRunLog>,
    ledger: Arc<dyn CommandLedger>,
) -> Machine {
    let mut machine = machine(ledger);
    machine.answer = machine.answer.with_reads(HubReads {
        operations: run_log.operations(),
        run_logs: run_log.clone(),
    });
    machine
}

/// The run `number` that failed, its log the lines `one` to `count`.
async fn failed_run(
    run_log: &crate::fakes::InMemoryRunLog,
    number: u128,
    count: u64,
) -> OperationId {
    use domain::daemon_log::{LogLevel, LogLine};
    use domain::execution::{FailureReason, Operation, OperationKind, Target, Trigger};
    use domain::run_log::RunLines;

    let id = operation(number);
    let mut run = Operation::queue(
        id,
        OperationKind::Fake,
        Trigger::Manual,
        Target {
            plan: None,
            repository: None,
        },
        start(),
    );
    run.start(start()).unwrap();
    run_log.operations().save(&run, None).await.unwrap();
    let lines = (1..=count)
        .map(|n| {
            LogLine::new(
                start(),
                LogLevel::Error,
                "ladderback::worker",
                format_args!("{n}"),
            )
        })
        .collect();
    run_log
        .keep(
            &[RunLines {
                operation: id,
                lines,
                lost: 0,
            }],
            start(),
        )
        .await
        .unwrap();
    run.fail(
        FailureReason::EngineFailed {
            detail: "unreachable".to_owned(),
        },
        start(),
    )
    .unwrap();
    run_log.operations().save(&run, None).await.unwrap();
    id
}

fn read_of(op: OperationId, before: Option<u64>) -> ReadRequest {
    ReadRequest {
        id: domain::fleet::ReadId::from_uuid(Uuid::from_u128(0x0192)),
        read: Some(HubRead::OpLog { op, before }),
    }
}

fn lines_of(answer: Option<ReadAnswer>) -> Vec<u64> {
    let Some(ReadAnswer::Page(page)) = answer else {
        panic!("a page: {answer:?}");
    };
    page.lines.iter().map(|line| line.number()).collect()
}

async fn commands_off(identity: &InMemoryIdentity) {
    let mut pin = identity.pin().await.unwrap().unwrap();
    pin.set_commands_consent(false).unwrap();
    identity.write_pin(&pin).await.unwrap();
}

/// A machine names every read it answers in its `accepts`; one with no run
/// log to read names none, and one that turned its hub's commands off
/// names nothing at all (decision 204, points 5 and 6).
#[tokio::test]
async fn a_machine_names_the_reads_it_answers_unless_its_hubs_commands_are_off() {
    let run_log = Arc::new(crate::fakes::InMemoryRunLog::default());
    let machine = reading(&run_log);
    assert_eq!(machine.answer.accepts(&hub()).await, Accepts::all());
    let unread = self::machine(Arc::new(InMemoryCommandLedger::default()));
    assert_eq!(
        unread.answer.accepts(&hub()).await,
        Accepts::commands_only()
    );
    commands_off(&machine.identity).await;
    assert_eq!(machine.answer.accepts(&hub()).await, Accepts::none());
}

#[tokio::test]
async fn a_read_answers_the_page_asked_for_newest_first() {
    let run_log = Arc::new(crate::fakes::InMemoryRunLog::default());
    let machine = reading(&run_log);
    let op = failed_run(&run_log, 1, 3).await;
    assert_eq!(
        lines_of(machine.answer.answer_read(&hub(), &read_of(op, None)).await),
        [3, 2, 1]
    );
    assert_eq!(
        lines_of(
            machine
                .answer
                .answer_read(&hub(), &read_of(op, Some(3)))
                .await
        ),
        [2, 1]
    );
}

#[tokio::test]
async fn a_read_is_refused_when_the_machine_turned_its_hubs_commands_off() {
    let run_log = Arc::new(crate::fakes::InMemoryRunLog::default());
    let machine = reading(&run_log);
    let op = failed_run(&run_log, 1, 3).await;
    commands_off(&machine.identity).await;
    assert_eq!(
        machine.answer.answer_read(&hub(), &read_of(op, None)).await,
        Some(ReadAnswer::Refused(ErrorCode::RunLogNotSent))
    );
}

/// A read of a kind this build doesn't know, or any read on a machine
/// that answers none, is refused (decision 204, point 5).
#[tokio::test]
async fn a_read_the_machine_didnt_name_is_refused() {
    let run_log = Arc::new(crate::fakes::InMemoryRunLog::default());
    let op = failed_run(&run_log, 1, 3).await;
    let unknown = ReadRequest {
        read: None,
        ..read_of(op, None)
    };
    assert_eq!(
        reading(&run_log).answer.answer_read(&hub(), &unknown).await,
        Some(ReadAnswer::Refused(ErrorCode::ReadKindNotAccepted))
    );
    let unread = machine(Arc::new(InMemoryCommandLedger::default()));
    assert_eq!(
        unread.answer.answer_read(&hub(), &read_of(op, None)).await,
        Some(ReadAnswer::Refused(ErrorCode::ReadKindNotAccepted))
    );
}

#[tokio::test]
async fn a_read_of_an_operation_the_machine_never_ran_is_refused() {
    let run_log = Arc::new(crate::fakes::InMemoryRunLog::default());
    let machine = reading(&run_log);
    assert_eq!(
        machine
            .answer
            .answer_read(&hub(), &read_of(operation(9), None))
            .await,
        Some(ReadAnswer::Refused(ErrorCode::OperationUnknown))
    );
}

/// A store that can't be read answers nothing: the hub then says the
/// machine didn't answer.
#[tokio::test]
async fn a_read_whose_store_fails_answers_nothing() {
    let run_log = Arc::new(crate::fakes::InMemoryRunLog::default());
    let machine = reading(&run_log);
    let op = failed_run(&run_log, 1, 3).await;
    run_log.fail();
    assert_eq!(
        machine.answer.answer_read(&hub(), &read_of(op, None)).await,
        None
    );
}

/// An operation log that can't be read answers nothing, not a page: the
/// hub then says the machine didn't answer.
#[tokio::test]
async fn a_read_whose_operation_log_fails_answers_nothing() {
    let run_log = Arc::new(crate::fakes::InMemoryRunLog::default());
    let machine = reading(&run_log);
    let op = failed_run(&run_log, 1, 3).await;
    run_log.operations().fails_to_get();
    assert_eq!(
        machine.answer.answer_read(&hub(), &read_of(op, None)).await,
        None
    );
}

/// I9: a read changes nothing on the machine. Its operation log and every
/// run's log are as they were before the hub read them, a page at a time,
/// refused or not (decision 204, point 8).
#[tokio::test]
async fn a_hubs_read_changes_nothing_on_the_machine() {
    let run_log = Arc::new(crate::fakes::InMemoryRunLog::default());
    let ledger = Arc::new(InMemoryCommandLedger::default());
    let machine = reading_on(&run_log, ledger.clone());
    let ops = [
        failed_run(&run_log, 1, 250).await,
        failed_run(&run_log, 2, 3).await,
    ];
    let kept = || async {
        let mut kept = Vec::new();
        for op in ops {
            let operation = run_log.operations().get(op).await.unwrap();
            let mut before = None;
            loop {
                let page = run_log.page(op, before).await.unwrap();
                before = page.next;
                kept.push((operation.clone(), page));
                if before.is_none() {
                    break;
                }
            }
        }
        (kept, ledger.runs().await.unwrap())
    };
    let before = kept().await;
    for read in [
        read_of(ops[0], None),
        read_of(ops[0], Some(151)),
        read_of(ops[1], None),
        read_of(operation(9), None),
        ReadRequest {
            read: None,
            ..read_of(ops[1], None)
        },
    ] {
        let _ = machine.answer.answer_read(&hub(), &read).await;
    }
    assert_eq!(kept().await, before);
}
