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

impl ResticActivity {
    /// The name the store keeps it under.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Quiet => "quiet",
            Self::Active => "active",
            Self::LocksUnchecked => "locks-unchecked",
        }
    }

    /// Reads [`as_str`](Self::as_str)'s name back; `None` for any other.
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "quiet" => Some(Self::Quiet),
            "active" => Some(Self::Active),
            "locks-unchecked" => Some(Self::LocksUnchecked),
            _ => None,
        }
    }
}

/// What one look a scheduled prune took at restic found, and when it began
/// and ended (§16, decision 255, point 10).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ResticJudgment {
    pub activity: ResticActivity,
    pub began: Timestamp,
    pub ended: Timestamp,
}

/// That restic still counts as writing to a repository, so that its
/// scheduled prunes are refused, from the first judgment that found it
/// active until one finds it quiet (§16, decision 255).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct ResticWriting {
    /// Whether a later scheduled prune couldn't look at restic's locks and
    /// found no recent snapshot of it: restic no longer refuses the prunes,
    /// but nothing tells whether it still writes.
    pub locks_unseen: bool,
}

/// Whether restic still counts as writing to the repository of `judgments`,
/// in the order they were made: from the newest that found it active until
/// one that began after that one ended finds it quiet. A judgment that
/// couldn't see restic's locks ends nothing (§16, decision 255, point 11).
#[must_use]
pub fn restic_writing(judgments: &[ResticJudgment]) -> Option<ResticWriting> {
    // When the newest judgment that found restic active ended, and what
    // those since then make of it.
    let mut standing: Option<(Timestamp, ResticWriting)> = None;
    for judgment in judgments {
        match (judgment.activity, &mut standing) {
            (ResticActivity::Active, _) => {
                let writing = ResticWriting {
                    locks_unseen: false,
                };
                standing = Some((judgment.ended, writing));
            }
            (ResticActivity::Quiet, Some((ended, _))) if judgment.began > *ended => {
                standing = None;
            }
            (ResticActivity::LocksUnchecked, Some((ended, writing))) if judgment.began > *ended => {
                writing.locks_unseen = true;
            }
            _ => {}
        }
    }
    standing.map(|(_, writing)| writing)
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

    fn judged(activity: ResticActivity, began: i64, ended: i64) -> ResticJudgment {
        ResticJudgment {
            activity,
            began: at(began),
            ended: at(ended),
        }
    }

    const WRITING: Option<ResticWriting> = Some(ResticWriting {
        locks_unseen: false,
    });
    const LOCKS_UNSEEN: Option<ResticWriting> = Some(ResticWriting { locks_unseen: true });

    #[test]
    fn restic_counts_as_writing_only_once_a_judgment_found_it_active() {
        use ResticActivity::{Active, LocksUnchecked, Quiet};
        assert_eq!(restic_writing(&[]), None);
        assert_eq!(
            restic_writing(&[judged(Quiet, 1, 2), judged(LocksUnchecked, 3, 4)]),
            None
        );
        assert_eq!(restic_writing(&[judged(Active, 1, 2)]), WRITING);
    }

    #[test]
    fn a_quiet_judgment_ends_it_only_when_it_began_after_the_newest_active_one_ended() {
        use ResticActivity::{Active, Quiet};
        for (began, expected) in [(5, WRITING), (20, WRITING), (21, None)] {
            assert_eq!(
                restic_writing(&[judged(Active, 10, 20), judged(Quiet, began, 30)]),
                expected,
                "a quiet judgment that began at {began}"
            );
        }
        assert_eq!(
            restic_writing(&[
                judged(Active, 1, 2),
                judged(Quiet, 3, 4),
                judged(Active, 5, 6)
            ]),
            WRITING,
            "restic began to write again"
        );
    }

    #[test]
    fn a_quiet_judgment_made_before_the_newest_active_one_never_ends_it() {
        // Its times are later only because the clock was set back between.
        use ResticActivity::{Active, Quiet};
        assert_eq!(
            restic_writing(&[judged(Quiet, 100, 101), judged(Active, 1, 2)]),
            WRITING
        );
    }

    #[test]
    fn a_judgment_that_couldnt_see_the_locks_ends_nothing_and_says_so() {
        use ResticActivity::{Active, LocksUnchecked, Quiet};
        for (began, expected) in [(20, WRITING), (21, LOCKS_UNSEEN)] {
            assert_eq!(
                restic_writing(&[judged(Active, 10, 20), judged(LocksUnchecked, began, 30)]),
                expected,
                "a judgment that began at {began}"
            );
        }
        assert_eq!(
            restic_writing(&[
                judged(Active, 1, 2),
                judged(LocksUnchecked, 3, 4),
                judged(Quiet, 5, 6)
            ]),
            None
        );
    }

    #[test]
    fn each_activity_reads_back_from_its_stored_name_and_no_other_name_reads() {
        use ResticActivity::{Active, LocksUnchecked, Quiet};
        for (activity, name) in [
            (Active, "active"),
            (Quiet, "quiet"),
            (LocksUnchecked, "locks-unchecked"),
        ] {
            assert_eq!(activity.as_str(), name);
            assert_eq!(ResticActivity::parse(name), Some(activity));
        }
        assert_eq!(ResticActivity::parse("Active"), None);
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
