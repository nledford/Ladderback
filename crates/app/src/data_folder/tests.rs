use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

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

/// What the copy before a backup said for the daemon's log.
type Told = Arc<Mutex<Vec<DailyCopyError>>>;

fn told(said: &Told) -> Vec<DailyCopyError> {
    said.lock().unwrap_or_else(PoisonError::into_inner).clone()
}

/// The copy before a backup over `normalize`, the daily copy it takes, one
/// taken the day before already there, and what it said for the log.
fn over(normalize: Arc<dyn NormalizeSources>) -> (CopyBeforeBackup, Arc<InMemoryDailyCopy>, Told) {
    let copies = Arc::new(InMemoryDailyCopy::new(Arc::new(FakeClock::new(now()))));
    copies.taken_before("2026-11-29T09:00:00Z".parse().unwrap());
    let said: Told = Arc::default();
    let tells = Arc::clone(&said);
    let copy = CopyBeforeBackup {
        folder: DataFolder::new(PathBuf::from(DATA), None),
        copies: copies.clone(),
        sources: normalize,
        reports: Arc::new(move |error| {
            tells
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(error);
        }),
    };
    (copy, copies, said)
}

#[tokio::test]
async fn a_backup_of_a_folder_that_holds_the_data_folder_takes_a_copy() {
    let (copy, copies, _) = over(Arc::new(FakeSources));
    let warning = copy
        .before_backup(&sources(&["/Users/demo/Pictures", "/Users/demo"]))
        .await;
    assert_eq!(warning, None);
    assert_eq!(copies.taken(), vec![now()]);
}

#[tokio::test]
async fn a_backup_of_other_folders_takes_none() {
    let (copy, copies, _) = over(Arc::new(FakeSources));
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
    let (copy, copies, _) = over(Arc::new(Linked));
    assert_eq!(copy.before_backup(&sources(&["/home/demo"])).await, None);
    assert_eq!(copies.taken(), vec![now()]);
}

/// A copy that fails is the backup's warning, during the copy, and only
/// that: the daemon's log isn't told it too.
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
        let (copy, copies, said) = over(Arc::new(FakeSources));
        copies.fail(error);
        let warning = copy
            .before_backup(&sources(&["/Users/demo"]))
            .await
            .expect("a warning");
        assert_eq!(warning.kind.code(), "database-copy-not-taken", "{detail}");
        assert_eq!(warning.item, None);
        assert_eq!(warning.during, "copy");
        assert_eq!(warning.detail, detail);
        assert_eq!(copies.taken(), Vec::<Timestamp>::new());
        assert_eq!(told(&said), vec![], "{detail}");
    }
}

/// A copy in place whose folder couldn't be synced counts as taken, and the
/// daemon's log says it may not survive a power loss, as for the daily copy
/// (§16, decision 174, point 6).
#[tokio::test]
async fn a_copy_in_place_whose_folder_wasn_t_synced_counts_as_taken_and_is_logged() {
    let (copy, copies, said) = over(Arc::new(FakeSources));
    let unsynced = DailyCopyError::Unsynced {
        detail: "its folder couldn't be synced: Input/output error".to_owned(),
    };
    copies.fail(unsynced.clone());
    assert_eq!(copy.before_backup(&sources(&["/Users/demo"])).await, None);
    assert_eq!(copies.taken(), vec![now()]);
    assert_eq!(told(&said), vec![unsynced]);
}
