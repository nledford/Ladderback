//! The machine's terminal: `ladderback pair` with a token or a new address,
//! `ladderback hub-status`, and what the machine says and keeps.

use std::net::SocketAddr;

use app::ports::ThisMachine as _;
use cucumber::{given, then, when};
use platform::this_machine::SystemMachine;

use super::{Said, machine_root, on_machine, said, token};
use crate::{Agent, LADDERBACK, blocking};

pub(super) async fn pair(agent: &mut Agent, hostname: &str, address: &str) {
    let token = agent.pairing_terminal.token.clone().expect("a token");
    pair_pasting(agent, hostname, address, format!("{token}\n")).await;
}

async fn pair_pasting(agent: &mut Agent, hostname: &str, address: &str, pasted: String) {
    let said = on_machine(
        agent,
        &["pair", address, "--hostname", hostname, "--yes"],
        Some(pasted),
    )
    .await;
    agent.pairing_terminal.said = Some(said);
}

/// What `pair` asks at a terminal.
const ASKED: &str = "Pair? [y/N]";

/// What `pair` asks next, when the machine's configuration lets the hub run
/// commands by default.
const COMMANDS_ASKED: &str = "read their run logs? [Y/n]";

/// `ladderback pair` with the token on its standard input, a pipe, and no
/// `--yes`: nobody can answer its question.
#[when("the person gives the machine's terminal the token, with nobody there to answer")]
async fn pairs_unanswered(agent: &mut Agent) {
    let pasted = format!("{}\n", token(agent));
    let said = on_machine(agent, &["pair", "--hostname", "e2e-laptop"], Some(pasted)).await;
    agent.pairing_terminal.said = Some(said);
}

/// `ladderback pair` at a terminal: the token is pasted once echo is off,
/// as the prompt turns it off, and `answer` typed once it asks, since
/// turning echo on again drops what was typed before.
#[when(expr = "the person pastes the token at the machine's terminal and answers {string}")]
async fn pastes_and_answers(agent: &mut Agent, answer: String) {
    pastes_answering(agent, None, vec![(ASKED, answer)]).await;
}

#[when(
    expr = "the person pastes the token at the machine's terminal, answers {string}, and answers {string} to whether the hub may run its commands"
)]
async fn pastes_and_answers_both(agent: &mut Agent, answer: String, commands: String) {
    let address = agent.pairing_terminal.address.expect("a serving hub");
    let answers = vec![(ASKED, answer), (COMMANDS_ASKED, commands)];
    pastes_answering(agent, Some(address), answers).await;
}

/// `ladderback pair` at a terminal, with the hub's `address` when one is
/// given, each of `answers` typed once its question is asked, in order.
async fn pastes_answering(
    agent: &mut Agent,
    address: Option<SocketAddr>,
    answers: Vec<(&'static str, String)>,
) {
    use std::io::{Read as _, Write as _};
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    use nix::sys::termios::{LocalFlags, tcgetattr};

    let pty = match nix::pty::openpty(None, None) {
        Ok(pty) => pty,
        Err(error) => testkit::skip!("no pseudo-terminal can be opened here: {error}"),
    };
    let (root, pasted) = (machine_root(agent), token(agent).to_owned());
    let said = blocking(move || {
        let mut command = Command::new(LADDERBACK);
        testkit::daemon::isolate(&mut command, &root);
        command
            .args(["pair", "--hostname", "e2e-laptop"])
            .args(address.map(|address| format!("http://{address}")))
            .stdin(Stdio::from(
                pty.slave.try_clone().expect("the terminal's other end"),
            ))
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .env("LC_ALL", "C")
            .env_remove("LANGUAGE");
        let child = testkit::children::Owned::spawn(&mut command).expect("ladderback runs");
        let mut stderr = child.take_stderr().expect("its errors");
        let (sent, heard) = std::sync::mpsc::channel::<Vec<u8>>();
        std::thread::spawn(move || {
            let mut chunk = [0_u8; 256];
            while let Ok(read) = stderr.read(&mut chunk) {
                let Some(bytes) = chunk.get(..read).filter(|bytes| !bytes.is_empty()) else {
                    break;
                };
                if sent.send(bytes.to_vec()).is_err() {
                    break;
                }
            }
        });
        let bound = Duration::from_secs(7);
        let began = Instant::now();
        let mut screen = std::fs::File::from(pty.master);
        while tcgetattr(&pty.slave)
            .expect("the terminal's settings")
            .local_flags
            .contains(LocalFlags::ECHO)
        {
            assert!(began.elapsed() < bound, "pair never asked for the token");
            std::thread::sleep(Duration::from_millis(20));
        }
        screen
            .write_all(format!("{pasted}\n").as_bytes())
            .expect("the token is pasted");
        // Read until it ends, which closes its standard error.
        let mut shown = Vec::new();
        let mut answers = answers.into_iter().peekable();
        loop {
            match heard.recv_timeout(bound.saturating_sub(began.elapsed())) {
                Ok(bytes) => shown.extend(bytes),
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                Err(error) => panic!(
                    "pair didn't end within {bound:?} ({error}): {}",
                    String::from_utf8_lossy(&shown)
                ),
            }
            if let Some((_, answer)) =
                answers.next_if(|(question, _)| String::from_utf8_lossy(&shown).contains(question))
            {
                screen
                    .write_all(format!("{answer}\n").as_bytes())
                    .expect("the answer is typed");
            }
        }
        let status = loop {
            if let Some(status) = child.try_wait().expect("its status") {
                break status;
            }
            assert!(began.elapsed() < bound, "pair didn't end within {bound:?}");
            std::thread::sleep(Duration::from_millis(20));
        };
        Said {
            success: status.success(),
            stdout: String::new(),
            stderr: String::from_utf8_lossy(&shown).into_owned(),
        }
    })
    .await;
    agent.pairing_terminal.said = Some(said);
}

/// `ladderback pair <address>` on the paired machine, with nothing on its
/// standard input: no token.
async fn give_address(agent: &mut Agent, address: SocketAddr) {
    let said = on_machine(agent, &["pair", &format!("https://{address}")], None).await;
    agent.pairing_terminal.said = Some(said);
}

#[when("the person gives the machine the hub's new address from its terminal")]
async fn gives_new_address(agent: &mut Agent) {
    let address = agent.pairing_terminal.address.expect("a serving hub");
    give_address(agent, address).await;
}

#[when("the person gives the machine the hub's address again from its terminal")]
async fn gives_address_again(agent: &mut Agent) {
    let address = agent.pairing_terminal.address.expect("a serving hub");
    let said = on_machine(agent, &["pair", &format!("http://{address}")], None).await;
    assert!(said.success, "{said:?}");
    agent.pairing_terminal.said = Some(said);
}

#[when(expr = "the person gives the machine the hub's address again with {string}")]
async fn gives_address_again_with(agent: &mut Agent, option: String) {
    let address = agent.pairing_terminal.address.expect("a serving hub");
    let said = on_machine(
        agent,
        &["pair", &format!("http://{address}"), &option],
        None,
    )
    .await;
    agent.pairing_terminal.said = Some(said);
}

#[when("the person gives the machine the other hub's address from its terminal")]
async fn gives_other_address(agent: &mut Agent) {
    let address = agent
        .pairing_terminal
        .other_address
        .expect("another serving hub");
    give_address(agent, address).await;
}

#[then("the machine says it keeps the hub's new address")]
fn says_address_kept(agent: &mut Agent) {
    let address = agent.pairing_terminal.address.expect("a serving hub");
    let said = said(agent);
    assert!(said.success, "{said:?}");
    let connected = format!("pinned at https://{address}");
    for expected in [connected.as_str(), "reaches it there from now on"] {
        assert!(said.stderr.contains(expected), "{expected}: {said:?}");
    }
}

#[then("the machine says it kept the hub addresses it had")]
fn says_addresses_unchanged(agent: &mut Agent) {
    let said = said(agent);
    assert!(!said.success, "{said:?}");
    assert!(
        said.stderr.contains("kept the hub addresses it had"),
        "{said:?}"
    );
}

#[when(expr = "a machine named {string} pairs with the token from its terminal")]
async fn machine_pairs(agent: &mut Agent, hostname: String) {
    let address = agent.pairing_terminal.address.expect("a serving hub");
    pair(agent, &hostname, &format!("http://{address}")).await;
}

#[when(
    expr = "a machine named {string} pairs with the token at the hub's https address from its terminal"
)]
async fn machine_pairs_over_tls(agent: &mut Agent, hostname: String) {
    let address = agent.pairing_terminal.address.expect("a serving hub");
    pair(agent, &hostname, &format!("https://{address}")).await;
}

#[when(
    expr = "a machine named {string} pairs with the token at the other hub's https address from its terminal"
)]
async fn machine_pairs_with_other(agent: &mut Agent, hostname: String) {
    let address = agent
        .pairing_terminal
        .other_address
        .expect("another serving hub");
    pair(agent, &hostname, &format!("https://{address}")).await;
}

#[when(
    expr = "a machine named {string} pairs with the token from its terminal without letting the hub run its commands"
)]
async fn machine_pairs_without_commands(agent: &mut Agent, hostname: String) {
    pairs_saying(agent, &hostname, "--hub-commands=false").await;
}

#[given(
    expr = "a machine named {string} paired with the token from its terminal without letting the hub run its commands"
)]
async fn machine_paired_without_commands_before(agent: &mut Agent, hostname: String) {
    machine_pairs_without_commands(agent, hostname).await;
    let said = said(agent);
    assert!(said.success, "{said:?}");
}

/// Pairs the machine named `hostname`, `hub_commands` saying whether the
/// hub may run its commands.
async fn pairs_saying(agent: &mut Agent, hostname: &str, hub_commands: &str) {
    let address = agent.pairing_terminal.address.expect("a serving hub");
    let token = agent.pairing_terminal.token.clone().expect("a token");
    let said = on_machine(
        agent,
        &[
            "pair",
            &format!("http://{address}"),
            "--hostname",
            hostname,
            "--yes",
            hub_commands,
        ],
        Some(format!("{token}\n")),
    )
    .await;
    agent.pairing_terminal.said = Some(said);
}

#[when(
    expr = "a machine named {string} pairs with the token from its terminal and lets the hub run its commands"
)]
async fn machine_pairs_with_commands(agent: &mut Agent, hostname: String) {
    pairs_saying(agent, &hostname, "--hub-commands").await;
}

#[when(
    "the machine pairs again with the token from its terminal and lets the hub run its commands"
)]
async fn machine_pairs_again_with_commands(agent: &mut Agent) {
    let pasted = format!("{}\n", token(agent));
    let said = on_machine(agent, &["pair", "--yes", "--hub-commands"], Some(pasted)).await;
    agent.pairing_terminal.said = Some(said);
}

#[then("the machine's terminal says it refuses the hub's commands")]
fn says_it_refuses_commands(agent: &mut Agent) {
    says(agent, "This machine refuses the hub's commands.");
}

#[then("the machine's terminal says the hub can run its commands, and how to prevent it")]
fn says_the_hub_can_command(agent: &mut Agent) {
    says(
        agent,
        "While this machine is approved on the hub, the hub can run and cancel its backups and \
         read their run logs. To prevent that, pair with --hub-commands=false.",
    );
}

#[then("the machine's terminal says it paired but kept no consent to the hub's commands")]
fn says_consent_not_kept(agent: &mut Agent) {
    says(
        agent,
        "This machine paired, but its hub-pin file has no room to keep that the hub can run and \
         cancel its backups and read their run logs, so this machine refuses the hub's commands.",
    );
}

#[then("the machine's terminal says it refuses the hub's commands now")]
fn says_it_refuses_commands_now(agent: &mut Agent) {
    says(agent, "This machine now refuses the hub's commands.");
}

#[then("the machine's terminal says the hub can run its commands now")]
fn says_the_hub_can_command_now(agent: &mut Agent) {
    says(
        agent,
        "While this machine is approved on the hub, the hub can now run and cancel its backups \
         and read their run logs.",
    );
}

#[then("the machine's terminal fails, saying what the hub can do is as it was")]
fn says_commands_not_kept(agent: &mut Agent) {
    let said = said(agent);
    assert!(!said.success, "{said:?}");
    let expected = "What the hub can do on this machine is as it was.";
    assert!(said.stderr.contains(expected), "{said:?}");
}

#[then(
    "the machine's terminal says its hub-pin has no room to keep that the hub can run its commands"
)]
fn says_no_room(agent: &mut Agent) {
    let said = said(agent);
    let expected = "This machine's hub-pin file has no room to keep that the hub can run and \
                    cancel its backups and read their run logs.";
    assert!(said.stderr.contains(expected), "{said:?}");
}

/// Checks that the machine's command succeeded and said `expected`.
fn says(agent: &Agent, expected: &str) {
    let said = said(agent);
    assert!(said.success, "{said:?}");
    assert!(said.stderr.contains(expected), "{expected}: {said:?}");
}

fn machine_pin_path(agent: &Agent) -> std::path::PathBuf {
    testkit::daemon::data_dir(&machine_root(agent)).join("hub-pin")
}

fn machine_pin(agent: &Agent) -> String {
    let path = machine_pin_path(agent);
    std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

#[given("the machine's key file is lost")]
fn machine_key_lost(agent: &mut Agent) {
    let key = testkit::daemon::data_dir(&machine_root(agent)).join("machine-key");
    std::fs::remove_file(key).expect("the machine's key file was there");
}

/// Fills the machine's pin with names this build doesn't know, which it
/// keeps, to the most bytes of a pin it reads.
#[given("the machine's hub-pin has no room left")]
fn pin_filled(agent: &mut Agent) {
    let mut pin = machine_pin(agent);
    let mut number = 0;
    loop {
        let line = format!("x{number:07} = 1\n");
        if pin.len() + line.len() > domain::fleet::MAX_PIN_BYTES {
            break;
        }
        pin.push_str(&line);
        number += 1;
    }
    std::fs::write(machine_pin_path(agent), pin).expect("the machine's hub-pin is written");
}

#[then("the machine's hub-pin holds no consent to its hub's commands")]
fn pin_holds_no_consent(agent: &mut Agent) {
    let said = said(agent);
    assert!(said.success, "{said:?}");
    let pin = machine_pin(agent);
    assert!(
        !pin.lines()
            .any(|line| line.trim_start().starts_with("consent =")),
        "{pin}"
    );
}

#[then("the machine's hub-pin holds consent to its hub's commands, bound to its hub's key")]
fn pin_holds_consent(agent: &mut Agent) {
    let pin = machine_pin(agent);
    let hub_key = pin
        .lines()
        .find_map(|line| line.strip_prefix("hub-key = "))
        .unwrap_or_else(|| panic!("a hub key: {pin}"));
    let key = domain::fleet::PublicKey::from_hex(hub_key).expect("the hub key reads");
    let expected = format!(
        "consent = {}",
        domain::fleet::Fingerprint::of_key(&key).full_hex()
    );
    assert!(
        pin.lines().any(|line| line == expected),
        "{expected}: {pin}"
    );
}

#[given(expr = "a machine named {string} paired with the token from its terminal")]
async fn machine_paired_before(agent: &mut Agent, hostname: String) {
    machine_pairs(agent, hostname).await;
    let said = said(agent);
    assert!(said.success, "{said:?}");
    let key = said
        .stderr
        .split("This machine's key: ")
        .nth(1)
        .and_then(|rest| rest.split(". ").next())
        .unwrap_or_else(|| panic!("the machine showed its key: {said:?}"))
        .to_owned();
    agent.pairing_terminal.machine_key = Some(key);
}

#[when(
    expr = "a machine named {string} in the time zone {string} pairs with the token from its terminal"
)]
async fn machine_in_zone_pairs(agent: &mut Agent, hostname: String, zone: String) {
    agent.pairing_terminal.machine_zone = Some(zone);
    machine_pairs(agent, hostname).await;
    let said = said(agent);
    assert!(said.success, "{said:?}");
}

#[given(
    expr = "a machine named {string} in the time zone {string} paired with the token from its terminal"
)]
async fn machine_in_zone_paired_before(agent: &mut Agent, hostname: String, zone: String) {
    agent.pairing_terminal.machine_zone = Some(zone);
    machine_paired_before(agent, hostname).await;
}

#[then("the machine says the hub approved it")]
fn says_approved(agent: &mut Agent) {
    let said = said(agent);
    assert!(said.success, "{said:?}");
    assert!(
        said.stderr
            .contains("Connected. The hub approved this machine."),
        "{said:?}"
    );
}

#[given(
    expr = "a machine named {string} paired with the token at the hub's https address from its terminal"
)]
async fn machine_paired_over_tls_before(agent: &mut Agent, hostname: String) {
    machine_pairs_over_tls(agent, hostname).await;
    let said = said(agent);
    assert!(said.success, "{said:?}");
}

#[then("the machine read a token pinned to the hub's own certificate")]
fn read_pinned(agent: &mut Agent) {
    let said = said(agent);
    assert!(
        said.stderr
            .contains("its certificate is pinned by the token"),
        "{said:?}"
    );
}

#[then("the machine read a token for an address that isn't encrypted, naming no certificate")]
fn read_plain(agent: &mut Agent) {
    let said = said(agent);
    assert!(
        said.stderr.contains("The address isn't encrypted"),
        "{said:?}"
    );
    assert!(!said.stderr.contains("certificate"), "{said:?}");
}

#[when("the machine checks its link to the hub from its terminal")]
async fn machine_checks(agent: &mut Agent) {
    let said = on_machine(agent, &["hub-status"], None).await;
    agent.pairing_terminal.said = Some(said);
}

#[when(
    expr = "the machine, now in the time zone {string}, checks its link to the hub from its terminal"
)]
async fn moved_machine_checks(agent: &mut Agent, zone: String) {
    agent.pairing_terminal.machine_zone = Some(zone);
    machine_checks(agent).await;
    let said = said(agent);
    assert!(said.success, "{said:?}");
}

#[when(expr = "a machine pairs with the token at the address {string} from its terminal")]
async fn machine_pairs_at(agent: &mut Agent, address: String) {
    pair(agent, "e2e-laptop", &address).await;
}

#[when(
    expr = "a machine named {string} pairs with the token pasted across two lines from its terminal"
)]
async fn machine_pairs_wrapped(agent: &mut Agent, hostname: String) {
    let address = agent.pairing_terminal.address.expect("a serving hub");
    let token = agent.pairing_terminal.token.clone().expect("a token");
    let (first, second) = token.split_at(token.len() / 2);
    let pasted = format!("{first}\n{second}\n");
    pair_pasting(agent, &hostname, &format!("http://{address}"), pasted).await;
}

#[then("the machine is paired and waits for approval")]
fn machine_paired(agent: &mut Agent) {
    let said = said(agent);
    assert!(said.success, "{said:?}");
    assert!(
        said.stderr.contains("The hub holds this machine pending"),
        "{said:?}"
    );
}

#[then(regex = r"^the machine is refused because (.+)$")]
fn machine_refused(agent: &mut Agent, reason: String) {
    let expected = match reason.as_str() {
        "the hub took another computer as it first" => {
            // A computer that gives no identifier tells the hub nothing,
            // and is taken as before (decision 144).
            let data_dir = testkit::daemon::data_dir(&machine_root(agent));
            if SystemMachine::in_data_dir(&data_dir).identifier().is_err() {
                testkit::skip!(
                    "this computer gives no machine identifier, so the hub can't tell it from another"
                );
            }
            "took another computer as this machine first"
        }
        "the token was revoked" => "This token was canceled on the hub",
        "the address would show the token to the network" => "shows the token to the network",
        "the hub's certificate isn't the one the token names" => {
            "showed a certificate that isn't the one its token names"
        }
        "the hub can't be reached" => "couldn't reach the hub at",
        other => panic!("no refusal is named {other:?}"),
    };
    let said = said(agent);
    assert!(!said.success, "{said:?}");
    assert!(said.stderr.contains(expected), "{said:?}");
}

#[then("the machine says the hub holds it waiting for approval")]
fn says_pending(agent: &mut Agent) {
    let said = said(agent);
    assert!(said.success, "{said:?}");
    assert!(
        said.stderr
            .contains("The hub holds this machine waiting for approval"),
        "{said:?}"
    );
}

#[then("the machine says it isn't paired with a hub")]
fn says_not_paired(agent: &mut Agent) {
    let said = said(agent);
    assert!(!said.success, "{said:?}");
    assert!(said.stderr.contains("isn't paired with a hub"), "{said:?}");
}

/// A command that only checks writes nothing, not even the agent ID a
/// machine gets when it first pairs or serves.
#[then("the machine's data folder holds nothing")]
fn data_folder_empty(agent: &mut Agent) {
    let data = testkit::daemon::data_dir(&machine_root(agent));
    let held: Vec<_> = match std::fs::read_dir(&data) {
        Ok(entries) => entries.map(|entry| entry.unwrap().file_name()).collect(),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => vec![],
        Err(error) => panic!("{}: {error}", data.display()),
    };
    assert!(held.is_empty(), "{held:?}");
}

#[then(expr = "the machine says the hub holds it under the hostname {string}, not {string}")]
fn says_held_hostname(agent: &mut Agent, held: String, asked: String) {
    let said = said(agent);
    assert!(said.success, "{said:?}");
    let expected = format!("under the hostname {held} and not {asked}");
    assert!(said.stderr.contains(&expected), "{expected}: {said:?}");
}

#[then(
    expr = "the machine says the hub approved it already, under the hostname {string}, not {string}"
)]
fn says_approved_held(agent: &mut Agent, held: String, asked: String) {
    let said = said(agent);
    assert!(said.success, "{said:?}");
    for expected in [
        "The hub approved this machine already".to_owned(),
        format!("under the hostname {held} and not {asked}"),
    ] {
        assert!(said.stderr.contains(&expected), "{expected}: {said:?}");
    }
    assert!(!said.stderr.contains("pending"), "{said:?}");
}

#[given("the machine lost the hub's reply, so it holds no pin")]
fn machine_holds_no_pin(agent: &mut Agent) {
    let pin = testkit::daemon::data_dir(&machine_root(agent)).join("hub-pin");
    std::fs::remove_file(&pin).unwrap_or_else(|error| panic!("{}: {error}", pin.display()));
}

const PHOTOS_ID: &str = "0101010101010101010101010101010101010101010101010101010101010101";

#[given(
    expr = "the machine's config.toml asks to maintain {string} itself and leaves {string} out"
)]
fn machine_config_summary(agent: &mut Agent, photos: String, spare: String) {
    let folder = testkit::daemon::config_dir(&machine_root(agent));
    std::fs::create_dir_all(&folder).expect("the machine's config folder");
    std::fs::write(
        folder.join("config.toml"),
        format!(
            "schema = 1\n\n[repositories.{photos}]\nrepository = \"/srv/{photos}\"\n\
             repository-id = \"{PHOTOS_ID}\"\npassword-env = \"DEMO_PASSWORD\"\n\
             maintenance = \"local\"\n\n[repositories.{spare}]\nrepository = \"/srv/{spare}\"\n\
             password-env = \"DEMO_PASSWORD\"\n"
        ),
    )
    .expect("the machine's config.toml");
}

#[then(
    expr = "the terminal says maintenance of {string} waits for the hub's grant, {string} is left out, and the machine asks first whether the hub may run its commands"
)]
fn says_summary(agent: &mut Agent, photos: String, spare: String) {
    let said = said(agent);
    assert!(said.success, "{said:?}");
    for expected in [
        "When it last connected, the machine said what pairing changes on it:".to_owned(),
        format!(
            "Maintenance of {photos} from the machine is paused until this hub grants it. \
             Once the machine is approved, the hub can grant it for each repository its report \
             names."
        ),
        format!(
            "The machine leaves {spare} out of its report to this hub. The hub grants no \
             maintenance of a repository while it is left out."
        ),
        "The machine asks first whether this hub may run and cancel backups on it and read their \
         run logs."
            .to_owned(),
    ] {
        assert!(said.stderr.contains(&expected), "{expected}: {said:?}");
    }
}

#[then(
    expr = "before it asks, the machine's terminal says it maintains {string} only while the hub grants it, {string} is left out, and the person chooses next whether the hub may run its commands"
)]
fn says_own_summary(agent: &mut Agent, photos: String, spare: String) {
    let said = said(agent);
    let (before, _) = said
        .stderr
        .split_once(ASKED)
        .unwrap_or_else(|| panic!("the machine's terminal asked: {said:?}"));
    for expected in [
        format!(
            "Once paired, this machine maintains {photos} only while the hub grants it, which \
             the hub does only for a machine a person approved there and a repository this \
             machine's report names."
        ),
        format!(
            "This machine leaves {spare} out of its report to the hub. The hub grants no \
             maintenance of a repository while it is left out."
        ),
        "Once you confirm the pairing, you choose whether the hub can run and cancel this \
         machine's backups and read their run logs while this machine is approved there."
            .to_owned(),
    ] {
        assert!(before.contains(&expected), "{expected}: {said:?}");
    }
}

#[then("the machine's terminal says nothing was sent")]
fn says_nothing_sent(agent: &mut Agent) {
    let said = said(agent);
    assert!(!said.success, "{said:?}");
    assert!(
        said.stderr.contains("Not paired: nothing was sent."),
        "{said:?}"
    );
}

/// With nobody to answer, a `pair` that comes to its question says there is
/// no terminal to ask on.
#[then("the machine's terminal neither said what pairing changes nor asked")]
fn neither_told_nor_asked(agent: &mut Agent) {
    let said = said(agent);
    for unwanted in ["out of its report", ASKED, "No terminal to ask on"] {
        assert!(!said.stderr.contains(unwanted), "{unwanted}: {said:?}");
    }
}

#[then("the terminal says the machine hasn't said what pairing changes on it")]
fn says_summary_unknown(agent: &mut Agent) {
    let said = said(agent);
    assert!(said.success, "{said:?}");
    assert!(
        said.stderr
            .contains("The machine hasn't said what pairing changes on it."),
        "{said:?}"
    );
}

#[given(expr = "the machine's config.toml names it {string}")]
fn machine_config_names_it(agent: &mut Agent, hostname: String) {
    let folder = testkit::daemon::config_dir(&machine_root(agent));
    std::fs::create_dir_all(&folder).expect("the machine's config folder");
    std::fs::write(
        folder.join("config.toml"),
        format!("schema = 1\n\n[agent]\nhostname = \"{hostname}\"\n"),
    )
    .expect("the machine's config.toml");
}

#[given("the machine's config.toml turns the hub's commands off")]
fn config_commands_off(agent: &mut Agent) {
    let folder = testkit::daemon::config_dir(&machine_root(agent));
    std::fs::create_dir_all(&folder).expect("the machine's config folder");
    std::fs::write(
        folder.join("config.toml"),
        "schema = 1\n\n[agent]\nallow-hub-commands = false\n",
    )
    .expect("the machine's config.toml");
}

#[given("the machine paired with the token from its terminal with no --hostname")]
async fn machine_paired_unnamed(agent: &mut Agent) {
    let address = agent.pairing_terminal.address.expect("a serving hub");
    let token = agent.pairing_terminal.token.clone().expect("a token");
    let said = on_machine(
        agent,
        &["pair", &format!("http://{address}"), "--yes"],
        Some(format!("{token}\n")),
    )
    .await;
    assert!(said.success, "{said:?}");
    agent.pairing_terminal.said = Some(said);
}
