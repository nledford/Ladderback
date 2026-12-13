//! A guard per child process: a child whose life must not outlast what
//! started it (a retention read's `rclone`) starts in a process group its
//! guard leads, and the guard stops that group once the starter is gone,
//! however it went (§16, decision 221; #2042).
//!
//! The guard is `ladderback guard --v1 --starter <pid> --grace-ms <n>`,
//! re-executed as a worker is, with an empty environment ([`guard`] is what
//! it runs). It leads a new process group G, holds the read end of a pipe
//! whose write end only the starter keeps (the lifeline), and says it is
//! ready on its stderr. The child is still the starter's own child, started
//! into G, so its pipes, status and start errors are what they were.
//!
//! The guard stops G (SIGTERM, then SIGKILL once the grace has passed) when
//! the lifeline ends or carries anything but the release byte, or when its
//! parent is no longer the starter, which it checks every 250 ms: a start
//! forked meanwhile holds a copy of every descriptor until its `exec`, the
//! lifeline's write end included, so the end of the pipe alone can't tell
//! that the starter died (decision 58). The release byte lets it exit and
//! signal nothing.
//!
//! The starter signals G while it holds the guard unreaped: the guard's
//! process ID names G, and even its zombie keeps that ID from being reused.
//! A [`Guarded`] dropped kills G and hands the guard to a reaper thread, so
//! a drop never waits for it.

#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unimplemented,
    clippy::todo,
    clippy::unreachable
)]

pub mod guard;
#[cfg(unix)]
mod reaper;

use std::ffi::OsString;
use std::path::PathBuf;

/// The line a guard writes on its stderr once it is ready to watch: its
/// signal handling is set, and its parent was the starter.
const READY: &[u8] = b"ladderback-guard v1 ready\n";

/// The byte the starter writes on the lifeline to let the guard go.
const RELEASE: u8 = b'R';

/// What starts a guard: the program and the arguments before `--v1`. The
/// composition's is this program, `ladderback guard`.
#[derive(Clone, Debug)]
pub struct Guard {
    program: PathBuf,
    arguments: Vec<OsString>,
}

impl Guard {
    /// The guard `program` runs, given `arguments` first.
    pub fn new(
        program: impl Into<PathBuf>,
        arguments: impl IntoIterator<Item = impl Into<OsString>>,
    ) -> Self {
        Self {
            program: program.into(),
            arguments: arguments.into_iter().map(Into::into).collect(),
        }
    }
}

#[cfg(unix)]
pub use unix::{Guarded, Starting};

#[cfg(unix)]
mod unix {
    use std::io::{self, Read, Write};
    use std::os::fd::AsFd;
    use std::process::{Child, ChildStderr, ChildStdin, Command, Stdio};
    use std::time::{Duration, Instant};

    use nix::poll::{PollFd, PollFlags, PollTimeout, poll};
    use nix::sys::signal::{Signal, killpg};
    use nix::unistd::Pid;
    use spawn_gate::Held;

    use super::{Guard, READY, RELEASE, reaper};

    impl Guard {
        /// Starts a guard, as the leader of a process group of its own,
        /// whose group gets `grace` between its SIGTERM and its SIGKILL. It
        /// starts within the gate the caller holds, so its lifeline is
        /// close-on-exec before any other start can inherit it (decision
        /// 58). Wait for it to be ready with [`Starting::ready`], outside
        /// the gate.
        ///
        /// # Errors
        ///
        /// The guard could not start.
        pub fn spawn(&self, held: &Held<'_>, grace: Duration) -> io::Result<Starting> {
            let _ = held;
            let mut command = Command::new(&self.program);
            let _ = command
                .args(&self.arguments)
                .arg("--v1")
                .arg("--starter")
                .arg(std::process::id().to_string())
                .arg("--grace-ms")
                .arg(grace.as_millis().to_string())
                .env_clear()
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::piped());
            std::os::unix::process::CommandExt::process_group(&mut command, 0);
            let mut guard = command.spawn()?;
            let (lifeline, ready) = (guard.stdin.take(), guard.stderr.take());
            let guarded = Guarded {
                group: guard.id(),
                guard: Some(guard),
                lifeline,
            };
            match ready {
                Some(ready) => Ok(Starting { guarded, ready }),
                None => Err(io::Error::other("the guard's stderr was not piped")),
            }
        }
    }

    /// A guard that has started and not said yet that it is ready. Dropped,
    /// it is killed and handed to the reaper.
    pub struct Starting {
        guarded: Guarded,
        ready: ChildStderr,
    }

    impl Starting {
        /// G: the guard's process ID, which names its group while this
        /// holds the guard unreaped.
        #[must_use]
        pub fn group(&self) -> u32 {
            self.guarded.group()
        }

        /// Waits up to `within` for the guard to say it is ready, outside
        /// any hold of the gate: then a child may start into its group.
        ///
        /// # Errors
        ///
        /// It said something else, or nothing by then; it is killed and
        /// handed to the reaper.
        pub fn ready(self, within: Duration) -> io::Result<Guarded> {
            let Self { guarded, mut ready } = self;
            let deadline = Instant::now().checked_add(within);
            read_ready(&mut ready, deadline)?;
            Ok(guarded)
        }
    }

    /// Reads `ready` to its end by `deadline` (none: no limit), and fails
    /// unless all it said is [`READY`]: the guard closes its stderr once it
    /// has said it, and says nothing more. A wait a signal handler
    /// interrupts is taken up again.
    fn read_ready(ready: &mut ChildStderr, deadline: Option<Instant>) -> io::Result<()> {
        let mut said = Vec::with_capacity(READY.len());
        let mut buffer = [0; READY.len()];
        loop {
            let timeout = deadline.map_or(PollTimeout::NONE, |deadline| {
                PollTimeout::try_from(deadline.saturating_duration_since(Instant::now()))
                    .unwrap_or(PollTimeout::MAX)
            });
            let mut fds = [PollFd::new(ready.as_fd(), PollFlags::POLLIN)];
            match poll(&mut fds, timeout) {
                Ok(0) => {
                    return Err(io::Error::new(
                        io::ErrorKind::TimedOut,
                        "the guard did not say it was ready in time",
                    ));
                }
                Err(nix::errno::Errno::EINTR) => continue,
                Err(error) => return Err(error.into()),
                Ok(_) => {}
            }
            let read = ready.read(&mut buffer)?;
            if read == 0 {
                return if said == READY {
                    Ok(())
                } else {
                    Err(io::Error::new(
                        io::ErrorKind::UnexpectedEof,
                        "the guard ended before it said it was ready",
                    ))
                };
            }
            said.extend_from_slice(buffer.get(..read).unwrap_or_default());
            if !READY.starts_with(&said) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "the guard said something other than that it was ready",
                ));
            }
        }
    }

    /// A guard that is ready, and the group G it leads. G stays valid while
    /// this holds the guard unreaped. Dropped, it kills G and hands the
    /// guard to the reaper.
    pub struct Guarded {
        group: u32,
        guard: Option<Child>,
        pub(super) lifeline: Option<ChildStdin>,
    }

    impl Guarded {
        /// G: the guard's process ID, the group a child starts into and is
        /// stopped with.
        #[must_use]
        pub fn group(&self) -> u32 {
            self.group
        }

        /// Lets the guard go, once the child has ended by itself: it exits
        /// and signals nothing. Never waits for it; the reaper reaps it.
        pub fn release(mut self) {
            if let Some(mut lifeline) = self.lifeline.take() {
                // A guard killed alone can't read it, and has nothing left
                // to stop.
                let _ = lifeline.write_all(&[RELEASE]);
            }
            if let Some(guard) = self.guard.take() {
                reaper::reap(guard);
            }
        }
    }

    impl Drop for Guarded {
        fn drop(&mut self) {
            if let Some(guard) = self.guard.take() {
                // Unreaped until the reaper has it, so G is still the
                // guard's group.
                if let Ok(group) = i32::try_from(self.group) {
                    let _ = killpg(Pid::from_raw(group), Signal::SIGKILL);
                }
                reaper::reap(guard);
            }
        }
    }
}

#[cfg(test)]
#[cfg(unix)]
mod tests {
    use std::os::unix::process::CommandExt;
    use std::process::{Child, Command, Stdio};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::{Duration, Instant};

    use super::Guard;

    /// Runs a guard when [`guard`] runs this test binary again as one.
    #[test]
    #[ignore = "runs only as a guard, which guard() starts"]
    fn lifeline_guard_entry() {
        if let Some(arguments) = testkit::guard::arguments() {
            std::process::exit(i32::from(crate::guard::run(arguments)));
        }
    }

    /// A guard that is this test binary, run again as one.
    fn guard() -> Guard {
        Guard::new(
            testkit::guard::program(),
            testkit::guard::entry_arguments(module_path!()),
        )
    }

    /// Whether `child` ends within `within`.
    fn ends_within(child: &mut Child, within: Duration) -> bool {
        let since = Instant::now();
        while child.try_wait().unwrap().is_none() {
            if since.elapsed() > within {
                return false;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        true
    }

    /// No start made meanwhile, on another thread, inherits a guard's
    /// lifeline: the pipe is made inside the guard's start, under the gate
    /// (decision 58). Let go of with no release while the starter lives,
    /// where the guard's parent check can't fire, the lifeline ends at
    /// once and the guard stops its group. A child that had inherited it
    /// would hold it open. Only macOS, whose pipes are made close-on-exec
    /// in a step of their own, can fail it; 50 times, to meet the race.
    #[test]
    fn no_start_meanwhile_inherits_a_guard_s_lifeline() {
        let guard = guard();
        for _ in 0..50 {
            let stop = Arc::new(AtomicBool::new(false));
            let starting = {
                let stop = Arc::clone(&stop);
                std::thread::spawn(move || {
                    let mut started = Vec::new();
                    // Bounded, so a round whose guard never comes leaves
                    // no endless starts behind.
                    while !stop.load(Ordering::Relaxed) && started.len() < MOST_STARTS {
                        let mut sleep = Command::new("sleep");
                        let _ = sleep.arg("600").stdin(Stdio::null());
                        match spawn_gate::hold(|| sleep.spawn()) {
                            Ok(child) => started.push(child),
                            Err(_) => break,
                        }
                    }
                    started
                })
            };
            let guarded = spawn_gate::hold_with(|held| guard.spawn(held, Duration::ZERO))
                .and_then(|starting| starting.ready(Duration::from_secs(10)));
            let member = guarded.as_ref().ok().map(|guarded| {
                let mut member = Command::new("sleep");
                let _ = member
                    .arg("600")
                    .process_group(i32::try_from(guarded.group()).unwrap());
                spawn_gate::hold(|| member.spawn())
            });
            // Before any check, so a failed one leaves nothing starting.
            stop.store(true, Ordering::Relaxed);
            let started = starting.join().unwrap();
            let ended = match (guarded, member) {
                (Ok(mut guarded), Some(Ok(mut member))) => {
                    drop(guarded.lifeline.take());
                    let ended = ends_within(&mut member, Duration::from_secs(1));
                    let _ = member.kill();
                    let _ = member.wait();
                    Ok(ended)
                }
                (guarded, member) => Err(format!(
                    "the guard: {:?}; its member: {:?}",
                    guarded.err(),
                    member.map(|member| member.err())
                )),
            };
            for mut child in started {
                let _ = child.kill();
                let _ = child.wait();
            }
            assert_eq!(
                ended,
                Ok(true),
                "a start made meanwhile held the guard's lifeline open"
            );
        }
    }

    /// The most starts one round of the test above makes.
    const MOST_STARTS: usize = 500;

    /// A wait for the ready line that a signal handler interrupts is taken
    /// up again, not given up: the daemon's runtime handles signals on any
    /// of its threads.
    #[test]
    fn a_signal_while_the_guard_gets_ready_is_waited_through() {
        use nix::sys::pthread::{pthread_kill, pthread_self};
        use nix::sys::signal::Signal;

        static SIGNALED: AtomicBool = AtomicBool::new(false);
        signal_hook::flag::register(signal_hook::consts::SIGUSR1, &SIGNALED).unwrap();
        let stand_in = Guard::new(
            "sh",
            [
                "-c",
                "sleep 1; printf 'ladderback-guard v1 ready\\n' >&2; exec 2>&-; exec cat > /dev/null",
                "sh",
            ],
        );
        let starting = spawn_gate::hold_with(|held| stand_in.spawn(held, Duration::ZERO)).unwrap();
        let waiting = pthread_self();
        let interrupting = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            pthread_kill(waiting, Signal::SIGUSR1).unwrap();
        });
        let ready = starting.ready(Duration::from_secs(30));
        interrupting.join().unwrap();
        assert!(SIGNALED.load(Ordering::Relaxed), "the signal never came");
        drop(ready.unwrap());
    }
}
