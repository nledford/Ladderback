use std::sync::Arc;

use async_trait::async_trait;
use domain::desktop::builds::Build;
use futures::StreamExt;

use crate::ports::{DaemonEvent, DaemonFeed, FeedError};

/// Sets up a daemon in a known state: a fake told what it runs, or the
/// real adapter over a daemon the harness started on a scratch data folder.
#[async_trait]
pub trait DaemonFeedHarness: Send + Sync {
    /// A feed over a daemon that answers, and the build it runs. Each call
    /// starts a daemon of its own, which the other calls act on.
    async fn answering(&self) -> (Arc<dyn DaemonFeed>, Build);
    /// Changes what the answering daemon's status shows.
    async fn change(&self);
    /// Stops the answering daemon.
    async fn stop(&self);
    /// A feed over a daemon that doesn't run.
    async fn stopped(&self) -> Arc<dyn DaemonFeed>;
    /// A feed over a daemon whose local client lacks Backups.
    async fn refusing(&self) -> Arc<dyn DaemonFeed>;
}

pub async fn run(harness: &dyn DaemonFeedHarness) {
    a_daemon_that_answers_gives_its_build_and_status(harness).await;
    its_events_say_when_its_status_changed(harness).await;
    a_daemon_that_stops_ends_its_events_and_answers_nothing(harness).await;
    a_daemon_that_doesn_t_run_answers_nothing(harness).await;
    a_local_client_without_backups_reads_nothing(harness).await;
}

async fn a_daemon_that_answers_gives_its_build_and_status(harness: &dyn DaemonFeedHarness) {
    let (feed, build) = harness.answering().await;
    assert_eq!(feed.build().await, Ok(build));
    assert!(feed.status().await.is_ok());
}

async fn its_events_say_when_its_status_changed(harness: &dyn DaemonFeedHarness) {
    let (feed, _) = harness.answering().await;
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

async fn a_daemon_that_stops_ends_its_events_and_answers_nothing(harness: &dyn DaemonFeedHarness) {
    let (feed, _) = harness.answering().await;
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
