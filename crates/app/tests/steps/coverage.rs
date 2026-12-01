//! Steps for `features/fleet/machine_coverage.feature`: whether a machine
//! is covered, the rule decision 198 sets (#1880). Each plan becomes
//! overdue when its schedule says, counted from its last good backup or,
//! before one, from when it was first scheduled, as its machine works it
//! out; the rule then reads the machine at the instant a step names, in
//! UTC.

use cucumber::{given, then, when};
use domain::fleet::{
    Attention, CoveredMachine, CoveredPlan, LastRunOutcome, PlanCadence, coverage,
};
use domain::planning::{CronExpression, Interval, Schedule};
use domain::{PlanId, SignedDuration, TimeZone, Timestamp};

use super::Agent;

/// The machine the scenario describes, and the instant it is read at.
#[derive(Default)]
pub(super) struct CoverageWorld {
    approved_at: Option<Timestamp>,
    offline: bool,
    plans: Option<Vec<Plan>>,
    now: Option<Timestamp>,
}

struct Plan {
    id: PlanId,
    schedule: Option<(Schedule, Timestamp)>,
    next_run: Option<Timestamp>,
    last: Option<LastRunOutcome>,
    last_success: Option<Timestamp>,
}

fn at(text: &str) -> Timestamp {
    text.parse().unwrap()
}

fn plan<'a>(agent: &'a mut Agent, name: &str) -> &'a mut Plan {
    let id = PlanId::parse(name).unwrap();
    let plans = agent.coverage.plans.get_or_insert_with(Vec::new);
    if !plans.iter().any(|plan| plan.id == id) {
        plans.push(Plan {
            id: id.clone(),
            schedule: None,
            next_run: None,
            last: None,
            last_success: None,
        });
    }
    plans
        .iter_mut()
        .find(|plan| plan.id == id)
        .expect("the plan was just added")
}

#[given(expr = "a machine approved at {string}")]
fn approved(agent: &mut Agent, when: String) {
    agent.coverage.approved_at = Some(at(&when));
}

#[given("the machine is offline")]
fn offline(agent: &mut Agent) {
    agent.coverage.offline = true;
}

#[given("the machine reported no plans")]
fn no_plans(agent: &mut Agent) {
    agent.coverage.plans = Some(Vec::new());
}

#[given(expr = "the machine's plan {string} has no schedule")]
fn unscheduled(agent: &mut Agent, name: String) {
    plan(agent, &name);
}

#[given(
    regex = r#"^the machine's plan "([^"]+)" runs (daily at 02:00|every hour), first scheduled at "([^"]+)"$"#
)]
fn scheduled(agent: &mut Agent, name: String, cadence: String, since: String) {
    let schedule = if cadence == "every hour" {
        Schedule::new(Interval::new(SignedDuration::from_hours(1)).unwrap())
    } else {
        Schedule::new(CronExpression::parse("0 2 * * *").unwrap())
    };
    plan(agent, &name).schedule = Some((schedule, at(&since)));
}

#[given(expr = "the machine's plan {string} tells only its next run, at {string}")]
fn next_run_only(agent: &mut Agent, name: String, next_run: String) {
    plan(agent, &name).next_run = Some(at(&next_run));
}

#[given(expr = "the machine's plan {string} last backed up successfully at {string}")]
fn backed_up(agent: &mut Agent, name: String, when: String) {
    let plan = plan(agent, &name);
    plan.last = Some(LastRunOutcome::Succeeded);
    plan.last_success = Some(at(&when));
}

#[given(expr = "the machine's plan {string} is running")]
fn running(agent: &mut Agent, name: String) {
    plan(agent, &name).last = Some(LastRunOutcome::Running);
}

#[given(expr = "the machine's plan {string} last failed")]
fn failed(agent: &mut Agent, name: String) {
    plan(agent, &name).last = Some(LastRunOutcome::Failed);
}

#[when(expr = "the run of the machine's plan {string} ends canceled")]
fn canceled(agent: &mut Agent, name: String) {
    plan(agent, &name).last = Some(LastRunOutcome::Canceled);
}

#[when(expr = "it is {string}")]
fn it_is(agent: &mut Agent, now: String) {
    agent.coverage.now = Some(at(&now));
}

/// The rule's answer for the machine at the scenario's instant.
fn answer(agent: &Agent) -> domain::fleet::Coverage {
    let world = &agent.coverage;
    let plans: Option<Vec<CoveredPlan>> = world.plans.as_ref().map(|plans| {
        plans
            .iter()
            .map(|plan| CoveredPlan {
                plan: plan.id.clone(),
                cadence: match (&plan.schedule, plan.next_run) {
                    (_, Some(next_run)) => PlanCadence::Planned { next_run },
                    (Some((schedule, since)), None) => PlanCadence::Scheduled {
                        overdue_at: schedule
                            .overdue_at(&TimeZone::UTC, plan.last_success.unwrap_or(*since)),
                    },
                    (None, None) => PlanCadence::Unscheduled,
                },
                last: plan.last,
                last_success: plan.last_success,
            })
            .collect()
    });
    coverage(
        &CoveredMachine {
            approved_at: world.approved_at,
            online: !world.offline,
            plans: plans.as_deref(),
            skips: &[],
        },
        world.now.expect("a step names the instant"),
    )
}

fn plan_id(name: &str) -> PlanId {
    PlanId::parse(name).unwrap()
}

#[then("the machine needs no attention")]
fn no_attention(agent: &mut Agent) {
    assert_eq!(answer(agent).attention, None);
}

#[then(
    regex = r#"^the machine needs attention because the plan "([^"]+)" has no backup yet(, and none of its plans runs on a schedule)?$"#
)]
fn no_backup_yet(agent: &mut Agent, name: String, unscheduled: String) {
    assert_eq!(
        answer(agent).attention,
        Some(Attention::NoBackupYet {
            plan: plan_id(&name),
            scheduled: unscheduled.is_empty(),
        })
    );
}

#[then(
    regex = r#"^the machine needs attention because the plan "([^"]+)" is overdue, last backed up at "([^"]+)"(, and none of its plans runs on a schedule)?$"#
)]
fn overdue(agent: &mut Agent, name: String, last_success: String, unscheduled: String) {
    assert_eq!(
        answer(agent).attention,
        Some(Attention::Overdue {
            plan: plan_id(&name),
            last_success: at(&last_success),
            scheduled: unscheduled.is_empty(),
        })
    );
}

#[then(expr = "the machine needs attention because the last run of the plan {string} failed")]
fn failed_run(agent: &mut Agent, name: String) {
    assert_eq!(
        answer(agent).attention,
        Some(Attention::Failed {
            plan: plan_id(&name)
        })
    );
}

#[then(
    expr = "the machine needs attention because the plan {string} is past its run due at {string}"
)]
fn past_due(agent: &mut Agent, name: String, due: String) {
    assert_eq!(
        answer(agent).attention,
        Some(Attention::PastDue {
            plan: plan_id(&name),
            due: at(&due),
        })
    );
}

#[then("the machine needs attention because it hasn't reported its plans since it was approved")]
fn not_reported(agent: &mut Agent) {
    assert_eq!(answer(agent).attention, Some(Attention::NotReported));
}

#[then("the machine needs attention because it has no plans")]
fn has_no_plans(agent: &mut Agent) {
    assert_eq!(answer(agent).attention, Some(Attention::NoPlans));
}

#[then(expr = "the machine's last good backup is none yet, for the plan {string}")]
fn none_yet(agent: &mut Agent, name: String) {
    let last = answer(agent).last_good_backup.expect("a last good backup");
    assert_eq!((last.plan, last.at), (plan_id(&name), None));
}

#[then(expr = "the machine's last good backup is at {string}, from the plan {string} alone")]
fn last_good_backup(agent: &mut Agent, when: String, name: String) {
    let last = answer(agent).last_good_backup.expect("a last good backup");
    assert_eq!(
        (last.plan, last.at, last.named),
        (plan_id(&name), Some(at(&when)), false)
    );
}

#[then(expr = "the answer is read again at {string}")]
fn read_again(agent: &mut Agent, when: String) {
    assert_eq!(answer(agent).review_at, Some(at(&when)));
}
