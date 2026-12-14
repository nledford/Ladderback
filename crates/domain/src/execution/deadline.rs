//! The long-backup guard's first layer (invariant I3, technical design §7.3):
//! a backup must write its snapshot before a prune can delete packs that the
//! index it read still points to.

use crate::{SignedDuration, Timestamp};

/// rustic's default `keep-delete`. An agent that hasn't been told the
/// repository's actual value assumes it, which can only make deadlines earlier.
pub const RUSTIC_KEEP_DELETE: SignedDuration = SignedDuration::from_hours(23);

/// How long a pruned pack stays marked before a later prune may delete it.
/// Never shorter than rustic's default, so a backup that read the index
/// before the marking prune has that long to finish (§7.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeepDelete(SignedDuration);

impl KeepDelete {
    pub const MIN: Self = Self(RUSTIC_KEEP_DELETE);

    /// Ladderback's own `keep-delete` when nothing else says: six days,
    /// just under the weekly interval a prune is expected to run on (§7.3).
    /// A whole week would let a prune that starts a moment early skip the
    /// last one's marks, and reclaim their space only a week later.
    pub const DEFAULT: Self = Self(SignedDuration::from_hours(24 * 6));

    pub fn new(value: SignedDuration) -> Result<Self, KeepDeleteTooShort> {
        if value < Self::MIN.0 {
            Err(KeepDeleteTooShort { value })
        } else {
            Ok(Self(value))
        }
    }

    pub fn get(self) -> SignedDuration {
        self.0
    }
}

/// A `keep-delete` shorter than [`KeepDelete::MIN`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeepDeleteTooShort {
    pub value: SignedDuration,
}

impl std::fmt::Display for KeepDeleteTooShort {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Debug::fmt(self, f)
    }
}

impl std::error::Error for KeepDeleteTooShort {}

/// The fixed part of the prune margin; the rest is the longest prune recorded
/// for the repository.
pub const PRUNE_MARGIN_BASE: SignedDuration = SignedDuration::from_hours(1);

/// How long a backup may run after it starts reading the index:
/// `keep_delete − prune_margin`, where `prune_margin` is 1 h plus the longest
/// prune recorded for the repository. May be zero or negative, and then the
/// backup can't finish in time: the safe direction.
pub fn backup_budget(
    keep_delete: Option<KeepDelete>,
    longest_prune: Option<SignedDuration>,
) -> SignedDuration {
    let margin = PRUNE_MARGIN_BASE.saturating_add(longest_prune.unwrap_or(SignedDuration::ZERO));
    keep_delete
        .unwrap_or(KeepDelete::MIN)
        .get()
        .saturating_sub(margin)
}

/// The budget every backup runs with today: [`backup_budget`] at rustic's
/// default `keep-delete`, whatever the repository's own. The plan runner
/// gives it to each backup, and [`KeepPack`] derives from it, so a change to
/// it (#2185) moves both.
pub fn every_backup_budget() -> SignedDuration {
    backup_budget(None, None)
}

/// rustic's `keep-pack` for every prune and prune preview: an indexed pack
/// younger than it is neither marked nor repacked. A running backup's packs
/// are indexed every few minutes, before the snapshot that uses them exists,
/// so a prune may only touch packs older than the longest any backup can
/// run, plus the margin that covers the snapshot written as the deadline
/// passes, the prune's own planning and clocks a little apart (I2, I3;
/// #2186; decision 227).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeepPack(SignedDuration);

impl KeepPack {
    /// The longest budget a backup runs with, [`every_backup_budget`], plus
    /// [`PRUNE_MARGIN_BASE`].
    pub fn longest_backup() -> Self {
        Self(every_backup_budget().saturating_add(PRUNE_MARGIN_BASE))
    }

    /// `value`, unless it is shorter than [`Self::longest_backup`].
    pub fn new(value: SignedDuration) -> Result<Self, KeepPackTooShort> {
        if value < Self::longest_backup().0 {
            Err(KeepPackTooShort { value })
        } else {
            Ok(Self(value))
        }
    }

    pub fn get(self) -> SignedDuration {
        self.0
    }
}

/// A `keep-pack` shorter than [`KeepPack::longest_backup`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeepPackTooShort {
    pub value: SignedDuration,
}

impl std::fmt::Display for KeepPackTooShort {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Debug::fmt(self, f)
    }
}

impl std::error::Error for KeepPackTooShort {}

/// How long a repository job (a test, a connection or an initialization from
/// the Repositories page) may run before the daemon kills its worker and
/// refuses the request. The job only opens or creates a repository, which
/// reads or writes a few small files, so a healthy backend answers in
/// seconds; two minutes leaves room for a slow link, an `rclone` remote that
/// has to start, and a backend's own retries, and bounds how long the
/// configuration lock stays held by a repository that doesn't answer.
pub const REPOSITORY_JOB_BUDGET: SignedDuration = SignedDuration::from_mins(2);

/// The latest wall-clock time a backup may write its snapshot. Time asleep
/// counts, because a prune elsewhere doesn't wait for a sleeping laptop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Deadline(Timestamp);

impl Deadline {
    pub fn after_index_read(index_read_at: Timestamp, budget: SignedDuration) -> Self {
        Self(
            index_read_at
                .checked_add(budget)
                .unwrap_or(if budget.is_negative() {
                    Timestamp::MIN
                } else {
                    Timestamp::MAX
                }),
        )
    }

    pub fn at(self) -> Timestamp {
        self.0
    }

    pub fn has_passed(self, now: Timestamp) -> bool {
        now >= self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(seconds: i64) -> Timestamp {
        Timestamp::from_second(1_800_000_000 + seconds).unwrap()
    }

    fn hours(n: i64) -> SignedDuration {
        SignedDuration::from_hours(n)
    }

    fn keep(n: i64) -> KeepDelete {
        KeepDelete::new(hours(n)).unwrap()
    }

    #[test]
    fn keep_delete_is_at_least_rustics_default() {
        assert_eq!(
            KeepDelete::new(hours(23)).map(KeepDelete::get),
            Ok(hours(23))
        );
        assert_eq!(
            KeepDelete::new(hours(144)).map(KeepDelete::get),
            Ok(hours(144))
        );
        for short in [
            hours(23) - SignedDuration::from_secs(1),
            SignedDuration::ZERO,
            hours(-1),
        ] {
            assert_eq!(
                KeepDelete::new(short),
                Err(KeepDeleteTooShort { value: short }),
                "{short:?}"
            );
        }
    }

    #[test]
    fn a_backup_gets_keep_delete_minus_the_prune_margin() {
        // margin = 1 h + the longest prune (2 h)
        assert_eq!(
            backup_budget(Some(keep(6 * 24)), Some(hours(2))),
            hours(141)
        );
    }

    #[test]
    fn without_a_recorded_prune_the_margin_is_one_hour() {
        assert_eq!(backup_budget(Some(keep(48)), None), hours(47));
    }
    #[test]
    fn an_unknown_keep_delete_is_assumed_to_be_rustics_default() {
        assert_eq!(backup_budget(None, None), hours(22));
        assert_eq!(backup_budget(None, Some(hours(3))), hours(19));
    }

    #[test]
    fn a_margin_longer_than_keep_delete_leaves_no_time() {
        assert_eq!(backup_budget(Some(keep(23)), Some(hours(30))), hours(-8));
    }

    #[test]
    fn a_prune_keeps_every_pack_younger_than_the_longest_backup_budget_and_its_margin() {
        assert_eq!(every_backup_budget(), hours(22));
        assert_eq!(
            KeepPack::longest_backup().get(),
            every_backup_budget() + PRUNE_MARGIN_BASE
        );
        assert_eq!(KeepPack::longest_backup().get(), hours(23));
        assert_eq!(KeepPack::new(hours(23)), Ok(KeepPack::longest_backup()));
        assert_eq!(KeepPack::new(hours(48)).map(KeepPack::get), Ok(hours(48)));
        for short in [
            hours(23) - SignedDuration::from_secs(1),
            SignedDuration::ZERO,
            hours(-1),
        ] {
            assert_eq!(
                KeepPack::new(short),
                Err(KeepPackTooShort { value: short }),
                "{short:?}"
            );
        }
    }

    /// The worker's refusal of a prune spec carries this text as its detail.
    #[test]
    fn a_keep_pack_too_short_names_itself_and_its_value() {
        assert_eq!(
            KeepPackTooShort { value: hours(1) }.to_string(),
            format!("KeepPackTooShort {{ value: {:?} }}", hours(1))
        );
    }

    #[test]
    fn the_deadline_counts_from_the_index_read() {
        let deadline = Deadline::after_index_read(t(100), SignedDuration::from_secs(60));
        assert_eq!(deadline.at(), t(160));
        assert!(!deadline.has_passed(t(159)));
        assert!(deadline.has_passed(t(160)));
        assert!(deadline.has_passed(t(161)));
    }

    #[test]
    fn a_negative_budget_has_already_passed_at_the_index_read() {
        let deadline = Deadline::after_index_read(t(100), hours(-3));
        assert!(deadline.has_passed(t(100)));
    }

    #[test]
    fn a_budget_beyond_the_calendar_saturates() {
        let deadline = Deadline::after_index_read(t(0), SignedDuration::MAX);
        assert_eq!(deadline.at(), Timestamp::MAX);
        let deadline = Deadline::after_index_read(t(0), SignedDuration::MIN);
        assert_eq!(deadline.at(), Timestamp::MIN);
    }
}
