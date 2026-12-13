//! Which scheduled plans no notification rule would tell anyone of a failed
//! backup (technical design §11; #1730). A pure rule over the configuration:
//! no secret is read and no channel is asked, so the answer says what the
//! rules are set to tell, not whether a channel works.

#[cfg(test)]
mod tests;

use super::{ChannelKind, ChannelName, EventKind, Notifications, Ping, Rule};
use crate::PlanId;
use crate::planning::Plan;

/// Whether a failed backup of each scheduled plan would be told. A plan
/// without a schedule runs only when someone starts it, who sees how it
/// ends, so it isn't counted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Untold {
    /// No plan has a schedule: there is nothing to say.
    NoScheduledPlan,
    /// A failed backup of every scheduled plan would be told.
    Covered,
    /// No rule would tell of a failed backup of `plans`, in the order the
    /// configuration writes them; `every` when they are all the scheduled
    /// plans and no rule sends `backup.failed` for any plan, so that no
    /// rule tells of a failed backup at all.
    Untold { plans: Vec<PlanId>, every: bool },
}

impl Notifications {
    /// Which of `plans`, the configuration's every plan, have a schedule and
    /// a failed backup no rule would tell anyone of. A plan's failure is
    /// told when a rule sends `backup.failed` for it, or when a healthchecks
    /// check goes down for it alone: the check is sent the plan's successes,
    /// and nothing but the plan's successes, so a failure leaves it silent
    /// and the check reports the missing ping.
    pub fn untold_failures(&self, plans: &[Plan]) -> Untold {
        let only = match plans {
            [plan] => Some(&plan.id),
            _ => None,
        };
        let mut scheduled = 0_usize;
        let mut untold = Vec::new();
        for plan in plans.iter().filter(|plan| plan.schedule.is_some()) {
            scheduled += 1;
            if !self.tells_failure_of(&plan.id, only) {
                untold.push(plan.id.clone());
            }
        }
        if scheduled == 0 {
            Untold::NoScheduledPlan
        } else if untold.is_empty() {
            Untold::Covered
        } else {
            // The general sentence says no rule tells of a failed backup,
            // so it is said only when no rule sends `backup.failed` at all.
            let every = untold.len() == scheduled
                && !self
                    .rules
                    .values()
                    .any(|rule| rule.events().contains(&EventKind::BackupFailed));
            Untold::Untold {
                plans: untold,
                every,
            }
        }
    }

    /// Whether a failed backup of `plan` is told: a rule sends
    /// `backup.failed` for it, or a healthchecks check goes down for it
    /// alone. `only` is the configuration's plan when it has one alone.
    fn tells_failure_of(&self, plan: &PlanId, only: Option<&PlanId>) -> bool {
        self.rules
            .values()
            .any(|rule| rule.events().contains(&EventKind::BackupFailed) && is_for(rule, plan))
            || self
                .channels
                .iter()
                .filter(|(_, channel)| channel.kind() == ChannelKind::Healthchecks)
                .any(|(name, _)| self.checks_alone(name, plan, only))
    }

    /// Whether the check `channel` hears `plan`'s successes and nothing
    /// else's: a rule sends it a success of `plan`, and every rule that
    /// sends it a success can send only `plan`'s. A rule naming no plans
    /// sends every plan's successes and every plan-less success it names, so
    /// it counts only when `plan` is the configuration's `only` plan and it
    /// names no plan-less success.
    fn checks_alone(&self, channel: &ChannelName, plan: &PlanId, only: Option<&PlanId>) -> bool {
        let mut heard = false;
        for rule in self.rules.values().filter(|rule| rule.channel() == channel) {
            let successes = rule
                .events()
                .iter()
                .filter(|event| event.ping() == Ping::Success);
            let (mut of_a_plan, mut plan_less) = (false, false);
            for event in successes {
                if is_a_plans(*event) {
                    of_a_plan = true;
                } else {
                    plan_less = true;
                }
            }
            let alone = if rule.plans().is_empty() {
                if !of_a_plan && !plan_less {
                    continue;
                }
                !plan_less && only == Some(plan)
            } else {
                // A plan-less event is sent only by a rule naming no plans.
                if !of_a_plan {
                    continue;
                }
                rule.plans().len() == 1 && rule.plans().contains(plan)
            };
            if !alone {
                return false;
            }
            heard = true;
        }
        heard
    }
}

/// Whether `rule` sends its events for `plan`: it names no plans, or names
/// `plan`.
fn is_for(rule: &Rule, plan: &PlanId) -> bool {
    rule.plans().is_empty() || rule.plans().contains(plan)
}

/// Whether `event`, a success, is a plan's: a backup's ending. The other
/// successes (`machine.online`, `hub.reachable`,
/// `hub.recovery_kit_confirmed`) are the machine's.
fn is_a_plans(event: EventKind) -> bool {
    matches!(event, EventKind::BackupSucceeded | EventKind::BackupWarning)
}
