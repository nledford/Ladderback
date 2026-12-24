//! An agent's whole configuration (technical design §3.1, §6.1): its own
//! settings, the repositories it knows, its plans, and the hooks that wrap
//! everything. The aggregate of the Planning context.

use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};

use crate::access::permissions::Permissions;
use crate::notifications::{ChannelName, Notifications, RuleName};
use crate::secrets::SecretValue;
use crate::{PlanId, RepositoryAlias, RepositoryId};

use super::{
    DryRunAllowlist, Hooks, Hostname, InvalidValue, Locale, Plan, RepositoryConfig,
    RepositorySettings, RestoreFolder, ValueKind,
};

/// How many operations an agent runs at once: from 1 to
/// [`MAX`](Self::MAX). The default is 1, so that a laptop does not run two
/// backups over each other. The ceiling is not rustic's: it keeps a number
/// from a file from sizing a pool of threads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Concurrency(u8);

impl Concurrency {
    pub const MAX: u8 = 64;

    pub fn new(value: i64) -> Result<Self, InvalidValue> {
        u8::try_from(value)
            .ok()
            .filter(|count| (1..=Self::MAX).contains(count))
            .map(Self)
            .ok_or_else(|| InvalidValue::new(ValueKind::Concurrency, value.to_string()))
    }

    pub fn get(self) -> u8 {
        self.0
    }
}

impl Default for Concurrency {
    fn default() -> Self {
        Self(1)
    }
}

/// The nice value the agent's background work runs at, as `nice(1)` counts
/// it: from 0, which leaves a process at the priority it started with, to
/// [`MAX`](Self::MAX), the politest. A number, not a step down from the
/// daemon's own: `ps -o ni=` shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Nice(u8);

impl Nice {
    pub const MAX: u8 = 19;

    /// The politest nice, [`MAX`](Self::MAX).
    pub const POLITEST: Self = Self(Self::MAX);

    pub fn new(value: i64) -> Result<Self, InvalidValue> {
        u8::try_from(value)
            .ok()
            .filter(|nice| *nice <= Self::MAX)
            .map(Self)
            .ok_or_else(|| InvalidValue::new(ValueKind::Nice, value.to_string()))
    }

    pub fn get(self) -> u8 {
        self.0
    }
}

/// How far the agent's background work (a backup, a forget, a prune, a
/// check, and the hooks around them) steps aside for the rest of the machine
/// (decision 209).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Priority {
    /// As far as the system allows: the politest nice, and the system's
    /// background I/O for a backup (see [`Priority::lowering`]).
    Background,
    /// This nice value, and the I/O the system gives it: on Linux, the
    /// best-effort level that follows from it.
    Nice(Nice),
}

/// What a piece of background work holds while it runs, which decides how
/// far its disk steps aside (decision 209).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BackgroundWork {
    /// A backup: only its own plan waits for it.
    Backup,
    /// A hook around a backup: it has a fixed timeout the person can't
    /// raise, which an idle disk class could run it into on a busy disk.
    Hook,
    /// A forget, a rewrite, a prune or a check: it holds the repository's
    /// lock, which every other machine backing up to it waits for.
    Maintenance,
}

/// How far a process's disk steps aside.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiskPriority {
    /// As the process started: what its nice gives it.
    AsStarted,
    /// Served only when nothing else wants the disk: the idle class on
    /// Linux, and on macOS the background policy, which throttles the
    /// network too.
    Idle,
    /// Served in its turn, last among the rest: the lowest best-effort
    /// level on Linux, so work that holds a lock lets go of it. As started
    /// on macOS, whose background policy has no such level.
    LowestBestEffort,
}

/// What lowering one process asks the system for: its nice, where 0 asks
/// for none, and its disk's priority.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lowering {
    pub nice: Nice,
    pub disk: DiskPriority,
}

impl Priority {
    /// What the system is asked for to lower `work` to this priority. In
    /// the background, a backup's disk is served last, and a hook's and
    /// maintenance's in their turn: an idle disk class could starve them on
    /// a busy disk, past a hook's fixed timeout or while maintenance holds
    /// the repository's lock. A nice of its own leaves the disk as it
    /// started, whatever the work.
    pub fn lowering(self, work: BackgroundWork) -> Lowering {
        match (self, work) {
            (Self::Nice(nice), _) => Lowering {
                nice,
                disk: DiskPriority::AsStarted,
            },
            (Self::Background, BackgroundWork::Backup) => Lowering {
                nice: Nice::POLITEST,
                disk: DiskPriority::Idle,
            },
            (Self::Background, BackgroundWork::Hook | BackgroundWork::Maintenance) => Lowering {
                nice: Nice::POLITEST,
                disk: DiskPriority::LowestBestEffort,
            },
        }
    }
}

/// The settings of the agent itself: the `[agent]` table of §6.1.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AgentSettings {
    /// The host name its snapshots carry, when it isn't the system's.
    pub hostname: Option<Hostname>,
    pub concurrency: Concurrency,
    /// How many maintenance runs (forget, prune, check, adoption) it runs
    /// at once across its repositories, apart from its backups (decision
    /// 75, point 8): one unless `maintenance-concurrency` says more.
    pub maintenance_concurrency: Concurrency,
    pub nice: Option<Nice>,
    /// Whether the hub may restore files onto this machine (§10.4).
    pub allow_hub_restore: bool,
    /// The default answer pairing offers when it asks whether the hub may
    /// run and cancel this machine's backups and read their run logs
    /// (§16, decisions 176 and 259).
    pub hub_commands: HubCommands,
    /// The language of its notifications, when it isn't the system's (§8.4).
    pub locale: Option<Locale>,
    /// Whether it asks for Ladderback's newest release once a day.
    pub update_check: UpdateCheck,
    /// The folder its restores into a new folder are made under, when it
    /// isn't `ladderback-restore` in the home folder (§10.4).
    pub restore_folder: Option<RestoreFolder>,
    /// The folders a plan dry run may read (§16, decision 89, point 13):
    /// none by default.
    pub dry_run_allowlist: DryRunAllowlist,
}

impl AgentSettings {
    /// The priority the agent's background work runs at: the `nice` it was
    /// given, else [`Priority::Background`].
    pub fn priority(&self) -> Priority {
        self.nice.map_or(Priority::Background, Priority::Nice)
    }
}

/// Whether the agent asks for Ladderback's newest release once a day, to
/// show an available update in the header (decision 107): on unless
/// `[agent] check-for-updates = false` turns it off.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum UpdateCheck {
    #[default]
    On,
    Off,
}

/// The default answer pairing offers when it asks whether the hub may run
/// and cancel this machine's backups and read their run logs: on unless
/// `[agent] allow-hub-commands = false` changes it. The answer given is
/// kept in the pin's `consent` line (§16, decisions 176 and 259).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HubCommands {
    #[default]
    On,
    Off,
}

/// The address `serve` listens on when neither `[serve] listen` nor
/// `--listen` says another: this machine only (§10.1, decision 87).
pub const DEFAULT_LISTEN: SocketAddr = SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 9898));

/// What `ladderback serve` starts with: the `[serve]` table of §6.1, read at
/// start, each overridden by the flag of the same name (§16, decisions 136
/// and 167).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ServeSettings {
    /// The address it listens on, when it isn't [`DEFAULT_LISTEN`].
    pub listen: Option<SocketAddr>,
    /// The host names besides loopback its web UI answers to, as
    /// `--allowed-host` gives them; each is checked at start, as the flag's
    /// are.
    pub allowed_hosts: Vec<String>,
    /// Reverse-proxy sign-in, from the file only (§10.1, decision 214).
    pub proxy_auth: Option<super::ProxyAuthSettings>,
    /// Whether it serves as the hub (decision 136).
    pub hub: bool,
}

impl ServeSettings {
    /// The address `text` names for [`listen`](Self::listen): an IP address
    /// with a port, such as `[::]:9898` or `192.0.2.10:9898`, as `--listen`
    /// takes it.
    pub fn parse_listen(text: &str) -> Result<SocketAddr, InvalidValue> {
        text.parse()
            .map_err(|_| InvalidValue::new(ValueKind::ListenAddress, text))
    }
}

/// A rule that only the whole configuration can break. `index` is the
/// position of the plan in the list, from 0, so that a message can say
/// which of a long list it means.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Violation {
    /// A plan's ID was already taken by an earlier plan.
    DuplicatePlan { index: usize, plan: PlanId },
    /// A plan names a repository that the configuration doesn't have.
    UnknownRepository {
        index: usize,
        plan: PlanId,
        repository: RepositoryAlias,
    },
    /// A plan backs up nothing.
    NoSources { index: usize, plan: PlanId },
    /// Two entries are one repository: the same location, or the same
    /// repository ID (§7.3). A repository has one alias, so the history of
    /// its plans is one history; `first` is the earlier alias in alias order.
    SameRepository {
        first: RepositoryAlias,
        second: RepositoryAlias,
    },
    /// A notification rule sends to a channel the configuration doesn't have.
    UnknownChannel {
        rule: RuleName,
        channel: ChannelName,
    },
    /// A notification rule is for a plan the configuration doesn't have.
    UnknownRulePlan { rule: RuleName, plan: PlanId },
}

impl std::fmt::Display for Violation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Debug::fmt(self, f)
    }
}

impl Error for Violation {}

/// Why [`AgentConfig::record_id`] recorded nothing. The daemon tries again
/// the next time a job opens the repository, so none of these is a failure
/// of the job.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NotRecorded {
    /// The entry is gone, or is no longer the entry the job was made from:
    /// edited by hand, re-imported, moved, or given an ID meanwhile. The ID
    /// the job read may not be the repository the entry names now.
    Changed,
    /// The entry records an ID already. One recorded is never replaced: a
    /// location that opens another repository is refused
    /// (`repository-replaced`, §7.3), not recorded over.
    Recorded,
    /// Another entry records the ID: the two are one repository under two
    /// aliases, which a configuration can't hold (decision 49), so recording
    /// it would make the file one the daemon refuses to load.
    SameRepository { other: RepositoryAlias },
}

/// Why [`AgentConfig::add_plan`], [`AgentConfig::change_plan`] or
/// [`AgentConfig::remove_plan`] changed nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChangeRefused {
    /// The configuration has no plan with this ID: one removed meanwhile, or
    /// never there.
    UnknownPlan(PlanId),
    /// The configuration the change would make breaks a rule that reaches
    /// across its parts, the rule [`AgentConfig::new`] or
    /// [`AgentConfig::with_notifications`] reports.
    Violation(Violation),
}

/// What an agent is configured to do. It is whole or it isn't there: the only
/// way to build one is [`AgentConfig::new`], which checks the rules that
/// reach across its parts, and the default, which is empty.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AgentConfig {
    agent: AgentSettings,
    hooks: Hooks,
    repositories: BTreeMap<RepositoryAlias, RepositoryConfig>,
    plans: Vec<Plan>,
    notifications: Notifications,
    /// What AI agents may do without a token: the `[without-token]` table
    /// (§16, decision 127).
    without_token: Permissions,
    /// What `serve` starts with: the `[serve]` table (§16, decision 167).
    serve: ServeSettings,
}

impl AgentConfig {
    /// Checks the repositories first, in alias order: no two of them are one
    /// repository ([`RepositoryConfig::is`]), and the first pair found is
    /// reported. Then the plans one by one, in order; the first one to break
    /// a rule is reported. For each plan the rules are checked in this order:
    /// its ID is not one an earlier plan has, its repository is one of
    /// `repositories`, and it has at least one source.
    pub fn new(
        agent: AgentSettings,
        hooks: Hooks,
        repositories: BTreeMap<RepositoryAlias, RepositoryConfig>,
        plans: Vec<Plan>,
    ) -> Result<Self, Violation> {
        for (n, (first, entry)) in repositories.iter().enumerate() {
            let same = repositories
                .iter()
                .skip(n.saturating_add(1))
                .find(|(_, other)| other.is_entry(entry));
            if let Some((second, _)) = same {
                return Err(Violation::SameRepository {
                    first: first.clone(),
                    second: second.clone(),
                });
            }
        }
        let mut taken = BTreeSet::new();
        for (index, plan) in plans.iter().enumerate() {
            if !taken.insert(&plan.id) {
                return Err(Violation::DuplicatePlan {
                    index,
                    plan: plan.id.clone(),
                });
            }
            if !repositories.contains_key(&plan.repository) {
                return Err(Violation::UnknownRepository {
                    index,
                    plan: plan.id.clone(),
                    repository: plan.repository.clone(),
                });
            }
            if plan.sources.is_empty() {
                return Err(Violation::NoSources {
                    index,
                    plan: plan.id.clone(),
                });
            }
        }
        Ok(Self {
            agent,
            hooks,
            repositories,
            plans,
            notifications: Notifications::default(),
            without_token: Permissions::default(),
            serve: ServeSettings::default(),
        })
    }

    /// The configuration with `notifications` as its notification rules and
    /// channels, unless a rule names a plan the configuration doesn't have:
    /// [`Violation::UnknownRulePlan`], for the first such rule in name order
    /// and its first such plan.
    pub fn with_notifications(self, notifications: Notifications) -> Result<Self, Violation> {
        for (name, rule) in notifications.rules() {
            let unknown = rule
                .plans()
                .iter()
                .find(|plan| !self.plans.iter().any(|known| &known.id == *plan));
            if let Some(plan) = unknown {
                return Err(Violation::UnknownRulePlan {
                    rule: name.clone(),
                    plan: plan.clone(),
                });
            }
        }
        Ok(Self {
            notifications,
            ..self
        })
    }

    /// The configuration with `agent`, `hooks`, `repositories` and `plans`
    /// in place of its own, checked whole as [`AgentConfig::new`] and
    /// [`AgentConfig::with_notifications`] check a loaded one, its
    /// notification rules, what AI agents may do without a token and what
    /// `serve` starts with kept.
    /// Every change that rebuilds a configuration from its parts goes
    /// through here, so a change to one part never resets another it doesn't
    /// touch to its default.
    pub fn replacing(
        &self,
        agent: AgentSettings,
        hooks: Hooks,
        repositories: BTreeMap<RepositoryAlias, RepositoryConfig>,
        plans: Vec<Plan>,
    ) -> Result<Self, Violation> {
        let rebuilt = Self::new(agent, hooks, repositories, plans)?
            .with_notifications(self.notifications.clone())?;
        Ok(Self {
            without_token: self.without_token,
            serve: self.serve.clone(),
            ..rebuilt
        })
    }

    /// The notification rules and the channels they send to (§11).
    pub fn notifications(&self) -> &Notifications {
        &self.notifications
    }

    pub fn agent(&self) -> &AgentSettings {
        &self.agent
    }

    /// This configuration with `allowlist` as its dry-run allowlist, the
    /// rest as it is: a person sets it on the Settings page, and no
    /// proposal changes it (decision 89, point 13).
    pub fn with_dry_run_allowlist(&self, allowlist: DryRunAllowlist) -> Self {
        let mut changed = self.clone();
        changed.agent.dry_run_allowlist = allowlist;
        changed
    }

    /// What AI agents may do without a token: the daemon holds a request
    /// `ladderback mcp` marks as an AI agent's to it while sign-in is off
    /// (§10.1).
    pub fn without_token(&self) -> Permissions {
        self.without_token
    }

    /// This configuration with `permissions` as what AI agents may do
    /// without a token, the rest as it is: a person sets them in Settings,
    /// and no proposal changes them (§16, decision 127).
    #[must_use]
    pub fn with_without_token(&self, permissions: Permissions) -> Self {
        Self {
            without_token: permissions,
            ..self.clone()
        }
    }

    /// What `serve` starts with, before its flags override it (§16,
    /// decisions 136 and 167).
    pub fn serve(&self) -> &ServeSettings {
        &self.serve
    }

    /// This configuration with `serve` as what `serve` starts with, the rest
    /// as it is.
    #[must_use]
    pub fn with_serve(&self, serve: ServeSettings) -> Self {
        Self {
            serve,
            ..self.clone()
        }
    }

    /// The hooks that wrap every operation of the agent.
    pub fn hooks(&self) -> &Hooks {
        &self.hooks
    }

    /// The repositories, in the order of their aliases.
    pub fn repositories(&self) -> &BTreeMap<RepositoryAlias, RepositoryConfig> {
        &self.repositories
    }

    /// A redactor for each repository's settings and for each of its
    /// further locations: together they mask every secret the configuration
    /// holds as text.
    pub fn redactors(&self) -> Vec<crate::secrets::Redactor> {
        self.repositories
            .values()
            .flat_map(|repository| {
                std::iter::once(repository.settings.redactor()).chain(
                    repository
                        .locations
                        .further
                        .iter()
                        .map(super::Location::redactor),
                )
            })
            .collect()
    }

    pub fn repository(&self, alias: &RepositoryAlias) -> Option<&RepositoryConfig> {
        self.repositories.get(alias)
    }

    /// What every repository's settings hold as text that a redactor masks,
    /// at each of its locations ([`RepositoryConfig::written_secrets`]):
    /// a program the agent runs can print any of them, such as a hook that
    /// shows the configuration file (security.md §10.2).
    pub fn written_secrets(&self) -> Vec<SecretValue> {
        self.repositories
            .values()
            .flat_map(RepositoryConfig::written_secrets)
            .collect()
    }

    /// How many repositories read their password from the OS keyring
    /// (`password-keyring`).
    pub fn keyring_passwords(&self) -> usize {
        self.repositories
            .values()
            .filter(|entry| {
                matches!(
                    entry.settings.password,
                    crate::secrets::SecretRef::Keyring(_)
                )
            })
            .count()
    }

    /// The plans, in the order they were written.
    pub fn plans(&self) -> &[Plan] {
        &self.plans
    }

    pub fn plan(&self, id: &PlanId) -> Option<&Plan> {
        self.plans.iter().find(|plan| &plan.id == id)
    }

    /// The alias the repository `settings` describe, with the ID `id` when it
    /// is known, is already configured under (§7.3: one alias per
    /// repository; [`RepositoryConfig::is`] says which entry is it).
    pub fn alias_of(
        &self,
        settings: &RepositorySettings,
        id: Option<&RepositoryId>,
    ) -> Option<&RepositoryAlias> {
        self.repositories
            .iter()
            .find(|(_, entry)| entry.is(settings, id))
            .map(|(alias, _)| alias)
    }

    /// The name the repository `id` goes by here, as a hub names another
    /// machine's repository (decision 210): the alias of the entry that
    /// records that ID, else the ID's first 8 digits.
    pub fn name_of(&self, id: &RepositoryId) -> RepositoryAlias {
        self.repositories
            .iter()
            .find(|(_, entry)| entry.id.as_ref() == Some(id))
            .map_or_else(
                || RepositoryAlias::of_short_id(id),
                |(alias, _)| alias.clone(),
            )
    }

    /// The configuration with `id`, the repository a job opened, recorded
    /// as the repository ID of the entry `alias` (§6.1, decision 57), the
    /// rest of it as it is. Recorded only while that entry is still `read`,
    /// the entry as the job that opened the repository read it, and records
    /// no ID; and only when no other entry is that repository, by the rule
    /// [`AgentConfig::new`] checks, so the result is a configuration it
    /// would build.
    pub fn record_id(
        &self,
        alias: &RepositoryAlias,
        read: &RepositoryConfig,
        id: &RepositoryId,
    ) -> Result<Self, NotRecorded> {
        let entry = match self.repositories.get(alias) {
            Some(entry) if entry == read => entry,
            // An earlier job made from the same read recorded this ID.
            Some(entry)
                if entry.id.as_ref() == Some(id)
                    && read.id.is_none()
                    && RepositoryConfig {
                        id: None,
                        ..entry.clone()
                    } == *read =>
            {
                return Err(NotRecorded::Recorded);
            }
            _ => return Err(NotRecorded::Changed),
        };
        if entry.id.is_some() {
            return Err(NotRecorded::Recorded);
        }
        let same = self
            .repositories
            .iter()
            .find(|(other, config)| *other != alias && config.is(&entry.settings, Some(id)));
        if let Some((other, _)) = same {
            return Err(NotRecorded::SameRepository {
                other: other.clone(),
            });
        }
        let mut recorded = self.clone();
        if let Some(entry) = recorded.repositories.get_mut(alias) {
            entry.id = Some(id.clone());
        }
        Ok(recorded)
    }

    /// The configuration with `plan` added after its last plan, the rest of
    /// it as it is, by the rules [`AgentConfig::new`] checks: a plan whose ID
    /// another has is refused as [`Violation::DuplicatePlan`] at the end of
    /// the list.
    pub fn add_plan(&self, plan: Plan) -> Result<Self, ChangeRefused> {
        let mut plans = self.plans.clone();
        plans.push(plan);
        self.with_plans(plans)
    }

    /// The configuration with `plan` in place of the plan with its ID, where
    /// that plan stands, the rest of it as it is, by the rules
    /// [`AgentConfig::new`] checks.
    pub fn change_plan(&self, plan: Plan) -> Result<Self, ChangeRefused> {
        let mut plans = self.plans.clone();
        let Some(known) = plans.iter_mut().find(|known| known.id == plan.id) else {
            return Err(ChangeRefused::UnknownPlan(plan.id));
        };
        *known = plan;
        self.with_plans(plans)
    }

    /// The configuration without the plan `id`, the others in their order.
    /// A plan a notification rule names is refused as
    /// [`Violation::UnknownRulePlan`]: the rule would name a plan the
    /// configuration doesn't have.
    pub fn remove_plan(&self, id: &PlanId) -> Result<Self, ChangeRefused> {
        if self.plan(id).is_none() {
            return Err(ChangeRefused::UnknownPlan(id.clone()));
        }
        let mut plans = self.plans.clone();
        plans.retain(|plan| &plan.id != id);
        self.with_plans(plans)
    }

    /// The configuration with `plans` as its plans, the rest of it as it is,
    /// checked whole as a loaded one is.
    fn with_plans(&self, plans: Vec<Plan>) -> Result<Self, ChangeRefused> {
        self.replacing(
            self.agent.clone(),
            self.hooks.clone(),
            self.repositories.clone(),
            plans,
        )
        .map_err(ChangeRefused::Violation)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::planning::{GroupBy, Maintenance, RepositorySettings, Source};
    use crate::secrets::SecretRef;

    fn alias(text: &str) -> RepositoryAlias {
        RepositoryAlias::parse(text).unwrap()
    }

    fn id(text: &str) -> PlanId {
        PlanId::parse(text).unwrap()
    }

    fn repository(maintenance: Maintenance) -> RepositoryConfig {
        RepositoryConfig {
            locations: Default::default(),
            id: None,
            settings: RepositorySettings {
                repository: "/srv/demo-repo".to_owned(),
                repo_hot: None,
                password: SecretRef::Env("DEMO_PASSWORD".to_owned()),
                options: BTreeMap::new(),
                options_hot: BTreeMap::new(),
                options_cold: BTreeMap::new(),
            },
            maintenance,
            group_by: GroupBy::default(),
            hooks: Hooks::default(),
            schedules: Default::default(),
        }
    }

    /// One entry per alias, each at a location of its own.
    fn repositories(aliases: &[&str]) -> BTreeMap<RepositoryAlias, RepositoryConfig> {
        aliases
            .iter()
            .map(|name| (alias(name), at(&format!("/srv/{name}"), None)))
            .collect()
    }

    /// An entry at `location`, with the repository ID `id` when given.
    fn at(location: &str, id: Option<&str>) -> RepositoryConfig {
        let mut entry = repository(Maintenance::None);
        entry.settings.repository = location.to_owned();
        entry.id = id.map(repository_id);
        entry
    }

    fn repository_id(hex: &str) -> RepositoryId {
        RepositoryId::parse(&hex.repeat(32)).unwrap()
    }

    fn plan(plan: &str, repository: &str) -> Plan {
        Plan::new(
            id(plan),
            alias(repository),
            vec![Source::parse("/home/demo").unwrap()],
        )
    }

    fn config(
        repositories: BTreeMap<RepositoryAlias, RepositoryConfig>,
        plans: Vec<Plan>,
    ) -> Result<AgentConfig, Violation> {
        AgentConfig::new(
            AgentSettings::default(),
            Hooks::default(),
            repositories,
            plans,
        )
    }

    #[test]
    fn concurrency_is_one_up_to_sixty_four() {
        assert_eq!(Concurrency::MAX, 64);
        for value in [1, 2, 8, 63, 64] {
            assert_eq!(i64::from(Concurrency::new(value).unwrap().get()), value);
        }
        for value in [0, -1, 65, 256, i64::MIN, i64::MAX] {
            assert_eq!(
                Concurrency::new(value),
                Err(InvalidValue::new(ValueKind::Concurrency, value.to_string())),
                "{value}"
            );
        }
    }

    #[test]
    fn an_agent_runs_one_operation_at_a_time_unless_told_otherwise() {
        assert_eq!(Concurrency::default().get(), 1);
    }

    #[test]
    fn nice_is_zero_up_to_nineteen() {
        assert_eq!(Nice::MAX, 19);
        for value in [0, 1, 10, 18, 19] {
            assert_eq!(i64::from(Nice::new(value).unwrap().get()), value);
        }
        for value in [-1, 20, 256, i64::MIN, i64::MAX] {
            assert_eq!(
                Nice::new(value),
                Err(InvalidValue::new(ValueKind::Nice, value.to_string())),
                "{value}"
            );
        }
    }

    #[test]
    fn an_agent_given_no_nice_works_in_the_background_and_one_given_a_nice_at_it() {
        assert_eq!(AgentSettings::default().priority(), Priority::Background);
        for value in [0, 7, 19] {
            let nice = Nice::new(value).unwrap();
            let settings = AgentSettings {
                nice: Some(nice),
                ..AgentSettings::default()
            };
            assert_eq!(settings.priority(), Priority::Nice(nice), "{value}");
        }
    }

    /// In the background, a backup's disk is served last, and maintenance,
    /// which holds the repository's lock, keeps its turn; a nice of its own
    /// leaves the disk as it started (decision 209).
    #[test]
    fn background_work_holding_the_lock_keeps_its_turn_at_the_disk() {
        let seven = Nice::new(7).unwrap();
        let lowered = |priority: Priority, work| priority.lowering(work);
        assert_eq!(
            lowered(Priority::Background, BackgroundWork::Backup),
            Lowering {
                nice: Nice::POLITEST,
                disk: DiskPriority::Idle,
            }
        );
        assert_eq!(
            lowered(Priority::Background, BackgroundWork::Maintenance),
            Lowering {
                nice: Nice::POLITEST,
                disk: DiskPriority::LowestBestEffort,
            }
        );
        for work in [
            BackgroundWork::Backup,
            BackgroundWork::Hook,
            BackgroundWork::Maintenance,
        ] {
            assert_eq!(
                lowered(Priority::Nice(seven), work),
                Lowering {
                    nice: seven,
                    disk: DiskPriority::AsStarted,
                },
                "{work:?}"
            );
        }
        assert_eq!(Nice::POLITEST.get(), 19);
    }

    /// In the background, a hook keeps its turn at the disk, as
    /// maintenance does: an idle class on a busy disk could run it into its
    /// fixed timeout and fail the backup it runs around (decision 209).
    #[test]
    fn a_hook_in_the_background_keeps_its_turn_at_the_disk() {
        assert_eq!(
            Priority::Background.lowering(BackgroundWork::Hook),
            Lowering {
                nice: Nice::POLITEST,
                disk: DiskPriority::LowestBestEffort,
            }
        );
    }

    #[test]
    fn an_agent_that_was_told_nothing_has_only_defaults() {
        let settings = AgentSettings::default();
        assert_eq!(settings.hostname, None);
        assert_eq!(settings.concurrency.get(), 1);
        assert_eq!(settings.nice, None);
        assert!(!settings.allow_hub_restore);
        assert_eq!(settings.locale, None);
        assert_eq!(settings.update_check, UpdateCheck::On);
        assert_eq!(settings.restore_folder, None);
    }

    #[test]
    fn an_empty_configuration_is_valid_and_is_the_default() {
        let empty = config(BTreeMap::new(), Vec::new()).unwrap();
        assert_eq!(empty, AgentConfig::default());
        assert!(empty.repositories().is_empty());
        assert!(empty.plans().is_empty());
        assert!(empty.hooks().is_empty());
        assert_eq!(empty.agent(), &AgentSettings::default());
    }

    #[test]
    fn setting_the_dry_run_allowlist_changes_nothing_else() {
        let config = AgentConfig::new(
            AgentSettings {
                hostname: Some(Hostname::parse("demo-host").unwrap()),
                ..AgentSettings::default()
            },
            Hooks::default(),
            repositories(&["nas"]),
            Vec::new(),
        )
        .unwrap();
        let allowlist = DryRunAllowlist::new(vec![
            crate::planning::DryRunFolder::parse("/srv/demo").unwrap(),
        ])
        .unwrap();
        let changed = config.with_dry_run_allowlist(allowlist.clone());
        assert_eq!(changed.agent().dry_run_allowlist, allowlist);
        assert_eq!(
            changed.with_dry_run_allowlist(DryRunAllowlist::default()),
            config
        );
    }

    #[test]
    fn a_configuration_keeps_what_it_was_given() {
        let settings = AgentSettings {
            hostname: Some(Hostname::parse("demo-host").unwrap()),
            concurrency: Concurrency::new(2).unwrap(),
            maintenance_concurrency: Concurrency::new(3).unwrap(),
            nice: Some(Nice::new(10).unwrap()),
            allow_hub_restore: true,
            hub_commands: HubCommands::Off,
            locale: Some(Locale::parse("en-US").unwrap()),
            update_check: UpdateCheck::Off,
            restore_folder: Some(RestoreFolder::parse("/srv/restores").unwrap()),
            dry_run_allowlist: DryRunAllowlist::new(vec![
                crate::planning::DryRunFolder::parse("/srv/demo").unwrap(),
            ])
            .unwrap(),
        };
        let hooks = Hooks {
            run_before: vec![crate::planning::HookEntry::parse("true").unwrap()],
            ..Hooks::default()
        };
        let mut repositories = repositories(&["nas"]);
        repositories.insert(alias("cloud"), repository(Maintenance::Local));
        let plans = vec![plan("home", "nas"), plan("work", "cloud")];

        let config = AgentConfig::new(
            settings.clone(),
            hooks.clone(),
            repositories.clone(),
            plans.clone(),
        )
        .unwrap();

        assert_eq!(config.agent(), &settings);
        assert_eq!(config.hooks(), &hooks);
        assert_eq!(config.repositories(), &repositories);
        assert_eq!(config.plans(), plans.as_slice());
        assert_eq!(
            config.repository(&alias("cloud")),
            Some(&repository(Maintenance::Local))
        );
        assert_eq!(config.repository(&alias("elsewhere")), None);
        assert_eq!(config.plan(&id("work")), plans.get(1));
        assert_eq!(config.plan(&id("home")), plans.first());
        assert_eq!(config.plan(&id("missing")), None);
        assert_ne!(config, AgentConfig::default());
    }

    #[test]
    fn repositories_are_listed_in_the_order_of_their_aliases() {
        let config = config(repositories(&["zeta", "alpha", "mid"]), Vec::new()).unwrap();
        let aliases: Vec<_> = config.repositories().keys().map(|a| a.as_str()).collect();
        assert_eq!(aliases, ["alpha", "mid", "zeta"]);
    }

    #[test]
    fn plans_are_listed_in_the_order_they_were_written() {
        let config = config(
            repositories(&["nas"]),
            vec![plan("zeta", "nas"), plan("alpha", "nas")],
        )
        .unwrap();
        let ids: Vec<_> = config.plans().iter().map(|p| p.id.as_str()).collect();
        assert_eq!(ids, ["zeta", "alpha"]);
    }

    #[test]
    fn a_plan_must_name_a_repository_the_configuration_has() {
        let result = config(
            repositories(&["nas"]),
            vec![plan("home", "nas"), plan("work", "cloud")],
        );
        assert_eq!(
            result,
            Err(Violation::UnknownRepository {
                index: 1,
                plan: id("work"),
                repository: alias("cloud"),
            })
        );
    }

    #[test]
    fn a_configuration_without_repositories_has_no_plans() {
        assert_eq!(
            config(BTreeMap::new(), vec![plan("home", "nas")]),
            Err(Violation::UnknownRepository {
                index: 0,
                plan: id("home"),
                repository: alias("nas"),
            })
        );
    }

    #[test]
    fn plan_ids_are_unique() {
        let result = config(
            repositories(&["nas"]),
            vec![
                plan("home", "nas"),
                plan("work", "nas"),
                plan("home", "nas"),
            ],
        );
        assert_eq!(
            result,
            Err(Violation::DuplicatePlan {
                index: 2,
                plan: id("home"),
            })
        );
    }

    #[test]
    fn a_plan_must_back_up_something() {
        let mut empty = plan("work", "nas");
        empty.sources.clear();
        let result = config(repositories(&["nas"]), vec![plan("home", "nas"), empty]);
        assert_eq!(
            result,
            Err(Violation::NoSources {
                index: 1,
                plan: id("work"),
            })
        );
    }

    #[test]
    fn a_plan_is_checked_for_a_duplicate_then_a_repository_then_its_sources() {
        let mut no_sources = plan("home", "cloud");
        no_sources.sources.clear();

        // Duplicate, unknown repository and no sources: the duplicate.
        assert_eq!(
            config(
                repositories(&["nas"]),
                vec![plan("home", "nas"), no_sources.clone()]
            ),
            Err(Violation::DuplicatePlan {
                index: 1,
                plan: id("home")
            })
        );

        // Unknown repository and no sources: the repository.
        assert_eq!(
            config(repositories(&["nas"]), vec![no_sources]),
            Err(Violation::UnknownRepository {
                index: 0,
                plan: id("home"),
                repository: alias("cloud"),
            })
        );
    }

    #[test]
    fn the_first_plan_to_break_a_rule_is_the_one_reported() {
        let mut no_sources = plan("first", "nas");
        no_sources.sources.clear();
        assert_eq!(
            config(
                repositories(&["nas"]),
                vec![no_sources, plan("second", "cloud"), plan("first", "nas"),]
            ),
            Err(Violation::NoSources {
                index: 0,
                plan: id("first")
            })
        );
    }

    #[test]
    fn two_entries_at_one_location_are_one_repository_and_refused() {
        let entries = BTreeMap::from([
            (alias("nas"), at("/srv/demo-repo", None)),
            (alias("cloud"), at("/srv/other", None)),
            (alias("nas-2"), at("/srv/demo-repo", None)),
        ]);
        assert_eq!(
            config(entries, vec![plan("home", "nas")]),
            Err(Violation::SameRepository {
                first: alias("nas"),
                second: alias("nas-2"),
            })
        );
    }

    #[test]
    fn two_entries_with_one_repository_id_are_one_repository_and_refused() {
        let entries = BTreeMap::from([
            (alias("laptop"), at("sftp:demo@nas:/srv/repo", Some("07"))),
            (alias("mounted"), at("/Volumes/nas/repo", Some("07"))),
        ]);
        assert_eq!(
            config(entries, Vec::new()),
            Err(Violation::SameRepository {
                first: alias("laptop"),
                second: alias("mounted"),
            })
        );
    }

    #[test]
    fn entries_at_other_locations_without_one_shared_id_are_other_repositories() {
        let entries = BTreeMap::from([
            (alias("a"), at("/srv/a", Some("07"))),
            (alias("b"), at("/srv/b", Some("08"))),
            (alias("c"), at("/srv/c", None)),
            (alias("d"), at("/srv/d", None)),
        ]);
        let config = config(entries, Vec::new()).unwrap();
        // A request that knows no ID matches no entry that knows none either.
        assert_eq!(config.alias_of(&location("/srv/e"), None), None);
        assert_eq!(
            config.alias_of(&location("/srv/d"), None),
            Some(&alias("d"))
        );
    }

    #[test]
    fn the_repository_a_location_or_an_id_names_is_found_under_its_alias() {
        let entries = BTreeMap::from([
            (alias("cloud"), at("/srv/cloud", None)),
            (alias("nas"), at("/srv/nas", Some("07"))),
        ]);
        let config = config(entries, Vec::new()).unwrap();
        let seven = repository_id("07");
        let eight = repository_id("08");
        assert_eq!(
            config.alias_of(&location("/srv/nas"), None),
            Some(&alias("nas"))
        );
        assert_eq!(
            config.alias_of(&location("/srv/cloud"), Some(&eight)),
            Some(&alias("cloud"))
        );
        assert_eq!(
            config.alias_of(&location("/Volumes/nas"), Some(&seven)),
            Some(&alias("nas"))
        );
        // Two known IDs decide alone: the location now holds another one.
        assert_eq!(config.alias_of(&location("/srv/nas"), Some(&eight)), None);
        assert_eq!(
            config.alias_of(&location("/srv/elsewhere"), Some(&eight)),
            None
        );
        assert_eq!(config.alias_of(&location("/srv/elsewhere"), None), None);
    }

    #[test]
    fn a_repository_goes_by_the_alias_that_records_its_id_else_its_short_id() {
        let entries = BTreeMap::from([
            (alias("cloud"), at("/srv/cloud", None)),
            (alias("nas"), at("/srv/nas", Some("07"))),
        ]);
        let config = config(entries, Vec::new()).unwrap();
        assert_eq!(config.name_of(&repository_id("07")), alias("nas"));
        assert_eq!(config.name_of(&repository_id("a8")), alias("a8a8a8a8"));
    }

    /// An `opendal:` repository's bucket or root is in its options, and a
    /// hot/cold one has two halves: a location is all of them, so a change
    /// to any one, a credential aside (below), is another repository.
    #[test]
    fn entries_that_differ_in_any_part_of_the_location_are_other_repositories() {
        type Change = (&'static str, fn(&mut RepositorySettings));
        let base = || at("opendal:b2", None);
        let changes: [Change; 5] = [
            ("repository", |s| s.repository = "opendal:s3".to_owned()),
            ("repo-hot", |s| s.repo_hot = Some("/srv/hot".to_owned())),
            ("options", |s| {
                s.options.insert("bucket".to_owned(), "docs".to_owned());
            }),
            ("options-hot", |s| {
                s.options_hot.insert("bucket".to_owned(), "docs".to_owned());
            }),
            ("options-cold", |s| {
                s.options_cold
                    .insert("bucket".to_owned(), "docs".to_owned());
            }),
        ];
        for (part, change) in changes {
            let mut other = base();
            change(&mut other.settings);
            let entries = BTreeMap::from([(alias("photos"), base()), (alias("docs"), other)]);
            assert!(config(entries, Vec::new()).is_ok(), "{part}");
        }
    }

    #[test]
    fn the_password_is_not_part_of_the_location() {
        let mut other = at("/srv/demo-repo", None);
        other.settings.password = SecretRef::Env("OTHER_PASSWORD".to_owned());
        let entries = BTreeMap::from([
            (alias("nas"), at("/srv/demo-repo", None)),
            (alias("nas-2"), other),
        ]);
        assert_eq!(
            config(entries, Vec::new()),
            Err(Violation::SameRepository {
                first: alias("nas"),
                second: alias("nas-2"),
            })
        );
    }

    /// A credential is how to open the repository, as the password is: an
    /// option whose name the inline-secret warning takes for one is left
    /// out of the location, so moving it from text to `${VAR}`, adding one
    /// or removing one leaves the same repository. Every other option still
    /// counts (the test above).
    #[test]
    fn credential_options_are_not_part_of_the_location() {
        type Change = (&'static str, fn(&mut RepositorySettings));
        let base = || {
            let mut entry = at("opendal:s3", None);
            entry
                .settings
                .options
                .insert("secret_access_key".to_owned(), "not-a-real-key".to_owned());
            entry
        };
        let changes: [Change; 4] = [
            ("moved to a variable", |s| {
                s.options.insert(
                    "secret_access_key".to_owned(),
                    "${AWS_SECRET_ACCESS_KEY}".to_owned(),
                );
            }),
            ("removed", |s| {
                s.options.remove("secret_access_key");
            }),
            ("added to options-hot", |s| {
                s.options_hot
                    .insert("Session-Token".to_owned(), "not-a-real-token".to_owned());
            }),
            ("added to options-cold", |s| {
                s.options_cold
                    .insert("sas_token".to_owned(), "not-a-real-token".to_owned());
            }),
        ];
        for (part, change) in changes {
            let mut other = base();
            change(&mut other.settings);
            let entries = BTreeMap::from([(alias("nas"), base()), (alias("nas-2"), other)]);
            assert_eq!(
                config(entries, Vec::new()),
                Err(Violation::SameRepository {
                    first: alias("nas"),
                    second: alias("nas-2"),
                }),
                "{part}"
            );
        }
    }

    /// On a drive (opendal's Dropbox, Google Drive, OneDrive and Yandex
    /// Disk) only a credential names the account, so two accounts can hold
    /// one `root`: there the credentials are part of the location, lest one
    /// account's plans back up into the other's. The service is opendal's
    /// scheme, which opendal reads without case and up to a `:`.
    #[test]
    fn a_drives_credentials_are_part_of_its_location() {
        let drives = [
            "opendal:dropbox",
            "opendal:gdrive",
            "opendal:onedrive",
            "opendal:yandex-disk",
            "opendal:Dropbox",
            "opendal:gdrive:",
        ];
        for drive in drives {
            let account = |token: &str| {
                let mut entry = at(drive, None);
                let options = &mut entry.settings.options;
                options.insert("root".to_owned(), "/ladderback".to_owned());
                options.insert("access_token".to_owned(), token.to_owned());
                entry
            };
            let two = BTreeMap::from([
                (alias("home"), account("not-a-real-token-home")),
                (alias("work"), account("not-a-real-token-work")),
            ]);
            assert!(config(two, Vec::new()).is_ok(), "{drive}");
            let one = BTreeMap::from([
                (alias("home"), account("not-a-real-token-home")),
                (alias("home-2"), account("not-a-real-token-home")),
            ]);
            assert_eq!(
                config(one, Vec::new()),
                Err(Violation::SameRepository {
                    first: alias("home"),
                    second: alias("home-2"),
                }),
                "{drive}"
            );
        }
    }

    /// `options` reach both halves of a hot/cold repository, `options-hot`
    /// only `repo-hot` and `options-cold` only `repository`: a credential
    /// counts in the sets that reach a drive, and nowhere else.
    #[test]
    fn a_drives_credentials_count_only_in_the_options_that_reach_it() {
        type Set = fn(&mut RepositorySettings) -> &mut BTreeMap<String, String>;
        let options: Set = |s| &mut s.options;
        let hot: Set = |s| &mut s.options_hot;
        let cold: Set = |s| &mut s.options_cold;
        let cases: [(&str, &str, Set, &str, bool); 6] = [
            ("opendal:s3", "opendal:dropbox", options, "options", false),
            ("opendal:s3", "opendal:dropbox", hot, "options-hot", false),
            ("opendal:s3", "opendal:dropbox", cold, "options-cold", true),
            ("opendal:onedrive", "opendal:s3", options, "options", false),
            ("opendal:onedrive", "opendal:s3", hot, "options-hot", true),
            (
                "opendal:onedrive",
                "opendal:s3",
                cold,
                "options-cold",
                false,
            ),
        ];
        for (cold_half, hot_half, set, name, same) in cases {
            let account = |token: &str| {
                let mut entry = at(cold_half, None);
                entry.settings.repo_hot = Some(hot_half.to_owned());
                set(&mut entry.settings).insert("refresh_token".to_owned(), token.to_owned());
                entry
            };
            let entries = BTreeMap::from([
                (alias("home"), account("not-a-real-token-home")),
                (alias("work"), account("not-a-real-token-work")),
            ]);
            assert_eq!(
                config(entries, Vec::new()).is_err(),
                same,
                "{name} of {cold_half} with {hot_half}"
            );
        }
    }

    /// The location now holds another repository than one of the two
    /// recorded: they are two repositories, and the stale entry's jobs are
    /// refused when they open it.
    #[test]
    fn entries_at_one_location_with_other_ids_are_other_repositories() {
        let entries = BTreeMap::from([
            (alias("old"), at("/srv/demo-repo", Some("07"))),
            (alias("new"), at("/srv/demo-repo", Some("08"))),
        ]);
        assert!(config(entries, Vec::new()).is_ok());
    }

    #[test]
    fn the_repositories_are_checked_before_the_plans() {
        let entries = BTreeMap::from([
            (alias("nas"), at("/srv/demo-repo", None)),
            (alias("nas-2"), at("/srv/demo-repo", None)),
        ]);
        assert_eq!(
            config(entries, vec![plan("home", "cloud")]),
            Err(Violation::SameRepository {
                first: alias("nas"),
                second: alias("nas-2"),
            })
        );
    }

    /// An entry with no ID, alone in a configuration with a plan.
    fn unrecorded() -> AgentConfig {
        config(
            BTreeMap::from([(alias("nas"), at("/srv/demo-repo", None))]),
            vec![plan("home", "nas")],
        )
        .unwrap()
    }

    #[test]
    fn an_id_is_recorded_in_an_entry_that_is_as_the_job_read_it() {
        let before = unrecorded();
        let read = before.repository(&alias("nas")).unwrap().clone();
        let recorded = before
            .record_id(&alias("nas"), &read, &repository_id("07"))
            .unwrap();
        let mut expected = read;
        expected.id = Some(repository_id("07"));
        assert_eq!(recorded.repository(&alias("nas")), Some(&expected));
        assert_eq!(recorded.plans(), before.plans());
        assert_eq!(recorded.agent(), before.agent());
        assert_eq!(recorded.hooks(), before.hooks());
    }

    #[test]
    fn an_entry_edited_since_the_job_read_it_records_nothing() {
        let before = unrecorded();
        let mut read = before.repository(&alias("nas")).unwrap().clone();
        read.maintenance = Maintenance::Local;
        assert_eq!(
            before.record_id(&alias("nas"), &read, &repository_id("07")),
            Err(NotRecorded::Changed)
        );
    }

    #[test]
    fn an_entry_moved_since_the_job_read_it_records_nothing() {
        let before = unrecorded();
        for moved in [
            at("/srv/elsewhere", None),
            RepositoryConfig {
                locations: Default::default(),
                settings: RepositorySettings {
                    repo_hot: Some("/srv/demo-hot".to_owned()),
                    ..location("/srv/demo-repo")
                },
                ..at("/srv/demo-repo", None)
            },
        ] {
            assert_eq!(
                before.record_id(&alias("nas"), &moved, &repository_id("07")),
                Err(NotRecorded::Changed),
                "{moved:?}"
            );
        }
    }

    #[test]
    fn an_entry_removed_since_the_job_read_it_records_nothing() {
        let before = unrecorded();
        let read = before.repository(&alias("nas")).unwrap().clone();
        assert_eq!(
            before.record_id(&alias("cloud"), &read, &repository_id("07")),
            Err(NotRecorded::Changed)
        );
    }

    #[test]
    fn an_entry_that_records_an_id_keeps_it() {
        let before = config(
            BTreeMap::from([(alias("nas"), at("/srv/demo-repo", Some("08")))]),
            Vec::new(),
        )
        .unwrap();
        let read = before.repository(&alias("nas")).unwrap().clone();
        assert_eq!(
            before.record_id(&alias("nas"), &read, &repository_id("07")),
            Err(NotRecorded::Recorded)
        );
    }

    #[test]
    fn an_entry_that_records_the_id_the_job_opened_is_recorded_already() {
        let before = unrecorded();
        let read = before.repository(&alias("nas")).unwrap().clone();
        let after = before
            .record_id(&alias("nas"), &read, &repository_id("07"))
            .unwrap();
        assert_eq!(
            after.record_id(&alias("nas"), &read, &repository_id("07")),
            Err(NotRecorded::Recorded)
        );
        assert_eq!(
            after.record_id(&alias("nas"), &read, &repository_id("08")),
            Err(NotRecorded::Changed)
        );
        let mut moved = read;
        moved.maintenance = Maintenance::Local;
        assert_eq!(
            after.record_id(&alias("nas"), &moved, &repository_id("07")),
            Err(NotRecorded::Changed)
        );
    }

    #[test]
    fn an_id_another_entry_records_is_not_recorded_twice() {
        for (other, ours) in [("laptop", "nas"), ("usb", "nas")] {
            let before = config(
                BTreeMap::from([
                    (alias(other), at("sftp:demo@nas:/srv/repo", Some("07"))),
                    (alias(ours), at("/Volumes/nas/repo", None)),
                ]),
                Vec::new(),
            )
            .unwrap();
            let read = before.repository(&alias(ours)).unwrap().clone();
            assert_eq!(
                before.record_id(&alias(ours), &read, &repository_id("07")),
                Err(NotRecorded::SameRepository {
                    other: alias(other)
                })
            );
            let recorded = before
                .record_id(&alias(ours), &read, &repository_id("08"))
                .unwrap();
            assert_eq!(
                recorded.repository(&alias(ours)).unwrap().id,
                Some(repository_id("08"))
            );
        }
    }

    fn location(text: &str) -> RepositorySettings {
        at(text, None).settings
    }

    /// A rule `failures`, sending to a channel `ops`, for the plans `plans`.
    fn notifications_for(plans: &[&str]) -> Notifications {
        use crate::notifications::{Channel, ChannelKind, EventKind, Rule};
        let ops = ChannelName::parse("ops").unwrap();
        let channel = Channel::new(
            ChannelKind::Ntfy,
            SecretRef::Env("DEMO_TOPIC_URL".to_owned()),
            None,
        )
        .unwrap();
        let rule = Rule::new(
            [EventKind::BackupFailed].into(),
            ops.clone(),
            plans.iter().map(|plan| id(plan)).collect(),
            None,
        )
        .unwrap();
        Notifications::new(
            BTreeMap::from([(ops, channel)]),
            BTreeMap::from([(RuleName::parse("failures").unwrap(), rule)]),
        )
        .unwrap()
    }

    /// A configuration with the repository `nas` and `plans` on it, in
    /// order, and a rule for the plans `ruled`.
    fn with_plans(plans: &[&str], ruled: &[&str]) -> AgentConfig {
        config(
            repositories(&["nas"]),
            plans.iter().map(|name| plan(name, "nas")).collect(),
        )
        .unwrap()
        .with_notifications(notifications_for(ruled))
        .unwrap()
    }

    fn ids(config: &AgentConfig) -> Vec<&str> {
        config.plans().iter().map(|plan| plan.id.as_str()).collect()
    }

    #[test]
    fn an_added_plan_comes_last_and_the_rest_stays() {
        let before = with_plans(&["home", "docs"], &["home"]);
        let mut added = plan("media", "nas");
        added.label = Some("Media".to_owned());
        let after = before.add_plan(added.clone()).unwrap();
        assert_eq!(ids(&after), ["home", "docs", "media"]);
        assert_eq!(after.plan(&id("media")), Some(&added));
        assert_eq!(after.repositories(), before.repositories());
        assert_eq!(after.notifications(), &notifications_for(&["home"]));
    }

    #[test]
    fn a_plan_whose_id_another_has_is_refused_at_the_end_of_the_list() {
        let before = with_plans(&["home", "docs"], &[]);
        assert_eq!(
            before.add_plan(plan("home", "nas")),
            Err(ChangeRefused::Violation(Violation::DuplicatePlan {
                index: 2,
                plan: id("home"),
            }))
        );
    }

    #[test]
    fn an_added_plan_for_a_repository_the_configuration_lacks_is_refused() {
        let before = with_plans(&["home"], &[]);
        assert_eq!(
            before.add_plan(plan("docs", "elsewhere")),
            Err(ChangeRefused::Violation(Violation::UnknownRepository {
                index: 1,
                plan: id("docs"),
                repository: alias("elsewhere"),
            }))
        );
    }

    #[test]
    fn an_added_plan_that_backs_up_nothing_is_refused() {
        let before = with_plans(&[], &[]);
        assert_eq!(
            before.add_plan(Plan::new(id("home"), alias("nas"), Vec::new())),
            Err(ChangeRefused::Violation(Violation::NoSources {
                index: 0,
                plan: id("home"),
            }))
        );
    }

    #[test]
    fn a_changed_plan_stays_where_it_stands() {
        let before = with_plans(&["home", "docs", "media"], &["docs"]);
        let mut changed = plan("docs", "nas");
        changed.sources = vec![Source::parse("/srv/docs").unwrap()];
        let after = before.change_plan(changed.clone()).unwrap();
        assert_eq!(ids(&after), ["home", "docs", "media"]);
        assert_eq!(after.plan(&id("docs")), Some(&changed));
        assert_eq!(after.plan(&id("home")), before.plan(&id("home")));
        assert_eq!(after.notifications(), &notifications_for(&["docs"]));
    }

    #[test]
    fn a_change_to_a_plan_the_configuration_lacks_is_refused() {
        let before = with_plans(&["home"], &[]);
        assert_eq!(
            before.change_plan(plan("docs", "nas")),
            Err(ChangeRefused::UnknownPlan(id("docs")))
        );
    }

    #[test]
    fn a_plan_changed_to_a_repository_the_configuration_lacks_is_refused_where_it_stands() {
        let before = with_plans(&["home", "docs"], &[]);
        assert_eq!(
            before.change_plan(plan("docs", "elsewhere")),
            Err(ChangeRefused::Violation(Violation::UnknownRepository {
                index: 1,
                plan: id("docs"),
                repository: alias("elsewhere"),
            }))
        );
    }

    #[test]
    fn a_removed_plan_leaves_the_others_in_their_order() {
        let before = with_plans(&["home", "docs", "media"], &["media"]);
        let after = before.remove_plan(&id("docs")).unwrap();
        assert_eq!(ids(&after), ["home", "media"]);
        assert_eq!(after.repositories(), before.repositories());
        assert_eq!(after.notifications(), &notifications_for(&["media"]));
    }

    #[test]
    fn removing_a_plan_the_configuration_lacks_is_refused() {
        let before = with_plans(&["home"], &[]);
        assert_eq!(
            before.remove_plan(&id("docs")),
            Err(ChangeRefused::UnknownPlan(id("docs")))
        );
    }

    #[test]
    fn a_plan_a_notification_rule_names_is_not_removed() {
        let before = with_plans(&["home", "docs"], &["docs"]);
        assert_eq!(
            before.remove_plan(&id("docs")),
            Err(ChangeRefused::Violation(Violation::UnknownRulePlan {
                rule: RuleName::parse("failures").unwrap(),
                plan: id("docs"),
            }))
        );
    }

    /// Only `password-keyring` counts: a lingering Linux service can't read
    /// the keyring before login (#479), and every other source it can.
    #[test]
    fn only_repositories_whose_password_is_in_the_keyring_are_counted() {
        use crate::secrets::{FileRead, KeyringEntry, SecretValue};
        let mut entries = repositories(&["cloud", "laptop", "nas", "usb"]);
        let mut password = |name: &str, password: SecretRef| {
            entries.get_mut(&alias(name)).unwrap().settings.password = password;
        };
        password(
            "laptop",
            SecretRef::File {
                path: "/home/demo/.config/ladderback/laptop.password".to_owned(),
                read: FileRead::FirstLine,
            },
        );
        password("usb", SecretRef::Inline(SecretValue::new("demo-password")));
        let only_others = config(entries.clone(), vec![]).unwrap();
        assert_eq!(only_others.keyring_passwords(), 0);

        let keyring = |entry: &str| SecretRef::Keyring(KeyringEntry::parse(entry).unwrap());
        entries.get_mut(&alias("nas")).unwrap().settings.password = keyring("ladderback/nas");
        let one = config(entries.clone(), vec![]).unwrap();
        assert_eq!(one.keyring_passwords(), 1);

        entries.get_mut(&alias("cloud")).unwrap().settings.password = keyring("ladderback/cloud");
        let two = config(entries, vec![]).unwrap();
        assert_eq!(two.keyring_passwords(), 2);
    }

    /// A proposal's diff is masked with these, so a secret any repository
    /// writes as text must be among them.
    #[test]
    fn the_redactors_mask_a_secret_every_repository_writes() {
        let mut entries = repositories(&["home"]);
        entries.get_mut(&alias("home")).unwrap().settings.repository =
            "rest:https://demo:canary-pw-home@nas.example/".to_owned();
        let mut cloud = at("rest:https://demo:canary-pw-cloud@cloud.example/", None);
        cloud
            .settings
            .options
            .insert("pass".to_owned(), "canary-option-cloud".to_owned());
        entries.insert(alias("cloud"), cloud);
        let config = config(entries, vec![]).unwrap();
        let masked = crate::secrets::Redactor::redact_together(
            &config.redactors(),
            "canary-pw-home, canary-pw-cloud, canary-option-cloud",
        );
        for secret in ["canary-pw-home", "canary-pw-cloud", "canary-option-cloud"] {
            assert!(!masked.contains(secret), "{secret} shows in {masked}");
        }
    }

    /// A person turned Backup runs off for AI agents without a token.
    fn no_backup_runs() -> Permissions {
        Permissions::default()
            .with(crate::access::permissions::Permission::BackupRuns, None)
            .unwrap()
    }

    /// A plan added, changed or removed, as a person's edit or an approved
    /// proposal does, leaves what AI agents may do without a token as the
    /// person set it.
    #[test]
    fn a_plan_change_keeps_what_ai_agents_may_do_without_a_token() {
        let before = with_plans(&["home", "docs"], &[]).with_without_token(no_backup_runs());
        let added = before.add_plan(plan("media", "nas")).unwrap();
        let mut changed = plan("home", "nas");
        changed.label = Some("Home".to_owned());
        let changed = before.change_plan(changed).unwrap();
        let removed = before.remove_plan(&id("docs")).unwrap();
        for after in [added, changed, removed] {
            assert_eq!(after.without_token(), no_backup_runs());
        }
    }

    /// A plan added, changed or removed, or the parts replaced, as the
    /// pages' edits and approved proposals do, leaves what `serve` starts
    /// with as the person wrote it: an edit never turns hub mode off.
    #[test]
    fn a_change_of_the_other_parts_keeps_what_serve_starts_with() {
        let serve = ServeSettings {
            listen: Some("[::]:9898".parse().unwrap()),
            allowed_hosts: vec!["files.example".to_owned()],
            proxy_auth: Some(crate::planning::ProxyAuthSettings {
                account: crate::planning::ProxyAccount::Name("caddy".to_owned()),
                admin_user: "demo-admin".to_owned(),
                socket: None,
                socket_group: None,
            }),
            hub: true,
        };
        let before = with_plans(&["home", "docs"], &[]).with_serve(serve.clone());
        let added = before.add_plan(plan("media", "nas")).unwrap();
        let removed = before.remove_plan(&id("docs")).unwrap();
        let replaced = before
            .replacing(
                AgentSettings::default(),
                Hooks::default(),
                repositories(&["nas"]),
                vec![plan("home", "nas")],
            )
            .unwrap();
        for after in [added, removed, replaced] {
            assert_eq!(after.serve(), &serve);
        }
    }

    #[test]
    fn replacing_the_parts_keeps_the_notifications_and_what_ai_agents_may_do_without_a_token() {
        let before = with_plans(&["home"], &["home"]).with_without_token(no_backup_runs());
        let after = before
            .replacing(
                AgentSettings::default(),
                Hooks::default(),
                repositories(&["nas", "cloud"]),
                vec![plan("home", "cloud")],
            )
            .unwrap();
        assert_eq!(after.without_token(), no_backup_runs());
        assert_eq!(after.notifications(), &notifications_for(&["home"]));
        assert_eq!(ids(&after), ["home"]);
        assert_eq!(after.repositories(), &repositories(&["nas", "cloud"]));
    }

    #[test]
    fn replacing_the_parts_checks_them_as_a_loaded_configuration() {
        let before = with_plans(&["home"], &["home"]);
        assert_eq!(
            before.replacing(
                AgentSettings::default(),
                Hooks::default(),
                repositories(&["nas"]),
                Vec::new(),
            ),
            Err(Violation::UnknownRulePlan {
                rule: RuleName::parse("failures").unwrap(),
                plan: id("home"),
            })
        );
    }
}
