//! A paired machine's kept verdicts on SQLite alone (decision 210): a
//! refusal time this version can't read reads as corrupt, never as a
//! default and never as a panic.

mod support;

use app::ports::{LeaseCache, StoreError};
use support::*;

const REPOSITORY: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

/// A refusal of the claim of [`REPOSITORY`] first refused at `refused_at`,
/// in milliseconds, written past the schema's CHECKs.
async fn refused_at(scratch: &Scratch, refused_at: i64) {
    sqlx::query(
        "INSERT INTO machine_verdicts (repo_id, verdict, held_by, told, refused_at) \
         VALUES (?1, 'refused', NULL, 0, ?2)",
    )
    .bind(REPOSITORY)
    .bind(refused_at)
    .execute(&mut scratch.unchecked().await)
    .await
    .unwrap();
}

#[tokio::test]
async fn a_refusal_time_past_the_last_there_is_reads_as_corrupt() {
    let scratch = Scratch::new();
    let store = scratch.open().await;
    refused_at(&scratch, 1_800_000_000_000).await;
    let held = store.load().await.unwrap();
    let kept = held.verdicts().next().map(|(_, kept)| kept.refused_at);
    assert_eq!(
        kept,
        Some(Some(
            domain::Timestamp::from_millisecond(1_800_000_000_000).unwrap()
        ))
    );

    let scratch = Scratch::new();
    let store = scratch.open().await;
    refused_at(&scratch, i64::MAX).await;
    let outcome = store.load().await;
    assert!(
        matches!(outcome, Err(StoreError::Corrupt { .. })),
        "{outcome:?}"
    );
}
