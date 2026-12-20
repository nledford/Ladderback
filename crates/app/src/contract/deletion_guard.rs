//! The `DeletionGuard` contract (I1; §7.3; #2214): the marker of each
//! prune that is deleting reads back as begun, across a reopening, until
//! its run ends it, or until its worker's deletion hold is free and the
//! markers are dropped. A marker whose hold its worker still holds, or
//! whose hold can't be opened, counts and is kept. One whose hold is gone
//! counts no more and is dropped: a worker takes its hold before it asks to
//! delete, so no worker can be deleting under a hold that isn't there.
//!
//! The pairing attempt (#2215): a deletion isn't begun while one is live,
//! a pairing isn't begun while a marker counts or another's attempt is
//! live, and of the two begun at once, one is refused.

use std::fmt;
use std::sync::Arc;

use async_trait::async_trait;
use domain::fleet::{
    DeletionMarker, PairBlocked, PairingAttempt, PairingAttemptId, PairingUnderway,
};
use domain::{OperationId, RepositoryAlias, Timestamp, Uuid};

use crate::ports::{DeletionGuard, PinHold};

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

/// The pairing attempt's part of the contract (#2215).
pub async fn run_attempts(harness: &dyn DeletionGuardHarness) {
    a_deletion_isnt_begun_while_a_pairing_is_under_way(harness).await;
    a_lapsed_attempt_stops_no_deletion_either_way_on_the_clock(harness).await;
    a_pairing_isnt_begun_while_a_prune_deletes(harness).await;
    a_second_pairing_is_refused_while_the_first_renews(harness).await;
    ending_a_pairing_drops_its_own_attempt_only(harness).await;
    a_deletion_and_a_pairing_begun_at_once_one_is_refused(harness).await;
    no_deletion_is_begun_while_a_pin_hold_is_held(harness).await;
    a_pin_hold_isnt_given_once_its_attempt_lapsed_or_ended(harness).await;
    a_pin_hold_isnt_given_while_a_prune_deletes_or_another_pairs(harness).await;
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
    let begun = ok(guard.begin_deletion(marker).await, "a deletion begins");
    assert_eq!(begun, Some(Ok(())), "a deletion begins");
}

/// The attempt of the pairing `holder`, renewed `second` seconds after the
/// markers' first.
fn attempt(holder: u128, second: i64) -> Option<PairingAttempt> {
    Some(PairingAttempt {
        holder: PairingAttemptId::from_uuid(Uuid::from_u128(holder)),
        renewed: Timestamp::from_millisecond(1_800_000_000_000 + second * 1_000 + 7).ok()?,
    })
}

/// Begins, or renews, `attempt` on `guard`, saying whether it was refused.
async fn pairing(
    guard: &dyn DeletionGuard,
    attempt: Option<PairingAttempt>,
) -> Option<Result<(), PairBlocked>> {
    assert!(attempt.is_some(), "an attempt");
    ok(guard.begin_pairing(&attempt?).await, "the pairing reads")
}

/// Begins the deletion `marker` names, saying whether it was refused.
async fn deletion(
    guard: &dyn DeletionGuard,
    marker: Option<DeletionMarker>,
) -> Option<Result<(), PairingUnderway>> {
    assert!(marker.is_some(), "a marker");
    ok(guard.begin_deletion(&marker?).await, "the deletion reads")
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
    assert_eq!(ok(one, "the first deletion begins"), Some(Ok(())));
    assert_eq!(ok(other, "the second deletion begins"), Some(Ok(())));
    assert_eq!(
        deleting(guard.as_ref()).await,
        demo.into_iter().chain(photos).collect::<Vec<_>>()
    );
}

/// A prune that would start deleting while a pairing is live, ten minutes
/// after its last renewal included, isn't marked: it deletes nothing.
async fn a_deletion_isnt_begun_while_a_pairing_is_under_way(harness: &dyn DeletionGuardHarness) {
    let guard = harness.empty().await;
    let _workers = workers_holding(harness, &[1]).await;
    assert_eq!(pairing(guard.as_ref(), attempt(1, 0)).await, Some(Ok(())));
    assert_eq!(
        deletion(guard.as_ref(), marker(1, "demo", 600)).await,
        Some(Err(PairingUnderway))
    );
    assert_eq!(deleting(guard.as_ref()).await, Vec::new(), "nothing marked");
    let reopened = harness.reopened().await;
    assert_eq!(
        deletion(reopened.as_ref(), marker(1, "demo", 60)).await,
        Some(Err(PairingUnderway)),
        "a crash keeps the attempt"
    );
}

/// An attempt more than ten minutes from its last renewal, before or after
/// it, as on a clock set back since, is a pairing that crashed: it stops
/// nothing.
async fn a_lapsed_attempt_stops_no_deletion_either_way_on_the_clock(
    harness: &dyn DeletionGuardHarness,
) {
    let guard = harness.empty().await;
    let _workers = workers_holding(harness, &[1, 2]).await;
    assert_eq!(pairing(guard.as_ref(), attempt(1, 601)).await, Some(Ok(())));
    assert_eq!(
        deletion(guard.as_ref(), marker(1, "demo", 0)).await,
        Some(Ok(())),
        "set back"
    );
    let later = harness.empty().await;
    let _later_workers = workers_holding(harness, &[2]).await;
    assert_eq!(pairing(later.as_ref(), attempt(1, 0)).await, Some(Ok(())));
    assert_eq!(
        deletion(later.as_ref(), marker(2, "photos", 601)).await,
        Some(Ok(()))
    );
    assert_eq!(
        deleting(later.as_ref()).await,
        Vec::from_iter(marker(2, "photos", 601))
    );
}

/// A pairing isn't begun while a prune is deleting, and keeps no attempt;
/// once the prune ends, it is.
async fn a_pairing_isnt_begun_while_a_prune_deletes(harness: &dyn DeletionGuardHarness) {
    let guard = harness.empty().await;
    let _workers = workers_holding(harness, &[1, 2]).await;
    begin(guard.as_ref(), marker(1, "demo", 0).as_ref()).await;
    let Ok(demo) = RepositoryAlias::parse("demo") else {
        return;
    };
    assert_eq!(
        pairing(guard.as_ref(), attempt(1, 10)).await,
        Some(Err(PairBlocked::Deleting {
            operation: operation(1),
            repository: demo,
        }))
    );
    assert_eq!(
        deletion(guard.as_ref(), marker(2, "photos", 20)).await,
        Some(Ok(())),
        "the refused pairing kept no attempt"
    );
    ok(guard.end_deletion(operation(1)).await, "the deletion ends");
    ok(guard.end_deletion(operation(2)).await, "the deletion ends");
    assert_eq!(pairing(guard.as_ref(), attempt(1, 30)).await, Some(Ok(())));
}

/// One pairing at a time: a second is refused while the first is live, and
/// the first's renewals keep it live past ten minutes from its start. Once
/// it has lapsed, the second takes its place, and the first is refused.
async fn a_second_pairing_is_refused_while_the_first_renews(harness: &dyn DeletionGuardHarness) {
    let guard = harness.empty().await;
    assert_eq!(pairing(guard.as_ref(), attempt(1, 0)).await, Some(Ok(())));
    assert_eq!(
        pairing(guard.as_ref(), attempt(2, 60)).await,
        Some(Err(PairBlocked::Underway))
    );
    assert_eq!(pairing(guard.as_ref(), attempt(1, 590)).await, Some(Ok(())));
    assert_eq!(
        pairing(guard.as_ref(), attempt(2, 1_100)).await,
        Some(Err(PairBlocked::Underway)),
        "renewed"
    );
    assert_eq!(
        deletion(guard.as_ref(), marker(1, "demo", 1_100)).await,
        Some(Err(PairingUnderway)),
        "renewed"
    );
    assert_eq!(
        pairing(guard.as_ref(), attempt(2, 1_191)).await,
        Some(Ok(()))
    );
    assert_eq!(
        pairing(guard.as_ref(), attempt(1, 1_192)).await,
        Some(Err(PairBlocked::Underway)),
        "the lapsed pairing's place is taken"
    );
}

/// Ending a pairing drops its own attempt and no other's; dropping the
/// markers leaves the attempt as it is.
async fn ending_a_pairing_drops_its_own_attempt_only(harness: &dyn DeletionGuardHarness) {
    let guard = harness.empty().await;
    assert_eq!(pairing(guard.as_ref(), attempt(1, 0)).await, Some(Ok(())));
    ok(
        guard
            .end_pairing(PairingAttemptId::from_uuid(Uuid::from_u128(2)))
            .await,
        "another pairing ends",
    );
    ok(guard.drop_markers().await, "the markers drop");
    assert_eq!(
        pairing(guard.as_ref(), attempt(3, 10)).await,
        Some(Err(PairBlocked::Underway))
    );
    ok(
        guard
            .end_pairing(PairingAttemptId::from_uuid(Uuid::from_u128(1)))
            .await,
        "the pairing ends",
    );
    let _workers = workers_holding(harness, &[1]).await;
    assert_eq!(
        deletion(guard.as_ref(), marker(1, "demo", 20)).await,
        Some(Ok(()))
    );
}

/// A deletion and a pairing begun at once: one is refused, whichever wins.
async fn a_deletion_and_a_pairing_begun_at_once_one_is_refused(harness: &dyn DeletionGuardHarness) {
    for _ in 0..4 {
        let guard = harness.empty().await;
        let _workers = workers_holding(harness, &[1]).await;
        let (deleted, paired) = futures::join!(
            deletion(guard.as_ref(), marker(1, "demo", 0)),
            pairing(guard.as_ref(), attempt(1, 0))
        );
        let (Some(deleted), Some(paired)) = (deleted, paired) else {
            return;
        };
        assert!(
            deleted.is_ok() != paired.is_ok(),
            "one of the two is refused: {deleted:?} {paired:?}"
        );
        assert_eq!(
            deleting(guard.as_ref()).await.len(),
            usize::from(deleted.is_ok())
        );
    }
}

/// Gives the pin hold of `attempt` on `guard`, or says why not.
async fn pin_hold(
    guard: &dyn DeletionGuard,
    attempt: Option<PairingAttempt>,
) -> Option<Result<Box<dyn PinHold>, PairBlocked>> {
    assert!(attempt.is_some(), "an attempt");
    ok(guard.hold_for_pin(&attempt?).await, "the pin hold reads")
}

/// While a pairing holds the guard to write its pin, no prune is marked,
/// however far the clock moves while it is held: the hold is a lock, not a
/// lease. Released, a prune is marked again.
async fn no_deletion_is_begun_while_a_pin_hold_is_held(harness: &dyn DeletionGuardHarness) {
    let guard = harness.empty().await;
    let _workers = workers_holding(harness, &[1]).await;
    assert_eq!(pairing(guard.as_ref(), attempt(1, 0)).await, Some(Ok(())));
    let hold = pin_hold(guard.as_ref(), attempt(1, 500)).await;
    assert!(matches!(hold, Some(Ok(_))), "the pin hold is given");
    let Some(Ok(hold)) = hold else {
        return;
    };
    let during = guard.begin_deletion_checked(marker(1, "demo", 2_000)).await;
    assert!(
        !matches!(during, Some(Ok(Ok(())))),
        "a prune was marked while a pin was written: {during:?}"
    );
    assert_eq!(deleting(guard.as_ref()).await, Vec::new(), "nothing marked");
    hold.release().await;
    ok(
        guard
            .end_pairing(PairingAttemptId::from_uuid(Uuid::from_u128(1)))
            .await,
        "the pairing ends",
    );
    assert_eq!(
        deletion(guard.as_ref(), marker(1, "demo", 2_001)).await,
        Some(Ok(())),
        "released"
    );
}

/// A pin hold isn't given while a prune deletes, nor while another
/// pairing's attempt is live: the pairing pins nothing.
async fn a_pin_hold_isnt_given_while_a_prune_deletes_or_another_pairs(
    harness: &dyn DeletionGuardHarness,
) {
    let guard = harness.empty().await;
    let _workers = workers_holding(harness, &[1]).await;
    assert_eq!(pairing(guard.as_ref(), attempt(2, 0)).await, Some(Ok(())));
    let other = pin_hold(guard.as_ref(), attempt(1, 10)).await;
    assert!(
        matches!(other, Some(Err(PairBlocked::Underway))),
        "{:?}",
        other.map(|held| held.err())
    );
    drop(other);
    let deleting_now = harness.empty().await;
    let _deleting_workers = workers_holding(harness, &[1]).await;
    begin(deleting_now.as_ref(), marker(1, "demo", 0).as_ref()).await;
    let blocked = pin_hold(deleting_now.as_ref(), attempt(1, 10)).await;
    assert!(
        matches!(blocked, Some(Err(PairBlocked::Deleting { .. }))),
        "{:?}",
        blocked.map(|held| held.err())
    );
}

/// `begin_deletion`'s whole answer, an error included, for a prune that
/// may be refused either way.
#[async_trait]
trait BeginChecked {
    async fn begin_deletion_checked(
        &self,
        marker: Option<DeletionMarker>,
    ) -> Option<Result<Result<(), PairingUnderway>, crate::ports::StoreError>>;
}

#[async_trait]
impl BeginChecked for Arc<dyn DeletionGuard> {
    async fn begin_deletion_checked(
        &self,
        marker: Option<DeletionMarker>,
    ) -> Option<Result<Result<(), PairingUnderway>, crate::ports::StoreError>> {
        Some(self.begin_deletion(&marker?).await)
    }
}

/// A pin hold is given only while the pairing's own attempt is live: one
/// that lapsed, either way on the clock, or ended may have let a prune
/// delete, and end, meanwhile (#2215).
async fn a_pin_hold_isnt_given_once_its_attempt_lapsed_or_ended(
    harness: &dyn DeletionGuardHarness,
) {
    let guard = harness.empty().await;
    assert_eq!(
        pairing(guard.as_ref(), attempt(1, 1_000)).await,
        Some(Ok(()))
    );
    for at in [2_000, 399] {
        let lapsed = pin_hold(guard.as_ref(), attempt(1, at)).await;
        assert!(
            matches!(lapsed, Some(Err(PairBlocked::Lapsed))),
            "at {at}: {:?}",
            lapsed.map(|held| held.err())
        );
    }
    ok(
        guard
            .end_pairing(PairingAttemptId::from_uuid(Uuid::from_u128(1)))
            .await,
        "the pairing ends",
    );
    let ended = pin_hold(guard.as_ref(), attempt(1, 1_000)).await;
    assert!(
        matches!(ended, Some(Err(PairBlocked::Lapsed))),
        "{:?}",
        ended.map(|held| held.err())
    );
}
