//! Steps for a daemon that dies without its orderly stop (#2042, #2252,
//! #2253): it is
//! sent a signal it doesn't handle, by its process ID alone, and what it
//! had started must be gone. What it had started is its process tree just
//! before the signal, by process ID and command line, so the check names
//! no mechanism, and a process ID the system gives another process since
//! is never taken for one of them.

use std::ffi::OsStr;
use std::path::Path;
use std::time::{Duration, Instant};

use cucumber::{given, then, when};

use super::events_steps::{Events, send};
use super::{Agent, blocking};

/// How long what the daemon started has to be gone once it has ended: the
/// guard's 250 ms check, a hook's 5 s grace, and slack.
const GONE_WITHIN: Duration = Duration::from_secs(10);

/// How long a probe started under `nohup` may take to run `sleep`: far
/// longer than an exec takes.
const EXEC_WITHIN: Duration = Duration::from_secs(10);

/// The daemon's processes, recorded before it was sent its signal. Dropped
/// with the world, it kills those still running, so a scenario that fails
/// leaves nothing behind.
#[derive(Default)]
pub(crate) struct KilledDaemon {
    /// Each by its process ID and command line.
    started: Vec<(u32, String)>,
    /// The after hook or the password command, and the program it started,
    /// each by its process ID and command line.
    hook: Vec<(u32, String)>,
    /// The scenario was skipped: the daemon ignores the signal it is sent,
    /// as whatever started this run (`nohup`) does, or this system's
    /// `nohup` doesn't make it ignore one.
    pub(crate) skipped: bool,
}

impl Drop for KilledDaemon {
    fn drop(&mut self) {
        let recorded: Vec<_> = self.started.iter().chain(&self.hook).cloned().collect();
        if recorded.is_empty() {
            return;
        }
        for (pid, _) in still_running(&recorded) {
            if let Ok(pid) = i32::try_from(pid) {
                let _ = nix::sys::signal::kill(
                    nix::unistd::Pid::from_raw(pid),
                    nix::sys::signal::Signal::SIGKILL,
                );
            }
        }
    }
}

#[when(expr = "the daemon is sent {word}, and has ended")]
async fn sent_and_ended(agent: &mut Agent, signal: String) {
    let name = signal
        .strip_prefix("SIG")
        .expect("a signal's name, such as SIGKILL")
        .to_owned();
    let pid = agent.events.pid();
    if name == "HUP" && blocking(hangup_ignored).await {
        agent.killed_daemon.skipped = true;
        testkit::skip!(
            "the daemon ignores SIGHUP, as whatever started this run (nohup) does, so a hangup doesn't end it"
        );
    }
    let started = blocking(move || tree_of(pid)).await;
    assert!(
        !started.is_empty(),
        "the daemon had started nothing to be left running"
    );
    agent.killed_daemon.started = started;
    blocking(move || send(pid, &name)).await;
    let status = Events::ended(agent).await;
    assert!(
        status.code().is_none(),
        "the daemon exited by itself: {status}"
    );
}

#[given("the daemon is started under nohup")]
async fn started_under_nohup(agent: &mut Agent) {
    if !blocking(nohup_ignores_hangup).await {
        agent.killed_daemon.skipped = true;
        testkit::skip!(
            "this system's nohup leaves SIGHUP as it was, so nohup changes nothing here"
        );
    }
    agent.events.under_nohup = true;
}

#[when("the daemon is sent a hangup")]
async fn sent_a_hangup(agent: &mut Agent) {
    if agent.killed_daemon.skipped {
        return;
    }
    let pid = agent.events.pid();
    blocking(move || send(pid, "HUP")).await;
    // Long enough for a hangup that ends it to have ended it.
    tokio::time::sleep(Duration::from_secs(1)).await;
}

#[then("the daemon has outlived the hangup")]
fn still_serving(agent: &mut Agent) {
    if agent.killed_daemon.skipped {
        return;
    }
    assert!(agent.events.running(), "the hangup ended the daemon");
    testkit::net::connect(agent.events.addr()).expect("the daemon still takes connections");
}

#[then("nothing the daemon started is left running")]
async fn nothing_left_running(agent: &mut Agent) {
    if agent.killed_daemon.skipped {
        return;
    }
    let started = agent.killed_daemon.started.clone();
    let since = Instant::now();
    loop {
        let started = started.clone();
        let left = blocking(move || still_running(&started)).await;
        if left.is_empty() {
            return;
        }
        assert!(
            since.elapsed() < GONE_WITHIN,
            "what the daemon started is still running: {left:?}"
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// The script of an after hook or a password command that starts `sleep
/// 600`, writes its own process ID and the program's to `$3`, leaves the
/// file `$2`, then waits while the file `$1` is there. Unlike the hook
/// `operations.rs` holds, it doesn't end when its daemon does: its guard has
/// to stop it.
const STARTS_A_PROGRAM_AND_WAITS: &str = concat!(
    "sleep 600 </dev/null >/dev/null 2>&1 &\n",
    "echo \"$$ $!\" > \"$3\"\n",
    ": > \"$2\"\n",
    "while [ -e \"$1\" ]; do sleep 0.05; done",
);

/// The arguments `/bin/sh` runs [`STARTS_A_PROGRAM_AND_WAITS`] with, as
/// `name`, with its files in the scenario's scratch folder.
fn starts_a_program_and_waits(agent: &Agent, name: &str) -> Vec<String> {
    let [hold, mark, pids] = ["hook-holds", "hook-runs", "hook-pids"].map(|name| {
        agent
            .scratch()
            .join(name)
            .to_str()
            .expect("a UTF-8 scratch path")
            .to_owned()
    });
    std::fs::write(&hold, b"").expect("the file the script waits on");
    [
        "-c",
        STARTS_A_PROGRAM_AND_WAITS,
        name,
        hold.as_str(),
        mark.as_str(),
        pids.as_str(),
    ]
    .map(str::to_owned)
    .to_vec()
}

#[given("the plan's after hook starts a program of its own and waits until it is let go")]
async fn an_after_hook_that_starts_a_program(agent: &mut Agent) {
    let hook = domain::planning::HookEntry::new(
        "/bin/sh",
        starts_a_program_and_waits(agent, "after-hook"),
        domain::planning::OnFailure::Error,
    )
    .expect("a hook that runs /bin/sh");
    agent.backup.plan_hooks.run_after = vec![hook];
    super::events_steps::save_daemon_config(agent, None).await;
}

#[given(
    "the plan's repository reads its password from a command that starts a program of its own and waits until it is let go"
)]
async fn a_password_command_that_starts_a_program(agent: &mut Agent) {
    let command = domain::secrets::CommandLine::new(
        "/bin/sh",
        starts_a_program_and_waits(agent, "password-command"),
    )
    .expect("a command line");
    agent.backup.password = Some(domain::secrets::SecretRef::Command(command));
    super::events_steps::save_daemon_config(agent, None).await;
}

/// The daemon reads a run's password before it answers the run's start, so
/// the start is sent from a thread of its own, and its answer, or the
/// connection the daemon's death closes, is never read.
#[when(expr = "the owner has begun a backup of the plan {string}")]
fn begun_a_backup(agent: &mut Agent, plan: String) {
    let addr = agent.events.addr();
    drop(std::thread::spawn(move || {
        let body = format!("{{\"plan\":{plan:?}}}");
        let request = format!(
            "POST /api/v1/operations HTTP/1.1\r\nHost: {addr}\r\n\
             Origin: http://{addr}\r\nContent-Type: application/json\r\n\
             Content-Length: {}\r\n\r\n{body}",
            body.len()
        );
        if let Ok(mut stream) = testkit::net::connect(addr) {
            let _ = std::io::Write::write_all(&mut stream, request.as_bytes());
            let _ = std::io::Read::read_to_end(&mut stream, &mut Vec::new());
        }
    }));
}

#[when("the plan's after hook and its program are running")]
async fn the_hook_and_its_program_run(agent: &mut Agent) {
    the_script_and_its_program_run(agent, "the after hook").await;
}

#[when("the password command and its program are running")]
async fn the_password_command_and_its_program_run(agent: &mut Agent) {
    the_script_and_its_program_run(agent, "the password command").await;
}

/// Waits for [`STARTS_A_PROGRAM_AND_WAITS`], run as `what`, to have started
/// its program, and records both.
async fn the_script_and_its_program_run(agent: &mut Agent, what: &'static str) {
    let (mark, pids) = (
        agent.scratch().join("hook-runs"),
        agent.scratch().join("hook-pids"),
    );
    let hook = blocking(move || {
        let since = Instant::now();
        while !mark.exists() {
            assert!(
                since.elapsed() < Duration::from_secs(120),
                "{what} didn't run"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
        let pids: Vec<u32> = std::fs::read_to_string(pids)
            .expect("the script wrote its process IDs")
            .split_whitespace()
            .map(|pid| pid.parse().expect("a process ID"))
            .collect();
        processes()
            .into_iter()
            .filter(|(pid, _, _)| pids.contains(pid))
            .map(|(pid, _, args)| (pid, args))
            .collect::<Vec<_>>()
    })
    .await;
    assert_eq!(hook.len(), 2, "{what} and its program: {hook:?}");
    agent.killed_daemon.hook = hook;
}

#[then("within 10 s neither the hook nor its program is running")]
async fn the_hook_and_its_program_are_gone(agent: &mut Agent) {
    the_script_and_its_program_are_gone(agent, "the hook").await;
}

#[then("within 10 s neither the password command nor its program is running")]
async fn the_password_command_and_its_program_are_gone(agent: &mut Agent) {
    the_script_and_its_program_are_gone(agent, "the password command").await;
}

/// Waits for what [`the_script_and_its_program_run`] recorded, run as
/// `what`, to be gone.
async fn the_script_and_its_program_are_gone(agent: &mut Agent, what: &'static str) {
    if agent.killed_daemon.skipped {
        return;
    }
    let hook = agent.killed_daemon.hook.clone();
    let since = Instant::now();
    loop {
        let hook = hook.clone();
        let left = blocking(move || still_running(&hook)).await;
        if left.is_empty() {
            return;
        }
        assert!(
            since.elapsed() < GONE_WITHIN,
            "{what} or its program is still running: {left:?}"
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// Whether a process this runner starts ignores SIGHUP, as the daemon it
/// started does then: an ignored signal stays ignored through `exec`, and
/// the daemon handles only SIGINT and SIGTERM.
fn hangup_ignored() -> bool {
    survives_hangup(std::process::Command::new("sleep"))
}

/// Whether `nohup` leaves what it runs ignoring SIGHUP, as POSIX has it; a
/// system whose `nohup` doesn't has nothing for the scenario to check.
fn nohup_ignores_hangup() -> bool {
    let mut nohup = std::process::Command::new("nohup");
    let _ = nohup
        .arg("sleep")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    survives_hangup(nohup)
}

/// Whether `command`, run with `30` after its arguments, outlives a hangup
/// sent once it runs `sleep`. Neither system shows another process's
/// ignored signals the same way (Linux in `/proc`, macOS's `ps` not at
/// all), so the signal is sent and watched.
fn survives_hangup(mut command: std::process::Command) -> bool {
    let _ = command.arg("30").stdin(std::process::Stdio::null());
    let mut probe = spawn_gate::hold(|| command.spawn()).expect("the probe starts");
    // `nohup` sets the signal aside, then execs `sleep`: a hangup sent
    // before that ends `nohup` itself (#2414).
    let since = Instant::now();
    while !runs_sleep(probe.id()) {
        assert!(
            probe.try_wait().expect("the probe's end is read").is_none(),
            "the probe ended before it ran sleep"
        );
        assert!(
            since.elapsed() < EXEC_WITHIN,
            "the probe didn't run sleep within {EXEC_WITHIN:?}"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    send(probe.id(), "HUP");
    let since = Instant::now();
    let ended = loop {
        if probe.try_wait().expect("the probe's end is read").is_some() {
            break true;
        }
        if since.elapsed() > Duration::from_secs(1) {
            break false;
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    let _ = probe.kill();
    let _ = probe.wait();
    !ended
}

/// Whether process `pid` runs `sleep` now. `ps` names its program by its
/// path on macOS, by its file name on Linux.
fn runs_sleep(pid: u32) -> bool {
    let program = ps(&["-o", "comm=", "-p", &pid.to_string()]);
    Path::new(program.trim()).file_name() == Some(OsStr::new("sleep"))
}

/// Every process running now: its ID, its parent's and its command line.
fn processes() -> Vec<(u32, u32, String)> {
    ps(&["-A", "-o", "pid=,ppid=,args="])
        .lines()
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            let pid = fields.next()?.parse().ok()?;
            let parent = fields.next()?.parse().ok()?;
            Some((pid, parent, fields.collect::<Vec<_>>().join(" ")))
        })
        .collect()
}

/// The processes `pid` started, and theirs, by ID and command line.
fn tree_of(pid: u32) -> Vec<(u32, String)> {
    let processes = processes();
    let mut parents = vec![pid];
    let mut tree = Vec::new();
    while let Some(parent) = parents.pop() {
        for (child, _, args) in processes.iter().filter(|(_, of, _)| *of == parent) {
            tree.push((*child, args.clone()));
            parents.push(*child);
        }
    }
    tree
}

/// Those of `started` that still run, the same process ID with the same
/// command line.
fn still_running(started: &[(u32, String)]) -> Vec<(u32, String)> {
    let running = processes();
    started
        .iter()
        .filter(|(pid, args)| {
            running
                .iter()
                .any(|(now, _, now_args)| now == pid && now_args == args)
        })
        .cloned()
        .collect()
}

/// What `ps` says with `arguments`.
fn ps(arguments: &[&str]) -> String {
    let mut ps = std::process::Command::new("ps");
    let _ = ps.args(arguments);
    let output = spawn_gate::hold(|| ps.output()).expect("ps runs");
    String::from_utf8_lossy(&output.stdout).into_owned()
}
