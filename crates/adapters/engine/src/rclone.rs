//! The backends of a repository the daemon opens itself, with the `rclone`
//! server of an `rclone:` location started through the spawn gate one start
//! at a time, and waited for outside it (§16, decision 58; #319).
//!
//! rustic's `RcloneBackend::new` starts `rclone version` and `rclone serve`,
//! and reads the server's output until it says where it serves, all in one
//! call that hands back no child to stop: built inside the gate, it held
//! every other start in the daemon until `rclone` served, however long that
//! took, and built outside it, its starts could inherit another start's
//! pipes, or be inherited. So this starts the server as that call does, in
//! the release the workspace depends on (`rclone.rs`), but holds the gate for
//! each start alone: each start makes its pipes inside the call that starts
//! the child, so they are close-on-exec once it lets go. Once the server says
//! where it serves, the repository is rustic's own REST backend at that
//! address, named `rclone:<path>`, as in rustic's. Unlike rustic's, the
//! starts of one open have [`START_TIMEOUT`] to answer: an `rclone` that
//! hasn't by then is killed, with its process group on Unix, and reaped,
//! and the open fails (#326, decision 206). Dropping a retention read stops
//! its servers the same way, and each REST request has a bounded timeout
//! and no REST retries (#346). On Unix that group is the one a lifeline
//! guard leads, started first, which kills it if this process dies without
//! stopping it (§16, decision 221).

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader};
use std::process::{Child, ChildStderr, ChildStdout, Command, ExitStatus, Stdio};
#[cfg(unix)]
use std::sync::MutexGuard;
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel};
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use bytes::Bytes;
use domain::secrets::{Redactor, SecretValue};
use lifeline::Guard;
use rustic_backend::choose::{BackendChoice, SupportedBackend};
use rustic_backend::util::location_to_type_and_path;
use rustic_backend::{BackendOptions, RestBackend};
use rustic_core::{
    BytesList, CommandInput, CommandInputErrorKind, ErrorKind, FileType, Id, ReadBackend,
    RepositoryBackends, RusticError, RusticResult, WriteBackend,
};

/// What rustic runs when the options name no `rclone-command`.
const DEFAULT_COMMAND: &str = "rclone serve restic --addr localhost:0";

/// What a backend that couldn't be built says first, as rustic says it.
const NOT_LOADED: &str = "Could not load the backend `{name}` at `{location}`. Please check the given backend and try again.";

/// What an `rclone` that couldn't start says, without its command line.
const NOT_STARTED: &str =
    "Could not start rclone. Please check if rclone is installed and working correctly.";

/// What the server writes before the address it serves on.
const SERVING: &str = "Serving restic REST API on ";

/// The most of one line of `rclone`'s output kept: the bytes are another
/// program's, so they never size an allocation unbounded (§13.5).
const MAX_LINE_BYTES: usize = 64 * 1024;

/// The oldest `rclone` that takes the server's user and password from its
/// environment; an older one would serve the repository to anyone on the
/// machine, so rustic refuses it, and so does this.
const OLDEST_VERSION: (u64, u64, u64) = (1, 52, 2);

/// How long the `rclone` starts of one open have, from when the open
/// begins, to serve: `rclone version`'s answer and each server's address.
/// A start that hasn't by then is given up, and its `rclone` killed and
/// reaped (#326). Longer than rclone's own connection timeout
/// (`--contimeout`, a minute by default), so an `rclone` that can't reach
/// its remote says so in its own words first.
const START_TIMEOUT: Duration = Duration::from_secs(120);

/// What a REST request of a retention read has when the repository sets no
/// `timeout`: retention reads config, keys and snapshots, not large packs.
/// It bounds a request even on a connection that stopping the server
/// doesn't close, such as one through a proxy (#346).
const DEFAULT_REQUEST_TIMEOUT: Duration = Duration::from_secs(120);

/// The most a REST request of a retention read has, whatever the
/// repository's `timeout` says: what the read's limit leaves once the
/// starts have had theirs, so a start and one silent request end within
/// the read (decision 58).
const MOST_REQUEST_TIMEOUT: Duration = Duration::from_secs(
    app::maintenance::READ_TIMEOUT
        .as_secs()
        .unsigned_abs()
        .saturating_sub(START_TIMEOUT.as_secs()),
);

const _: () = assert!(
    DEFAULT_REQUEST_TIMEOUT.as_secs() <= MOST_REQUEST_TIMEOUT.as_secs(),
    "rclone startup and a silent first request must end within the retention read timeout"
);

/// The user and password an `rclone` server is started with, and the
/// repository read through it with: random, and secrets of their own, which
/// the evaluation's redactor masks (I4), since rustic may quote the address
/// they are written in.
pub(crate) struct ServerCredentials {
    user: SecretValue,
    password: SecretValue,
}

impl ServerCredentials {
    /// 256 random bits each, in hex.
    pub(crate) fn random() -> Self {
        let random = || SecretValue::new(Id::random().to_hex().as_str());
        Self {
            user: random(),
            password: random(),
        }
    }

    /// Both, for a redactor to mask.
    pub(crate) fn secrets(&self) -> [&SecretValue; 2] {
        [&self.user, &self.password]
    }
}

/// A repository's backends, and the `rclone` servers they reach it through.
/// Dropping it stops the servers.
pub(crate) struct Backends {
    pub(crate) backends: RepositoryBackends,
    _servers: Vec<Rclone>,
}

/// The backends of `of`, as its `to_backends` builds them: the cold half
/// reads `options` and `options-cold`, the hot half `options` and
/// `options-hot`, a half's own option replacing the shared one. A server
/// is started with `credentials`, and its output logged through `redactor`;
/// the starts have [`START_TIMEOUT`] to serve, and `read_servers` lets
/// the caller interrupt direct requests by stopping rclone.
pub(crate) fn backends(
    of: &BackendOptions,
    credentials: &ServerCredentials,
    redactor: &Redactor,
    read_servers: &ReadServers,
) -> RusticResult<Backends> {
    backends_within(of, credentials, redactor, START_TIMEOUT, read_servers)
}

/// [`backends`], with the starts given `within` to serve.
fn backends_within(
    of: &BackendOptions,
    credentials: &ServerCredentials,
    redactor: &Redactor,
    within: Duration,
    read_servers: &ReadServers,
) -> RusticResult<Backends> {
    let mut servers = Vec::new();
    let repository = of.repository.as_ref().ok_or_else(|| {
        RusticError::new(
            ErrorKind::Backend,
            "No repository given. Please make sure, that you have set the repository.",
        )
    })?;
    let mut serving = Serving {
        credentials,
        redactor,
        deadline: Deadline::from_now(within),
        read_servers,
        servers: &mut servers,
    };
    let mut options = of.options.clone();
    options.extend(of.options_cold.clone());
    let cold = serving.backend(repository, options)?;
    let hot = match &of.repo_hot {
        Some(location) => {
            let mut options = of.options.clone();
            options.extend(of.options_hot.clone());
            Some(serving.backend(location, options)?)
        }
        None => None,
    };
    Ok(Backends {
        backends: RepositoryBackends::new(cold, hot),
        _servers: servers,
    })
}

/// How long the `rclone` starts of one open have left to serve.
#[derive(Clone, Copy)]
struct Deadline {
    since: Instant,
    within: Duration,
}

impl Deadline {
    /// `within` from now.
    fn from_now(within: Duration) -> Self {
        Self {
            since: Instant::now(),
            within,
        }
    }

    /// What is left of it: none once it has passed.
    fn left(self) -> Duration {
        self.within.saturating_sub(self.since.elapsed())
    }

    /// A start that is still waiting when it passes is given up, with this.
    fn missed(self, what: &'static str) -> Box<RusticError> {
        RusticError::new(ErrorKind::ExternalCommand, what)
            .attach_context("timeout", format!("{:?}", self.within))
    }
}

/// What the backends of one repository are built with, and the servers
/// started for them so far.
struct Serving<'a> {
    credentials: &'a ServerCredentials,
    redactor: &'a Redactor,
    deadline: Deadline,
    read_servers: &'a ReadServers,
    servers: &'a mut Vec<Rclone>,
}

impl Serving<'_> {
    /// The backend at `location`, as rustic chooses it; an `rclone:` one is
    /// reached through a server this starts.
    fn backend(
        &mut self,
        location: &str,
        options: BTreeMap<String, String>,
    ) -> RusticResult<Arc<dyn WriteBackend>> {
        let (kind, path) = location_to_type_and_path(location)?;
        let built = if kind == SupportedBackend::Rclone {
            self.serve(&path, options)
        } else {
            kind.to_backend(path.clone(), Some(options))
        };
        built.map_err(|error| {
            error
                .prepend_guidance_line(NOT_LOADED)
                .attach_context("name", kind.to_string())
                .attach_context("location", path.to_string())
        })
    }

    /// Starts `rclone` serving `path` as rustic's backend starts it, and the
    /// REST backend that reaches the repository through it.
    fn serve(
        &mut self,
        path: &str,
        options: BTreeMap<String, String>,
    ) -> RusticResult<Arc<dyn WriteBackend>> {
        // Every start below checks, under the gate, that the read is still
        // wanted: a read dropped before it starts no `rclone`.
        let rclone_command = options.get("rclone-command");
        let use_password = match options.get("use-password") {
            Some(value) => value.parse().map_err(|error| {
                RusticError::with_source(
                    ErrorKind::InvalidInput,
                    "Expected 'use-password' to be a boolean, but it was not. Please check the configuration file.",
                    error,
                )
            })?,
            None => true,
        };
        if use_password && rclone_command.is_none() {
            supported_version(Command::new("rclone"), self.deadline, self.read_servers)?;
        }
        let mut rclone_command: CommandInput = rclone_command
            .map_or(DEFAULT_COMMAND, String::as_str)
            .parse()
            .map_err(invalid_command)?;
        rclone_command.append_arg(path.to_owned());
        let user = self.credentials.user.expose();
        let password = self.credentials.password.expose();
        let mut command = Command::new(rclone_command.command());
        if use_password {
            let _ = command
                .env("RCLONE_USER", user)
                .env("RCLONE_PASS", password);
        }
        // Neither this record nor the error below quotes the command line,
        // as rustic's do: one can carry a credential the redactor doesn't
        // know, such as a token typed into `rclone-command` (I4, #874).
        log::debug!("starting rclone");
        let _ = command
            .args(rclone_command.args())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        let mut server = Rclone::spawn(&mut command, self.read_servers, self.deadline, |error| {
            RusticError::with_source(ErrorKind::ExternalCommand, NOT_STARTED, error)
        })?;
        let output = BufReader::new(server.take(|child| child.stderr.take()).ok_or_else(|| {
            RusticError::new(
                ErrorKind::ExternalCommand,
                "Could not get stderr of rclone. Please check if rclone is installed and working correctly.",
            )
        })?);
        // The output is read on a thread of its own from the start, which
        // hands over the address, so the wait for it can end at the
        // deadline whatever the server does meanwhile.
        let rest_url = options.get("rest-url").cloned();
        let (said, heard) = sync_channel(1);
        server.reader = Some(read_output(
            output,
            self.redactor.clone(),
            rest_url.is_none().then_some(said),
        )?);
        let address = match rest_url {
            Some(address) => address,
            None => served_at(&server, &heard, self.deadline)?,
        };
        let url = if use_password {
            let Some(host) = address.strip_prefix("http://") else {
                return Err(RusticError::new(
                    ErrorKind::InputOutput,
                    "Please make sure, the URL `{url}` starts with 'http://'!",
                )
                .attach_context("url", address));
            };
            format!("http://{user}:{password}@{host}")
        } else {
            address
        };
        let timeout = request_timeout(configured_timeout(&options)?);
        let rest = rest_within(&url, options, timeout)?;
        self.servers.push(server);
        Ok(Arc::new(Served {
            location: format!("rclone:{path}"),
            rest,
            read_servers: self.read_servers.clone(),
        }))
    }
}

/// The timeout a repository's options set for each request, as rustic reads
/// it: a duration such as `30s`, a negative one being none at all.
fn configured_timeout(options: &BTreeMap<String, String>) -> RusticResult<Option<Duration>> {
    options
        .get("timeout")
        .map(|value| {
            value
                .parse::<jiff::SignedDuration>()
                .map(|duration| duration.try_into().unwrap_or(Duration::ZERO))
                .map_err(|error| {
                    RusticError::with_source(
                        ErrorKind::InvalidInput,
                        "Could not parse value `{value}` as duration. Invalid value for option `timeout`.",
                        error,
                    )
                    .attach_context("value", value.clone())
                })
        })
        .transpose()
}

/// How long each REST request of a retention read has: the repository's
/// own `timeout` up to [`MOST_REQUEST_TIMEOUT`], and
/// [`DEFAULT_REQUEST_TIMEOUT`] when it sets none (#346).
fn request_timeout(configured: Option<Duration>) -> Duration {
    configured.map_or(DEFAULT_REQUEST_TIMEOUT, |timeout| {
        timeout.min(MOST_REQUEST_TIMEOUT)
    })
}

/// The daemon's REST connection to its own bridge has one attempt. Rclone
/// retries against the remote itself, and rustic's retries and backoff on
/// this side would each start a fresh request timeout against a server that
/// is silent (decision 58).
fn rest_within(
    url: &str,
    mut options: BTreeMap<String, String>,
    timeout: Duration,
) -> RusticResult<RestBackend> {
    options.insert("retry".to_owned(), "off".to_owned());
    options.insert("timeout".to_owned(), format!("{}ns", timeout.as_nanos()));
    RestBackend::new(url, options)
}

/// Whether `error` is a request that ran out of its time: a REST request's
/// timeout, which rustic keeps as the cause of its error (#346).
pub(crate) fn timed_out(error: &(dyn std::error::Error + 'static)) -> bool {
    std::iter::successors(Some(error), |error| error.source())
        .filter_map(|error| error.downcast_ref::<reqwest::Error>())
        .any(reqwest::Error::is_timeout)
}

fn read_expired() -> Box<RusticError> {
    RusticError::new(
        ErrorKind::InputOutput,
        "The rclone repository read timed out.",
    )
}

/// rustic's REST backend at the address an `rclone` server serves on, named
/// as rustic's own `rclone:` backend is named: by the repository's path, as
/// the user wrote it, rather than by the server's port and user, which mean
/// nothing outside this evaluation.
struct Served {
    location: String,
    rest: RestBackend,
    read_servers: ReadServers,
}

impl Served {
    fn request<T>(&self, request: impl FnOnce(&RestBackend) -> RusticResult<T>) -> RusticResult<T> {
        self.read_servers.check_running()?;
        let result = request(&self.rest);
        // A proxy or an independent rest-url may answer even after the
        // server was stopped. Don't keep evaluating an abandoned read.
        self.read_servers.check_running()?;
        result
    }
}

impl ReadBackend for Served {
    fn location(&self) -> String {
        self.location.clone()
    }

    fn list_with_size(&self, tpe: FileType) -> RusticResult<Vec<(Id, u32)>> {
        self.request(|rest| rest.list_with_size(tpe))
    }

    fn read_full(&self, tpe: FileType, id: &Id) -> RusticResult<Bytes> {
        self.request(|rest| rest.read_full(tpe, id))
    }

    fn read_partial(
        &self,
        tpe: FileType,
        id: &Id,
        cacheable: bool,
        offset: u32,
        length: u32,
    ) -> RusticResult<Bytes> {
        self.request(|rest| rest.read_partial(tpe, id, cacheable, offset, length))
    }

    fn warmup_path(&self, tpe: FileType, id: &Id) -> String {
        self.rest.warmup_path(tpe, id)
    }
}

impl WriteBackend for Served {
    fn create(&self) -> RusticResult<()> {
        self.request(|rest| rest.create())
    }

    fn write_bytes(
        &self,
        tpe: FileType,
        id: &Id,
        cacheable: bool,
        content: BytesList,
    ) -> RusticResult<()> {
        self.request(|rest| rest.write_bytes(tpe, id, cacheable, content))
    }

    fn remove(&self, tpe: FileType, id: &Id, cacheable: bool) -> RusticResult<()> {
        self.request(|rest| rest.remove(tpe, id, cacheable))
    }
}

/// A started `rclone` and, on Unix, the guard whose process group it is
/// in (§16, decision 221).
struct Server {
    child: Child,
    #[cfg(unix)]
    guard: lifeline::Guarded,
}

impl Server {
    /// Waits for the killed `rclone` to end, then lets go of its guard,
    /// whose group is dead by now: the guard is reaped last, so its ID,
    /// which names the group, isn't reused while anyone could signal it.
    fn wait(mut self) -> std::io::Result<ExitStatus> {
        self.child.wait()
    }
}

type ServerChild = Mutex<Option<Server>>;

/// The async read owns this guard, and the blocking evaluation owns the
/// registry. A drop kills the servers, with the process groups of their
/// lifeline guards on Unix, without waiting for their exit or for the
/// blocking evaluation that will reap them.
pub(crate) struct StopRead(ReadServers);

impl StopRead {
    /// A read's servers, each started behind a guard `guard` starts, and
    /// what stops them.
    pub(crate) fn new(guard: Arc<Guard>) -> (Self, ReadServers) {
        let servers = ReadServers::new(guard);
        (Self(servers.clone()), servers)
    }
}

impl Drop for StopRead {
    fn drop(&mut self) {
        let children = self
            .0
            .children
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        for child in children
            .into_iter()
            .flatten()
            .filter_map(|child| child.upgrade())
        {
            if let Some(child) = child
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .as_mut()
            {
                kill(child);
            }
        }
    }
}

#[derive(Clone)]
pub(crate) struct ReadServers {
    // None means the caller dropped the read. Weak handles keep process
    // ownership and reaping with the evaluation.
    children: Arc<Mutex<Option<Vec<Weak<ServerChild>>>>>,
    /// What starts each server's guard.
    #[cfg_attr(not(unix), expect(dead_code, reason = "no guard starts off Unix"))]
    guard: Arc<Guard>,
}

impl ReadServers {
    /// The servers of one read, none yet, each to be started behind a
    /// guard `guard` starts.
    pub(crate) fn new(guard: Arc<Guard>) -> Self {
        Self {
            children: Arc::new(Mutex::new(Some(Vec::new()))),
            guard,
        }
    }

    /// Starts a guard, ready by `deadline`, for a server to start in the
    /// group it leads (§16, decision 221): under the gate as any start is,
    /// and waited for outside it. Its grace is none: rclone holds nothing
    /// a SIGTERM would let it put right.
    #[cfg(unix)]
    fn guard(&self, deadline: Deadline) -> RusticResult<lifeline::Guarded> {
        let starting = spawn_gate::hold_with(|held| {
            self.may_start()?;
            self.guard.spawn(held, Duration::ZERO).map_err(guard_failed)
        })?;
        starting.ready(deadline.left()).map_err(guard_failed)
    }

    fn spawn(
        &self,
        command: &mut Command,
        error: impl FnOnce(std::io::Error) -> Box<RusticError>,
    ) -> RusticResult<Child> {
        spawn_gate::hold(|| {
            self.may_start()?;
            command.spawn().map_err(error)
        })
    }

    /// Fails once the read is dropped, or once the process is stopping.
    fn may_start(&self) -> RusticResult<()> {
        self.check_running()?;
        #[cfg(unix)]
        if ACTIVE.closed() {
            return Err(stopping());
        }
        Ok(())
    }

    fn check_running(&self) -> RusticResult<()> {
        self.children
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .map(|_| ())
            .ok_or_else(read_expired)
    }

    fn register(&self, child: &Arc<ServerChild>) -> RusticResult<()> {
        let mut state = self.children.lock().unwrap_or_else(PoisonError::into_inner);
        state
            .as_mut()
            .ok_or_else(read_expired)?
            .push(Arc::downgrade(child));
        Ok(())
    }
}

/// The process groups of the retention commands this process has started
/// and not yet stopped, until shutdown closes them: then `None`, and no
/// command starts any more. Each is the group of a command's lifeline
/// guard, named by the guard's ID, which no other process can take while
/// the guard is unreaped, with the ID of the command started in it, which
/// is its own while the command is unreaped.
#[cfg(unix)]
struct Groups(Mutex<Option<BTreeMap<u32, u32>>>);

// The process runs at most one daemon. These groups belong to that process,
// not to the retention calls (whose blocking tasks can outlive shutdown).
#[cfg(unix)]
static ACTIVE: Groups = Groups(Mutex::new(Some(BTreeMap::new())));

#[cfg(unix)]
impl Groups {
    fn lock(&self) -> MutexGuard<'_, Option<BTreeMap<u32, u32>>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn closed(&self) -> bool {
        self.lock().is_none()
    }

    /// Whether the group `id` leads, and the server `server` started in
    /// it, are taken: not once they are closed.
    fn register(&self, id: u32, server: u32) -> bool {
        self.lock()
            .as_mut()
            .is_some_and(|groups| groups.insert(id, server).is_none())
    }

    /// Kills every group still registered, and its server by its own ID,
    /// in case it left the group, and takes no more. A server is
    /// registered until its stop has killed it, before it is reaped, so
    /// its ID is still its own.
    fn close(&self) {
        if let Some(groups) = self.lock().take() {
            for (id, server) in groups {
                kill_group(id);
                kill_process(server);
            }
        }
    }

    /// Kills `server`'s group, its guard included, and takes the group out
    /// of the registry before letting go of it, so no caller can reap the
    /// guard while a sweep may still signal its ID. The server itself is
    /// killed by its own ID too, in case it left the group (`setsid`): it
    /// is this process's child, unreaped, so its ID is still its own.
    fn kill(&self, server: &mut Server) {
        let mut groups = self.lock();
        let id = server.guard.group();
        kill_group(id);
        let _ = server.child.kill();
        if let Some(groups) = groups.as_mut() {
            let _ = groups.remove(&id);
        }
    }
}

/// Stops every retention `rclone` this process has started and not yet
/// stopped, with its process group, and refuses every later start: called
/// before shutdown can abandon the blocking tasks that own them. Off Unix
/// it does nothing; those commands are stopped as their evaluation ends.
pub fn stop_retention_commands() {
    #[cfg(unix)]
    ACTIVE.close();
}

#[cfg(unix)]
fn stopping() -> Box<RusticError> {
    RusticError::new(
        ErrorKind::ExternalCommand,
        "rclone was not started: retention commands are stopping.",
    )
}

/// Kills `server`, with its guard's process group on Unix.
fn kill(server: &mut Server) {
    #[cfg(unix)]
    ACTIVE.kill(server);
    #[cfg(not(unix))]
    let _ = server.child.kill();
}

/// A started `rclone` and the thread reading its output. Dropping it kills
/// it, with its guard's process group on Unix, reaps it, then lets go of
/// the guard, and joins the reader: what
/// it writes while it stops is logged before the drop returns, inside
/// whatever masking the caller holds (I4), as rustic's own backend does.
struct Rclone {
    child: Arc<ServerChild>,
    reader: Option<JoinHandle<()>>,
}

impl Rclone {
    /// Starts `command`, on Unix in the process group of a lifeline guard
    /// started first and ready by `deadline`, which stops it if this
    /// process dies (§16, decision 221), unless the read is dropped or the
    /// process is stopping, and registers it with both; `error` says why it
    /// couldn't start. Without a guard, it doesn't start.
    fn spawn(
        command: &mut Command,
        read_servers: &ReadServers,
        deadline: Deadline,
        error: impl FnOnce(std::io::Error) -> Box<RusticError>,
    ) -> RusticResult<Self> {
        #[cfg(unix)]
        let server = {
            use std::os::unix::process::CommandExt;
            let guard = read_servers.guard(deadline)?;
            let group = i32::try_from(guard.group())
                .map_err(|group| guard_failed(std::io::Error::other(group)))?;
            let _ = command.process_group(group);
            // Failed, the guard is dropped, which kills its group.
            Server {
                child: read_servers.spawn(command, error)?,
                guard,
            }
        };
        #[cfg(not(unix))]
        let server = {
            let _ = deadline;
            Server {
                child: read_servers.spawn(command, error)?,
            }
        };
        let rclone = Self {
            child: Arc::new(Mutex::new(Some(server))),
            reader: None,
        };
        // Shutdown doesn't wait for a start, which can stall in its `exec`:
        // a start that raced it is refused here, and stopped as it drops.
        #[cfg(unix)]
        rclone.register(&ACTIVE)?;
        read_servers.register(&rclone.child)?;
        Ok(rclone)
    }

    /// Registers its group and its server with `groups`, or fails once
    /// they are closed.
    #[cfg(unix)]
    fn register(&self, groups: &Groups) -> RusticResult<()> {
        let ids = self
            .child
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .map(|server| (server.guard.group(), server.child.id()));
        if ids.is_some_and(|(id, server)| groups.register(id, server)) {
            Ok(())
        } else {
            Err(stopping())
        }
    }

    /// The group its guard leads.
    #[cfg(all(test, unix))]
    fn group(&self) -> Option<u32> {
        self.child
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .map(|server| server.guard.group())
    }

    /// Its process ID.
    #[cfg(all(test, unix))]
    fn pid(&self) -> Option<u32> {
        self.child
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .map(|server| server.child.id())
    }

    /// One of its pipes, taken from the child.
    fn take<T>(&self, pipe: impl FnOnce(&mut Child) -> Option<T>) -> Option<T> {
        self.child
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_mut()
            .and_then(|server| pipe(&mut server.child))
    }

    /// Kills it, with its guard's process group on Unix, and reaps it,
    /// then lets go of the guard, unless that was done already. The group
    /// leaves the registry under the server's lock and before the guard is
    /// let go of, so no sweep signals the ID once it can be reused; the
    /// wait is outside the lock, so a dropped read never waits for it.
    fn reap(&self) -> std::io::Result<Option<ExitStatus>> {
        let server = {
            let mut server = self.child.lock().unwrap_or_else(PoisonError::into_inner);
            server.as_mut().map(kill);
            server.take()
        };
        server.map(Server::wait).transpose()
    }
}

impl Drop for Rclone {
    fn drop(&mut self) {
        let _ = self.reap();
        // Ends with the output: now the group is gone, unless a program
        // that left it still holds the pipe, which this then waits for.
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
    }
}

/// Kills the process `id`. One already gone has nothing left to kill.
#[cfg(unix)]
fn kill_process(id: u32) {
    use nix::sys::signal::{Signal, kill};
    use nix::unistd::Pid;

    if let Ok(pid) = i32::try_from(id) {
        let _ = kill(Pid::from_raw(pid), Signal::SIGKILL);
    }
}

/// Kills the process group `id`. A group already gone has nothing left to
/// kill.
#[cfg(unix)]
fn kill_group(id: u32) {
    use nix::sys::signal::{Signal, killpg};
    use nix::unistd::Pid;

    if let Ok(pid) = i32::try_from(id) {
        let _ = killpg(Pid::from_raw(pid), Signal::SIGKILL);
    }
}

/// Fails unless `rclone`, run as `rclone version`, is [`OLDEST_VERSION`] or
/// newer, or when it hasn't answered by `deadline`. Its start holds the
/// gate, the wait for its answer doesn't. Only its first line is read, and
/// once it is, the version is killed if it is still running, and reaped.
/// It is registered with `read_servers` as a server is, so a dropped read
/// stops it too, and the evaluation stops waiting on it (#346).
fn supported_version(
    mut rclone: Command,
    deadline: Deadline,
    read_servers: &ReadServers,
) -> RusticResult<()> {
    let _ = rclone
        .arg("version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let version = Rclone::spawn(&mut rclone, read_servers, deadline, version_failed)?;
    let first = first_line(
        version.take(|child| child.stdout.take()),
        &version,
        deadline,
    );
    // What it does after its first line is not waited for. An `rclone
    // version` that has exited already is only reaped, after its group is
    // killed: a program it started may still hold its output.
    let _ = version.reap().map_err(version_failed)?;
    // A read dropped meanwhile killed it: what it said is no answer.
    read_servers.check_running()?;
    let first = first?;
    let first = String::from_utf8_lossy(&first);
    match version_of(&first) {
        Some(version) if version >= OLDEST_VERSION => Ok(()),
        Some(_) => Err(RusticError::new(
            ErrorKind::Unsupported,
            "Unsupported rclone version `{version}`. We must not use rclone without authentication! Please upgrade to rclone >= 1.52.2!",
        )
        .attach_context("version", first.trim().to_owned())),
        None => Err(RusticError::new(
            ErrorKind::Internal,
            "Error parsing rclone version `{version}`. This should not happen. Please check the `rclone version` output manually.",
        )
        .attach_context("version", first.trim().to_owned())),
    }
}

/// The version in the first line `rclone version` prints (`rclone v1.65.0`,
/// `rclone v1.66.0-beta.7712.84a8d4f`), as rustic reads it: from its first
/// digit, three numbers and whatever pre-release or build follows them.
fn version_of(first_line: &str) -> Option<(u64, u64, u64)> {
    let version = first_line
        .trim()
        .trim_start_matches(|c: char| !c.is_ascii_digit());
    let core = version.split(['-', '+']).next().unwrap_or(version);
    let mut numbers = core.split('.').map(|number| {
        let leading_zero = number.len() > 1 && number.starts_with('0');
        let digits = !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit());
        (digits && !leading_zero)
            .then(|| number.parse::<u64>().ok())
            .flatten()
    });
    let version = (numbers.next()??, numbers.next()??, numbers.next()??);
    numbers.next().is_none().then_some(version)
}

/// The failure of an `rclone-command` that could not be split into
/// arguments: why, never the line. rustic's error quotes the line, which
/// can carry a credential the redactor doesn't know, such as a token typed
/// into it (I4, #874).
fn invalid_command(error: CommandInputErrorKind) -> Box<RusticError> {
    const INVALID: &str =
        "Expected rclone command to be valid, but it was not. Please check the configuration file.";
    match error {
        CommandInputErrorKind::SplittingArgumentsFailed { source, .. } => {
            RusticError::with_source(ErrorKind::InvalidInput, INVALID, source)
        }
        // Splitting is the only failure of a parse; whatever rustic adds
        // later may quote the line too.
        _ => RusticError::new(ErrorKind::InvalidInput, INVALID),
    }
}

/// `error` of rustic's own `rclone:` backend, which a worker builds, without
/// the command line it quotes: in place of rustic's failure to start
/// `rclone`, which quotes the line, the engine's own words and the system's
/// reason; in place of rustic's failure to split the line, which quotes it
/// in its cause, the reason alone. A line can carry a credential the
/// redactor doesn't know, such as a token typed into `rclone-command` (I4,
/// #874). Any other error is left as it is.
pub(crate) fn without_command(error: Box<RusticError>) -> Box<RusticError> {
    let cause = std::error::Error::source(&*error);
    if error.context_value("rclone_command").is_some() {
        let reason = cause.map(ToString::to_string).unwrap_or_default();
        let started = RusticError::with_source(ErrorKind::ExternalCommand, NOT_STARTED, reason);
        return match (error.context_value("name"), error.context_value("location")) {
            (Some(name), Some(location)) => started
                .prepend_guidance_line(NOT_LOADED)
                .attach_context("name", name.to_owned())
                .attach_context("location", location.to_owned()),
            _ => started,
        };
    }
    match cause.and_then(|cause| cause.downcast_ref::<CommandInputErrorKind>()) {
        Some(CommandInputErrorKind::SplittingArgumentsFailed { source, .. }) => {
            let reason = source.to_string();
            error.attach_source(reason)
        }
        _ => error,
    }
}

/// The failure of a lifeline guard that could not start, or didn't say it
/// was ready in time: Ladderback's own, not the person's `rclone`.
#[cfg(unix)]
fn guard_failed(error: std::io::Error) -> Box<RusticError> {
    RusticError::with_source(
        ErrorKind::ExternalCommand,
        "Could not start Ladderback's guard for rclone, which stops rclone if Ladderback ends without stopping it. Please check that Ladderback's program is still where it was started from, then try again.",
        error,
    )
}

/// The failure of an `rclone version` that could not be run or read.
fn version_failed(error: std::io::Error) -> Box<RusticError> {
    RusticError::with_source(
        ErrorKind::ExternalCommand,
        "Experienced an error while running `rclone version` command. Please check if rclone is installed correctly and is in your PATH.",
        error,
    )
}

/// The first line `rclone version` writes on `stdout`, read on a thread of
/// its own so the wait for it ends at `deadline`; a version still silent
/// then is killed, with its process group on Unix, and reaped, which ends
/// its output, and so the thread, which is joined before this returns. An
/// output that ends first is an empty line.
fn first_line(
    stdout: Option<ChildStdout>,
    version: &Rclone,
    deadline: Deadline,
) -> RusticResult<Vec<u8>> {
    let stdout = stdout.ok_or_else(|| {
        RusticError::new(
            ErrorKind::ExternalCommand,
            "Could not get the output of `rclone version`. Please check if rclone is installed correctly and is in your PATH.",
        )
    })?;
    let (said, heard) = sync_channel(1);
    let reader = read_first_line(stdout, said)?;
    let answer = heard.recv_timeout(deadline.left());
    if answer.is_err() {
        let _ = version.reap();
    }
    let _ = reader.join();
    match answer {
        Ok(read) => read.map_err(version_failed),
        Err(RecvTimeoutError::Timeout) => Err(deadline.missed(
            "`rclone version` did not answer within {timeout}. Please check if rclone is installed and working correctly.",
        )),
        // The thread ended without a word, which only a panic does.
        Err(RecvTimeoutError::Disconnected) => Err(RusticError::new(
            ErrorKind::Internal,
            "Could not read the output of `rclone version`.",
        )),
    }
}

/// Reads the first line of `stdout` on a thread of its own and sends it
/// through `said`.
fn read_first_line(
    stdout: ChildStdout,
    said: SyncSender<std::io::Result<Vec<u8>>>,
) -> RusticResult<JoinHandle<()>> {
    std::thread::Builder::new()
        .name("rclone-version".to_owned())
        .spawn(move || {
            let mut stdout = BufReader::new(stdout);
            let mut first = Vec::new();
            let read = read_line(&mut stdout, &mut first);
            // Handed over first, so an answer that came in time is never
            // late for waiting on the gate below.
            let _ = said.send(read.map(|_| first));
            // The rest of its output is not read: letting go of the pipe
            // ends any write of it. Through the gate, so no start in flight
            // holds a copy of its read end that would keep the write going
            // (decision 58).
            spawn_gate::hold(|| drop(stdout));
        })
        .map_err(|error| {
            RusticError::with_source(
                ErrorKind::Internal,
                "Could not start reading the output of `rclone version`.",
                error,
            )
        })
}

/// Waits until the server says where it serves, and returns that address,
/// for as long as `deadline` leaves. A server that hasn't said by then is
/// given up, and stopped and reaped as its [`Rclone`] is dropped.
fn served_at(
    server: &Rclone,
    heard: &Receiver<std::io::Result<String>>,
    deadline: Deadline,
) -> RusticResult<String> {
    match heard.recv_timeout(deadline.left()) {
        Ok(Ok(address)) => Ok(address),
        Ok(Err(error)) => Err(RusticError::with_source(
            ErrorKind::InputOutput,
            "Experienced an error while reading rclone output. Please check if rclone is installed and working correctly.",
            error,
        )),
        Err(RecvTimeoutError::Timeout) => Err(deadline.missed(
            "rclone did not say where it serves within {timeout}. Please check if rclone can reach the repository and is working correctly.",
        )),
        Err(RecvTimeoutError::Disconnected) => {
            // Its output ended: it exited, or it never will say. Killing an
            // `rclone` that has exited keeps the status it exited with.
            let status = server.reap().map_err(|error| {
                RusticError::with_source(
                    ErrorKind::ExternalCommand,
                    "Experienced an error while running rclone. Please check if rclone is installed and working correctly.",
                    error,
                )
            })?;
            Err(RusticError::new(
                ErrorKind::ExternalCommand,
                "rclone exited before it could start the REST server: `{exit_status}`. Please check the exit status for more information.",
            )
            .attach_context("exit_status", status.map_or_else(String::new, |status| status.to_string())))
        }
    }
}

/// The address a line of the server's says it serves on, as rustic reads
/// it: what follows [`SERVING`], without the brackets rclone 1.61 and later
/// put around it.
fn address_in(line: &str) -> Option<String> {
    let at = line.find(SERVING)?;
    let address = line.get(at + SERVING.len()..)?;
    Some(address.trim_end().trim_matches(['[', ']']).to_owned())
}

/// Reads the server's output on a thread of its own, so a full pipe never
/// stops it, and logs each line, masked (I4). Until `serving` has an
/// address, the first line that says where the server serves goes to it,
/// unlogged, as rustic leaves it, and so does a failure to read; with no
/// `serving`, every line is logged. The thread ends when the output does;
/// [`Rclone`]'s stop waits for that after killing the group.
fn read_output(
    mut output: BufReader<ChildStderr>,
    redactor: Redactor,
    mut serving: Option<SyncSender<std::io::Result<String>>>,
) -> RusticResult<JoinHandle<()>> {
    std::thread::Builder::new()
        .name("rclone-output".to_owned())
        .spawn(move || {
            let mut line = Vec::new();
            loop {
                match read_line(&mut output, &mut line) {
                    Ok(Some(cut)) => {
                        // Looked for only until it is handed over.
                        let address = serving
                            .as_ref()
                            .and_then(|_| address_in(&String::from_utf8_lossy(&line)));
                        match address {
                            Some(address) => {
                                if let Some(said) = serving.take() {
                                    let _ = said.send(Ok(address));
                                }
                            }
                            None => log_line(&line, cut, &redactor),
                        }
                    }
                    Ok(None) => break,
                    Err(error) => {
                        if let Some(said) = serving.take() {
                            let _ = said.send(Err(error));
                        }
                        break;
                    }
                }
                line.clear();
            }
        })
        .map_err(|error| {
            RusticError::with_source(
                ErrorKind::Internal,
                "Could not start reading rclone's output.",
                error,
            )
        })
}

/// Reads one line of `reader` into `line`, without its newline: the first
/// [`MAX_LINE_BYTES`] bytes of it. The rest of a longer line is read and
/// dropped, never held. `Some(cut)` is a line, `cut` whether it was longer
/// than that or ended without its newline; `None` is the end of the output.
fn read_line(reader: &mut impl BufRead, line: &mut Vec<u8>) -> std::io::Result<Option<bool>> {
    let mut cut = false;
    loop {
        let available = reader.fill_buf()?;
        if available.is_empty() {
            // A last line without its newline counts, as a cut one.
            return Ok((!line.is_empty() || cut).then_some(true));
        }
        let newline = available.iter().position(|&byte| byte == b'\n');
        let content = newline.unwrap_or(available.len());
        let taken = newline.map_or(available.len(), |at| at.saturating_add(1));
        let room = MAX_LINE_BYTES.saturating_sub(line.len());
        cut |= content > room;
        line.extend_from_slice(available.get(..content.min(room)).unwrap_or_default());
        reader.consume(taken);
        if newline.is_some() {
            return Ok(Some(cut));
        }
    }
}

/// Logs a line of the server's output, masked: as a cut text when it was
/// cut, so a secret the cut went through leaves nothing behind (I4).
fn log_line(line: &[u8], cut: bool, redactor: &Redactor) {
    let text = masked(line, cut, redactor);
    if !text.is_empty() {
        log::info!("rclone output: {text}");
    }
}

/// A line of the server's output as it is logged.
fn masked(line: &[u8], cut: bool, redactor: &Redactor) -> String {
    if cut {
        redactor.redact_cut(line)
    } else {
        redactor.redact(String::from_utf8_lossy(line).trim_end())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    testkit::guard_entry!();

    /// The servers of a read, each started behind a guard that is this
    /// test binary.
    fn servers() -> ReadServers {
        ReadServers::new(Arc::new(lifeline_guard()))
    }

    /// [`servers`], and what stops them.
    fn stop_read() -> (StopRead, ReadServers) {
        let servers = servers();
        (StopRead(servers.clone()), servers)
    }

    #[test]
    fn the_version_is_read_from_its_first_digit_without_its_pre_release() {
        assert_eq!(version_of("rclone v1.65.0\n"), Some((1, 65, 0)));
        assert_eq!(
            version_of("rclone v1.66.0-beta.7712.84a8d4f"),
            Some((1, 66, 0))
        );
        assert_eq!(version_of("rclone v1.52.2+build"), Some((1, 52, 2)));
    }

    #[test]
    fn a_version_that_is_not_three_numbers_is_none() {
        assert_eq!(version_of("rclone v1.65"), None);
        assert_eq!(version_of("rclone v1.65.0.1"), None);
        assert_eq!(version_of("rclone v1.6x.0"), None);
        assert_eq!(version_of("rclone v1.065.0"), None);
        assert_eq!(version_of("rclone"), None);
    }

    #[test]
    fn the_oldest_supported_version_is_1_52_2() {
        assert!(version_of("rclone v1.52.2").unwrap() >= OLDEST_VERSION);
        assert!(version_of("rclone v1.52.1").unwrap() < OLDEST_VERSION);
        assert!(version_of("rclone v1.9.9").unwrap() < OLDEST_VERSION);
        assert!(version_of("rclone v2.0.0").unwrap() >= OLDEST_VERSION);
    }

    #[test]
    fn the_address_follows_the_serving_line_without_its_brackets() {
        assert_eq!(
            address_in("2026/11/12 NOTICE: Serving restic REST API on [http://127.0.0.1:53682/]\n"),
            Some("http://127.0.0.1:53682/".to_owned())
        );
        assert_eq!(
            address_in("NOTICE: Serving restic REST API on http://[::1]:53682/\n"),
            Some("http://[::1]:53682/".to_owned())
        );
        assert_eq!(address_in("NOTICE: Config file not found\n"), None);
    }

    /// `rclone version` run by `sh`: `script` is what it does, and the
    /// `version` argument is its `$1`.
    #[cfg(unix)]
    fn rclone_version(script: &str) -> Command {
        let mut command = Command::new("sh");
        let _ = command.args(["-c", script, "sh"]);
        command
    }

    /// What the tests below give a start that never answers: long enough
    /// for the stand-in to say who it is on a loaded machine, and well short
    /// of the 10 s it would take to give up by itself.
    #[cfg(unix)]
    const START: std::time::Duration = std::time::Duration::from_secs(3);

    /// The deadline of a start that answers: a minute, so a loaded machine
    /// never makes one late.
    #[cfg(unix)]
    fn in_time() -> Deadline {
        Deadline::from_now(std::time::Duration::from_secs(60))
    }

    /// Whether the process whose id the stand-in wrote to `pid` is still
    /// running, or exited but unreaped: `kill -0` finds both.
    #[cfg(unix)]
    fn alive(pid: &std::path::Path) -> bool {
        let pid = std::fs::read_to_string(pid).expect("the stand-in wrote its process id");
        let mut probe = Command::new("kill");
        let _ = probe.args(["-0", pid.trim()]).stderr(Stdio::null());
        spawn_gate::hold(|| probe.spawn())
            .unwrap()
            .wait()
            .unwrap()
            .success()
    }

    /// An `rclone version` that never answers is given up at the start's
    /// deadline, and killed and reaped, rather than waited for until it
    /// exits by itself (#326).
    #[cfg(unix)]
    #[test]
    fn an_rclone_version_that_never_answers_is_stopped_at_the_deadline() {
        let scratch = tempfile::tempdir().unwrap();
        let pid = scratch.path().join("pid");
        // `version` follows the file as `$2`.
        let mut command = rclone_version("echo $$ > \"$1\"; exec sleep 10");
        let _ = command.arg(&pid);
        let given_up = supported_version(command, Deadline::from_now(START), &servers())
            .expect_err("a version that never answers is no version");
        assert!(
            given_up.to_string().contains("did not answer within 3s"),
            "{given_up}"
        );
        assert!(
            !alive(&pid),
            "the rclone version stand-in is still running, or unreaped"
        );
    }

    /// An `rclone version` that answers but never exits is not waited for
    /// either: its first line is all that is read of it (#326).
    #[cfg(unix)]
    #[test]
    fn an_rclone_version_that_answers_but_never_exits_is_stopped() {
        let scratch = tempfile::tempdir().unwrap();
        let pid = scratch.path().join("pid");
        let mut command =
            rclone_version("echo $$ > \"$1\"; echo \"rclone v1.65.0\"; exec sleep 10");
        let _ = command.arg(&pid);
        let since = std::time::Instant::now();
        supported_version(command, Deadline::from_now(START), &servers()).unwrap();
        assert!(
            since.elapsed() < START,
            "the answer was taken only once the stand-in exited"
        );
        assert!(
            !alive(&pid),
            "the rclone version stand-in is still running, or unreaped"
        );
    }

    /// An `rclone` that never says where it serves is given up at the start's
    /// deadline, killed and reaped, and the open ends: neither the thread
    /// that opened the repository nor the one reading the server's output is
    /// left waiting on it, and no `rclone` is left running (#326).
    #[cfg(unix)]
    #[test]
    fn an_rclone_that_never_serves_is_stopped_at_the_deadline() {
        let scratch = tempfile::tempdir().unwrap();
        let pid = scratch.path().join("pid");
        // rustic appends the repository's path as the last argument.
        let stand_in = format!(
            "sh -c 'echo $$ > \"$1\"; exec sleep 10' sh '{}'",
            pid.display()
        );
        let options = BackendOptions::default()
            .repository("rclone:demo-remote:repo".to_owned())
            .options(BTreeMap::from([("rclone-command".to_owned(), stand_in)]));
        let credentials = ServerCredentials::random();
        let redactor = Redactor::new(credentials.secrets());
        let Err(given_up) = backends_within(&options, &credentials, &redactor, START, &servers())
        else {
            panic!("an rclone that never says where it serves serves nothing");
        };
        assert!(
            given_up
                .to_string()
                .contains("did not say where it serves within 3s"),
            "{given_up}"
        );
        assert!(
            !alive(&pid),
            "the rclone stand-in is still running, or unreaped"
        );
    }

    /// The most the re-run of a test in [`in_no_proxy_process`] may take:
    /// each such test bounds its own waits well inside it.
    #[cfg(unix)]
    const RE_RUN: Duration = Duration::from_secs(60);

    /// Runs `test` again in a process of its own, with loopback outside any
    /// proxy, and fails unless it passes within [`RE_RUN`]: `true` here, and
    /// `false` in that process, which then runs the test itself.
    #[cfg(unix)]
    fn in_no_proxy_process(test: &str) -> bool {
        const ISOLATED: &str = "LADDERBACK_TEST_RCLONE_NO_PROXY";
        if std::env::var_os(ISOLATED).is_some() {
            return false;
        }
        // Its output goes to a file, so nothing has to read a pipe while
        // this waits for it to end.
        let output = tempfile::tempfile().unwrap();
        let mut command = Command::new(std::env::current_exe().unwrap());
        command
            .args(["--exact", test, "--nocapture"])
            .env(ISOLATED, "1")
            .env("NO_PROXY", "127.0.0.1")
            .env("no_proxy", "127.0.0.1")
            .stdout(output.try_clone().unwrap())
            .stderr(output.try_clone().unwrap());
        let mut child = spawn_gate::hold(|| command.spawn()).unwrap();
        let since = Instant::now();
        let status = loop {
            if let Some(status) = child.try_wait().unwrap() {
                break Some(status);
            }
            if since.elapsed() > RE_RUN {
                child.kill().unwrap();
                child.wait().unwrap();
                break None;
            }
            std::thread::sleep(Duration::from_millis(50));
        };
        let mut said = String::new();
        let mut output = output;
        std::io::Seek::rewind(&mut output).unwrap();
        std::io::Read::read_to_string(&mut output, &mut said).unwrap();
        assert!(
            status.is_some_and(|status| status.success()),
            "{test} ended with {status:?}:\n{said}"
        );
        true
    }

    /// How long a test below waits for a read to reach the endpoint it
    /// stands in for: the `sh` start alone, so generous on a loaded machine.
    #[cfg(unix)]
    const REACHED: Duration = Duration::from_secs(10);

    /// Waits until the read reaches `listener`, for at most [`REACHED`], and
    /// returns its connection.
    #[cfg(unix)]
    fn reached(listener: &std::net::TcpListener, what: &str) -> std::net::TcpStream {
        let since = Instant::now();
        loop {
            match listener.accept() {
                Ok((socket, _)) => break socket,
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    assert!(since.elapsed() < REACHED, "the read never reached {what}");
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(error) => panic!("accepting the read: {error}"),
            }
        }
    }

    /// The server announces its address and then accepts a request without
    /// answering it. The read ends at the repository's own `timeout`, as a
    /// timeout, without rustic's retries, and reaps the server even while
    /// the connection is still open (#346).
    #[cfg(unix)]
    #[test]
    fn a_serving_rclone_that_never_answers_is_reaped_by_the_read_deadline() {
        use std::net::TcpListener;
        use std::sync::mpsc::channel;

        if in_no_proxy_process(
            "rclone::tests::a_serving_rclone_that_never_answers_is_reaped_by_the_read_deadline",
        ) {
            return;
        }

        let scratch = tempfile::tempdir().unwrap();
        let pid = scratch.path().join("pid");
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let address = listener.local_addr().unwrap();
        let stand_in = format!(
            "sh -c 'echo $$ > \"$1\"; echo \"Serving restic REST API on http://{address}/\" >&2; exec sleep 60' sh '{}'",
            pid.display()
        );
        // With its 4 retries, rustic would take 5 s of requests and 15 s of
        // backoff between them; with none, the read ends after 1 s.
        let options = BackendOptions::default()
            .repository("rclone:demo-remote:repo".to_owned())
            .options(BTreeMap::from([
                ("rclone-command".to_owned(), stand_in),
                ("timeout".to_owned(), "1s".to_owned()),
                ("retry".to_owned(), "4".to_owned()),
            ]));
        let (finished, answer) = channel();
        let read = std::thread::spawn(move || {
            let credentials = ServerCredentials::random();
            let redactor = Redactor::new(credentials.secrets());
            let result = (|| {
                let backends =
                    backends_within(&options, &credentials, &redactor, START, &servers())?;
                backends.backends.repository().list_with_size(FileType::Key)
            })();
            finished.send(result).ok();
        });

        let _connection = reached(&listener, "rclone");
        let since = Instant::now();
        let given_up = answer
            .recv_timeout(Duration::from_secs(8))
            .expect("the read is still blocked long after its timeout")
            .expect_err("the rclone stand-in never answered");
        assert!(
            since.elapsed() >= Duration::from_millis(900),
            "the read ended before its timeout: {given_up}"
        );
        assert!(timed_out(&*given_up), "{given_up:?}");
        read.join().unwrap();
        assert!(!alive(&pid), "the rclone stand-in was not reaped");
    }

    /// A request whose connection is refused failed, but not for lack of
    /// time: only a timeout is told as one.
    #[cfg(unix)]
    #[test]
    fn a_refused_connection_is_not_a_timeout() {
        use std::net::TcpListener;

        if in_no_proxy_process("rclone::tests::a_refused_connection_is_not_a_timeout") {
            return;
        }
        // A port just let go of: nothing listens on it.
        let address = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap();
        let refused = rest_within(&format!("http://{address}/"), BTreeMap::new(), START)
            .unwrap()
            .list_with_size(FileType::Key)
            .expect_err("nothing listens there");
        assert!(!timed_out(&*refused), "{refused:?}");
    }

    #[test]
    fn a_request_has_the_repository_s_timeout_up_to_what_the_read_leaves() {
        let most = MOST_REQUEST_TIMEOUT;
        assert_eq!(most, Duration::from_secs(8 * 60), "10 minutes less 2");
        let second = Duration::from_secs(1);
        assert_eq!(request_timeout(Some(second)), second, "smaller");
        assert_eq!(request_timeout(Some(most)), most, "equal");
        assert_eq!(request_timeout(Some(most + second)), most, "larger");
        assert_eq!(
            request_timeout(Some(Duration::from_secs(30 * 60))),
            most,
            "much larger"
        );
        assert_eq!(
            request_timeout(None),
            Duration::from_secs(120),
            "absent: 2 minutes"
        );
    }

    #[test]
    fn the_repository_s_timeout_is_read_as_rustic_reads_it() {
        let of = |value: &str| {
            configured_timeout(&BTreeMap::from([("timeout".to_owned(), value.to_owned())]))
        };
        assert_eq!(of("30s").unwrap(), Some(Duration::from_secs(30)));
        assert_eq!(of("2m").unwrap(), Some(Duration::from_secs(120)));
        assert_eq!(of("-5s").unwrap(), Some(Duration::ZERO), "negative");
        let refused = of("soon").expect_err("not a duration");
        assert!(refused.to_string().contains("`soon`"), "{refused}");
        assert_eq!(configured_timeout(&BTreeMap::new()).unwrap(), None);
    }

    /// A read dropped after its registry stopped taking servers starts none:
    /// a server started as the read is dropped is refused, and so stopped
    /// by its own drop (#346).
    #[test]
    fn a_dropped_read_takes_no_more_servers() {
        let (stop, read_servers) = stop_read();
        let child: Arc<ServerChild> = Arc::new(Mutex::new(None));
        read_servers.register(&child).unwrap();
        drop(stop);
        let refused = read_servers.register(&child).unwrap_err();
        assert!(refused.to_string().contains("read timed out"), "{refused}");
        let mut never = Command::new("true");
        let refused = read_servers
            .spawn(&mut never, version_failed)
            .expect_err("a dropped read starts nothing");
        assert!(refused.to_string().contains("read timed out"), "{refused}");
    }

    /// Dropping the read stops an `rclone version` still waited for, as it
    /// stops a server: the evaluation stops waiting on it at once rather than
    /// at the start's deadline, and no `rclone` is left running (#346).
    #[cfg(unix)]
    #[test]
    fn dropping_the_read_stops_an_rclone_version_still_waited_for() {
        use std::sync::mpsc::channel;

        let scratch = tempfile::tempdir().unwrap();
        let pid = scratch.path().join("pid");
        let mut command = rclone_version("echo $$ > \"$1\"; exec sleep 60");
        let _ = command.arg(&pid);
        let (stop, read_servers) = stop_read();
        let (finished, answer) = channel();
        let checking = std::thread::spawn(move || {
            finished
                .send(supported_version(command, in_time(), &read_servers))
                .ok();
        });
        let since = Instant::now();
        while std::fs::read_to_string(&pid).map_or(true, |pid| pid.trim().is_empty()) {
            assert!(since.elapsed() < REACHED, "rclone version never started");
            std::thread::sleep(Duration::from_millis(10));
        }
        drop(stop);
        let given_up = answer
            .recv_timeout(Duration::from_secs(10))
            .expect("the version is still waited for after the read was dropped")
            .expect_err("a dropped read has no version");
        assert!(
            given_up.to_string().contains("read timed out"),
            "{given_up}"
        );
        checking.join().unwrap();
        assert!(!alive(&pid), "rclone version is still running, or unreaped");
    }

    /// Cancel the real adapter while the announced server owns a silent
    /// connection. The 2-minute HTTP limit cannot account for this cleanup.
    #[cfg(unix)]
    #[test]
    fn dropping_retention_stops_the_server_serving_its_in_flight_read() {
        use std::io::Read;
        use std::net::TcpListener;
        use std::path::PathBuf;

        use app::ports::{RepositoryAccess, Retention};
        use domain::planning::RetentionPolicy;

        const NAME: &str =
            "rclone::tests::dropping_retention_stops_the_server_serving_its_in_flight_read";
        const STAND_IN: &str = "LADDERBACK_TEST_RCLONE_STAND_IN";
        if let Some(scratch) = std::env::var_os(STAND_IN) {
            let scratch = PathBuf::from(scratch);
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            std::fs::write(scratch.join("pid"), std::process::id().to_string()).unwrap();
            eprintln!("{SERVING}http://{}/", listener.local_addr().unwrap());
            let (mut stream, _) = listener.accept().unwrap();
            stream.read_exact(&mut [0]).unwrap();
            std::fs::write(scratch.join("asked"), b"").unwrap();
            // Outlive the test's 10 s check by far, so only the dropped
            // read's kill can end it within that window.
            std::thread::sleep(Duration::from_secs(60));
            drop(stream);
            return;
        }
        if in_no_proxy_process(NAME) {
            return;
        }

        let scratch = tempfile::tempdir().unwrap();
        let exe = std::env::current_exe().unwrap();
        let stand_in = format!(
            "env {STAND_IN}='{}' '{}' --exact --nocapture {NAME} --skip",
            scratch.path().display(),
            exe.display(),
        );
        let access = RepositoryAccess {
            repository: "rclone:demo-remote:repo".to_owned(),
            options: BTreeMap::from([("rclone-command".to_owned(), stand_in)]),
            password: SecretValue::new("CANARY-retention-password"),
            repo_hot: None,
            options_cold: BTreeMap::new(),
            options_hot: BTreeMap::new(),
            entry: None,
            secrets: Vec::new(),
            id: None,
        };
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async {
            let policy = RetentionPolicy::default();
            let retention = crate::RusticRetention::new(lifeline_guard());
            let mut read = Box::pin(retention.removes(&access, &policy, &[]));
            let asked = scratch.path().join("asked");
            tokio::select! {
                result = &mut read => panic!("retention ended before cancellation: {result:?}"),
                result = tokio::time::timeout(REACHED, async {
                    while !asked.exists() {
                        tokio::time::sleep(Duration::from_millis(10)).await;
                    }
                }) => result.expect("the read never reached rclone"),
            }
            drop(read);
            let pid = scratch.path().join("pid");
            tokio::time::timeout(REACHED, async {
                while alive(&pid) {
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
            })
            .await
            .expect("dropping retention did not stop and reap rclone");
        });
        // Dropping a runtime waits for its blocking jobs. Observe that it
        // finishes rather than using shutdown_timeout, which could detach.
        let (finished, ended) = std::sync::mpsc::channel();
        let shutdown = std::thread::spawn(move || {
            drop(runtime);
            finished.send(()).unwrap();
        });
        ended
            .recv_timeout(REACHED)
            .expect("the blocking evaluation did not end");
        shutdown.join().unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_response_from_an_independent_rest_endpoint_cannot_continue_a_canceled_read() {
        use std::io::Write;
        use std::net::TcpListener;
        use std::sync::mpsc::channel;

        const NAME: &str = "rclone::tests::a_response_from_an_independent_rest_endpoint_cannot_continue_a_canceled_read";
        if in_no_proxy_process(NAME) {
            return;
        }
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let address = listener.local_addr().unwrap();
        let (stop, read_servers) = stop_read();
        let backend = Served {
            location: "rclone:demo-remote:repo".to_owned(),
            // Long enough that the request never times out before the test
            // answers it, however loaded the machine.
            rest: rest_within(
                &format!("http://{address}/"),
                BTreeMap::new(),
                Duration::from_secs(60),
            )
            .unwrap(),
            read_servers,
        };
        let (finished, answer) = channel();
        let read = std::thread::spawn(move || {
            let result = backend.list_with_size(FileType::Key);
            finished
                .send((backend, result))
                .unwrap_or_else(|_| panic!("the test stopped waiting"));
        });
        let mut socket = reached(&listener, "the endpoint");
        socket.set_nonblocking(false).unwrap();
        socket.set_read_timeout(Some(REACHED)).unwrap();
        let mut request = BufReader::new(&socket);
        let mut line = String::new();
        loop {
            line.clear();
            let bytes = request.read_line(&mut line).unwrap();
            assert_ne!(bytes, 0, "the request ended before its headers");
            if line == "\r\n" {
                break;
            }
        }
        drop(stop);
        socket
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n[]")
            .unwrap();
        let (backend, result) = answer.recv_timeout(REACHED).unwrap();
        assert!(result.unwrap_err().to_string().contains("read timed out"));
        assert!(
            backend
                .list_with_size(FileType::Key)
                .unwrap_err()
                .to_string()
                .contains("read timed out")
        );
        assert_eq!(
            listener.accept().unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock
        );
        read.join().unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_wrapped_rclone_version_stops_its_child_at_the_deadline() {
        // The shell stays around to wait; sleep inherits the version's stdout
        // and holds it open until it dies. On failure it expires on its own.
        let command = rclone_version("sleep 5 & wait");
        let deadline = Deadline::from_now(START);
        let error = supported_version(command, deadline, &servers())
            .expect_err("the wrapper never answers");
        assert!(
            error.to_string().contains("did not answer within 3s"),
            "{error}"
        );
        assert!(
            deadline.since.elapsed() < START + Duration::from_secs(1),
            "the stand-in held the version pipe more than a second past the deadline"
        );
    }

    // Unlike signal 0, ps distinguishes an orphan that has exited but whose
    // new parent hasn't reaped it, which can happen in a container.
    #[cfg(unix)]
    fn wait_for_process_state(pid: &std::path::Path, start: Instant, ready: impl Fn(&str) -> bool) {
        let pid = std::fs::read_to_string(pid).unwrap();
        loop {
            let mut ps = Command::new("ps");
            let _ = ps
                .args(["-o", "stat=", "-p", pid.trim()])
                .stdout(Stdio::piped());
            let output = spawn_gate::hold(|| ps.spawn())
                .unwrap()
                .wait_with_output()
                .unwrap();
            let state = std::str::from_utf8(&output.stdout).unwrap().trim();
            assert!(
                start.elapsed() < Duration::from_secs(1),
                "process {} did not change state in one second: {state}",
                pid.trim()
            );
            if ready(state) {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_wrapped_rclone_version_stops_its_child_after_a_valid_answer() {
        let scratch = tempfile::tempdir().unwrap();
        let pid = scratch.path().join("child");
        let mut command =
            rclone_version(r#"sleep 5 >/dev/null & echo "$!" > "$1"; echo "rclone v1.65.0"; wait"#);
        let _ = command.arg(&pid);
        let since = Instant::now();
        supported_version(command, in_time(), &servers()).unwrap();
        wait_for_process_state(&pid, since, |state| {
            state.is_empty() || state.starts_with('Z')
        });
    }

    #[cfg(unix)]
    fn wrapped_server(script: &str) -> BackendOptions {
        BackendOptions::default()
            .repository("rclone:demo-remote:repo".to_owned())
            .options(BTreeMap::from([(
                "rclone-command".to_owned(),
                format!("sh -c '{script}' sh"),
            )]))
    }

    #[cfg(unix)]
    #[test]
    fn a_wrapped_rclone_server_stops_its_child_at_the_deadline() {
        let options = wrapped_server("sleep 5 & wait");
        let credentials = ServerCredentials::random();
        let redactor = Redactor::new(credentials.secrets());
        let since = Instant::now();
        let Err(error) = backends_within(&options, &credentials, &redactor, START, &servers())
        else {
            panic!("the wrapper never says where it serves");
        };
        assert!(
            error
                .to_string()
                .contains("did not say where it serves within 3s"),
            "{error}"
        );
        assert!(
            since.elapsed() < START + Duration::from_secs(1),
            "the stand-in held the server pipe more than a second past the deadline"
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_wrapped_rclone_server_stops_its_child_when_the_backends_are_dropped() {
        let scratch = tempfile::tempdir().unwrap();
        let leader = scratch.path().join("leader");
        let child = scratch.path().join("child");
        let options = wrapped_server(&format!(
            r#"echo "$$" > "{}"; (echo "Serving restic REST API on http://127.0.0.1:1/" >&2; exec sleep 5) & echo "$!" > "{}"; exit 0"#,
            leader.display(),
            child.display(),
        ));
        let credentials = ServerCredentials::random();
        let redactor = Redactor::new(credentials.secrets());
        let backends = backends(&options, &credentials, &redactor, &servers()).unwrap();
        wait_for_process_state(&leader, Instant::now(), |state| state.starts_with('Z'));
        let since = Instant::now();
        drop(backends);
        assert!(
            since.elapsed() < Duration::from_secs(1),
            "the stand-in held the server pipe more than a second after cleanup began"
        );
        wait_for_process_state(&child, since, |state| {
            state.is_empty() || state.starts_with('Z')
        });
    }

    /// Dropping the read kills a wrapped server's whole process group, not
    /// the wrapper alone, while the evaluation still holds its backends: a
    /// child the wrapper left serving is gone within a second, rather than
    /// at the end of its own 5 s (#346, decision 206).
    #[cfg(unix)]
    #[test]
    fn dropping_the_read_stops_the_child_of_a_wrapped_server() {
        let scratch = tempfile::tempdir().unwrap();
        let leader = scratch.path().join("leader");
        let child = scratch.path().join("child");
        let options = wrapped_server(&format!(
            r#"echo "$$" > "{}"; (echo "Serving restic REST API on http://127.0.0.1:1/" >&2; exec sleep 5) & echo "$!" > "{}"; exit 0"#,
            leader.display(),
            child.display(),
        ));
        let credentials = ServerCredentials::random();
        let redactor = Redactor::new(credentials.secrets());
        let (stop, read_servers) = stop_read();
        let backends = backends(&options, &credentials, &redactor, &read_servers).unwrap();
        wait_for_process_state(&leader, Instant::now(), |state| state.starts_with('Z'));
        let since = Instant::now();
        drop(stop);
        wait_for_process_state(&child, since, |state| {
            state.is_empty() || state.starts_with('Z')
        });
        drop(backends);
    }

    /// A start that returns once shutdown has closed the registry, which it
    /// can race since shutdown doesn't wait for a start, is refused, and its
    /// command is stopped as it drops rather than left running.
    #[cfg(unix)]
    #[test]
    fn a_start_that_races_shutdown_is_refused_and_stopped() {
        let closed = Groups(Mutex::new(None));
        let mut command = rclone_version("exec sleep 5");
        let rclone = Rclone::spawn(&mut command, &servers(), in_time(), version_failed).unwrap();
        let refused = rclone
            .register(&closed)
            .expect_err("closed groups take no command");
        assert!(refused.to_string().contains("stopping"), "{refused}");
        let since = Instant::now();
        drop(rclone);
        assert!(
            since.elapsed() < Duration::from_secs(1),
            "the refused command was waited for rather than stopped"
        );
    }

    /// A server starts in the group its guard leads, not in one of its own,
    /// and that group is what the registry holds until the server is
    /// stopped (#2042).
    #[cfg(unix)]
    #[test]
    fn a_server_starts_in_the_group_its_guard_leads_which_the_registry_holds() {
        use nix::unistd::{Pid, getpgid};

        let mut command = Command::new("sleep");
        let _ = command.arg("600");
        let rclone = Rclone::spawn(&mut command, &servers(), in_time(), version_failed).unwrap();
        let (group, pid) = (rclone.group().unwrap(), rclone.pid().unwrap());
        assert_ne!(group, pid, "the server leads a group of its own");
        assert_eq!(
            getpgid(Some(Pid::from_raw(i32::try_from(pid).unwrap()))),
            Ok(Pid::from_raw(i32::try_from(group).unwrap())),
            "the server is not in its guard's group"
        );
        assert!(
            ACTIVE
                .lock()
                .as_ref()
                .is_some_and(|groups| groups.get(&group) == Some(&pid)),
            "the registry doesn't hold the guard's group, with the server"
        );
        drop(rclone);
        assert!(
            ACTIVE
                .lock()
                .as_ref()
                .is_some_and(|groups| !groups.contains_key(&group)),
            "a stopped server's group is still registered"
        );
    }

    /// The servers of a read whose guards are this test binary, each run
    /// through `sh`, which writes the guard's process ID to `noted` and
    /// then becomes it.
    #[cfg(unix)]
    fn servers_noting(noted: &std::path::Path) -> ReadServers {
        let mut arguments: Vec<std::ffi::OsString> = vec![
            "-c".into(),
            r#"echo $$ > "$0"; exec "$@""#.into(),
            noted.into(),
            testkit::guard::program().into(),
        ];
        arguments.extend(testkit::guard::entry_arguments(module_path!()));
        ReadServers::new(Arc::new(Guard::new("sh", arguments)))
    }

    /// Waits up to 2 s for the process whose ID `pid` holds to be gone,
    /// reaped included.
    #[cfg(unix)]
    fn gone(pid: &std::path::Path) -> bool {
        let since = Instant::now();
        while alive(pid) {
            if since.elapsed() > Duration::from_secs(2) {
                return false;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        true
    }

    /// A guard that can't start fails the open with words of its own: the
    /// person's rclone is not what is wrong (#2042).
    #[cfg(unix)]
    #[test]
    fn a_guard_that_cannot_start_fails_the_open_as_the_guard_s() {
        let servers = ReadServers::new(Arc::new(Guard::new(
            "/nonexistent/ladderback",
            Vec::<std::ffi::OsString>::new(),
        )));
        let mut command = Command::new("sleep");
        let _ = command.arg("600");
        let Err(error) = Rclone::spawn(&mut command, &servers, in_time(), |error| {
            RusticError::with_source(ErrorKind::ExternalCommand, NOT_STARTED, error)
        }) else {
            panic!("rclone started with no guard");
        };
        let error = error.to_string();
        assert!(error.contains("guard"), "{error}");
        assert!(!error.contains("rclone is installed"), "{error}");
    }

    /// A guard that never says it is ready fails the open at the deadline,
    /// with words of its own, and is reaped (#2042).
    #[cfg(unix)]
    #[test]
    fn a_guard_that_is_never_ready_fails_the_open_as_the_guard_s() {
        let scratch = tempfile::tempdir().unwrap();
        let noted = scratch.path().join("guard");
        let servers = ReadServers::new(Arc::new(Guard::new(
            "sh",
            [
                "-c",
                r#"echo $$ > "$0"; exec sleep 30"#,
                noted.to_str().unwrap(),
            ],
        )));
        let mut command = Command::new("sleep");
        let _ = command.arg("600");
        let since = Instant::now();
        let Err(error) = Rclone::spawn(
            &mut command,
            &servers,
            Deadline::from_now(Duration::from_millis(500)),
            version_failed,
        ) else {
            panic!("rclone started behind a guard that never was ready");
        };
        assert!(
            since.elapsed() < Duration::from_secs(5),
            "the wait outlived its deadline"
        );
        let error = error.to_string();
        assert!(error.contains("guard"), "{error}");
        assert!(!error.contains("rclone is installed"), "{error}");
        assert!(
            gone(&noted),
            "the guard that was never ready is still there"
        );
    }

    /// A server whose start fails leaves its guard reaped, not running
    /// (#2042).
    #[cfg(unix)]
    #[test]
    fn a_server_whose_start_fails_leaves_its_guard_reaped() {
        let scratch = tempfile::tempdir().unwrap();
        let noted = scratch.path().join("guard");
        let mut command = Command::new("/nonexistent/rclone");
        let started = Rclone::spawn(&mut command, &servers_noting(&noted), in_time(), |error| {
            RusticError::with_source(ErrorKind::ExternalCommand, NOT_STARTED, error)
        });
        assert!(started.is_err(), "a missing rclone started");
        assert!(gone(&noted), "the guard of a failed start is still there");
    }

    /// Once an evaluation's `rclone version` has answered, neither it nor
    /// its guard is left, running or unreaped (#2042).
    #[cfg(unix)]
    #[test]
    fn after_rclone_version_answers_neither_it_nor_its_guard_is_left() {
        let scratch = tempfile::tempdir().unwrap();
        let noted = scratch.path().join("guard");
        let version = scratch.path().join("version");
        let mut command = rclone_version(r#"echo $$ > "$1"; echo "rclone v1.65.0""#);
        let _ = command.arg(&version);
        supported_version(command, in_time(), &servers_noting(&noted)).unwrap();
        assert!(gone(&version), "rclone version is still there");
        assert!(gone(&noted), "its guard is still there");
    }

    /// A server that left its guard's group (`setsid`) is still the
    /// daemon's own child, unreaped, so its stop kills it by its process
    /// ID too: the stop doesn't wait for it to end by itself (#2042).
    #[cfg(unix)]
    #[test]
    fn a_server_that_left_its_guard_s_group_is_still_stopped() {
        use nix::sys::signal::{Signal, kill};

        let Some(mut command) = leaving_its_group() else {
            testkit::skip!("perl isn't installed: nothing here leaves its group");
        };
        let rclone = Rclone::spawn(&mut command, &servers(), in_time(), version_failed).unwrap();
        let pid = left_its_group(&rclone);
        let (stopped, ended) = std::sync::mpsc::channel();
        let stopping = std::thread::spawn(move || {
            drop(rclone);
            let _ = stopped.send(());
        });
        let ended = ended.recv_timeout(Duration::from_secs(5)).is_ok();
        let _ = kill(pid, Signal::SIGKILL);
        stopping.join().unwrap();
        assert!(
            ended,
            "the stop waited for a server outside its guard's group"
        );
    }

    /// A server that leaves its guard's group (`setsid`) and then lives,
    /// run through `perl`, which every Unix this builds on has but which
    /// a system may lack: `None` without it.
    #[cfg(unix)]
    fn leaving_its_group() -> Option<Command> {
        let mut probe = Command::new("perl");
        let _ = probe
            .args(["-e", "1"])
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let found = spawn_gate::hold(|| probe.status()).is_ok_and(|status| status.success());
        found.then(|| {
            let mut command = Command::new("perl");
            let _ = command.args(["-MPOSIX", "-e", "POSIX::setsid(); exec 'sleep', '600'"]);
            command
        })
    }

    /// Waits until `rclone`'s server has left its guard's group, and
    /// returns its process ID.
    #[cfg(unix)]
    fn left_its_group(rclone: &Rclone) -> nix::unistd::Pid {
        use nix::unistd::{Pid, getpgid};

        let pid = Pid::from_raw(i32::try_from(rclone.pid().unwrap()).unwrap());
        let since = Instant::now();
        while getpgid(Some(pid)) != Ok(pid) {
            assert!(
                since.elapsed() < REACHED,
                "the server never left its guard's group"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        pid
    }

    /// Shutdown's sweep (`stop_retention_commands`, which closes the
    /// registry) kills a server that left its guard's group as well:
    /// shutdown may abandon the evaluation that would stop it (#2042).
    #[cfg(unix)]
    #[test]
    fn shutdown_kills_a_server_that_left_its_guard_s_group() {
        use nix::sys::signal::{Signal, kill};

        let Some(mut command) = leaving_its_group() else {
            testkit::skip!("perl isn't installed: nothing here leaves its group");
        };
        let rclone = Rclone::spawn(&mut command, &servers(), in_time(), version_failed).unwrap();
        let pid = left_its_group(&rclone);
        // A registry of its own: closing the process's would refuse every
        // other test's start.
        let groups = Groups(Mutex::new(Some(Default::default())));
        rclone.register(&groups).unwrap();
        groups.close();
        let since = Instant::now();
        let killed = loop {
            let status = rclone
                .child
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .as_mut()
                .map(|server| server.child.try_wait().unwrap());
            if let Some(Some(status)) = status {
                break Some(status);
            }
            if since.elapsed() > Duration::from_secs(5) {
                break None;
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        let _ = kill(pid, Signal::SIGKILL);
        drop(rclone);
        assert!(
            killed.is_some(),
            "the sweep left a server outside its guard's group running"
        );
    }

    /// A guard killed alone (`kill -9` by its ID) leaves its zombie holding
    /// its group, so dropping the read still stops the server and what it
    /// started (#2042).
    #[cfg(unix)]
    #[test]
    fn a_read_stops_its_server_after_the_guard_was_killed_alone() {
        use nix::sys::signal::{Signal, kill};
        use nix::unistd::Pid;

        let scratch = tempfile::tempdir().unwrap();
        let child = scratch.path().join("child");
        let mut command = Command::new("sh");
        let _ = command
            .args(["-c", r#"sleep 600 & echo "$!" > "$1"; wait"#, "sh"])
            .arg(&child);
        let (stop, read_servers) = stop_read();
        let rclone = Rclone::spawn(&mut command, &read_servers, in_time(), version_failed).unwrap();
        let since = Instant::now();
        while std::fs::read_to_string(&child).map_or(true, |pid| !pid.ends_with('\n')) {
            assert!(
                since.elapsed() < REACHED,
                "the server's child never started"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        let guard = Pid::from_raw(i32::try_from(rclone.group().unwrap()).unwrap());
        kill(guard, Signal::SIGKILL).unwrap();
        std::thread::sleep(Duration::from_millis(100));
        let since = Instant::now();
        drop(stop);
        wait_for_process_state(&child, since, |state| {
            state.is_empty() || state.starts_with('Z')
        });
        drop(rclone);
    }

    /// A process killed while it starts a server leaves neither the server
    /// nor what the server started running: its guard stops them. The
    /// process is this test binary, run again (#2042).
    #[cfg(unix)]
    #[test]
    fn a_killed_starter_leaves_no_server_running() {
        const NAME: &str = "rclone::tests::a_killed_starter_leaves_no_server_running";
        const STARTER: &str = "LADDERBACK_TEST_RCLONE_STARTER";
        if let Some(scratch) = std::env::var_os(STARTER) {
            let child = std::path::Path::new(&scratch).join("child");
            // The wrapper's child never says where it serves, so the open
            // waits for it until this process is killed.
            let options = wrapped_server(&format!(
                r#"sleep 600 & echo "$!" > "{}"; wait"#,
                child.display()
            ));
            let credentials = ServerCredentials::random();
            let redactor = Redactor::new(credentials.secrets());
            let _ = backends(&options, &credentials, &redactor, &servers());
            return;
        }
        let scratch = tempfile::tempdir().unwrap();
        let mut command = Command::new(std::env::current_exe().unwrap());
        let _ = command
            .args(["--exact", NAME, "--nocapture"])
            .env(STARTER, scratch.path())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let mut starter = spawn_gate::hold(|| command.spawn()).unwrap();
        let child = scratch.path().join("child");
        let since = Instant::now();
        while std::fs::read_to_string(&child).map_or(true, |pid| !pid.ends_with('\n')) {
            assert!(
                since.elapsed() < REACHED && starter.try_wait().unwrap().is_none(),
                "the starter never started its server"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        starter.kill().unwrap();
        let _ = starter.wait();
        let since = Instant::now();
        while alive(&child) {
            assert!(
                since.elapsed() < Duration::from_secs(5),
                "the server's child outlived its killed starter"
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    #[cfg(unix)]
    #[test]
    fn an_rclone_older_than_1_52_2_is_refused() {
        let refused = supported_version(
            rclone_version("echo \"rclone v1.52.1\""),
            in_time(),
            &servers(),
        )
        .expect_err("rclone 1.52.1 serves without a password");
        assert!(refused.to_string().contains("rclone v1.52.1"), "{refused}");
        supported_version(
            rclone_version("echo \"rclone v1.52.2\"; echo \"- os/version: demo\""),
            in_time(),
            &servers(),
        )
        .unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn an_rclone_whose_version_is_not_one_is_refused() {
        supported_version(rclone_version("echo \"rclone $1\""), in_time(), &servers())
            .expect_err("`version` is no version");
        supported_version(rclone_version("exit 0"), in_time(), &servers())
            .expect_err("no answer is no version");
    }

    /// The wait for `rclone version`'s answer holds up no other start: the
    /// gate is held for its start alone (decision 58, #319).
    #[cfg(unix)]
    #[test]
    fn an_rclone_version_that_never_answers_holds_up_no_other_start() {
        use std::time::{Duration, Instant};
        let scratch = tempfile::tempdir().unwrap();
        let started = scratch.path().join("started");
        let let_go = scratch.path().join("let-go");
        // Stalls until `$2` is made, then answers; `version` follows the two
        // files as `$3`.
        let mut command = rclone_version(
            ": > \"$1\"; n=0; while [ ! -e \"$2\" ] && [ $n -lt 600 ]; do sleep 0.05; n=$((n + 1)); done; echo \"rclone v1.65.0\"",
        );
        let _ = command.arg(&started).arg(&let_go);
        let checking =
            std::thread::spawn(move || supported_version(command, in_time(), &servers()));
        let waiting_since = Instant::now();
        while !started.exists() {
            assert!(
                waiting_since.elapsed() < Duration::from_secs(10),
                "the rclone stand-in never started"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
        // Nothing else in this test's process holds the gate, so a free gate
        // is taken at once; 2 s is slack for a loaded machine.
        let (taken, took) = std::sync::mpsc::channel();
        let other_start = std::thread::spawn(move || {
            spawn_gate::hold(|| {
                let _ = taken.send(());
            });
        });
        let free = took.recv_timeout(Duration::from_secs(2)).is_ok();
        std::fs::write(&let_go, b"").unwrap();
        let checked = checking.join().unwrap();
        other_start.join().unwrap();
        assert!(free, "another start waited for rclone version's answer");
        checked.unwrap();
    }

    #[test]
    fn the_rest_of_a_line_past_the_cap_is_dropped_not_read_as_a_line() {
        let mut output = vec![b'a'; MAX_LINE_BYTES + 10];
        output.extend_from_slice(b"\nnext\nlast");
        let mut reader = output.as_slice();
        let mut line = Vec::new();
        assert_eq!(read_line(&mut reader, &mut line).unwrap(), Some(true));
        assert_eq!(line.len(), MAX_LINE_BYTES);
        line.clear();
        assert_eq!(read_line(&mut reader, &mut line).unwrap(), Some(false));
        assert_eq!(line, b"next");
        line.clear();
        assert_eq!(read_line(&mut reader, &mut line).unwrap(), Some(true));
        assert_eq!(line, b"last");
        line.clear();
        assert_eq!(read_line(&mut reader, &mut line).unwrap(), None);
    }

    #[test]
    fn a_line_of_64_kib_is_read_whole_and_one_byte_more_is_cut() {
        const CAP: usize = 64 * 1024;
        for (length, cut) in [(CAP, false), (CAP + 1, true)] {
            let mut output = vec![b'a'; length];
            output.push(b'\n');
            let mut line = Vec::new();
            let read = read_line(&mut output.as_slice(), &mut line).unwrap();
            assert_eq!(read, Some(cut), "a line of {length} bytes");
            assert_eq!(line.len(), CAP.min(length), "a line of {length} bytes");
        }
    }

    #[test]
    fn a_secret_the_cap_cuts_through_is_masked_and_never_logged_in_part() {
        let secret = SecretValue::new("CANARY-rclone-secret");
        let redactor = Redactor::new([&secret]);
        let mut output = vec![b'a'; MAX_LINE_BYTES - 6];
        output.extend_from_slice(b"CANARY-rclone-secret\nnext CANARY-rclone-secret\n");
        let mut reader = output.as_slice();
        let mut logged = Vec::new();
        let mut line = Vec::new();
        while let Some(cut) = read_line(&mut reader, &mut line).unwrap() {
            logged.push(masked(&line, cut, &redactor));
            line.clear();
        }
        assert_eq!(logged.len(), 2, "the cut line was read as two");
        for text in &logged {
            assert!(!text.contains("CANARY"), "{text}");
            assert!(!text.contains("rclone-secret"), "{text}");
        }
    }

    /// rustic's own `rclone:` backend, which a worker builds, quotes its
    /// command line when it can't start rclone or split the line, and
    /// `without_command` leaves the line out and the reason in (I4, #874).
    /// It finds both errors by their shape at the pinned rustic, so a
    /// version that changes it fails here: one that stops quoting the line
    /// fails the first assertion, and the scrub can go.
    #[test]
    fn rustic_s_rclone_errors_lose_the_command_line_and_keep_the_reason() {
        let canary = "CANARY-typed-token";
        let scratch = tempfile::tempdir().unwrap();
        let missing = scratch.path().join("no-such-rclone");
        for (line, reason) in [
            (
                format!("{} serve restic --token={canary}", missing.display()),
                "os error",
            ),
            (
                format!("rclone serve restic --token={canary} 'unclosed"),
                "missing closing quote",
            ),
        ] {
            let Err(error) = BackendOptions::default()
                .repository("rclone:demo-remote:repo".to_owned())
                .options(BTreeMap::from([("rclone-command".to_owned(), line)]))
                .to_backends()
            else {
                panic!("rustic built a backend whose rclone fails with {reason}");
            };
            let quoted = error.display_log();
            assert!(quoted.contains(canary), "rustic no longer quotes: {quoted}");
            let scrubbed = without_command(error).display_log();
            assert!(!scrubbed.contains(canary), "the line stays: {scrubbed}");
            assert!(scrubbed.contains(reason), "the reason is lost: {scrubbed}");
            assert!(
                scrubbed.contains("Could not load the backend"),
                "{scrubbed}"
            );
        }
    }
}
