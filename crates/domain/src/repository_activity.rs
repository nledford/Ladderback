//! Repository activity from another backup program: whether restic still
//! writes to a repository Ladderback maintains, so a prune must wait (#2173).

use serde::{Deserialize, Serialize};

use crate::{SignedDuration, Timestamp};

/// How a snapshot Ladderback wrote names its program: `ladderback <version>`,
/// the engine's `program_version` (the binary's `PROGRAM` and a space).
pub const LADDERBACK_PROGRAM_PREFIX: &str = "ladderback ";

/// How a snapshot restic wrote names its program: `restic <version>`.
pub const RESTIC_PROGRAM_PREFIX: &str = "restic ";

/// How long after its last snapshot restic still counts as writing to the
/// repository.
pub const RESTIC_RECENCY: SignedDuration = SignedDuration::from_hours(7 * 24);

/// What a look in the repository's `locks/` found.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LockCheck {
    /// No lock that restic refreshed in the last 30 minutes.
    Absent,
    /// A lock restic refreshed in the last 30 minutes.
    Fresh,
    /// The locks couldn't be read: a backend Ladderback can't look into, or
    /// a read that failed.
    Unchecked,
}

impl LockCheck {
    /// What two looks at the same `locks/` found together, in either
    /// order: a fresh lock either saw, which a look that finds none later
    /// doesn't cancel; otherwise unchecked when either couldn't look;
    /// otherwise no lock.
    #[must_use]
    pub fn together(self, other: Self) -> Self {
        match (self, other) {
            (Self::Fresh, _) | (_, Self::Fresh) => Self::Fresh,
            (Self::Unchecked, _) | (_, Self::Unchecked) => Self::Unchecked,
            (Self::Absent, Self::Absent) => Self::Absent,
        }
    }
}

/// Whether restic still writes to a repository.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResticActivity {
    /// Neither a fresh lock nor a recent restic snapshot.
    Quiet,
    /// A fresh lock, or a restic snapshot newer than Ladderback's first one
    /// and within [`RESTIC_RECENCY`] of now.
    Active,
    /// No recent restic snapshot, but its locks couldn't be read.
    LocksUnchecked,
}

/// Whether restic still writes to a repository of `snapshots`, each its
/// time and its `program_version`, given what its `locks/` showed, at `now`.
/// Ladderback's first use is its own earliest snapshot; with none yet, any
/// recent restic snapshot counts.
#[must_use]
pub fn restic_activity<'a>(
    snapshots: impl IntoIterator<Item = (Timestamp, &'a str)> + Clone,
    lock: LockCheck,
    now: Timestamp,
) -> ResticActivity {
    if lock == LockCheck::Fresh {
        return ResticActivity::Active;
    }
    let first_use = snapshots
        .clone()
        .into_iter()
        .filter(|(_, program)| program.starts_with(LADDERBACK_PROGRAM_PREFIX))
        .map(|(time, _)| time)
        .min();
    let recent = now - RESTIC_RECENCY;
    let restic_recent = snapshots.into_iter().any(|(time, program)| {
        program.starts_with(RESTIC_PROGRAM_PREFIX)
            && time >= recent
            && first_use.is_none_or(|first_use| time > first_use)
    });
    match (restic_recent, lock) {
        (true, _) => ResticActivity::Active,
        (false, LockCheck::Unchecked) => ResticActivity::LocksUnchecked,
        (false, _) => ResticActivity::Quiet,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: i64 = 24 * 60 * 60;
    const NOW: i64 = 100 * DAY;
    const RESTIC: &str = "restic 0.19.1";
    const LADDERBACK: &str = "ladderback 0.4.0";

    fn at(seconds: i64) -> Timestamp {
        Timestamp::from_second(seconds).expect("a test timestamp")
    }

    fn activity(snapshots: &[(i64, &str)], lock: LockCheck) -> ResticActivity {
        restic_activity(
            snapshots
                .iter()
                .map(|(time, program)| (at(*time), *program)),
            lock,
            at(NOW),
        )
    }

    #[test]
    fn a_recent_restic_snapshot_after_ladderbacks_first_is_active() {
        assert_eq!(
            activity(
                &[(NOW - 10 * DAY, LADDERBACK), (NOW - DAY, RESTIC)],
                LockCheck::Absent
            ),
            ResticActivity::Active
        );
    }

    #[test]
    fn a_restic_snapshot_before_ladderbacks_first_is_quiet() {
        assert_eq!(
            activity(
                &[(NOW - 2 * DAY, LADDERBACK), (NOW - 3 * DAY, RESTIC)],
                LockCheck::Absent
            ),
            ResticActivity::Quiet
        );
    }

    #[test]
    fn a_restic_snapshot_at_ladderbacks_first_is_quiet() {
        assert_eq!(
            activity(
                &[(NOW - DAY, LADDERBACK), (NOW - DAY, RESTIC)],
                LockCheck::Absent
            ),
            ResticActivity::Quiet
        );
    }

    #[test]
    fn restic_that_stopped_more_than_seven_days_ago_is_quiet() {
        assert_eq!(
            activity(
                &[(NOW - 30 * DAY, LADDERBACK), (NOW - 7 * DAY - 1, RESTIC)],
                LockCheck::Absent
            ),
            ResticActivity::Quiet
        );
    }

    #[test]
    fn a_restic_snapshot_exactly_seven_days_old_is_active() {
        assert_eq!(
            activity(
                &[(NOW - 30 * DAY, LADDERBACK), (NOW - 7 * DAY, RESTIC)],
                LockCheck::Absent
            ),
            ResticActivity::Active
        );
    }

    #[test]
    fn with_no_ladderback_snapshot_a_recent_restic_snapshot_is_active() {
        assert_eq!(
            activity(&[(NOW - DAY, RESTIC)], LockCheck::Absent),
            ResticActivity::Active
        );
    }

    #[test]
    fn with_no_ladderback_snapshot_an_old_restic_snapshot_is_quiet() {
        assert_eq!(
            activity(&[(NOW - 8 * DAY, RESTIC)], LockCheck::Absent),
            ResticActivity::Quiet
        );
    }

    #[test]
    fn another_programs_snapshots_are_neither_restic_nor_ladderback() {
        // An early rustic or unnamed snapshot isn't Ladderback's first use,
        // and a recent one isn't restic's.
        assert_eq!(
            activity(
                &[
                    (NOW - 50 * DAY, "rustic 0.9.0"),
                    (NOW - 40 * DAY, ""),
                    (NOW - 5 * DAY, RESTIC),
                    (NOW - 3 * DAY, LADDERBACK),
                    (NOW - DAY, "rustic 0.9.0"),
                ],
                LockCheck::Absent
            ),
            ResticActivity::Quiet
        );
    }

    #[test]
    fn a_fresh_lock_is_active_without_a_restic_snapshot() {
        assert_eq!(activity(&[], LockCheck::Fresh), ResticActivity::Active);
    }

    #[test]
    fn locks_that_cant_be_read_leave_a_quiet_repository_unchecked() {
        assert_eq!(
            activity(&[(NOW - DAY, LADDERBACK)], LockCheck::Unchecked),
            ResticActivity::LocksUnchecked
        );
    }

    #[test]
    fn a_recent_restic_snapshot_is_active_even_when_locks_cant_be_read() {
        assert_eq!(
            activity(&[(NOW - DAY, RESTIC)], LockCheck::Unchecked),
            ResticActivity::Active
        );
    }

    #[test]
    fn a_later_look_that_finds_no_lock_doesnt_cancel_a_fresh_one() {
        assert_eq!(
            LockCheck::Fresh.together(LockCheck::Absent),
            LockCheck::Fresh
        );
        assert_eq!(
            LockCheck::Absent.together(LockCheck::Fresh),
            LockCheck::Fresh
        );
    }

    #[test]
    fn a_fresh_lock_either_look_saw_outweighs_one_that_couldnt_look() {
        assert_eq!(
            LockCheck::Fresh.together(LockCheck::Unchecked),
            LockCheck::Fresh
        );
        assert_eq!(
            LockCheck::Unchecked.together(LockCheck::Fresh),
            LockCheck::Fresh
        );
    }

    #[test]
    fn a_look_that_couldnt_look_leaves_two_looks_without_a_fresh_lock_unchecked() {
        assert_eq!(
            LockCheck::Unchecked.together(LockCheck::Absent),
            LockCheck::Unchecked
        );
        assert_eq!(
            LockCheck::Absent.together(LockCheck::Unchecked),
            LockCheck::Unchecked
        );
    }

    #[test]
    fn two_looks_that_find_no_lock_find_none() {
        assert_eq!(
            LockCheck::Absent.together(LockCheck::Absent),
            LockCheck::Absent
        );
    }
}
