//! Steps for `features/notifications/untold.feature`: which scheduled plans
//! no notification rule would tell anyone of a failed backup, as the status
//! summary says it through `ReadStatus` over an in-memory configuration of
//! the scenario's own. A webhook's and a check's URLs are variables nobody
//! reads: the answer comes from the configuration alone.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use app::fakes::{FakeClock, InMemoryConfigStore, InMemoryOperationStore, InMemoryScheduleStore};
use app::ports::ConfigStore;
use app::status::ReadStatus;
use cucumber::{given, then, when};
use domain::notifications::{
    Channel, ChannelKind, ChannelName, EventKind, Notifications, Rule, RuleName, Untold,
};
use domain::planning::{AgentConfig, AgentSettings, CronExpression, Hooks, Plan, Schedule};
use domain::secrets::SecretRef;
use domain::{PlanId, RepositoryAlias, TimeZone, Timestamp};

use super::Agent;
use super::scheduler_steps::{demo_repository, plan_on};

/// The scenario's plans, channels and rules, and what the summary said.
#[derive(Default)]
pub struct UntoldWorld {
    plans: Vec<Plan>,
    channels: BTreeMap<ChannelName, Channel>,
    rules: BTreeMap<RuleName, Rule>,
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
        let channel = ChannelName::parse(channel).expect("the scenario's channel name is valid");
        let variable = format!(
            "DEMO_{}_URL",
            channel.as_str().to_uppercase().replace('-', "_")
        );
        self.channels.insert(
            channel.clone(),
            Channel::new(kind, SecretRef::Env(variable), None).expect("a channel"),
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
