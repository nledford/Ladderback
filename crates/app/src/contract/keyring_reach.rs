use std::sync::Arc;

use crate::ports::KeyringPlatform;

/// Sets up the platform a keyring is reached on. Which answer a system
/// gives is the adapter's own table, tested beside it; the port promises a
/// caller only that the answer is a fact of the system, the same however
/// often it is asked.
pub trait KeyringReachHarness: Send + Sync {
    /// A platform as the daemon would be handed it.
    fn platform(&self) -> Arc<dyn KeyringPlatform>;
}

pub fn run(harness: &dyn KeyringReachHarness) {
    the_reach_is_the_same_however_often_it_is_asked(harness);
}

fn the_reach_is_the_same_however_often_it_is_asked(harness: &dyn KeyringReachHarness) {
    let platform = harness.platform();
    let first = platform.reach();
    for _ in 0..3 {
        assert_eq!(platform.reach(), first, "the reach changed between calls");
    }
}
