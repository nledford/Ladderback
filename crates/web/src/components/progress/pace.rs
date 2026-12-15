//! How fast a running step goes, and so how long it has left, measured on
//! the daemon's clock (technical design §4.5; §16, decisions 83 and 226;
//! #2329). Each report's `at`, the instant the daemon stamped it, times it,
//! never when the page received it: a page that opens late, a replay after a
//! reconnect and a card that hears the same reading again on every fleet
//! read all measure the same.
//!
//! Pure, so `cargo nextest run -p web` tests it on the host.

use std::time::Duration;

use api::OperationStep;

use crate::backend::Progress;

/// How long a step is watched, by the daemon's clock, before its pace
/// tells the time left.
pub(crate) const PACE_AFTER: Duration = Duration::from_secs(30);

/// How long is left, as the value text says it: under a minute, or about so
/// many whole minutes or hours.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Left {
    Soon,
    Minutes(u64),
    Hours(u64),
}

/// How fast the step a bar measures goes, from the first report of this
/// measure to the latest, each timed by the daemon's `at`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Pace {
    /// The first sample of this measure and the latest: another run, a new
    /// step, a new total, a count that went back or an `at` that went back
    /// is a new measure. A report without `at` or a run, or with the
    /// latest's `at` and a lower count, changes no measure.
    measure: Option<(Sample, Sample)>,
}

/// A report, and when the daemon stamped it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Sample {
    run: u128,
    step: Option<OperationStep>,
    total: Option<u64>,
    current: u64,
    at: jiff::Timestamp,
}

impl Pace {
    /// Takes the report `progress`. One of the latest's run and `at` only
    /// raises its count, so a reading heard again, or a lower count heard at the
    /// same instant, changes nothing.
    pub(crate) fn observe(&mut self, progress: &Progress) {
        let (Some(at), Some(run)) = (progress.reported_at, progress.run) else {
            return;
        };
        let current = match self.measure {
            Some((_, latest))
                if latest.at == at
                    && latest.run == run
                    && latest.step == progress.step
                    && latest.total == progress.total =>
            {
                latest.current.max(progress.current)
            }
            _ => progress.current,
        };
        let sample = Sample {
            run,
            step: progress.step,
            total: progress.total,
            current,
            at,
        };
        let first = match self.measure {
            Some((first, latest))
                if latest.run == sample.run
                    && latest.step == sample.step
                    && latest.total == sample.total
                    && latest.current <= sample.current
                    && latest.at <= sample.at =>
            {
                first
            }
            _ => sample,
        };
        self.measure = Some((first, sample));
    }

    /// The time left, once there is a pace to tell it by: the rest of the
    /// total at the average pace since the measure's first report, once the
    /// daemon's clock has moved [`PACE_AFTER`] and a hundredth of the total
    /// has been done since.
    pub(crate) fn left(&self) -> Option<Left> {
        const MINUTE_MS: u128 = 60_000;
        const HOUR_MS: u128 = 60 * MINUTE_MS;
        let (first, latest) = self.measure?;
        let total = latest.total.filter(|total| *total > latest.current)?;
        let watched = Duration::try_from(latest.at.duration_since(first.at)).ok()?;
        let done = latest.current.checked_sub(first.current)?;
        if watched < PACE_AFTER || done == 0 || u128::from(done) * 100 < u128::from(total) {
            return None;
        }
        let rest = u128::from(total - latest.current);
        let left_ms = rest * watched.as_millis() / u128::from(done);
        let whole = |unit: u128| u64::try_from((left_ms + unit / 2) / unit).unwrap_or(u64::MAX);
        Some(if left_ms < MINUTE_MS {
            Left::Soon
        } else if left_ms + MINUTE_MS / 2 < HOUR_MS {
            Left::Minutes(whole(MINUTE_MS))
        } else {
            Left::Hours(whole(HOUR_MS))
        })
    }
}

#[cfg(test)]
mod tests {
    use api::{OperationStep, ProgressUnit};

    use super::*;

    const GIB: u64 = 1 << 30;

    /// The instant `seconds` after 10:00 by the daemon's clock.
    fn at(seconds: i64) -> jiff::Timestamp {
        jiff::Timestamp::from_second(1_793_354_400 + seconds).expect("an instant in range")
    }

    fn report(step: Option<OperationStep>, current: u64, total: Option<u64>) -> Progress {
        Progress {
            step,
            unit: ProgressUnit::Count,
            current,
            total,
            reported_at: None,
            since: None,
            run: Some(1),
        }
    }

    /// A report of the backing-up step, which the daemon stamped `seconds`
    /// after 10:00.
    fn backing_up(current: u64, total: u64, seconds: i64) -> Progress {
        Progress {
            reported_at: Some(at(seconds)),
            ..report(Some(OperationStep::BackingUp), current, Some(total))
        }
    }

    /// The time left after observing `reports` in order.
    fn left(reports: &[Progress]) -> Option<Left> {
        let mut pace = Pace::default();
        for progress in reports {
            pace.observe(progress);
        }
        pace.left()
    }

    /// The time left after `first`, stamped at 0 s, and `then`, stamped at
    /// `seconds`.
    fn pace(first: (u64, u64), then: (u64, u64), seconds: i64) -> Option<Left> {
        left(&[
            backing_up(first.0, first.1, 0),
            backing_up(then.0, then.1, seconds),
        ])
    }

    /// 2 GiB in a minute, 16 GiB to go: about 8 minutes, from the average
    /// pace since the measure's first report, not the last report's.
    #[test]
    fn the_time_left_is_the_rest_at_the_average_pace_since_the_measures_first_report() {
        assert_eq!(
            left(&[
                backing_up(2 * GIB, 20 * GIB, 0),
                backing_up(3 * GIB, 20 * GIB, 50),
                backing_up(4 * GIB, 20 * GIB, 60),
            ]),
            Some(Left::Minutes(8))
        );
    }

    /// The pace is timed by each report's `at`, however long the page took
    /// to hear it: the page's clock never enters.
    #[test]
    fn the_pace_is_timed_by_the_daemons_clock() {
        assert_eq!(
            pace((2 * GIB, 20 * GIB), (4 * GIB, 20 * GIB), 60),
            Some(Left::Minutes(8))
        );
        assert_eq!(
            pace((2 * GIB, 20 * GIB), (4 * GIB, 20 * GIB), 120),
            Some(Left::Minutes(16))
        );
    }

    /// A reading heard again, as a card hears it on every fleet read or a
    /// page after a reconnect's replay, changes nothing; one with the same
    /// `at` and a higher count raises the latest's count.
    #[test]
    fn a_reading_heard_again_changes_nothing() {
        let first = backing_up(2 * GIB, 20 * GIB, 0);
        let latest = backing_up(4 * GIB, 20 * GIB, 60);
        assert_eq!(
            left(&[first, latest, latest, latest]),
            Some(Left::Minutes(8))
        );
        assert_eq!(
            left(&[first, backing_up(3 * GIB, 20 * GIB, 60), latest]),
            Some(Left::Minutes(8))
        );
    }

    /// A report the daemon didn't stamp changes no measure: the pace goes
    /// on from the stamped reports around it.
    #[test]
    fn a_report_without_its_instant_changes_no_measure() {
        let unstamped = Progress {
            reported_at: None,
            ..backing_up(4 * GIB, 20 * GIB, 60)
        };
        assert_eq!(left(&[backing_up(2 * GIB, 20 * GIB, 0), unstamped]), None);
        assert_eq!(
            left(&[
                backing_up(2 * GIB, 20 * GIB, 0),
                unstamped,
                backing_up(6 * GIB, 20 * GIB, 120),
            ]),
            Some(Left::Minutes(7))
        );
    }

    /// The daemon's clock stepped back is a new measure, never a pace
    /// across the step.
    #[test]
    fn the_pace_starts_again_when_the_daemons_clock_goes_back() {
        assert_eq!(
            left(&[
                backing_up(0, 100, 100),
                backing_up(10, 100, 40),
                backing_up(20, 100, 70),
            ]),
            Some(Left::Minutes(4))
        );
        assert_eq!(
            left(&[backing_up(0, 100, 100), backing_up(50, 100, 40)]),
            None
        );
    }

    #[test]
    fn the_time_left_is_rounded_to_the_nearest_minute_and_under_one_is_soon() {
        // 1 of 100 in 30 s leaves 99 × 30 s, 49.5 minutes.
        assert_eq!(pace((0, 100), (1, 100), 30), Some(Left::Minutes(50)));
        // 89.5 s rounds to one minute; 90 s to two.
        assert_eq!(pace((0, 1000), (800, 1000), 358), Some(Left::Minutes(1)));
        assert_eq!(pace((0, 1000), (800, 1000), 360), Some(Left::Minutes(2)));
        // A minute is a minute; anything under is soon.
        assert_eq!(pace((0, 100), (50, 100), 60), Some(Left::Minutes(1)));
        assert_eq!(pace((0, 100), (50, 100), 59), Some(Left::Soon));
        assert_eq!(pace((0, 100), (75, 100), 100), Some(Left::Soon));
    }

    #[test]
    fn an_hour_or_more_left_is_told_in_whole_hours() {
        // 2 of 121 a minute leaves 119 × 30 s, 59 min 30 s: about an hour.
        assert_eq!(pace((0, 121), (2, 121), 60), Some(Left::Hours(1)));
        // 1 of 100 a minute: 99 minutes, about 2 hours.
        assert_eq!(pace((0, 100), (1, 100), 60), Some(Left::Hours(2)));
        // 1 h 29 min: about 1 hour.
        assert_eq!(pace((0, 90), (1, 90), 60), Some(Left::Hours(1)));
        // 59 min, short of the half minute that rounds to an hour: minutes.
        assert_eq!(pace((0, 60), (1, 60), 60), Some(Left::Minutes(59)));
    }

    #[test]
    fn no_time_left_is_told_before_the_step_has_gone_on_for_long_enough() {
        assert_eq!(pace((0, 100), (50, 100), 29), None);
        assert_eq!(left(&[backing_up(0, 100, 0)]), None);
    }

    /// The 30 s are the exact time between the two instants, never whole
    /// milliseconds of each: 10:00:00.0009 to 10:00:30 is short of them.
    #[test]
    fn the_step_has_gone_on_for_long_enough_by_the_exact_time_between_its_instants() {
        let first = Progress {
            reported_at: Some(
                at(0)
                    .checked_add(jiff::SignedDuration::from_micros(900))
                    .expect("an instant in range"),
            ),
            ..backing_up(0, 100, 0)
        };
        assert_eq!(left(&[first, backing_up(50, 100, 30)]), None);
        assert_eq!(
            left(&[backing_up(0, 100, 0), backing_up(50, 100, 30)]),
            Some(Left::Soon)
        );
    }

    /// The latest's count is the higher of the reports heard at its
    /// instant, so a lower one heard after it still counts the hundredth
    /// the higher one did, and a hundredth neither did is still short.
    #[test]
    fn a_lower_count_at_the_latests_instant_measures_by_the_higher_one() {
        assert_eq!(
            left(&[
                backing_up(0, 1000, 0),
                backing_up(10, 1000, 30),
                backing_up(9, 1000, 30),
            ]),
            Some(Left::Minutes(50))
        );
        assert_eq!(
            left(&[
                backing_up(0, 1000, 0),
                backing_up(9, 1000, 30),
                backing_up(8, 1000, 30),
            ]),
            None
        );
    }

    #[test]
    fn no_time_left_is_told_before_the_step_has_done_a_hundredth_of_its_total() {
        assert_eq!(pace((0, 1000), (9, 1000), 600), None);
        assert_eq!(pace((0, 1000), (10, 1000), 600), Some(Left::Hours(17)));
        assert_eq!(pace((5, 100), (5, 100), 600), None);
    }

    #[test]
    fn no_time_left_is_told_without_a_total_or_once_the_total_is_reached() {
        let working = |current, seconds| Progress {
            reported_at: Some(at(seconds)),
            ..report(Some(OperationStep::BackingUp), current, None)
        };
        assert_eq!(left(&[working(0, 0), working(50, 60)]), None);
        assert_eq!(pace((0, 0), (0, 0), 60), None);
        assert_eq!(pace((0, 100), (100, 100), 60), None);
        assert_eq!(pace((0, 100), (150, 100), 60), None);
    }

    /// A report of another run, as a card hears when its machine turns from
    /// one operation to another, is a new measure, whether its count is
    /// higher or lower: one run's pace tells nothing of another's (#2330).
    #[test]
    fn the_pace_starts_again_with_another_run() {
        let of = |run, current, seconds| Progress {
            run: Some(run),
            ..backing_up(current, 100, seconds)
        };
        for next in [20, 5] {
            assert_eq!(left(&[of(1, 10, 0), of(2, next, 60)]), None, "{next}");
            assert_eq!(
                left(&[of(1, 10, 0), of(2, next, 60), of(2, next + 10, 90)]),
                left(&[of(2, next, 60), of(2, next + 10, 90)]),
                "{next}"
            );
        }
        assert_eq!(
            left(&[of(1, 10, 0), of(2, 20, 60), of(2, 30, 90)]),
            Some(Left::Minutes(4))
        );
        // Another run heard at the latest's instant starts from its own
        // count, never the higher one of the run before it.
        assert_eq!(
            left(&[of(1, 50, 60), of(2, 5, 60), of(2, 15, 90)]),
            Some(Left::Minutes(4))
        );
    }

    /// A report whose operation isn't known, its ID no UUID, measures
    /// nothing, nor changes the measure around it.
    #[test]
    fn a_report_of_no_known_run_measures_nothing() {
        let unknown = |current, seconds| Progress {
            run: None,
            ..backing_up(current, 100, seconds)
        };
        assert_eq!(left(&[unknown(0, 0), unknown(50, 60)]), None);
        assert_eq!(
            left(&[
                backing_up(0, 100, 0),
                unknown(90, 45),
                backing_up(50, 100, 60)
            ]),
            Some(Left::Minutes(1))
        );
    }

    /// A new step, a new total or a count that goes back is a new measure:
    /// the pace starts again from it.
    #[test]
    fn the_pace_starts_again_with_a_new_step_a_new_total_or_a_count_that_goes_back() {
        let reading = Progress {
            reported_at: Some(at(0)),
            ..report(Some(OperationStep::ReadingIndex), 0, Some(100))
        };
        assert_eq!(left(&[reading, backing_up(10, 100, 60)]), None);
        assert_eq!(
            left(&[reading, backing_up(10, 100, 60), backing_up(20, 100, 90)]),
            Some(Left::Minutes(4))
        );
        assert_eq!(pace((0, 100), (10, 200), 60), None);
        assert_eq!(
            left(&[backing_up(50, 100, 0), backing_up(10, 100, 60)]),
            None
        );
        assert_eq!(
            left(&[
                backing_up(50, 100, 0),
                backing_up(10, 100, 60),
                backing_up(20, 100, 90),
            ]),
            Some(Left::Minutes(4))
        );
    }
}

/// What holds of a bar's pace over any stream of reports (#2353): reports
/// whose `at` moves on, stands or goes back, whose count rises or falls,
/// whose total changes, some heard twice and some without `at`. Host only:
/// proptest is a host dev-dependency.
#[cfg(test)]
#[cfg(not(target_arch = "wasm32"))]
mod properties {
    use api::{OperationStep, ProgressUnit};
    use proptest::prelude::*;
    use proptest::sample::Index;
    use proptest::test_runner::{Config, RngSeed};

    use super::super::rules::{Next, Teller};
    use super::*;

    /// proptest's 256 cases from one fixed seed, as the domain's properties
    /// draw theirs (`crates/domain/src/properties.rs`): every run tries the
    /// same cases.
    fn config() -> Config {
        Config {
            rng_seed: RngSeed::Fixed(2329),
            ..Config::default()
        }
    }

    const TOTAL: u64 = 1_000;

    /// One report as a move from the one before it: `at` moved on by
    /// `seconds` (back when negative, the same when zero), the count by
    /// `count`, the total doubled or not, and stamped or not.
    #[derive(Clone, Copy, Debug)]
    struct Move {
        stamped: bool,
        seconds: i64,
        count: i64,
        doubled: bool,
    }

    fn moves() -> impl Strategy<Value = Vec<Move>> {
        prop::collection::vec(
            (
                prop::bool::weighted(0.9),
                -20_i64..=40,
                -10_i64..=40,
                prop::bool::weighted(0.1),
            )
                .prop_map(|(stamped, seconds, count, doubled)| Move {
                    stamped,
                    seconds,
                    count,
                    doubled,
                }),
            1..40,
        )
    }

    fn reading(seconds: i64, current: u64, total: u64, stamped: bool) -> Progress {
        Progress {
            step: Some(OperationStep::BackingUp),
            unit: ProgressUnit::Bytes,
            current,
            total: Some(total),
            reported_at: stamped
                .then(|| jiff::Timestamp::from_second(1_793_354_400 + seconds).ok())
                .flatten(),
            since: None,
            run: Some(1),
        }
    }

    /// The reports `moves` make, starting at `seconds` with `current` done.
    fn reports(mut seconds: i64, mut current: u64, moves: &[Move]) -> Vec<Progress> {
        moves
            .iter()
            .map(|step| {
                seconds += step.seconds;
                current = current.saturating_add_signed(step.count);
                let total = if step.doubled { 2 * TOTAL } else { TOTAL };
                reading(seconds, current, total, step.stamped)
            })
            .collect()
    }

    fn fed(reports: &[Progress]) -> Pace {
        let mut pace = Pace::default();
        for progress in reports {
            pace.observe(progress);
        }
        pace
    }

    proptest! {
        #![proptest_config(config())]

        /// A time left is told only once some report of the same total,
        /// stamped at least 30 s before the latest by the daemon's clock,
        /// lies a hundredth of the total behind it, and never once the
        /// total is reached. The latest's count is the highest of the
        /// reports of its total heard in a row at its instant.
        #[test]
        fn no_time_left_is_told_before_its_gates_pass(moves in moves()) {
            let reports = reports(0, 0, &moves);
            if fed(&reports).left().is_some() {
                let stamped: Vec<&Progress> =
                    reports.iter().filter(|progress| progress.reported_at.is_some()).collect();
                let latest = stamped.last().expect("a told time left has a stamped report");
                let current = stamped
                    .iter()
                    .rev()
                    .take_while(|progress| {
                        progress.reported_at == latest.reported_at && progress.total == latest.total
                    })
                    .map(|progress| progress.current)
                    .max()
                    .unwrap_or(latest.current);
                let total = latest.total.unwrap_or_default();
                prop_assert!(current < total);
                let gated = stamped.iter().any(|earlier| {
                    earlier.total == latest.total
                        && earlier.reported_at.zip(latest.reported_at).is_some_and(|(then, now)| {
                            now.as_second() - then.as_second() >= 30
                        })
                        && current.checked_sub(earlier.current).is_some_and(|done| {
                            u128::from(done) * 100 >= u128::from(total)
                        })
                });
                prop_assert!(gated, "a time left before its gates: {reports:?}");
            }
        }

        /// The report just heard, heard again, changes nothing.
        #[test]
        fn a_report_heard_again_changes_nothing(moves in moves(), which in any::<Index>()) {
            let reports = reports(0, 0, &moves);
            let at = which.index(reports.len());
            let mut again = reports.clone();
            again.insert(at + 1, reports[at]);
            prop_assert_eq!(fed(&again), fed(&reports));
        }

        /// Reports without `at` change no measure, and are told with no
        /// time left.
        #[test]
        fn a_report_without_at_measures_nothing(moves in moves()) {
            let reports = reports(0, 0, &moves);
            let stamped: Vec<Progress> =
                reports.iter().copied().filter(|progress| progress.reported_at.is_some()).collect();
            prop_assert_eq!(fed(&reports), fed(&stamped));
            let mut teller = Teller::default();
            for (heard, progress) in (0_u64..).zip(&reports) {
                if let Next::Tell(told) = teller.report(*progress, Duration::from_secs(60 * heard))
                    && progress.reported_at.is_none()
                {
                    prop_assert_eq!(told.measure.and_then(|measure| measure.left), None);
                }
            }
        }

        /// A lower count at the latest's `at` changes nothing: the latest
        /// keeps the higher count.
        #[test]
        fn a_lower_count_at_the_same_instant_changes_nothing(
            before in moves(),
            lower in 1_u64..=100,
        ) {
            let before = reports(0, 100, &before);
            let Some(latest) = before.iter().rev().find(|progress| progress.reported_at.is_some()).copied() else {
                return Ok(());
            };
            let mut all = before.clone();
            all.push(Progress { current: latest.current.saturating_sub(lower), ..latest });
            prop_assert_eq!(fed(&all), fed(&before));
        }

        /// An `at` that goes back starts a new measure: nothing heard
        /// before it counts.
        #[test]
        fn a_report_that_goes_back_starts_a_new_measure(
            before in moves(),
            after in moves(),
            back_seconds in 1_i64..=60,
        ) {
            let before = reports(0, 100, &before);
            let Some(latest) = before.iter().rev().find_map(|progress| progress.reported_at.map(|at| (at, progress.current))) else {
                return Ok(());
            };
            let (at, current) = latest;
            let back = reading(at.as_second() - 1_793_354_400 - back_seconds, current, TOTAL, true);
            let seconds = back.reported_at.map_or(0, |at| at.as_second() - 1_793_354_400);
            let mut fresh = vec![back];
            fresh.extend(reports(seconds, back.current, &after));
            let mut all = before;
            all.extend(fresh.iter().copied());
            prop_assert_eq!(fed(&all), fed(&fresh));
        }
    }
}
