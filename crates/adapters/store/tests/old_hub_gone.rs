//! The statement that the hub a machine left is gone, and the hold after
//! leaving it ends, on SQLite alone (#2078): a row this version didn't write
//! reads as corrupt, never as a default and never as a panic, and a hold
//! that can't be read is ended all the same, naming no hub and no end.

mod support;

use app::ports::{HoldEnded, LeaseCache, StoreError};
use domain::Timestamp;
use domain::maintenance::{HoldEnding, OldHubGone};
use support::*;

fn now() -> Timestamp {
    Timestamp::from_millisecond(1_800_000_060_000).unwrap()
}

fn corrupt<T: std::fmt::Debug>(outcome: Result<T, StoreError>, what: &str) {
    assert!(
        matches!(outcome, Err(StoreError::Corrupt { .. })),
        "{what}: {outcome:?}"
    );
}

/// `insert`, run past the schema's CHECKs, as damage or a later version
/// could leave the row.
async fn written(scratch: &Scratch, insert: &'static str) {
    sqlx::query(insert)
        .execute(&mut scratch.unchecked().await)
        .await
        .unwrap();
}

#[tokio::test]
async fn a_statement_this_version_didnt_write_reads_as_corrupt() {
    for (what, insert) in [
        (
            "a key of 31 bytes",
            "INSERT INTO machine_old_hub_gone (id, hub_key, stated_at, hold_until) \
             VALUES (1, zeroblob(31), 1800000060000, NULL)",
        ),
        (
            "a time past the last there is",
            "INSERT INTO machine_old_hub_gone (id, hub_key, stated_at, hold_until) \
             VALUES (1, NULL, 9223372036854775807, NULL)",
        ),
        (
            "an end past the last time there is",
            "INSERT INTO machine_old_hub_gone (id, hub_key, stated_at, hold_until) \
             VALUES (1, NULL, 1800000060000, 9223372036854775807)",
        ),
    ] {
        let scratch = Scratch::new();
        let store = scratch.open().await;
        written(&scratch, insert).await;
        corrupt(store.old_hub_gone().await, what);
    }
}

/// A hold whose row can't be read, by its key or a time past the last
/// there is, is ended all the same: the person has no other way out.
#[tokio::test]
async fn i1_a_hold_that_cant_be_read_is_ended_naming_no_hub_and_no_end() {
    for (what, insert) in [
        (
            "a key of 31 bytes",
            "INSERT INTO machine_hold_after_leaving (id, hub_key, left_at, until) \
             VALUES (1, zeroblob(31), 1800000000000, 1800608400000)",
        ),
        (
            "an end past the last time there is",
            "INSERT INTO machine_hold_after_leaving (id, hub_key, left_at, until) \
             VALUES (1, NULL, 1800000000000, 9223372036854775807)",
        ),
    ] {
        let scratch = Scratch::new();
        let store = scratch.open().await;
        written(&scratch, insert).await;
        corrupt(store.hold_after_leaving().await, what);
        let said = OldHubGone {
            hub: None,
            stated_at: now(),
            hold_until: None,
        };
        assert_eq!(
            store
                .end_hold(&HoldEnding::Unreadable, now())
                .await
                .unwrap(),
            HoldEnded::Ended(said),
            "{what}"
        );
        assert_eq!(store.hold_after_leaving().await.unwrap(), None, "{what}");
        assert_eq!(store.old_hub_gone().await.unwrap(), Some(said), "{what}");
        let reopened = scratch.open().await;
        assert_eq!(reopened.old_hub_gone().await.unwrap(), Some(said), "{what}");
    }
}
