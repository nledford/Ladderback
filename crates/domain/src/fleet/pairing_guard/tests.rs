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
    assert_eq!(decide_pairing_start(&[], None, holder(1), at(0)), Ok(()));
}

#[test]
fn a_pairing_is_refused_while_a_prune_deletes_naming_it() {
    let deleting = marker(1, "demo", 0);
    assert_eq!(
        decide_pairing_start(std::slice::from_ref(&deleting), None, holder(1), at(0)),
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
        decide_pairing_start(&deleting, None, holder(1), at(0)),
        Err(PairBlocked::Deleting {
            operation: longest.operation,
            repository: longest.repository,
        })
    );
}

/// Each prune's hold is a file of its own in the holds' folder, named by
/// the operation alone, which the worker and the store both work out.
#[test]
fn each_prune_has_a_hold_of_its_own_named_by_its_operation() {
    let first = OperationId::from_uuid(Uuid::from_u128(0x0190_0000_0000_7000_8000_0000_0000_00cc));
    let other = OperationId::from_uuid(Uuid::from_u128(0x0190_0000_0000_7000_8000_0000_0000_00cd));
    assert_eq!(
        deletion_hold_file(first),
        "01900000-0000-7000-8000-0000000000cc.lock"
    );
    assert_ne!(deletion_hold_file(first), deletion_hold_file(other));
}

fn at(second: i64) -> Timestamp {
    Timestamp::from_second(1_800_000_000 + second).expect("a time")
}

fn holder(n: u128) -> PairingAttemptId {
    PairingAttemptId::from_uuid(Uuid::from_u128(n))
}

fn attempt(n: u128, renewed: i64) -> PairingAttempt {
    PairingAttempt {
        holder: holder(n),
        renewed: at(renewed),
    }
}

/// Ten minutes, in seconds.
const LAPSE: i64 = 600;

#[test]
fn a_prune_deletes_while_no_pairing_is_under_way() {
    assert_eq!(decide_deletion(None, at(0)), Ok(()));
}

/// A pairing renewed up to ten minutes ago, the edge included, is under
/// way; one second later it is not (#2215).
#[test]
fn a_prune_deletes_nothing_while_a_pairing_renewed_within_ten_minutes_is_under_way() {
    assert_eq!(
        decide_deletion(Some(&attempt(1, 0)), at(LAPSE)),
        Err(PairingUnderway)
    );
    assert_eq!(decide_deletion(Some(&attempt(1, 0)), at(LAPSE + 1)), Ok(()));
}

/// A clock set back puts the last renewal ahead of now: an attempt counts
/// only within ten minutes of it, that way too, so a crashed pairing never
/// stops prunes for good (#2215).
#[test]
fn a_pairing_renewed_ahead_of_a_clock_set_back_counts_only_within_ten_minutes() {
    assert_eq!(
        decide_deletion(Some(&attempt(1, LAPSE)), at(0)),
        Err(PairingUnderway)
    );
    assert_eq!(decide_deletion(Some(&attempt(1, LAPSE + 1)), at(0)), Ok(()));
}

#[test]
fn a_second_pairing_is_refused_while_one_is_under_way() {
    assert_eq!(
        decide_pairing_start(&[], Some(&attempt(1, 0)), holder(2), at(LAPSE)),
        Err(PairBlocked::Underway)
    );
}

/// A pairing whose attempt has lapsed, its process gone, keeps no other
/// from starting, either way on the clock.
#[test]
fn a_pairing_starts_once_the_attempt_kept_has_lapsed() {
    assert_eq!(
        decide_pairing_start(&[], Some(&attempt(1, 0)), holder(2), at(LAPSE + 1)),
        Ok(())
    );
    assert_eq!(
        decide_pairing_start(&[], Some(&attempt(1, LAPSE + 1)), holder(2), at(0)),
        Ok(())
    );
}

/// A pairing renewing its own attempt goes on.
#[test]
fn a_pairing_goes_on_over_its_own_attempt() {
    assert_eq!(
        decide_pairing_start(&[], Some(&attempt(1, 0)), holder(1), at(LAPSE)),
        Ok(())
    );
}

/// A prune deleting is named before another pairing: it says what to wait
/// for.
#[test]
fn a_prune_deleting_is_named_over_a_pairing_under_way() {
    let deleting = marker(1, "demo", 0);
    assert_eq!(
        decide_pairing_start(
            std::slice::from_ref(&deleting),
            Some(&attempt(1, 0)),
            holder(2),
            at(0)
        ),
        Err(PairBlocked::Deleting {
            operation: deleting.operation,
            repository: deleting.repository,
        })
    );
}

/// A pairing whose `Pair` was sent writes its pin only while its own
/// attempt is live, the edge included (#2215).
#[test]
fn a_pin_is_written_while_the_pairings_own_attempt_is_live() {
    assert_eq!(
        decide_pin(&[], Some(&attempt(1, 0)), holder(1), at(LAPSE)),
        Ok(())
    );
}

/// One whose attempt lapsed, either way on the clock, or is gone, writes
/// none: a prune may have deleted, and ended, meanwhile.
#[test]
fn a_pin_isnt_written_once_the_pairings_attempt_lapsed_or_went() {
    for (kept, now) in [
        (Some(attempt(1, 0)), at(LAPSE + 1)),
        (Some(attempt(1, LAPSE + 1)), at(0)),
        (None, at(0)),
        (Some(attempt(2, 0)), at(LAPSE + 1)),
    ] {
        assert_eq!(
            decide_pin(&[], kept.as_ref(), holder(1), now),
            Err(PairBlocked::Lapsed),
            "{kept:?} at {now}"
        );
    }
}

/// Another pairing's live attempt took its place: it says so.
#[test]
fn a_pin_isnt_written_while_another_pairing_is_under_way() {
    assert_eq!(
        decide_pin(&[], Some(&attempt(2, 0)), holder(1), at(0)),
        Err(PairBlocked::Underway)
    );
}

/// A prune deleting is named first.
#[test]
fn a_pin_isnt_written_while_a_prune_deletes() {
    let deleting = marker(1, "demo", 0);
    assert_eq!(
        decide_pin(
            std::slice::from_ref(&deleting),
            Some(&attempt(1, 0)),
            holder(1),
            at(0)
        ),
        Err(PairBlocked::Deleting {
            operation: deleting.operation,
            repository: deleting.repository,
        })
    );
}
