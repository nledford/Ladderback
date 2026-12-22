//! A plan's overdue episode (§11; decision 252, point 7): from the plan
//! turning overdue (decision 243) to its next successful backup.
//! `backup.overdue` is told once per episode, so a plan whose backups keep
//! failing, or that stays overdue across a restart, isn't told again until a
//! success has ended the episode. A success ends it by being another
//! operation than the last success the episode was told against, never by
//! its time: a clock set wrong and corrected can't hold an episode open or
//! end one early. Nothing here reads a clock or a store: what was told,
//! whether the plan is overdue and its last success come in.

use jiff::Timestamp;

use crate::OperationId;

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

    fn at(hour: i64) -> Timestamp {
        Timestamp::constant(1_800_000_000 + hour * 3_600, 0)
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
