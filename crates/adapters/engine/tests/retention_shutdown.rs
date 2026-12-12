//! Isolated because daemon shutdown seals the process-wide rclone registry.
#![cfg(unix)]

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use app::ports::{RepositoryAccess, Retention};
use domain::planning::RetentionPolicy;
use domain::secrets::SecretValue;
use engine::{RusticRetention, stop_retention_commands};

// A retention read starts its `rclone` behind a lifeline guard: this
// test binary, run again as one.
testkit::guard_entry!();

static READING: AtomicBool = AtomicBool::new(false);

struct OutputObserver;

impl log::Log for OutputObserver {
    fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
        metadata.level() == log::Level::Info
    }

    fn log(&self, record: &log::Record<'_>) {
        if record.args().to_string() == "rclone output: stand-in started" {
            READING.store(true, Ordering::Relaxed);
        }
    }

    fn flush(&self) {}
}

#[tokio::test]
async fn shutdown_stops_wrapped_retention_commands_and_prevents_new_starts() {
    log::set_logger(&OutputObserver).unwrap();
    log::set_max_level(log::LevelFilter::Info);
    let scratch = tempfile::tempdir().unwrap();
    let started = scratch.path().join("started");
    // The child holds the server's output open and won't say where it serves.
    let stand_in = format!(
        "sh -c 'sleep 5 & : > \"$1\"; echo \"stand-in started\" >&2; wait' sh '{}'",
        started.display()
    );
    let access = Arc::new(RepositoryAccess {
        repository: "rclone:demo-remote:repo".to_owned(),
        repo_hot: None,
        password: SecretValue::new("CANARY-retention-password"),
        id: None,
        entry: None,
        options: [("rclone-command".to_owned(), stand_in)].into(),
        options_hot: Default::default(),
        options_cold: Default::default(),
        secrets: Vec::new(),
    });
    let running = Arc::clone(&access);
    let evaluation = tokio::spawn(async move {
        RusticRetention::new(lifeline_guard())
            .removes(&running, &RetentionPolicy::default(), &[])
            .await
    });
    // The engine starts the reader only after registering the child. Wait
    // for its log line to exercise the active sweep, not a racing spawn.
    tokio::time::timeout(Duration::from_secs(3), async {
        while !READING.load(Ordering::Relaxed) {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("the wrapper started before shutdown");

    stop_retention_commands();
    let _ = tokio::time::timeout(Duration::from_secs(1), evaluation)
        .await
        .expect("the wrapper and its child were stopped at shutdown")
        .unwrap()
        .expect_err("the stopped rclone never served");

    std::fs::remove_file(&started).unwrap();
    let _ = tokio::time::timeout(
        Duration::from_secs(1),
        RusticRetention::new(lifeline_guard()).removes(&access, &RetentionPolicy::default(), &[]),
    )
    .await
    .expect("a late start is refused immediately")
    .expect_err("no rclone starts after shutdown");
    assert!(!started.exists(), "the late wrapper started anyway");

    // Refused before the spawn, not by it: a program that doesn't exist
    // would fail to start, and say rclone could not be started.
    let missing = RepositoryAccess {
        options: [(
            "rclone-command".to_owned(),
            "/nonexistent/rclone".to_owned(),
        )]
        .into(),
        ..(*access).clone()
    };
    let refused = RusticRetention::new(lifeline_guard())
        .removes(&missing, &RetentionPolicy::default(), &[])
        .await
        .expect_err("no rclone starts after shutdown");
    let refused = format!("{refused:?}");
    assert!(
        refused.contains("retention commands are stopping") && !refused.contains("Could not start"),
        "the late start wasn't refused as stopping: {refused}"
    );
}
