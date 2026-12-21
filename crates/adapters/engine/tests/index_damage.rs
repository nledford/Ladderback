//! A check tells data no index file lists from data a prune marked that a
//! later prune brings back, against rustic itself (#2165; §16, decision 220).
//! rustic reports both as missing from the index, in the same words; the
//! worker scans the index files to tell them apart, and counts each piece
//! of data once. A backup that reads unchanged files again because the
//! index lost their data says so too (#2227), and a restore or download
//! that meets data no index file lists fails with its own code, apart from
//! one that meets data a marked pack holds (#2229). The repositories are
//! made by the worker and `rustic_core` in scratch folders.

mod support;

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;
use std::sync::{Mutex, PoisonError};

use app::ports::{
    BrowseJob, CheckSummary, DumpJob, EngineEvent, EngineResult, IndexFindings, Job, RestoreJob,
    RestoreTarget,
};
use domain::browse::FolderPath;
use domain::execution::{FailureReason, PackFault, Warning, WarningKind};
use domain::planning::DataRead;
use domain::restore::download::ArchiveFormat;
use domain::{SignedDuration, SnapshotId};
use rustic_core::repofile::{BlobType, IndexFile};
use rustic_core::{ConfigOptions, RepairIndexOptions};
use support::*;

const HOUR: SignedDuration = SignedDuration::from_hours(1);

/// Everything the daemon logged for `ladderback::worker`, rustic's records
/// that the worker forwards among them.
static WORKER_LOG: Mutex<Vec<String>> = Mutex::new(Vec::new());

struct CapturingLogger;

impl log::Log for CapturingLogger {
    fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
        metadata.target() == "ladderback::worker"
    }

    fn log(&self, record: &log::Record<'_>) {
        if self.enabled(record.metadata()) {
            WORKER_LOG
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(record.args().to_string());
        }
    }

    fn flush(&self) {}
}

fn capture_the_worker_log() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        log::set_logger(&CapturingLogger)
            .expect("another logger was installed first, so the worker's log can't be captured");
        log::set_max_level(log::LevelFilter::Debug);
    });
}

/// Whether rustic logged that it couldn't load the parent tree `tree`, a
/// snapshot's root, which it names by its whole ID.
fn rustic_skipped_parent_tree(tree: rustic_core::TreeId) -> bool {
    let line = format!(
        "rustic_core::archiver::parent: ignoring error when loading parent tree {tree:?}: "
    );
    WORKER_LOG
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .iter()
        .any(|logged| logged.starts_with(&line))
}

/// The root tree of `location`'s newest snapshot.
fn newest_root(location: &Location) -> rustic_core::TreeId {
    location
        .snapshots()
        .into_iter()
        .max_by_key(|snapshot| snapshot.time.clone())
        .unwrap()
        .tree
}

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
            packs_missing: Some(0),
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
    let (reread, tree) = (warnings.first().unwrap(), warnings.get(1).unwrap());
    assert_eq!(warnings.len(), 2, "{warnings:?}");
    assert_eq!(
        reread,
        &Warning {
            kind: WarningKind::ParentDataReread,
            item: None,
            during: "backup".to_owned(),
            detail: "1".to_owned(),
        }
    );
    // The parent folder whose tree no index file lists: rustic's line for
    // it, word for word, makes the backup warn the index is incomplete.
    assert_eq!(
        tree.kind,
        WarningKind::RepositoryIndexIncomplete,
        "{tree:?}"
    );
    assert!(
        tree.detail.starts_with("1: Tree ID `") && tree.detail.ends_with("` not found in index"),
        "{tree:?}"
    );
}

/// The warnings of a backup of `location`, which succeeds.
async fn backup_warnings(scratch: &Scratch, location: &Location) -> Vec<Warning> {
    let events = run_to_end(
        &engine(),
        backup_job(location, &scratch.source(), "daily", HOUR),
    )
    .await;
    backed_up(&events);
    events
        .into_iter()
        .filter_map(|event| match event {
            EngineEvent::Warning(warning) => Some(warning),
            _ => None,
        })
        .collect()
}

/// A backup whose parent's root tree no index file lists warns the index is
/// incomplete, by rustic's line that gives the tree's whole ID (I11).
#[tokio::test]
async fn a_backup_whose_parent_root_tree_no_index_lists_warns_the_index_is_incomplete() {
    let scratch = Scratch::new();
    let location = scratch.local();
    location.init();
    write_file(scratch.source().join("a.bin"), &Rng(4).bytes(4096));
    back_up(&location, &scratch).await;
    for file in index_files(&scratch.repo_dir()) {
        fs::remove_file(scratch.repo_dir().join("index").join(file)).unwrap();
    }
    let parent = newest_root(&location);

    let warnings = backup_warnings(&scratch, &location).await;

    assert_eq!(
        warnings.iter().map(|w| w.kind).collect::<Vec<_>>(),
        [WarningKind::RepositoryIndexIncomplete],
        "{warnings:?}"
    );
    // The backup saved the same tree again, in an index file of its own:
    // the trees are judged against the index files there were before
    // rustic read the index, so that copy doesn't hide the loss.
    assert_eq!(newest_root(&location), parent);
}

/// A parent tree only marked packs list, which the storage no longer holds,
/// has no copy anywhere: the backup warns the index is incomplete, as a
/// check does (review M1).
#[tokio::test]
async fn a_backup_whose_parent_tree_only_marked_packs_gone_from_storage_list_warns() {
    let scratch = Scratch::new();
    let location = scratch.local();
    saved_after_a_prune_marked_its_packs(&scratch, &location).await;
    for pack in marked_packs(&location) {
        fs::remove_file(
            scratch
                .repo_dir()
                .join("data")
                .join(pack.get(..2).unwrap())
                .join(&pack),
        )
        .unwrap();
    }

    let warnings = backup_warnings(&scratch, &location).await;

    assert!(
        warnings
            .iter()
            .any(|warning| warning.kind == WarningKind::RepositoryIndexIncomplete),
        "{warnings:?}"
    );
}

/// A parent tree only a pack a prune marked holds waits for the next prune
/// to bring it back: a backup over it warns of no incomplete index.
#[tokio::test]
async fn a_backup_whose_parent_tree_a_prune_marked_warns_of_no_incomplete_index() {
    let scratch = Scratch::new();
    let location = scratch.local();
    saved_after_a_prune_marked_its_packs(&scratch, &location).await;
    capture_the_worker_log();
    let parent = newest_root(&location);

    let warnings = backup_warnings(&scratch, &location).await;

    assert!(
        rustic_skipped_parent_tree(parent),
        "rustic loaded the parent tree"
    );
    assert!(
        !warnings
            .iter()
            .any(|warning| warning.kind == WarningKind::RepositoryIndexIncomplete),
        "{warnings:?}"
    );
}

/// A parent tree the index lists but whose pack the storage lost fails to
/// load for the backend, not the index: no index finding (review H1).
#[tokio::test]
async fn a_backup_whose_parent_tree_the_storage_lost_warns_of_no_incomplete_index() {
    let scratch = Scratch::new();
    let location = scratch.local();
    location.init();
    write_file(scratch.source().join("a.bin"), &Rng(9).bytes(4096));
    back_up(&location, &scratch).await;
    for folder in fs::read_dir(scratch.repo_dir().join("data")).unwrap() {
        for pack in fs::read_dir(folder.unwrap().path()).unwrap() {
            fs::remove_file(pack.unwrap().path()).unwrap();
        }
    }
    capture_the_worker_log();
    let parent = newest_root(&location);

    let warnings = backup_warnings(&scratch, &location).await;

    assert!(
        rustic_skipped_parent_tree(parent),
        "rustic loaded the parent tree"
    );
    assert!(
        !warnings
            .iter()
            .any(|warning| warning.kind == WarningKind::RepositoryIndexIncomplete),
        "{warnings:?}"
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
            packs_missing: Some(0),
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
    marked_by_an_earlier_prune(location);
    location
        .open()
        .save_snapshots(vec![newest.clone()])
        .unwrap();
}

/// The packs the index files mark, by their full IDs; at least one.
fn marked_packs(location: &Location) -> Vec<String> {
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
    marked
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
    for pack in &marked_packs(&location) {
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
            packs_missing: Some(0),
        }
    );
}

/// The newest snapshot of `location`, by Ladderback's ID.
fn newest(location: &Location) -> SnapshotId {
    let snapshot = location
        .snapshots()
        .into_iter()
        .max_by_key(|snapshot| snapshot.time.clone())
        .unwrap();
    SnapshotId::parse(&snapshot.id.to_hex()).unwrap()
}

/// The snapshot's path of `relative`, a path in the scratch source, which
/// rustic records by its real path.
fn entry(scratch: &Scratch, relative: &str) -> FolderPath {
    let path = fs::canonicalize(scratch.source()).unwrap().join(relative);
    FolderPath::parse(path.strip_prefix("/").unwrap().to_str().unwrap()).unwrap()
}

/// How the worker's job of `job` ended: the failure it reported.
async fn failure(job: Job) -> FailureReason {
    let events = run_to_end(&engine(), job).await;
    match events.last() {
        Some(EngineEvent::Failed(reason)) => reason.clone(),
        other => panic!("the job did not fail: {other:?}\nall events: {events:?}"),
    }
}

/// A restore of `relative` of the newest snapshot into a new folder.
fn restore_job(scratch: &Scratch, location: &Location, relative: &str) -> Job {
    Job::Restore(RestoreJob {
        repository: location.access(PASSWORD),
        snapshot: newest(location),
        entry: entry(scratch, relative),
        target: RestoreTarget::NewFolder(
            scratch
                .dir
                .path()
                .join("restored")
                .to_string_lossy()
                .into_owned(),
        ),
        deadline_budget: HOUR,
    })
}

/// A download of `relative` of the newest snapshot.
fn dump_job(scratch: &Scratch, location: &Location, relative: &str) -> Job {
    Job::Dump(DumpJob {
        repository: location.access(PASSWORD),
        snapshot: newest(location),
        entry: entry(scratch, relative),
        format: ArchiveFormat::Tar,
        deadline_budget: HOUR,
    })
}

/// A restore of a file whose data no index file lists fails
/// `repository-index-incomplete`, through rustic's error for a restored
/// file's data (I11).
#[tokio::test]
async fn a_restore_of_a_file_whose_data_no_index_file_lists_fails_index_incomplete() {
    let scratch = Scratch::new();
    let location = scratch.local();
    lost_a_tree_and_a_files_data(&scratch, &location).await;

    let reason = failure(restore_job(&scratch, &location, "c.bin")).await;

    assert_eq!(reason.code(), "repository-index-incomplete", "{reason:?}");
}

/// A dry run of that restore fails the same: it meets the data while
/// working out what it would write.
#[tokio::test]
async fn a_restore_preview_of_a_file_whose_data_no_index_file_lists_fails_index_incomplete() {
    let scratch = Scratch::new();
    let location = scratch.local();
    lost_a_tree_and_a_files_data(&scratch, &location).await;
    let Job::Restore(job) = restore_job(&scratch, &location, "c.bin") else {
        unreachable!()
    };

    let reason = failure(Job::RestorePlan(job)).await;

    assert_eq!(reason.code(), "repository-index-incomplete", "{reason:?}");
}

/// A restore of a folder whose tree no index file lists fails the same,
/// through rustic's error for a tree.
#[tokio::test]
async fn a_restore_of_a_folder_whose_tree_no_index_file_lists_fails_index_incomplete() {
    let scratch = Scratch::new();
    let location = scratch.local();
    lost_a_tree_and_a_files_data(&scratch, &location).await;

    let reason = failure(restore_job(&scratch, &location, "x")).await;

    assert_eq!(reason.code(), "repository-index-incomplete", "{reason:?}");
}

/// A download of a file whose data no index file lists fails the same,
/// through rustic's error for a downloaded file's data.
#[tokio::test]
async fn a_download_of_a_file_whose_data_no_index_file_lists_fails_index_incomplete() {
    let scratch = Scratch::new();
    let location = scratch.local();
    lost_a_tree_and_a_files_data(&scratch, &location).await;

    let reason = failure(dump_job(&scratch, &location, "c.bin")).await;

    assert_eq!(reason.code(), "repository-index-incomplete", "{reason:?}");
}

/// A download of a folder whose tree no index file lists fails the same.
#[tokio::test]
async fn a_download_of_a_folder_whose_tree_no_index_file_lists_fails_index_incomplete() {
    let scratch = Scratch::new();
    let location = scratch.local();
    lost_a_tree_and_a_files_data(&scratch, &location).await;

    let reason = failure(dump_job(&scratch, &location, "x")).await;

    assert_eq!(reason.code(), "repository-index-incomplete", "{reason:?}");
}

/// A restore of a snapshot whose data a prune marked, after a backup
/// overlapped it (I3), fails `repository-data-awaiting-recovery`: nothing
/// is lost, and a later prune brings it back. It is never called damage.
#[tokio::test]
async fn a_restore_of_data_a_prune_marked_fails_awaiting_recovery() {
    let scratch = Scratch::new();
    let location = scratch.local();
    saved_after_a_prune_marked_its_packs(&scratch, &location).await;

    let reason = failure(restore_job(&scratch, &location, "reused.bin")).await;

    assert_eq!(
        reason.code(),
        "repository-data-awaiting-recovery",
        "{reason:?}"
    );
}

/// A download of that snapshot's data fails the same.
#[tokio::test]
async fn a_download_of_data_a_prune_marked_fails_awaiting_recovery() {
    let scratch = Scratch::new();
    let location = scratch.local();
    saved_after_a_prune_marked_its_packs(&scratch, &location).await;

    let reason = failure(dump_job(&scratch, &location, "reused.bin")).await;

    assert_eq!(
        reason.code(),
        "repository-data-awaiting-recovery",
        "{reason:?}"
    );
}

/// The marked packs gone from storage bring nothing back: a restore of the
/// data only they held fails `repository-index-incomplete`.
#[tokio::test]
async fn a_restore_of_data_only_marked_packs_gone_from_storage_held_fails_index_incomplete() {
    let scratch = Scratch::new();
    let location = scratch.local();
    saved_after_a_prune_marked_its_packs(&scratch, &location).await;
    for pack in &marked_packs(&location) {
        fs::remove_file(
            scratch
                .repo_dir()
                .join("data")
                .join(pack.get(..2).unwrap())
                .join(pack),
        )
        .unwrap();
    }

    let reason = failure(restore_job(&scratch, &location, "reused.bin")).await;

    assert_eq!(reason.code(), "repository-index-incomplete", "{reason:?}");
}

/// Removes the pack `pack`, by its full ID, from `scratch`'s storage.
fn remove_pack(scratch: &Scratch, pack: &str) {
    fs::remove_file(
        scratch
            .repo_dir()
            .join("data")
            .join(pack.get(..2).unwrap())
            .join(pack),
    )
    .unwrap();
}

/// The packs of file data the index files list unmarked, by their full IDs.
fn live_data_packs(location: &Location) -> Vec<String> {
    let mut live = Vec::new();
    for file in location.open().stream_files::<IndexFile>().unwrap() {
        live.extend(
            file.unwrap()
                .1
                .packs
                .iter()
                .filter(|pack| pack.blobs.iter().any(|blob| blob.tpe == BlobType::Data))
                .map(|pack| pack.id.to_hex().to_string()),
        );
    }
    assert!(!live.is_empty(), "the index lists packs of file data");
    live
}

/// Whether any index file marks a pack.
fn any_marked(location: &Location) -> bool {
    location
        .open()
        .stream_files::<IndexFile>()
        .unwrap()
        .any(|file| {
            let file = file.unwrap().1;
            !file.packs_to_delete.is_empty() || !file.packs_to_recover.is_empty()
        })
}

/// A read stops at the first data the index doesn't list, so a verdict of
/// awaiting recovery speaks only of the data it met: a snapshot that also
/// uses data no index file lists fails again, `repository-index-incomplete`,
/// once the marked packs are back (review M1). rustic's repair of the index,
/// reading every pack again, stands in for the prune that brings them back,
/// which would refuse over the lost data (#2167): it lists every pack the
/// storage holds, unmarked.
#[tokio::test]
async fn a_restore_that_met_data_awaiting_recovery_fails_as_incomplete_once_it_is_back() {
    let scratch = Scratch::new();
    let location = scratch.local();
    saved_after_a_prune_marked_its_packs(&scratch, &location).await;
    // The first backup's file data, `kept.bin`'s, is lost: gone from the
    // storage, and from the index once the index is repaired.
    for pack in live_data_packs(&location) {
        remove_pack(&scratch, &pack);
    }
    location
        .open()
        .repair_index(&RepairIndexOptions::default(), false)
        .unwrap();
    assert!(any_marked(&location), "the repair kept the marks");

    let first = failure(restore_job(&scratch, &location, "kept.bin")).await;

    assert_eq!(
        first.code(),
        "repository-data-awaiting-recovery",
        "{first:?}"
    );
    location
        .open()
        .repair_index(&RepairIndexOptions::default().read_all(true), false)
        .unwrap();
    assert!(!any_marked(&location), "the marked packs are back");

    let second = failure(restore_job(&scratch, &location, "kept.bin")).await;

    assert_eq!(second.code(), "repository-index-incomplete", "{second:?}");
}

/// A repository that cuts every file into chunks of 1 MiB. rustic's own
/// chunker cuts where the repository's random polynomial finds a cut point,
/// so a file of a few MiB is now and then a single chunk, which a download
/// reads by the path of a small file's, in other words (#2409).
fn chunks_of_one_mib() -> ConfigOptions {
    serde_json::from_value(serde_json::json!({
        "set-chunker": "fixed_size",
        "set-chunk-size": "1 MiB",
    }))
    .unwrap()
}

/// A download of a file of several chunks looks each chunk up first, and
/// rustic names the first one the index doesn't list in words of their own
/// (`Data Blob …  not found in index`): it fails
/// `repository-index-incomplete` too (review L3).
#[tokio::test]
async fn a_download_of_a_file_of_several_chunks_no_index_file_lists_fails_index_incomplete() {
    let scratch = Scratch::new();
    let location = scratch.local();
    location.init_with(&chunks_of_one_mib());
    write_file(scratch.source().join("big.bin"), &Rng(10).bytes(3 << 20));
    back_up(&location, &scratch).await;
    let first = index_files(&scratch.repo_dir());
    write_file(scratch.source().join("b.bin"), &Rng(11).bytes(4096));
    back_up(&location, &scratch).await;
    for file in first {
        fs::remove_file(scratch.repo_dir().join("index").join(file)).unwrap();
    }

    let reason = failure(dump_job(&scratch, &location, "big.bin")).await;

    assert_eq!(reason.code(), "repository-index-incomplete", "{reason:?}");
    assert!(format!("{reason:?}").contains("Data Blob"), "{reason:?}");
}

/// A restore of data the index lists, whose pack the storage lost, fails
/// for the backend, in rustic's words: no index finding.
#[tokio::test]
async fn a_restore_of_data_whose_pack_the_storage_lost_is_no_index_finding() {
    let scratch = Scratch::new();
    let location = scratch.local();
    location.init();
    write_file(scratch.source().join("a.bin"), &Rng(9).bytes(4096));
    back_up(&location, &scratch).await;
    for folder in fs::read_dir(scratch.repo_dir().join("data")).unwrap() {
        for pack in fs::read_dir(folder.unwrap().path()).unwrap() {
            fs::remove_file(pack.unwrap().path()).unwrap();
        }
    }

    let reason = failure(restore_job(&scratch, &location, "a.bin")).await;

    assert_eq!(reason.code(), "operation-failed", "{reason:?}");
}

/// A browse judges nothing: one that meets a tree no index file lists
/// fails in rustic's words, as before (#2229 covers restores and
/// downloads).
#[tokio::test]
async fn a_browse_that_meets_a_tree_no_index_file_lists_fails_in_rustics_words() {
    let scratch = Scratch::new();
    let location = scratch.local();
    lost_a_tree_and_a_files_data(&scratch, &location).await;

    let reason = failure(Job::Browse(BrowseJob {
        repository: location.access(PASSWORD),
        snapshot: newest(&location),
        folder: entry(&scratch, "x"),
        from: 0,
        most: 10,
    }))
    .await;

    let FailureReason::EngineFailed { detail } = &reason else {
        panic!("{reason:?}");
    };
    assert!(detail.contains("not found in index"), "{detail}");
}

/// Every file under `root`, by its path, with its bytes: a prune that wrote
/// nothing leaves this as it was (I2).
fn every_file(root: &Path) -> Vec<(std::path::PathBuf, Vec<u8>)> {
    fn walk(dir: &Path, files: &mut Vec<(std::path::PathBuf, Vec<u8>)>) {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(&path, files);
            } else {
                files.push((path.clone(), fs::read(&path).unwrap()));
            }
        }
    }
    let mut files = Vec::new();
    walk(root, &mut files);
    files.sort();
    files
}

/// A repository whose newest snapshot's trees are all listed but a file's
/// data isn't: the first backup's index file is gone, and its snapshot.
async fn lost_only_a_files_data(scratch: &Scratch, location: &Location) {
    location.init();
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

/// A prune and its preview over a lost tree, and over a file's lost data,
/// each fail `prune-refused-repository-damaged` through rustic's own error
/// for it, and leave every file of the repository as it was (I11 clause
/// "a prune over it refuses", I2); data only a marked pack lists is not.
#[tokio::test]
async fn a_prune_and_its_preview_over_data_no_index_lists_are_refused_and_write_nothing() {
    for (lost, said) in [(true, "Tree ID"), (false, "is missing in index files")] {
        for job in [prune_job, prune_plan_job] {
            let scratch = Scratch::new();
            let location = scratch.local();
            if lost {
                lost_a_tree_and_a_files_data(&scratch, &location).await;
            } else {
                lost_only_a_files_data(&scratch, &location).await;
            }
            let before = every_file(&scratch.repo_dir());

            let reason = failure(job(&location)).await;

            let FailureReason::PruneRefusedDamaged { detail } = &reason else {
                panic!("not refused as damaged: {reason:?}");
            };
            assert!(detail.contains(said), "{detail}");
            assert_eq!(reason.code(), "prune-refused-repository-damaged");
            assert!(
                every_file(&scratch.repo_dir()) == before,
                "the refused prune changed the repository"
            );
        }
    }
    // Data only a marked pack lists is no damage: a prune over it is not
    // refused, as a healthy repository's never is (decision 223).
    let scratch = Scratch::new();
    let location = scratch.local();
    saved_after_a_prune_marked_its_packs(&scratch, &location).await;

    succeeded(&run_to_end(&engine(), prune_plan_job(&location)).await);
    succeeded(&run_to_end(&engine(), prune_job(&location)).await);
}

/// A prune and its preview that need a pack the storage lost, or holds at
/// another size, fail `prune-refused-pack-missing` through rustic's own
/// error for it, and leave every file of the repository as it was (I11,
/// I2; #2231).
#[tokio::test]
async fn a_prune_and_its_preview_needing_a_pack_gone_or_resized_are_refused_and_write_nothing() {
    for gone in [true, false] {
        for job in [prune_job, prune_plan_job] {
            let scratch = Scratch::new();
            let location = scratch.local();
            location.init();
            write_file(scratch.source().join("a.bin"), &Rng(11).bytes(4096));
            back_up(&location, &scratch).await;
            let pack = live_data_packs(&location).remove(0);
            if gone {
                remove_pack(&scratch, &pack);
            } else {
                let path = scratch
                    .repo_dir()
                    .join("data")
                    .join(pack.get(..2).unwrap())
                    .join(&pack);
                let mut bytes = fs::read(&path).unwrap();
                bytes.push(0);
                fs::write(&path, bytes).unwrap();
            }
            let before = every_file(&scratch.repo_dir());

            let reason = failure(job(&location)).await;

            let FailureReason::PruneRefusedPackMissing {
                what,
                pack: short,
                detail,
            } = &reason
            else {
                panic!("not refused for a missing pack: {reason:?}");
            };
            let expected = if gone {
                PackFault::Missing
            } else {
                PackFault::Size
            };
            assert_eq!(*what, expected);
            assert_eq!(short, pack.get(..8).unwrap());
            assert!(detail.contains(short.as_str()), "{detail}");
            assert_eq!(reason.code(), "prune-refused-pack-missing");
            assert!(
                every_file(&scratch.repo_dir()) == before,
                "the refused prune changed the repository"
            );
        }
    }
}

/// A repository whose snapshots use data no index lists and that also lost
/// a pack the prune keeps from storage refuses the prune and its preview as
/// damaged, not for the pack: rustic judges the snapshots' data against the
/// index before it looks for the packs, and a repaired index is what tells
/// which packs are really lost (decision 223, #2231).
#[tokio::test]
async fn data_no_index_lists_refuses_a_prune_before_a_pack_gone_from_storage() {
    for job in [prune_plan_job, prune_job] {
        let scratch = Scratch::new();
        let location = scratch.local();
        lost_only_a_files_data(&scratch, &location).await;
        remove_pack(&scratch, &live_data_packs(&location).remove(0));
        let before = every_file(&scratch.repo_dir());

        let reason = failure(job(&location)).await;

        assert_eq!(
            reason.code(),
            "prune-refused-repository-damaged",
            "{reason:?}"
        );
        assert!(
            every_file(&scratch.repo_dir()) == before,
            "the refused prune changed the repository"
        );
    }
}

/// A pack the index only marks for deletion that the storage lost refuses
/// nothing: no snapshot needs it, and the prune that deletes it has
/// nothing left to lose (I11, I2; #2231).
#[tokio::test]
async fn a_missing_pack_only_marked_for_deletion_refuses_no_prune() {
    let scratch = Scratch::new();
    let location = scratch.local();
    location.init();
    write_file(scratch.source().join("a.bin"), &Rng(12).bytes(4096));
    back_up(&location, &scratch).await;
    let oldest: Vec<_> = location.snapshots().iter().map(|s| s.id).collect();
    fs::remove_file(scratch.source().join("a.bin")).unwrap();
    write_file(scratch.source().join("b.bin"), &Rng(13).bytes(4096));
    back_up(&location, &scratch).await;
    location.open().delete_snapshots(&oldest).unwrap();
    marked_by_an_earlier_prune(&location);
    for pack in marked_packs(&location) {
        remove_pack(&scratch, &pack);
    }

    succeeded(&run_to_end(&engine(), prune_plan_job(&location)).await);
    succeeded(&run_to_end(&engine(), prune_job(&location)).await);
}

/// A pack marked for deletion that a snapshot uses again, lost from
/// storage, refuses only once a prune brings it back into the index: the
/// first prune marks it for recovery without looking for it and succeeds,
/// and the next one past keep-delete recovers it, so needs it, and is
/// refused (I11, I2; #2231). rustic's own plan, with no keep-delete, stands
/// in for that later prune, since the worker's is never under 23 h.
#[tokio::test]
async fn a_lost_marked_pack_a_snapshot_uses_again_refuses_only_the_prune_after_it_comes_back() {
    let scratch = Scratch::new();
    let location = scratch.local();
    saved_after_a_prune_marked_its_packs(&scratch, &location).await;
    let mut lost = Vec::new();
    for file in location.open().stream_files::<IndexFile>().unwrap() {
        lost.extend(
            file.unwrap()
                .1
                .packs_to_delete
                .iter()
                .filter(|pack| pack.blob_type() == BlobType::Data)
                .map(|pack| pack.id.to_hex().to_string()),
        );
    }
    assert!(!lost.is_empty(), "the prune marked a data pack");
    for pack in &lost {
        remove_pack(&scratch, pack);
    }

    succeeded(&run_to_end(&engine(), prune_job(&location)).await);

    let options = rustic_core::PruneOptions::default()
        .instant_delete(false)
        .early_delete_index(false)
        .keep_marked(rustic_core::jiff::Span::new());
    let repository = location.open();
    let Err(refused) = off_runtime(|| repository.prune_plan(&options)) else {
        panic!("the prune after the recovery mark is not refused");
    };
    let said = format!("{refused:?}");
    assert!(said.contains("does not exist"), "{said}");
    assert!(
        lost.iter()
            .any(|pack| said.contains(pack.get(..8).unwrap())),
        "{said}"
    );
}

/// A pack the index lists that no snapshot uses, younger than `keep-pack`,
/// is one a prune keeps, so one the storage lost refuses the prune and its
/// preview the same way, and they write nothing (I11, I2; #2186, #2231).
#[tokio::test]
async fn a_young_unused_pack_gone_from_storage_refuses_the_prune_and_its_preview() {
    let scratch = Scratch::new();
    let location = scratch.local();
    location.init();
    write_file(scratch.source().join("a.bin"), &Rng(14).bytes(4096));
    back_up(&location, &scratch).await;
    let oldest: Vec<_> = location.snapshots().iter().map(|s| s.id).collect();
    let unused = live_data_packs(&location);
    fs::remove_file(scratch.source().join("a.bin")).unwrap();
    write_file(scratch.source().join("b.bin"), &Rng(15).bytes(4096));
    back_up(&location, &scratch).await;
    location.open().delete_snapshots(&oldest).unwrap();
    for pack in &unused {
        remove_pack(&scratch, pack);
    }
    let before = every_file(&scratch.repo_dir());

    for job in [prune_plan_job, prune_job] {
        let reason = failure(job(&location)).await;

        let FailureReason::PruneRefusedPackMissing { what, pack, .. } = &reason else {
            panic!("not refused for a missing pack: {reason:?}");
        };
        assert_eq!(*what, PackFault::Missing);
        assert!(
            unused
                .iter()
                .any(|unused| unused.starts_with(pack.as_str())),
            "{pack} is not one of the unused packs {unused:?}"
        );
        assert!(
            every_file(&scratch.repo_dir()) == before,
            "the refused prune changed the repository"
        );
    }
}
