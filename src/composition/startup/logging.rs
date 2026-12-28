use super::*;

/// Says in the log, once at load, each secret the configuration holds as
/// text (§10.2), in every location, and each location that sends its
/// credentials where whoever answers at its address can read them (§10.6):
/// the repository and the setting or the cause, in the catalog's words,
/// never the secret (I4) nor the address.
pub(super) fn log_inline_secrets(config: &domain::planning::AgentConfig) {
    let localizer = l10n::Localizer::new(&l10n::PosixEnv::from_process().preferences());
    for (alias, repository) in config.repositories() {
        let secrets = inline_secret_warnings(repository)
            .into_iter()
            .map(|(_, code, args)| (code, args));
        let exposed = repository.location_warnings().into_iter().map(|warning| {
            (
                WarningCode::LocationPlainHttpCredentials,
                exposed_args(repository, warning),
            )
        });
        for (code, args) in secrets.chain(exposed) {
            let message = localizer.warning(code, &args, None);
            log::warn!("repository {}: {message}", alias.as_str());
        }
    }
}

/// Says in the log, once at load, each glob of a plan that can never match
/// (#510): the plan, the glob and the whole path to write instead, read
/// against the plan's sources as the backup walks them.
pub(super) async fn log_never_matching_globs(
    config: &domain::planning::AgentConfig,
    sources: &dyn NormalizeSources,
) {
    let localizer = l10n::Localizer::new(&l10n::PosixEnv::from_process().preferences());
    for plan in config.plans() {
        for (code, args) in never_matching_glob_warnings(plan, sources).await {
            let message = localizer.warning(code, &args, None);
            log::warn!("{message}");
        }
    }
}

/// What telling an event left to report, as the log says it, by its code: a
/// notification that wasn't delivered, with the event, the rule, the channel
/// and why; or a configuration that couldn't be read, as its code's message
/// says it.
pub(crate) fn report_line(localizer: &l10n::Localizer, report: &Report) -> String {
    match report {
        Report::Undelivered(undelivered) => {
            let args = [
                ("event", text(undelivered.event.name())),
                ("rule", text(undelivered.rule.as_str())),
                ("channel", text(undelivered.channel.as_str())),
                ("reason", text(undelivered.reason.reason())),
            ];
            let message = localizer.warning(WarningCode::NotificationUndelivered, &args, None);
            format!("{:?}: {message}", WarningCode::NotificationUndelivered)
        }
        Report::ConfigUnavailable(error) => config_unusable(error.clone(), |code, args, detail| {
            let message = localizer.error(code, &args, detail.as_deref());
            format!("no notification was sent for an event: {code:?}: {message}")
        }),
        Report::OperationLogUnavailable => "no notification was sent for an event: the operation log could not be read; check the daemon log and store".to_owned(),
    }
}

/// Says in the log what became of the ID of a repository a job opened,
/// whose entry recorded none. It names the entry by its alias and the
/// repository by its ID, neither of which opens it (I4).
pub(in crate::composition) fn log_recording(recording: Recording) {
    match recording {
        Recording::Recorded { alias, id } => log::info!(
            "recorded the repository ID {} in the entry {} of the configuration: a job opened it",
            id.as_str(),
            alias.as_str()
        ),
        Recording::NotRecorded {
            alias,
            id,
            why: NotRecorded::SameRepository { other },
        } => log::warn!(
            "did not record the repository ID {} in the entry {} of the configuration: the entry {} records it, so the two entries are one repository; remove one of them",
            id.as_str(),
            alias.as_str(),
            other.as_str()
        ),
        Recording::NotRecorded { alias, id, why } => log::info!(
            "did not record the repository ID {} in the entry {} of the configuration ({why:?}); the next job that opens it tries again",
            id.as_str(),
            alias.as_str()
        ),
        Recording::NotInPlace { alias, id, why } => log::warn!(
            "did not record the repository ID {} in the entry {} of the configuration: it can't be added without changing something else in the file ({why:?}); the next job that opens it tries again",
            id.as_str(),
            alias.as_str()
        ),
        Recording::Busy { alias, id } => log::info!(
            "did not record the repository ID {} in the entry {} of the configuration: another change to it was being saved; the next job that opens it tries again",
            id.as_str(),
            alias.as_str()
        ),
        Recording::Failed { alias, id, error } => log::warn!(
            "did not record the repository ID {} in the entry {} of the configuration ({error:?}); the next job that opens it tries again",
            id.as_str(),
            alias.as_str()
        ),
    }
}

/// What the copy of an operation log an earlier release left into the
/// baseline tells the daemon's log (decision 170): where the old one is
/// kept, and the rows of each table the baseline's rules dropped as junk.
pub(super) fn log_baseline_copy(copy: &store::BaselineCopy) {
    let dropped: Vec<String> = copy
        .dropped
        .iter()
        .map(|dropped| format!("{} from {}", dropped.rows, dropped.table))
        .collect();
    log::info!(
        "copied the operation log an earlier version left at migration {} into this version's schema; the old log is kept at {}; rows dropped as junk: {}",
        copy.from_version,
        copy.kept.display(),
        if dropped.is_empty() {
            "none".to_owned()
        } else {
            dropped.join(", ")
        }
    );
    if let Some(detail) = &copy.unsynced {
        log::warn!(
            "the data folder couldn't be synced after the copied operation log took the old one's place ({detail}): a power loss now could bring the old log back, and the next start would copy it again"
        );
    }
}

/// What the choice of a location tells the daemon's log (decision 80): for
/// each job on a repository reached at several, which location it used and
/// why each earlier one was skipped, by position and outcome code, never an
/// address or a network's name.
pub(in crate::composition) fn log_location(report: LocationReport) {
    match report {
        LocationReport::ExposedCredentials {
            alias,
            position: Some(position),
            cause,
        } => log::warn!(
            "repository {}: location {position} sends its credentials where whoever answers at its address can read them ({})",
            alias.as_str(),
            cause.code()
        ),
        LocationReport::ExposedCredentials {
            alias,
            position: None,
            cause,
        } => log::warn!(
            "repository {}: this repository sends its credentials where whoever answers at its address can read them ({})",
            alias.as_str(),
            cause.code()
        ),
        LocationReport::OtherRepository { alias, position } => log::warn!(
            "repository {}: location {position} holds another repository, so it was not used",
            alias.as_str()
        ),
        LocationReport::Chosen { alias, record } => {
            let count = record.locations.len();
            let skipped: Vec<String> = record
                .locations
                .iter()
                .filter(|tried| {
                    !matches!(
                        tried.outcome,
                        LocationOutcome::Used | LocationOutcome::NotTried
                    )
                })
                .map(|tried| format!("location {} {}", tried.position, tried.outcome.code()))
                .collect();
            let skipped = if skipped.is_empty() {
                String::new()
            } else {
                format!(" (skipped: {})", skipped.join(", "))
            };
            match record.used() {
                Some(used) => {
                    log::info!(
                        "repository {}: used location {used} of {count}{skipped}",
                        alias.as_str()
                    );
                }
                None => {
                    log::warn!(
                        "repository {}: no location of {count} could be used{skipped}",
                        alias.as_str()
                    )
                }
            }
        }
    }
}
