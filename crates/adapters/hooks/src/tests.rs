//! What the stop of a hook that outlives its timeout does, and does not do,
//! with the signals sent for real and remembered. The contract the runner
//! meets as a port is in `tests/contract.rs`.
//!
//! A runner that never stops a hook must fail the test that waits for it, not
//! hang the run: each wait on a stop has a bound of its own (`within`).

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use app::fakes::FakeProcessPriority;
use app::ports::{
    CurrentPriority, HookContext, HookPhase, HookRunner, HookStatus, LoweredStart,
    MAX_HOOK_OUTPUT_BYTES, PRIORITY_LOOKUP_LIMIT, PriorityPart, PriorityRefusal, ProcessPriority,
    RefusalReason,
};
use domain::planning::{BackgroundWork, HookEntry, Lowering, Nice, OnFailure, Priority};
use domain::secrets::{Redactor, SecretValue};
use domain::{OperationId, PlanId, RepositoryAlias};
use nix::errno::Errno;
use nix::sys::signal::{Signal, kill, killpg};
use nix::unistd::Pid;
use tempfile::TempDir;

use crate::{
    HookPriority, ProcessHookRunner, READ_CHUNK, Stop, guard, hand_over, hand_over_guard,
    read_capped, resolve, said, signal_group, start, unanswered,
};

// Each hook starts behind a lifeline guard: this test binary, run again as
// one.
testkit::guard_entry!();

/// A runner whose hooks start behind this test binary's guard.
fn runner() -> ProcessHookRunner {
    ProcessHookRunner::new(lifeline_guard())
}

/// A guard of this test binary's, ready, for a start to start in its group.
fn guarded() -> lifeline::Guarded {
    spawn_gate::hold_with(|held| lifeline_guard().spawn(held, Duration::from_secs(5)))
        .unwrap()
        .ready(Duration::from_secs(10))
        .unwrap()
}

/// Whether the guard that led `group` is gone, reaped, within a second.
async fn guard_gone(group: i32) -> bool {
    let deadline = Instant::now() + Duration::from_secs(1);
    while kill(Pid::from_raw(group), None).is_ok() {
        if Instant::now() >= deadline {
            return false;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    true
}

/// The group `guarded` leads, for a start to join.
fn group_of(guarded: &lifeline::Guarded) -> i32 {
    i32::try_from(guarded.group()).unwrap()
}

/// A guard that is `sh` running `script`, which never says it is ready,
/// and that writes its process ID to `pid` first. Its environment is
/// empty, so the path is in the script's text.
fn a_guard_that_writes_its_pid(pid: &Path, script: &str) -> lifeline::Guard {
    lifeline::Guard::new(
        "sh",
        [
            "-c".to_owned(),
            format!("echo $$ > '{}'\n{script}", pid.display()),
        ],
    )
}

/// The process ID a guard of [`a_guard_that_writes_its_pid`] wrote, once
/// it has.
async fn the_pid_in(file: &Path) -> i32 {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(pid) = fs::read_to_string(file)
            .ok()
            .and_then(|text| text.trim().parse().ok())
        {
            return pid;
        }
        assert!(Instant::now() < deadline, "the guard wrote no pid");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// A stop's signals, sent for real, by the runner's own `signal_group`, and
/// remembered, each with whether the leader of the group was there (not
/// reaped) when it went.
#[derive(Default)]
struct Signals(Mutex<Vec<(Signal, bool)>>);

impl Signals {
    fn send(&self, group: Pid, signal: Signal) {
        // Signal 0 only asks whether the process is there, reaped or not.
        let there = kill(group, None).is_ok();
        self.0.lock().unwrap().push((signal, there));
        signal_group(group, signal);
    }

    fn sent(&self) -> Vec<(Signal, bool)> {
        self.0.lock().unwrap().clone()
    }
}

/// Whether `pid` still runs a moment from now: one just killed is a zombie
/// until it is reaped, and a zombie takes signal 0.
async fn still_runs(pid: i32) -> bool {
    tokio::time::sleep(Duration::from_millis(300)).await;
    kill(Pid::from_raw(pid), None).is_ok()
}

/// Kills what is left of a process a test started, whatever the test found.
struct Reaper(i32);

impl Drop for Reaper {
    fn drop(&mut self) {
        let _ = kill(Pid::from_raw(self.0), Signal::SIGKILL);
    }
}

fn context() -> HookContext {
    HookContext {
        phase: HookPhase::Before,
        plan: PlanId::parse("demo-plan").unwrap(),
        repository: RepositoryAlias::parse("nas").unwrap(),
        operation: OperationId::from_uuid(uuid::Uuid::from_u128(7)),
        snapshot: None,
        error: None,
    }
}

/// `sh -c script sh log`: the log is `$1` of the script.
fn sh(script: &str, log: &Path) -> HookEntry {
    HookEntry::new(
        "sh",
        ["-c", script, "sh", &log.display().to_string()],
        OnFailure::Error,
    )
    .unwrap()
}

fn lines(log: &Path) -> Vec<String> {
    fs::read_to_string(log)
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}

fn pid_in(lines: &[String]) -> i32 {
    lines
        .iter()
        .find_map(|line| line.strip_prefix("pid ")?.parse().ok())
        .expect("the script wrote its pid")
}

/// The longest a call may take to stop a hook that ends on its SIGTERM, with
/// a timeout of a second, which takes about that: the signal, the hook's own
/// exit and slack for a loaded machine. No longer, so that a mutant that
/// fails every test at its bound still ends inside cargo-mutants' limit on a
/// runner with few cores.
const ENDS_ON_TERM: Duration = Duration::from_secs(6);

/// A loop a hook starts in the background: it writes a line to `$1.ticks`
/// every 50 ms for as long as `$1`, the log, is there, so one that a test
/// leaves running by mistake ends with the test's scratch directory. The
/// script moves on once the loop has ticked: it runs.
const TICKER: &str = concat!(
    ": > \"$1.ticks\"\n",
    "(while [ -e \"$1\" ]; do echo tick >> \"$1.ticks\"; sleep 0.05; done) &\n",
    "until [ -s \"$1.ticks\" ]; do sleep 0.01; done\n",
);

/// Awaits `call` for at most `bound` and fails the test when it is still
/// running then: a hook that is never stopped is a test that fails, not one
/// that waits for something else to give up on it.
async fn within<T>(bound: Duration, call: impl Future<Output = T>) -> T {
    tokio::time::timeout(bound, call)
        .await
        .unwrap_or_else(|_| panic!("the call was still running after {bound:?}"))
}

/// The spawn gate is the process's own, and `cargo test` (as `cargo mutants`
/// runs it) runs this file's tests on threads of one process: a test that
/// holds the gate a long while, with a stalled start or a lookup that stalls
/// inside it, would hold up the starts of the others and land in their
/// measures. Such a test runs [`alone`]; every other one that starts a
/// hook through the gate, or bounds how long something takes, runs
/// [`beside_others`]. (nextest runs each test in a process of its own.)
static GATE_HOLDERS: tokio::sync::RwLock<()> = tokio::sync::RwLock::const_new(());

/// Waits until no other test that starts a hook or measures time runs, and
/// keeps them waiting until the guard is dropped.
async fn alone() -> tokio::sync::RwLockWriteGuard<'static, ()> {
    GATE_HOLDERS.write().await
}

/// Waits while a test runs [`alone`], and keeps the next one from starting
/// until the guard is dropped.
async fn beside_others() -> tokio::sync::RwLockReadGuard<'static, ()> {
    GATE_HOLDERS.read().await
}

/// Whether the ticks of the hook with the log `log` have stopped: their
/// count no longer grows. What a stop ends is gone moments after the call
/// returns, not at its return, so this looks for a few seconds. The loop has
/// ticked, or there is nothing to have outlived the stop.
async fn ticks_stop(log: &Path) -> bool {
    let ticks = PathBuf::from(format!("{}.ticks", log.display()));
    let count = || lines(&ticks).len();
    assert!(count() > 0, "the hook's loop never ticked");
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        let before = count();
        tokio::time::sleep(Duration::from_millis(150)).await;
        if count() == before {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
    }
}

/// What one run of a hook, stopped at its timeout, did.
struct Trapped {
    status: HookStatus,
    lines: Vec<String>,
    elapsed: Duration,
    sent: Vec<(Signal, bool)>,
    /// Holds the hook's files until the test is over.
    scratch: TempDir,
}

impl Trapped {
    fn wrote(&self, line: &str) -> bool {
        self.lines.iter().any(|written| written == line)
    }

    /// The log the hook wrote to, `$1` of its script.
    fn log(&self) -> PathBuf {
        self.scratch.path().join("log")
    }
}

/// Runs `script` (`$1` is its log) until `timeout` and stops it with the real
/// signals and a SIGKILL `grace` after the SIGTERM. A hook that is still
/// starting when the timeout fires is ended by the TERM before it has trapped
/// anything, which reads as a clean stop with nothing written: only a run
/// whose script said `ready` once its trap was in place proves anything, so
/// the others are tried again. A call still running after `bound` fails the
/// test.
async fn run_trapping(
    script: &str,
    timeout: Duration,
    grace: Duration,
    bound: Duration,
) -> Trapped {
    let scratch = TempDir::new().unwrap();
    let log = scratch.path().join("log");
    let entry = sh(script, &log);
    let context = context();
    let runner = runner().with_timeout(timeout);
    let mut written = Vec::new();
    for _ in 0..3 {
        fs::write(&log, "").unwrap();
        let signals = Signals::default();
        let stop = Stop {
            grace,
            reap_limit: Duration::from_secs(5),
            signal: &|group, signal| signals.send(group, signal),
        };
        let started = Instant::now();
        let call = runner.spawn_and_wait_with(&entry, &context, Vec::new(), &stop);
        let (status, _) = within(bound, call).await;
        let elapsed = started.elapsed();
        written = lines(&log);
        if written.iter().any(|line| line == "ready") {
            return Trapped {
                status,
                lines: written,
                elapsed,
                sent: signals.sent(),
                scratch,
            };
        }
    }
    panic!("the hook never reached its trap: {written:?}");
}

/// What a hook says on its way out, it can say: a handler that writes to
/// stdout or stderr (a hook that logs that it is closing) must find the pipes
/// open, or the SIGPIPE ends it before it is done.
#[tokio::test]
async fn a_hook_can_still_write_to_its_output_when_it_gets_sigterm() {
    let _beside = beside_others().await;
    let trapped = run_trapping(
        concat!(
            r#"trap 'echo closing; echo closing >&2; echo done >> "$1"; exit 0' TERM"#,
            "\n",
            r#"echo ready >> "$1""#,
            "\n",
            "while :; do sleep 1 & wait $!; done",
        ),
        Duration::from_secs(1),
        Duration::from_secs(20),
        ENDS_ON_TERM,
    )
    .await;
    assert_eq!(trapped.status, HookStatus::TimedOut);
    assert!(
        trapped.wrote("done"),
        "the handler was cut short: {:?}",
        trapped.lines
    );
}

/// A group is named by the process id of its leader, and that id is free for
/// another process once the leader has been reaped: the SIGTERM went while
/// the leader was there, and nothing went after it.
#[tokio::test]
async fn a_hook_that_ends_on_sigterm_is_signalled_once_and_not_after_the_reap() {
    let _beside = beside_others().await;
    let trapped = run_trapping(
        concat!(
            r#"trap 'echo term >> "$1"; exit 0' TERM"#,
            "\n",
            r#"echo ready >> "$1""#,
            "\n",
            "while :; do sleep 1 & wait $!; done",
        ),
        Duration::from_secs(1),
        Duration::from_secs(20),
        ENDS_ON_TERM,
    )
    .await;
    assert_eq!(trapped.status, HookStatus::TimedOut);
    assert!(trapped.wrote("term"), "{:?}", trapped.lines);
    assert_eq!(trapped.sent, [(Signal::SIGTERM, true)]);
}

/// A hook no signal reaches, as one stuck in the kernel is: the timeout ends
/// the call, and what the call waits for after it is bounded too.
#[tokio::test]
async fn a_hook_that_will_not_die_does_not_hold_the_runner_up() {
    let _beside = beside_others().await;
    let scratch = TempDir::new().unwrap();
    let log = scratch.path().join("log");
    let entry = sh(r#"echo "pid $$" >> "$1"; exec sleep 20"#, &log);
    let runner = runner().with_timeout(Duration::from_millis(300));
    let sent = Mutex::new(Vec::new());
    let lost = |_: Pid, signal: Signal| sent.lock().unwrap().push(signal);
    let stop = Stop {
        grace: Duration::from_millis(300),
        reap_limit: Duration::from_millis(300),
        signal: &lost,
    };
    let started = Instant::now();
    let context = context();
    let running = runner.spawn_and_wait_with(&entry, &context, Vec::new(), &stop);
    let outcome = tokio::time::timeout(Duration::from_secs(5), running).await;
    let _reaper = Reaper(pid_in(&lines(&log)));
    let (status, _) = outcome.expect("the call waited for a hook that cannot be killed");
    assert_eq!(status, HookStatus::TimedOut);
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "it waited {:?}",
        started.elapsed()
    );
    // Each signal once, though the hook was still there when the call ended
    // and was dropped.
    assert_eq!(*sent.lock().unwrap(), [Signal::SIGTERM, Signal::SIGKILL]);
}

/// A hook that ignores SIGTERM is killed once its grace is over: not before,
/// so the polite signal had its time, and not much later, so the call is
/// bounded. Each signal went once, while the leader was there, and the hook
/// is reaped, not only killed, when the call returns.
#[tokio::test]
async fn a_hook_that_ignores_sigterm_is_killed_when_the_grace_is_over() {
    let _beside = beside_others().await;
    let limit = Duration::from_secs(1);
    let grace = Duration::from_secs(1);
    let trapped = run_trapping(
        concat!(
            r#"trap 'echo term >> "$1"' TERM"#,
            "\n",
            r#"echo "pid $$" >> "$1""#,
            "\n",
            r#"echo ready >> "$1""#,
            "\n",
            "while :; do sleep 1 & wait $!; done",
        ),
        limit,
        grace,
        // The reap after the SIGKILL is bounded by five seconds; one more is slack.
        limit + grace + Duration::from_secs(6),
    )
    .await;
    assert_eq!(trapped.status, HookStatus::TimedOut);
    assert!(trapped.wrote("term"), "{:?}", trapped.lines);
    assert_eq!(
        trapped.sent,
        [(Signal::SIGTERM, true), (Signal::SIGKILL, true)]
    );
    assert!(
        trapped.elapsed >= limit + grace,
        "the grace was not given: {:?}",
        trapped.elapsed
    );
    let pid = pid_in(&trapped.lines);
    let _reaper = Reaper(pid);
    // Reaped: gone from the process table (a zombie still answers signal 0).
    assert!(
        kill(Pid::from_raw(pid), None).is_err(),
        "{pid} was not reaped when the call returned"
    );
}

/// Waits until the log at `log` has the line `line`.
async fn logged(log: &Path, line: &str) {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if lines(log).iter().any(|written| written == line) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "no {line:?} in {}",
            log.display()
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// A call that is given up on while the hook has its grace is not a reason to
/// leave the hook running: the drop sends the SIGKILL. The call is dropped
/// once the hook has said that it got the SIGTERM; one that ended before it
/// had trapped anything proves nothing and is tried again.
#[tokio::test]
async fn dropping_the_call_during_the_grace_kills_the_hook() {
    let _beside = beside_others().await;
    let scratch = TempDir::new().unwrap();
    let log = scratch.path().join("log");
    let entry = sh(
        concat!(
            r#"echo "pid $$" >> "$1""#,
            "\n",
            r#"trap 'echo term >> "$1"' TERM"#,
            "\n",
            "while :; do sleep 1 & wait $!; done",
        ),
        &log,
    );
    let runner = runner().with_timeout(Duration::from_secs(1));
    let context = context();
    for attempt in 0..3 {
        fs::write(&log, "").unwrap();
        let signals = Signals::default();
        let stop = Stop {
            grace: Duration::from_secs(60),
            reap_limit: Duration::from_secs(5),
            signal: &|group, signal| signals.send(group, signal),
        };
        {
            let running = runner.spawn_and_wait_with(&entry, &context, Vec::new(), &stop);
            tokio::pin!(running);
            tokio::select! {
                outcome = &mut running => {
                    assert!(attempt < 2, "the hook never reached its trap: {:?}", outcome.0);
                    continue;
                }
                () = logged(&log, "term") => {}
            }
            // `running` is dropped here, in the middle of the grace.
        }
        let pid = pid_in(&lines(&log));
        let _reaper = Reaper(pid);
        assert_eq!(
            signals.sent(),
            [(Signal::SIGTERM, true), (Signal::SIGKILL, true)]
        );
        let deadline = Instant::now() + Duration::from_secs(5);
        while kill(Pid::from_raw(pid), None).is_ok() {
            assert!(Instant::now() < deadline, "{pid} is still running");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        return;
    }
}

/// A hook that ended by itself is reaped: nothing is signalled, as the
/// process id of its group may be another process's by now.
#[tokio::test]
async fn a_hook_that_ends_by_itself_is_never_signalled() {
    let _beside = beside_others().await;
    let scratch = TempDir::new().unwrap();
    let log = scratch.path().join("log");
    let runner = runner().with_timeout(Duration::from_secs(5));
    let signals = Signals::default();
    let stop = Stop {
        grace: Duration::from_secs(5),
        reap_limit: Duration::from_secs(5),
        signal: &|group, signal| signals.send(group, signal),
    };
    let context = context();
    for (script, status) in [
        ("exit 0", HookStatus::Succeeded),
        ("exit 3", HookStatus::Failed { exit_code: Some(3) }),
    ] {
        let (got, _) = runner
            .spawn_and_wait_with(&sh(script, &log), &context, Vec::new(), &stop)
            .await;
        assert_eq!(got, status);
    }
    assert_eq!(signals.sent(), []);
}

/// A hook that ends is reaped when it ends, though a process it started
/// still holds its stdout and stderr open: the call returns soon after the
/// exit, not at the timeout, and signals nothing, as the hook was reaped.
#[tokio::test]
async fn a_hook_that_ends_is_reaped_while_a_descendant_holds_its_output() {
    let _beside = beside_others().await;
    let scratch = TempDir::new().unwrap();
    let log = scratch.path().join("log");
    let timeout = Duration::from_secs(10);
    let runner = runner().with_timeout(timeout);
    let signals = Signals::default();
    let stop = Stop {
        grace: Duration::from_secs(5),
        reap_limit: Duration::from_secs(5),
        signal: &|group, signal| signals.send(group, signal),
    };
    let entry = sh(
        concat!("sleep 300 &\n", r#"echo "pid $!" >> "$1""#, "\nexit 0"),
        &log,
    );
    let started = Instant::now();
    let (status, _) = runner
        .spawn_and_wait_with(&entry, &context(), Vec::new(), &stop)
        .await;
    let elapsed = started.elapsed();
    let _reaper = Reaper(pid_in(&lines(&log)));
    assert_eq!(status, HookStatus::Succeeded);
    assert!(
        elapsed < timeout / 2,
        "the call waited for the timeout: {elapsed:?}"
    );
    assert_eq!(signals.sent(), []);
}

/// What the hook wrote before it exited is kept, though a descendant holds
/// the pipes open and nothing ends them: the call reads what is in them and
/// does not wait for an end that does not come.
#[tokio::test]
async fn what_a_hook_wrote_before_it_ended_is_kept_while_a_descendant_holds_its_output() {
    let _beside = beside_others().await;
    let scratch = TempDir::new().unwrap();
    let log = scratch.path().join("log");
    let runner = runner().with_timeout(Duration::from_secs(10));
    let entry = sh(
        concat!(
            "sleep 300 &\n",
            r#"echo "pid $!" >> "$1""#,
            "\necho out; echo err >&2\nexit 3"
        ),
        &log,
    );
    let outcome = runner.run(&entry, &context(), &Redactor::default()).await;
    let _reaper = Reaper(pid_in(&lines(&log)));
    assert_eq!(outcome.status, HookStatus::Failed { exit_code: Some(3) });
    assert_eq!(outcome.stdout.text, "out\n");
    assert_eq!(outcome.stderr.text, "err\n");
    assert!(!outcome.stdout.truncated && !outcome.stderr.truncated);
}

/// What a descendant says once the hook has been reaped is kept, if it says
/// it in the second the pipes are still read: the descendant waits until the
/// hook's pid is gone (`kill -0` still finds a hook that has exited and is
/// not reaped) and a moment more, so its line is written after the reap and
/// only the read that follows the exit can have it.
#[tokio::test]
async fn what_a_descendant_says_after_the_hook_was_reaped_is_kept() {
    let _beside = beside_others().await;
    let scratch = TempDir::new().unwrap();
    let log = scratch.path().join("log");
    let runner = runner().with_timeout(Duration::from_secs(10));
    let entry = sh(
        concat!(
            "hook=$$\n",
            "(while kill -0 $hook 2>/dev/null; do :; done; sleep 0.3; echo late) &\n",
            r#"echo "pid $!" >> "$1""#,
            "\nexit 0"
        ),
        &log,
    );
    let outcome = runner.run(&entry, &context(), &Redactor::default()).await;
    let _reaper = Reaper(pid_in(&lines(&log)));
    assert_eq!(outcome.status, HookStatus::Succeeded);
    assert_eq!(outcome.stdout.text, "late\n");
}

/// The pipes are let go when the call returns, though a descendant holds
/// their write ends: what it writes then fails, and nothing reads it. The
/// one that handles SIGPIPE gets a write error; the one that doesn't is
/// ended by the signal, which a child of the runner has at its default.
#[tokio::test]
async fn a_descendant_cannot_write_to_a_hook_s_output_after_the_call_returned() {
    let _beside = beside_others().await;
    let scratch = TempDir::new().unwrap();
    let log = scratch.path().join("log");
    let runner = runner().with_timeout(Duration::from_secs(10));
    // Both wait for the call to return (the test makes `$1.go`) and write.
    let wait = r#"while [ ! -e "$1.go" ]; do sleep 1 & wait $!; done"#;
    let entry = sh(
        &format!(
            concat!(
                "(trap '' PIPE; {wait}\n",
                "echo late 2>/dev/null || echo failed >> \"$1\") &\n",
                r#"echo "pid $!" >> "$1""#,
                "\n(( {wait}\n",
                "echo late ); echo \"status $?\" >> \"$1\") &\n",
                "exit 0"
            ),
            wait = wait
        ),
        &log,
    );
    let outcome = runner.run(&entry, &context(), &Redactor::default()).await;
    let _reaper = Reaper(pid_in(&lines(&log)));
    assert_eq!(outcome.status, HookStatus::Succeeded);
    fs::write(scratch.path().join("log.go"), "").unwrap();
    logged(&log, "failed").await;
    logged(&log, "status 141").await;
}

/// The call lets go of the hook's pipes only while no start is in flight:
/// a start (another hook's, a worker's) can copy every descriptor of the
/// daemon into a child that has not yet run `exec`, close-on-exec or not,
/// and holds the spawn gate until it has. A copy of the read end that
/// outlived the call would let a descendant's late write go through (#234).
/// Here a start holds the gate before the hook may end (it waits for a file
/// the test makes only then); the call returns only once it has let go.
#[tokio::test]
async fn the_call_lets_go_of_the_pipes_only_while_no_start_is_in_flight() {
    let _beside = beside_others().await;
    const HELD: Duration = Duration::from_secs(1);
    let scratch = TempDir::new().unwrap();
    let log = scratch.path().join("log");
    let go = scratch.path().join("log.go");
    let runner = runner().with_timeout(Duration::from_secs(10));
    let entry = sh(
        r#"echo started >> "$1"; while [ ! -e "$1.go" ]; do sleep 0.01; done"#,
        &log,
    );
    let context = context();
    let start = async {
        logged(&log, "started").await;
        let start = testkit::inheritable::start_in_flight(HELD);
        std::fs::write(&go, "").unwrap();
        start
    };
    let redactor = Redactor::default();
    let (outcome, start) = tokio::join!(
        within(
            Duration::from_secs(5),
            runner.run(&entry, &context, &redactor),
        ),
        start
    );
    let returned = Instant::now();
    let let_go = start.join().unwrap();
    assert_eq!(outcome.status, HookStatus::Succeeded);
    assert!(
        returned >= let_go,
        "the call let go of the pipes while a start held the gate"
    );
}

/// A hook inherits no descriptor that another start in the daemon has open:
/// it starts through the spawn gate, so it waits while a pipe that is not
/// yet close-on-exec is open, as a worker's, another hook's or a password
/// command's pipes are for a moment where the platform has no `pipe2`
/// (#234). A hook that held another's pipe would keep its reader from the
/// end, or its writer from the SIGPIPE.
#[tokio::test]
async fn a_hook_inherits_no_pipe_another_start_has_open() {
    let _beside = beside_others().await;
    let pipe = testkit::inheritable::InheritablePipe::open();
    let [read, write] = pipe.numbers();
    let entry = HookEntry::new(
        "sh",
        ["-c", testkit::inheritable::INHERITED, "sh", &read, &write],
        OnFailure::Error,
    )
    .unwrap();
    let runner = runner().with_timeout(Duration::from_secs(10));
    let outcome = within(
        Duration::from_secs(5),
        runner.run(&entry, &context(), &Redactor::default()),
    )
    .await;
    assert_eq!(outcome.status, HookStatus::Succeeded);
    assert_eq!(
        outcome.stdout.text, "",
        "the hook inherited these descriptors"
    );
}

/// A hook waits for the spawn gate off the runtime's threads: a start whose
/// `exec` stalls (a script on a hung mount, a first scan of a new program)
/// holds the gate, and a call that waited for it on a runtime thread would
/// stop every other task of that thread meanwhile. Here the gate is let go
/// by a task of the same runtime, which has one thread only, so it can be
/// only while the call waits elsewhere.
#[tokio::test]
async fn a_hook_waits_for_the_gate_off_the_runtime() {
    let _alone = alone().await;
    let (release, stalled) = testkit::inheritable::stalled_start(Duration::from_secs(2));
    let runner = runner().with_timeout(Duration::from_secs(10));
    let entry = HookEntry::new("sh", ["-c", "exit 0"], OnFailure::Error).unwrap();
    let context = context();
    let let_go = async {
        tokio::task::yield_now().await;
        let _ = release.send(());
    };
    let redactor = Redactor::default();
    let (outcome, ()) = tokio::join!(runner.run(&entry, &context, &redactor), let_go);
    assert_eq!(outcome.status, HookStatus::Succeeded);
    assert!(
        stalled.join().unwrap(),
        "the call waited for the gate on the runtime's thread"
    );
}

/// The call waits for the gate to let go of the hook's pipes off the
/// runtime's threads too. Here a stalled start holds the gate before the
/// hook may end, and a task of the same one-thread runtime lets it go a
/// while after: it can only once the call waits elsewhere. (Should the hook
/// take longer than that to end, the test passes without showing anything.)
#[tokio::test]
async fn the_call_waits_to_let_go_of_the_pipes_off_the_runtime() {
    let _alone = alone().await;
    let scratch = TempDir::new().unwrap();
    let log = scratch.path().join("log");
    let go = scratch.path().join("log.go");
    let runner = runner().with_timeout(Duration::from_secs(10));
    let entry = sh(
        r#"echo started >> "$1"; while [ ! -e "$1.go" ]; do sleep 0.01; done"#,
        &log,
    );
    let context = context();
    let let_go = async {
        logged(&log, "started").await;
        let (release, stalled) = testkit::inheritable::stalled_start(Duration::from_secs(2));
        std::fs::write(&go, "").unwrap();
        tokio::time::sleep(Duration::from_millis(300)).await;
        let _ = release.send(());
        stalled
    };
    let redactor = Redactor::default();
    let (outcome, stalled) = tokio::join!(runner.run(&entry, &context, &redactor), let_go);
    assert_eq!(outcome.status, HookStatus::Succeeded);
    assert!(
        stalled.join().unwrap(),
        "the call waited to let go of the pipes on the runtime's thread"
    );
}

/// The call returns once the killed hook is reaped, not when the SIGKILL is
/// sent: here the SIGKILL takes a while to arrive, as it does for a hook that
/// is busy in the kernel, and the call waits for it. (The SIGTERM is not
/// delivered at all, so the hook is still there when the grace is over.) The
/// wait is measured from the SIGKILL's sending, on its own: how long the
/// start took on a loaded machine says nothing of it.
#[tokio::test]
async fn the_call_waits_for_a_killed_hook_to_be_reaped() {
    let delay = Duration::from_millis(400);
    let (timeout, grace) = (Duration::from_millis(300), Duration::from_millis(300));
    let sent = Mutex::new(None);
    let late = |group: Pid, signal: Signal| {
        if signal == Signal::SIGKILL {
            *sent.lock().unwrap() = Some(Instant::now());
            std::thread::spawn(move || {
                std::thread::sleep(delay);
                let _ = killpg(group, Signal::SIGKILL);
            });
        }
    };
    let stop = Stop {
        grace,
        reap_limit: Duration::from_secs(5),
        signal: &late,
    };
    let scratch = TempDir::new().unwrap();
    let entry = sh("exec sleep 60", &scratch.path().join("log"));
    let runner = runner().with_timeout(timeout);
    let context = context();
    let call = runner.spawn_and_wait_with(&entry, &context, Vec::new(), &stop);
    let (status, _) = within(Duration::from_secs(5), call).await;
    let returned = Instant::now();
    assert_eq!(status, HookStatus::TimedOut);
    let sent = sent.lock().unwrap().expect("the SIGKILL was sent");
    assert!(
        returned.duration_since(sent) >= delay,
        "the call returned {:?} after the SIGKILL was sent, before the hook was reaped",
        returned.duration_since(sent)
    );
}

/// A pipe holds 64 KiB or so. A hook that says more than that on its way out
/// is not left blocked on a pipe nobody reads until the SIGKILL: the output
/// of a hook that is being stopped is read on and dropped, so its handler
/// gets to the end. The handler writes with the shell's own `printf`, 300
/// writes of 1000 bytes: what `head` or `yes` do with a full pipe differs
/// between coreutils, and the test must not depend on it.
#[tokio::test]
async fn a_hook_can_say_more_than_a_pipe_holds_when_it_gets_sigterm() {
    let _beside = beside_others().await;
    let trapped = run_trapping(
        concat!(
            r#"trap 'n=0; while [ $n -lt 300 ]; do printf "%1000s" ""; n=$((n+1)); done; echo done >> "$1"; exit 0' TERM"#,
            "\n",
            r#"echo ready >> "$1""#,
            "\n",
            "while :; do sleep 1 & wait $!; done",
        ),
        Duration::from_secs(1),
        Duration::from_secs(5),
        ENDS_ON_TERM,
    )
    .await;
    assert_eq!(trapped.status, HookStatus::TimedOut);
    assert!(
        trapped.wrote("done"),
        "the handler was blocked on its output: {:?}",
        trapped.lines
    );
    assert_eq!(trapped.sent, [(Signal::SIGTERM, true)]);
}

/// What the grace leaves alone: a hook that ends on the SIGTERM is reaped,
/// and the group is not signalled after that, nor by the guard, which the
/// hook lets go (decision 34). A descendant that ignores the SIGTERM too is
/// left running.
#[tokio::test]
async fn a_descendant_that_ignores_sigterm_outlives_a_hook_that_ended_on_it() {
    let _beside = beside_others().await;
    let trapped = run_trapping(
        concat!(
            "trap '' TERM\n",
            "sleep 300 &\n",
            r#"echo "pid $!" >> "$1""#,
            "\n",
            r#"trap 'echo term >> "$1"; exit 0' TERM"#,
            "\n",
            r#"echo ready >> "$1""#,
            "\n",
            "while :; do sleep 1 & wait $!; done",
        ),
        Duration::from_secs(1),
        Duration::from_secs(20),
        ENDS_ON_TERM,
    )
    .await;
    let descendant = pid_in(&trapped.lines);
    let _reaper = Reaper(descendant);
    assert_eq!(trapped.status, HookStatus::TimedOut);
    assert!(trapped.wrote("term"), "{:?}", trapped.lines);
    assert_eq!(trapped.sent, [(Signal::SIGTERM, true)]);
    assert!(still_runs(descendant).await, "{descendant} was killed");
}

/// A hook's process group holds what the hook started, and a stop is for the
/// group, not the hook alone: the SIGTERM that ends a hook at its timeout
/// ends what it started too. That is watched by what the loop writes
/// (`TICKER`), not by a pid, so the test does not depend on who reaps an
/// orphan.
#[tokio::test]
async fn what_a_hook_started_is_stopped_with_it_at_its_timeout() {
    let _beside = beside_others().await;
    let trapped = run_trapping(
        &format!("{TICKER}echo ready >> \"$1\"\nwait"),
        Duration::from_secs(1),
        Duration::from_secs(20),
        ENDS_ON_TERM,
    )
    .await;
    assert_eq!(trapped.status, HookStatus::TimedOut);
    assert!(
        ticks_stop(&trapped.log()).await,
        "what the hook started is still running"
    );
}

/// The SIGKILL, once the grace is over, is for the group too: the hook and
/// what it started all ignore the SIGTERM, and are all gone after it.
#[tokio::test]
async fn what_ignores_sigterm_is_killed_with_the_hook_when_the_grace_is_over() {
    let _beside = beside_others().await;
    let limit = Duration::from_secs(1);
    let grace = Duration::from_secs(1);
    let trapped = run_trapping(
        &format!("trap '' TERM\n{TICKER}echo ready >> \"$1\"\nwhile :; do sleep 1 & wait $!; done"),
        limit,
        grace,
        limit + grace + Duration::from_secs(6),
    )
    .await;
    assert_eq!(trapped.status, HookStatus::TimedOut);
    assert!(
        ticks_stop(&trapped.log()).await,
        "what the hook started is still running"
    );
}

/// A call that is given up on while the hook runs ends the hook's group, and
/// what it started with it: `kill_on_drop` reaches the hook alone.
#[tokio::test]
async fn dropping_the_call_stops_what_the_hook_started() {
    let _beside = beside_others().await;
    let scratch = TempDir::new().unwrap();
    let log = scratch.path().join("log");
    // The loop of `TICKER` runs for as long as the log is there.
    fs::write(&log, "").unwrap();
    let entry = sh(&format!("{TICKER}echo ready >> \"$1\"\nwait"), &log);
    let runner = runner().with_timeout(Duration::from_secs(60));
    let context = context();
    let stop = Stop {
        grace: Duration::from_secs(60),
        reap_limit: Duration::from_secs(5),
        signal: &signal_group,
    };
    {
        let running = runner.spawn_and_wait_with(&entry, &context, Vec::new(), &stop);
        tokio::pin!(running);
        tokio::select! {
            outcome = &mut running => panic!("the hook ended by itself: {:?}", outcome.0),
            () = logged(&log, "ready") => {}
        }
        // `running` is dropped here, with the hook running.
    }
    assert!(
        ticks_stop(&log).await,
        "what the hook started is still running"
    );
}

/// The value of the line of `lines` that starts with `name` and a space.
fn said_as<'a>(lines: &'a [String], name: &str) -> &'a str {
    lines
        .iter()
        .find_map(|line| line.strip_prefix(name)?.strip_prefix(' '))
        .unwrap_or_else(|| panic!("the script said no {name}: {lines:?}"))
}

/// What a hook's script writes to its log, `$1`: its process group.
const SAYS_ITS_GROUP: &str = r#"echo "pgid $(ps -o pgid= -p $$ | tr -d ' ')" >> "$1""#;

/// A hook starts in the process group its guard leads, not one of its own,
/// so a daemon that dies stops it (§16, decision 221): `kill 0` reaches its
/// group, and `kill -- -$$` doesn't.
#[tokio::test]
async fn a_hook_starts_in_the_group_its_guard_leads() {
    let _beside = beside_others().await;
    let scratch = TempDir::new().unwrap();
    let log = scratch.path().join("log");
    let script = format!(
        "echo \"pid $$\" >> \"$1\"\n{SAYS_ITS_GROUP}\n{}",
        r#"echo "leader $(ps -o args= -p "$(ps -o pgid= -p $$ | tr -d ' ')")" >> "$1""#,
    );
    let outcome = within(
        Duration::from_secs(10),
        runner().run(&sh(&script, &log), &context(), &Redactor::default()),
    )
    .await;
    assert_eq!(outcome.status, HookStatus::Succeeded);
    let lines = lines(&log);
    assert_ne!(
        said_as(&lines, "pid"),
        said_as(&lines, "pgid"),
        "the hook leads its group"
    );
    let leader = said_as(&lines, "leader");
    assert!(
        leader.contains(testkit::guard::SENTINEL) && leader.contains("--v1"),
        "the group's leader isn't a guard: {leader}"
    );
}

/// A hook that ends by itself lets its guard go: the guard ends and is
/// reaped, and what the hook left running is not signalled (decision 34).
#[tokio::test]
async fn a_hook_that_ends_by_itself_lets_its_guard_go_and_leaves_what_it_started() {
    let _beside = beside_others().await;
    let scratch = TempDir::new().unwrap();
    let log = scratch.path().join("log");
    let script =
        format!("sleep 300 >/dev/null 2>&1 &\necho \"pid $!\" >> \"$1\"\n{SAYS_ITS_GROUP}\nexit 0");
    let outcome = within(
        Duration::from_secs(10),
        runner().run(&sh(&script, &log), &context(), &Redactor::default()),
    )
    .await;
    let lines = lines(&log);
    let descendant = pid_in(&lines);
    let _reaper = Reaper(descendant);
    assert_eq!(outcome.status, HookStatus::Succeeded);
    let group: i32 = said_as(&lines, "pgid").parse().unwrap();
    assert!(guard_gone(group).await, "the hook's guard is still there");
    assert!(
        still_runs(descendant).await,
        "what the hook started was stopped"
    );
}

/// A guard killed alone (`kill -9 0` would) still names its group while it
/// is unreaped: a hook that outlives its timeout is stopped with what it
/// started all the same.
#[tokio::test]
async fn a_hook_whose_guard_was_killed_alone_is_still_stopped_at_its_timeout() {
    let _beside = beside_others().await;
    let scratch = TempDir::new().unwrap();
    let log = scratch.path().join("log");
    fs::write(&log, "").unwrap();
    let script = format!("{SAYS_ITS_GROUP}\n{TICKER}echo ready >> \"$1\"\nwait");
    let runner = runner().with_timeout(Duration::from_secs(2));
    let entry = sh(&script, &log);
    let context = context();
    let redactor = Redactor::default();
    let (outcome, ()) = within(Duration::from_secs(10), async {
        tokio::join!(runner.run(&entry, &context, &redactor), async {
            logged(&log, "ready").await;
            let group: i32 = said_as(&lines(&log), "pgid").parse().unwrap();
            kill(Pid::from_raw(group), Signal::SIGKILL).unwrap();
        })
    })
    .await;
    assert_eq!(outcome.status, HookStatus::TimedOut);
    assert!(
        ticks_stop(&log).await,
        "what the hook started is still running"
    );
}

/// A guard that can't start, or ends before it says it is ready, leaves
/// the hook not started: unguarded, a daemon that died would leave it
/// running.
#[tokio::test]
async fn a_hook_whose_guard_fails_is_not_started() {
    let _beside = beside_others().await;
    let scratch = TempDir::new().unwrap();
    let log = scratch.path().join("log");
    let entry = sh(r#"echo ran >> "$1""#, &log);
    for guard in [
        lifeline::Guard::new("sh", ["-c", "exit 2"]),
        lifeline::Guard::new(scratch.path().join("no-such-guard"), [""; 0]),
    ] {
        let runner = ProcessHookRunner::new(guard).with_gate_limit(Duration::from_secs(5));
        let outcome = within(
            Duration::from_secs(5),
            runner.run(&entry, &context(), &Redactor::default()),
        )
        .await;
        assert!(
            matches!(outcome.status, HookStatus::NotStarted { .. }),
            "{:?}",
            outcome.status
        );
    }
    assert_eq!(lines(&log), Vec::<String>::new(), "the hook ran");
}

/// A guard that doesn't say it is ready within the gate limit times the
/// hook out at the limit, as a start that isn't made within it does (the
/// `HookRunner` contract), and is killed then; the hook never runs.
#[tokio::test]
async fn a_hook_whose_guard_is_not_ready_within_the_limit_is_timed_out() {
    let _beside = beside_others().await;
    let scratch = TempDir::new().unwrap();
    let log = scratch.path().join("log");
    let pid = scratch.path().join("guard");
    let entry = sh(r#"echo ran >> "$1""#, &log);
    let limit = Duration::from_millis(500);
    let runner = ProcessHookRunner::new(a_guard_that_writes_its_pid(&pid, "exec sleep 30"))
        .with_gate_limit(limit);
    let begun = Instant::now();
    let outcome = within(
        Duration::from_secs(5),
        runner.run(&entry, &context(), &Redactor::default()),
    )
    .await;
    let elapsed = begun.elapsed();
    assert_eq!(outcome.status, HookStatus::TimedOut);
    assert!(
        elapsed < limit + Duration::from_millis(700),
        "the hook waited {elapsed:?} for its guard"
    );
    assert!(
        guard_gone(the_pid_in(&pid).await).await,
        "the guard is left"
    );
    assert_eq!(lines(&log), Vec::<String>::new(), "the hook ran");
}

/// A call dropped while its guard has not said it is ready kills the guard
/// at once, rather than leaving it to the end of the gate limit.
#[tokio::test]
async fn a_call_dropped_before_its_guard_is_ready_leaves_no_guard() {
    let _beside = beside_others().await;
    let scratch = TempDir::new().unwrap();
    let log = scratch.path().join("log");
    let pid = scratch.path().join("guard");
    let entry = sh(r#"echo ran >> "$1""#, &log);
    let runner = ProcessHookRunner::new(a_guard_that_writes_its_pid(&pid, "exec sleep 30"))
        .with_gate_limit(Duration::from_secs(30));
    let (context, redactor) = (context(), Redactor::default());
    let guard = {
        let call = runner.run(&entry, &context, &redactor);
        tokio::pin!(call);
        tokio::select! {
            outcome = &mut call => panic!("the call ended: {:?}", outcome.status),
            guard = the_pid_in(&pid) => guard,
        }
        // The call is dropped here, its guard not ready.
    };
    assert!(guard_gone(guard).await, "the guard is left");
}

/// A guard whose start the call gave up on before the gate came free is
/// never started, not started and then killed: it doesn't stall the gate
/// a second time (#968).
#[tokio::test]
async fn a_guard_given_up_on_before_the_gate_came_free_is_never_started() {
    let _alone = alone().await;
    let scratch = TempDir::new().unwrap();
    let spawned = scratch.path().join("spawned");
    let spawn = {
        let spawned = spawned.clone();
        move |held: &spawn_gate::Held<'_>| {
            fs::write(&spawned, "")?;
            lifeline_guard().spawn(held, Duration::from_secs(5))
        }
    };
    let (release, stalled) = testkit::inheritable::stalled_start(Duration::from_secs(5));
    let started = within(
        Duration::from_secs(3),
        guard(spawn, Duration::from_millis(300)),
    )
    .await;
    let _ = release.send(());
    stalled.join().unwrap();
    assert!(
        matches!(started, Ok(None)),
        "the guard given up on was started or refused"
    );
    // The start given up on has the gate moments after it is free.
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert!(!spawned.exists(), "the guard given up on was started");
}

/// The guard's start and its ready line count against the gate limit: a
/// guard that takes most of it to be ready leaves the hook's own start
/// only the rest, and a hook whose start the gate then holds up is timed
/// out at the limit, counted from the call, and never runs.
#[tokio::test]
async fn a_slow_guard_leaves_the_hook_s_start_only_the_rest_of_the_limit() {
    let _alone = alone().await;
    let scratch = TempDir::new().unwrap();
    let log = scratch.path().join("log");
    let entry = sh(r#"echo ran >> "$1""#, &log);
    // This test binary's guard, after a second's sleep: `exec` keeps the
    // process, its group and its parent.
    let slow = lifeline::Guard::new(
        "sh",
        ["-c".into(), r#"sleep 1; exec "$0" "$@""#.into()]
            .into_iter()
            .chain([testkit::guard::program().into_os_string()])
            .chain(testkit::guard::entry_arguments(module_path!())),
    );
    let limit = Duration::from_secs(3);
    let runner = ProcessHookRunner::new(slow).with_gate_limit(limit);
    let (context, redactor) = (context(), Redactor::default());
    let begun = Instant::now();
    let (outcome, (release, stalled)) = within(Duration::from_secs(10), async {
        tokio::join!(runner.run(&entry, &context, &redactor), async {
            // Once the guard has started, before it is ready.
            tokio::time::sleep(Duration::from_millis(300)).await;
            tokio::task::spawn_blocking(|| {
                testkit::inheritable::stalled_start(Duration::from_secs(8))
            })
            .await
            .unwrap()
        },)
    })
    .await;
    let elapsed = begun.elapsed();
    let _ = release.send(());
    stalled.join().unwrap();
    assert_eq!(outcome.status, HookStatus::TimedOut);
    assert!(
        elapsed < limit + Duration::from_millis(600),
        "the hook's start was given {elapsed:?}"
    );
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert_eq!(lines(&log), Vec::<String>::new(), "the hook ran");
}

/// A guard whose start waited for the gate has only the rest of the limit
/// to say it is ready.
#[tokio::test]
async fn a_guard_that_waited_for_the_gate_has_only_the_rest_of_the_limit_to_be_ready() {
    let _alone = alone().await;
    let scratch = TempDir::new().unwrap();
    let pid = scratch.path().join("guard");
    let entry = sh("exit 0", &scratch.path().join("log"));
    let limit = Duration::from_secs(2);
    let runner = ProcessHookRunner::new(a_guard_that_writes_its_pid(&pid, "exec sleep 30"))
        .with_gate_limit(limit);
    // Lets go of the gate by itself after a second.
    let (_release, stalled) = testkit::inheritable::stalled_start(Duration::from_secs(1));
    let begun = Instant::now();
    let outcome = within(
        Duration::from_secs(10),
        runner.run(&entry, &context(), &Redactor::default()),
    )
    .await;
    let elapsed = begun.elapsed();
    stalled.join().unwrap();
    assert_eq!(outcome.status, HookStatus::TimedOut);
    assert!(
        elapsed < limit + Duration::from_millis(600),
        "the guard was waited for {elapsed:?}"
    );
}

/// A hook that ends lets its guard go as soon as it is reaped, not once its
/// pipes are let go, which waits for the gate: a daemon that dies meanwhile
/// leaves what the hook started running (decision 34). Here the gate is
/// held from before the hook ends until after the guard is checked.
#[tokio::test]
async fn a_hook_that_ended_lets_its_guard_go_before_its_pipes_are_let_go() {
    let _alone = alone().await;
    let scratch = TempDir::new().unwrap();
    let log = scratch.path().join("log");
    let hold = PathBuf::from(format!("{}.hold", log.display()));
    fs::write(&hold, "").unwrap();
    let script = format!(
        concat!(
            "sleep 300 >/dev/null 2>&1 &\n",
            "echo \"pid $!\" >> \"$1\"\n",
            "{}\n",
            "echo ready >> \"$1\"\n",
            "while [ -e \"$1.hold\" ]; do sleep 0.02; done",
        ),
        SAYS_ITS_GROUP
    );
    let runner = runner();
    let (entry, context, redactor) = (sh(&script, &log), context(), Redactor::default());
    let (outcome, (let_go, stalled)) = within(Duration::from_secs(20), async {
        tokio::join!(runner.run(&entry, &context, &redactor), async {
            logged(&log, "ready").await;
            let (release, stalled) = tokio::task::spawn_blocking(|| {
                testkit::inheritable::stalled_start(Duration::from_secs(10))
            })
            .await
            .unwrap();
            fs::remove_file(&hold).unwrap();
            let group: i32 = said_as(&lines(&log), "pgid").parse().unwrap();
            let let_go = guard_gone(group).await;
            let _ = release.send(());
            (let_go, stalled)
        })
    })
    .await;
    stalled.join().unwrap();
    let descendant = pid_in(&lines(&log));
    let _reaper = Reaper(descendant);
    assert_eq!(outcome.status, HookStatus::Succeeded);
    assert!(let_go, "the guard waited for the hook's pipes");
    assert!(
        still_runs(descendant).await,
        "what the hook started was stopped"
    );
}

/// A runner built with a timeout stops a hook at it, not at the default of
/// five minutes: this hook would run for a minute.
#[tokio::test]
async fn a_runner_built_with_a_timeout_stops_the_hook_at_it() {
    let _beside = beside_others().await;
    let scratch = TempDir::new().unwrap();
    let entry = sh("exec sleep 60", &scratch.path().join("log"));
    let timeout = Duration::from_millis(300);
    let runner = runner().with_timeout(timeout);
    let started = Instant::now();
    let outcome = within(
        Duration::from_secs(5),
        runner.run(&entry, &context(), &Redactor::default()),
    )
    .await;
    assert_eq!(outcome.status, HookStatus::TimedOut);
    assert!(
        started.elapsed() >= timeout,
        "the hook was stopped before its timeout: {:?}",
        started.elapsed()
    );
}

/// A hook whose start can't happen within its gate limit, here because a
/// stalled start holds the spawn gate, is timed out at the limit as one that
/// ran too long is, rather than waiting for the gate for as long as the
/// stall lasts (#968), and once the gate comes free, it doesn't run.
#[tokio::test]
async fn a_hook_that_cannot_start_within_its_limit_is_timed_out_and_never_runs() {
    let _alone = alone().await;
    let scratch = TempDir::new().unwrap();
    let log = scratch.path().join("log");
    let entry = sh(r#"echo ran >> "$1""#, &log);
    let limit = Duration::from_millis(300);
    let runner = runner()
        .with_timeout(Duration::from_secs(10))
        .with_gate_limit(limit);
    let (release, stalled) = testkit::inheritable::stalled_start(Duration::from_secs(5));
    let started = Instant::now();
    let outcome = within(
        Duration::from_secs(3),
        runner.run(&entry, &context(), &Redactor::default()),
    )
    .await;
    let elapsed = started.elapsed();
    let _ = release.send(());
    stalled.join().unwrap();
    assert_eq!(outcome.status, HookStatus::TimedOut);
    assert!(
        elapsed >= limit,
        "the hook was given up on before its limit: {elapsed:?}"
    );
    // The start the call gave up on has the gate moments after it is free.
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert_eq!(
        lines(&log),
        Vec::<String>::new(),
        "the hook ran after its call gave up on it"
    );
}

/// What the stop given to the start in
/// `a_start_given_up_on_before_the_gate_came_free_is_never_made` sent: a
/// start it made would be killed through it.
static GIVEN_UP: Signals = Signals(Mutex::new(Vec::new()));

fn given_up_signal(group: Pid, signal: Signal) {
    GIVEN_UP.send(group, signal);
}

const GIVEN_UP_STOP: Stop<'static> = Stop {
    grace: Duration::from_secs(5),
    reap_limit: Duration::from_secs(5),
    signal: &given_up_signal,
};

/// A start the call gave up on before the gate came free is never made, not
/// made and then killed: a hook whose start stalled behind another doesn't
/// run once the gate is free, nor stall the gate a second time, not even to
/// look its program up.
#[tokio::test]
async fn a_start_given_up_on_before_the_gate_came_free_is_never_made() {
    let _alone = alone().await;
    let scratch = TempDir::new().unwrap();
    let log = scratch.path().join("log");
    let built = scratch.path().join("built");
    let guarded = guarded();
    let group = group_of(&guarded);
    let mut command = tokio::process::Command::new("sh");
    command
        .args([
            "-c",
            r#"echo ran >> "$1""#,
            "sh",
            &log.display().to_string(),
        ])
        .kill_on_drop(true)
        .process_group(group);
    let build = {
        let built = built.clone();
        move || {
            fs::write(&built, "")?;
            Ok(command)
        }
    };
    let (release, stalled) = testkit::inheritable::stalled_start(Duration::from_secs(5));
    let started = within(
        Duration::from_secs(3),
        start(
            build,
            Duration::from_millis(300),
            guarded,
            Pid::from_raw(group),
            &GIVEN_UP_STOP,
        ),
    )
    .await;
    // At once, not when the gate comes free (#968).
    let guard_gone_at_once = guard_gone(group).await;
    let _ = release.send(());
    stalled.join().unwrap();
    assert!(
        matches!(started, Ok(None)),
        "the start given up on was made or refused"
    );
    assert!(
        guard_gone_at_once,
        "the guard of the start given up on waited for the gate"
    );
    // The start the call gave up on has the gate moments after it is free.
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert_eq!(
        GIVEN_UP.sent(),
        Vec::new(),
        "the start given up on was made"
    );
    assert_eq!(
        lines(&log),
        Vec::<String>::new(),
        "the hook given up on ran"
    );
    assert!(!built.exists(), "the start given up on was built");
}

/// Building a hook's command, which looks its program up on the file
/// system, is bounded by the gate's limit as its start is: a lookup that
/// stalls, on a hung mount, times the hook out at the limit rather than
/// holding the runtime, and the hook given up on never runs (decision 58).
#[tokio::test]
async fn a_hook_whose_lookup_stalls_is_timed_out_at_the_gate_limit_and_never_runs() {
    let _alone = alone().await;
    let scratch = TempDir::new().unwrap();
    let log = scratch.path().join("log");
    let guarded = guarded();
    let group = group_of(&guarded);
    let mut command = tokio::process::Command::new("sh");
    command
        .args([
            "-c",
            r#"echo ran >> "$1""#,
            "sh",
            &log.display().to_string(),
        ])
        .kill_on_drop(true)
        .process_group(group);
    // The stall is short: the spawn gate is the process's own, and `cargo
    // test` (as `cargo mutants` runs it) runs this file's tests on threads
    // of one process, whose starts would wait out a longer one.
    let stalled_lookup = move || {
        std::thread::sleep(Duration::from_millis(400));
        Ok(command)
    };
    let begun = Instant::now();
    let started = within(
        Duration::from_secs(5),
        start(
            stalled_lookup,
            Duration::from_millis(100),
            guarded,
            Pid::from_raw(group),
            &GIVEN_UP_STOP,
        ),
    )
    .await;
    assert!(
        begun.elapsed() < Duration::from_millis(400),
        "the start waited {:?} for its lookup",
        begun.elapsed()
    );
    assert!(
        matches!(started, Ok(None)),
        "the start whose lookup stalled wasn't timed out"
    );
    // The lookup ends 400 ms after it began, and the start given up on
    // isn't made then either.
    tokio::time::sleep(Duration::from_millis(900)).await;
    assert_eq!(
        GIVEN_UP.sent(),
        Vec::new(),
        "the start given up on was made"
    );
    assert_eq!(
        lines(&log),
        Vec::<String>::new(),
        "the hook given up on ran"
    );
}

/// A hook started through the gate, as every start of this binary is, in
/// `group`, that has started `TICKER`'s loop, which runs for as long as
/// `log` is there.
async fn a_hook_that_started_a_ticker(log: &Path, group: i32) -> tokio::process::Child {
    fs::write(log, "").unwrap();
    let mut command = tokio::process::Command::new("sh");
    command
        .args([
            "-c",
            &format!("{TICKER}echo ready >> \"$1\"\nwait"),
            "sh",
            &log.display().to_string(),
        ])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true)
        .process_group(group);
    let child = spawn_gate::hold_blocking(move || command.spawn())
        .await
        .unwrap()
        .unwrap();
    logged(log, "ready").await;
    child
}

/// A start handed over after the call gave up on it is killed with its
/// group: by then the hook may have started something, which `kill_on_drop`,
/// reaching the hook alone, would leave running.
#[tokio::test]
async fn a_start_handed_over_too_late_is_killed_with_what_it_started() {
    let _beside = beside_others().await;
    let scratch = TempDir::new().unwrap();
    let log = scratch.path().join("log");
    let guarded = guarded();
    let group = group_of(&guarded);
    let child = a_hook_that_started_a_ticker(&log, group).await;
    let (to, given_up) = tokio::sync::oneshot::channel();
    drop(given_up);
    hand_over(Ok(child), guarded, Pid::from_raw(group), to, &Stop::REAL);
    assert!(
        ticks_stop(&log).await,
        "what the hook started is still running"
    );
}

/// A start handed over in time to a call that is dropped before it takes
/// it, as the call's own future is dropped, is killed with its group too.
#[tokio::test]
async fn a_start_handed_over_to_a_call_dropped_before_it_took_it_is_killed_with_what_it_started() {
    let _beside = beside_others().await;
    let scratch = TempDir::new().unwrap();
    let log = scratch.path().join("log");
    let guarded = guarded();
    let group = group_of(&guarded);
    let child = a_hook_that_started_a_ticker(&log, group).await;
    let (to, taken) = tokio::sync::oneshot::channel();
    hand_over(Ok(child), guarded, Pid::from_raw(group), to, &Stop::REAL);
    drop(taken);
    assert!(
        ticks_stop(&log).await,
        "what the hook started is still running"
    );
}

/// A start the runtime shut down before it ran can't start, rather than
/// being timed out: it never waited for the gate.
#[test]
fn a_start_the_runtime_shut_down_before_it_ran_cannot_start() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap();
    let handle = runtime.handle().clone();
    drop(runtime);
    let command = tokio::process::Command::new("true");
    let guarded = guarded();
    let group = Pid::from_raw(group_of(&guarded));
    let started = handle.block_on(start(
        move || Ok(command),
        Duration::from_secs(5),
        guarded,
        group,
        &Stop::REAL,
    ));
    assert!(started.is_err(), "the start was not refused");
}

/// A guard the runtime shut down before its start ran can't start, rather
/// than being timed out: it never waited for the gate.
#[test]
fn a_guard_the_runtime_shut_down_before_it_ran_cannot_start() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap();
    let handle = runtime.handle().clone();
    drop(runtime);
    let started = handle.block_on(guard(
        |held| lifeline_guard().spawn(held, Duration::from_secs(5)),
        Duration::from_secs(5),
    ));
    assert!(started.is_err(), "the guard's start was not refused");
}

/// A guard whose start ends after the call gave up on it, as one whose
/// `exec` stalled does, is killed and reaped in the gate.
#[tokio::test]
async fn a_guard_handed_over_too_late_is_killed() {
    let _beside = beside_others().await;
    let scratch = TempDir::new().unwrap();
    let pid = scratch.path().join("guard");
    let late = a_guard_that_writes_its_pid(&pid, "exec sleep 30");
    let starting = spawn_gate::hold_with(|held| late.spawn(held, Duration::from_secs(5)));
    let group = the_pid_in(&pid).await;
    let (to, given_up) = tokio::sync::oneshot::channel();
    drop(given_up);
    hand_over_guard(starting, to);
    assert!(guard_gone(group).await, "the late guard is left");
}

/// The call waits for the gate to let go of the hook's pipes for at most its
/// gate limit too: here a stalled start holds the gate from before the hook
/// ends until well after the limit, and the call returns with the hook's
/// outcome all the same. (The wait for the call leaves room for the gate
/// that other tests of this binary hold a while, at the hook's start, and for
/// a busy machine: twice the two limits; the stall outlasts it.)
#[tokio::test]
async fn the_call_waits_to_let_go_of_the_pipes_no_longer_than_its_limit() {
    let _alone = alone().await;
    let scratch = TempDir::new().unwrap();
    let log = scratch.path().join("log");
    let go = scratch.path().join("log.go");
    let runner = runner()
        .with_timeout(Duration::from_secs(10))
        .with_gate_limit(Duration::from_secs(2));
    let entry = sh(
        r#"echo started >> "$1"; while [ ! -e "$1.go" ]; do sleep 0.01; done"#,
        &log,
    );
    let context = context();
    let redactor = Redactor::default();
    let stall = async {
        logged(&log, "started").await;
        let stalled = testkit::inheritable::stalled_start(Duration::from_secs(12));
        fs::write(&go, "").unwrap();
        stalled
    };
    let (outcome, (release, stalled)) = tokio::join!(
        within(
            Duration::from_secs(8),
            runner.run(&entry, &context, &redactor)
        ),
        stall
    );
    let _ = release.send(());
    stalled.join().unwrap();
    assert_eq!(outcome.status, HookStatus::Succeeded);
}

/// What `read_capped` keeps of `input` when it keeps at most `keep` bytes,
/// whether it marks the stream cut, and how much of `input` it left unread.
async fn read_capped_from(mut input: &[u8], keep: usize) -> (Vec<u8>, bool, usize) {
    let mut kept = Vec::new();
    let mut truncated = false;
    read_capped(&mut input, &mut kept, keep, &mut truncated)
        .await
        .unwrap();
    (kept, truncated, input.len())
}

/// A stream that just fills the cap lost nothing, whatever the reads it came
/// in: the last of them ends exactly at the cap.
#[tokio::test]
async fn a_stream_that_just_fills_the_cap_is_kept_whole_and_not_marked_cut() {
    let keep = 2 * READ_CHUNK + 5;
    let (kept, truncated, _) = read_capped_from(&vec![b'a'; keep], keep).await;
    assert_eq!(kept.len(), keep);
    assert!(!truncated);
}

/// A read that crosses the cap keeps what is under it, drops the rest and
/// marks the stream cut.
#[tokio::test]
async fn a_read_that_crosses_the_cap_keeps_what_is_under_it_and_marks_the_stream_cut() {
    let (kept, truncated, unread) = read_capped_from(b"abcdefghijk", 10).await;
    assert_eq!(kept, b"abcdefghij");
    assert!(truncated);
    assert_eq!(unread, 0);
}

/// What comes after the cap is full is read to the end and dropped, so the
/// writer is never blocked, and the stream is marked cut.
#[tokio::test]
async fn what_comes_after_the_cap_is_full_is_read_and_dropped() {
    let (kept, truncated, unread) = read_capped_from(&vec![b'a'; 3 * READ_CHUNK + 7], 10).await;
    assert_eq!(kept, [b'a'; 10]);
    assert!(truncated);
    assert_eq!(unread, 0);
}

/// Of each stream a hook writes, the cap is what is kept, and a stream is
/// marked cut only when it lost something: one of exactly the cap is whole,
/// and one byte more is cut.
#[tokio::test]
async fn the_output_of_a_hook_of_exactly_the_cap_is_whole_and_one_byte_more_is_cut() {
    let _beside = beside_others().await;
    let scratch = TempDir::new().unwrap();
    let log = scratch.path().join("log");
    let runner = runner().with_timeout(Duration::from_secs(30));
    for (written, cut) in [
        (MAX_HOOK_OUTPUT_BYTES, false),
        (MAX_HOOK_OUTPUT_BYTES + 1, true),
    ] {
        let entry = sh(
            &format!("printf '%{written}s' ''\nprintf '%{written}s' '' >&2"),
            &log,
        );
        let outcome = within(
            Duration::from_secs(25),
            runner.run(&entry, &context(), &Redactor::default()),
        )
        .await;
        assert_eq!(outcome.status, HookStatus::Succeeded);
        for (name, stream) in [("stdout", &outcome.stdout), ("stderr", &outcome.stderr)] {
            assert_eq!(
                stream.text.len(),
                MAX_HOOK_OUTPUT_BYTES,
                "{name} of {written} bytes"
            );
            assert_eq!(stream.truncated, cut, "{name} of {written} bytes");
        }
    }
}

/// Output is masked from where it begins a secret, cut at the cap or not:
/// what was read doesn't say who stopped it (I4, #232). An end that begins
/// no secret is kept, and `truncated` is the cap's alone.
#[test]
fn output_is_masked_where_it_ends_like_a_secret_begins_whoever_cut_it() {
    let redactor =
        domain::secrets::Redactor::new(&[domain::secrets::SecretValue::new("hunter2-demo")]);
    let captured = crate::Captured::default();
    for truncated in [false, true] {
        let masked = captured.stream(b"done h", truncated, &redactor);
        assert_eq!(masked.text, "done ***");
        assert_eq!(masked.truncated, truncated);
        assert_eq!(
            captured.stream(b"done x", truncated, &redactor).text,
            "done x"
        );
    }
}

/// Output that quotes a TOML file shows a secret written there with TOML's
/// escapes (`\u0007`, `\e`): it is masked whole, and from where the secret
/// begins when the output ends inside an escape (I4, #839).
#[test]
fn output_that_quotes_a_toml_file_is_masked_where_it_escapes_a_secret() {
    let redactor =
        domain::secrets::Redactor::new(&[domain::secrets::SecretValue::new("CANARY\u{7}bell")]);
    let captured = crate::Captured::default();
    for truncated in [false, true] {
        let masked = captured.stream(b"password = \"CANARY\\u0007bell\"\n", truncated, &redactor);
        assert_eq!(masked.text, "password = \"***\"\n");
        let masked = captured.stream(b"password = \"CANARY\\u00", truncated, &redactor);
        assert_eq!(masked.text, "password = \"***");
    }
}

/// The secret one write was carrying when the read of a pipe stopped. A
/// write larger than the pipe takes at once reaches the reader in parts, and
/// the kernel picks where: the hooks below write the start of the secret and
/// leave the rest unsaid, which is where such a split leaves the reader.
const SPLIT_SECRET: &str = "hunter2-canary";

/// The redactor of a run whose secret is [`SPLIT_SECRET`].
fn split_secret() -> Redactor {
    Redactor::new([&SecretValue::new(SPLIT_SECRET)])
}

/// A hook that ends while a process it started holds its pipes open is read
/// for the grace and then left: what was read can end partway through a
/// secret, and it is masked as a cut text (I4).
#[tokio::test]
async fn output_a_descendant_holds_open_past_the_grace_is_masked_as_cut() {
    let _beside = beside_others().await;
    let scratch = TempDir::new().unwrap();
    let log = scratch.path().join("log");
    let runner = runner().with_timeout(Duration::from_secs(10));
    let entry = sh(
        concat!(
            "sleep 300 &\n",
            r#"echo "pid $!" >> "$1""#,
            "\nprintf 'said hunter2-'; printf 'said hunter2-' >&2\nexit 0"
        ),
        &log,
    );
    let outcome = within(
        Duration::from_secs(8),
        runner.run(&entry, &context(), &split_secret()),
    )
    .await;
    let _reaper = Reaper(pid_in(&lines(&log)));
    assert_eq!(outcome.status, HookStatus::Succeeded);
    assert_eq!(outcome.stdout.text, "said ***");
    assert_eq!(outcome.stderr.text, "said ***");
}

/// A hook stopped at its timeout is read no further: what was read can end
/// partway through a secret, and it is masked as a cut text (I4). A hook
/// that a loaded machine hasn't let write before the timeout proves nothing,
/// so a run with a stream still empty is tried again.
#[tokio::test]
async fn output_of_a_hook_stopped_at_its_timeout_is_masked_as_cut() {
    let _beside = beside_others().await;
    let scratch = TempDir::new().unwrap();
    let entry = sh(
        "printf 'said hunter2-'; printf 'said hunter2-' >&2\nexec sleep 60",
        &scratch.path().join("log"),
    );
    let runner = runner().with_timeout(Duration::from_secs(1));
    for _ in 0..3 {
        let outcome = within(
            ENDS_ON_TERM,
            runner.run(&entry, &context(), &split_secret()),
        )
        .await;
        assert_eq!(outcome.status, HookStatus::TimedOut);
        let texts = [&outcome.stdout.text, &outcome.stderr.text];
        for text in texts {
            assert!(
                text.is_empty() || text == "said ***",
                "the start of the secret is in {text:?}"
            );
        }
        if texts.iter().all(|text| !text.is_empty()) {
            return;
        }
    }
    panic!("the hook's output was never read before its timeout");
}

/// A hook can cut its own output short: it stops partway through a secret
/// and exits on its own, with no timeout, no failed read and no newline at
/// the end, as one that a signal Ladderback didn't send ended. What was read
/// is masked as a cut text all the same, whoever stopped the stream, and
/// nothing of the secret shows, though the hook failed (I4, #232). Output
/// that ends nowhere near a secret is kept as it was said.
#[tokio::test]
async fn output_a_hook_cut_short_itself_leaves_nothing_of_a_secret() {
    let _beside = beside_others().await;
    let scratch = TempDir::new().unwrap();
    let runner = runner().with_timeout(Duration::from_secs(10));
    let plain = sh(
        "printf 'said hello\\n'; printf 'said hello' >&2",
        &scratch.path().join("plain"),
    );
    let outcome = within(
        Duration::from_secs(5),
        runner.run(&plain, &context(), &split_secret()),
    )
    .await;
    assert_eq!(outcome.status, HookStatus::Succeeded);
    assert_eq!(outcome.stdout.text, "said hello\n");
    assert_eq!(outcome.stderr.text, "said hello");
    let cut = sh(
        "printf 'said hunter2-'; printf 'said hunter2-' >&2\nexit 3",
        &scratch.path().join("cut"),
    );
    let outcome = within(
        Duration::from_secs(5),
        runner.run(&cut, &context(), &split_secret()),
    )
    .await;
    assert_eq!(outcome.status, HookStatus::Failed { exit_code: Some(3) });
    assert_eq!(outcome.stdout.text, "said ***");
    assert_eq!(outcome.stderr.text, "said ***");
}

/// A runner given an environment starts its hooks with the allow-list of it
/// and nothing else, and names the credentials of the proxy URLs it keeps
/// as its environment's secrets: a hook that prints them has them masked by
/// a redactor of those (§10.2, I4).
#[tokio::test]
async fn the_proxy_credentials_a_hook_is_given_are_masked_by_its_environment_secrets() {
    let _beside = beside_others().await;
    use std::ffi::OsString;
    let scratch = TempDir::new().unwrap();
    let path = std::env::var_os("PATH").unwrap_or_default();
    let runner = runner()
        .with_timeout(Duration::from_secs(10))
        .with_environment([
            (OsString::from("PATH"), path),
            (
                OsString::from("https_proxy"),
                OsString::from("http://demo:canary-proxy@proxy.demo:3128"),
            ),
            (
                OsString::from("DEMO_URL"),
                OsString::from("http://demo:not-kept@demo.example"),
            ),
        ]);
    let entry = sh(
        r#"printf '%s|%s\n' "$https_proxy" "${DEMO_URL-unset}""#,
        &scratch.path().join("log"),
    );
    let redactor = Redactor::new(&runner.environment_secrets());
    let outcome = within(
        Duration::from_secs(5),
        runner.run(&entry, &context(), &redactor),
    )
    .await;
    assert_eq!(outcome.status, HookStatus::Succeeded);
    assert_eq!(outcome.stdout.text, "http://***@proxy.demo:3128|unset\n");
}

/// The proxy variables are looked at for credentials because a hook is
/// given them.
#[test]
fn every_variable_looked_at_for_proxy_credentials_is_one_a_hook_keeps() {
    for name in domain::secrets::PROXY_URL_VARIABLES {
        assert!(crate::KEPT.contains(&name), "{name}");
    }
}

/// The agent's priority, always `priority`.
fn at(priority: Priority) -> CurrentPriority {
    Arc::new(move || Box::pin(async move { priority }))
}

fn seven() -> Priority {
    Priority::Nice(Nice::new(7).unwrap())
}

/// A port whose start puts `/usr/bin/env LOWERED=yes` before the command,
/// so a hook can say it was started through it, and that records each
/// lowering it was asked to start with. Its `lower` takes `slow_lower`,
/// as a port held up by the spawn gate would, and its start `slow_start`.
#[derive(Default)]
struct Prefixing {
    asked: Mutex<Vec<Lowering>>,
    slow_lower: Duration,
    slow_start: Duration,
}

impl ProcessPriority for Prefixing {
    fn lower(&self, _: u32, _: Lowering) -> Vec<PriorityRefusal> {
        std::thread::sleep(self.slow_lower);
        Vec::new()
    }

    fn start_lowered(&self, lowering: Lowering) -> LoweredStart {
        std::thread::sleep(self.slow_start);
        self.asked.lock().unwrap().push(lowering);
        LoweredStart {
            prefix: vec!["/usr/bin/env".to_owned(), "LOWERED=yes".to_owned()],
            refused: Vec::new(),
        }
    }
}

/// A hook starts at the agent's priority, as the backup it runs around
/// would: through the tools the port puts before it (decision 209).
#[tokio::test]
async fn a_hook_is_started_at_the_agents_priority() {
    let _beside = beside_others().await;
    let port = Arc::new(Prefixing::default());
    let runner = runner().with_priority(port.clone(), at(seven()));
    let entry = HookEntry::new("sh", ["-c", "echo $LOWERED"], OnFailure::Error).unwrap();
    let outcome = within(
        Duration::from_secs(5),
        runner.run(&entry, &context(), &Redactor::default()),
    )
    .await;
    assert_eq!(outcome.status, HookStatus::Succeeded);
    assert_eq!(outcome.stdout.text, "yes\n");
    assert_eq!(
        *port.asked.lock().unwrap(),
        [seven().lowering(BackgroundWork::Hook)]
    );
}

/// The nice the process running this test has, as `ps` says.
fn own_nice() -> i32 {
    let out = std::process::Command::new("ps")
        .args(["-o", "ni=", "-p", &std::process::id().to_string()])
        .output()
        .unwrap();
    String::from_utf8(out.stdout)
        .unwrap()
        .trim()
        .parse()
        .unwrap()
}

/// A port that starts a command with the system's `nice -n 7`.
struct NiceSeven;

impl ProcessPriority for NiceSeven {
    fn lower(&self, _: u32, _: Lowering) -> Vec<PriorityRefusal> {
        Vec::new()
    }

    fn start_lowered(&self, _: Lowering) -> LoweredStart {
        LoweredStart {
            prefix: ["/usr/bin/nice", "-n", "7"].map(str::to_owned).to_vec(),
            refused: Vec::new(),
        }
    }
}

/// A hook runs at its priority from its very first instruction, with no
/// wait: nothing it starts, and nothing it does, is left at the daemon's
/// (#2041).
#[tokio::test]
async fn a_hook_started_at_a_nice_reads_it_from_its_first_instruction() {
    let _beside = beside_others().await;
    if !Path::new("/usr/bin/nice").is_file() {
        testkit::skip!("/usr/bin/nice isn't installed here");
    }
    let runner = runner().with_priority(Arc::new(NiceSeven), at(seven()));
    let entry = HookEntry::new("sh", ["-c", "ps -o ni= -p $$"], OnFailure::Error).unwrap();
    let outcome = within(
        Duration::from_secs(5),
        runner.run(&entry, &context(), &Redactor::default()),
    )
    .await;
    assert_eq!(outcome.status, HookStatus::Succeeded);
    assert_eq!(
        outcome.stdout.text.trim(),
        (own_nice() + 7).min(19).to_string()
    );
}

/// A hook that fills its pipe is read from as soon as it starts: nothing
/// that lowers it, however slow, comes between its start and the reading
/// of its output, which would block it and run it into its timeout. A
/// lowering by its process ID through this port would take 3 s, past it.
#[tokio::test]
async fn a_hook_that_writes_a_mebibyte_ends_within_its_timeout() {
    let _beside = beside_others().await;
    let port = Arc::new(Prefixing {
        slow_lower: Duration::from_secs(3),
        ..Prefixing::default()
    });
    let runner = runner()
        .with_timeout(Duration::from_secs(2))
        .with_priority(port, at(Priority::Background));
    let entry = HookEntry::new(
        "sh",
        ["-c", "head -c 1048576 /dev/zero; sleep 0.1"],
        OnFailure::Error,
    )
    .unwrap();
    let started = Instant::now();
    let outcome = within(
        Duration::from_secs(10),
        runner.run(&entry, &context(), &Redactor::default()),
    )
    .await;
    assert_eq!(outcome.status, HookStatus::Succeeded);
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "the hook ended {:?} after it started",
        started.elapsed()
    );
}

fn hook_priority(port: Arc<dyn ProcessPriority>, current: CurrentPriority) -> HookPriority {
    HookPriority { port, current }
}

/// Where a tool isn't installed, the hook starts as it would have, and one
/// warning names each part it doesn't get.
#[tokio::test]
async fn a_hook_whose_tools_are_missing_runs_as_it_started_with_one_warning() {
    let _beside = beside_others().await;
    let port = Arc::new(FakeProcessPriority::refusing());
    let (prefix, refused) = within(
        Duration::from_secs(5),
        hook_priority(port.clone(), at(Priority::Background)).start(),
    )
    .await;
    assert_eq!(prefix, Vec::<String>::new());
    assert_eq!(
        said(&refused).as_deref(),
        Some(
            "a hook runs at the priority it started with where the system can't lower it \
             (nice: the tool isn't installed; I/O class: the tool isn't installed)"
        )
    );
    let runner = runner().with_priority(port, at(Priority::Background));
    let entry = HookEntry::new("sh", ["-c", "echo ran"], OnFailure::Error).unwrap();
    let outcome = within(
        Duration::from_secs(5),
        runner.run(&entry, &context(), &Redactor::default()),
    )
    .await;
    assert_eq!(outcome.status, HookStatus::Succeeded);
    assert_eq!(outcome.stdout.text, "ran\n");
    assert_eq!(
        parts_and_reasons(&outcome.priority_refused),
        [
            (PriorityPart::Processor, RefusalReason::ToolMissing),
            (PriorityPart::Disk, RefusalReason::ToolMissing),
        ]
    );
}

/// A hook the spawn gate kept from starting within its limit is timed out,
/// and never ran, so it ran at no priority: none of the parts the system
/// refused is a warning of its (#2064).
#[tokio::test]
async fn a_hook_the_gate_kept_from_starting_says_nothing_of_its_priority() {
    let _alone = alone().await;
    let limit = Duration::from_millis(300);
    let runner = runner()
        .with_timeout(Duration::from_secs(10))
        .with_gate_limit(limit)
        .with_priority(
            Arc::new(FakeProcessPriority::refusing()),
            at(Priority::Background),
        );
    let entry = HookEntry::new("sh", ["-c", "echo ran"], OnFailure::Error).unwrap();
    let (release, stalled) = testkit::inheritable::stalled_start(Duration::from_secs(5));
    let outcome = within(
        Duration::from_secs(3),
        runner.run(&entry, &context(), &Redactor::default()),
    )
    .await;
    let _ = release.send(());
    stalled.join().unwrap();
    assert_eq!(outcome.status, HookStatus::TimedOut);
    assert_eq!(outcome.priority_refused, []);
}

fn parts_and_reasons(refused: &[PriorityRefusal]) -> Vec<(PriorityPart, RefusalReason)> {
    refused.iter().map(|r| (r.part, r.reason)).collect()
}

/// Tools that don't answer in time refuse each part the lowering asks for,
/// and only those: a nice of the agent's own leaves the disk as it started,
/// and a nice of 0 asks for nothing.
#[test]
fn tools_that_dont_answer_refuse_only_the_parts_asked_for() {
    let nice = |n| Lowering {
        nice: Nice::new(n).unwrap(),
        disk: domain::planning::DiskPriority::AsStarted,
    };
    assert_eq!(
        parts_and_reasons(&unanswered(nice(7))),
        [(PriorityPart::Processor, RefusalReason::TimedOut)]
    );
    assert_eq!(unanswered(nice(0)), []);
}

#[tokio::test]
async fn a_hook_the_system_lowers_is_not_mentioned() {
    let _beside = beside_others().await;
    let started = within(
        Duration::from_secs(5),
        hook_priority(
            Arc::new(FakeProcessPriority::default()),
            at(Priority::Background),
        )
        .start(),
    )
    .await;
    assert_eq!(started, (Vec::new(), Vec::new()));
}

/// A configuration that never answers, on a file system that stalls,
/// leaves the hook in the background, the default, and doesn't hold it.
#[tokio::test]
async fn a_configuration_that_doesnt_answer_leaves_a_hook_in_the_background() {
    let _beside = beside_others().await;
    let port = Arc::new(Prefixing::default());
    let never: CurrentPriority = Arc::new(|| Box::pin(std::future::pending()));
    let runner = runner().with_priority(port.clone(), never);
    let entry = HookEntry::new("sh", ["-c", "echo $LOWERED"], OnFailure::Error).unwrap();
    // The lookup's limit, then the hook's own start, which may wait out
    // another test's 2 s hold of the process's spawn gate under `cargo test`.
    let outcome = within(
        PRIORITY_LOOKUP_LIMIT + Duration::from_secs(5),
        runner.run(&entry, &context(), &Redactor::default()),
    )
    .await;
    assert_eq!(outcome.status, HookStatus::Succeeded);
    assert_eq!(outcome.stdout.text, "yes\n");
    assert_eq!(
        *port.asked.lock().unwrap(),
        [Priority::Background.lowering(BackgroundWork::Hook)]
    );
}

/// Tools still being tried when a hook starts leave it as it would have
/// started, with a warning, rather than hold it.
#[tokio::test]
async fn tools_that_dont_answer_in_time_leave_a_hook_as_it_started() {
    let _beside = beside_others().await;
    let port = Arc::new(Prefixing {
        slow_start: PRIORITY_LOOKUP_LIMIT + Duration::from_secs(2),
        ..Prefixing::default()
    });
    let (prefix, refused) = within(
        PRIORITY_LOOKUP_LIMIT + Duration::from_secs(1),
        hook_priority(port, at(Priority::Background)).start(),
    )
    .await;
    assert_eq!(prefix, Vec::<String>::new());
    let disk =
        (!cfg!(target_os = "macos")).then_some((PriorityPart::Disk, RefusalReason::TimedOut));
    assert_eq!(
        parts_and_reasons(&refused),
        [(PriorityPart::Processor, RefusalReason::TimedOut)]
            .into_iter()
            .chain(disk)
            .collect::<Vec<_>>()
    );
}

/// A program that isn't there is a hook that wasn't started, as without
/// the tools, not a tool that failed to run it.
#[tokio::test]
async fn a_hook_started_lowered_whose_program_isnt_there_is_not_started() {
    let _beside = beside_others().await;
    let runner = runner().with_priority(Arc::new(Prefixing::default()), at(Priority::Background));
    for program in ["/nonexistent/demo-hook", "ladderback-no-such-demo-hook"] {
        let entry = HookEntry::new(program, Vec::<String>::new(), OnFailure::Error).unwrap();
        let outcome = within(
            Duration::from_secs(5),
            runner.run(&entry, &context(), &Redactor::default()),
        )
        .await;
        assert!(
            matches!(
                outcome.status,
                HookStatus::NotStarted { ref detail } if detail.contains("No such file or directory")
            ),
            "{program}: {:?}",
            outcome.status
        );
    }
}

/// A bare name is looked up on the `PATH` the hook gets, not the daemon's.
#[tokio::test]
async fn a_hook_started_lowered_is_found_on_its_own_path() {
    let _beside = beside_others().await;
    let dir = TempDir::new().unwrap();
    let hook = dir.path().join("demo-hook");
    fs::write(&hook, "#!/bin/sh\necho found $LOWERED\n").unwrap();
    fs::set_permissions(&hook, fs::Permissions::from_mode(0o700)).unwrap();
    let runner = runner()
        .with_environment([
            ("HOME", "/home/demo".into()),
            ("PATH", dir.path().as_os_str().to_owned()),
        ])
        .with_priority(Arc::new(Prefixing::default()), at(Priority::Background));
    let entry = HookEntry::new("demo-hook", Vec::<String>::new(), OnFailure::Error).unwrap();
    let outcome = within(
        Duration::from_secs(5),
        runner.run(&entry, &context(), &Redactor::default()),
    )
    .await;
    assert_eq!(outcome.status, HookStatus::Succeeded);
    assert_eq!(outcome.stdout.text, "found yes\n");
}

/// With no `PATH` in the hook's environment, a bare name is looked for
/// where libc's `execvp` looks, `/bin:/usr/bin`, not on the daemon's own
/// `PATH`.
#[tokio::test]
async fn a_hook_started_lowered_without_a_path_is_found_where_libc_looks() {
    let _beside = beside_others().await;
    let runner = runner()
        .with_environment([("HOME", "/home/demo")])
        .with_priority(Arc::new(Prefixing::default()), at(Priority::Background));
    let entry = HookEntry::new("sh", ["-c", "echo found $LOWERED"], OnFailure::Error).unwrap();
    let outcome = within(
        Duration::from_secs(5),
        runner.run(&entry, &context(), &Redactor::default()),
    )
    .await;
    assert_eq!(outcome.status, HookStatus::Succeeded);
    assert_eq!(outcome.stdout.text, "found yes\n");
}

/// A file with `mode`, in `dir`.
fn file(dir: &Path, name: &str, mode: u32) -> PathBuf {
    let path = dir.join(name);
    fs::write(&path, "#!/bin/sh\n").unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(mode)).unwrap();
    path
}

/// A bare name is the first executable file of that name on the path; a
/// folder, or a file that can't be run, is passed over.
#[test]
fn a_bare_name_is_the_first_executable_file_on_the_path() {
    let (first, second, third) = (
        TempDir::new().unwrap(),
        TempDir::new().unwrap(),
        TempDir::new().unwrap(),
    );
    fs::create_dir(first.path().join("demo-hook")).unwrap();
    file(second.path(), "demo-hook", 0o600);
    let found = file(third.path(), "demo-hook", 0o700);
    let path = std::env::join_paths([first.path(), second.path(), third.path()]).unwrap();
    assert_eq!(resolve("demo-hook", Some(&path)).unwrap(), found);
    let missing = resolve("ladderback-no-such-demo-hook", Some(&path)).unwrap_err();
    assert_eq!(missing.raw_os_error(), Some(Errno::ENOENT as i32));
    assert_eq!(
        resolve("demo-hook", None).unwrap_err().raw_os_error(),
        Some(Errno::ENOENT as i32)
    );
}

/// Without a path, a bare name is looked for in libc's default folders.
#[test]
fn a_bare_name_without_a_path_is_looked_for_where_libc_looks() {
    assert_eq!(resolve("sh", None).unwrap(), Path::new("/bin/sh"));
}

/// A name with a `/` is that file, which must be there and runnable.
#[test]
fn a_name_with_a_slash_is_that_file() {
    let dir = TempDir::new().unwrap();
    let runnable = file(dir.path(), "runnable", 0o700);
    let unrunnable = file(dir.path(), "unrunnable", 0o600);
    let path = std::env::join_paths([dir.path()]).unwrap();
    let name = |path: &Path| path.display().to_string();
    assert_eq!(resolve(&name(&runnable), Some(&path)).unwrap(), runnable);
    assert_eq!(
        resolve(&name(&unrunnable), Some(&path))
            .unwrap_err()
            .raw_os_error(),
        Some(Errno::EACCES as i32)
    );
    assert_eq!(
        resolve(&name(&dir.path().join("missing")), Some(&path))
            .unwrap_err()
            .raw_os_error(),
        Some(Errno::ENOENT as i32)
    );
    // A bare name is never looked for beside this process, only on the
    // path.
    assert_eq!(
        resolve("runnable", None).unwrap_err().raw_os_error(),
        Some(Errno::ENOENT as i32)
    );
}
