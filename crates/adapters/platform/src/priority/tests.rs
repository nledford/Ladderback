use std::process::Child;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard, mpsc};
use std::time::Instant;

use app::contract::process_priority::{self, ProcessPriorityHarness};
use domain::planning::Nice;

use super::*;

/// The spawn gate is the process's own, and `cargo test` (as `cargo mutants`
/// runs it) runs this file's tests on threads of one process: a test that
/// holds the gate a long while would hold up the starts of the others and
/// land in their measures. Such a test runs [`alone`]; every other one that
/// starts a tool or process, or measures time, runs [`beside_others`].
/// (nextest runs each test in a process of its own.)
static GATE_HOLDERS: RwLock<()> = RwLock::new(());

/// Waits until no other test that starts a tool or process, or measures
/// time, runs, and keeps them waiting until the guard is dropped.
fn alone() -> RwLockWriteGuard<'static, ()> {
    GATE_HOLDERS.write().unwrap_or_else(PoisonError::into_inner)
}

/// Waits while a test runs [`alone`], and keeps the next one from starting
/// until the guard is dropped.
fn beside_others() -> RwLockReadGuard<'static, ()> {
    GATE_HOLDERS.read().unwrap_or_else(PoisonError::into_inner)
}

/// What a machine without the tools can't run.
fn missing_tool() -> Option<&'static str> {
    let installed = |paths: &[&str]| paths.iter().any(|path| Path::new(path).is_file());
    if !installed(RENICE) {
        return Some("renice");
    }
    #[cfg(target_os = "linux")]
    if !installed(IONICE) {
        return Some("ionice");
    }
    #[cfg(target_os = "macos")]
    if !installed(TASKPOLICY) {
        return Some("taskpolicy");
    }
    None
}

/// Children that sleep until the harness is dropped.
#[derive(Default)]
struct Sleepers(Mutex<Vec<Child>>);

impl Sleepers {
    fn start(&self) -> u32 {
        let child = Command::new("/bin/sleep")
            .arg("60")
            .stdin(Stdio::null())
            .spawn()
            .unwrap();
        let pid = child.id();
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(child);
        pid
    }
}

impl Drop for Sleepers {
    fn drop(&mut self) {
        for child in self
            .0
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner)
            .iter_mut()
        {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

struct Harness {
    sleepers: Sleepers,
}

/// The nice this test run started at, which its children inherit: 0
/// unless it was started under `nice`.
fn starting_nice() -> u8 {
    current_nice(std::process::id())
        .and_then(|nice| u8::try_from(nice).ok())
        .unwrap_or(0)
}

impl ProcessPriorityHarness for Harness {
    fn port(&self) -> &dyn ProcessPriority {
        &SystemPriority
    }

    fn live(&self) -> u32 {
        self.sleepers.start()
    }

    fn gone(&self) -> u32 {
        let mut child = Command::new("/bin/sh")
            .args(["-c", "exit 0"])
            .spawn()
            .unwrap();
        child.wait().unwrap();
        child.id()
    }

    fn starting_nice(&self) -> u8 {
        starting_nice()
    }
}

#[test]
fn the_system_priority_meets_the_process_priority_contract() {
    let _beside = beside_others();
    if let Some(tool) = missing_tool() {
        testkit::skip!("{tool} isn't installed here");
    }
    process_priority::run(&Harness {
        sleepers: Sleepers::default(),
    });
}

/// One column of `ps` for `pid`, trimmed.
fn ps(column: &str, pid: u32) -> String {
    let out = Command::new("ps")
        .args(["-o", &format!("{column}="), "-p", &pid.to_string()])
        .output()
        .unwrap();
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

/// What `ionice -p` says of `pid`, through the first `ionice` there is, as
/// the adapter finds it.
#[cfg(target_os = "linux")]
fn io_class(pid: u32) -> String {
    let tool = IONICE
        .iter()
        .find(|path| Path::new(path).is_file())
        .expect("ionice is installed");
    let out = Command::new(tool)
        .args(["-p", &pid.to_string()])
        .output()
        .unwrap();
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

#[test]
fn a_backup_sent_to_the_background_runs_at_the_politest_nice_and_background_io() {
    let _beside = beside_others();
    use domain::planning::{BackgroundWork, Priority};

    if let Some(tool) = missing_tool() {
        testkit::skip!("{tool} isn't installed here");
    }
    let sleepers = Sleepers::default();
    let pid = sleepers.start();
    let lowering = Priority::Background.lowering(BackgroundWork::Backup);
    assert_eq!(SystemPriority.lower(pid, lowering), Vec::new());
    assert_eq!(ps("ni", pid), "19");
    // The idle class, or the lowest best-effort level where the kernel
    // refuses the idle class to this user.
    #[cfg(target_os = "linux")]
    {
        let class = io_class(pid);
        assert!(class == "idle" || class == "best-effort: prio 7", "{class}");
    }
    // The background policy shows as a priority of 4.
    #[cfg(target_os = "macos")]
    assert_eq!(ps("pri", pid), "4");
}

/// Maintenance holds the repository's lock: its disk keeps its turn, and
/// on macOS it stays out of the background policy, which throttles the
/// network too (decision 209).
#[test]
fn maintenance_sent_to_the_background_keeps_its_turn_at_the_disk() {
    let _beside = beside_others();
    use domain::planning::{BackgroundWork, Priority};

    if let Some(tool) = missing_tool() {
        testkit::skip!("{tool} isn't installed here");
    }
    let sleepers = Sleepers::default();
    let pid = sleepers.start();
    let lowering = Priority::Background.lowering(BackgroundWork::Maintenance);
    assert_eq!(SystemPriority.lower(pid, lowering), Vec::new());
    assert_eq!(ps("ni", pid), "19");
    #[cfg(target_os = "linux")]
    assert_eq!(io_class(pid), "best-effort: prio 7");
    #[cfg(target_os = "macos")]
    assert_ne!(ps("pri", pid), "4", "not in the background policy");
}

#[test]
fn a_process_given_a_nice_runs_at_it_and_nothing_else() {
    let _beside = beside_others();
    if let Some(tool) = missing_tool() {
        testkit::skip!("{tool} isn't installed here");
    }
    if starting_nice() >= 7 {
        testkit::skip!(
            "this run started at nice {}, politer than 7",
            starting_nice()
        );
    }
    let sleepers = Sleepers::default();
    let pid = sleepers.start();
    let seven = Nice::new(7).unwrap();
    let lowering = Lowering {
        nice: seven,
        disk: DiskPriority::AsStarted,
    };
    assert_eq!(SystemPriority.lower(pid, lowering), Vec::new());
    assert_eq!(ps("ni", pid), "7");
    #[cfg(target_os = "macos")]
    assert_ne!(ps("pri", pid), "4", "not in the background policy");
}

/// A process already politer than asked is left there, with no refusal: a
/// service started at `Nice=10` with `nice = 5` (#2041).
#[test]
fn a_process_politer_than_asked_stays_as_it_is_without_a_refusal() {
    let _beside = beside_others();
    if let Some(tool) = missing_tool() {
        testkit::skip!("{tool} isn't installed here");
    }
    let sleepers = Sleepers::default();
    let pid = sleepers.start();
    let at = |value| Lowering {
        nice: Nice::new(value).unwrap(),
        disk: DiskPriority::AsStarted,
    };
    assert_eq!(SystemPriority.lower(pid, at(19)), Vec::new());
    assert_eq!(SystemPriority.lower(pid, at(5)), Vec::new());
    assert_eq!(ps("ni", pid), "19");
}

#[test]
fn a_tool_that_isnt_there_is_a_refusal_that_names_it() {
    let _beside = beside_others();
    let refused = run_tool(&["/nonexistent/renice"], &["19".to_owned()]).unwrap_err();
    assert_eq!(refused.detail, "/nonexistent/renice isn't installed");
}

#[test]
fn a_tool_that_fails_is_refused_in_its_own_words() {
    let _beside = beside_others();
    let refused = run_tool(
        &["/bin/sh"],
        &["-c".to_owned(), "echo '  no way' >&2; exit 1".to_owned()],
    )
    .unwrap_err();
    assert_eq!(refused.detail, "no way");
}

#[test]
fn a_tool_that_succeeds_gives_what_it_wrote() {
    let _beside = beside_others();
    let said = run_tool(&["/bin/sh"], &["-c".to_owned(), "echo ' 12'".to_owned()]).unwrap();
    assert_eq!(said, " 12\n");
}

#[test]
fn a_tool_that_hangs_is_stopped_at_the_limit() {
    let _beside = beside_others();
    let started = Instant::now();
    let refused = run_tool(&["/bin/sleep"], &["30".to_owned()]).unwrap_err();
    assert_eq!(refused.detail, "/bin/sleep didn't end within 2 s");
    assert!(started.elapsed() < TOOL_LIMIT + Duration::from_secs(3));
}

/// Each way a tool fails is its own closed reason, which a person reads
/// on the operation, while the tool's words go to the log alone (#2064).
#[test]
fn each_way_a_tool_fails_is_its_own_reason() {
    let _beside = beside_others();
    let missing = run_tool(&["/nonexistent/renice"], &["19".to_owned()]).unwrap_err();
    assert_eq!(missing.reason, RefusalReason::ToolMissing);
    let said_no = run_tool(&["/bin/sh"], &["-c".to_owned(), "exit 1".to_owned()]).unwrap_err();
    assert_eq!(said_no.reason, RefusalReason::Refused);
    let unanswered =
        run_at("/bin/sleep", &["30".to_owned()], Duration::from_millis(200)).unwrap_err();
    assert_eq!(unanswered.reason, RefusalReason::TimedOut);
    let refusal = unanswered.of(PriorityPart::BackgroundPolicy);
    assert_eq!(refusal.reason, RefusalReason::TimedOut);
    assert_eq!(refusal.part, PriorityPart::BackgroundPolicy);
}

/// Each try of each part, as the tool's arguments.
fn tries(asked: &[Ask]) -> Vec<(PriorityPart, Vec<String>)> {
    asked
        .iter()
        .map(|ask| {
            (
                ask.part,
                ask.tries.iter().map(|tool| tool.args.join(" ")).collect(),
            )
        })
        .collect()
}

fn nineteen(disk: DiskPriority) -> Lowering {
    Lowering {
        nice: Nice::POLITEST,
        disk,
    }
}

#[test]
fn a_backups_disk_is_asked_for_the_idle_class_then_the_lowest_best_effort_level() {
    let renice = (PriorityPart::Processor, vec!["19 -p 42".to_owned()]);
    let asked = tries(&asks(42, nineteen(DiskPriority::Idle), Some(0)));
    #[cfg(target_os = "linux")]
    assert_eq!(
        asked,
        [
            renice,
            (
                PriorityPart::Disk,
                vec!["-c 3 -p 42".to_owned(), "-c 2 -n 7 -p 42".to_owned()]
            )
        ]
    );
    #[cfg(target_os = "macos")]
    assert_eq!(
        asked,
        [
            renice,
            (PriorityPart::BackgroundPolicy, vec!["-b -p 42".to_owned()])
        ]
    );
}

#[test]
fn maintenances_disk_is_asked_for_the_lowest_best_effort_level_alone() {
    let renice = (PriorityPart::Processor, vec!["19 -p 42".to_owned()]);
    let asked = tries(&asks(42, nineteen(DiskPriority::LowestBestEffort), None));
    #[cfg(target_os = "linux")]
    assert_eq!(
        asked,
        [
            renice,
            (PriorityPart::Disk, vec!["-c 2 -n 7 -p 42".to_owned()])
        ]
    );
    #[cfg(target_os = "macos")]
    assert_eq!(asked, [renice]);
}

#[test]
fn a_nice_at_or_below_the_current_one_is_not_asked_for() {
    let seven = Lowering {
        nice: Nice::new(7).unwrap(),
        disk: DiskPriority::AsStarted,
    };
    let renice = (PriorityPart::Processor, vec!["7 -p 42".to_owned()]);
    assert_eq!(
        tries(&asks(42, seven, Some(6))),
        std::slice::from_ref(&renice)
    );
    assert_eq!(tries(&asks(42, seven, None)), [renice]);
    assert_eq!(tries(&asks(42, seven, Some(7))), []);
    assert_eq!(tries(&asks(42, seven, Some(10))), []);
    let zero = Lowering {
        nice: Nice::new(0).unwrap(),
        disk: DiskPriority::AsStarted,
    };
    assert_eq!(tries(&asks(42, zero, Some(-5))), []);
}

/// What a machine without the tools that start a command lowered can't
/// run.
fn missing_start_tool() -> Option<&'static str> {
    let installed = |paths: &[&str]| paths.iter().any(|path| Path::new(path).is_file());
    if !installed(NICE) {
        return Some("nice");
    }
    if !installed(TRUE) {
        return Some("true");
    }
    missing_tool()
}

/// Runs `script` in `/bin/sh` started as `start` says, and what it wrote.
fn run_started(start: &LoweredStart, script: &str) -> String {
    let argv: Vec<&str> = start
        .prefix
        .iter()
        .map(String::as_str)
        .chain(["/bin/sh", "-c", script])
        .collect();
    let out = Command::new(argv[0]).args(&argv[1..]).output().unwrap();
    assert!(out.status.success(), "{out:?}");
    String::from_utf8(out.stdout).unwrap()
}

/// A command started at a nice runs at it from its first instruction: it
/// reads its own nice before it does anything else, with no wait (#2041).
#[test]
fn a_command_started_at_a_nice_runs_at_it_from_its_first_instruction() {
    let _beside = beside_others();
    if let Some(tool) = missing_start_tool() {
        testkit::skip!("{tool} isn't installed here");
    }
    let seven = Lowering {
        nice: Nice::new(7).unwrap(),
        disk: DiskPriority::AsStarted,
    };
    let start = SystemPriority.start_lowered(seven);
    assert_eq!(start.refused, Vec::new());
    let said = run_started(&start, "ps -o ni= -p $$; ps -o pri= -p $$");
    let [nice, pri] = said.split_whitespace().collect::<Vec<_>>()[..] else {
        panic!("{said}");
    };
    assert_eq!(nice, 7.max(starting_nice()).to_string());
    if cfg!(target_os = "macos") {
        assert_ne!(pri, "4", "not in the background policy");
    }
}

/// A command started for a backup in the background runs at the politest
/// nice, its disk in the background, from its first instruction.
#[test]
fn a_command_started_in_the_background_has_its_disk_there_from_its_first_instruction() {
    let _beside = beside_others();
    use domain::planning::{BackgroundWork, Priority};

    if let Some(tool) = missing_start_tool() {
        testkit::skip!("{tool} isn't installed here");
    }
    let start = SystemPriority.start_lowered(Priority::Background.lowering(BackgroundWork::Backup));
    assert_eq!(start.refused, Vec::new());
    let said = run_started(&start, "ps -o ni= -p $$; ps -o pri= -p $$");
    let [nice, pri] = said.split_whitespace().collect::<Vec<_>>()[..] else {
        panic!("{said}");
    };
    assert_eq!(nice, "19");
    #[cfg(target_os = "linux")]
    {
        let ionice = find(IONICE).unwrap();
        let class = run_started(&start, &format!("{ionice} -p $$"));
        let class = class.trim();
        assert!(class == "idle" || class == "best-effort: prio 7", "{class}");
    }
    #[cfg(target_os = "macos")]
    assert_eq!(pri, "4");
    let _ = pri;
}

/// Maintenance keeps its turn at the disk when it is started lowered too.
#[test]
fn a_command_started_for_maintenance_keeps_its_turn_at_the_disk() {
    let _beside = beside_others();
    use domain::planning::{BackgroundWork, Priority};

    if let Some(tool) = missing_start_tool() {
        testkit::skip!("{tool} isn't installed here");
    }
    let start =
        SystemPriority.start_lowered(Priority::Background.lowering(BackgroundWork::Maintenance));
    assert_eq!(start.refused, Vec::new());
    #[cfg(target_os = "linux")]
    {
        let ionice = find(IONICE).unwrap();
        let class = run_started(&start, &format!("ps -o ni= -p $$; {ionice} -p $$"));
        assert_eq!(
            class.lines().map(str::trim).collect::<Vec<_>>(),
            ["19", "best-effort: prio 7"]
        );
    }
    #[cfg(target_os = "macos")]
    {
        let said = run_started(&start, "ps -o ni= -p $$; ps -o pri= -p $$");
        let [nice, pri] = said.split_whitespace().collect::<Vec<_>>()[..] else {
            panic!("{said}");
        };
        assert_eq!(nice, "19");
        assert_ne!(pri, "4", "not in the background policy");
    }
}

/// Tools as a probe might have found them: `nice` and the disk's tool
/// there, or refused, in a process whose I/O class isn't idle.
fn starts(own: i32, nice: bool, disk: bool) -> Starts {
    const ARGS: &[&str] = &["-c", "3"];
    let found = |path: &'static str, there: bool| {
        if there {
            Ok(path)
        } else {
            Err(Unlowered::new(
                RefusalReason::ToolMissing,
                format!("{path} isn't installed"),
            ))
        }
    };
    Starts {
        own,
        own_io_idle: false,
        nice: found("/usr/bin/nice", nice),
        idle: Some((
            PriorityPart::Disk,
            found("/usr/bin/ionice", disk).map(|path| Wrapper { path, args: ARGS }),
        )),
        lowest: None,
        settled: true,
    }
}

fn at_nice(nice: i64, disk: DiskPriority) -> Lowering {
    Lowering {
        nice: Nice::new(nice).unwrap(),
        disk,
    }
}

/// `nice` adds to the nice this process runs at, so the step is what is
/// left to the nice asked for; a process already politer asks for none.
#[test]
fn a_start_steps_from_this_process_nice_to_the_one_asked_for() {
    let prefix = |own, nice| starts(own, true, true).start(at_nice(nice, DiskPriority::AsStarted));
    assert_eq!(prefix(0, 7).prefix, ["/usr/bin/nice", "-n", "7", "--"]);
    assert_eq!(prefix(3, 7).prefix, ["/usr/bin/nice", "-n", "4", "--"]);
    assert_eq!(prefix(7, 7), LoweredStart::default());
    assert_eq!(prefix(10, 7), LoweredStart::default());
    assert_eq!(prefix(-5, 0), LoweredStart::default());
}

/// Each tool ends its options with `--`, so nothing after it, the next
/// tool or the hook's program, is read as one of its options.
#[test]
fn a_start_puts_the_disks_tool_after_nice() {
    let start = starts(0, true, true).start(at_nice(19, DiskPriority::Idle));
    assert_eq!(
        start,
        LoweredStart {
            prefix: [
                "/usr/bin/nice",
                "-n",
                "19",
                "--",
                "/usr/bin/ionice",
                "-c",
                "3",
                "--"
            ]
            .map(str::to_owned)
            .to_vec(),
            refused: Vec::new(),
        }
    );
}

/// A tool that wasn't found, or that the system refused when it was tried,
/// is left out, and its part refused in its words.
#[test]
fn a_start_leaves_out_each_tool_it_cant_use_and_refuses_its_part() {
    let start = starts(0, false, false).start(at_nice(19, DiskPriority::Idle));
    assert_eq!(
        start,
        LoweredStart {
            prefix: Vec::new(),
            refused: vec![
                PriorityRefusal {
                    part: PriorityPart::Processor,
                    reason: RefusalReason::ToolMissing,
                    detail: "/usr/bin/nice isn't installed".to_owned(),
                },
                PriorityRefusal {
                    part: PriorityPart::Disk,
                    reason: RefusalReason::ToolMissing,
                    detail: "/usr/bin/ionice isn't installed".to_owned(),
                },
            ],
        }
    );
    let disk_only = starts(0, false, true).start(at_nice(19, DiskPriority::Idle));
    assert_eq!(disk_only.prefix, ["/usr/bin/ionice", "-c", "3", "--"]);
    assert_eq!(disk_only.refused.len(), 1);
}

/// Where the platform has nothing for a disk priority, nothing is asked.
#[test]
fn a_disk_priority_the_platform_has_nothing_for_asks_for_nothing() {
    let start = starts(0, true, true).start(at_nice(0, DiskPriority::LowestBestEffort));
    assert_eq!(start, LoweredStart::default());
}

/// The wait for the spawn gate counts against the tool's limit: a start
/// elsewhere that stalls while it holds the gate can't hold a tool, and so
/// a worker's start, past it, and a tool given up on is never started once
/// the gate comes free (#2041).
#[test]
fn a_tool_the_spawn_gate_keeps_waiting_is_refused_at_the_limit_and_never_runs() {
    let _alone = alone();
    let dir = tempfile::tempdir().unwrap();
    let ran = dir.path().join("ran");
    let (held, holding) = std::sync::mpsc::channel();
    let holder = std::thread::spawn(move || {
        spawn_gate::hold(|| {
            held.send(()).unwrap();
            std::thread::sleep(Duration::from_millis(1500));
        });
    });
    holding.recv().unwrap();
    let started = Instant::now();
    let refused = run_at(
        "/bin/sh",
        &["-c".to_owned(), format!("touch '{}'", ran.display())],
        Duration::from_millis(200),
    )
    .unwrap_err();
    assert!(
        started.elapsed() < Duration::from_millis(1500),
        "{:?}",
        started.elapsed()
    );
    assert_eq!(
        refused.detail,
        "/bin/sh didn't start within 0.2 s: another start held the spawn gate, or its own stalled"
    );
    holder.join().unwrap();
    std::thread::sleep(Duration::from_millis(500));
    assert!(!ran.exists(), "the tool ran after it was given up on");
}

/// A process whose I/O class is idle already, as under a service started
/// with `IOSchedulingClass=idle`, isn't raised to the lowest best-effort
/// level, as a nice already politer isn't raised either; the idle class
/// itself, and nothing, are asked as they are.
#[test]
fn a_disk_already_idle_is_not_raised_to_the_lowest_best_effort_level() {
    assert_eq!(
        not_raised(DiskPriority::LowestBestEffort, true),
        DiskPriority::AsStarted
    );
    assert_eq!(
        not_raised(DiskPriority::LowestBestEffort, false),
        DiskPriority::LowestBestEffort
    );
    assert_eq!(not_raised(DiskPriority::Idle, true), DiskPriority::Idle);
    assert_eq!(
        not_raised(DiskPriority::AsStarted, false),
        DiskPriority::AsStarted
    );
}

/// A start from a process whose I/O class is idle leaves the disk's tool
/// out where it asks for the lowest best-effort level, and with no
/// refusal: the hook inherits the idle class, politer than asked.
#[test]
fn a_start_from_an_idle_process_leaves_its_disk_idle() {
    const LOWEST: &[&str] = &["-t", "-c", "2", "-n", "7"];
    let mut starts = starts(19, true, true);
    starts.lowest = Some((
        PriorityPart::Disk,
        Ok(Wrapper {
            path: "/usr/bin/ionice",
            args: LOWEST,
        }),
    ));
    let lowest = at_nice(19, DiskPriority::LowestBestEffort);
    assert_eq!(
        starts.start(lowest).prefix,
        ["/usr/bin/ionice", "-t", "-c", "2", "-n", "7", "--"]
    );
    starts.own_io_idle = true;
    assert_eq!(starts.start(lowest), LoweredStart::default());
}

/// A probe in which a tool didn't answer in time is used once and tried
/// again at the next start; one in which every tool answered is kept, and
/// nothing is tried again.
#[test]
fn a_probe_a_tool_didnt_answer_is_tried_again_and_a_settled_one_kept() {
    let cache = Mutex::new(None);
    let probes = std::cell::Cell::new(0);
    let probe = |settled: bool| {
        probes.set(probes.get() + 1);
        let mut found = starts(0, settled, true);
        found.settled = settled;
        found
    };
    assert!(known(&cache, || probe(false)).nice.is_err());
    assert!(known(&cache, || probe(true)).nice.is_ok());
    assert!(known(&cache, || probe(false)).nice.is_ok());
    assert_eq!(probes.get(), 2);
}

/// A probe made while the spawn gate is held past the tools' limit, as at
/// the daemon's start behind a start that stalls, isn't kept: the next
/// start, once the gate is free, tries the tools again and finds them.
/// (The first probe's limit is short, so the gate is held for less than
/// another test's tool waits for it.)
#[test]
fn a_probe_behind_a_held_gate_is_tried_again_once_the_gate_is_free() {
    let _alone = alone();
    if let Some(tool) = missing_start_tool() {
        testkit::skip!("{tool} isn't installed here");
    }
    let cache = Mutex::new(None);
    let (held, holding) = std::sync::mpsc::channel();
    let holder = std::thread::spawn(move || {
        spawn_gate::hold(|| {
            held.send(()).unwrap();
            std::thread::sleep(Duration::from_millis(600));
        });
    });
    holding.recv().unwrap();
    let first = known(&cache, || Starts::probe_within(Duration::from_millis(200)));
    holder.join().unwrap();
    assert!(!first.settled, "{first:?}");
    let second = known(&cache, Starts::probe);
    assert!(second.settled, "{second:?}");
    assert!(second.nice.is_ok(), "{second:?}");
    assert!(
        cache
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_some()
    );
}

/// The `ionice` a hook starts behind takes `-t`, so a class the kernel
/// refuses as it starts the hook still runs the hook, at the class it
/// started with, rather than failing it; the probe finds that this
/// `ionice` takes `-t`.
#[cfg(target_os = "linux")]
#[test]
fn a_hooks_ionice_runs_it_even_where_its_class_is_refused() {
    let _beside = beside_others();
    if let Some(tool) = missing_start_tool() {
        testkit::skip!("{tool} isn't installed here");
    }
    let mut probing = Probing::new(TOOL_LIMIT);
    let (idle, lowest) = disk_wrappers(&mut probing);
    assert!(probing.settled);
    let args = |wrapping: Wrapping| wrapping.map(|(_, wrapper)| wrapper.map(|found| found.args));
    assert_eq!(args(lowest), Some(Ok(&["-t", "-c", "2", "-n", "7"][..])));
    let idle = args(idle);
    assert!(
        idle == Some(Ok(&["-t", "-c", "3"][..]))
            || idle == Some(Ok(&["-t", "-c", "2", "-n", "7"][..])),
        "{idle:?}"
    );
}

/// A worker whose I/O class is idle already is left there by maintenance's
/// lowering, not raised to the lowest best-effort level.
#[cfg(target_os = "linux")]
#[test]
fn maintenance_leaves_a_process_already_idle_on_the_disk_there() {
    let _beside = beside_others();
    if let Some(tool) = missing_tool() {
        testkit::skip!("{tool} isn't installed here");
    }
    let ionice = find(IONICE).unwrap();
    let mut idle = Command::new(ionice)
        .args(["-c", "3", "--", "/bin/sleep", "60"])
        .stdin(Stdio::null())
        .spawn()
        .unwrap();
    let pid = idle.id();
    // `ionice` has replaced itself with `sleep` once it reads as idle.
    let deadline = Instant::now() + Duration::from_secs(5);
    while io_class(pid) != "idle" && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    let refused = SystemPriority.lower(pid, nineteen(DiskPriority::LowestBestEffort));
    let class = io_class(pid);
    let _ = idle.kill();
    let _ = idle.wait();
    assert_eq!(refused, Vec::new());
    assert_eq!(class, "idle");
}

#[test]
fn probe_keeps_what_it_found_for_the_next_start() {
    let _alone = alone();
    if let Some(tool) = missing_start_tool() {
        testkit::skip!("{tool} isn't installed here");
    }
    let before = STARTS.lock().unwrap_or_else(PoisonError::into_inner).take();
    SystemPriority.probe();
    let probed = STARTS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    *STARTS.lock().unwrap_or_else(PoisonError::into_inner) = before;
    let probed = probed.expect("probe kept what it found");
    assert!(probed.settled, "{probed:?}");
}

#[test]
fn a_tool_given_up_on_before_it_starts_never_starts() {
    let _alone = alone();
    let dir = tempfile::tempdir().unwrap();
    let ran = dir.path().join("ran");
    let given_up = AtomicBool::new(true);
    let started = AtomicBool::new(false);
    let args = vec!["-c".to_owned(), format!("touch '{}'", ran.display())];
    let error = run_until_given_up("/bin/sh", &args, &given_up, &started).unwrap_err();
    assert!(
        error.contains("was given up on before it started"),
        "{error}"
    );
    assert!(!started.load(Ordering::SeqCst));
    assert!(!ran.exists(), "the tool ran after it was given up on");
}

#[test]
fn a_tool_given_up_on_while_the_gate_is_held_returns_without_waiting() {
    let _alone = alone();
    let dir = tempfile::tempdir().unwrap();
    let ran = dir.path().join("ran");
    let (held, holding) = mpsc::channel();
    let holder = std::thread::spawn(move || {
        spawn_gate::hold(|| {
            held.send(()).unwrap();
            std::thread::sleep(Duration::from_millis(500));
        });
    });
    holding.recv().unwrap();
    let given_up = AtomicBool::new(true);
    let started = AtomicBool::new(false);
    let args = vec!["-c".to_owned(), format!("touch '{}'", ran.display())];
    let at = Instant::now();
    let result = run_until_given_up("/bin/sh", &args, &given_up, &started);
    let elapsed = at.elapsed();
    holder.join().unwrap();
    assert!(elapsed < Duration::from_millis(250), "{elapsed:?}");
    let error = result.unwrap_err();
    assert!(
        error.contains("was given up on before it started"),
        "{error}"
    );
    assert!(!started.load(Ordering::SeqCst));
    assert!(!ran.exists(), "the tool ran after it was given up on");
}

#[test]
fn a_tool_given_up_on_while_running_is_killed_and_refused() {
    let _alone = alone();
    let given_up = std::sync::Arc::new(AtomicBool::new(false));
    let started = std::sync::Arc::new(AtomicBool::new(false));
    let (done, outcome) = mpsc::channel();
    let caller = {
        let given_up = std::sync::Arc::clone(&given_up);
        let started = std::sync::Arc::clone(&started);
        std::thread::spawn(move || {
            let _ = done.send(run_until_given_up(
                "/bin/sleep",
                &["1".to_owned()],
                &given_up,
                &started,
            ));
        })
    };
    let deadline = Instant::now() + Duration::from_secs(2);
    while !started.load(Ordering::SeqCst) {
        assert!(Instant::now() < deadline, "the tool never started");
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(
        outcome.recv_timeout(Duration::from_millis(100)).is_err(),
        "the tool ended before it was given up on"
    );
    let at = Instant::now();
    given_up.store(true, Ordering::SeqCst);
    let result = outcome
        .recv_timeout(Duration::from_millis(600))
        .expect("the tool didn't end after it was given up on");
    let elapsed = at.elapsed();
    let _ = caller.join();
    assert!(elapsed < Duration::from_millis(300), "{elapsed:?}");
    let error = result.unwrap_err();
    assert!(error.contains("was given up on before it ended"), "{error}");
}

#[test]
fn a_tool_that_fails_without_stderr_names_its_exit_status() {
    let _beside = beside_others();
    let refused = run_tool(&["/bin/sh"], &["-c".to_owned(), "exit 3".to_owned()]).unwrap_err();
    assert_eq!(refused.detail, "/bin/sh ended with exit status: 3");
}
