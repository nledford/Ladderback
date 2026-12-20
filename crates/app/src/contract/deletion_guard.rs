//! The `DeletionGuard` contract (I1; §7.3; #2214): the marker of each
//! prune that is deleting reads back as begun, across a reopening, until
//! its run ends it, or until its worker's deletion hold is free and the
//! markers are dropped. A marker whose hold its worker still holds, or
//! whose hold can't be opened, counts and is kept. One whose hold is gone
//! counts no more and is dropped: a worker takes its hold before it asks to
//! delete, so no worker can be deleting under a hold that isn't there.

use std::fmt;
use std::sync::Arc;

use async_trait::async_trait;
use domain::fleet::DeletionMarker;
use domain::{OperationId, RepositoryAlias, Timestamp, Uuid};

use crate::ports::DeletionGuard;

/// Opens a guard: a new, empty one, or the one before opened again on the
/// same place.
#[async_trait]
pub trait DeletionGuardHarness: Send + Sync {
    /// A guard that holds no marker yet.
    async fn empty(&self) -> Arc<dyn DeletionGuard>;
    /// The guard [`empty`](Self::empty) last gave, opened again, as after
    /// a crash of the daemon.
    async fn reopened(&self) -> Arc<dyn DeletionGuard>;
    /// Holds the deletion hold of the prune `operation` on the guard
    /// [`empty`](Self::empty) last gave, as its worker does from before it
    /// asks to delete; dropped, the hold is let go, as when the worker
    /// exits, and stays where it is.
    async fn worker_holds(&self, operation: OperationId) -> Box<dyn Send>;
    /// Leaves the deletion hold of the prune `operation` where it is but
    /// unopenable for writing, as one whose permissions were changed.
    async fn unopenable_hold(&self, operation: OperationId);
}

pub async fn run(harness: &dyn DeletionGuardHarness) {
    a_marker_reads_back_as_begun_after_a_reopening(harness).await;
    a_marker_begun_again_keeps_the_first(harness).await;
    the_longest_deleting_reads_first(harness).await;
    ending_a_deletion_drops_its_own_marker_only(harness).await;
    dropping_the_markers_keeps_those_whose_worker_may_still_delete(harness).await;
    a_marker_whose_worker_ended_no_longer_counts(harness).await;
    a_marker_whose_hold_is_gone_no_longer_counts(harness).await;
    a_marker_whose_hold_cant_be_opened_counts(harness).await;
    two_prunes_beginning_at_once_are_both_marked(harness).await;
}

/// The value of `result`, after a failed assertion if it is an error.
fn ok<T, E: fmt::Debug>(result: Result<T, E>, what: &str) -> Option<T> {
    let error = result.as_ref().err();
    assert!(error.is_none(), "{what}: {error:?}");
    result.ok()
}

fn operation(number: u128) -> OperationId {
    OperationId::from_uuid(Uuid::from_u128((0x0190_u128 << 112) | number))
}

fn marker(number: u128, alias: &str, second: i64) -> Option<DeletionMarker> {
    Some(DeletionMarker {
        operation: operation(number),
        repository: ok(RepositoryAlias::parse(alias), "an alias")?,
        since: Timestamp::from_millisecond(1_800_000_000_000 + second * 1_000 + 7).ok()?,
    })
}

async fn begin(guard: &dyn DeletionGuard, marker: Option<&DeletionMarker>) {
    assert!(marker.is_some(), "a marker");
    let Some(marker) = marker else {
        return;
    };
    ok(guard.begin_deletion(marker).await, "a deletion begins");
}

/// The holds of the prunes `numbers` name, held as their workers hold them
/// from before they ask to delete: a marker counts only while it can't be
/// told that its worker has ended.
async fn workers_holding(
    harness: &dyn DeletionGuardHarness,
    numbers: &[u128],
) -> Vec<Box<dyn Send>> {
    let mut holds = Vec::new();
    for number in numbers {
        holds.push(harness.worker_holds(operation(*number)).await);
    }
    holds
}

async fn deleting(guard: &dyn DeletionGuard) -> Vec<DeletionMarker> {
    ok(guard.deleting().await, "the markers read").unwrap_or_default()
}

async fn a_marker_reads_back_as_begun_after_a_reopening(harness: &dyn DeletionGuardHarness) {
    let guard = harness.empty().await;
    let _workers = workers_holding(harness, &[1]).await;
    assert_eq!(deleting(guard.as_ref()).await, Vec::new(), "none at first");
    let demo = marker(1, "demo", 0);
    begin(guard.as_ref(), demo.as_ref()).await;
    assert_eq!(deleting(guard.as_ref()).await, Vec::from_iter(demo.clone()));
    let reopened = harness.reopened().await;
    assert_eq!(
        deleting(reopened.as_ref()).await,
        Vec::from_iter(demo),
        "a crash keeps the marker"
    );
}

async fn a_marker_begun_again_keeps_the_first(harness: &dyn DeletionGuardHarness) {
    let guard = harness.empty().await;
    let _workers = workers_holding(harness, &[1]).await;
    let first = marker(1, "demo", 0);
    begin(guard.as_ref(), first.as_ref()).await;
    begin(guard.as_ref(), marker(1, "demo", 60).as_ref()).await;
    assert_eq!(deleting(guard.as_ref()).await, Vec::from_iter(first));
}

async fn the_longest_deleting_reads_first(harness: &dyn DeletionGuardHarness) {
    let guard = harness.empty().await;
    let _workers = workers_holding(harness, &[1, 2]).await;
    let (later, earlier) = (marker(1, "demo", 60), marker(2, "photos", 0));
    begin(guard.as_ref(), later.as_ref()).await;
    begin(guard.as_ref(), earlier.as_ref()).await;
    assert_eq!(
        deleting(guard.as_ref()).await,
        earlier.into_iter().chain(later).collect::<Vec<_>>()
    );
}

async fn ending_a_deletion_drops_its_own_marker_only(harness: &dyn DeletionGuardHarness) {
    let guard = harness.empty().await;
    let _workers = workers_holding(harness, &[1, 2]).await;
    let (demo, photos) = (marker(1, "demo", 0), marker(2, "photos", 1));
    begin(guard.as_ref(), demo.as_ref()).await;
    begin(guard.as_ref(), photos.as_ref()).await;
    ok(guard.end_deletion(operation(1)).await, "the deletion ends");
    assert_eq!(
        deleting(guard.as_ref()).await,
        Vec::from_iter(photos.clone())
    );
    ok(
        guard.end_deletion(operation(9)).await,
        "a deletion with no marker ends",
    );
    assert_eq!(deleting(guard.as_ref()).await, Vec::from_iter(photos));
}

/// A marker is dropped only once its worker has let go of its hold, or its
/// hold is gone: one whose worker still holds it, as one a daemon that died
/// left running, is kept and still counts.
async fn dropping_the_markers_keeps_those_whose_worker_may_still_delete(
    harness: &dyn DeletionGuardHarness,
) {
    let guard = harness.empty().await;
    let running = marker(1, "demo", 0);
    begin(guard.as_ref(), running.as_ref()).await;
    begin(guard.as_ref(), marker(2, "photos", 1).as_ref()).await;
    begin(guard.as_ref(), marker(3, "docs", 2).as_ref()).await;
    let _still_running = harness.worker_holds(operation(1)).await;
    drop(harness.worker_holds(operation(2)).await);
    let dropped = ok(guard.drop_markers().await, "the markers drop");
    assert_eq!(dropped, Some(2), "it says how many it dropped");
    let kept = Vec::from_iter(running);
    assert_eq!(deleting(guard.as_ref()).await, kept);
    let reopened = harness.reopened().await;
    assert_eq!(deleting(reopened.as_ref()).await, kept);
    assert_eq!(
        ok(reopened.drop_markers().await, "the markers drop again"),
        Some(0)
    );
}

/// A marker whose worker has let go of its hold no longer counts, before
/// any drop: the worker can't be deleting.
async fn a_marker_whose_worker_ended_no_longer_counts(harness: &dyn DeletionGuardHarness) {
    let guard = harness.empty().await;
    let running = marker(2, "photos", 1);
    begin(guard.as_ref(), marker(1, "demo", 0).as_ref()).await;
    begin(guard.as_ref(), running.as_ref()).await;
    let held = harness.worker_holds(operation(1)).await;
    let _still_running = harness.worker_holds(operation(2)).await;
    assert_eq!(deleting(guard.as_ref()).await.len(), 2);
    drop(held);
    assert_eq!(deleting(guard.as_ref()).await, Vec::from_iter(running));
}

/// A marker whose hold isn't there, as after a power cut took the folder's
/// entry or the folder went missing from a restore, counts no more: its
/// worker took the hold before it asked, so none can be deleting.
async fn a_marker_whose_hold_is_gone_no_longer_counts(harness: &dyn DeletionGuardHarness) {
    let guard = harness.empty().await;
    let running = marker(2, "photos", 1);
    begin(guard.as_ref(), marker(1, "demo", 0).as_ref()).await;
    begin(guard.as_ref(), running.as_ref()).await;
    let _still_running = harness.worker_holds(operation(2)).await;
    assert_eq!(
        deleting(guard.as_ref()).await,
        Vec::from_iter(running.clone())
    );
    assert_eq!(ok(guard.drop_markers().await, "the markers drop"), Some(1));
    assert_eq!(deleting(guard.as_ref()).await, Vec::from_iter(running));
}

/// A marker whose hold is there but can't be opened to lock can't be told
/// free, so it counts and is kept, however long.
async fn a_marker_whose_hold_cant_be_opened_counts(harness: &dyn DeletionGuardHarness) {
    let guard = harness.empty().await;
    let stuck = marker(1, "demo", 0);
    begin(guard.as_ref(), stuck.as_ref()).await;
    drop(harness.worker_holds(operation(1)).await);
    harness.unopenable_hold(operation(1)).await;
    assert_eq!(
        deleting(guard.as_ref()).await,
        Vec::from_iter(stuck.clone())
    );
    assert_eq!(ok(guard.drop_markers().await, "the markers drop"), Some(0));
    assert_eq!(deleting(guard.as_ref()).await, Vec::from_iter(stuck));
}

async fn two_prunes_beginning_at_once_are_both_marked(harness: &dyn DeletionGuardHarness) {
    let guard = harness.empty().await;
    let _workers = workers_holding(harness, &[1, 2]).await;
    let (demo, photos) = (marker(1, "demo", 0), marker(2, "photos", 1));
    assert!(demo.is_some() && photos.is_some(), "two markers");
    let (Some(first), Some(second)) = (demo.as_ref(), photos.as_ref()) else {
        return;
    };
    let (one, other) = futures::join!(guard.begin_deletion(first), guard.begin_deletion(second));
    ok(one, "the first deletion begins");
    ok(other, "the second deletion begins");
    assert_eq!(
        deleting(guard.as_ref()).await,
        demo.into_iter().chain(photos).collect::<Vec<_>>()
    );
}
