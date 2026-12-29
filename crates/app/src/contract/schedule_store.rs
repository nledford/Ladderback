//! The `ScheduleStore` contract (technical design §5, §9): each plan's
//! planned run, each repository's planned maintenance (decision 184), and
//! the scheduled runs skipped, kept between the agent's starts.

use std::sync::Arc;

use async_trait::async_trait;
use domain::execution::retry::RetryScheduled;
use domain::execution::skipped::{MAX_SKIPPED_KEPT, ScheduledRun, SkipReason, SkippedRun};
use domain::execution::{Operation, OperationKind, OperationStatus, Target, Trigger};
use domain::planning::ScheduledMaintenance;
use domain::repository_activity::{ResticActivity, ResticJudgment, restic_writing};
use domain::updates::Version;
use domain::{OperationId, PlanId, RepositoryAlias, RepositoryId, SignedDuration, Timestamp, Uuid};

use crate::ports::{
    OperationStore, OverdueTold, PendingRetry, PlannedMaintenance, PlannedRun, ReleaseCheck,
    RepositoryKey, ScheduleStore,
};

/// Opens a schedule store: a new, empty one, or the one before opened again
/// on the same place.
#[async_trait]
pub trait ScheduleHarness: Send + Sync {
    /// A store that keeps nothing yet.
    async fn empty(&self) -> Arc<dyn ScheduleStore>;
    /// The store [`empty`](Self::empty) last gave, opened again, as after a
    /// restart of the daemon.
    async fn reopened(&self) -> Arc<dyn ScheduleStore>;
    /// The operation log of the store [`empty`](Self::empty) last gave: the
    /// one in the same database, whose queued scheduled runs it takes out.
    async fn operations(&self) -> Arc<dyn OperationStore>;
}

pub async fn run(harness: &dyn ScheduleHarness) {
    a_new_store_keeps_no_planned_run(harness).await;
    a_planned_run_is_kept_for_its_plan(harness).await;
    a_plan_has_one_planned_run_the_last_one_kept(harness).await;
    a_plan_keeps_when_it_was_first_scheduled_until_it_is_unplanned(harness).await;
    planned_runs_come_in_the_order_of_their_plans(harness).await;
    an_unplanned_plan_has_no_planned_run(harness).await;
    a_plan_with_no_planned_run_can_be_unplanned(harness).await;
    a_planned_run_is_kept_to_the_millisecond(harness).await;
    a_planned_run_outlives_the_daemon(harness).await;
}

/// The checks of a run planned again for an edit that moved the plan's runs
/// (decision 243, point 2; #2472).
pub async fn run_replan(harness: &dyn ScheduleHarness) {
    a_plan_with_no_planned_run_can_be_replanned(harness).await;
    a_replanned_run_replaces_since_too(harness).await;
}

async fn replan(store: &dyn ScheduleStore, run: &PlannedRun) {
    let replanned = store.replan_run(run).await;
    assert!(
        replanned.is_ok(),
        "the store replans the run: {replanned:?}"
    );
}

/// A plan whose first planned run the store refused has nothing kept when its
/// schedule is edited.
async fn a_plan_with_no_planned_run_can_be_replanned(harness: &dyn ScheduleHarness) {
    let Some(home) = run_of("demo-home", 60) else {
        return;
    };
    let store = harness.empty().await;
    replan(store.as_ref(), &home).await;
    assert_eq!(planned(store.as_ref()).await, vec![home]);
}

async fn a_replanned_run_replaces_since_too(harness: &dyn ScheduleHarness) {
    let Some(home) = plan("demo-home") else {
        return;
    };
    let run = |seconds, since| PlannedRun {
        plan: home.clone(),
        at: at(seconds),
        since: at(since),
    };
    let store = harness.empty().await;
    keep(store.as_ref(), &run(60, 0)).await;
    keep(store.as_ref(), &run(120, 60)).await;
    assert_eq!(planned(store.as_ref()).await, vec![run(120, 0)]);

    replan(store.as_ref(), &run(240, 180)).await;
    assert_eq!(planned(store.as_ref()).await, vec![run(240, 180)]);

    let cut = PlannedRun {
        plan: home.clone(),
        at: Timestamp::constant(1_800_000_300, 123_999_999),
        since: Timestamp::constant(1_800_000_180, 456_999_999),
    };
    replan(store.as_ref(), &cut).await;
    let expected = PlannedRun {
        plan: home,
        at: Timestamp::constant(1_800_000_300, 123_000_000),
        since: Timestamp::constant(1_800_000_180, 456_000_000),
    };
    assert_eq!(planned(store.as_ref()).await, vec![expected.clone()]);
    assert_eq!(
        harness.reopened().await.planned_runs().await,
        Ok(vec![expected]),
        "the replanned run and its new since outlive the daemon"
    );
}

/// The checks of the last release check (decision 107), apart from the
/// planned runs.
pub async fn run_release_check(harness: &dyn ScheduleHarness) {
    let store = harness.empty().await;
    let none = store.release_check().await;
    assert_eq!(none, Ok(None), "a new store keeps no release check");

    let update = Version::parse("0.3.0").ok();
    assert!(update.is_some(), "the suite's own version is valid");
    let first = ReleaseCheck {
        at: at(60) + SignedDuration::from_micros(1_999),
        update: update.clone(),
    };
    let kept = store.keep_release_check(&first).await;
    assert!(kept.is_ok(), "the store keeps the check: {kept:?}");
    let cut = ReleaseCheck {
        at: at(60) + SignedDuration::from_millis(1),
        update,
    };
    assert_eq!(
        store.release_check().await,
        Ok(Some(cut)),
        "kept to the millisecond, cut, never rounded up"
    );

    let last = ReleaseCheck {
        at: at(120),
        update: None,
    };
    let kept = store.keep_release_check(&last).await;
    assert!(kept.is_ok(), "the store keeps the check: {kept:?}");
    assert_eq!(
        store.release_check().await,
        Ok(Some(last.clone())),
        "the last check kept replaces the one before"
    );
    assert_eq!(
        store.planned_runs().await,
        Ok(Vec::new()),
        "a release check is no planned run"
    );

    let reopened = harness.reopened().await;
    assert_eq!(
        reopened.release_check().await,
        Ok(Some(last)),
        "the release check outlives the daemon"
    );
}

fn plan(name: &str) -> Option<PlanId> {
    let parsed = PlanId::parse(name);
    assert!(
        parsed.is_ok(),
        "the suite's own plan IDs are valid: {parsed:?}"
    );
    parsed.ok()
}

fn at(seconds: i64) -> Timestamp {
    Timestamp::constant(1_800_000_000 + seconds, 0)
}

/// The plan `name`'s run at `seconds`, first scheduled an hour before the
/// suite's time.
fn run_of(name: &str, seconds: i64) -> Option<PlannedRun> {
    Some(PlannedRun {
        plan: plan(name)?,
        at: at(seconds),
        since: at(-3600),
    })
}

async fn keep(store: &dyn ScheduleStore, run: &PlannedRun) {
    let kept = store.plan_run(run).await;
    assert!(kept.is_ok(), "the store keeps the run: {kept:?}");
}

async fn planned(store: &dyn ScheduleStore) -> Vec<PlannedRun> {
    let planned = store.planned_runs().await;
    assert!(planned.is_ok(), "the store answers: {planned:?}");
    planned.unwrap_or_default()
}

async fn a_new_store_keeps_no_planned_run(harness: &dyn ScheduleHarness) {
    assert_eq!(planned(harness.empty().await.as_ref()).await, Vec::new());
}

async fn a_planned_run_is_kept_for_its_plan(harness: &dyn ScheduleHarness) {
    let Some(home) = run_of("demo-home", 60) else {
        return;
    };
    let store = harness.empty().await;
    keep(store.as_ref(), &home).await;
    assert_eq!(planned(store.as_ref()).await, vec![home]);
}

async fn a_plan_has_one_planned_run_the_last_one_kept(harness: &dyn ScheduleHarness) {
    let (Some(first), Some(last)) = (run_of("demo-home", 60), run_of("demo-home", 30)) else {
        return;
    };
    let store = harness.empty().await;
    keep(store.as_ref(), &first).await;
    keep(store.as_ref(), &last).await;
    assert_eq!(planned(store.as_ref()).await, vec![last]);
}

async fn planned_runs_come_in_the_order_of_their_plans(harness: &dyn ScheduleHarness) {
    let (Some(photos), Some(docs), Some(home)) = (
        run_of("demo-photos", 10),
        run_of("demo-docs", 30),
        run_of("demo-home", 20),
    ) else {
        return;
    };
    let store = harness.empty().await;
    keep(store.as_ref(), &photos).await;
    keep(store.as_ref(), &docs).await;
    keep(store.as_ref(), &home).await;
    assert_eq!(planned(store.as_ref()).await, vec![docs, home, photos]);
}

/// A plan scheduled anew, as after a run or a changed schedule, keeps when
/// it was first scheduled; one unplanned and scheduled again counts from
/// then (decision 198).
async fn a_plan_keeps_when_it_was_first_scheduled_until_it_is_unplanned(
    harness: &dyn ScheduleHarness,
) {
    let Some(home) = plan("demo-home") else {
        return;
    };
    let run = |seconds, since| PlannedRun {
        plan: home.clone(),
        at: at(seconds),
        since: at(since),
    };
    let store = harness.empty().await;
    keep(store.as_ref(), &run(60, 0)).await;
    keep(store.as_ref(), &run(120, 60)).await;
    assert_eq!(planned(store.as_ref()).await, vec![run(120, 0)]);
    assert_eq!(store.unplan(&home).await, Ok(()));
    keep(store.as_ref(), &run(240, 180)).await;
    assert_eq!(planned(store.as_ref()).await, vec![run(240, 180)]);
}

async fn an_unplanned_plan_has_no_planned_run(harness: &dyn ScheduleHarness) {
    let (Some(home), Some(docs)) = (run_of("demo-home", 60), run_of("demo-docs", 60)) else {
        return;
    };
    let store = harness.empty().await;
    keep(store.as_ref(), &home).await;
    keep(store.as_ref(), &docs).await;
    assert_eq!(store.unplan(&home.plan).await, Ok(()));
    assert_eq!(planned(store.as_ref()).await, vec![docs]);
}

async fn a_plan_with_no_planned_run_can_be_unplanned(harness: &dyn ScheduleHarness) {
    let Some(home) = plan("demo-home") else {
        return;
    };
    let store = harness.empty().await;
    assert_eq!(store.unplan(&home).await, Ok(()));
    assert_eq!(planned(store.as_ref()).await, Vec::new());
}

async fn a_planned_run_is_kept_to_the_millisecond(harness: &dyn ScheduleHarness) {
    let Some(home) = plan("demo-home") else {
        return;
    };
    let store = harness.empty().await;
    keep(
        store.as_ref(),
        &PlannedRun {
            plan: home.clone(),
            at: Timestamp::constant(1_800_000_000, 123_999_999),
            since: Timestamp::constant(1_799_000_000, 456_999_999),
        },
    )
    .await;
    assert_eq!(
        planned(store.as_ref()).await,
        vec![PlannedRun {
            plan: home,
            at: Timestamp::constant(1_800_000_000, 123_000_000),
            since: Timestamp::constant(1_799_000_000, 456_000_000),
        }],
        "cut to the millisecond, never rounded up"
    );
}

async fn a_planned_run_outlives_the_daemon(harness: &dyn ScheduleHarness) {
    let Some(home) = run_of("demo-home", 60) else {
        return;
    };
    let store = harness.empty().await;
    keep(store.as_ref(), &home).await;
    drop(store);
    assert_eq!(planned(harness.reopened().await.as_ref()).await, vec![home]);
}

/// The pending retries' part of the contract.
pub async fn run_retries(harness: &dyn ScheduleHarness) {
    a_new_store_keeps_no_pending_retry(harness).await;
    a_pending_retry_is_kept_for_its_plan_as_it_was_planned(harness).await;
    a_plan_has_one_pending_retry_the_last_one_kept(harness).await;
    pending_retries_come_in_the_order_of_their_plans(harness).await;
    a_dropped_retry_is_no_longer_pending(harness).await;
    retries_and_planned_runs_are_kept_apart(harness).await;
    a_pending_retry_is_kept_to_the_millisecond(harness).await;
    a_pending_retry_outlives_the_daemon(harness).await;
}

fn retry_of(name: &str, attempt: u32, seconds: i64, until: Option<i64>) -> Option<PendingRetry> {
    Some(PendingRetry {
        plan: plan(name)?,
        retry: RetryScheduled {
            attempt,
            at: at(seconds),
            until: until.map(at),
        },
    })
}

async fn keep_retry(store: &dyn ScheduleStore, retry: &PendingRetry) {
    let kept = store.keep_retry(retry).await;
    assert!(kept.is_ok(), "the store keeps the retry: {kept:?}");
}

async fn pending(store: &dyn ScheduleStore) -> Vec<PendingRetry> {
    let pending = store.pending_retries().await;
    assert!(pending.is_ok(), "the store answers: {pending:?}");
    pending.unwrap_or_default()
}

async fn a_new_store_keeps_no_pending_retry(harness: &dyn ScheduleHarness) {
    assert_eq!(pending(harness.empty().await.as_ref()).await, Vec::new());
}

async fn a_pending_retry_is_kept_for_its_plan_as_it_was_planned(harness: &dyn ScheduleHarness) {
    let (Some(home), Some(docs)) = (
        retry_of("demo-home", 3, 600, Some(3_600)),
        retry_of("demo-docs", 100, 60, None),
    ) else {
        return;
    };
    let store = harness.empty().await;
    keep_retry(store.as_ref(), &home).await;
    keep_retry(store.as_ref(), &docs).await;
    assert_eq!(pending(store.as_ref()).await, vec![docs, home]);
}

async fn a_plan_has_one_pending_retry_the_last_one_kept(harness: &dyn ScheduleHarness) {
    let (Some(first), Some(last)) = (
        retry_of("demo-home", 1, 600, Some(3_600)),
        retry_of("demo-home", 2, 1_800, None),
    ) else {
        return;
    };
    let store = harness.empty().await;
    keep_retry(store.as_ref(), &first).await;
    keep_retry(store.as_ref(), &last).await;
    assert_eq!(pending(store.as_ref()).await, vec![last]);
}

async fn pending_retries_come_in_the_order_of_their_plans(harness: &dyn ScheduleHarness) {
    let (Some(photos), Some(docs), Some(home)) = (
        retry_of("demo-photos", 1, 10, None),
        retry_of("demo-docs", 1, 30, None),
        retry_of("demo-home", 1, 20, None),
    ) else {
        return;
    };
    let store = harness.empty().await;
    keep_retry(store.as_ref(), &photos).await;
    keep_retry(store.as_ref(), &docs).await;
    keep_retry(store.as_ref(), &home).await;
    assert_eq!(pending(store.as_ref()).await, vec![docs, home, photos]);
}

async fn a_dropped_retry_is_no_longer_pending(harness: &dyn ScheduleHarness) {
    let (Some(home), Some(docs)) = (
        retry_of("demo-home", 1, 60, None),
        retry_of("demo-docs", 1, 60, None),
    ) else {
        return;
    };
    let store = harness.empty().await;
    keep_retry(store.as_ref(), &home).await;
    keep_retry(store.as_ref(), &docs).await;
    assert_eq!(store.drop_retry(&home.plan).await, Ok(()));
    assert_eq!(pending(store.as_ref()).await, vec![docs.clone()]);
    assert_eq!(
        store.drop_retry(&home.plan).await,
        Ok(()),
        "a plan with no pending retry is no error"
    );
    assert_eq!(pending(store.as_ref()).await, vec![docs]);
}

async fn retries_and_planned_runs_are_kept_apart(harness: &dyn ScheduleHarness) {
    let (Some(retry), Some(run)) = (
        retry_of("demo-home", 1, 60, Some(120)),
        run_of("demo-home", 120),
    ) else {
        return;
    };
    let store = harness.empty().await;
    keep_retry(store.as_ref(), &retry).await;
    keep(store.as_ref(), &run).await;
    assert_eq!(store.unplan(&run.plan).await, Ok(()));
    assert_eq!(pending(store.as_ref()).await, vec![retry.clone()]);
    keep(store.as_ref(), &run).await;
    assert_eq!(store.drop_retry(&retry.plan).await, Ok(()));
    assert_eq!(planned(store.as_ref()).await, vec![run]);
}

async fn a_pending_retry_is_kept_to_the_millisecond(harness: &dyn ScheduleHarness) {
    let Some(home) = plan("demo-home") else {
        return;
    };
    let store = harness.empty().await;
    keep_retry(
        store.as_ref(),
        &PendingRetry {
            plan: home.clone(),
            retry: RetryScheduled {
                attempt: 1,
                at: Timestamp::constant(1_800_000_000, 123_999_999),
                until: Some(Timestamp::constant(1_800_000_060, 456_999_999)),
            },
        },
    )
    .await;
    assert_eq!(
        pending(store.as_ref()).await,
        vec![PendingRetry {
            plan: home,
            retry: RetryScheduled {
                attempt: 1,
                at: Timestamp::constant(1_800_000_000, 123_000_000),
                until: Some(Timestamp::constant(1_800_000_060, 456_000_000)),
            },
        }],
        "cut to the millisecond, never rounded up"
    );
}

async fn a_pending_retry_outlives_the_daemon(harness: &dyn ScheduleHarness) {
    let Some(home) = retry_of("demo-home", 2, 60, Some(600)) else {
        return;
    };
    let store = harness.empty().await;
    keep_retry(store.as_ref(), &home).await;
    drop(store);
    assert_eq!(pending(harness.reopened().await.as_ref()).await, vec![home]);
}

/// The planned maintenance's part of the contract (decision 184).
pub async fn run_maintenance(harness: &dyn ScheduleHarness) {
    a_new_store_keeps_no_planned_maintenance(harness).await;
    a_repository_has_one_planned_check_the_last_one_kept(harness).await;
    planned_maintenance_comes_in_the_order_of_the_repositories(harness).await;
    unplanned_maintenance_is_forgotten(harness).await;
    planned_maintenance_is_kept_to_the_millisecond(harness).await;
    planned_maintenance_and_planned_runs_are_kept_apart(harness).await;
    planned_maintenance_outlives_the_daemon(harness).await;
}

fn alias(name: &str) -> Option<RepositoryAlias> {
    let parsed = RepositoryAlias::parse(name);
    assert!(
        parsed.is_ok(),
        "the suite's own aliases are valid: {parsed:?}"
    );
    parsed.ok()
}

fn check_of(name: &str, seconds: i64) -> Option<PlannedMaintenance> {
    Some(PlannedMaintenance {
        repository: alias(name)?,
        kind: ScheduledMaintenance::Check,
        at: at(seconds),
    })
}

async fn keep_maintenance(store: &dyn ScheduleStore, run: &PlannedMaintenance) {
    let kept = store.plan_maintenance(run).await;
    assert!(
        kept.is_ok(),
        "the store keeps the maintenance run: {kept:?}"
    );
}

async fn maintenance(store: &dyn ScheduleStore) -> Vec<PlannedMaintenance> {
    let planned = store.planned_maintenance().await;
    assert!(planned.is_ok(), "the store answers: {planned:?}");
    planned.unwrap_or_default()
}

async fn a_new_store_keeps_no_planned_maintenance(harness: &dyn ScheduleHarness) {
    assert_eq!(
        maintenance(harness.empty().await.as_ref()).await,
        Vec::new()
    );
}

async fn a_repository_has_one_planned_check_the_last_one_kept(harness: &dyn ScheduleHarness) {
    let (Some(first), Some(last)) = (check_of("demo-nas", 60), check_of("demo-nas", 30)) else {
        return;
    };
    let store = harness.empty().await;
    keep_maintenance(store.as_ref(), &first).await;
    assert_eq!(maintenance(store.as_ref()).await, vec![first]);
    keep_maintenance(store.as_ref(), &last).await;
    assert_eq!(maintenance(store.as_ref()).await, vec![last]);
}

async fn planned_maintenance_comes_in_the_order_of_the_repositories(harness: &dyn ScheduleHarness) {
    let (Some(usb), Some(b2), Some(nas)) = (
        check_of("demo-usb", 10),
        check_of("demo-b2", 30),
        check_of("demo-nas", 20),
    ) else {
        return;
    };
    let store = harness.empty().await;
    keep_maintenance(store.as_ref(), &usb).await;
    keep_maintenance(store.as_ref(), &b2).await;
    keep_maintenance(store.as_ref(), &nas).await;
    assert_eq!(maintenance(store.as_ref()).await, vec![b2, nas, usb]);
}

async fn unplanned_maintenance_is_forgotten(harness: &dyn ScheduleHarness) {
    let (Some(nas), Some(usb)) = (check_of("demo-nas", 60), check_of("demo-usb", 60)) else {
        return;
    };
    let store = harness.empty().await;
    keep_maintenance(store.as_ref(), &nas).await;
    keep_maintenance(store.as_ref(), &usb).await;
    assert_eq!(
        store
            .unplan_maintenance(&nas.repository, ScheduledMaintenance::Check)
            .await,
        Ok(())
    );
    assert_eq!(maintenance(store.as_ref()).await, vec![usb.clone()]);
    assert_eq!(
        store
            .unplan_maintenance(&nas.repository, ScheduledMaintenance::Check)
            .await,
        Ok(()),
        "a repository with no planned check is no error"
    );
    assert_eq!(maintenance(store.as_ref()).await, vec![usb]);
}

async fn planned_maintenance_is_kept_to_the_millisecond(harness: &dyn ScheduleHarness) {
    let Some(nas) = alias("demo-nas") else {
        return;
    };
    let store = harness.empty().await;
    keep_maintenance(
        store.as_ref(),
        &PlannedMaintenance {
            repository: nas.clone(),
            kind: ScheduledMaintenance::Check,
            at: Timestamp::constant(1_800_000_000, 123_999_999),
        },
    )
    .await;
    assert_eq!(
        maintenance(store.as_ref()).await,
        vec![PlannedMaintenance {
            repository: nas,
            kind: ScheduledMaintenance::Check,
            at: Timestamp::constant(1_800_000_000, 123_000_000),
        }],
        "cut to the millisecond, never rounded up"
    );
}

/// A repository and a plan may share a name: forgetting the one's planned
/// run leaves the other's.
async fn planned_maintenance_and_planned_runs_are_kept_apart(harness: &dyn ScheduleHarness) {
    let (Some(check), Some(run)) = (check_of("demo-home", 60), run_of("demo-home", 120)) else {
        return;
    };
    let store = harness.empty().await;
    keep_maintenance(store.as_ref(), &check).await;
    keep(store.as_ref(), &run).await;
    assert_eq!(store.unplan(&run.plan).await, Ok(()));
    assert_eq!(maintenance(store.as_ref()).await, vec![check.clone()]);
    keep(store.as_ref(), &run).await;
    assert_eq!(
        store
            .unplan_maintenance(&check.repository, ScheduledMaintenance::Check)
            .await,
        Ok(())
    );
    assert_eq!(planned(store.as_ref()).await, vec![run]);
    assert_eq!(maintenance(store.as_ref()).await, Vec::new());
}

async fn planned_maintenance_outlives_the_daemon(harness: &dyn ScheduleHarness) {
    let Some(nas) = check_of("demo-nas", 60) else {
        return;
    };
    let store = harness.empty().await;
    keep_maintenance(store.as_ref(), &nas).await;
    drop(store);
    assert_eq!(
        maintenance(harness.reopened().await.as_ref()).await,
        vec![nas]
    );
}

/// The checks of each plan's told overdue episode (decision 252, point 7),
/// apart from the planned runs.
pub async fn run_overdue_told(harness: &dyn ScheduleHarness) {
    let (Some(home), Some(docs)) = (plan("demo-home"), plan("demo-docs")) else {
        return;
    };
    let store = harness.empty().await;
    assert_eq!(
        store.overdue_told().await,
        Ok(Vec::new()),
        "a new store keeps no told episode"
    );

    let told = |plan: &PlanId, at, against: Option<u128>| OverdueTold {
        plan: plan.clone(),
        at,
        against: against.map(|n| OperationId::from_uuid(Uuid::from_u128(n))),
    };
    for kept in [
        told(&home, at(60) + SignedDuration::from_micros(1_999), Some(7)),
        told(&docs, at(600), None),
        told(&home, at(120) + SignedDuration::from_micros(1_999), Some(8)),
    ] {
        let result = store.keep_overdue_told(&kept).await;
        assert!(result.is_ok(), "the store keeps the episode: {result:?}");
    }
    let both = vec![
        told(&docs, at(600), None),
        told(&home, at(120) + SignedDuration::from_millis(1), Some(8)),
    ];
    assert_eq!(
        store.overdue_told().await,
        Ok(both.clone()),
        "one per plan, the last kept with the success it was told against, in the order of the plans, to the millisecond, cut"
    );
    assert_eq!(
        store.planned_runs().await,
        Ok(Vec::new()),
        "a told episode is no planned run"
    );
    assert_eq!(
        harness.reopened().await.overdue_told().await,
        Ok(both),
        "a told episode outlives the daemon"
    );

    let forgotten = store.forget_overdue_told(&home).await;
    assert!(forgotten.is_ok(), "the store forgets it: {forgotten:?}");
    let none = store.forget_overdue_told(&home).await;
    assert!(none.is_ok(), "forgetting none is no error: {none:?}");
    assert_eq!(
        store.overdue_told().await,
        Ok(vec![told(&docs, at(600), None)]),
        "a forgotten episode is gone, and only it"
    );
}

/// The checks of what scheduled prunes found of restic (decision 255,
/// point 10): the last judgment of each kind, of each repository under each
/// alias, in the order recorded.
pub async fn run_restic_judgments(harness: &dyn ScheduleHarness) {
    let ids = (
        RepositoryId::parse(&"c1".repeat(32)),
        RepositoryId::parse(&"c2".repeat(32)),
    );
    assert!(
        ids.0.is_ok() && ids.1.is_ok(),
        "the suite's own IDs are valid"
    );
    let ((Ok(nas), Ok(usb)), Some(vault), Some(shed)) =
        (ids, alias("demo-vault"), alias("demo-shed"))
    else {
        return;
    };
    let store = harness.empty().await;
    let (by_id, by_alias) = (RepositoryKey::Id(&nas), RepositoryKey::Alias(&vault));
    assert_eq!(
        store.restic_judgments(by_id).await,
        Ok(Vec::new()),
        "a new store keeps no judgment"
    );

    let judged = |activity, began, ended| ResticJudgment {
        activity,
        began: at(began),
        ended: at(ended),
    };
    let first = judged(ResticActivity::Active, 60, 70);
    let unseen = judged(ResticActivity::LocksUnchecked, 80, 90);
    // The clock was set back, then restic was found writing again: the last
    // recorded replaces the first, and comes last.
    let again = judged(ResticActivity::Active, 10, 20);
    // Neither began after that one ended, so neither ends the condition.
    let quiet = judged(ResticActivity::Quiet, 15, 40);
    let renamed = judged(ResticActivity::Quiet, 20, 55);
    let other = judged(ResticActivity::Active, 100, 110);
    for (repository, alias, judgment) in [
        (&nas, &vault, first),
        (&nas, &vault, unseen),
        (&nas, &vault, again),
        (&nas, &vault, quiet),
        (&nas, &shed, renamed),
        (&usb, &vault, other),
    ] {
        let kept = store
            .record_restic_judgment(repository, alias, &judgment)
            .await;
        assert!(kept.is_ok(), "the store keeps the judgment: {kept:?}");
    }
    assert_eq!(
        store.restic_judgments(by_id).await,
        Ok(vec![unseen, again, quiet, renamed]),
        "by its ID, under each alias it had, the last of each kind, in the order recorded"
    );
    assert_eq!(
        store.restic_judgments(by_alias).await,
        Ok(vec![unseen, again, quiet, other]),
        "by its alias, whichever repository it named"
    );
    assert_eq!(
        harness.reopened().await.restic_judgments(by_id).await,
        Ok(vec![unseen, again, quiet, renamed]),
        "a judgment outlives the daemon"
    );

    let finer = ResticJudgment {
        activity: ResticActivity::Active,
        began: at(200) + SignedDuration::from_micros(1_999),
        ended: at(201) + SignedDuration::from_micros(2_999),
    };
    let kept = store.record_restic_judgment(&usb, &shed, &finer).await;
    assert!(kept.is_ok(), "the store keeps the judgment: {kept:?}");
    let cut = ResticJudgment {
        activity: ResticActivity::Active,
        began: at(200) + SignedDuration::from_millis(1),
        ended: at(201) + SignedDuration::from_millis(2),
    };
    assert_eq!(
        store.restic_judgments(RepositoryKey::Id(&usb)).await,
        Ok(vec![other, cut]),
        "kept to the millisecond, cut, never rounded up"
    );
}

/// The checks of a quiet judgment that ends restic writing (decision 255,
/// point 11): no later one, as after the clock was set back, brings it back.
pub async fn run_restic_quiet(harness: &dyn ScheduleHarness) {
    let ids = (
        RepositoryId::parse(&"c1".repeat(32)),
        RepositoryId::parse(&"c2".repeat(32)),
    );
    assert!(
        ids.0.is_ok() && ids.1.is_ok(),
        "the suite's own IDs are valid"
    );
    let ((Ok(nas), Ok(usb)), Some(vault), Some(shed)) =
        (ids, alias("demo-vault"), alias("demo-shed"))
    else {
        return;
    };
    let store = harness.empty().await;
    let judged = |activity, began, ended| ResticJudgment {
        activity,
        began: at(began),
        ended: at(ended),
    };
    let other = judged(ResticActivity::Active, 10, 20);
    let ending = judged(ResticActivity::Quiet, 25, 26);
    for (repository, alias, judgment) in [
        (&nas, &shed, judged(ResticActivity::Active, 1, 2)),
        (&nas, &vault, judged(ResticActivity::Active, 10, 20)),
        (&usb, &vault, other),
        (&nas, &vault, ending),
    ] {
        let kept = store
            .record_restic_judgment(repository, alias, &judgment)
            .await;
        assert!(kept.is_ok(), "the store keeps the judgment: {kept:?}");
    }
    assert_eq!(
        store.restic_judgments(RepositoryKey::Id(&nas)).await,
        Ok(vec![ending]),
        "what it ended is gone, under each alias the repository had"
    );
    assert_eq!(
        store.restic_judgments(RepositoryKey::Id(&usb)).await,
        Ok(vec![other]),
        "another repository the alias named keeps its own"
    );

    let set_back = judged(ResticActivity::Quiet, 5, 6);
    let kept = store.record_restic_judgment(&nas, &vault, &set_back).await;
    assert!(kept.is_ok(), "the store keeps the judgment: {kept:?}");
    let known = store.restic_judgments(RepositoryKey::Id(&nas)).await;
    assert_eq!(known, Ok(vec![set_back]));
    assert_eq!(
        known.map(|known| restic_writing(&known)),
        Ok(None),
        "what ended stays ended"
    );
}

/// The checks of the skipped runs (decision 184, point 6), apart from the
/// planned runs.
pub async fn run_skipped(harness: &dyn ScheduleHarness) {
    a_new_store_keeps_no_skipped_run(harness).await;
    skipped_runs_come_newest_first(harness).await;
    of_two_skipped_at_once_the_later_recorded_comes_first(harness).await;
    skipped_runs_of_each_scheduled_thing_are_kept_apart(harness).await;
    only_the_newest_skipped_runs_are_kept(harness).await;
    a_skipped_run_is_kept_to_the_millisecond(harness).await;
    a_skipped_run_keeps_every_reason(harness).await;
    skipped_runs_outlive_the_daemon(harness).await;
    forgetting_planned_maintenance_forgets_its_skipped_runs(harness).await;
}

fn maintenance_of(name: &str, kind: ScheduledMaintenance) -> Option<ScheduledRun> {
    Some(ScheduledRun::Maintenance {
        repository: alias(name)?,
        kind,
    })
}

fn skip_of(run: &ScheduledRun, due: i64, skipped: i64) -> SkippedRun {
    SkippedRun {
        run: run.clone(),
        due: at(due),
        skipped_at: at(skipped),
        reason: SkipReason::HeldByBackups,
    }
}

async fn record(store: &dyn ScheduleStore, skipped: &SkippedRun) {
    let kept = store.record_skipped(skipped).await;
    assert!(kept.is_ok(), "the store keeps the skipped run: {kept:?}");
}

async fn skipped(store: &dyn ScheduleStore, run: &ScheduledRun) -> Vec<SkippedRun> {
    let kept = store.skipped_runs(run).await;
    assert!(kept.is_ok(), "the store answers: {kept:?}");
    kept.unwrap_or_default()
}

async fn a_new_store_keeps_no_skipped_run(harness: &dyn ScheduleHarness) {
    let Some(prune) = maintenance_of("demo-nas", ScheduledMaintenance::Prune) else {
        return;
    };
    assert_eq!(
        skipped(harness.empty().await.as_ref(), &prune).await,
        Vec::new()
    );
}

async fn skipped_runs_come_newest_first(harness: &dyn ScheduleHarness) {
    let Some(prune) = maintenance_of("demo-nas", ScheduledMaintenance::Prune) else {
        return;
    };
    let store = harness.empty().await;
    let (first, second, third) = (
        skip_of(&prune, 0, 100),
        skip_of(&prune, 100, 300),
        skip_of(&prune, 300, 200),
    );
    for skip in [&first, &second, &third] {
        record(store.as_ref(), skip).await;
    }
    assert_eq!(
        skipped(store.as_ref(), &prune).await,
        vec![second, third, first],
        "by when each was skipped, the newest first"
    );
}

/// Two skips of one run at the same moment come in the order they were
/// recorded, the later first.
async fn of_two_skipped_at_once_the_later_recorded_comes_first(harness: &dyn ScheduleHarness) {
    let Some(prune) = maintenance_of("demo-nas", ScheduledMaintenance::Prune) else {
        return;
    };
    let store = harness.empty().await;
    let (earlier, later) = (skip_of(&prune, 0, 100), skip_of(&prune, 50, 100));
    for skip in [&earlier, &later] {
        record(store.as_ref(), skip).await;
    }
    assert_eq!(
        skipped(store.as_ref(), &prune).await,
        vec![later, earlier],
        "the later recorded first"
    );
}

/// A plan and a repository may share a name, and a repository has a check
/// and a prune: each keeps its own skipped runs.
async fn skipped_runs_of_each_scheduled_thing_are_kept_apart(harness: &dyn ScheduleHarness) {
    let (Some(prune), Some(check), Some(other), Some(plan)) = (
        maintenance_of("demo-home", ScheduledMaintenance::Prune),
        maintenance_of("demo-home", ScheduledMaintenance::Check),
        maintenance_of("demo-usb", ScheduledMaintenance::Prune),
        plan("demo-home").map(ScheduledRun::Plan),
    ) else {
        return;
    };
    let store = harness.empty().await;
    let runs = [&prune, &check, &other, &plan];
    for (n, run) in (0_i64..).zip(runs) {
        record(store.as_ref(), &skip_of(run, n, n + 10)).await;
    }
    for (n, run) in (0_i64..).zip(runs) {
        assert_eq!(
            skipped(store.as_ref(), run).await,
            vec![skip_of(run, n, n + 10)],
            "{run:?}"
        );
    }
}

async fn only_the_newest_skipped_runs_are_kept(harness: &dyn ScheduleHarness) {
    let (Some(prune), Some(check)) = (
        maintenance_of("demo-nas", ScheduledMaintenance::Prune),
        maintenance_of("demo-nas", ScheduledMaintenance::Check),
    ) else {
        return;
    };
    let store = harness.empty().await;
    let most = i64::try_from(MAX_SKIPPED_KEPT).unwrap_or(i64::MAX);
    record(store.as_ref(), &skip_of(&check, 0, 1)).await;
    for n in 0..=most {
        record(store.as_ref(), &skip_of(&prune, n * 10, n * 10 + 5)).await;
    }
    let newest: Vec<SkippedRun> = (1..=most)
        .rev()
        .map(|n| skip_of(&prune, n * 10, n * 10 + 5))
        .collect();
    assert_eq!(
        skipped(store.as_ref(), &prune).await,
        newest,
        "the oldest is dropped once there are more than {MAX_SKIPPED_KEPT}"
    );
    assert_eq!(
        skipped(store.as_ref(), &check).await,
        vec![skip_of(&check, 0, 1)],
        "another scheduled thing's are kept whatever this one's count"
    );
}

async fn a_skipped_run_is_kept_to_the_millisecond(harness: &dyn ScheduleHarness) {
    let Some(prune) = maintenance_of("demo-nas", ScheduledMaintenance::Prune) else {
        return;
    };
    let store = harness.empty().await;
    record(
        store.as_ref(),
        &SkippedRun {
            run: prune.clone(),
            due: Timestamp::constant(1_800_000_000, 123_999_999),
            skipped_at: Timestamp::constant(1_800_000_600, 456_999_999),
            reason: SkipReason::RunGoing,
        },
    )
    .await;
    assert_eq!(
        skipped(store.as_ref(), &prune).await,
        vec![SkippedRun {
            run: prune,
            due: Timestamp::constant(1_800_000_000, 123_000_000),
            skipped_at: Timestamp::constant(1_800_000_600, 456_000_000),
            reason: SkipReason::RunGoing,
        }],
        "cut to the millisecond, never rounded up"
    );
}

async fn a_skipped_run_keeps_every_reason(harness: &dyn ScheduleHarness) {
    let Some(check) = maintenance_of("demo-nas", ScheduledMaintenance::Check) else {
        return;
    };
    let store = harness.empty().await;
    let kept: Vec<SkippedRun> = (0_i64..)
        .zip(SkipReason::ALL)
        .map(|(n, reason)| SkippedRun {
            reason,
            ..skip_of(&check, n, n)
        })
        .collect();
    for skip in &kept {
        record(store.as_ref(), skip).await;
    }
    let newest_first: Vec<SkippedRun> = kept.into_iter().rev().collect();
    assert_eq!(skipped(store.as_ref(), &check).await, newest_first);
}

async fn skipped_runs_outlive_the_daemon(harness: &dyn ScheduleHarness) {
    let Some(prune) = maintenance_of("demo-nas", ScheduledMaintenance::Prune) else {
        return;
    };
    let store = harness.empty().await;
    record(store.as_ref(), &skip_of(&prune, 0, 60)).await;
    drop(store);
    assert_eq!(
        skipped(harness.reopened().await.as_ref(), &prune).await,
        vec![skip_of(&prune, 0, 60)]
    );
}

/// A repository's skips of a kind go with its planned run of that kind:
/// a schedule added again, or maintenance back here, starts with none, as
/// skips from before tell nothing of it. Its other kind's skips, and a
/// plan's of the same name, stay.
async fn forgetting_planned_maintenance_forgets_its_skipped_runs(harness: &dyn ScheduleHarness) {
    let (Some(prune), Some(check), Some(plan), Some(nas)) = (
        maintenance_of("demo-nas", ScheduledMaintenance::Prune),
        maintenance_of("demo-nas", ScheduledMaintenance::Check),
        plan("demo-nas").map(ScheduledRun::Plan),
        alias("demo-nas"),
    ) else {
        return;
    };
    let store = harness.empty().await;
    for run in [&prune, &check, &plan] {
        record(store.as_ref(), &skip_of(run, 0, 60)).await;
    }
    assert_eq!(
        store
            .unplan_maintenance(&nas, ScheduledMaintenance::Prune)
            .await,
        Ok(())
    );
    assert_eq!(skipped(store.as_ref(), &prune).await, Vec::new());
    assert_eq!(
        skipped(store.as_ref(), &check).await,
        vec![skip_of(&check, 0, 60)]
    );
    assert_eq!(
        skipped(store.as_ref(), &plan).await,
        vec![skip_of(&plan, 0, 60)]
    );
}

/// The checks of a queued scheduled run leaving the operation log (decision
/// 184, point 5), apart from the skipped runs: the log is the one in the
/// same database, as the real store keeps both in one file.
pub async fn run_skip_queued(harness: &dyn ScheduleHarness) {
    a_queued_run_leaves_the_log_for_its_skip(harness).await;
    a_queued_run_leaves_the_log_with_no_skip(harness).await;
    a_run_no_longer_queued_is_left_as_it_is(harness).await;
}

fn operation_id(n: u128) -> OperationId {
    OperationId::from_uuid(Uuid::from_u128(n))
}

/// A queued scheduled prune, the operation `n`.
fn queued_prune(n: u128) -> Operation {
    Operation::queue(
        operation_id(n),
        OperationKind::Prune,
        Trigger::Schedule,
        Target {
            plan: None,
            repository: None,
        },
        at(0),
    )
}

async fn log_operation(log: &dyn OperationStore, operation: &Operation) {
    let saved = log.save(operation, None).await;
    assert!(saved.is_ok(), "the log keeps the operation: {saved:?}");
}

async fn status_of(log: &dyn OperationStore, n: u128) -> Option<OperationStatus> {
    let found = log.get(operation_id(n)).await;
    assert!(found.is_ok(), "the log answers: {found:?}");
    found.ok().flatten().map(|detail| detail.record.status)
}

async fn a_queued_run_leaves_the_log_for_its_skip(harness: &dyn ScheduleHarness) {
    let Some(prune) = maintenance_of("demo-nas", ScheduledMaintenance::Prune) else {
        return;
    };
    let store = harness.empty().await;
    let log = harness.operations().await;
    log_operation(log.as_ref(), &queued_prune(1)).await;
    log_operation(log.as_ref(), &queued_prune(2)).await;
    let skip = skip_of(&prune, 0, 60);
    assert_eq!(
        store.skip_queued(operation_id(1), Some(&skip)).await,
        Ok(true)
    );
    assert_eq!(status_of(log.as_ref(), 1).await, None, "the row is gone");
    assert_eq!(
        status_of(log.as_ref(), 2).await,
        Some(OperationStatus::Queued),
        "another queued row stays"
    );
    assert_eq!(
        skipped(store.as_ref(), &prune).await,
        vec![skip],
        "its skip is kept in its place"
    );
}

async fn a_queued_run_leaves_the_log_with_no_skip(harness: &dyn ScheduleHarness) {
    let Some(prune) = maintenance_of("demo-nas", ScheduledMaintenance::Prune) else {
        return;
    };
    let store = harness.empty().await;
    let log = harness.operations().await;
    log_operation(log.as_ref(), &queued_prune(1)).await;
    assert_eq!(store.skip_queued(operation_id(1), None).await, Ok(true));
    assert_eq!(status_of(log.as_ref(), 1).await, None, "the row is gone");
    assert_eq!(skipped(store.as_ref(), &prune).await, Vec::new());
}

/// A run a person canceled, or one the log never had, is no longer queued:
/// nothing changes, and its skip isn't kept.
async fn a_run_no_longer_queued_is_left_as_it_is(harness: &dyn ScheduleHarness) {
    let Some(prune) = maintenance_of("demo-nas", ScheduledMaintenance::Prune) else {
        return;
    };
    let store = harness.empty().await;
    let log = harness.operations().await;
    let mut canceled = queued_prune(1);
    let step = canceled.cancel(at(30));
    assert!(step.is_ok(), "a queued operation is canceled: {step:?}");
    log_operation(log.as_ref(), &canceled).await;
    let earlier = skip_of(&prune, 0, 10);
    record(store.as_ref(), &earlier).await;

    let skip = skip_of(&prune, 20, 60);
    assert_eq!(
        store.skip_queued(operation_id(1), Some(&skip)).await,
        Ok(false),
        "a canceled run is no longer queued"
    );
    assert_eq!(
        status_of(log.as_ref(), 1).await,
        Some(OperationStatus::Canceled),
        "the canceled row stays as it was"
    );
    assert_eq!(
        store.skip_queued(operation_id(2), Some(&skip)).await,
        Ok(false),
        "a run the log never had is no longer queued"
    );
    assert_eq!(status_of(log.as_ref(), 2).await, None);
    assert_eq!(
        skipped(store.as_ref(), &prune).await,
        vec![earlier],
        "no skip is kept for either"
    );
}
