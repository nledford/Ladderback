//! The reaper: one thread per process, started with the first guard it is
//! given, that reaps the guards handed to it, so that letting go of one
//! never waits for it. It looks at each every [`POLL`] rather than waiting
//! for one, so a guard stuck where even SIGKILL waits (a hung mount) keeps
//! no other from being reaped; with none left to reap, it waits for the
//! next.

use std::process::Child;
use std::sync::LazyLock;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread;
use std::time::Duration;

/// How often the reaper looks whether a guard it holds has ended.
const POLL: Duration = Duration::from_millis(100);

/// Where guards go to be reaped: `None` if the reaper's thread could not
/// start, and then a guard let go stays a zombie until this process ends.
static REAPER: LazyLock<Option<Sender<Child>>> = LazyLock::new(start);

/// Hands `guard` to the reaper.
pub(crate) fn reap(guard: Child) {
    if let Some(reaper) = REAPER.as_ref() {
        let _ = reaper.send(guard);
    }
}

/// Starts the reaper's thread.
fn start() -> Option<Sender<Child>> {
    let (send, received) = channel();
    thread::Builder::new()
        .name("lifeline-reaper".to_owned())
        .spawn(move || run(&received))
        .ok()
        .map(|_| send)
}

/// Reaps what it is given, for as long as anything can give it more.
fn run(received: &Receiver<Child>) {
    let mut pending: Vec<Child> = Vec::new();
    loop {
        let next = if pending.is_empty() {
            received.recv().map_err(|_| RecvTimeoutError::Disconnected)
        } else {
            received.recv_timeout(POLL)
        };
        match next {
            Ok(guard) => pending.push(guard),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        // An error reading its status leaves nothing to wait for.
        pending.retain_mut(|guard| matches!(guard.try_wait(), Ok(None)));
    }
}
