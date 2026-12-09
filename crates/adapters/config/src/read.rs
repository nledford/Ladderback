//! From the tables of a file to the domain's types, each value checked by the
//! type that knows what it may be. Every refusal names the key and, when the
//! text is the file's own, the place; none of them holds a value of the file.

use std::collections::{BTreeMap, BTreeSet};

use app::ports::{CadenceProblem, ConfigError, PasswordProblem, Problem};
use domain::access::permissions::{Permission, Permissions};
use domain::execution::plan_tags::UserTag;
use domain::notifications::{
    Auth, Channel, ChannelError, ChannelKind, ChannelName, ChannelSecret, EventKind, Notifications,
    Rule, RuleName, Template, Username,
};
use domain::planning::{
    AgentConfig, AgentSettings, Alternative, Cadence, Concurrency, CronExpression, DataRead,
    DryRunAllowlist, DryRunFolder, GlobFile, GroupBy, HookEntry, Hooks, Hostname, Interval,
    InvalidValue, KeepCount, KeepWithin, Locale, Location, LocationRule, Locations,
    MAX_DRY_RUN_FOLDERS, MAX_LOCATIONS, MAX_NETWORK_NAMES, MAX_RULE_ALTERNATIVES, Maintenance,
    MaintenanceSchedules, NameFilter, NetworkKind, NetworkName, Nice, OnFailure, Overlap, Plan,
    ProxyAccount, ProxyAuthSettings, ProxySocketPath, RepositoryConfig, RepositoryField,
    RepositorySettings, RestoreFolder, RetentionPolicy, RetryPolicy, Schedule, ScheduledCheck,
    ScheduledPrune, ServeSettings, Source, SourceFilter, UpdateCheck, ValueKind, Violation,
    check_location, check_location_count, check_option_value, check_options, parse_duration,
    parse_keep_delete,
};
use domain::secrets::{CommandLine, FileRead, KeyringEntry, SecretRef, SecretValue};
use domain::{InvalidId, PlanId, RepositoryAlias, RepositoryId};

use crate::locate::{Doc, Path, key_span, position, value_span};
use crate::tables::{
    AgentTable, AlternativeTable, ChannelTable, CheckTable, FileTable, HookEntryTable, HookValue,
    HooksTable, LocationTable, NotificationsTable, PlanTable, ProxyAuthTable, PruneTable,
    RepositoryTable, RetentionTable, RetryTable, RuleTable, ScheduleTable, ServeTable,
    WithoutTokenTable,
};
use crate::zone::schedule_zone;

/// Where an error is: which file, and which text the places refer to.
pub(crate) struct Reader<'a, 'i> {
    pub file: &'a str,
    pub text: &'a str,
    pub doc: &'a Doc<'i>,
    /// Whether `text` is what the user wrote. A migrated file's is not, and a
    /// line of it would point at something else.
    pub located: bool,
}

/// Whether an error is at the key or at the value.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Spot {
    Key,
    Value,
}

type Read<T> = Result<T, ConfigError>;

impl Reader<'_, '_> {
    pub(crate) fn error(
        &self,
        path: &Path,
        spot: Spot,
        problem: Problem,
        detail: String,
    ) -> ConfigError {
        let span = match spot {
            Spot::Key => key_span(self.doc, path),
            Spot::Value => value_span(self.doc, path),
        };
        ConfigError::Invalid {
            file: self.file.to_owned(),
            key: path.text(),
            at: span
                .filter(|_| self.located)
                .map(|span| position(self.text, span.start)),
            problem,
            detail,
        }
    }

    fn refuse(&self, path: &Path, problem: Problem) -> ConfigError {
        self.error(path, Spot::Value, problem, String::new())
    }

    /// A value the model refuses, at the value.
    fn value<T>(&self, path: &Path, result: Result<T, InvalidValue>) -> Read<T> {
        result.map_err(|invalid| self.refuse(path, Problem::Value(invalid.kind)))
    }

    fn id<T>(&self, path: &Path, result: Result<T, InvalidId>) -> Read<T> {
        result.map_err(|invalid| self.refuse(path, Problem::Id(invalid.kind)))
    }

    /// A key that has to be there, which is missing from the table at `table`.
    fn required<T>(&self, table: &Path, key: &str, found: Option<T>) -> Read<T> {
        found.ok_or_else(|| {
            let mut error = self.refuse(table, Problem::MissingKey);
            if let ConfigError::Invalid { key: at, .. } = &mut error {
                *at = table.key(key).text();
            }
            error
        })
    }
}

/// The configuration the tables hold.
pub(crate) fn config(reader: &Reader<'_, '_>, file: FileTable) -> Read<AgentConfig> {
    let root = Path::default();
    let agent = agent(reader, &root.key("agent"), file.agent.unwrap_or_default())?;
    let hooks = hooks(reader, &root.key("hooks"), file.hooks.unwrap_or_default())?;
    let mut repositories = BTreeMap::new();
    for (name, table) in file.repositories.map_or_default(|named| named.0) {
        let path = root.key("repositories").key(&name);
        let alias = RepositoryAlias::parse(&name).map_err(|invalid| {
            reader.error(&path, Spot::Key, Problem::Id(invalid.kind), String::new())
        })?;
        repositories.insert(alias, repository(reader, &path, table)?);
    }
    let mut plans = Vec::new();
    for (index, table) in file.plans.unwrap_or_default().into_iter().enumerate() {
        plans.push(plan(reader, &root.key("plans").index(index), table)?);
    }
    let (channels, rules) = notifications(
        reader,
        &root.key("notifications"),
        file.notifications.unwrap_or_default(),
    )?;
    let without_token = without_token(
        reader,
        &root.key("without-token"),
        file.without_token.unwrap_or_default(),
    )?;
    let serve = serve(reader, &root.key("serve"), file.serve.unwrap_or_default())?;
    AgentConfig::new(agent, hooks, repositories, plans)
        .and_then(|config| config.with_notifications(Notifications::new(channels, rules)?))
        .map(|config| config.with_without_token(without_token).with_serve(serve))
        .map_err(|violation| violated(reader, &root, violation))
}

/// The `[serve]` table: what `serve` starts with before its flags override
/// it (§16, decisions 136 and 167). The address is checked here; the host
/// names at start, by the check `--allowed-host` gets.
fn serve(reader: &Reader<'_, '_>, path: &Path, table: ServeTable) -> Read<ServeSettings> {
    let ServeTable {
        listen,
        allowed_hosts,
        hub,
        proxy_auth,
    } = table;
    let listen = listen
        .map(|text| reader.value(&path.key("listen"), ServeSettings::parse_listen(&text)))
        .transpose()?;
    Ok(ServeSettings {
        listen,
        allowed_hosts: allowed_hosts.unwrap_or_default(),
        proxy_auth: proxy_auth
            .map(|table| proxy_auth_of(reader, &path.key("proxy-auth"), table))
            .transpose()?,
        hub: hub.unwrap_or(false),
    })
}

/// The `[serve.proxy-auth]` table (§10.1, decision 214): `trusted-proxies`
/// holds exactly one `unix:<account>`. An IP address, loopback's included,
/// is refused in words that name the socket mode, since it proves nothing
/// of who connects.
fn proxy_auth_of(
    reader: &Reader<'_, '_>,
    path: &Path,
    table: ProxyAuthTable,
) -> Read<ProxyAuthSettings> {
    let entries_path = path.key("trusted-proxies");
    let entries = reader.required(path, "trusted-proxies", table.trusted_proxies)?;
    let admin_user = reader.required(path, "admin-user", table.admin_user)?;
    let refused = |path: &Path| {
        reader.error(
            path,
            Spot::Value,
            Problem::Value(ValueKind::TrustedProxy),
            String::new(),
        )
    };
    let mut entries = entries.iter().enumerate();
    let Some((_, first)) = entries.next() else {
        return Err(refused(&entries_path));
    };
    let account = ProxyAccount::parse_entry(first).map_err(|_| refused(&entries_path.index(0)))?;
    if let Some((index, _)) = entries.next() {
        return Err(refused(&entries_path.index(index)));
    }
    let socket = table
        .socket
        .map(|text| reader.value(&path.key("socket"), ProxySocketPath::parse(&text)))
        .transpose()?;
    Ok(ProxyAuthSettings {
        account,
        admin_user,
        socket,
        socket_group: table.socket_group,
    })
}

/// The `[without-token]` table: what AI agents may do without a token, each
/// key a permission set to its level or to `"none"`; a permission it leaves
/// out keeps its default (§16, decision 127).
fn without_token(
    reader: &Reader<'_, '_>,
    path: &Path,
    table: WithoutTokenTable,
) -> Read<Permissions> {
    let WithoutTokenTable {
        backups,
        backup_runs,
        previews,
        configuration,
        snapshot_contents,
        daemon_log,
        repository_check,
    } = table;
    [
        (Permission::Backups, backups),
        (Permission::BackupRuns, backup_runs),
        (Permission::Previews, previews),
        (Permission::Configuration, configuration),
        (Permission::SnapshotContents, snapshot_contents),
        (Permission::DaemonLog, daemon_log),
        (Permission::RepositoryCheck, repository_check),
    ]
    .into_iter()
    .try_fold(Permissions::default(), |permissions, (permission, set)| {
        let Some(text) = set else {
            return Ok(permissions);
        };
        reader.value(
            &path.key(permission.as_str()),
            permissions.with_named(permission, &text),
        )
    })
}

/// A violation, at the key that the rule is about: a plan's, or the second
/// of two entries that are one repository, with both of them named.
fn violated(reader: &Reader<'_, '_>, root: &Path, violation: Violation) -> ConfigError {
    let (index, key) = match &violation {
        Violation::DuplicatePlan { index, .. } => (*index, "id"),
        Violation::UnknownRepository { index, .. } => (*index, "repository"),
        Violation::NoSources { index, .. } => (*index, "sources"),
        Violation::SameRepository { first, second } => {
            let entry = |alias: &RepositoryAlias| root.key("repositories").key(alias.as_str());
            let detail = format!(
                "{} and {} are one repository: keep one entry and point its plans at it",
                entry(first).text().unwrap_or_default(),
                entry(second).text().unwrap_or_default(),
            );
            let path = entry(second);
            return reader.error(&path, Spot::Key, Problem::Violation(violation), detail);
        }
        Violation::UnknownChannel { rule, .. } | Violation::UnknownRulePlan { rule, .. } => {
            let key = match &violation {
                Violation::UnknownChannel { .. } => "channel",
                _ => "plans",
            };
            let path = root
                .key("notifications")
                .key("rules")
                .key(rule.as_str())
                .key(key);
            return reader.refuse(&path, Problem::Violation(violation));
        }
    };
    let path = root.key("plans").index(index).key(key);
    reader.refuse(&path, Problem::Violation(violation))
}

fn agent(reader: &Reader<'_, '_>, path: &Path, table: AgentTable) -> Read<AgentSettings> {
    let hostname = table
        .hostname
        .map(|text| reader.value(&path.key("hostname"), Hostname::parse(&text)))
        .transpose()?;
    let concurrency = match table.concurrency {
        Some(count) => reader.value(&path.key("concurrency"), Concurrency::new(count))?,
        None => Concurrency::default(),
    };
    let maintenance_concurrency = match table.maintenance_concurrency {
        Some(count) => reader.value(
            &path.key("maintenance-concurrency"),
            Concurrency::new(count),
        )?,
        None => Concurrency::default(),
    };
    let nice = table
        .nice
        .map(|nice| reader.value(&path.key("nice"), Nice::new(nice)))
        .transpose()?;
    let locale = table
        .locale
        .map(|text| reader.value(&path.key("locale"), Locale::parse(&text)))
        .transpose()?;
    let restore_folder = table
        .restore_folder
        .map(|text| reader.value(&path.key("restore-folder"), RestoreFolder::parse(&text)))
        .transpose()?;
    let allowlist_path = path.key("dry-run-allowlist");
    let folders = table
        .dry_run_allowlist
        .unwrap_or_default()
        .iter()
        .enumerate()
        .map(|(index, text)| reader.value(&allowlist_path.index(index), DryRunFolder::parse(text)))
        .collect::<Read<Vec<_>>>()?;
    let dry_run_allowlist = reader.value(
        &allowlist_path.index(MAX_DRY_RUN_FOLDERS),
        DryRunAllowlist::new(folders),
    )?;
    Ok(AgentSettings {
        hostname,
        concurrency,
        maintenance_concurrency,
        nice,
        allow_hub_restore: table.allow_hub_restore.unwrap_or(false),
        hub_commands: match table.allow_hub_commands {
            Some(false) => domain::planning::HubCommands::Off,
            Some(true) | None => domain::planning::HubCommands::On,
        },
        locale,
        update_check: match table.check_for_updates {
            Some(false) => UpdateCheck::Off,
            Some(true) | None => UpdateCheck::On,
        },
        restore_folder,
        dry_run_allowlist,
    })
}

fn hooks(reader: &Reader<'_, '_>, path: &Path, table: HooksTable) -> Read<Hooks> {
    let list = |key: &str, entries: Option<Vec<HookValue>>| -> Read<Vec<HookEntry>> {
        let path = path.key(key);
        entries
            .unwrap_or_default()
            .into_iter()
            .enumerate()
            .map(|(index, entry)| hook(reader, &path.index(index), entry))
            .collect()
    };
    Ok(Hooks {
        run_before: list("run-before", table.run_before)?,
        run_after: list("run-after", table.run_after)?,
        run_failed: list("run-failed", table.run_failed)?,
        run_finally: list("run-finally", table.run_finally)?,
    })
}

fn hook(reader: &Reader<'_, '_>, path: &Path, entry: HookValue) -> Read<HookEntry> {
    match entry {
        HookValue::Text(text) => reader.value(path, HookEntry::parse(&text)),
        HookValue::Table(HookEntryTable {
            command,
            args,
            on_failure,
        }) => {
            let command = reader.required(path, "command", command)?;
            let on_failure = match on_failure {
                Some(text) => reader.value(&path.key("on-failure"), OnFailure::parse(&text))?,
                None => OnFailure::default(),
            };
            reader.value(
                &path.key("command"),
                HookEntry::new(&command, args.unwrap_or_default(), on_failure),
            )
        }
    }
}

fn repository(
    reader: &Reader<'_, '_>,
    path: &Path,
    table: RepositoryTable,
) -> Read<RepositoryConfig> {
    let RepositoryTable {
        repository,
        repository_id,
        repo_hot,
        password,
        password_command,
        password_keyring,
        password_file,
        password_env,
        maintenance,
        group_by,
        options,
        options_hot,
        options_cold,
        hooks: hooks_table,
        when,
        locations,
        check,
        prune,
    } = table;
    let repository = reader.required(path, "repository", repository)?;
    location_values(
        reader,
        path,
        &repository,
        repo_hot.as_ref(),
        [&options, &options_hot, &options_cold],
    )?;
    let id = repository_id
        .map(|text| reader.id(&path.key("repository-id"), RepositoryId::parse(&text)))
        .transpose()?;
    let password = password_ref(
        reader,
        path,
        [
            password,
            password_command,
            password_keyring,
            password_file,
            password_env,
        ],
    )?;
    let maintenance = match maintenance {
        Some(text) => reader.value(&path.key("maintenance"), Maintenance::parse(&text))?,
        None => Maintenance::default(),
    };
    let group_by = match group_by {
        Some(text) => reader.value(&path.key("group-by"), GroupBy::parse(&text))?,
        None => GroupBy::default(),
    };
    let settings = RepositorySettings {
        repository,
        repo_hot,
        password,
        options: options.unwrap_or_default(),
        options_hot: options_hot.unwrap_or_default(),
        options_cold: options_cold.unwrap_or_default(),
    };
    relative_path(reader, path, &settings)?;
    let first_when = location_rule(reader, path, when)?;
    let mut locations = further_locations(reader, path, &settings, locations.unwrap_or_default())?;
    locations.first_when = first_when;
    if !locations.further.is_empty() && id.is_none() {
        // The table of the first further location is where the need for an
        // ID begins; the key that is missing is the repository's.
        let mut error = reader.refuse(&path.key("locations").index(0), Problem::MissingKey);
        if let ConfigError::Invalid { key, .. } = &mut error {
            *key = path.key("repository-id").text();
        }
        return Err(error);
    }
    let entry = RepositoryConfig {
        locations,
        id,
        settings,
        maintenance,
        group_by,
        hooks: hooks(reader, &path.key("hooks"), hooks_table.unwrap_or_default())?,
        schedules: MaintenanceSchedules {
            check: check
                .map(|check| check_of(reader, &path.key("check"), check))
                .transpose()?,
            prune: prune
                .map(|prune| prune_of(reader, &path.key("prune"), prune))
                .transpose()?,
        },
    };
    if let Some(index) = entry.repeated_location() {
        return Err(reader.refuse(
            &path.key("locations").index(index).key("repository"),
            Problem::Value(ValueKind::Location),
        ));
    }
    Ok(entry)
}

/// `[repositories.<alias>.check]` (decision 184): its schedule, and what the
/// check reads, the structure only unless `read-data-subset` says more.
fn check_of(reader: &Reader<'_, '_>, path: &Path, table: CheckTable) -> Read<ScheduledCheck> {
    let schedule = reader.required(path, "schedule", table.schedule)?;
    let schedule = schedule_of(reader, &path.key("schedule"), schedule)?;
    let read = match table.read_data_subset {
        Some(text) => reader.value(
            &path.key("read-data-subset"),
            DataRead::parse_scheduled_subset(&text),
        )?,
        None => DataRead::Structure,
    };
    Ok(ScheduledCheck { schedule, read })
}

/// `[repositories.<alias>.prune]` (decision 184): its schedule, and its
/// `keep-delete`, never less than 23 hours (I2).
fn prune_of(reader: &Reader<'_, '_>, path: &Path, table: PruneTable) -> Read<ScheduledPrune> {
    let schedule = reader.required(path, "schedule", table.schedule)?;
    let schedule = schedule_of(reader, &path.key("schedule"), schedule)?;
    let keep_delete = reader.required(path, "keep-delete", table.keep_delete)?;
    let keep_delete = reader.value(&path.key("keep-delete"), parse_keep_delete(&keep_delete))?;
    Ok(ScheduledPrune {
        schedule,
        keep_delete,
    })
}

/// Checks the values of one location, at `path`, its table: its
/// `repository` and `repo-hot` as locations, and its option sets.
fn location_values(
    reader: &Reader<'_, '_>,
    path: &Path,
    repository: &str,
    repo_hot: Option<&String>,
    options: [&Option<BTreeMap<String, String>>; 3],
) -> Read<()> {
    reader.value(&path.key("repository"), check_location(repository))?;
    if let Some(hot) = repo_hot {
        reader.value(&path.key("repo-hot"), check_location(hot))?;
    }
    for (key, table) in ["options", "options-hot", "options-cold"]
        .into_iter()
        .zip(options)
    {
        if let Some(table) = table {
            option_table(reader, &path.key(key), table)?;
        }
    }
    Ok(())
}

/// Refuses a location whose settings name a relative path, at the setting
/// that names it under `path`, the location's table (§6.1).
fn relative_path(reader: &Reader<'_, '_>, path: &Path, settings: &RepositorySettings) -> Read<()> {
    let Some(field) = settings.relative_path() else {
        return Ok(());
    };
    let (path, problem) = match field {
        RepositoryField::Repository => (path.key("repository"), Problem::Value(LOCAL_PATH)),
        RepositoryField::RepoHot => (path.key("repo-hot"), Problem::Value(LOCAL_PATH)),
        RepositoryField::PasswordCommand => (
            path.key("password-command"),
            Problem::Password(PasswordProblem::RelativeProgram),
        ),
        RepositoryField::Option(name) => {
            (path.key("options").key(&name), Problem::Value(LOCAL_PATH))
        }
        RepositoryField::OptionHot(name) => (
            path.key("options-hot").key(&name),
            Problem::Value(LOCAL_PATH),
        ),
        RepositoryField::OptionCold(name) => (
            path.key("options-cold").key(&name),
            Problem::Value(LOCAL_PATH),
        ),
    };
    Err(reader.refuse(&path, problem))
}

/// The locations after the first (decision 80), each checked as the first
/// is, at `locations[i]`: at most [`MAX_LOCATIONS`] in all, refused at the
/// first one over.
fn further_locations(
    reader: &Reader<'_, '_>,
    path: &Path,
    first: &RepositorySettings,
    tables: Vec<LocationTable>,
) -> Read<Locations> {
    if let Err(invalid) = check_location_count(tables.len()) {
        let over = MAX_LOCATIONS.saturating_sub(1);
        return Err(reader.refuse(
            &path.key("locations").index(over),
            Problem::Value(invalid.kind),
        ));
    }
    let mut further = Vec::with_capacity(tables.len());
    for (index, table) in tables.into_iter().enumerate() {
        let path = path.key("locations").index(index);
        let LocationTable {
            repository,
            repo_hot,
            options,
            options_hot,
            options_cold,
            when,
        } = table;
        let repository = reader.required(&path, "repository", repository)?;
        location_values(
            reader,
            &path,
            &repository,
            repo_hot.as_ref(),
            [&options, &options_hot, &options_cold],
        )?;
        let location = Location {
            repository,
            repo_hot,
            options: options.unwrap_or_default(),
            options_hot: options_hot.unwrap_or_default(),
            options_cold: options_cold.unwrap_or_default(),
            when: location_rule(reader, &path, when)?,
        };
        // The password is the repository's, and was checked at its key.
        relative_path(
            reader,
            &path,
            &location.with_password(first.password.clone()),
        )?;
        further.push(location);
    }
    Ok(Locations {
        first_when: None,
        further,
    })
}

/// A location's `when`, at `path`, the location's table (decision 80): each
/// alternative's `network`, refused at its key when it names no kind, and
/// its names, each refused at its place when empty or too long, and the
/// alternative at its place when it has both `only` and `except`, names on a
/// kind other than Wi-Fi, or a list empty or too long; then the list,
/// refused at `when` when it is empty or too long.
fn location_rule(
    reader: &Reader<'_, '_>,
    path: &Path,
    tables: Option<Vec<AlternativeTable>>,
) -> Read<Option<LocationRule>> {
    let Some(tables) = tables else {
        return Ok(None);
    };
    let at = path.key("when");
    let mut alternatives = Vec::with_capacity(tables.len().min(MAX_RULE_ALTERNATIVES));
    for (index, table) in tables.into_iter().enumerate() {
        let place = at.index(index);
        let AlternativeTable {
            network,
            only,
            except,
        } = table;
        let network = reader.required(&place, "network", network)?;
        let kind = reader.value(&place.key("network"), NetworkKind::parse(&network))?;
        let only = only
            .map(|names| network_names(reader, &place.key("only"), &names))
            .transpose()?;
        let except = except
            .map(|names| network_names(reader, &place.key("except"), &names))
            .transpose()?;
        let names = reader.value(&place, NameFilter::of(only, except))?;
        alternatives.push(reader.value(&place, Alternative::new(kind, names))?);
    }
    reader.value(&at, LocationRule::new(alternatives)).map(Some)
}

/// The names of an alternative's `only` or `except`, at `path`, each refused
/// at its place when it can't be a network's name. The list's length is the
/// alternative's to refuse; at most one more than it takes is read.
fn network_names(reader: &Reader<'_, '_>, path: &Path, names: &[String]) -> Read<Vec<NetworkName>> {
    names
        .iter()
        .take(MAX_NETWORK_NAMES.saturating_add(1))
        .enumerate()
        .map(|(index, name)| reader.value(&path.index(index), NetworkName::parse(name)))
        .collect()
}

/// What a relative path a repository's settings name is refused as.
const LOCAL_PATH: ValueKind = ValueKind::LocalPath;

/// A table of options a job can take, refused at the table when it holds too
/// many and at the value when one is too long (`check_options`,
/// `check_option_value`).
fn option_table(
    reader: &Reader<'_, '_>,
    path: &Path,
    table: &BTreeMap<String, String>,
) -> Read<()> {
    reader.value(path, check_options(table))?;
    for (name, value) in table {
        reader.value(&path.key(name), check_option_value(value))?;
    }
    Ok(())
}

/// The five ways to give a password, in the order of the keys:
/// `password`, `password-command`, `password-keyring`, `password-file`,
/// `password-env`. Exactly one is there.
fn password_ref(
    reader: &Reader<'_, '_>,
    path: &Path,
    given: [Option<String>; 5],
) -> Read<SecretRef> {
    secret_ref(reader, path, "password", given, Problem::Password)?
        .ok_or_else(|| reader.refuse(path, Problem::Password(PasswordProblem::Missing)))
}

/// The secret given by at most one of the keys `<name>`, `<name>-command`,
/// `<name>-keyring`, `<name>-file` and `<name>-env`, in that order, of the
/// table at `path`; `None` when none is there. A refusal is `problem` of
/// what is wrong.
fn secret_ref(
    reader: &Reader<'_, '_>,
    path: &Path,
    name: &str,
    given: [Option<String>; 5],
    problem: fn(PasswordProblem) -> Problem,
) -> Read<Option<SecretRef>> {
    let mut present = given
        .into_iter()
        .enumerate()
        .filter_map(|(at, text)| text.map(|text| (at, text)));
    let Some((at, text)) = present.next() else {
        return Ok(None);
    };
    if present.next().is_some() {
        return Err(reader.refuse(path, problem(PasswordProblem::Several)));
    }
    let at_key =
        |key: &str, wrong| reader.refuse(&path.key(&format!("{name}-{key}")), problem(wrong));
    let secret = match at {
        0 => SecretRef::Inline(SecretValue::new(text)),
        1 => CommandLine::parse(&text)
            .map(SecretRef::Command)
            .map_err(|_| at_key("command", PasswordProblem::BadCommand))?,
        2 => KeyringEntry::parse(&text)
            .map(SecretRef::Keyring)
            .map_err(|_| at_key("keyring", PasswordProblem::NotAKeyringEntry))?,
        3 if text.starts_with('/') => SecretRef::File {
            path: text,
            read: FileRead::FirstLine,
        },
        3 => return Err(at_key("file", PasswordProblem::RelativeFile)),
        _ => SecretRef::Env(text),
    };
    Ok(Some(secret))
}

/// The channels and rules of `[notifications]`, each refused at its own
/// table. Whether each rule names a channel and plans the file has is the
/// configuration's to check.
fn notifications(
    reader: &Reader<'_, '_>,
    path: &Path,
    table: NotificationsTable,
) -> Read<(BTreeMap<ChannelName, Channel>, BTreeMap<RuleName, Rule>)> {
    let mut channels = BTreeMap::new();
    for (name, table) in table.channels.unwrap_or_default() {
        let path = path.key("channels").key(&name);
        let name = ChannelName::parse(&name).map_err(|invalid| {
            reader.error(
                &path,
                Spot::Key,
                Problem::Value(invalid.kind),
                String::new(),
            )
        })?;
        channels.insert(name, channel(reader, &path, table)?);
    }
    let mut rules = BTreeMap::new();
    for (name, table) in table.rules.unwrap_or_default() {
        let path = path.key("rules").key(&name);
        let name = RuleName::parse(&name).map_err(|invalid| {
            reader.error(
                &path,
                Spot::Key,
                Problem::Value(invalid.kind),
                String::new(),
            )
        })?;
        rules.insert(name, rule(reader, &path, table)?);
    }
    Ok((channels, rules))
}

fn channel(reader: &Reader<'_, '_>, path: &Path, table: ChannelTable) -> Read<Channel> {
    let ChannelTable {
        kind,
        url_command,
        url_keyring,
        url_file,
        url_env,
        token_command,
        token_keyring,
        token_file,
        token_env,
        username,
        password_command,
        password_keyring,
        password_file,
        password_env,
    } = table;
    let kind = reader.required(path, "kind", kind)?;
    let kind = reader.value(&path.key("kind"), ChannelKind::parse(&kind))?;
    let secret = |name, given| secret_ref(reader, path, name, given, Problem::Secret);
    let url = secret("url", [None, url_command, url_keyring, url_file, url_env])?
        .ok_or_else(|| reader.refuse(path, Problem::Secret(PasswordProblem::Missing)))?;
    if !kind.takes_auth() {
        // A kind that signs in with nothing has no key to sign in with.
        let signs_in = [
            ("token-command", &token_command),
            ("token-keyring", &token_keyring),
            ("token-file", &token_file),
            ("token-env", &token_env),
            ("username", &username),
            ("password-command", &password_command),
            ("password-keyring", &password_keyring),
            ("password-file", &password_file),
            ("password-env", &password_env),
        ];
        if let Some((key, _)) = signs_in.iter().find(|(_, given)| given.is_some()) {
            let path = path.key(key);
            return Err(reader.error(&path, Spot::Key, Problem::UnknownKey, String::new()));
        }
    }
    let token = secret(
        "token",
        [None, token_command, token_keyring, token_file, token_env],
    )?;
    let password = secret(
        "password",
        [
            None,
            password_command,
            password_keyring,
            password_file,
            password_env,
        ],
    )?;
    let several = || reader.refuse(path, Problem::Secret(PasswordProblem::Several));
    let auth = match (token, username, password) {
        (None, None, None) => None,
        (Some(token), None, None) => Some(Auth::Bearer(token)),
        (Some(_), _, _) => return Err(several()),
        (None, Some(name), Some(password)) => Some(Auth::Basic {
            username: reader.value(&path.key("username"), Username::parse(&name))?,
            password,
        }),
        (None, Some(_), None) => {
            return Err(reader.refuse(path, Problem::Secret(PasswordProblem::Missing)));
        }
        (None, None, Some(_)) => return reader.required(path, "username", None),
    };
    // A secret as text and keys a kind doesn't take were refused above; a
    // command started by a relative path is refused at its key, as a
    // repository's `password-command` is.
    Channel::new(kind, url, auth).map_err(|error| match error {
        ChannelError::RelativeProgram(which) => {
            let key = match which {
                ChannelSecret::Url => "url-command",
                ChannelSecret::Token => "token-command",
                ChannelSecret::Password => "password-command",
            };
            reader.refuse(
                &path.key(key),
                Problem::Secret(PasswordProblem::RelativeProgram),
            )
        }
        ChannelError::InlineSecret | ChannelError::AuthNotTaken => several(),
    })
}

fn rule(reader: &Reader<'_, '_>, path: &Path, table: RuleTable) -> Read<Rule> {
    let events_path = path.key("events");
    let mut events = BTreeSet::new();
    for (index, text) in reader
        .required(path, "events", table.events)?
        .iter()
        .enumerate()
    {
        events.insert(reader.value(&events_path.index(index), EventKind::parse(text))?);
    }
    let channel = reader.required(path, "channel", table.channel)?;
    let channel = reader.value(&path.key("channel"), ChannelName::parse(&channel))?;
    let mut plans = BTreeSet::new();
    for (index, text) in table.plans.unwrap_or_default().iter().enumerate() {
        plans.insert(reader.id(&path.key("plans").index(index), PlanId::parse(text))?);
    }
    let template = table
        .template
        .map(|text| reader.value(&path.key("template"), Template::parse(&text)))
        .transpose()?;
    reader.value(&events_path, Rule::new(events, channel, plans, template))
}

pub(crate) fn plan(reader: &Reader<'_, '_>, path: &Path, table: PlanTable) -> Read<Plan> {
    let id = reader.required(path, "id", table.id)?;
    let id = reader.id(&path.key("id"), PlanId::parse(&id))?;
    let repository = reader.required(path, "repository", table.repository)?;
    let repository = reader.id(&path.key("repository"), RepositoryAlias::parse(&repository))?;
    let host = table
        .host
        .map(|text| reader.value(&path.key("host"), Hostname::parse(&text)))
        .transpose()?;
    let sources_path = path.key("sources");
    let sources = reader
        .required(path, "sources", table.sources)?
        .iter()
        .enumerate()
        .map(|(index, text)| reader.value(&sources_path.index(index), Source::parse(text)))
        .collect::<Read<Vec<_>>>()?;
    let tags_path = path.key("tags");
    let tags = table
        .tags
        .unwrap_or_default()
        .into_iter()
        .enumerate()
        .map(|(index, tag)| {
            UserTag::new(tag)
                .map_err(|_| reader.refuse(&tags_path.index(index), Problem::ReservedTag))
        })
        .collect::<Read<Vec<_>>>()?;
    let schedule = table
        .schedule
        .map(|schedule| schedule_of(reader, &path.key("schedule"), schedule))
        .transpose()?;
    let overlap = table
        .overlap
        .map(|text| reader.value(&path.key("overlap"), Overlap::parse(&text)))
        .transpose()?
        .unwrap_or_default();
    let retry = table
        .retry
        .map(|retry| retry_of(reader, &path.key("retry"), retry))
        .transpose()?;
    let filter = SourceFilter {
        globs: table.globs.unwrap_or_default(),
        iglobs: table.iglobs.unwrap_or_default(),
        glob_files: glob_files(reader, &path.key("glob-files"), table.glob_files)?,
        iglob_files: glob_files(reader, &path.key("iglob-files"), table.iglob_files)?,
        git_ignore: table.git_ignore.unwrap_or(false),
        no_require_git: table.no_require_git.unwrap_or(false),
        custom_ignorefiles: table.custom_ignorefiles.unwrap_or_default(),
        exclude_if_present: table.exclude_if_present.unwrap_or_default(),
        exclude_if_xattr: table.exclude_if_xattr.unwrap_or_default(),
        one_file_system: table.one_file_system.unwrap_or(false),
    };
    let hooks = hooks(reader, &path.key("hooks"), table.hooks.unwrap_or_default())?;
    let retention = retention(
        reader,
        &path.key("retention"),
        table.retention.unwrap_or_default(),
    )?;
    Ok(Plan {
        id,
        repository,
        host,
        label: table.label,
        sources,
        tags,
        schedule,
        overlap,
        retry,
        filter,
        retention,
        hooks,
    })
}

/// The files of glob patterns listed at `path`, each refused at its own index.
fn glob_files(
    reader: &Reader<'_, '_>,
    path: &Path,
    files: Option<Vec<String>>,
) -> Read<Vec<GlobFile>> {
    files
        .unwrap_or_default()
        .iter()
        .enumerate()
        .map(|(index, text)| reader.value(&path.index(index), GlobFile::parse(text)))
        .collect()
}

fn schedule_of(reader: &Reader<'_, '_>, path: &Path, table: ScheduleTable) -> Read<Schedule> {
    let cadence = match (table.cron, table.every) {
        (Some(cron), None) => {
            Cadence::Cron(reader.value(&path.key("cron"), CronExpression::parse(&cron))?)
        }
        (None, Some(every)) => {
            Cadence::Every(reader.value(&path.key("every"), Interval::parse(&every))?)
        }
        (None, None) => return Err(reader.refuse(path, Problem::Cadence(CadenceProblem::Missing))),
        (Some(_), Some(_)) => {
            return Err(reader.refuse(path, Problem::Cadence(CadenceProblem::Several)));
        }
    };
    let mut schedule = Schedule::new(cadence)
        .with_catch_up(table.catch_up.unwrap_or(true))
        .with_on_ac_power(table.on_ac_power.unwrap_or(false));
    if let Some(name) = table.timezone {
        // The system's copy of the time zone database, or the one built in
        // where the system has none.
        let zone = schedule_zone(&name, jiff::tz::db());
        schedule = schedule.with_zone(reader.value(&path.key("timezone"), zone)?);
    }
    if let Some(text) = table.jitter {
        let jitter_path = path.key("jitter");
        let jitter = reader.value(&jitter_path, parse_duration(&text))?;
        schedule = reader.value(&jitter_path, schedule.with_jitter(jitter))?;
    }
    Ok(schedule)
}

fn retry_of(reader: &Reader<'_, '_>, path: &Path, table: RetryTable) -> Read<RetryPolicy> {
    let attempts = reader.required(path, "attempts", table.attempts)?;
    let backoff = reader.required(path, "backoff", table.backoff)?;
    let backoff = reader.value(&path.key("backoff"), parse_duration(&backoff))?;
    RetryPolicy::new(attempts, backoff).map_err(|invalid| {
        // Only the attempts can be wrong here: the backoff was a duration, and
        // its limits are the policy's.
        let key = match invalid.kind {
            domain::planning::ValueKind::Attempts => "attempts",
            _ => "backoff",
        };
        reader.refuse(&path.key(key), Problem::Value(invalid.kind))
    })
}

fn retention(reader: &Reader<'_, '_>, path: &Path, table: RetentionTable) -> Read<RetentionPolicy> {
    let count = |key: &str, count: Option<i64>| -> Read<Option<KeepCount>> {
        count
            .map(|count| reader.value(&path.key(key), KeepCount::new(count)))
            .transpose()
    };
    let within = |key: &str, text: Option<String>| -> Read<Option<KeepWithin>> {
        text.map(|text| reader.value(&path.key(key), KeepWithin::parse(&text)))
            .transpose()
    };
    Ok(RetentionPolicy {
        keep_last: count("keep-last", table.keep_last)?,
        keep_minutely: count("keep-minutely", table.keep_minutely)?,
        keep_hourly: count("keep-hourly", table.keep_hourly)?,
        keep_daily: count("keep-daily", table.keep_daily)?,
        keep_weekly: count("keep-weekly", table.keep_weekly)?,
        keep_monthly: count("keep-monthly", table.keep_monthly)?,
        keep_quarter_yearly: count("keep-quarter-yearly", table.keep_quarter_yearly)?,
        keep_half_yearly: count("keep-half-yearly", table.keep_half_yearly)?,
        keep_yearly: count("keep-yearly", table.keep_yearly)?,
        keep_within: within("keep-within", table.keep_within)?,
        keep_within_minutely: within("keep-within-minutely", table.keep_within_minutely)?,
        keep_within_hourly: within("keep-within-hourly", table.keep_within_hourly)?,
        keep_within_daily: within("keep-within-daily", table.keep_within_daily)?,
        keep_within_weekly: within("keep-within-weekly", table.keep_within_weekly)?,
        keep_within_monthly: within("keep-within-monthly", table.keep_within_monthly)?,
        keep_within_quarter_yearly: within(
            "keep-within-quarter-yearly",
            table.keep_within_quarter_yearly,
        )?,
        keep_within_half_yearly: within("keep-within-half-yearly", table.keep_within_half_yearly)?,
        keep_within_yearly: within("keep-within-yearly", table.keep_within_yearly)?,
    })
}
