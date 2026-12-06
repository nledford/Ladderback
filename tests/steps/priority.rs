//! Steps for the `@e2e` scenarios of `features/execution/priority.feature`:
//! a real worker and a real hook, lowered by the platform's own tools, and
//! their priority read back from the system (`ps`, and on Linux
//! `/proc/<pid>/stat` and `ionice`), never from the setting (#2041). One
//! scenario goes through the real daemon and its `config.toml`.

use std::path::Path;
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use app::ports::CurrentPriority;
use cucumber::{given, then, when};
use domain::planning::{Nice, Priority};
use engine::WorkerEngine;
use hooks::ProcessHookRunner;
use platform::priority::SystemPriority;

use super::events_steps::{connect_page, save_daemon_config};
use super::operations_steps::{cancel, start_backup, wait_ended};
use super::{Agent, LADDERBACK, blocking};

const RENICE: &[&str] = &[
    "/usr/bin/renice",
    "/bin/renice",
    "/run/current-system/sw/bin/renice",
];
const IONICE: &[&str] = &[
    "/usr/bin/ionice",
    "/bin/ionice",
    "/run/current-system/sw/bin/ionice",
];

/// The first of `paths` there is.
fn installed(paths: &[&'static str]) -> Option<&'static str> {
    paths.iter().copied().find(|path| Path::new(path).is_file())
}

/// The tools a priority scenario needs on this system: without them, the
/// scenario is skipped, not failed.
pub fn tools_installed() -> bool {
    installed(RENICE).is_some()
        && (!cfg!(target_os = "linux") || installed(IONICE).is_some())
        && (!cfg!(target_os = "macos") || installed(&["/usr/sbin/taskpolicy"]).is_some())
}

/// The agent's `nice`, and what the system said of the processes read.
#[derive(Debug, Default)]
pub struct PriorityE2e {
    /// The `nice` the scenario gave the agent.
    nice: Option<Nice>,
    /// The scenario asked for the shipped default: no `nice` at all, so
    /// the background.
    shipped_default: bool,
    worker: Arc<Mutex<Option<Read>>>,
}

impl PriorityE2e {
    /// The `nice` the agent's `config.toml` holds: the one the scenario
    /// gave, none where it asked for the shipped default, and otherwise 0,
    /// so a scenario that isn't about priority runs its workers at normal
    /// priority (#2070; why at [`save_daemon_config`]). The default stays
    /// under test in `priority.feature`, whose scenarios ask for it.
    pub(crate) fn configured(&self) -> Option<Nice> {
        if self.shipped_default {
            None
        } else {
            self.nice.or_else(|| Nice::new(0).ok())
        }
    }

    fn priority(&self) -> Priority {
        self.configured()
            .map_or(Priority::Background, Priority::Nice)
    }

    fn current(&self) -> CurrentPriority {
        let priority = self.priority();
        Arc::new(move || Box::pin(async move { priority }))
    }
}

/// A process's priority as the system shows it.
#[derive(Clone, Debug)]
struct Read {
    /// `ps -o ni=`.
    nice: String,
    /// `ps -o pri=`: 4 on macOS for a process in the background policy.
    pri: String,
    /// `/proc/<pid>/stat`, on Linux.
    stat: Option<String>,
    /// `ionice -p <pid>`, on Linux.
    io: Option<String>,
}

impl Read {
    /// The nice value field 19 of `/proc/<pid>/stat` holds: the 17th after
    /// the command's name, which ends with the last `)`.
    fn stat_nice(&self) -> Option<String> {
        let stat = self.stat.as_deref()?;
        let (_, fields) = stat.rsplit_once(')')?;
        fields.split_whitespace().nth(16).map(str::to_owned)
    }

    /// Whether the disk serves it in the background: the idle class, or
    /// the lowest best-effort level where the kernel refuses the idle class
    /// to this user, on Linux; the background policy on macOS. Panics when
    /// the reading needed is missing, so a failed read never passes.
    fn in_background(&self) -> bool {
        if cfg!(target_os = "macos") {
            assert!(!self.pri.is_empty(), "the priority was read: {self:?}");
            self.pri == "4"
        } else {
            let io = self
                .io
                .as_deref()
                .filter(|io| !io.is_empty())
                .unwrap_or_else(|| panic!("the I/O class was read: {self:?}"));
            io == "idle" || io == "best-effort: prio 7"
        }
    }

    /// Whether the disk serves it in its turn, last among the rest: the
    /// lowest best-effort level on Linux, and on macOS outside the
    /// background policy, which has no such level. Panics when the reading
    /// needed is missing, so a failed read never passes.
    fn in_its_turn(&self) -> bool {
        if cfg!(target_os = "macos") {
            assert!(!self.pri.is_empty(), "the priority was read: {self:?}");
            self.pri != "4"
        } else {
            let io = self
                .io
                .as_deref()
                .filter(|io| !io.is_empty())
                .unwrap_or_else(|| panic!("the I/O class was read: {self:?}"));
            io == "best-effort: prio 7"
        }
    }
}

fn ps(column: &str, pid: &str) -> String {
    let out = Command::new("ps")
        .args(["-o", &format!("{column}="), "-p", pid])
        .output()
        .expect("ps runs");
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

fn ionice(pid: &str) -> Option<String> {
    let out = Command::new(installed(IONICE)?)
        .args(["-p", pid])
        .output()
        .ok()?;
    Some(String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

/// Reads `pid` from the system, while it runs.
fn read(pid: &str) -> Read {
    Read {
        nice: ps("ni", pid),
        pri: ps("pri", pid),
        stat: std::fs::read_to_string(format!("/proc/{pid}/stat")).ok(),
        io: cfg!(target_os = "linux").then(|| ionice(pid)).flatten(),
    }
}

/// The nice this runner started at, which the workers, the hooks and the
/// daemon it starts inherit, and which an unprivileged user can't go below.
fn starting_nice() -> u8 {
    ps("ni", &std::process::id().to_string())
        .parse()
        .unwrap_or(0)
}

/// The nice a process asked for `nice` runs at: that, or the nice it
/// started at when that is politer, which the system leaves as it is.
fn expected_nice(nice: u8) -> u8 {
    nice.max(starting_nice())
}

/// The workers `parent` started that were given a priority.
fn workers_of(parent: &str) -> Vec<String> {
    let out = Command::new("ps")
        .args(["-A", "-o", "pid=,ppid=,args="])
        .output()
        .expect("ps runs");
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            let pid = fields.next()?;
            let ppid = fields.next()?;
            let args: Vec<&str> = fields.collect();
            (ppid == parent && args.windows(2).any(|pair| pair == ["worker", "--priority"]))
                .then(|| pid.to_owned())
        })
        .collect()
}

/// The one worker this runner started that was given a priority: the
/// scenario is `@serial`, so no other scenario's runs meanwhile.
fn the_worker() -> String {
    let workers = workers_of(&std::process::id().to_string());
    let [worker] = workers.as_slice() else {
        panic!("expected one worker with a priority, found {workers:?}");
    };
    worker.clone()
}

/// The one worker the daemon `daemon` started that was given a priority,
/// once it has started it: it starts the backup's worker after its before
/// hooks have run.
fn the_daemons_worker(daemon: &str) -> String {
    let started = Instant::now();
    loop {
        match workers_of(daemon).as_slice() {
            [worker] => return worker.clone(),
            [] if started.elapsed() < Duration::from_secs(20) => {
                std::thread::sleep(Duration::from_millis(50));
            }
            workers => {
                panic!("expected one worker of the daemon with a priority, found {workers:?}")
            }
        }
    }
}

/// The shipped default: `config.toml` holds no `nice`, so the agent works
/// in the background. Other scenarios run at nice 0 (#2070).
#[given("the agent is given no nice")]
fn no_nice(agent: &mut Agent) {
    agent.priority.nice = None;
    agent.priority.shipped_default = true;
}

#[given(expr = "the agent's nice is {int}")]
fn nice_is(agent: &mut Agent, nice: i64) {
    agent.priority.nice = Some(Nice::new(nice).expect("a nice in its range"));
}

/// A person edits the running daemon's `config.toml`: the daemon reads it
/// at each start of a worker and of a hook.
#[when(expr = "the agent's nice is changed to {int} in the daemon's config file")]
async fn nice_changed_in_config(agent: &mut Agent, nice: i64) {
    nice_is(agent, nice);
    save_daemon_config(agent, None).await;
}

/// The worker has lowered itself before it read its job, so by its
/// `Started` it runs at its priority.
#[when("the agent backs up the plan and the user cancels it once its worker's priority is read")]
async fn backs_up_and_reads_the_worker(agent: &mut Agent) {
    agent.engine =
        Arc::new(WorkerEngine::new(LADDERBACK, ["worker"]).with_priority(agent.priority.current()));
    let worker = Arc::clone(&agent.priority.worker);
    agent
        .run_backup_canceled_once(async move {
            let read = blocking(|| read(&the_worker())).await;
            *worker.lock().unwrap() = Some(read);
        })
        .await;
}

/// Through the daemon's own composition: the priority comes from its
/// `config.toml`, as a person's daemon reads it. The worker is read once
/// the daemon has passed on its first progress, and the backup is then
/// canceled.
#[when(expr = "the daemon backs up the plan {string} and its worker's priority is read")]
async fn daemon_backs_up_and_reads_the_worker(agent: &mut Agent, plan: String) {
    for name in ["hook-ni", "hook-pri", "hook-stat", "hook-io"] {
        let _ = std::fs::remove_file(agent.scratch().join(name));
    }
    if agent.events.pages_count() == 0 {
        connect_page(agent).await;
    }
    let id = start_backup(agent, &plan);
    // The worker's first progress comes after its `Started`, which it sends
    // once it has lowered itself and read its job: read before that, it may
    // still run at the daemon's priority. Only this run's progress counts: a
    // run before it in the scenario leaves its own still queued on the page.
    agent.events.learn_of(0, &["operation-progress"], &id).await;
    let daemon = agent.events.pid().to_string();
    let read = blocking(move || read(&the_daemons_worker(&daemon))).await;
    *agent.priority.worker.lock().unwrap() = Some(read);
    cancel(agent, &id);
    wait_ended(agent, &id).await;
}

/// The hook reads itself as its very first instructions, with no wait: it
/// is started at its priority, so it runs at it from the start. Run by the
/// runner of the scenario, and by the daemon when the scenario serves one.
#[given("a before hook at the plan level that writes its own priority to the scratch dir")]
fn hook_writes_its_priority(agent: &mut Agent) {
    agent.hooks.runner = Arc::new(
        ProcessHookRunner::new().with_priority(Arc::new(SystemPriority), agent.priority.current()),
    );
    let dir = agent.scratch().display().to_string();
    let path = agent.scratch().join("priority.sh");
    let ionice = IONICE.join(" ");
    std::fs::write(
        &path,
        format!(
            "#!/bin/sh\n\
             dir='{dir}'\n\
             ps -o ni= -p $$ > \"$dir/hook-ni\"\n\
             ps -o pri= -p $$ > \"$dir/hook-pri\"\n\
             if [ -r /proc/$$/stat ]; then cat /proc/$$/stat > \"$dir/hook-stat\"; \
             for tool in {ionice}; do if [ -x \"$tool\" ]; then \"$tool\" -p $$ > \"$dir/hook-io\"; break; fi; done; fi\n"
        ),
    )
    .expect("the script is written");
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700))
            .expect("the script is executable");
    }
    let hook = domain::planning::HookEntry::new(
        &path.display().to_string(),
        ["demo"],
        domain::planning::OnFailure::Error,
    )
    .expect("the demo hook is valid");
    agent.hooks.setup.plan.run_before.push(hook.clone());
    agent.backup.plan_hooks.run_before.push(hook);
}

/// What the hook wrote of itself.
fn the_hook(agent: &Agent) -> Read {
    let file = |name: &str| {
        std::fs::read_to_string(agent.scratch().join(name))
            .ok()
            .map(|text| text.trim().to_owned())
    };
    Read {
        nice: file("hook-ni").expect("the hook ran"),
        pri: file("hook-pri").unwrap_or_default(),
        stat: file("hook-stat"),
        io: file("hook-io"),
    }
}

fn which(agent: &Agent, process: &str) -> Read {
    if process == "the hook" {
        return the_hook(agent);
    }
    agent
        .priority
        .worker
        .lock()
        .unwrap()
        .clone()
        .expect("the worker's priority was read")
}

#[then(regex = r"^(its worker|the hook) ran at nice (\d+)$")]
fn ran_at_nice(agent: &mut Agent, process: String, nice: u8) {
    let read = which(agent, &process);
    let want = expected_nice(nice).to_string();
    assert_eq!(read.nice, want, "{read:?}");
    if cfg!(target_os = "linux") {
        assert_eq!(read.stat_nice(), Some(want), "{read:?}");
    }
}

#[then(regex = r"^(its worker|the hook) ran with background I/O$")]
fn ran_in_background(agent: &mut Agent, process: String) {
    let read = which(agent, &process);
    assert!(read.in_background(), "{read:?}");
}

#[then(regex = r"^(its worker|the hook) ran without background I/O$")]
fn ran_in_foreground(agent: &mut Agent, process: String) {
    let read = which(agent, &process);
    assert!(!read.in_background(), "{read:?}");
}

#[then(regex = r"^the hook's disk kept its turn, last among the rest$")]
fn ran_in_its_turn(agent: &mut Agent) {
    let read = the_hook(agent);
    assert!(read.in_its_turn(), "{read:?}");
}
