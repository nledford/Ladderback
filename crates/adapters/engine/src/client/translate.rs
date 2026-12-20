//! The anti-corruption layer for the worker's protocol: each event a worker
//! sends as the engine's, with the job's secrets masked (invariant I4).

use api::{ErrorCode, IndexFinding, PackFinding, WarningCode};
#[cfg(test)]
use app::ports::FolderAnswer;
use app::ports::{
    DumpHeader, EngineEvent, EngineResult, ProgressEvent, ProgressKind as AppProgressKind,
};
use domain::browse::DisplayName;
use domain::execution::{FailureReason, PackFault, RepositoryHalf, Warning, WarningKind};
use domain::restore::download::{ArchiveFormat, DownloadShape};
use domain::secrets::Redactor;

use crate::job::{ArchiveSpec, DumpFound, Level, OpResult, ProgressKind, TRUNCATED, WorkerEvent};
use crate::step::step_of;

mod backup;
mod browse;
mod dump;
mod maintenance;
mod probe;
mod restore;

#[cfg(test)]
use crate::job::{FindResult, FolderResult};
use browse::{folder_answer, search_answer};

/// The event a worker's line says, with the job's secrets masked in every
/// text of the worker's that reaches the daemon's log, the history or the
/// user. The worker masks its own output with what it is given, but not what
/// it can't know: the proxy credentials of its environment, and what it says
/// of a spec before it has read it. And it cuts a long text after it has
/// masked it, so a text it marked as cut ([`TRUNCATED`]) is masked as a cut
/// text: one of those secrets the cut went through leaves nothing behind.
/// A progress bar's text goes no further than here: the masked text names
/// the bar's step, when it is one of rustic's that [`step_of`] knows.
pub(super) fn translate(event: WorkerEvent, redactor: &Redactor) -> Option<EngineEvent> {
    Some(match event {
        WorkerEvent::Started {
            index_read_at,
            repository,
            ..
        } => EngineEvent::Started {
            index_read_at,
            repository,
        },
        WorkerEvent::ProgressStart { key, kind, prefix } => {
            EngineEvent::Progress(ProgressEvent::Begin {
                key,
                kind: match kind {
                    ProgressKind::Spinner => AppProgressKind::Spinner,
                    ProgressKind::Counter => AppProgressKind::Counter,
                    ProgressKind::Bytes => AppProgressKind::Bytes,
                },
                step: step_of(&redactor.redact_clipped(&prefix, TRUNCATED)),
            })
        }
        WorkerEvent::ProgressLength { key, len } => {
            EngineEvent::Progress(ProgressEvent::Length { key, len })
        }
        WorkerEvent::ProgressInc { key, inc } => {
            EngineEvent::Progress(ProgressEvent::Advance { key, by: inc })
        }
        WorkerEvent::ProgressTitle { key, title } => EngineEvent::Progress(ProgressEvent::Title {
            key,
            step: step_of(&redactor.redact_clipped(&title, TRUNCATED)),
        }),
        WorkerEvent::ProgressFinish { key } => EngineEvent::Progress(ProgressEvent::Finish { key }),
        WorkerEvent::Warning {
            item,
            during,
            code,
            detail,
        } => EngineEvent::Warning(facts_or_level(Warning {
            kind: match code {
                WarningCode::SourceUnreadable => WarningKind::SourceUnreadable,
                WarningCode::HookWarning => WarningKind::Hook,
                WarningCode::MaintenancePartial => WarningKind::MaintenancePartial,
                WarningCode::CheckWarning => WarningKind::CheckWarning,
                WarningCode::CheckError => WarningKind::CheckError,
                WarningCode::CheckPacksUnindexed => WarningKind::CheckPacksUnindexed,
                WarningCode::CheckIndexMismatch => WarningKind::CheckIndexMismatch,
                WarningCode::CheckPackTimeUnset => WarningKind::CheckPackTimeUnset,
                WarningCode::RepositoryIndexIncomplete => WarningKind::RepositoryIndexIncomplete,
                WarningCode::RepositoryDataAwaitingRecovery => {
                    WarningKind::RepositoryDataAwaitingRecovery
                }
                WarningCode::MaintenanceOtherHosts => WarningKind::OtherHosts,
                WarningCode::MaintenanceResticLocksUnchecked => WarningKind::ResticLocksUnchecked,
                // The daemon's choice of location says it, never a worker.
                WarningCode::LocationSkipped => WarningKind::LocationSkipped,
                WarningCode::SecretFileReadable => WarningKind::SecretFileReadable,
                WarningCode::SecretFileWritable => WarningKind::SecretFileWritable,
                WarningCode::ParentDataReread => WarningKind::ParentDataReread,
                WarningCode::PriorityNotLowered => WarningKind::PriorityNotLowered,
                // The profile codes belong to the import and export, which
                // run in the CLI; a worker that sent one is reported as the
                // problem it claims, in its own words.
                WarningCode::ProfileKeyIgnored
                | WarningCode::ProfilePrune
                | WarningCode::ProfileEnvIgnored
                | WarningCode::ProfileHooksPerPlan
                | WarningCode::ProfileUsedMissing
                | WarningCode::ProfileUsedNotRead
                | WarningCode::InlineSecret
                | WarningCode::ConfigInlineSecret
                | WarningCode::LocationSecret
                | WarningCode::RcloneCommandSecret
                | WarningCode::GlobNeverMatches
                | WarningCode::ProfileTagDropped
                | WarningCode::FullDiskAccessMissing
                | WarningCode::DatabaseCopyNotTaken
                | WarningCode::ProfileOptionLeftOut
                | WarningCode::ProfileRetentionEmpty
                | WarningCode::ProfileSettingKept
                | WarningCode::ProfileKeyringCommandMissing
                | WarningCode::ProfileLocationsNotExported
                | WarningCode::ProfileCommandLeftOut
                | WarningCode::ProfileCommandImported
                | WarningCode::ProfileGlobalHooksLeftOut
                | WarningCode::ProfilePlanUnscheduled
                | WarningCode::LocationPlainHttpCredentials
                | WarningCode::LocationEveryRuled
                | WarningCode::LocationLastRuledNoRetry
                | WarningCode::LocationRuleNameUnreadable
                | WarningCode::LocationRuleMixedLink
                // The daemon's notifier says it, never a worker.
                | WarningCode::NotificationUndelivered
                // Logged as a process starts, never an event.
                | WarningCode::CoreDumpsOn
                | WarningCode::DebuggerAttachAllowed
                // The Repositories page's note, never a worker's.
                | WarningCode::KeyringNotActivatable
                | WarningCode::Unknown => WarningKind::Other,
            },
            item: item.map(|item| redactor.redact_clipped(&item, TRUNCATED)),
            // A word of the worker's own, which it never cuts.
            during: redactor.redact(&during),
            detail: redactor.redact_clipped(&detail, TRUNCATED),
        })),
        // Logs are for the daemon's own log, which gets them under the target
        // `ladderback::worker`.
        WorkerEvent::Log { level, message } => {
            let level = match level {
                Level::Error => log::Level::Error,
                Level::Warn => log::Level::Warn,
                Level::Info => log::Level::Info,
                Level::Debug => log::Level::Debug,
            };
            log::log!(
                target: "ladderback::worker",
                level,
                "{}",
                redactor.redact_clipped(&message, TRUNCATED)
            );
            return None;
        }
        WorkerEvent::Result(result) => EngineEvent::Succeeded(match result {
            OpResult::Fake { steps_completed } => EngineResult::Fake { steps_completed },
            OpResult::Repository { id } => EngineResult::Repository { id },
            OpResult::Probed(found) => probe::translate(found),
            // A page the daemon can't take fails the read, as an event line
            // it can't read does.
            OpResult::Folder(found) => match folder_answer(found) {
                Ok(answer) => EngineResult::Folder(answer),
                Err(detail) => {
                    return Some(EngineEvent::Failed(FailureReason::EngineFailed { detail }));
                }
            },
            OpResult::Found(found) => match search_answer(found) {
                Ok(answer) => EngineResult::Found(answer),
                Err(detail) => {
                    return Some(EngineEvent::Failed(FailureReason::EngineFailed { detail }));
                }
            },
            OpResult::Backup(r) => backup::backup(r),
            OpResult::Rewrite(r) => maintenance::rewrite(r),
            OpResult::Forget(r) => maintenance::forget(r),
            OpResult::Prune(r) => maintenance::prune(r),
            OpResult::PrunePlan(r) => maintenance::prune_plan(r),
            OpResult::Check(r) => maintenance::check(r),
            OpResult::Stats(r) => maintenance::stats(r),
            OpResult::Restore(r) => restore::restore(r),
            OpResult::RestorePlan(r) => restore::restore_plan(r),
            OpResult::Dump(r) => dump::translate(r),
            // The listing's end, which `Listing` turns into the list before
            // an event reaches here.
            OpResult::Snapshots { .. } => return None,
        }),
        WorkerEvent::Snapshots { .. } => return None,
        WorkerEvent::Locks { locks } => EngineEvent::Locks(locks),
        WorkerEvent::Dumping { found, name, host } => EngineEvent::Dumping(DumpHeader {
            shape: match found {
                DumpFound::File { size } => DownloadShape::File { size },
                DumpFound::Archive { archive } => DownloadShape::Archive(match archive {
                    ArchiveSpec::Tar => ArchiveFormat::Tar,
                    ArchiveSpec::Zip => ArchiveFormat::Zip,
                }),
            },
            name: name.map(|name| DisplayName::new(&name)),
            host,
        }),
        // `Reading` decodes a piece's bytes before an event reaches here.
        WorkerEvent::Piece { .. } => return None,
        // `Reading` answers a prune's question before an event reaches here.
        WorkerEvent::ReadyToDelete => return None,
        WorkerEvent::Failed { code, args, detail } => {
            let detail = redactor.redact_clipped(&detail.unwrap_or_default(), TRUNCATED);
            EngineEvent::Failed(match code {
                ErrorCode::InvalidJobSpec => FailureReason::JobRejected { detail },
                ErrorCode::DeadlinePassed => FailureReason::DeadlinePassed,
                ErrorCode::RestoreTargetUnwritable => FailureReason::RestoreTargetUnwritable,
                // A restore or a download met data the index doesn't list
                // (#2229): rustic's words name the data, redacted above.
                ErrorCode::RepositoryIndexIncomplete => FailureReason::IndexIncomplete { detail },
                ErrorCode::RepositoryDataAwaitingRecovery => {
                    FailureReason::DataAwaitingRecovery { detail }
                }
                // A prune whose worker couldn't take its deletion hold
                // asked nothing and deleted nothing (#2214).
                ErrorCode::MaintenanceDeletionUnheld => FailureReason::DeletionUnheld { detail },
                // A prune refused before it wrote anything (#2230).
                ErrorCode::PruneRefusedRepositoryDamaged => {
                    FailureReason::PruneRefusedDamaged { detail }
                }
                // Which fault and the pack, as the code's arguments; an
                // event without them can't name the pack, so it stays the
                // failure in rustic's words. The pack is the worker's text,
                // so it is redacted as the detail is (I4).
                ErrorCode::PruneRefusedPackMissing => {
                    let text = |name: &str| {
                        args.iter().find_map(|(arg, value)| match value {
                            api::MsgArg::Text(value) if arg.as_str() == name => Some(value),
                            _ => None,
                        })
                    };
                    match (
                        text("what").and_then(|what| PackFault::parse(what)),
                        text("pack"),
                    ) {
                        (Some(what), Some(pack)) => FailureReason::PruneRefusedPackMissing {
                            what,
                            pack: redactor.redact(pack),
                            detail,
                        },
                        _ => FailureReason::EngineFailed { detail },
                    }
                }
                // A repository that already exists where one was to be
                // initialized, and a location with no repository at all
                // (decision 53), are the failures the agent reports as codes
                // of their own: `InitRepository` refuses with the first, and
                // a saved repository's row offers Create on the second.
                // Nothing was written. The job's spec already says where.
                ErrorCode::RepositoryExists => FailureReason::RepositoryExists,
                // The location holds another repository than the one the
                // spec named (§7.3): nothing there was read or written. As
                // with `RepositoryExists`, the code says it all.
                ErrorCode::RepositoryReplaced => FailureReason::RepositoryReplaced,
                // A prune came to its first delete and was told it may no
                // longer delete: nothing was (decision 161).
                ErrorCode::MaintenanceLeaseLapsed => FailureReason::LeaseLapsed,
                // It asked and had no answer in time: nothing was deleted,
                // and nothing says the lease lapsed (decision 161).
                ErrorCode::MaintenanceDeletionUnanswered => FailureReason::DeletionUnanswered,
                ErrorCode::RepositoryNotFound => FailureReason::RepositoryNotFound,
                // A server refused the credentials (decision 85): nothing was
                // read or written. The worker names the half whose server
                // refused, for a hot/cold repository; a name that is no
                // half's names none.
                ErrorCode::CredentialsRefused => FailureReason::CredentialsRefused {
                    half: args.iter().find_map(|(name, arg)| match arg {
                        api::MsgArg::Text(half) if name.as_str() == "half" => {
                            RepositoryHalf::parse(half)
                        }
                        _ => None,
                    }),
                },
                // No config file where the engine looked, and nothing tells
                // an empty place from one out of reach (#525): the engine's
                // words, masked, say where it looked.
                ErrorCode::RepositoryConfigNotFound => {
                    FailureReason::RepositoryConfigNotFound { detail }
                }
                // No key opened with the repository's password (#481): the
                // code a repository of several locations fails with too.
                ErrorCode::PasswordNotAccepted => FailureReason::PasswordNotAccepted,
                // A worker only ever says one of the codes above or
                // `operation-failed`. The daemon's own codes are the log's
                // words for what the daemon saw, the request-check codes
                // belong to the HTTP adapter, and the configuration codes to
                // the config store: a worker that sent one has failed in a way
                // this side doesn't know, so it is reported as the failure it
                // claims, in its own words.
                ErrorCode::OperationFailed
                | ErrorCode::CreateNotOffered
                | ErrorCode::EngineUnavailable
                | ErrorCode::RepositoryAliasTaken
                | ErrorCode::RepositoryAlreadyConfigured
                | ErrorCode::RepositoryAliasInvalid
                | ErrorCode::SecretMissing
                | ErrorCode::SecretUnreadable
                | ErrorCode::SecretKeyringUnavailable
                | ErrorCode::SecretKeyringLocked
                | ErrorCode::SecretNotText
                | ErrorCode::SecretTooLarge
                | ErrorCode::SecretCommandFailed
                | ErrorCode::SecretCommandOutputOpen
                | ErrorCode::SecretCommandTimedOut
                | ErrorCode::SecretCommandGuardNotReady
                | ErrorCode::SecretKeyringTimedOut
                | ErrorCode::SecretFileTimedOut
                | ErrorCode::SecretInProcessArguments
                | ErrorCode::SecretExpansionTooLong
                | ErrorCode::SecretsTooLargeToMask
                | ErrorCode::TemplateInvalid
                | ErrorCode::LocationTooManyCredentials
                | ErrorCode::RepositoryPathRelative
                | ErrorCode::KeyringUnavailable
                | ErrorCode::KeyringLocked
                | ErrorCode::KeyringUnwritable
                | ErrorCode::KeyringEntryTaken
                | ErrorCode::EngineExited
                | ErrorCode::ProtocolViolated
                | ErrorCode::EngineStartTimedOut
                | ErrorCode::EngineExitTimedOut
                | ErrorCode::HookFailed
                | ErrorCode::RepositoryTimedOut
                | ErrorCode::DaemonStopped
                | ErrorCode::DaemonShutDown
                | ErrorCode::Superseded
                | ErrorCode::PlanRemoved
                | ErrorCode::PlanMoved
                | ErrorCode::OwedRunMissed
                | ErrorCode::ConfigUnusable
                | ErrorCode::NoLocationUsable
                | ErrorCode::NoLocationRuleHolds
                | ErrorCode::HostNotAllowed
                | ErrorCode::OriginNotAllowed
                | ErrorCode::JsonRequired
                | ErrorCode::SignInRequired
                | ErrorCode::PasswordSignInRequired
                | ErrorCode::SignInFailed
                | ErrorCode::SignInWait
                | ErrorCode::CsrfTokenInvalid
                | ErrorCode::SignInUnavailable
                | ErrorCode::ApiTokenInvalid
                | ErrorCode::ApiTokenPermission
                | ErrorCode::WithoutTokenPermission
                | ErrorCode::SignInOff
                | ErrorCode::RestartUnavailable
                | ErrorCode::RestartPending
                | ErrorCode::ApiTokenLabel
                | ErrorCode::ApiTokenNoPermission
                | ErrorCode::ApiTokenLimit
                | ErrorCode::ApiTokenUnknown
                | ErrorCode::ApiTokensUnavailable
                | ErrorCode::AdminPasswordTooShort
                | ErrorCode::AdminPasswordTooLong
                | ErrorCode::CurrentPasswordWrong
                | ErrorCode::AdminPasswordUnavailable
                | ErrorCode::SessionsUnavailable
                | ErrorCode::DaemonUnreachable
                | ErrorCode::DaemonAnswerLost
                | ErrorCode::DaemonAnswerTooLarge
                | ErrorCode::ConfigUnavailable
                | ErrorCode::ConfigTooLarge
                | ErrorCode::ConfigInvalid
                | ErrorCode::ConfigSchemaMissing
                | ErrorCode::ConfigSchemaNewer
                | ErrorCode::PlanUnknown
                | ErrorCode::PlanRunWaiting
                | ErrorCode::PlanInvalid
                | ErrorCode::PlanInUse
                | ErrorCode::KeyFilesNotLeftOut
                | ErrorCode::ProposalEmpty
                | ErrorCode::ProposalInvalid
                | ErrorCode::ProposalTooLarge
                | ErrorCode::ProposalLimit
                | ErrorCode::ProposalUnknown
                | ErrorCode::ProposalNotPending
                | ErrorCode::ProposalChanged
                | ErrorCode::ProposalNeedsForgetPreview
                | ErrorCode::ProposalForgetPreviewChanged
                | ErrorCode::ProposalRate
                | ErrorCode::ProposalAfterRejection
                | ErrorCode::ProposalReasons
                | ErrorCode::ProposalsUnavailable
                | ErrorCode::DryRunBusy
                | ErrorCode::DryRunGivesWay
                | ErrorCode::DryRunRate
                | ErrorCode::DryRunNotAllowed
                | ErrorCode::DryRunReadsAbove
                | ErrorCode::DryRunFilter
                | ErrorCode::DryRunFailed
                | ErrorCode::DryRunFolderInvalid
                | ErrorCode::DryRunAllowlistTooLong
                | ErrorCode::RepositoryUnknown
                | ErrorCode::SnapshotUnknown
                | ErrorCode::FolderUnknown
                | ErrorCode::MaintenanceBusy
                | ErrorCode::MaintenanceNotOwner
                | ErrorCode::MaintenanceNoLease
                | ErrorCode::MaintenanceRecoveryHold
                | ErrorCode::MaintenanceRecoveryHoldUnreadable
                | ErrorCode::MaintenanceHeldByMachine
                | ErrorCode::MaintenanceHeldByRemovedMachine
                | ErrorCode::MaintenanceHubLeaseLapsed
                | ErrorCode::MaintenanceHubStarting
                | ErrorCode::MaintenanceHubRecovering
                | ErrorCode::MaintenanceHeldAfterLeaving
                | ErrorCode::MaintenanceHoldAfterLeavingUnreadable
                | ErrorCode::MaintenanceHubForked
                | ErrorCode::MaintenanceHeldForMachineThatLeft
                | ErrorCode::MaintenancePruneHeld
                | ErrorCode::MaintenanceResticActive
                | ErrorCode::RetentionKeepsNothing
                | ErrorCode::MaintenanceKindUnknown
                | ErrorCode::AdoptionNoMatch
                | ErrorCode::AdoptionAmbiguous
                | ErrorCode::ProfileUnreadable
                | ErrorCode::ProfileTooLarge
                | ErrorCode::ProfileInvalid
                | ErrorCode::ProfileUnsupported
                | ErrorCode::PlanIdTaken
                | ErrorCode::ProfileCommandsUnconfirmed
                | ErrorCode::InlineSecret
                | ErrorCode::ProfileExportReference
                | ErrorCode::ProfileExportUrlPassword
                | ErrorCode::ProfileExportTagComma
                | ErrorCode::MaintenanceSelectionChanged
                | ErrorCode::MaintenanceDataFolderCopied
                | ErrorCode::MachineNotCopied
                | ErrorCode::HubTakesNoNewId
                | ErrorCode::HubMachineIdentifierUnreadable
                | ErrorCode::RepositoryReadTimedOut
                | ErrorCode::OperationUnknown
                | ErrorCode::OperationLogUnavailable
                | ErrorCode::OperationNotRunning
                | ErrorCode::InvalidCursor
                | ErrorCode::InvalidArguments
                | ErrorCode::InvalidBody
                | ErrorCode::BodyTooLarge
                | ErrorCode::ConfigFolderUnknown
                | ErrorCode::RuntimeUnavailable
                | ErrorCode::StepUpFailed
                | ErrorCode::RestoreRunning
                | ErrorCode::RestoreInPlaceNotHere
                | ErrorCode::RestoreHubNotAllowed
                | ErrorCode::RestoreFolderUnset
                | ErrorCode::FullDiskAccessNotLocal
                | ErrorCode::FullDiskAccessSettingsUnopened
                | ErrorCode::DownloadsBusy
                | ErrorCode::DownloadsUnavailable
                | ErrorCode::EntryUnknown
                | ErrorCode::DownloadUnknown
                | ErrorCode::RouteUnknown
                | ErrorCode::InternalError
                | ErrorCode::TokenUsed
                | ErrorCode::TokenExpired
                | ErrorCode::TokenRevoked
                | ErrorCode::TokenMalformed
                | ErrorCode::TokenUnsupported
                | ErrorCode::HostnameTaken
                | ErrorCode::MachineKeyMismatch
                | ErrorCode::HubKeyMismatch
                | ErrorCode::HubProofInvalid
                | ErrorCode::ProofRefused
                | ErrorCode::PendingLimit
                | ErrorCode::WaitingListFull
                | ErrorCode::MachineRemoved
                | ErrorCode::MachineKeyRemoved
                | ErrorCode::BindingUnavailable
                | ErrorCode::IdentityConflict
                | ErrorCode::HubUnreachable
                | ErrorCode::HubPinMismatch
                | ErrorCode::PinnedToAnotherHub
                | ErrorCode::HubForked
                | ErrorCode::HubPairedWithAHub
                | ErrorCode::PairMaintenanceDeleting
                | ErrorCode::PairMaintenanceUnreadable
                | ErrorCode::MaintenanceDeletionUnmarked
                | ErrorCode::PairUnderway
                | ErrorCode::PairStoppedAfterSending
                | ErrorCode::PairStoppedUnreadable
                | ErrorCode::MaintenancePairingUnderway
                | ErrorCode::HubUntrusted
                | ErrorCode::HubTlsRefused
                | ErrorCode::PlainAddress
                | ErrorCode::HubConnectionLost
                | ErrorCode::HubLinkLost
                | ErrorCode::HubVersionMismatch
                | ErrorCode::GenerationLower
                | ErrorCode::ProtocolOutOfDate
                | ErrorCode::PairingNeedsSignIn
                | ErrorCode::HostnameUnusable
                | ErrorCode::KeyFileExposed
                | ErrorCode::HubAddressInvalid
                | ErrorCode::PairingTokenLife
                | ErrorCode::PairingTokenLimit
                | ErrorCode::PairingTokenUnknown
                | ErrorCode::MachineUnknown
                | ErrorCode::MachineApprovedAlready
                | ErrorCode::WaitingNameTaken
                | ErrorCode::ApprovalNotWaiting
                | ErrorCode::ApprovalSelectionShared
                | ErrorCode::ApprovalNameTaken
                | ErrorCode::RecoveryNeedsHandover
                | ErrorCode::HubUnavailable
                | ErrorCode::MachineOffline
                | ErrorCode::MachineOfflineNextRun
                | ErrorCode::MachineCommandsUnsupported
                | ErrorCode::MachineCommandsOff
                | ErrorCode::KitCommandOnly
                | ErrorCode::RecoveryKitConfirmed
                | ErrorCode::RecoveryKitViewsDamaged
                | ErrorCode::RecoveryKitGroupWrong
                | ErrorCode::RecoveryKitGroupLapsed
                | ErrorCode::RecoveryKitNotOwner
                | ErrorCode::RecoveryKitNotOpen
                | ErrorCode::MachineNoAnswer
                | ErrorCode::CommandExpired
                | ErrorCode::CommandReplayed
                | ErrorCode::CommandRateLimited
                | ErrorCode::MachineRunRefused
                | ErrorCode::CommandBackupsOnly
                | ErrorCode::MachineCancelRefused
                | ErrorCode::RunLogOnMachine
                | ErrorCode::RunLogUnsupported
                | ErrorCode::RunLogNotSent
                | ErrorCode::RunLogNoAnswer
                | ErrorCode::ReadKindNotAccepted
                | ErrorCode::ReadBusy
                | ErrorCode::Unknown => FailureReason::EngineFailed { detail },
            })
        }
    })
}

/// `warning` as the daemon keeps it: a check's finding Ladderback words whose
/// facts a secret's mask changed, so that they no longer read as its code's
/// arguments, is kept as a finding of its level in the masked words, as
/// every other finding is. A backup's count of files it read again that the
/// mask changed, or that isn't a count, is kept as a warning this version
/// can't describe, in those words: a backup has no level of its own. No
/// event or record of it then lacks the arguments its code's message needs.
fn facts_or_level(warning: Warning) -> Warning {
    let (code, level) = match warning.kind {
        WarningKind::CheckPacksUnindexed => {
            (WarningCode::CheckPacksUnindexed, WarningKind::CheckWarning)
        }
        WarningKind::CheckIndexMismatch => {
            (WarningCode::CheckIndexMismatch, WarningKind::CheckError)
        }
        WarningKind::CheckPackTimeUnset => {
            (WarningCode::CheckPackTimeUnset, WarningKind::CheckError)
        }
        WarningKind::RepositoryIndexIncomplete => (
            WarningCode::RepositoryIndexIncomplete,
            WarningKind::CheckError,
        ),
        WarningKind::RepositoryDataAwaitingRecovery => (
            WarningCode::RepositoryDataAwaitingRecovery,
            WarningKind::CheckError,
        ),
        WarningKind::ParentDataReread => (WarningCode::ParentDataReread, WarningKind::Other),
        _ => return warning,
    };
    let readable = if code == WarningCode::ParentDataReread {
        warning.detail.parse::<u64>().is_ok()
    } else {
        PackFinding::parse(code, &warning.detail).is_some()
            || IndexFinding::parse(code, &warning.detail).is_some()
    };
    if readable {
        warning
    } else {
        Warning {
            kind: level,
            ..warning
        }
    }
}

#[cfg(test)]
mod tests {
    use std::assert_matches;
    use std::time::Duration;

    use api::MsgArg;
    use app::ports::{FakeEnd, FakeJob, Job, OperationStep};
    use domain::execution::RepositoryHalf;
    use domain::find::MAX_MATCHES;

    use super::*;
    use crate::client::job_kind::job_kind;
    use crate::client::test_support::*;
    use crate::job::JobKind;

    fn entry_named(name: &str) -> crate::job::EntryResult {
        crate::job::EntryResult {
            name: name.to_owned(),
            display: domain::browse::DisplayName::new(name),
            kind: domain::browse::EntryKind::File,
            size: Some(1),
            modified: None,
        }
    }

    #[test]
    fn a_folder_page_is_taken_with_its_entries_and_where_the_next_starts() {
        let answer = folder_answer(FolderResult::Page {
            entries: vec![entry_named("readme.txt")],
            total: 1_001,
            next: Some(1_000),
        });
        let Ok(FolderAnswer::Page(page)) = answer else {
            panic!("a page: {answer:?}");
        };
        assert_eq!(page.entries[0].name.as_str(), "readme.txt");
        assert_eq!(page.entries[0].size, Some(1));
        assert_eq!((page.total, page.next), (1_001, Some(1_000)));
    }

    #[test]
    fn a_snapshot_or_folder_that_is_not_there_is_taken_as_such() {
        assert_eq!(
            folder_answer(FolderResult::SnapshotUnknown),
            Ok(FolderAnswer::SnapshotUnknown)
        );
        assert_eq!(
            folder_answer(FolderResult::FolderUnknown),
            Ok(FolderAnswer::FolderUnknown)
        );
    }

    #[test]
    fn a_page_with_a_name_no_entry_has_is_refused() {
        for name in ["", "a/b"] {
            let answer = folder_answer(FolderResult::Page {
                entries: vec![entry_named(name)],
                total: 1,
                next: None,
            });
            assert!(answer.is_err(), "{name:?}: {answer:?}");
        }
    }

    #[test]
    fn a_page_longer_than_a_page_holds_is_refused() {
        let most = domain::browse::PAGE_ENTRIES;
        let entries = |n: usize| (0..n).map(|at| entry_named(&format!("f{at}"))).collect();
        let fits = folder_answer(FolderResult::Page {
            entries: entries(most),
            total: most as u64,
            next: None,
        });
        assert!(fits.is_ok(), "{fits:?}");
        let over = folder_answer(FolderResult::Page {
            entries: entries(most + 1),
            total: most as u64 + 1,
            next: None,
        });
        assert!(over.is_err());
    }

    /// A match at the path `f<at>`, held by `snapshots` snapshots.
    fn matched(at: usize, snapshots: u8) -> crate::job::MatchResult {
        crate::job::MatchResult {
            path: vec![format!("f{at}")],
            display: domain::browse::DisplayName::new(&format!("f{at}")),
            kind: domain::browse::EntryKind::File,
            seen: (0..snapshots)
                .map(|n| crate::job::SeenResult {
                    snapshot: domain::SnapshotId::parse(&format!("{n:02x}").repeat(32))
                        .unwrap_or_else(|e| panic!("a snapshot ID: {e:?}")),
                    size: Some(1),
                    modified: None,
                })
                .collect(),
        }
    }

    #[test]
    fn a_search_answer_is_capped_by_its_matches_however_many_snapshots_hold_each() {
        let most = usize::try_from(MAX_MATCHES).unwrap_or(usize::MAX);
        let answer = |matches: Vec<crate::job::MatchResult>| {
            search_answer(FindResult {
                searched: Vec::new(),
                left_out: 0,
                matches,
                stopped: None,
            })
        };
        let fits = answer((0..most).map(|at| matched(at, 3)).collect());
        assert!(
            fits.is_ok(),
            "as many matches as a search returns, each in three snapshots: {fits:?}"
        );
        let over = answer((0..=most).map(|at| matched(at, 1)).collect());
        assert!(over.is_err(), "one match more than a search returns");
    }

    fn failed(code: ErrorCode) -> WorkerEvent {
        WorkerEvent::Failed {
            code,
            args: Vec::new(),
            detail: Some("bad spec".to_owned()),
        }
    }

    #[test]
    fn a_worker_that_rejects_its_job_spec_rejects_the_job() {
        assert_eq!(
            translate(failed(ErrorCode::InvalidJobSpec), &Redactor::default()),
            Some(EngineEvent::Failed(FailureReason::JobRejected {
                detail: "bad spec".to_owned()
            }))
        );
    }

    #[test]
    fn other_worker_failures_carry_the_engine_message_verbatim() {
        for code in [
            ErrorCode::OperationFailed,
            ErrorCode::EngineUnavailable,
            ErrorCode::EngineExited,
            ErrorCode::ProtocolViolated,
            ErrorCode::EngineStartTimedOut,
            ErrorCode::EngineExitTimedOut,
            ErrorCode::DaemonStopped,
            ErrorCode::DaemonShutDown,
            ErrorCode::Superseded,
            ErrorCode::PlanRemoved,
            ErrorCode::PlanMoved,
            ErrorCode::OwedRunMissed,
            ErrorCode::ConfigUnusable,
            ErrorCode::Unknown,
        ] {
            assert_eq!(
                translate(failed(code), &Redactor::default()),
                Some(EngineEvent::Failed(FailureReason::EngineFailed {
                    detail: "bad spec".to_owned()
                }))
            );
        }
    }

    #[test]
    fn a_deadline_failure_from_the_worker_is_a_passed_deadline() {
        assert_eq!(
            translate(failed(ErrorCode::DeadlinePassed), &Redactor::default()),
            Some(EngineEvent::Failed(FailureReason::DeadlinePassed))
        );
    }

    /// A refusal of the credentials names the half its worker named, and
    /// none when it named none or a half there is no such name for.
    #[test]
    fn a_refusal_of_the_credentials_keeps_the_half_the_worker_named() {
        for (said, half) in [
            (
                Some(MsgArg::Text("hot".to_owned())),
                Some(RepositoryHalf::Hot),
            ),
            (
                Some(MsgArg::Text("cold".to_owned())),
                Some(RepositoryHalf::Cold),
            ),
            (None, None),
            (Some(MsgArg::Text("warm".to_owned())), None),
            (Some(MsgArg::Count(1)), None),
        ] {
            let event = WorkerEvent::Failed {
                code: ErrorCode::CredentialsRefused,
                args: said
                    .clone()
                    .map(|arg| ("half".to_owned(), arg))
                    .into_iter()
                    .collect(),
                detail: Some("the server answered 401".to_owned()),
            };
            assert_eq!(
                translate(event, &Redactor::default()),
                Some(EngineEvent::Failed(FailureReason::CredentialsRefused {
                    half
                })),
                "{said:?}"
            );
        }
    }

    /// A prune refused for a damaged repository keeps its code and
    /// rustic's words (#2230).
    #[test]
    fn a_prune_refused_for_a_damaged_repository_keeps_its_code_and_rustics_words() {
        let detail = "Blob ID `0ddba11a` is missing in index files.";
        let event = WorkerEvent::Failed {
            code: ErrorCode::PruneRefusedRepositoryDamaged,
            args: Vec::new(),
            detail: Some(detail.to_owned()),
        };
        assert_eq!(
            translate(event, &Redactor::default()),
            Some(EngineEvent::Failed(FailureReason::PruneRefusedDamaged {
                detail: detail.to_owned()
            }))
        );
    }

    /// A prune refused for a pack gone from storage, or of another size,
    /// keeps its code, which fault, the pack and rustic's words (#2231).
    #[test]
    fn a_prune_refused_for_a_pack_gone_from_storage_keeps_its_code_and_rustics_words() {
        let detail = "Pack `c0ffee00` does not exist.";
        let text = |value: &str| api::MsgArg::Text(value.to_owned());
        for what in [PackFault::Missing, PackFault::Size] {
            let event = WorkerEvent::Failed {
                code: ErrorCode::PruneRefusedPackMissing,
                args: vec![
                    ("what".to_owned(), text(what.code())),
                    ("pack".to_owned(), text("c0ffee00")),
                ],
                detail: Some(detail.to_owned()),
            };
            assert_eq!(
                translate(event, &Redactor::default()),
                Some(EngineEvent::Failed(
                    FailureReason::PruneRefusedPackMissing {
                        what,
                        pack: "c0ffee00".to_owned(),
                        detail: detail.to_owned()
                    }
                ))
            );
        }
    }

    /// A pack ID that is also a job secret is masked in the argument, as in
    /// the detail, and the refusal keeps its code: the fault still parses,
    /// and the pack is only text the message shows (I4, #2231).
    #[test]
    fn a_pack_refusal_masks_a_secret_in_the_pack_and_keeps_its_code() {
        let text = |value: &str| api::MsgArg::Text(value.to_owned());
        let event = WorkerEvent::Failed {
            code: ErrorCode::PruneRefusedPackMissing,
            args: vec![
                ("what".to_owned(), text(PackFault::Missing.code())),
                ("pack".to_owned(), text("c0ffee00")),
            ],
            detail: Some("Pack `c0ffee00` does not exist.".to_owned()),
        };
        let Some(EngineEvent::Failed(FailureReason::PruneRefusedPackMissing {
            what,
            pack,
            detail,
        })) = translate(event, &redactor_of(&["c0ffee00"]))
        else {
            panic!("the refusal lost its code");
        };
        assert_eq!(what, PackFault::Missing);
        assert!(!pack.contains("c0ffee00"), "{pack}");
        assert!(!detail.contains("c0ffee00"), "{detail}");
    }

    /// A pack refusal whose arguments are missing, or name no fault, can't
    /// name the pack: it stays the failure in rustic's words (#2231).
    #[test]
    fn a_pack_refusal_without_its_arguments_stays_rustics_failure() {
        let detail = "Pack `c0ffee00` does not exist.";
        let text = |value: &str| api::MsgArg::Text(value.to_owned());
        for args in [
            Vec::new(),
            vec![("what".to_owned(), text("missing"))],
            vec![("pack".to_owned(), text("c0ffee00"))],
            vec![
                ("what".to_owned(), text("gone")),
                ("pack".to_owned(), text("c0ffee00")),
            ],
            vec![
                ("what".to_owned(), api::MsgArg::Count(1)),
                ("pack".to_owned(), text("c0ffee00")),
            ],
        ] {
            let event = WorkerEvent::Failed {
                code: ErrorCode::PruneRefusedPackMissing,
                args: args.clone(),
                detail: Some(detail.to_owned()),
            };
            assert_eq!(
                translate(event, &Redactor::default()),
                Some(EngineEvent::Failed(FailureReason::EngineFailed {
                    detail: detail.to_owned()
                })),
                "{args:?}"
            );
        }
    }

    /// A read that met data the index doesn't list keeps whether no index
    /// file lists it or it awaits recovery, with rustic's words (#2229).
    #[test]
    fn a_read_that_met_data_the_index_doesnt_list_keeps_how_it_stands() {
        let detail = "Tree ID `5ca1ab1e` not found in index";
        for (code, reason) in [
            (
                ErrorCode::RepositoryIndexIncomplete,
                FailureReason::IndexIncomplete {
                    detail: detail.to_owned(),
                },
            ),
            (
                ErrorCode::RepositoryDataAwaitingRecovery,
                FailureReason::DataAwaitingRecovery {
                    detail: detail.to_owned(),
                },
            ),
        ] {
            let event = WorkerEvent::Failed {
                code,
                args: Vec::new(),
                detail: Some(detail.to_owned()),
            };
            assert_eq!(
                translate(event, &Redactor::default()),
                Some(EngineEvent::Failed(reason))
            );
        }
    }

    /// A prune told no and one that had no answer stay apart: only the first
    /// says the lease lapsed (decision 161).
    #[test]
    fn a_prune_stopped_at_its_first_delete_keeps_why() {
        for (code, reason) in [
            (
                ErrorCode::MaintenanceLeaseLapsed,
                FailureReason::LeaseLapsed,
            ),
            (
                ErrorCode::MaintenanceDeletionUnanswered,
                FailureReason::DeletionUnanswered,
            ),
        ] {
            let event = WorkerEvent::Failed {
                code,
                args: Vec::new(),
                detail: Some("the daemon didn't answer in time".to_owned()),
            };
            assert_eq!(
                translate(event, &Redactor::default()),
                Some(EngineEvent::Failed(reason))
            );
        }
    }

    /// A prune whose worker couldn't take its deletion hold keeps the
    /// operating system's words, and says nothing of the daemon's answer
    /// (#2214).
    #[test]
    fn a_prune_that_couldnt_take_its_hold_keeps_why() {
        assert_eq!(
            translate(
                failed_saying(
                    ErrorCode::MaintenanceDeletionUnheld,
                    "Permission denied (os error 13)"
                ),
                &Redactor::default()
            ),
            Some(EngineEvent::Failed(FailureReason::DeletionUnheld {
                detail: "Permission denied (os error 13)".to_owned()
            }))
        );
    }

    /// No repository config found keeps the engine's words, masked of the
    /// job's secrets: they name where it looked (#525).
    #[test]
    fn no_repository_config_found_keeps_the_engines_masked_words() {
        let redactor = redactor_of(&["hunter2-demo"]);
        assert_eq!(
            translate(
                failed_saying(
                    ErrorCode::RepositoryConfigNotFound,
                    "No repository config file found for `rest:http://ann:hunter2-demo@nas/`."
                ),
                &redactor
            ),
            Some(EngineEvent::Failed(
                FailureReason::RepositoryConfigNotFound {
                    detail: "No repository config file found for `rest:http://ann:***@nas/`."
                        .to_owned()
                }
            ))
        );
    }

    /// The worker rejects a spec before it has the job's secrets to mask
    /// with, and a deserialization error can quote the value it choked on.
    #[test]
    fn what_a_rejected_job_spec_quotes_of_the_jobs_secrets_is_masked() {
        let redactor = redactor_of(&["hunter2-demo"]);
        assert_eq!(
            translate(
                failed_saying(
                    ErrorCode::InvalidJobSpec,
                    "invalid type: string \"hunter2-demo\", expected u64 at line 1 column 90"
                ),
                &redactor
            ),
            Some(EngineEvent::Failed(FailureReason::JobRejected {
                detail: "invalid type: string \"***\", expected u64 at line 1 column 90".to_owned()
            }))
        );
    }

    #[test]
    fn what_any_other_failure_says_of_the_jobs_secrets_is_masked_too() {
        let redactor = redactor_of(&["hunter2-demo"]);
        for code in [
            ErrorCode::OperationFailed,
            ErrorCode::EngineUnavailable,
            ErrorCode::EngineExited,
            ErrorCode::ProtocolViolated,
            ErrorCode::EngineStartTimedOut,
            ErrorCode::EngineExitTimedOut,
            ErrorCode::DaemonStopped,
            ErrorCode::DaemonShutDown,
            ErrorCode::Superseded,
            ErrorCode::PlanRemoved,
            ErrorCode::PlanMoved,
            ErrorCode::OwedRunMissed,
            ErrorCode::ConfigUnusable,
            ErrorCode::Unknown,
        ] {
            assert_eq!(
                translate(
                    failed_saying(code, "could not open with hunter2-demo"),
                    &redactor
                ),
                Some(EngineEvent::Failed(FailureReason::EngineFailed {
                    detail: "could not open with ***".to_owned()
                })),
                "{code:?}"
            );
        }
    }

    #[test]
    fn a_warning_hides_the_jobs_secrets_in_every_text_it_carries() {
        let redactor = redactor_of(&["hunter2-demo"]);
        let warning = WorkerEvent::Warning {
            item: Some("/home/demo/hunter2-demo.txt".to_owned()),
            during: "reading hunter2-demo".to_owned(),
            code: WarningCode::SourceUnreadable,
            detail: "denied for hunter2-demo".to_owned(),
        };
        assert_eq!(
            translate(warning, &redactor),
            Some(EngineEvent::Warning(Warning {
                kind: WarningKind::SourceUnreadable,
                item: Some("/home/demo/***.txt".to_owned()),
                during: "reading ***".to_owned(),
                detail: "denied for ***".to_owned(),
            }))
        );
    }

    #[test]
    fn a_warning_without_an_item_stays_without_one() {
        let warning = WorkerEvent::Warning {
            item: None,
            during: "scan".to_owned(),
            code: WarningCode::Unknown,
            detail: "odd".to_owned(),
        };
        assert_eq!(
            translate(warning, &redactor_of(&["hunter2-demo"])),
            Some(EngineEvent::Warning(Warning {
                kind: WarningKind::Other,
                item: None,
                during: "scan".to_owned(),
                detail: "odd".to_owned(),
            }))
        );
    }

    /// What a check found comes back as the kind of its level, and a fake
    /// job that plays one sends the code it came as.
    #[test]
    fn a_checks_findings_keep_their_level_both_ways() {
        for (code, kind, detail) in [
            (
                WarningCode::CheckWarning,
                WarningKind::CheckWarning,
                "pack 5ca1ab1e: odd",
            ),
            (
                WarningCode::CheckError,
                WarningKind::CheckError,
                "pack 5ca1ab1e: Hash mismatch.",
            ),
            (
                WarningCode::CheckPacksUnindexed,
                WarningKind::CheckPacksUnindexed,
                "2",
            ),
            (
                WarningCode::CheckIndexMismatch,
                WarningKind::CheckIndexMismatch,
                "missing none 5ca1ab1e 4096",
            ),
            (
                WarningCode::CheckPackTimeUnset,
                WarningKind::CheckPackTimeUnset,
                "5ca1ab1e",
            ),
            (
                WarningCode::RepositoryIndexIncomplete,
                WarningKind::RepositoryIndexIncomplete,
                "2: dir \"x\" subtree blob 5ca1ab1e is missing in index",
            ),
            (
                WarningCode::RepositoryDataAwaitingRecovery,
                WarningKind::RepositoryDataAwaitingRecovery,
                "1: file \"y\" blob 5ca1ab1e is missing in index",
            ),
        ] {
            let found = WorkerEvent::Warning {
                item: None,
                during: "check".to_owned(),
                code,
                detail: detail.to_owned(),
            };
            assert_eq!(
                translate(found, &redactor_of(&["hunter2-demo"])),
                Some(EngineEvent::Warning(Warning {
                    kind,
                    item: None,
                    during: "check".to_owned(),
                    detail: detail.to_owned(),
                }))
            );
            let played = job_kind(Job::Fake(FakeJob {
                steps: 0,
                step_delay: Duration::ZERO,
                warnings: vec![Warning {
                    kind,
                    item: None,
                    during: "check".to_owned(),
                    detail: String::new(),
                }],
                end: FakeEnd::Succeed,
                deadline_budget: None,
            }));
            let Ok(JobKind::Fake(spec)) = played else {
                panic!("not a fake job: {played:?}");
            };
            assert_eq!(
                spec.warnings.iter().map(|w| w.code).collect::<Vec<_>>(),
                [code]
            );
        }
    }

    /// A finding Ladderback words whose facts a secret's mask changed no
    /// longer reads as its code's arguments, so it comes back at its level
    /// in the masked words, as every other finding: no event or record of
    /// it lacks the arguments its code's message needs.
    #[test]
    fn a_worded_finding_whose_facts_a_mask_changed_comes_back_at_its_level() {
        for (code, detail, kind, masked) in [
            (
                WarningCode::CheckIndexMismatch,
                "size none 5ca1ab1e 4096 4103",
                WarningKind::CheckError,
                "size none *** 4096 4103",
            ),
            (
                WarningCode::CheckPackTimeUnset,
                "5ca1ab1e",
                WarningKind::CheckError,
                "***",
            ),
            (
                WarningCode::CheckPacksUnindexed,
                "5ca1ab1e",
                WarningKind::CheckWarning,
                "***",
            ),
            (
                WarningCode::RepositoryIndexIncomplete,
                "5ca1ab1e: words",
                WarningKind::CheckError,
                "***: words",
            ),
            (
                WarningCode::RepositoryDataAwaitingRecovery,
                "5ca1ab1e:",
                WarningKind::CheckError,
                "***:",
            ),
            // A mask in rustic's words leaves the count, so the finding
            // keeps its code.
            (
                WarningCode::RepositoryIndexIncomplete,
                "2: blob 5ca1ab1e is missing in index",
                WarningKind::RepositoryIndexIncomplete,
                "2: blob *** is missing in index",
            ),
        ] {
            let found = WorkerEvent::Warning {
                item: None,
                during: "check".to_owned(),
                code,
                detail: detail.to_owned(),
            };
            assert_eq!(
                translate(found, &redactor_of(&["5ca1ab1e"])),
                Some(EngineEvent::Warning(Warning {
                    kind,
                    item: None,
                    during: "check".to_owned(),
                    detail: masked.to_owned(),
                })),
                "{code:?}"
            );
        }
    }

    /// A backup's warning that it read files again keeps its kind only with
    /// a count its message can read. A count a secret's mask changed, as a
    /// repository password `3` changes the count of three files read again,
    /// or a detail that isn't a count, comes back as a warning this version
    /// can't describe, in the masked words: no event or record of it lacks
    /// its message's `count`, and the backup still isn't green (invariant
    /// I11, decision 223).
    #[test]
    fn a_parent_data_reread_keeps_its_kind_only_with_a_count_it_can_read() {
        let found = |detail: &str| WorkerEvent::Warning {
            item: None,
            during: "backup".to_owned(),
            code: WarningCode::ParentDataReread,
            detail: detail.to_owned(),
        };
        let kept = |kind, detail: &str| {
            Some(EngineEvent::Warning(Warning {
                kind,
                item: None,
                during: "backup".to_owned(),
                detail: detail.to_owned(),
            }))
        };
        assert_eq!(
            translate(found("3"), &redactor_of(&["hunter2-demo"])),
            kept(WarningKind::ParentDataReread, "3")
        );
        assert_eq!(
            translate(found("3"), &redactor_of(&["3"])),
            kept(WarningKind::Other, "***")
        );
        assert_eq!(
            translate(found("many"), &redactor_of(&["hunter2-demo"])),
            kept(WarningKind::Other, "many")
        );
    }

    /// A fake engine plays a backup's warning that it read files again back
    /// under its own code, as a worker sends it (I11, decision 223).
    #[test]
    fn a_fake_parent_data_reread_plays_back_under_its_code() {
        let played = job_kind(Job::Fake(FakeJob {
            steps: 0,
            step_delay: Duration::ZERO,
            warnings: vec![Warning {
                kind: WarningKind::ParentDataReread,
                item: None,
                during: "backup".to_owned(),
                detail: "3".to_owned(),
            }],
            end: FakeEnd::Succeed,
            deadline_budget: None,
        }));
        let Ok(JobKind::Fake(spec)) = played else {
            panic!("not a fake job: {played:?}");
        };
        assert_eq!(
            spec.warnings.iter().map(|w| w.code).collect::<Vec<_>>(),
            [WarningCode::ParentDataReread]
        );
    }

    /// A progress bar's text is rustic's, and what leaves the adapter is the
    /// step it names, never the text: a text that carries a secret names no
    /// step, so nothing of it goes on (I4). The masked text is what names
    /// the step, so one of rustic's own texts a mask changed names none.
    #[test]
    fn a_progress_text_carrying_a_secret_is_never_forwarded_as_text() {
        let redactor = redactor_of(&["CANARY-step-secret", "unindexed"]);
        for (text, step) in [
            ("reading index...", Some(OperationStep::ReadingIndex)),
            ("reading index... CANARY-step-secret", None),
            ("CANARY-step-secret", None),
            ("removing unindexed packs...", None),
            (
                "removing old data packs...",
                Some(OperationStep::DeletingUnusedData),
            ),
        ] {
            let begun = translate(
                WorkerEvent::ProgressStart {
                    key: 1,
                    kind: ProgressKind::Bytes,
                    prefix: text.to_owned(),
                },
                &redactor,
            );
            assert_eq!(
                begun,
                Some(EngineEvent::Progress(ProgressEvent::Begin {
                    key: 1,
                    kind: AppProgressKind::Bytes,
                    step,
                })),
                "{text:?}"
            );
            let titled = translate(
                WorkerEvent::ProgressTitle {
                    key: 1,
                    title: text.to_owned(),
                },
                &redactor,
            );
            assert_eq!(
                titled,
                Some(EngineEvent::Progress(ProgressEvent::Title { key: 1, step })),
                "{text:?}"
            );
            let told = format!("{begun:?} {titled:?}");
            assert!(!told.contains("CANARY"), "{told}");
        }
    }

    /// The worker can refuse a spec before it has the job's secrets to mask
    /// with, and what it says then can quote one.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_rejected_job_spec_that_quotes_the_jobs_password_is_masked_in_the_failure() {
        let rejection = failed_saying(
            ErrorCode::InvalidJobSpec,
            "invalid type: string \"hunter2-demo\", expected a map",
        );
        let events = answered(
            identify("hunter2-demo", &[]),
            None,
            "rejecting",
            &[line_of(&rejection)],
        )
        .await;
        assert_eq!(
            events,
            [EngineEvent::Failed(FailureReason::JobRejected {
                detail: "invalid type: string \"***\", expected a map".to_owned()
            })]
        );
    }

    /// What a worker logs goes to the daemon's log as it says it.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_log_line_from_the_worker_hides_the_jobs_secrets() {
        capture_the_worker_log();
        let log_line = WorkerEvent::Log {
            level: Level::Info,
            message: "log one: hunter2-demo".to_owned(),
        };
        let events = answered(
            identify("hunter2-demo", &[]),
            None,
            "logging",
            &[line_of(&log_line), result_line()],
        )
        .await;
        assert_matches!(events.as_slice(), [EngineEvent::Succeeded(_)]);
        let line = logged_soon(log::Level::Info, |text| text.starts_with("log one:"))
            .await
            .expect("the worker's log line never reached the log");
        assert_eq!(line, "log one: ***");
    }
}
