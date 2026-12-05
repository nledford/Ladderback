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
//! hasn't by then is killed with its process group on Unix and reaped, and
//! the open fails (decisions 58 and 206).

use std::collections::BTreeMap;
#[cfg(unix)]
use std::collections::BTreeSet;
use std::io::{BufRead, BufReader};
use std::process::{Child, ChildStderr, ChildStdout, Command, ExitStatus, Stdio};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel};
#[cfg(unix)]
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use bytes::Bytes;
use domain::secrets::{Redactor, SecretValue};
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

// The use case gives up on a read at its read timeout, and nothing stops
// the thread it gave up on: so the starts end well before it, and no
// `rclone` start of an evaluation outlives the read that waited for it.
const _: () = assert!(
    START_TIMEOUT.as_secs() < app::maintenance::READ_TIMEOUT.as_secs().unsigned_abs(),
    "an rclone start must end before the read that waits for it gives up"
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
/// the starts have [`START_TIMEOUT`] to serve.
pub(crate) fn backends(
    of: &BackendOptions,
    credentials: &ServerCredentials,
    redactor: &Redactor,
) -> RusticResult<Backends> {
    backends_within(of, credentials, redactor, START_TIMEOUT)
}

/// [`backends`], with the `rclone` starts of the open given `within` to
/// serve.
fn backends_within(
    of: &BackendOptions,
    credentials: &ServerCredentials,
    redactor: &Redactor,
    within: Duration,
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
            supported_version(Command::new("rclone"), self.deadline)?;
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
        let mut server = Rclone::spawn(&mut command).map_err(|error| {
            RusticError::with_source(ErrorKind::ExternalCommand, NOT_STARTED, error)
        })?;
        let output = BufReader::new(server.child.stderr.take().ok_or_else(|| {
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
            None => served_at(&mut server, &heard, self.deadline)?,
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
        let rest = RestBackend::new(url, options)?;
        self.servers.push(server);
        Ok(Arc::new(Served {
            location: format!("rclone:{path}"),
            rest,
        }))
    }
}

/// rustic's REST backend at the address an `rclone` server serves on, named
/// as rustic's own `rclone:` backend is named: by the repository's path, as
/// the user wrote it, rather than by the server's port and user, which mean
/// nothing outside this evaluation.
struct Served {
    location: String,
    rest: RestBackend,
}

impl ReadBackend for Served {
    fn location(&self) -> String {
        self.location.clone()
    }

    fn list_with_size(&self, tpe: FileType) -> RusticResult<Vec<(Id, u32)>> {
        self.rest.list_with_size(tpe)
    }

    fn read_full(&self, tpe: FileType, id: &Id) -> RusticResult<Bytes> {
        self.rest.read_full(tpe, id)
    }

    fn read_partial(
        &self,
        tpe: FileType,
        id: &Id,
        cacheable: bool,
        offset: u32,
        length: u32,
    ) -> RusticResult<Bytes> {
        self.rest.read_partial(tpe, id, cacheable, offset, length)
    }

    fn warmup_path(&self, tpe: FileType, id: &Id) -> String {
        self.rest.warmup_path(tpe, id)
    }
}

impl WriteBackend for Served {
    fn create(&self) -> RusticResult<()> {
        self.rest.create()
    }

    fn write_bytes(
        &self,
        tpe: FileType,
        id: &Id,
        cacheable: bool,
        content: BytesList,
    ) -> RusticResult<()> {
        self.rest.write_bytes(tpe, id, cacheable, content)
    }

    fn remove(&self, tpe: FileType, id: &Id, cacheable: bool) -> RusticResult<()> {
        self.rest.remove(tpe, id, cacheable)
    }
}

// The process runs at most one daemon. These groups belong to that process,
// not to the retention calls (whose blocking tasks can outlive shutdown).
#[cfg(unix)]
static ACTIVE: Mutex<Option<BTreeSet<u32>>> = Mutex::new(Some(BTreeSet::new()));

#[cfg(unix)]
fn active() -> MutexGuard<'static, Option<BTreeSet<u32>>> {
    ACTIVE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Stop all daemon-started retention commands and seal their registry.
/// Called before shutdown can abandon the blocking tasks that own them.
pub fn stop_retention_commands() {
    #[cfg(unix)]
    {
        let mut active = active();
        if let Some(groups) = active.take() {
            for id in groups {
                let _ = kill_group(id);
            }
        }
    }
}

/// For a local MCP session, stop retention commands before letting a
/// terminal interrupt or termination signal end the process as usual.
#[cfg(unix)]
pub fn watch_retention_interrupts() -> std::io::Result<()> {
    use signal_hook::consts::{SIGHUP, SIGINT, SIGQUIT, SIGTERM};

    let mut signals = signal_hook::iterator::Signals::new([SIGHUP, SIGINT, SIGQUIT, SIGTERM])?;
    std::thread::Builder::new()
        .name("retention-signals".to_owned())
        .spawn(move || {
            for signal in signals.forever() {
                stop_retention_commands();
                let _ = signal_hook::low_level::emulate_default_handler(signal);
            }
        })?;
    Ok(())
}

#[cfg(unix)]
fn starts_closed() -> std::io::Error {
    std::io::Error::other("retention commands are stopping")
}

/// A started `rclone` and its output reader. Stopping it kills its process
/// group where supported, reaps the direct child and joins the reader, so
/// the output is logged inside whatever masking the caller holds (I4).
struct Rclone {
    child: Child,
    reader: Option<JoinHandle<()>>,
    stopped: bool,
}

impl Rclone {
    fn spawn(command: &mut Command) -> std::io::Result<Self> {
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            command.process_group(0);
        }
        let child = spawn_gate::hold(|| {
            #[cfg(unix)]
            if active().is_none() {
                return Err(starts_closed());
            }
            command.spawn()
        })?;
        let process = Self {
            child,
            reader: None,
            stopped: false,
        };
        // Shutdown must not wait on spawn (which can stall in exec).
        // If it raced this start, the guard stops the child on return.
        #[cfg(unix)]
        if !register(process.child.id()) {
            return Err(starts_closed());
        }
        Ok(process)
    }

    fn stop(&mut self) -> std::io::Result<ExitStatus> {
        // Signal before any wait, even if the wrapper has already exited:
        // after reaping it, its PID could name someone else's group.
        self.stopped = true;
        self.kill();
        let status = self.child.wait();
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
        status
    }

    fn kill(&mut self) {
        #[cfg(unix)]
        {
            let mut active = active();
            let id = self.child.id();
            let signaled = kill_group(id);
            // Keep the registry locked until the signal is sent, and
            // remove the ID before either path can reap the child.
            if let Some(groups) = active.as_mut() {
                let _ = groups.remove(&id);
            }
            if signaled {
                return;
            }
        }
        let _ = self.child.kill();
    }
}

impl Drop for Rclone {
    fn drop(&mut self) {
        if !self.stopped {
            let _ = self.stop();
        }
    }
}

#[cfg(unix)]
fn register(id: u32) -> bool {
    active().as_mut().is_some_and(|groups| groups.insert(id))
}

#[cfg(unix)]
fn kill_group(id: u32) -> bool {
    use nix::sys::signal::{Signal, killpg};
    use nix::unistd::Pid;

    i32::try_from(id)
        .ok()
        .is_some_and(|pid| killpg(Pid::from_raw(pid), Signal::SIGKILL).is_ok())
}

/// Fails unless `rclone`, run as `rclone version`, is [`OLDEST_VERSION`] or
/// newer, or when it hasn't answered by `deadline`. Its start holds the
/// gate, the wait for its answer doesn't. Only its first line is read, and
/// once it is, the version is killed if it is still running, and reaped.
fn supported_version(mut rclone: Command, deadline: Deadline) -> RusticResult<()> {
    let _ = rclone
        .arg("version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut process = Rclone::spawn(&mut rclone).map_err(version_failed)?;
    let first = first_line(&mut process, deadline);
    // Once the first line arrives or the deadline expires, stop the whole
    // command before joining its reader: a descendant may hold stdout.
    let _ = process.stop().map_err(version_failed)?;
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

/// The failure of an `rclone version` that could not be run or read.
fn version_failed(error: std::io::Error) -> Box<RusticError> {
    RusticError::with_source(
        ErrorKind::ExternalCommand,
        "Experienced an error while running `rclone version` command. Please check if rclone is installed correctly and is in your PATH.",
        error,
    )
}

/// The first line `rclone version` writes, read on a thread of its own so
/// the wait for it ends at `deadline`. An output that ends first is an empty
/// line. The caller stops the process and joins the reader afterward.
fn first_line(process: &mut Rclone, deadline: Deadline) -> RusticResult<Vec<u8>> {
    let stdout = process.child.stdout.take().ok_or_else(|| {
        RusticError::new(
            ErrorKind::ExternalCommand,
            "Could not get the output of `rclone version`. Please check if rclone is installed correctly and is in your PATH.",
        )
    })?;
    let (said, heard) = sync_channel(1);
    process.reader = Some(read_first_line(stdout, said)?);
    match heard.recv_timeout(deadline.left()) {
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
    process: &mut Rclone,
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
            let status = process.stop().map_err(|error| {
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
            .attach_context("exit_status", status.to_string()))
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
        let given_up = supported_version(command, Deadline::from_now(START))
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
        supported_version(command, Deadline::from_now(START)).unwrap();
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
        let Err(given_up) = backends_within(&options, &credentials, &redactor, START) else {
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

    #[cfg(unix)]
    #[test]
    fn a_wrapped_rclone_version_stops_its_child_at_the_deadline() {
        // The shell stays around to wait; sleep inherits the version's stdout
        // and holds it open until it dies. On failure it expires on its own.
        let command = rclone_version("sleep 5 & wait");
        let deadline = Deadline::from_now(START);
        let error = supported_version(command, deadline).expect_err("the wrapper never answers");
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
        supported_version(command, in_time()).unwrap();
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
        let Err(error) = backends_within(&options, &credentials, &redactor, START) else {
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
        let backends = backends(&options, &credentials, &redactor).unwrap();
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

    #[cfg(unix)]
    #[test]
    fn an_rclone_older_than_1_52_2_is_refused() {
        let refused = supported_version(rclone_version("echo \"rclone v1.52.1\""), in_time())
            .expect_err("rclone 1.52.1 serves without a password");
        assert!(refused.to_string().contains("rclone v1.52.1"), "{refused}");
        supported_version(
            rclone_version("echo \"rclone v1.52.2\"; echo \"- os/version: demo\""),
            in_time(),
        )
        .unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn an_rclone_whose_version_is_not_one_is_refused() {
        supported_version(rclone_version("echo \"rclone $1\""), in_time())
            .expect_err("`version` is no version");
        supported_version(rclone_version("exit 0"), in_time())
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
        let checking = std::thread::spawn(move || supported_version(command, in_time()));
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
