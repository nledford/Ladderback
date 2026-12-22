use std::collections::{BTreeMap, BTreeSet};

use jiff::Timestamp;

use super::*;
use crate::execution::{FailureReason, Operation, Target, Trigger, WarningKind};
use crate::planning::{AgentConfig, AgentSettings, Hooks, Plan, Source};
use crate::secrets::{CommandLine, SecretValue};
use crate::{RepositoryAlias, Uuid};

fn at() -> Timestamp {
    "2026-11-12T09:30:00Z".parse().unwrap()
}

fn plan(id: &str) -> PlanId {
    PlanId::parse(id).unwrap()
}

fn channel_name(name: &str) -> ChannelName {
    ChannelName::parse(name).unwrap()
}

fn rule_name(name: &str) -> RuleName {
    RuleName::parse(name).unwrap()
}

fn env(name: &str) -> SecretRef {
    SecretRef::Env(name.to_owned())
}

fn webhook() -> Channel {
    Channel::new(ChannelKind::Webhook, env("DEMO_WEBHOOK_URL"), None).unwrap()
}

fn events(kinds: &[EventKind]) -> BTreeSet<EventKind> {
    kinds.iter().copied().collect()
}

fn rule(kinds: &[EventKind], channel: &str, plans: &[&str]) -> Rule {
    Rule::new(
        events(kinds),
        channel_name(channel),
        plans.iter().map(|id| plan(id)).collect(),
        None,
    )
    .unwrap()
}

fn backup_event(kind: EventKind, plan_id: Option<&str>) -> Event {
    Event {
        kind,
        operation: Some(OperationId::from_uuid(Uuid::from_u128(7))),
        plan: plan_id.map(plan),
        repository: Some(RepositoryAlias::parse("nas").unwrap()),
        at: at(),
        codes: Vec::new(),
        attempt: None,
        machine: None,
        holder: None,
        kit_view: None,
        fork: None,
    }
}

/// The facts of `operation`, with the repository alias it records and no
/// warning.
fn subject(operation: &Operation) -> Subject<'_> {
    Subject {
        operation: operation.id(),
        kind: operation.kind(),
        target: operation.target(),
        repository: operation.repository_alias(),
        status: operation.status(),
        warnings: &[],
    }
}

fn operation(kind: OperationKind, plan_id: Option<&str>) -> Operation {
    let mut operation = Operation::queue(
        OperationId::from_uuid(Uuid::from_u128(7)),
        kind,
        Trigger::Manual,
        Target {
            plan: plan_id.map(plan),
            repository: None,
        },
        at(),
    );
    operation.start(at()).unwrap();
    operation
}

#[test]
fn each_event_is_named_as_section_11_names_it_and_read_back_by_that_name() {
    let names: Vec<&str> = EventKind::ALL.iter().map(|kind| kind.name()).collect();
    assert_eq!(
        names,
        [
            "backup.started",
            "backup.succeeded",
            "backup.warning",
            "backup.failed",
            "backup.retrying",
            "backup.missed",
            "backup.overdue",
            "forget.failed",
            "prune.failed",
            "check.failed",
            "restore.failed",
            "repo.maintenance_paused",
            "repo.claim_rejected",
            "machine.offline",
            "machine.online",
            "hub.unreachable",
            "hub.reachable",
            "hub.forked",
            "hub.refused",
            "hub.recovery_kit_viewed",
            "hub.recovery_kit_confirmed",
        ]
    );
    for kind in EventKind::ALL {
        assert_eq!(EventKind::parse(kind.name()), Ok(kind));
    }
}

#[test]
fn a_name_that_is_no_event_is_refused() {
    for text in [
        "",
        "backup",
        "Backup.Failed",
        "backup.skipped",
        "backup.failed ",
    ] {
        let refused = EventKind::parse(text).unwrap_err();
        assert_eq!(refused.kind, ValueKind::NotificationEvent, "{text:?}");
    }
}

#[test]
fn a_start_pings_start_a_success_or_warning_pings_success_and_a_failure_or_retry_pings_fail() {
    assert_eq!(EventKind::BackupStarted.ping(), Ping::Start);
    assert_eq!(EventKind::BackupSucceeded.ping(), Ping::Success);
    assert_eq!(EventKind::BackupWarning.ping(), Ping::Success);
    for kind in [
        EventKind::BackupFailed,
        EventKind::BackupRetrying,
        EventKind::ForgetFailed,
        EventKind::PruneFailed,
        EventKind::CheckFailed,
        EventKind::RestoreFailed,
    ] {
        assert_eq!(kind.ping(), Ping::Fail, "{kind:?}");
    }
}

#[test]
fn only_a_backup_tells_its_start() {
    assert_eq!(
        EventKind::started(OperationKind::Backup),
        Some(EventKind::BackupStarted)
    );
    for kind in [
        OperationKind::Forget,
        OperationKind::Prune,
        OperationKind::Check,
        OperationKind::Init,
        OperationKind::Restore,
    ] {
        assert_eq!(EventKind::started(kind), None, "{kind:?}");
    }
}

#[test]
fn a_backup_tells_each_ending_and_maintenance_only_its_failure() {
    use Outcome::{Failed, Succeeded, SucceededWithWarnings};
    let told = [
        (
            OperationKind::Backup,
            Succeeded,
            Some(EventKind::BackupSucceeded),
        ),
        (
            OperationKind::Backup,
            SucceededWithWarnings,
            Some(EventKind::BackupWarning),
        ),
        (OperationKind::Backup, Failed, Some(EventKind::BackupFailed)),
        (OperationKind::Forget, Failed, Some(EventKind::ForgetFailed)),
        (OperationKind::Prune, Failed, Some(EventKind::PruneFailed)),
        (OperationKind::Check, Failed, Some(EventKind::CheckFailed)),
        (
            OperationKind::Restore,
            Failed,
            Some(EventKind::RestoreFailed),
        ),
        (OperationKind::Forget, Succeeded, None),
        (OperationKind::Prune, SucceededWithWarnings, None),
        (OperationKind::Check, Succeeded, None),
        (OperationKind::Adopt, Failed, None),
        (OperationKind::Init, Failed, None),
        (OperationKind::Identify, Failed, None),
        (OperationKind::Restore, Succeeded, None),
    ];
    for (kind, outcome, event) in told {
        assert_eq!(
            EventKind::ended(kind, outcome),
            event,
            "{kind:?} {outcome:?}"
        );
    }
}

#[test]
fn a_failed_operation_tells_its_stored_code_and_never_its_detail() {
    let mut failed = operation(OperationKind::Backup, Some("home"));
    failed
        .fail(
            FailureReason::EngineFailed {
                detail: "canary-detail-text".to_owned(),
            },
            at(),
        )
        .unwrap();
    let event = Event::ended(subject(&failed), Outcome::Failed, at()).unwrap();
    assert_eq!(event.kind, EventKind::BackupFailed);
    assert_eq!(event.codes, ["operation-failed"]);
    assert_eq!(event.plan, Some(plan("home")));
    assert_eq!(event.operation, Some(failed.id()));
    assert_eq!(event.at, at());
    assert!(!format!("{event:?}").contains("canary-detail-text"));
}

/// A backup that gave way to a newer run of its plan tells nothing: the
/// newer run tells its own end, and a healthchecks check isn't failed for a
/// run that never started (#1245).
#[test]
fn a_backup_that_gave_way_to_a_newer_run_is_no_event() {
    let mut superseded = operation(OperationKind::Backup, Some("home"));
    superseded.fail(FailureReason::Superseded, at()).unwrap();
    assert_eq!(
        Event::ended(subject(&superseded), Outcome::Failed, at()),
        None
    );
}

/// A backup whose plan was deleted, or now backs up to another repository,
/// while it waited for its keyring tells nothing: it never ran, and the
/// person made the change that stopped it (#1293).
#[test]
fn a_backup_whose_plan_was_deleted_or_moved_while_it_waited_is_no_event() {
    for reason in [FailureReason::PlanRemoved, FailureReason::PlanMoved] {
        let mut unrun = operation(OperationKind::Backup, Some("home"));
        unrun.fail(reason.clone(), at()).unwrap();
        assert_eq!(
            Event::ended(subject(&unrun), Outcome::Failed, at()),
            None,
            "{reason:?}"
        );
    }
}

/// An owed run the queue dropped tells no `backup.failed`: the queue tells
/// `backup.missed` for it (decision 183).
#[test]
fn an_owed_run_that_was_missed_is_no_failure_event() {
    let mut dropped = operation(OperationKind::Backup, Some("home"));
    dropped.fail(FailureReason::OwedRunMissed, at()).unwrap();
    assert_eq!(Event::ended(subject(&dropped), Outcome::Failed, at()), None);
}

/// A backup that couldn't run once it waited, for a configuration that
/// can't be read or for key files no glob leaves out, tells its failure
/// with its code: the person has to act (#1293).
#[test]
fn a_backup_that_waited_and_needs_the_person_to_act_tells_its_failure() {
    for (reason, code) in [
        (FailureReason::ConfigUnusable, "config-unusable"),
        (FailureReason::KeyFilesNotLeftOut, "key-files-not-left-out"),
    ] {
        let mut unrun = operation(OperationKind::Backup, Some("home"));
        unrun.fail(reason, at()).unwrap();
        let event = Event::ended(subject(&unrun), Outcome::Failed, at()).unwrap();
        assert_eq!(event.kind, EventKind::BackupFailed);
        assert_eq!(event.codes, [code]);
    }
}

#[test]
fn a_started_backup_tells_its_plan_and_a_maintenance_start_is_no_event() {
    let backup = operation(OperationKind::Backup, Some("home"));
    let event = Event::started(subject(&backup), at()).unwrap();
    assert_eq!(event.kind, EventKind::BackupStarted);
    assert_eq!(event.plan, Some(plan("home")));
    assert_eq!(event.codes, Vec::<&str>::new());
    let prune = operation(OperationKind::Prune, None)
        .with_repository_alias(RepositoryAlias::parse("nas").unwrap());
    assert_eq!(Event::started(subject(&prune), at()), None);
}

#[test]
fn a_maintenance_failure_names_its_repository_by_alias() {
    let mut prune = operation(OperationKind::Prune, None)
        .with_repository_alias(RepositoryAlias::parse("nas").unwrap());
    prune.fail(FailureReason::DeadlinePassed, at()).unwrap();
    let event = Event::ended(subject(&prune), Outcome::Failed, at()).unwrap();
    assert_eq!(event.kind, EventKind::PruneFailed);
    assert_eq!(
        event.repository,
        Some(RepositoryAlias::parse("nas").unwrap())
    );
    assert_eq!(event.codes, ["deadline-passed"]);
}

#[test]
fn a_succeeded_ending_has_no_code() {
    let mut backup = operation(OperationKind::Backup, Some("home"));
    backup.succeed(at()).unwrap();
    let event = Event::ended(subject(&backup), Outcome::Succeeded, at()).unwrap();
    assert_eq!(event.kind, EventKind::BackupSucceeded);
    assert_eq!(event.codes, Vec::<&str>::new());
}

#[test]
fn a_backup_that_warned_tells_the_code_of_each_kind_of_warning_once_in_the_order_they_came() {
    let mut backup = operation(OperationKind::Backup, Some("home"));
    backup.succeed(at()).unwrap();
    let subject = Subject {
        warnings: &[
            WarningKind::SourceUnreadable,
            WarningKind::Hook,
            WarningKind::SourceUnreadable,
        ],
        ..subject(&backup)
    };
    let event = Event::ended(subject, Outcome::SucceededWithWarnings, at()).unwrap();
    assert_eq!(event.kind, EventKind::BackupWarning);
    assert_eq!(event.codes, ["source-unreadable", "hook-warning"]);
    assert_eq!(
        event.code().as_deref(),
        Some("source-unreadable, hook-warning")
    );
}

#[test]
fn only_a_backup_that_warned_tells_its_warnings() {
    // A success has no warning to tell, and a failure tells its failure.
    let warnings = &[WarningKind::Hook];
    let mut succeeded = operation(OperationKind::Backup, Some("home"));
    succeeded.succeed(at()).unwrap();
    let event = Event::ended(
        Subject {
            warnings,
            ..subject(&succeeded)
        },
        Outcome::Succeeded,
        at(),
    )
    .unwrap();
    assert_eq!(event.codes, Vec::<&str>::new());
    assert_eq!(event.code(), None);
    let mut failed = operation(OperationKind::Backup, Some("home"));
    failed.fail(FailureReason::DeadlinePassed, at()).unwrap();
    let event = Event::ended(
        Subject {
            warnings,
            ..subject(&failed)
        },
        Outcome::Failed,
        at(),
    )
    .unwrap();
    assert_eq!(event.codes, ["deadline-passed"]);
    assert_eq!(event.code().as_deref(), Some("deadline-passed"));
}

#[test]
fn a_failure_the_log_has_not_recorded_has_no_code_and_keeps_the_repository_it_is_given() {
    // The run told of the failure, but the log lost its last write: the
    // operation is still running there, and its reason is unknown.
    let backup = operation(OperationKind::Backup, Some("home"));
    let nas = RepositoryAlias::parse("nas").unwrap();
    let subject = Subject {
        repository: Some(&nas),
        ..subject(&backup)
    };
    let event = Event::ended(subject, Outcome::Failed, at()).unwrap();
    assert_eq!(event.kind, EventKind::BackupFailed);
    assert_eq!(event.codes, Vec::<&str>::new());
    assert_eq!(event.repository, Some(nas));
}

#[test]
fn a_planned_retry_tells_the_failed_backups_plan_and_code_its_attempt_and_when_it_runs() {
    let mut failed = operation(OperationKind::Backup, Some("home"))
        .with_repository_alias(RepositoryAlias::parse("nas").unwrap());
    failed
        .fail(
            FailureReason::EngineFailed {
                detail: "canary-detail-text".to_owned(),
            },
            at(),
        )
        .unwrap();
    let runs: Timestamp = "2026-11-12T09:35:00Z".parse().unwrap();
    let attempt = Attempt { number: 2, of: 3 };
    let event = Event::retrying(subject(&failed), attempt, runs).unwrap();
    assert_eq!(
        event,
        Event {
            kind: EventKind::BackupRetrying,
            operation: Some(failed.id()),
            plan: Some(plan("home")),
            repository: Some(RepositoryAlias::parse("nas").unwrap()),
            at: runs,
            codes: vec!["operation-failed"],
            attempt: Some(attempt),
            machine: None,
            holder: None,
            kit_view: None,
            fork: None,
        }
    );
}

#[test]
fn only_a_backup_is_told_as_retrying() {
    let attempt = Attempt { number: 1, of: 1 };
    for kind in [
        OperationKind::Forget,
        OperationKind::Prune,
        OperationKind::Check,
    ] {
        let mut failed = operation(kind, None);
        failed.fail(FailureReason::DeadlinePassed, at()).unwrap();
        assert_eq!(
            Event::retrying(subject(&failed), attempt, at()),
            None,
            "{kind:?}"
        );
    }
}

#[test]
fn names_are_slugs() {
    for good in ["ops", "home-check", "a1"] {
        assert_eq!(ChannelName::parse(good).unwrap().as_str(), good);
        assert_eq!(RuleName::parse(good).unwrap().as_str(), good);
    }
    for bad in ["", "Ops", "-ops", "ops.fail", &"a".repeat(65)] {
        assert_eq!(
            ChannelName::parse(bad).unwrap_err().kind,
            ValueKind::NotificationName,
            "{bad:?}"
        );
        assert_eq!(
            RuleName::parse(bad).unwrap_err().kind,
            ValueKind::NotificationName,
            "{bad:?}"
        );
    }
}

#[test]
fn channel_kinds_are_read_by_name_and_only_webhook_and_ntfy_sign_in() {
    for kind in ChannelKind::ALL {
        assert_eq!(ChannelKind::parse(kind.name()), Ok(kind));
    }
    assert_eq!(ChannelKind::Webhook.name(), "webhook");
    assert_eq!(ChannelKind::Ntfy.name(), "ntfy");
    assert_eq!(ChannelKind::Healthchecks.name(), "healthchecks");
    assert_eq!(
        ChannelKind::parse("gotify").unwrap_err().kind,
        ValueKind::ChannelKind
    );
    assert!(ChannelKind::Webhook.takes_auth());
    assert!(ChannelKind::Ntfy.takes_auth());
    assert!(!ChannelKind::Healthchecks.takes_auth());
}

fn basic(password: SecretRef) -> Auth {
    Auth::Basic {
        username: Username::parse("demo-user").unwrap(),
        password,
    }
}

#[test]
fn a_channel_never_holds_its_url_token_or_password_as_text() {
    let inline = || SecretRef::Inline(SecretValue::new("https://demo.example.com/hook"));
    assert_eq!(
        Channel::new(ChannelKind::Webhook, inline(), None),
        Err(ChannelError::InlineSecret)
    );
    assert_eq!(
        Channel::new(
            ChannelKind::Ntfy,
            env("DEMO_TOPIC_URL"),
            Some(Auth::Bearer(inline()))
        ),
        Err(ChannelError::InlineSecret)
    );
    assert_eq!(
        Channel::new(
            ChannelKind::Ntfy,
            env("DEMO_TOPIC_URL"),
            Some(basic(inline()))
        ),
        Err(ChannelError::InlineSecret)
    );
    let ntfy = Channel::new(
        ChannelKind::Ntfy,
        env("DEMO_TOPIC_URL"),
        Some(Auth::Bearer(env("DEMO_TOKEN"))),
    )
    .unwrap();
    assert_eq!(ntfy.kind(), ChannelKind::Ntfy);
    assert_eq!(ntfy.url(), &env("DEMO_TOPIC_URL"));
    assert_eq!(ntfy.auth(), Some(&Auth::Bearer(env("DEMO_TOKEN"))));
    let signed_in = Channel::new(
        ChannelKind::Webhook,
        env("DEMO_WEBHOOK_URL"),
        Some(basic(env("DEMO_PASSWORD"))),
    )
    .unwrap();
    assert_eq!(signed_in.auth(), Some(&basic(env("DEMO_PASSWORD"))));
}

#[test]
fn a_ping_url_signs_in_with_nothing() {
    for auth in [Auth::Bearer(env("DEMO_TOKEN")), basic(env("DEMO_PASSWORD"))] {
        assert_eq!(
            Channel::new(ChannelKind::Healthchecks, env("DEMO_PING_URL"), Some(auth)),
            Err(ChannelError::AuthNotTaken)
        );
    }
    assert!(Channel::new(ChannelKind::Healthchecks, env("DEMO_PING_URL"), None).is_ok());
}

// The command runs in the daemon's working directory, as a repository's
// `password-command` and a hook do.
#[test]
fn a_channel_never_starts_a_program_by_a_relative_path() {
    let command = |line: &str| SecretRef::Command(CommandLine::parse(line).unwrap());
    for relative in ["./get-url", "bin/get-url --vault demo"] {
        assert_eq!(
            Channel::new(ChannelKind::Webhook, command(relative), None),
            Err(ChannelError::RelativeProgram(ChannelSecret::Url)),
            "{relative}"
        );
        assert_eq!(
            Channel::new(
                ChannelKind::Ntfy,
                env("DEMO_TOPIC_URL"),
                Some(Auth::Bearer(command(relative)))
            ),
            Err(ChannelError::RelativeProgram(ChannelSecret::Token)),
            "{relative}"
        );
        assert_eq!(
            Channel::new(
                ChannelKind::Webhook,
                env("DEMO_WEBHOOK_URL"),
                Some(basic(command(relative)))
            ),
            Err(ChannelError::RelativeProgram(ChannelSecret::Password)),
            "{relative}"
        );
    }
    // A name is looked up on `PATH`; an absolute path is one file.
    for runnable in ["get-url --vault demo", "/usr/local/bin/get-url"] {
        let url = command(runnable);
        let token = Auth::Bearer(command(runnable));
        assert!(
            Channel::new(ChannelKind::Ntfy, url.clone(), Some(token)).is_ok(),
            "{runnable}"
        );
        let basic = basic(command(runnable));
        assert!(
            Channel::new(ChannelKind::Webhook, url, Some(basic)).is_ok(),
            "{runnable}"
        );
    }
}

#[test]
fn a_username_is_short_plain_text_without_a_colon() {
    for good in [
        "demo-user",
        "Demo User",
        "ü",
        &"a".repeat(MAX_USERNAME_BYTES),
    ] {
        assert_eq!(Username::parse(good).unwrap().as_str(), good);
    }
    for bad in [
        "",
        "demo:user",
        "demo\nuser",
        "demo\u{7f}",
        &"a".repeat(MAX_USERNAME_BYTES + 1),
    ] {
        let refused = Username::parse(bad).unwrap_err();
        assert_eq!(refused.kind, ValueKind::ChannelUsername, "{bad:?}");
    }
}

#[test]
fn a_rule_sends_at_least_one_event() {
    let refused = Rule::new(BTreeSet::new(), channel_name("ops"), BTreeSet::new(), None);
    assert_eq!(refused.unwrap_err().kind, ValueKind::NotificationEvent);
}

/// What a rule is read back by, as the config file writes it: the events,
/// channel, plans and template it was made with.
#[test]
fn a_rule_gives_back_what_it_was_made_with() {
    let template = Template::parse("{event} {plan}").unwrap();
    let made = Rule::new(
        events(&[EventKind::BackupFailed, EventKind::BackupStarted]),
        channel_name("ops"),
        BTreeSet::from([plan("home")]),
        Some(template.clone()),
    )
    .unwrap();
    assert_eq!(
        made.events(),
        &events(&[EventKind::BackupFailed, EventKind::BackupStarted])
    );
    assert_eq!(made.channel(), &channel_name("ops"));
    assert_eq!(made.plans(), &BTreeSet::from([plan("home")]));
    assert_eq!(made.template(), Some(&template));
}

/// The notifications are empty, and so left out of the file, only when they
/// have neither a rule nor a channel: a channel no rule sends to yet is kept.
#[test]
fn notifications_are_empty_only_without_rules_and_channels() {
    assert!(Notifications::default().is_empty());

    let channels = BTreeMap::from([(channel_name("ops"), webhook())]);
    let unused = Notifications::new(channels.clone(), BTreeMap::new()).unwrap();
    assert!(!unused.is_empty());
    assert_eq!(unused.channels(), &channels);
    assert!(unused.rules().is_empty());

    let rules = BTreeMap::from([(
        rule_name("failures"),
        rule(&[EventKind::BackupFailed], "ops", &[]),
    )]);
    let used = Notifications::new(channels.clone(), rules.clone()).unwrap();
    assert!(!used.is_empty());
    assert_eq!(used.channels(), &channels);
    assert_eq!(used.rules(), &rules);
}

#[test]
fn a_rule_matches_the_events_it_names_for_the_plans_it_names() {
    let any_plan = rule(&[EventKind::BackupFailed], "ops", &[]);
    assert!(any_plan.matches(&backup_event(EventKind::BackupFailed, Some("home"))));
    assert!(any_plan.matches(&backup_event(EventKind::BackupFailed, Some("work"))));
    assert!(!any_plan.matches(&backup_event(EventKind::BackupSucceeded, Some("home"))));

    let home = rule(
        &[EventKind::BackupFailed, EventKind::BackupStarted],
        "ops",
        &["home"],
    );
    assert!(home.matches(&backup_event(EventKind::BackupFailed, Some("home"))));
    assert!(home.matches(&backup_event(EventKind::BackupStarted, Some("home"))));
    assert!(!home.matches(&backup_event(EventKind::BackupFailed, Some("work"))));
    // An event of no plan, a prune's, is not one of the plans named.
    assert!(!home.matches(&backup_event(EventKind::BackupFailed, None)));
    assert!(any_plan.matches(&backup_event(EventKind::BackupFailed, None)));
}

#[test]
fn a_rule_must_send_to_a_channel_the_configuration_has() {
    let violation = Notifications::new(
        BTreeMap::from([(channel_name("ops"), webhook())]),
        BTreeMap::from([
            (rule_name("a"), rule(&[EventKind::BackupFailed], "ops", &[])),
            (
                rule_name("b"),
                rule(&[EventKind::BackupFailed], "pager", &[]),
            ),
            (
                rule_name("c"),
                rule(&[EventKind::BackupFailed], "other", &[]),
            ),
        ]),
    )
    .unwrap_err();
    assert_eq!(
        violation,
        Violation::UnknownChannel {
            rule: rule_name("b"),
            channel: channel_name("pager"),
        }
    );
}

#[test]
fn matching_gives_each_rule_that_sends_the_event_in_name_order_with_its_channel() {
    let pager = Channel::new(ChannelKind::Ntfy, env("DEMO_TOPIC_URL"), None).unwrap();
    let notifications = Notifications::new(
        BTreeMap::from([
            (channel_name("ops"), webhook()),
            (channel_name("pager"), pager.clone()),
        ]),
        BTreeMap::from([
            (
                rule_name("z-failures"),
                rule(&[EventKind::BackupFailed], "pager", &[]),
            ),
            (
                rule_name("a-failures"),
                rule(&[EventKind::BackupFailed], "ops", &["home"]),
            ),
            (
                rule_name("starts"),
                rule(&[EventKind::BackupStarted], "ops", &[]),
            ),
        ]),
    )
    .unwrap();
    let event = backup_event(EventKind::BackupFailed, Some("home"));
    let matched: Vec<(&str, &str, &Channel)> = notifications
        .matching(&event)
        .map(|m| (m.rule.as_str(), m.channel_name.as_str(), m.channel))
        .collect();
    assert_eq!(
        matched,
        [
            ("a-failures", "ops", &webhook()),
            ("z-failures", "pager", &pager)
        ]
    );
    let other = backup_event(EventKind::BackupFailed, Some("work"));
    let names: Vec<&str> = notifications
        .matching(&other)
        .map(|m| m.rule.as_str())
        .collect();
    assert_eq!(names, ["z-failures"]);
}

#[test]
fn a_rule_must_be_for_plans_the_configuration_has() {
    let config = AgentConfig::new(
        AgentSettings::default(),
        Hooks::default(),
        BTreeMap::from([(
            RepositoryAlias::parse("nas").unwrap(),
            crate::planning::RepositoryConfig {
                locations: Default::default(),
                id: None,
                settings: crate::planning::RepositorySettings {
                    repository: "/srv/demo".to_owned(),
                    repo_hot: None,
                    password: env("DEMO_PASSWORD"),
                    options: BTreeMap::new(),
                    options_hot: BTreeMap::new(),
                    options_cold: BTreeMap::new(),
                },
                maintenance: crate::planning::Maintenance::None,
                group_by: Default::default(),
                hooks: Hooks::default(),
                schedules: Default::default(),
            },
        )]),
        vec![Plan::new(
            plan("home"),
            RepositoryAlias::parse("nas").unwrap(),
            vec![Source::parse("/home/demo").unwrap()],
        )],
    )
    .unwrap();
    let with = |plans: &[&str]| {
        Notifications::new(
            BTreeMap::from([(channel_name("ops"), webhook())]),
            BTreeMap::from([(
                rule_name("failures"),
                rule(&[EventKind::BackupFailed], "ops", plans),
            )]),
        )
        .unwrap()
    };
    assert_eq!(
        config.clone().with_notifications(with(&["home", "work"])),
        Err(Violation::UnknownRulePlan {
            rule: rule_name("failures"),
            plan: plan("work"),
        })
    );
    let kept = config.with_notifications(with(&["home"])).unwrap();
    assert_eq!(kept.notifications(), &with(&["home"]));
}

mod templates {
    use super::*;

    fn failed_event() -> Event {
        Event {
            codes: vec!["operation-failed"],
            ..backup_event(EventKind::BackupFailed, Some("home"))
        }
    }

    #[test]
    fn each_placeholder_is_the_fact_it_names() {
        let template =
            Template::parse("{event} {plan} {repository} {operation} {code} {time}").unwrap();
        assert_eq!(
            template.render(&failed_event()),
            "backup.failed home nas 00000000-0000-0000-0000-000000000007 operation-failed 2026-11-12T09:30:00Z"
        );
    }

    #[test]
    fn text_around_placeholders_is_kept_as_written_and_doubled_braces_are_braces() {
        let template = Template::parse("Backup {{{plan}}} failed: {code}. }} done").unwrap();
        assert_eq!(
            template.render(&failed_event()),
            "Backup {home} failed: operation-failed. } done"
        );
        assert_eq!(
            template.as_str(),
            "Backup {{{plan}}} failed: {code}. }} done"
        );
    }

    #[test]
    fn a_warnings_codes_are_its_code_separated_by_commas() {
        let template = Template::parse("{event} {plan} ({code})").unwrap();
        let warned = Event {
            codes: vec!["source-unreadable", "hook-warning"],
            ..backup_event(EventKind::BackupWarning, Some("home"))
        };
        assert_eq!(
            template.render(&warned),
            "backup.warning home (source-unreadable, hook-warning)"
        );
    }

    #[test]
    fn a_fact_the_event_lacks_is_left_empty() {
        let template = Template::parse("[{plan}] [{code}] [{holder}]").unwrap();
        let event = backup_event(EventKind::BackupSucceeded, None);
        assert_eq!(template.render(&event), "[] [] []");
    }

    #[test]
    fn a_retrys_attempt_and_attempts_are_placeholders_and_empty_for_other_events() {
        let template = Template::parse("{event} {attempt} of {attempts} at {time}").unwrap();
        let retrying = Event {
            kind: EventKind::BackupRetrying,
            attempt: Some(Attempt { number: 2, of: 3 }),
            ..failed_event()
        };
        assert_eq!(
            template.render(&retrying),
            "backup.retrying 2 of 3 at 2026-11-12T09:30:00Z"
        );
        assert_eq!(
            template.render(&failed_event()),
            "backup.failed  of  at 2026-11-12T09:30:00Z"
        );
    }

    #[test]
    fn a_template_can_name_no_secret_nor_any_other_unlisted_fact() {
        // I4: the list is closed, so no template can ask for a secret.
        for name in [
            "password", "token", "url", "secret", "address", "detail", "env", "PLAN", "plan ", "",
        ] {
            let refused = Template::parse(&format!("before {{{name}}} after")).unwrap_err();
            assert_eq!(refused.kind, ValueKind::NotificationTemplate, "{name:?}");
            assert!(refused.value.is_empty(), "the refusal keeps no text");
        }
    }

    #[test]
    fn an_unclosed_or_unopened_brace_is_refused() {
        for text in ["{plan", "plan}", "{", "}", "{{plan}", "a {plan} }"] {
            assert_eq!(
                Template::parse(text).unwrap_err().kind,
                ValueKind::NotificationTemplate,
                "{text:?}"
            );
        }
    }

    #[test]
    fn a_template_is_neither_empty_nor_longer_than_its_cap() {
        assert_eq!(MAX_TEMPLATE_BYTES, 2048);
        assert!(Template::parse("").is_err());
        assert!(Template::parse(&"a".repeat(MAX_TEMPLATE_BYTES)).is_ok());
        assert_eq!(
            Template::parse(&"a".repeat(MAX_TEMPLATE_BYTES + 1))
                .unwrap_err()
                .kind,
            ValueKind::NotificationTemplate
        );
        // Counted in bytes, not characters.
        assert!(Template::parse(&"é".repeat(MAX_TEMPLATE_BYTES / 2 + 1)).is_err());
    }

    #[test]
    fn multibyte_text_around_a_placeholder_is_kept_whole() {
        let template = Template::parse("Sicherung «{plan}» fehlgeschlagen ✗").unwrap();
        assert_eq!(
            template.render(&failed_event()),
            "Sicherung «home» fehlgeschlagen ✗"
        );
    }
}

#[test]
fn paused_maintenance_tells_its_repository_and_since_when_and_no_operation_plan_or_code() {
    let repository = RepositoryAlias::parse("photos").unwrap();
    let event = Event::maintenance_paused(repository.clone(), at());
    assert_eq!(
        event,
        Event {
            kind: EventKind::RepoMaintenancePaused,
            operation: None,
            plan: None,
            repository: Some(repository),
            at: at(),
            codes: Vec::new(),
            attempt: None,
            machine: None,
            holder: None,
            kit_view: None,
            fork: None,
        }
    );
    assert_eq!(
        EventKind::parse("repo.maintenance_paused"),
        Ok(EventKind::RepoMaintenancePaused)
    );
    assert_eq!(event.kind.ping(), Ping::Fail);
    let template = Template::parse("{event} {repository} [{operation}] [{plan}] {time}").unwrap();
    assert_eq!(
        template.render(&event),
        "repo.maintenance_paused photos [] [] 2026-11-12T09:30:00Z"
    );
}

/// #415: a missed run tells its plan, its repository and when it was to
/// run, and no operation: none ran. It pings fail, as a failure does.
#[test]
fn a_missed_run_tells_its_plan_and_when_it_was_to_run_and_pings_fail() {
    let repository = RepositoryAlias::parse("nas").unwrap();
    let event = Event::missed(plan("home"), Some(repository.clone()), at());
    assert_eq!(
        event,
        Event {
            kind: EventKind::BackupMissed,
            operation: None,
            plan: Some(plan("home")),
            repository: Some(repository),
            at: at(),
            codes: Vec::new(),
            attempt: None,
            machine: None,
            holder: None,
            kit_view: None,
            fork: None,
        }
    );
    assert_eq!(
        EventKind::parse("backup.missed"),
        Ok(EventKind::BackupMissed)
    );
    assert_eq!(event.kind.ping(), Ping::Fail);
    let template = Template::parse("{event} {plan} {repository} [{operation}] {time}").unwrap();
    assert_eq!(
        template.render(&event),
        "backup.missed home nas [] 2026-11-12T09:30:00Z"
    );
}

/// Decision 252, point 7: a plan overdue tells its plan, its repository
/// and the instant it turned overdue, and no operation. A healthchecks
/// channel pings its fail URL for it.
#[test]
fn an_overdue_plan_tells_its_plan_and_since_when_and_pings_fail() {
    let repository = RepositoryAlias::parse("nas").unwrap();
    let event = Event::overdue(plan("home"), Some(repository.clone()), at());
    assert_eq!(
        event,
        Event {
            kind: EventKind::BackupOverdue,
            operation: None,
            plan: Some(plan("home")),
            repository: Some(repository),
            at: at(),
            codes: Vec::new(),
            attempt: None,
            machine: None,
            holder: None,
            kit_view: None,
            fork: None,
        }
    );
    assert_eq!(
        EventKind::parse("backup.overdue"),
        Ok(EventKind::BackupOverdue)
    );
    assert_eq!(event.kind.ping(), Ping::Fail);
    let template = Template::parse("{event} {plan} {repository} [{operation}] {time}").unwrap();
    assert_eq!(
        template.render(&event),
        "backup.overdue home nas [] 2026-11-12T09:30:00Z"
    );
}

#[test]
fn a_machine_offline_tells_the_machine_and_since_when_and_no_operation_plan_repository_or_code() {
    let machine = crate::fleet::Hostname::parse("Nick's laptop").unwrap();
    let event = Event::machine_offline(machine.clone(), at());
    assert_eq!(
        event,
        Event {
            kind: EventKind::MachineOffline,
            operation: None,
            plan: None,
            repository: None,
            at: at(),
            codes: Vec::new(),
            attempt: None,
            machine: Some(machine),
            holder: None,
            kit_view: None,
            fork: None,
        }
    );
    assert_eq!(
        EventKind::parse("machine.offline"),
        Ok(EventKind::MachineOffline)
    );
    assert_eq!(event.kind.ping(), Ping::Fail);
    let template =
        Template::parse("{event} {machine} [{repository}] [{operation}] [{plan}] {time}").unwrap();
    assert_eq!(
        template.render(&event),
        "machine.offline Nick's laptop [] [] [] 2026-11-12T09:30:00Z"
    );
}

#[test]
fn a_machine_back_online_tells_the_machine_and_when_and_pings_success() {
    let machine = crate::fleet::Hostname::parse("laptop").unwrap();
    let event = Event::machine_online(machine.clone(), at());
    assert_eq!(event.kind, EventKind::MachineOnline);
    assert_eq!(event.machine, Some(machine));
    assert_eq!(event.at, at());
    assert_eq!(
        (&event.operation, &event.plan, &event.repository),
        (&None, &None, &None)
    );
    assert_eq!(
        EventKind::parse("machine.online"),
        Ok(EventKind::MachineOnline)
    );
    assert_eq!(event.kind.ping(), Ping::Success);
    let template = Template::parse("{event} {machine} {time}").unwrap();
    assert_eq!(
        template.render(&event),
        "machine.online laptop 2026-11-12T09:30:00Z"
    );
}

#[test]
fn a_hub_unreachable_tells_the_machine_and_since_when_and_pings_fail() {
    let machine = crate::fleet::Hostname::parse("laptop").unwrap();
    let event = Event::hub_unreachable(machine.clone(), at());
    assert_eq!(
        event,
        Event {
            kind: EventKind::HubUnreachable,
            operation: None,
            plan: None,
            repository: None,
            at: at(),
            codes: Vec::new(),
            attempt: None,
            machine: Some(machine),
            holder: None,
            kit_view: None,
            fork: None,
        }
    );
    assert_eq!(
        EventKind::parse("hub.unreachable"),
        Ok(EventKind::HubUnreachable)
    );
    assert_eq!(event.kind.ping(), Ping::Fail);
    let template = Template::parse("{event} {machine} {time}").unwrap();
    assert_eq!(
        template.render(&event),
        "hub.unreachable laptop 2026-11-12T09:30:00Z"
    );
}

#[test]
fn a_hub_reachable_again_tells_the_machine_and_when_and_pings_success() {
    let machine = crate::fleet::Hostname::parse("laptop").unwrap();
    let event = Event::hub_reachable(machine.clone(), at());
    assert_eq!(event.kind, EventKind::HubReachable);
    assert_eq!(event.machine, Some(machine));
    assert_eq!(event.at, at());
    assert_eq!(
        EventKind::parse("hub.reachable"),
        Ok(EventKind::HubReachable)
    );
    assert_eq!(event.kind.ping(), Ping::Success);
}

#[test]
fn a_rule_for_some_plans_is_not_sent_a_machines_event() {
    let machine = crate::fleet::Hostname::parse("laptop").unwrap();
    let event = Event::machine_offline(machine, at());
    assert!(rule(&[EventKind::MachineOffline], "ops", &[]).matches(&event));
    assert!(!rule(&[EventKind::MachineOffline], "ops", &["home"]).matches(&event));
    assert!(!rule(&[EventKind::MachineOnline], "ops", &[]).matches(&event));
}

#[test]
fn a_template_of_another_event_names_no_machine() {
    let template = Template::parse("[{machine}]").unwrap();
    assert_eq!(
        template.render(&backup_event(EventKind::BackupFailed, Some("home"))),
        "[]"
    );
}

#[test]
fn a_view_of_the_recovery_kit_tells_how_who_and_from_where_and_nothing_else() {
    use crate::fleet::{KitAct, KitView, KitViewer, KitWay};
    let view = KitView {
        act: KitAct::Viewed,
        way: KitWay::Download,
        at: at(),
        viewer: KitViewer::Admin,
        peer: Some("192.0.2.7".parse().unwrap()),
    };
    let event = Event::of_kit(view.clone());
    assert_eq!(
        event,
        Event {
            kind: EventKind::HubRecoveryKitViewed,
            operation: None,
            plan: None,
            repository: None,
            at: at(),
            codes: Vec::new(),
            attempt: None,
            machine: None,
            holder: None,
            kit_view: Some(view),
            fork: None,
        }
    );
    assert_eq!(
        EventKind::parse("hub.recovery_kit_viewed"),
        Ok(EventKind::HubRecoveryKitViewed)
    );
    assert_eq!(event.kind.ping(), Ping::Fail);
}

#[test]
fn a_confirmation_of_the_recovery_kit_is_its_own_event_and_pings_success() {
    use crate::fleet::{KitAct, KitView, KitViewer, KitWay, OsUserName};
    let view = KitView {
        act: KitAct::Confirmed,
        way: KitWay::Command,
        at: at(),
        viewer: KitViewer::OsUser(OsUserName::parse("nick").unwrap()),
        peer: None,
    };
    let event = Event::of_kit(view.clone());
    assert_eq!(event.kind, EventKind::HubRecoveryKitConfirmed);
    assert_eq!(event.kit_view, Some(view));
    assert_eq!(event.at, at());
    assert_eq!(
        EventKind::parse("hub.recovery_kit_confirmed"),
        Ok(EventKind::HubRecoveryKitConfirmed)
    );
    assert_eq!(event.kind.ping(), Ping::Success);
}

/// A refused claim names its repository and the machine that holds it,
/// as its holder, carries no operation and no machine, which only the
/// hub's event names, and pings fail (decision 210).
#[test]
fn a_refused_claim_names_its_repository_and_holder_and_pings_fail() {
    let repository = RepositoryAlias::parse("photos").unwrap();
    let nas = Hostname::parse("nas").unwrap();
    let event = Event::claim_rejected(repository.clone(), Some(nas.clone()), at());
    assert_eq!(
        event,
        Event {
            kind: EventKind::RepoClaimRejected,
            operation: None,
            plan: None,
            repository: Some(repository.clone()),
            at: at(),
            codes: Vec::new(),
            attempt: None,
            machine: None,
            holder: Some(nas),
            kit_view: None,
            fork: None,
        }
    );
    assert_eq!(event.kind.ping(), Ping::Fail);
    let template = Template::parse("{event} {repository} {holder}").unwrap();
    assert_eq!(template.render(&event), "repo.claim_rejected photos nas");
    assert_eq!(Event::claim_rejected(repository, None, at()).holder, None);
}

/// The hub's own event of a refused claim names the claimant as its
/// machine, the repository by the hub's name for it, and the holder
/// (decision 210).
#[test]
fn the_hubs_refused_claim_names_the_claimant_the_repository_and_the_holder() {
    let repository = RepositoryAlias::parse("photos").unwrap();
    let laptop = Hostname::parse("laptop").unwrap();
    let nas = Hostname::parse("nas").unwrap();
    let event =
        Event::machine_claim_rejected(laptop.clone(), repository.clone(), Some(nas.clone()), at());
    assert_eq!(
        event,
        Event {
            kind: EventKind::RepoClaimRejected,
            operation: None,
            plan: None,
            repository: Some(repository.clone()),
            at: at(),
            codes: Vec::new(),
            attempt: None,
            machine: Some(laptop.clone()),
            holder: Some(nas),
            kit_view: None,
            fork: None,
        }
    );
    let template = Template::parse("{machine} {repository} {holder}").unwrap();
    assert_eq!(template.render(&event), "laptop photos nas");
    let shared = Event::machine_claim_rejected(laptop.clone(), repository, None, at());
    assert_eq!((shared.machine, shared.holder), (Some(laptop), None));
}

/// `hub.forked` tells the machine, when it first saw the two hubs and the
/// code `hub-forked`, and carries both hubs for its default message alone;
/// it pings fail (decision 212).
#[test]
fn a_hub_forked_tells_the_machine_both_hubs_and_when_it_saw_them_and_pings_fail() {
    let machine = crate::fleet::Hostname::parse("laptop").unwrap();
    let key =
        |byte: u8| crate::fleet::PublicKey::from_hex(&format!("{byte:02x}").repeat(32)).unwrap();
    let hubs = crate::fleet::ForkedHubs {
        hub: key(0x11),
        number: 3,
        other: key(0x22),
        other_number: 7,
        seen_at: at(),
        follows_neither: false,
    };
    let event = Event::hub_forked(machine.clone(), &hubs);
    assert_eq!(
        event,
        Event {
            kind: EventKind::HubForked,
            operation: None,
            plan: None,
            repository: None,
            at: at(),
            codes: vec!["hub-forked"],
            attempt: None,
            machine: Some(machine),
            holder: None,
            kit_view: None,
            fork: Some(ForkFacts {
                hub: key(0x11),
                number: 3,
                other: key(0x22),
                other_number: 7,
            }),
        }
    );
    assert_eq!(EventKind::parse("hub.forked"), Ok(EventKind::HubForked));
    assert_eq!(event.kind.ping(), Ping::Fail);
    let template = Template::parse("{event} {machine} {time} {code}").unwrap();
    assert_eq!(
        template.render(&event),
        "hub.forked laptop 2026-11-12T09:30:00Z hub-forked"
    );
}

/// `hub.refused` tells the machine, since when its pinned hub refuses its
/// build and the code `hub-version-mismatch`; it pings fail (#2031).
#[test]
fn a_hub_refused_tells_the_machine_and_since_when_and_pings_fail() {
    let machine = crate::fleet::Hostname::parse("laptop").unwrap();
    let event = Event::hub_refused(machine.clone(), at());
    assert_eq!(
        event,
        Event {
            kind: EventKind::HubRefused,
            operation: None,
            plan: None,
            repository: None,
            at: at(),
            codes: vec!["hub-version-mismatch"],
            attempt: None,
            machine: Some(machine),
            holder: None,
            kit_view: None,
            fork: None,
        }
    );
    assert_eq!(EventKind::parse("hub.refused"), Ok(EventKind::HubRefused));
    assert_eq!(event.kind.ping(), Ping::Fail);
    let template = Template::parse("{event} {machine} {time} {code}").unwrap();
    assert_eq!(
        template.render(&event),
        "hub.refused laptop 2026-11-12T09:30:00Z hub-version-mismatch"
    );
}
