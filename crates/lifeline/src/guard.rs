//! The guard itself: what `ladderback guard --v1 --starter <pid> --grace-ms
//! <n>` runs. It refuses to run (exit 2, signaling nothing) unless its
//! arguments are exactly those and it leads its own process group, so a
//! stray run can't reach its caller's group. Then it outlives every signal
//! its group is sent but SIGKILL, checks that its parent is the starter,
//! says it is ready, and watches: the release byte on the lifeline (its
//! stdin) ends it with 0; anything else on it, its end, or a parent that is
//! no longer the starter stops its group. It logs nothing: once its starter
//! is gone, nobody is left to read it.

use std::ffi::OsString;
#[cfg(unix)]
use std::time::Duration;

/// What it exits with when its arguments or its group are not a guard's.
const REFUSED: u8 = 2;

/// The most grace a guard takes between its group's SIGTERM and SIGKILL.
const MOST_GRACE_MS: u64 = 60_000;

/// Runs the guard on `arguments` (those after `guard`), and returns what it
/// exits with: 0 once released, 2 when it won't run. When it stops
/// its group it ends with it, by SIGKILL.
pub fn run(arguments: impl IntoIterator<Item = OsString>) -> u8 {
    let Some((starter, grace_ms)) = parse(arguments) else {
        return REFUSED;
    };
    #[cfg(unix)]
    return unix::watch(starter, Duration::from_millis(grace_ms));
    #[cfg(not(unix))]
    {
        let _ = (starter, grace_ms);
        REFUSED
    }
}

/// The starter's process ID and the grace in milliseconds, from exactly
/// `--v1 --starter <pid> --grace-ms <n>`, the grace at most
/// [`MOST_GRACE_MS`].
fn parse(arguments: impl IntoIterator<Item = OsString>) -> Option<(u32, u64)> {
    // One more than a guard's, so a longer list is refused unread.
    let arguments: Vec<OsString> = arguments.into_iter().take(6).collect();
    let [version, starter_flag, starter, grace_flag, grace] = arguments.as_slice() else {
        return None;
    };
    if version != "--v1" || starter_flag != "--starter" || grace_flag != "--grace-ms" {
        return None;
    }
    let starter = starter.to_str()?.parse().ok()?;
    let grace = grace
        .to_str()?
        .parse()
        .ok()
        .filter(|grace| *grace <= MOST_GRACE_MS)?;
    Some((starter, grace))
}

#[cfg(unix)]
mod unix {
    use std::io::{self, Read, Write};
    use std::os::fd::{AsFd, OwnedFd};
    use std::os::unix::process::parent_id;
    use std::sync::atomic::AtomicBool;
    use std::sync::mpsc::{RecvTimeoutError, channel};
    use std::thread;
    use std::time::Duration;

    use nix::sys::signal::{Signal, killpg};
    use nix::unistd::{getpgrp, getpid};

    use super::REFUSED;
    use crate::{READY, RELEASE};

    /// How often the guard checks that its parent is still the starter.
    const PARENT_CHECK: Duration = Duration::from_millis(250);

    /// What it exits with once released.
    const RELEASED: u8 = 0;

    /// What it exits with if its group's SIGKILL somehow left it running.
    const STOPPED: u8 = 1;

    /// Set by the signals the guard outlives; never read: what matters is
    /// that they no longer end it.
    static SIGNALED: AtomicBool = AtomicBool::new(false);

    /// Watches for `starter` to go, and stops its group with `grace` when
    /// it has.
    pub(super) fn watch(starter: u32, grace: Duration) -> u8 {
        if getpgrp() != getpid() {
            return REFUSED;
        }
        // A name without "ladderback" in it, so `pkill ladderback` and
        // `killall ladderback`, which match the daemon by its name, leave
        // the guard to stop what the daemon started. Only Linux lets a
        // process name itself; macOS takes the name from the executable.
        #[cfg(target_os = "linux")]
        let _ = nix::sys::prctl::set_name(c"lb-lifeline");
        for signal in [
            signal_hook::consts::SIGTERM,
            signal_hook::consts::SIGINT,
            signal_hook::consts::SIGHUP,
            signal_hook::consts::SIGQUIT,
        ] {
            if signal_hook::flag::register(signal, &SIGNALED).is_err() {
                return REFUSED;
            }
        }
        let (said, heard) = channel();
        let reading = thread::Builder::new()
            .name("lifeline".to_owned())
            .spawn(move || {
                let mut byte = [0];
                let read = io::stdin().read(&mut byte);
                let _ = said.send(read.ok().filter(|read| *read == 1).map(|_| byte));
            });
        if reading.is_err() {
            return REFUSED;
        }
        // Its stderr goes to `/dev/null` before it says it is ready, and
        // the ready line goes through a copy it then lets go of, so once
        // it has said it, nothing of it holds the starter's pipe open. One
        // that can't refuses, before it has said a word.
        let Some(ready) = off_stderr() else {
            return REFUSED;
        };
        if parent_id() != starter {
            return stop(grace);
        }
        // All it says.
        if std::fs::File::from(ready).write_all(READY).is_err() {
            return stop(grace);
        }
        loop {
            match heard.recv_timeout(PARENT_CHECK) {
                Ok(Some([RELEASE])) => return RELEASED,
                Ok(_) | Err(RecvTimeoutError::Disconnected) => return stop(grace),
                Err(RecvTimeoutError::Timeout) => {
                    if parent_id() != starter {
                        return stop(grace);
                    }
                }
            }
        }
    }

    /// Points stderr at `/dev/null` and returns what it was: `None` if
    /// either can't be done.
    fn off_stderr() -> Option<OwnedFd> {
        let null = std::fs::File::options()
            .write(true)
            .open("/dev/null")
            .ok()?;
        let stderr = io::stderr().as_fd().try_clone_to_owned().ok()?;
        nix::unistd::dup2_stderr(null).ok()?;
        Some(stderr)
    }

    /// The first signal a stop sends its group: SIGTERM when it has a
    /// grace to act on it, SIGKILL at once when it has none.
    pub(super) fn first_signal(grace: Duration) -> Signal {
        if grace.is_zero() {
            Signal::SIGKILL
        } else {
            Signal::SIGTERM
        }
    }

    /// Stops the guard's group, itself included: SIGTERM, which the guard
    /// outlives, then SIGKILL once `grace` has passed; with no grace,
    /// SIGKILL alone.
    fn stop(grace: Duration) -> u8 {
        let group = getpid();
        let _ = killpg(group, first_signal(grace));
        thread::sleep(grace);
        let _ = killpg(group, Signal::SIGKILL);
        STOPPED
    }
}

#[cfg(test)]
#[cfg(unix)]
mod tests {
    use std::time::Duration;

    use nix::sys::signal::Signal;

    use super::unix::first_signal;

    /// With a grace, the group is warned with SIGTERM first; with none, it
    /// is killed at once, with no SIGTERM it would have no time to act on.
    #[test]
    fn only_a_grace_gives_the_group_a_sigterm_first() {
        assert_eq!(first_signal(Duration::from_millis(1)), Signal::SIGTERM);
        assert_eq!(first_signal(Duration::ZERO), Signal::SIGKILL);
    }
}
