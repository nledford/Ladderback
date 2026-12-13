//! The starter's side: a guard started under the gate and waited for, a
//! child put in its group, and what letting go of it does (§16, decision
//! 219).
#![cfg(unix)]

use std::ffi::OsString;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use lifeline::{Guard, Guarded, Starting};
use nix::errno::Errno;
use nix::sys::signal::{Signal, kill};
use nix::unistd::{Pid, getpgid};

/// How long a test gives what it waits for beyond what it expects: slack
/// for a loaded machine.
const SLACK: Duration = Duration::from_secs(2);

/// This crate's guard binary.
fn guard() -> Guard {
    Guard::new(env!("CARGO_BIN_EXE_lifeline-guard"), Vec::<OsString>::new())
}

/// `guard` started under the gate, with `grace`.
fn spawned(guard: &Guard, grace: Duration) -> std::io::Result<Starting> {
    spawn_gate::hold_with(|held| guard.spawn(held, grace))
}

/// A guard of this crate's, ready.
fn guarded() -> Guarded {
    spawned(&guard(), Duration::ZERO)
        .unwrap()
        .ready(SLACK * 5)
        .unwrap()
}

/// `sh -c script` in `guarded`'s group, with `scratch` as `$1`.
fn member(guarded: &Guarded, script: &str, scratch: &Path) -> Child {
    let mut command = Command::new("sh");
    let _ = command
        .args(["-c", script, "sh"])
        .arg(scratch)
        .process_group(i32::try_from(guarded.group()).unwrap())
        .stdin(Stdio::null());
    spawn_gate::hold(|| command.spawn()).unwrap()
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

/// Whether `check` holds within `within`.
fn within(within: Duration, mut check: impl FnMut() -> bool) -> bool {
    let since = Instant::now();
    while !check() {
        if since.elapsed() > within {
            return false;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    true
}

/// Whether the process `pid` has been reaped: not even a zombie is left.
/// Asked without reaping it, so only the reaper can have.
fn reaped(pid: i32) -> bool {
    kill(Pid::from_raw(pid), None) == Err(Errno::ESRCH)
}

/// A child started into the guard's group is in it, and dropping the
/// `Guarded` kills the group, what the child started included, and has the
/// guard reaped without waiting for it.
#[test]
fn dropping_the_guarded_kills_its_group_and_has_the_guard_reaped() {
    let scratch = tempfile::tempdir().unwrap();
    let guarded = guarded();
    let group = i32::try_from(guarded.group()).unwrap();
    let mut child = member(
        &guarded,
        r#"sleep 600 & echo $! > "$1/grandchild"; wait"#,
        scratch.path(),
    );
    let grandchild = written_pid(&scratch.path().join("grandchild"));
    let pid = Pid::from_raw(i32::try_from(child.id()).unwrap());
    assert_eq!(
        getpgid(Some(pid)),
        Ok(Pid::from_raw(group)),
        "the child is in the guard's group"
    );
    drop(guarded);
    assert!(
        within(SLACK, || child.try_wait().unwrap().is_some()),
        "the child outlived its Guarded"
    );
    assert!(
        within(SLACK, || kill(Pid::from_raw(grandchild), None).is_err()),
        "what the child started outlived its Guarded"
    );
    assert!(
        within(SLACK, || reaped(group)),
        "the guard was never reaped"
    );
}

/// Dropping the `Guarded` kills its group at once, whatever grace its
/// guard has: a member that outlives SIGTERM doesn't wait for it.
#[test]
fn dropping_the_guarded_kills_its_group_whatever_the_grace() {
    let scratch = tempfile::tempdir().unwrap();
    let guarded = spawned(&guard(), Duration::from_secs(30))
        .unwrap()
        .ready(SLACK * 5)
        .unwrap();
    let mut child = member(
        &guarded,
        r#"trap '' TERM; : > "$1/ready"; while :; do sleep 0.05; done"#,
        scratch.path(),
    );
    assert!(
        within(SLACK * 5, || scratch.path().join("ready").exists()),
        "the member never started"
    );
    drop(guarded);
    assert!(
        within(SLACK, || child.try_wait().unwrap().is_some()),
        "the member waited for its guard's grace"
    );
}

/// A released guard exits and is reaped, and its group runs on.
#[test]
fn a_released_guard_is_reaped_and_its_group_runs_on() {
    let scratch = tempfile::tempdir().unwrap();
    let guarded = guarded();
    let group = i32::try_from(guarded.group()).unwrap();
    let mut child = member(&guarded, "exec sleep 600", scratch.path());
    guarded.release();
    assert!(
        within(SLACK, || reaped(group)),
        "the released guard was never reaped"
    );
    let ran_on = !within(Duration::from_millis(500), || {
        child.try_wait().unwrap().is_some()
    });
    child.kill().unwrap();
    let _ = child.wait();
    assert!(ran_on, "releasing the guard stopped its group");
}

/// Releasing a guard that was killed alone, whose lifeline no one reads
/// any more, still has it reaped.
#[test]
fn releasing_a_guard_killed_alone_has_it_reaped() {
    let guarded = guarded();
    let group = i32::try_from(guarded.group()).unwrap();
    kill(Pid::from_raw(group), Signal::SIGKILL).unwrap();
    std::thread::sleep(Duration::from_millis(100));
    guarded.release();
    assert!(
        within(SLACK, || reaped(group)),
        "the guard was never reaped"
    );
}

/// The guard starts with an empty environment, none of the starter's
/// (I4), and with a guard's arguments after the ones it was made with.
#[test]
fn the_guard_starts_with_no_environment_and_a_guard_s_arguments() {
    let scratch = tempfile::tempdir().unwrap();
    let script = format!(
        r#"env > '{0}/env'; echo "$@" > '{0}/arguments'; printf 'ladderback-guard v1 ready\n' >&2; exec 2>&-; exec cat > /dev/null"#,
        scratch.path().display()
    );
    let stand_in = Guard::new("sh", ["-c", script.as_str(), "sh", "first"]);
    let guarded = spawned(&stand_in, Duration::from_millis(1_500))
        .unwrap()
        .ready(SLACK * 5)
        .unwrap();
    let arguments = std::fs::read_to_string(scratch.path().join("arguments")).unwrap();
    assert_eq!(
        arguments,
        format!(
            "first --v1 --starter {} --grace-ms 1500\n",
            std::process::id()
        )
    );
    let environment = std::fs::read_to_string(scratch.path().join("env")).unwrap();
    // What `sh` sets for itself.
    let own = ["PWD", "SHLVL", "_", "OLDPWD"];
    for (name, _) in std::env::vars_os() {
        let name = name.to_string_lossy();
        if own.contains(&name.as_ref()) {
            continue;
        }
        assert!(
            !environment
                .lines()
                .any(|line| line.starts_with(&format!("{name}="))),
            "the guard was given {name}: {environment}"
        );
    }
    drop(guarded);
}

/// A program that isn't a guard fails its start, whether it ends, says
/// too much or something else, or says nothing in time, and is killed
/// and reaped.
#[test]
fn a_program_that_is_not_a_guard_fails_its_start_and_is_reaped() {
    use std::io::ErrorKind::{InvalidData, TimedOut, UnexpectedEof};

    let scratch = tempfile::tempdir().unwrap();
    let cases = [
        ("exit 2", UnexpectedEof),
        ("head -c 5000 /dev/zero >&2; exec sleep 600", InvalidData),
        (
            "printf 'ladderback-guard v2 ready\\n' >&2; exec sleep 600",
            InvalidData,
        ),
        // The ready line, and then more: a guard says nothing after it.
        (
            "printf 'ladderback-guard v1 ready\\nunexpected' >&2; exec cat > /dev/null",
            InvalidData,
        ),
        (
            "printf 'ladderback-guard v1 rea' >&2; exec sleep 3",
            TimedOut,
        ),
        ("exec sleep 3", TimedOut),
    ];
    // The last two end by themselves a little later: a wait for the line
    // past its deadline would end then, with no line.
    for (number, (script, kind)) in cases.into_iter().enumerate() {
        let pid = scratch.path().join(number.to_string());
        let script = format!("echo $$ > '{}'; {script}", pid.display());
        let stand_in = Guard::new("sh", ["-c", script.as_str(), "sh"]);
        let since = Instant::now();
        let Err(error) = spawned(&stand_in, Duration::ZERO)
            .unwrap()
            .ready(Duration::from_millis(500))
        else {
            panic!("{script}: a program that is not a guard is ready");
        };
        assert_eq!(error.kind(), kind, "{script}: {error}");
        assert!(
            since.elapsed() < SLACK,
            "{script}: the start took {:?}",
            since.elapsed()
        );
        let pid = written_pid(&pid);
        assert!(within(SLACK, || reaped(pid)), "{script}: never reaped");
    }
}

/// A guard that says it is ready is waited for no longer than that.
#[test]
fn a_guard_that_says_it_is_ready_is_ready() {
    let stand_in = Guard::new(
        "sh",
        [
            "-c",
            "printf 'ladderback-guard v1 ready\\n' >&2; exec 2>&-; exec cat > /dev/null",
            "sh",
        ],
    );
    let since = Instant::now();
    let guarded = spawned(&stand_in, Duration::ZERO)
        .unwrap()
        .ready(Duration::from_secs(60))
        .unwrap();
    assert!(
        since.elapsed() < SLACK,
        "the start took {:?}",
        since.elapsed()
    );
    drop(guarded);
}

/// A starting guard names the group it leads before it is ready, and the
/// ready guard leads the same one: a child can be put in it either way.
#[test]
fn a_starting_guard_names_the_group_it_leads() {
    let starting = spawned(&guard(), Duration::ZERO).unwrap();
    let named = starting.group();
    let pid = Pid::from_raw(i32::try_from(named).unwrap());
    assert_eq!(getpgid(Some(pid)).unwrap(), pid);
    let guarded = starting.ready(SLACK * 5).unwrap();
    assert_eq!(guarded.group(), named);
}
