//! The `ServiceManager` contract (operations §12): what installing and
//! removing the service leaves behind, the same for the in-memory fake and
//! for each real manager.

use async_trait::async_trait;
use domain::service::ServicePath;

use crate::ports::{Installed, Removed, ServiceManager};

/// The manager under test, and what a person could see of it: whether the
/// service runs, and its file. The fake answers from memory; a real manager's
/// harness asks the manager and reads the file.
#[async_trait]
pub trait ServiceHarness: Send + Sync {
    fn manager(&self) -> &dyn ServiceManager;

    /// Two programs the service may run, which differ.
    fn programs(&self) -> [ServicePath; 2];

    /// Whether the manager runs the service.
    async fn runs(&self) -> bool;

    /// The text of the service file, or `None` when there is none.
    fn file_text(&self) -> Option<String>;
}

/// Installs, installs over it with the other program, removes, and removes
/// again, checking after each step what the port's contract says.
pub async fn run(harness: &dyn ServiceHarness) {
    let [first, second] = harness.programs();
    assert_ne!(first, second, "the harness gives two programs");
    let manager = harness.manager();

    let Some(installed) = install_once(manager, &first).await else {
        return;
    };
    assert!(!installed.replaced, "nothing was installed before");
    assert!(harness.runs().await, "the installed service runs");
    assert_file(
        harness,
        &first,
        None,
        "the service file runs the program's serve",
    );

    let Some(again) = install_once(manager, &second).await else {
        return;
    };
    assert!(again.replaced, "an install over the service replaces it");
    assert_eq!(again.file, installed.file, "the service has one file");
    assert!(harness.runs().await, "the service runs again");
    assert_file(
        harness,
        &second,
        Some(&first),
        "the service file runs the new program only",
    );

    prepare_and_start(harness, manager, &first, &second).await;

    let Some(removed) = remove_once(manager).await else {
        return;
    };
    assert_eq!(
        removed,
        Removed::Removed {
            file: installed.file.clone()
        }
    );
    assert!(!harness.runs().await, "the removed service does not run");
    assert_eq!(harness.file_text(), None, "the service file is gone");

    let Some(again) = remove_once(manager).await else {
        return;
    };
    assert_eq!(
        again,
        Removed::NotInstalled {
            file: installed.file
        }
    );
    assert!(!harness.runs().await, "still nothing runs");
}

async fn install_once(manager: &dyn ServiceManager, program: &ServicePath) -> Option<Installed> {
    let installed = manager.install(program).await;
    assert!(installed.is_ok(), "the install failed with {installed:?}");
    installed.ok()
}

async fn remove_once(manager: &dyn ServiceManager) -> Option<Removed> {
    let removed = manager.remove().await;
    assert!(removed.is_ok(), "the removal failed with {removed:?}");
    removed.ok()
}

fn assert_file(
    harness: &dyn ServiceHarness,
    program: &ServicePath,
    absent: Option<&ServicePath>,
    why: &str,
) {
    let text = harness.file_text();
    assert!(text.is_some(), "{why}: the service file is missing");
    let Some(text) = text else { return };
    assert!(
        text.contains(program.as_str()) && text.contains("serve"),
        "{why}: {text}"
    );
    if let Some(absent) = absent {
        assert!(!text.contains(absent.as_str()), "{why}: {text}");
    }
}

/// `prepare` replaces the installed service's file without stopping it, and
/// `start` runs the prepared service.
async fn prepare_and_start(
    harness: &dyn ServiceHarness,
    manager: &dyn ServiceManager,
    first: &ServicePath,
    second: &ServicePath,
) {
    let prepared = manager.prepare(first).await;
    assert!(prepared.is_ok(), "prepare failed with {prepared:?}");
    let Ok(prepared) = prepared else { return };
    assert!(
        prepared.replaced,
        "prepare replaces an installed service's file"
    );
    assert!(
        harness.runs().await,
        "prepare doesn't stop the running service"
    );
    let text = harness.file_text();
    assert!(text.is_some(), "prepare writes the service file");
    let Some(text) = text else { return };
    assert!(
        text.contains(first.as_str()) && !text.contains(second.as_str()),
        "prepare writes the new program only: {text}"
    );
    let started = manager.start().await;
    assert!(started.is_ok(), "start failed with {started:?}");
    assert!(harness.runs().await, "start runs the prepared service");
}
