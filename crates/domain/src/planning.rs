//! The planning context (technical design §6.1): what an agent has been told
//! to back up, to which repository, how often, and how much of it to keep.
//!
//! These types are the configuration as the domain sees it. The file format,
//! its schema versions and their migrations belong to `adapters/config`; the
//! domain keeps the rules that hold whatever the format is: a plan's ID is
//! unique, its repository exists, and a value is the kind of value it is
//! named for. Nothing here reads a file, and a refusal is a typed value, never
//! a sentence (§8.4).

mod agent;
mod dry_run;
mod duration;
mod filter;
mod hooks;
mod link;
mod local_paths;
mod location;
mod maintenance_schedule;
mod names;
mod plan;
mod proposal;
mod proxy;
mod repository;
mod retention;
mod rule;
mod schedule;
#[cfg(any(test, feature = "fakes"))]
mod testing;

pub use agent::{
    AgentConfig, AgentSettings, BackgroundWork, ChangeRefused, Concurrency, DEFAULT_LISTEN,
    DiskPriority, HubCommands, Lowering, Nice, NotRecorded, Priority, ServeSettings, UpdateCheck,
    Violation,
};
pub use dry_run::{
    DRY_RUN_WINDOW, DryRunAllowlist, DryRunFolder, DryRunRecord, ExcludeSetting,
    MAX_DRY_RUN_FOLDERS, MAX_DRY_RUNS_PER_HOUR, is_file_name, is_within,
};
pub use duration::{MAX_DURATION, format_duration, parse_duration};
pub use filter::{NeverMatchingGlob, Placement, SourceFilter, escape_glob};
pub use hooks::{HookEntry, Hooks, OnFailure};
pub use link::{
    DefaultRoute, DefaultRoutes, Family, InterfaceKind, Link, Outgoing, RouteState, WiFiNames,
};
pub(crate) use local_paths::is_relative_program;
pub use local_paths::{
    LocationProgram, OptionTable, RepositoryField, ResolvedBackends, is_relative_location,
};
pub use location::{
    ExposedCredentials, LOCATION_PROBE_SECONDS, Location, LocationWarning, Locations,
    MAX_LOCATIONS, MAX_RECORDED_ADDRESS_BYTES, MixedLinkNote, RuleNote, check_location_count,
};
pub use maintenance_schedule::{
    DataRead, MaintenanceSchedules, Part, ScheduledCheck, ScheduledMaintenance, ScheduledPrune,
    Share, format_keep_delete, parse_keep_delete,
};
pub use names::{GlobFile, Hostname, Locale, RestoreFolder, Source};
pub use plan::{Overlap, Plan, RetryPolicy};
pub use proposal::{
    ConfigChange, ConfigRevision, DiffHash, ForgetDigest, MAX_CHANGES, MAX_ENDED, MAX_PENDING,
    MAX_PER_HOUR, MAX_RATIONALE_CHARS, MAX_REASON_CHARS, PROPOSAL_ID_CHARS, PROPOSAL_LIFETIME,
    PlanSetting, Proposal, ProposalId, ProposalRefused, ProposalStatus, ProposalWarning, Proposer,
    ProposerRecord, QUIET_AFTER_REJECTION, RATE_WINDOW, REVISION_KEY_BYTES, Rationale,
    RejectReason, Rejection, RejectionRefused, RevisionKey, SHORT_PROPOSAL_ID_CHARS, Shown,
    ShownRevision, SummaryLine, TooSoon, short_proposal_id,
};
pub use proxy::{
    MAX_PROXY_ACCOUNT_BYTES, MAX_PROXY_SOCKET_BYTES, ProxyAccount, ProxyAuthSettings,
    ProxySocketPath,
};
pub use repository::{
    GroupBy, Maintenance, RepositoryConfig, RepositorySettings, check_location, check_option_value,
    check_options, masked_options,
};
pub use retention::{KeepCount, KeepWithin, RetentionPolicy};
pub use rule::{
    Alternative, CurrentNetworkName, LocationRule, MAX_NETWORK_NAME_BYTES, MAX_NETWORK_NAMES,
    MAX_RULE_ALTERNATIVES, NameFilter, NetworkKind, NetworkName, RuleVerdict,
};
pub use schedule::{
    Cadence, CountedFrom, CronExpression, Interval, MIN_INTERVAL, NoNextRun, OVERDUE_GRACE,
    Schedule, ScheduleZone,
};

/// What a value the model refuses was meant to be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ValueKind {
    Hostname,
    Source,
    GlobFile,
    /// A file or folder on this machine, which a repository's settings name
    /// by an absolute path: its location, or a file an option names.
    LocalPath,
    Locale,
    /// The agent's `restore-folder`: not an absolute path.
    RestoreFolder,
    /// A folder of the agent's `dry-run-allowlist`: not an absolute path,
    /// or one beyond [`MAX_DRY_RUN_FOLDERS`].
    DryRunFolder,
    Concurrency,
    Nice,
    Cron,
    Duration,
    /// A schedule's `every`: not a length of time, or shorter than a minute
    /// or longer than 366 days.
    Interval,
    /// A schedule's `timezone`: not `UTC` nor a name in the IANA time zone
    /// database.
    TimeZone,
    /// A plan's `overlap`: not `skip` nor `queue`.
    Overlap,
    Attempts,
    KeepCount,
    KeepWithin,
    Maintenance,
    GroupBy,
    OnFailure,
    HookCommand,
    /// A repository's `repository` or `repo-hot`, longer than
    /// [`MAX_LOCATION_BYTES`](crate::secrets::MAX_LOCATION_BYTES).
    Location,
    /// A location's `when`: an empty list, more than
    /// [`MAX_RULE_ALTERNATIVES`]
    /// alternatives, or a `network` that isn't `wired` nor `wifi`.
    LocationRule,
    /// The value of an option, longer than
    /// [`MAX_OPTION_VALUE_BYTES`](crate::secrets::MAX_OPTION_VALUE_BYTES).
    OptionValue,
    /// A table of options (`options`, `options-hot`, `options-cold`) with
    /// more than [`MAX_OPTIONS`](crate::secrets::MAX_OPTIONS).
    Options,
    /// The program of a hook: a name looked up on `PATH`, or an absolute path.
    HookProgram,
    /// A notification rule's event: not one of the names §11 lists that the
    /// agent emits, or a rule that names none.
    NotificationEvent,
    /// The name of a notification channel or rule: not a slug.
    NotificationName,
    /// A channel's `kind`: not `webhook`, `ntfy` nor `healthchecks`.
    ChannelKind,
    /// A rule's template: empty, too long, a placeholder not on the list, or
    /// a brace left open. The template's text is never kept: it may hold
    /// anything.
    NotificationTemplate,
    /// A channel's Basic `username`: empty, too long, or holding a `:` or a
    /// control character.
    ChannelUsername,
    /// A key of `[without-token]` set to neither its permission's level nor
    /// `none`.
    PermissionLevel,
    /// `[serve] listen`: not an address with a port, such as `[::]:9898`.
    ListenAddress,
    /// An entry of `[serve.proxy-auth] trusted-proxies`: not
    /// `unix:<account>`, a second one, or none at all. An IP address is
    /// refused: it proves nothing of who connects (decision 214).
    TrustedProxy,
    /// `[serve.proxy-auth] socket`: not an absolute path, or longer than
    /// [`MAX_PROXY_SOCKET_BYTES`].
    ProxySocket,
    /// A check's `read-data-subset`: not `all`, a share from more than 0% to
    /// 100% with at most two decimals, nor a part `n/m` from `1/m` to `m/m`;
    /// in a schedule's `[check]`, not a part at all.
    DataSubset,
    /// A prune's `keep-delete`: not a length of time, or shorter than 23
    /// hours (I2) or longer than 366 days.
    KeepDelete,
}

/// A value the model refuses. `value` is the text as it was written, except
/// for [`ValueKind::HookCommand`], [`ValueKind::Location`] and
/// [`ValueKind::OptionValue`], which may hold a secret, so their text is
/// never kept here, and an error shows no more than the key it is at; and
/// [`ValueKind::Options`], a table, which has no text of its own.
/// A [`ValueKind::HookProgram`] keeps the program and none of its arguments.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InvalidValue {
    pub kind: ValueKind,
    pub value: String,
}

impl InvalidValue {
    pub(crate) fn new(kind: ValueKind, value: impl Into<String>) -> Self {
        Self {
            kind,
            value: value.into(),
        }
    }
}

impl std::fmt::Display for InvalidValue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Debug::fmt(self, f)
    }
}

impl std::error::Error for InvalidValue {}
