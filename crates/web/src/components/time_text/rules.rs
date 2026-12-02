//! What an instant reads as (#1882), decided on the host: its age against
//! the page's clock, in whole minutes, hours or days, never seconds.

use api::MsgArg;
use l10n::msg;

use crate::wording::Words;

/// A minute, an hour and a day, in milliseconds.
const MINUTE_MS: u64 = 60_000;
const HOUR_MS: u64 = 60 * MINUTE_MS;
const DAY_MS: u64 = 24 * HOUR_MS;

/// The unit an age is counted in: the largest that counts it as at least
/// one, up to days.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Unit {
    Minute,
    Hour,
    Day,
}

/// How far an instant stands from the page's clock: `count` whole `unit`s,
/// `ahead` of it or before it. Zero minutes is less than half a minute
/// either way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Age {
    pub(crate) ahead: bool,
    pub(crate) count: u64,
    pub(crate) unit: Unit,
}

/// The age of the instant `at_ms` against the page's clock `now_ms`, both
/// in ms since the Unix epoch: the distance rounded to the nearest whole
/// minute while under an hour, to the nearest hour while under a day, and
/// to the nearest day beyond, so it reads "1 hour" from 59 minutes and a
/// half, and "1 day" from 23 hours and a half.
pub(crate) fn age(at_ms: i64, now_ms: i64) -> Age {
    let apart = i128::from(at_ms) - i128::from(now_ms);
    let distance = u64::try_from(apart.unsigned_abs()).unwrap_or(u64::MAX);
    let rounded = |unit: u64| distance.saturating_add(unit / 2) / unit;
    let (count, unit) = match (rounded(MINUTE_MS), rounded(HOUR_MS)) {
        (minutes, _) if minutes < 60 => (minutes, Unit::Minute),
        (_, hours) if hours < 24 => (hours, Unit::Hour),
        _ => (rounded(DAY_MS), Unit::Day),
    };
    Age {
        ahead: apart > 0,
        count,
        unit,
    }
}

/// The age of `at` (RFC 3339) against `now_ms`; none when `at` can't be
/// read.
pub(crate) fn age_of(at: &str, now_ms: i64) -> Option<Age> {
    let at_ms = at.parse::<jiff::Timestamp>().ok()?.as_millisecond();
    Some(age(at_ms, now_ms))
}

/// What `age` reads as: "2 days ago", "in 40 minutes", "just now".
pub(crate) fn words(age: Age) -> Words {
    let id = match (age.unit, age.ahead) {
        (Unit::Minute, false) if age.count == 0 => msg::UI_TIME_TEXT_JUST_NOW,
        (Unit::Minute, true) if age.count == 0 => msg::UI_TIME_TEXT_IN_A_MOMENT,
        (Unit::Minute, false) => msg::UI_TIME_TEXT_MINUTES_AGO,
        (Unit::Minute, true) => msg::UI_TIME_TEXT_IN_MINUTES,
        (Unit::Hour, false) => msg::UI_TIME_TEXT_HOURS_AGO,
        (Unit::Hour, true) => msg::UI_TIME_TEXT_IN_HOURS,
        (Unit::Day, false) => msg::UI_TIME_TEXT_DAYS_AGO,
        (Unit::Day, true) => msg::UI_TIME_TEXT_IN_DAYS,
    };
    let args = if age.count == 0 && age.unit == Unit::Minute {
        Vec::new()
    } else {
        vec![("count", MsgArg::Count(age.count))]
    };
    Words { id, args }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW_MS: i64 = 1_795_248_000_000;

    fn before(ms: u64) -> Age {
        age(NOW_MS - i64::try_from(ms).unwrap(), NOW_MS)
    }

    fn after(ms: u64) -> Age {
        age(NOW_MS + i64::try_from(ms).unwrap(), NOW_MS)
    }

    fn ago(count: u64, unit: Unit) -> Age {
        Age {
            ahead: false,
            count,
            unit,
        }
    }

    fn ahead(count: u64, unit: Unit) -> Age {
        Age {
            ahead: true,
            count,
            unit,
        }
    }

    /// Under half a minute either way is no minute at all; from half a
    /// minute it counts one.
    #[test]
    fn under_half_a_minute_is_none_and_half_a_minute_is_one() {
        assert_eq!(age(NOW_MS, NOW_MS), ago(0, Unit::Minute));
        assert_eq!(before(29_999), ago(0, Unit::Minute));
        assert_eq!(after(29_999), ahead(0, Unit::Minute));
        assert_eq!(before(30_000), ago(1, Unit::Minute));
        assert_eq!(after(30_000), ahead(1, Unit::Minute));
    }

    /// Minutes round to the nearest, up to the hour, which the last half
    /// minute before it reads as.
    #[test]
    fn minutes_round_to_the_nearest_until_the_hour() {
        assert_eq!(after(40 * MINUTE_MS), ahead(40, Unit::Minute));
        assert_eq!(after(40 * MINUTE_MS - 1), ahead(40, Unit::Minute));
        assert_eq!(before(40 * MINUTE_MS + 29_999), ago(40, Unit::Minute));
        assert_eq!(before(40 * MINUTE_MS + 30_000), ago(41, Unit::Minute));
        assert_eq!(before(HOUR_MS - 30_001), ago(59, Unit::Minute));
        assert_eq!(before(HOUR_MS - 30_000), ago(1, Unit::Hour));
        assert_eq!(after(HOUR_MS), ahead(1, Unit::Hour));
    }

    /// Hours round to the nearest, up to the day, which the last half hour
    /// before it reads as.
    #[test]
    fn hours_round_to_the_nearest_until_the_day() {
        assert_eq!(before(HOUR_MS + 30 * MINUTE_MS - 1), ago(1, Unit::Hour));
        assert_eq!(before(HOUR_MS + 30 * MINUTE_MS), ago(2, Unit::Hour));
        assert_eq!(after(DAY_MS - 30 * MINUTE_MS - 1), ahead(23, Unit::Hour));
        assert_eq!(after(DAY_MS - 30 * MINUTE_MS), ahead(1, Unit::Day));
        assert_eq!(before(DAY_MS), ago(1, Unit::Day));
    }

    /// Days round to the nearest, with no larger unit after them.
    #[test]
    fn days_round_to_the_nearest_with_no_larger_unit() {
        assert_eq!(before(2 * DAY_MS), ago(2, Unit::Day));
        assert_eq!(before(DAY_MS + 12 * HOUR_MS - 1), ago(1, Unit::Day));
        assert_eq!(before(DAY_MS + 12 * HOUR_MS), ago(2, Unit::Day));
        assert_eq!(after(400 * DAY_MS), ahead(400, Unit::Day));
    }

    /// The farthest instants either side of the clock still read, as days.
    #[test]
    fn the_farthest_instants_read_as_days() {
        assert_eq!(age(i64::MIN, i64::MAX).unit, Unit::Day);
        assert!(age(i64::MAX, i64::MIN).ahead);
    }

    #[test]
    fn an_instant_reads_its_age_and_one_that_does_not_parse_has_none() {
        let at = "2026-11-19T08:00:00Z";
        assert_eq!(age_of(at, NOW_MS), Some(ago(2, Unit::Day)));
        assert_eq!(
            age_of("2026-11-21T08:40:00Z", NOW_MS),
            Some(ahead(40, Unit::Minute))
        );
        assert_eq!(age_of("yesterday", NOW_MS), None);
    }

    /// Each unit reads in its own message, either way, counted; no minute
    /// reads as a moment, without a count.
    #[test]
    fn each_unit_reads_in_its_own_message_either_way() {
        let counted = |id, count| Words {
            id,
            args: vec![("count", MsgArg::Count(count))],
        };
        assert_eq!(
            words(ago(2, Unit::Day)),
            counted(msg::UI_TIME_TEXT_DAYS_AGO, 2)
        );
        assert_eq!(
            words(ago(3, Unit::Hour)),
            counted(msg::UI_TIME_TEXT_HOURS_AGO, 3)
        );
        assert_eq!(
            words(ago(5, Unit::Minute)),
            counted(msg::UI_TIME_TEXT_MINUTES_AGO, 5)
        );
        assert_eq!(
            words(ahead(40, Unit::Minute)),
            counted(msg::UI_TIME_TEXT_IN_MINUTES, 40)
        );
        assert_eq!(
            words(ahead(1, Unit::Hour)),
            counted(msg::UI_TIME_TEXT_IN_HOURS, 1)
        );
        assert_eq!(
            words(ahead(6, Unit::Day)),
            counted(msg::UI_TIME_TEXT_IN_DAYS, 6)
        );
        let said = |id| Words {
            id,
            args: Vec::new(),
        };
        assert_eq!(
            words(ago(0, Unit::Minute)),
            said(msg::UI_TIME_TEXT_JUST_NOW)
        );
        assert_eq!(
            words(ahead(0, Unit::Minute)),
            said(msg::UI_TIME_TEXT_IN_A_MOMENT)
        );
    }
}
