//! The catalog the API asks of the daemon (technical design §4.2): the
//! configuration's plans and repositories, one repository's snapshots and a
//! folder of one of them, as the DTOs the pages show and the typed refusals
//! the routes answer with.

use std::collections::HashMap;
use std::sync::Arc;

use api::{ErrorCode, MsgArg};
use app::browse::{BrowseError, BrowseSnapshot};
use app::conditions::NameWatch;
use app::ports::{
    ConfigError, ConfigStore, Engine, EngineError, NormalizeSources, OperationStore, ScheduleStore,
    SecretResolver, SnapshotSummary, config_unusable,
};
use app::reads::ReadTurns;
use app::repositories::CreateOffers;
use app::secrets::ResolveRepository;
use app::snapshots::{ListSnapshots, SnapshotError};
use app::status::{ReadStatus, StatusError};
use async_trait::async_trait;
use domain::RepositoryAlias;
use domain::browse::FolderPath;
use domain::execution::FailureReason;
use domain::find::{NamePattern, SearchAnswer, SearchCaps, SearchStop};
use domain::planning::{
    InterfaceKind, Link, Location, LocationRule, MixedLinkNote, NameFilter, Plan, RepositoryConfig,
    RepositorySettings, RuleNote,
};
use domain::secrets::SecretRef;
use domain::{PlanId, SnapshotId};
use http_adapter::{Catalog, CatalogError, FolderError, SecretRefusal, SnapshotsError};
use platform::SystemClock;
use secrets::SystemSecrets;

use super::{
    exposed_args, failure_redactor, inline_secret_warning, inline_secret_warnings,
    log_secret_warning, maintenance, never_matching_glob_warnings, new_operation,
    redacted_location, secret_refusal, summary, text, too_much_to_mask,
};

/// The catalog the API asks of the daemon (§4.2): the configuration's plans,
/// with the scheduler's planned runs, and repositories, and one repository's
/// snapshots, listed live through the engine (§9: a read stores nothing and
/// takes no slot). Which repositories a row offers to create is read from
/// the operation log (decision 53).
pub(super) struct ConfigCatalog {
    pub(super) config: Arc<dyn ConfigStore>,
    /// What reads the repositories' secrets: the daemon's, whose password
    /// commands start behind the guard it built at its start.
    pub(super) secrets: Arc<SystemSecrets>,
    pub(super) engine: Arc<dyn Engine>,
    pub(super) operations: Arc<dyn OperationStore>,
    pub(super) schedules: Arc<dyn ScheduleStore>,
    /// Whether this machine reads the Wi-Fi network's name, for the notes
    /// on rules that name networks (decision 80).
    pub(super) link: Arc<NameWatch>,
    /// A plan's sources as the backup walks them, which its globs are read
    /// against (#510).
    pub(super) sources: Arc<dyn NormalizeSources>,
    /// The turns to read a folder of a snapshot, which every browse shares
    /// (decision 102).
    pub(super) reads: Arc<ReadTurns>,
    /// The turns to list a repository's snapshots, which every listing
    /// shares (#710).
    pub(super) listings: Arc<ReadTurns>,
    /// What a paired machine's standing on each repository is read from
    /// (§7.3, decision 210). None in a build without the hub.
    pub(super) paired: Option<Paired>,
}

/// What a paired machine's maintenance standing is read from (decision
/// 210).
pub(super) struct Paired {
    /// The hub's leases the machine maintains under (§7.3).
    pub(super) leases: Arc<app::leases::MaintenanceLeases>,
    /// What the hub last said of this machine: whether it holds it
    /// pending, which its standing says first.
    pub(super) heard: Arc<app::pairing::HeardFromHub>,
    /// Since when each repository's listing before a sync has failed, which
    /// its standing names.
    pub(super) listings_due: Arc<app::others_snapshots::ListingsDue>,
}

#[async_trait]
impl Catalog for ConfigCatalog {
    async fn status(
        &self,
        full_disk_access: api::FullDiskAccessStateDto,
    ) -> Result<api::StatusDto, CatalogError> {
        let listed = self.plans().await?;
        let mut read = ReadStatus::new(
            Arc::clone(&self.config),
            Arc::clone(&self.operations),
            Arc::clone(&self.schedules),
            Arc::new(SystemClock),
            domain::TimeZone::system(),
            Arc::new(platform::keyring_reach::OsKeyringReach::system()),
        );
        if let Some(paired) = &self.paired {
            read = read.with_leases(Arc::clone(&paired.leases));
        }
        let status = read.read().await.map_err(|error| match error {
            StatusError::Config(error) => catalog_refusal(*error),
            // The log's own words say what it couldn't do, as the history
            // tells it.
            StatusError::Store(
                app::ports::StoreError::Unavailable { detail }
                | app::ports::StoreError::Corrupt { detail },
            ) => CatalogError::Unavailable {
                code: ErrorCode::OperationFailed,
                args: Vec::new(),
                detail: Some(detail),
            },
        })?;
        let mut standings: HashMap<String, app::status::PlanStanding> = status
            .plans
            .into_iter()
            .map(|standing| (standing.plan.as_str().to_owned(), standing))
            .collect();
        // A plan the configuration gained or lost between the two readings
        // is left out until the next one.
        let plans = listed
            .plans
            .into_iter()
            .filter_map(|plan| {
                let standing = standings.remove(&plan.id)?;
                Some(api::PlanStatusDto {
                    plan,
                    last: standing.last.as_ref().and_then(summary),
                    last_success: standing.last_success.map(|success| api::LastSuccessDto {
                        operation: success.operation.id.as_uuid().hyphenated().to_string(),
                        finished_at: success.ended_at().to_string(),
                        ago_seconds: u64::try_from(success.ago.as_secs()).unwrap_or(0),
                    }),
                    overdue: standing.overdue,
                    state: Some(app::status::plan_state_dto(standing.state)),
                    activity: Some(app::status::plan_activity_dto(standing.activity)),
                })
            })
            .collect();
        Ok(api::StatusDto {
            plans,
            running: status.queue.iter().filter_map(summary).collect(),
            unreadable_repositories: status
                .unreadable
                .iter()
                .filter_map(|unreadable| {
                    Some(api::UnreadableRepositoryDto {
                        repository: unreadable.repository.as_str().to_owned(),
                        operation: summary(&unreadable.operation)?,
                    })
                })
                .collect(),
            full_disk_access,
            maintained: status.maintained.iter().map(maintained_dto).collect(),
            repository_attention: app::status::repository_attention_dto(
                &status.repository_attention,
            ),
            coverage: Some(app::status::coverage_dto(&status.coverage)),
            read_at: Some(status.read_at.to_string()),
            untold_failures: Some(app::status::untold_failures_dto(&status.untold_failures)),
        })
    }

    async fn plans(&self) -> Result<api::PlansDto, CatalogError> {
        let config = self.config.load().await.map_err(catalog_refusal)?;
        // A planned run that can't be read is no reason to hide the plans:
        // each scheduled one shows that it has none planned.
        let planned: HashMap<PlanId, domain::Timestamp> = match self.schedules.planned_runs().await
        {
            Ok(runs) => runs.into_iter().map(|run| (run.plan, run.at)).collect(),
            Err(error) => {
                log::warn!(
                    "the planned runs couldn't be read ({}); the plans are listed without them",
                    error.code()
                );
                HashMap::new()
            }
        };
        let mut plans = Vec::with_capacity(config.plans().len());
        for plan in config.plans() {
            let scheduled = plan.schedule.is_some();
            plans.push(api::PlanSummaryDto {
                id: plan.id.as_str().to_owned(),
                repository: plan.repository.as_str().to_owned(),
                scheduled,
                // A run kept for a plan whose schedule was just removed is
                // the scheduler's to forget, not a run.
                next_run: planned
                    .get(&plan.id)
                    .filter(|_| scheduled)
                    .map(ToString::to_string),
                warnings: never_matching_glob_warnings(plan, self.sources.as_ref())
                    .await
                    .into_iter()
                    .map(|(code, args)| api::WarningDto::new(code, args))
                    .collect(),
            });
        }
        Ok(api::PlansDto { plans })
    }

    async fn repositories(&self) -> Result<api::RepositoriesDto, CatalogError> {
        let config = self.config.load().await.map_err(catalog_refusal)?;
        let offered = self.offers(&config).await;
        // A rule is noted on a mixed link, and a rule that names networks
        // when the name can't be read: the first listing that has a rule
        // reads the link, and the name when one is named, once, in the
        // background, as the reads may take seconds.
        let rules = || {
            config
                .repositories()
                .values()
                .flat_map(|repository| repository.location_rules().into_iter().flatten())
        };
        if rules().next().is_some() {
            let names_asked = rules().any(LocationRule::asks_name);
            let link = Arc::clone(&self.link);
            tokio::spawn(async move { link.check_once(names_asked).await });
        }
        let reads_names = self.link.reads_names();
        let last_link = self.link.last_link();
        // Where this machine stands on maintaining each repository, on a
        // paired machine: why its maintenance is paused (decision 210).
        let standings = match &self.paired {
            Some(paired) => {
                paired
                    .leases
                    .standings(
                        &config,
                        paired.heard.approved(),
                        &paired.listings_due.failing_since(),
                    )
                    .await
            }
            None => std::collections::BTreeMap::new(),
        };
        Ok(api::RepositoriesDto {
            repositories: config
                .repositories()
                .iter()
                .map(|(alias, repository)| {
                    let plans: Vec<&Plan> = config
                        .plans()
                        .iter()
                        .filter(|plan| &plan.repository == alias)
                        .collect();
                    let mut row = listed_repository(
                        alias,
                        repository,
                        &plans,
                        reads_names,
                        offered.contains(alias),
                    );
                    row.warnings.extend(mixed_link_note(repository, last_link));
                    row.maintenance_standing = standings.get(alias).map(standing_dto);
                    row
                })
                .collect(),
        })
    }

    async fn snapshots(&self, alias: String) -> Result<api::SnapshotsDto, SnapshotsError> {
        // An alias no repository could have is as unknown as one the
        // configuration happens not to have.
        let alias = RepositoryAlias::parse(&alias).map_err(|_| SnapshotsError::Unknown)?;
        let config = self.config.load().await.map_err(|error| {
            config_unusable(error, |code, args, detail| SnapshotsError::Unavailable {
                code,
                args,
                detail,
            })
        })?;
        let repository = config.repository(&alias).ok_or(SnapshotsError::Unknown)?;
        let listing = ListSnapshots::new(
            Arc::clone(&self.engine),
            Arc::new(SystemClock),
            ResolveRepository::new(Arc::<SystemSecrets>::clone(&self.secrets))
                .telling(Arc::new(log_secret_warning)),
            Arc::clone(&self.listings),
        )
        .list(new_operation(), &alias, repository)
        .await;
        let listed = match listing {
            Ok(listed) => listed,
            Err(error) => {
                return Err(listing_refusal(
                    &alias,
                    &repository.settings,
                    error,
                    self.secrets.as_ref(),
                )
                .await);
            }
        };
        let snapshots = listed
            .iter()
            .filter_map(|snapshot| {
                snapshot_dto(snapshot)
                    .map_err(|problem| {
                        log::error!(
                            "a snapshot of {} the page cannot show: {problem:?}",
                            alias.as_str()
                        );
                    })
                    .ok()
            })
            .collect();
        Ok(api::SnapshotsDto {
            items: snapshots,
            next: None,
        })
    }

    async fn folder(
        &self,
        alias: String,
        snapshot: SnapshotId,
        folder: FolderPath,
        from: u64,
        most: u64,
    ) -> Result<api::FolderDto, FolderError> {
        // The repository is refused as its listing is (`snapshots`).
        let unknown = || FolderError::Repository(SnapshotsError::Unknown);
        let alias = RepositoryAlias::parse(&alias).map_err(|_| unknown())?;
        let config = self.config.load().await.map_err(|error| {
            FolderError::Repository(config_unusable(error, |code, args, detail| {
                SnapshotsError::Unavailable { code, args, detail }
            }))
        })?;
        let repository = config.repository(&alias).ok_or_else(unknown)?;
        let path = folder.to_string();
        let read = BrowseSnapshot::new(
            Arc::clone(&self.engine),
            Arc::new(SystemClock),
            ResolveRepository::new(Arc::<SystemSecrets>::clone(&self.secrets))
                .telling(Arc::new(log_secret_warning)),
            Arc::clone(&self.reads),
        )
        .folder(
            new_operation(),
            &alias,
            repository,
            snapshot,
            folder,
            from,
            most,
        )
        .await;
        let page = match read {
            Ok(page) => page,
            Err(error) => {
                return Err(folder_refusal(
                    "a folder of a snapshot",
                    &alias,
                    &repository.settings,
                    error,
                    self.secrets.as_ref(),
                )
                .await);
            }
        };
        Ok(api::FolderDto {
            path,
            entries: page.entries.into_iter().map(entry_dto).collect(),
            total: page.total,
            next: page.next,
        })
    }

    async fn find(
        &self,
        alias: String,
        pattern: NamePattern,
        plan: Option<PlanId>,
        caps: SearchCaps,
    ) -> Result<api::FindDto, SnapshotsError> {
        // The repository is refused as its listing is (`snapshots`).
        let alias = RepositoryAlias::parse(&alias).map_err(|_| SnapshotsError::Unknown)?;
        let config = self.config.load().await.map_err(|error| {
            config_unusable(error, |code, args, detail| SnapshotsError::Unavailable {
                code,
                args,
                detail,
            })
        })?;
        let repository = config.repository(&alias).ok_or(SnapshotsError::Unknown)?;
        let found = BrowseSnapshot::new(
            Arc::clone(&self.engine),
            Arc::new(SystemClock),
            ResolveRepository::new(Arc::<SystemSecrets>::clone(&self.secrets))
                .telling(Arc::new(log_secret_warning)),
            Arc::clone(&self.reads),
        )
        .find(
            new_operation(),
            &alias,
            repository,
            pattern.clone(),
            plan,
            caps,
        )
        .await;
        match found {
            Ok(answer) => Ok(find_dto(&pattern, answer)),
            Err(error) => {
                Err(
                    search_refusal(&alias, &repository.settings, error, self.secrets.as_ref())
                        .await,
                )
            }
        }
    }
}

/// The refusal of a search of `alias`'s snapshots: as a folder's read is
/// refused, which it reads as.
pub(super) async fn search_refusal(
    alias: &RepositoryAlias,
    settings: &RepositorySettings,
    error: BrowseError,
    secrets: &dyn SecretResolver,
) -> SnapshotsError {
    match folder_refusal("a search of the snapshots", alias, settings, error, secrets).await {
        FolderError::Repository(error) => error,
        // A search names no snapshot or folder, so it is never told either.
        FolderError::SnapshotUnknown | FolderError::FolderUnknown => SnapshotsError::Unavailable {
            code: ErrorCode::EngineUnavailable,
            args: Vec::new(),
            detail: None,
        },
    }
}

/// What a search found, as the wire carries it.
pub(super) fn find_dto(pattern: &NamePattern, answer: SearchAnswer) -> api::FindDto {
    api::FindDto {
        pattern: pattern.as_str().to_owned(),
        searched: answer
            .searched
            .into_iter()
            .map(|searched| api::SearchedDto {
                snapshot: searched.snapshot.as_str().to_owned(),
                time: searched.time.to_string(),
            })
            .collect(),
        left_out: answer.left_out,
        matches: answer
            .matches
            .into_iter()
            .map(|found| api::MatchDto {
                path: found.path.to_string(),
                display: found.display.into(),
                kind: kind_dto(found.kind),
                seen: found
                    .seen
                    .into_iter()
                    .map(|seen| api::SeenDto {
                        snapshot: seen.snapshot.as_str().to_owned(),
                        size: seen.size,
                        modified: seen.modified.map(|at| at.to_string()),
                    })
                    .collect(),
            })
            .collect(),
        stopped: answer.stopped.map(|stop| match stop {
            SearchStop::Snapshots => api::SearchStopDto::Snapshots,
            SearchStop::Matches => api::SearchStopDto::Matches,
            SearchStop::Time => api::SearchStopDto::Time,
        }),
    }
}

/// A listing, a folder read or a search the engine ran and failed, told by the code of
/// its failure as a read for maintenance tells it (#637): a wrong password is
/// `password-not-accepted`, no repository at the location 404, and a failure
/// in the engine's own words `operation-failed` with those words, which the
/// engine masked (#836). `None` for an engine that can't run, which the
/// caller tells as `engine-unavailable`, its words only in the log.
fn told_failure(reason: &FailureReason) -> Option<SnapshotsError> {
    use http_adapter::MaintenanceRefusal as M;
    match maintenance::failed(reason.clone()) {
        M::Unavailable {
            code: ErrorCode::EngineUnavailable,
            ..
        } => None,
        // Only a prune's plan is refused so, and a read here runs none: it
        // would still be a 422 failure in the engine's words.
        M::OperationFailed { detail } | M::Unprocessable { detail, .. } => {
            Some(SnapshotsError::OperationFailed { detail })
        }
        M::Unavailable { code, args, detail } => {
            Some(SnapshotsError::Unavailable { code, args, detail })
        }
        M::SecretRefused(refusal) => Some(SnapshotsError::SecretRefused(refusal)),
        M::RepositoryNotFound => Some(SnapshotsError::RepositoryNotFound),
        M::RepositoryConfigNotFound { detail } => {
            Some(SnapshotsError::RepositoryConfigNotFound { detail })
        }
        // `failed` gives none of these: they refuse a request before
        // anything runs, or time a read the listing times itself. Each is
        // named, so a refusal added later is decided here and is never told
        // as `engine-unavailable` unnoticed.
        M::UnknownRepository
        | M::NotOwner
        | M::NoLease
        | M::RecoveryHold
        | M::RecoveryHoldUnreadable
        | M::HeldByMachine { .. }
        | M::HeldByRemovedMachine
        | M::HubStarting { .. }
        | M::HubRecovering
        | M::HeldAfterLeaving { .. }
        | M::HoldAfterLeavingUnreadable
        | M::HubForked
        | M::HeldForMachineThatLeft { .. }
        | M::PruneHeld
        | M::ResticActive
        | M::UnknownPlan { .. }
        | M::Busy { .. }
        | M::KeepsNothing { .. }
        | M::AdoptionNoMatch
        | M::AdoptionAmbiguous { .. }
        | M::InvalidBody
        | M::SelectionChanged
        | M::DataFolderCopied
        | M::TimedOut => None,
    }
}

/// An entry of a snapshot's folder as the page is told of it.
fn entry_dto(entry: domain::browse::Entry) -> api::EntryDto {
    api::EntryDto {
        name: entry.name.into(),
        display: entry.display.into(),
        kind: kind_dto(entry.kind),
        size: entry.size,
        modified: entry.modified.map(|at| at.to_string()),
    }
}

fn kind_dto(kind: domain::browse::EntryKind) -> api::EntryKindDto {
    use domain::browse::EntryKind;
    match kind {
        EntryKind::Folder => api::EntryKindDto::Folder,
        EntryKind::File => api::EntryKindDto::File,
        EntryKind::Link => api::EntryKindDto::Link,
        EntryKind::Other => api::EntryKindDto::Other,
    }
}

/// A configuration the lists can't read, refused as a save of it is.
fn catalog_refusal(error: ConfigError) -> CatalogError {
    config_unusable(error, |code, args, detail| CatalogError::Unavailable {
        code,
        args,
        detail,
    })
}

/// The refusal of `what` (a read of a folder of a snapshot, or a search of
/// the snapshots) of `alias`, configured with `settings`, that failed with
/// `error`. A secret: its code and the words a command or the platform
/// gave, masked of every secret of the repository, in the log as in the
/// answer (I4). A read that ran out of time by its own code; a failure the
/// engine told by [`told_failure`]; the rest by its code alone, its masked
/// words in the log.
pub(super) async fn folder_refusal(
    what: &str,
    alias: &RepositoryAlias,
    settings: &RepositorySettings,
    error: BrowseError,
    secrets: &dyn SecretResolver,
) -> FolderError {
    use app::maintenance::MaintenanceError;
    let refused = |refusal: SecretRefusal| {
        log::warn!(
            "{what} of {} could not be read: {:?}{}",
            alias.as_str(),
            refusal.code,
            refusal
                .detail
                .as_deref()
                .map_or_default(|detail| format!(" ({detail})"))
        );
        FolderError::Repository(SnapshotsError::SecretRefused(refusal))
    };
    match error {
        BrowseError::SnapshotUnknown => FolderError::SnapshotUnknown,
        BrowseError::FolderUnknown => FolderError::FolderUnknown,
        BrowseError::Resolve(error) => refused(secret_refusal(&error, settings, secrets).await),
        BrowseError::Read(MaintenanceError::Failed(FailureReason::SecretsTooLargeToMask {
            field,
            limit,
        })) => refused(too_much_to_mask(field, limit)),
        BrowseError::Read(MaintenanceError::TimedOut) => {
            log::warn!("{what} of {} could not be read in time", alias.as_str());
            FolderError::Repository(SnapshotsError::TimedOut)
        }
        error => {
            if let BrowseError::Read(MaintenanceError::Failed(reason)) = &error
                && let Some(told) = told_failure(reason)
            {
                log::warn!("{what} of {} could not be read: {told:?}", alias.as_str());
                return FolderError::Repository(told);
            }
            let said = failure_redactor(settings, secrets)
                .await
                .redact(&format!("{error:?}"));
            log::warn!("{what} of {} could not be read: {said}", alias.as_str());
            FolderError::Repository(SnapshotsError::Unavailable {
                code: ErrorCode::EngineUnavailable,
                args: Vec::new(),
                detail: None,
            })
        }
    }
}

/// The refusal of a listing of the snapshots of `alias`, configured with
/// `settings`, that failed with `error`. A secret: its code and the words a
/// command or the platform gave, masked of every secret of the repository,
/// in the log as in the answer (I4). A read that ran out of time by its own
/// code; a failure the engine told by [`told_failure`]; the rest by its code
/// alone, its masked words in the log.
pub(super) async fn listing_refusal(
    alias: &RepositoryAlias,
    settings: &RepositorySettings,
    error: SnapshotError,
    secrets: &dyn SecretResolver,
) -> SnapshotsError {
    let refused = |refusal: SecretRefusal| {
        log::warn!(
            "the snapshots of {} could not be listed: {:?}{}",
            alias.as_str(),
            refusal.code,
            refusal
                .detail
                .as_deref()
                .map_or_default(|detail| format!(" ({detail})"))
        );
        SnapshotsError::SecretRefused(refusal)
    };
    match error {
        SnapshotError::Resolve(error) => refused(secret_refusal(&error, settings, secrets).await),
        SnapshotError::Engine(EngineError::SecretsTooLargeToMask { field, limit }) => {
            refused(too_much_to_mask(field, limit))
        }
        SnapshotError::TimedOut => {
            log::warn!(
                "the snapshots of {} could not be listed in time",
                alias.as_str()
            );
            SnapshotsError::TimedOut
        }
        error => {
            if let SnapshotError::Failed(reason) = &error
                && let Some(told) = told_failure(reason)
            {
                log::warn!(
                    "the snapshots of {} could not be listed: {told:?}",
                    alias.as_str()
                );
                return told;
            }
            let said = failure_redactor(settings, secrets)
                .await
                .redact(&format!("{error:?}"));
            log::warn!(
                "the snapshots of {} could not be listed: {said}",
                alias.as_str()
            );
            SnapshotsError::Unavailable {
                code: ErrorCode::EngineUnavailable,
                args: Vec::new(),
                detail: None,
            }
        }
    }
}

impl ConfigCatalog {
    /// The repositories whose rows offer to create them (decision 53). A log
    /// that can't be read offers none: the list is still shown, and Create
    /// is never offered on a guess.
    async fn offers(
        &self,
        config: &domain::planning::AgentConfig,
    ) -> std::collections::BTreeSet<RepositoryAlias> {
        match CreateOffers::new(Arc::clone(&self.operations))
            .offered(config)
            .await
        {
            Ok(offered) => offered,
            Err(error) => {
                log::warn!(
                    "the operation log could not be read, so no repository is offered to be created: {}",
                    error.code()
                );
                std::collections::BTreeSet::new()
            }
        }
    }
}

/// A listed snapshot as the page is told of it, with what the engine cut
/// from it said.
pub(super) fn snapshot_dto(
    snapshot: &SnapshotSummary,
) -> Result<api::SnapshotDto, api::InvalidSnapshot> {
    api::SnapshotDto::new(
        snapshot.id.as_str().to_owned(),
        snapshot.time.to_string(),
        snapshot.hostname.clone(),
        snapshot.label.clone(),
        snapshot.tags.clone(),
        snapshot.paths.clone(),
    )
    .map(|dto| {
        dto.truncated(snapshot.paths_truncated, snapshot.tags_truncated)
            .taken_at_offset(snapshot.offset)
    })
}

/// The Repositories page's note on `repository` while `link`, the link the
/// daemon last read, is mixed and the entry has a rule (decision 80): the
/// kind of link each family's traffic leaves by, never an interface's name.
pub(super) fn mixed_link_note(
    repository: &RepositoryConfig,
    link: Option<Link>,
) -> Option<api::WarningDto> {
    let kind = |kind| {
        text(match kind {
            InterfaceKind::Wired => "wired",
            InterfaceKind::WiFi => "wifi",
            InterfaceKind::Other => "other",
        })
    };
    repository
        .link_note(link)
        .map(|MixedLinkNote { ipv4, ipv6 }| api::WarningDto {
            code: api::WarningCode::LocationRuleMixedLink,
            args: [
                ("ipv4".to_owned(), kind(ipv4)),
                ("ipv6".to_owned(), kind(ipv6)),
                ("locations".to_owned(), text(repository.locations_code())),
            ]
            .into(),
        })
}

/// A configured entry as the repositories list shows it: its row, with the
/// secrets each further location writes as text by its position; for an
/// entry reached at several locations, each location in order with its
/// rule; a warning for each location that sends its credentials where an
/// impostor could read them, by position, cause and whether it has a rule,
/// never the address; and the notes about what the locations' rules mean
/// for `plans`, the plans that back up to it (decision 80). The warnings
/// and notes of a repository of one location say so, for its row lists no
/// locations.
pub(super) fn listed_repository(
    alias: &RepositoryAlias,
    repository: &RepositoryConfig,
    plans: &[&Plan],
    reads_names: bool,
    create_offered: bool,
) -> api::RepositoryDto {
    let mut row = repository_row(
        alias,
        &repository.settings,
        repository.maintenance,
        create_offered,
    );
    let dto = |code, args: Vec<(&'static str, MsgArg)>| api::WarningDto {
        code,
        args: args
            .into_iter()
            .map(|(name, value)| (name.to_owned(), value))
            .collect(),
    };
    // The row holds the first location's secrets already.
    row.warnings.extend(
        inline_secret_warnings(repository)
            .into_iter()
            .filter(|(position, _, _)| *position > 1)
            .map(|(_, code, args)| dto(code, args)),
    );
    row.warnings
        .extend(repository.location_warnings().into_iter().map(|warning| {
            dto(
                api::WarningCode::LocationPlainHttpCredentials,
                exposed_args(repository, warning),
            )
        }));
    let locations = || ("locations".to_owned(), text(repository.locations_code()));
    row.warnings.extend(
        repository
            .rule_notes(plans, reads_names)
            .into_iter()
            .map(|note| {
                let (code, args) = match note {
                    RuleNote::EveryLocationRuled => {
                        (api::WarningCode::LocationEveryRuled, vec![locations()])
                    }
                    RuleNote::LastRuledWithoutRetry { plan } => (
                        api::WarningCode::LocationLastRuledNoRetry,
                        vec![("plan".to_owned(), text(plan.as_str())), locations()],
                    ),
                    RuleNote::NameUnreadable { position } => (
                        api::WarningCode::LocationRuleNameUnreadable,
                        vec![("position".to_owned(), text(position)), locations()],
                    ),
                };
                api::WarningDto {
                    code,
                    args: args.into_iter().collect(),
                }
            }),
    );
    if repository.has_several_locations() {
        let first = Location {
            when: repository.locations.first_when.clone(),
            ..Location::of(&repository.settings)
        };
        row.locations = std::iter::once(first)
            .chain(repository.locations.further.iter().cloned())
            .zip(1u8..)
            .map(|(location, position)| listed_location(&location, position))
            .collect();
    }
    row
}

/// One location of an entry as the list shows it: its address masked, and
/// each option by name, with its value only when that is references alone.
fn listed_location(location: &Location, position: u8) -> api::LocationDto {
    let options = [
        ("options", &location.options),
        ("options-hot", &location.options_hot),
        ("options-cold", &location.options_cold),
    ]
    .into_iter()
    .flat_map(|(set, options)| {
        options
            .iter()
            .map(move |(name, value)| api::LocationOptionDto {
                set: set.to_owned(),
                name: name.clone(),
                reference: domain::secrets::only_references(value).then(|| value.clone()),
            })
    })
    .collect();
    api::LocationDto {
        position,
        repository: location.masked_address(),
        repo_hot: location.masked_repo_hot(),
        options,
        when: location
            .when
            .iter()
            .flat_map(LocationRule::alternatives)
            .map(|alternative| {
                let names = |filter: Option<&NameFilter>| {
                    filter.map_or_default(|filter| {
                        filter
                            .names()
                            .iter()
                            .map(|name| name.as_str().to_owned())
                            .collect()
                    })
                };
                let filter = alternative.names();
                api::LocationAlternativeDto {
                    network: alternative.kind().as_str().to_owned(),
                    only: names(filter.filter(|filter| matches!(filter, NameFilter::Only(_)))),
                    except: names(filter.filter(|filter| matches!(filter, NameFilter::Except(_)))),
                }
            })
            .collect(),
    }
}

/// One configured repository as a list shows it: its locations masked, and
/// where its password comes from, never the password (I4). `create_offered`
/// is whether its row offers to create it (decision 53).
pub(super) fn repository_row(
    alias: &RepositoryAlias,
    settings: &RepositorySettings,
    maintenance: domain::planning::Maintenance,
    create_offered: bool,
) -> api::RepositoryDto {
    api::RepositoryDto {
        alias: alias.as_str().to_owned(),
        maintenance: maintenance_requested(maintenance),
        maintained_here: domain::maintenance::Ownership::owned_here(maintenance),
        maintenance_standing: None,
        create_offered,
        repository: redacted_location(settings, &settings.repository),
        repo_hot: settings
            .repo_hot
            .as_deref()
            .map(|hot| redacted_location(settings, hot)),
        password: match &settings.password {
            SecretRef::Inline(_) => api::PasswordSourceDto::Inline,
            SecretRef::File { path, .. } => api::PasswordSourceDto::File { path: path.clone() },
            SecretRef::Keyring(entry) => api::PasswordSourceDto::Keyring {
                entry: entry.to_string(),
            },
            SecretRef::Env(name) => api::PasswordSourceDto::Env { name: name.clone() },
            // The program only: its arguments may hold the secret itself.
            SecretRef::Command(command) => api::PasswordSourceDto::Command {
                program: command.program().to_owned(),
            },
        },
        warnings: settings
            .inline_secrets()
            .iter()
            .map(|secret| {
                let (code, args) = inline_secret_warning(settings, secret, 1);
                api::WarningDto {
                    code,
                    args: args
                        .into_iter()
                        .map(|(name, value)| (name.to_owned(), value))
                        .collect(),
                }
            })
            .collect(),
        locations: Vec::new(),
    }
}

/// Who a repository's entry asks to maintain it, on the wire (§7.3).
fn maintenance_requested(
    maintenance: domain::planning::Maintenance,
) -> api::RepositoryMaintenanceDto {
    match maintenance {
        domain::planning::Maintenance::Local => api::RepositoryMaintenanceDto::Local,
        domain::planning::Maintenance::Hub => api::RepositoryMaintenanceDto::Hub,
        domain::planning::Maintenance::None => api::RepositoryMaintenanceDto::None,
    }
}

/// A repository maintained here, on the wire (decision 184, points 3, 6 and
/// 7): its last check, what it read as its summary keeps it, its kinds of
/// scheduled runs that didn't run three times in a row, each skipped or,
/// for a prune, refused before it ran, at least one skipped, and when each
/// of its scheduled runs is next due.
fn maintained_dto(maintained: &app::status::MaintainedRepository) -> api::MaintainedRepositoryDto {
    use domain::execution::skipped::SkipReason;
    use domain::planning::ScheduledMaintenance;
    let kind_dto = |kind: ScheduledMaintenance| match kind {
        ScheduledMaintenance::Check => api::ScheduledMaintenanceDto::Check,
        ScheduledMaintenance::Prune => api::ScheduledMaintenanceDto::Prune,
    };
    api::MaintainedRepositoryDto {
        repository: maintained.repository.as_str().to_owned(),
        last_check: maintained
            .last_check
            .as_ref()
            .map(|check| api::LastCheckDto {
                operation: check.operation.as_uuid().hyphenated().to_string(),
                finished_at: check.finished_at.to_string(),
                read: String::from(check.read),
                errors: check.errors,
                warnings: check.warnings,
            }),
        skipped_in_a_row: maintained
            .skipped_in_a_row
            .iter()
            .map(|row| api::SkippedInARowDto {
                kind: kind_dto(row.kind),
                reason: match row.reason {
                    SkipReason::HeldByBackups => api::SkipReasonDto::HeldByBackups,
                    SkipReason::RunGoing => api::SkipReasonDto::RunGoing,
                    SkipReason::OnBattery => api::SkipReasonDto::OnBattery,
                    SkipReason::Restart => api::SkipReasonDto::Restart,
                },
                skipped_at: row.skipped_at.to_string(),
            })
            .collect(),
        next_runs: maintained
            .next_runs
            .iter()
            .map(|next| api::NextMaintenanceRunDto {
                kind: kind_dto(next.kind),
                at: next.at.to_string(),
            })
            .collect(),
    }
}

/// The wire form of where a paired machine stands on maintaining one
/// repository (decision 210).
fn standing_dto(
    standing: &domain::maintenance::MaintenanceStanding,
) -> api::MaintenanceStandingDto {
    use domain::maintenance::{MaintenanceStanding, PauseReason};
    match standing {
        MaintenanceStanding::Maintaining { until, .. } => {
            api::MaintenanceStandingDto::Maintaining {
                until: until.to_string(),
            }
        }
        MaintenanceStanding::NotOurs { left_out } => api::MaintenanceStandingDto::NotOurs {
            left_out: *left_out,
        },
        MaintenanceStanding::Paused { reason, since } => {
            let mut until = None;
            let mut refused_at = None;
            let (reason, held_by, failing_since) = match reason {
                PauseReason::AwaitingApproval => {
                    (api::PauseReasonDto::AwaitingApproval, None, None)
                }
                PauseReason::AwaitingGrant => (api::PauseReasonDto::AwaitingGrant, None, None),
                PauseReason::Refused { held_by, at } => {
                    refused_at = at.map(|at| at.to_string());
                    (
                        api::PauseReasonDto::Refused,
                        held_by.as_ref().map(|name| name.as_str().to_owned()),
                        None,
                    )
                }
                PauseReason::Deferred => (api::PauseReasonDto::Deferred, None, None),
                PauseReason::LeftOutOfReport => (api::PauseReasonDto::LeftOutOfReport, None, None),
                PauseReason::NoRecordedId => (api::PauseReasonDto::NoRecordedId, None, None),
                PauseReason::ListingFailing { since } => {
                    (api::PauseReasonDto::ListingFailing, None, Some(*since))
                }
                PauseReason::LeaseExpired => (api::PauseReasonDto::LeaseExpired, None, None),
                PauseReason::HeldAfterLeaving { until: ends } => {
                    until = Some(ends.to_string());
                    (api::PauseReasonDto::HeldAfterLeaving, None, None)
                }
                PauseReason::HoldAfterLeavingUnreadable => {
                    (api::PauseReasonDto::HoldAfterLeavingUnreadable, None, None)
                }
                PauseReason::HubForked => (api::PauseReasonDto::HubForked, None, None),
            };
            api::MaintenanceStandingDto::Paused {
                reason,
                held_by,
                since: failing_since.or(*since).map(|since| since.to_string()),
                refused_at,
                until,
            }
        }
    }
}

#[cfg(test)]
mod standing_tests {
    use super::standing_dto;
    use domain::Timestamp;
    use domain::maintenance::{MaintenanceStanding, PauseReason};

    #[test]
    fn a_refusal_goes_to_the_page_dated_apart_from_its_pause() {
        let at = |seconds| Timestamp::from_second(seconds).unwrap();
        let dated = |refused_at| {
            standing_dto(&MaintenanceStanding::Paused {
                reason: PauseReason::Refused {
                    held_by: None,
                    at: refused_at,
                },
                since: Some(at(1_800_000_000)),
            })
        };
        assert_eq!(
            dated(Some(at(1_800_086_400))),
            api::MaintenanceStandingDto::Paused {
                reason: api::PauseReasonDto::Refused,
                held_by: None,
                since: Some(at(1_800_000_000).to_string()),
                refused_at: Some(at(1_800_086_400).to_string()),
                until: None,
            }
        );
        assert!(matches!(
            dated(None),
            api::MaintenanceStandingDto::Paused {
                refused_at: None,
                ..
            }
        ));
    }
}
