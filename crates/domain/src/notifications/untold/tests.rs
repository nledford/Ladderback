use std::collections::BTreeMap;

use super::*;
use crate::RepositoryAlias;
use crate::notifications::{Channel, ChannelKind, ChannelName, EventKind, Rule, RuleName};
use crate::planning::{CronExpression, Schedule, Source};
use crate::secrets::SecretRef;

use EventKind::{
    BackupFailed, BackupStarted, BackupSucceeded, BackupWarning, HubReachable, MachineOnline,
};

fn id(text: &str) -> PlanId {
    PlanId::parse(text).unwrap()
}

fn plan(text: &str, scheduled: bool) -> Plan {
    let source = Source::parse(&format!("/home/demo/{text}")).unwrap();
    let mut plan = Plan::new(
        id(text),
        RepositoryAlias::parse("nas").unwrap(),
        vec![source],
    );
    if scheduled {
        plan.schedule = Some(Schedule::new(CronExpression::parse("0 3 * * *").unwrap()));
    }
    plan
}

/// The plans "home" and "docs", both run daily.
fn daily() -> Vec<Plan> {
    vec![plan("home", true), plan("docs", true)]
}

/// A rule of `events` to `channel`, for `plans` (every plan when none).
fn rule(events: &[EventKind], channel: &str, plans: &[&str]) -> Rule {
    Rule::new(
        events.iter().copied().collect(),
        ChannelName::parse(channel).unwrap(),
        plans.iter().map(|plan| id(plan)).collect(),
        None,
    )
    .unwrap()
}

/// The configuration's rules, by name, and a channel for each they name: a
/// healthchecks check when its name ends in "check" or is "shared", a
/// webhook otherwise.
fn notifications(rules: &[(&str, Rule)]) -> Notifications {
    let channels: BTreeMap<ChannelName, Channel> = rules
        .iter()
        .map(|(_, rule)| {
            let name = rule.channel().as_str();
            let kind = if name.ends_with("check") || name == "shared" {
                ChannelKind::Healthchecks
            } else {
                ChannelKind::Webhook
            };
            let url = SecretRef::Env(format!(
                "DEMO_{}_URL",
                name.to_uppercase().replace('-', "_")
            ));
            (
                rule.channel().clone(),
                Channel::new(kind, url, None).unwrap(),
            )
        })
        .collect();
    let rules = rules
        .iter()
        .map(|(name, rule)| (RuleName::parse(name).unwrap(), rule.clone()))
        .collect();
    Notifications::new(channels, rules).unwrap()
}

fn untold(plans: &[&str], every: bool) -> Untold {
    Untold::Untold {
        plans: plans.iter().map(|plan| id(plan)).collect(),
        every,
    }
}

#[test]
fn with_no_rule_every_scheduled_plan_is_untold() {
    assert_eq!(
        Notifications::default().untold_failures(&daily()),
        untold(&["home", "docs"], true)
    );
}

#[test]
fn a_rule_sending_failures_for_every_plan_tells_of_each() {
    let rules = notifications(&[("failures", rule(&[BackupFailed], "ops", &[]))]);
    assert_eq!(rules.untold_failures(&daily()), Untold::Covered);
}

#[test]
fn a_rule_sending_failures_for_one_plan_leaves_the_other_untold() {
    let rules = notifications(&[("failures", rule(&[BackupFailed], "ops", &["docs"]))]);
    assert_eq!(rules.untold_failures(&daily()), untold(&["home"], false));
}

#[test]
fn successes_sent_to_a_webhook_tell_of_no_failure() {
    let rules = notifications(&[("endings", rule(&[BackupSucceeded], "ops", &[]))]);
    assert_eq!(
        rules.untold_failures(&daily()),
        untold(&["home", "docs"], true)
    );
}

#[test]
fn successes_of_one_plan_sent_to_a_webhook_tell_of_no_failure() {
    let rules = notifications(&[("endings", rule(&[BackupSucceeded], "ops", &["home"]))]);
    assert_eq!(
        rules.untold_failures(&daily()),
        untold(&["home", "docs"], true)
    );
}

#[test]
fn successes_of_the_only_plan_sent_to_a_webhook_tell_of_no_failure() {
    let rules = notifications(&[("endings", rule(&[BackupSucceeded], "ops", &[]))]);
    assert_eq!(
        rules.untold_failures(&[plan("home", true)]),
        untold(&["home"], true)
    );
}

#[test]
fn failures_sent_to_a_check_are_told() {
    let rules = notifications(&[("pings", rule(&[BackupFailed], "shared", &[]))]);
    assert_eq!(rules.untold_failures(&daily()), Untold::Covered);
}

#[test]
fn a_check_sent_only_one_plans_successes_tells_of_its_failures() {
    let rules = notifications(&[("pings", rule(&[BackupSucceeded], "home-check", &["home"]))]);
    assert_eq!(rules.untold_failures(&daily()), untold(&["docs"], false));
}

#[test]
fn a_check_sent_only_one_plans_warnings_tells_of_its_failures() {
    let rules = notifications(&[("pings", rule(&[BackupWarning], "home-check", &["home"]))]);
    assert_eq!(rules.untold_failures(&daily()), untold(&["docs"], false));
}

#[test]
fn a_check_sent_every_plans_successes_tells_of_no_failure() {
    let rules = notifications(&[("pings", rule(&[BackupSucceeded], "shared", &[]))]);
    assert_eq!(
        rules.untold_failures(&daily()),
        untold(&["home", "docs"], true)
    );
}

#[test]
fn a_check_two_rules_send_two_plans_successes_tells_of_no_failure() {
    let rules = notifications(&[
        ("a", rule(&[BackupSucceeded], "shared", &["home"])),
        ("b", rule(&[BackupSucceeded], "shared", &["docs"])),
    ]);
    assert_eq!(
        rules.untold_failures(&daily()),
        untold(&["home", "docs"], true)
    );
}

#[test]
fn a_check_one_rule_sends_two_plans_successes_tells_of_no_failure() {
    let rules = notifications(&[(
        "pings",
        rule(&[BackupSucceeded], "shared", &["home", "docs"]),
    )]);
    assert_eq!(
        rules.untold_failures(&daily()),
        untold(&["home", "docs"], true)
    );
}

#[test]
fn a_check_also_sent_a_plan_less_success_tells_of_no_failure() {
    let rules = notifications(&[
        ("pings", rule(&[BackupSucceeded], "home-check", &["home"])),
        ("online", rule(&[MachineOnline], "home-check", &[])),
    ]);
    assert_eq!(
        rules.untold_failures(&daily()),
        untold(&["home", "docs"], true)
    );
}

#[test]
fn a_rule_for_one_plan_naming_only_a_plan_less_success_sends_it_nothing() {
    // A plan-less event is sent only by a rule naming no plans, so this rule
    // never pings the check, and "pings" still has it to itself.
    let rules = notifications(&[
        ("pings", rule(&[BackupSucceeded], "home-check", &["home"])),
        ("online", rule(&[MachineOnline], "home-check", &["docs"])),
    ]);
    assert_eq!(rules.untold_failures(&daily()), untold(&["docs"], false));
}

#[test]
fn a_check_sent_only_starts_tells_of_no_failure() {
    let rules = notifications(&[("pings", rule(&[BackupStarted], "home-check", &["home"]))]);
    assert_eq!(
        rules.untold_failures(&daily()),
        untold(&["home", "docs"], true)
    );
}

#[test]
fn a_check_sent_only_a_plan_less_success_tells_of_no_failure() {
    let rules = notifications(&[("online", rule(&[MachineOnline], "home-check", &[]))]);
    assert_eq!(
        rules.untold_failures(&[plan("home", true)]),
        untold(&["home"], true)
    );
}

#[test]
fn a_check_fed_by_a_rule_naming_no_plans_counts_for_the_only_plan() {
    let rules = notifications(&[("pings", rule(&[BackupSucceeded], "home-check", &[]))]);
    assert_eq!(
        rules.untold_failures(&[plan("home", true)]),
        Untold::Covered
    );
}

#[test]
fn a_check_fed_by_a_rule_naming_no_plans_and_a_plan_less_success_doesnt_count() {
    let rules = notifications(&[(
        "pings",
        rule(&[BackupSucceeded, HubReachable], "home-check", &[]),
    )]);
    assert_eq!(
        rules.untold_failures(&[plan("home", true)]),
        untold(&["home"], true)
    );
}

#[test]
fn a_check_also_sent_starts_still_counts_for_the_only_plan() {
    // A start pings `/start`, which never stands in for a missing success.
    let rules = notifications(&[(
        "pings",
        rule(&[BackupSucceeded, BackupStarted], "home-check", &[]),
    )]);
    assert_eq!(
        rules.untold_failures(&[plan("home", true)]),
        Untold::Covered
    );
}

#[test]
fn a_check_also_sent_every_plans_starts_still_tells_of_one_plans_failures() {
    let rules = notifications(&[
        ("pings", rule(&[BackupSucceeded], "home-check", &["home"])),
        ("starts", rule(&[BackupStarted], "home-check", &[])),
    ]);
    assert_eq!(rules.untold_failures(&daily()), untold(&["docs"], false));
}

#[test]
fn a_rule_telling_an_unscheduled_plans_failures_leaves_the_scheduled_ones_named() {
    // A rule does tell of a failed backup, so the general sentence, that no
    // rule does, would be false.
    let rules = notifications(&[("failures", rule(&[BackupFailed], "ops", &["docs"]))]);
    assert_eq!(
        rules.untold_failures(&[plan("home", true), plan("docs", false)]),
        untold(&["home"], false)
    );
}

#[test]
fn the_only_plan_counts_among_every_plan_not_only_the_scheduled_ones() {
    // "docs" runs only when started, but the rule naming no plans sends its
    // successes to the check too.
    let rules = notifications(&[("pings", rule(&[BackupSucceeded], "home-check", &[]))]);
    assert_eq!(
        rules.untold_failures(&[plan("home", true), plan("docs", false)]),
        untold(&["home"], true)
    );
}

#[test]
fn a_plan_with_no_schedule_isnt_counted() {
    assert_eq!(
        Notifications::default().untold_failures(&[plan("home", true), plan("docs", false)]),
        untold(&["home"], true)
    );
}

#[test]
fn with_no_scheduled_plan_nothing_is_said() {
    assert_eq!(
        Notifications::default().untold_failures(&[plan("docs", false)]),
        Untold::NoScheduledPlan
    );
    assert_eq!(
        Notifications::default().untold_failures(&[]),
        Untold::NoScheduledPlan
    );
}
