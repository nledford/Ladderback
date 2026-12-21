//! What a page is told when an operation starts and when it ends (technical
//! design §4.4).
//!
//! The run that records an operation tells of each once the log has it: its
//! start after the write that says it is running, its end after its last
//! write, so a page that reads the history on the news finds it there. The
//! engine's own start and end are no news: only the run knows when the log
//! has them.

use api::{
    ErrorCode, ErrorDto, IndexFinding, MsgArg, PackFinding, Topic, UiEvent, WarningCode,
    WarningCount,
};
use domain::execution::refusal::SettingRefusal;
use domain::execution::{
    FailureReason, HookEnd, HookPlace, Operation, OperationKind, OperationStatus, TurnRefusal,
    Warning, WarningKind,
};
use domain::{OperationId, RepositoryId, Timestamp};

use crate::ports::{EventBus, HookPhase};

/// The wire name of `kind`.
pub fn kind_name(kind: OperationKind) -> &'static str {
    match kind {
        OperationKind::Fake => "fake",
        OperationKind::Identify => "identify",
        OperationKind::Init => "init",
        OperationKind::Backup => "backup",
        OperationKind::Forget => "forget",
        OperationKind::Adopt => "adopt",
        OperationKind::Prune => "prune",
        OperationKind::Check => "check",
        OperationKind::Ls => "ls",
        OperationKind::Restore => "restore",
        OperationKind::Download => "download",
    }
}

/// The news that `operation` is queued in the history: its ID, kind, plan or
/// repository alias, and when it was queued. `None` for an operation that is
/// not queued.
pub fn queued_of(operation: &Operation) -> Option<UiEvent> {
    if *operation.status() != OperationStatus::Queued {
        return None;
    }
    Some(UiEvent::OperationQueued {
        operation: operation.id().as_uuid().hyphenated().to_string(),
        kind: kind_name(operation.kind()).to_owned(),
        plan: operation
            .target()
            .plan
            .as_ref()
            .map(|plan| plan.as_str().to_owned()),
        repository: operation
            .repository_alias()
            .map(|alias| alias.as_str().to_owned()),
        queued_at: operation.queued_at().to_string(),
    })
}

/// Tells `events`, when a run has a bus, that `operation` was queued, once the
/// history has the queued row.
pub(crate) async fn announce_queued(events: Option<&dyn EventBus>, operation: &Operation) {
    if let Some(events) = events
        && let Some(news) = queued_of(operation)
    {
        events.publish(news).await;
    }
}

/// Tells `events`, when anything listens, that the status facts in `topics`
/// changed, with one hint naming them (decision 251).
pub(crate) async fn announce_topics(events: Option<&dyn EventBus>, topics: &[Topic]) {
    if let Some(events) = events
        && !topics.is_empty()
    {
        events
            .publish(UiEvent::Changed {
                topics: topics.to_vec(),
            })
            .await;
    }
}

/// The news that `operation` started: what is running, on which repository,
/// and when it started, as the log has it. `opened` is the repository the
/// engine says it opened, for a job that knew no ID when it was made (a
/// first job, decision 57). `None` for an operation that is not running.
pub fn start_of(operation: &Operation, opened: Option<&RepositoryId>) -> Option<UiEvent> {
    if *operation.status() != OperationStatus::Running {
        return None;
    }
    Some(UiEvent::OperationStarted {
        operation: operation.id().as_uuid().hyphenated().to_string(),
        repository: operation
            .target()
            .repository
            .as_ref()
            .or(opened)
            .map(|id| id.as_str().to_owned()),
        started_at: operation.started_at()?.to_string(),
    })
}

/// Tells `events`, when a run has a bus, that `operation` started, as
/// [`start_of`] has it. A run calls it once, after the write that says the
/// operation is running: whether the log took that write, refused it or was
/// given up on after [`SAVE_BOUND`](crate::log_write::SAVE_BOUND), the news
/// goes out.
pub(crate) async fn announce_start(
    events: Option<&dyn EventBus>,
    operation: &Operation,
    opened: Option<&RepositoryId>,
) {
    if let Some(events) = events
        && let Some(news) = start_of(operation, opened)
    {
        events.publish(news).await;
    }
}

/// The news that `operation` ended: a success, a failure or a cancel, with
/// the time it finished and how many warnings of each code it recorded.
/// `None` for an operation that has not ended.
pub fn end_of(operation: &Operation) -> Option<UiEvent> {
    let finished_at = operation.finished_at()?.to_string();
    let id = operation.id().as_uuid().hyphenated().to_string();
    let warnings = operation
        .warning_counts()
        .iter()
        .map(|&(kind, count)| WarningCount {
            code: warning_code(kind),
            count,
        })
        .collect();
    match operation.status() {
        OperationStatus::Succeeded | OperationStatus::SucceededWithWarnings => {
            Some(UiEvent::OperationSucceeded {
                operation: id,
                finished_at,
                warnings,
            })
        }
        OperationStatus::Failed { reason } => {
            let failure = failure(reason);
            Some(UiEvent::OperationFailed {
                operation: id,
                code: failure.code,
                args: failure.positional(),
                finished_at,
                warnings,
            })
        }
        OperationStatus::Canceled => Some(UiEvent::OperationCanceled {
            operation: id,
            finished_at,
            warnings,
        }),
        OperationStatus::Queued | OperationStatus::Running => None,
    }
}

/// A warning's kind, as the wire names it.
pub fn warning_code(kind: WarningKind) -> WarningCode {
    match kind {
        WarningKind::SourceUnreadable => WarningCode::SourceUnreadable,
        WarningKind::Hook => WarningCode::HookWarning,
        WarningKind::MaintenancePartial => WarningCode::MaintenancePartial,
        WarningKind::CheckWarning => WarningCode::CheckWarning,
        WarningKind::CheckError => WarningCode::CheckError,
        WarningKind::CheckPacksUnindexed => WarningCode::CheckPacksUnindexed,
        WarningKind::CheckIndexMismatch => WarningCode::CheckIndexMismatch,
        WarningKind::CheckPackTimeUnset => WarningCode::CheckPackTimeUnset,
        WarningKind::RepositoryIndexIncomplete => WarningCode::RepositoryIndexIncomplete,
        WarningKind::RepositoryDataAwaitingRecovery => WarningCode::RepositoryDataAwaitingRecovery,
        WarningKind::OtherHosts => WarningCode::MaintenanceOtherHosts,
        WarningKind::ResticLocksUnchecked => WarningCode::MaintenanceResticLocksUnchecked,
        WarningKind::LocationSkipped => WarningCode::LocationSkipped,
        WarningKind::SecretFileReadable => WarningCode::SecretFileReadable,
        WarningKind::SecretFileWritable => WarningCode::SecretFileWritable,
        WarningKind::FullDiskAccessMissing => WarningCode::FullDiskAccessMissing,
        WarningKind::DatabaseCopyNotTaken => WarningCode::DatabaseCopyNotTaken,
        WarningKind::ParentDataReread => WarningCode::ParentDataReread,
        WarningKind::PriorityNotLowered => WarningCode::PriorityNotLowered,
        WarningKind::Other => WarningCode::Unknown,
    }
}

/// The arguments a warning's message takes, as a page gets them: the path
/// and mode of a secret file others can read or change (#386, #1137), the
/// facts of a check's finding that Ladderback words (#2180), otherwise the
/// item the warning names, if any.
pub fn warning_args(warning: &Warning) -> Vec<MsgArg> {
    match warning.kind {
        WarningKind::CheckPacksUnindexed
        | WarningKind::CheckIndexMismatch
        | WarningKind::CheckPackTimeUnset => {
            PackFinding::parse(warning_code(warning.kind), &warning.detail)
                .map_or_default(|finding| finding.args().into_iter().map(|(_, arg)| arg).collect())
        }
        WarningKind::RepositoryIndexIncomplete | WarningKind::RepositoryDataAwaitingRecovery => {
            IndexFinding::parse(warning_code(warning.kind), &warning.detail)
                .map_or_default(|finding| finding.args().into_iter().map(|(_, arg)| arg).collect())
        }
        WarningKind::ParentDataReread => warning
            .detail
            .parse()
            .map_or_default(|count| vec![MsgArg::Count(count)]),
        WarningKind::SecretFileReadable
        | WarningKind::SecretFileWritable
        | WarningKind::PriorityNotLowered => warning
            .item
            .iter()
            .cloned()
            .chain([warning.detail.clone()])
            .map(MsgArg::Text)
            .collect(),
        _ => warning
            .item
            .as_ref()
            .map_or_default(|item| vec![MsgArg::Text(item.clone())]),
    }
}

/// `warning` as a page, a program or an MCP client reads it in an
/// operation's detail. A check's finding in rustic's words keeps them
/// without any advice to run a command, which a check recorded before
/// #2180 still holds in the log (I5).
pub fn warning_dto(warning: &Warning) -> api::OperationWarningDto {
    let detail = match warning.kind {
        WarningKind::CheckWarning | WarningKind::CheckError => api::without_advice(&warning.detail),
        _ => warning.detail.clone(),
    };
    api::OperationWarningDto {
        code: warning_code(warning.kind),
        item: warning.item.clone(),
        during: warning.during.clone(),
        detail,
    }
}

/// The news that `operation` met `warning`, as a page is told of it while
/// the operation runs.
pub(crate) fn operation_warning(operation: OperationId, warning: &Warning) -> UiEvent {
    UiEvent::OperationWarning {
        operation: operation.as_uuid().hyphenated().to_string(),
        code: warning_code(warning.kind),
        args: warning_args(warning),
    }
}

/// Tells `events`, when a run has a bus, how `operation` ended, as
/// [`end_of`] has it. A run calls it once, after its last write to the log:
/// whether the log took that write, refused it or was given up on after
/// [`SAVE_BOUND`](crate::log_write::SAVE_BOUND), the news goes out.
pub(crate) async fn announce_end(events: Option<&dyn EventBus>, operation: &Operation) {
    if let Some(events) = events
        && let Some(news) = end_of(operation)
    {
        events.publish(news).await;
    }
}

/// The news that startup recovery ended `operation`, which the log showed
/// as running, as failed with [`FailureReason::DaemonStopped`]: its time is
/// `at`, when the start ended it, since when it stopped is unknown and the
/// log keeps no finish time for it (decision 40).
pub fn daemon_stopped(operation: OperationId, at: Timestamp) -> UiEvent {
    let failure = failure(&FailureReason::DaemonStopped);
    UiEvent::OperationFailed {
        operation: operation.as_uuid().hyphenated().to_string(),
        code: failure.code,
        args: failure.positional(),
        finished_at: at.to_string(),
        warnings: Vec::new(),
    }
}

/// The news that a hook of `phase` around `operation` failed where its
/// `on-failure` said to go on: the phase and, when it exited, its status, as
/// the warning's message takes them, and nothing the hook wrote.
pub(crate) fn hook_warning(
    operation: OperationId,
    phase: HookPhase,
    exit_code: Option<i32>,
) -> UiEvent {
    UiEvent::OperationWarning {
        operation: operation.as_uuid().hyphenated().to_string(),
        code: WarningCode::HookWarning,
        args: std::iter::once(phase.as_env().to_owned())
            .chain(exit_code.map(|code| code.to_string()))
            .map(MsgArg::Text)
            .collect(),
    }
}

/// Why an operation failed, as a page shows it: the code, the arguments its
/// message takes, by name, and the engine's own words as the detail, which
/// the engine masked of every secret of the job (I4). A run refused for a
/// setting is shown as its refusal is ([`refused`]), with what a platform or
/// a command said as the detail, masked of the repository's secrets.
pub fn failure(reason: &FailureReason) -> ErrorDto {
    use FailureReason as F;
    let said = |detail: &str| Some(detail.to_owned());
    match reason {
        F::EngineUnavailable { detail } | F::JobRejected { detail } => {
            ErrorDto::new(ErrorCode::EngineUnavailable, [], said(detail))
        }
        F::EngineFailed { detail } => ErrorDto::new(ErrorCode::OperationFailed, [], said(detail)),
        F::HookFailed { hook, ended } => {
            ErrorDto::new(ErrorCode::HookFailed, hook_failed_args(*hook, *ended), None)
        }
        F::EngineExited { exit_code } => ErrorDto::new(
            ErrorCode::EngineExited,
            exit_code.map(|code| ("exit_code", MsgArg::Text(code.to_string()))),
            None,
        ),
        F::ProtocolViolated { transition } => ErrorDto::new(
            ErrorCode::ProtocolViolated,
            [("transition", MsgArg::Text(format!("{transition:?}")))],
            None,
        ),
        F::DeadlinePassed => ErrorDto::new(ErrorCode::DeadlinePassed, [], None),
        F::RestoreTargetUnwritable => ErrorDto::new(ErrorCode::RestoreTargetUnwritable, [], None),
        F::IndexIncomplete { detail } => {
            ErrorDto::new(ErrorCode::RepositoryIndexIncomplete, [], said(detail))
        }
        F::DataAwaitingRecovery { detail } => {
            ErrorDto::new(ErrorCode::RepositoryDataAwaitingRecovery, [], said(detail))
        }
        F::PruneRefusedDamaged { detail } => {
            ErrorDto::new(ErrorCode::PruneRefusedRepositoryDamaged, [], said(detail))
        }
        F::PruneRefusedPackMissing { what, pack, detail } => ErrorDto::new(
            ErrorCode::PruneRefusedPackMissing,
            [
                ("what", MsgArg::Text(what.code().to_owned())),
                ("pack", MsgArg::Text(pack.clone())),
            ],
            said(detail),
        ),
        F::EngineStartTimedOut => ErrorDto::new(ErrorCode::EngineStartTimedOut, [], None),
        F::EngineExitTimedOut => ErrorDto::new(ErrorCode::EngineExitTimedOut, [], None),
        F::RepositoryExists => ErrorDto::new(ErrorCode::RepositoryExists, [], None),
        F::RepositoryReplaced => ErrorDto::new(ErrorCode::RepositoryReplaced, [], None),
        F::RepositoryNotFound => ErrorDto::new(ErrorCode::RepositoryNotFound, [], None),
        F::RepositoryConfigNotFound { detail } => {
            ErrorDto::new(ErrorCode::RepositoryConfigNotFound, [], said(detail))
        }
        F::CredentialsRefused { half } => ErrorDto::new(
            ErrorCode::CredentialsRefused,
            half.map(|half| ("half", MsgArg::Text(half.code().to_owned()))),
            None,
        ),
        F::SecretsTooLargeToMask { field, limit } => ErrorDto::new(
            ErrorCode::SecretsTooLargeToMask,
            std::iter::once((
                "limit",
                MsgArg::Bytes(u64::try_from(*limit).unwrap_or(u64::MAX)),
            ))
            .chain(
                field
                    .as_deref()
                    .map(|field| ("field", MsgArg::Text(field.to_owned()))),
            ),
            None,
        ),
        F::DaemonStopped => ErrorDto::new(ErrorCode::DaemonStopped, [], None),
        F::DaemonShutDown => ErrorDto::new(ErrorCode::DaemonShutDown, [], None),
        F::Superseded => ErrorDto::new(ErrorCode::Superseded, [], None),
        F::PlanRemoved => ErrorDto::new(ErrorCode::PlanRemoved, [], None),
        F::PlanMoved => ErrorDto::new(ErrorCode::PlanMoved, [], None),
        F::OwedRunMissed => ErrorDto::new(ErrorCode::OwedRunMissed, [], None),
        F::ConfigUnusable => ErrorDto::new(ErrorCode::ConfigUnusable, [], None),
        F::KeyFilesNotLeftOut => ErrorDto::new(ErrorCode::KeyFilesNotLeftOut, [], None),
        F::NoLocationUsable => ErrorDto::new(ErrorCode::NoLocationUsable, [], None),
        F::NoLocationRuleHolds => ErrorDto::new(ErrorCode::NoLocationRuleHolds, [], None),
        F::PasswordNotAccepted => ErrorDto::new(ErrorCode::PasswordNotAccepted, [], None),
        F::SecretRefused { field, refusal } => {
            let (code, args, detail) = refused(field, refusal);
            ErrorDto::new(code, args, detail)
        }
        F::LeaseLapsed => ErrorDto::new(ErrorCode::MaintenanceLeaseLapsed, [], None),
        F::DeletionUnmarked => ErrorDto::new(ErrorCode::MaintenanceDeletionUnmarked, [], None),
        F::DeletionUnheld { detail } => {
            ErrorDto::new(ErrorCode::MaintenanceDeletionUnheld, [], said(detail))
        }
        F::PairingUnderway => ErrorDto::new(ErrorCode::MaintenancePairingUnderway, [], None),
        F::HubLeaseLapsed => ErrorDto::new(ErrorCode::MaintenanceHubLeaseLapsed, [], None),
        F::DeletionUnanswered => ErrorDto::new(ErrorCode::MaintenanceDeletionUnanswered, [], None),
        F::TurnRefused(refusal) => {
            let (code, args) = turn_refused(refusal);
            ErrorDto::new(code, args, None)
        }
    }
}

/// A waiting maintenance run's refused turn as a start refused for the same
/// reason is told (decision 75, point 8): the refusal's code, with the
/// repository's alias or the operation that held it.
pub fn turn_refused(refusal: &TurnRefusal) -> (ErrorCode, Vec<(&'static str, MsgArg)>) {
    let alias = |code, alias: &domain::RepositoryAlias| {
        (
            code,
            vec![("alias", MsgArg::Text(alias.as_str().to_owned()))],
        )
    };
    match refusal {
        TurnRefusal::RepositoryUnknown { alias: name } => alias(ErrorCode::RepositoryUnknown, name),
        TurnRefusal::NotOwner { alias: name } => alias(ErrorCode::MaintenanceNotOwner, name),
        TurnRefusal::NoLease { alias: name } => alias(ErrorCode::MaintenanceNoLease, name),
        TurnRefusal::RecoveryHold { alias: name } => {
            alias(ErrorCode::MaintenanceRecoveryHold, name)
        }
        TurnRefusal::RecoveryHoldUnreadable { alias: name } => {
            alias(ErrorCode::MaintenanceRecoveryHoldUnreadable, name)
        }
        TurnRefusal::HoldAfterLeavingUnreadable { alias: name } => {
            alias(ErrorCode::MaintenanceHoldAfterLeavingUnreadable, name)
        }
        TurnRefusal::HeldByMachine {
            alias: name,
            machine,
        } => (
            ErrorCode::MaintenanceHeldByMachine,
            vec![
                ("alias", MsgArg::Text(name.as_str().to_owned())),
                ("machine", MsgArg::Text(machine.clone())),
            ],
        ),
        TurnRefusal::HeldByRemovedMachine { alias: name } => {
            alias(ErrorCode::MaintenanceHeldByRemovedMachine, name)
        }
        TurnRefusal::HubStarting {
            alias: name,
            count,
            machines,
        } => (
            ErrorCode::MaintenanceHubStarting,
            vec![
                ("alias", MsgArg::Text(name.as_str().to_owned())),
                ("count", MsgArg::Count(*count)),
                ("machines", MsgArg::Text(machines.clone())),
            ],
        ),
        TurnRefusal::HubRecovering { alias: name } => {
            alias(ErrorCode::MaintenanceHubRecovering, name)
        }
        TurnRefusal::HeldAfterLeaving { alias: name, until } => (
            ErrorCode::MaintenanceHeldAfterLeaving,
            vec![
                ("alias", MsgArg::Text(name.as_str().to_owned())),
                (
                    "until",
                    MsgArg::Timestamp {
                        utc_ms: until.as_millisecond(),
                        zone: None,
                    },
                ),
            ],
        ),
        TurnRefusal::HubForked { alias: name } => alias(ErrorCode::MaintenanceHubForked, name),
        TurnRefusal::HeldForMachineThatLeft {
            alias: name,
            machine,
            until,
        } => {
            let mut args = vec![("alias", MsgArg::Text(name.as_str().to_owned()))];
            if let Some(machine) = machine {
                args.push(("machine", MsgArg::Text(machine.clone())));
            }
            args.push((
                "until",
                MsgArg::Timestamp {
                    utc_ms: until.as_millisecond(),
                    zone: None,
                },
            ));
            (ErrorCode::MaintenanceHeldForMachineThatLeft, args)
        }
        TurnRefusal::PruneHeld { alias: name } => alias(ErrorCode::MaintenancePruneHeld, name),
        TurnRefusal::ResticActive { alias: name } => {
            alias(ErrorCode::MaintenanceResticActive, name)
        }
        TurnRefusal::Busy { running } => (
            ErrorCode::MaintenanceBusy,
            vec![(
                "operation",
                MsgArg::Text(running.as_uuid().hyphenated().to_string()),
            )],
        ),
    }
}

/// The arguments of a before-hook's failure, in the order its code declares
/// them: the level whose list holds the hook, its place in that list, how it
/// ended and, for an exit, its status. A failure an earlier version kept
/// lacks the hook, and may lack how it ended; what the hook wrote is never
/// one of them (#480, #853).
pub fn hook_failed_args(
    hook: Option<HookPlace>,
    ended: Option<HookEnd>,
) -> Vec<(&'static str, MsgArg)> {
    let text = |name, value: String| (name, MsgArg::Text(value));
    hook.into_iter()
        .flat_map(|hook| {
            [
                text("level", hook.level.code().to_owned()),
                text("position", hook.position.to_string()),
            ]
        })
        .chain(ended.into_iter().flat_map(|ended| {
            std::iter::once(text("ended", ended.code().to_owned())).chain(
                ended
                    .exit_code()
                    .map(|code| text("exit_code", code.to_string())),
            )
        }))
        .collect()
}

/// A run's refusal as a request to start it is answered and as a page shows
/// it: the code, the arguments its message takes, by name, in the order the
/// code declares them, and what a platform or a command said, as `detail`.
/// Every text was masked of the repository's secrets before it was kept
/// (I4).
pub fn refused(
    field: &str,
    refusal: &SettingRefusal,
) -> (ErrorCode, Vec<(&'static str, MsgArg)>, Option<String>) {
    use SettingRefusal as R;
    let text = |text: &str| MsgArg::Text(text.to_owned());
    let at = ("field", text(field));
    let from = |source: &str| vec![at.clone(), ("source", text(source))];
    let with = |mut args: Vec<(&'static str, MsgArg)>, arg| {
        args.push(arg);
        args
    };
    match refusal {
        R::SecretMissing { source } => (ErrorCode::SecretMissing, from(source), None),
        R::SecretUnreadable { source, detail } => {
            (ErrorCode::SecretUnreadable, from(source), detail.clone())
        }
        R::SecretKeyringUnavailable { source, detail } => (
            ErrorCode::SecretKeyringUnavailable,
            from(source),
            detail.clone(),
        ),
        R::SecretKeyringLocked { source, detail } => {
            (ErrorCode::SecretKeyringLocked, from(source), detail.clone())
        }
        R::SecretNotText { source } => (ErrorCode::SecretNotText, from(source), None),
        R::SecretTooLarge { source, limit } => (
            ErrorCode::SecretTooLarge,
            with(from(source), ("limit", MsgArg::Bytes(*limit))),
            None,
        ),
        R::SecretCommandFailed { source, detail } => {
            (ErrorCode::SecretCommandFailed, from(source), detail.clone())
        }
        R::SecretCommandTimedOut { source, seconds } => (
            ErrorCode::SecretCommandTimedOut,
            with(from(source), ("seconds", MsgArg::Count(*seconds))),
            None,
        ),
        R::SecretCommandGuardNotReady { source, seconds } => (
            ErrorCode::SecretCommandGuardNotReady,
            with(from(source), ("seconds", MsgArg::Count(*seconds))),
            None,
        ),
        R::SecretKeyringTimedOut { source, seconds } => (
            ErrorCode::SecretKeyringTimedOut,
            with(from(source), ("seconds", MsgArg::Count(*seconds))),
            None,
        ),
        R::SecretFileTimedOut { source, seconds } => (
            ErrorCode::SecretFileTimedOut,
            with(from(source), ("seconds", MsgArg::Count(*seconds))),
            None,
        ),
        R::SecretCommandOutputOpen { source } => {
            (ErrorCode::SecretCommandOutputOpen, from(source), None)
        }
        R::SecretInProcessArguments => (ErrorCode::SecretInProcessArguments, vec![at], None),
        R::SecretExpansionTooLong { limit } => (
            ErrorCode::SecretExpansionTooLong,
            vec![at, ("limit", MsgArg::Bytes(*limit))],
            None,
        ),
        R::LocationTooManyCredentials => (ErrorCode::LocationTooManyCredentials, vec![at], None),
        R::RepositoryPathRelative => (ErrorCode::RepositoryPathRelative, vec![at], None),
        R::TemplateInvalid { at: place } => (
            ErrorCode::TemplateInvalid,
            std::iter::once(at)
                .chain(place.map(|place| ("at", MsgArg::Text(place.to_string()))))
                .collect(),
            None,
        ),
    }
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU32;

    use domain::execution::{
        FailureReason, HookEnd, HookLevel, HookPlace, Operation, OperationKind, OperationStatus,
        PackFault, RepositoryHalf, Target, Transition, Trigger, Warning, WarningKind,
    };
    use domain::{OperationId, Timestamp, Uuid};

    use super::*;

    const ID: &str = "00000000-0000-0000-0000-000000000001";

    /// A turn refused while a machine that left its previous hub is held
    /// after leaving names the repository, the machine when the hub knows
    /// its hostname, and when the hold ends (#2078).
    #[test]
    fn a_turn_refused_for_a_machine_held_after_leaving_names_it_and_the_end() {
        let alias = domain::RepositoryAlias::parse("nas").unwrap();
        let until = Timestamp::from_millisecond(1_800_000_000_123).unwrap();
        let at = MsgArg::Timestamp {
            utc_ms: 1_800_000_000_123,
            zone: None,
        };
        for (machine, named) in [(Some("laptop".to_owned()), true), (None, false)] {
            let (code, args) = turn_refused(&TurnRefusal::HeldForMachineThatLeft {
                alias: alias.clone(),
                machine,
                until,
            });
            assert_eq!(
                serde_json::to_value(code).unwrap(),
                "maintenance-held-for-machine-that-left"
            );
            assert!(
                args.contains(&("alias", MsgArg::Text("nas".to_owned()))),
                "{args:?}"
            );
            assert!(args.contains(&("until", at.clone())), "{args:?}");
            assert_eq!(
                args.contains(&("machine", MsgArg::Text("laptop".to_owned()))),
                named,
                "{args:?}"
            );
            assert_eq!(args.len(), if named { 3 } else { 2 }, "{args:?}");
        }
    }

    fn t(seconds: i64) -> Timestamp {
        Timestamp::from_second(1_800_000_000 + seconds).expect("the demo time is valid")
    }

    fn queued() -> Operation {
        Operation::queue(
            OperationId::from_uuid(Uuid::from_u128(1)),
            OperationKind::Backup,
            Trigger::Manual,
            Target::default(),
            t(0),
        )
    }

    fn running() -> Operation {
        let mut operation = queued();
        operation.start(t(1)).expect("a queued operation starts");
        operation
    }

    #[test]
    fn queued_news_names_its_kind_plan_or_repository_and_no_other_status() {
        let plan = domain::PlanId::parse("home").unwrap();
        let alias = domain::RepositoryAlias::parse("nas").unwrap();
        let operation = Operation::queue(
            OperationId::from_uuid(Uuid::from_u128(1)),
            OperationKind::Backup,
            Trigger::Manual,
            Target {
                plan: Some(plan),
                repository: None,
            },
            t(0),
        )
        .with_repository_alias(alias);
        assert_eq!(
            queued_of(&operation),
            Some(UiEvent::OperationQueued {
                operation: ID.to_owned(),
                kind: "backup".to_owned(),
                plan: Some("home".to_owned()),
                repository: Some("nas".to_owned()),
                queued_at: t(0).to_string(),
            })
        );
        let mut started = operation;
        started.start(t(1)).expect("a queued operation starts");
        assert_eq!(queued_of(&started), None);
    }

    #[test]
    fn kind_names_cover_every_operation_kind() {
        for (kind, name) in [
            (OperationKind::Fake, "fake"),
            (OperationKind::Identify, "identify"),
            (OperationKind::Init, "init"),
            (OperationKind::Backup, "backup"),
            (OperationKind::Forget, "forget"),
            (OperationKind::Adopt, "adopt"),
            (OperationKind::Prune, "prune"),
            (OperationKind::Check, "check"),
            (OperationKind::Ls, "ls"),
            (OperationKind::Restore, "restore"),
            (OperationKind::Download, "download"),
        ] {
            assert_eq!(kind_name(kind), name, "{kind:?}");
        }
    }

    #[tokio::test]
    async fn announcing_no_topics_publishes_nothing() {
        use std::sync::Arc;

        use crate::event_bus::BroadcastEventBus;
        use crate::ports::EventBus as _;
        use futures::{FutureExt, StreamExt};

        let bus = Arc::new(BroadcastEventBus::new());
        let mut heard = bus.subscribe().await;
        announce_topics(Some(bus.as_ref()), &[]).await;
        assert_eq!(heard.next().now_or_never().flatten(), None);
        announce_topics(Some(bus.as_ref()), &[Topic::Plans]).await;
        assert_eq!(
            heard.next().now_or_never().flatten(),
            Some(UiEvent::Changed {
                topics: vec![Topic::Plans],
            })
        );
    }

    fn warning() -> Warning {
        Warning {
            kind: WarningKind::SourceUnreadable,
            item: Some("/home/demo/secret".to_owned()),
            during: "backup".to_owned(),
            detail: "permission denied".to_owned(),
        }
    }

    #[test]
    fn a_success_is_announced_with_the_time_it_finished() {
        let mut operation = running();
        operation.succeed(t(60)).expect("a running operation ends");
        assert_eq!(
            end_of(&operation),
            Some(UiEvent::OperationSucceeded {
                operation: ID.to_owned(),
                finished_at: t(60).to_string(),
                warnings: Vec::new(),
            })
        );
    }

    /// A success with warnings is announced as a success, with how many
    /// warnings of each code it recorded (decision 187).
    #[test]
    fn a_success_with_warnings_is_announced_as_a_success() {
        let mut operation = running();
        for _ in 0..2 {
            operation
                .record_warning(warning())
                .expect("a running operation takes a warning");
        }
        operation.succeed(t(60)).expect("a running operation ends");
        assert_eq!(operation.status(), &OperationStatus::SucceededWithWarnings);
        assert_eq!(
            end_of(&operation),
            Some(UiEvent::OperationSucceeded {
                operation: ID.to_owned(),
                finished_at: t(60).to_string(),
                warnings: vec![WarningCount {
                    code: WarningCode::SourceUnreadable,
                    count: 2,
                }],
            })
        );
    }

    /// Each kind of warning goes on the wire under the code the log keeps
    /// it by, so a page, a notification and a hub name it alike.
    #[test]
    fn each_warning_kind_goes_on_the_wire_under_its_stored_code() {
        for kind in [
            WarningKind::SourceUnreadable,
            WarningKind::Hook,
            WarningKind::MaintenancePartial,
            WarningKind::CheckWarning,
            WarningKind::CheckError,
            WarningKind::CheckPacksUnindexed,
            WarningKind::CheckIndexMismatch,
            WarningKind::CheckPackTimeUnset,
            WarningKind::RepositoryIndexIncomplete,
            WarningKind::RepositoryDataAwaitingRecovery,
            WarningKind::OtherHosts,
            WarningKind::LocationSkipped,
            WarningKind::SecretFileReadable,
            WarningKind::SecretFileWritable,
            WarningKind::FullDiskAccessMissing,
            WarningKind::DatabaseCopyNotTaken,
            WarningKind::ParentDataReread,
            WarningKind::PriorityNotLowered,
            WarningKind::Other,
        ] {
            assert_eq!(
                serde_json::to_value(warning_code(kind)).ok(),
                Some(serde_json::Value::String(kind.code().to_owned())),
                "{kind:?}"
            );
        }
    }

    /// A page reads a warning's message from its arguments: the path and
    /// mode of a secret file, the part and reason of a priority not
    /// lowered, otherwise the item named, if any (#386, #2064).
    #[test]
    fn a_warnings_arguments_are_what_its_message_reads() {
        let warning = |kind, item: Option<&str>, detail: &str| Warning {
            kind,
            item: item.map(str::to_owned),
            during: "hook".to_owned(),
            detail: detail.to_owned(),
        };
        let text = |s: &str| MsgArg::Text(s.to_owned());
        assert_eq!(
            warning_args(&warning(
                WarningKind::PriorityNotLowered,
                Some("cpu"),
                "tool-missing"
            )),
            [text("cpu"), text("tool-missing")]
        );
        assert_eq!(
            warning_args(&warning(
                WarningKind::SecretFileReadable,
                Some("/home/demo/key"),
                "0644"
            )),
            [text("/home/demo/key"), text("0644")]
        );
        assert_eq!(
            warning_args(&warning(
                WarningKind::SourceUnreadable,
                Some("/home/demo/locked"),
                "denied"
            )),
            [text("/home/demo/locked")]
        );
        assert_eq!(
            warning_args(&warning(WarningKind::Hook, None, "exit 3")),
            []
        );
        assert_eq!(
            warning_args(&warning(WarningKind::CheckPacksUnindexed, None, "40")),
            [MsgArg::Count(40)]
        );
        assert_eq!(
            warning_args(&warning(WarningKind::ParentDataReread, None, "3")),
            [MsgArg::Count(3)]
        );
        assert_eq!(
            warning_args(&warning(
                WarningKind::CheckIndexMismatch,
                None,
                "hot-size none 5ca1ab1e 4096 5000"
            )),
            [
                text("hot-size"),
                text("none"),
                text("5ca1ab1e"),
                MsgArg::Count(4096),
                MsgArg::Count(5000)
            ]
        );
        assert_eq!(
            warning_args(&warning(
                WarningKind::CheckIndexMismatch,
                None,
                "missing delete 5ca1ab1e 4096"
            )),
            [
                text("missing"),
                text("delete"),
                text("5ca1ab1e"),
                MsgArg::Count(4096),
                MsgArg::Count(0)
            ]
        );
        assert_eq!(
            warning_args(&warning(WarningKind::CheckPackTimeUnset, None, "5ca1ab1e")),
            [text("5ca1ab1e")]
        );
        // Data the index doesn't list gives its count, never rustic's words,
        // which can name a file.
        assert_eq!(
            warning_args(&warning(
                WarningKind::RepositoryIndexIncomplete,
                None,
                "2: dir \"/home/demo/x\" subtree blob 5ca1ab1e is missing in index"
            )),
            [MsgArg::Count(2)]
        );
        assert_eq!(
            warning_args(&warning(
                WarningKind::RepositoryDataAwaitingRecovery,
                None,
                "7:"
            )),
            [MsgArg::Count(7)]
        );
        assert_eq!(
            warning_args(&warning(
                WarningKind::RepositoryIndexIncomplete,
                None,
                "***: x"
            )),
            []
        );
        // A stored detail that isn't the facts gives no arguments to misread.
        assert_eq!(
            warning_args(&warning(
                WarningKind::CheckIndexMismatch,
                None,
                "missing none *** 4096"
            )),
            []
        );
    }

    /// A check recorded before #2180 kept rustic's advice to run `rustic
    /// repair index` in its log; an operation's detail never hands it on
    /// (I5), and leaves another warning's words as they are.
    #[test]
    fn an_operations_detail_leaves_out_rustics_advice_a_stored_finding_holds() {
        let stored = |kind, detail: &str| Warning {
            kind,
            item: None,
            during: "check".to_owned(),
            detail: detail.to_owned(),
        };
        let old = "pack abababab not referenced in index. Can be a parallel backup job. To repair: 'rustic repair index'.";
        for kind in [WarningKind::CheckWarning, WarningKind::CheckError] {
            assert_eq!(
                warning_dto(&stored(kind, old)),
                api::OperationWarningDto {
                    code: warning_code(kind),
                    item: None,
                    during: "check".to_owned(),
                    detail: "pack abababab not referenced in index. Can be a parallel backup job."
                        .to_owned(),
                }
            );
        }
        let words = "permission denied. To repair: nothing";
        assert_eq!(
            warning_dto(&stored(WarningKind::SourceUnreadable, words)).detail,
            words
        );
    }

    #[test]
    fn a_failure_is_announced_with_its_code_and_the_time_it_finished() {
        let mut operation = running();
        operation
            .fail(
                FailureReason::EngineFailed {
                    detail: "repository not found".to_owned(),
                },
                t(60),
            )
            .expect("a running operation ends");
        assert_eq!(
            end_of(&operation),
            Some(UiEvent::OperationFailed {
                operation: ID.to_owned(),
                code: ErrorCode::OperationFailed,
                args: vec![MsgArg::Text("repository not found".to_owned())],
                finished_at: t(60).to_string(),
                warnings: Vec::new(),
            })
        );
    }

    #[test]
    fn an_operation_that_has_not_ended_is_not_announced() {
        assert_eq!(end_of(&queued()), None);
        assert_eq!(end_of(&running()), None);
    }

    fn repository(digit: &str) -> RepositoryId {
        RepositoryId::parse(&digit.repeat(64)).expect("a repository ID")
    }

    #[test]
    fn a_start_is_announced_with_the_time_the_log_has() {
        assert_eq!(
            start_of(&running(), None),
            Some(UiEvent::OperationStarted {
                operation: ID.to_owned(),
                repository: None,
                started_at: t(1).to_string(),
            })
        );
    }

    #[test]
    fn a_start_names_the_repository_the_job_knew_before_the_one_the_engine_opened() {
        let mut operation = Operation::queue(
            OperationId::from_uuid(Uuid::from_u128(1)),
            OperationKind::Backup,
            Trigger::Manual,
            Target {
                plan: None,
                repository: Some(repository("a")),
            },
            t(0),
        );
        operation.start(t(1)).expect("a queued operation starts");
        let Some(UiEvent::OperationStarted {
            repository: named, ..
        }) = start_of(&operation, Some(&repository("b")))
        else {
            panic!("a running operation is announced");
        };
        assert_eq!(named, Some("a".repeat(64)));
    }

    #[test]
    fn a_first_jobs_start_names_the_repository_the_engine_opened() {
        let Some(UiEvent::OperationStarted {
            repository: named, ..
        }) = start_of(&running(), Some(&repository("b")))
        else {
            panic!("a running operation is announced");
        };
        assert_eq!(named, Some("b".repeat(64)));
    }

    #[test]
    fn only_a_running_operation_is_announced_as_started() {
        assert_eq!(start_of(&queued(), None), None);
        let mut ended = running();
        ended.succeed(t(60)).expect("a running operation ends");
        assert_eq!(start_of(&ended, None), None);
    }

    /// A cancel is announced as the operation's end, so a paired machine
    /// reports it to its hub (§7.2).
    #[test]
    fn a_canceled_operation_is_announced_with_its_time() {
        let mut operation = running();
        operation.cancel(t(5)).expect("a running operation cancels");
        assert_eq!(
            end_of(&operation),
            Some(UiEvent::OperationCanceled {
                operation: operation.id().as_uuid().hyphenated().to_string(),
                finished_at: t(5).to_string(),
                warnings: Vec::new(),
            })
        );
    }

    #[test]
    fn a_refusal_of_the_credentials_names_the_half_its_server_refused() {
        for (half, named) in [(RepositoryHalf::Cold, "cold"), (RepositoryHalf::Hot, "hot")] {
            assert_eq!(
                failure(&FailureReason::CredentialsRefused { half: Some(half) }),
                ErrorDto::new(
                    ErrorCode::CredentialsRefused,
                    [("half", MsgArg::Text(named.to_owned()))],
                    None
                )
            );
        }
    }

    #[test]
    fn no_repository_config_is_shown_with_the_engines_masked_words() {
        let said = "No repository config file found for `local:/media/usb/restic`.";
        assert_eq!(
            failure(&FailureReason::RepositoryConfigNotFound {
                detail: said.to_owned()
            }),
            ErrorDto::new(
                ErrorCode::RepositoryConfigNotFound,
                [],
                Some(said.to_owned())
            )
        );
    }

    #[test]
    fn every_failure_has_the_code_and_arguments_a_page_renders() {
        use ErrorCode as C;
        use FailureReason as F;
        let text = |text: &str| MsgArg::Text(text.to_owned());
        let cases = [
            (
                F::EngineUnavailable {
                    detail: "no such program".to_owned(),
                },
                C::EngineUnavailable,
                vec![text("no such program")],
            ),
            (
                F::JobRejected {
                    detail: "bad job".to_owned(),
                },
                C::EngineUnavailable,
                vec![text("bad job")],
            ),
            (
                F::EngineFailed {
                    detail: "repository not found".to_owned(),
                },
                C::OperationFailed,
                vec![text("repository not found")],
            ),
            (
                F::HookFailed {
                    hook: Some(HookPlace {
                        level: HookLevel::Plan,
                        position: NonZeroU32::new(2).unwrap(),
                    }),
                    ended: Some(HookEnd::Exited { code: 3 }),
                },
                C::HookFailed,
                vec![text("plan"), text("2"), text("exit"), text("3")],
            ),
            (
                F::HookFailed {
                    hook: Some(HookPlace {
                        level: HookLevel::Agent,
                        position: NonZeroU32::new(1).unwrap(),
                    }),
                    ended: Some(HookEnd::Signalled),
                },
                C::HookFailed,
                vec![text("machine"), text("1"), text("signal")],
            ),
            (
                F::HookFailed {
                    hook: None,
                    ended: None,
                },
                C::HookFailed,
                vec![],
            ),
            (
                F::EngineExited { exit_code: Some(3) },
                C::EngineExited,
                vec![text("3")],
            ),
            (F::EngineExited { exit_code: None }, C::EngineExited, vec![]),
            (
                F::ProtocolViolated {
                    transition: Transition::Succeed,
                },
                C::ProtocolViolated,
                vec![text("Succeed")],
            ),
            (F::DeadlinePassed, C::DeadlinePassed, vec![]),
            (
                F::RestoreTargetUnwritable,
                C::RestoreTargetUnwritable,
                vec![],
            ),
            (
                F::IndexIncomplete {
                    detail: "Tree ID `5ca1ab1e` not found in index".to_owned(),
                },
                C::RepositoryIndexIncomplete,
                vec![text("Tree ID `5ca1ab1e` not found in index")],
            ),
            (
                F::DataAwaitingRecovery {
                    detail: "Tree ID `0ddba11a` not found in index".to_owned(),
                },
                C::RepositoryDataAwaitingRecovery,
                vec![text("Tree ID `0ddba11a` not found in index")],
            ),
            (
                F::PruneRefusedDamaged {
                    detail: "Tree ID `5ca1ab1e` not found in index".to_owned(),
                },
                C::PruneRefusedRepositoryDamaged,
                vec![text("Tree ID `5ca1ab1e` not found in index")],
            ),
            (
                F::PruneRefusedPackMissing {
                    what: PackFault::Missing,
                    pack: "c0ffee00".to_owned(),
                    detail: "Pack `c0ffee00` does not exist.".to_owned(),
                },
                C::PruneRefusedPackMissing,
                vec![
                    text("missing"),
                    text("c0ffee00"),
                    text("Pack `c0ffee00` does not exist."),
                ],
            ),
            (F::EngineStartTimedOut, C::EngineStartTimedOut, vec![]),
            (F::EngineExitTimedOut, C::EngineExitTimedOut, vec![]),
            (F::RepositoryExists, C::RepositoryExists, vec![]),
            (F::RepositoryReplaced, C::RepositoryReplaced, vec![]),
            (F::RepositoryNotFound, C::RepositoryNotFound, vec![]),
            (
                F::RepositoryConfigNotFound {
                    detail: "no config file".to_owned(),
                },
                C::RepositoryConfigNotFound,
                vec![text("no config file")],
            ),
            (
                F::CredentialsRefused { half: None },
                C::CredentialsRefused,
                vec![],
            ),
            (
                F::CredentialsRefused {
                    half: Some(RepositoryHalf::Hot),
                },
                C::CredentialsRefused,
                vec![text("hot")],
            ),
            (F::DaemonStopped, C::DaemonStopped, vec![]),
            (F::DaemonShutDown, C::DaemonShutDown, vec![]),
            (F::Superseded, C::Superseded, vec![]),
            (F::PlanRemoved, C::PlanRemoved, vec![]),
            (F::PlanMoved, C::PlanMoved, vec![]),
            (F::ConfigUnusable, C::ConfigUnusable, vec![]),
            (F::KeyFilesNotLeftOut, C::KeyFilesNotLeftOut, vec![]),
            (
                F::TurnRefused(TurnRefusal::NotOwner {
                    alias: domain::RepositoryAlias::parse("nas").unwrap(),
                }),
                C::MaintenanceNotOwner,
                vec![text("nas")],
            ),
            (
                F::TurnRefused(TurnRefusal::Busy {
                    running: OperationId::from_uuid(domain::Uuid::from_u128(3)),
                }),
                C::MaintenanceBusy,
                vec![text("00000000-0000-0000-0000-000000000003")],
            ),
            (
                F::SecretsTooLargeToMask {
                    field: Some("HTTPS_PROXY".to_owned()),
                    limit: 262_144,
                },
                C::SecretsTooLargeToMask,
                vec![MsgArg::Bytes(262_144), text("HTTPS_PROXY")],
            ),
            (
                F::SecretsTooLargeToMask {
                    field: None,
                    limit: 262_144,
                },
                C::SecretsTooLargeToMask,
                vec![MsgArg::Bytes(262_144)],
            ),
        ];
        // A refused run is told as its refusal is, what was said last.
        let refused = refusals()
            .into_iter()
            .map(|(refusal, code, _, args, detail)| {
                (
                    F::SecretRefused {
                        field: "options.token".to_owned(),
                        refusal,
                    },
                    code,
                    args.into_iter()
                        .map(|(_, arg)| arg)
                        .chain(detail.map(MsgArg::Text))
                        .collect(),
                )
            });
        for (reason, code, args) in cases.into_iter().chain(refused) {
            let mut operation = running();
            operation
                .fail(reason.clone(), t(60))
                .expect("a running operation ends");
            let Some(UiEvent::OperationFailed {
                code: told,
                args: told_args,
                ..
            }) = end_of(&operation)
            else {
                panic!("a failure is announced: {reason:?}");
            };
            assert_eq!((told, told_args), (code, args), "{reason:?}");
        }
    }

    /// What a page shows of a failure: its code, its arguments by name, and
    /// the engine's own words (masked by the engine, I4) as the detail.
    #[test]
    fn every_failure_is_shown_by_its_code_its_arguments_by_name_and_the_engines_words() {
        use ErrorCode as C;
        use FailureReason as F;
        let text = |text: &str| MsgArg::Text(text.to_owned());
        let said = |text: &str| Some(text.to_owned());
        let cases = [
            (
                F::EngineUnavailable {
                    detail: "no such program".to_owned(),
                },
                ErrorDto::new(C::EngineUnavailable, [], said("no such program")),
            ),
            (
                F::JobRejected {
                    detail: "bad job".to_owned(),
                },
                ErrorDto::new(C::EngineUnavailable, [], said("bad job")),
            ),
            (
                F::EngineFailed {
                    detail: "no key opens the repository".to_owned(),
                },
                ErrorDto::new(C::OperationFailed, [], said("no key opens the repository")),
            ),
            (
                F::HookFailed {
                    hook: Some(HookPlace {
                        level: HookLevel::Plan,
                        position: NonZeroU32::new(2).unwrap(),
                    }),
                    ended: Some(HookEnd::Exited { code: 3 }),
                },
                ErrorDto::new(
                    C::HookFailed,
                    [
                        ("level", text("plan")),
                        ("position", text("2")),
                        ("ended", text("exit")),
                        ("exit_code", text("3")),
                    ],
                    None,
                ),
            ),
            (
                F::HookFailed {
                    hook: Some(HookPlace {
                        level: HookLevel::Repository,
                        position: NonZeroU32::new(1).unwrap(),
                    }),
                    ended: Some(HookEnd::TimedOut),
                },
                ErrorDto::new(
                    C::HookFailed,
                    [
                        ("level", text("repository")),
                        ("position", text("1")),
                        ("ended", text("timeout")),
                    ],
                    None,
                ),
            ),
            (
                F::EngineExited { exit_code: Some(3) },
                ErrorDto::new(C::EngineExited, [("exit_code", text("3"))], None),
            ),
            (
                F::EngineExited { exit_code: None },
                ErrorDto::new(C::EngineExited, [], None),
            ),
            (
                F::ProtocolViolated {
                    transition: Transition::Succeed,
                },
                ErrorDto::new(C::ProtocolViolated, [("transition", text("Succeed"))], None),
            ),
            (
                F::DeadlinePassed,
                ErrorDto::new(C::DeadlinePassed, [], None),
            ),
            (
                F::RestoreTargetUnwritable,
                ErrorDto::new(C::RestoreTargetUnwritable, [], None),
            ),
            (
                F::IndexIncomplete {
                    detail: "Tree ID `5ca1ab1e` not found in index".to_owned(),
                },
                ErrorDto::new(
                    C::RepositoryIndexIncomplete,
                    [],
                    said("Tree ID `5ca1ab1e` not found in index"),
                ),
            ),
            (
                F::DataAwaitingRecovery {
                    detail: "Tree ID `0ddba11a` not found in index".to_owned(),
                },
                ErrorDto::new(
                    C::RepositoryDataAwaitingRecovery,
                    [],
                    said("Tree ID `0ddba11a` not found in index"),
                ),
            ),
            (
                F::PruneRefusedDamaged {
                    detail: "Tree ID `5ca1ab1e` not found in index".to_owned(),
                },
                ErrorDto::new(
                    C::PruneRefusedRepositoryDamaged,
                    [],
                    said("Tree ID `5ca1ab1e` not found in index"),
                ),
            ),
            (
                F::PruneRefusedPackMissing {
                    what: PackFault::Size,
                    pack: "c0ffee00".to_owned(),
                    detail: "Pack size `4097` of id `c0ffee00` does not match".to_owned(),
                },
                ErrorDto::new(
                    C::PruneRefusedPackMissing,
                    [("what", text("size")), ("pack", text("c0ffee00"))],
                    said("Pack size `4097` of id `c0ffee00` does not match"),
                ),
            ),
            (
                F::EngineStartTimedOut,
                ErrorDto::new(C::EngineStartTimedOut, [], None),
            ),
            (
                F::EngineExitTimedOut,
                ErrorDto::new(C::EngineExitTimedOut, [], None),
            ),
            (
                F::RepositoryExists,
                ErrorDto::new(C::RepositoryExists, [], None),
            ),
            (
                F::RepositoryReplaced,
                ErrorDto::new(C::RepositoryReplaced, [], None),
            ),
            (
                F::RepositoryNotFound,
                ErrorDto::new(C::RepositoryNotFound, [], None),
            ),
            (
                F::RepositoryConfigNotFound {
                    detail: "no config file at local:/media/usb".to_owned(),
                },
                ErrorDto::new(
                    C::RepositoryConfigNotFound,
                    [],
                    Some("no config file at local:/media/usb".to_owned()),
                ),
            ),
            (
                F::CredentialsRefused { half: None },
                ErrorDto::new(C::CredentialsRefused, [], None),
            ),
            (
                F::CredentialsRefused {
                    half: Some(RepositoryHalf::Cold),
                },
                ErrorDto::new(C::CredentialsRefused, [("half", text("cold"))], None),
            ),
            (F::DaemonStopped, ErrorDto::new(C::DaemonStopped, [], None)),
            (
                F::DaemonShutDown,
                ErrorDto::new(C::DaemonShutDown, [], None),
            ),
            (F::Superseded, ErrorDto::new(C::Superseded, [], None)),
            (F::PlanRemoved, ErrorDto::new(C::PlanRemoved, [], None)),
            (F::PlanMoved, ErrorDto::new(C::PlanMoved, [], None)),
            (
                F::ConfigUnusable,
                ErrorDto::new(C::ConfigUnusable, [], None),
            ),
            (
                F::KeyFilesNotLeftOut,
                ErrorDto::new(C::KeyFilesNotLeftOut, [], None),
            ),
            (
                F::NoLocationUsable,
                ErrorDto::new(C::NoLocationUsable, [], None),
            ),
            (
                F::NoLocationRuleHolds,
                ErrorDto::new(C::NoLocationRuleHolds, [], None),
            ),
            (
                F::PasswordNotAccepted,
                ErrorDto::new(C::PasswordNotAccepted, [], None),
            ),
            (
                F::LeaseLapsed,
                ErrorDto::new(C::MaintenanceLeaseLapsed, [], None),
            ),
            (
                F::DeletionUnmarked,
                ErrorDto::new(C::MaintenanceDeletionUnmarked, [], None),
            ),
            (
                F::PairingUnderway,
                ErrorDto::new(C::MaintenancePairingUnderway, [], None),
            ),
            (
                F::DeletionUnheld {
                    detail: "Permission denied (os error 13)".to_owned(),
                },
                ErrorDto::new(
                    C::MaintenanceDeletionUnheld,
                    [],
                    Some("Permission denied (os error 13)".to_owned()),
                ),
            ),
            (
                F::HubLeaseLapsed,
                ErrorDto::new(C::MaintenanceHubLeaseLapsed, [], None),
            ),
            (
                F::DeletionUnanswered,
                ErrorDto::new(C::MaintenanceDeletionUnanswered, [], None),
            ),
            (
                F::TurnRefused(TurnRefusal::RepositoryUnknown {
                    alias: domain::RepositoryAlias::parse("nas").unwrap(),
                }),
                ErrorDto::new(C::RepositoryUnknown, [("alias", text("nas"))], None),
            ),
            (
                F::TurnRefused(TurnRefusal::NotOwner {
                    alias: domain::RepositoryAlias::parse("nas").unwrap(),
                }),
                ErrorDto::new(C::MaintenanceNotOwner, [("alias", text("nas"))], None),
            ),
            (
                F::TurnRefused(TurnRefusal::NoLease {
                    alias: domain::RepositoryAlias::parse("nas").unwrap(),
                }),
                ErrorDto::new(C::MaintenanceNoLease, [("alias", text("nas"))], None),
            ),
            (
                F::TurnRefused(TurnRefusal::RecoveryHold {
                    alias: domain::RepositoryAlias::parse("nas").unwrap(),
                }),
                ErrorDto::new(C::MaintenanceRecoveryHold, [("alias", text("nas"))], None),
            ),
            (
                F::TurnRefused(TurnRefusal::RecoveryHoldUnreadable {
                    alias: domain::RepositoryAlias::parse("nas").unwrap(),
                }),
                ErrorDto::new(
                    C::MaintenanceRecoveryHoldUnreadable,
                    [("alias", text("nas"))],
                    None,
                ),
            ),
            (
                F::TurnRefused(TurnRefusal::HoldAfterLeavingUnreadable {
                    alias: domain::RepositoryAlias::parse("nas").unwrap(),
                }),
                ErrorDto::new(
                    C::MaintenanceHoldAfterLeavingUnreadable,
                    [("alias", text("nas"))],
                    None,
                ),
            ),
            (
                F::TurnRefused(TurnRefusal::HeldByMachine {
                    alias: domain::RepositoryAlias::parse("nas").unwrap(),
                    machine: "laptop".to_owned(),
                }),
                ErrorDto::new(
                    C::MaintenanceHeldByMachine,
                    [("alias", text("nas")), ("machine", text("laptop"))],
                    None,
                ),
            ),
            (
                F::TurnRefused(TurnRefusal::HeldByRemovedMachine {
                    alias: domain::RepositoryAlias::parse("nas").unwrap(),
                }),
                ErrorDto::new(
                    C::MaintenanceHeldByRemovedMachine,
                    [("alias", text("nas"))],
                    None,
                ),
            ),
            (
                F::TurnRefused(TurnRefusal::HubStarting {
                    alias: domain::RepositoryAlias::parse("nas").unwrap(),
                    count: 2,
                    machines: "laptop, nas".to_owned(),
                }),
                ErrorDto::new(
                    C::MaintenanceHubStarting,
                    [
                        ("alias", text("nas")),
                        ("count", MsgArg::Count(2)),
                        ("machines", text("laptop, nas")),
                    ],
                    None,
                ),
            ),
            (
                F::TurnRefused(TurnRefusal::HubRecovering {
                    alias: domain::RepositoryAlias::parse("nas").unwrap(),
                }),
                ErrorDto::new(C::MaintenanceHubRecovering, [("alias", text("nas"))], None),
            ),
            (
                F::TurnRefused(TurnRefusal::HeldAfterLeaving {
                    alias: domain::RepositoryAlias::parse("nas").unwrap(),
                    until: domain::Timestamp::from_millisecond(1_800_000_000_123).unwrap(),
                }),
                ErrorDto::new(
                    C::MaintenanceHeldAfterLeaving,
                    [
                        ("alias", text("nas")),
                        (
                            "until",
                            MsgArg::Timestamp {
                                utc_ms: 1_800_000_000_123,
                                zone: None,
                            },
                        ),
                    ],
                    None,
                ),
            ),
            (
                F::TurnRefused(TurnRefusal::PruneHeld {
                    alias: domain::RepositoryAlias::parse("nas").unwrap(),
                }),
                ErrorDto::new(C::MaintenancePruneHeld, [("alias", text("nas"))], None),
            ),
            (
                F::TurnRefused(TurnRefusal::Busy {
                    running: OperationId::from_uuid(domain::Uuid::from_u128(3)),
                }),
                ErrorDto::new(
                    C::MaintenanceBusy,
                    [("operation", text("00000000-0000-0000-0000-000000000003"))],
                    None,
                ),
            ),
            (
                F::SecretsTooLargeToMask {
                    field: Some("HTTPS_PROXY".to_owned()),
                    limit: 262_144,
                },
                ErrorDto::new(
                    C::SecretsTooLargeToMask,
                    [
                        ("limit", MsgArg::Bytes(262_144)),
                        ("field", text("HTTPS_PROXY")),
                    ],
                    None,
                ),
            ),
            (
                F::SecretsTooLargeToMask {
                    field: None,
                    limit: 262_144,
                },
                ErrorDto::new(
                    C::SecretsTooLargeToMask,
                    [("limit", MsgArg::Bytes(262_144))],
                    None,
                ),
            ),
        ];
        // A refused run is shown as its refusal is, the arguments by the
        // names its alert gives them and what was said as the detail.
        let refused = refusals()
            .into_iter()
            .map(|(refusal, code, _, args, detail)| {
                (
                    F::SecretRefused {
                        field: "options.token".to_owned(),
                        refusal,
                    },
                    ErrorDto::new(code, args, detail),
                )
            });
        for (reason, shown) in cases.into_iter().chain(refused) {
            assert_eq!(failure(&reason), shown, "{reason:?}");
            // An event tells it by position; read back, it is the same.
            assert_eq!(
                ErrorDto::from_positional(shown.code, &shown.positional()),
                shown,
                "{reason:?}"
            );
        }
        // A hook failure an earlier version kept names no hook. The history
        // shows it by name; no event tells it, since only a run of this
        // version announces its end, so it has no reading by position.
        assert_eq!(
            failure(&F::HookFailed {
                hook: None,
                ended: Some(HookEnd::Exited { code: 3 }),
            }),
            ErrorDto::new(
                C::HookFailed,
                [("ended", text("exit")), ("exit_code", text("3"))],
                None,
            )
        );
    }

    /// A refusal of a setting, its codes, its arguments and what was said.
    type Refusal = (
        SettingRefusal,
        ErrorCode,
        &'static str,
        Vec<(&'static str, MsgArg)>,
        Option<String>,
    );

    /// Every refusal of a setting, with the code a request to start its run
    /// is refused with, the code the log keeps it under, and its arguments
    /// by name, in the order the code declares them.
    fn refusals() -> Vec<Refusal> {
        use SettingRefusal as R;
        let text = |text: &str| MsgArg::Text(text.to_owned());
        let field = || ("field", text("options.token"));
        let source = || ("source", text("ladderback/demo"));
        let said = || Some("the platform said no".to_owned());
        vec![
            (
                R::SecretMissing {
                    source: "ladderback/demo".to_owned(),
                },
                ErrorCode::SecretMissing,
                "secret-missing",
                vec![field(), source()],
                None,
            ),
            (
                R::SecretUnreadable {
                    source: "ladderback/demo".to_owned(),
                    detail: said(),
                },
                ErrorCode::SecretUnreadable,
                "secret-unreadable",
                vec![field(), source()],
                said(),
            ),
            (
                R::SecretKeyringUnavailable {
                    source: "ladderback/demo".to_owned(),
                    detail: said(),
                },
                ErrorCode::SecretKeyringUnavailable,
                "secret-keyring-unavailable",
                vec![field(), source()],
                said(),
            ),
            (
                R::SecretKeyringLocked {
                    source: "ladderback/demo".to_owned(),
                    detail: said(),
                },
                ErrorCode::SecretKeyringLocked,
                "secret-keyring-locked",
                vec![field(), source()],
                said(),
            ),
            (
                R::SecretNotText {
                    source: "ladderback/demo".to_owned(),
                },
                ErrorCode::SecretNotText,
                "secret-not-text",
                vec![field(), source()],
                None,
            ),
            (
                R::SecretTooLarge {
                    source: "ladderback/demo".to_owned(),
                    limit: 65_536,
                },
                ErrorCode::SecretTooLarge,
                "secret-too-large",
                vec![field(), source(), ("limit", MsgArg::Bytes(65_536))],
                None,
            ),
            (
                R::SecretCommandFailed {
                    source: "ladderback/demo".to_owned(),
                    detail: None,
                },
                ErrorCode::SecretCommandFailed,
                "secret-command-failed",
                vec![field(), source()],
                None,
            ),
            (
                R::SecretCommandTimedOut {
                    source: "ladderback/demo".to_owned(),
                    seconds: 30,
                },
                ErrorCode::SecretCommandTimedOut,
                "secret-command-timed-out",
                vec![field(), source(), ("seconds", MsgArg::Count(30))],
                None,
            ),
            (
                R::SecretKeyringTimedOut {
                    source: "ladderback/demo".to_owned(),
                    seconds: 60,
                },
                ErrorCode::SecretKeyringTimedOut,
                "secret-keyring-timed-out",
                vec![field(), source(), ("seconds", MsgArg::Count(60))],
                None,
            ),
            (
                R::SecretCommandGuardNotReady {
                    source: "pass".to_owned(),
                    seconds: 60,
                },
                ErrorCode::SecretCommandGuardNotReady,
                "secret-command-guard-not-ready",
                vec![
                    field(),
                    ("source", MsgArg::Text("pass".to_owned())),
                    ("seconds", MsgArg::Count(60)),
                ],
                None,
            ),
            (
                R::SecretFileTimedOut {
                    source: "ladderback/demo".to_owned(),
                    seconds: 60,
                },
                ErrorCode::SecretFileTimedOut,
                "secret-file-timed-out",
                vec![field(), source(), ("seconds", MsgArg::Count(60))],
                None,
            ),
            (
                R::SecretCommandOutputOpen {
                    source: "ladderback/demo".to_owned(),
                },
                ErrorCode::SecretCommandOutputOpen,
                "secret-command-output-open",
                vec![field(), source()],
                None,
            ),
            (
                R::SecretInProcessArguments,
                ErrorCode::SecretInProcessArguments,
                "secret-in-process-arguments",
                vec![field()],
                None,
            ),
            (
                R::SecretExpansionTooLong { limit: 65_536 },
                ErrorCode::SecretExpansionTooLong,
                "secret-expansion-too-long",
                vec![field(), ("limit", MsgArg::Bytes(65_536))],
                None,
            ),
            (
                R::LocationTooManyCredentials,
                ErrorCode::LocationTooManyCredentials,
                "location-too-many-credentials",
                vec![field()],
                None,
            ),
            (
                R::RepositoryPathRelative,
                ErrorCode::RepositoryPathRelative,
                "repository-path-relative",
                vec![field()],
                None,
            ),
            (
                R::TemplateInvalid { at: Some(7) },
                ErrorCode::TemplateInvalid,
                "template-invalid",
                vec![field(), ("at", text("7"))],
                None,
            ),
            (
                R::TemplateInvalid { at: None },
                ErrorCode::TemplateInvalid,
                "template-invalid",
                vec![field()],
                None,
            ),
        ]
    }

    /// A refused run's failure is the refusal a request to start it is
    /// answered with: the same code, the same arguments, the same detail,
    /// and the log keeps it under that code (no code of its own).
    #[test]
    fn each_refusal_is_answered_and_kept_under_the_code_a_request_is_refused_with() {
        for (refusal, code, kept, args, detail) in refusals() {
            assert_eq!(
                refused("options.token", &refusal),
                (code, args, detail),
                "{refusal:?}"
            );
            assert_eq!(refusal.code(), kept, "{refusal:?}");
            let reason = FailureReason::SecretRefused {
                field: "options.token".to_owned(),
                refusal: refusal.clone(),
            };
            assert_eq!(reason.code(), kept, "{refusal:?}");
        }
    }

    /// A refused run's end is announced with the refusal's code, its
    /// arguments in the order the code declares them, and what was said
    /// last; a page shows the arguments by name and what was said as the
    /// detail.
    #[test]
    fn a_refused_runs_failure_is_announced_with_the_refusals_code_and_arguments() {
        let text = |text: &str| MsgArg::Text(text.to_owned());
        let mut operation = running();
        operation
            .fail(
                FailureReason::SecretRefused {
                    field: "password".to_owned(),
                    refusal: SettingRefusal::SecretCommandFailed {
                        source: "pass".to_owned(),
                        detail: Some("pass: no such entry".to_owned()),
                    },
                },
                t(60),
            )
            .expect("a running operation ends");
        let OperationStatus::Failed { reason } = operation.status() else {
            panic!("the operation failed: {operation:?}");
        };
        assert_eq!(
            failure(reason),
            ErrorDto::new(
                ErrorCode::SecretCommandFailed,
                [("field", text("password")), ("source", text("pass"))],
                Some("pass: no such entry".to_owned()),
            )
        );
        assert_eq!(
            end_of(&operation),
            Some(UiEvent::OperationFailed {
                operation: ID.to_owned(),
                code: ErrorCode::SecretCommandFailed,
                args: vec![text("password"), text("pass"), text("pass: no such entry")],
                finished_at: t(60).to_string(),
                warnings: Vec::new(),
            })
        );
    }
}
