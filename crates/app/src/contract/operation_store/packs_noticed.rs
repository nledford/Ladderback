//! The contract of [`OperationStore::noticed`] for pack files missing
//! (#2234; §16, decisions 223 and 231): when the last operation that
//! noticed pack files of a repository missing ended, by the repository's ID
//! or by the alias it ran under. A check notices them by its result's
//! count, a prune by its refusal; nothing that notices an incomplete index
//! does.

use domain::execution::{
    FailureReason, Operation, OperationKind, PackFault, Target, Trigger, Warning, WarningKind,
};
use domain::fleet::RepositoryCondition;
use domain::planning::DataRead;
use domain::repository_activity::ResticWriting;
use domain::{RepositoryAlias, RepositoryId, Timestamp};

use super::{applied, at, id, save};
use crate::ports::{
    CheckSummary, EngineResult, IndexFindings, Noticed, OperationStore, RepositoryKey,
};

pub(super) async fn run(store: &dyn OperationStore) {
    let parsed = (
        RepositoryId::parse(&"b1".repeat(32)),
        RepositoryId::parse(&"b2".repeat(32)),
        RepositoryAlias::parse("demo-packs-vault"),
        RepositoryAlias::parse("demo-packs-shed"),
    );
    assert!(
        parsed.0.is_ok() && parsed.1.is_ok() && parsed.2.is_ok() && parsed.3.is_ok(),
        "the case's own IDs and aliases are valid"
    );
    let (Ok(lost), Ok(other), Ok(vault), Ok(shed)) = parsed else {
        return;
    };

    a_check_that_counted_none_or_didnt_count_notices_nothing(store, &lost, &vault).await;
    a_check_that_counted_one_and_a_refused_prune_notice_them(store, &lost, &other, &vault).await;
    asked_by_alias_the_operations_under_it_count(store, &other, &shed).await;
}

/// A maintenance operation of `kind` on `repository` under `alias`, queued
/// and started at `start` seconds.
fn running(
    n: u128,
    kind: OperationKind,
    repository: &RepositoryId,
    alias: &RepositoryAlias,
    start: i64,
) -> Operation {
    let mut op = Operation::queue(
        id(n),
        kind,
        Trigger::Manual,
        Target {
            plan: None,
            repository: Some(repository.clone()),
        },
        at(start),
    )
    .with_repository_alias(alias.clone());
    applied(op.start(at(start)));
    op
}

/// A check of `repository` under `alias` that ran from `start` to `end`
/// seconds and counted `missing` pack files missing.
async fn checked(
    store: &dyn OperationStore,
    n: u128,
    (repository, alias): (&RepositoryId, &RepositoryAlias),
    (start, end): (i64, i64),
    missing: Option<u64>,
) {
    let mut check = running(n, OperationKind::Check, repository, alias, start);
    applied(check.succeed(at(end)));
    let summary = CheckSummary {
        repository: repository.clone(),
        errors: 0,
        warnings: 0,
        read: DataRead::Structure,
        index: IndexFindings {
            incomplete: 0,
            awaiting_recovery: 0,
            trees_walked: true,
            packs_missing: missing,
        },
    };
    save(store, &check, Some(&EngineResult::Check(summary))).await;
}

/// A prune of `repository` under `alias` that ran from `start` to `end`
/// seconds and failed for `reason`.
async fn refused(
    store: &dyn OperationStore,
    n: u128,
    (repository, alias): (&RepositoryId, &RepositoryAlias),
    (start, end): (i64, i64),
    reason: FailureReason,
) {
    let mut prune = running(n, OperationKind::Prune, repository, alias, start);
    applied(prune.fail(reason, at(end)));
    save(store, &prune, None).await;
}

fn pack_missing() -> FailureReason {
    FailureReason::PruneRefusedPackMissing {
        what: PackFault::Size,
        pack: "0a1b2c3d".to_owned(),
        detail: "Pack `0a1b2c3d` has another size".to_owned(),
    }
}

async fn answer(store: &dyn OperationStore, repository: RepositoryKey<'_>) -> Option<Noticed> {
    let answer = store
        .noticed(RepositoryCondition::PacksMissing, repository)
        .await;
    assert!(
        answer.is_ok(),
        "asking about {repository:?} failed: {answer:?}"
    );
    answer.ok().flatten()
}

async fn noticed(store: &dyn OperationStore, repository: RepositoryKey<'_>) -> Option<Timestamp> {
    answer(store, repository)
        .await
        .and_then(|noticed| noticed.at)
}

/// A check that counted no pack file missing, or one recorded before they
/// were counted, notices nothing; nor does an incomplete index, by a
/// warning or a refused prune, nor a prune that failed otherwise.
async fn a_check_that_counted_none_or_didnt_count_notices_nothing(
    store: &dyn OperationStore,
    lost: &RepositoryId,
    vault: &RepositoryAlias,
) {
    let on = (lost, vault);
    checked(store, 0xd00, on, (20_000, 20_100), Some(0)).await;
    checked(store, 0xd01, on, (20_200, 20_300), None).await;
    let mut warned = running(0xd02, OperationKind::Check, lost, vault, 20_400);
    applied(warned.record_warning(Warning {
        kind: WarningKind::RepositoryIndexIncomplete,
        item: None,
        during: "check".to_owned(),
        detail: "2: Tree ID `0a1b2c3d` not found in index".to_owned(),
    }));
    applied(warned.succeed(at(20_500)));
    save(store, &warned, None).await;
    let damaged = || FailureReason::PruneRefusedDamaged {
        detail: "Tree ID `0a1b2c3d` not found in index".to_owned(),
    };
    refused(store, 0xd03, on, (20_600, 20_700), damaged()).await;
    let unreachable = FailureReason::EngineFailed {
        detail: "the repository couldn't be reached".to_owned(),
    };
    refused(store, 0xd04, on, (20_800, 20_900), unreachable).await;
    assert_eq!(answer(store, RepositoryKey::Id(lost)).await, None);
    // Restic writing is judged by scheduled prunes, not read from the log
    // (decision 255, point 10).
    assert_eq!(
        store
            .noticed(
                RepositoryCondition::ResticWriting(ResticWriting {
                    locks_unseen: false
                }),
                RepositoryKey::Id(lost)
            )
            .await,
        Ok(None)
    );
    // The incomplete index those noticed is its own condition.
    assert!(
        store
            .noticed(
                RepositoryCondition::IndexIncomplete,
                RepositoryKey::Id(lost)
            )
            .await
            .is_ok_and(|noticed| noticed.is_some())
    );
}

/// A check that counted one pack file missing notices them, and so does a
/// prune refused for one; the answer is the end of the one that ended
/// last. Another repository's, under the same alias, is its own.
async fn a_check_that_counted_one_and_a_refused_prune_notice_them(
    store: &dyn OperationStore,
    lost: &RepositoryId,
    other: &RepositoryId,
    vault: &RepositoryAlias,
) {
    let key = RepositoryKey::Id(lost);
    checked(store, 0xd10, (lost, vault), (21_000, 21_100), Some(1)).await;
    assert_eq!(noticed(store, key).await, Some(at(21_100)));
    refused(
        store,
        0xd11,
        (lost, vault),
        (21_200, 21_300),
        pack_missing(),
    )
    .await;
    assert_eq!(
        answer(store, key).await,
        Some(Noticed {
            at: Some(at(21_300)),
            repository: Some(lost.clone()),
        })
    );
    // A check that counted none since doesn't move the answer: the status
    // summary reads the checks after it.
    checked(store, 0xd12, (lost, vault), (21_400, 21_500), Some(0)).await;
    refused(
        store,
        0xd13,
        (other, vault),
        (21_600, 21_700),
        pack_missing(),
    )
    .await;
    assert_eq!(noticed(store, key).await, Some(at(21_300)));
    assert_eq!(
        noticed(store, RepositoryKey::Id(other)).await,
        Some(at(21_700))
    );
}

/// Asked by alias, the operations that recorded that alias count, under
/// whatever ID, and the answer names the ID the last to end named.
async fn asked_by_alias_the_operations_under_it_count(
    store: &dyn OperationStore,
    other: &RepositoryId,
    shed: &RepositoryAlias,
) {
    let key = RepositoryKey::Alias(shed);
    assert_eq!(answer(store, key).await, None);
    checked(store, 0xd20, (other, shed), (22_000, 22_100), Some(4)).await;
    assert_eq!(
        answer(store, key).await,
        Some(Noticed {
            at: Some(at(22_100)),
            repository: Some(other.clone()),
        })
    );
}
