//! Steps for the `@e2e` scenarios of `features/execution/priority.feature`:
//! a real worker and a real hook, lowered by the platform's own tools, and
//! their priority read back from the system (`ps`, and on Linux
//! `/proc/<pid>/stat` and `ionice`), never from the setting (#2041). One
//! scenario goes through the real daemon and its `config.toml`.

use std::path::Path;
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use app::fakes::FakeProcessPriority;
use app::history::GetOperation;
use app::ports::{CurrentPriority, ProcessPriority};
use cucumber::{given, then, when};
use domain::execution::{Warning, WarningKind};
use domain::planning::{Nice, Priority};
use engine::WorkerEngine;
use hooks::ProcessHookRunner;
use platform::priority::SystemPriority;

use super::events_steps::{connect_page, save_daemon_config};
use super::operations_steps::{cancel, start_backup, wait_ended};
use super::{Agent, LADDERBACK, blocking, captured_log};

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
    pub(crate) nice: Option<Nice>,
    /// The scenario asked for the shipped default: no `nice` at all, so
    /// the background.
    shipped_default: bool,
    /// The system's tools to lower a process aren't there: a stand-in that
    /// refuses every part, as one without them does.
    tools_missing: bool,
    worker: Arc<Mutex<Option<Read>>>,
    /// Where this scenario's lines start in the runner's captured log, once
    /// it runs a worker or a hook of its own.
    log_from: Option<usize>,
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

    /// Captures the log of the workers and hooks this runner starts from
    /// now on, so a step can name a priority the system didn't give.
    fn capture_the_log(&mut self) {
        captured_log::capture();
        self.log_from.get_or_insert_with(captured_log::mark);
    }
}

/// What a worker and a hook log when the system didn't give them a part of
/// their priority (decision 209): each then runs on at the priority it
/// started with.
const NOT_LOWERED: &str = "runs at the priority it started with";

/// Every warning logged that a worker or a hook wasn't lowered, by this
/// runner's own engine and hook runner in this scenario, or by its daemon:
/// a step that fails names the cause with them (#2063).
fn not_lowered(agent: &Agent) -> Vec<String> {
    let mut said: Vec<String> = agent
        .priority
        .log_from
        .map(captured_log::since)
        .unwrap_or_default()
        .into_iter()
        .filter(|logged| logged.level == log::Level::Warn && logged.message.contains(NOT_LOWERED))
        .map(|logged| logged.message)
        .collect();
    if let Some(log) = agent.events.whole_log_if_serving() {
        said.extend(
            log.lines()
                .filter(|line| line.contains(NOT_LOWERED))
                .map(str::to_owned),
        );
    }
    said
}

/// A process's priority as the system shows it.
#[derive(Clone, Debug)]
struct Read {
    /// `ps -o ni=`.
    nice: String,
    /// `ps -o pri=`, every time it was read, in order: on macOS 4 for a
    /// process in the background policy (see `pri_readings`).
    pri: Vec<String>,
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
    /// to this user, on Linux; the background policy on macOS, which any
    /// one reading of its priority shows. Panics when the reading needed is
    /// missing, so a failed read never passes.
    fn in_background(&self) -> bool {
        if cfg!(target_os = "macos") {
            self.priorities().any(|pri| pri == "4")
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
            !self.priorities().any(|pri| pri == "4")
        } else {
            let io = self
                .io
                .as_deref()
                .filter(|io| !io.is_empty())
                .unwrap_or_else(|| panic!("the I/O class was read: {self:?}"));
            io == "best-effort: prio 7"
        }
    }

    /// The readings of the priority that found the process still running.
    /// Panics when there is none, so a failed read never passes.
    fn priorities(&self) -> impl Iterator<Item = &str> {
        assert!(
            self.pri.iter().any(|pri| !pri.is_empty()),
            "the priority was read: {self:?}"
        );
        self.pri
            .iter()
            .map(String::as_str)
            .filter(|pri| !pri.is_empty())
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

/// How long, and how often, a macOS worker's priority is read again while
/// it doesn't show the background policy (see `pri_readings`).
const REREAD_FOR: Duration = Duration::from_secs(1);
const REREAD_EVERY: Duration = Duration::from_millis(50);

/// Every reading of `pid`'s `ps -o pri=`: one, and on macOS more, until one
/// shows the background policy's 4, the process is gone or `REREAD_FOR` has
/// passed.
///
/// macOS's `ps -o pri` is the highest current priority of any thread of the
/// process, not its base priority, and XNU raises a thread for a while
/// above it: one that blocks holding a kernel read-write lock is floored at
/// `MINPRI_RWLOCK`, and one in a floor boost (VM faults, the compressor) at
/// `MINPRI_FLOOR`. Both are `BASEPRI_BACKGROUND`, 46, while the background
/// policy holds a thread at `MAXPRI_THROTTLE`, 4
/// (<https://github.com/apple-oss-distributions/xnu/blob/main/osfmk/kern/sched.h>).
/// So a worker in the policy, its threads busy with the disk, can read 46
/// for a moment (#2063): CI read `Read { nice: "19", pri: "46" }` on #2056.
/// A promotion ends as the thread lets go of the lock or leaves the boost,
/// so a later reading shows 4. A worker outside the policy never reads 4,
/// which only a throttled thread runs at (a nice-19 process outside the
/// policy reads 12 or 31), so it still fails, after `REREAD_FOR`.
fn pri_readings(pid: &str) -> Vec<String> {
    let mut readings = vec![ps("pri", pid)];
    if cfg!(target_os = "macos") {
        let until = Instant::now() + REREAD_FOR;
        while readings
            .last()
            .is_some_and(|pri| !pri.is_empty() && pri != "4")
            && Instant::now() < until
        {
            std::thread::sleep(REREAD_EVERY);
            readings.push(ps("pri", pid));
        }
    }
    readings
}

/// Reads `pid` from the system, while it runs.
fn read(pid: &str) -> Read {
    Read {
        nice: ps("ni", pid),
        pri: pri_readings(pid),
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

#[given("the system's tools to lower a process aren't installed")]
fn tools_missing(agent: &mut Agent) {
    agent.priority.tools_missing = true;
}

/// One warning, for the one part a nice of the agent's own asks for: the
/// part and the reason, never the system's words (#2064).
#[then(
    "the operation warns that the hook's processor priority wasn't lowered because a tool is missing"
)]
async fn warns_not_lowered(agent: &mut Agent) {
    let detail = GetOperation::new(agent.store().await)
        .get(agent.operation().id())
        .await
        .expect("the history answers")
        .expect("the operation is in the history");
    assert_eq!(
        detail.warnings,
        [Warning {
            kind: WarningKind::PriorityNotLowered,
            item: Some("cpu".to_owned()),
            during: "hook".to_owned(),
            detail: "tool-missing".to_owned(),
        }]
    );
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
    agent.priority.capture_the_log();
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
    agent.priority.capture_the_log();
    let port: Arc<dyn ProcessPriority> = if agent.priority.tools_missing {
        Arc::new(FakeProcessPriority::refusing())
    } else {
        Arc::new(SystemPriority)
    };
    agent.hooks.runner =
        Arc::new(ProcessHookRunner::new().with_priority(port, agent.priority.current()));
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

/// What the hook wrote of itself. Its priority is read once, with no
/// re-read as a worker's (`pri_readings`): a kernel promotion only raises a
/// thread, so it can't turn a reading into the background policy's 4, and
/// every hook scenario expects a reading other than 4. Nor is the hook likely to
/// be promoted when it is read: its one thread waits for that `ps`, holding
/// no lock.
fn the_hook(agent: &Agent) -> Read {
    let file = |name: &str| {
        std::fs::read_to_string(agent.scratch().join(name))
            .ok()
            .map(|text| text.trim().to_owned())
    };
    Read {
        nice: file("hook-ni").expect("the hook ran"),
        pri: vec![file("hook-pri").unwrap_or_default()],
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
    let said = not_lowered(agent);
    assert_eq!(read.nice, want, "{read:?}; logged as not lowered: {said:?}");
    if cfg!(target_os = "linux") {
        assert_eq!(
            read.stat_nice(),
            Some(want),
            "{read:?}; logged as not lowered: {said:?}"
        );
    }
}

#[then(regex = r"^(its worker|the hook) ran with background I/O$")]
fn ran_in_background(agent: &mut Agent, process: String) {
    let read = which(agent, &process);
    let said = not_lowered(agent);
    assert!(
        read.in_background(),
        "{read:?}; logged as not lowered: {said:?}"
    );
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
