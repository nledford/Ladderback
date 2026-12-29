//! The daemon's status on the wire: its plans' last runs, the build it runs, its
//! recent log and its operating-system permissions.

use serde::{Deserialize, Serialize};

use crate::{OperationSummaryDto, PlanSummaryDto, Topic};

/// What `GET /api/v1/full-disk-access` answers, and `POST …/check` once the
/// probe has run again (§16, decision 115): what the agent's Full Disk Access
/// probe found last, and whether this browser may ask the agent to open
/// System Settings' Full Disk Access pane, which it may only from the
/// agent's own Mac.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct FullDiskAccessDto {
    pub state: FullDiskAccessStateDto,
    pub opens_settings: bool,
}

/// What the Full Disk Access probe found: `not-applicable` where the agent
/// isn't on macOS, which has no such grant.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case")]
pub enum FullDiskAccessStateDto {
    Granted,
    Missing,
    Unknown,
    NotApplicable,
}

/// What `GET /api/v1/machine` answers, and `POST /api/v1/machine/new-id`
/// once the new ID is taken (§7.1, §16 decisions 144 and 175): where this
/// machine stands, as the check at start found it, and who it is, which a
/// hub's dashboard shows on its own card: the machine ID it runs under, its
/// hostname when it is one a hub takes, and its IANA time zone when it has
/// one. A daemon that never checked, as a test's, tells none of them.
/// `hub` when a copied data folder is a hub's, which takes no new ID: only
/// `ladderback hub-recover` records this computer (decision 137).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct MachineDto {
    pub standing: MachineStandingDto,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hostname: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub zone: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hub: bool,
}

/// Where this machine stands: `copied` when its data folder came from
/// another computer, so it runs no forget, prune or adoption;
/// `refused-by-hub` when the hub it paired with refused it, signed, as a
/// second computer under its machine ID, which may be the original
/// computer; `removed-by-hub` when the hub it paired with removed it, or
/// rejected it while it waited for approval, signed; `new-id-taken` once
/// the person took a new machine ID, for any of them, used from the next
/// start; `unread` when this computer's identifier couldn't be read, so a
/// copy can't be told and the machine runs as usual.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum MachineStandingDto {
    Same,
    Copied,
    RefusedByHub,
    RemovedByHub,
    NewIdTaken,
    Unread,
}

/// What `GET /api/v1/status` answers: the status summary (§3.1, §4.6). Each
/// plan, in the order the configuration writes them; the operations queued
/// or running among the newest 200, newest first; the repositories
/// that couldn't be read at their last attempt, in the order of their
/// aliases; what the Full Disk Access probe found; and each repository
/// maintained here, in the order of their aliases, with its last check and
/// its scheduled runs that didn't run three times in a row, each skipped
/// or, for a prune, refused before it ran, at least one skipped. Plans and
/// repositories are named by their IDs and aliases, never by an address or
/// anything else a secret could be in (I4).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case")]
pub struct StatusDto {
    pub plans: Vec<PlanStatusDto>,
    /// Queued or running, as each one's `status` says.
    pub running: Vec<OperationSummaryDto>,
    pub unreadable_repositories: Vec<UnreadableRepositoryDto>,
    pub full_disk_access: FullDiskAccessStateDto,
    /// Left out by a daemon before decision 184's slice 3, read as none.
    #[serde(default)]
    pub maintained: Vec<MaintainedRepositoryDto>,
    /// The configured repositories that need attention for what they
    /// hold, maintained here or not, in alias order (§16, decision 231):
    /// this machine needs attention while one does, whatever `coverage`
    /// says. Left out when none does, and by a daemon before #2232, read
    /// as none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub repository_attention: Vec<RepositoryAttentionDto>,
    /// Whether this machine is covered (decision 198); left out by a
    /// daemon before decision 198, read as none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub coverage: Option<CoverageDto>,
    /// When this answer was read, on the daemon's clock (RFC 3339): a page
    /// counts `coverage`'s `review-at` from it, never from its own clock.
    /// Left out by a daemon before decision 198, read as none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub read_at: Option<String>,
    /// Which scheduled plans no notification rule would tell anyone of a
    /// failed backup (#1730). Left out by a daemon before #2298, read as
    /// not said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub untold_failures: Option<UntoldFailuresDto>,
}

/// How a field of [`StatusDto`] is announced (decision 251): by an operation
/// event that carries its data, by one [`UiEvent::Changed`](crate::UiEvent::Changed)
/// hint naming a [`Topic`], or by time alone, when a client reads again at the
/// review time the status gives it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatusFact {
    Operation,
    Topic(Topic),
    TimeDriven,
}

/// Each field of [`StatusDto`] and how a change to it is announced. This
/// destructures the DTO without `..`, so a field added to [`StatusDto`] fails
/// to compile until it is mapped to an operation event, a topic, or time
/// alone (decision 251).
pub fn status_facts(status: &StatusDto) -> Vec<(&'static str, StatusFact)> {
    let StatusDto {
        plans: _,
        running: _,
        unreadable_repositories: _,
        full_disk_access: _,
        maintained: _,
        repository_attention: _,
        coverage: _,
        read_at: _,
        untold_failures: _,
    } = status;
    vec![
        ("plans", StatusFact::Topic(Topic::Plans)),
        ("plans.overdue", StatusFact::TimeDriven),
        ("running", StatusFact::Operation),
        (
            "unreadable-repositories",
            StatusFact::Topic(Topic::UnreadableRepositories),
        ),
        ("full-disk-access", StatusFact::Topic(Topic::FullDiskAccess)),
        (
            "maintained",
            StatusFact::Topic(Topic::MaintainedRepositories),
        ),
        (
            "repository-attention",
            StatusFact::Topic(Topic::RepositoryAttention),
        ),
        ("coverage", StatusFact::TimeDriven),
        ("coverage.review-at", StatusFact::TimeDriven),
        ("read-at", StatusFact::TimeDriven),
        ("untold-failures", StatusFact::Topic(Topic::UntoldFailures)),
    ]
}

/// Whether a failed backup of each scheduled plan would be told by a
/// notification rule (#1730): no plan has a schedule, so nothing is said;
/// every scheduled plan's would be; none would be of `plans`, by their IDs
/// in the order the configuration writes them, `every` when they are all
/// the scheduled plans; or that of some only while the person is logged in.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[serde(
    tag = "state",
    rename_all = "kebab-case",
    rename_all_fields = "kebab-case"
)]
pub enum UntoldFailuresDto {
    NoScheduledPlan,
    Covered,
    Untold {
        plans: Vec<String>,
        every: bool,
    },
    /// Every scheduled plan's failed backup would be told, but that of
    /// `plans` only through channels with a secret in the keyring, which the
    /// daemon's service can't read while its person is logged out
    /// (decision 225, point 11). A daemon before #2299 never gives it.
    KeyringWhileLoggedOut {
        plans: Vec<String>,
    },
    /// A state a later daemon gives that this release doesn't know, read as
    /// not said, so the rest of the status still reads.
    #[serde(other)]
    Unknown,
}

/// One plan in the status summary: the plans list's entry, its last
/// operation, its last successful backup, however long ago,
/// whether it is overdue (§3.1), its state by decision 243's rule, which
/// the daemon computes so no client derives it, and whether a backup of it
/// is running or waiting its turn.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case")]
pub struct PlanStatusDto {
    #[serde(flatten)]
    pub plan: PlanSummaryDto,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last: Option<OperationSummaryDto>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_success: Option<LastSuccessDto>,
    pub overdue: bool,
    /// Left out by a daemon before #2457, read as not said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<PlanStateDto>,
    /// Left out by a daemon before #2457, read as not said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub activity: Option<PlanActivityDto>,
}

/// How a plan stands (decision 243): the first that holds of `failed`,
/// `overdue`, `backed-up-with-warnings`, `never-run`, `no-schedule` and
/// `ok`, from its schedule and its last backup that ran to an end.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case")]
pub enum PlanStateDto {
    Failed,
    Overdue,
    BackedUpWithWarnings,
    NeverRun,
    NoSchedule,
    Ok,
    /// A state a later daemon gives that this release doesn't know, so the
    /// rest of the status still reads. Never sent.
    #[serde(other)]
    Unknown,
}

/// Whether a backup of a plan is `running` now, `waiting` its turn in the
/// queue, or neither (`idle`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case")]
pub enum PlanActivityDto {
    Idle,
    Waiting,
    Running,
    /// An activity a later daemon gives that this release doesn't know, so
    /// the rest of the status still reads. Never sent.
    #[serde(other)]
    Unknown,
}

/// A plan's last successful backup: its operation's ID, when it finished,
/// and how many whole seconds ago that was.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case")]
pub struct LastSuccessDto {
    pub operation: String,
    pub finished_at: String,
    pub ago_seconds: u64,
}

/// A repository, by its alias, that couldn't be read at its last attempt,
/// and the operation that couldn't read it, its `failure` saying why.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case")]
pub struct UnreadableRepositoryDto {
    pub repository: String,
    pub operation: OperationSummaryDto,
}

/// A repository whose entry asks this agent to maintain it, by its alias
/// (decision 184, points 3, 6 and 7): its last check that ran to the end,
/// left out when the log holds none; each kind of its scheduled runs
/// that didn't run three times in a row, each skipped or, for a prune,
/// refused before it ran, at least one skipped, with no run of that kind
/// between them,
/// the check before the prune, left out when there is none, each of which
/// makes the repository need attention; and when each of its scheduled
/// runs is next due, the check before the prune, left out when the
/// scheduler has planned none.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case")]
pub struct MaintainedRepositoryDto {
    pub repository: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_check: Option<LastCheckDto>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skipped_in_a_row: Vec<SkippedInARowDto>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub next_runs: Vec<NextMaintenanceRunDto>,
}

/// When a repository's scheduled run of one kind is next due: the run the
/// scheduler planned, RFC 3339 in UTC, as a plan's `next-run` is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case")]
pub struct NextMaintenanceRunDto {
    pub kind: ScheduledMaintenanceDto,
    pub at: String,
}

/// A repository's last check that ran to the end: its operation's ID, when
/// it finished, what it read beyond the structure as it was asked to
/// (`structure`, `all`, or the share asked for, `5%`, which may be more
/// than it read; decision 184), and how many errors and warnings it found.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case")]
pub struct LastCheckDto {
    pub operation: String,
    pub finished_at: String,
    pub read: String,
    pub errors: u64,
    pub warnings: u64,
}

/// A kind of a repository's scheduled runs that didn't run three times or
/// more in a row, each skipped or, for a prune, refused before it ran, at
/// least one skipped: which kind, why the newest skip was skipped, and
/// when.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case")]
pub struct SkippedInARowDto {
    pub kind: ScheduledMaintenanceDto,
    pub reason: SkipReasonDto,
    pub skipped_at: String,
}

/// A kind of scheduled maintenance run (decision 184).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case")]
pub enum ScheduledMaintenanceDto {
    Check,
    Prune,
}

/// Why a scheduled run was skipped (decision 184, point 6): the hub or
/// this machine's backups held it, another maintenance run of the
/// repository went on, its schedule asks for AC power and the machine
/// ran on battery, or the daemon stopped or restarted while it waited.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case")]
pub enum SkipReasonDto {
    HeldByBackups,
    RunGoing,
    OnBattery,
    Restart,
}

/// Whether a machine is covered, as the rule of decision 198 answers on
/// the clock of whoever asked: why it needs attention, none when it is
/// covered; its last good backup, none before it reported a plan; and when
/// the answer can next change with nothing else changing (RFC 3339), at
/// which a page reads it again, none when only a new report can change it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case")]
pub struct CoverageDto {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attention: Option<AttentionDto>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_good_backup: Option<LastGoodBackupDto>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review_at: Option<String>,
}

/// Why a machine needs attention (decision 198, point 5), named by
/// `reason`; plans and repositories by their IDs and aliases, times RFC
/// 3339. `scheduled` is false when none of the machine's plans runs on a
/// schedule. `past-due` is decision 175's rule, which a machine before
/// decision 198 keeps: a plan more than 5 minutes past its next run `due`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[serde(
    tag = "reason",
    rename_all = "kebab-case",
    rename_all_fields = "kebab-case"
)]
pub enum AttentionDto {
    /// It hasn't reported its plans 15 minutes after its approval.
    NotReported,
    NoPlans,
    /// The plan's last run failed.
    Failed {
        plan: String,
    },
    /// A counted plan has no good backup and is past its grace.
    NoBackupYet {
        plan: String,
        scheduled: bool,
    },
    /// A counted plan is overdue, the one with the oldest last good backup.
    Overdue {
        plan: String,
        last_success: String,
        scheduled: bool,
    },
    PastDue {
        plan: String,
        due: String,
    },
    /// A repository's scheduled runs of `kind` didn't run three times in a
    /// row, each skipped or, for a prune, refused before it ran, at least
    /// one skipped; why and when are in the skips the answer lists beside it.
    Skipped {
        repository: String,
        kind: ScheduledMaintenanceDto,
    },
    /// A reason a later daemon or hub gives that this release doesn't
    /// know, so the rest of the answer still reads. Never sent.
    #[serde(other)]
    Unknown,
}

/// A machine's last good backup: the oldest of its counted plans' last
/// good backups, from the plan `plan`, at `at` (RFC 3339), none while that
/// plan has none; `named` when more than one plan counts, so the plan is
/// named beside it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case")]
pub struct LastGoodBackupDto {
    pub plan: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<String>,
    pub named: bool,
}

/// The build a program came from (§3.1, decision 90): its version, the
/// commit it was built from (`null` when the build had no git to ask), whether
/// the tree had uncommitted changes, and whether the commit is the one its
/// version's release tag names. Separate fields, so no reader parses the
/// shown form ([`BuildDto::display`]).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case")]
pub struct BuildDto {
    /// The workspace version, `0.3.0`.
    pub version: String,
    /// The full commit hash.
    pub commit: Option<String>,
    /// Whether tracked files differed from the commit.
    pub dirty: bool,
    /// Whether the commit is the one the tag `v<version>` names.
    pub release: bool,
}

/// How many of a commit's hex digits the shown form keeps, as `git`'s short
/// hash does.
const SHORT_COMMIT: usize = 7;

impl BuildDto {
    /// The build as people read it, a SemVer version with build metadata:
    /// `0.3.0` for a clean build of its release tag or when the commit is
    /// unknown; otherwise the version and the short commit, `0.3.0+3f937cf`,
    /// with `.dirty` after it when the tree had changes.
    pub fn display(&self) -> String {
        match &self.commit {
            Some(commit) if self.dirty || !self.release => {
                let short: String = commit.chars().take(SHORT_COMMIT).collect();
                let dirty = if self.dirty { ".dirty" } else { "" };
                format!("{}+{short}{dirty}", self.version)
            }
            _ => self.version.clone(),
        }
    }
}

/// The recent log (§3.1, #618): the newest lines of the daemon log, newest
/// first, as `GET /api/v1/log` answers it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case")]
pub struct RecentLogDto {
    pub lines: Vec<LogLineDto>,
}

/// One line of the daemon log, as the log wrote it, its secrets masked (I4).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case")]
pub struct LogLineDto {
    /// When it was written: RFC 3339 in UTC, to the millisecond
    /// (`2026-11-15T09:00:01.250Z`), as the log writes it.
    pub at: String,
    pub level: LogLevelDto,
    /// The part of Ladderback, or the crate, that wrote it
    /// (`ladderback::scheduler`).
    pub source: String,
    pub message: String,
    /// The line's number, from 1: in the recent log since the daemon
    /// started, in a run's log within the run. A newer line has a larger one,
    /// and `read_log`'s and a run's log's `before` take it.
    pub number: u64,
}

/// One page of a run's log (§16, decision 204, point 3), as
/// `GET /api/v1/operations/{id}/log` answers it: the lines the operation
/// wrote to the daemon log while it ran, masked as the daemon log masks them
/// (I4), newest first, each numbered within the run.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case")]
pub struct OperationLogDto {
    pub lines: Vec<LogLineDto>,
    /// The `before` that reads the next, older page; absent on the last.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<u64>,
    /// How many of the run's numbered lines were let go: the oldest past
    /// 5,000 a run, and every line of a run past 30 days after it ended or
    /// the oldest runs' past 50 MB in all.
    pub let_go: u64,
    /// How many more lines the run wrote that were lost while the log was
    /// busy: never numbered, never kept.
    pub lost: u64,
    /// How many lines the run numbered, kept or let go: the newest line's
    /// number.
    pub written: u64,
}

/// How much a line of the daemon log matters, most severe first, so that
/// `Error < Warn`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case")]
pub enum LogLevelDto {
    Error,
    Warn,
    Info,
    Debug,
    Trace,
}

/// A repository that needs attention for what it holds (§16, decision
/// 231), by its alias and, once its entry records one, its ID.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case")]
pub struct RepositoryAttentionDto {
    pub repository: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository_id: Option<String>,
    pub condition: RepositoryConditionDto,
    /// Whether this machine maintains the repository (maintenance `local`)
    /// and so runs the check that ends the condition. Otherwise no check
    /// ends it yet, the maintenance owner's included: only a check on this
    /// machine, once its maintenance of the repository is `local` here.
    /// `restic-writing` is told only by a machine that maintains the
    /// repository, whose own scheduled prune ends it.
    pub clears_here: bool,
    /// For `restic-writing`: whether a later scheduled prune couldn't see
    /// restic's locks, so nothing tells whether it still writes (§16,
    /// decision 255). Left out when false, and never known of another
    /// machine's repository.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub restic_locks_unseen: bool,
}

/// What a repository needs attention for (§16, decision 231).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case")]
pub enum RepositoryConditionDto {
    /// Its index lists nowhere data a snapshot uses, until a check that
    /// began after it was noticed finds the index whole (decision 223).
    IndexIncomplete,
    /// Pack files the index lists are gone from the repository's storage,
    /// or of another size than it says, until a check that began after
    /// it was noticed ran to its end and counted none (#2234).
    PacksMissing,
    /// A scheduled prune found restic writing to the repository and was
    /// refused, until a later one finds restic quiet (#2446; decision 255).
    ResticWriting,
    /// A condition of a later release.
    #[serde(other)]
    Unknown,
}
