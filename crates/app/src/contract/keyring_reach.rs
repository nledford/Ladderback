use std::sync::Arc;

use domain::secrets::KeyringReach;

use crate::ports::KeyringPlatform;

/// Sets up the platform a keyring is reached on: a fake told the answer,
/// or the real adapter told which system it runs on.
pub trait KeyringReachHarness: Send + Sync {
    /// macOS, whose launchd agent runs only while its person is logged in.
    fn on_macos(&self) -> Arc<dyn KeyringPlatform>;
    /// Linux, whose systemd user service may run from boot.
    fn on_linux(&self) -> Arc<dyn KeyringPlatform>;
    /// A system Ladderback has no service manager for, such as FreeBSD.
    fn elsewhere(&self) -> Arc<dyn KeyringPlatform>;
}

pub fn run(harness: &dyn KeyringReachHarness) {
    on_macos_the_keyring_is_reached_whenever_the_service_runs(harness);
    on_linux_the_keyring_is_reached_only_while_logged_in(harness);
    elsewhere_the_keyring_is_reached_only_while_logged_in(harness);
}

fn on_macos_the_keyring_is_reached_whenever_the_service_runs(harness: &dyn KeyringReachHarness) {
    assert_eq!(harness.on_macos().reach(), KeyringReach::WheneverRunning);
}

fn on_linux_the_keyring_is_reached_only_while_logged_in(harness: &dyn KeyringReachHarness) {
    assert_eq!(harness.on_linux().reach(), KeyringReach::WhileLoggedIn);
}

fn elsewhere_the_keyring_is_reached_only_while_logged_in(harness: &dyn KeyringReachHarness) {
    assert_eq!(
        harness.elsewhere().reach(),
        KeyringReach::WhileLoggedIn,
        "a system nobody vouched for is judged the cautious way"
    );
}
