//! The `@e2e` scenario of `features/fleet/hub_recovery.feature` in which a
//! second hub is recovered from the Recovery Kit the hub was recovered
//! from: the machine shown its address keeps the second recovery as a
//! forked recovery, says so naming both hubs, and lists its maintenance as
//! paused for it (§7.2; §16, decision 212).

use std::path::Path;
use std::time::{Duration, Instant};

use app::ports::{Identity as _, Signing as _};
use cucumber::{given, then, when};
use domain::fleet::{Fingerprint, PublicKey, SeedFile, SeedText};
use platform::identity::FileIdentity;
use signing_adapter::AwsLcSigning;

use super::hub::serve_hub;
use super::hub_recover::{Input, hub_recover_in};
use super::recovery_kit::the_seed;
use super::{hub_root, machine_root, on_machine, other_hub_root, said};
use crate::events_steps::save_daemon_config_in;
use crate::operations_steps::exchange_at;
use crate::{Agent, blocking};

/// How long the machine's daemon may take to list the repository as paused
/// on a loaded runner.
const WITHIN: Duration = Duration::from_secs(30);

/// The hub key of the hub whose folders are under `root`.
async fn hub_key(root: &Path) -> PublicKey {
    let seed = FileIdentity::in_data_dir(&testkit::daemon::data_dir(root))
        .seed(SeedFile::HubKey)
        .await
        .expect("the hub key's seed reads")
        .expect("the hub holds its key");
    AwsLcSigning
        .public_key(&seed)
        .expect("the hub key's public half")
}

#[given("the machine maintains the repository")]
async fn machine_maintains(agent: &mut Agent) {
    let dir = testkit::daemon::config_dir(&machine_root(agent));
    save_daemon_config_in(agent, &dir, None).await;
}

#[when(
    "a second hub is recovered onto an empty data folder from the same kit with --number 0, and serves on loopback"
)]
async fn second_hub_recovered(agent: &mut Agent) {
    let root = other_hub_root(agent);
    let data = testkit::daemon::data_dir(&root);
    std::fs::create_dir_all(&data).expect("the second hub's data folder");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&data, std::fs::Permissions::from_mode(0o700))
            .expect("the data folder's mode");
    }
    let (text, _) = the_seed(agent).await;
    let seed = SeedText::read(&text).expect("the kit's seed");
    let fingerprint = Fingerprint::of_key(&AwsLcSigning.public_key(&seed).expect("its key"));
    let out = agent.scratch().join("second-kit.txt");
    let args = vec![
        "--yes".to_owned(),
        "--number".to_owned(),
        "0".to_owned(),
        "--fingerprint".to_owned(),
        fingerprint.to_string(),
        "--out".to_owned(),
        out.to_string_lossy().into_owned(),
    ];
    hub_recover_in(agent, root.clone(), args, Input::Text(format!("{text}\n"))).await;
    let recovered = said(agent);
    assert!(recovered.success, "{recovered:?}");
    let (child, address, _) = serve_hub(agent, root, "127.0.0.1:0").await;
    agent.pairing_terminal.other_hub = Some(child);
    agent.pairing_terminal.other_address = Some(address);
}

/// The machine's token names the hub's loopback address over plain HTTP,
/// so the second hub is given in the same kind.
#[when("the person gives the machine the second hub's loopback address from its terminal")]
async fn gives_second_address(agent: &mut Agent) {
    let address = agent
        .pairing_terminal
        .other_address
        .expect("the second hub serves");
    let said = on_machine(agent, &["pair", &format!("http://{address}")], None).await;
    agent.pairing_terminal.said = Some(said);
}

#[then("the machine says two hubs were recovered from one Recovery Kit, naming both hubs' keys")]
async fn says_forked(agent: &mut Agent) {
    let first = Fingerprint::of_key(&hub_key(&hub_root(agent)).await).to_string();
    let second = Fingerprint::of_key(&hub_key(&other_hub_root(agent)).await).to_string();
    let said = said(agent);
    assert!(!said.success, "{said:?}");
    for expected in [
        "two hubs were recovered from one Recovery Kit",
        first.as_str(),
        second.as_str(),
    ] {
        assert!(said.stderr.contains(expected), "{expected}: {said:?}");
    }
}

#[then(
    "the machine's hub-pin keeps the second hub's recovery, and still names the first hub's key"
)]
async fn pin_keeps_fork(agent: &mut Agent) {
    let first = hub_key(&hub_root(agent)).await;
    let second = hub_key(&other_hub_root(agent)).await;
    let pin = FileIdentity::in_data_dir(&testkit::daemon::data_dir(&machine_root(agent)))
        .pin()
        .await
        .expect("hub-pin reads")
        .expect("the machine is paired");
    assert_eq!(pin.hub_key, first);
    assert_eq!(pin.recovery_number, 1);
    let fork = pin.fork().expect("a forked recovery kept");
    assert_eq!(fork.recovery.new_hub_key, second);
    assert_eq!(fork.recovery.number, 1);
}

#[then(
    expr = "the machine soon lists {string} as paused because two hubs were recovered from one Recovery Kit"
)]
async fn lists_forked(agent: &mut Agent, repository: String) {
    let address = agent
        .pairing_terminal
        .machine_address
        .expect("the machine's daemon serves");
    let deadline = Instant::now() + WITHIN;
    loop {
        let (status, body) =
            blocking(move || exchange_at(address, "GET", "/api/v1/repositories", "")).await;
        assert_eq!(status, 200, "{body}");
        let list: serde_json::Value = serde_json::from_str(&body).expect("the list is JSON");
        let standing = list["repositories"]
            .as_array()
            .and_then(|rows| rows.iter().find(|row| row["alias"] == repository.as_str()))
            .map(|row| row["maintenance-standing"].clone())
            .unwrap_or_default();
        if standing["reason"] == "hub-forked" {
            assert_eq!(standing["state"], "paused", "{standing}");
            return;
        }
        assert!(
            Instant::now() < deadline,
            "not paused for two hubs within {WITHIN:?}: {body}"
        );
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}

/// What `hub-status` says of two hubs recovered from one Recovery Kit.
const FORKED: &str = "two hubs were recovered from one Recovery Kit";

#[then(
    "it says it is connected, and that two hubs were recovered from one Recovery Kit, naming both fingerprints and both recovery numbers"
)]
async fn status_says_forked(agent: &mut Agent) {
    let first = Fingerprint::of_key(&hub_key(&hub_root(agent)).await).to_string();
    let second = Fingerprint::of_key(&hub_key(&other_hub_root(agent)).await).to_string();
    let said = said(agent);
    assert!(said.success, "{said:?}");
    for expected in [
        "Connected. The hub approved this machine.",
        FORKED,
        first.as_str(),
        second.as_str(),
    ] {
        assert!(said.stderr.contains(expected), "{expected}: {said:?}");
    }
    // Both hubs were recovered as recovery 1.
    let plain = said.stderr.replace(['\u{2068}', '\u{2069}'], "");
    assert_eq!(plain.matches("under recovery 1").count(), 2, "{said:?}");
}

#[then("it says it didn't reach the hub, and that two hubs were recovered from one Recovery Kit")]
fn status_says_unreached_and_forked(agent: &mut Agent) {
    let said = said(agent);
    assert!(!said.success, "{said:?}");
    assert!(!said.stderr.contains("Connected."), "{said:?}");
    assert!(said.stderr.contains("couldn't reach the hub"), "{said:?}");
    assert_eq!(said.stderr.matches(FORKED).count(), 1, "{said:?}");
}
