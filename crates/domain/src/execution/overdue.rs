//! A plan's overdue episode (§11; decision 252, point 7): from the plan
//! turning overdue (decision 243) to its next successful backup.
//! `backup.overdue` is told once per episode, so a plan whose backups keep
//! failing, or that stays overdue across a restart, isn't told again until a
//! success has ended the episode. A success ends it by being another
//! operation than the last success the episode was told against, never by
//! its time: a clock set wrong and corrected can't hold an episode open or
//! end one early. Nothing here reads a clock or a store: what was told,
//! whether the plan is overdue and its last success come in.
//!
//! [`OverdueCount`] says what a plan's overdue instant counts from, across
//! edits of its schedule (decision 243, point 2).

use jiff::Timestamp;
use jiff::tz::TimeZone;

use crate::OperationId;
use crate::planning::{CountedFrom, Schedule};

/// What a plan's overdue instant counts from (decision 243, point 2): its
/// last successful backup, if it has one, and when it was first scheduled,
/// or an edit restarted its count, if the agent keeps a planned run for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OverdueCount {
    pub succeeded: Option<CountedFrom>,
    pub scheduled: Option<Timestamp>,
}

impl OverdueCount {
    /// The later of the two: no run was due before the plan had its
    /// schedule. `None` with neither.
    pub fn counted_from(&self) -> Option<CountedFrom> {
        match (self.succeeded, self.scheduled) {
            (Some(ran), Some(scheduled)) => Some(ran.no_earlier_than(scheduled)),
            (ran, scheduled) => ran.or(scheduled.map(CountedFrom::instant)),
        }
    }

    /// When the plan counts as scheduled since, once an edit at `at` moved
    /// its runs from those of `held`, read on a machine in the zone
    /// `machine`: since the edit when it was on time then. While the plan is
    /// overdue an edit never moves the instant the count starts from, so it
    /// doesn't clear a missed run. A backup of the plan that waits or runs at
    /// the edit changes nothing here: it makes up for the run once it
    /// succeeds.
    pub fn edited(&self, held: &Schedule, machine: &TimeZone, at: Timestamp) -> Timestamp {
        let overdue = self.counted_from().filter(|from| {
            held.overdue_at(machine, *from)
                .is_some_and(|overdue| overdue <= at)
        });
        match overdue {
            Some(from) => self.scheduled.unwrap_or(from.started),
            None => at,
        }
    }
}

/// What becomes of a plan's overdue episode at one look.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OverdueTurn {
    /// The plan turned overdue at this instant and nothing was told of it
    /// in its episode: tell `backup.overdue`, then keep that it was told,
    /// against the plan's last success now.
    Tell(Timestamp),
    /// The episode told before ended, with a successful backup and the
    /// plan no longer overdue: forget that it was told.
    End,
    /// Nothing changes: an episode already told goes on, or the plan isn't
    /// overdue and nothing was told.
    Nothing,
}

impl OverdueTurn {
    /// The turn of a plan whose `backup.overdue` was told, if it was,
    /// against the last successful backup `told` names (`Some(None)` when
    /// the plan had none then); that is overdue since `overdue`, if it is
    /// now; and whose last successful backup is the operation `succeeded`,
    /// if it has one. A last success other than the one told against ends
    /// the episode, so the plan's next turn overdue is told again.
    pub fn of(
        told: Option<Option<OperationId>>,
        overdue: Option<Timestamp>,
        succeeded: Option<OperationId>,
    ) -> Self {
        let over = told.is_some_and(|against| succeeded.is_some_and(|last| Some(last) != against));
        match (told, overdue) {
            (None, Some(at)) => Self::Tell(at),
            (Some(_), Some(at)) if over => Self::Tell(at),
            (Some(_), None) if over => Self::End,
            _ => Self::Nothing,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::planning::CronExpression;

    fn at(hour: i64) -> Timestamp {
        Timestamp::constant(1_800_000_000 + hour * 3_600, 0)
    }

    fn time(text: &str) -> Timestamp {
        text.parse().unwrap()
    }

    fn on(cron: &str) -> Schedule {
        Schedule::new(CronExpression::parse(cron).unwrap())
    }

    /// A plan whose backup of Monday 8 June 2026 ran from 02:00 to 02:10, and
    /// that counts as scheduled since `scheduled`.
    fn backed_up_monday(scheduled: Option<&str>) -> OverdueCount {
        OverdueCount {
            succeeded: Some(CountedFrom {
                started: time("2026-06-08T02:00:00Z"),
                ended: time("2026-06-08T02:10:00Z"),
            }),
            scheduled: scheduled.map(time),
        }
    }

    #[test]
    fn a_plan_counts_from_the_later_of_its_last_success_and_when_it_was_scheduled() {
        let backed_up = backed_up_monday(None);
        assert_eq!(backed_up.counted_from(), backed_up.succeeded);
        assert_eq!(
            backed_up_monday(Some("2026-06-01T00:00:00Z")).counted_from(),
            backed_up.succeeded
        );
        let wednesday = "2026-06-10T12:00:00Z";
        let edited = Some(CountedFrom::instant(time(wednesday)));
        assert_eq!(backed_up_monday(Some(wednesday)).counted_from(), edited);
        let never_backed_up = OverdueCount {
            succeeded: None,
            scheduled: Some(time(wednesday)),
        };
        assert_eq!(never_backed_up.counted_from(), edited);
        let nothing = OverdueCount {
            succeeded: None,
            scheduled: None,
        };
        assert_eq!(nothing.counted_from(), None);
    }

    /// Its daily run of Tuesday is overdue at 03:00.
    #[test]
    fn an_edit_of_a_plan_on_time_restarts_its_count() {
        let edit = time("2026-06-09T02:59:59Z");
        for scheduled in [None, Some("2026-06-01T00:00:00Z")] {
            assert_eq!(
                backed_up_monday(scheduled).edited(&on("0 2 * * *"), &TimeZone::UTC, edit),
                edit,
                "{scheduled:?}"
            );
        }
    }

    #[test]
    fn an_edit_of_a_plan_with_nothing_to_count_from_starts_its_count() {
        let edit = time("2026-06-10T12:00:00Z");
        let nothing = OverdueCount {
            succeeded: None,
            scheduled: None,
        };
        assert_eq!(nothing.edited(&on("0 2 * * *"), &TimeZone::UTC, edit), edit);
    }

    #[test]
    fn an_edit_of_an_overdue_plan_never_moves_what_it_counts_from() {
        // From the very instant it is overdue, and with no planned run kept
        // for it, as when the store refused its first.
        for scheduled in [None, Some("2026-06-01T00:00:00Z")] {
            let mut count = backed_up_monday(scheduled);
            let from = count.counted_from();
            for edit in ["2026-06-09T03:00:00Z", "2026-06-10T12:00:00Z"] {
                count.scheduled = Some(count.edited(&on("0 2 * * *"), &TimeZone::UTC, time(edit)));
                assert_eq!(count.counted_from(), from, "{scheduled:?} edited at {edit}");
            }
            if let Some(scheduled) = scheduled {
                assert_eq!(count.scheduled, Some(time(scheduled)));
            }
        }
    }

    fn op(n: u128) -> OperationId {
        OperationId::from_uuid(crate::Uuid::from_u128(n))
    }

    #[test]
    fn a_plan_that_turns_overdue_untold_is_told_the_instant_it_turned() {
        assert_eq!(
            OverdueTurn::of(None, Some(at(4)), Some(op(1))),
            OverdueTurn::Tell(at(4))
        );
        assert_eq!(
            OverdueTurn::of(None, Some(at(4)), None),
            OverdueTurn::Tell(at(4))
        );
    }

    #[test]
    fn an_episode_told_isn_t_told_again_while_no_backup_succeeds() {
        assert_eq!(
            OverdueTurn::of(Some(Some(op(1))), Some(at(4)), Some(op(1))),
            OverdueTurn::Nothing
        );
        assert_eq!(
            OverdueTurn::of(Some(None), Some(at(4)), None),
            OverdueTurn::Nothing
        );
    }

    #[test]
    fn a_plan_held_off_overdue_by_its_own_backup_keeps_its_episode() {
        // Its backup runs: it isn't overdue meanwhile (decision 243, point
        // 3), but only a success ends the episode.
        assert_eq!(
            OverdueTurn::of(Some(Some(op(1))), None, Some(op(1))),
            OverdueTurn::Nothing
        );
    }

    #[test]
    fn another_success_than_the_one_told_against_ends_the_episode() {
        assert_eq!(
            OverdueTurn::of(Some(Some(op(1))), None, Some(op(2))),
            OverdueTurn::End
        );
        assert_eq!(
            OverdueTurn::of(Some(None), None, Some(op(2))),
            OverdueTurn::End
        );
    }

    #[test]
    fn a_success_the_log_no_longer_has_doesn_t_end_the_episode() {
        assert_eq!(
            OverdueTurn::of(Some(Some(op(1))), None, None),
            OverdueTurn::Nothing
        );
    }

    #[test]
    fn a_success_recorded_while_the_clock_was_behind_still_ends_the_episode() {
        // The clock ran a day ahead when the plan turned overdue and was
        // told, at hour 30; set right, a success ends at hour 6, before the
        // instant told. It is another operation, so the episode ends.
        let told = Some(Some(op(1)));
        assert_eq!(OverdueTurn::of(told, None, Some(op(2))), OverdueTurn::End);
        assert_eq!(
            OverdueTurn::of(told, Some(at(30)), Some(op(2))),
            OverdueTurn::Tell(at(30))
        );
    }

    #[test]
    fn a_plan_overdue_again_after_a_success_is_told_its_new_instant() {
        assert_eq!(
            OverdueTurn::of(Some(Some(op(1))), Some(at(30)), Some(op(2))),
            OverdueTurn::Tell(at(30))
        );
    }

    #[test]
    fn a_plan_never_told_and_not_overdue_changes_nothing() {
        assert_eq!(
            OverdueTurn::of(None, None, Some(op(5))),
            OverdueTurn::Nothing
        );
        assert_eq!(OverdueTurn::of(None, None, None), OverdueTurn::Nothing);
    }
}
