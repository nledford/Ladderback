//! Steps for `features/fleet/pairing_from_a_terminal.feature`,
//! `features/fleet/approving_from_a_terminal.feature`,
//! `features/fleet/hub_status_from_a_terminal.feature`, the `@e2e`
//! scenarios of `features/fleet/approving_on_the_hubs_page.feature`,
//! `features/fleet/following_the_hub.feature` and
//! `features/fleet/staying_connected.feature` and the terminal scenarios of
//! `features/fleet/machine_zone.feature`: the hub's
//! `ladderback pairing-token`, `ladderback serve --hub` and the routes its
//! page approves through, and a machine's `ladderback pair`,
//! `ladderback hub-status` and `ladderback serve`, each a real process on
//! folders of its own, and the scenarios of
//! `features/fleet/hub_keys_at_start.feature`,
//! `features/fleet/hub_mode.feature` and
//! `features/fleet/hub_commands_e2e.feature`, and the `@e2e` scenarios of
//! `features/fleet/pairing_from_the_machines_page.feature`,
//! `features/fleet/recovery_kit.feature` and
//! `features/fleet/one_hub_per_machine.feature`, and
//! `features/fleet/claim_rejected.feature`, and the forked recovery of
//! `features/fleet/hub_recovery.feature`, and the `@e2e` scenarios of
//! `features/fleet/old_hub_gone.feature`.

use std::io::Write as _;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use testkit::children::Owned;

use super::{Agent, LADDERBACK, blocking};

mod attempt;
mod build_refused;
mod claim_rejected;
mod deleting;
mod forked_recovery;
mod hub;
mod hub_commands;
mod hub_mode;
mod hub_page;
mod hub_reads;
mod hub_recover;
mod hub_terminal;
mod leaving;
mod machine_page;
mod machine_terminal;
mod new_tls_key;
mod old_hub_gone;
mod one_hub;
mod recovery_hold;
mod recovery_kit;
mod refused;
mod reports_in_pages;
mod staying_connected;

/// What the scenarios keep between steps.
#[derive(Debug, Default)]
pub struct PairingTerminal {
    /// The ID the hub's terminal named the token by when it made it.
    token_id: Option<String>,
    token: Option<String>,
    /// The hub's daemon, ended when the scenario ends or a step stops it.
    hub: Option<Owned>,
    address: Option<SocketAddr>,
    /// Ports reserved outside the ephemeral range for hubs that restart.
    restartable_ports: Vec<hub::RestartablePort>,
    /// What the hub's daemon wrote to its standard error, its log among it.
    hub_log: Option<PathBuf>,
    /// Another hub's daemon, on folders of its own, and its address.
    other_hub: Option<Owned>,
    other_address: Option<SocketAddr>,
    /// The key fingerprint the machine showed when it paired.
    machine_key: Option<String>,
    /// The address, at the hub's name, the machine paired at, and the
    /// certificate key the hub serves once rebuilt (decision 186).
    named: new_tls_key::Named,
    /// The hub key's fingerprint the hub's terminal printed with its token.
    hub_key: Option<String>,
    /// The time zone the machine's commands run in, through `TZ`; this
    /// computer's when none.
    machine_zone: Option<String>,
    /// The time zone the hub's terminal commands run in, through `TZ`; this
    /// computer's when none.
    hub_zone: Option<String>,
    said: Option<Said>,
    /// The status and body of the hub's answer to the page's last request.
    page_answer: Option<(u16, String)>,
    /// The machine ID the hub's page listed the machine under before the
    /// hub was rebuilt on an empty data folder.
    listed_id: Option<String>,
    /// What a hub that didn't start said before it ended.
    refused_start: Option<String>,
    /// The machine's daemon, ended when the scenario ends or a step stops
    /// it.
    machine: Option<Owned>,
    /// The address the machine's daemon serves its own page on.
    machine_address: Option<SocketAddr>,
    /// What the machine's daemon wrote to its standard error, its log among
    /// it.
    machine_log: Option<PathBuf>,
    /// The session cookie (`name=value`) and CSRF token a sign-in on the
    /// hub's page kept, which the page's later requests carry.
    session: Option<(String, String)>,
    /// What the hub's `config.toml` says in its `[serve]` table.
    serve_table: hub_mode::ServeTable,
    /// The key fingerprint of the hub the machine paired with before it
    /// was lost.
    lost_hub_key: Option<String>,
    /// When the machine's last `unpair` started and when it ended.
    unpaired: Option<(domain::Timestamp, domain::Timestamp)>,
    /// The file `ladderback recovery-kit --out` wrote the kit to.
    kit_file: Option<PathBuf>,
    /// How each `ladderback recovery-kit` the scenario ran was run.
    kit_runs: Vec<recovery_kit::Ran>,
    /// The hub's recovery seed as the kit shows it and in hex, read before
    /// a confirmation deletes it.
    kit_seed: Option<(String, String)>,
    /// The hub's key files before `ladderback hub-recover` ran.
    keys_before: Option<hub_recover::Keys>,
    /// A recovery seed that isn't the hub's, as the kit shows it and in hex.
    given_seed: Option<(String, String)>,
    /// The recovery seed `ladderback hub-recover` made, as the kit shows it
    /// and in hex.
    new_seed: Option<(String, String)>,
    /// When the scenario wrote the hub's recovery hold, before the hub
    /// started.
    hold_written: Option<std::time::Instant>,
    /// The reason the hub closed the last raw sync connection with.
    refused_close: Option<String>,
    /// The stand-in at the hub's old address that relays the machine's
    /// connections to the hub.
    stand_in: Option<build_refused::StandIn>,
    /// The machine's data folder, held as another Ladderback would hold it.
    folder_held: Option<platform::data_dir_lock::DataDirLock>,
    /// The deletion hold the runner holds for a prune's worker that
    /// outlived its daemon, let go of when the worker ends.
    worker_hold: Option<std::fs::File>,
}

/// What a command said, and whether it succeeded.
#[derive(Debug)]
struct Said {
    success: bool,
    stdout: String,
    stderr: String,
}

fn hub_root(agent: &Agent) -> PathBuf {
    agent.scratch().join("hub")
}

/// The folders of the machine the scenario pairs.
pub(super) fn machine_root(agent: &Agent) -> PathBuf {
    agent.scratch().join("machine")
}

/// The pairing token the hub's terminal made last.
pub(super) fn token(agent: &Agent) -> &str {
    agent.pairing_terminal.token.as_deref().expect("a token")
}

/// The address the hub serves on.
pub(super) fn hub_address(agent: &Agent) -> SocketAddr {
    agent.pairing_terminal.address.expect("a serving hub")
}

fn other_hub_root(agent: &Agent) -> PathBuf {
    agent.scratch().join("other-hub")
}

/// Runs `ladderback args` on the folders under `root`, in English, with
/// `stdin` as its standard input, on a blocking thread: see [`blocking`].
async fn ladderback(root: PathBuf, args: &[&str], stdin: Option<String>) -> Said {
    let args: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
    blocking(move || run(&root, &args, stdin, None)).await
}

/// [`ladderback`] on the machine's folders, in the machine's time zone.
async fn on_machine(agent: &Agent, args: &[&str], stdin: Option<String>) -> Said {
    let (root, zone) = (
        machine_root(agent),
        agent.pairing_terminal.machine_zone.clone(),
    );
    let args: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
    blocking(move || run(&root, &args, stdin, zone.as_deref())).await
}

/// [`ladderback`] on the hub's folders, in the hub's terminal's time zone.
async fn on_hub(agent: &Agent, args: &[&str]) -> Said {
    let (root, zone) = (hub_root(agent), agent.pairing_terminal.hub_zone.clone());
    let args: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
    blocking(move || run(&root, &args, None, zone.as_deref())).await
}

fn run(root: &Path, args: &[String], stdin: Option<String>, zone: Option<&str>) -> Said {
    let mut command = Command::new(LADDERBACK);
    testkit::daemon::isolate(&mut command, root);
    if let Some(zone) = zone {
        command.env("TZ", zone);
    }
    command
        .args(args)
        .stdin(if stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .env("LC_ALL", "C")
        .env_remove("LANGUAGE");
    let mut child = command.spawn().expect("ladderback starts");
    if let Some(text) = stdin {
        child
            .stdin
            .take()
            .expect("a standard input")
            .write_all(text.as_bytes())
            .expect("the token is written");
    }
    let output = child.wait_with_output().expect("ladderback ends");
    Said {
        success: output.status.success(),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    }
}

fn said(agent: &Agent) -> &Said {
    agent.pairing_terminal.said.as_ref().expect("a command ran")
}

fn machine_key(agent: &Agent) -> &str {
    agent
        .pairing_terminal
        .machine_key
        .as_deref()
        .expect("the machine showed its key")
}

/// The hub key's fingerprint the hub's terminal printed with its token.
fn hub_key_printed(agent: &Agent) -> String {
    agent
        .pairing_terminal
        .hub_key
        .clone()
        .expect("the hub's terminal printed its key")
}
