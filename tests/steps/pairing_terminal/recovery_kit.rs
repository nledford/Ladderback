//! The `@e2e` scenario of `features/fleet/recovery_kit.feature`: the hub's
//! `ladderback recovery-kit`, a real process beside the hub's daemon, and
//! where its seed must never reach (I4; §16, decisions 120 and 121).

use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::Duration;

use app::ports::Identity as _;
use cucumber::{given, then, when};
use domain::fleet::{SeedFile, SeedText};

use super::{Said, hub_root};
use crate::{Agent, LADDERBACK, blocking};

/// The longest the hub's daemon may take to tell a view: one 30-second
/// watch of its machines, and its delivery on loopback.
const TOLD_WITHIN: Duration = Duration::from_secs(45);

/// A command line and the environment it ran with, as text.
#[derive(Debug, Default)]
pub(super) struct Ran {
    pub(super) args: Vec<String>,
    pub(super) env: Vec<String>,
    /// What it wrote to standard output and standard error.
    pub(super) said: String,
}

#[given("the hub's config sends its notifications by that rule")]
async fn hub_config_sends(agent: &mut Agent) {
    let notifications = agent
        .notifications
        .notifications
        .clone()
        .expect("a rule to send by");
    let config = domain::planning::AgentConfig::new(
        domain::planning::AgentSettings::default(),
        domain::planning::Hooks::default(),
        std::collections::BTreeMap::new(),
        Vec::new(),
    )
    .and_then(|config| config.with_notifications(notifications))
    .expect("a valid configuration");
    let dir = testkit::daemon::config_dir(&hub_root(agent));
    std::fs::create_dir_all(&dir).expect("the hub's config folder");
    app::ports::ConfigStore::save(
        &config_adapter::FileConfigStore::new(
            dir.join("config.toml"),
            std::sync::Arc::new(platform::SystemClock),
        ),
        &config,
    )
    .await
    .expect("the config saves");
}

/// Runs `ladderback recovery-kit` with `args` on the hub's folders, its
/// standard input empty, and keeps what it said and how it was run.
async fn recovery_kit(agent: &mut Agent, args: Vec<String>) {
    recovery_kit_reading(agent, args, Stdio::null).await;
}

/// [`recovery_kit`] with `stdin` as its standard input, its standard output
/// a pipe. A pipe for standard input is closed at once, so it reads nothing.
async fn recovery_kit_reading(agent: &mut Agent, args: Vec<String>, stdin: fn() -> Stdio) {
    let root = hub_root(agent);
    let (said, ran) = blocking(move || {
        let mut command = Command::new(LADDERBACK);
        testkit::daemon::isolate(&mut command, &root);
        command
            .arg("recovery-kit")
            .args(&args)
            .stdin(stdin())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .env("LC_ALL", "C")
            .env_remove("LANGUAGE");
        let ran = ran_of(&command);
        // `output` closes a piped standard input before it waits.
        let output = command.output().expect("ladderback runs");
        let said = Said {
            success: output.status.success(),
            stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        };
        let ran = Ran {
            said: format!("{}\n{}", said.stdout, said.stderr),
            ..ran
        };
        (said, ran)
    })
    .await;
    agent.pairing_terminal.said = Some(said);
    agent.pairing_terminal.kit_runs.push(ran);
}

/// How `command` is run: its arguments, and the environment it runs with.
pub(super) fn ran_of(command: &Command) -> Ran {
    Ran {
        args: command
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect(),
        env: command
            .get_envs()
            .map(|(name, value)| {
                format!(
                    "{}={}",
                    name.to_string_lossy(),
                    value.map_or_else(String::new, |value| value.to_string_lossy().into_owned())
                )
            })
            .chain(std::env::vars().map(|(name, value)| format!("{name}={value}")))
            .collect(),
        said: String::new(),
    }
}

/// The hub's recovery seed as the kit shows it, and in hex: read from its
/// data folder the first time, and kept, so it is known once a
/// confirmation deletes it.
pub(super) async fn the_seed(agent: &mut Agent) -> (String, String) {
    if let Some(seed) = &agent.pairing_terminal.kit_seed {
        return seed.clone();
    }
    let data = testkit::daemon::data_dir(&hub_root(agent));
    let seed = platform::identity::FileIdentity::in_data_dir(&data)
        .seed(SeedFile::RecoverySeed)
        .await
        .expect("the seed file reads")
        .expect("the hub holds its recovery seed");
    let text = SeedText::of(&seed);
    let groups: Vec<&str> = text.groups().collect();
    assert_eq!(groups.len(), 13);
    let seed = (groups.join("-"), seed.to_hex().as_str().to_owned());
    agent.pairing_terminal.kit_seed = Some(seed.clone());
    seed
}

/// Whether the hub's data folder still holds its recovery seed file.
fn seed_file_stands(agent: &Agent) -> bool {
    testkit::daemon::data_dir(&hub_root(agent))
        .join("hub-recovery-seed")
        .exists()
}

/// Runs `ladderback recovery-kit --confirm` with a terminal as its standard
/// input, reads the number of the group it asks for, and types that group
/// of the seed, or another text when `right` is false. Neither the group
/// nor what was typed reaches the terminal, as an echo, or the command's
/// output (I4).
async fn confirms_at_a_terminal(agent: &mut Agent, right: bool) {
    let (seed, _) = the_seed(agent).await;
    let root = hub_root(agent);
    let pty = match nix::pty::openpty(None, None) {
        Ok(pty) => pty,
        Err(error) => testkit::skip!("no pseudo-terminal can be opened here: {error}"),
    };
    let (said, ran) = blocking(move || {
        use std::io::{Read as _, Write as _};
        use std::time::Instant;
        let mut command = Command::new(LADDERBACK);
        testkit::daemon::isolate(&mut command, &root);
        command
            .args(["recovery-kit", "--confirm"])
            .stdin(Stdio::from(
                pty.slave.try_clone().expect("the terminal's other end"),
            ))
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .env("LC_ALL", "C")
            .env_remove("LANGUAGE");
        let ran = ran_of(&command);
        let child = testkit::children::Owned::spawn(&mut command).expect("ladderback runs");
        let mut stdout = child.take_stdout().expect("its output");
        let mut stderr = child.take_stderr().expect("its errors");
        let (sent, heard) = std::sync::mpsc::channel::<Vec<u8>>();
        let reader = std::thread::spawn(move || {
            let mut all = Vec::new();
            let mut chunk = [0_u8; 256];
            while let Ok(read) = stderr.read(&mut chunk) {
                let Some(bytes) = chunk.get(..read).filter(|bytes| !bytes.is_empty()) else {
                    break;
                };
                all.extend_from_slice(bytes);
                let _ = sent.send(bytes.to_vec());
            }
            all
        });
        let bound = Duration::from_secs(10);
        let began = Instant::now();
        let mut asked = String::new();
        let number = loop {
            if let Some(number) = asked_number(&asked) {
                break number;
            }
            let left = bound.saturating_sub(began.elapsed());
            match heard.recv_timeout(left) {
                Ok(bytes) => asked.push_str(&String::from_utf8_lossy(&bytes)),
                Err(error) => {
                    panic!("recovery-kit asked for no group within {bound:?} ({error}): {asked}")
                }
            }
        };
        let group = seed
            .split('-')
            .nth(number - 1)
            .expect("the group asked for is one of the seed's 13");
        let typed = if right {
            group.to_lowercase()
        } else {
            let first = if group.starts_with('0') { "1" } else { "0" };
            format!("{first}{}", group.get(1..).expect("four characters"))
        };
        let mut screen = std::fs::File::from(pty.master);
        screen
            .write_all(format!("{typed}\n").as_bytes())
            .expect("the group is typed");
        let status = loop {
            if let Some(status) = child.try_wait().expect("its status") {
                break status;
            }
            assert!(
                began.elapsed() < bound,
                "recovery-kit didn't end within {bound:?}"
            );
            std::thread::sleep(Duration::from_millis(20));
        };
        drop(pty.slave);
        let echoed = String::from_utf8_lossy(&terminal_shown(&screen)).into_owned();
        let mut out = Vec::new();
        stdout.read_to_end(&mut out).expect("its output");
        let err = reader.join().expect("its errors are read");
        let said = Said {
            success: status.success(),
            stdout: String::from_utf8_lossy(&out).into_owned(),
            stderr: String::from_utf8_lossy(&err).into_owned(),
        };
        for form in [group.to_owned(), group.to_lowercase(), typed] {
            assert!(
                !echoed.contains(&form),
                "the terminal showed the group: {echoed:?}"
            );
            assert!(
                !said.stdout.contains(&form) && !said.stderr.contains(&form),
                "the command's output holds the group: {said:?}"
            );
        }
        let ran = Ran {
            said: format!("{}\n{}", said.stdout, said.stderr),
            ..ran
        };
        (said, ran)
    })
    .await;
    agent.pairing_terminal.said = Some(said);
    agent.pairing_terminal.kit_runs.push(ran);
}

/// What the terminal whose side the test holds is `screen` was sent to
/// show, once the command has ended: everything waiting, read without
/// waiting for more.
fn terminal_shown(screen: &std::fs::File) -> Vec<u8> {
    use nix::fcntl::{FcntlArg, OFlag, fcntl};
    use std::io::Read as _;
    fcntl(screen, FcntlArg::F_SETFL(OFlag::O_NONBLOCK))
        .expect("the terminal reads without waiting");
    let mut shown = Vec::new();
    let mut chunk = [0_u8; 256];
    let mut reading = screen;
    // A read with nothing left fails (`EAGAIN`, or `EIO` once the terminal's
    // other side is closed) or reads nothing.
    while let Ok(read) = reading.read(&mut chunk) {
        let Some(bytes) = chunk.get(..read).filter(|bytes| !bytes.is_empty()) else {
            break;
        };
        shown.extend_from_slice(bytes);
    }
    shown
}

/// The number of the group the prompt `group N of 13: ` asks for, once it
/// is whole; the catalog may wrap the number in isolation marks.
fn asked_number(said: &str) -> Option<usize> {
    let asked = said.rsplit("group ").next()?;
    let (number, _) = asked.split_once(" of 13:")?;
    number
        .chars()
        .filter(char::is_ascii_digit)
        .collect::<String>()
        .parse()
        .ok()
}

#[when("the hub's terminal runs the recovery-kit command with --confirm and its input in a pipe")]
async fn confirms_from_a_pipe(agent: &mut Agent) {
    the_seed(agent).await;
    recovery_kit_reading(agent, vec!["--confirm".to_owned()], Stdio::piped).await;
}

#[when(
    "the hub's terminal runs the recovery-kit command with --confirm and types a group that isn't the one asked for"
)]
async fn confirms_a_wrong_group(agent: &mut Agent) {
    confirms_at_a_terminal(agent, false).await;
}

#[when(
    "the hub's terminal runs the recovery-kit command with --confirm and types the group asked for"
)]
async fn confirms_the_right_group(agent: &mut Agent) {
    confirms_at_a_terminal(agent, true).await;
}

#[then(
    "the command refuses, saying it reads the group only on a terminal, and the seed file stays"
)]
async fn refused_confirm_not_a_terminal(agent: &mut Agent) {
    let said = agent.pairing_terminal.said.as_ref().expect("a command ran");
    assert!(!said.success, "{said:?}");
    assert!(said.stderr.contains("only from a terminal"), "{said:?}");
    assert!(seed_file_stands(agent), "the seed file was deleted");
}

#[then("the command refuses the group and the seed file stays")]
async fn refused_the_group(agent: &mut Agent) {
    let said = agent.pairing_terminal.said.as_ref().expect("a command ran");
    assert!(!said.success, "{said:?}");
    assert!(said.stderr.contains("isn't the group"), "{said:?}");
    assert!(seed_file_stands(agent), "the seed file was deleted");
}

#[then("the command says the kit is confirmed and the seed file is gone")]
async fn confirmed(agent: &mut Agent) {
    let said = agent.pairing_terminal.said.as_ref().expect("a command ran");
    assert!(said.success, "{said:?}");
    assert!(
        said.stderr.contains("Recovery Kit is confirmed"),
        "{said:?}"
    );
    assert!(!seed_file_stands(agent), "the seed file stays");
}

#[then("the command says the kit was confirmed and the hub no longer holds the seed")]
async fn refused_as_confirmed(agent: &mut Agent) {
    let said = agent.pairing_terminal.said.as_ref().expect("a command ran");
    assert!(!said.success, "{said:?}");
    assert!(
        said.stderr.contains("was confirmed") && said.stderr.contains("no longer holds"),
        "{said:?}"
    );
}

#[when("the hub's terminal runs the recovery-kit command with its output in a pipe")]
async fn runs_into_a_pipe(agent: &mut Agent) {
    recovery_kit(agent, Vec::new()).await;
}

#[when("the hub's terminal runs the recovery-kit command with --out and a new file")]
async fn runs_to_a_file(agent: &mut Agent) {
    let path = agent.scratch().join("recovery-kit.txt");
    recovery_kit(
        agent,
        vec!["--out".to_owned(), path.to_string_lossy().into_owned()],
    )
    .await;
    agent.pairing_terminal.kit_file = Some(path);
}

#[then("the command refuses, saying the kit is shown only on a terminal, and shows nothing")]
async fn refused_not_a_terminal(agent: &mut Agent) {
    let said = agent.pairing_terminal.said.as_ref().expect("a command ran");
    assert!(!said.success, "{said:?}");
    assert!(said.stdout.is_empty(), "{said:?}");
    assert!(
        said.stderr.contains("shown only on a terminal") && said.stderr.contains("--out"),
        "{said:?}"
    );
}

#[then(
    "the file holds the hub's recovery seed in 13 groups of four, and only its owner can read it"
)]
async fn the_file_holds_the_kit(agent: &mut Agent) {
    let (seed, hex) = the_seed(agent).await;
    let said = agent.pairing_terminal.said.as_ref().expect("a command ran");
    assert!(said.success, "{said:?}");
    let path: PathBuf = agent.pairing_terminal.kit_file.clone().expect("a file");
    for text in [&said.stdout, &said.stderr] {
        assert!(
            !text.contains(&seed) && !text.to_lowercase().contains(&hex),
            "the command's output holds the seed"
        );
    }
    let text = std::fs::read_to_string(&path).expect("the kit's file");
    assert!(text.contains(&seed), "the file holds the seed");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "the mode is {mode:o}");
    }
}

#[then("the command refuses to replace the file")]
async fn refuses_to_replace(agent: &mut Agent) {
    let path = agent.pairing_terminal.kit_file.clone().expect("a file");
    let before = std::fs::read(&path).expect("the kit's file");
    recovery_kit(
        agent,
        vec!["--out".to_owned(), path.to_string_lossy().into_owned()],
    )
    .await;
    let said = agent.pairing_terminal.said.as_ref().expect("a command ran");
    assert!(
        !said.success && said.stderr.contains("already exists"),
        "{said:?}"
    );
    assert_eq!(std::fs::read(&path).expect("the kit's file"), before);
}

#[then(expr = "the webhook is told {string} once, naming the way {string}")]
async fn told_the_view(agent: &mut Agent, event: String, way: String) {
    let deadline = tokio::time::Instant::now() + TOLD_WITHIN;
    let bodies = loop {
        let bodies = crate::notifications_steps::received_bodies(agent);
        if !bodies.is_empty() {
            break bodies;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "the webhook was told nothing within {TOLD_WITHIN:?}"
        );
        tokio::time::sleep(Duration::from_millis(200)).await;
    };
    assert_eq!(bodies.len(), 1, "{bodies:?}");
    let body: serde_json::Value =
        serde_json::from_str(bodies.first().expect("a body")).expect("the webhook is posted JSON");
    assert_eq!(body["event"], event.as_str(), "{body}");
    assert_eq!(body["way"], way.as_str(), "{body}");
}

#[then(
    "the hub's recovery seed is in none of the hub's log, the webhook's requests, the commands' output, arguments or environment"
)]
async fn the_seed_reaches_nothing_else(agent: &mut Agent) {
    let (seed, hex) = the_seed(agent).await;
    let groups: Vec<String> = seed.split('-').map(str::to_owned).collect();
    let log = std::fs::read_to_string(agent.pairing_terminal.hub_log.as_ref().expect("a log"))
        .expect("the hub's log");
    let mut places: Vec<(String, String)> = vec![("the hub's log".to_owned(), log)];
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
    for (place, text) in &places {
        let compact = text.replace('-', "");
        assert!(
            !compact.contains(&groups.concat()) && !text.to_lowercase().contains(&hex),
            "{place} holds the seed"
        );
        // No three groups in a row either: a part of the seed is a secret too.
        for window in groups.windows(3) {
            assert!(
                !text.contains(&window.join("-")),
                "{place} holds part of the seed"
            );
        }
    }
    assert!(
        !agent.pairing_terminal.kit_runs.is_empty(),
        "the command ran"
    );
}
