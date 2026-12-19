use super::*;
use domain::repository_activity::LockCheck;

/// Opens the repository and reports its ID, as a read: no operation, no
/// log row, no slot.
pub(super) async fn identify(
    engine: &dyn Engine,
    clock: &dyn Clock,
    op: OperationId,
    access: RepositoryAccess,
) -> Result<RepositoryId, MaintenanceError> {
    match run_read(engine, clock, op, Job::Identify(access)).await? {
        EngineResult::Repository { id } => Ok(id),
        _ => Err(MaintenanceError::Failed(FailureReason::EngineExited {
            exit_code: None,
        })),
    }
}

/// Lists the repository's snapshots, as a read, with the ID of the
/// repository the listing opened, as its start told it: what a lease is
/// judged by when the entry records no ID (#2453).
pub(super) async fn list(
    engine: &dyn Engine,
    clock: &dyn Clock,
    op: OperationId,
    access: RepositoryAccess,
) -> Result<(Vec<SnapshotSummary>, Option<RepositoryId>), MaintenanceError> {
    let (listed, _, opened) = list_seeing(engine, clock, op, access).await;
    listed.map(|snapshots| (snapshots, opened))
}

/// Lists the repository's snapshots, as a read, with what its looks at
/// its `locks/` showed together ([`LockCheck::together`]), which a listing
/// that fails may have told before it failed; `None` when no look was
/// told.
pub(super) async fn list_with_activity(
    engine: &dyn Engine,
    clock: &dyn Clock,
    op: OperationId,
    access: RepositoryAccess,
) -> (
    Result<Vec<SnapshotSummary>, MaintenanceError>,
    Option<LockCheck>,
) {
    let (listed, locks, _) = list_seeing(engine, clock, op, access).await;
    (listed, locks)
}

/// [`list_with_activity`], with the ID of the repository the listing
/// opened, as its start told it.
async fn list_seeing(
    engine: &dyn Engine,
    clock: &dyn Clock,
    op: OperationId,
    access: RepositoryAccess,
) -> (
    Result<Vec<SnapshotSummary>, MaintenanceError>,
    Option<LockCheck>,
    Option<RepositoryId>,
) {
    let mut locks: Option<LockCheck> = None;
    let mut opened: Option<RepositoryId> = None;
    let listed = run_read_seeing(engine, clock, op, Job::Ls(access), |event| match event {
        EngineEvent::Locks(found) => {
            locks = Some(locks.map_or(*found, |seen| seen.together(*found)));
        }
        EngineEvent::Started { repository, .. } => opened.clone_from(repository),
        _ => {}
    })
    .await
    .and_then(|result| match result {
        EngineResult::Snapshots(snapshots) => Ok(snapshots),
        _ => Err(MaintenanceError::Failed(FailureReason::EngineExited {
            exit_code: None,
        })),
    });
    (listed, locks, opened)
}

/// Runs `listing` in one of `turns`, the daemon's turns to list a
/// repository, as the snapshot list's listing does (#710): the wait counts
/// against [`READ_TIMEOUT`], and a turn that comes once the time is up
/// starts no listing. The turn ends with the listing.
pub(super) async fn in_listing_turn<T>(
    clock: &dyn Clock,
    turns: &ReadTurns,
    listing: impl Future<Output = Result<T, MaintenanceError>>,
) -> Result<T, MaintenanceError> {
    let deadline = clock.now() + READ_TIMEOUT;
    let in_turn = async {
        let _turn = turns.turn().await;
        if clock.now() >= deadline {
            return Err(MaintenanceError::TimedOut);
        }
        listing.await
    };
    let give_up = clock.sleep_until(deadline);
    // The listing first: one that is ready is never lost to a timer.
    select_biased! {
        listed = pin!(in_turn.fuse()) => listed,
        () = pin!(give_up.fuse()) => Err(MaintenanceError::TimedOut),
    }
}

/// Runs a read-only job to its end and reports its result. A read not
/// answered within [`READ_TIMEOUT`] is given up: dropping the job stops the
/// engine.
pub(crate) async fn run_read(
    engine: &dyn Engine,
    clock: &dyn Clock,
    op: OperationId,
    job: Job,
) -> Result<EngineResult, MaintenanceError> {
    run_read_seeing(engine, clock, op, job, |_| {}).await
}

/// Runs a read-only job as [`run_read`] does, showing `seen` each event
/// before its end.
async fn run_read_seeing(
    engine: &dyn Engine,
    clock: &dyn Clock,
    op: OperationId,
    job: Job,
    mut seen: impl FnMut(&EngineEvent) + Send,
) -> Result<EngineResult, MaintenanceError> {
    within_read_timeout(clock, async {
        let RunningJob { events, .. } = engine.run(op, job).await.map_err(engine_error)?;
        let mut events = events.fuse();
        while let Some(event) = events.next().await {
            seen(&event);
            match event {
                EngineEvent::Succeeded(result) => return Ok(result),
                // A refusal after an identify is answered as a refusal before it.
                EngineEvent::Failed(reason) => {
                    return Err(EngineError::try_from(reason)
                        .map_or_else(MaintenanceError::Failed, engine_error));
                }
                _ => {}
            }
        }
        Err(MaintenanceError::Failed(FailureReason::EngineExited {
            exit_code: None,
        }))
    })
    .await
}

/// Awaits a read of the repository, giving it up when [`READ_TIMEOUT`] has
/// passed on `clock` (dropping the read cancels what can be canceled).
pub(crate) async fn within_read_timeout<T>(
    clock: &dyn Clock,
    read: impl Future<Output = Result<T, MaintenanceError>>,
) -> Result<T, MaintenanceError> {
    within(clock, READ_TIMEOUT, read).await
}

/// Awaits a read of the repository, giving it up when `limit` has passed on
/// `clock`, as [`within_read_timeout`] does.
pub(crate) async fn within<T>(
    clock: &dyn Clock,
    limit: SignedDuration,
    read: impl Future<Output = Result<T, MaintenanceError>>,
) -> Result<T, MaintenanceError> {
    let give_up = clock.sleep_until(clock.now() + limit);
    // The read first: one that is ready is never lost to a timer.
    select_biased! {
        result = pin!(read.fuse()) => result,
        () = pin!(give_up.fuse()) => Err(MaintenanceError::TimedOut),
    }
}

pub(crate) fn engine_error(error: EngineError) -> MaintenanceError {
    match error {
        EngineError::Unavailable { detail } => MaintenanceError::Engine { detail },
        error @ (EngineError::StartTimedOut | EngineError::SecretsTooLargeToMask { .. }) => {
            MaintenanceError::Failed(FailureReason::from(error))
        }
    }
}

pub(super) fn sources_failed(error: SourcesError) -> MaintenanceError {
    let SourcesError::Unreadable { detail } = error;
    MaintenanceError::Engine { detail }
}

pub(super) fn retention_failed(error: RetentionError, plan: &PlanId) -> MaintenanceError {
    match error {
        RetentionError::Engine { detail } => MaintenanceError::Engine { detail },
        RetentionError::TimedOut => MaintenanceError::TimedOut,
        RetentionError::InvalidPolicy => MaintenanceError::InvalidRetention { plan: plan.clone() },
    }
}

#[cfg(test)]
#[cfg(feature = "fakes")]
mod read_timeout_tests;
