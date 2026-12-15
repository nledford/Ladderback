//! A prune judges a pack's age from when its planning began (I3, #2186;
//! decision 227). rustic fixes the time it judges `keep-pack` against only
//! once it has read the index, listed the snapshots and walked their trees,
//! which on a large repository or a slow backend can take longer than the
//! prune margin. A snapshot saved after the listing can then use a pack its
//! backup wrote that is younger than `keep-pack` when planning began, but
//! older than it by the plan's time, and the plan marks or repacks it.
//!
//! So the worker notes the time before planning, and after it looks for an
//! indexed pack written in that gap. Finding one, it plans again with
//! `keep-pack` raised by twice the first planning's length; finding one
//! again, it refuses, and nothing is marked or deleted.

use std::time::Duration;

use domain::{SignedDuration, Timestamp};

use super::convert::JobError;

/// How many times a prune plans before it refuses.
const PLANS: usize = 2;

/// The plan `plan` makes with a `keep-pack` no pack the snapshots listed
/// after `now()` could use falls short of: `plan` gets the `keep-pack` to
/// plan with, and `indexed_between(after, until)` says whether the index
/// lists an unmarked pack written after `after` and no later than `until`.
/// `since()` reads a clock that never steps back, so a wall clock set back
/// during planning can't shorten it.
pub(crate) fn planned<P>(
    keep_pack: SignedDuration,
    now: impl Fn() -> Timestamp,
    since: impl Fn() -> Duration,
    mut plan: impl FnMut(SignedDuration) -> Result<P, JobError>,
    mut indexed_between: impl FnMut(Timestamp, Timestamp) -> Result<bool, JobError>,
) -> Result<P, JobError> {
    let mut used = keep_pack;
    for _ in 0..PLANS {
        let (started, begun) = (now(), since());
        let planned = plan(used)?;
        let elapsed =
            SignedDuration::try_from(since().saturating_sub(begun)).unwrap_or(SignedDuration::MAX);
        let ended = now().max(started.saturating_add(elapsed).unwrap_or(Timestamp::MAX));
        // Younger than `keep_pack` when planning began, and judged against
        // a plan time no later than `ended`.
        let after = started.checked_sub(keep_pack).unwrap_or(Timestamp::MIN);
        let until = ended.checked_sub(used).unwrap_or(Timestamp::MIN);
        if until <= after || !indexed_between(after, until)? {
            return Ok(planned);
        }
        let took = ended.duration_since(started);
        used = keep_pack.saturating_add(took.saturating_mul(2));
    }
    Err(JobError::failed(
        "planning the prune took longer each time than its keep-pack allows for, so it could \
         have marked packs a running backup wrote; nothing was marked or deleted",
    ))
}

#[cfg(test)]
mod tests {
    use std::assert_matches;
    use std::cell::{Cell, RefCell};
    use std::collections::VecDeque;

    use super::*;

    fn t(seconds: i64) -> Timestamp {
        Timestamp::from_second(1_800_000_000 + seconds).unwrap()
    }

    const HOUR: i64 = 3600;
    const KEEP_PACK: SignedDuration = SignedDuration::from_hours(23);

    /// A clock that reads each of `readings` in turn.
    fn clock(readings: &[i64]) -> impl Fn() -> Timestamp {
        let readings = RefCell::new(readings.iter().copied().map(t).collect::<VecDeque<_>>());
        move || readings.borrow_mut().pop_front().unwrap()
    }

    /// The `keep-pack` each plan was made with, how many windows were
    /// asked about, and the index's packs, each by when it was written.
    struct Run {
        plans: RefCell<Vec<SignedDuration>>,
        packs: Vec<Timestamp>,
        asked: Cell<usize>,
    }

    impl Run {
        fn new(packs: &[i64]) -> Self {
            Self {
                plans: RefCell::new(Vec::new()),
                packs: packs.iter().copied().map(t).collect(),
                asked: Cell::new(0),
            }
        }

        fn run(&self, readings: &[i64]) -> Result<usize, JobError> {
            self.run_with(readings, readings)
        }

        /// `readings` from the wall clock, `steady` from the one that never
        /// steps back.
        fn run_with(&self, readings: &[i64], steady: &[i64]) -> Result<usize, JobError> {
            let steady = clock(steady);
            planned(
                KEEP_PACK,
                clock(readings),
                || Duration::from_secs(steady().duration_since(t(0)).as_secs().try_into().unwrap()),
                |keep_pack| {
                    self.plans.borrow_mut().push(keep_pack);
                    Ok(self.plans.borrow().len())
                },
                |after, until| {
                    self.asked.set(self.asked.get() + 1);
                    Ok(self
                        .packs
                        .iter()
                        .any(|pack| after < *pack && *pack <= until))
                },
            )
        }
    }

    /// Planning took 2 h, longer than the margin. A pack written just after
    /// the listing's start less `keep-pack` is younger than `keep-pack` for
    /// any snapshot listed after planning began, yet older than it by the
    /// plan's time: the plan is made again with `keep-pack` raised by 4 h,
    /// which leaves the pack, and that plan is the one used.
    #[test]
    fn a_pack_younger_than_keep_pack_when_planning_began_is_planned_again_past() {
        let run = Run::new(&[-23 * HOUR + 60]);

        let used = run.run(&[0, 2 * HOUR, 2 * HOUR, 3 * HOUR]);

        assert_eq!(used.unwrap(), 2);
        assert_eq!(
            *run.plans.borrow(),
            [KEEP_PACK, KEEP_PACK + SignedDuration::from_hours(4)]
        );
        // The second plan's window is empty: 3 h - 27 h is before 2 h - 23 h.
        assert_eq!(run.asked.get(), 1);
    }

    /// A pack older than `keep-pack` when planning began, or written after
    /// the plan's cutoff, is no reason to plan again, however long it took.
    #[test]
    fn a_pack_outside_the_gap_keeps_the_first_plan() {
        for pack in [-23 * HOUR, -21 * HOUR + 1] {
            let run = Run::new(&[pack]);

            assert_eq!(run.run(&[0, 2 * HOUR]).unwrap(), 1, "{pack}");
            assert_eq!(*run.plans.borrow(), [KEEP_PACK]);
        }
    }

    /// The second planning took longer than twice the first, and a pack is
    /// in its gap too: the prune is refused, after two plans.
    #[test]
    fn a_pack_in_the_gap_of_each_plan_refuses_the_prune() {
        let run = Run::new(&[-23 * HOUR + 60, -21 * HOUR - 60]);

        let refused = run.run(&[0, HOUR, HOUR, 4 * HOUR]);

        assert_matches!(
            refused,
            Err(JobError::Failed {
                code: api::ErrorCode::OperationFailed,
                ..
            })
        );
        assert_eq!(run.plans.borrow().len(), 2);
    }

    /// The pack's own time, either side of the window's ends.
    #[test]
    fn the_gap_is_after_the_start_less_keep_pack_up_to_the_end_less_it() {
        for (pack, again) in [
            (-23 * HOUR, false),
            (-23 * HOUR + 1, true),
            (-21 * HOUR, true),
        ] {
            let run = Run::new(&[pack]);
            run.run(&[0, 2 * HOUR, 2 * HOUR, 2 * HOUR]).unwrap();
            assert_eq!(run.plans.borrow().len() == 2, again, "{pack}");
        }
    }

    /// The wall clock was set back 2 h late in planning, which took 2 h:
    /// the gap still ends 2 h after planning began, so the pack in it is
    /// planned again past.
    #[test]
    fn a_wall_clock_set_back_during_planning_does_not_shorten_the_gap() {
        let run = Run::new(&[-22 * HOUR]);

        let used = run.run_with(
            &[0, 0, 2 * HOUR, 3 * HOUR],
            &[0, 2 * HOUR, 2 * HOUR, 3 * HOUR],
        );

        assert_eq!(used.unwrap(), 2);
        assert_eq!(
            *run.plans.borrow(),
            [KEEP_PACK, KEEP_PACK + SignedDuration::from_hours(4)]
        );
    }
}
