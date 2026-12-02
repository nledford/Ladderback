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
    args: Vec<String>,
    env: Vec<String>,
    /// What it wrote to standard output and standard error.
    said: String,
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
/// standard output a pipe, and keeps what it said and how it was run.
async fn recovery_kit(agent: &mut Agent, args: Vec<String>) {
    let root = hub_root(agent);
    let (said, ran) = blocking(move || {
        let mut command = Command::new(LADDERBACK);
        testkit::daemon::isolate(&mut command, &root);
        command
            .arg("recovery-kit")
            .args(&args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .env("LC_ALL", "C")
            .env_remove("LANGUAGE");
        let ran = Ran {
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
                        value
                            .map_or_else(String::new, |value| value.to_string_lossy().into_owned())
                    )
                })
                .chain(std::env::vars().map(|(name, value)| format!("{name}={value}")))
                .collect(),
            said: String::new(),
        };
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

/// The hub's recovery seed as the kit shows it, read from its data folder.
async fn the_seed(agent: &Agent) -> (String, String) {
    let data = testkit::daemon::data_dir(&hub_root(agent));
    let seed = platform::identity::FileIdentity::in_data_dir(&data)
        .seed(SeedFile::RecoverySeed)
        .await
        .expect("the seed file reads")
        .expect("the hub holds its recovery seed");
    let text = SeedText::of(&seed);
    let groups: Vec<&str> = text.groups().collect();
    assert_eq!(groups.len(), 13);
    (groups.join("-"), seed.to_hex().as_str().to_owned())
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
    let said = agent.pairing_terminal.said.as_ref().expect("a command ran");
    assert!(said.success, "{said:?}");
    let path: PathBuf = agent.pairing_terminal.kit_file.clone().expect("a file");
    let (seed, hex) = the_seed(agent).await;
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
