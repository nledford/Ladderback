//! The `@e2e` scenario of `features/fleet/hub_recovery.feature` on the
//! recovery hold: the real hub reads `hub-recovery-hold` at its start, says
//! the time left on its page, and writes the time run back when it stops
//! (§7.3, I1; §16, decision 185).

use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};

use app::ports::Identity as _;
use cucumber::{given, then, when};
use domain::Timestamp;
use domain::fleet::{HOLD, KeyFile, RecoveryHold};
use platform::identity::FileIdentity;

use super::hub_page::page_asks;
use super::hub_root;
use crate::{Agent, blocking};

/// How long the hub serves before it is told to stop, so the time it
/// counts is a whole number of seconds above 0.
const SERVED: Duration = Duration::from_secs(2);

fn data_dir(agent: &Agent) -> PathBuf {
    testkit::daemon::data_dir(&hub_root(agent))
}

#[given("the hub's data folder holds a recovery hold that hasn't run yet")]
async fn hold_not_run(agent: &mut Agent) {
    let data = data_dir(agent);
    std::fs::create_dir_all(&data).expect("the hub's data folder");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&data, std::fs::Permissions::from_mode(0o700))
            .expect("the data folder's mode");
    }
    let recovered_at = Timestamp::from_second(1_800_000_000).expect("a time");
    FileIdentity::in_data_dir(&data)
        .write_recovery_hold(&RecoveryHold::new(recovered_at))
        .await
        .expect("the hold is written");
    agent.pairing_terminal.hold_written = Some(Instant::now());
}

#[then(
    "the hub's page says the recovery hold has 7 days and an hour left, less the time it served"
)]
async fn page_says_hold_left(agent: &mut Agent) {
    let (status, body) = page_asks(agent, "GET", api::HUB_RECOVERY_PATH, String::new()).await;
    assert_eq!(status, 200, "{body}");
    let recovery = serde_json::from_str::<api::HubRecoveryDto>(&body)
        .unwrap_or_else(|error| panic!("{error}: {body}"));
    let hold = u64::try_from(HOLD.as_secs()).expect("a whole hold");
    let written = agent
        .pairing_terminal
        .hold_written
        .expect("the hold was written");
    let left = recovery.hold_seconds_left.expect("the hold runs");
    assert!(
        left <= hold && left + written.elapsed().as_secs() + 1 >= hold,
        "{left} s left of {hold} s, {:?} after the hold was written",
        written.elapsed()
    );
    assert!(!recovery.hold_unreadable, "{body}");
}

#[when("the hub serves a while and is told to stop")]
async fn serves_and_stops(agent: &mut Agent) {
    let hub = agent.pairing_terminal.hub.take().expect("the hub serves");
    blocking(move || {
        std::thread::sleep(SERVED);
        // `kill` sends it without a crate of its own for that, as
        // `tests/steps/events.rs` does.
        let mut kill = Command::new("kill");
        kill.arg("-TERM").arg(hub.id().to_string());
        let sent = spawn_gate::hold(|| kill.spawn())
            .expect("kill runs")
            .wait()
            .expect("kill ran");
        assert!(sent.success(), "the hub is sent SIGTERM: {sent}");
        let status = hub.wait().expect("the hub ends");
        assert!(status.success(), "the hub stopped with {status}");
    })
    .await;
}

#[then(
    "the hub's recovery hold file says it ran at least the time the hub served, at most the time since it was written, and only its owner may read it"
)]
async fn hold_counted(agent: &mut Agent) {
    let written = agent
        .pairing_terminal
        .hold_written
        .expect("the hold was written");
    let data = data_dir(agent);
    let hold = FileIdentity::in_data_dir(&data)
        .recovery_hold()
        .await
        .expect("the hold reads")
        .expect("the hold is kept");
    let held_for = hold.held_for().as_secs();
    let served = i64::try_from(SERVED.as_secs()).expect("a short time");
    let since = i64::try_from(written.elapsed().as_secs()).expect("a short time");
    assert!(
        (served..=since).contains(&held_for),
        "the hold ran {held_for} s; the hub served {served} s, and the hold was written {since} s ago"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let path = data.join(KeyFile::HubRecoveryHold.file_name());
        let mode = std::fs::metadata(&path)
            .expect("the hold's file")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600, "the mode is {mode:o}");
    }
}
