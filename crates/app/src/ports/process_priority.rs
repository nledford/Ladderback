//! The process priority port (technical design §4.1; §16, decision 209):
//! lowers a worker as it runs, and starts a hook already lowered, as the
//! agent's [`Priority`] asks for its work, so that its background work steps
//! aside for the rest of the machine.

use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use domain::planning::{Lowering, Priority};
use futures::future::BoxFuture;

/// The part of a [`Priority`] the system was asked to lower.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PriorityPart {
    /// The nice value, which the processor's scheduler reads.
    Processor,
    /// The I/O priority: the class and level on Linux.
    Disk,
    /// The background policy of macOS, which lowers both at once.
    BackgroundPolicy,
}

/// A part of the priority the system didn't lower: the process goes on as
/// it was for that part.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PriorityRefusal {
    pub part: PriorityPart,
    /// The system's own words, or what was missing to ask it: never a
    /// secret, as nothing asked holds one.
    pub detail: String,
}

impl fmt::Display for PriorityPart {
    /// The part as the log names it.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Processor => "nice",
            Self::Disk => "I/O class",
            Self::BackgroundPolicy => "background policy",
        })
    }
}

impl fmt::Display for PriorityRefusal {
    /// `nice: Permission denied`: the part, then why.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.part, self.detail)
    }
}

/// How a command is started already lowered: the system's tools that run
/// it, as the start of its command line, and the parts of the priority
/// they can't give it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LoweredStart {
    /// The tools and their arguments, which run the command written after
    /// them: fixed paths, constant options and a number, never anything of
    /// the command's or of a secret (I4). Empty when nothing is asked for,
    /// or nothing can be given.
    pub prefix: Vec<String>,
    /// The parts asked for that the command, started this way, doesn't
    /// get: it runs at the priority it would have started with for them.
    pub refused: Vec<PriorityRefusal>,
}

/// Lowers a running process's priority, or says how to start one lowered.
///
/// Contract (checked by `contract::process_priority`):
/// - A live process is lowered as [`Priority::Background`] asks for a
///   backup and for maintenance, and to any nice, without a refusal, where
///   the system has what it takes.
/// - A nice of 0 with the disk as it started asks the system for nothing:
///   the process stays at the priority it started with, and nothing is
///   refused. Nor is a nice the process already runs at or politer than,
///   which leaves it there.
/// - Every part asked for that the system didn't do is one refusal, a
///   process that is gone included; nothing panics.
/// - A start at a nice of 0 with the disk as it started has nothing before
///   the command and refuses nothing; a start lowered as anything else
///   refuses nothing where the system has what it takes.
/// - A call returns within a few seconds whatever the system does: it
///   blocks the thread meanwhile, so async code calls it on the blocking
///   pool.
pub trait ProcessPriority: Send + Sync {
    /// Lowers the process `pid` as `lowering` asks, and says what was
    /// refused.
    fn lower(&self, pid: u32, lowering: Lowering) -> Vec<PriorityRefusal>;

    /// How to start a command so it runs as `lowering` asks from its first
    /// instruction, so nothing it starts is left at the daemon's priority.
    /// The tools are tried once, at the first call, which may block a few
    /// seconds; later calls answer from what was found then.
    fn start_lowered(&self, lowering: Lowering) -> LoweredStart;
}

/// The priority the agent's work runs at now: read from its configuration
/// at each start, so a change applies from the next job without a restart.
pub type CurrentPriority = Arc<dyn Fn() -> BoxFuture<'static, Priority> + Send + Sync>;

/// How long a start waits for the [`CurrentPriority`]: a configuration
/// that doesn't answer by then, on a file system that stalls, leaves the
/// work at the default, in the background, and the start goes on.
pub const PRIORITY_LOOKUP_LIMIT: Duration = Duration::from_secs(2);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refusal_names_its_part_as_the_log_does_then_why() {
        let refused = |part| {
            PriorityRefusal {
                part,
                detail: "Permission denied".to_owned(),
            }
            .to_string()
        };
        assert_eq!(refused(PriorityPart::Processor), "nice: Permission denied");
        assert_eq!(refused(PriorityPart::Disk), "I/O class: Permission denied");
        assert_eq!(
            refused(PriorityPart::BackgroundPolicy),
            "background policy: Permission denied"
        );
    }
}
