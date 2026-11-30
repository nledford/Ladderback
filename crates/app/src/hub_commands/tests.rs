use std::sync::Mutex;

use api::ErrorCode;
use async_trait::async_trait;
use domain::Uuid;
use domain::access::SessionTag;
use domain::fleet::{
    Accepts, COMMAND_LIFE, CommandId, HUB_RUN_SPACING, HUB_RUNS_PER_HOUR, HubCommand, HubRun,
    MAX_COMMANDS_REMEMBERED,
};
use domain::planning::{AgentConfig, AgentSettings, HubCommands};

use super::*;
use crate::fakes::{FakeClock, InMemoryCommandLedger, InMemoryConfigStore};
use crate::ports::{ConfigStore, Remembered, StoreError};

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
    config: Arc<InMemoryConfigStore>,
    runs: Arc<Started>,
    clock: Arc<FakeClock>,
    answer: AnswerHubCommands,
}

fn machine(ledger: Arc<dyn CommandLedger>) -> Machine {
    let config = Arc::new(InMemoryConfigStore::new());
    let runs = Arc::new(Started::default());
    let clock = Arc::new(FakeClock::new(start()));
    let answer = AnswerHubCommands::new(config.clone(), ledger, runs.clone(), clock.clone());
    Machine {
        config,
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
        machine.answer.answer(&run_of("photos", 1)).await,
        Some(CommandAnswer::Refused {
            code: ErrorCode::CommandExpired,
            retry_at: None,
        })
    );
    assert!(machine.runs.0.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_machine_takes_every_command_unless_its_configuration_turns_them_off() {
    let machine = machine(Arc::new(InMemoryCommandLedger::default()));
    assert_eq!(machine.answer.accepts().await, Accepts::all());
    let off = AgentConfig::new(
        AgentSettings {
            hub_commands: HubCommands::Off,
            ..AgentSettings::default()
        },
        Default::default(),
        Default::default(),
        Vec::new(),
    )
    .unwrap();
    machine.config.save(&off).await.unwrap();
    assert_eq!(machine.answer.accepts().await, Accepts::none());
}

/// A machine that can't tell whether it took a command before runs
/// nothing and answers nothing: the hub says it had no answer.
#[tokio::test]
async fn a_ledger_that_cant_be_read_runs_nothing_and_answers_nothing() {
    let machine = machine(Arc::new(Unreadable));
    assert_eq!(machine.answer.answer(&run_of("photos", 1)).await, None);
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
        machine.answer.answer(&expired).await,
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
        machine.answer.answer(&run_of("photos", 1)).await,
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
        machine.answer.answer(&command).await,
        Some(CommandAnswer::Started(operation(1)))
    );
    machine.clock.advance(HUB_RUN_SPACING);
    assert_eq!(
        machine.answer.answer(&command).await,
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
        machine.answer.answer(&run_of("photos", 1)).await,
        rate_limited
    );
    let mut cancel = run_of("photos", 2);
    cancel.request.command = HubCommand::CancelOp { op: operation(7) };
    assert_eq!(machine.answer.answer(&cancel).await, rate_limited);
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
        machine.answer.answer(&later).await,
        Some(CommandAnswer::Started(operation(1)))
    );
}
