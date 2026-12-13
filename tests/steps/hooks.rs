//! Steps for the `@e2e` scenarios of `features/planning/hooks.feature`:
//! real hook processes, as demo scripts in the scratch dir, run by the real
//! `ProcessHookRunner` around the operation.

use std::assert_matches;

use app::ports::{HookRunner, HookSetup};
use cucumber::{given, then};
use domain::execution::{FailureReason, HookEnd, OperationStatus};
use domain::planning::{HookEntry, OnFailure};
use domain::{PlanId, RepositoryAlias};
use hooks::ProcessHookRunner;
use std::sync::{Arc, mpsc};
use std::time::Duration;

use super::Agent;

/// A runner whose hooks start behind `ladderback guard`, as the daemon's
/// do (§16, decision 221).
pub(crate) fn runner() -> ProcessHookRunner {
    ProcessHookRunner::new(lifeline::Guard::new(super::LADDERBACK, ["guard"]))
}

/// The hooks an e2e scenario has configured.
pub struct HooksE2e {
    pub runner: Arc<dyn HookRunner>,
    pub setup: HookSetup,
    /// Lets go of the spawn gate a stalled start holds, when the scenario
    /// is over and drops it.
    pub stalled_start: Option<mpsc::Sender<()>>,
    /// The program a hook started and left running, killed when the
    /// scenario is over.
    left_running: Option<i32>,
}

impl Drop for HooksE2e {
    fn drop(&mut self) {
        if let Some(pid) = self.left_running {
            let _ = nix::sys::signal::kill(
                nix::unistd::Pid::from_raw(pid),
                nix::sys::signal::Signal::SIGKILL,
            );
        }
    }
}

impl HooksE2e {
    pub fn new() -> Self {
        Self {
            runner: Arc::new(runner()),
            setup: HookSetup {
                agent: Default::default(),
                repository: Default::default(),
                plan: Default::default(),
                plan_id: PlanId::parse("demo-plan").unwrap(),
                repository_alias: RepositoryAlias::parse("nas").unwrap(),
                redactor: Default::default(),
            },
            stalled_start: None,
            left_running: None,
        }
    }
}

impl Default for HooksE2e {
    fn default() -> Self {
        Self::new()
    }
}

impl std::fmt::Debug for HooksE2e {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HooksE2e")
            .field("setup", &self.setup)
            .finish_non_exhaustive()
    }
}

/// Writes an executable demo script `name.sh` into the scratch dir and
/// returns an entry running it.
fn script(agent: &mut Agent, name: &str, body: &str) -> HookEntry {
    let path = agent.scratch().join(format!("{name}.sh"));
    std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).expect("the script is written");
    {
        use std::os::unix::fs::PermissionsExt;
        let mut permissions = std::fs::metadata(&path)
            .expect("the script is there")
            .permissions();
        permissions.set_mode(0o700);
        std::fs::set_permissions(&path, permissions).expect("the script is executable");
    }
    HookEntry::new(&path.display().to_string(), ["demo"], OnFailure::Error)
        .expect("the demo hook is valid")
}

#[given("a before hook at the plan level that never ends, with on-failure error")]
fn never_ends(agent: &mut Agent) {
    agent.hooks.runner = Arc::new(runner().with_timeout(Duration::from_millis(500)));
    let hook = script(agent, "hangs", "sleep 30");
    agent.hooks.setup.plan.run_before.push(hook);
}

/// A start that stalls (an `exec` on a hung mount) holds the spawn gate
/// until the scenario is over, at most 3 s: the hook can't start within its
/// gate limit of 500 ms, and must not hold the operation up for longer. The
/// scenario is `@serial`, so no other scenario waits for the gate meanwhile.
#[given("a before hook at the plan level that can't start in time, with on-failure error")]
fn start_stalls(agent: &mut Agent) {
    agent.hooks.runner = Arc::new(
        runner()
            .with_timeout(Duration::from_secs(10))
            .with_gate_limit(Duration::from_millis(500)),
    );
    let hook = script(agent, "succeeds", "exit 0");
    agent.hooks.setup.plan.run_before.push(hook);
    let (release, _stalled) = testkit::inheritable::stalled_start(Duration::from_secs(3));
    agent.hooks.stalled_start = Some(release);
}

/// The script of a hook that starts `sleep 600`, which ignores SIGTERM,
/// writes its process ID to the scratch folder's `hook-program`, then
/// runs `$1`: the hook's own end.
const STARTS_A_PROGRAM: &str = concat!(
    "trap '' TERM\n",
    "sleep 600 </dev/null >/dev/null 2>&1 &\n",
    "echo $! > \"$2\"\n",
    "trap - TERM\n",
    "eval \"$1\"",
);

/// A before hook that starts a program of its own, then ends as `end`
/// says.
fn starts_a_program(agent: &mut Agent, end: &str) {
    let pid = agent.scratch().join("hook-program");
    let hook = HookEntry::new(
        "/bin/sh",
        [
            "-c",
            STARTS_A_PROGRAM,
            "starts-a-program",
            end,
            pid.to_str().expect("a UTF-8 scratch path"),
        ],
        OnFailure::Error,
    )
    .expect("a hook that runs /bin/sh");
    agent.hooks.setup.plan.run_before.push(hook);
}

#[given("a before hook at the plan level that starts a program of its own and exits 0")]
fn starts_a_program_and_exits(agent: &mut Agent) {
    starts_a_program(agent, "exit 0");
}

#[given(
    "a before hook at the plan level that starts a program that ignores SIGTERM, then ends on its timeout's SIGTERM"
)]
fn starts_a_program_and_runs_on(agent: &mut Agent) {
    agent.hooks.runner = Arc::new(runner().with_timeout(Duration::from_secs(1)));
    starts_a_program(agent, "while :; do sleep 1; done");
}

/// A hook that ended lets its guard go: the guard never stops its group,
/// and so neither the program the hook left running. A program that was
/// stopped is a zombie a moment before it is reaped, so this looks again
/// after a while.
#[then("the program the hook started is still running")]
async fn program_still_running(agent: &mut Agent) {
    let pid: i32 = std::fs::read_to_string(agent.scratch().join("hook-program"))
        .expect("the hook wrote its program's process ID")
        .trim()
        .parse()
        .expect("a process ID");
    agent.hooks.left_running = Some(pid);
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(
        nix::sys::signal::kill(nix::unistd::Pid::from_raw(pid), None).is_ok(),
        "the program the hook started was stopped"
    );
}

#[given("a before hook at the plan level that writes its environment to the scratch dir")]
fn writes_env(agent: &mut Agent) {
    let env_file = agent.scratch().join("hook-env").display().to_string();
    let hook = script(agent, "env-dump", &format!("env > {env_file}"));
    agent.hooks.setup.plan.run_before.push(hook);
}

#[then("the operation ends as failed because a hook timed out")]
fn failed_by_timeout(agent: &mut Agent) {
    assert_matches!(
        agent.operation().status(),
        OperationStatus::Failed {
            reason: FailureReason::HookFailed {
                ended: Some(HookEnd::TimedOut),
                ..
            }
        }
    );
}

/// The variables a hook may be given on top of its `LADDERBACK_*` context:
/// the worker's allow-list (components/worker.md §4.1, also pinned by the
/// `HookRunner` contract).
const ALLOWED: &[&str] = &[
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

#[then(
    "the hook's environment names LADDERBACK_HOOK and LADDERBACK_PLAN and no variable the worker's allow-list forbids"
)]
fn env_named(agent: &mut Agent) {
    let read = std::fs::read_to_string(agent.scratch().join("hook-env"))
        .expect("the hook wrote its environment");
    assert!(
        read.contains("LADDERBACK_HOOK=before"),
        "the hook is told its phase: {read}"
    );
    assert!(
        read.contains("LADDERBACK_PLAN=demo-plan"),
        "the hook is told its plan: {read}"
    );
    for name in read.lines().filter_map(|l| l.split('=').next()) {
        assert!(
            name.starts_with("LADDERBACK_")
                || ALLOWED.contains(&name)
                // Set by the POSIX shell the demo script runs under.
                || matches!(name, "PWD" | "SHLVL" | "_"),
            "{name} is not allowed to reach a hook"
        );
    }
}
