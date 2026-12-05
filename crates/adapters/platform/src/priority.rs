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
use std::sync::Mutex;
use std::time::{Duration, Instant};

use app::ports::{LoweredStart, PriorityPart, PriorityRefusal, ProcessPriority};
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
        todo!("{STARTS:?}")
    }
}

impl ProcessPriority for SystemPriority {
    fn lower(&self, pid: u32, lowering: Lowering) -> Vec<PriorityRefusal> {
        todo!("{pid} {lowering:?}")
    }

    fn start_lowered(&self, lowering: Lowering) -> LoweredStart {
        todo!("{lowering:?}")
    }
}

/// What a start lowered can use: what `cache` holds, else what `probe`
/// finds, kept in `cache` only when every tool answered.
fn known(cache: &Mutex<Option<Starts>>, probe: impl FnOnce() -> Starts) -> Starts {
    todo!("{cache:?} {:?}", probe())
}

/// The disk priority to ask for a process whose I/O class is `idle`
/// already, or not: the lowest best-effort level would raise an idle one.
fn not_raised(disk: DiskPriority, idle: bool) -> DiskPriority {
    todo!("{disk:?} {idle}")
}

/// A tool that runs the command after its own arguments, found to work.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Wrapper {
    path: &'static str,
    args: &'static [&'static str],
}

/// The tool for one part of a start, or why there is none.
type Wrapping = Option<(PriorityPart, Result<Wrapper, String>)>;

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
    nice: Result<&'static str, String>,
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
        todo!("{NICE:?} {TRUE:?}")
    }

    /// Tries each tool, bounded by `limit` each.
    fn probe_within(limit: Duration) -> Self {
        todo!("{limit:?}")
    }

    /// The start `lowering` asks for: `nice` with the step from this
    /// process's own nice to the one asked for, where it is politer, then
    /// the disk's tool. A part whose tool can't be used is refused, and
    /// left out.
    fn start(&self, lowering: Lowering) -> LoweredStart {
        todo!("{self:?} {lowering:?}")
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
        todo!("{limit:?}")
    }
}

/// The tools for an idle disk and for the lowest best-effort level, each
/// tried on `true`.
#[cfg(target_os = "linux")]
fn disk_wrappers(probing: &mut Probing) -> (Wrapping, Wrapping) {
    todo!("{probing:?}")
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
    fn run(&self) -> Result<(), String> {
        todo!("{}", self.tries.len())
    }
}

/// What lowering `pid` as `lowering` says asks the system for, the process
/// running at the nice `current` when it could be read. A nice of 0 asks
/// for none, and neither does one the process already runs at or politer
/// than: an unprivileged user can't raise it, and a privileged one mustn't.
fn asks(pid: u32, lowering: Lowering, current: Option<i32>) -> Vec<Ask> {
    todo!("{pid} {lowering:?} {current:?} {RENICE:?}")
}

/// The idle I/O class, falling back to the lowest best-effort level where
/// the kernel refuses the idle class to this user; or that level alone.
#[cfg(target_os = "linux")]
fn disk(pid: &str, disk: DiskPriority) -> Option<Ask> {
    todo!("{pid} {disk:?} {IONICE:?}")
}

/// The background policy for an idle disk, which throttles the processor,
/// the disk and the network at once
/// (`setpriority(PRIO_DARWIN_PROCESS, PRIO_DARWIN_BG)`). macOS has no
/// best-effort level, so the lowest one asks for nothing.
#[cfg(target_os = "macos")]
fn disk(pid: &str, disk: DiskPriority) -> Option<Ask> {
    todo!("{pid} {disk:?} {TASKPOLICY:?}")
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn disk(_: &str, _: DiskPriority) -> Option<Ask> {
    None
}

/// The nice `pid` runs at now: field 19 of `/proc/<pid>/stat`, the 17th
/// after the command's name, which ends with the last `)`.
#[cfg(target_os = "linux")]
fn current_nice(pid: u32) -> Option<i32> {
    todo!("{pid}")
}

/// The nice `pid` runs at now, as `ps -o ni=` says it.
#[cfg(target_os = "macos")]
fn current_nice(pid: u32) -> Option<i32> {
    todo!("{pid} {PS:?}")
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn current_nice(_: u32) -> Option<i32> {
    None
}

/// The first of `paths` there is, or a refusal that names them all.
fn find<'a>(paths: &[&'a str]) -> Result<&'a str, String> {
    todo!("{paths:?}")
}

/// Runs the first of `paths` there is with `args`: see [`run_at`].
fn run_tool(paths: &[&str], args: &[String]) -> Result<String, String> {
    todo!("{paths:?} {args:?} {TOOL_LIMIT:?}")
}

/// Runs the tool at `path` with `args`, and waits for it, and for the spawn
/// gate before it, at most `limit` in all. `Ok` holds the start of what it
/// wrote on stdout; `Err` says why it didn't succeed: a start that failed
/// or that another start kept waiting, the time limit, or the tool's own
/// first line on stderr.
fn run_at(path: &str, args: &[String], limit: Duration) -> Result<String, String> {
    todo!("{path} {args:?} {limit:?} {POLL:?} {OUTPUT_BYTES}")
}

#[cfg(test)]
mod tests;
