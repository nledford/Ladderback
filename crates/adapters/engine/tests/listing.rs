//! A repository's listing through the real worker, when it is longer than
//! one message the worker protocol carries (technical design §4.1), and when
//! a snapshot holds more than a list shows of it.

mod support;

use app::ports::{EngineEvent, EngineResult, Job, SnapshotSummary};
use domain::repository_activity::LockCheck;
use rustic_core::StringList;
use rustic_core::jiff::{Timestamp, tz::TimeZone};
use rustic_core::repofile::SnapshotFile;
use support::*;

/// A snapshot made `age` seconds after the epoch, as an old backup would
/// have written it.
fn snapshot(age: i64, label: &str, tags: &[String], paths: &[String]) -> SnapshotFile {
    SnapshotFile {
        time: Timestamp::from_second(age).unwrap().to_zoned(TimeZone::UTC),
        hostname: "demo-host".to_owned(),
        label: label.to_owned(),
        tags: list(tags),
        paths: list(paths),
        ..SnapshotFile::default()
    }
}

/// rustic's list of texts: empty for none, since `""` parses as one empty
/// text.
fn list(texts: &[String]) -> StringList {
    if texts.is_empty() {
        StringList::default()
    } else {
        texts.join(",").parse().unwrap()
    }
}

async fn listed(location: &Location) -> Vec<SnapshotSummary> {
    let events = run_to_end(&engine(), Job::Ls(location.access(PASSWORD))).await;
    let EngineResult::Snapshots(listed) = succeeded(&events) else {
        panic!("not a snapshots result: {events:?}");
    };
    listed.clone()
}

#[tokio::test]
async fn a_listing_longer_than_one_message_is_listed_whole_and_newest_first() {
    let scratch = Scratch::new();
    let location = scratch.local();
    let repository = location.init();
    // 1,500 snapshots of a label that a listing cuts to 1 KiB: well over a
    // megabyte of listing, which no one message of the protocol holds.
    let snapshots: Vec<SnapshotFile> = (0..1_500)
        .map(|n| snapshot(1_000 + n, &format!("{n:04}{}", "x".repeat(2_048)), &[], &[]))
        .collect();
    repository.save_snapshots(snapshots).unwrap();
    let listed = listed(&location).await;
    assert_eq!(listed.len(), 1_500);
    let labels: Vec<&str> = listed
        .iter()
        .map(|s| s.label.get(..4).expect("a label of four digits first"))
        .collect();
    let newest_first: Vec<String> = (0..1_500).rev().map(|n| format!("{n:04}")).collect();
    assert_eq!(labels, newest_first);
}

#[tokio::test]
async fn a_snapshot_with_more_paths_than_a_listing_shows_says_so() {
    let scratch = Scratch::new();
    let location = scratch.local();
    let repository = location.init();
    let many: Vec<String> = (0..100).map(|n| format!("/data/p{n:03}")).collect();
    let few: Vec<String> = (0..3).map(|n| format!("/data/p{n:03}")).collect();
    repository
        .save_snapshots(vec![
            snapshot(2_000, "many", &[], &many),
            snapshot(1_000, "few", &[], &few),
        ])
        .unwrap();
    let listed = listed(&location).await;
    let [many_listed, few_listed] = listed.as_slice() else {
        panic!("two snapshots: {listed:?}");
    };
    assert_eq!(many_listed.label, "many");
    assert_eq!(many_listed.paths, many[..64]);
    assert!(many_listed.paths_truncated, "{many_listed:?}");
    assert!(!many_listed.tags_truncated);
    assert_eq!(few_listed.paths, few);
    assert!(!few_listed.paths_truncated, "{few_listed:?}");
}

#[tokio::test]
async fn a_snapshot_with_more_tags_than_a_listing_shows_says_so() {
    let scratch = Scratch::new();
    let location = scratch.local();
    let repository = location.init();
    let many: Vec<String> = (0..100).map(|n| format!("tag{n:03}")).collect();
    repository
        .save_snapshots(vec![snapshot(2_000, "many", &many, &[])])
        .unwrap();
    let listed = listed(&location).await;
    let [one] = listed.as_slice() else {
        panic!("one snapshot: {listed:?}");
    };
    assert_eq!(one.tags, many[..64]);
    assert!(one.tags_truncated, "{one:?}");
    assert!(!one.paths_truncated);
}

/// A listing looks at the repository's `locks/` before it reads the
/// snapshots (#2173), so a restic backup that saves its snapshot and drops
/// its lock in between is seen by one or the other, and a listing that
/// fails reading the snapshots still tells of the lock restic holds.
#[tokio::test]
async fn a_listing_that_fails_reading_the_snapshots_still_tells_of_a_lock_restic_holds() {
    let scratch = Scratch::new();
    let location = scratch.local();
    location.init();
    let repo = scratch.repo_dir();
    write_file(repo.join("locks").join("5f".repeat(32)), b"");
    write_file(
        repo.join("snapshots").join("ab".repeat(32)),
        b"not a snapshot",
    );
    let events = run_to_end(&engine(), Job::Ls(location.access(PASSWORD))).await;
    assert!(
        matches!(events.last(), Some(EngineEvent::Failed(_))),
        "the listing fails: {events:?}"
    );
    assert!(
        events
            .iter()
            .any(|event| matches!(event, EngineEvent::Locks(LockCheck::Fresh))),
        "{events:?}"
    );
}

/// A listing of a repository on OpenDAL looks at restic's locks through
/// OpenDAL (#2397): a lock restic refreshed lately is fresh at both looks,
/// so the prune is refused, and one it last refreshed over 30 minutes ago
/// is stale, so it isn't.
#[tokio::test]
async fn a_listing_of_a_repository_on_opendal_tells_of_the_locks_restic_holds() {
    let scratch = Scratch::new();
    let location = scratch.opendal_fs();
    off_runtime(|| location.init());
    let lock = scratch.repo_dir().join("locks").join("5f".repeat(32));
    write_file(&lock, b"");
    let events = run_to_end(&engine(), Job::Ls(location.access(PASSWORD))).await;
    assert!(
        matches!(events.last(), Some(EngineEvent::Succeeded(_))),
        "the listing ends: {events:?}"
    );
    assert_eq!(looks(&events), [LockCheck::Fresh, LockCheck::Fresh]);

    let stale = std::time::SystemTime::now() - std::time::Duration::from_secs(31 * 60);
    std::fs::File::options()
        .write(true)
        .open(&lock)
        .unwrap()
        .set_modified(stale)
        .unwrap();
    let events = run_to_end(&engine(), Job::Ls(location.access(PASSWORD))).await;
    assert_eq!(looks(&events), [LockCheck::Absent, LockCheck::Absent]);
}

/// What each look at restic's locks in `events` showed, in order.
fn looks(events: &[EngineEvent]) -> Vec<LockCheck> {
    events
        .iter()
        .filter_map(|event| match event {
            EngineEvent::Locks(locks) => Some(*locks),
            _ => None,
        })
        .collect()
}

/// A listing looks at the repository's `locks/` again once it has read
/// the snapshots (#2173), so a restic backup that takes its lock during the
/// read, and has saved no snapshot yet, is still seen. A read that fails
/// sends only the look before it.
#[tokio::test]
async fn a_listing_looks_at_restics_locks_again_once_it_has_read_the_snapshots() {
    let scratch = Scratch::new();
    let location = scratch.local();
    location.init();
    let repo = scratch.repo_dir();
    write_file(repo.join("locks").join("5f".repeat(32)), b"");
    let events = run_to_end(&engine(), Job::Ls(location.access(PASSWORD))).await;
    assert!(
        matches!(events.last(), Some(EngineEvent::Succeeded(_))),
        "the listing ends: {events:?}"
    );
    assert_eq!(looks(&events), [LockCheck::Fresh, LockCheck::Fresh]);

    write_file(
        repo.join("snapshots").join("ab".repeat(32)),
        b"not a snapshot",
    );
    let events = run_to_end(&engine(), Job::Ls(location.access(PASSWORD))).await;
    assert!(
        matches!(events.last(), Some(EngineEvent::Failed(_))),
        "the listing fails: {events:?}"
    );
    assert_eq!(looks(&events), [LockCheck::Fresh]);
}
