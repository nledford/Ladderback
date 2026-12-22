//! The hub's daemon: `ladderback serve --hub` serving, stopping, restarting
//! and moving, the hub keys its first start makes, what its log says, and
//! what its store holds once it stops.

use std::fs::{DirBuilder, File, OpenOptions};
use std::net::{SocketAddr, TcpListener};
use std::os::unix::fs::{DirBuilderExt as _, MetadataExt as _, OpenOptionsExt as _};
use std::path::{Path, PathBuf};
#[cfg(target_os = "macos")]
use std::process::Command;
use std::sync::LazyLock;
use std::sync::atomic::{AtomicU32, Ordering};

use app::ports::AgentRegistry as _;
use cucumber::{given, then, when};
use domain::Timestamp;
use domain::fleet::{AgentStatus, MachineCheck, MachineFingerprint};
use nix::errno::Errno;
use nix::fcntl::{Flock, FlockArg, OFlag};
use nix::unistd::Uid;
use store::SqliteStore;
use testkit::children::Owned;

use super::hub_page::listed_machines;
use super::{hub_root, machine_key, other_hub_root, token};
use crate::locations_steps::level_of;
use crate::request_checks_steps::{Outcome, Request, exchange, start};
use crate::{Agent, blocking};

#[given("the hub is serving on loopback")]
#[when("the hub serves on loopback")]
pub(super) async fn hub_serving(agent: &mut Agent) {
    let reservation = restartable_port();
    let listen = reservation.address().to_string();
    let (child, address, log) = serve_hub(agent, hub_root(agent), &listen).await;
    agent.pairing_terminal.restartable_ports.push(reservation);
    agent.pairing_terminal.hub = Some(child);
    agent.pairing_terminal.address = Some(address);
    agent.pairing_terminal.hub_log = Some(log);
}

/// The preferred port range is below the host's ephemeral range, so neither a
/// `127.0.0.1:0` listener nor an outgoing connection can be handed a reserved
/// port. When a host configures a lower ephemeral range, [`restartable_range`]
/// chooses another unprivileged range outside it.
const PREFERRED_RESTARTABLE_PORTS: (u16, u16) = (20_000, 32_000);

/// The host's ephemeral port range. The test runner supports Linux and macOS;
/// keep the fallback for another host compiling the e2e harness.
fn ephemeral_port_range() -> (u16, u16) {
    #[cfg(target_os = "linux")]
    {
        let text = std::fs::read_to_string("/proc/sys/net/ipv4/ip_local_port_range")
            .expect("the Linux ephemeral port range");
        let mut values = text.split_whitespace().map(|value| {
            value
                .parse()
                .expect("the Linux ephemeral port range is numeric")
        });
        (
            values
                .next()
                .expect("the Linux ephemeral range has a first port"),
            values
                .next()
                .expect("the Linux ephemeral range has a last port"),
        )
    }
    #[cfg(target_os = "macos")]
    {
        let setting = |name| {
            let output = Command::new("/usr/sbin/sysctl")
                .args(["-n", name])
                .output()
                .expect("macOS sysctl");
            assert!(output.status.success(), "macOS sysctl {name} failed");
            String::from_utf8(output.stdout)
                .expect("macOS sysctl output")
                .trim()
                .parse()
                .expect("macOS ephemeral port range is numeric")
        };
        (
            setting("net.inet.ip.portrange.first"),
            setting("net.inet.ip.portrange.last"),
        )
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        (32_768, 60_999)
    }
}

/// A range outside the host's ephemeral ports, with no privileged ports,
/// worked out once per process.
static RESTARTABLE_RANGE: LazyLock<(u16, u16)> = LazyLock::new(restartable_range);

fn restartable_range() -> (u16, u16) {
    let (ephemeral_first, ephemeral_last) = ephemeral_port_range();
    assert!(
        ephemeral_first <= ephemeral_last,
        "the host's ephemeral port range is inverted"
    );
    let candidates = [
        (
            PREFERRED_RESTARTABLE_PORTS.0,
            PREFERRED_RESTARTABLE_PORTS
                .1
                .min(ephemeral_first.saturating_sub(1)),
        ),
        (1_024, ephemeral_first.saturating_sub(1)),
        (ephemeral_last.saturating_add(1).max(1_024), u16::MAX),
    ];
    candidates
        .into_iter()
        .find(|(first, last)| first <= last && u32::from(*last) - u32::from(*first) + 1 >= 1_024)
        .expect("the host has no unprivileged ports outside its ephemeral range")
}

/// A port the kernel won't hand to a `:0` listener or an outgoing connection,
/// held by a lock file until the scenario ends. The lock is shared between
/// e2e processes, so two runs don't choose the same explicit port either.
#[derive(Debug)]
pub(super) struct RestartablePort {
    address: SocketAddr,
    _lock: Flock<File>,
}

impl RestartablePort {
    pub(super) fn address(&self) -> SocketAddr {
        self.address
    }
}

/// A loopback port for a hub that may stop and serve again on it. Ports
/// outside the ephemeral range are never handed to `:0` listeners or outgoing
/// connections; the lock also coordinates explicit listeners across e2e
/// processes.
pub(super) fn restartable_port() -> RestartablePort {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let (first, last) = *RESTARTABLE_RANGE;
    let span = u32::from(last) - u32::from(first) + 1;
    let start = std::process::id() % span;
    let directory = lock_directory();

    for _ in 0..span {
        let port =
            u16::try_from(u32::from(first) + (start + NEXT.fetch_add(1, Ordering::Relaxed)) % span)
                .expect("the selected port is valid");
        let path = directory.join(format!("{port}.lock"));
        // The lock files stay empty and are never deleted, on purpose: a run
        // deleting one another run holds would let a third lock a new file of
        // the same name, and both would take the port. `O_NOFOLLOW` refuses a
        // symbolic link in a lock file's place.
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .mode(0o600)
            .custom_flags(OFlag::O_NOFOLLOW.bits())
            .open(&path)
            .unwrap_or_else(|error| panic!("opening {}: {error}", path.display()));
        let lock = match Flock::lock(lock, FlockArg::LockExclusiveNonblock) {
            Ok(lock) => lock,
            // Another run holds this port.
            Err((_, Errno::EWOULDBLOCK)) => continue,
            Err((_, error)) => panic!("locking {}: {error}", path.display()),
        };
        // A port something outside the e2e runs listens on is skipped.
        if TcpListener::bind(("127.0.0.1", port)).is_ok() {
            return RestartablePort {
                address: SocketAddr::from(([127, 0, 0, 1], port)),
                _lock: lock,
            };
        }
    }
    panic!("no free loopback port from {first} to {last}");
}

/// The folder of port lock files, private to the user running the tests: in
/// a shared temporary folder, another user could plant files or links in it.
fn lock_directory() -> PathBuf {
    let uid = Uid::current();
    let directory = std::env::temp_dir().join(format!("ladderback-e2e-port-locks-{uid}"));
    if let Err(error) = DirBuilder::new().mode(0o700).create(&directory)
        && error.kind() != std::io::ErrorKind::AlreadyExists
    {
        panic!("creating {}: {error}", directory.display());
    }
    check_private(&directory, uid);
    directory
}

/// Panics unless `directory` is a directory, not a link, owned by `uid` and
/// writable by nobody else.
fn check_private(directory: &Path, uid: Uid) {
    let metadata = std::fs::symlink_metadata(directory)
        .unwrap_or_else(|error| panic!("reading {}: {error}", directory.display()));
    assert!(
        metadata.is_dir(),
        "{} isn't a directory",
        directory.display()
    );
    assert!(
        metadata.uid() == uid.as_raw(),
        "{} is owned by uid {}, not {uid}",
        directory.display(),
        metadata.uid()
    );
    assert!(
        metadata.mode() & 0o022 == 0,
        "{} is writable by its group or others (mode {:o})",
        directory.display(),
        metadata.mode() & 0o7777
    );
}

#[given("another hub is serving on loopback")]
async fn other_hub_serving(agent: &mut Agent) {
    let (child, address, _) = serve_hub(agent, other_hub_root(agent), "127.0.0.1:0").await;
    agent.pairing_terminal.other_hub = Some(child);
    agent.pairing_terminal.other_address = Some(address);
}

#[given("the hub's TLS key file is lost")]
fn tls_key_lost(agent: &mut Agent) {
    let key = testkit::daemon::data_dir(&hub_root(agent)).join("hub-tls-key");
    std::fs::remove_file(&key).unwrap_or_else(|error| panic!("{}: {error}", key.display()));
}

#[when("the hub restarts on the same address")]
async fn hub_restarts(agent: &mut Agent) {
    let address = agent.pairing_terminal.address.expect("a serving hub");
    // Dropping the daemon ends it and waits for it.
    agent.pairing_terminal.hub = None;
    let (child, again, log) = serve_hub(agent, hub_root(agent), &address.to_string()).await;
    assert_eq!(again, address);
    agent.pairing_terminal.hub = Some(child);
    agent.pairing_terminal.hub_log = Some(log);
}

#[when("the hub moves to another address")]
async fn hub_moves(agent: &mut Agent) {
    let before = agent.pairing_terminal.address.expect("a serving hub");
    // Dropping the daemon ends it and waits for it, so nothing answers at
    // the address the machine paired at.
    agent.pairing_terminal.hub = None;
    // The OS may hand back the port just released; start again until it
    // doesn't (dropping a daemon ends it), so the move is a real one.
    let mut started = serve_hub(agent, hub_root(agent), "127.0.0.1:0").await;
    for _ in 0..3 {
        if started.1 != before {
            break;
        }
        drop(started);
        started = serve_hub(agent, hub_root(agent), "127.0.0.1:0").await;
    }
    let (child, moved, log) = started;
    assert_ne!(moved, before);
    agent.pairing_terminal.hub = Some(child);
    agent.pairing_terminal.address = Some(moved);
    agent.pairing_terminal.hub_log = Some(log);
}

/// `serve --hub` on the folders under `root`, listening on `listen`; its
/// address and the file its standard error goes to.
pub(super) async fn serve_hub(
    agent: &Agent,
    root: PathBuf,
    listen: &str,
) -> (Owned, SocketAddr, PathBuf) {
    let (child, outcome, log) = start(
        agent.scratch(),
        Some(&root),
        &["--listen", listen, "--hub"],
        None,
    )
    .await;
    let Outcome::Listening(address) = outcome else {
        panic!("the hub didn't start: {outcome:?}");
    };
    (child, address, log)
}

/// A request to the serving hub, over plain HTTP on loopback.
async fn ask_the_hub(agent: &Agent, path: &str, headers: &[&str]) -> u16 {
    let address = agent.pairing_terminal.address.expect("a serving hub");
    let request = Request {
        method: "GET".to_owned(),
        path: path.to_owned(),
        headers: headers.iter().map(|header| (*header).to_owned()).collect(),
        default_host: true,
        body: String::new(),
    };
    blocking(move || exchange(address, &request).status).await
}

#[then("the hub refuses a machine's connection over plain http on loopback")]
async fn sync_refused_plain(agent: &mut Agent) {
    let status = ask_the_hub(
        agent,
        api::sync::PATH,
        &[
            "Connection: Upgrade",
            "Upgrade: websocket",
            "Sec-WebSocket-Version: 13",
            "Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==",
        ],
    )
    .await;
    assert_eq!(status, 503, "the hub answered a machine's connection");
}

#[then("the hub still serves its own machine on loopback")]
async fn serves_loopback(agent: &mut Agent) {
    assert_eq!(ask_the_hub(agent, "/api/v1/repositories", &[]).await, 200);
}

#[then("the hub's log says its TLS key is missing and to restore it from a backup")]
fn log_says_tls_missing(agent: &mut Agent) {
    let log = agent
        .pairing_terminal
        .hub_log
        .as_ref()
        .expect("a hub's log");
    let text = std::fs::read_to_string(log).expect("the hub's log");
    assert!(
        text.contains("hub-tls-key") && text.contains("restore it from your backup"),
        "{text}"
    );
}

/// What the hub's daemon has written to its standard error so far.
fn hub_log_text(agent: &Agent) -> String {
    let log = agent
        .pairing_terminal
        .hub_log
        .as_ref()
        .expect("a hub's log");
    std::fs::read_to_string(log).expect("the hub's log")
}

#[then(
    expr = "the hub's log says in one line that {string} paired and waits for approval, naming its agent ID and the key the machine showed"
)]
async fn log_says_paired(agent: &mut Agent, hostname: String) {
    let listed = listed_machines(agent).await;
    let machine = listed
        .machines
        .into_iter()
        .find(|machine| machine.hostname == hostname)
        .unwrap_or_else(|| panic!("the page lists {hostname}"));
    assert_eq!(machine.fingerprint, machine_key(agent));
    let text = hub_log_text(agent);
    let lines: Vec<&str> = text
        .lines()
        .filter(|line| line.contains(&machine.machine_id))
        .collect();
    let [line] = lines.as_slice() else {
        panic!("one line names the agent {}: {text}", machine.machine_id);
    };
    assert_eq!(level_of(line), Some("INFO"), "{line}");
    for expected in [
        format!("\"{hostname}\""),
        machine.fingerprint,
        "waits for approval".to_owned(),
    ] {
        assert!(line.contains(&expected), "{expected}: {line}");
    }
}

#[then("the hub's log holds nothing of the token")]
fn log_holds_no_token(agent: &mut Agent) {
    let token = token(agent);
    let text = hub_log_text(agent);
    assert!(!text.contains(token), "{text}");
    assert!(!text.contains("ladderback_pair_"), "{text}");
}

/// The one line of the hub's log that names `hostname`'s agent ID and says
/// `what`: at INFO, with the hostname in quotes and the key the machine
/// showed, as the person matches it against the machine's screen.
async fn one_line_saying(agent: &Agent, hostname: &str, what: &str) {
    let listed = listed_machines(agent).await;
    let machine = listed
        .machines
        .into_iter()
        .find(|machine| machine.hostname == hostname)
        .unwrap_or_else(|| panic!("the page lists {hostname}"));
    assert_eq!(machine.fingerprint, machine_key(agent));
    let text = hub_log_text(agent);
    let lines: Vec<&str> = text
        .lines()
        .filter(|line| line.contains(&machine.machine_id) && line.contains(what))
        .collect();
    let [line] = lines.as_slice() else {
        panic!(
            "one line names the agent {} and {what:?}: {text}",
            machine.machine_id
        );
    };
    assert_eq!(level_of(line), Some("INFO"), "{line}");
    for expected in [format!("machine \"{hostname}\""), machine.fingerprint] {
        assert!(line.contains(&expected), "{expected}: {line}");
    }
}

#[then(
    expr = "the hub's log says in one line that {string} was approved, naming its agent ID and the key the machine showed"
)]
async fn log_says_approved(agent: &mut Agent, hostname: String) {
    one_line_saying(agent, &hostname, " approved as agent ").await;
}

#[then(
    expr = "the hub's log says in one line that {string} connected for the first time since it was approved, naming its agent ID and the key the machine showed"
)]
async fn log_says_first_connection(agent: &mut Agent, hostname: String) {
    one_line_saying(
        agent,
        &hostname,
        "its first connection since it was approved",
    )
    .await;
}

#[then(
    expr = "the hub's log names the machine by the hostname {string} it holds and the hostname {string} it asked for"
)]
async fn log_names_held_hostname(agent: &mut Agent, held: String, asked: String) {
    let expected = format!("machine \"{held}\" (asked as \"{asked}\")");
    one_line_saying(agent, &held, &expected).await;
}

#[given("the hub has stopped")]
#[when("the hub has stopped")]
fn hub_stopped(agent: &mut Agent) {
    // Dropping the daemon ends it and waits for it.
    agent.pairing_terminal.hub = None;
}

#[given("the hub serves again on the same address")]
#[when("the hub serves again on the same address")]
async fn hub_serves_again(agent: &mut Agent) {
    let address = agent.pairing_terminal.address.expect("the hub served");
    let (child, again, log) = serve_hub(agent, hub_root(agent), &address.to_string()).await;
    assert_eq!(again, address);
    agent.pairing_terminal.hub = Some(child);
    agent.pairing_terminal.hub_log = Some(log);
}

#[when("the hub stops")]
fn hub_stops(agent: &mut Agent) {
    // Dropping the daemon ends it and waits for it.
    agent.pairing_terminal.hub = None;
}

#[given(
    expr = "the hub took another computer as {string} first, as a copy of the machine's data folder would make it"
)]
async fn hub_took_another_computer(agent: &mut Agent, hostname: String) {
    assert!(agent.pairing_terminal.hub.is_none(), "the hub is stopped");
    // Another computer's machine fingerprint than this one's, as the
    // `Hello` of a copy of the machine's data folder on it would carry.
    let other = MachineFingerprint::from_hex(&"5a".repeat(32)).expect("a fingerprint");
    let database = testkit::daemon::data_dir(&hub_root(agent)).join("ladderback.db");
    let store = SqliteStore::open(&database).await.expect("the hub's store");
    let agent_id = held(&store, &hostname).await.agent_id;
    // Pairing took this computer; the other one connected first instead.
    assert!(store.forget_machine(agent_id).await.expect("forgotten"));
    let check = store
        .check_machine(agent_id, Some(&other), Timestamp::now())
        .await
        .expect("checked");
    store.close().await;
    assert_eq!(check, Some(MachineCheck::Claimed));
}

#[then(expr = "once the hub stops, it holds no second computer under {string}")]
async fn no_second_computer(agent: &mut Agent, hostname: String) {
    // Dropping the daemon ends it and waits for it.
    agent.pairing_terminal.hub = None;
    let database = testkit::daemon::data_dir(&hub_root(agent)).join("ladderback.db");
    let store = SqliteStore::open(&database).await.expect("the hub's store");
    let agent_id = held(&store, &hostname).await.agent_id;
    let second = store.second_machines().await.expect("the second computers");
    store.close().await;
    assert!(
        second.iter().all(|second| second.agent_id != agent_id),
        "{second:?}"
    );
}

/// The agent the hub's `store` holds under `hostname`.
async fn held(store: &SqliteStore, hostname: &str) -> domain::fleet::AgentRecord {
    let agents = store.agents().await.expect("the hub's agents");
    agents
        .into_iter()
        .find(|listed| listed.hostname.as_str() == hostname)
        .unwrap_or_else(|| panic!("the hub holds no agent named {hostname}"))
}

#[then(expr = "once the hub stops, it lists {string} as waiting for approval")]
async fn hub_lists_pending(agent: &mut Agent, hostname: String) {
    // Dropping the daemon ends it and waits for it.
    agent.pairing_terminal.hub = None;
    let database = testkit::daemon::data_dir(&hub_root(agent)).join("ladderback.db");
    let store = SqliteStore::open(&database).await.expect("the hub's store");
    let agents = store.agents().await.expect("the hub's agents");
    store.close().await;
    let [listed] = agents.as_slice() else {
        panic!("one agent: {agents:?}");
    };
    assert_eq!(listed.hostname.as_str(), hostname);
    assert!(
        matches!(listed.status, AgentStatus::Pending { .. }),
        "{listed:?}"
    );
}

#[then(expr = "once the hub stops, it holds {string} as the machine's time zone")]
async fn hub_holds_zone(agent: &mut Agent, zone: String) {
    // Dropping the daemon ends it and waits for it.
    agent.pairing_terminal.hub = None;
    let database = testkit::daemon::data_dir(&hub_root(agent)).join("ladderback.db");
    let store = SqliteStore::open(&database).await.expect("the hub's store");
    let agents = store.agents().await.expect("the hub's agents");
    store.close().await;
    let [listed] = agents.as_slice() else {
        panic!("one agent: {agents:?}");
    };
    assert_eq!(
        listed.zone.as_ref().map(|zone| zone.as_str()),
        Some(zone.as_str()),
        "{listed:?}"
    );
}

/// The hub's key files the first start makes.
pub(super) const HUB_KEY_FILES: [&str; 3] = ["hub-key", "hub-recovery-key", "hub-recovery-seed"];

#[when("the hub starts for the first time")]
async fn hub_starts_first_time(agent: &mut Agent) {
    hub_serving(agent).await;
}

#[when("Ladderback starts for the first time on a machine that isn't a hub")]
async fn plain_daemon_starts(agent: &mut Agent) {
    let (child, outcome, _) = start(
        agent.scratch(),
        Some(&other_hub_root(agent)),
        &["--listen", "127.0.0.1:0"],
        None,
    )
    .await;
    assert!(matches!(outcome, Outcome::Listening(_)), "{outcome:?}");
    agent.pairing_terminal.other_hub = Some(child);
}

#[then("the hub's data folder holds a hub key, a recovery key and a recovery seed")]
fn hub_keys_made(agent: &mut Agent) {
    let data = testkit::daemon::data_dir(&hub_root(agent));
    for name in HUB_KEY_FILES {
        let file = data.join(name);
        let held = std::fs::read(&file).unwrap_or_else(|error| panic!("{name}: {error}"));
        assert!(!held.is_empty(), "{name} in {} is empty", data.display());
    }
}

#[then("the machine's data folder holds no hub key, no recovery key and no recovery seed")]
fn no_hub_keys_made(agent: &mut Agent) {
    let data = testkit::daemon::data_dir(&other_hub_root(agent));
    assert!(
        data.is_dir(),
        "the machine never started: {}",
        data.display()
    );
    for name in HUB_KEY_FILES {
        assert!(!data.join(name).exists(), "{name} in {}", data.display());
    }
}

/// What the hub key file holds when it holds no key.
const NOT_A_KEY: &str = "this is not a key\n";

#[given("the hub's data folder holds a hub key file with no key in it")]
fn hub_key_file_is_no_key(agent: &mut Agent) {
    use std::os::unix::fs::PermissionsExt as _;
    let data = testkit::daemon::data_dir(&hub_root(agent));
    std::fs::create_dir_all(&data).expect("the data folder");
    let file = data.join("hub-key");
    std::fs::write(&file, NOT_A_KEY).expect("a hub key file");
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600))
        .expect("the file's mode");
}

#[when("the hub starts")]
async fn hub_starts(agent: &mut Agent) {
    let (_child, outcome, _) = start(
        agent.scratch(),
        Some(&hub_root(agent)),
        &["--listen", "127.0.0.1:0", "--hub"],
        None,
    )
    .await;
    let Outcome::Exited(status, said) = outcome else {
        panic!("the hub started: {outcome:?}");
    };
    assert!(!status.success(), "{status}: {said}");
    agent.pairing_terminal.refused_start = Some(said);
}

#[then("the hub doesn't start, and says its hub key file holds no key it can use")]
fn hub_refused_its_key_file(agent: &mut Agent) {
    let said = agent
        .pairing_terminal
        .refused_start
        .as_deref()
        .expect("a hub that didn't start");
    for expected in ["hub-key", "holds no key", "didn't start"] {
        assert!(said.contains(expected), "{expected}: {said}");
    }
}

#[then("the hub key file still holds what it held")]
fn hub_key_file_unchanged(agent: &mut Agent) {
    let file = testkit::daemon::data_dir(&hub_root(agent)).join("hub-key");
    assert_eq!(
        std::fs::read_to_string(&file).expect("the hub key file"),
        NOT_A_KEY
    );
}

#[given("the hub's hub key file is lost")]
fn hub_key_lost(agent: &mut Agent) {
    let key = testkit::daemon::data_dir(&hub_root(agent)).join("hub-key");
    std::fs::remove_file(&key).unwrap_or_else(|error| panic!("{}: {error}", key.display()));
}

#[then("the hub makes no new hub key")]
fn no_new_hub_key(agent: &mut Agent) {
    let key = testkit::daemon::data_dir(&hub_root(agent)).join("hub-key");
    assert!(!key.exists(), "a new hub key was made");
}

#[then("the hub's log says its hub key file is missing and to restore it from a backup")]
fn log_says_hub_key_missing(agent: &mut Agent) {
    let log = agent
        .pairing_terminal
        .hub_log
        .as_ref()
        .expect("a hub's log");
    let text = std::fs::read_to_string(log).expect("the hub's log");
    assert!(
        text.contains("hub-key")
            && text.contains("is missing while machines are registered")
            && text.contains("restore it from your backup"),
        "{text}"
    );
}
