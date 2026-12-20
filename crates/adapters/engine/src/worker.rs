//! The worker side: read one [`JobSpec`] from stdin, run it, and report
//! [`WorkerEvent`]s on stdout, one JSON object per line.
//!
//! The worker is a process of its own (technical design §4.1) because
//! `rustic_core` can't be canceled, keeps whole indexes in memory and runs
//! its own Tokio runtimes. [`main`] is what `ladderback worker` does: it routes
//! rustic's logging into the event stream, exits on SIGTERM, and runs the job.
//!
//! Nothing the job holds secret reaches the stream: the worker masks the
//! password, the secrets its settings resolved to, the credential options and
//! the passwords in URLs, in every text it writes. What the programs it
//! starts write to stderr, it can't mask; the daemon does that.

mod browse;
mod cancel;
pub(crate) mod convert;
mod dump;
mod events;
mod fake;
mod find;
mod findings;
mod index_missing;
mod index_scan;
mod jobs;
mod listing;
mod locks;
mod logging;
mod panic_hook;
mod parent_trees;
mod progress;
mod prune_age;
mod prune_damage;
mod repository;
mod restore;
mod stdio;
pub(crate) mod tmp_files;
mod watchdog;

pub(crate) use convert::backup_options;

use std::cell::RefCell;
use std::fs::File;
use std::io::{self, BufRead, Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use api::{ErrorCode, MsgArg};
use app::ports::{PriorityRefusal, ProcessPriority};
use domain::execution::deadline::Deadline;
use domain::planning::Lowering;
use domain::{OperationId, RepositoryId, SignedDuration, Timestamp};

use crate::cache_lock::CacheLock;
use crate::job::{
    DeleteAnswer, JobKind, JobSpec, Level, MAX_ANSWER_BYTES, MAX_MESSAGE_BYTES, MAX_MESSAGE_READ,
    OpResult, RepositorySpec, WorkerEvent, exit_code,
};
use cancel::{AfterCancel, Cancel, Cause, DeleteGate};
use convert::JobError;
use events::Events;
use watchdog::{Terminate, WallClock, Watchdog};

/// How the worker process should exit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Exit {
    /// The job ran and its result or failure was reported.
    Reported { failed: bool },
    /// A cancel ended the job, which reports nothing more.
    Canceled,
    /// The deadline ended a backup that wound down. Its failure is the
    /// stream's last line, written by the watchdog or else at the exit.
    DeadlinePassed,
    /// Stop at once with this code, reporting nothing more: a fake job
    /// imitating a crashed engine.
    Abrupt(u8),
}

impl Exit {
    pub fn code(self) -> i32 {
        match self {
            Self::Reported { failed: false } => 0,
            Self::Reported { failed: true } => 1,
            Self::Canceled => exit_code::TERMINATED,
            Self::DeadlinePassed => exit_code::DEADLINE_PASSED,
            Self::Abrupt(code) => i32::from(code),
        }
    }
}

/// What `ladderback worker` does. Never returns normally: the process exits
/// with the job's [`Exit`] code, or 74 when the events can't be written.
///
/// `program` is the program and its build as its `--version` prints them,
/// `ladderback 0.3.0+3f937cf`: every snapshot a backup writes names it
/// (decision 90). `lowering` is what the daemon asked the worker to lower
/// itself to, and the port that does it: the worker lowers itself first,
/// before it reads its job or anything else (decision 209).
pub fn main(program: &'static str, lowering: Option<(Lowering, &dyn ProcessPriority)>) -> ExitCode {
    // Who started the worker, and the signals it stops on, taken before the
    // kernel is asked for the parent-death signal: one that comes early waits
    // for its handler instead of ending the worker.
    #[cfg(unix)]
    let daemon = std::os::unix::process::parent_id();
    #[cfg(unix)]
    let signals = signal_hook::iterator::Signals::new([
        signal_hook::consts::SIGTERM,
        signal_hook::consts::SIGHUP,
    ]);
    #[cfg(target_os = "linux")]
    if signals.is_ok() {
        die_with_the_daemon();
    }
    // Descriptor 1 stops being the event pipe: nothing a library prints, or a
    // program the worker starts, can reach the stream or hold it open.
    #[cfg(unix)]
    let stream = match stdio::detach_stdout() {
        Ok(stream) => stream,
        Err(error) => {
            say(&format!("cannot set up the event stream: {error}"));
            std::process::exit(exit_code::EVENTS_UNWRITABLE);
        }
    };
    #[cfg(not(unix))]
    let stream = io::stdout();
    // Descriptor 0 stops being the daemon's pipe too: a prune's answer comes
    // on it, and a program the worker starts must neither take it nor wait
    // on it (decision 161). Kept, the job still runs, as it did before.
    #[cfg(unix)]
    let input: Box<dyn Read + Send> = match stdio::detach_stdin() {
        Ok(input) => Box::new(input),
        Err(error) => {
            say(&format!(
                "cannot keep stdin from the programs the worker starts: {error}"
            ));
            Box::new(io::stdin())
        }
    };
    #[cfg(not(unix))]
    let input = io::stdin();
    // Rustic's progress and log callbacks have nobody to tell about a stream
    // that can't be written, so the worker gives itself up: the daemon is gone.
    let events =
        Events::with_broken_stream(stream, || std::process::exit(exit_code::EVENTS_UNWRITABLE));
    panic_hook::install(events.clone());
    if let Err(error) = logging::install(events.clone()) {
        say(&format!("cannot route logs into events: {error}"));
    }
    let mut process = Process::real(program);
    #[cfg(unix)]
    if let Err(error) = signals
        .and_then(|signals| exit_on_signal(signals, daemon, events.clone(), process.cancel.clone()))
    {
        say(&format!(
            "cannot handle SIGTERM or SIGHUP, so a stop can't wind the job down and the daemon's death is noticed only at the next event: {error}"
        ));
    }
    if let Some((lowering, port)) = lowering {
        match lower_priority(&events, std::process::id(), lowering, port) {
            Ok(refused) => process.priority_refused = refused,
            Err(error) => {
                say(&format!("cannot write events: {error}"));
                std::process::exit(exit_code::EVENTS_UNWRITABLE)
            }
        }
    }
    match run_events(input, events, std::process::id(), process) {
        // An abrupt exit may use any code, including ones outside u8.
        Ok(exit) => std::process::exit(exit.code()),
        Err(error) => {
            say(&format!("cannot write events: {error}"));
            std::process::exit(exit_code::EVENTS_UNWRITABLE)
        }
    }
}

/// A line on stderr, for whoever started the worker. A worker that can't
/// write to stderr has nothing better to do.
fn say(text: &str) {
    let _ = writeln!(io::stderr(), "ladderback worker: {text}");
}

/// Lowers this worker, `pid`, as `lowering` says, through `port`, and
/// returns the parts the system refused. They are one warning in the log,
/// in the system's words, and the job runs on at the priority the worker
/// started with for those parts: a container that refuses a change of
/// priority must not fail the backup.
fn lower_priority(
    events: &Events,
    pid: u32,
    lowering: Lowering,
    port: &dyn ProcessPriority,
) -> io::Result<Vec<PriorityRefusal>> {
    let refused = port.lower(pid, lowering);
    if refused.is_empty() {
        return Ok(refused);
    }
    let said: Vec<String> = refused.iter().map(ToString::to_string).collect();
    events.emit(&WorkerEvent::Log {
        level: Level::Warn,
        message: format!(
            "the worker runs at the priority it started with where the system refused to lower it ({})",
            said.join("; ")
        ),
    })?;
    Ok(refused)
}

/// Asks the kernel for a SIGHUP when the process that started this worker
/// is gone, so a daemon that dies (a crash, the OOM killer, SIGKILL) doesn't
/// leave workers running against the repository. Linux only: elsewhere a
/// worker ends at its next event, when its pipe is broken.
///
/// The kernel sends it when the parent *thread* ends, too, and the daemon
/// starts workers on tokio's blocking pool, whose threads end after 10 s
/// without work while the daemon lives on. So it is SIGHUP, not the daemon's
/// SIGTERM, and [`exit_on_signal`] stops on it only once the daemon is gone
/// (#448). Without this call, nothing bounds a worker whose daemon died while
/// it was between two events.
#[cfg(target_os = "linux")]
fn die_with_the_daemon() {
    use nix::sys::prctl::set_pdeathsig;
    use nix::sys::signal::Signal;

    if let Err(error) = set_pdeathsig(Signal::SIGHUP) {
        say(&format!(
            "cannot ask for SIGHUP when the daemon dies: {error}"
        ));
    }
}

/// Runs the job read from `input`, writing events to `output`, as the
/// `program` that [`main`] names. Fails only if `output` can't be written,
/// for example because the daemon went away.
///
/// Unlike [`main`], this leaves the process alone: no logger, no signal
/// handler. A job with a deadline still exits the process when it passes.
pub fn run(
    input: impl Read + Send + 'static,
    output: impl Write + Send + 'static,
    pid: u32,
    program: &'static str,
) -> io::Result<Exit> {
    run_events(input, Events::new(output), pid, Process::real(program))
}

/// What a job takes from the process it runs in: the program it is, and the
/// effects a deadline needs, injectable for tests.
#[derive(Clone)]
pub(crate) struct Process {
    /// The program and its build, as [`main`] was given them.
    program: &'static str,
    clock: WallClock,
    terminate: Terminate,
    cancel: Cancel,
    /// How long a backup stopped while it archives may wind down before the
    /// worker exits anyway: [`WIND_DOWN_LIMIT`] but in tests.
    wind_down_limit: Duration,
    /// How long a prune waits for the daemon's answer before it deletes
    /// nothing: [`ANSWER_WAIT`] but in tests.
    answer_wait: Duration,
    /// The parts of its priority the system refused this worker: each is a
    /// warning of the operation's, sent right after `Started` (#2064).
    priority_refused: Vec<PriorityRefusal>,
}

impl Process {
    fn real(program: &'static str) -> Self {
        Self {
            program,
            clock: Arc::new(Timestamp::now),
            terminate: Arc::new(|code| {
                std::process::exit(code);
            }),
            cancel: Cancel::default(),
            wind_down_limit: WIND_DOWN_LIMIT,
            answer_wait: ANSWER_WAIT,
            priority_refused: Vec::new(),
        }
    }
}

/// What a finished job leaves for the worker to report.
pub(crate) enum Done {
    Result(OpResult),
    /// The job wrote its result itself, with [`Context::report`], and has
    /// nothing more to say.
    Reported,
    /// A cancel, or the deadline, ended the job: exit as its cause says,
    /// reporting nothing more.
    Canceled,
    /// Exit at once with this code and report nothing more.
    Abrupt(u8),
}

/// Everything a job needs from the worker around it.
pub(crate) struct Context {
    pub(crate) events: Events,
    pub(crate) cache_dir: Option<PathBuf>,
    op_id: OperationId,
    pid: u32,
    watchdog_interval: Duration,
    process: Process,
    watchdog: RefCell<Option<Watchdog>>,
    /// Held until the worker ends: see [`Context::lock_cache`].
    cache_lock: RefCell<Option<CacheLock>>,
    /// The rest of stdin, after the job spec's line, where a prune reads its
    /// one answer: see [`Context::delete_gate`].
    answers: RefCell<Option<Box<dyn BufRead + Send>>>,
    /// Where a prune takes its deletion hold before it asks, if anywhere.
    deletion_hold: Option<PathBuf>,
    /// The deletion hold, once taken: held until the worker ends, so the
    /// kernel lets go of it however the worker ends (I1, #2214).
    held: Arc<OnceLock<File>>,
    /// Why the deletion hold couldn't be taken, if it couldn't: the
    /// operating system's own message.
    unheld: Arc<OnceLock<String>>,
}

impl Context {
    fn new(events: Events, spec: &JobSpec, pid: u32, process: Process) -> Self {
        Self {
            events,
            cache_dir: spec.cache_dir.clone(),
            op_id: spec.op_id,
            pid,
            watchdog_interval: Duration::from_millis(spec.watchdog_interval_ms),
            process,
            watchdog: RefCell::new(None),
            cache_lock: RefCell::new(None),
            answers: RefCell::new(None),
            deletion_hold: spec.deletion_hold.clone(),
            held: Arc::default(),
            unheld: Arc::default(),
        }
    }

    /// This context, reading the daemon's answers from `answers`.
    fn with_answers(self, answers: Box<dyn BufRead + Send>) -> Self {
        *self.answers.borrow_mut() = Some(answers);
        self
    }

    /// The gate a prune's backends ask at their first removal (§16,
    /// decision 161): it asks the daemon, with
    /// [`WorkerEvent::ReadyToDelete`], whether the prune may delete, and
    /// waits at most the process's answer wait for its one line on stdin.
    /// The gate of a second call hears no answer.
    ///
    /// Before it asks, it takes the prune's deletion hold, when the spec
    /// names one, and holds it until the worker ends: a prune that can't
    /// take it asks nothing, so it deletes nothing (I1, #2214).
    pub(crate) fn delete_gate(&self) -> DeleteGate {
        let answers = self.answers.borrow_mut().take();
        let events = self.events.clone();
        let wait = self.process.answer_wait;
        let hold = self.deletion_hold.clone();
        let held = Arc::clone(&self.held);
        let unheld = Arc::clone(&self.unheld);
        DeleteGate::new(move || {
            let answers = answers?;
            if let Some(hold) = hold {
                match take_hold(&hold) {
                    Ok(file) => held.set(file).ok()?,
                    Err(error) => {
                        let _ = unheld.set(error.to_string());
                        return None;
                    }
                }
            }
            ask_to_delete(&events, answers, wait)
        })
    }

    /// Why the prune's deletion hold couldn't be taken, if it was tried and
    /// couldn't be.
    pub(crate) fn unheld(&self) -> Option<&str> {
        self.unheld.get().map(String::as_str)
    }

    /// Takes `dir` as this worker's cache until the worker ends. Two workers
    /// must not share a cache directory (§4.1), and a daemon that was
    /// restarted can't know which ones are in use, so a directory another
    /// worker holds is refused: the caller runs without a cache instead.
    pub(crate) fn lock_cache(&self, dir: &Path) -> io::Result<()> {
        *self.cache_lock.borrow_mut() = Some(CacheLock::acquire(dir)?);
        Ok(())
    }

    /// Reports that the job began its work on `repository`, the one it
    /// opened, if any, and arms the deadline watchdog when the job has a
    /// budget. Called right before the repository index is read, because
    /// the deadline counts from there. A deadline that has passed already
    /// ends the process before this returns.
    pub(crate) fn start(
        &self,
        budget: Option<SignedDuration>,
        repository: Option<&RepositoryId>,
    ) -> io::Result<()> {
        self.start_until(budget, None, repository)
    }

    /// [`Self::start`], the deadline coming no later than `latest` however
    /// late the index read (I3, decision 257).
    pub(crate) fn start_until(
        &self,
        budget: Option<SignedDuration>,
        latest: Option<Timestamp>,
        repository: Option<&RepositoryId>,
    ) -> io::Result<()> {
        let index_read_at = (self.process.clock)();
        self.events.emit(&WorkerEvent::Started {
            op_id: self.op_id,
            pid: self.pid,
            index_read_at,
            repository: repository.cloned(),
        })?;
        for refusal in &self.process.priority_refused {
            self.events.emit(&WorkerEvent::Warning {
                code: api::WarningCode::PriorityNotLowered,
                item: Some(refusal.part.code().to_owned()),
                during: "worker".to_owned(),
                detail: refusal.reason.code().to_owned(),
            })?;
        }
        if let Some(budget) = budget {
            let watchdog = Watchdog::start(
                Deadline::after_index_read(index_read_at, budget).no_later_than(latest),
                self.watchdog_interval,
                self.events.clone(),
                &self.process,
            );
            *self.watchdog.borrow_mut() = Some(watchdog);
        }
        Ok(())
    }

    /// The job's work is done. What is left (reporting the result, dropping
    /// the repository) is not what the deadline guards, and must not be
    /// failed by a deadline that passes meanwhile.
    pub(crate) fn disarm(&self) {
        drop(self.watchdog.borrow_mut().take());
    }

    /// Writes the job's result now, for a job whose cleanup comes after it:
    /// the result must not wait for the repository to be dropped.
    pub(crate) fn report(&self, result: OpResult) -> io::Result<()> {
        self.events.emit(&WorkerEvent::Result(result))
    }

    pub(crate) fn log(&self, level: Level, message: String) -> io::Result<()> {
        self.events.emit(&WorkerEvent::Log { level, message })
    }

    /// The worker's cancel: what a SIGTERM asks for.
    pub(crate) fn cancel(&self) -> &Cancel {
        &self.process.cancel
    }

    /// The program and its build, which a backup's snapshot names.
    pub(crate) fn program(&self) -> &'static str {
        self.process.program
    }
}

fn run_events(
    input: impl Read + Send + 'static,
    events: Events,
    pid: u32,
    process: Process,
) -> io::Result<Exit> {
    // A job spec is one line of a few kilobytes; one past the protocol's
    // message cap is refused, and never read past the cap.
    let mut input = io::BufReader::new(input.take(MAX_MESSAGE_READ));
    let mut raw = Vec::new();
    let spec = match input
        .read_until(b'\n', &mut raw)
        .map_err(|e| e.to_string())
        .and_then(|_| {
            if raw.last() == Some(&b'\n') {
                raw.pop();
            }
            if raw.len() > MAX_MESSAGE_BYTES {
                Err(format!("job spec exceeds {MAX_MESSAGE_BYTES} bytes"))
            } else {
                serde_json::from_slice::<JobSpec>(&raw).map_err(|e| e.to_string())
            }
        }) {
        Ok(spec) => spec,
        Err(detail) => {
            events.emit(&WorkerEvent::Failed {
                code: ErrorCode::InvalidJobSpec,
                args: Vec::new(),
                detail: Some(detail),
            })?;
            return Ok(Exit::Reported { failed: true });
        }
    };
    // From here on, the secrets of the job never reach the stream (I4).
    if let Some(repository) = repository_of(&spec.job) {
        events.redact_with(repository.redactor());
    }
    // A probe tries a location the choice may skip: what the backend logs
    // there is detail, and the daemon logs the choice itself (#494).
    if matches!(spec.job, JobKind::Probe(_)) {
        events.log_backend_at_debug();
    }
    // The job is taken. The daemon times a worker out that has said nothing
    // by its start timeout, and opening a repository can take longer than
    // that: this line, which holds nothing of the job, comes before it.
    events.emit(&WorkerEvent::Log {
        level: Level::Debug,
        message: "job accepted".to_owned(),
    })?;
    let ctx = Context::new(events.clone(), &spec, pid, process).with_answers(Box::new(input));
    let outcome = match &spec.job {
        JobKind::Fake(job) => fake::run(&ctx, job),
        JobKind::Identify(repository) => jobs::identify(&ctx, repository),
        JobKind::Probe(repository) => jobs::probe(&ctx, repository),
        JobKind::Init(repository) => jobs::init(&ctx, repository),
        JobKind::Backup(job) => jobs::backup(&ctx, job),
        JobKind::Forget(job) => jobs::forget(&ctx, job),
        JobKind::Rewrite(job) => jobs::rewrite(&ctx, job),
        JobKind::Prune(job) => jobs::prune(&ctx, job),
        JobKind::PrunePlan(job) => jobs::prune_plan(&ctx, job),
        JobKind::Check(job) => jobs::check(&ctx, job),
        JobKind::Ls(repository) => jobs::ls(&ctx, repository),
        JobKind::Browse(job) => jobs::browse(&ctx, job),
        JobKind::Find(job) => jobs::find(&ctx, job),
        JobKind::Stats(repository) => jobs::stats(&ctx, repository),
        JobKind::Restore(job) => restore::restore(&ctx, job),
        JobKind::RestorePlan(job) => restore::plan(&ctx, job),
        JobKind::Dump(job) => dump::dump(&ctx, job),
    };
    match outcome {
        Ok(Done::Result(result)) => {
            events.emit(&WorkerEvent::Result(result))?;
            Ok(Exit::Reported { failed: false })
        }
        Ok(Done::Reported) => Ok(Exit::Reported { failed: false }),
        Ok(Done::Canceled) => Ok(exit_of_canceled(&events, ctx.cancel())),
        Ok(Done::Abrupt(code)) => Ok(Exit::Abrupt(code)),
        Err(JobError::Failed { code, detail }) => {
            events.emit(&WorkerEvent::Failed {
                code,
                args: Vec::new(),
                detail: Some(detail),
            })?;
            Ok(Exit::Reported { failed: true })
        }
        // Only a restore and a download judge the data (#2229): any other
        // job fails in rustic's words, as before.
        Err(JobError::IndexMissing { detail, .. }) => {
            events.emit(&WorkerEvent::Failed {
                code: ErrorCode::OperationFailed,
                args: Vec::new(),
                detail: Some(detail),
            })?;
            Ok(Exit::Reported { failed: true })
        }
        // Which fault and the pack, as the code's arguments (#2231).
        Err(JobError::PackMissing { what, pack, detail }) => {
            events.emit(&WorkerEvent::Failed {
                code: ErrorCode::PruneRefusedPackMissing,
                args: vec![
                    ("what".to_owned(), MsgArg::Text(what.code().to_owned())),
                    ("pack".to_owned(), MsgArg::Text(pack)),
                ],
                detail: Some(detail),
            })?;
            Ok(Exit::Reported { failed: true })
        }
        // The half whose server refused, as the code's optional argument.
        Err(JobError::CredentialsRefused { half, detail }) => {
            events.emit(&WorkerEvent::Failed {
                code: ErrorCode::CredentialsRefused,
                args: half
                    .map(|half| ("half".to_owned(), MsgArg::Text(half.code().to_owned())))
                    .into_iter()
                    .collect(),
                detail: Some(detail),
            })?;
            Ok(Exit::Reported { failed: true })
        }
        Err(JobError::Events(error)) => Err(error),
    }
}

/// Creates the deletion hold at `path`, readable and writable by its owner
/// alone and never through a link, and locks it: an error when it is a
/// link, can't be made, or another process holds it.
fn take_hold(path: &Path) -> io::Result<File> {
    use std::os::unix::fs::OpenOptionsExt as _;

    let file = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .custom_flags(nix::fcntl::OFlag::O_NOFOLLOW.bits())
        .open(path)?;
    file.try_lock().map_err(io::Error::from)?;
    // Kept across a power cut, the file and its folder's entry for it, so
    // that a worker that outlives its daemon is still told by its hold
    // (Rereview2214).
    file.sync_all()?;
    if let Some(folder) = path.parent() {
        File::open(folder)?.sync_all()?;
    }
    Ok(file)
}

/// Asks the daemon, with [`WorkerEvent::ReadyToDelete`], whether the prune
/// may delete, and waits at most `wait` for its answer on `answers` (§16,
/// decision 161). No answer in time, a closed stdin, a line that is no
/// [`DeleteAnswer`], or a question that can't be written is `None`: the
/// prune deletes nothing on anything but [`DeleteAnswer::Delete`].
fn ask_to_delete(
    events: &Events,
    answers: Box<dyn BufRead + Send>,
    wait: Duration,
) -> Option<DeleteAnswer> {
    events.emit(&WorkerEvent::ReadyToDelete).ok()?;
    // Read on a thread of its own, so that a daemon that never answers
    // holds the prune no longer than the wait: the thread ends with the
    // worker.
    let (sender, answer) = std::sync::mpsc::sync_channel(1);
    std::thread::Builder::new()
        .name("delete-answer".to_owned())
        .spawn(move || {
            let _ = sender.send(read_answer(answers));
        })
        .ok()?;
    answer.recv_timeout(wait).ok().flatten()
}

/// The daemon's one answer line, or `None` for anything else: the end of
/// stdin, a line past [`MAX_ANSWER_BYTES`], or one that is no answer.
fn read_answer(answers: impl BufRead) -> Option<DeleteAnswer> {
    let mut line = Vec::new();
    answers
        .take(MAX_ANSWER_BYTES as u64 + 1)
        .read_until(b'\n', &mut line)
        .ok()?;
    if line.last() == Some(&b'\n') {
        line.pop();
    }
    if line.len() > MAX_ANSWER_BYTES {
        return None;
    }
    serde_json::from_slice(&line).ok()
}

/// How a job the cancel ended exits: as the cancel's first cause says. A
/// deadline's failure the watchdog couldn't write, because another line
/// was being written then, goes out now as the stream's last line.
fn exit_of_canceled(events: &Events, cancel: &Cancel) -> Exit {
    match cancel.cause() {
        Some(Cause::Deadline) => {
            // Nothing happens when the watchdog wrote it, or a SIGTERM
            // ended the stream since.
            events.end(Some(&watchdog::deadline_failure()), LAST_LINE_PATIENCE);
            Exit::DeadlinePassed
        }
        Some(Cause::Cancel) | None => Exit::Canceled,
    }
}

fn repository_of(job: &JobKind) -> Option<&RepositorySpec> {
    match job {
        JobKind::Fake(_) => None,
        JobKind::Identify(repository) | JobKind::Probe(repository) | JobKind::Init(repository) => {
            Some(repository)
        }
        JobKind::Ls(repository) | JobKind::Stats(repository) => Some(repository),
        JobKind::Backup(job) => Some(&job.repo),
        JobKind::Forget(job) => Some(&job.repo),
        JobKind::Rewrite(job) => Some(&job.repo),
        JobKind::Prune(job) => Some(&job.repo),
        JobKind::PrunePlan(job) => Some(&job.repo),
        JobKind::Check(job) => Some(&job.repo),
        JobKind::Browse(job) => Some(&job.repo),
        JobKind::Find(job) => Some(&job.repo),
        JobKind::Restore(job) | JobKind::RestorePlan(job) => Some(&job.repo),
        JobKind::Dump(job) => Some(&job.repo),
    }
}

/// How long a backup stopped while it archives, by SIGTERM or by its
/// deadline, may wind down before the worker exits anyway. This bounds a
/// worker whose daemon is gone; the daemon's grace period (`STOP_GRACE`,
/// 35 s) is longer, so a stopped worker ends here, not on the daemon's
/// SIGKILL (decision 50).
pub(crate) const WIND_DOWN_LIMIT: Duration = Duration::from_secs(30);

/// How long a prune waits for the daemon's answer to its question before
/// it deletes nothing. The daemon answers from what it holds, at once; this
/// bounds a daemon that stalls. It runs on the monotonic clock, which stops
/// while the computer sleeps, so it doesn't bound a daemon suspended
/// between its check and its answer: that window is accepted (§16,
/// decision 161).
pub(crate) const ANSWER_WAIT: Duration = Duration::from_secs(60);

/// How long the worker waits for a line being written before it ends the
/// stream: a writer stuck on a full pipe must not hold its exit back.
const LAST_LINE_PATIENCE: Duration = Duration::from_millis(250);

/// On SIGTERM, the daemon's stop, the worker waits for the line it is
/// writing, writes nothing more and exits. Nothing in rustic needs a clean
/// shutdown: its writes are safe to interrupt anywhere (§4.1), which the
/// kill-at-random-points test proves. A backup that is saving data winds down
/// instead (`Cancel`): it lets rustic save the index of the packs it wrote,
/// writes no snapshot, and ends the worker itself, with the same code.
///
/// A SIGHUP, the parent-death signal (`die_with_the_daemon`), does the same
/// once the worker's parent is no longer `daemon`, the process that started
/// it: while the daemon lives, it is only a thread of the daemon that ended.
#[cfg(unix)]
fn exit_on_signal(
    mut signals: signal_hook::iterator::Signals,
    daemon: u32,
    events: Events,
    cancel: Cancel,
) -> io::Result<()> {
    use signal_hook::consts::SIGTERM;

    std::thread::Builder::new()
        .name("stop-signals".to_owned())
        .spawn(move || {
            let stops = |signal| signal == SIGTERM || std::os::unix::process::parent_id() != daemon;
            if signals.forever().any(stops) {
                let after = cancel.request();
                events.end(None, LAST_LINE_PATIENCE);
                if after == AfterCancel::WindDown {
                    std::thread::sleep(WIND_DOWN_LIMIT);
                }
                std::process::exit(crate::job::exit_code::TERMINATED);
            }
        })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::assert_matches;
    use std::sync::Mutex;
    use std::sync::mpsc;

    use domain::secrets::SecretValue;

    use super::events::testing::capture;
    use super::*;
    use crate::job::{FakeEndSpec, FakeJobSpec};

    /// The program the tests' workers say they are.
    const PROGRAM: &str = "ladderback 0.0.0-test";

    fn fake_spec(budget: Option<SignedDuration>, steps: u32) -> JobSpec {
        JobSpec {
            op_id: OperationId::from_uuid(domain::Uuid::from_u128(9)),
            deletion_hold: None,
            cache_dir: None,
            watchdog_interval_ms: 10,
            job: JobKind::Fake(FakeJobSpec {
                steps,
                step_delay_ms: 0,
                warnings: Vec::new(),
                end: FakeEndSpec::Succeed,
                deadline_budget: budget,
                latest_deadline: None,
            }),
        }
    }

    /// A container may refuse a change of priority: the worker says so in
    /// one warning, naming each part refused, and the job runs on (#2041).
    #[test]
    fn a_priority_the_system_refuses_is_one_warning_and_the_job_still_succeeds() {
        use domain::planning::{BackgroundWork, Priority};

        let (events, capture) = capture();
        let port = app::fakes::FakeProcessPriority::refusing();
        let lowering = Priority::Background.lowering(BackgroundWork::Backup);
        lower_priority(&events, 42, lowering, &port).unwrap();
        let input = serde_json::to_vec(&fake_spec(None, 1)).unwrap();
        let exit = run_events(io::Cursor::new(input), events, 42, Process::real(PROGRAM)).unwrap();
        assert_eq!(exit, Exit::Reported { failed: false });
        assert_eq!(port.asked(), [(42, lowering)]);
        let events = capture.parsed();
        let warnings: Vec<_> = events
            .iter()
            .filter_map(|event| match event {
                WorkerEvent::Log {
                    level: Level::Warn,
                    message,
                } => Some(message.as_str()),
                _ => None,
            })
            .collect();
        let [warning] = warnings.as_slice() else {
            panic!("expected one warning: {events:?}");
        };
        assert!(
            warning.contains("nice: Operation not permitted"),
            "{warning}"
        );
        assert_eq!(
            warning.matches("Operation not permitted").count(),
            2,
            "{warning}"
        );
        assert_matches!(events.last(), Some(WorkerEvent::Result(_)));
    }

    #[test]
    fn a_priority_the_system_takes_is_not_mentioned() {
        let (events, capture) = capture();
        let port = app::fakes::FakeProcessPriority::default();
        let seven = Lowering {
            nice: domain::planning::Nice::new(7).unwrap(),
            disk: domain::planning::DiskPriority::AsStarted,
        };
        assert_eq!(
            lower_priority(&events, 42, seven, &port).unwrap(),
            Vec::new()
        );
        assert_eq!(port.asked(), [(42, seven)]);
        assert_eq!(capture.parsed(), Vec::new());
    }

    /// Each part of its priority the system refused a worker is a warning
    /// of the operation's, with the part and a closed reason, never the
    /// system's words (#2064). They come right after `Started`, before
    /// which the daemon takes nothing but a log line.
    #[test]
    fn each_part_of_the_priority_refused_is_a_warning_right_after_started() {
        use domain::planning::{BackgroundWork, Priority};

        let (events, capture) = capture();
        let port = app::fakes::FakeProcessPriority::refusing();
        let lowering = Priority::Background.lowering(BackgroundWork::Backup);
        let refused = lower_priority(&events, 42, lowering, &port).unwrap();
        let process = Process {
            priority_refused: refused,
            ..Process::real(PROGRAM)
        };
        let input = serde_json::to_vec(&fake_spec(None, 1)).unwrap();
        let exit = run_events(io::Cursor::new(input), events, 42, process).unwrap();
        assert_eq!(exit, Exit::Reported { failed: false });
        let events = capture.parsed();
        let unlogged: Vec<&WorkerEvent> = events
            .iter()
            .filter(|event| !matches!(event, WorkerEvent::Log { .. }))
            .collect();
        let warning = |part: &str| WorkerEvent::Warning {
            item: Some(part.to_owned()),
            during: "worker".to_owned(),
            code: api::WarningCode::PriorityNotLowered,
            detail: "refused".to_owned(),
        };
        let [
            WorkerEvent::Started { .. },
            cpu,
            disk,
            ..,
            WorkerEvent::Result(_),
        ] = unlogged.as_slice()
        else {
            panic!("expected Started, the warnings, then the result: {events:?}");
        };
        assert_eq!([*cpu, *disk], [&warning("cpu"), &warning("disk")]);
    }

    #[test]
    fn an_unreadable_job_spec_is_reported_as_a_failure() {
        let (events, capture) = capture();
        let exit = run_events(&b"{not json"[..], events, 42, Process::real(PROGRAM)).unwrap();
        assert_eq!(exit.code(), 1);
        let events = capture.parsed();
        let [WorkerEvent::Failed { code, detail, .. }] = events.as_slice() else {
            panic!("expected exactly one failure event");
        };
        assert_eq!(*code, ErrorCode::InvalidJobSpec);
        assert!(detail.is_some());
    }

    /// The daemon gives a worker a start timeout to take its job, and opening
    /// a repository can take longer than that: the worker says it has the job
    /// before it opens anything, in a line the daemon counts as proof of
    /// life and logs at the debug level.
    #[test]
    fn a_worker_says_it_took_its_job_before_it_starts_the_work() {
        let (events, capture) = capture();
        let input = serde_json::to_vec(&fake_spec(None, 1)).unwrap();
        run_events(io::Cursor::new(input), events, 42, Process::real(PROGRAM)).unwrap();
        let events = capture.parsed();
        let [
            WorkerEvent::Log { level, .. },
            WorkerEvent::Started { .. },
            ..,
        ] = events.as_slice()
        else {
            panic!("expected a log line, then Started: {events:?}");
        };
        assert_eq!(*level, Level::Debug);
    }

    /// The line comes before the repository is opened, so that a job whose
    /// opening never ends has sent it: here the opening fails, and the line
    /// is still the first of the stream.
    #[test]
    fn a_worker_says_it_took_its_job_before_it_opens_the_repository() {
        let spec = JobSpec {
            op_id: OperationId::from_uuid(domain::Uuid::from_u128(9)),
            deletion_hold: None,
            cache_dir: None,
            watchdog_interval_ms: 10,
            job: JobKind::Identify(RepositorySpec {
                repository: "/nonexistent/repo".to_owned(),
                repo_hot: None,
                password: SecretValue::new("hunter2"),
                options: Default::default(),
                options_hot: Default::default(),
                options_cold: Default::default(),
                secrets: Vec::new(),
                id: None,
            }),
        };
        let (events, capture) = capture();
        let input = serde_json::to_vec(&spec).unwrap();
        let exit = run_events(io::Cursor::new(input), events, 1, Process::real(PROGRAM)).unwrap();
        assert_eq!(exit.code(), 1);
        let events = capture.parsed();
        assert_matches!(
            events.first(),
            Some(WorkerEvent::Log {
                level: Level::Debug,
                ..
            }),
            "the stream doesn't start with the log line: {events:?}"
        );
        assert_matches!(
            events.last(),
            Some(WorkerEvent::Failed { .. }),
            "{events:?}"
        );
    }

    /// A probe's records from the backend go at debug: the location it
    /// tries may well be skipped, and the daemon says so in one line of its
    /// own (#494). Any other job's records keep their level.
    #[test]
    fn a_probe_logs_the_backend_at_debug_and_other_jobs_do_not() {
        let logs_at_debug = |job: fn(RepositorySpec) -> JobKind| {
            let spec = JobSpec {
                op_id: OperationId::from_uuid(domain::Uuid::from_u128(9)),
                deletion_hold: None,
                cache_dir: None,
                watchdog_interval_ms: 10,
                job: job(RepositorySpec {
                    repository: "/nonexistent/repo".to_owned(),
                    repo_hot: None,
                    password: SecretValue::new("hunter2"),
                    options: Default::default(),
                    options_hot: Default::default(),
                    options_cold: Default::default(),
                    secrets: Vec::new(),
                    id: None,
                }),
            };
            let (events, _capture) = capture();
            let input = serde_json::to_vec(&spec).unwrap();
            run_events(
                io::Cursor::new(input),
                events.clone(),
                1,
                Process::real(PROGRAM),
            )
            .unwrap();
            events.logs_backend_at_debug()
        };
        assert!(logs_at_debug(JobKind::Probe), "a probe");
        assert!(!logs_at_debug(JobKind::Identify), "an identification");
    }

    #[test]
    fn every_event_is_one_line_of_json() {
        let spec = fake_spec(None, 2);
        let (events, capture) = capture();
        let input = serde_json::to_vec(&spec).unwrap();
        let exit = run_events(io::Cursor::new(input), events, 42, Process::real(PROGRAM)).unwrap();
        assert_eq!(exit, Exit::Reported { failed: false });
        let events = capture.parsed();
        let Some(WorkerEvent::Started { op_id, pid, .. }) = events
            .iter()
            .find(|event| !matches!(event, WorkerEvent::Log { .. }))
        else {
            panic!("the stream doesn't start with Started: {events:?}");
        };
        assert_eq!((*op_id, *pid), (spec.op_id, 42));
        assert_eq!(
            events.last(),
            Some(&WorkerEvent::Result(OpResult::Fake { steps_completed: 2 }))
        );
    }

    /// A folder of one demo file in `dir`.
    fn demo_source(dir: &Path) -> PathBuf {
        let source = dir.join("source");
        std::fs::create_dir(&source).unwrap();
        std::fs::write(source.join("notes.txt"), b"demo").unwrap();
        source
    }

    /// A local repository at `repo` in `dir`, not yet created.
    fn demo_repository(dir: &Path) -> RepositorySpec {
        RepositorySpec {
            repository: dir.join("repo").to_string_lossy().into_owned(),
            repo_hot: None,
            password: SecretValue::new("demo-password"),
            options: Default::default(),
            options_hot: Default::default(),
            options_cold: Default::default(),
            secrets: Vec::new(),
            id: None,
        }
    }

    /// A backup of `source` to `repo` for the plan `home`.
    fn home_backup(repo: RepositorySpec, source: &Path) -> crate::job::BackupJobSpec {
        crate::job::BackupJobSpec {
            repo,
            sources: vec![source.to_string_lossy().into_owned()],
            plan: domain::PlanId::parse("home").unwrap(),
            agent: domain::AgentId::from_uuid(domain::Uuid::from_u128(1)),
            extra_tags: Vec::new(),
            label: None,
            host: None,
            filter: Default::default(),
            deadline_budget: SignedDuration::from_hours(1),
            latest_deadline: None,
        }
    }

    /// Runs `job` in `process`: how it ended and the events it wrote.
    fn run_job(job: JobKind, process: Process) -> (Exit, Vec<WorkerEvent>) {
        let spec = JobSpec {
            op_id: OperationId::from_uuid(domain::Uuid::from_u128(9)),
            deletion_hold: None,
            cache_dir: None,
            watchdog_interval_ms: 10,
            job,
        };
        let (events, capture) = capture();
        let input = serde_json::to_vec(&spec).unwrap();
        let exit = run_events(io::Cursor::new(input), events, 1, process).unwrap();
        (exit, capture.parsed())
    }

    /// A backup the cancel ended reports nothing more, neither a result nor
    /// a failure, and the worker exits as a SIGTERM's, so that the daemon
    /// tells it from a crash when the SIGTERM wasn't its own.
    #[test]
    fn a_canceled_backup_ends_the_worker_with_sigterms_code_and_reports_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let source = demo_source(dir.path());
        let repo = demo_repository(dir.path());
        let (exit, _) = run_job(JobKind::Init(repo.clone()), Process::real(PROGRAM));
        assert_eq!(exit, Exit::Reported { failed: false });

        let process = Process::real(PROGRAM);
        process.cancel.request();
        let (exit, events) = run_job(JobKind::Backup(home_backup(repo, &source)), process);
        assert_eq!(exit.code(), crate::job::exit_code::TERMINATED);
        assert!(
            !events
                .iter()
                .any(|event| matches!(event, WorkerEvent::Result(_) | WorkerEvent::Failed { .. })),
            "{events:?}"
        );
        let snapshots = std::fs::read_dir(dir.path().join("repo/snapshots")).unwrap();
        assert_eq!(snapshots.count(), 0, "a canceled backup wrote a snapshot");
    }

    /// A backup's snapshot names the program and the build the worker was
    /// given, not rustic's own `rustic <version>` (decision 90).
    #[test]
    fn a_backups_snapshot_names_the_program_and_build_the_worker_is() {
        let dir = tempfile::tempdir().unwrap();
        let source = demo_source(dir.path());
        let repo = demo_repository(dir.path());
        let (exit, _) = run_job(JobKind::Init(repo.clone()), Process::real(PROGRAM));
        assert_eq!(exit, Exit::Reported { failed: false });

        let program = "ladderback 9.8.7+abcdef1.dirty";
        let backup = JobKind::Backup(home_backup(repo, &source));
        let (exit, events) = run_job(backup, Process::real(program));
        assert_eq!(exit, Exit::Reported { failed: false }, "{events:?}");
        let backends = rustic_backend::BackendOptions::default()
            .repository(dir.path().join("repo").to_string_lossy())
            .to_backends()
            .unwrap();
        let snapshots = rustic_core::Repository::new(
            &rustic_core::RepositoryOptions::default().no_cache(true),
            &backends,
        )
        .unwrap()
        .open(&rustic_core::Credentials::password("demo-password"))
        .unwrap()
        .get_all_snapshots()
        .unwrap();
        let programs: Vec<&str> = snapshots
            .iter()
            .map(|snapshot| snapshot.program_version.as_str())
            .collect();
        assert_eq!(programs, [program]);
    }

    /// A job whose latest deadline has passed stops, however long its
    /// budget from the index read (I3, decision 257).
    #[test]
    fn a_job_is_stopped_at_its_latest_deadline_before_its_budget_runs_out() {
        let at = Timestamp::from_second(1_800_000_000).unwrap();
        let (tx, terminated) = mpsc::channel();
        let tx = Mutex::new(tx);
        let process = Process {
            program: PROGRAM,
            clock: Arc::new(move || at),
            terminate: Arc::new(move |code| {
                let _ = tx.lock().unwrap().send(code);
            }),
            cancel: Cancel::default(),
            wind_down_limit: WIND_DOWN_LIMIT,
            answer_wait: ANSWER_WAIT,
            priority_refused: Vec::new(),
        };
        let (events, _capture) = capture();
        let mut spec = fake_spec(Some(SignedDuration::from_hours(6)), 3);
        if let JobKind::Fake(fake) = &mut spec.job {
            fake.latest_deadline = Some(at);
        }
        let input = serde_json::to_vec(&spec).unwrap();
        run_events(io::Cursor::new(input), events, 1, process).unwrap();
        assert_eq!(
            terminated.try_recv(),
            Ok(crate::job::exit_code::DEADLINE_PASSED)
        );
    }

    #[test]
    fn a_job_with_a_budget_counts_it_from_the_started_event_and_is_stopped_when_it_ends() {
        let at = Timestamp::from_second(1_800_000_000).unwrap();
        let (tx, terminated) = mpsc::channel();
        let tx = Mutex::new(tx);
        let process = Process {
            program: PROGRAM,
            clock: Arc::new(move || at),
            terminate: Arc::new(move |code| {
                let _ = tx.lock().unwrap().send(code);
            }),
            cancel: Cancel::default(),
            wind_down_limit: WIND_DOWN_LIMIT,
            answer_wait: ANSWER_WAIT,
            priority_refused: Vec::new(),
        };
        let (events, capture) = capture();
        let input = serde_json::to_vec(&fake_spec(Some(SignedDuration::ZERO), 3)).unwrap();
        run_events(io::Cursor::new(input), events, 1, process).unwrap();
        assert_eq!(
            terminated.try_recv(),
            Ok(crate::job::exit_code::DEADLINE_PASSED)
        );
        // The fake job ran on after the injected "exit"; none of it was reported.
        let events: Vec<_> = capture
            .parsed()
            .into_iter()
            .filter(|event| !matches!(event, WorkerEvent::Log { .. }))
            .collect();
        let [
            WorkerEvent::Started { index_read_at, .. },
            WorkerEvent::Failed { code, .. },
        ] = events.as_slice()
        else {
            panic!("expected Started then the deadline failure: {events:?}");
        };
        assert_eq!(*index_read_at, at);
        assert_eq!(*code, ErrorCode::DeadlinePassed);
    }

    #[test]
    fn a_job_whose_work_is_done_is_not_held_to_its_deadline_any_more() {
        let seconds = Arc::new(std::sync::atomic::AtomicI64::new(1_800_000_000));
        let (tx, terminated) = mpsc::channel();
        let tx = Mutex::new(tx);
        let process = Process {
            program: PROGRAM,
            clock: {
                let seconds = Arc::clone(&seconds);
                Arc::new(move || {
                    Timestamp::from_second(seconds.load(std::sync::atomic::Ordering::SeqCst))
                        .unwrap()
                })
            },
            terminate: Arc::new(move |code| {
                let _ = tx.lock().unwrap().send(code);
            }),
            cancel: Cancel::default(),
            wind_down_limit: WIND_DOWN_LIMIT,
            answer_wait: ANSWER_WAIT,
            priority_refused: Vec::new(),
        };
        let (events, capture) = capture();
        let spec = fake_spec(Some(SignedDuration::from_secs(60)), 0);
        let ctx = Context::new(events, &spec, 1, process);
        ctx.start(Some(SignedDuration::from_secs(60)), None)
            .unwrap();
        ctx.disarm();
        // The deadline passes, many watchdog intervals (10 ms) go by.
        seconds.fetch_add(120, std::sync::atomic::Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(150));
        assert!(
            terminated.try_recv().is_err(),
            "the worker was ended after its work was done"
        );
        assert_matches!(
            capture.parsed().as_slice(),
            [WorkerEvent::Started { .. }],
            "{:?}",
            capture.parsed()
        );
    }

    /// A process whose wall clock reads `seconds`, and whose "exit" only
    /// sends its code on the receiver.
    fn process_on(seconds: &Arc<std::sync::atomic::AtomicI64>) -> (Process, mpsc::Receiver<i32>) {
        let (tx, terminated) = mpsc::channel();
        let tx = Mutex::new(tx);
        let process = Process {
            program: PROGRAM,
            clock: {
                let seconds = Arc::clone(seconds);
                Arc::new(move || {
                    Timestamp::from_second(seconds.load(std::sync::atomic::Ordering::SeqCst))
                        .unwrap()
                })
            },
            terminate: Arc::new(move |code| {
                let _ = tx.lock().unwrap().send(code);
            }),
            cancel: Cancel::default(),
            wind_down_limit: WIND_DOWN_LIMIT,
            answer_wait: ANSWER_WAIT,
            priority_refused: Vec::new(),
        };
        (process, terminated)
    }

    /// The watchdog tries the stream once at the deadline, so a line that
    /// is being written then keeps its failure off the stream. A backup that
    /// wound down writes it as the worker ends, before the exit with 75, and
    /// the daemon reads why the operation failed.
    #[test]
    fn a_deadline_failure_the_watchdog_could_not_write_goes_out_as_the_worker_ends() {
        let seconds = Arc::new(std::sync::atomic::AtomicI64::new(1_800_000_000));
        let (process, terminated) = process_on(&seconds);
        let cancel = process.cancel.clone();
        let (events, written, entered, release) = events::testing::stuck_then_captured();
        let watchdog = Watchdog::start(
            Deadline::after_index_read((process.clock)(), SignedDuration::from_secs(60)),
            Duration::from_millis(10),
            events.clone(),
            &process,
        );
        let progress = WorkerEvent::Log {
            level: Level::Info,
            message: "progress".to_owned(),
        };
        let saved = cancel.saving(|| {
            // A line stuck on a full pipe as the deadline passes.
            let writer = std::thread::spawn({
                let (events, progress) = (events.clone(), progress.clone());
                move || events.emit(&progress)
            });
            entered.recv().unwrap();
            seconds.fetch_add(60, std::sync::atomic::Ordering::SeqCst);
            let passed = std::time::Instant::now();
            while !cancel.is_requested() {
                assert!(
                    passed.elapsed() < Duration::from_secs(10),
                    "the deadline was not noticed"
                );
                std::thread::sleep(Duration::from_millis(1));
            }
            // The watchdog tries the stream right after it asks for the
            // cancel, and found it taken.
            std::thread::sleep(Duration::from_millis(100));
            drop(release);
            writer.join().unwrap().unwrap();
        });
        assert_eq!(saved, None);
        let exit = exit_of_canceled(&events, &cancel);
        drop(watchdog);
        assert_eq!(exit.code(), exit_code::DEADLINE_PASSED);
        assert!(
            terminated.try_recv().is_err(),
            "the watchdog ended the worker under its backup"
        );
        assert_eq!(
            written.parsed(),
            [
                progress,
                WorkerEvent::Failed {
                    code: ErrorCode::DeadlinePassed,
                    args: Vec::new(),
                    detail: None,
                },
            ]
        );
    }

    /// The first cause stands: a backup winding down on a SIGTERM is not
    /// ended by its deadline passing meanwhile, and ends as a canceled one,
    /// with 143 and nothing more on the stream.
    #[test]
    fn a_backup_winding_down_on_a_sigterm_ends_canceled_when_its_deadline_passes_meanwhile() {
        let seconds = Arc::new(std::sync::atomic::AtomicI64::new(1_800_000_000));
        let (process, terminated) = process_on(&seconds);
        let cancel = process.cancel.clone();
        let (events, capture) = capture();
        let watchdog = Watchdog::start(
            Deadline::after_index_read((process.clock)(), SignedDuration::from_secs(60)),
            Duration::from_millis(10),
            events.clone(),
            &process,
        );
        let saved = cancel.saving(|| {
            // What the SIGTERM handler does.
            assert_eq!(cancel.request(), AfterCancel::WindDown);
            events.end(None, Duration::from_millis(250));
            seconds.fetch_add(60, std::sync::atomic::Ordering::SeqCst);
            // Many watchdog intervals.
            assert!(
                terminated.recv_timeout(Duration::from_millis(200)).is_err(),
                "the deadline ended a worker winding down on a SIGTERM"
            );
        });
        assert_eq!(saved, None);
        let exit = exit_of_canceled(&events, &cancel);
        drop(watchdog);
        assert_eq!(exit.code(), exit_code::TERMINATED);
        assert!(
            terminated.try_recv().is_err(),
            "the watchdog ended the worker after its backup had wound down"
        );
        assert_eq!(capture.text(), "");
    }

    /// The data packs in a local repository: the files under `data`, but
    /// for the temporary ones the local backend writes before renaming.
    fn packs_in(repository: &Path) -> usize {
        let Ok(folders) = std::fs::read_dir(repository.join("data")) else {
            return 0;
        };
        folders
            .flatten()
            .filter_map(|folder| std::fs::read_dir(folder.path()).ok())
            .flatten()
            .flatten()
            .filter(|file| !file.file_name().to_string_lossy().contains("-tmp-"))
            .count()
    }

    /// A backup whose deadline passes while it archives winds down as a
    /// canceled one does (decision 50): the worker reports the deadline,
    /// the packs it saved are in the index, no snapshot is written (I3),
    /// and the job, not the watchdog, ends the worker with the deadline's
    /// code once rustic has returned.
    #[test]
    fn a_backup_whose_deadline_passes_mid_archive_keeps_its_packs_indexed_and_writes_no_snapshot() {
        use rustic_core::{
            CheckOptions, ConfigOptions, Credentials, KeyOptions, Repository, RepositoryOptions,
        };
        use std::sync::atomic::{AtomicI64, Ordering};

        let dir = tempfile::tempdir().unwrap();
        let (source, repo) = (dir.path().join("source"), dir.path().join("repo"));
        std::fs::create_dir(&source).unwrap();
        // 64 MiB that neither compresses nor deduplicates, saved in packs of
        // 1 MiB: whole packs are in the repository long before the end.
        let mut state = 0x5EED_u64;
        let mut next = move || {
            state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut z = state;
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            z ^ (z >> 31)
        };
        for n in 0..16 {
            let bytes: Vec<u8> = (0..(4 << 20) / 8)
                .flat_map(|_| next().to_le_bytes())
                .collect();
            std::fs::write(source.join(format!("file{n}.bin")), bytes).unwrap();
        }
        let backends = rustic_backend::BackendOptions::default()
            .repository(repo.to_string_lossy().into_owned())
            .to_backends()
            .unwrap();
        let repository =
            || Repository::new(&RepositoryOptions::default().no_cache(true), &backends).unwrap();
        let small_packs: ConfigOptions = serde_json::from_value(serde_json::json!({
            "set-datapack-size": "1 MiB",
            "set-datapack-growfactor": 0,
        }))
        .unwrap();
        repository()
            .init(
                &Credentials::password("demo-password"),
                &KeyOptions::default(),
                &small_packs,
            )
            .unwrap();

        let seconds = Arc::new(AtomicI64::new(1_800_000_000));
        let (tx, terminated) = mpsc::channel();
        let tx = Mutex::new(tx);
        let process = Process {
            program: PROGRAM,
            clock: {
                let seconds = Arc::clone(&seconds);
                Arc::new(move || Timestamp::from_second(seconds.load(Ordering::SeqCst)).unwrap())
            },
            terminate: Arc::new(move |code| {
                let _ = tx.lock().unwrap().send(code);
            }),
            cancel: Cancel::default(),
            wind_down_limit: WIND_DOWN_LIMIT,
            answer_wait: ANSWER_WAIT,
            priority_refused: Vec::new(),
        };
        let spec = JobSpec {
            op_id: OperationId::from_uuid(domain::Uuid::from_u128(9)),
            deletion_hold: None,
            cache_dir: None,
            watchdog_interval_ms: 10,
            job: JobKind::Backup(crate::job::BackupJobSpec {
                repo: RepositorySpec {
                    password: SecretValue::new("demo-password"),
                    ..repository_at(&repo.to_string_lossy())
                },
                sources: vec![source.to_string_lossy().into_owned()],
                plan: domain::PlanId::parse("home").unwrap(),
                agent: domain::AgentId::from_uuid(domain::Uuid::from_u128(1)),
                extra_tags: Vec::new(),
                label: None,
                host: None,
                filter: Default::default(),
                deadline_budget: SignedDuration::from_secs(60),
                latest_deadline: None,
            }),
        };
        let (events, capture) = capture();
        let input = serde_json::to_vec(&spec).unwrap();
        let running = std::thread::spawn(move || {
            run_events(io::Cursor::new(input), events, 1, process).unwrap()
        });
        while packs_in(&repo) < 2 {
            assert!(
                !running.is_finished(),
                "the backup ended before its deadline"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        seconds.fetch_add(120, Ordering::SeqCst);
        let exit = running.join().unwrap();

        assert_eq!(exit.code(), crate::job::exit_code::DEADLINE_PASSED);
        assert!(
            terminated.try_recv().is_err(),
            "the watchdog ended the worker under its backup"
        );
        let events = capture.parsed();
        assert_eq!(
            events.last(),
            Some(&WorkerEvent::Failed {
                code: ErrorCode::DeadlinePassed,
                args: Vec::new(),
                detail: None,
            }),
            "{events:?}"
        );
        assert!(
            !events
                .iter()
                .any(|event| matches!(event, WorkerEvent::Result(_))),
            "{events:?}"
        );
        let snapshots = std::fs::read_dir(repo.join("snapshots")).unwrap();
        assert_eq!(
            snapshots.count(),
            0,
            "a snapshot was written past the deadline"
        );
        assert!(
            packs_in(&repo) >= 2,
            "the deadline came after packs were saved"
        );
        let findings = repository()
            .open(&Credentials::password("demo-password"))
            .unwrap()
            .check(CheckOptions::default().read_data(true))
            .unwrap();
        let findings: Vec<String> = findings
            .0
            .iter()
            .map(|(level, finding)| format!("{level:?}: {finding}"))
            .collect();
        assert!(findings.is_empty(), "{findings:#?}");
    }

    /// An Identify job for `repository`, which must fail: what the worker
    /// reported for it.
    fn failure_text(repository: RepositorySpec) -> String {
        let spec = JobSpec {
            op_id: OperationId::from_uuid(domain::Uuid::from_u128(9)),
            deletion_hold: None,
            cache_dir: None,
            watchdog_interval_ms: 10,
            job: JobKind::Identify(repository),
        };
        let (events, capture) = capture();
        let input = serde_json::to_vec(&spec).unwrap();
        let exit = run_events(io::Cursor::new(input), events, 1, Process::real(PROGRAM)).unwrap();
        assert_eq!(exit.code(), 1);
        capture.text()
    }

    /// A repository in one place, with nothing hot or cold and nothing
    /// resolved.
    fn repository_at(repository: &str) -> RepositorySpec {
        RepositorySpec {
            repository: repository.to_owned(),
            repo_hot: None,
            password: SecretValue::new("hunter2"),
            options: Default::default(),
            options_hot: Default::default(),
            options_cold: Default::default(),
            secrets: Vec::new(),
            id: None,
        }
    }

    #[test]
    fn a_job_that_needs_a_repository_hides_its_password_even_in_a_failure() {
        let text = failure_text(repository_at("/nonexistent/hunter2/repo"));
        assert!(!text.contains("hunter2"), "the password leaked: {text}");
    }

    /// An Identify job on a local path that doesn't exist: it fails with the
    /// path in its message, so what the path holds shows whether it is masked.
    fn failure_text_for(path_part: &str, options: &[(&str, &str)], secrets: &[&str]) -> String {
        let text = failure_text(RepositorySpec {
            options: options
                .iter()
                .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
                .collect(),
            secrets: secrets.iter().map(|s| SecretValue::new(*s)).collect(),
            ..repository_at(&format!("/nonexistent/{path_part}/repo"))
        });
        assert!(
            text.contains("nonexistent"),
            "the failure is not about the path: {text}"
        );
        text
    }

    #[test]
    fn a_resolved_secret_is_hidden_in_a_failure_whatever_it_sits_in() {
        let text = failure_text_for("CANARY-resolved", &[], &["CANARY-resolved"]);
        assert!(
            !text.contains("CANARY-resolved"),
            "a resolved secret leaked: {text}"
        );
    }

    #[test]
    fn the_value_of_a_credential_option_is_hidden_in_a_failure() {
        for (name, canary) in [
            ("sas_token", "CANARY-sas"),
            ("secret_access_key", "CANARY-sak"),
        ] {
            let text = failure_text_for(canary, &[(name, canary)], &[]);
            assert!(!text.contains(canary), "{name} leaked: {text}");
        }
    }

    /// The cold half is a path that exists nowhere, so the failure comes from
    /// the hot half: its URL has no valid port, rustic can't parse it, and its
    /// error quotes the URL.
    #[test]
    fn the_password_in_the_url_of_the_hot_repository_is_hidden_in_a_failure() {
        let text = failure_text(RepositorySpec {
            repo_hot: Some("rest:http://demo:CANARY-hot-password@127.0.0.1:99999/hot".to_owned()),
            ..repository_at("/nonexistent/repo")
        });
        assert!(
            text.contains("127.0.0.1:99999"),
            "the failure is not about the hot repository: {text}"
        );
        assert!(
            !text.contains("CANARY-hot-password"),
            "the hot repository's password leaked: {text}"
        );
    }

    #[test]
    fn the_password_in_the_url_of_an_option_is_hidden_in_a_failure() {
        let text = failure_text_for(
            "CANARY-userinfo",
            &[("endpoint", "http://demo:CANARY-userinfo@127.0.0.1:9")],
            &[],
        );
        assert!(
            !text.contains("CANARY-userinfo"),
            "endpoint credentials leaked: {text}"
        );
    }

    fn invalid_spec_failure(events: &[WorkerEvent]) {
        let [WorkerEvent::Failed { code, detail, .. }] = events else {
            panic!("expected exactly one failure event, got {events:?}");
        };
        assert_eq!(*code, ErrorCode::InvalidJobSpec);
        let detail = detail.as_deref().unwrap_or_default();
        assert!(
            detail.contains(&crate::job::MAX_MESSAGE_BYTES.to_string()),
            "the failure should name the cap: {detail}"
        );
    }

    #[test]
    fn a_job_spec_past_the_cap_is_rejected_even_when_it_parses() {
        let mut input = serde_json::to_vec(&fake_spec(None, 0)).unwrap();
        // Trailing whitespace is still valid JSON.
        input.resize(crate::job::MAX_MESSAGE_BYTES + 1, b' ');
        let (events, capture) = capture();
        let exit = run_events(io::Cursor::new(input), events, 42, Process::real(PROGRAM)).unwrap();
        assert_eq!(exit.code(), 1);
        invalid_spec_failure(&capture.parsed());
    }

    #[test]
    fn a_job_spec_of_exactly_the_cap_is_accepted() {
        let mut input = serde_json::to_vec(&fake_spec(None, 0)).unwrap();
        input.resize(crate::job::MAX_MESSAGE_BYTES, b' ');
        let (events, _capture) = capture();
        let exit = run_events(io::Cursor::new(input), events, 42, Process::real(PROGRAM)).unwrap();
        assert_eq!(exit, Exit::Reported { failed: false });
    }

    /// Serves up to 64 MiB of spaces and counts how much was asked for.
    struct Endless {
        served: Arc<std::sync::atomic::AtomicUsize>,
        left: usize,
    }

    impl Read for Endless {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            let n = buf.len().min(self.left);
            buf[..n].fill(b' ');
            self.left -= n;
            self.served
                .fetch_add(n, std::sync::atomic::Ordering::SeqCst);
            Ok(n)
        }
    }

    #[test]
    fn a_job_spec_that_never_ends_is_not_read_past_the_cap() {
        let served = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let input = Endless {
            served: Arc::clone(&served),
            left: 64 << 20,
        };
        let (events, capture) = capture();
        let exit = run_events(input, events, 42, Process::real(PROGRAM)).unwrap();
        assert_eq!(exit.code(), 1);
        invalid_spec_failure(&capture.parsed());
        let served = served.load(std::sync::atomic::Ordering::SeqCst);
        assert!(
            served <= crate::job::MAX_MESSAGE_BYTES + 1,
            "read {served} bytes of a job spec capped at {}",
            crate::job::MAX_MESSAGE_BYTES
        );
    }

    /// A job spec is one line: what follows it on stdin is a prune's answer,
    /// never part of the job (decision 161).
    #[test]
    fn a_job_spec_is_read_up_to_its_newline() {
        let mut input = serde_json::to_vec(&fake_spec(None, 0)).unwrap();
        input.extend_from_slice(b"\n{\"answer\":\"delete\"}\n");
        let (events, _capture) = capture();
        let exit = run_events(io::Cursor::new(input), events, 42, Process::real(PROGRAM)).unwrap();
        assert_eq!(exit, Exit::Reported { failed: false });
    }

    /// A prune's context that reads the daemon's answers from `answers` and
    /// waits `wait` for one.
    fn asking(
        answers: impl BufRead + Send + 'static,
        wait: Duration,
    ) -> (Context, super::events::testing::Capture) {
        let (events, capture) = capture();
        let mut process = Process::real(PROGRAM);
        process.answer_wait = wait;
        let ctx =
            Context::new(events, &fake_spec(None, 0), 1, process).with_answers(Box::new(answers));
        (ctx, capture)
    }

    /// The answers, one line each, as the daemon writes them.
    fn lines(text: &str) -> io::Cursor<Vec<u8>> {
        io::Cursor::new(text.as_bytes().to_vec())
    }

    /// What the gate of `ctx` hears at a prune's first removal.
    fn asked(ctx: &Context) -> Option<DeleteAnswer> {
        let gate = ctx.delete_gate();
        gate.admits_removal();
        gate.heard().flatten()
    }

    #[test]
    fn a_prune_asks_before_it_deletes_and_hears_the_answer() {
        for (line, answer) in [
            ("{\"answer\":\"delete\"}\n", DeleteAnswer::Delete),
            (
                "{\"answer\":\"delete_nothing\"}\n",
                DeleteAnswer::DeleteNothing,
            ),
        ] {
            let (ctx, capture) = asking(lines(line), Duration::from_secs(5));
            assert_eq!(asked(&ctx), Some(answer));
            assert_eq!(capture.parsed(), [WorkerEvent::ReadyToDelete]);
        }
    }

    /// A closed stdin, a line that is no answer, and one past the cap, even
    /// one that parses, are no answer: the prune deletes nothing.
    #[test]
    fn anything_but_an_answer_line_is_no_answer() {
        let mut too_long = "{\"answer\":\"delete\"}".to_owned();
        too_long.extend(std::iter::repeat_n(' ', crate::job::MAX_ANSWER_BYTES));
        too_long.push('\n');
        for answers in [
            "",
            "{\"answer\":\"maybe\"}\n",
            "delete\n",
            too_long.as_str(),
        ] {
            let (ctx, capture) = asking(lines(answers), Duration::from_secs(5));
            assert_eq!(asked(&ctx), None, "{answers:?}");
            assert_eq!(capture.parsed(), [WorkerEvent::ReadyToDelete]);
        }
    }

    /// A second gate has no stdin to read, so it asks nothing and hears no
    /// answer.
    #[test]
    fn a_prune_asks_only_once() {
        let (ctx, capture) = asking(
            lines("{\"answer\":\"delete\"}\n{\"answer\":\"delete\"}\n"),
            Duration::from_secs(5),
        );
        assert_eq!(asked(&ctx), Some(DeleteAnswer::Delete));
        assert_eq!(asked(&ctx), None);
        assert_eq!(capture.parsed(), [WorkerEvent::ReadyToDelete]);
    }

    /// A stdin that says nothing until the test ends.
    struct Silent(mpsc::Receiver<()>);

    impl Read for Silent {
        fn read(&mut self, _buf: &mut [u8]) -> io::Result<usize> {
            let _ = self.0.recv();
            Ok(0)
        }
    }

    /// A context whose prune asks, as [`asking`], holding `hold` first.
    fn holding(
        answers: impl BufRead + Send + 'static,
        hold: &Path,
    ) -> (Context, super::events::testing::Capture) {
        let (events, capture) = capture();
        let mut spec = fake_spec(None, 0);
        spec.deletion_hold = Some(hold.to_owned());
        let ctx =
            Context::new(events, &spec, 1, Process::real(PROGRAM)).with_answers(Box::new(answers));
        (ctx, capture)
    }

    /// Whether another open file of `path` finds it locked.
    fn locked(path: &Path) -> bool {
        let file = std::fs::File::open(path).unwrap();
        matches!(file.try_lock(), Err(std::fs::TryLockError::WouldBlock))
    }

    /// A prune holds its deletion hold from its question to its worker's
    /// end, which the kernel ends however the worker ends: a daemon that
    /// starts after its own died tells by it that the prune may still be
    /// deleting (I1, #2214). Only its owner reads or writes it.
    #[test]
    fn a_prune_holds_its_deletion_hold_until_its_worker_ends() {
        use std::os::unix::fs::PermissionsExt as _;

        let dir = tempfile::tempdir().unwrap();
        let hold = dir.path().join("hold.lock");
        let (ctx, capture) = holding(lines("{\"answer\":\"delete\"}\n"), &hold);
        assert_eq!(asked(&ctx), Some(DeleteAnswer::Delete));
        assert_eq!(capture.parsed(), [WorkerEvent::ReadyToDelete]);
        assert!(locked(&hold), "the hold is let go while the worker runs");
        assert_eq!(
            std::fs::metadata(&hold).unwrap().permissions().mode() & 0o777,
            0o600
        );
        drop(ctx);
        assert!(!locked(&hold), "the hold is kept past the worker's end");
    }

    /// A hold another process holds, or that is a link, is never taken:
    /// the prune asks nothing, so it deletes nothing, and the link's target
    /// is left alone.
    #[test]
    fn a_prune_that_cant_take_its_hold_asks_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let taken = dir.path().join("taken.lock");
        let holder = std::fs::File::create(&taken).unwrap();
        holder.try_lock().unwrap();
        let target = dir.path().join("target");
        std::fs::write(&target, b"").unwrap();
        let link = dir.path().join("link.lock");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        for hold in [&taken, &link] {
            let (ctx, capture) = holding(lines("{\"answer\":\"delete\"}\n"), hold);
            assert_eq!(asked(&ctx), None, "{hold:?}");
            assert_eq!(capture.parsed(), [], "{hold:?}");
        }
        assert!(!locked(&target), "the link was followed");
    }

    /// A prune that couldn't take its hold fails saying so, with the
    /// operating system's words, never that the daemon didn't answer: it
    /// asked nothing (#2214).
    #[test]
    fn a_prune_that_cant_take_its_hold_fails_saying_why() {
        let dir = tempfile::tempdir().unwrap();
        let hold = dir.path().join("no-such-folder").join("hold.lock");
        let (ctx, _capture) = holding(lines("{\"answer\":\"delete\"}\n"), &hold);
        assert_eq!(asked(&ctx), None);
        let Some(JobError::Failed { code, detail }) =
            jobs::stopped_at_first_delete(&ctx, Some(None))
        else {
            panic!("the prune didn't fail");
        };
        assert_eq!(code, ErrorCode::MaintenanceDeletionUnheld);
        assert!(detail.contains("No such file or directory"), "{detail}");
    }

    /// A prune that took its hold and had no answer says the daemon didn't
    /// answer.
    #[test]
    fn a_prune_that_held_and_heard_nothing_fails_unanswered() {
        let dir = tempfile::tempdir().unwrap();
        let (ctx, _capture) = holding(lines(""), &dir.path().join("hold.lock"));
        assert_eq!(asked(&ctx), None);
        assert!(matches!(
            jobs::stopped_at_first_delete(&ctx, Some(None)),
            Some(JobError::Failed {
                code: ErrorCode::MaintenanceDeletionUnanswered,
                ..
            })
        ));
    }

    /// A daemon that doesn't answer in time is no answer: the prune waits
    /// its bound, not for the daemon.
    #[test]
    fn a_prune_that_hears_nothing_in_time_hears_no_answer() {
        let (_held, silent) = mpsc::channel();
        let (ctx, capture) = asking(
            io::BufReader::new(Silent(silent)),
            Duration::from_millis(50),
        );
        let began = std::time::Instant::now();
        assert_eq!(asked(&ctx), None);
        assert!(began.elapsed() < Duration::from_secs(5));
        assert_eq!(capture.parsed(), [WorkerEvent::ReadyToDelete]);
    }

    /// The index and pack files of the local repository at `repo`.
    fn repository_files(repo: &Path) -> Vec<PathBuf> {
        let mut files: Vec<PathBuf> = ["index", "data"]
            .iter()
            .filter_map(|folder| std::fs::read_dir(repo.join(folder)).ok())
            .flatten()
            .flatten()
            .flat_map(|entry| match std::fs::read_dir(entry.path()) {
                Ok(inner) => inner.flatten().map(|file| file.path()).collect(),
                Err(_) => vec![entry.path()],
            })
            .collect();
        files.sort();
        files
    }

    /// A prune that hears no answer, here because its stdin ends after the
    /// job spec, deletes nothing and fails saying it had no answer: nothing
    /// says the lease lapsed, and on a machine that isn't paired there is
    /// none (decision 161).
    #[test]
    fn a_prune_that_hears_no_answer_deletes_nothing_and_says_so() {
        let dir = tempfile::tempdir().unwrap();
        let source = demo_source(dir.path());
        let repo = demo_repository(dir.path());
        let (exit, _) = run_job(JobKind::Init(repo.clone()), Process::real(PROGRAM));
        assert_eq!(exit, Exit::Reported { failed: false });
        let backup = || {
            let (_, events) = run_job(
                JobKind::Backup(home_backup(repo.clone(), &source)),
                Process::real(PROGRAM),
            );
            events
                .into_iter()
                .find_map(|event| match event {
                    WorkerEvent::Result(OpResult::Backup(result)) => Some(result.snapshot),
                    _ => None,
                })
                .expect("the backup succeeded")
        };
        let first = backup();
        std::fs::write(source.join("notes.txt"), b"other demo").unwrap();
        backup();
        let forget = crate::job::ForgetJobSpec {
            repo: repo.clone(),
            ids: vec![first.as_str().to_owned()],
        };
        let (exit, _) = run_job(JobKind::Forget(forget), Process::real(PROGRAM));
        assert_eq!(exit, Exit::Reported { failed: false });
        // A prune that may not delete leaves stale temporary files too (#2345).
        let temporary = stale_temporary_index(&dir.path().join("repo"));
        let before = repository_files(&dir.path().join("repo"));

        let prune = crate::job::PruneJobSpec {
            repo,
            keep_delete: domain::execution::deadline::KeepDelete::MIN.get(),
            keep_pack: domain::execution::deadline::KeepPack::for_prune(
                domain::execution::deadline::KeepDelete::MIN,
            )
            .get(),
        };
        let (exit, events) = run_job(JobKind::Prune(prune), Process::real(PROGRAM));
        assert_eq!(exit.code(), 1, "{events:?}");
        assert!(events.contains(&WorkerEvent::ReadyToDelete), "{events:?}");
        assert_matches!(
            events.last(),
            Some(WorkerEvent::Failed {
                code: ErrorCode::MaintenanceDeletionUnanswered,
                ..
            })
        );
        let after = repository_files(&dir.path().join("repo"));
        let gone: Vec<_> = before.iter().filter(|file| !after.contains(file)).collect();
        assert!(gone.is_empty(), "a prune with no answer deleted {gone:?}");
        assert!(
            temporary.exists(),
            "a prune with no answer removed a temporary file"
        );
    }

    /// A temporary index file the local backend left two days ago in the
    /// repository at `repo`.
    fn stale_temporary_index(repo: &Path) -> PathBuf {
        let path = repo.join("index").join(format!("{}-tmp-", "cd".repeat(32)));
        std::fs::write(&path, b"x").unwrap();
        std::fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(std::time::SystemTime::now() - Duration::from_secs(2 * 24 * 3600))
            .unwrap();
        path
    }

    /// A local repository in `dir` holding one backup of a demo source.
    fn backed_up_repository(dir: &Path) -> (RepositorySpec, PathBuf) {
        let source = demo_source(dir);
        let repo = demo_repository(dir);
        let (exit, _) = run_job(JobKind::Init(repo.clone()), Process::real(PROGRAM));
        assert_eq!(exit, Exit::Reported { failed: false });
        let (exit, events) = run_job(
            JobKind::Backup(home_backup(repo.clone(), &source)),
            Process::real(PROGRAM),
        );
        assert_eq!(exit, Exit::Reported { failed: false }, "{events:?}");
        (repo, source)
    }

    /// The names of the files in the folder `folder` of the repository at `repo`.
    fn files_in(repo: &Path, folder: &str) -> Vec<PathBuf> {
        std::fs::read_dir(repo.join(folder))
            .unwrap()
            .flatten()
            .map(|entry| entry.path())
            .collect()
    }

    /// A prune, and its preview, refused for a damaged repository (#2230)
    /// leave a stale temporary file where it was: a refused operation leaves
    /// the repository as it found it (#2345).
    #[test]
    fn a_prune_refused_for_damage_leaves_stale_temporary_files() {
        let dir = tempfile::tempdir().unwrap();
        let (repo, source) = backed_up_repository(dir.path());
        let root = PathBuf::from(&repo.repository);
        let first = (files_in(&root, "index"), files_in(&root, "snapshots"));
        std::fs::write(source.join("b.bin"), b"the data of b.bin").unwrap();
        let (exit, _) = run_job(
            JobKind::Backup(home_backup(repo.clone(), &source)),
            Process::real(PROGRAM),
        );
        assert_eq!(exit, Exit::Reported { failed: false });
        for file in first.0.iter().chain(&first.1) {
            std::fs::remove_file(file).unwrap();
        }
        let temporary = stale_temporary_index(&root);
        for job in [JobKind::PrunePlan, JobKind::Prune] {
            let (_, events) = run_job(
                job(crate::job::PruneJobSpec {
                    repo: repo.clone(),
                    keep_delete: domain::execution::deadline::KeepDelete::MIN.get(),
                    keep_pack: domain::execution::deadline::KeepPack::for_prune(
                        domain::execution::deadline::KeepDelete::MIN,
                    )
                    .get(),
                }),
                Process::real(PROGRAM),
            );
            assert_matches!(
                events.last(),
                Some(WorkerEvent::Failed {
                    code: ErrorCode::PruneRefusedRepositoryDamaged,
                    ..
                }),
                "{events:?}"
            );
            assert!(temporary.exists(), "{events:?}");
        }
    }

    /// A job that writes still removes stale temporary files: a backup, and
    /// a prune once its plan is worked out (#2345).
    #[test]
    fn a_backup_and_a_prune_that_pruned_remove_stale_temporary_files() {
        let dir = tempfile::tempdir().unwrap();
        let (repo, source) = backed_up_repository(dir.path());
        let root = PathBuf::from(&repo.repository);
        let temporary = stale_temporary_index(&root);
        let (exit, _) = run_job(
            JobKind::Backup(home_backup(repo.clone(), &source)),
            Process::real(PROGRAM),
        );
        assert_eq!(exit, Exit::Reported { failed: false });
        assert!(
            !temporary.exists(),
            "the backup left a stale temporary file"
        );
        let temporary = stale_temporary_index(&root);
        let (exit, events) = run_job(
            JobKind::Prune(crate::job::PruneJobSpec {
                repo,
                keep_delete: domain::execution::deadline::KeepDelete::MIN.get(),
                keep_pack: domain::execution::deadline::KeepPack::for_prune(
                    domain::execution::deadline::KeepDelete::MIN,
                )
                .get(),
            }),
            Process::real(PROGRAM),
        );
        assert_eq!(exit, Exit::Reported { failed: false }, "{events:?}");
        assert!(!temporary.exists(), "the prune left a stale temporary file");
    }

    /// The snapshot of the one backup in the repository `repo`.
    fn only_snapshot(repo: &Path) -> String {
        let [file] = files_in(repo, "snapshots").try_into().unwrap();
        file.file_name().unwrap().to_string_lossy().into_owned()
    }

    /// A rewrite and a forget write to the repository, so each removes a
    /// stale temporary file (#2345).
    #[test]
    fn a_rewrite_and_a_forget_remove_stale_temporary_files() {
        let dir = tempfile::tempdir().unwrap();
        let (repo, _) = backed_up_repository(dir.path());
        let root = PathBuf::from(&repo.repository);
        let temporary = stale_temporary_index(&root);
        let rewrite = crate::job::RewriteJobSpec {
            repo: repo.clone(),
            ids: vec![only_snapshot(&root)],
            tags: vec!["kept".to_owned()],
        };
        let (exit, events) = run_job(JobKind::Rewrite(rewrite), Process::real(PROGRAM));
        assert_eq!(exit, Exit::Reported { failed: false }, "{events:?}");
        assert!(
            !temporary.exists(),
            "the rewrite left a stale temporary file"
        );
        let temporary = stale_temporary_index(&root);
        let forget = crate::job::ForgetJobSpec {
            repo,
            ids: vec![only_snapshot(&root)],
        };
        let (exit, events) = run_job(JobKind::Forget(forget), Process::real(PROGRAM));
        assert_eq!(exit, Exit::Reported { failed: false }, "{events:?}");
        assert!(
            !temporary.exists(),
            "the forget left a stale temporary file"
        );
    }

    /// A job that only reads removes no stale temporary file (#2345).
    #[test]
    fn a_job_that_only_reads_leaves_stale_temporary_files() {
        let dir = tempfile::tempdir().unwrap();
        let (repo, _) = backed_up_repository(dir.path());
        let root = PathBuf::from(&repo.repository);
        let temporary = stale_temporary_index(&root);
        let snapshot = domain::SnapshotId::parse(&only_snapshot(&root)).unwrap();
        for job in [
            JobKind::Identify(repo.clone()),
            JobKind::Ls(repo.clone()),
            JobKind::Stats(repo.clone()),
            JobKind::Check(crate::job::CheckJobSpec {
                repo: repo.clone(),
                read: domain::planning::DataRead::Structure,
            }),
            JobKind::RestorePlan(crate::job::RestoreJobSpec {
                repo: repo.clone(),
                snapshot,
                entry: Vec::new(),
                target: crate::job::RestoreTargetSpec::NewFolder {
                    path: dir.path().join("restored").to_string_lossy().into_owned(),
                },
                deadline_budget: SignedDuration::from_hours(1),
            }),
        ] {
            let (exit, events) = run_job(job, Process::real(PROGRAM));
            assert_eq!(exit, Exit::Reported { failed: false }, "{events:?}");
            assert!(temporary.exists(), "{events:?}");
        }
    }

    /// A prune's preview only reads: it removes no stale temporary file.
    #[test]
    fn a_prune_preview_leaves_stale_temporary_files() {
        let dir = tempfile::tempdir().unwrap();
        let (repo, _) = backed_up_repository(dir.path());
        let temporary = stale_temporary_index(Path::new(&repo.repository));
        let (exit, events) = run_job(
            JobKind::PrunePlan(crate::job::PruneJobSpec {
                repo,
                keep_delete: domain::execution::deadline::KeepDelete::MIN.get(),
                keep_pack: domain::execution::deadline::KeepPack::for_prune(
                    domain::execution::deadline::KeepDelete::MIN,
                )
                .get(),
            }),
            Process::real(PROGRAM),
        );
        assert_eq!(exit, Exit::Reported { failed: false }, "{events:?}");
        assert!(temporary.exists(), "the preview removed a temporary file");
    }
}
