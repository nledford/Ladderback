//! A scheduled run that didn't run, and why (technical design §5; decision
//! 184, points 5 and 6): a skipped run is recorded apart from operations,
//! which stay what ran. A scheduled prune, or a check that reads data, that
//! backups hold waits for them, looking again every [`WAIT_LOOK_EVERY`],
//! and is skipped once its next occurrence comes first; so is a scheduled
//! run that waits for another maintenance run of its repository.

use crate::planning::ScheduledMaintenance;
use crate::{PlanId, RepositoryAlias, SignedDuration, Timestamp};

/// How often a scheduled run held by backups, or by another maintenance
/// run of its repository, looks again whether it may start: as often as a
/// machine hears its hub's answer to a heartbeat (decision 166), so the run
/// starts within that of the hold's end.
pub const WAIT_LOOK_EVERY: SignedDuration = SignedDuration::from_secs(30);

/// The most skipped runs kept of one scheduled thing: the newest. Enough to
/// tell three skips in a row (decision 184, point 6), and a bound on what a
/// schedule held for months writes.
pub const MAX_SKIPPED_KEPT: usize = 10;

/// What was scheduled: a plan's backup, or a repository's maintenance run
/// of one kind.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ScheduledRun {
    Plan(PlanId),
    Maintenance {
        repository: RepositoryAlias,
        kind: ScheduledMaintenance,
    },
}

/// Why a scheduled run was skipped, as a code (§8.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SkipReason {
    /// The hub held it, or one of this machine's own backups to the
    /// repository ran, until its next occurrence came.
    HeldByBackups,
    /// Another maintenance run of the same repository went on until its
    /// next occurrence came.
    RunGoing,
    /// Its schedule asks for AC power, and the machine ran on battery.
    OnBattery,
}

impl SkipReason {
    /// Every reason, in the order the store's check lists their codes.
    pub const ALL: [Self; 3] = [Self::HeldByBackups, Self::RunGoing, Self::OnBattery];

    /// The code the store keeps and a page reads.
    pub fn code(self) -> &'static str {
        match self {
            Self::HeldByBackups => "held-by-backups",
            Self::RunGoing => "run-going",
            Self::OnBattery => "on-battery",
        }
    }

    /// Reads [`code`](Self::code) back; `None` for any other text.
    pub fn parse(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|reason| reason.code() == code)
    }
}

/// A scheduled run that didn't run: what was scheduled, when it was due,
/// when it was skipped, and why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SkippedRun {
    pub run: ScheduledRun,
    pub due: Timestamp,
    pub skipped_at: Timestamp,
    pub reason: SkipReason,
}

/// Whether a run held since it came due is skipped at `now`: its next
/// occurrence, `until`, has come. A schedule with no run after this one
/// bounds nothing, and its run waits until nothing holds it.
pub fn skipped_at(now: Timestamp, until: Option<Timestamp>) -> bool {
    until.is_some_and(|until| now >= until)
}

/// When a held run looks again whether it may start: [`WAIT_LOOK_EVERY`]
/// after `now`, or at its next occurrence, `until`, when that comes first.
pub fn next_look(now: Timestamp, until: Option<Timestamp>) -> Timestamp {
    let look = now.checked_add(WAIT_LOOK_EVERY).unwrap_or(Timestamp::MAX);
    until.map_or(look, |until| look.min(until))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(second: i64) -> Timestamp {
        Timestamp::from_second(1_800_000_000 + second).unwrap()
    }

    #[test]
    fn a_reason_is_kept_as_its_code_and_read_back() {
        let codes: Vec<&str> = SkipReason::ALL.iter().map(|reason| reason.code()).collect();
        assert_eq!(
            codes,
            ["held-by-backups", "run-going", "on-battery"]
        );
        for reason in SkipReason::ALL {
            assert_eq!(SkipReason::parse(reason.code()), Some(reason));
        }
        for other in ["", "held", "Held-By-Backups", "on battery"] {
            assert_eq!(SkipReason::parse(other), None, "{other:?}");
        }
    }

    #[test]
    fn a_held_run_is_skipped_once_its_next_occurrence_has_come() {
        assert!(!skipped_at(at(0), Some(at(1))));
        assert!(skipped_at(at(1), Some(at(1))));
        assert!(skipped_at(at(2), Some(at(1))));
    }

    #[test]
    fn a_held_run_with_no_next_occurrence_is_never_skipped() {
        assert!(!skipped_at(at(0), None));
        assert!(!skipped_at(Timestamp::MAX, None));
    }

    #[test]
    fn a_held_run_looks_again_every_30_seconds_and_at_its_next_occurrence() {
        assert_eq!(next_look(at(0), None), at(30));
        assert_eq!(next_look(at(0), Some(at(3_600))), at(30));
        assert_eq!(next_look(at(0), Some(at(30))), at(30));
        assert_eq!(next_look(at(0), Some(at(10))), at(10));
        assert_eq!(next_look(Timestamp::MAX, None), Timestamp::MAX);
    }
}
