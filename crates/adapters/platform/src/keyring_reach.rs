//! When a service of this machine can read the system keyring (decision
//! 225, points 4 and 11; operations §12): on macOS, whenever it runs, as a
//! launchd agent runs only while its person is logged in; everywhere else
//! only while they are, since a systemd user service of a person who lingers
//! starts at boot and the Secret Service only with their desktop session,
//! and a container or a `serve` started by hand may have no session at all.

use app::ports::KeyringPlatform;
use domain::secrets::KeyringReach;

/// The keyring's reach on one operating system, named as
/// `std::env::consts::OS` names it.
pub struct OsKeyringReach {
    macos: bool,
}

impl OsKeyringReach {
    /// The reach on the system `os` names: `macos` reaches it whenever the
    /// service runs; any other only while its person is logged in.
    pub fn on(os: &str) -> Self {
        Self {
            macos: os == "macos",
        }
    }

    /// The reach on the system this program runs on.
    pub fn system() -> Self {
        Self::on(std::env::consts::OS)
    }
}

impl KeyringPlatform for OsKeyringReach {
    fn reach(&self) -> KeyringReach {
        let _ = self.macos;
        todo!("the keyring's reach on this system")
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use app::contract;
    use app::contract::keyring_reach::KeyringReachHarness;

    use super::*;

    struct Systems;

    impl KeyringReachHarness for Systems {
        fn on_macos(&self) -> Arc<dyn KeyringPlatform> {
            Arc::new(OsKeyringReach::on("macos"))
        }

        fn on_linux(&self) -> Arc<dyn KeyringPlatform> {
            Arc::new(OsKeyringReach::on("linux"))
        }

        fn elsewhere(&self) -> Arc<dyn KeyringPlatform> {
            Arc::new(OsKeyringReach::on("freebsd"))
        }
    }

    #[test]
    fn the_os_keyring_reach_meets_the_keyring_reach_contract() {
        contract::keyring_reach::run(&Systems);
    }

    /// The daemon judges by the system it was built for, which CI runs on
    /// Linux and macOS both.
    #[test]
    fn this_system_is_judged_by_its_own_name() {
        let expected = if cfg!(target_os = "macos") {
            KeyringReach::WheneverRunning
        } else {
            KeyringReach::WhileLoggedIn
        };
        assert_eq!(OsKeyringReach::system().reach(), expected);
    }
}
