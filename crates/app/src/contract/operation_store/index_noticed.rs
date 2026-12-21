//! The contract of [`OperationStore::noticed`] for an incomplete index
//! (#2232; §16, decision 223): when the last operation that noticed a
//! repository's index incomplete ended, by the repository's ID or by the
//! alias it ran under.
//! One that recovery ended is a case of the recovery suite, which runs on
//! a store of its own.

use domain::execution::{
    FailureReason, Operation, OperationKind, Target, Trigger, Warning, WarningKind,
};
use domain::fleet::RepositoryCondition;
use domain::{RepositoryAlias, RepositoryId, Timestamp};

use super::{applied, at, id, save};
use crate::ports::{Noticed, OperationStore, RepositoryKey};

pub(super) async fn run(store: &dyn OperationStore) {
    let ids: Option<Vec<RepositoryId>> = ["a1", "a2", "a3"]
        .into_iter()
        .map(|byte| RepositoryId::parse(&byte.repeat(32)).ok())
        .collect();
    let aliases: Option<Vec<RepositoryAlias>> = ["demo-attic", "demo-cellar"]
        .into_iter()
        .map(|name| RepositoryAlias::parse(name).ok())
        .collect();
    assert!(
        ids.is_some() && aliases.is_some(),
        "the case's own IDs and aliases are valid"
    );
    let (Some([damaged, other, by_alias]), Some([attic, cellar])) = (
        ids.and_then(|ids| <[RepositoryId; 3]>::try_from(ids).ok()),
        aliases.and_then(|aliases| <[RepositoryAlias; 2]>::try_from(aliases).ok()),
    ) else {
        return;
    };

    a_repository_nothing_noticed_has_no_answer(store, &damaged).await;
    the_last_to_end_of_every_kind_of_notice_is_the_answer(store, &damaged, &other).await;
    an_entry_with_no_id_is_asked_by_the_alias_its_operations_ran_under(
        store, &by_alias, &attic, &cellar,
    )
    .await;
    an_operation_still_running_has_noticed_it_with_no_end(store).await;
}

/// An operation of `kind` on `repository` under `alias`, queued at `n`
/// seconds, started at `start` and still running.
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

fn warning(kind: WarningKind) -> Warning {
    Warning {
        kind,
        item: None,
        during: "check".to_owned(),
        detail: "2: Tree ID `0a1b2c3d` not found in index".to_owned(),
    }
}

/// `op` ended at `end` seconds, with `warning` when given.
fn warned(mut op: Operation, warning_kind: WarningKind, end: i64) -> Operation {
    applied(op.record_warning(warning(warning_kind)));
    applied(op.succeed(at(end)));
    op
}

fn failed_at(mut op: Operation, reason: FailureReason, end: i64) -> Operation {
    applied(op.fail(reason, at(end)));
    op
}

/// When what [`answer`] found ended; `None` too while it runs.
async fn noticed(store: &dyn OperationStore, repository: RepositoryKey<'_>) -> Option<Timestamp> {
    answer(store, repository)
        .await
        .and_then(|noticed| noticed.at)
}

pub(super) async fn answer(
    store: &dyn OperationStore,
    repository: RepositoryKey<'_>,
) -> Option<Noticed> {
    let answer = store
        .noticed(RepositoryCondition::IndexIncomplete, repository)
        .await;
    assert!(
        answer.is_ok(),
        "asking about {repository:?} failed: {answer:?}"
    );
    answer.ok().flatten()
}

async fn a_repository_nothing_noticed_has_no_answer(
    store: &dyn OperationStore,
    repository: &RepositoryId,
) {
    assert_eq!(answer(store, RepositoryKey::Id(repository)).await, None);
}

/// A backup's or a check's warning, a read's failure and a refused prune
/// each notice it; the answer is the end of the one that ended last,
/// whatever order they were queued in. Data awaiting recovery, other
/// warnings and failures, and another repository's notices don't count.
async fn the_last_to_end_of_every_kind_of_notice_is_the_answer(
    store: &dyn OperationStore,
    damaged: &RepositoryId,
    other: &RepositoryId,
) {
    let Ok(alias) = RepositoryAlias::parse("demo-vault") else {
        return;
    };
    let index_incomplete = || FailureReason::IndexIncomplete {
        detail: "Tree ID `0a1b2c3d` not found in index".to_owned(),
    };
    let key = RepositoryKey::Id(damaged);
    // A long check queued first, ending last of the warnings.
    save(
        store,
        &warned(
            running(0xa00, OperationKind::Check, damaged, &alias, 1_000),
            WarningKind::RepositoryIndexIncomplete,
            5_000,
        ),
        None,
    )
    .await;
    save(
        store,
        &warned(
            running(0xa01, OperationKind::Backup, damaged, &alias, 2_000),
            WarningKind::RepositoryIndexIncomplete,
            2_100,
        ),
        None,
    )
    .await;
    assert_eq!(noticed(store, key).await, Some(at(5_000)));
    // Neither data awaiting recovery nor another failure notices it.
    save(
        store,
        &warned(
            running(0xa02, OperationKind::Check, damaged, &alias, 6_000),
            WarningKind::RepositoryDataAwaitingRecovery,
            6_100,
        ),
        None,
    )
    .await;
    save(
        store,
        &failed_at(
            running(0xa03, OperationKind::Restore, damaged, &alias, 6_200),
            FailureReason::DataAwaitingRecovery {
                detail: "Blob ID `0a1b2c3d` not found in index".to_owned(),
            },
            6_300,
        ),
        None,
    )
    .await;
    save(
        store,
        &failed_at(
            running(0xa04, OperationKind::Prune, damaged, &alias, 6_400),
            FailureReason::EngineFailed {
                detail: "the repository couldn't be reached".to_owned(),
            },
            6_500,
        ),
        None,
    )
    .await;
    // Another repository's notice, under the same alias, is its own.
    save(
        store,
        &failed_at(
            running(0xa05, OperationKind::Prune, other, &alias, 6_600),
            FailureReason::PruneRefusedDamaged {
                detail: "Tree ID `0a1b2c3d` not found in index".to_owned(),
            },
            6_700,
        ),
        None,
    )
    .await;
    assert_eq!(noticed(store, key).await, Some(at(5_000)));
    save(
        store,
        &failed_at(
            running(0xa06, OperationKind::Restore, damaged, &alias, 7_000),
            index_incomplete(),
            7_100,
        ),
        None,
    )
    .await;
    assert_eq!(noticed(store, key).await, Some(at(7_100)));
    save(
        store,
        &failed_at(
            running(0xa07, OperationKind::Prune, damaged, &alias, 8_000),
            FailureReason::PruneRefusedDamaged {
                detail: "Tree ID `0a1b2c3d` not found in index".to_owned(),
            },
            8_100,
        ),
        None,
    )
    .await;
    assert_eq!(noticed(store, key).await, Some(at(8_100)));
    assert_eq!(
        noticed(store, RepositoryKey::Id(other)).await,
        Some(at(6_700))
    );
}

/// Asked by alias, the operations that recorded that alias count, under
/// whatever ID; another alias's don't.
async fn an_entry_with_no_id_is_asked_by_the_alias_its_operations_ran_under(
    store: &dyn OperationStore,
    repository: &RepositoryId,
    attic: &RepositoryAlias,
    cellar: &RepositoryAlias,
) {
    save(
        store,
        &warned(
            running(0xb00, OperationKind::Check, repository, attic, 9_000),
            WarningKind::RepositoryIndexIncomplete,
            9_100,
        ),
        None,
    )
    .await;
    save(
        store,
        &failed_at(
            running(0xb01, OperationKind::Download, repository, cellar, 9_200),
            FailureReason::IndexIncomplete {
                detail: "Data Blob `0a1b2c3d`  not found in index".to_owned(),
            },
            9_300,
        ),
        None,
    )
    .await;
    assert_eq!(
        noticed(store, RepositoryKey::Alias(attic)).await,
        Some(at(9_100))
    );
    assert_eq!(
        answer(store, RepositoryKey::Alias(attic)).await,
        Some(Noticed {
            at: Some(at(9_100)),
            repository: Some(repository.clone()),
        }),
        "asked by alias, the answer names the repository the operation named"
    );
    assert_eq!(
        noticed(store, RepositoryKey::Alias(cellar)).await,
        Some(at(9_300))
    );
    let Ok(never) = RepositoryAlias::parse("demo-never-damaged") else {
        return;
    };
    assert_eq!(answer(store, RepositoryKey::Alias(&never)).await, None);
}

/// An operation still running whose warning the log keeps, as it keeps a
/// success's before its ending hooks run, noticed it at no time yet: not
/// when it started or was queued, which may be long before the warning,
/// and over every notice that ended, even one that ended after it started.
/// By ID and by alias alike; asked by alias, the answer names no ID when
/// the operation named none.
async fn an_operation_still_running_has_noticed_it_with_no_end(store: &dyn OperationStore) {
    let (Ok(loft), Ok(garret), Ok(repository)) = (
        RepositoryAlias::parse("demo-loft"),
        RepositoryAlias::parse("demo-garret"),
        RepositoryId::parse(&"a4".repeat(32)),
    ) else {
        return;
    };
    let mut unnamed = Operation::queue(
        id(0xc00),
        OperationKind::Backup,
        Trigger::Manual,
        Target {
            plan: None,
            repository: None,
        },
        at(10_000),
    )
    .with_repository_alias(loft.clone());
    applied(unnamed.start(at(10_500)));
    applied(unnamed.record_warning(warning(WarningKind::RepositoryIndexIncomplete)));
    save(store, &unnamed, None).await;
    assert_eq!(
        answer(store, RepositoryKey::Alias(&loft)).await,
        Some(Noticed {
            at: None,
            repository: None,
        })
    );
    let mut backup = running(0xc01, OperationKind::Backup, &repository, &garret, 11_000);
    applied(backup.record_warning(warning(WarningKind::RepositoryIndexIncomplete)));
    save(store, &backup, None).await;
    save(
        store,
        &warned(
            running(0xc02, OperationKind::Check, &repository, &garret, 11_500),
            WarningKind::RepositoryIndexIncomplete,
            12_000,
        ),
        None,
    )
    .await;
    let still_running = Some(Noticed {
        at: None,
        repository: Some(repository.clone()),
    });
    assert_eq!(
        answer(store, RepositoryKey::Id(&repository)).await,
        still_running
    );
    assert_eq!(
        answer(store, RepositoryKey::Alias(&garret)).await,
        still_running
    );
}
