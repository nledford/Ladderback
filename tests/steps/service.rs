//! Steps for `features/cli/service.feature`: the real `ladderback`, run as
//! the interop scenarios run it (`interop_steps::run`: a scratch home and
//! nothing of the developer's environment), with a `PATH` that holds the
//! stand-in service managers alone, so no real one is ever asked anything.
//! Which manager the program asks is this platform's: systemd's user manager
//! on Linux, launchd on macOS.

use std::assert_matches;
use std::path::PathBuf;

use cucumber::{given, then, when};
use platform::data_dir_lock::DataDirLock;
use testkit::service_manager::FakeServiceManagers;

use super::interop_steps::{ran, run};
use super::request_checks_steps::{Outcome, start};
use super::{Agent, LADDERBACK, events_steps};

#[derive(Debug, Default)]
pub(super) struct ServiceE2e {
    managers: Option<FakeServiceManagers>,
    /// How many calls the managers had when the scenario's command ran.
    calls_before: usize,
    /// The data folder's lock, held by the test's own process as a daemon
    /// holds it, until the scenario ends.
    holder: Option<DataDirLock>,
}

/// The service's name: the systemd unit or the launchd label.
pub(super) const NAME: &str = if cfg!(target_os = "macos") {
    "io.github.nledford.ladderback"
} else {
    "ladderback.service"
};

pub(super) fn managers(agent: &Agent) -> &FakeServiceManagers {
    agent
        .service
        .managers
        .as_ref()
        .expect("the service manager is a stand-in")
}

/// Where this platform's service file is, under the scenario's home.
fn service_file(agent: &Agent) -> PathBuf {
    let home = agent.scratch().join("home");
    if cfg!(target_os = "macos") {
        home.join("Library/LaunchAgents")
            .join(format!("{NAME}.plist"))
    } else {
        home.join(".config/systemd/user").join(NAME)
    }
}

fn service_text(agent: &Agent) -> String {
    let file = service_file(agent);
    std::fs::read_to_string(&file)
        .unwrap_or_else(|error| panic!("the service file {}: {error}", file.display()))
}

#[given("the service manager is a stand-in")]
fn manager_is_a_stand_in(agent: &mut Agent) {
    let managers = FakeServiceManagers::install(&agent.scratch().join("managers"));
    agent
        .interop
        .env
        .push(("PATH".to_owned(), managers.bin().display().to_string()));
    agent.service.managers = Some(managers);
}

#[given("the service is installed")]
async fn service_is_installed(agent: &mut Agent) {
    run(agent, &["install-service"]).await;
    let installed = ran(agent);
    assert!(
        installed.success,
        "the install failed: {}{}",
        installed.stdout, installed.stderr
    );
    agent.service.calls_before = managers(agent).commands().len();
}

/// Starts a real Ladderback daemon on the platform data folder the installed
/// service runs on, and has the stand-in manager name its process as the
/// service's. The daemon's configuration is the scenario's ordinary one.
async fn serve_as_service(agent: &mut Agent, plan: &str, service_managed: bool) {
    let home = agent.scratch().join("home");
    let service_data = service_data_folder(agent);
    agent
        .events
        .env
        .push(("HOME".to_owned(), home.display().to_string()));
    agent.events.env.push((
        "LADDERBACK_DATA_DIR".to_owned(),
        service_data.display().to_string(),
    ));
    agent.events.args = if service_managed {
        vec!["--service-managed".to_owned()]
    } else {
        Vec::new()
    };
    events_steps::serve_with_plan(agent, plan).await;
    managers(agent).runs_as(NAME, agent.events.pid());
}

#[given(expr = "the service runs Ladderback with the plan {string}")]
async fn service_runs_with_plan(agent: &mut Agent, plan: String) {
    serve_as_service(agent, &plan, true).await;
}

#[given(expr = "the service runs Ladderback without service management with the plan {string}")]
async fn service_runs_without_service_management(agent: &mut Agent, plan: String) {
    serve_as_service(agent, &plan, false).await;
}

#[then("the service manager was not asked to stop or start the service")]
fn manager_not_asked_to_stop_or_start(agent: &mut Agent) {
    let since = &managers(agent).commands()[agent.service.calls_before..];
    let changed = since.iter().find(|call| {
        [" stop ", " start ", " bootout ", " bootstrap ", " disable "]
            .iter()
            .any(|word| call.contains(word))
    });
    assert!(changed.is_none(), "{since:?}");
}

#[given(expr = "the service manager refuses with {string}")]
fn manager_refuses(agent: &mut Agent, words: String) {
    managers(agent).refuse(&words);
}

#[given("the user lingers")]
fn user_lingers(agent: &mut Agent) {
    managers(agent).linger();
}

/// The link a package manager puts on the `PATH`, under the scenario's
/// scratch.
fn package_link(agent: &Agent) -> PathBuf {
    agent.scratch().join("package/bin/ladderback")
}

#[given("the program is run by a package manager's link on the PATH")]
fn run_by_a_link(agent: &mut Agent) {
    let link = package_link(agent);
    let folder = link.parent().expect("the link's folder");
    std::fs::create_dir_all(folder).expect("the link's folder is made");
    std::os::unix::fs::symlink(LADDERBACK, &link).expect("the link is made");
    let rest = agent
        .interop
        .env
        .iter()
        .rev()
        .find(|(name, _)| name == "PATH")
        .map_or_default(|(_, value)| format!(":{value}"));
    agent
        .interop
        .env
        .push(("PATH".to_owned(), format!("{}{rest}", folder.display())));
    agent.interop.program = Some("ladderback".to_owned());
}

/// A service file the owner wrote by hand.
const BY_HAND: &str = "[Service]\nExecStart=/usr/local/bin/my-backups\n";

#[given("a service file that Ladderback did not write")]
fn service_file_by_hand(agent: &mut Agent) {
    let file = service_file(agent);
    std::fs::create_dir_all(file.parent().expect("the file's folder"))
        .expect("the file's folder is made");
    std::fs::write(&file, BY_HAND).expect("the file is written");
}

#[then("the service file is still the one Ladderback did not write")]
fn service_file_still_by_hand(agent: &mut Agent) {
    assert_eq!(service_text(agent), BY_HAND);
}

#[then(expr = "the service file runs this program's {string}")]
fn file_runs_program(agent: &mut Agent, command: String) {
    let text = service_text(agent);
    // The path this program finds itself at: as it was started, or with its
    // links resolved, as Linux gives it.
    let canonical = std::fs::canonicalize(LADDERBACK).expect("this program's path");
    assert!(
        text.contains(LADDERBACK) || text.contains(&*canonical.to_string_lossy()),
        "the service file doesn't run {LADDERBACK}:\n{text}"
    );
    // Its words, after the program's path: each its own string in the plist,
    // and one line of the unit, which may go on with further words.
    let runs = if cfg!(target_os = "macos") {
        command
            .split(' ')
            .map(|word| format!("\t\t<string>{word}</string>\n"))
            .collect::<String>()
    } else {
        format!("\" {command}")
    };
    assert!(
        text.contains(&runs),
        "the service doesn't run {command}:\n{text}"
    );
}

#[then("the service file runs the program by the link")]
fn file_runs_the_link(agent: &mut Agent) {
    let text = service_text(agent);
    let link = package_link(agent).display().to_string();
    assert!(
        text.contains(&format!("{link}\"")) || text.contains(&format!("{link}<")),
        "the service file doesn't run {link}:\n{text}"
    );
}

#[given("config.toml turns hub mode on, listening on a free port on loopback")]
fn config_in_hub_mode(agent: &mut Agent) {
    let folder = agent.scratch().join("config");
    std::fs::create_dir_all(&folder).expect("the config folder");
    std::fs::write(
        folder.join("config.toml"),
        "schema = 1\n\n[serve]\nlisten = \"127.0.0.1:0\"\nhub = true\n",
    )
    .expect("config.toml");
}

/// The words the service file runs the program with, after its path: the
/// plist's `ProgramArguments` past the first, or the unit's `ExecStart`
/// past the quoted path.
fn service_arguments(agent: &Agent) -> Vec<String> {
    let text = service_text(agent);
    if cfg!(target_os = "macos") {
        let array = text
            .split("<key>ProgramArguments</key>")
            .nth(1)
            .and_then(|rest| rest.split("</array>").next())
            .unwrap_or_else(|| panic!("no ProgramArguments:\n{text}"));
        array
            .split("<string>")
            .skip(2)
            .filter_map(|word| word.split("</string>").next())
            .map(str::to_owned)
            .collect()
    } else {
        let line = text
            .lines()
            .find(|line| line.starts_with("ExecStart="))
            .unwrap_or_else(|| panic!("no ExecStart:\n{text}"));
        line.rsplit_once('"')
            .map(|(_, words)| words.split_whitespace().map(str::to_owned).collect())
            .unwrap_or_else(|| panic!("no quoted program in {line}"))
    }
}

/// Runs what the service file runs, in the scenario's folders, as the
/// service manager would start it: the daemon must listen, and serve as the
/// hub, whose first start makes its hub key.
#[then("the program the service file runs starts as the hub")]
async fn service_program_starts_the_hub(agent: &mut Agent) {
    let words = service_arguments(agent);
    let (command, args) = words.split_first().expect("a command in the service file");
    assert_eq!(command, "serve", "{words:?}");
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let scratch = agent.scratch().to_owned();
    let (_child, outcome, _) = start(&scratch, Some(&scratch), &args, None).await;
    assert_matches!(
        outcome,
        Outcome::Listening(_),
        "the service's daemon didn't start"
    );
    let key = testkit::daemon::data_dir(&scratch).join("hub-key");
    assert!(key.is_file(), "no hub key in {}", key.display());
}

#[then("the service runs")]
fn service_runs(agent: &mut Agent) {
    assert!(managers(agent).runs(NAME), "{}", managers(agent).calls());
}

#[then("the service does not run")]
fn service_does_not_run(agent: &mut Agent) {
    assert!(!managers(agent).runs(NAME), "{}", managers(agent).calls());
}

/// The program of the service the stand-in runs ends with `status` of
/// itself, and the manager starts it again as the file it loaded says: a
/// new process.
fn starts_again_after(agent: &Agent, status: u8) {
    let managers = managers(agent);
    let before = managers.process(NAME).expect("the service runs");
    managers.exits(NAME, status);
    let after = managers.process(NAME);
    assert!(
        after.is_some_and(|after| after != before),
        "the service manager left the service stopped after it exited with status {status}:\n{}",
        service_text(agent)
    );
}

/// The SIGTERM comes from the scenario, not from a service manager: the
/// stop systemd and launchd would make, sent by someone else.
#[when("a program other than the service manager sends the agent SIGTERM")]
async fn sigterm_from_another_program(agent: &mut Agent) {
    events_steps::Events::stop(agent).await;
}

/// The daemon's exit, as the service's: the status it ended with is the one
/// the stand-in reads its service file for.
#[then("the service manager starts the service again")]
fn manager_starts_again(agent: &mut Agent) {
    let stopped = agent.events.stopped();
    let status = stopped
        .code()
        .and_then(|code| u8::try_from(code).ok())
        .unwrap_or_else(|| panic!("the daemon ended with {stopped}, not a status"));
    starts_again_after(agent, status);
}

/// The program's exit that follows the manager's own stop: the manager has
/// let the service go, so nothing starts it.
#[then("the service manager does not start it again once its program has exited")]
fn stays_stopped(agent: &mut Agent) {
    managers(agent).exits(NAME, 0);
    assert!(!managers(agent).runs(NAME), "{}", managers(agent).calls());
}

#[then("there is no service file")]
fn no_service_file(agent: &mut Agent) {
    let file = service_file(agent);
    assert!(!file.exists(), "{} is still there", file.display());
}

#[then("the service manager stopped the service before it started it again")]
fn stopped_then_started(agent: &mut Agent) {
    let since: Vec<String> = managers(agent).commands()[agent.service.calls_before..].to_vec();
    let position = |word: &str| since.iter().position(|call| call.contains(word));
    if cfg!(target_os = "macos") {
        let (out, back) = (position(" bootout "), position(" bootstrap "));
        assert_matches!((out, back), (Some(out), Some(back)) if out < back, "{since:?}");
    } else {
        // The stop is waited for (#542); the start isn't, since a start
        // lasts until the agent says it is ready (decision 201).
        let (stop, start) = (
            position(" stop ladderback.service"),
            position(" start --no-block ladderback.service"),
        );
        assert_matches!((stop, start), (Some(stop), Some(start)) if stop < start, "{since:?}");
    }
}

/// The value of the unit's `key=` setting.
fn unit_setting(text: &str, key: &str) -> Option<String> {
    text.lines()
        .find_map(|line| line.strip_prefix(key)?.strip_prefix('='))
        .map(str::to_owned)
}

// systemd's start of a `Type=notify` unit lasts until the agent says it is
// ready, at its scheduler's first pass, which can wait minutes for the
// keyring service, the network or a secret; a start past its limit hung
// (decision 201). launchd has no readiness.
#[then(
    expr = "the service manager waits {int} minutes for the agent to say it is ready, on Linux alone"
)]
fn manager_waits_for_ready(agent: &mut Agent, minutes: u64) {
    let text = service_text(agent);
    if cfg!(target_os = "linux") {
        assert_eq!(
            unit_setting(&text, "Type").as_deref(),
            Some("notify"),
            "{text}"
        );
        assert_eq!(
            unit_setting(&text, "NotifyAccess").as_deref(),
            Some("main"),
            "{text}"
        );
        assert_eq!(
            unit_setting(&text, "TimeoutStartSec"),
            Some(format!("{minutes}min")),
            "{text}"
        );
    } else {
        assert!(!text.contains("Type=notify"), "{text}");
    }
}

// systemd stops the agent, in order, and starts it again once it hasn't
// fed the watchdog for that long; launchd has no watchdog (decision 201).
#[then(
    expr = "the service manager restarts the service, on Linux alone, once its watchdog goes {int} seconds unfed"
)]
fn manager_restarts_unfed(agent: &mut Agent, seconds: u64) {
    let text = service_text(agent);
    if cfg!(target_os = "linux") {
        assert_eq!(
            unit_setting(&text, "WatchdogSec"),
            Some(seconds.to_string()),
            "{text}"
        );
        assert_eq!(
            unit_setting(&text, "WatchdogSignal").as_deref(),
            Some("SIGTERM"),
            "{text}"
        );
        assert_eq!(
            unit_setting(&text, "Restart").as_deref(),
            Some("always"),
            "{text}"
        );
    } else {
        assert!(!text.contains("Watchdog"), "{text}");
    }
}

#[then(expr = "the service file never shows {string}")]
fn file_never_shows(agent: &mut Agent, text: String) {
    assert!(!service_text(agent).contains(&text));
}

#[then(expr = "the service manager never saw {string}")]
fn manager_never_saw(agent: &mut Agent, text: String) {
    let calls = managers(agent).calls();
    assert!(!calls.is_empty(), "the service manager was asked nothing");
    assert!(!calls.contains(&text), "{calls}");
}

#[then("the service keeps rustic's cache in a private folder")]
fn cache_is_private(agent: &mut Agent) {
    let text = service_text(agent);
    if cfg!(target_os = "macos") {
        // The agent's own cache folder, which it makes private (decision
        // 59): the plist moves it nowhere.
        assert!(!text.contains("EnvironmentVariables"), "{text}");
    } else {
        for line in [
            "CacheDirectory=ladderback\n",
            "CacheDirectoryMode=0700\n",
            "Environment=LADDERBACK_CACHE_DIR=%C/ladderback\n",
        ] {
            assert!(text.contains(line), "the unit lacks {line:?}:\n{text}");
        }
    }
}

#[then(expr = "the service manager waits {int} seconds for the service to stop before it kills it")]
fn manager_waits_to_kill(agent: &mut Agent, seconds: u64) {
    let text = service_text(agent);
    let wanted = if cfg!(target_os = "macos") {
        format!("<key>ExitTimeOut</key>\n\t<integer>{seconds}</integer>\n")
    } else {
        format!("\nTimeoutStopSec={seconds}\n")
    };
    assert!(
        text.contains(&wanted),
        "the service file lacks {wanted:?}:\n{text}"
    );
    // A watchdog's stop is limited by `TimeoutAbortSec`, which a user's
    // `DefaultTimeoutAbortSec=` would set shorter if the unit didn't
    // (decision 201).
    if cfg!(target_os = "linux") {
        assert_eq!(
            unit_setting(&text, "TimeoutAbortSec"),
            Some(seconds.to_string()),
            "{text}"
        );
    }
}

// Any exit the manager didn't ask for is followed by a start (#1035), and
// systemd marks the unit failed after a status other than 0 unless
// `SuccessExitStatus=` names it.
#[then(expr = "the service manager starts the service again when it exits with status {int}")]
fn manager_restarts_on(agent: &mut Agent, status: u8) {
    starts_again_after(agent, status);
    if cfg!(target_os = "linux") {
        let text = service_text(agent);
        let wanted = format!("\nSuccessExitStatus={status}\n");
        assert!(
            text.contains(&wanted),
            "the service file lacks {wanted:?}:\n{text}"
        );
    }
}

#[then("the service manager was asked nothing")]
fn manager_asked_nothing(agent: &mut Agent) {
    let since = &managers(agent).commands()[agent.service.calls_before..];
    assert!(since.is_empty(), "{since:?}");
}

#[then(expr = "standard output says {string}")]
fn stdout_says(agent: &mut Agent, text: String) {
    let stdout = &ran(agent).stdout;
    assert!(
        stdout.contains(&text),
        "standard output {stdout:?} doesn't say {text:?}"
    );
}

#[then(expr = "standard output never says {string}")]
fn stdout_never_says(agent: &mut Agent, text: String) {
    let stdout = &ran(agent).stdout;
    assert!(
        !stdout.contains(&text),
        "standard output {stdout:?} says {text:?}"
    );
}

/// What the hint at lingering names, in every language.
const LINGER_HINT: &str = "loginctl enable-linger";

/// Why a lingering step checks nothing on macOS: a launchd agent runs while
/// its user is logged out without lingering, so nothing about it is said.
const NO_LINGERING: &str = "lingering is systemd's: a launchd install never says how to linger";

#[then("standard output says how to keep the service running while logged out")]
fn stdout_says_how_to_linger(agent: &mut Agent) {
    if cfg!(target_os = "macos") {
        testkit::skip!("{NO_LINGERING}");
    }
    let stdout = &ran(agent).stdout;
    assert!(
        stdout.contains(LINGER_HINT),
        "standard output {stdout:?} doesn't say {LINGER_HINT:?}"
    );
}

#[then("standard output never says how to linger")]
fn stdout_never_says_how_to_linger(agent: &mut Agent) {
    if cfg!(target_os = "macos") {
        testkit::skip!("{NO_LINGERING}");
    }
    let stdout = &ran(agent).stdout;
    assert!(
        !stdout.contains(LINGER_HINT),
        "standard output {stdout:?} says {LINGER_HINT:?}"
    );
}

/// Writes the configuration the scenario's `ladderback` reads: one
/// repository, whose password is where `password` says.
fn one_repository(agent: &Agent, password: &str) {
    let folder = agent.scratch().join("config");
    std::fs::create_dir_all(&folder).expect("the configuration folder");
    std::fs::write(
        folder.join("config.toml"),
        format!("schema = 1\n\n[repositories.nas]\nrepository = \"/srv/demo-repo\"\n{password}\n"),
    )
    .expect("the configuration is written");
}

#[given("a repository reads its password from the keyring")]
fn password_in_the_keyring(agent: &mut Agent) {
    one_repository(agent, "password-keyring = \"ladderback/nas\"");
}

#[given("a repository reads its password from a file")]
fn password_in_a_file(agent: &mut Agent) {
    one_repository(
        agent,
        "password-file = \"/home/demo/.config/ladderback/nas.password\"",
    );
}

/// What the note on a keyring password names, in every language: the
/// source it suggests instead.
const KEYRING_NOTE: &str = "password-file";

#[then(
    "standard output says, on Linux alone, that a password in the keyring can't be read before login"
)]
fn stdout_says_keyring_waits_for_login(agent: &mut Agent) {
    let stdout = &ran(agent).stdout;
    if cfg!(target_os = "macos") {
        assert!(
            !stdout.contains(KEYRING_NOTE),
            "a launchd agent runs only after login, yet standard output {stdout:?} says {KEYRING_NOTE:?}"
        );
    } else {
        assert!(
            stdout.contains(KEYRING_NOTE),
            "standard output {stdout:?} doesn't say {KEYRING_NOTE:?}"
        );
    }
}

#[then("standard output never says that a password in the keyring can't be read before login")]
fn stdout_never_says_keyring_waits_for_login(agent: &mut Agent) {
    let stdout = &ran(agent).stdout;
    assert!(
        !stdout.contains(KEYRING_NOTE),
        "standard output {stdout:?} says {KEYRING_NOTE:?}"
    );
}

/// The data folder the service runs on: the platform's, under the scenario's
/// home. The service file carries none of the shell's environment, so it is
/// never the one `LADDERBACK_DATA_DIR` names there
/// (`interop_steps::environment`).
fn service_data_folder(agent: &Agent) -> PathBuf {
    let home = agent.scratch().join("home");
    if cfg!(target_os = "macos") {
        home.join("Library/Application Support/ladderback")
    } else {
        home.join(".local/share/ladderback")
    }
}

/// Holds `folder` as a daemon does: the lock file names the test's own
/// process.
fn hold(agent: &mut Agent, folder: &std::path::Path) {
    std::fs::create_dir_all(folder).expect("the data folder");
    agent.service.holder = Some(DataDirLock::acquire(folder).expect("the data folder is free"));
}

#[given("another Ladderback holds the data folder")]
fn another_holds_the_data_folder(agent: &mut Agent) {
    let folder = service_data_folder(agent);
    hold(agent, &folder);
}

#[given("another Ladderback holds the data folder the shell names")]
fn another_holds_the_shells_data_folder(agent: &mut Agent) {
    let folder = agent.scratch().join("data");
    hold(agent, &folder);
}

#[given("the service's own process holds the data folder")]
fn the_service_holds_the_data_folder(agent: &mut Agent) {
    let folder = service_data_folder(agent);
    hold(agent, &folder);
    managers(agent).runs_as(NAME, std::process::id());
}

/// What `install-service` says of a data folder another Ladderback holds,
/// in every case.
const HELD_NOTE: &str = "is using the data folder";

#[then(
    "standard output names the process that holds the data folder and says to stop it for the service to take over"
)]
fn stdout_names_the_holder(agent: &mut Agent) {
    let stdout = &ran(agent).stdout;
    let named = format!(
        "another Ladderback, process {}, {HELD_NOTE}",
        std::process::id()
    );
    let stop = "stop that process for the service to take over";
    assert!(
        stdout.contains(&named) && stdout.contains(stop),
        "standard output {stdout:?} doesn't say {named:?} and {stop:?}"
    );
}

#[then("standard output never says that another Ladderback holds the data folder")]
fn stdout_never_names_a_holder(agent: &mut Agent) {
    let stdout = &ran(agent).stdout;
    assert!(
        !stdout.contains(HELD_NOTE),
        "standard output {stdout:?} says {HELD_NOTE:?}"
    );
}
