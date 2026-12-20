//! Steps for `features/desktop/tray_state.feature`: the tray following a
//! fake daemon through `FollowDaemon`, on an auto-advancing clock of its
//! own, so a backoff passes at once and is read back from when each try
//! reached the daemon.

use std::sync::Arc;

use app::fakes::{FakeClock, FakeDaemonFeed, FakeDataFolderHolder};
use app::ports::Clock;
use app::tray::FollowDaemon;
use cucumber::gherkin::Step;
use cucumber::{given, then, when};
use domain::desktop::builds::{Build, Commit, Older};
use domain::desktop::not_answering::{CantRead, LockHolder, ProcessId};
use domain::desktop::tray_state::{
    Activity, Attention, DaemonStatus, Live, LiveOperation, Outcome, PlanReading, Progress,
    ProgressUnit, RunKind, Scope, SkippedMaintenance, TrayState,
};
use domain::execution::OperationKind;
use domain::execution::full_disk_access::FullDiskAccess;
use domain::execution::plan_state::PlanState;
use domain::planning::ScheduledMaintenance;
use domain::updates::Version;
use domain::{OperationId, PlanId, RepositoryAlias, SignedDuration, Timestamp, Uuid};

use super::Agent;

/// The process the installed service runs in these scenarios.
const SERVICE: u32 = 4100;

/// The tray, the daemon it follows, and the data folder's lock.
pub struct TrayWorld {
    clock: Arc<FakeClock>,
    /// Made at first use, so a scenario says first what it runs.
    daemon: Option<Arc<FakeDaemonFeed>>,
    holder: Arc<FakeDataFolderHolder>,
    /// What the daemon's status shows, as the steps built it.
    status: DaemonStatus,
    /// The tray's own build, when a step named one.
    build: Option<Build>,
    follow: Option<FollowDaemon>,
    state: Option<TrayState>,
    started_at: Option<Timestamp>,
    /// How many times the tray waited for what comes next.
    waits: usize,
    /// The operations the steps added, numbered from 1.
    operations: u128,
}

impl Default for TrayWorld {
    fn default() -> Self {
        let clock = Arc::new(FakeClock::auto_advancing(
            Timestamp::from_second(1_800_000_000).unwrap(),
        ));
        let status = DaemonStatus {
            plans: Vec::new(),
            operations: Vec::new(),
            unreadable_repositories: Vec::new(),
            repository_attention: Vec::new(),
            skipped_maintenance: Vec::new(),
            full_disk_access: None,
            review_at: None,
        };
        Self {
            daemon: None,
            holder: Arc::new(FakeDataFolderHolder::new(LockHolder::Free)),
            clock,
            status,
            build: None,
            follow: None,
            state: None,
            started_at: None,
            waits: 0,
            operations: 0,
        }
    }
}

impl TrayWorld {
    fn daemon(&mut self) -> Arc<FakeDaemonFeed> {
        if self.daemon.is_none() {
            self.daemon = Some(Arc::new(FakeDaemonFeed::new(
                build_named("0.6.0"),
                self.status.clone(),
                self.clock.clone(),
            )));
        }
        self.daemon.clone().expect("made above")
    }

    fn tray_build(&mut self) -> Build {
        self.build.clone().unwrap_or_else(|| build_named("0.6.0"))
    }

    fn state(&self) -> &TrayState {
        self.state.as_ref().expect("the tray has started")
    }

    fn follow(&mut self) -> &mut FollowDaemon {
        self.follow.as_mut().expect("the tray has started")
    }

    async fn next(&mut self) {
        self.waits += 1;
        let state = self.follow().next().await;
        self.state = Some(state);
    }

    /// The daemon's status shows what the steps built, with no event.
    fn shown(&mut self) {
        self.daemon().set_status(self.status.clone());
    }

    fn operation(&self) -> OperationId {
        OperationId::from_uuid(Uuid::from_u128(self.operations))
    }

    fn add_operation(&mut self, kind: OperationKind, live: Live) {
        self.operations += 1;
        let operation = self.operation();
        self.status.operations.insert(
            0,
            LiveOperation {
                operation,
                kind,
                live,
            },
        );
    }

    fn set_plan(&mut self, plan: &str, state: Option<PlanState>) {
        let plan = PlanId::parse(plan).unwrap();
        match self.status.plans.iter_mut().find(|p| p.plan == plan) {
            Some(reading) => reading.state = state,
            None => self.status.plans.push(PlanReading { plan, state }),
        }
    }
}

/// A build as the scenarios write it: `0.6.0` is a clean release,
/// `0.6.0+3f937cf` a clean build between releases, `.dirty` after it one
/// with changes, and `0.6.0 with no commit` one built without a commit.
fn build_named(text: &str) -> Build {
    if let Some(version) = text.strip_suffix(" with no commit") {
        return Build {
            version: Version::parse(version).unwrap(),
            commit: None,
            dirty: false,
            release: false,
        };
    }
    match text.split_once('+') {
        None => Build {
            version: Version::parse(text).unwrap(),
            commit: Some(Commit::parse("aaaaaaa").unwrap()),
            dirty: false,
            release: true,
        },
        Some((version, rest)) => {
            let (hash, dirty) = rest
                .strip_suffix(".dirty")
                .map_or((rest, false), |hash| (hash, true));
            Build {
                version: Version::parse(version).unwrap(),
                commit: Some(Commit::parse(hash).unwrap()),
                dirty,
                release: false,
            }
        }
    }
}

fn plan_state_named(name: &str) -> PlanState {
    match name {
        "OK" => PlanState::Ok,
        "failed" => PlanState::Failed,
        "overdue" => PlanState::Overdue,
        "backed up with warnings" => PlanState::BackedUpWithWarnings,
        "never run" => PlanState::NeverRun,
        "no schedule" => PlanState::NoSchedule,
        other => panic!("no plan state is named {other}"),
    }
}

fn kind_named(name: &str) -> OperationKind {
    match name {
        "backup" => OperationKind::Backup,
        "check" => OperationKind::Check,
        "prune" => OperationKind::Prune,
        "restore" => OperationKind::Restore,
        "download" => OperationKind::Download,
        other => panic!("no operation is named {other}"),
    }
}

fn run_kind_named(name: &str) -> RunKind {
    match name {
        "a backup" => RunKind::Backup,
        "maintenance" => RunKind::Maintenance,
        "a restore" => RunKind::Restore,
        other => panic!("no kind of run is named {other}"),
    }
}

/// The quoted names in `text`, in order: `"home" and "photos"`.
fn quoted(text: &str) -> Vec<String> {
    text.split('"')
        .skip(1)
        .step_by(2)
        .map(str::to_owned)
        .collect()
}

fn plans(text: &str) -> Vec<PlanId> {
    quoted(text)
        .iter()
        .map(|name| PlanId::parse(name).unwrap())
        .collect()
}

fn alias(name: &str) -> RepositoryAlias {
    RepositoryAlias::parse(name).unwrap()
}

fn attention_named(text: &str) -> Attention {
    if text == "Full Disk Access is missing" {
        return Attention::FullDiskAccessMissing;
    }
    let name = quoted(text).pop().expect("a quoted name");
    if text.ends_with("can't be read") {
        Attention::RepositoryUnreadable(alias(&name))
    } else if text.ends_with("needs attention") {
        Attention::RepositoryNeedsAttention(alias(&name))
    } else if text.ends_with("is overdue") {
        Attention::Overdue(PlanId::parse(&name).unwrap())
    } else if text.ends_with("skipped three times in a row") {
        Attention::MaintenanceSkipped(SkippedMaintenance {
            repository: alias(&name),
            kind: maintenance_named(text),
        })
    } else {
        panic!("no reason to need attention reads {text}")
    }
}

/// The kind of scheduled maintenance `text` names: its checks or prunes.
fn maintenance_named(text: &str) -> ScheduledMaintenance {
    if text.contains("checks") {
        ScheduledMaintenance::Check
    } else if text.contains("prunes") {
        ScheduledMaintenance::Prune
    } else {
        panic!("no scheduled maintenance is named in {text}")
    }
}

fn seconds(text: &str) -> i64 {
    text.trim_end_matches(" seconds")
        .trim_end_matches(" second")
        .parse()
        .unwrap()
}

#[given(regex = r#"^Ladderback has a plan "([^"]+)" whose state is (.+)$"#)]
async fn a_plan(agent: &mut Agent, plan: String, state: String) {
    agent.tray.set_plan(&plan, Some(plan_state_named(&state)));
    agent.tray.shown();
}

#[given(expr = "Ladderback has a plan {string} whose state the tray doesn't know")]
async fn a_plan_of_an_unknown_state(agent: &mut Agent, plan: String) {
    agent.tray.set_plan(&plan, None);
    agent.tray.shown();
}

#[given(
    regex = r#"^the repository "([^"]+)" had its scheduled (checks|prunes) skipped three times in a row$"#
)]
async fn maintenance_skipped(agent: &mut Agent, name: String, kind: String) {
    agent
        .tray
        .status
        .skipped_maintenance
        .push(SkippedMaintenance {
            repository: alias(&name),
            kind: maintenance_named(&kind),
        });
    agent.tray.shown();
}

#[given("Ladderback answers with a status the tray can't read")]
async fn garbled(agent: &mut Agent) {
    agent.tray.daemon().garble_status();
}

#[given("Ladderback has no plans")]
async fn no_plans(agent: &mut Agent) {
    agent.tray.status.plans.clear();
    agent.tray.shown();
}

#[given(regex = r"^an? (backup|check|prune|restore|download) is (queued|running)$")]
async fn an_operation(agent: &mut Agent, kind: String, live: String) {
    let live = if live == "queued" {
        Live::Queued
    } else {
        Live::Running
    };
    agent.tray.add_operation(kind_named(&kind), live);
    agent.tray.shown();
}

#[given(regex = r"^Full Disk Access is (missing|granted)$")]
async fn full_disk_access(agent: &mut Agent, found: String) {
    agent.tray.status.full_disk_access = Some(if found == "missing" {
        FullDiskAccess::Missing
    } else {
        FullDiskAccess::Granted
    });
    agent.tray.shown();
}

#[given(expr = "the repository {string} can't be read")]
async fn repository_unreadable(agent: &mut Agent, name: String) {
    agent.tray.status.unreadable_repositories.push(alias(&name));
    agent.tray.shown();
}

#[given(expr = "the repository {string} needs attention")]
async fn repository_attention(agent: &mut Agent, name: String) {
    agent.tray.status.repository_attention.push(alias(&name));
    agent.tray.shown();
}

#[given(expr = "Ladderback's status changes on its own in {int} minutes")]
async fn status_review(agent: &mut Agent, minutes: i64) {
    let at = agent.tray.clock.now() + SignedDuration::from_mins(minutes);
    agent.tray.status.review_at = Some(at);
    agent.tray.shown();
}

#[given("Ladderback is stopped")]
async fn stopped(agent: &mut Agent) {
    agent.tray.daemon().stop();
    agent.tray.holder.set(LockHolder::Free);
}

#[given(expr = "Ladderback doesn't answer and its service took the data folder {int} seconds ago")]
async fn service_starting(agent: &mut Agent, ago: i64) {
    let since = agent.tray.clock.now() - SignedDuration::from_secs(ago);
    agent.tray.daemon().stop();
    agent.tray.holder.set(LockHolder::Held {
        process: Some(ProcessId::new(SERVICE)),
        since: Some(since),
    });
    agent.tray.holder.set_service(Some(ProcessId::new(SERVICE)));
}

#[given("Ladderback doesn't answer and its data folder's lock can't be read")]
async fn lock_unreadable(agent: &mut Agent) {
    agent.tray.daemon().stop();
    agent.tray.holder.set(LockHolder::Unreadable);
}

#[given("Ladderback doesn't answer and a process the lock doesn't name holds the data folder")]
async fn unnamed_holder(agent: &mut Agent) {
    agent.tray.daemon().stop();
    agent.tray.holder.set(LockHolder::Held {
        process: None,
        since: None,
    });
    agent.tray.holder.set_service(Some(ProcessId::new(SERVICE)));
}

#[given(
    "Ladderback doesn't answer and its service holds the data folder since a time the lock doesn't say"
)]
async fn service_since_unknown(agent: &mut Agent) {
    agent.tray.daemon().stop();
    agent.tray.holder.set(LockHolder::Held {
        process: Some(ProcessId::new(SERVICE)),
        since: None,
    });
    agent.tray.holder.set_service(Some(ProcessId::new(SERVICE)));
}

#[given(expr = "Ladderback doesn't answer and process {int} holds the data folder")]
async fn another_program(agent: &mut Agent, process: u32) {
    let since = agent.tray.clock.now() - SignedDuration::from_mins(5);
    agent.tray.daemon().stop();
    agent.tray.holder.set(LockHolder::Held {
        process: Some(ProcessId::new(process)),
        since: Some(since),
    });
    agent.tray.holder.set_service(Some(ProcessId::new(SERVICE)));
}

#[given("Ladderback gives this machine's programs no access to Backups")]
async fn no_access(agent: &mut Agent) {
    agent.tray.daemon().refuse_access();
}

#[given(regex = r"^the tray is build (.+)$")]
async fn tray_build(agent: &mut Agent, build: String) {
    agent.tray.build = Some(build_named(&build));
}

#[given(regex = r"^Ladderback is build (.+)$")]
async fn daemon_build(agent: &mut Agent, build: String) {
    agent.tray.daemon().set_build(build_named(&build));
}

#[given("the tray has started")]
#[when("the tray starts")]
async fn the_tray_starts(agent: &mut Agent) {
    let world = &mut agent.tray;
    let mut follow = FollowDaemon::new(
        world.daemon(),
        world.holder.clone(),
        world.clock.clone(),
        world.tray_build(),
    );
    world.started_at = Some(world.clock.now());
    world.state = Some(follow.start().await);
    world.follow = Some(follow);
}

#[when("the tray waits for what comes next")]
async fn waits(agent: &mut Agent) {
    agent.tray.next().await;
}

#[when(expr = "the tray waits for what comes next {int} time(s)")]
async fn waits_times(agent: &mut Agent, times: usize) {
    for _ in 0..times {
        agent.tray.next().await;
    }
}

#[when("the tray waits for what comes next until its outcome changes")]
async fn waits_for_a_change(agent: &mut Agent) {
    let before = agent.tray.state().outcome.clone();
    while agent.tray.state().outcome == before {
        agent.tray.next().await;
    }
}

/// The progress `text` says: `40 of 100 done` counts things, `40 of 100
/// bytes done` bytes.
fn progress_named(text: &str) -> Option<Progress> {
    let numbers: Vec<u64> = text
        .split(' ')
        .filter_map(|word| word.parse().ok())
        .collect();
    let [done, total] = numbers[..] else {
        return None;
    };
    let unit = if text.ends_with(" bytes done") {
        ProgressUnit::Bytes
    } else {
        ProgressUnit::Count
    };
    Some(Progress {
        done,
        total: Some(total),
        unit,
    })
}

#[when(regex = r"^(?:the|that) backup reports \d+ of \d+(?: bytes)? done$")]
async fn progress(agent: &mut Agent, step: &Step) {
    let progress = progress_named(&step.value).expect("a step of two numbers");
    let operation = agent.tray.operation();
    agent.tray.daemon().progress(operation, progress);
    agent.tray.next().await;
}

#[when(expr = "the plan {string} backs up and Ladderback says so")]
async fn plan_backs_up(agent: &mut Agent, plan: String) {
    agent.tray.set_plan(&plan, Some(PlanState::Ok));
    agent.tray.daemon().change(agent.tray.status.clone());
    agent.tray.next().await;
}

#[when(expr = "the plan {string} becomes overdue, with no event")]
async fn plan_overdue(agent: &mut Agent, plan: String) {
    agent.tray.set_plan(&plan, Some(PlanState::Overdue));
    agent.tray.status.review_at = None;
    agent.tray.shown();
}

#[when(expr = "the plan {string} is added, with no event")]
async fn plan_added(agent: &mut Agent, plan: String) {
    agent.tray.set_plan(&plan, Some(PlanState::NeverRun));
    agent.tray.shown();
}

#[when(expr = "the plan {string} is added, and Ladderback says so")]
async fn plan_added_and_says_so(agent: &mut Agent, plan: String) {
    let id = PlanId::parse(&plan).unwrap();
    agent.tray.set_plan(&plan, Some(PlanState::NeverRun));
    agent.tray.daemon().add_plan(id, Some(PlanState::NeverRun));
    agent.tray.next().await;
}

#[when(expr = "the plan {string} fails, with no event")]
async fn plan_fails(agent: &mut Agent, plan: String) {
    agent.tray.set_plan(&plan, Some(PlanState::Failed));
    agent.tray.shown();
}

#[when("that backup starts running, with no event")]
async fn queued_backup_starts_unseen(agent: &mut Agent) {
    let operation = agent.tray.operation();
    let live = agent
        .tray
        .status
        .operations
        .iter_mut()
        .find(|live| live.operation == operation)
        .expect("a backup queued");
    live.live = Live::Running;
    agent.tray.shown();
}

#[when("a backup starts running, with no event")]
async fn backup_starts_unseen(agent: &mut Agent) {
    agent
        .tray
        .add_operation(OperationKind::Backup, Live::Running);
    agent.tray.shown();
}

#[when("the events stream drops")]
async fn stream_drops(agent: &mut Agent) {
    agent.tray.daemon().drop_streams();
}

#[when("Ladderback stops, freeing its data folder")]
async fn stops(agent: &mut Agent) {
    agent.tray.holder.set(LockHolder::Free);
    agent.tray.daemon().stop();
}

#[when("Ladderback answers again")]
async fn answers_again(agent: &mut Agent) {
    agent.tray.daemon().start();
}

#[when(regex = r"^Ladderback restarts as build (.+)$")]
async fn restarts_as(agent: &mut Agent, build: String) {
    agent.tray.daemon().stop();
    agent.tray.daemon().set_build(build_named(&build));
    agent.tray.daemon().start();
}

#[then("the tray's scope is this machine")]
async fn scope_is_this_machine(agent: &mut Agent) {
    assert_eq!(agent.tray.state().scope, Scope::ThisMachine);
}

#[then("the tray's activity is idle")]
async fn activity_idle(agent: &mut Agent) {
    assert_eq!(agent.tray.state().activity, Activity::Idle);
}

#[then(regex = r"^the tray's activity is waiting for (a backup|maintenance|a restore)$")]
async fn activity_waiting(agent: &mut Agent, kind: String) {
    let Activity::Waiting { queued } = &agent.tray.state().activity else {
        panic!("the tray waits: {:?}", agent.tray.state().activity);
    };
    let kinds: Vec<RunKind> = queued.iter().map(|queued| queued.kind).collect();
    assert_eq!(kinds, [run_kind_named(&kind)]);
}

#[then(
    regex = r"^the tray's activity is running (?:a backup|maintenance|a restore), (?:with no progress yet|\d+ of \d+(?: bytes)? done)$"
)]
async fn activity_running(agent: &mut Agent, step: &Step) {
    let Activity::Running { runs } = &agent.tray.state().activity else {
        panic!("the tray runs: {:?}", agent.tray.state().activity);
    };
    let [run] = &runs[..] else {
        panic!("one run: {runs:?}");
    };
    let text = step
        .value
        .trim_start_matches("the tray's activity is running ");
    let (kind, progress) = text.split_once(", ").unwrap();
    assert_eq!(run.kind, run_kind_named(kind));
    assert_eq!(run.progress, progress_named(progress));
}

#[then(regex = r"^the tray's activity is running (\d+) backups, the newest (\d+) of (\d+) done$")]
async fn activity_running_backups(agent: &mut Agent, count: usize, done: u64, total: u64) {
    let Activity::Running { runs } = &agent.tray.state().activity else {
        panic!("the tray runs: {:?}", agent.tray.state().activity);
    };
    assert_eq!(runs.len(), count, "{runs:?}");
    assert!(
        runs.iter().all(|run| run.kind == RunKind::Backup),
        "{runs:?}"
    );
    assert_eq!(
        runs.first().and_then(|run| run.progress),
        Some(Progress {
            done,
            total: Some(total),
            unit: ProgressUnit::Count,
        })
    );
}

#[then("the tray's outcome is none")]
async fn outcome_none(agent: &mut Agent) {
    assert_eq!(agent.tray.state().outcome, Outcome::None);
}

#[then("the tray's outcome is nothing set up yet")]
async fn outcome_nothing_set_up(agent: &mut Agent) {
    assert_eq!(agent.tray.state().outcome, Outcome::NothingSetUp);
}

#[then(regex = r"^the tray's outcome is failed, for (.+)$")]
async fn outcome_failed(agent: &mut Agent, names: String) {
    assert_eq!(
        agent.tray.state().outcome,
        Outcome::Failed {
            plans: plans(&names)
        }
    );
}

#[then(regex = r"^the tray's outcome is warnings, for (.+)$")]
async fn outcome_warnings(agent: &mut Agent, names: String) {
    assert_eq!(
        agent.tray.state().outcome,
        Outcome::Warnings {
            plans: plans(&names)
        }
    );
}

#[then("the tray needs attention for:")]
async fn needs_attention(agent: &mut Agent, step: &Step) {
    let table = step.table.as_ref().expect("a table of reasons");
    let reasons = table
        .rows
        .iter()
        .map(|row| attention_named(row.first().expect("a reason in each row")))
        .collect();
    assert_eq!(
        agent.tray.state().outcome,
        Outcome::NeedsAttention { reasons }
    );
}

#[then(regex = r"^the tray's outcome is can't read Ladderback, because (.+)$")]
async fn outcome_cant_read(agent: &mut Agent, why: String) {
    let Outcome::CantRead(found) = agent.tray.state().outcome else {
        panic!("the tray can't read Ladderback: {:?}", agent.tray.state());
    };
    let holder = why
        .strip_prefix("process ")
        .and_then(|rest| rest.strip_suffix(" holds the data folder"));
    match (why.as_str(), holder) {
        (_, Some(process)) => assert!(
            matches!(found, CantRead::HeldByAnotherProgram { process: Some(p), .. } if p == ProcessId::new(process.parse().unwrap())),
            "{found:?}"
        ),
        ("it is stopped", _) => assert_eq!(found, CantRead::Stopped),
        ("it is starting", _) => {
            assert!(matches!(found, CantRead::Starting { .. }), "{found:?}");
        }
        ("it is running but not answering on this machine", _) => assert!(
            matches!(found, CantRead::RunningButNotAnswering { .. }),
            "{found:?}"
        ),
        ("it is running but not answering on this machine, since a time it can't tell", _) => {
            assert_eq!(found, CantRead::RunningButNotAnswering { since: None });
        }
        ("another program holds the data folder", _) => assert!(
            matches!(found, CantRead::HeldByAnotherProgram { process: None, .. }),
            "{found:?}"
        ),
        ("the data folder's lock can't be read", _) => assert_eq!(found, CantRead::LockUnreadable),
        ("its answer can't be read", _) => assert_eq!(found, CantRead::AnswerUnreadable),
        ("this machine's programs have no access", _) => assert_eq!(found, CantRead::NoAccess),
        ("it is a different build, Ladderback older", _) => assert_eq!(
            found,
            CantRead::DifferentBuild {
                older: Older::Daemon
            }
        ),
        ("it is a different build, the tray older", _) => {
            assert_eq!(found, CantRead::DifferentBuild { older: Older::Tray });
        }
        ("it is another build of its version", _) => assert_eq!(
            found,
            CantRead::DifferentBuild {
                older: Older::AnotherBuild
            }
        ),
        (other, _) => panic!("no reason reads {other}"),
    }
}

#[then(expr = "the tray's state changes on its own in {int} seconds")]
async fn review_in(agent: &mut Agent, seconds: i64) {
    let started = agent.tray.started_at.expect("the tray has started");
    assert_eq!(
        agent.tray.state().review_at,
        Some(started + SignedDuration::from_secs(seconds))
    );
}

#[then(expr = "the tray's outcome changed {int} seconds after it started")]
async fn changed_after(agent: &mut Agent, seconds: i64) {
    let started = agent.tray.started_at.expect("the tray has started");
    assert_eq!(
        agent.tray.clock.now(),
        started + SignedDuration::from_secs(seconds)
    );
}

#[then(regex = r"^the tray tried to reach Ladderback again after (.+)$")]
async fn tried_again_after(agent: &mut Agent, waits: String) {
    let expected: Vec<i64> = waits.split(", then ").map(seconds).collect();
    let tries = agent.tray.daemon().tries();
    let gaps: Vec<i64> = tries
        .iter()
        .zip(tries.iter().skip(1))
        .map(|(earlier, later)| earlier.duration_until(*later).as_secs())
        .collect();
    assert_eq!(gaps, expected);
}

#[then(expr = "the tray read Ladderback's status {int} time(s)")]
async fn status_reads(agent: &mut Agent, times: usize) {
    assert_eq!(agent.tray.daemon().status_reads(), times);
}

/// The status was read last `minutes` after the tray started, on its last
/// wait for what comes next, and once on each wait before.
#[then(expr = "the tray read Ladderback's status again {int} minutes after it started")]
async fn read_again_after(agent: &mut Agent, minutes: i64) {
    let started = agent.tray.started_at.expect("the tray has started");
    assert_eq!(agent.tray.daemon().status_reads(), agent.tray.waits + 1);
    assert_eq!(
        agent.tray.clock.now(),
        started + SignedDuration::from_mins(minutes)
    );
}

#[then(expr = "the tray read the data folder's lock {int} time(s)")]
async fn lock_reads(agent: &mut Agent, times: usize) {
    assert_eq!(agent.tray.holder.reads(), times);
}
