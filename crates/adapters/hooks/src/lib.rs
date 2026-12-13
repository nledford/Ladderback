//! The hooks adapter: a [`HookRunner`] that spawns each hook's command as a
//! process, without a shell, in the process group of a lifeline guard, with the
//! worker's scrubbed environment (components/worker.md §4.1, security.md §10.2),
//! through the spawn gate (decision 58), so a hook inherits no other child's
//! pipes and no other child inherits its pipes.
//!
//! A hook that outlives its timeout is stopped with SIGTERM to its group and
//! SIGKILL after a grace, the sequence the password-command runner
//! (`secrets::command`) uses, and with the same guarantees: the group is
//! signalled only while the hook is unreaped, each signal at most once; the
//! pipes stay open until the hook is reaped; and the whole wait is bounded.
//!
//! A hook waits for the gate for at most its gate limit (the timeout's
//! length outside tests) too, for its start and to let go of its pipes at its
//! end: a start that stalls (an `exec` on a hung mount) holds the gate as
//! long. A hook not started by then is timed out, and its start is never
//! made; one made as the call gave up is killed with its group inside the
//! gate (#968).
//!
//! A hook that ends by itself is reaped when it ends, whatever still holds
//! its stdout or stderr open: a process it started (a daemon, a background
//! job) keeps a pipe's write end for as long as it runs. What is in the pipes
//! at the exit, and what the pipes still carry for `PIPE_GRACE` after it, is
//! read and kept, and then the read ends are dropped: a process that writes
//! to them later gets SIGPIPE (or EPIPE, where it ignores that), as the
//! hook's output is over. A hook that starts something long-lived redirects
//! its output. Nothing is signalled, as the hook was reaped.
//!
//! A hook starts in the process group of a lifeline guard, started first,
//! which stops that group (SIGTERM, then SIGKILL after the 5 s grace) once
//! the daemon is gone, however it went (§16, decisions 34 and 221): a hook
//! is not its group's leader, and `kill 0` reaches its group, not `kill --
//! -$$`. A guard not ready within the gate limit times the hook out, and
//! one that can't start or ends first leaves it not started. A hook that
//! ends by itself, or on its timeout's SIGTERM within the grace, lets its
//! guard go as soon as it is reaped, which signals nothing; one killed
//! takes its guard with it.
//!
//! The two adapters each hold their own copy: adapters never depend on each
//! other, and the one place both could share it, `app`, has no process code.

#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unimplemented,
    clippy::todo,
    clippy::unreachable
)]

use std::ffi::{OsStr, OsString};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::pin::pin;
use std::process::{ExitStatus, Stdio};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use app::ports::{
    CurrentPriority, HOOK_TIMEOUT, HookContext, HookOutcome, HookOutput, HookRunner, HookStatus,
    MAX_HOOK_OUTPUT_BYTES, PRIORITY_LOOKUP_LIMIT, PriorityPart, PriorityRefusal, ProcessPriority,
    RefusalReason,
};
use async_trait::async_trait;
use domain::planning::{BackgroundWork, HookEntry, Lowering, Priority};
use domain::secrets::{Redactor, SecretValue, proxy_credentials};
use lifeline::{Guard, Guarded, Starting};
use nix::errno::Errno;
use nix::sys::signal::{Signal, killpg};
use nix::unistd::Pid;
use spawn_gate::Held;
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::process::Child;

/// How long a hook's process group is given to end after SIGTERM before it
/// is killed.
const KILL_GRACE: Duration = Duration::from_secs(5);

/// How long a hook that was killed is waited for: one in uninterruptible
/// sleep (a hung mount) may never be reaped.
const REAP_LIMIT: Duration = Duration::from_secs(5);

/// How long the pipes of a hook that has ended are read on, for what it left
/// in them and what a process it started still writes, before they are
/// dropped. A process that holds one open for good (a daemon) is not waited
/// for.
const PIPE_GRACE: Duration = Duration::from_secs(1);

/// How much is read from a pipe at a time.
const READ_CHUNK: usize = 8 * 1024;

/// The environment variables of the daemon a hook keeps, by exact name:
/// the worker's allow-list (components/worker.md §4.1). A hook gets what a worker
/// gets, and nothing more of the daemon's own.
const KEPT: [&str; 24] = [
    "PATH",
    "HOME",
    "USER",
    "LOGNAME",
    "TMPDIR",
    "TZ",
    "LANG",
    "LC_ALL",
    "SSH_AUTH_SOCK",
    "XDG_CONFIG_HOME",
    "XDG_CACHE_HOME",
    "XDG_DATA_HOME",
    "XDG_STATE_HOME",
    "SSL_CERT_FILE",
    "SSL_CERT_DIR",
    "RCLONE_CONFIG",
    "HTTP_PROXY",
    "HTTPS_PROXY",
    "ALL_PROXY",
    "NO_PROXY",
    "http_proxy",
    "https_proxy",
    "all_proxy",
    "no_proxy",
];

/// Runs hook commands as processes.
#[derive(Clone)]
pub struct ProcessHookRunner {
    /// What starts the guard each hook starts behind.
    guard: Arc<Guard>,
    /// How long one hook may run before it is stopped: SIGTERM to its
    /// process group, then SIGKILL after [`KILL_GRACE`].
    timeout: Duration,
    /// How long one hook waits for the spawn gate, for its start and to let
    /// go of its pipes: a start in flight may stall, and holds the gate as
    /// long.
    gate_limit: Duration,
    /// The environment hooks are scrubbed from, when one was given; else
    /// this process's own.
    environment: Option<Vec<(OsString, OsString)>>,
    /// What starts each hook at the agent's priority; `None` leaves hooks
    /// at the daemon's.
    priority: Option<HookPriority>,
}

/// Starts each hook at the agent's priority (§16, decision 209).
#[derive(Clone)]
struct HookPriority {
    port: Arc<dyn ProcessPriority>,
    current: CurrentPriority,
}

impl HookPriority {
    /// How a hook starts at the priority the agent has now asks for a
    /// hook: the system's tools that run it, and the parts they can't give
    /// it. Neither wait holds the hook for long: a configuration that
    /// doesn't answer within [`PRIORITY_LOOKUP_LIMIT`] leaves the default,
    /// the background, and tools still being tried by then leave the hook
    /// as it would have started, each part it asks for timed out.
    async fn start(&self) -> (Vec<String>, Vec<PriorityRefusal>) {
        let priority = tokio::time::timeout(PRIORITY_LOOKUP_LIMIT, (self.current)())
            .await
            .unwrap_or_else(|_| {
                log::warn!(
                    "the agent's priority wasn't read within {} s, so a hook runs in the background, the default",
                    PRIORITY_LOOKUP_LIMIT.as_secs()
                );
                Priority::Background
            });
        let lowering = priority.lowering(BackgroundWork::Hook);
        let port = Arc::clone(&self.port);
        let start = tokio::task::spawn_blocking(move || port.start_lowered(lowering));
        match tokio::time::timeout(PRIORITY_LOOKUP_LIMIT, start).await {
            Ok(Ok(start)) => (start.prefix, start.refused),
            _ => (Vec::new(), unanswered(lowering)),
        }
    }
}

/// Each part `lowering` asks the system for, refused because the tools
/// that start a hook lowered didn't answer within
/// [`PRIORITY_LOOKUP_LIMIT`].
fn unanswered(lowering: Lowering) -> Vec<PriorityRefusal> {
    PriorityPart::asked(lowering, cfg!(target_os = "macos"))
        .into_iter()
        .map(|part| PriorityRefusal {
            part,
            reason: RefusalReason::TimedOut,
            detail: format!(
                "the system's tools didn't answer within {} s",
                PRIORITY_LOOKUP_LIMIT.as_secs()
            ),
        })
        .collect()
}

/// What is said of the parts of a hook's priority the system can't give.
fn said(refused: &[PriorityRefusal]) -> Option<String> {
    (!refused.is_empty()).then(|| {
        let said: Vec<String> = refused.iter().map(ToString::to_string).collect();
        format!(
            "a hook runs at the priority it started with where the system can't lower it ({})",
            said.join("; ")
        )
    })
}

/// What libc's `execvp` searches where the environment has no `PATH`.
const DEFAULT_PATH: &str = "/bin:/usr/bin";

/// The program `program` names, as a start of the hook itself would find
/// it: a name with a `/` as it is, a bare name in the first folder of
/// `path`, or of libc's default where there is none, that holds it as an
/// executable file. A tool that runs the hook looks it up the same way, but
/// a program it can't find is the tool's failure, which would end the hook
/// with a status; found here, it is the hook that wasn't started, as
/// without the tool.
///
/// Any execute bit counts, as this user's can't be told without
/// `access(2)`: a file only another user may run is found, and the tool
/// then ends with 126.
fn resolve(program: &str, path: Option<&OsStr>) -> std::io::Result<PathBuf> {
    let executable = |candidate: &Path| {
        candidate
            .metadata()
            .is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
    };
    if program.contains('/') {
        let candidate = PathBuf::from(program);
        return match candidate.metadata() {
            Err(error) => Err(error),
            Ok(_) if executable(&candidate) => Ok(candidate),
            Ok(_) => Err(Errno::EACCES.into()),
        };
    }
    std::env::split_paths(path.unwrap_or_else(|| OsStr::new(DEFAULT_PATH)))
        .map(|folder| folder.join(program))
        .find(|candidate| executable(candidate))
        .ok_or_else(|| Errno::ENOENT.into())
}

impl ProcessHookRunner {
    /// A runner with the default timeout, giving hooks the allow-list of
    /// this process's environment, each started behind a guard `guard`
    /// starts.
    pub fn new(guard: Guard) -> Self {
        Self {
            guard: Arc::new(guard),
            timeout: HOOK_TIMEOUT,
            gate_limit: HOOK_TIMEOUT,
            environment: None,
            priority: None,
        }
    }

    /// Starts each hook at the priority `current` says, through `port`, as
    /// the agent's background work runs (§16, decision 209): it runs at it
    /// from its first instruction, and so does everything it starts.
    #[must_use]
    pub fn with_priority(
        mut self,
        port: Arc<dyn ProcessPriority>,
        current: CurrentPriority,
    ) -> Self {
        self.priority = Some(HookPriority { port, current });
        self
    }

    /// A runner with a timeout of its own, for tests.
    #[must_use]
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// A runner whose hooks wait for the spawn gate for at most `limit`
    /// rather than [`HOOK_TIMEOUT`], for tests.
    #[must_use]
    pub fn with_gate_limit(mut self, limit: Duration) -> Self {
        self.gate_limit = limit;
        self
    }

    /// Starts hooks with `vars` as the environment they are scrubbed from,
    /// instead of this process's own.
    #[must_use]
    pub fn with_environment(
        mut self,
        vars: impl IntoIterator<Item = (impl Into<OsString>, impl Into<OsString>)>,
    ) -> Self {
        self.environment = Some(
            vars.into_iter()
                .map(|(name, value)| (name.into(), value.into()))
                .collect(),
        );
        self
    }

    /// What every hook keeps of the environment it is scrubbed from: the
    /// variables of [`KEPT`], and nothing else.
    fn kept(&self) -> Vec<(OsString, OsString)> {
        match &self.environment {
            Some(vars) => vars
                .iter()
                .filter(|(name, _)| KEPT.iter().any(|kept| name == kept))
                .cloned()
                .collect(),
            None => KEPT
                .iter()
                .filter_map(|name| {
                    std::env::var_os(name).map(|value| (OsString::from(*name), value))
                })
                .collect(),
        }
    }

    /// The environment one hook starts with: the allow-list, plus the
    /// context variables of the operation it runs for, and nothing else: no
    /// secret of the run, no repository URL (security.md §10.2).
    fn environment(&self, context: &HookContext) -> Vec<(OsString, OsString)> {
        let pair = |name: &str, value: &str| (OsString::from(name), OsString::from(value));
        let mut vars = self.kept();
        vars.push(pair("LADDERBACK_HOOK", context.phase.as_env()));
        vars.push(pair("LADDERBACK_PLAN", context.plan.as_str()));
        vars.push(pair("LADDERBACK_REPOSITORY", context.repository.as_str()));
        vars.push(pair(
            "LADDERBACK_OPERATION_ID",
            &context.operation.as_uuid().to_string(),
        ));
        if let Some(snapshot) = &context.snapshot {
            vars.push(pair("LADDERBACK_SNAPSHOT_ID", snapshot.as_str()));
        }
        if let Some(error) = &context.error {
            vars.push(pair("LADDERBACK_ERROR", error));
        }
        vars
    }

    /// The tools a hook starts under, at the agent's priority, and the parts
    /// of the priority they can't give it, each said in the daemon's log.
    async fn lowered(&self) -> (Vec<String>, Vec<PriorityRefusal>) {
        let Some(priority) = &self.priority else {
            return (Vec::new(), Vec::new());
        };
        let (prefix, refused) = priority.start().await;
        if let Some(said) = said(&refused) {
            log::warn!("{said}");
        }
        (prefix, refused)
    }

    /// Runs one hook, started under the tools `prefix` names, to its end,
    /// or stops it at `self.timeout`. What was read until then is kept
    /// either way.
    async fn spawn_and_wait(
        &self,
        entry: &HookEntry,
        context: &HookContext,
        prefix: Vec<String>,
    ) -> (HookStatus, Captured) {
        self.spawn_and_wait_with(entry, context, prefix, &Stop::REAL)
            .await
    }

    async fn spawn_and_wait_with(
        &self,
        entry: &HookEntry,
        context: &HookContext,
        prefix: Vec<String>,
        stop: &Stop<'_>,
    ) -> (HookStatus, Captured) {
        let environment = self.environment(context);
        // The guard's start and its ready count against the gate limit.
        let begun = Instant::now();
        let starter = Arc::clone(&self.guard);
        let spawn = move |held: &Held<'_>| starter.spawn(held, KILL_GRACE);
        let (guarded, group) = match guard(spawn, self.gate_limit).await {
            Ok(Some(ready)) => ready,
            Ok(None) => return (HookStatus::TimedOut, Captured::default()),
            Err(error) => return not_started(&error),
        };
        let (program, args) = (
            entry.command.program().to_owned(),
            entry.command.args().to_vec(),
        );
        // Built on the blocking pool, inside the gate's bound: looking the
        // program up reads the file system, which stalls on a hung mount as
        // an `exec` does (decision 58).
        let build = move || {
            let mut command = match prefix.split_first() {
                None => tokio::process::Command::new(&program),
                Some((tool, options)) => {
                    let path = environment
                        .iter()
                        .find(|(name, _)| name == "PATH")
                        .map(|(_, value)| value.as_os_str());
                    let found = resolve(&program, path)?;
                    let mut command = tokio::process::Command::new(tool);
                    command.args(options).arg(found);
                    command
                }
            };
            command
                .args(args)
                .env_clear()
                .envs(environment)
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .kill_on_drop(true)
                .process_group(group.as_raw());
            Ok(command)
        };
        let left = self.gate_limit.saturating_sub(begun.elapsed());
        let mut running = match start(build, left, guarded, group, &Stop::REAL).await {
            Ok(Some(running)) => running,
            Ok(None) => return (HookStatus::TimedOut, Captured::default()),
            Err(error) => return not_started(&error),
        };
        // From here on, whatever ends this call early (the timeout, the
        // caller giving up) kills the hook, and its group while the hook is
        // unreaped, the way `stop` says.
        running.stop = stop;
        // Held until the hook is reaped: a handler that writes to them when
        // it gets SIGTERM must find them open, or the SIGPIPE ends it before
        // it is done, and while it is being stopped they are read and
        // dropped, so it is not blocked on a pipe nobody reads either.
        let Some(mut pipes) = Pipes::take(&mut running.child) else {
            running.kill_and_reap().await;
            return (
                HookStatus::NotStarted {
                    detail: "the hook's output is not piped".to_owned(),
                },
                Captured::default(),
            );
        };
        let mut captured = Captured {
            started: true,
            ..Captured::default()
        };
        let outcome = captured.read(&mut running, &mut pipes, self.timeout).await;
        let status = match outcome {
            // The hook ran to its end and was reaped: what it left running
            // is its business, and the group is not signalled any more.
            Ok(Some(status)) => exit_status(status),
            Err(error) => {
                running.kill_and_reap().await;
                HookStatus::NotStarted {
                    detail: error.to_string(),
                }
            }
            Ok(None) => {
                running.terminate_and_reap(&mut pipes).await;
                HookStatus::TimedOut
            }
        };
        // Let go through the spawn gate: a start in flight may have copied
        // the read ends into a child that has not run `exec` yet, and holds
        // the gate until it has. Once the gate is ours, no copy is left, so
        // what a descendant writes from here on fails (decision 58). The
        // pool lets go whenever it gets the gate, even if this call is
        // dropped or stops waiting at the limit meanwhile.
        let release = spawn_gate::hold_blocking(move || drop(pipes));
        let _ = tokio::time::timeout(self.gate_limit, release).await;
        (status, captured)
    }
}

/// A hook that wasn't started, for `error`: the platform's message names
/// the reason; the command line itself may hold a secret and never appears.
fn not_started(error: &impl std::fmt::Display) -> (HookStatus, Captured) {
    (
        HookStatus::NotStarted {
            detail: error.to_string(),
        },
        Captured::default(),
    )
}

/// Starts a guard with `spawn`, under the spawn gate on the blocking pool
/// (decision 58), and waits for it to say it is ready, outside the gate,
/// all within `limit`; with it, the group it leads. `None` is a guard not
/// ready by then: one whose start had not happened is never made, and one
/// that started is killed at once, and reaped, as it is when the call is
/// dropped meanwhile (#968).
async fn guard(
    spawn: impl FnOnce(&Held<'_>) -> std::io::Result<Starting> + Send + 'static,
    limit: Duration,
) -> std::io::Result<Option<(Guarded, Pid)>> {
    let begun = Instant::now();
    let (handed, mut taken) = tokio::sync::oneshot::channel();
    let gate = tokio::task::spawn_blocking(move || {
        spawn_gate::hold_with(|held| {
            if !handed.is_closed() {
                hand_over_guard(spawn(held), handed);
            }
        });
    });
    let waited = tokio::time::timeout(limit, gate).await;
    taken.close();
    let Ok(starting) = taken.try_recv() else {
        // The limit passed first, or the runtime shut down first.
        waited.map_or(Ok(()), |gate| gate.map_err(std::io::Error::other))?;
        return Ok(None);
    };
    let starting = starting?;
    // Dropped, as the `?` does, a guard is killed.
    let group = i32::try_from(starting.group())
        .map(Pid::from_raw)
        .map_err(std::io::Error::other)?;
    let left = limit.saturating_sub(begun.elapsed());
    // Its own deadline is later than the call's, whose kill ends the read.
    let within = left.saturating_add(READY_SLACK);
    let readying = Readying {
        group: Some(group),
        ready: tokio::task::spawn_blocking(move || starting.ready(within)),
    };
    Ok(readying.within(left).await?.map(|guarded| (guarded, group)))
}

/// Hands a guard that started to the call that waits for it. One the call
/// has given up on is dropped, and so killed, here, inside the gate.
fn hand_over_guard(
    started: std::io::Result<Starting>,
    to: tokio::sync::oneshot::Sender<std::io::Result<Starting>>,
) {
    let _ = to.send(started);
}

/// How much longer than the call a guard's own wait for its ready line
/// may take: the call's limit ends it first, by killing the guard.
const READY_SLACK: Duration = Duration::from_secs(1);

/// A guard's wait for its ready line, on the blocking pool, and the group
/// it leads, which is killed when this is dropped before the wait is over:
/// the guard is still unreaped then, so its ID names its group, and the
/// wait, at the end of its stderr, is over at once.
struct Readying {
    group: Option<Pid>,
    ready: tokio::task::JoinHandle<std::io::Result<Guarded>>,
}

impl Readying {
    /// The guard, once it said it was ready within `limit`; `None` if it
    /// hadn't by then, as a pool with no thread free leaves it waiting.
    async fn within(mut self, limit: Duration) -> std::io::Result<Option<Guarded>> {
        let Ok(joined) = tokio::time::timeout(limit, &mut self.ready).await else {
            return Ok(None);
        };
        // Over: the guard is the call's, or is dropped and reaped.
        self.group = None;
        joined.map_err(std::io::Error::other)?.map(Some)
    }
}

impl Drop for Readying {
    fn drop(&mut self) {
        if let Some(group) = self.group {
            signal_group(group, Signal::SIGKILL);
        }
    }
}

/// Builds the command with `build` and starts it through the spawn gate, so
/// no other start inherits the hook's pipes and the hook inherits none of
/// theirs, waiting for both on the blocking pool, as either may stall on a
/// hung mount (decision 58), and for at most `limit`. `None` is a start that
/// had not happened by then. A command that can't be built is a start that
/// failed, with `build`'s error.
///
/// A start the call gave up on, at the limit or by being dropped, before
/// the gate came free, or while the command was built, is never made: a
/// hook given up on doesn't run, nor stall the gate a second time. One made
/// in the moment the call gave up is killed with `stop`, inside the gate
/// (see [`hand_over`]).
///
/// The hook starts in `group`, which `guarded` leads. The start takes the
/// guard once it has the gate; a guard it hasn't taken by the time the
/// call gives up, or is dropped, is killed then, and reaped, not once the
/// gate comes free. A start that isn't made, or fails, drops the guard it
/// took, which kills it too.
async fn start(
    build: impl FnOnce() -> std::io::Result<tokio::process::Command> + Send + 'static,
    limit: Duration,
    guarded: Guarded,
    group: Pid,
    stop: &'static Stop<'static>,
) -> std::io::Result<Option<Running<'static>>> {
    let guarded = GuardSlot(Arc::new(Mutex::new(Some(guarded))));
    let taken_by_start = GuardSlot(Arc::clone(&guarded.0));
    let (handed, mut taken) = tokio::sync::oneshot::channel();
    let gate = spawn_gate::hold_blocking(move || {
        if handed.is_closed() {
            return;
        }
        let Some(guarded) = taken_by_start.take() else {
            return;
        };
        let built = build();
        if !handed.is_closed() {
            hand_over(
                built.and_then(|mut command| command.spawn()),
                guarded,
                group,
                handed,
                stop,
            );
        }
    });
    let waited = tokio::time::timeout(limit, gate).await;
    // A start handed over before this is the caller's, however late; one
    // handed over after it is the gate's to kill.
    taken.close();
    // Not taken yet, the guard is killed now.
    drop(guarded);
    if let Ok(started) = taken.try_recv() {
        return started.map(Some);
    }
    // Nothing handed over: the limit passed first, or the runtime shut down
    // before the start ran.
    waited.unwrap_or(Ok(()))?;
    Ok(None)
}

/// Hands a start to the call that waits for it, as a hook that is killed
/// with its process group with `stop` wherever it is dropped: by now the
/// hook may have started something, and `kill_on_drop` reaches the hook
/// alone. One the call has given up on is killed here, and its pipes let go,
/// while the gate is still held; one the call is dropped before it takes is
/// killed where it is dropped.
fn hand_over(
    started: std::io::Result<Child>,
    guarded: Guarded,
    group: Pid,
    to: tokio::sync::oneshot::Sender<std::io::Result<Running<'static>>>,
    stop: &'static Stop<'static>,
) {
    // A start that bounces is dropped, and so killed, right here.
    let _ = to.send(started.map(|child| Running::new(child, guarded, group, stop)));
}

/// The guard of a start the gate has not taken yet, shared by the start
/// and the call. Whichever drops it last with the guard still in it kills
/// the guard: a call given up on, or dropped, kills it at once.
struct GuardSlot(Arc<Mutex<Option<Guarded>>>);

impl GuardSlot {
    /// The guard, unless the other side took it.
    fn take(&self) -> Option<Guarded> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).take()
    }
}

impl Drop for GuardSlot {
    fn drop(&mut self) {
        drop(self.take());
    }
}

#[async_trait]
impl HookRunner for ProcessHookRunner {
    async fn run(
        &self,
        entry: &HookEntry,
        context: &HookContext,
        redactor: &Redactor,
    ) -> HookOutcome {
        let (prefix, refused) = self.lowered().await;
        let (status, captured) = self.spawn_and_wait(entry, context, prefix).await;
        HookOutcome {
            stdout: captured.stream(&captured.stdout, captured.stdout_truncated, redactor),
            stderr: captured.stream(&captured.stderr, captured.stderr_truncated, redactor),
            status,
            // A hook that never started ran at no priority at all.
            priority_refused: if captured.started {
                refused
            } else {
                Vec::new()
            },
        }
    }

    fn environment_secrets(&self) -> Vec<SecretValue> {
        proxy_credentials(&self.kept())
    }
}

/// What a hook wrote, as it was kept.
#[derive(Default)]
struct Captured {
    /// Whether the hook's process was started: one the spawn gate kept
    /// waiting past its limit, or that couldn't be, never was.
    started: bool,
    stdout: Vec<u8>,
    stdout_truncated: bool,
    stderr: Vec<u8>,
    stderr_truncated: bool,
}

impl Captured {
    /// Reads both streams while the hook runs, for at most `limit`, keeping
    /// at most [`MAX_HOOK_OUTPUT_BYTES`] of each: the rest is read on and
    /// dropped, so a hook that talks past the cap is never blocked on it.
    /// Both streams are read together, so a hook that fills one pipe while
    /// writing the other cannot block itself.
    ///
    /// The hook is waited for, not its pipes: once it has ended, they are
    /// read on for [`PIPE_GRACE`] and then left, though a process it started
    /// may hold them open. The limit is the hook's own: the grace after its
    /// exit does not count against it, so a hook that ended in time is never
    /// timed out. A pipe that can't be read after the exit has nothing more
    /// in it. `None` is a hook still running at `limit`; the pipes are then
    /// still the caller's to read.
    ///
    /// A hook that ended lets its guard go as soon as it is reaped, before
    /// its pipes are read on (decision 34).
    async fn read(
        &mut self,
        running: &mut Running<'_>,
        pipes: &mut Pipes,
        limit: Duration,
    ) -> std::io::Result<Option<ExitStatus>> {
        let Pipes { stdout, stderr } = pipes;
        let (kept_out, kept_err) = (&mut self.stdout, &mut self.stderr);
        let (cut_out, cut_err) = (&mut self.stdout_truncated, &mut self.stderr_truncated);
        let mut read_out = pin!(read_capped(
            stdout,
            kept_out,
            MAX_HOOK_OUTPUT_BYTES,
            cut_out
        ));
        let mut read_err = pin!(read_capped(
            stderr,
            kept_err,
            MAX_HOOK_OUTPUT_BYTES,
            cut_err
        ));
        let mut out_done = false;
        let mut err_done = false;
        let child = &mut running.child;
        let ended = async {
            loop {
                tokio::select! {
                    result = &mut read_out, if !out_done => {
                        result?;
                        out_done = true;
                    }
                    result = &mut read_err, if !err_done => {
                        result?;
                        err_done = true;
                    }
                    status = child.wait() => return status,
                }
            }
        };
        let Ok(status) = tokio::time::timeout(limit, ended).await else {
            return Ok(None);
        };
        let status = status?;
        running.release();
        // What is left in the pipes, and what their other writers still say:
        // a pipe that can't be read any more has nothing more in it.
        let drained = async {
            tokio::join!(
                async {
                    if !out_done {
                        let _ = (&mut read_out).await;
                    }
                },
                async {
                    if !err_done {
                        let _ = (&mut read_err).await;
                    }
                },
            );
        };
        let _ = tokio::time::timeout(PIPE_GRACE, drained).await;
        Ok(Some(status))
    }

    /// The kept, redacted text of one stream, masked as a cut text
    /// ([`Redactor::redact_cut`]) however it ended: the cap, the timeout, the
    /// grace, a failed read or the hook itself can stop a stream partway
    /// through a secret, and what was read doesn't say which did. A stream
    /// that ends in the start of a secret has it masked as a whole one is;
    /// one that doesn't is kept as it is. `truncated` is the cap's alone.
    fn stream(&self, text: &[u8], truncated: bool, redactor: &Redactor) -> HookOutput {
        let text = redactor.redact_cut(text);
        HookOutput { text, truncated }
    }
}

/// The hook's output pipes.
struct Pipes {
    stdout: tokio::process::ChildStdout,
    stderr: tokio::process::ChildStderr,
}

impl Pipes {
    /// Takes both pipes, if they were piped.
    fn take(child: &mut Child) -> Option<Self> {
        let stdout = child.stdout.take()?;
        let stderr = child.stderr.take()?;
        Some(Self { stdout, stderr })
    }
}

/// Reads `reader` into `kept`, which keeps at most `keep` bytes and flags
/// `truncated` when some was dropped; the rest is read on and dropped, so
/// the writer is never blocked.
async fn read_capped(
    mut reader: impl AsyncRead + Unpin,
    kept: &mut Vec<u8>,
    keep: usize,
    truncated: &mut bool,
) -> std::io::Result<()> {
    let mut chunk = [0u8; READ_CHUNK];
    loop {
        let read = reader.read(&mut chunk).await?;
        if read == 0 {
            return Ok(());
        }
        let room = keep.saturating_sub(kept.len());
        if read > room {
            *truncated = true;
        }
        kept.extend(chunk.iter().take(read.min(room)));
    }
}

/// The status of a hook that exited.
fn exit_status(status: ExitStatus) -> HookStatus {
    if status.success() {
        HookStatus::Succeeded
    } else {
        HookStatus::Failed {
            exit_code: status.code(),
        }
    }
}

/// What stops a hook that outlives its timeout; tests replace the parts.
struct Stop<'a> {
    /// How long a hook that got SIGTERM is given to end before SIGKILL.
    grace: Duration,
    /// How long a hook that got SIGKILL is waited for.
    reap_limit: Duration,
    /// Sends a signal to the process group with this id.
    signal: &'a (dyn Fn(Pid, Signal) + Send + Sync),
}

impl Stop<'static> {
    /// The real stop: SIGTERM to the group, SIGKILL after [`KILL_GRACE`], and
    /// [`REAP_LIMIT`] for the hook to be reaped.
    const REAL: Self = Self {
        grace: KILL_GRACE,
        reap_limit: REAP_LIMIT,
        signal: &signal_group,
    };
}

/// Signals the whole process group: nothing left in it is not an error.
fn signal_group(group: Pid, signal: Signal) {
    let _ = killpg(group, signal);
}

/// Waits for the hook while reading what it writes and dropping it. A hook
/// that is being stopped may say more on its way out than a pipe holds, and
/// one that is blocked on a pipe nobody reads can't finish its handler.
async fn wait_draining(child: &mut Child, pipes: &mut Pipes) -> std::io::Result<ExitStatus> {
    let Pipes { stdout, stderr } = pipes;
    let mut drain = pin!(async {
        tokio::join!(discard(stdout), discard(stderr));
    });
    let mut drained = false;
    let mut exit = pin!(child.wait());
    loop {
        tokio::select! {
            status = &mut exit => return status,
            () = &mut drain, if !drained => drained = true,
        }
    }
}

/// Reads `reader` to its end, or its first error, and keeps nothing.
async fn discard(mut reader: impl AsyncRead + Unpin) {
    let mut chunk = [0u8; READ_CHUNK];
    while matches!(reader.read(&mut chunk).await, Ok(read) if read > 0) {}
}

/// The hook, its process group and the guard that leads it. The group is
/// killed when this is dropped while the hook is still unreaped: a future
/// that is dropped mid-run must not leave a command behind, and
/// `kill_on_drop` reaches only the command itself.
///
/// The group is signalled only while the hook is unreaped, the SIGTERM once
/// and the SIGKILL at most once: a hook that ended leaves what it started
/// running (decision 34), and lets its guard go as soon as it is reaped, so
/// the guard signals nothing either. A guard still here when this is
/// dropped is a killed hook's, and is dropped with it, which kills its
/// group once more and hands it to the reaper.
struct Running<'a> {
    child: Child,
    group: Pid,
    guarded: Option<Guarded>,
    stop: &'a Stop<'a>,
    killed: bool,
}

impl<'a> Running<'a> {
    /// The hook `child`, which was started in `group`, the one `guarded`
    /// leads.
    fn new(child: Child, guarded: Guarded, group: Pid, stop: &'a Stop<'a>) -> Self {
        Self {
            child,
            group,
            guarded: Some(guarded),
            stop,
            killed: false,
        }
    }

    /// The group of the hook while the hook is unreaped: tokio gives no id
    /// once the child has been waited for.
    fn live_group(&self) -> Option<Pid> {
        self.child.id().map(|_| self.group)
    }

    /// Lets the guard go, once the hook was reaped with no SIGKILL sent.
    fn release(&mut self) {
        if let Some(guarded) = self.guarded.take() {
            guarded.release();
        }
    }

    fn kill(&mut self) {
        if self.killed {
            return;
        }
        if let Some(group) = self.live_group() {
            self.killed = true;
            (self.stop.signal)(group, Signal::SIGKILL);
        }
    }

    /// Signals the group and waits for the hook, for as long as the stop
    /// allows: a hook no signal reaches does not hold the caller up.
    async fn kill_and_reap(&mut self) {
        self.kill();
        let _ = tokio::time::timeout(self.stop.reap_limit, self.child.wait()).await;
    }

    /// Stops a hook that outlived its timeout: SIGTERM to its process
    /// group, then SIGKILL once the grace has passed with the hook still
    /// running. Whatever the hook writes meanwhile is read and dropped. A
    /// hook that ended on the SIGTERM is reaped, nothing more is sent, and
    /// its guard is let go: what it started and left running, if it
    /// ignored the SIGTERM, runs on (decision 34). The whole call takes at
    /// most the grace and the reap limit.
    async fn terminate_and_reap(&mut self, pipes: &mut Pipes) {
        if let Some(group) = self.live_group() {
            (self.stop.signal)(group, Signal::SIGTERM);
        }
        let ended = wait_draining(&mut self.child, pipes);
        if tokio::time::timeout(self.stop.grace, ended).await.is_err() {
            self.kill_and_reap().await;
        } else {
            self.release();
        }
    }
}

impl Drop for Running<'_> {
    fn drop(&mut self) {
        self.kill();
    }
}

#[cfg(test)]
mod tests;
