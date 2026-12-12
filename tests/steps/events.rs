//! Steps for `features/security/events.feature`: the real `ladderback serve`
//! process, spoken to over a real WebSocket, so the scenarios check what a
//! browser tab sees, not what the router says it would do.
//!
//! Commit 1 of the M1b event stream: the steps are complete and fail against
//! the stubbed daemon (development.md §13.1). The daemon reads its
//! configuration from `LADDERBACK_CONFIG_DIR`, which every step here points
//! at a folder of the scenario's scratch folder; its data folder is another.

use std::io::{BufRead, BufReader};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use cucumber::{given, then, when};
use futures::StreamExt;
use testkit::children::Owned;
use tokio_tungstenite::MaybeTlsStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::header::ORIGIN;
use tokio_tungstenite::{WebSocketStream, connect_async};

use super::{Agent, blocking};

/// The refusal of a data folder another process holds, as this platform's
/// daemon words it: on Linux and macOS it names the service manager's stop.
pub(crate) const DATA_DIR_IN_USE: l10n::MessageId = if cfg!(target_os = "linux") {
    l10n::msg::CLI_DATA_DIR_IN_USE_SYSTEMD
} else if cfg!(target_os = "macos") {
    l10n::msg::CLI_DATA_DIR_IN_USE_LAUNCHD
} else {
    l10n::msg::CLI_DATA_DIR_IN_USE
};

/// How long a page may wait for an event a run already published.
const EVENT_TIMEOUT: Duration = Duration::from_secs(120);
/// How long a daemon told to stop may take to exit: the 20 s it gives the
/// operation log to close, and a few seconds for the rest.
const STOP_TIMEOUT: Duration = Duration::from_secs(23);
const LISTENING: &str = "listening on http://";

/// What the live-updates scenarios keep between steps.
#[derive(Default)]
pub struct Events {
    daemon: Option<Daemon>,
    /// The pages that read: one per "connection from the UI's own origin".
    pages: Vec<Page>,
    /// The page that connected and then never reads again. Held for the
    /// scenario's lifetime so the connection stays open.
    stalled: Option<Page>,
    /// The outcome of asking a daemon to serve that was expected to refuse.
    asked_to_serve: Option<Outcome>,
    /// A second daemon that started on the folders the first one holds, kept
    /// so the scenario's end stops it.
    second: Option<Daemon>,
    /// How the daemon ended once it was told to stop.
    stopped: Option<ExitStatus>,
    /// How long the daemon took to exit once it was told to stop.
    stop_took: Option<Duration>,
    /// Everything the daemon that was told to stop logged, to its last line.
    stopped_log: Option<String>,
    /// A connection that sent a request and never finishes it, held so it
    /// stays open until the scenario ends.
    pub(crate) held: Option<std::net::TcpStream>,
    /// Variables added to the environment of the daemons the scenario
    /// starts, as a reference such as `${LAN_KEY}` reads them.
    pub(crate) env: Vec<(String, String)>,
    /// Arguments added after `serve` for the daemons the scenario starts,
    /// as `--service-managed`, which a service file passes.
    pub(crate) args: Vec<String>,
    /// The daemons the scenario starts run under `nohup`, which leaves
    /// them ignoring SIGHUP, as a terminal's user may start one.
    pub(crate) under_nohup: bool,
}

/// A running daemon, ended when the scenario ends or the run stops at its
/// limit.
struct Daemon {
    child: Owned,
    addr: SocketAddr,
    /// What it logged until it said where it listens.
    start_log: String,
    /// Everything it logged after that, kept by the thread that drains it.
    log: Arc<Mutex<String>>,
    /// The thread that drains it, which ends once the log is closed.
    drained: std::thread::JoinHandle<()>,
}

/// One connected tab.
struct Page {
    socket: WebSocketStream<MaybeTlsStream<tokio::net::TcpStream>>,
}

impl Events {
    fn daemon(&self) -> &Daemon {
        self.daemon.as_ref().expect("Ladderback is serving")
    }

    /// Where the daemon is serving, for the operation-lifecycle steps.
    pub fn addr(&self) -> SocketAddr {
        self.daemon().addr
    }

    /// The scratch folder of the daemon these scenarios start.
    pub(crate) fn root(agent: &Agent) -> PathBuf {
        agent.scratch().join("events")
    }

    /// The data folder of that daemon.
    pub(crate) fn data_dir(agent: &Agent) -> PathBuf {
        testkit::daemon::data_dir(&Self::root(agent))
    }

    /// The cache folder of that daemon.
    pub(crate) fn cache_dir(agent: &Agent) -> PathBuf {
        testkit::daemon::cache_dir(&Self::root(agent))
    }

    /// The process ID of the daemon that is serving.
    pub(crate) fn pid(&self) -> u32 {
        self.daemon().child.id()
    }

    /// What the daemon that is serving logged until it listened.
    pub(crate) fn start_log(&self) -> &str {
        &self.daemon().start_log
    }

    /// Everything the daemon that is serving has logged so far.
    pub(crate) fn whole_log(&self) -> String {
        let daemon = self.daemon();
        let rest = daemon.log.lock().unwrap_or_else(PoisonError::into_inner);
        format!("{}{rest}", daemon.start_log)
    }

    /// Everything the daemon has logged so far, if one is serving.
    pub(crate) fn whole_log_if_serving(&self) -> Option<String> {
        self.daemon.as_ref().map(|_| self.whole_log())
    }

    /// How many pages have connected.
    pub(crate) fn pages_count(&self) -> usize {
        self.pages.len()
    }

    /// Whether a daemon is serving.
    pub(crate) fn serving(&self) -> bool {
        self.daemon.is_some()
    }

    /// Reads page `page`'s events until one of `kinds` arrives, and returns
    /// the text of every event read, that one included.
    pub(crate) async fn heard(&mut self, page: usize, kinds: &[&str]) -> String {
        let mut heard = String::new();
        let page = &mut self.pages[page];
        let deadline = tokio::time::sleep(EVENT_TIMEOUT);
        tokio::pin!(deadline);
        loop {
            let next = tokio::select! {
                _ = &mut deadline => panic!(
                    "no {kinds:?} event within {} s",
                    EVENT_TIMEOUT.as_secs()
                ),
                message = page.socket.next() => message,
            };
            let text = match next.expect("the live-updates connection is open") {
                Ok(Message::Text(text)) => text,
                Ok(Message::Close(_)) => panic!("the daemon closed the live-updates connection"),
                Ok(_) => continue,
                Err(error) => panic!("the live-updates connection broke: {error}"),
            };
            heard.push_str(text.as_str());
            heard.push('\n');
            let event: serde_json::Value = serde_json::from_str(text.as_str())
                .unwrap_or_else(|error| panic!("the event is JSON: {error}"));
            if event
                .get("type")
                .and_then(serde_json::Value::as_str)
                .is_some_and(|kind| kinds.contains(&kind))
            {
                return heard;
            }
        }
    }

    /// Kills the daemon with SIGKILL, with the process groups its workers and
    /// hooks lead, and waits for the process to be gone: a crash, as far as
    /// the folders it leaves behind can tell.
    pub(crate) fn kill(&mut self) {
        let daemon = self.daemon.take().expect("Ladderback is serving");
        drop(daemon);
    }

    /// Whether the daemon that is serving is still running: not ended, not
    /// even unreaped.
    pub(crate) fn running(&self) -> bool {
        matches!(self.daemon().child.try_wait(), Ok(None))
    }

    /// Waits for the daemon that is serving to end by itself, a signal
    /// sent to it included, and lets go of it: nothing more is sent to it
    /// or to the groups its children lead. Runs on a blocking thread: see
    /// [`blocking`].
    pub(crate) async fn ended(agent: &mut Agent) -> ExitStatus {
        let daemon = agent.events.daemon.take().expect("Ladderback is serving");
        blocking(move || daemon.child.wait().expect("the daemon's end is read")).await
    }

    /// Tells the daemon to stop, with the SIGTERM systemd and launchd send,
    /// and waits for it to exit and for its log to end. Runs on a blocking
    /// thread: see [`blocking`].
    pub(crate) async fn stop(agent: &mut Agent) {
        Self::stop_letting_go(agent, None).await;
    }

    /// Tells the daemon to stop as [`Self::stop`] does, and once its log says
    /// it is stopping, removes `let_go` when there is one: what a held hook
    /// waits on, let go while the daemon stops.
    pub(crate) async fn stop_letting_go(agent: &mut Agent, let_go: Option<PathBuf>) {
        let daemon = agent.events.daemon.take().expect("Ladderback is serving");
        let (status, took, log) = blocking(move || {
            send(daemon.child.id(), "TERM");
            exited(daemon, let_go)
        })
        .await;
        agent.events.stopped = Some(status);
        agent.events.stop_took = Some(took);
        agent.events.stopped_log = Some(log);
    }

    /// Starts the daemon on the scenario's folders, sends it SIGTERM the
    /// moment it says it listens, with no wait for it to answer, and waits
    /// for it to exit as [`Self::stop`] does: a service manager stopping a
    /// daemon it has just started. Runs on a blocking thread: see
    /// [`blocking`].
    pub(crate) async fn start_and_stop_at_once(agent: &mut Agent) {
        let root = Self::root(agent);
        let env = agent.events.env.clone();
        let args = agent.events.args.clone();
        let nohup = agent.events.under_nohup;
        let (status, took, log) =
            blocking(
                move || match spawn_daemon(&root, &env, &args, nohup, true) {
                    (Some(daemon), _) => exited(daemon, None),
                    (None, Outcome::Exited(status, log)) => {
                        panic!("ladderback exited with {status}: {log}")
                    }
                    (None, Outcome::Listening(addr)) => {
                        panic!("ladderback listened on {addr} unkept")
                    }
                },
            )
            .await;
        agent.events.stopped = Some(status);
        agent.events.stop_took = Some(took);
        agent.events.stopped_log = Some(log);
    }

    /// Sends `method` to the restart route, as the Settings page does with
    /// sign-in off (`body` the request's JSON), and returns the answer's
    /// status and body.
    pub(crate) async fn restart_route(agent: &Agent, method: &str, body: &str) -> (u16, String) {
        let addr = agent.events.daemon().addr;
        let (method, body) = (method.to_owned(), body.to_owned());
        blocking(move || {
            super::operations_steps::exchange_at(addr, &method, "/api/v1/restart", &body)
        })
        .await
    }

    /// Waits for the daemon to exit of itself, as one asked to restart does,
    /// within the time [`Self::stop`] allows, and keeps how it ended for the
    /// steps that read it.
    pub(crate) async fn await_exit(agent: &mut Agent) {
        let daemon = agent.events.daemon.take().expect("Ladderback is serving");
        let (status, took, log) = blocking(move || exited(daemon, None)).await;
        agent.events.stopped = Some(status);
        agent.events.stop_took = Some(took);
        agent.events.stopped_log = Some(log);
    }

    /// How the daemon ended once it was told to stop.
    pub(crate) fn stopped(&self) -> ExitStatus {
        self.stopped.expect("the daemon was told to stop")
    }

    /// How long the daemon took to exit once it was told to stop.
    pub(crate) fn stop_took(&self) -> Duration {
        self.stop_took.expect("the daemon was told to stop")
    }

    /// Everything the daemon that was told to stop logged.
    pub(crate) fn stopped_log(&self) -> &str {
        self.stopped_log
            .as_deref()
            .expect("the daemon was told to stop")
    }

    /// The config folder of that daemon.
    pub fn config_dir(agent: &Agent) -> PathBuf {
        testkit::daemon::config_dir(&Self::root(agent))
    }

    /// Reads page `page`'s events until one of `kinds` arrives, and returns it.
    pub(crate) async fn learn(&mut self, page: usize, kinds: &[&str]) -> serde_json::Value {
        self.learn_where(page, kinds, |_| true).await
    }

    /// Reads page `page`'s events until one of `kinds` about `operation`
    /// arrives, and returns it: another operation's, still queued on the
    /// page, is passed over within the same one deadline.
    pub(crate) async fn learn_of(
        &mut self,
        page: usize,
        kinds: &[&str],
        operation: &str,
    ) -> serde_json::Value {
        self.learn_where(page, kinds, |event| {
            event.get("operation").and_then(serde_json::Value::as_str) == Some(operation)
        })
        .await
    }

    /// Reads page `page`'s events until one of `kinds` that `wanted` keeps
    /// arrives, all within one [`EVENT_TIMEOUT`], and returns it.
    async fn learn_where(
        &mut self,
        page: usize,
        kinds: &[&str],
        wanted: impl Fn(&serde_json::Value) -> bool,
    ) -> serde_json::Value {
        let page = &mut self.pages[page];
        let deadline = tokio::time::sleep(EVENT_TIMEOUT);
        tokio::pin!(deadline);
        loop {
            let next = tokio::select! {
                _ = &mut deadline => panic!(
                    "no {kinds:?} event within {} s",
                    EVENT_TIMEOUT.as_secs()
                ),
                message = page.socket.next() => message,
            };
            let message = match next.expect("the live-updates connection is open") {
                Ok(message) => message,
                Err(error) => panic!("the live-updates connection broke: {error}"),
            };
            let text = match message {
                Message::Text(text) => text,
                Message::Close(_) => panic!("the daemon closed the live-updates connection"),
                _ => continue,
            };
            let event: serde_json::Value = serde_json::from_str(text.as_str())
                .unwrap_or_else(|error| panic!("the event is JSON: {error}"));
            let kind = event
                .get("type")
                .and_then(serde_json::Value::as_str)
                .map(str::to_owned);
            if let Some(kind) = kind
                && kinds.contains(&kind.as_str())
                && wanted(&event)
            {
                return event;
            }
        }
    }
}

/// Starts `ladderback serve` with its folders in the scratch dir, and
/// waits until it listens or exits. The wait is on a blocking thread: see
/// [`blocking`].
async fn start(agent: &mut Agent) -> Outcome {
    let root = Events::root(agent);
    let env = agent.events.env.clone();
    let args = agent.events.args.clone();
    let nohup = agent.events.under_nohup;
    let (daemon, outcome) = blocking(move || spawn_daemon(&root, &env, &args, nohup, false)).await;
    if daemon.is_some() {
        agent.events.daemon = daemon;
    }
    outcome
}

/// Starts the daemon again on the folders a stopped one left, for the
/// scenarios that restart it, and waits until it listens.
pub(crate) async fn restart(agent: &mut Agent) {
    serve(agent).await;
}

/// Starts the daemon on the scenario's folders and waits until it listens,
/// or says how it ended when it refused to start.
pub(crate) async fn try_serve(agent: &mut Agent) -> Result<(), (ExitStatus, String)> {
    match start(agent).await {
        Outcome::Listening(_) => Ok(()),
        Outcome::Exited(status, log) => Err((status, log)),
    }
}

/// Opens a live-updates connection from the UI's own origin, as page
/// `agent.events.pages.len()` before the call.
pub(crate) async fn connect_page(agent: &mut Agent) {
    let page = connect(agent).await;
    agent.events.pages.push(page);
}

/// Starts the daemon on the scenario's folders and waits until it listens.
pub(crate) async fn serve(agent: &mut Agent) {
    match start(agent).await {
        Outcome::Listening(_) => {}
        Outcome::Exited(status, log) => panic!("ladderback exited with {status}: {log}"),
    }
}

/// Starts a second daemon on the folders the first one serves from, and
/// keeps what came of it for [`refusal`].
pub(crate) async fn start_second(agent: &mut Agent) {
    let root = Events::root(agent);
    let env = agent.events.env.clone();
    let args = agent.events.args.clone();
    let nohup = agent.events.under_nohup;
    let (daemon, outcome) = blocking(move || spawn_daemon(&root, &env, &args, nohup, false)).await;
    agent.events.second = daemon;
    agent.events.asked_to_serve = Some(outcome);
}

/// How the second daemon ended: its exit status and its log. Fails the step
/// when it listened instead.
pub(crate) fn refusal(agent: &mut Agent) -> (ExitStatus, String) {
    match agent.events.asked_to_serve.take() {
        Some(Outcome::Listening(addr)) => {
            panic!("the second daemon listened on {addr} instead of refusing")
        }
        Some(Outcome::Exited(status, log)) => (status, log),
        None => panic!("a second Ladderback was started first"),
    }
}

/// Starts the daemon, with `args` after `serve`'s own, and reads its log
/// until it says where it listens or exits; the daemon is there when it
/// listens. With `nohup`, it runs under `nohup`, which execs it, so its
/// process ID is the one started. With `stop_when_listening`, it is sent
/// SIGTERM as soon as that line is read.
fn spawn_daemon(
    root: &std::path::Path,
    env: &[(String, String)],
    args: &[String],
    nohup: bool,
    stop_when_listening: bool,
) -> (Option<Daemon>, Outcome) {
    let mut command = if nohup {
        let mut nohup = Command::new("nohup");
        nohup.arg(super::LADDERBACK);
        nohup
    } else {
        Command::new(super::LADDERBACK)
    };
    testkit::daemon::isolate(&mut command, root);
    command.envs(env.iter().map(|(name, value)| (name, value)));
    command
        .args(["serve", "--listen", "127.0.0.1:0"])
        .args(args)
        .stderr(Stdio::piped());
    let child = Owned::spawn(&mut command).expect("ladderback serve starts");
    let stderr = child.take_stderr().expect("the daemon's stderr");
    let mut log = String::new();
    let mut lines = BufReader::new(stderr).lines();
    let listening = loop {
        let line = match lines.next() {
            Some(Ok(line)) => line,
            Some(Err(error)) => {
                log.push_str(&format!("stderr unreadable: {error}"));
                break None;
            }
            None => break None,
        };
        log.push_str(&line);
        log.push('\n');
        if let Some(url) = line.split_once(LISTENING).map(|(_, url)| url)
            && let Ok(addr) = url.trim().parse::<SocketAddr>()
        {
            if stop_when_listening {
                // Straight from this thread, with no `kill` process to start
                // first: the signal lands as close to the line as it can.
                let pid = i32::try_from(child.id()).expect("a process ID fits a pid_t");
                nix::sys::signal::kill(
                    nix::unistd::Pid::from_raw(pid),
                    nix::sys::signal::Signal::SIGTERM,
                )
                .expect("the daemon is sent SIGTERM");
            }
            break Some(addr);
        }
    };
    match listening {
        Some(addr) => {
            // Keep draining the daemon's log so a full pipe can never block it,
            // and keep it for the steps that read what it said.
            let kept = Arc::new(Mutex::new(String::new()));
            let into = Arc::clone(&kept);
            let drained = std::thread::spawn(move || {
                for line in lines.by_ref() {
                    let Ok(line) = line else { return };
                    let mut log = into.lock().unwrap_or_else(PoisonError::into_inner);
                    log.push_str(&line);
                    log.push('\n');
                }
            });
            (
                Some(Daemon {
                    child,
                    addr,
                    start_log: log,
                    log: kept,
                    drained,
                }),
                Outcome::Listening(addr),
            )
        }
        None => {
            let status = child.wait().expect("the daemon exits");
            (None, Outcome::Exited(status, log))
        }
    }
}

/// Sends `SIG<signal>` to the process `pid`, through `kill`, without a crate
/// of its own for that, as `tests/logging.rs` does.
pub(crate) fn send(pid: u32, signal: &str) {
    let mut kill = Command::new("kill");
    kill.arg(format!("-{signal}")).arg(pid.to_string());
    let sent = spawn_gate::hold(|| kill.spawn())
        .expect("kill runs")
        .wait()
        .expect("kill ran");
    assert!(sent.success(), "the process is sent SIG{signal}: {sent}");
}

/// Waits for a daemon just sent SIGTERM to exit, and once its log says it is
/// stopping, removes `let_go` when there is one. Returns how it ended, how
/// long that took, and everything it logged.
fn exited(daemon: Daemon, let_go: Option<PathBuf>) -> (ExitStatus, Duration, String) {
    let began = std::time::Instant::now();
    if let Some(let_go) = let_go {
        while !daemon
            .log
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .contains("stopping (SIGTERM)")
        {
            assert!(
                began.elapsed() < STOP_TIMEOUT,
                "the daemon didn't say it was stopping within {STOP_TIMEOUT:?} of SIGTERM"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
        std::fs::remove_file(&let_go).expect("what is let go was held");
    }
    let status = loop {
        if let Some(status) = daemon.child.try_wait().expect("the daemon's status") {
            break status;
        }
        assert!(
            began.elapsed() < STOP_TIMEOUT,
            "the daemon was still running {STOP_TIMEOUT:?} after SIGTERM"
        );
        std::thread::sleep(Duration::from_millis(20));
    };
    let took = began.elapsed();
    // The log's last lines are read once the daemon has gone: its stderr
    // ends with it.
    let drained = std::time::Instant::now();
    while !daemon.drained.is_finished() && drained.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(20));
    }
    let rest = daemon.log.lock().unwrap_or_else(PoisonError::into_inner);
    (status, took, format!("{}{rest}", daemon.start_log))
}

/// What asking a daemon to serve led to.
enum Outcome {
    Listening(SocketAddr),
    Exited(ExitStatus, String),
}

/// Sends `request` over a new connection and reads one response: status line
/// and body, nothing parsed further.
fn post(agent: &Agent, path: &str, body: &str) -> (u16, String) {
    let addr = agent.events.daemon().addr;
    let mut stream = testkit::net::connect(addr).expect("the daemon accepts a connection");
    let request = format!(
        "POST {path} HTTP/1.1\r\nHost: {}\r\nOrigin: http://{addr}\r\n\
         Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        addr,
        body.len()
    );
    use std::io::{Read, Write};
    stream
        .write_all(request.as_bytes())
        .expect("the request is sent");
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).expect("a response");
    let text = String::from_utf8_lossy_owned(raw);
    let status = text
        .split_once(' ')
        .and_then(|(_, rest)| rest.split_whitespace().next())
        .and_then(|code| code.parse().ok())
        .expect("a status line");
    let body = text
        .split_once("\r\n\r\n")
        .map_or_default(|(_, body)| body.to_owned());
    (status, body)
}

/// Connects one tab's WebSocket from the UI's own origin.
async fn connect(agent: &Agent) -> Page {
    let addr = agent.events.daemon().addr;
    let url = format!("ws://{addr}/api/v1/events");
    let mut request = url.into_client_request().expect("a WebSocket URL");
    request.headers_mut().insert(
        ORIGIN,
        format!("http://{addr}")
            .parse()
            .expect("the UI's own origin"),
    );
    let (socket, _response) = connect_async(request)
        .await
        .expect("the live-updates handshake from the UI's own origin");
    Page { socket }
}

#[given(expr = "Ladderback is serving on loopback with the plan {string}")]
async fn serving_with_plan(agent: &mut Agent, plan: String) {
    serve_with_plan(agent, &plan).await;
}

/// Starts the daemon on loopback with a real plan it can run: a real scratch
/// repository, a folder of demo files, and a config.toml naming both.
pub(crate) async fn serve_with_plan(agent: &mut Agent, plan: &str) {
    super::backup_steps::new_repository(agent).await;
    super::backup_steps::source_with_files(agent, plan, 3);
    save_daemon_config(agent, None).await;
    match start(agent).await {
        Outcome::Listening(_) => {}
        Outcome::Exited(status, log) => panic!("ladderback exited with {status}: {log}"),
    }
}

/// The stand-in for rclone a scenario's location starts: it says what it was
/// asked to serve, the location's connection string rustic appends, on
/// stderr, then says it serves at an address nothing listens on, and lives
/// until rustic kills it as it drops the backend.
///
/// It stays alive while rustic reads its lines: rustic_backend 0.8.0 checks
/// whether rclone has exited before each read of its stderr, and gives up
/// without reading what is left once it has. A stand-in that wrote its line
/// and exited at once, as this one did, could exit before rustic's first
/// check, on Linux, where `sh` starts in well under a millisecond, and the
/// line was never logged (found by CI on Linux, #2016).
const RCLONE_SAYS_WHAT_IT_SERVES: &str = "sh -c 'echo \"rclone was asked to serve $1\" >&2; \
     echo \"Serving restic REST API on http://127.0.0.1:1/\" >&2; exec sleep 3600' sh";

/// The daemon serving a plan whose repository is an `rclone:` location with
/// `secret` in its connection string, as S3's secret key, which the stand-in
/// for rclone quotes as it stops: a run of the plan writes a line holding
/// the repository's secret (I4).
#[given(
    expr = "Ladderback is serving on loopback with the plan {string}, its repository an rclone location whose connection string holds the secret {string}"
)]
async fn serving_with_plan_on_rclone(agent: &mut Agent, plan: String, secret: String) {
    agent.backup.location = Some(format!(
        "rclone::s3,access_key_id=demo-key-id,secret_access_key={secret}:demo-bucket/repo"
    ));
    // Nothing listens at the address the stand-in serves on: the run fails
    // at its first request, which isn't tried again.
    agent.backup.options = [
        (
            "rclone-command".to_owned(),
            RCLONE_SAYS_WHAT_IT_SERVES.to_owned(),
        ),
        ("retry".to_owned(), "off".to_owned()),
    ]
    .into();
    serve_with_plan(agent, &plan).await;
}

/// Writes the daemon's config.toml: the scenario's scratch repository (or the
/// location the scenario named, with its options) as `demo` and its plan over
/// the scenario's source folder, with the agent's
/// hooks, hostname, locale and nice, the repository's password, and the plan's host,
/// source filter and hooks the scenario set, keeping the last `keep_last`
/// snapshots when given, and everything otherwise. Every step that changes
/// the hooks, password, hostname, host or source filter sets it on the
/// scenario and calls this, so none undoes another's; `keep_last` is kept
/// only by the call that passes it. The daemon reads its configuration on
/// every request, so calling this again changes what a running daemon does
/// next.
pub(crate) async fn save_daemon_config(agent: &Agent, keep_last: Option<i64>) {
    save_daemon_config_in(agent, &Events::config_dir(agent), keep_last).await;
}

/// [`save_daemon_config`] into the config folder `dir`, for a daemon on
/// folders of its own, as the machine a hub's scenario pairs.
pub(crate) async fn save_daemon_config_in(agent: &Agent, dir: &Path, keep_last: Option<i64>) {
    let repository = agent.backup.repository.clone().expect("a repository");
    let source = agent.backup.source.clone().expect("a plan source");
    let plan = agent.backup.plan.clone().expect("a plan");
    let alias = domain::RepositoryAlias::parse("demo").expect("a repository alias");
    let mut plan = domain::planning::Plan::new(
        plan,
        alias.clone(),
        vec![
            domain::planning::Source::parse(source.to_str().expect("a UTF-8 path"))
                .expect("a source"),
        ],
    );
    if let Some(keep) = keep_last {
        plan.retention.keep_last =
            Some(domain::planning::KeepCount::new(keep).expect("a keep count"));
    }
    plan.host = agent.backup.plan_host.clone();
    plan.filter = agent.backup.filter.clone();
    plan.hooks = agent.backup.plan_hooks.clone();
    let settings = domain::planning::AgentSettings {
        hostname: agent.backup.agent_hostname.clone(),
        locale: agent.notifications.locale.clone(),
        hub_commands: agent.backup.hub_commands,
        // 0 unless the scenario is about priority (#2070). A worker in the
        // background waits for a core before it reports `Started`, and on a
        // busy machine that wait outlasts a step's limit: with every core of
        // an 18-core Mac busy, the MCP cancel scenario's backup took a median
        // 3.89 s from queued to running in the background, 14.8 s at most
        // (2 runs of 20 past the step's 10 s), and 0.43 s at nice 0.
        nice: agent.priority.configured(),
        ..domain::planning::AgentSettings::default()
    };
    let config = domain::planning::AgentConfig::new(
        settings,
        agent.backup.agent_hooks.clone(),
        std::collections::BTreeMap::from([(
            alias,
            domain::planning::RepositoryConfig {
                locations: Default::default(),
                // What the configuration recorded when the repository was
                // connected, once the scenario has made it known.
                id: agent.backup.id.clone(),
                settings: domain::planning::RepositorySettings {
                    repository: match &agent.backup.location {
                        Some(location) => location.clone(),
                        None => repository.to_str().expect("a UTF-8 path").to_owned(),
                    },
                    repo_hot: None,
                    password: agent.backup.password.clone().unwrap_or_else(|| {
                        domain::secrets::SecretRef::Inline(domain::secrets::SecretValue::new(
                            super::backup_steps::PASSWORD,
                        ))
                    }),
                    options: agent.backup.options.clone(),
                    options_hot: Default::default(),
                    options_cold: Default::default(),
                },
                // This agent maintains it, so the maintenance scenarios run.
                maintenance: domain::planning::Maintenance::Local,
                group_by: Default::default(),
                hooks: Default::default(),
                schedules: Default::default(),
            },
        )]),
        vec![plan],
    )
    .and_then(|config| match &agent.notifications.notifications {
        Some(notifications) => config.with_notifications(notifications.clone()),
        None => Ok(config),
    })
    .map(|config| match agent.backup.without_token {
        Some(permissions) => config.with_without_token(permissions),
        None => config,
    })
    .expect("a valid configuration");
    std::fs::create_dir_all(dir).expect("the config folder");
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

#[given("Ladderback is serving on loopback with no repositories")]
async fn serving_with_no_repositories(agent: &mut Agent) {
    // No config file and no config folder: the daemon's first run.
    match start(agent).await {
        Outcome::Listening(_) => {}
        Outcome::Exited(status, log) => panic!("ladderback exited with {status}: {log}"),
    }
}

#[given("a live-updates connection from the UI's own origin")]
async fn a_connection(agent: &mut Agent) {
    let page = connect(agent).await;
    agent.events.pages.push(page);
}

#[given("a second live-updates connection from the UI's own origin")]
async fn a_second_connection(agent: &mut Agent) {
    let page = connect(agent).await;
    agent.events.pages.push(page);
}

#[given("a live-updates connection that stops reading")]
async fn a_stalled_connection(agent: &mut Agent) {
    let page = connect(agent).await;
    agent.events.stalled = Some(page);
}

#[given("the config folder holds a config.toml from a newer schema")]
fn newer_schema(agent: &mut Agent) {
    let dir = Events::config_dir(agent);
    std::fs::create_dir_all(&dir).expect("the config folder");
    std::fs::write(dir.join("config.toml"), "schema = 999999\n").expect("the config file");
}

/// A person edits the running daemon's config.toml by hand: the daemon reads
/// the file on every request, so the next one reads this text.
#[given("the daemon's config file is edited by hand to hold:")]
fn edited_by_hand(agent: &mut Agent, step: &cucumber::gherkin::Step) {
    let text = step.docstring.as_deref().expect("the step has a text");
    // As `a config file holding:` writes it: without the newline after the
    // opening quotes, and with the one an editor ends a file with.
    let text = format!("{}\n", text.trim_start_matches('\n'));
    let dir = Events::config_dir(agent);
    std::fs::create_dir_all(&dir).expect("the config folder");
    std::fs::write(dir.join("config.toml"), text).expect("the config file");
}

#[when("Ladderback is asked to serve")]
async fn asked_to_serve(agent: &mut Agent) {
    let outcome = start(agent).await;
    agent.events.asked_to_serve = Some(outcome);
}

#[when(expr = "the daemon runs a backup of the plan {string}")]
fn runs_a_backup(agent: &mut Agent, plan: String) {
    let body = format!("{{\"plan\":{plan:?}}}");
    let (status, response) = post(agent, "/api/v1/operations", &body);
    assert!(
        (200..300).contains(&status),
        "the run was accepted: {status} {response}"
    );
}

/// The hook's warning comes as it ends, ahead of the operation's end, with
/// the phase it ran in as its first argument (#369).
#[then(
    expr = "the connected page learns of a hook warning from the {word} phase before the operation finished"
)]
async fn learns_hook_warning(agent: &mut Agent, phase: String) {
    let event = agent
        .events
        .learn(
            0,
            &[
                "operation-warning",
                "operation-succeeded",
                "operation-failed",
            ],
        )
        .await;
    assert_eq!(
        event.get("type").and_then(serde_json::Value::as_str),
        Some("operation-warning"),
        "the warning comes before the operation's end: {event}"
    );
    assert_eq!(
        event.get("code").and_then(serde_json::Value::as_str),
        Some("hook-warning"),
        "a hook's warning: {event}"
    );
    assert_eq!(
        event.pointer("/args/0"),
        Some(&serde_json::json!({ "type": "text", "value": phase })),
        "the warning names its phase: {event}"
    );
}

#[then("the connected page learns the operation started")]
async fn learns_started(agent: &mut Agent) {
    let event = agent.events.learn(0, &["operation-started"]).await;
    assert!(
        event.get("operation").is_some(),
        "the event names its operation"
    );
}

#[then("the connected page learns the operation's progress")]
async fn learns_progress(agent: &mut Agent) {
    agent.events.learn(0, &["operation-progress"]).await;
}

/// The daemon stamps each progress report with the instant it heard it, in
/// RFC 3339, so a page can say when a run without a total last reported in
/// the daemon's clock (§4.5): an instant of this scenario, within the last
/// five minutes and not after now.
#[then("the connected page learns the operation's progress, with the instant the daemon heard it")]
async fn learns_progress_with_its_instant(agent: &mut Agent) {
    let event = agent.events.learn(0, &["operation-progress"]).await;
    let at = event
        .get("at")
        .and_then(serde_json::Value::as_str)
        .unwrap_or_else(|| panic!("the progress event says when the daemon heard it: {event}"));
    let at: domain::Timestamp = at
        .parse()
        .unwrap_or_else(|error| panic!("{at} is no RFC 3339 instant: {error}"));
    let now = domain::Timestamp::now();
    assert!(
        at <= now && now.duration_since(at) < domain::SignedDuration::from_mins(5),
        "the daemon heard the report at {at}, and it is now {now}"
    );
}

#[then("the connected page learns the operation finished")]
async fn learns_finished(agent: &mut Agent) {
    agent
        .events
        .learn(0, &["operation-succeeded", "operation-failed"])
        .await;
}

#[then("each connected page learns the operation started")]
async fn each_learns_started(agent: &mut Agent) {
    for page in 0..agent.events.pages.len() {
        let event = agent.events.learn(page, &["operation-started"]).await;
        assert!(
            event.get("operation").is_some(),
            "the event names its operation"
        );
    }
}

#[then("each connected page learns the operation finished")]
async fn each_learns_finished(agent: &mut Agent) {
    for page in 0..agent.events.pages.len() {
        agent
            .events
            .learn(page, &["operation-succeeded", "operation-failed"])
            .await;
    }
}

#[then("the daemon is still serving")]
fn still_serving(agent: &mut Agent) {
    let addr = agent.events.daemon().addr;
    let mut stream = testkit::net::connect(addr).expect("the daemon accepts a connection");
    use std::io::{Read, Write};
    let request = format!("GET / HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n");
    stream
        .write_all(request.as_bytes())
        .expect("the request is sent");
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).expect("a response");
    let text = String::from_utf8_lossy(&raw);
    // Liveness, not the UI: a build without crates/web/dist answers 503, and
    // CI's Check job runs no trunk build. Any status line — and a body the
    // daemon produced — proves the stalled page cost it nothing.
    assert!(
        text.starts_with("HTTP/1.1 "),
        "the daemon answers no more:\n{text}"
    );
}

#[then("Ladderback refuses to start, naming the newer schema")]
fn refuses(agent: &mut Agent) {
    match agent.events.asked_to_serve.take() {
        Some(Outcome::Listening(addr)) => {
            panic!("the daemon started on {addr} instead of refusing")
        }
        Some(Outcome::Exited(status, log)) => {
            assert!(!status.success(), "a refusal is a failure: {status}");
            assert!(
                log.to_lowercase().contains("schema"),
                "the refusal names the schema:\n{log}"
            );
            assert!(
                log.contains("999999"),
                "the refusal names the version it found:\n{log}"
            );
        }
        None => panic!("Ladderback was asked to serve first"),
    }
}
