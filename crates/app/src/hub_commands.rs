//! A machine's answers to its hub's commands (technical design §7.2, §10.3;
//! §16, decisions 120 and 176): run a plan's backup now, through the same
//! use case as Back up now, or cancel a backup it runs. The machine acts
//! on a command only while its pin consents to the commands of the hub that
//! sent it, the one its connection proved (decision 259), only when the hub
//! asked it within [`COMMAND_LIFE`](domain::fleet::COMMAND_LIFE)
//! of the hub's time, and only once: it remembers each command's ID in its
//! [`CommandLedger`], so a command replayed, after a restart too, is
//! refused. The hub starts at most one backup of a plan every
//! [`HUB_RUN_SPACING`](domain::fleet::HUB_RUN_SPACING) and
//! [`HUB_RUNS_PER_HOUR`](domain::fleet::HUB_RUNS_PER_HOUR) in an hour. Each
//! command is answered with what the
//! machine did, or the code of why it did nothing.
//!
//! The hub's reads (§16, decision 204, points 4 to 6) are answered here
//! too, under the same switch: a page of a run's log from the
//! [`RunLogStore`], which changes nothing on the machine (I9). A read is
//! neither remembered nor counted, since it acts on nothing.

use std::sync::Arc;

use api::ErrorCode;
use async_trait::async_trait;
use domain::access::SessionTag;
use domain::fleet::{
    Accepts, COMMANDS_REMEMBERED_FOR, CommandRequest, EpochSeconds, HubCommand, HubPin, HubRead,
    HubRun, PublicKey, READ_STORES_WITHIN, ReadRequest, command_fresh, hub_run_admitted,
};
use domain::run_log::RunLogPage;
use domain::{OperationId, PlanId, SignedDuration, Timestamp};
use futures::future::{Either, select};

use crate::pairing::{AgentChannel, ChannelError};
use crate::ports::{Clock, CommandLedger, Identity, OperationStore, Remembered, RunLogStore};

/// What starts and cancels the backups the hub asks for: the composition
/// root's plan runner, the same use case as Back up now. Not a port: it is
/// the use cases the root wires, as [`crate::schedule::PlanRuns`] is.
#[async_trait]
pub trait HubRuns: Send + Sync {
    /// The backup of `plan` running or waiting for its turn, if one is.
    async fn going(&self, plan: &PlanId) -> Option<OperationId>;

    /// Admits a backup of `plan` the hub's session `asked_by` asked for,
    /// as a new operation, and returns once the operation log has it
    /// queued: on a task of its own, the backup then reads its
    /// repository's secrets and runs, or ends failed with why it can't
    /// (decision 176).
    async fn queue(
        &self,
        plan: &PlanId,
        asked_by: Option<SessionTag>,
    ) -> Result<OperationId, HubRunRefused>;

    /// Cancels the backup `operation`.
    async fn cancel(&self, operation: &OperationId) -> Result<(), HubCancelRefused>;
}

/// Why a backup the hub asked for didn't start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HubRunRefused {
    /// The machine has no plan of that name.
    UnknownPlan,
    /// A run of the plan is waiting for its turn already.
    RunWaiting,
    /// The plan's sources hold the data folder's secret key files, which
    /// no glob can leave out.
    KeyFilesNotLeftOut,
    /// Anything else: the machine's own log and page say why.
    Refused,
}

/// Why an operation the hub asked to cancel wasn't.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HubCancelRefused {
    /// The machine's log has no operation of that ID.
    Unknown,
    /// The operation has ended.
    NotRunning,
    /// The operation isn't a backup: the hub cancels only backups.
    NotABackup,
}

/// A command the machine took from its hub on a connection whose `Welcome`
/// the hub signed at `welcomed_at`, `since` after it sent its `Hello` on
/// the machine's monotonic clock: what the hub's time was then. It sent
/// its `Hello` at `hello_sent` on that clock, by which it judges the hub's
/// time again when it acts on the command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReceivedCommand {
    pub request: CommandRequest,
    pub welcomed_at: EpochSeconds,
    pub since: SignedDuration,
    pub hello_sent: SignedDuration,
}

/// The machine's answer to a command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CommandAnswer {
    /// The backup runs as `operation`: one it started, or the plan's run
    /// already going.
    Started(OperationId),
    /// The backup `operation` was canceled.
    Canceled(OperationId),
    /// Nothing was done, for the reason `code` says; with
    /// [`ErrorCode::CommandRateLimited`], `retry_at` says when the hub may
    /// ask again.
    Refused {
        code: ErrorCode,
        retry_at: Option<Timestamp>,
    },
}

/// What the machine heard from its hub that it answers: a command, or a
/// read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Heard {
    Command(ReceivedCommand),
    Read(ReadRequest),
}

/// The machine's answer to a read: the page it read, or the code of why
/// it read nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReadAnswer {
    Page(RunLogPage),
    Refused(ErrorCode),
}

/// Where the machine reads what its hub asks to read: its operation log,
/// which says whether an operation is one it ran, and each run's log.
pub struct HubReads {
    pub operations: Arc<dyn OperationStore>,
    pub run_logs: Arc<dyn RunLogStore>,
}

/// The machine's side of its hub's commands.
pub struct AnswerHubCommands {
    identity: Arc<dyn Identity>,
    ledger: Arc<dyn CommandLedger>,
    runs: Arc<dyn HubRuns>,
    clock: Arc<dyn Clock>,
    /// Where reads are answered from; none on a machine that answers none.
    reads: Option<HubReads>,
}

impl AnswerHubCommands {
    pub fn new(
        identity: Arc<dyn Identity>,
        ledger: Arc<dyn CommandLedger>,
        runs: Arc<dyn HubRuns>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            identity,
            ledger,
            runs,
            clock,
            reads: None,
        }
    }

    /// Answers the hub's reads from `reads` too, and names them in its
    /// `Hello`.
    #[must_use]
    pub fn with_reads(mut self, reads: HubReads) -> Self {
        self.reads = Some(reads);
        self
    }

    /// What the machine's `Hello` says it takes from the hub of `hub_key`,
    /// which the connection proved: every command and every read it
    /// answers, unless its pin doesn't consent to that hub's commands, which
    /// leaves every read out too (decision 204, point 6).
    pub async fn accepts(&self, hub_key: &PublicKey) -> Accepts {
        if !self.allowed(hub_key).await {
            Accepts::none()
        } else if self.reads.is_some() {
            Accepts::all()
        } else {
            Accepts::commands_only()
        }
    }

    /// The answer to the `read` of the hub of `hub_key`, which the
    /// connection it came on proved. It changes nothing on the machine
    /// (I9); none when its stores can't be read, or don't answer
    /// within [`READ_STORES_WITHIN`]: the hub then says it had no answer,
    /// and a stalled store holds back the machine's heartbeats no longer.
    /// Refused when the machine's pin doesn't consent to that hub's
    /// commands, for a kind it didn't name in `accepts`, and for an
    /// operation it never ran.
    pub async fn answer_read(&self, hub_key: &PublicKey, read: &ReadRequest) -> Option<ReadAnswer> {
        let reading = std::pin::pin!(self.read(hub_key, read));
        let given_up = std::pin::pin!(self.clock.sleep(READ_STORES_WITHIN));
        match select(reading, given_up).await {
            Either::Left((answer, _)) => answer,
            Either::Right(((), _)) => {
                log::error!(
                    "the hub's read of a run's log got no answer from the machine's stores within {READ_STORES_WITHIN:#}"
                );
                None
            }
        }
    }

    /// [`Self::answer_read`], however long the stores take.
    async fn read(&self, hub_key: &PublicKey, read: &ReadRequest) -> Option<ReadAnswer> {
        if !self.allowed(hub_key).await {
            return Some(ReadAnswer::Refused(ErrorCode::RunLogNotSent));
        }
        let (Some(reads), Some(asked)) = (&self.reads, &read.read) else {
            return Some(ReadAnswer::Refused(ErrorCode::ReadKindNotAccepted));
        };
        let HubRead::OpLog { op, before } = asked;
        match reads.operations.get(*op).await {
            Ok(Some(_)) => {}
            Ok(None) => return Some(ReadAnswer::Refused(ErrorCode::OperationUnknown)),
            Err(error) => {
                log::error!("the hub's read of a run's log couldn't find its operation: {error}");
                return None;
            }
        }
        reads
            .run_logs
            .page(*op, *before)
            .await
            .inspect_err(|error| log::error!("the hub's read of a run's log failed: {error}"))
            .ok()
            .map(ReadAnswer::Page)
    }

    /// The answer to `command` of the hub of `hub_key`, which the
    /// connection it came on proved; none when the machine can't tell
    /// whether it took it before, as when its database can't be read: the
    /// hub then says it had no answer, and nothing ran.
    pub async fn answer(
        &self,
        hub_key: &PublicKey,
        command: &ReceivedCommand,
    ) -> Option<CommandAnswer> {
        if !self.allowed(hub_key).await {
            return Some(refused(ErrorCode::MachineCommandsOff));
        }
        let request = &command.request;
        // Fresh when it came, and still when the machine acts on it, after
        // however long it was held.
        let acting = self.clock.monotonic().saturating_sub(command.hello_sent);
        if !command_fresh(command.welcomed_at, command.since, request.requested_at)
            || !command_fresh(command.welcomed_at, acting, request.requested_at)
        {
            return Some(refused(ErrorCode::CommandExpired));
        }
        let now = self.clock.now();
        let remembered = self
            .ledger
            .remember(request.id, now)
            .await
            .inspect_err(|error| log::error!("the hub's command couldn't be remembered: {error}"))
            .ok()?;
        match remembered {
            Remembered::New => {}
            Remembered::Seen => return Some(refused(ErrorCode::CommandReplayed)),
            Remembered::Full { oldest } => {
                return Some(rate_limited(
                    oldest.checked_add(COMMANDS_REMEMBERED_FOR).ok(),
                ));
            }
        }
        match &request.command {
            HubCommand::RunPlan { plan } => self.run(plan, request.asked_by.clone(), now).await,
            HubCommand::CancelOp { op } => Some(match self.runs.cancel(op).await {
                Ok(()) => CommandAnswer::Canceled(*op),
                Err(HubCancelRefused::Unknown) => refused(ErrorCode::OperationUnknown),
                Err(HubCancelRefused::NotRunning) => refused(ErrorCode::OperationNotRunning),
                Err(HubCancelRefused::NotABackup) => refused(ErrorCode::CommandBackupsOnly),
            }),
        }
    }

    /// Answers each command and read `channel` holds, then waits for the
    /// hub's next and answers it.
    pub async fn answer_next(&self, channel: &mut AgentChannel) -> Result<(), ChannelError> {
        self.answer_held(channel).await?;
        let heard = channel.listen().await?;
        self.answer_heard(channel, &heard).await
    }

    /// Answers each command `channel` took while the agent waited for
    /// another message, and each it dropped to make room; then each read
    /// it took.
    pub async fn answer_held(&self, channel: &mut AgentChannel) -> Result<(), ChannelError> {
        channel.answer_dropped().await?;
        while let Some(command) = channel.buffered_command() {
            self.reply(channel, &command).await?;
        }
        while let Some(read) = channel.buffered_read() {
            self.reply_read(channel, &read).await?;
        }
        Ok(())
    }

    /// Answers `heard`, a command or a read, on `channel`.
    pub async fn answer_heard(
        &self,
        channel: &mut AgentChannel,
        heard: &Heard,
    ) -> Result<(), ChannelError> {
        match heard {
            Heard::Command(command) => self.reply(channel, command).await,
            Heard::Read(read) => self.reply_read(channel, read).await,
        }
    }

    /// Answers the hub's `read` on `channel`, when the machine has an
    /// answer.
    async fn reply_read(
        &self,
        channel: &mut AgentChannel,
        read: &ReadRequest,
    ) -> Result<(), ChannelError> {
        let hub_key = *channel.hub_key();
        match self.answer_read(&hub_key, read).await {
            Some(answer) => channel.send_read_result(read.id, &answer).await,
            None => Ok(()),
        }
    }

    /// Answers `command` on `channel`, when the machine has an answer,
    /// after each command the channel dropped to make room for it.
    pub async fn reply(
        &self,
        channel: &mut AgentChannel,
        command: &ReceivedCommand,
    ) -> Result<(), ChannelError> {
        channel.answer_dropped().await?;
        let hub_key = *channel.hub_key();
        match self.answer(&hub_key, command).await {
            Some(answer) => {
                channel
                    .send_command_result(command.request.id, &answer)
                    .await
            }
            None => Ok(()),
        }
    }

    /// The machine's pin as it is now; none without one that can be read.
    pub(crate) async fn pin(&self) -> Option<HubPin> {
        self.identity.pin().await.ok().flatten()
    }

    /// Whether the machine's pin, as it is now, consents to the commands of
    /// the hub of `hub_key`: not without a pin, nor when the pin can't be
    /// read, names another hub or keeps consent to another. So a hub the
    /// machine left, whose connection is still held, commands nothing
    /// under the consent to the one it pins now.
    async fn allowed(&self, hub_key: &PublicKey) -> bool {
        match self.identity.pin().await {
            Ok(Some(pin)) => pin.consents_to_commands_of(hub_key),
            Ok(None) => false,
            Err(error) => {
                log::warn!("the pin couldn't be read for the hub's commands: {error:?}");
                false
            }
        }
    }

    /// A backup of `plan` the hub's session `asked_by` asked for at `now`:
    /// the plan's run already going, or a new one within the hub's limits.
    async fn run(
        &self,
        plan: &PlanId,
        asked_by: Option<SessionTag>,
        now: Timestamp,
    ) -> Option<CommandAnswer> {
        if let Some(going) = self.runs.going(plan).await {
            return Some(CommandAnswer::Started(going));
        }
        let runs = self
            .ledger
            .runs()
            .await
            .inspect_err(|error| log::error!("the hub's runs couldn't be read: {error}"))
            .ok()?;
        if let Err(again) = hub_run_admitted(&runs, plan, now) {
            return Some(rate_limited(Some(again)));
        }
        // The answer means the backup is admitted and queued: its start,
        // which reads its repository's secrets and can take minutes, runs
        // on a task of its own, so the connection keeps beating and
        // answers within the hub's wait (decision 176).
        Some(match self.runs.queue(plan, asked_by).await {
            Ok(operation) => {
                let run = HubRun {
                    plan: plan.clone(),
                    at: now,
                };
                if let Err(error) = self.ledger.ran(&run).await {
                    log::error!("the hub's run couldn't be kept: {error}");
                }
                CommandAnswer::Started(operation)
            }
            Err(HubRunRefused::UnknownPlan) => refused(ErrorCode::PlanUnknown),
            Err(HubRunRefused::RunWaiting) => refused(ErrorCode::PlanRunWaiting),
            Err(HubRunRefused::KeyFilesNotLeftOut) => refused(ErrorCode::KeyFilesNotLeftOut),
            Err(HubRunRefused::Refused) => refused(ErrorCode::MachineRunRefused),
        })
    }
}

fn refused(code: ErrorCode) -> CommandAnswer {
    CommandAnswer::Refused {
        code,
        retry_at: None,
    }
}

fn rate_limited(retry_at: Option<Timestamp>) -> CommandAnswer {
    CommandAnswer::Refused {
        code: ErrorCode::CommandRateLimited,
        retry_at,
    }
}

#[cfg(test)]
mod tests;
