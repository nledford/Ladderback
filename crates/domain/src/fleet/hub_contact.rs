//! A paired machine's own alert of its hub unreachable (technical design
//! §7.2, §11; §16, decision 199): an approved machine that hasn't reached
//! its hub for [`HUB_UNREACHABLE_ALERT_AFTER`] on its monotonic clock tells
//! its own notification rules once, and its return after that alert once.

use crate::execution::wake::ClockSample;
use crate::{SignedDuration, Timestamp};

/// How long an approved machine goes without reaching its hub before it
/// tells its own rules, once, with `hub.unreachable` (decision 199).
pub const HUB_UNREACHABLE_ALERT_AFTER: SignedDuration = SignedDuration::from_mins(15);

/// When the machine last reached its hub as approved, and whether it
/// alerted its hub unreachable since. Kept in memory: a daemon that starts
/// counts nothing until it reaches its hub, since only a heartbeat the hub
/// answers on an approved connection says the hub holds the machine.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HubContact {
    /// The hub's last answer to a heartbeat of the machine approved, on
    /// both of the machine's clocks; none before the first, or once the hub
    /// held the machine pending or refused it.
    reached: Option<ClockSample>,
    /// Whether a rule sent `hub.unreachable` since the hub last answered.
    alerted: bool,
}

impl HubContact {
    /// The hub answered a heartbeat of the machine approved at `now`. When
    /// the machine alerted its hub unreachable, the time it reached it
    /// again, which `hub.reachable` tells, once.
    pub fn reached(&mut self, now: ClockSample) -> Option<Timestamp> {
        self.reached = Some(now);
        std::mem::take(&mut self.alerted).then_some(now.wall)
    }

    /// The hub held the machine pending or refused it, or the machine let
    /// go of its hub on purpose: nothing is counted, and an alert sent is
    /// forgotten, until the hub answers it approved again.
    pub fn forget(&mut self) {
        *self = Self::default();
    }

    /// Since when the hub is unreachable, when `hub.unreachable` is due at
    /// `now`: the machine reached it [`HUB_UNREACHABLE_ALERT_AFTER`] ago or
    /// more on its monotonic clock, and no rule sent the alert since. The
    /// wall-clock time of the last answer, never later than `now` less the
    /// monotonic time since.
    pub fn due(&self, now: ClockSample) -> Option<Timestamp> {
        let reached = self.reached.filter(|_| !self.alerted)?;
        let unreachable_for = now.monotonic - reached.monotonic;
        (unreachable_for >= HUB_UNREACHABLE_ALERT_AFTER).then(|| {
            now.wall
                .checked_sub(unreachable_for)
                .map_or(reached.wall, |latest| reached.wall.min(latest))
        })
    }

    /// A rule sent `hub.unreachable`: it isn't due again until the hub
    /// answered.
    pub fn alerted(&mut self) {
        self.alerted = true;
    }

    /// How long after `now` `hub.unreachable` falls due, when it is still
    /// to come. An alert is sent only once due, so one sent never is.
    pub fn until_due(&self, now: ClockSample) -> Option<SignedDuration> {
        let reached = self.reached?;
        let left = HUB_UNREACHABLE_ALERT_AFTER - (now.monotonic - reached.monotonic);
        left.is_positive().then_some(left)
    }
}

#[cfg(test)]
mod tests;
