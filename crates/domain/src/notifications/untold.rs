//! Which scheduled plans no notification rule would tell anyone of a failed
//! backup (technical design §11; #1730). A pure rule over the configuration:
//! no secret is read and no channel is asked, so the answer says what the
//! rules are set to tell, not whether a channel works.

#[cfg(test)]
mod tests;

use super::Notifications;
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
    /// plans.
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
        let _ = plans;
        todo!()
    }
}
