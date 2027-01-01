//! The process priority adapter (technical design §4.1; §16, decision
//! 209): lowers a process with the system's own tools. A worker lowers
//! itself by its process ID: `renice` for the nice value, and for the disk
//! `ionice` on Linux and `taskpolicy` on macOS. A hook is started lowered,
//! behind the tools that run a command: `nice`, and `ionice` or
//! `taskpolicy` again, each tried once on `true` first, so a tool that
//! isn't there or that the system refuses is left out rather than failing
//! the hook. Neither `nix` nor anything else in the tree offers the I/O
//! calls safely, and Ladderback has no `unsafe` code (§13.5, item 6).
//!
//! Each tool is found at a fixed path, never on the `PATH`, which a
//! worker's scrubbed environment may not hold: the usual places, then
//! NixOS's system profile, which has no `/usr/bin/renice`. Its arguments
//! are a process ID, constant options and numbers, nothing else; it runs
//! with an empty environment, and is stopped after [`TOOL_LIMIT`], the wait
//! for the spawn gate included.

use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError, mpsc};
use std::time::Duration;

use app::ports::{LoweredStart, PriorityPart, PriorityRefusal, ProcessPriority, RefusalReason};
use domain::planning::{DiskPriority, Lowering};

/// How long one tool may take, from the wait for the spawn gate to its
/// end, before it is given up on, killed if it started, and its part
/// refused.
pub const TOOL_LIMIT: Duration = Duration::from_secs(2);

/// How often a running tool is looked at.
const POLL: Duration = Duration::from_millis(5);

/// The most of a tool's stdout or stderr kept.
const OUTPUT_BYTES: u64 = 512;

const RENICE: &[&str] = &[
    "/usr/bin/renice",
    "/bin/renice",
    "/run/current-system/sw/bin/renice",
];
const NICE: &[&str] = &[
    "/usr/bin/nice",
    "/bin/nice",
    "/run/current-system/sw/bin/nice",
];
/// What a tool that runs a command is tried on: it does nothing.
const TRUE: &[&str] = &[
    "/usr/bin/true",
    "/bin/true",
    "/run/current-system/sw/bin/true",
];
#[cfg(target_os = "linux")]
const IONICE: &[&str] = &[
    "/usr/bin/ionice",
    "/bin/ionice",
    "/run/current-system/sw/bin/ionice",
];
#[cfg(target_os = "macos")]
const TASKPOLICY: &[&str] = &["/usr/sbin/taskpolicy"];
#[cfg(target_os = "macos")]
const PS: &[&str] = &["/bin/ps"];

/// Lowers processes with the system's tools.
#[derive(Clone, Copy, Debug, Default)]
pub struct SystemPriority;

/// What a start lowered can use, found at the first start or at
/// [`SystemPriority::probe`], and kept for this process once every tool
/// answered: see [`known`].
static STARTS: Mutex<Option<Starts>> = Mutex::new(None);

impl SystemPriority {
    /// Tries the tools a command is started lowered with, so
    /// [`ProcessPriority::start_lowered`] answers at once from then on. The
    /// daemon calls it as it starts, on the blocking pool, so no hook waits
    /// for the tools; it blocks for as long as they take, at most
    /// [`TOOL_LIMIT`] each.
    pub fn probe(self) {
        let _ = known(&STARTS, Starts::probe);
    }
}

impl ProcessPriority for SystemPriority {
    fn lower(&self, pid: u32, lowering: Lowering) -> Vec<PriorityRefusal> {
        let current = (lowering.nice.get() > 0)
            .then(|| current_nice(pid))
            .flatten();
        let idle = matches!(lowering.disk, DiskPriority::LowestBestEffort)
            && idle_io(pid, &mut Probing::new(TOOL_LIMIT));
        let lowering = Lowering {
            disk: not_raised(lowering.disk, idle),
            ..lowering
        };
        asks(pid, lowering, current)
            .into_iter()
            .filter_map(|ask| ask.run().err().map(|unlowered| unlowered.of(ask.part)))
            .collect()
    }

    fn start_lowered(&self, lowering: Lowering) -> LoweredStart {
        known(&STARTS, Starts::probe).start(lowering)
    }
}

/// What a start lowered can use: what `cache` holds, else what `probe`
/// finds, kept in `cache` only when every tool answered. A probe in which
/// one didn't answer within its limit, under load at login or behind a
/// start that stalled, is used for this start and tried again at the next,
/// rather than kept for the daemon's life. Each probe is bounded by
/// [`TOOL_LIMIT`] a tool, and a hook waits for it no longer than its own
/// bound, before its timeout starts.
fn known(cache: &Mutex<Option<Starts>>, probe: impl FnOnce() -> Starts) -> Starts {
    let mut cached = cache.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(starts) = cached.as_ref() {
        return starts.clone();
    }
    let probed = probe();
    if probed.settled {
        *cached = Some(probed.clone());
    }
    probed
}

/// The disk priority to ask for a process whose I/O class is `idle`
/// already, or not: the lowest best-effort level would raise an idle one,
/// as under a service started with `IOSchedulingClass=idle`, so it asks for
/// nothing there. An unprivileged user may raise a process's own class, and
/// mustn't, as with a nice already politer.
fn not_raised(disk: DiskPriority, idle: bool) -> DiskPriority {
    match disk {
        DiskPriority::LowestBestEffort if idle => DiskPriority::AsStarted,
        disk => disk,
    }
}

/// A tool that runs the command after its own arguments, found to work.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Wrapper {
    path: &'static str,
    args: &'static [&'static str],
}

/// Why a tool didn't do what it was asked: the closed reason a person
/// reads, and the tool's or the system's own words, for the log.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Unlowered {
    reason: RefusalReason,
    detail: String,
}

impl Unlowered {
    fn new(reason: RefusalReason, detail: String) -> Self {
        Self { reason, detail }
    }

    /// The refusal of `part` this says.
    fn of(self, part: PriorityPart) -> PriorityRefusal {
        PriorityRefusal {
            part,
            reason: self.reason,
            detail: self.detail,
        }
    }
}

/// The tool for one part of a start, or why there is none.
type Wrapping = Option<(PriorityPart, Result<Wrapper, Unlowered>)>;

/// The tools that start a command lowered, as trying each on `true` found
/// them.
#[derive(Clone, Debug)]
struct Starts {
    /// The nice this process runs at, which `nice` adds to.
    own: i32,
    /// Whether this process's I/O class is idle, which a start doesn't
    /// raise.
    own_io_idle: bool,
    /// `nice`, or why it can't be used.
    nice: Result<&'static str, Unlowered>,
    /// What starts a command with its disk in the background, where
    /// anything is asked for that.
    idle: Wrapping,
    /// What starts one at the lowest best-effort level.
    lowest: Wrapping,
    /// Whether every tool answered within its limit, so what was found
    /// holds for this process: a tool that didn't may next time.
    settled: bool,
}

impl Starts {
    /// Tries each tool, bounded by [`TOOL_LIMIT`] each.
    fn probe() -> Self {
        Self::probe_within(TOOL_LIMIT)
    }

    /// Tries each tool, bounded by `limit` each.
    fn probe_within(limit: Duration) -> Self {
        let mut probing = Probing::new(limit);
        let own_io_idle = idle_io(std::process::id(), &mut probing);
        let (idle, lowest) = disk_wrappers(&mut probing);
        let nice = tried(NICE, &["-n", "1"], &mut probing);
        let own = current_nice(std::process::id());
        Self {
            own: own.unwrap_or(0),
            own_io_idle,
            nice,
            idle,
            lowest,
            settled: probing.settled && own.is_some(),
        }
    }

    /// The start `lowering` asks for: `nice` with the step from this
    /// process's own nice to the one asked for, where it is politer, then
    /// the disk's tool, each ending its options with `--`. A part whose
    /// tool can't be used is refused, and left out.
    fn start(&self, lowering: Lowering) -> LoweredStart {
        let mut start = LoweredStart::default();
        let nice = i32::from(lowering.nice.get());
        if nice > 0 && nice > self.own {
            match self.nice {
                Ok(path) => start.prefix.extend([
                    path.to_owned(),
                    "-n".to_owned(),
                    (nice - self.own).to_string(),
                    "--".to_owned(),
                ]),
                Err(ref unlowered) => start
                    .refused
                    .push(unlowered.clone().of(PriorityPart::Processor)),
            }
        }
        let disk = match not_raised(lowering.disk, self.own_io_idle) {
            DiskPriority::AsStarted => None,
            DiskPriority::Idle => self.idle.as_ref(),
            DiskPriority::LowestBestEffort => self.lowest.as_ref(),
        };
        match disk {
            Some((_, Ok(wrapper))) => {
                start.prefix.push(wrapper.path.to_owned());
                start
                    .prefix
                    .extend(wrapper.args.iter().map(|arg| (*arg).to_owned()));
                start.prefix.push("--".to_owned());
            }
            Some((part, Err(unlowered))) => start.refused.push(unlowered.clone().of(*part)),
            None => {}
        }
        start
    }
}

/// One look at the tools: how long each may take, and whether every one
/// answered within it.
#[derive(Debug)]
struct Probing {
    limit: Duration,
    settled: bool,
}

impl Probing {
    fn new(limit: Duration) -> Self {
        Self {
            limit,
            settled: true,
        }
    }

    /// Runs the tool at `path` with `args` as [`run_at`] does, within the
    /// limit, and notes one that didn't answer by then.
    fn run(&mut self, path: &str, args: &[String]) -> Result<String, Unlowered> {
        answer_within(path, args, self.limit).unwrap_or_else(|unanswered| {
            self.settled = false;
            Err(unanswered)
        })
    }
}

/// The first of `paths` there is, run with `args` and `--` on `true`: its
/// path where it ran it and succeeded, the refusal where it didn't.
fn tried(
    paths: &'static [&'static str],
    args: &[&str],
    probing: &mut Probing,
) -> Result<&'static str, Unlowered> {
    let path = find(paths)?;
    let args: Vec<String> = args
        .iter()
        .copied()
        .chain(["--", find(TRUE)?])
        .map(str::to_owned)
        .collect();
    probing.run(path, &args).map(|_| path)
}

/// The tools for an idle disk and for the lowest best-effort level: the
/// idle class, falling back to that level where the kernel refuses the
/// idle class to this user. A hook's `ionice` takes `-t`, so a class
/// refused as it starts the hook still runs the hook; each is tried as
/// `ionice -c <class> -- ionice -t -c <class> -- true`, the outer one
/// without `-t`, so a refused class shows, the inner one with it, so an
/// `ionice` without `-t` (BusyBox's) is left out.
#[cfg(target_os = "linux")]
fn disk_wrappers(probing: &mut Probing) -> (Wrapping, Wrapping) {
    const IDLE: &[&str] = &["-c", "3"];
    const LOWEST: &[&str] = &["-c", "2", "-n", "7"];
    const IDLE_IGNORING: &[&str] = &["-t", "-c", "3"];
    const LOWEST_IGNORING: &[&str] = &["-t", "-c", "2", "-n", "7"];
    let mut wrapper = |class: &[&str], args: &'static [&'static str]| {
        let inner = find(IONICE)?;
        let probe: Vec<&str> = class
            .iter()
            .copied()
            .chain(["--", inner])
            .chain(args.iter().copied())
            .collect();
        tried(IONICE, &probe, probing).map(|path| Wrapper { path, args })
    };
    let lowest = wrapper(LOWEST, LOWEST_IGNORING);
    let idle = wrapper(IDLE, IDLE_IGNORING).or_else(|first| lowest.clone().map_err(|_| first));
    (
        Some((PriorityPart::Disk, idle)),
        Some((PriorityPart::Disk, lowest)),
    )
}

/// The background policy for an idle disk; macOS has no best-effort level,
/// so the lowest one asks for nothing.
#[cfg(target_os = "macos")]
fn macos_disk_wrappers(probing: &mut Probing) -> (Wrapping, Wrapping) {
    const BACKGROUND: &[&str] = &["-b"];
    let background = tried(TASKPOLICY, BACKGROUND, probing).map(|path| Wrapper {
        path,
        args: BACKGROUND,
    });
    (Some((PriorityPart::BackgroundPolicy, background)), None)
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn fallback_disk_wrappers(_: &mut Probing) -> (Wrapping, Wrapping) {
    (None, None)
}

/// One tool's call: where it may be, and its arguments.
struct Tool {
    paths: &'static [&'static str],
    args: Vec<String>,
}

/// One part of a priority, and the calls that may set it, in order: the
/// first that succeeds sets it.
struct Ask {
    part: PriorityPart,
    tries: Vec<Tool>,
}

impl Ask {
    /// Runs the calls until one succeeds; the first one's refusal when none
    /// does.
    fn run(&self) -> Result<(), Unlowered> {
        let mut first = None;
        for tool in &self.tries {
            match run_tool(tool.paths, &tool.args) {
                Ok(_) => return Ok(()),
                Err(unlowered) => {
                    first.get_or_insert(unlowered);
                }
            }
        }
        Err(first.unwrap_or_else(|| Unlowered::new(RefusalReason::Refused, String::new())))
    }
}

/// What lowering `pid` as `lowering` says asks the system for, the process
/// running at the nice `current` when it could be read. A nice of 0 asks
/// for none, and neither does one the process is read to run at already,
/// or politer: an unprivileged user can't raise it, and a privileged one
/// mustn't. Where the current nice can't be read, `renice` is asked, and
/// what it refuses is a refusal like any other.
fn asks(pid: u32, lowering: Lowering, current: Option<i32>) -> Vec<Ask> {
    let pid = pid.to_string();
    let nice = lowering.nice.get();
    let mut asks = Vec::new();
    if nice > 0 && current.is_none_or(|current| current < i32::from(nice)) {
        asks.push(Ask {
            part: PriorityPart::Processor,
            // The value alone, without `-n`: absolute in both util-linux's
            // and the BSDs' `renice`, where `-n` is a step in some of them.
            tries: vec![Tool {
                paths: RENICE,
                args: vec![nice.to_string(), "-p".to_owned(), pid.clone()],
            }],
        });
    }
    asks.extend(disk(&pid, lowering.disk));
    asks
}

/// The idle I/O class, falling back to the lowest best-effort level where
/// the kernel refuses the idle class to this user; or that level alone.
#[cfg(target_os = "linux")]
fn disk(pid: &str, disk: DiskPriority) -> Option<Ask> {
    let ionice = |args: &[&str]| Tool {
        paths: IONICE,
        args: args
            .iter()
            .map(|arg| (*arg).to_owned())
            .chain(["-p".to_owned(), pid.to_owned()])
            .collect(),
    };
    let lowest = || ionice(&["-c", "2", "-n", "7"]);
    let tries = match disk {
        DiskPriority::AsStarted => return None,
        DiskPriority::Idle => vec![ionice(&["-c", "3"]), lowest()],
        DiskPriority::LowestBestEffort => vec![lowest()],
    };
    Some(Ask {
        part: PriorityPart::Disk,
        tries,
    })
}

/// The background policy for an idle disk, which throttles the processor,
/// the disk and the network at once
/// (`setpriority(PRIO_DARWIN_PROCESS, PRIO_DARWIN_BG)`). macOS has no
/// best-effort level, so the lowest one asks for nothing.
#[cfg(target_os = "macos")]
fn macos_disk(pid: &str, disk: DiskPriority) -> Option<Ask> {
    matches!(disk, DiskPriority::Idle).then(|| Ask {
        part: PriorityPart::BackgroundPolicy,
        tries: vec![Tool {
            paths: TASKPOLICY,
            args: vec!["-b".to_owned(), "-p".to_owned(), pid.to_owned()],
        }],
    })
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn fallback_disk(_: &str, _: DiskPriority) -> Option<Ask> {
    None
}

/// The nice `pid` runs at now: field 19 of `/proc/<pid>/stat`, the 17th
/// after the command's name, which ends with the last `)`.
#[cfg(target_os = "linux")]
fn current_nice(pid: u32) -> Option<i32> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let (_, fields) = stat.rsplit_once(')')?;
    fields.split_whitespace().nth(16)?.parse().ok()
}

/// The nice `pid` runs at now, as `ps -o ni=` says it.
#[cfg(target_os = "macos")]
fn macos_current_nice(pid: u32) -> Option<i32> {
    let args = [
        "-o".to_owned(),
        "ni=".to_owned(),
        "-p".to_owned(),
        pid.to_string(),
    ];
    run_tool(PS, &args).ok()?.trim().parse().ok()
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn fallback_current_nice(_: u32) -> Option<i32> {
    None
}

/// Whether `pid`'s I/O class is idle, as `ionice -p` says it. One that
/// can't be read isn't, and asks as if it weren't.
#[cfg(target_os = "linux")]
fn idle_io(pid: u32, probing: &mut Probing) -> bool {
    find(IONICE)
        .and_then(|path| probing.run(path, &["-p".to_owned(), pid.to_string()]))
        .is_ok_and(|said| said.trim() == "idle")
}

/// macOS has no I/O class a start could raise: its background policy is
/// only ever asked for, and nothing asked takes a process out of it.
#[cfg(not(target_os = "linux"))]
fn not_linux_idle_io(_: u32, _: &mut Probing) -> bool {
    false
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
use fallback_current_nice as current_nice;
#[cfg(not(any(target_os = "linux", target_os = "macos")))]
use fallback_disk as disk;
#[cfg(not(any(target_os = "linux", target_os = "macos")))]
use fallback_disk_wrappers as disk_wrappers;
#[cfg(target_os = "macos")]
use macos_current_nice as current_nice;
#[cfg(target_os = "macos")]
use macos_disk as disk;
#[cfg(target_os = "macos")]
use macos_disk_wrappers as disk_wrappers;
#[cfg(not(target_os = "linux"))]
use not_linux_idle_io as idle_io;

/// The first of `paths` there is, or a refusal that names them all.
fn find<'a>(paths: &[&'a str]) -> Result<&'a str, Unlowered> {
    paths
        .iter()
        .copied()
        .find(|path| Path::new(path).is_file())
        .ok_or_else(|| {
            Unlowered::new(
                RefusalReason::ToolMissing,
                format!("{} isn't installed", paths.join(" or ")),
            )
        })
}

/// Runs the first of `paths` there is with `args`: see [`run_at`].
fn run_tool(paths: &[&str], args: &[String]) -> Result<String, Unlowered> {
    run_at(find(paths)?, args, TOOL_LIMIT)
}

/// Runs the tool at `path` with `args`, and waits for it at most `limit` in
/// all: see [`answer_within`], whose two failures are one here.
fn run_at(path: &str, args: &[String], limit: Duration) -> Result<String, Unlowered> {
    answer_within(path, args, limit)?
}

/// Runs the tool at `path` with `args`, and waits for it at most `limit` in
/// all: the wait for the spawn gate, the start and the run. The outer `Err`
/// is a tool that didn't answer by then, or couldn't be given a thread,
/// which may next time. Otherwise `Ok` holds the start of what it wrote on
/// stdout, and `Err` says why it didn't succeed: a start that failed, or
/// the tool's own first line on stderr.
///
/// The call runs on a thread of its own, which the caller stops waiting for
/// at the limit, whatever holds it: the spawn gate, behind a start elsewhere
/// that stalls in its `exec`, or a start of its own that stalls. A call
/// given up on never starts the tool afterwards, as the thread looks at
/// whether it was right before the start, inside the gate; one that has
/// started it kills and reaps it.
fn answer_within(
    path: &str,
    args: &[String],
    limit: Duration,
) -> Result<Result<String, Unlowered>, Unlowered> {
    let given_up = Arc::new(AtomicBool::new(false));
    let started = Arc::new(AtomicBool::new(false));
    let (done, outcome) = mpsc::channel();
    let call = {
        let (path, args) = (path.to_owned(), args.to_vec());
        let (given_up, started) = (Arc::clone(&given_up), Arc::clone(&started));
        move || {
            let _ = done.send(
                run_until_given_up(&path, &args, &given_up, &started)
                    .map_err(|said| Unlowered::new(RefusalReason::Refused, said)),
            );
        }
    };
    if let Err(error) = std::thread::Builder::new()
        .name("priority-tool".to_owned())
        .spawn(call)
    {
        return Err(Unlowered::new(
            RefusalReason::Refused,
            format!("{path} didn't start: {error}"),
        ));
    }
    outcome.recv_timeout(limit).map_err(|_| {
        given_up.store(true, Ordering::SeqCst);
        let said = if started.load(Ordering::SeqCst) {
            format!("{path} didn't end within {} s", limit.as_secs_f32())
        } else {
            format!(
                "{path} didn't start within {} s: another start held the spawn gate, or its own stalled",
                limit.as_secs_f32()
            )
        };
        Unlowered::new(RefusalReason::TimedOut, said)
    })
}

/// Starts the tool at `path` with `args` through the spawn gate (decision
/// 58), unless `given_up` is set by then, and waits for it until it ends or
/// `given_up` is set, when it is killed and reaped. `started` is set once
/// the start is made.
fn run_until_given_up(
    path: &str,
    args: &[String],
    given_up: &AtomicBool,
    started: &AtomicBool,
) -> Result<String, String> {
    let mut command = Command::new(path);
    command
        .args(args)
        .env_clear()
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let spawned = loop {
        let attempt = spawn_gate::try_hold(|| {
            if given_up.load(Ordering::SeqCst) {
                return None;
            }
            let spawned = command.spawn();
            started.store(true, Ordering::SeqCst);
            Some(spawned)
        });
        match attempt {
            Some(Some(spawned)) => break spawned,
            Some(None) => return Err(format!("{path} was given up on before it started")),
            None if given_up.load(Ordering::SeqCst) => {
                return Err(format!("{path} was given up on before it started"));
            }
            None => std::thread::sleep(POLL),
        }
    };
    let mut child = spawned.map_err(|error| format!("{path} didn't start: {error}"))?;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if !given_up.load(Ordering::SeqCst) => std::thread::sleep(POLL),
            waited => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(match waited {
                    Err(error) => format!("{path} can't be waited for: {error}"),
                    Ok(_) => format!("{path} was given up on before it ended"),
                });
            }
        }
    };
    // What the tools write is a line or two, well inside a pipe's buffer,
    // so it waits there until the tool has exited.
    let output = |stream: Option<&mut dyn Read>| {
        let mut said = Vec::new();
        if let Some(stream) = stream {
            let _ = stream.take(OUTPUT_BYTES).read_to_end(&mut said);
        }
        String::from_utf8_lossy(&said).into_owned()
    };
    if status.success() {
        return Ok(output(
            child.stdout.as_mut().map(|out| out as &mut dyn Read),
        ));
    }
    let said = output(child.stderr.as_mut().map(|err| err as &mut dyn Read));
    Err(said
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map_or_else(|| format!("{path} ended with {status}"), str::to_owned))
}

#[cfg(test)]
mod tests;
