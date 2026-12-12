//! A guard per child process: a child whose life must not outlast what
//! started it (a retention read's `rclone`) starts in a process group its
//! guard leads, and the guard stops that group once the starter is gone,
//! however it went (§16, decision 219; #2042).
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

use std::ffi::OsString;
use std::path::PathBuf;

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
    use std::io;
    use std::time::Duration;

    use spawn_gate::Held;

    use super::Guard;

    impl Guard {
        /// Starts a guard, as the leader of a process group of its own,
        /// whose group gets `grace` between its SIGTERM and its SIGKILL.
        ///
        /// # Errors
        ///
        /// The guard could not start.
        pub fn spawn(&self, held: &Held<'_>, grace: Duration) -> io::Result<Starting> {
            let _ = (held, grace, &self.program, &self.arguments);
            todo!()
        }
    }

    /// A guard that has started and not said yet that it is ready.
    pub struct Starting;

    impl Starting {
        /// Waits up to `within` for the guard to say it is ready.
        ///
        /// # Errors
        ///
        /// It said something else, or nothing by then.
        pub fn ready(self, within: Duration) -> io::Result<Guarded> {
            let _ = within;
            todo!()
        }
    }

    /// A guard that is ready, and the group G it leads.
    pub struct Guarded;

    impl Guarded {
        /// G: the guard's process ID.
        #[must_use]
        pub fn group(&self) -> u32 {
            todo!()
        }

        /// Lets the guard go.
        pub fn release(self) {
            todo!()
        }
    }
}
