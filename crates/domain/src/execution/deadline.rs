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
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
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

/// Who prunes the repository a backup writes to, as far as this machine can
/// tell as the backup takes its turn (§7.3, the long-backup guard's first
/// layer; #2185; decision 257).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pruner {
    /// This machine: it maintains the repository and may prune it now, and
    /// its scheduled prune of it, if it has one, keeps what it marks for
    /// `scheduled`. `lease_ends` is when the lease it maintains under ends,
    /// on the clock the deadline is judged by: a hub's own, or a paired
    /// machine's; none for a machine that needs no lease.
    Here {
        scheduled: Option<KeepDelete>,
        lease_ends: Option<Timestamp>,
    },
    /// Another machine, or none this machine knows of: its `keep-delete`
    /// isn't known here.
    Unknown,
}

impl Pruner {
    /// The `keep-delete` a backup's deadline is computed from: on a
    /// repository pruned here, the shortest a prune here keeps its marks
    /// for, its scheduled prune's or the default a prune a person starts
    /// keeps them for (decision 184), whichever is shorter; none when the
    /// pruner is unknown, and [`backup_budget`] then assumes rustic's.
    pub fn keep_delete(self) -> Option<KeepDelete> {
        match self {
            Self::Here { scheduled, .. } => {
                Some(scheduled.map_or(KeepDelete::DEFAULT, |keep| keep.min(KeepDelete::DEFAULT)))
            }
            Self::Unknown => None,
        }
    }

    /// [`backup_budget`] at [`Self::keep_delete`], with the margin's fixed
    /// hour alone, as no prune's length is recorded yet (#1779).
    pub fn backup_budget(self) -> SignedDuration {
        backup_budget(self.keep_delete(), None)
    }

    /// The latest a backup may write its snapshot whatever its budget: once
    /// the lease this machine maintains under ends, another machine may be
    /// granted the repository and prune it with rustic's `keep-delete`, so
    /// rustic's budget counts from the lease's end. None without a lease.
    pub fn latest_deadline(self) -> Option<Timestamp> {
        match self {
            Self::Here {
                lease_ends: Some(end),
                ..
            } => Some(
                end.checked_add(backup_budget(None, None))
                    .unwrap_or(Timestamp::MAX),
            ),
            Self::Here {
                lease_ends: None, ..
            }
            | Self::Unknown => None,
        }
    }

    /// The budget a worker that starts at `now` is given: [`Self::backup_budget`],
    /// or less when [`Self::latest_deadline`] comes first.
    pub fn budget_at(self, now: Timestamp) -> SignedDuration {
        let budget = self.backup_budget();
        self.latest_deadline()
            .map_or(budget, |latest| budget.min(latest.duration_since(now)))
    }
}

/// rustic's `keep-pack` for every prune and prune preview: an indexed pack
/// younger than it is neither marked nor repacked. A running backup's packs
/// are indexed every few minutes, before the snapshot that uses them exists,
/// so a prune may only touch packs older than the longest a backup to its
/// repository can run, plus the margin that covers the snapshot written as
/// the deadline passes, the prune's own planning and clocks a little apart
/// (I2, I3; #2186, #2185; decision 227).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeepPack(SignedDuration);

impl KeepPack {
    /// The `keep-pack` of a prune that keeps what it marks for
    /// `keep_delete`: the longest budget a backup to its repository may
    /// run with while it runs, plus [`PRUNE_MARGIN_BASE`] (#2185).
    ///
    /// A backup here takes its budget from the shorter of its repository's
    /// scheduled `keep-delete` and the default ([`Pruner::keep_delete`]),
    /// and a prune runs with one of the two, so this budget is the longest
    /// whichever it runs with. A backup that began under a longer
    /// `keep-delete` isn't covered: a scheduled prune waits for this
    /// machine's backups to its repository, and a prune a person starts
    /// keeps the default (decision 184, point 5). A backup that may meet
    /// another machine's prune takes rustic's `keep-delete`, the shortest
    /// one there is, from the end of the lease it counts on at the latest
    /// (decision 257).
    pub fn for_prune(keep_delete: KeepDelete) -> Self {
        let longest = Pruner::Here {
            scheduled: Some(keep_delete),
            lease_ends: None,
        }
        .backup_budget();
        Self(longest.saturating_add(PRUNE_MARGIN_BASE))
    }

    /// `value`, unless it is shorter than [`Self::for_prune`] at
    /// `keep_delete`.
    pub fn checked(
        value: SignedDuration,
        keep_delete: KeepDelete,
    ) -> Result<Self, KeepPackTooShort> {
        if value < Self::for_prune(keep_delete).0 {
            Err(KeepPackTooShort { value })
        } else {
            Ok(Self(value))
        }
    }

    pub fn get(self) -> SignedDuration {
        self.0
    }
}

/// A `keep-pack` shorter than [`KeepPack::for_prune`] at its prune's
/// `keep-delete`.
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

    /// `self`, or `latest` when it comes first.
    #[must_use]
    pub fn no_later_than(self, latest: Option<Timestamp>) -> Self {
        latest.map_or(self, |latest| Self(self.0.min(latest)))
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

    /// The worker's refusal of a prune spec carries this text as its detail.
    #[test]
    fn a_keep_pack_too_short_names_itself_and_its_value() {
        assert_eq!(
            KeepPackTooShort { value: hours(1) }.to_string(),
            format!("KeepPackTooShort {{ value: {:?} }}", hours(1))
        );
    }

    #[test]
    fn a_backup_to_a_repository_pruned_here_runs_until_its_keep_delete_less_the_margin() {
        let here = |scheduled| Pruner::Here {
            scheduled,
            lease_ends: None,
        };
        assert_eq!(here(Some(keep(6 * 24))).backup_budget(), hours(6 * 24 - 1));
        assert_eq!(here(Some(keep(36))).backup_budget(), hours(35));
        // rustic's default, the shortest a prune keeps marks for, leaves
        // the budget every backup had before.
        assert_eq!(here(Some(KeepDelete::MIN)).backup_budget(), hours(22));
        let a_second = SignedDuration::from_secs(1);
        assert_eq!(
            here(Some(KeepDelete::new(hours(23) + a_second).unwrap())).backup_budget(),
            hours(22) + a_second
        );
        // No scheduled prune: a prune a person starts keeps the default.
        assert_eq!(here(None).backup_budget(), hours(6 * 24 - 1));
        assert_eq!(here(None).keep_delete(), Some(KeepDelete::DEFAULT));
    }

    /// A prune a person starts keeps the default whatever the schedule
    /// says, so a longer scheduled `keep-delete` can't lengthen a backup
    /// past it (I3).
    #[test]
    fn a_scheduled_keep_delete_longer_than_the_default_gives_the_default() {
        let a_second = SignedDuration::from_secs(1);
        for longer in [
            KeepDelete::DEFAULT.get() + a_second,
            hours(366 * 24),
            SignedDuration::MAX,
        ] {
            let pruner = Pruner::Here {
                scheduled: Some(KeepDelete::new(longer).unwrap()),
                lease_ends: None,
            };
            assert_eq!(
                pruner.keep_delete(),
                Some(KeepDelete::DEFAULT),
                "{longer:?}"
            );
            assert_eq!(pruner.backup_budget(), hours(6 * 24 - 1), "{longer:?}");
        }
        let at_the_default = Pruner::Here {
            scheduled: Some(KeepDelete::DEFAULT),
            lease_ends: None,
        };
        assert_eq!(at_the_default.keep_delete(), Some(KeepDelete::DEFAULT));
    }

    #[test]
    fn a_backup_whose_pruner_is_unknown_assumes_rustics_keep_delete() {
        assert_eq!(Pruner::Unknown.keep_delete(), None);
        assert_eq!(Pruner::Unknown.backup_budget(), hours(22));
    }

    #[test]
    fn a_prune_keeps_every_pack_younger_than_the_longest_budget_its_keep_delete_allows() {
        assert_eq!(KeepPack::for_prune(KeepDelete::MIN).get(), hours(23));
        assert_eq!(KeepPack::for_prune(keep(36)).get(), hours(36));
        assert_eq!(
            KeepPack::for_prune(KeepDelete::DEFAULT).get(),
            hours(6 * 24)
        );
        // A longer keep-delete: backups still stop at the default's budget.
        assert_eq!(KeepPack::for_prune(keep(10 * 24)).get(), hours(6 * 24));
        assert_eq!(
            KeepPack::for_prune(KeepDelete::new(SignedDuration::MAX).unwrap()).get(),
            hours(6 * 24)
        );
        for keep_delete in [
            KeepDelete::MIN,
            keep(36),
            KeepDelete::DEFAULT,
            keep(10 * 24),
        ] {
            let pack = KeepPack::for_prune(keep_delete).get();
            let budget = Pruner::Here {
                scheduled: Some(keep_delete),
                lease_ends: None,
            }
            .backup_budget();
            assert_eq!(pack, budget + PRUNE_MARGIN_BASE, "{keep_delete:?}");
        }
    }

    #[test]
    fn a_keep_pack_shorter_than_its_prunes_longest_backup_is_refused() {
        let a_second = SignedDuration::from_secs(1);
        assert_eq!(
            KeepPack::checked(hours(36), keep(36)),
            Ok(KeepPack::for_prune(keep(36)))
        );
        assert_eq!(
            KeepPack::checked(hours(48), keep(36)).map(KeepPack::get),
            Ok(hours(48))
        );
        for (short, keep_delete) in [
            (hours(36) - a_second, keep(36)),
            (hours(6 * 24) - a_second, KeepDelete::DEFAULT),
            (hours(6 * 24) - a_second, keep(10 * 24)),
            (hours(23) - a_second, KeepDelete::MIN),
            (SignedDuration::ZERO, KeepDelete::MIN),
        ] {
            assert_eq!(
                KeepPack::checked(short, keep_delete),
                Err(KeepPackTooShort { value: short }),
                "{short:?} {keep_delete:?}"
            );
        }
    }

    /// Once the lease ends, another machine may prune with rustic's
    /// `keep-delete`: the backup stops that long, less the margin, after
    /// it, whatever its own budget (I3, #2185).
    #[test]
    fn a_lease_this_machine_prunes_under_bounds_the_deadline_from_its_end() {
        let here = |lease_ends| Pruner::Here {
            scheduled: None,
            lease_ends,
        };
        assert_eq!(here(None).latest_deadline(), None);
        assert_eq!(Pruner::Unknown.latest_deadline(), None);
        assert_eq!(here(Some(t(0))).latest_deadline(), Some(t(0) + hours(22)));
        assert_eq!(
            here(Some(Timestamp::MAX)).latest_deadline(),
            Some(Timestamp::MAX)
        );
    }

    #[test]
    fn a_worker_gets_the_budget_or_less_when_the_lease_ends_first() {
        let here = |lease_ends| Pruner::Here {
            scheduled: None,
            lease_ends,
        };
        assert_eq!(here(None).budget_at(t(0)), hours(143));
        assert_eq!(Pruner::Unknown.budget_at(t(0)), hours(22));
        // The lease ends in 30 h: 30 h + 22 h.
        assert_eq!(here(Some(t(0) + hours(30))).budget_at(t(0)), hours(52));
        // Ending in 121 h leaves 143 h exactly; later, the budget stands.
        assert_eq!(here(Some(t(0) + hours(121))).budget_at(t(0)), hours(143));
        assert_eq!(here(Some(t(0) + hours(500))).budget_at(t(0)), hours(143));
        // A lease that ended 30 h ago leaves no time.
        assert_eq!(here(Some(t(0) - hours(30))).budget_at(t(0)), hours(-8));
        assert_eq!(here(Some(Timestamp::MAX)).budget_at(t(0)), hours(143));
    }

    #[test]
    fn a_deadline_no_later_than_a_time_is_the_earlier_of_the_two() {
        let deadline = Deadline::after_index_read(t(100), SignedDuration::from_secs(60));
        assert_eq!(deadline.no_later_than(None).at(), t(160));
        assert_eq!(deadline.no_later_than(Some(t(150))).at(), t(150));
        assert_eq!(deadline.no_later_than(Some(t(160))).at(), t(160));
        assert_eq!(deadline.no_later_than(Some(t(170))).at(), t(160));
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
