use super::*;
use crate::Uuid;

fn marker(n: u128, alias: &str, second: i64) -> DeletionMarker {
    DeletionMarker {
        operation: OperationId::from_uuid(Uuid::from_u128(n)),
        repository: RepositoryAlias::parse(alias).expect("an alias"),
        since: Timestamp::from_second(1_800_000_000 + second).expect("a time"),
    }
}

#[test]
fn a_pairing_starts_while_no_prune_is_deleting() {
    assert_eq!(decide_pairing_start(&[]), Ok(()));
}

#[test]
fn a_pairing_is_refused_while_a_prune_deletes_naming_it() {
    let deleting = marker(1, "demo", 0);
    assert_eq!(
        decide_pairing_start(std::slice::from_ref(&deleting)),
        Err(PairBlocked::Deleting {
            operation: deleting.operation,
            repository: deleting.repository,
        })
    );
}

#[test]
fn of_several_prunes_the_one_deleting_longest_is_named() {
    let longest = marker(2, "photos", 0);
    let deleting = [
        marker(1, "demo", 30),
        longest.clone(),
        marker(3, "docs", 60),
    ];
    assert_eq!(
        decide_pairing_start(&deleting),
        Err(PairBlocked::Deleting {
            operation: longest.operation,
            repository: longest.repository,
        })
    );
}
