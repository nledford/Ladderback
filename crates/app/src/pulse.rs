//! The scheduler's pulse, shared by the scheduler that marks each of its
//! passes and what reads it: the sync loop, which holds no connection to
//! its hub while the pulse is stale, and on Linux the feed of systemd's
//! watchdog (technical design §5, §7.2; §16, decision 196; #1720). Kept in
//! memory only: a daemon that starts again starts with a pulse its
//! scheduler hasn't marked yet.

use std::sync::{Arc, Mutex, PoisonError};

use domain::execution::pulse::SchedulerPulse;

use crate::ports::Clock;

/// The scheduler's pulse, read and marked on `clock`'s monotonic time.
pub struct Pulse {
    clock: Arc<dyn Clock>,
    pulse: Mutex<SchedulerPulse>,
}

impl Pulse {
    /// A pulse the scheduler hasn't marked yet, which is stale until it
    /// does.
    pub fn new(clock: Arc<dyn Clock>) -> Self {
        Self {
            clock,
            pulse: Mutex::new(SchedulerPulse::default()),
        }
    }

    /// The scheduler passed now.
    pub fn passed(&self) {
        let now = self.clock.monotonic();
        self.pulse
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .passed(now);
    }

    /// Whether the scheduler hasn't passed for too long, or hasn't passed
    /// yet ([`SchedulerPulse::stale_at`]).
    pub fn stale(&self) -> bool {
        let now = self.clock.monotonic();
        self.pulse
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .stale_at(now)
    }
}
