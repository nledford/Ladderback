use std::sync::Arc;

use async_trait::async_trait;
use domain::desktop::builds::Build;
use domain::desktop::tray_state::{Live, LiveOperation, PlanReading, SkippedMaintenance};
use domain::execution::OperationKind;
use domain::execution::full_disk_access::FullDiskAccess;
use domain::execution::plan_state::PlanState;
use domain::{OperationId, PlanId};
use futures::StreamExt;
use futures::stream::BoxStream;

use crate::ports::{DaemonEvent, DaemonFeed, FeedError};

/// Sets up a daemon in a known state: a fake told what it runs, or the
/// real adapter over a daemon the harness started on a scratch data folder.
#[async_trait]
pub trait DaemonFeedHarness: Send + Sync {
    /// A feed over a daemon that answers, the build it runs, and the backup
    /// it runs: its one plan, `home`, last failed, and that plan's backup
    /// runs. Each call starts a daemon of its own, which the other calls
    /// act on.
    async fn answering(&self) -> (Arc<dyn DaemonFeed>, Build, OperationId);
    /// Changes what the answering daemon's status shows.
    async fn change(&self);
    /// Adds a plan to the answering daemon's configuration: the plan added.
    async fn add_plan(&self) -> PlanId;
    /// Queues a prune in the answering daemon's history: the operation
    /// queued.
    async fn queue_operation(&self) -> OperationId;
    /// Runs the answering daemon's Full Disk Access probe again, finding a
    /// different answer: the answer found.
    async fn check_full_disk_access(&self) -> FullDiskAccess;
    /// Skips a scheduled maintenance run in the answering daemon three times
    /// in a row: the run skipped.
    async fn skip_scheduled_maintenance(&self) -> SkippedMaintenance;
    /// The answering daemon's running backup reports how far it has come.
    async fn report_progress(&self);
    /// Stops the answering daemon.
    async fn stop(&self);
    /// A feed over a daemon that doesn't run.
    async fn stopped(&self) -> Arc<dyn DaemonFeed>;
    /// A feed over a daemon whose local client lacks Backups.
    async fn refusing(&self) -> Arc<dyn DaemonFeed>;
    /// A feed over a daemon that answers its status with what this build
    /// can't read.
    async fn garbling(&self) -> Arc<dyn DaemonFeed>;
}

pub async fn run(harness: &dyn DaemonFeedHarness) {
    a_daemon_that_answers_gives_its_build_and_status(harness).await;
    its_events_say_when_its_status_changed(harness).await;
    a_plan_added_is_followed_by_changed(harness).await;
    an_operation_queued_is_followed_by_changed(harness).await;
    full_disk_access_checked_is_followed_by_changed(harness).await;
    scheduled_maintenance_skipped_is_followed_by_changed(harness).await;
    its_events_carry_a_running_operation_s_progress(harness).await;
    a_status_that_cant_be_read_is_unreadable(harness).await;
    a_daemon_that_stops_ends_its_events_and_answers_nothing(harness).await;
    a_daemon_that_doesn_t_run_answers_nothing(harness).await;
    a_local_client_without_backups_reads_nothing(harness).await;
}

async fn a_daemon_that_answers_gives_its_build_and_status(harness: &dyn DaemonFeedHarness) {
    let (feed, build, backup) = harness.answering().await;
    assert_eq!(feed.build().await, Ok(build));
    let status = feed.status().await;
    assert!(status.is_ok(), "the daemon answers: {status:?}");
    let Ok(status) = status else { return };
    let plans: Vec<(&str, Option<PlanState>)> = status
        .plans
        .iter()
        .map(|PlanReading { plan, state }| (plan.as_str(), *state))
        .collect();
    assert_eq!(plans, [("home", Some(PlanState::Failed))]);
    assert_eq!(
        status.operations,
        [LiveOperation {
            operation: backup,
            kind: OperationKind::Backup,
            live: Live::Running,
        }]
    );
}

async fn its_events_say_when_its_status_changed(harness: &dyn DaemonFeedHarness) {
    let (feed, _, _) = harness.answering().await;
    let events = feed.follow().await;
    assert!(events.is_ok(), "the daemon answers");
    let Ok(events) = events else { return };
    harness.change().await;
    let changed = events
        .filter(|event| futures::future::ready(*event == DaemonEvent::Changed))
        .next()
        .await;
    assert_eq!(
        changed,
        Some(DaemonEvent::Changed),
        "the stream says the status changed before it ends"
    );
}

async fn a_plan_added_is_followed_by_changed(harness: &dyn DaemonFeedHarness) {
    let (feed, _, _) = harness.answering().await;
    let events = feed.follow().await;
    assert!(events.is_ok(), "the daemon answers");
    let Ok(events) = events else { return };
    let added = harness.add_plan().await;
    let status = feed.status().await;
    assert!(status.is_ok(), "the daemon answers: {status:?}");
    let Ok(status) = status else { return };
    let plans: Vec<&str> = status
        .plans
        .iter()
        .map(|reading| reading.plan.as_str())
        .collect();
    assert_eq!(
        plans,
        ["home", added.as_str()],
        "the status shows the plan added"
    );
    changed_before_it_ends(harness, events, "a plan is added").await;
}

async fn an_operation_queued_is_followed_by_changed(harness: &dyn DaemonFeedHarness) {
    let (feed, _, backup) = harness.answering().await;
    let events = feed.follow().await;
    assert!(events.is_ok(), "the daemon answers");
    let Ok(events) = events else { return };
    let queued = harness.queue_operation().await;
    let status = feed.status().await;
    assert!(status.is_ok(), "the daemon answers: {status:?}");
    let Ok(status) = status else { return };
    assert_eq!(
        status.operations,
        [
            LiveOperation {
                operation: queued,
                kind: OperationKind::Prune,
                live: Live::Queued,
            },
            LiveOperation {
                operation: backup,
                kind: OperationKind::Backup,
                live: Live::Running,
            },
        ],
        "the status shows the operation queued, newest first"
    );
    changed_before_it_ends(harness, events, "an operation is queued").await;
}

async fn full_disk_access_checked_is_followed_by_changed(harness: &dyn DaemonFeedHarness) {
    let (feed, _, _) = harness.answering().await;
    let events = feed.follow().await;
    assert!(events.is_ok(), "the daemon answers");
    let Ok(events) = events else { return };
    let found = harness.check_full_disk_access().await;
    let status = feed.status().await;
    assert!(status.is_ok(), "the daemon answers: {status:?}");
    let Ok(status) = status else { return };
    assert_eq!(
        status.full_disk_access,
        Some(found),
        "the status shows the answer"
    );
    changed_before_it_ends(harness, events, "Full Disk Access is checked").await;
}

async fn scheduled_maintenance_skipped_is_followed_by_changed(harness: &dyn DaemonFeedHarness) {
    let (feed, _, _) = harness.answering().await;
    let events = feed.follow().await;
    assert!(events.is_ok(), "the daemon answers");
    let Ok(events) = events else { return };
    let skipped = harness.skip_scheduled_maintenance().await;
    let status = feed.status().await;
    assert!(status.is_ok(), "the daemon answers: {status:?}");
    let Ok(status) = status else { return };
    assert_eq!(
        status.skipped_maintenance,
        [skipped],
        "the status shows the run skipped"
    );
    changed_before_it_ends(harness, events, "scheduled maintenance is skipped").await;
}

/// Stops the answering daemon and checks that `events` said its status
/// changed before they ended, after `what`. Stopping ends the stream, so a
/// feed that drops the hint fails here at once rather than waiting on.
async fn changed_before_it_ends(
    harness: &dyn DaemonFeedHarness,
    events: BoxStream<'static, DaemonEvent>,
    what: &str,
) {
    harness.stop().await;
    let told: Vec<DaemonEvent> = events.collect().await;
    assert!(
        told.contains(&DaemonEvent::Changed),
        "the stream says the status changed when {what}: {told:?}"
    );
}

async fn its_events_carry_a_running_operation_s_progress(harness: &dyn DaemonFeedHarness) {
    let (feed, _, backup) = harness.answering().await;
    let events = feed.follow().await;
    assert!(events.is_ok(), "the daemon answers");
    let Ok(events) = events else { return };
    harness.report_progress().await;
    let progress = events
        .filter(|event| futures::future::ready(matches!(event, DaemonEvent::Progress { .. })))
        .next()
        .await;
    assert!(
        matches!(progress, Some(DaemonEvent::Progress { operation, .. }) if operation == backup),
        "the stream carries the backup's progress: {progress:?}"
    );
}

async fn a_status_that_cant_be_read_is_unreadable(harness: &dyn DaemonFeedHarness) {
    let feed = harness.garbling().await;
    assert_eq!(feed.status().await, Err(FeedError::Unreadable));
}

async fn a_daemon_that_stops_ends_its_events_and_answers_nothing(harness: &dyn DaemonFeedHarness) {
    let (feed, _, _) = harness.answering().await;
    let events = feed.follow().await;
    assert!(events.is_ok(), "the daemon answers");
    let Ok(mut events) = events else { return };
    harness.stop().await;
    while let Some(event) = events.next().await {
        assert_ne!(
            event,
            DaemonEvent::Changed,
            "a stopped daemon changes nothing"
        );
    }
    assert_eq!(feed.build().await, Err(FeedError::NotAnswering));
    assert_eq!(feed.status().await, Err(FeedError::NotAnswering));
    assert_eq!(feed.follow().await.err(), Some(FeedError::NotAnswering));
}

async fn a_daemon_that_doesn_t_run_answers_nothing(harness: &dyn DaemonFeedHarness) {
    let feed = harness.stopped().await;
    assert_eq!(feed.build().await, Err(FeedError::NotAnswering));
    assert_eq!(feed.status().await, Err(FeedError::NotAnswering));
    assert_eq!(feed.follow().await.err(), Some(FeedError::NotAnswering));
}

async fn a_local_client_without_backups_reads_nothing(harness: &dyn DaemonFeedHarness) {
    let feed = harness.refusing().await;
    assert_eq!(feed.build().await, Err(FeedError::NoAccess));
    assert_eq!(feed.status().await, Err(FeedError::NoAccess));
    assert_eq!(feed.follow().await.err(), Some(FeedError::NoAccess));
}
