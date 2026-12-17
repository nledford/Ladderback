//! Steps for `features/notifications/untold.feature`: which scheduled plans
//! no notification rule would tell anyone of a failed backup, as the status
//! summary says it through `ReadStatus` over an in-memory configuration of
//! the scenario's own. A webhook's and a check's URLs are variables, files
//! or keyring entries nobody reads: the answer comes from the configuration
//! and the platform's keyring reach alone, which the scenario says (Linux's
//! unless it says otherwise).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use app::fakes::{
    FakeClock, FakeKeyringPlatform, InMemoryConfigStore, InMemoryOperationStore,
    InMemoryScheduleStore,
};
use app::ports::ConfigStore;
use app::status::ReadStatus;
use cucumber::{given, then, when};
use domain::notifications::{
    Channel, ChannelKind, ChannelName, EventKind, Notifications, Rule, RuleName, Untold,
};
use domain::planning::{AgentConfig, AgentSettings, CronExpression, Hooks, Plan, Schedule};
use domain::secrets::{FileRead, KeyringEntry, KeyringReach, SecretRef};
use domain::{PlanId, RepositoryAlias, TimeZone, Timestamp};

use super::Agent;
use super::scheduler_steps::{demo_repository, plan_on};

/// The scenario's plans, channels and rules, and what the summary said.
#[derive(Default)]
pub struct UntoldWorld {
    plans: Vec<Plan>,
    channels: BTreeMap<ChannelName, Channel>,
    rules: BTreeMap<RuleName, Rule>,
    /// When the daemon's service reaches the keyring; Linux's until a step
    /// says otherwise.
    keyring: Option<KeyringReach>,
    said: Option<Untold>,
}

impl UntoldWorld {
    fn plan(&mut self, id: &str, scheduled: bool) {
        let mut plan = plan_on(id, alias());
        if scheduled {
            plan.schedule = Some(Schedule::new(
                CronExpression::parse("0 3 * * *").expect("a cron expression"),
            ));
        }
        self.plans.push(plan);
    }

    /// Adds the rule `name`, sending `event` to the channel `channel` of
    /// `kind` for `plans` (every plan when none), and the channel too.
    fn rule(&mut self, name: &str, event: &str, kind: ChannelKind, channel: &str, plans: &[&str]) {
        let variable = format!("DEMO_{}_URL", channel.to_uppercase().replace('-', "_"));
        self.rule_to(name, event, kind, channel, SecretRef::Env(variable), plans);
    }

    /// Adds the rule `name`, sending `event` to the channel `channel` of
    /// `kind`, whose URL is read from `url`, for `plans` (every plan when
    /// none), and the channel too.
    fn rule_to(
        &mut self,
        name: &str,
        event: &str,
        kind: ChannelKind,
        channel: &str,
        url: SecretRef,
        plans: &[&str],
    ) {
        let channel = ChannelName::parse(channel).expect("the scenario's channel name is valid");
        self.channels.insert(
            channel.clone(),
            Channel::new(kind, url, None).expect("a channel"),
        );
        let events: BTreeSet<EventKind> =
            [EventKind::parse(event).expect("the scenario's event is one")].into();
        let plans = plans.iter().map(|plan| plan_id(plan)).collect();
        let rule = Rule::new(events, channel, plans, None).expect("a rule");
        self.rules.insert(
            RuleName::parse(name).expect("the scenario's rule name is valid"),
            rule,
        );
    }

    fn said(&self) -> &Untold {
        self.said.as_ref().expect("the status summary was read")
    }
}

fn alias() -> RepositoryAlias {
    RepositoryAlias::parse("nas").expect("the scenario's alias is valid")
}

fn plan_id(text: &str) -> PlanId {
    PlanId::parse(text).expect("the scenario's plan ID is valid")
}

#[given(expr = "the plans {string} and {string} run every day")]
fn daily_plans(agent: &mut Agent, first: String, second: String) {
    agent.untold.plan(&first, true);
    agent.untold.plan(&second, true);
}

#[given(expr = "the plan {string} runs every day")]
fn a_daily_plan(agent: &mut Agent, plan: String) {
    agent.untold.plan(&plan, true);
}

#[given(expr = "the plan {string} runs only when someone starts it")]
fn an_unscheduled_plan(agent: &mut Agent, plan: String) {
    agent.untold.plan(&plan, false);
}

#[given("no notification rule")]
fn no_rule(agent: &mut Agent) {
    assert!(
        agent.untold.rules.is_empty(),
        "the scenario has no rule yet"
    );
}

#[given(expr = "the rule {string} sends {string} to a webhook for every plan")]
fn to_a_webhook(agent: &mut Agent, rule: String, event: String) {
    agent
        .untold
        .rule(&rule, &event, ChannelKind::Webhook, "ops", &[]);
}

#[given(expr = "the rule {string} sends {string} to a webhook for {string}")]
fn to_a_webhook_for(agent: &mut Agent, rule: String, event: String, plan: String) {
    agent
        .untold
        .rule(&rule, &event, ChannelKind::Webhook, "ops", &[&plan]);
}

#[given(expr = "the rule {string} sends {string} to the check {string} for every plan")]
fn to_a_check(agent: &mut Agent, rule: String, event: String, check: String) {
    agent
        .untold
        .rule(&rule, &event, ChannelKind::Healthchecks, &check, &[]);
}

#[given(expr = "the rule {string} sends {string} to the check {string} for {string}")]
fn to_a_check_for(agent: &mut Agent, rule: String, event: String, check: String, plan: String) {
    agent
        .untold
        .rule(&rule, &event, ChannelKind::Healthchecks, &check, &[&plan]);
}

#[given(
    expr = "the rule {string} sends {string} to the check {string} for {string}, and {string} the same for {string}"
)]
fn to_a_shared_check(
    agent: &mut Agent,
    first: String,
    event: String,
    check: String,
    plan: String,
    second: String,
    other: String,
) {
    let world = &mut agent.untold;
    world.rule(&first, &event, ChannelKind::Healthchecks, &check, &[&plan]);
    world.rule(
        &second,
        &event,
        ChannelKind::Healthchecks,
        &check,
        &[&other],
    );
}

#[given(
    expr = "the rule {string} sends {string} to the check {string} for {string}, and {string} sends {string} to it"
)]
fn to_a_check_and_more(
    agent: &mut Agent,
    first: String,
    event: String,
    check: String,
    plan: String,
    second: String,
    other: String,
) {
    let world = &mut agent.untold;
    world.rule(&first, &event, ChannelKind::Healthchecks, &check, &[&plan]);
    world.rule(&second, &other, ChannelKind::Healthchecks, &check, &[]);
}

#[given("the daemon runs where the keyring can't be read while you're logged out")]
fn keyring_while_logged_in(agent: &mut Agent) {
    agent.untold.keyring = Some(KeyringReach::WhileLoggedIn);
}

#[given("the daemon runs on macOS, where the keyring can be read whenever the daemon runs")]
fn keyring_whenever_running(agent: &mut Agent) {
    agent.untold.keyring = Some(KeyringReach::WheneverRunning);
}

#[given(
    expr = "the rule {string} sends {string} to the channel {string}, whose URL is in the keyring"
)]
fn to_a_keyring_channel(agent: &mut Agent, rule: String, event: String, channel: String) {
    let entry = KeyringEntry::parse(&format!("ladderback/{channel}"))
        .expect("the scenario's keyring entry is valid");
    agent.untold.rule_to(
        &rule,
        &event,
        ChannelKind::Ntfy,
        &channel,
        SecretRef::Keyring(entry),
        &[],
    );
}

#[given(expr = "the rule {string} sends {string} to the channel {string}, whose URL is in a file")]
fn to_a_file_channel(agent: &mut Agent, rule: String, event: String, channel: String) {
    let url = SecretRef::File {
        path: format!("/home/demo/.config/{channel}-url"),
        read: FileRead::FirstLine,
    };
    agent
        .untold
        .rule_to(&rule, &event, ChannelKind::Ntfy, &channel, url, &[]);
}

#[when("the status summary is read")]
async fn read(agent: &mut Agent) {
    let world = &mut agent.untold;
    let mut repositories = BTreeMap::new();
    repositories.insert(alias(), demo_repository());
    let notifications = Notifications::new(world.channels.clone(), world.rules.clone())
        .expect("the scenario's rules send to its channels");
    let config = AgentConfig::new(
        AgentSettings::default(),
        Hooks::default(),
        repositories,
        world.plans.clone(),
    )
    .and_then(|config| config.with_notifications(notifications))
    .expect("the scenario's configuration is valid");
    let store = InMemoryConfigStore::new();
    store
        .save(&config)
        .await
        .expect("the configuration is kept");
    let read = ReadStatus::new(
        Arc::new(store),
        Arc::new(InMemoryOperationStore::new()),
        Arc::new(InMemoryScheduleStore::new()),
        Arc::new(FakeClock::new(
            Timestamp::from_second(1_800_000_000).expect("a time"),
        )),
        TimeZone::UTC,
        Arc::new(FakeKeyringPlatform::new(
            world.keyring.unwrap_or(KeyringReach::WhileLoggedIn),
        )),
    );
    let status = read.read().await.expect("the summary is read");
    world.said = Some(status.untold_failures);
}

#[then(expr = "a failed backup of {string} is {word}")]
fn told_or_not(agent: &mut Agent, plan: String, standing: String) {
    let plan = plan_id(&plan);
    let untold = match agent.untold.said() {
        Untold::Untold { plans, .. } => plans.contains(&plan),
        Untold::Covered => false,
        Untold::KeyringWhileLoggedOut { plans } => {
            assert!(
                !plans.contains(&plan),
                "the summary says {}'s failure is told only while you're logged in",
                plan.as_str()
            );
            false
        }
        Untold::NoScheduledPlan => panic!("the summary says no plan has a schedule"),
    };
    match standing.as_str() {
        "told" => assert!(
            !untold,
            "the summary says {}'s failure is untold",
            plan.as_str()
        ),
        "untold" => assert!(
            untold,
            "the summary says {}'s failure is told",
            plan.as_str()
        ),
        other => panic!("{other:?} is neither told nor untold"),
    }
}

#[then(
    expr = "the status summary names only {string} as a plan whose failed backup no rule would tell"
)]
fn names_only(agent: &mut Agent, plan: String) {
    assert_eq!(
        agent.untold.said(),
        &Untold::Untold {
            plans: vec![plan_id(&plan)],
            every: true,
        }
    );
}

#[then("the status summary says nothing of failed backups no rule would tell")]
fn says_nothing(agent: &mut Agent) {
    assert_eq!(agent.untold.said(), &Untold::NoScheduledPlan);
}

#[then(expr = "a failed backup of {string} is told only while you're logged in")]
fn told_while_logged_in(agent: &mut Agent, plan: String) {
    assert_eq!(
        agent.untold.said(),
        &Untold::KeyringWhileLoggedOut {
            plans: vec![plan_id(&plan)],
        }
    );
}
