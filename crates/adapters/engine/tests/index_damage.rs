//! A check tells data no index file lists from data a prune marked that a
//! later prune brings back, against rustic itself (#2165; §16, decision 220).
//! rustic reports both as missing from the index, in the same words; the
//! worker scans the index files to tell them apart, and counts each piece
//! of data once. A backup that reads unchanged files again because the
//! index lost their data says so too (#2227). The repositories are made by
//! the worker and `rustic_core` in scratch folders.

mod support;

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use app::ports::{CheckSummary, EngineEvent, EngineResult, IndexFindings};
use domain::SignedDuration;
use domain::execution::{Warning, WarningKind};
use domain::planning::DataRead;
use rustic_core::repofile::IndexFile;
use support::*;

const HOUR: SignedDuration = SignedDuration::from_hours(1);

/// The names of the index files under `root`.
fn index_files(root: &Path) -> BTreeSet<String> {
    fs::read_dir(root.join("index"))
        .unwrap()
        .map(|file| file.unwrap().file_name().to_string_lossy().into_owned())
        .collect()
}

async fn back_up(location: &Location, scratch: &Scratch) {
    backed_up(
        &run_to_end(
            &engine(),
            backup_job(location, &scratch.source(), "daily", HOUR),
        )
        .await,
    );
}

/// The worker's check of `location`: its warnings, and its result.
async fn checked(location: &Location) -> (Vec<Warning>, CheckSummary) {
    let events = run_to_end(&engine(), check_job(location, DataRead::Structure)).await;
    let EngineResult::Check(summary) = succeeded(&events).clone() else {
        panic!("not a check result: {events:?}");
    };
    let warnings = events
        .into_iter()
        .filter_map(|event| match event {
            EngineEvent::Warning(warning) => Some(warning),
            _ => None,
        })
        .collect();
    (warnings, summary)
}

/// A repository whose newest snapshot uses a folder's tree and a file's data
/// that no index file lists: the first backup's index file is gone, and its
/// snapshot with it. The newest snapshot's own trees are listed, so the
/// walk reads its folder and finds both, then stops at the folder's tree.
async fn lost_a_tree_and_a_files_data(scratch: &Scratch, location: &Location) {
    location.init();
    write_file(
        scratch.source().join("x").join("a.bin"),
        &Rng(1).bytes(4096),
    );
    write_file(scratch.source().join("c.bin"), &Rng(2).bytes(4096));
    back_up(location, scratch).await;
    let first = index_files(&scratch.repo_dir());
    let oldest = location.snapshots();
    write_file(scratch.source().join("b.bin"), &Rng(3).bytes(4096));
    back_up(location, scratch).await;
    let ids: Vec<_> = oldest.iter().map(|snapshot| snapshot.id).collect();
    location.open().delete_snapshots(&ids).unwrap();
    for file in first {
        fs::remove_file(scratch.repo_dir().join("index").join(file)).unwrap();
    }
}

#[tokio::test]
async fn a_check_counts_a_tree_and_a_files_data_no_index_file_lists_once_each() {
    let scratch = Scratch::new();
    let location = scratch.local();
    lost_a_tree_and_a_files_data(&scratch, &location).await;

    let (warnings, summary) = checked(&location).await;

    assert_eq!(
        summary.index,
        IndexFindings {
            incomplete: 2,
            awaiting_recovery: 0,
            trees_walked: false,
        }
    );
    let first = warnings.first().unwrap();
    assert_eq!(
        first.kind,
        WarningKind::RepositoryIndexIncomplete,
        "{warnings:?}"
    );
    assert!(first.detail.starts_with("2: "), "{first:?}");
    assert!(
        !warnings
            .iter()
            .any(|warning| warning.kind == WarningKind::RepositoryDataAwaitingRecovery),
        "{warnings:?}"
    );
    // The error that stopped the walk is still said, in rustic's words.
    assert!(
        warnings
            .iter()
            .any(|warning| warning.kind == WarningKind::CheckError
                && warning.detail.starts_with("error checking trees")),
        "{warnings:?}"
    );
}

/// A backup whose parent snapshot uses a file's data that no index file
/// lists reads the file again, which rustic only logs, and ends with one
/// `parent-data-reread` warning counting it, sent before its result, so it
/// is never shown as healthy (invariant I11, decision 223). It runs on
/// rustic itself, so a rustic that rewords its line fails here. The parent
/// folder whose tree is gone too is read whole as new, and isn't counted.
#[tokio::test]
async fn a_backup_that_reads_a_file_again_for_data_no_index_lists_ends_with_one_counted_warning() {
    let scratch = Scratch::new();
    let location = scratch.local();
    lost_a_tree_and_a_files_data(&scratch, &location).await;

    let events = run_to_end(
        &engine(),
        backup_job(&location, &scratch.source(), "daily", HOUR),
    )
    .await;

    backed_up(&events);
    let warnings: Vec<_> = events
        .iter()
        .filter_map(|event| match event {
            EngineEvent::Warning(warning) => Some(warning.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(
        warnings,
        [Warning {
            kind: WarningKind::ParentDataReread,
            item: None,
            during: "backup".to_owned(),
            detail: "1".to_owned(),
        }]
    );
}

/// A snapshot whose root tree no index file lists stops rustic's walk
/// before it reads any tree: the check counts the root, by the short ID
/// rustic's words give, and says the walk didn't finish.
#[tokio::test]
async fn a_check_of_a_snapshot_whose_root_tree_no_index_lists_says_the_walk_stopped() {
    let scratch = Scratch::new();
    let location = scratch.local();
    location.init();
    write_file(scratch.source().join("a.bin"), &Rng(4).bytes(4096));
    back_up(&location, &scratch).await;
    for file in index_files(&scratch.repo_dir()) {
        fs::remove_file(scratch.repo_dir().join("index").join(file)).unwrap();
    }

    let (warnings, summary) = checked(&location).await;

    assert_eq!(
        summary.index,
        IndexFindings {
            incomplete: 1,
            awaiting_recovery: 0,
            trees_walked: false,
        }
    );
    assert_eq!(
        warnings.first().map(|warning| warning.kind),
        Some(WarningKind::RepositoryIndexIncomplete),
        "{warnings:?}"
    );
}

/// The I3 race: a backup that read the index before a prune marked its
/// packs, and saved its snapshot after. The newest snapshot is set aside
/// while the prune runs, so the packs only it uses are marked, then saved
/// again.
async fn saved_after_a_prune_marked_its_packs(scratch: &Scratch, location: &Location) {
    location.init();
    write_file(scratch.source().join("kept.bin"), &Rng(5).bytes(200_000));
    back_up(location, scratch).await;
    write_file(scratch.source().join("reused.bin"), &Rng(6).bytes(200_000));
    back_up(location, scratch).await;
    let snapshots = location.snapshots();
    let newest = snapshots.iter().max_by_key(|s| s.time.clone()).unwrap();
    location.open().delete_snapshots(&[newest.id]).unwrap();
    succeeded(&run_to_end(&engine(), prune_job(location)).await);
    location
        .open()
        .save_snapshots(vec![newest.clone()])
        .unwrap();
}

/// A backup that read the index before a prune marked a pack, and saved its
/// snapshot after, uses data only that marked pack holds. Nothing is lost:
/// the check counts it as waiting for a prune to bring it back, never as an
/// incomplete index.
#[tokio::test]
async fn data_a_snapshot_uses_that_a_prune_marked_waits_for_recovery_and_is_no_damage() {
    let scratch = Scratch::new();
    let location = scratch.local();
    saved_after_a_prune_marked_its_packs(&scratch, &location).await;

    let (warnings, summary) = checked(&location).await;

    assert_eq!(summary.index.incomplete, 0, "{warnings:?}");
    assert!(summary.index.awaiting_recovery >= 1, "{summary:?}");
    assert_eq!(
        warnings.first().map(|warning| warning.kind),
        Some(WarningKind::RepositoryDataAwaitingRecovery),
        "{warnings:?}"
    );
    assert!(
        !warnings
            .iter()
            .any(|warning| warning.kind == WarningKind::RepositoryIndexIncomplete),
        "{warnings:?}"
    );
}

/// The marked packs gone from storage hold nothing a prune can bring back:
/// the data only they hold is lost, an incomplete index, never awaiting
/// recovery (#2165, review Claude M1).
#[tokio::test]
async fn data_only_marked_packs_gone_from_storage_hold_is_an_incomplete_index() {
    let scratch = Scratch::new();
    let location = scratch.local();
    saved_after_a_prune_marked_its_packs(&scratch, &location).await;
    let mut marked = Vec::new();
    for file in location.open().stream_files::<IndexFile>().unwrap() {
        let file = file.unwrap().1;
        marked.extend(
            file.packs_to_delete
                .iter()
                .chain(&file.packs_to_recover)
                .map(|pack| pack.id.to_hex().to_string()),
        );
    }
    assert!(!marked.is_empty(), "the prune marked packs");
    for pack in &marked {
        fs::remove_file(
            scratch
                .repo_dir()
                .join("data")
                .join(pack.get(..2).unwrap())
                .join(pack),
        )
        .unwrap();
    }

    let (warnings, summary) = checked(&location).await;

    assert_eq!(summary.index.awaiting_recovery, 0, "{warnings:?}");
    assert!(summary.index.incomplete >= 1, "{summary:?}");
    assert_eq!(
        warnings.first().map(|warning| warning.kind),
        Some(WarningKind::RepositoryIndexIncomplete),
        "{warnings:?}"
    );
}

/// A check whose index file can't be decoded fails, as rustic's own check
/// fails reading it, before and after the scan was added: it reports no
/// findings to lose.
#[tokio::test]
async fn a_check_of_a_repository_whose_index_file_cant_be_read_fails() {
    let scratch = Scratch::new();
    let location = scratch.local();
    location.init();
    write_file(scratch.source().join("a.bin"), &Rng(8).bytes(4096));
    back_up(&location, &scratch).await;
    for file in index_files(&scratch.repo_dir()) {
        fs::write(
            scratch.repo_dir().join("index").join(file),
            b"not an index file",
        )
        .unwrap();
    }

    let events = run_to_end(&engine(), check_job(&location, DataRead::Structure)).await;

    assert!(
        matches!(events.last(), Some(EngineEvent::Failed(_))),
        "{events:?}"
    );
}

/// A whole repository's check finds nothing missing and walks every tree.
#[tokio::test]
async fn a_whole_repositorys_check_walks_every_tree_and_finds_nothing_missing() {
    let scratch = Scratch::new();
    let location = scratch.local();
    location.init();
    write_file(
        scratch.source().join("x").join("a.bin"),
        &Rng(7).bytes(4096),
    );
    back_up(&location, &scratch).await;

    let (_, summary) = checked(&location).await;

    assert_eq!(
        summary.index,
        IndexFindings {
            incomplete: 0,
            awaiting_recovery: 0,
            trees_walked: true,
        }
    );
}
