//! What a check sends of what it found, against rustic itself (§16, decision
//! 51; #2180). rustic ends six of its findings' messages with advice to run
//! `rustic repair index`, which I5 forbids on a repository Ladderback
//! maintains. Each test here makes one of the six in a real repository, pins
//! rustic's own words for it, so a rustic that rewords or renames one fails
//! here, and checks that the worker sends those words without the advice.
//! The repositories are made by the worker and `rustic_core` in scratch
//! folders.

mod support;

use std::fs;
use std::path::{Path, PathBuf};

use app::ports::{EngineEvent, EngineResult};
use domain::SignedDuration;
use domain::execution::{Warning, WarningKind};
use domain::planning::DataRead;
use rustic_core::CheckOptions;
use support::*;

const HOUR: SignedDuration = SignedDuration::from_hours(1);

/// What rustic 0.14 ends each of the six with.
const ADVICE: &str = "To repair: 'rustic repair index'.";

/// What no finding may say, in any case: the name of another program, or
/// advice to run a command that repairs or prunes the repository (I5).
const COMMANDS: [&str; 5] = ["rustic", "restic", "repair index", "run prune", "to repair"];

/// A repository, plain or hot/cold, with one snapshot the worker made.
async fn backed_up(scratch: &Scratch, location: &Location) {
    location.init();
    write_file(scratch.source().join("a.txt"), &Rng(7).bytes(64 << 10));
    run_to_end(
        &engine(),
        backup_job(location, &scratch.source(), "daily", HOUR),
    )
    .await;
}

/// The pack files under `root`'s `data` folder, in order.
fn packs(root: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for folder in fs::read_dir(root.join("data")).unwrap() {
        for pack in fs::read_dir(folder.unwrap().path()).unwrap() {
            found.push(pack.unwrap().path());
        }
    }
    found.sort();
    found
}

/// The first of the pack files under `root`.
fn first_pack(root: &Path) -> PathBuf {
    packs(root).into_iter().next().unwrap()
}

/// The short form of the ID of the pack at `path`, as rustic writes it.
fn short(path: &Path) -> String {
    path.file_name()
        .unwrap()
        .to_string_lossy()
        .get(..8)
        .unwrap()
        .to_owned()
}

/// Puts a pack no index lists under `root`, as a backup that is still
/// running or that stopped before it saved its index leaves: its ID starts
/// with `byte` four times.
fn stray_pack(root: &Path, byte: &str) -> String {
    write_file(
        root.join("data").join(byte).join(byte.repeat(32)),
        b"not a pack",
    );
    byte.repeat(4)
}

/// Makes the pack at `path` 7 bytes longer than the index lists it, and
/// returns the size the index lists.
fn lengthen(path: &Path) -> u64 {
    let listed = fs::metadata(path).unwrap().len();
    let mut bytes = fs::read(path).unwrap();
    bytes.extend_from_slice(b"7 bytes");
    fs::write(path, bytes).unwrap();
    listed
}

/// Removes the pack at `path`, and returns the size the index lists.
fn remove(path: &Path) -> u64 {
    let listed = fs::metadata(path).unwrap().len();
    fs::remove_file(path).unwrap();
    listed
}

/// rustic's own words for each of its findings, as rustic's check, run
/// here and not by the worker, reports them.
fn rustics_words(location: &Location) -> Vec<String> {
    location
        .open()
        .check(CheckOptions::default())
        .unwrap()
        .0
        .iter()
        .map(|(_, finding)| finding.to_string())
        .collect()
}

/// The worker's check of `location`: its warnings, and its result.
async fn checked(location: &Location, read: DataRead) -> (Vec<Warning>, (u64, u64)) {
    let events = run_to_end(&engine(), check_job(location, read)).await;
    let EngineResult::Check(summary) = succeeded(&events) else {
        panic!("not a check result: {events:?}");
    };
    let counted = (summary.errors, summary.warnings);
    let warnings = events
        .into_iter()
        .filter_map(|event| match event {
            EngineEvent::Warning(warning) => Some(warning),
            _ => None,
        })
        .collect();
    (warnings, counted)
}

/// No warning sends a person to a command I5 forbids.
fn assert_names_no_command(warnings: &[Warning]) {
    for warning in warnings {
        let detail = warning.detail.to_lowercase();
        for command in COMMANDS {
            assert!(!detail.contains(command), "{command} named: {warning:?}");
        }
    }
}

fn check_warning(kind: WarningKind, detail: String) -> Warning {
    Warning {
        kind,
        item: None,
        during: "check".to_owned(),
        detail,
    }
}

/// rustic's words for a finding, `template`, as the worker sends them:
/// without the advice it ends with.
fn without_the_advice(template: &str) -> String {
    template.strip_suffix(ADVICE).unwrap().trim_end().to_owned()
}

/// rustic's `PackNotReferenced`, a warning for each pack.
#[tokio::test]
async fn packs_no_index_lists_are_sent_without_the_advice() {
    let scratch = Scratch::new();
    let location = scratch.local();
    backed_up(&scratch, &location).await;
    let first = stray_pack(&scratch.repo_dir(), "ab");
    let second = stray_pack(&scratch.repo_dir(), "cd");

    let words = rustics_words(&location);
    let mut sent = Vec::new();
    for id in [&first, &second] {
        let template =
            format!("pack {id} not referenced in index. Can be a parallel backup job. {ADVICE}");
        assert!(words.contains(&template), "{template} not in {words:?}");
        sent.push(check_warning(
            WarningKind::CheckWarning,
            without_the_advice(&template),
        ));
    }

    let (warnings, counted) = checked(&location, DataRead::Structure).await;
    assert_eq!(warnings, sent);
    assert_eq!(counted, (0, 2), "errors and warnings");
    assert_names_no_command(&warnings);
}

/// rustic's `HotPackNotReferenced`.
#[tokio::test]
async fn hot_packs_no_index_lists_are_sent_without_the_advice() {
    let scratch = Scratch::new();
    let location = scratch.hot_cold();
    backed_up(&scratch, &location).await;
    let id = stray_pack(&scratch.hot_dir(), "ab");

    let template =
        format!("hot pack {id} not referenced in index. Can be a parallel backup job. {ADVICE}");
    let words = rustics_words(&location);
    assert!(words.contains(&template), "{template} not in {words:?}");

    let (warnings, counted) = checked(&location, DataRead::Structure).await;
    assert_eq!(
        warnings,
        [check_warning(
            WarningKind::CheckWarning,
            without_the_advice(&template)
        )]
    );
    assert_eq!(counted, (0, 1), "errors and warnings");
}

/// rustic's `PackSizeMismatchIndex`, sent without the advice.
#[tokio::test]
async fn a_pack_the_storage_holds_at_another_size_is_sent_without_the_advice() {
    let scratch = Scratch::new();
    let location = scratch.local();
    backed_up(&scratch, &location).await;
    let pack = first_pack(&scratch.repo_dir());
    let listed = lengthen(&pack);
    let found = listed + 7;
    let id = short(&pack);

    let template = format!(
        "pack {id} mark: no mark: size computed by index: {listed}, actual size: {found}. {ADVICE}"
    );
    let words = rustics_words(&location);
    assert!(words.contains(&template), "{template} not in {words:?}");

    let (warnings, _) = checked(&location, DataRead::Structure).await;
    assert!(
        warnings.contains(&check_warning(
            WarningKind::CheckError,
            without_the_advice(&template)
        )),
        "{warnings:?}"
    );
    assert_names_no_command(&warnings);
}

/// rustic's `HotPackSizeMismatchIndex`, sent without the advice.
#[tokio::test]
async fn a_hot_pack_the_storage_holds_at_another_size_is_sent_without_the_advice() {
    let scratch = Scratch::new();
    let location = scratch.hot_cold();
    backed_up(&scratch, &location).await;
    let pack = first_pack(&scratch.hot_dir());
    let listed = lengthen(&pack);
    let found = listed + 7;
    let id = short(&pack);

    let template = format!(
        "hot pack {id} mark: no mark: size computed by index: {listed}, actual size: {found}. {ADVICE}"
    );
    let words = rustics_words(&location);
    assert!(words.contains(&template), "{template} not in {words:?}");

    let (warnings, _) = checked(&location, DataRead::Structure).await;
    assert!(
        warnings.contains(&check_warning(
            WarningKind::CheckError,
            without_the_advice(&template)
        )),
        "{warnings:?}"
    );
    assert_names_no_command(&warnings);
}

/// rustic's `NoPack`, sent without the advice.
#[tokio::test]
async fn a_pack_the_storage_doesnt_hold_is_sent_without_the_advice() {
    let scratch = Scratch::new();
    let location = scratch.local();
    backed_up(&scratch, &location).await;
    let pack = first_pack(&scratch.repo_dir());
    let listed = remove(&pack);
    let id = short(&pack);

    let template = format!(
        "pack {id} mark: no mark is referenced by the index with size {listed} but not present! {ADVICE}"
    );
    let words = rustics_words(&location);
    assert!(words.contains(&template), "{template} not in {words:?}");

    let (warnings, _) = checked(&location, DataRead::Structure).await;
    assert!(
        warnings.contains(&check_warning(
            WarningKind::CheckError,
            without_the_advice(&template)
        )),
        "{warnings:?}"
    );
    assert_names_no_command(&warnings);
}

/// rustic's `NoHotPack`, sent without the advice.
#[tokio::test]
async fn a_hot_pack_the_storage_doesnt_hold_is_sent_without_the_advice() {
    let scratch = Scratch::new();
    let location = scratch.hot_cold();
    backed_up(&scratch, &location).await;
    let pack = first_pack(&scratch.hot_dir());
    let listed = remove(&pack);
    let id = short(&pack);

    let template = format!(
        "hot pack {id} mark: no mark is referenced by the index with size {listed} but not present! {ADVICE}"
    );
    let words = rustics_words(&location);
    assert!(words.contains(&template), "{template} not in {words:?}");

    let (warnings, _) = checked(&location, DataRead::Structure).await;
    assert!(
        warnings.contains(&check_warning(
            WarningKind::CheckError,
            without_the_advice(&template)
        )),
        "{warnings:?}"
    );
    assert_names_no_command(&warnings);
}

/// Whatever a check finds, in a repository that lost every pack and one
/// whose packs' contents changed, read whole: no finding sends a person to
/// a command.
#[tokio::test]
async fn no_finding_of_a_damaged_repository_names_a_command() {
    let scratch = Scratch::new();
    let location = scratch.local();
    backed_up(&scratch, &location).await;
    stray_pack(&scratch.repo_dir(), "ab");
    for pack in packs(&scratch.repo_dir()) {
        let mut bytes = fs::read(&pack).unwrap();
        if let Some(last) = bytes.last_mut() {
            *last ^= 0xff;
        }
        fs::write(&pack, bytes).unwrap();
    }
    let (changed, (errors, _)) = checked(&location, DataRead::All).await;
    assert!(errors > 0, "{changed:?}");
    assert_names_no_command(&changed);

    for pack in packs(&scratch.repo_dir()) {
        fs::remove_file(pack).unwrap();
    }
    let (lost, (errors, _)) = checked(&location, DataRead::Structure).await;
    assert!(errors > 0, "{lost:?}");
    assert_names_no_command(&lost);
}
