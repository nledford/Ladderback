//! A secret from a command: started without a shell, under a time limit and
//! a size limit, in the process group of a lifeline guard, which stops that
//! group (SIGTERM, then SIGKILL after the 5 s grace) once the daemon is gone,
//! however it went (§16, decision 221).
//!
//! The guard starts first, and its start and its ready line count against
//! the limit. One that can't start or ends first leaves the secret
//! unreachable, and one not ready within it is `GuardNotReady`, not a
//! time-out, as the command never ran: never read by a command started
//! unguarded. A command that ends by itself, or on its
//! timeout's SIGTERM within the grace, lets its guard go as soon as it is
//! reaped, which signals nothing; one killed takes its guard with it.

use std::io;
use std::pin::pin;
use std::process::{ExitStatus, Stdio};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use domain::secrets::{
    CommandLine, MAX_SECRET_BYTES, Problem, SecretError, SecretValue, SourceName, Stdout,
    command_failure, command_secret,
};
use lifeline::{Guard, Guarded, Starting};
use nix::sys::signal::{Signal, killpg};
use nix::unistd::Pid;
use spawn_gate::Held;
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::process::{Child, ChildStderr, ChildStdout, Command};
use tokio::time::timeout;
use zeroize::Zeroizing;

/// Of stdout, one byte more than the limit is kept: that is already too much.
const STDOUT_KEPT: usize = MAX_SECRET_BYTES + 1;

/// Of what a command writes to stderr only the first line is used, and a
/// line this long is cut short anyway.
const STDERR_KEPT: usize = 8 * 1024;

/// How long a pipe may stay open after the command has exited. A daemon the
/// command started (gpg-agent) can hold it open for good.
const PIPE_GRACE: Duration = Duration::from_secs(1);

/// The most one read of a pipe takes: 8 KiB. It changes how many reads a
/// stream takes, and nothing else.
const READ_CHUNK: usize = 8_192;

/// How long a command that was killed is waited for: one in uninterruptible
/// sleep (a hung mount) may never be reaped.
const REAP_LIMIT: Duration = Duration::from_secs(5);

/// How long a command that outlived its limit has to end after SIGTERM before
/// it is killed.
const KILL_GRACE: Duration = Duration::from_secs(5);

/// What stops a command that outlives its limit; tests replace the parts.
pub(crate) struct Stop<'a> {
    /// How long a command that got SIGTERM is given to end before SIGKILL.
    pub(crate) grace: Duration,
    /// How long a command that got SIGKILL is waited for.
    pub(crate) reap_limit: Duration,
    /// Sends a signal to the process group with this id.
    pub(crate) signal: &'a (dyn Fn(Pid, Signal) + Send + Sync),
}

impl Stop<'static> {
    /// The real stop: SIGTERM to the group, SIGKILL after [`KILL_GRACE`], and
    /// [`REAP_LIMIT`] for the command to be reaped.
    const REAL: Self = Self {
        grace: KILL_GRACE,
        reap_limit: REAP_LIMIT,
        signal: &signal_group,
    };
}

/// Runs `command` behind a guard `guard` starts and gives the first line of
/// its output.
pub(crate) async fn run(
    command: &CommandLine,
    limit: Duration,
    guard: &Arc<Guard>,
) -> Result<SecretValue, SecretError> {
    run_with(command, limit, guard, &Stop::REAL).await
}

pub(crate) async fn run_with(
    command: &CommandLine,
    limit: Duration,
    guard: &Arc<Guard>,
    stop: &Stop<'_>,
) -> Result<SecretValue, SecretError> {
    // The program only: the arguments may hold the secret itself.
    let source = SourceName::Command {
        program: command.program().to_owned(),
    };
    let fail = |problem| SecretError {
        source: source.clone(),
        problem,
    };
    let unreachable = |detail: String| fail(Problem::Unreachable { detail });
    let timed_out = || {
        fail(Problem::TimedOut {
            seconds: whole_seconds_up(limit),
        })
    };

    // The guard's start and its ready count against the limit.
    let begun = Instant::now();
    let starter = Arc::clone(guard);
    let spawn = move |held: &Held<'_>| starter.spawn(held, KILL_GRACE);
    let (guarded, group) = match start_guard(spawn, limit).await {
        Ok(Some(ready)) => ready,
        // The command never ran, so it is not one that took too long.
        Ok(None) => {
            return Err(fail(Problem::GuardNotReady {
                seconds: whole_seconds_up(limit),
            }));
        }
        Err(error) => return Err(unreachable(error.to_string())),
    };
    let mut start = Command::new(command.program());
    start
        .args(command.args())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .process_group(group.as_raw());
    let left = limit.saturating_sub(begun.elapsed());
    let (child, guarded) = match start_in(start, left, guarded).await {
        Ok(Some(started)) => started,
        Ok(None) => return Err(timed_out()),
        Err(error) => return Err(unreachable(error.to_string())),
    };
    // From here on, whatever ends this call early (a limit, a size, the
    // caller giving up) takes the group with it.
    let mut running = Running::new(child, guarded, group, stop);
    // Held until the command is reaped: a handler that writes to them when
    // it gets SIGTERM must find them open, or the SIGPIPE ends it before it
    // is done, and while it is being stopped they are read and dropped, so
    // it is not blocked on a pipe nobody reads either.
    let (Some(mut stdout), Some(mut stderr)) =
        (running.child.stdout.take(), running.child.stderr.take())
    else {
        return Err(unreachable("the command's output is not piped".to_owned()));
    };

    // Wiped when dropped, with room for all of it up front, so it never grows
    // and leaves an unwiped copy of the secret behind.
    let mut out = Zeroizing::new(Vec::with_capacity(STDOUT_KEPT));
    let mut err = Vec::new();
    let outcome = collect(
        &mut running,
        &mut stdout,
        &mut stderr,
        limit.saturating_sub(begun.elapsed()),
        &mut out,
        &mut err,
    )
    .await;
    let (status, stdout_ended) = match outcome {
        Ok(Outcome::Exited {
            status,
            stdout_ended,
        }) => (status, stdout_ended),
        Ok(Outcome::TooLarge) => {
            running.kill_and_reap().await;
            return Err(fail(Problem::TooLarge {
                limit: MAX_SECRET_BYTES,
            }));
        }
        Err(error) => {
            running.kill_and_reap().await;
            return Err(unreachable(error.to_string()));
        }
        Ok(Outcome::TimedOut) => {
            running.terminate_and_reap(&mut stdout, &mut stderr).await;
            return Err(timed_out());
        }
    };
    // It ran to its end and was reaped, and its guard let go: what it left
    // running is its own business, and the group is not signalled any more.
    let stdout = if stdout_ended {
        Stdout::ReadToEnd(&out)
    } else {
        Stdout::LeftOpen(&out)
    };
    if status.success() {
        command_secret(&source, stdout)
    } else {
        Err(command_failure(&source, status.code(), stdout, &err))
    }
}

/// Starts a guard with `spawn`, under the spawn gate on the blocking pool
/// (decision 58), and waits for it to say it is ready, outside the gate,
/// all within `limit`; with it, the group it leads. `None` is a guard not
/// ready by then: one whose start had not happened is never made, and one
/// that started is killed at once, and reaped, as it is when the call is
/// dropped meanwhile (#968).
pub(crate) async fn start_guard(
    spawn: impl FnOnce(&Held<'_>) -> io::Result<Starting> + Send + 'static,
    limit: Duration,
) -> io::Result<Option<(Guarded, Pid)>> {
    let begun = Instant::now();
    let (handed, mut taken) = tokio::sync::oneshot::channel();
    let gate = tokio::task::spawn_blocking(move || {
        spawn_gate::hold_with(|held| {
            if !handed.is_closed() {
                hand_over_guard(spawn(held), handed);
            }
        });
    });
    let waited = timeout(limit, gate).await;
    taken.close();
    let Ok(starting) = taken.try_recv() else {
        // The limit passed first, or the runtime shut down first.
        waited.map_or(Ok(()), |gate| gate.map_err(io::Error::other))?;
        return Ok(None);
    };
    let starting = starting?;
    // Dropped, as the `?` does, a guard is killed.
    let group = i32::try_from(starting.group())
        .map(Pid::from_raw)
        .map_err(io::Error::other)?;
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
pub(crate) fn hand_over_guard(
    started: io::Result<Starting>,
    to: tokio::sync::oneshot::Sender<io::Result<Starting>>,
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
    ready: tokio::task::JoinHandle<io::Result<Guarded>>,
}

impl Readying {
    /// The guard, once it said it was ready within `limit`; `None` if it
    /// hadn't by then, as a pool with no thread free leaves it waiting.
    async fn within(mut self, limit: Duration) -> io::Result<Option<Guarded>> {
        let Ok(joined) = timeout(limit, &mut self.ready).await else {
            return Ok(None);
        };
        // Over: the guard is the call's, or is dropped and reaped.
        self.group = None;
        joined.map_err(io::Error::other)?.map(Some)
    }
}

impl Drop for Readying {
    fn drop(&mut self) {
        if let Some(group) = self.group {
            signal_group(group, Signal::SIGKILL);
        }
    }
}

/// Starts `command` in the group `guarded` leads, through the spawn gate:
/// no other start inherits the pipe the secret comes through, and the
/// command inherits none of theirs. Waited for on the blocking pool, as a
/// start in flight may stall (decision 58), for at most `limit`; `None` is
/// a start not made by then, which is never made later.
///
/// The start takes the guard once it has the gate; a guard it hasn't taken
/// by the time the call gives up, or is dropped, is killed then, not once
/// the gate comes free. A command handed over to a call that gave up on it
/// is dropped with its guard, which kills its group.
pub(crate) async fn start_in(
    mut command: Command,
    limit: Duration,
    guarded: Guarded,
) -> io::Result<Option<(Child, Guarded)>> {
    let guarded = GuardSlot(Arc::new(Mutex::new(Some(guarded))));
    let taken_by_start = GuardSlot(Arc::clone(&guarded.0));
    let (handed, mut taken) = tokio::sync::oneshot::channel();
    let gate = spawn_gate::hold_blocking(move || {
        // A call that gave up has taken the guard back, and killed it.
        let Some(guarded) = taken_by_start.take() else {
            return;
        };
        // One that bounces is dropped, and so killed, right here.
        let _ = handed.send(command.spawn().map(|child| (child, guarded)));
    });
    let waited = timeout(limit, gate).await;
    // A start handed over before this is the caller's; one handed over
    // after it is the gate's to kill.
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

/// The limit in whole seconds, rounded up, and at least one.
pub(crate) fn whole_seconds_up(limit: Duration) -> u64 {
    limit
        .as_secs()
        .saturating_add(u64::from(limit.subsec_nanos() > 0))
        .max(1)
}

/// The command, its process group and the guard that leads it. The group is
/// killed when this is dropped while the command is still unreaped: a future
/// that is dropped mid-run must not leave a command behind, and
/// `kill_on_drop` reaches only the command itself.
///
/// The group is signalled only while the command is unreaped, and each
/// signal at most once: a command that ended leaves what it started running,
/// and lets its guard go as soon as it is reaped, so the guard signals
/// nothing either. A guard still here when this is dropped is a killed
/// command's, and is dropped with it, which kills its group once more and
/// hands it to the reaper.
struct Running<'a> {
    child: Child,
    group: Pid,
    guarded: Option<Guarded>,
    stop: &'a Stop<'a>,
    terminated: bool,
    killed: bool,
}

impl<'a> Running<'a> {
    /// The command `child`, which was started in `group`, the one `guarded`
    /// leads.
    fn new(child: Child, guarded: Guarded, group: Pid, stop: &'a Stop<'a>) -> Self {
        Self {
            child,
            group,
            guarded: Some(guarded),
            stop,
            terminated: false,
            killed: false,
        }
    }

    /// Lets the guard go, once the command was reaped with no SIGKILL sent.
    fn release(&mut self) {
        if let Some(guarded) = self.guarded.take() {
            guarded.release();
        }
    }

    fn send(&mut self, signal: Signal) {
        let sent = match signal {
            Signal::SIGKILL => &mut self.killed,
            _ => &mut self.terminated,
        };
        // Tokio gives no id once the child has been waited for.
        if *sent || self.child.id().is_none() {
            return;
        }
        *sent = true;
        (self.stop.signal)(self.group, signal);
    }

    /// Signals the group and waits for the command, for as long as the stop
    /// allows: a command no signal reaches does not hold the caller up.
    async fn kill_and_reap(&mut self) {
        self.send(Signal::SIGKILL);
        let _ = timeout(self.stop.reap_limit, self.child.wait()).await;
    }

    /// SIGTERM to the group, and SIGKILL once the grace has passed with the
    /// command still running. Whatever the command writes meanwhile is read
    /// and dropped. A command that ended on the SIGTERM is reaped, nothing
    /// more is sent, and its guard is let go: what it started and left
    /// running, if it ignored the SIGTERM, runs on. The whole call takes at
    /// most the grace and the reap limit.
    async fn terminate_and_reap(&mut self, stdout: &mut ChildStdout, stderr: &mut ChildStderr) {
        self.send(Signal::SIGTERM);
        let ended = wait_draining(&mut self.child, stdout, stderr);
        if timeout(self.stop.grace, ended).await.is_err() {
            self.kill_and_reap().await;
        } else {
            self.release();
        }
    }
}

impl Drop for Running<'_> {
    fn drop(&mut self) {
        self.send(Signal::SIGKILL);
    }
}

/// Signals the whole process group: nothing left in it is not an error.
fn signal_group(group: Pid, signal: Signal) {
    let _ = killpg(group, signal);
}

/// Waits for the command while reading what it writes and dropping it. A
/// command that is being stopped may say more on its way out than a pipe
/// holds, and one that is blocked on a pipe nobody reads can't finish its
/// handler.
async fn wait_draining(
    child: &mut Child,
    stdout: &mut ChildStdout,
    stderr: &mut ChildStderr,
) -> io::Result<ExitStatus> {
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
    // Wiped: a command that is being stopped may still write its secret.
    let mut chunk = Zeroizing::new([0_u8; READ_CHUNK]);
    while matches!(reader.read(&mut chunk[..]).await, Ok(read) if read > 0) {}
}

enum Outcome {
    /// The command exited; `stdout_ended` is whether its stdout was read to
    /// its end, rather than left when the grace was over.
    Exited {
        status: ExitStatus,
        stdout_ended: bool,
    },
    /// Stdout went past the limit.
    TooLarge,
    /// The command was still running at its limit.
    TimedOut,
}

enum End {
    Eof,
    Full,
}

/// Reads stdout and stderr while the command runs, under `limit`, then gives
/// the pipes [`PIPE_GRACE`] to end. The limit is the command's: once it has
/// exited and been reaped, what is left is a pipe a daemon may hold open,
/// which the grace bounds, so a command that ended in time is never timed
/// out, and the group is signalled only while the command is not reaped.
/// Stdout was read to its end when its read gave the end before the grace
/// was over. A command that ended lets its guard go as soon as it is
/// reaped, before its pipes are given the grace.
async fn collect(
    running: &mut Running<'_>,
    stdout: &mut ChildStdout,
    stderr: &mut ChildStderr,
    limit: Duration,
    out: &mut Vec<u8>,
    err: &mut Vec<u8>,
) -> io::Result<Outcome> {
    let mut out_read = pin!(read_capped(stdout, out, STDOUT_KEPT, true));
    let mut err_read = pin!(read_capped(stderr, err, STDERR_KEPT, false));
    // Set once stdout was read to its end, and only then.
    let mut out_done = false;
    let mut err_done = false;
    let child = &mut running.child;
    let ended = async {
        loop {
            tokio::select! {
                result = &mut out_read, if !out_done => match result? {
                    End::Full => return Ok(None),
                    End::Eof => out_done = true,
                },
                // A stderr that can't be read is a stderr with nothing more in it.
                _ = &mut err_read, if !err_done => err_done = true,
                status = child.wait() => return status.map(Some),
            }
        }
    };
    let status = match timeout(limit, ended).await {
        Err(_elapsed) => return Ok(Outcome::TimedOut),
        Ok(Err(error)) => return Err(error),
        Ok(Ok(None)) => return Ok(Outcome::TooLarge),
        Ok(Ok(Some(status))) => status,
    };
    running.release();

    let drained = async {
        let (out_end, ()) = tokio::join!(
            async {
                if out_done {
                    return Ok(End::Eof);
                }
                let end = (&mut out_read).await;
                out_done = matches!(end, Ok(End::Eof));
                end
            },
            async {
                if !err_done {
                    let _ = (&mut err_read).await;
                }
            },
        );
        out_end
    };
    match timeout(PIPE_GRACE, drained).await {
        Ok(Ok(End::Full)) => Ok(Outcome::TooLarge),
        Ok(Err(error)) => Err(error),
        // Ended, or kept open by a daemon: go on with what was read.
        Ok(Ok(End::Eof)) | Err(_) => Ok(Outcome::Exited {
            status,
            stdout_ended: out_done,
        }),
    }
}

/// Reads `reader` into `kept`, which keeps at most `keep` bytes. With
/// `stop_when_full` it stops as soon as `keep` bytes are there; without, it
/// reads on to the end and drops the rest, so the writer is never blocked.
async fn read_capped(
    mut reader: impl AsyncRead + Unpin,
    kept: &mut Vec<u8>,
    keep: usize,
    stop_when_full: bool,
) -> io::Result<End> {
    // Wiped: it held the last bytes read, which may be the secret's.
    let mut chunk = Zeroizing::new([0_u8; READ_CHUNK]);
    loop {
        let read = reader.read(&mut chunk[..]).await?;
        if read == 0 {
            return Ok(End::Eof);
        }
        let room = keep.saturating_sub(kept.len());
        if let Some(bytes) = chunk.get(..read.min(room)) {
            kept.extend_from_slice(bytes);
        }
        if stop_when_full && kept.len() >= keep {
            return Ok(End::Full);
        }
    }
}
