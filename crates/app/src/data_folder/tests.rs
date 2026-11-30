use std::path::PathBuf;
use std::sync::Arc;

use async_trait::async_trait;
use domain::Timestamp;
use domain::execution::data_folder::DataFolder;
use domain::planning::Source;

use super::CopyBeforeBackup;
use crate::fakes::{FakeClock, FakeSources, InMemoryDailyCopy};
use crate::ports::{DailyCopyError, NormalizeSources, SourcesError};

const DATA: &str = "/Users/demo/Library/Application Support/Ladderback";

fn now() -> Timestamp {
    "2026-11-30T09:00:00Z".parse().unwrap()
}

fn sources(texts: &[&str]) -> Vec<Source> {
    texts
        .iter()
        .map(|text| Source::parse(text).unwrap())
        .collect()
}

/// The copy before a backup over `normalize`, and the daily copy it takes,
/// one taken the day before already there.
fn over(normalize: Arc<dyn NormalizeSources>) -> (CopyBeforeBackup, Arc<InMemoryDailyCopy>) {
    let copies = Arc::new(InMemoryDailyCopy::new(Arc::new(FakeClock::new(now()))));
    copies.taken_before("2026-11-29T09:00:00Z".parse().unwrap());
    let copy = CopyBeforeBackup {
        folder: DataFolder::new(PathBuf::from(DATA), None),
        copies: copies.clone(),
        sources: normalize,
    };
    (copy, copies)
}

#[tokio::test]
async fn a_backup_of_a_folder_that_holds_the_data_folder_takes_a_copy() {
    let (copy, copies) = over(Arc::new(FakeSources));
    let warning = copy
        .before_backup(&sources(&["/Users/demo/Pictures", "/Users/demo"]))
        .await;
    assert_eq!(warning, None);
    assert_eq!(copies.taken(), vec![now()]);
}

#[tokio::test]
async fn a_backup_of_other_folders_takes_none() {
    let (copy, copies) = over(Arc::new(FakeSources));
    let warning = copy
        .before_backup(&sources(&["/Users/demo/Pictures", "/srv/music"]))
        .await;
    assert_eq!(warning, None);
    assert_eq!(copies.taken(), Vec::<Timestamp>::new());
}

/// Resolves `/home` to `/Users`, as a link would.
struct Linked;

#[async_trait]
impl NormalizeSources for Linked {
    async fn normalized(&self, sources: &[Source]) -> Result<Vec<Source>, SourcesError> {
        Ok(sources
            .iter()
            .map(|source| {
                let resolved = source.as_str().replacen("/home", "/Users", 1);
                Source::parse(&resolved).unwrap()
            })
            .collect())
    }
}

#[tokio::test]
async fn a_source_judged_as_the_backup_walks_it_takes_a_copy() {
    let (copy, copies) = over(Arc::new(Linked));
    assert_eq!(copy.before_backup(&sources(&["/home/demo"])).await, None);
    assert_eq!(copies.taken(), vec![now()]);
}

#[tokio::test]
async fn a_copy_that_fails_is_a_warning_and_leaves_the_last_one() {
    let full = "database or disk is full";
    let busy = "pool timed out while waiting for an open connection";
    for (error, detail) in [
        (
            DailyCopyError::Failed {
                detail: full.to_owned(),
            },
            full,
        ),
        (
            DailyCopyError::Unavailable {
                detail: busy.to_owned(),
            },
            busy,
        ),
    ] {
        let (copy, copies) = over(Arc::new(FakeSources));
        copies.fail(error);
        let warning = copy
            .before_backup(&sources(&["/Users/demo"]))
            .await
            .expect("a warning");
        assert_eq!(warning.kind.code(), "database-copy-not-taken", "{detail}");
        assert_eq!(warning.item, None);
        assert_eq!(warning.detail, detail);
        assert_eq!(copies.taken(), Vec::<Timestamp>::new());
    }
}

#[tokio::test]
async fn a_copy_in_place_whose_folder_wasn_t_synced_counts_as_taken() {
    let (copy, copies) = over(Arc::new(FakeSources));
    copies.fail(DailyCopyError::Unsynced {
        detail: "its folder couldn't be synced: Input/output error".to_owned(),
    });
    assert_eq!(copy.before_backup(&sources(&["/Users/demo"])).await, None);
    assert_eq!(copies.taken(), vec![now()]);
}
