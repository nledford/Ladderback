//! The `@e2e` scenarios of `features/fleet/hub_recovery.feature`: the hub's
//! `ladderback hub-recover`, a real process on the hub's folders, refused
//! while the daemon runs, and where the seeds it reads and makes must never
//! reach (I4; §16, decisions 120 and 137).

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use app::ports::{Identity as _, Signing as _};
use cucumber::{given, then, when};
use domain::fleet::{Fingerprint, SeedFile, SeedText, SigningSeed};
use platform::identity::FileIdentity;
use signing_adapter::AwsLcSigning;

use super::recovery_kit::{Ran, ran_of, the_seed};
use super::{Said, hub_root};
use crate::{Agent, LADDERBACK, blocking};

/// What the hub's key files hold: the hub key's seed and the recovery
/// seed in hex, the recovery key's fingerprint, and `hub-recoveries`.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Keys {
    hub_seed: Option<String>,
    recovery_seed: Option<String>,
    recovery_key: Option<String>,
    recoveries: String,
}

fn data_dir(agent: &Agent) -> PathBuf {
    testkit::daemon::data_dir(&hub_root(agent))
}

async fn keys(agent: &Agent) -> Keys {
    let identity = FileIdentity::in_data_dir(&data_dir(agent));
    let seed = |file| {
        let identity = &identity;
        async move {
            identity
                .seed(file)
                .await
                .expect("the seed file reads")
                .map(|seed| seed.to_hex().as_str().to_owned())
        }
    };
    Keys {
        hub_seed: seed(SeedFile::HubKey).await,
        recovery_seed: seed(SeedFile::RecoverySeed).await,
        recovery_key: identity
            .recovery_key()
            .await
            .expect("the recovery key reads")
            .map(|key| Fingerprint::of_key(&key).to_string()),
        recoveries: identity
            .recoveries()
            .await
            .expect("hub-recoveries reads")
            .to_text(),
    }
}

/// A seed's text as the kit shows it, its groups joined by hyphens, and
/// its hex.
fn forms(seed: &SigningSeed) -> (String, String) {
    let text = SeedText::of(seed);
    let groups: Vec<&str> = text.groups().collect();
    (groups.join("-"), seed.to_hex().as_str().to_owned())
}

/// A seed no hub of the run makes: its text and hex are searched for
/// where they must not be.
fn canary_seed() -> SigningSeed {
    let mut bytes = [0_u8; 32];
    for (index, byte) in (0_u8..).zip(bytes.iter_mut()) {
        *byte = index.wrapping_mul(37).wrapping_add(0x5b);
    }
    SigningSeed::from_bytes(bytes)
}

#[given("the hub's recovery seed is kept from its kit")]
async fn seed_kept(agent: &mut Agent) {
    the_seed(agent).await;
    agent.pairing_terminal.keys_before = Some(keys(agent).await);
}

/// What `hub-recover` is given on its standard input once it waits for the
/// seed.
enum Input {
    /// This text, then the end of standard input.
    Text(String),
    /// Ctrl-C (`SIGINT`), with standard input left open.
    Interrupt,
}

/// Runs `ladderback hub-recover` with `args` on the hub's folders, gives it
/// `input` once it waits for the seed, and keeps what it said, and the
/// arguments and environment the running process has, read from the system
/// while it waits.
async fn hub_recover(agent: &mut Agent, args: Vec<String>, input: Input) {
    let root = hub_root(agent);
    let lock = data_dir(agent).join(platform::data_dir_lock::LOCK_FILE);
    let (said, ran) = blocking(move || {
        let mut command = Command::new(LADDERBACK);
        testkit::daemon::isolate(&mut command, &root);
        command
            .arg("hub-recover")
            .args(&args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .env("LC_ALL", "C")
            .env_remove("LANGUAGE");
        let mut child = command.spawn().expect("ladderback runs");
        let (args, env) = match waiting(&mut child, &lock) {
            // On Linux the system shows no one the protected process's
            // environment, so the one it was started with is what it has.
            Some((args, shown)) => (args, shown.unwrap_or_else(|| ran_of(&command).env)),
            // It ended before it read anything: what it was given is all
            // it had.
            None => {
                let ran = ran_of(&command);
                (ran.args, ran.env)
            }
        };
        let mut stdin = child.stdin.take().expect("its standard input");
        match input {
            // A command that refuses before it reads closes the pipe first.
            Input::Text(text) => {
                let _ = stdin.write_all(text.as_bytes());
                drop(stdin);
            }
            Input::Interrupt => {
                let pid = child.id().to_string();
                let sent = Command::new("kill")
                    .args(["-INT", &pid])
                    .status()
                    .expect("kill runs");
                assert!(sent.success(), "Ctrl-C reaches the command");
            }
        }
        let output = child.wait_with_output().expect("ladderback ends");
        let said = Said {
            success: output.status.success(),
            stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        };
        let ran = Ran {
            args,
            env,
            said: format!("{}\n{}", said.stdout, said.stderr),
        };
        (said, ran)
    })
    .await;
    agent.pairing_terminal.said = Some(said);
    agent.pairing_terminal.kit_runs.push(ran);
}

/// Waits until `child` holds the data folder's lock, which it takes just
/// before it reads the seed, and answers the arguments and environment the
/// system shows for it then; `None` when it ends first. On Linux the
/// environment is `None`: the command protects itself before it reads the
/// seed (decision 98), and the kernel then refuses its `environ` to anyone
/// but root, which this checks.
fn waiting(
    child: &mut std::process::Child,
    lock: &Path,
) -> Option<(Vec<String>, Option<Vec<String>>)> {
    let pid = child.id().to_string();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(6);
    loop {
        if child.try_wait().expect("the command's status").is_some() {
            return None;
        }
        if std::fs::read_to_string(lock).is_ok_and(|held| held.trim() == pid) {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the command never took the data folder's lock"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let shown = |args: &[&str]| {
        let output = Command::new("ps")
            .args(args)
            .args(["-p", &pid])
            .output()
            .expect("ps runs");
        String::from_utf8_lossy(&output.stdout).into_owned()
    };
    let args = shown(&["-o", "command="]);
    assert!(args.contains("hub-recover"), "ps shows the command: {args}");
    #[cfg(target_os = "linux")]
    {
        let read = std::fs::read(format!("/proc/{pid}/environ"));
        assert!(
            read.as_ref()
                .is_err_and(|error| error.kind() == std::io::ErrorKind::PermissionDenied),
            "the command protects itself, so the system shows no one its environment: {read:?}"
        );
        Some((vec![args], None))
    }
    #[cfg(not(target_os = "linux"))]
    {
        let env = shown(&["-E", "-o", "command="]);
        assert!(
            env.contains("LC_ALL=C"),
            "the system shows the command's environment: {env}"
        );
        Some((vec![args], Some(vec![env])))
    }
}

/// `--out` and the new file the kit is asked into, kept for the steps after.
fn out_args(agent: &mut Agent) -> Vec<String> {
    let path = agent.scratch().join("new-kit.txt");
    agent.pairing_terminal.kit_file = Some(path.clone());
    vec!["--out".to_owned(), path.to_string_lossy().into_owned()]
}

#[when(
    "the hub's terminal runs the hub-recover command with --out and a new file, the seed on standard input in groups"
)]
async fn recovers_from_stdin(agent: &mut Agent) {
    let (seed, _) = the_seed(agent).await;
    let args = out_args(agent);
    hub_recover(agent, args, Input::Text(format!("{seed}\n"))).await;
}

#[when(
    "the hub's terminal runs the hub-recover command with a recovery seed that isn't the hub's in small letters on standard input"
)]
async fn recovers_with_another_seed(agent: &mut Agent) {
    let (seed, hex) = forms(&canary_seed());
    agent.pairing_terminal.given_seed = Some((seed.clone(), hex));
    let args = out_args(agent);
    hub_recover(
        agent,
        args,
        Input::Text(format!("{}\n", seed.to_lowercase())),
    )
    .await;
}

#[when("the hub's terminal runs the hub-recover command with the seed as an argument")]
async fn recovers_with_an_argument(agent: &mut Agent) {
    let (seed, _) = the_seed(agent).await;
    hub_recover(agent, vec![seed], Input::Text(String::new())).await;
}

#[when(
    "the hub's terminal runs the hub-recover command with --out and a new file, and Ctrl-C stops it while it waits for the seed"
)]
async fn interrupted_at_the_prompt(agent: &mut Agent) {
    let args = out_args(agent);
    hub_recover(agent, args, Input::Interrupt).await;
}

#[when(
    "the hub's terminal runs the hub-recover command with --out and a new file, and standard input empty"
)]
async fn recovers_from_empty_input(agent: &mut Agent) {
    let args = out_args(agent);
    hub_recover(agent, args, Input::Text(String::new())).await;
}

#[then("the command made no file")]
async fn made_no_file(agent: &mut Agent) {
    let said = said(agent);
    assert!(!said.success, "{said:?}");
    let file = agent.pairing_terminal.kit_file.as_ref().expect("a file");
    assert!(!file.exists(), "the kit's file was left behind");
}

fn said(agent: &Agent) -> &Said {
    agent.pairing_terminal.said.as_ref().expect("a command ran")
}

#[then("the command refuses, saying the hub must be stopped first")]
async fn refused_while_running(agent: &mut Agent) {
    let said = said(agent);
    assert!(
        !said.success && said.stderr.contains("is running on") && said.stderr.contains("Stop the"),
        "{said:?}"
    );
    let file = agent.pairing_terminal.kit_file.as_ref().expect("a file");
    assert!(!file.exists(), "the kit's file was made");
}

#[then("the command shows the fingerprint of the seed's recovery key")]
async fn shows_the_seed_key(agent: &mut Agent) {
    let before = agent
        .pairing_terminal
        .keys_before
        .as_ref()
        .expect("the keys kept");
    let key = before.recovery_key.as_deref().expect("a recovery key");
    let said = said(agent);
    assert!(
        said.success
            && said
                .stderr
                .contains(&format!("The seed's recovery key: {key}")),
        "{said:?}"
    );
}

#[then(
    "the file holds the hub's new recovery seed in 13 groups of four, with the recovery number 1"
)]
async fn file_holds_new_kit(agent: &mut Agent) {
    let seed = FileIdentity::in_data_dir(&data_dir(agent))
        .seed(SeedFile::RecoverySeed)
        .await
        .expect("the seed file reads")
        .expect("the hub holds a recovery seed");
    let (text, hex) = forms(&seed);
    let (old, _) = the_seed(agent).await;
    assert_ne!(text, old, "the recovery seed is new");
    let path = agent.pairing_terminal.kit_file.clone().expect("a file");
    let kit = std::fs::read_to_string(&path).expect("the kit's file");
    assert!(kit.contains(&text), "the file holds the new seed");
    assert!(kit.contains("recovery number 1"), "{kit}");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "the mode is {mode:o}");
    }
    agent.pairing_terminal.new_seed = Some((text, hex));
}

#[then("the hub's data folder keeps recovery 1")]
async fn keeps_recovery_one(agent: &mut Agent) {
    let now = keys(agent).await;
    let before = agent
        .pairing_terminal
        .keys_before
        .as_ref()
        .expect("the keys kept");
    assert_ne!(now.hub_seed, before.hub_seed, "the hub key is new");
    assert_ne!(
        now.recovery_key, before.recovery_key,
        "the recovery key is new"
    );
    let numbers: Vec<&str> = now
        .recoveries
        .lines()
        .filter_map(|line| line.split(' ').next())
        .collect();
    assert_eq!(numbers, ["1"], "{}", now.recoveries);
}

#[then("the command refuses, naming the seed's fingerprint and the hub's recovery key's")]
async fn refused_the_seed(agent: &mut Agent) {
    let given = AwsLcSigning
        .public_key(&canary_seed())
        .expect("the seed's key");
    let given = Fingerprint::of_key(&given).to_string();
    let kept = agent
        .pairing_terminal
        .keys_before
        .as_ref()
        .and_then(|keys| keys.recovery_key.clone())
        .expect("a recovery key");
    let said = said(agent);
    assert!(
        !said.success
            && said.stderr.contains("isn't this")
            && said.stderr.contains(&given)
            && said.stderr.contains(&kept),
        "{said:?}"
    );
    let file = agent.pairing_terminal.kit_file.as_ref().expect("a file");
    assert!(!file.exists(), "the kit's file stayed");
}

#[then("the command refuses, saying how to give the seed, and shows no part of it")]
async fn refused_the_argument(agent: &mut Agent) {
    let (seed, hex) = the_seed(agent).await;
    let said = said(agent);
    assert!(
        !said.success && said.stderr.contains("ladderback hub-recover < seed.txt"),
        "{said:?}"
    );
    let groups: Vec<&str> = seed.split('-').collect();
    for text in [&said.stdout, &said.stderr] {
        assert!(!text.to_lowercase().contains(&hex), "{said:?}");
        for pair in groups.windows(2) {
            assert!(
                !text.contains(&pair.join("-")) && !text.contains(&pair.concat()),
                "the command showed part of the seed: {said:?}"
            );
        }
    }
}

#[then("the hub's keys are as they were, and its data folder keeps no recovery")]
async fn keys_unchanged(agent: &mut Agent) {
    let now = keys(agent).await;
    assert_eq!(
        Some(&now),
        agent.pairing_terminal.keys_before.as_ref(),
        "the keys changed"
    );
    assert!(now.recoveries.is_empty(), "{}", now.recoveries);
}

/// Every file under `dir`, `skip` left out, as its path and its bytes.
fn files_under(dir: &Path, skip: &[PathBuf], found: &mut Vec<(PathBuf, Vec<u8>)>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_dir() {
            files_under(&path, skip, found);
        } else if kind.is_file() && !skip.contains(&path) {
            let bytes = std::fs::read(&path).expect("a file the scenario wrote reads");
            found.push((path, bytes));
        }
    }
}

/// Fails naming the place when `text` holds `seed` (its kit text, its
/// hex, or three of its groups in a row), with or without hyphens, in any
/// case.
fn holds_none(place: &str, text: &str, (seed, hex): &(String, String)) {
    let lower = text.to_lowercase();
    let compact = lower.replace('-', "");
    let groups: Vec<String> = seed.to_lowercase().split('-').map(str::to_owned).collect();
    assert!(
        !compact.contains(&groups.concat()) && !lower.contains(hex.as_str()),
        "{place} holds the seed"
    );
    for window in groups.windows(3) {
        assert!(
            !lower.contains(&window.join("-")) && !compact.contains(&window.concat()),
            "{place} holds part of the seed"
        );
    }
}

/// Fails unless no file of the scenario's folders but those in `skip`, nor
/// any webhook request or run of a command, holds any of `seeds`.
fn reaches_nothing(agent: &Agent, seeds: &[&(String, String)], skip: &[PathBuf]) {
    let mut files = Vec::new();
    // The hub's folders, its daemons' logs and the kit's file are all under
    // the scenario's scratch folder.
    files_under(agent.scratch(), skip, &mut files);
    let mut places: Vec<(String, String)> = files
        .iter()
        .map(|(path, bytes)| {
            (
                path.display().to_string(),
                String::from_utf8_lossy(bytes).into_owned(),
            )
        })
        .collect();
    places.extend(
        crate::notifications_steps::received_bodies(agent)
            .into_iter()
            .map(|body| ("the webhook".to_owned(), body)),
    );
    for ran in &agent.pairing_terminal.kit_runs {
        places.push(("the arguments".to_owned(), ran.args.join(" ")));
        places.push(("the environment".to_owned(), ran.env.join("\n")));
        places.push(("the command's output".to_owned(), ran.said.clone()));
    }
    for seed in seeds {
        for (place, text) in &places {
            holds_none(place, text, seed);
        }
        let raw = domain::fleet::SigningSeed::from_hex(&seed.1).expect("a seed's hex");
        for (path, bytes) in &files {
            assert!(
                !bytes.windows(32).any(|window| window == raw.expose()),
                "{} holds the seed's bytes",
                path.display()
            );
        }
    }
    assert!(
        !agent.pairing_terminal.kit_runs.is_empty(),
        "the command ran"
    );
}

#[then(
    "neither recovery seed nor the new hub key's seed, as hex or as the kit's text, is in the hub's logs, the webhook's requests, the command's output, arguments or environment, or any file the hub or the command wrote but the new kit's and each new seed's own, and no staged key file is left"
)]
async fn seeds_reach_nothing(agent: &mut Agent) {
    let old = the_seed(agent).await;
    let new = agent.pairing_terminal.new_seed.clone().expect("a new seed");
    let kit = agent.pairing_terminal.kit_file.clone().expect("a file");
    let data = data_dir(agent);
    let seed_file = data.join("hub-recovery-seed");
    assert!(seed_file.is_file(), "the new seed's own file");
    let hub_key = FileIdentity::in_data_dir(&data)
        .seed(SeedFile::HubKey)
        .await
        .expect("the hub key reads")
        .expect("the hub holds a hub key");
    // The old seed is in no file at all; the new one only in its kit and
    // its own key file, and the new hub key's seed only in its own.
    reaches_nothing(agent, &[&old], &[]);
    reaches_nothing(agent, &[&new], &[kit, seed_file]);
    reaches_nothing(agent, &[&forms(&hub_key)], &[data.join("hub-key")]);
    let staged: Vec<String> = std::fs::read_dir(&data)
        .expect("the data folder")
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.ends_with(".recovery") || name.ends_with(".new"))
        .collect();
    assert!(staged.is_empty(), "staged files are left: {staged:?}");
}

#[then(
    "the seed given is in none of the command's output, arguments or environment, nor any file the hub or the command wrote"
)]
async fn given_seed_reaches_nothing(agent: &mut Agent) {
    let given = agent
        .pairing_terminal
        .given_seed
        .clone()
        .expect("a seed given");
    reaches_nothing(agent, &[&given], &[]);
}

#[then("the machine's hub-pin names the hub's new key and recovery key, under recovery 1")]
async fn machine_follows(agent: &mut Agent) {
    let hub = FileIdentity::in_data_dir(&data_dir(agent));
    let hub_seed = hub
        .seed(SeedFile::HubKey)
        .await
        .expect("the hub key's seed reads")
        .expect("the hub holds its key");
    let hub_key = AwsLcSigning
        .public_key(&hub_seed)
        .expect("the hub key's public half");
    let recovery_key = hub
        .recovery_key()
        .await
        .expect("the recovery key reads")
        .expect("the hub holds its recovery key");
    let machine =
        FileIdentity::in_data_dir(&testkit::daemon::data_dir(&super::machine_root(agent)));
    let pin = machine
        .pin()
        .await
        .expect("hub-pin reads")
        .expect("the machine is paired");
    assert_eq!(pin.hub_key, hub_key);
    assert_eq!(pin.recovery_key, recovery_key);
    assert_eq!(pin.recovery_number, 1);
}
