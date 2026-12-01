//! The scheduler's pulse (technical design §5, §7.2; §16, decision 196;
//! #1720). The scheduler marks each pass of its loop on the monotonic
//! clock, and passes at least every [`WAKE_CHECK_EVERY`]. A pulse with no
//! pass for [`PULSE_GRACE`] past the pass that was due is stale, as is one
//! before the scheduler's first pass. A daemon whose pulse is stale holds
//! no connection to its hub, so the hub shows it offline and alerts it
//! (decision 168), and on Linux it stops feeding systemd's watchdog, which
//! restarts it. Monotonic time stands still while the machine sleeps, so a
//! sleep never makes the pulse stale.

use super::wake::WAKE_CHECK_EVERY;
use crate::SignedDuration;

/// How long past its due pass the scheduler may go without passing before
/// its pulse is stale: longer than the 2 minutes a catch-up after a wake
/// waits for the network within one pass.
pub const PULSE_GRACE: SignedDuration = SignedDuration::from_mins(5);

/// When the scheduler last passed, on the monotonic clock; none before its
/// first pass.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SchedulerPulse {
    last: Option<SignedDuration>,
}

impl SchedulerPulse {
    /// The scheduler passed at `at`, on the monotonic clock.
    pub fn passed(&mut self, at: SignedDuration) {
        self.last = Some(at);
    }

    /// Whether the pulse is stale at `now`, on the monotonic clock: the
    /// scheduler hasn't passed yet, or last passed more than
    /// [`WAKE_CHECK_EVERY`] and [`PULSE_GRACE`] before.
    pub fn stale_at(&self, now: SignedDuration) -> bool {
        self.last.is_none_or(|last| {
            now.saturating_sub(last) > WAKE_CHECK_EVERY.saturating_add(PULSE_GRACE)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn secs(seconds: i64) -> SignedDuration {
        SignedDuration::from_secs(seconds)
    }

    #[test]
    fn a_scheduler_that_never_passed_is_stale() {
        assert!(SchedulerPulse::default().stale_at(secs(0)));
    }

    #[test]
    fn a_pulse_stays_fresh_5_minutes_past_its_due_pass() {
        let mut pulse = SchedulerPulse::default();
        pulse.passed(secs(100));
        assert!(!pulse.stale_at(secs(100)));
        assert!(!pulse.stale_at(secs(100 + 330)));
        assert!(pulse.stale_at(secs(100 + 331)));
    }

    #[test]
    fn each_pass_starts_the_count_again() {
        let mut pulse = SchedulerPulse::default();
        pulse.passed(secs(0));
        pulse.passed(secs(300));
        assert!(!pulse.stale_at(secs(630)));
        assert!(pulse.stale_at(secs(631)));
    }
}
