//! The guard program, run as this crate's `lifeline-guard` binary with a
//! lifeline of the test's own: when it stops its group, and when it refuses
//! to run (§16, decision 219).
#![cfg(unix)]

use std::io::{Read, Write};
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

use nix::sys::signal::{Signal, kill, killpg};
use nix::unistd::Pid;

const GUARD: &str = env!("CARGO_BIN_EXE_lifeline-guard");

/// What a guard says once it is ready.
const READY: &[u8] = b"ladderback-guard v1 ready\n";

/// How long a test gives what it waits for beyond what it expects: slack
/// for a loaded machine.
const SLACK: Duration = Duration::from_secs(2);

/// A guard of this process's, ready, with grace `grace_ms`, and its
/// lifeline.
fn guard(grace_ms: u64) -> (Child, ChildStdin) {
    let mut guard = start(&[
        "--v1",
        "--starter",
        &std::process::id().to_string(),
        "--grace-ms",
        &grace_ms.to_string(),
    ]);
    assert_eq!(said(&mut guard), READY, "the guard says it is ready");
    let lifeline = guard.stdin.take().unwrap();
    (guard, lifeline)
}

/// The guard binary with `arguments`, leading a group of its own, its
/// lifeline and its stderr piped.
fn start(arguments: &[&str]) -> Child {
    let mut command = Command::new(GUARD);
    let _ = command
        .args(arguments)
        .process_group(0)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    spawn_gate::hold(|| command.spawn()).unwrap()
}

/// What `guard` says on its stderr: a ready line's length at most, or less
/// if it ends first.
fn said(guard: &mut Child) -> Vec<u8> {
    let mut said = Vec::new();
    let stderr = guard.stderr.take().unwrap();
    let _ = stderr
        .take(u64::try_from(READY.len()).unwrap())
        .read_to_end(&mut said)
        .unwrap();
    said
}

/// `sh -c script` in the group `group`, with the test's scratch folder as
/// `$1`.
fn member(group: u32, script: &str, scratch: &Path) -> Child {
    let mut command = Command::new("sh");
    let _ = command
        .args(["-c", script, "sh"])
        .arg(scratch)
        .process_group(i32::try_from(group).unwrap())
        .stdin(Stdio::null());
    spawn_gate::hold(|| command.spawn()).unwrap()
}

/// Lets go of `lifeline` through the gate, so no start in flight holds a
/// copy that would keep it open.
fn close(lifeline: ChildStdin) {
    spawn_gate::hold(|| drop(lifeline));
}

/// How `child` ended, waited for up to `within`: `None` if it still runs.
fn ended_within(child: &mut Child, within: Duration) -> Option<ExitStatus> {
    let since = Instant::now();
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            return Some(status);
        }
        if since.elapsed() > within {
            return None;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// The process ID a script wrote to `file`, waited for.
fn written_pid(file: &Path) -> i32 {
    let since = Instant::now();
    loop {
        if let Ok(pid) = std::fs::read_to_string(file)
            && pid.ends_with('\n')
        {
            return pid.trim().parse().unwrap();
        }
        assert!(
            since.elapsed() < SLACK * 5,
            "{} was never written",
            file.display()
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Whether the process `pid` is gone within `within`: not even a zombie.
fn gone_within(pid: i32, within: Duration) -> bool {
    let since = Instant::now();
    while kill(Pid::from_raw(pid), None).is_ok() {
        if since.elapsed() > within {
            return false;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    true
}

/// The end of the lifeline stops the guard's group: its members, and what
/// they started, within the grace and a little; the guard ends with them,
/// by SIGKILL.
#[test]
fn the_end_of_the_lifeline_stops_the_group_and_what_its_members_started() {
    let scratch = tempfile::tempdir().unwrap();
    let (mut guard, lifeline) = guard(500);
    let mut member = member(
        guard.id(),
        r#"sleep 600 & echo $! > "$1/grandchild"; wait"#,
        scratch.path(),
    );
    let grandchild = written_pid(&scratch.path().join("grandchild"));
    close(lifeline);
    let within = Duration::from_millis(500) + SLACK;
    assert!(
        ended_within(&mut member, within).is_some(),
        "the member outlived its guard's stop"
    );
    assert!(
        gone_within(grandchild, within),
        "what the member started outlived the stop"
    );
    let status = ended_within(&mut guard, within).expect("the guard ends with its group");
    assert_eq!(
        status.signal(),
        Some(9),
        "the guard ends by its group's SIGKILL: {status}"
    );
}

/// A member that outlives SIGTERM is sent it first and killed once the
/// grace has passed, not before.
#[test]
fn a_member_that_outlives_sigterm_is_killed_once_the_grace_has_passed() {
    let scratch = tempfile::tempdir().unwrap();
    let (watching, lifeline) = guard(1_000);
    let mut member = member(
        watching.id(),
        r#"trap 'echo term >> "$1/heard"' TERM; : > "$1/ready"; while :; do sleep 0.05; done"#,
        scratch.path(),
    );
    let since = Instant::now();
    while !scratch.path().join("ready").exists() {
        assert!(since.elapsed() < SLACK * 5, "the member never started");
        std::thread::sleep(Duration::from_millis(10));
    }
    let closed = Instant::now();
    close(lifeline);
    let status = ended_within(&mut member, Duration::from_millis(1_000) + SLACK)
        .expect("the member outlived the grace");
    assert!(
        closed.elapsed() >= Duration::from_millis(900),
        "the member was killed {:?} after the lifeline ended, before its grace",
        closed.elapsed()
    );
    assert_eq!(
        status.signal(),
        Some(9),
        "the member ends by SIGKILL: {status}"
    );
    let heard = std::fs::read_to_string(scratch.path().join("heard")).unwrap_or_default();
    assert_eq!(heard, "term\n", "the member was sent SIGTERM first");
}

/// With no grace, the group is killed at once, a member that outlives
/// SIGTERM too.
#[test]
fn with_no_grace_the_group_is_killed_at_once() {
    let scratch = tempfile::tempdir().unwrap();
    let (watching, lifeline) = guard(0);
    let mut member = member(
        watching.id(),
        r#"trap '' TERM; : > "$1/ready"; while :; do sleep 0.05; done"#,
        scratch.path(),
    );
    while !scratch.path().join("ready").exists() {
        std::thread::sleep(Duration::from_millis(10));
    }
    close(lifeline);
    assert!(
        ended_within(&mut member, Duration::from_millis(500)).is_some(),
        "a member that outlives SIGTERM was not killed at once"
    );
}

/// The release byte ends the guard with 0, and its group runs on.
#[test]
fn the_release_byte_ends_the_guard_and_signals_nothing() {
    let scratch = tempfile::tempdir().unwrap();
    let (mut guard, mut lifeline) = guard(0);
    let mut member = member(guard.id(), "exec sleep 600", scratch.path());
    lifeline.write_all(b"R").unwrap();
    close(lifeline);
    let status = ended_within(&mut guard, SLACK).expect("a released guard exits");
    assert_eq!(status.code(), Some(0), "{status}");
    assert!(
        ended_within(&mut member, Duration::from_millis(500)).is_none(),
        "a released guard stopped its group"
    );
    member.kill().unwrap();
    let _ = member.wait();
}

/// On Linux the guard is named so that `pkill ladderback` and `killall
/// ladderback`, which match the daemon by its name, leave it running.
#[cfg(target_os = "linux")]
#[test]
fn the_guard_is_named_so_that_pkill_ladderback_spares_it() {
    let (mut guard, mut lifeline) = guard(0);
    let name = std::fs::read_to_string(format!("/proc/{}/comm", guard.id())).unwrap();
    lifeline.write_all(b"R").unwrap();
    let _ = ended_within(&mut guard, SLACK);
    assert_eq!(name, "lb-lifeline\n");
}

/// Any byte but the release byte stops the group.
#[test]
fn any_other_byte_stops_the_group() {
    let scratch = tempfile::tempdir().unwrap();
    let (watching, mut lifeline) = guard(0);
    let mut member = member(watching.id(), "exec sleep 600", scratch.path());
    lifeline.write_all(b"x").unwrap();
    assert!(
        ended_within(&mut member, SLACK).is_some(),
        "a byte other than the release left the group running"
    );
    close(lifeline);
}

/// SIGTERM, SIGINT, SIGHUP and SIGQUIT sent to its group, as a starter's
/// stop or a terminal sends them, leave the guard watching.
#[test]
fn signals_to_its_group_leave_the_guard_watching() {
    let (mut guard, mut lifeline) = guard(0);
    let group = Pid::from_raw(i32::try_from(guard.id()).unwrap());
    for signal in [
        Signal::SIGTERM,
        Signal::SIGINT,
        Signal::SIGHUP,
        Signal::SIGQUIT,
    ] {
        killpg(group, signal).unwrap();
    }
    assert!(
        ended_within(&mut guard, Duration::from_millis(500)).is_none(),
        "a signal to its group ended the guard"
    );
    lifeline.write_all(b"R").unwrap();
    let status = ended_within(&mut guard, SLACK).expect("the guard is still watching");
    assert_eq!(status.code(), Some(0), "{status}");
}

/// Arguments that are not exactly a guard's are refused: exit 2, before it
/// says anything.
#[test]
fn arguments_other_than_a_guard_s_are_refused() {
    let pid = std::process::id().to_string();
    let refused: [&[&str]; 9] = [
        &[],
        &["--starter", &pid, "--grace-ms", "0"],
        &["--v2", "--starter", &pid, "--grace-ms", "0"],
        &["--v1", "--parent", &pid, "--grace-ms", "0"],
        &["--v1", "--starter", &pid, "--grace", "0"],
        &["--v1", "--starter", "me", "--grace-ms", "0"],
        &["--v1", "--starter", &pid, "--grace-ms", "-1"],
        &["--v1", "--starter", &pid, "--grace-ms", "60001"],
        &["--v1", "--starter", &pid, "--grace-ms", "0", "--more"],
    ];
    for arguments in refused {
        let mut guard = start(arguments);
        let status = guard.wait().unwrap();
        assert_eq!(status.code(), Some(2), "{arguments:?}: {status}");
        assert_eq!(said(&mut guard), b"", "{arguments:?}");
    }
    let (mut guard, mut lifeline) = guard(60_000);
    lifeline.write_all(b"R").unwrap();
    let status = ended_within(&mut guard, SLACK).expect("a minute's grace is a guard's");
    assert_eq!(status.code(), Some(0), "{status}");
}

/// A guard that doesn't lead its own group refuses to run, and signals
/// nothing: the group it is in is its caller's.
#[test]
fn a_guard_that_leads_no_group_refuses_and_signals_nothing() {
    let scratch = tempfile::tempdir().unwrap();
    let mut caller = Command::new("sh");
    let _ = caller
        .args([
            "-c",
            r#"sleep 600 & echo $! > "$1/sibling"; "$2" --v1 --starter $$ --grace-ms 0 < /dev/null; echo $? > "$1/code"; wait"#,
            "sh",
        ])
        .arg(scratch.path())
        .arg(GUARD)
        .process_group(0)
        // Its `sleep` holds none of the test's output, so a failing test
        // isn't kept waiting for it.
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let mut caller = spawn_gate::hold(|| caller.spawn()).unwrap();
    let sibling = written_pid(&scratch.path().join("sibling"));
    let code = scratch.path().join("code");
    let since = Instant::now();
    let code = loop {
        if let Ok(code) = std::fs::read_to_string(&code)
            && code.ends_with('\n')
        {
            break Some(code);
        }
        if since.elapsed() > SLACK * 5 {
            break None;
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    let alive = !gone_within(sibling, Duration::from_millis(300));
    // Stopped before any check, so a failed one leaves nothing running.
    let _ = killpg(
        Pid::from_raw(i32::try_from(caller.id()).unwrap()),
        Signal::SIGKILL,
    );
    let _ = caller.wait();
    assert_eq!(code.as_deref(), Some("2\n"), "the guard's exit");
    assert!(alive, "a guard that leads no group signaled its caller's");
}

/// A guard whose parent is not the starter it was named stops its group,
/// itself alone so far, at once, and never says it is ready.
#[test]
fn a_guard_whose_parent_is_not_its_starter_stops_at_once() {
    let mut guard = start(&["--v1", "--starter", "1", "--grace-ms", "0"]);
    let status = ended_within(&mut guard, SLACK).expect("the guard stops at once");
    assert_eq!(status.signal(), Some(9), "{status}");
    assert_eq!(said(&mut guard), b"");
}

/// The starter's death stops the group even while another process holds
/// the lifeline open, as a start forked by another thread does until its
/// `exec` (decision 58): the guard sees its parent change. The starter is
/// this test binary, run again: it starts the guard, a member, and a
/// `sleep` that holds a copy of the lifeline, and is then killed.
#[test]
fn a_dead_starter_is_noticed_while_another_process_holds_the_lifeline() {
    const NAME: &str = "a_dead_starter_is_noticed_while_another_process_holds_the_lifeline";
    const STARTER: &str = "LIFELINE_TEST_STARTER";
    if let Some(scratch) = std::env::var_os(STARTER) {
        starter(Path::new(&scratch));
        return;
    }
    let scratch = tempfile::tempdir().unwrap();
    let mut command = Command::new(std::env::current_exe().unwrap());
    let _ = command
        .args(["--exact", NAME, "--nocapture"])
        .env(STARTER, scratch.path())
        .stdout(Stdio::null());
    let mut starter = spawn_gate::hold(|| command.spawn()).unwrap();
    let member = written_pid(&scratch.path().join("member"));
    let holder = written_pid(&scratch.path().join("holder"));
    starter.kill().unwrap();
    let _ = starter.wait();
    let stopped = gone_within(member, Duration::from_millis(250) + SLACK);
    let held = !gone_within(holder, Duration::ZERO);
    let _ = kill(Pid::from_raw(holder), Signal::SIGKILL);
    assert!(held, "the lifeline's copy was not held to the end");
    assert!(
        stopped,
        "the guard outlived its starter while another process held its lifeline"
    );
}

/// The starter of [`a_dead_starter_is_noticed_while_another_process_holds_the_lifeline`]:
/// a guard, a member, and a `sleep` holding a copy of the lifeline, named in
/// `scratch`; then it waits to be killed.
#[expect(
    clippy::zombie_processes,
    reason = "the starter is killed while its children run"
)]
fn starter(scratch: &Path) {
    let (guard, lifeline) = guard(0);
    let member = member(guard.id(), "exec sleep 600", scratch);
    let mut holder = Command::new("sleep");
    let copy = std::os::fd::AsFd::as_fd(&lifeline)
        .try_clone_to_owned()
        .unwrap();
    let _ = holder.arg("600").stdin(Stdio::from(copy)).process_group(0);
    let holder = spawn_gate::hold(|| holder.spawn()).unwrap();
    std::fs::write(scratch.join("holder"), format!("{}\n", holder.id())).unwrap();
    std::fs::write(scratch.join("member"), format!("{}\n", member.id())).unwrap();
    std::thread::sleep(Duration::from_secs(600));
}
