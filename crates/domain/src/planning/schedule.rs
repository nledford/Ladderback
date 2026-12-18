//! When a plan runs (technical design §5, §6.1): a cron expression or an
//! interval, and what an agent does when the moment has passed or isn't
//! convenient.

use croner::parser::{CronParser, Seconds, Year};
use jiff::civil::DateTime;
use jiff::tz::{AmbiguousOffset, Offset, TimeZone};
use jiff::{SignedDuration, Timestamp};

use super::duration::{length_of, within_limits};
use super::{InvalidValue, MAX_DURATION, ValueKind, format_duration};

/// The most bytes a cron expression takes. Every value of every field, listed
/// one by one, fits in 360; the cap bounds what the parser is handed.
pub const MAX_CRON_BYTES: usize = 512;

/// A cron expression in `croner`'s syntax, as it was written: five fields
/// (minute, hour, day of month, month, day of week), or one of the nicknames
/// such as `@daily`. A field for seconds or for a year is refused: a backup
/// has no use for either, and refusing now leaves them to be allowed later
/// without breaking a file that was valid. So is an expression that never
/// fires, such as `0 0 31 2 *`: a plan that can't run is a mistake, and the
/// scheduler would otherwise search for its next moment in vain.
///
/// Which instants it matches, and in which time zone, is for the scheduler
/// (§5); this holds only that the expression can be read, and fires.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CronExpression(String);

impl CronExpression {
    pub fn parse(text: &str) -> Result<Self, InvalidValue> {
        let refused = || InvalidValue::new(ValueKind::Cron, text);
        if text.len() > MAX_CRON_BYTES {
            return Err(refused());
        }
        let cron = parser().parse(text).map_err(|_| refused())?;
        // A leap year, so that `0 0 29 2 *` has a next moment; the search
        // gives up at a year of croner's choosing, and that is a refusal.
        let from = jiff::civil::date(2024, 1, 1).at(0, 0, 0, 0);
        cron.find_next_occurrence(&from, true)
            .map(|_| Self(text.to_owned()))
            .map_err(|_| refused())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The expression's first moment strictly after `after`, read on the
    /// wall clock of `zone` (§5). A wall-clock time the zone skips, as when
    /// the clocks go forward, runs at the instant the clock jumps, and every
    /// moment in the skipped stretch runs then, once. A wall-clock time the
    /// zone repeats, as when the clocks go back, runs once, the first time
    /// round.
    pub fn next_after(&self, after: Timestamp, zone: &TimeZone) -> Result<Timestamp, NoNextRun> {
        // The expression was read once already; reading it again can't fail.
        let cron = parser().parse(&self.0).map_err(|_| NoNextRun)?;
        // croner walks the plain wall clock, which knows no time zone, and
        // the moment it finds is given its instant here. That instant never
        // comes before the instant of an earlier moment. Every moment up to
        // `after`'s own wall-clock time has an instant at or before `after`,
        // and so, when `after` is the second time round of a stretch the
        // clocks repeat, does every moment left in that stretch: they ran the
        // first time round, so the search starts where the stretch ends.
        let wall = zone.to_datetime(after);
        let (from, inclusive) = match repeat_end(zone, after, wall)? {
            Some(end) => (end, true),
            None => (wall, false),
        };
        let moment = cron
            .find_next_occurrence(&from, inclusive)
            .map_err(|_| NoNextRun)?;
        first_instant(zone, moment)
    }
}

/// The parser of every cron expression: five fields, as [`CronExpression`]
/// says.
fn parser() -> CronParser {
    CronParser::builder()
        .seconds(Seconds::Disallowed)
        .year(Year::Disallowed)
        .build()
}

/// The instant a moment at the wall-clock time `moment` runs at in `zone`:
/// its only instant; the first of two, when the clocks go back and repeat
/// it; and the instant they jump, when they go forward past it.
fn first_instant(zone: &TimeZone, moment: DateTime) -> Result<Timestamp, NoNextRun> {
    let ambiguous = zone.to_ambiguous_timestamp(moment);
    // For a skipped time, the earlier instant reads it with the offset from
    // after the jump, which puts it before the jump.
    let earlier = ambiguous.earlier().map_err(|_| NoNextRun)?;
    match ambiguous.offset() {
        AmbiguousOffset::Gap { after, .. } => change_to(zone, earlier, after),
        AmbiguousOffset::Unambiguous { .. } | AmbiguousOffset::Fold { .. } => Ok(earlier),
    }
}

/// Where the wall-clock stretch the clocks repeat ends, when `after`, at
/// `wall` on the wall clock, is in that stretch the second time round.
fn repeat_end(
    zone: &TimeZone,
    after: Timestamp,
    wall: DateTime,
) -> Result<Option<DateTime>, NoNextRun> {
    let ambiguous = zone.to_ambiguous_timestamp(wall);
    let AmbiguousOffset::Fold {
        before,
        after: back,
    } = ambiguous.offset()
    else {
        return Ok(None);
    };
    let first_time_round = ambiguous.earlier().map_err(|_| NoNextRun)?;
    if first_time_round == after {
        return Ok(None);
    }
    // The stretch ends at the wall-clock time the clocks went back from.
    let change = change_to(zone, first_time_round, back)?;
    Ok(Some(before.to_datetime(change)))
}

/// The first change of the clocks after `instant` that sets them to `offset`.
fn change_to(zone: &TimeZone, instant: Timestamp, offset: Offset) -> Result<Timestamp, NoNextRun> {
    zone.following(instant)
        .find(|change| change.offset() == offset)
        .map(|change| change.timestamp())
        .ok_or(NoNextRun)
}

/// The shortest interval a plan may run at: 1 minute, a cron expression's
/// finest step. A shorter one is a typo: a backup every few seconds would
/// only queue behind itself.
pub const MIN_INTERVAL: SignedDuration = SignedDuration::from_mins(1);

/// How long a backup has, after the run a plan missed, to make up for it
/// before the plan is overdue (§3.1, decision 243): a laptop that wakes and
/// catches up within it isn't flagged.
pub const OVERDUE_GRACE: SignedDuration = SignedDuration::from_hours(1);

/// What a plan's overdue instant counts from (§3.1, decision 243): its last
/// successful backup, from when its run started to when it ended, or one
/// instant, such as when the plan was first scheduled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CountedFrom {
    /// When the run started, as the scheduler counts it: the instant it
    /// fired, which is when its backup was queued.
    pub started: Timestamp,
    pub ended: Timestamp,
}

impl CountedFrom {
    /// Counted from the one instant `at`.
    pub const fn instant(at: Timestamp) -> Self {
        Self {
            started: at,
            ended: at,
        }
    }

    /// Counted from no earlier than `scheduled`, when the plan was first
    /// scheduled: no run was due before the plan had a schedule (decision
    /// 198, point 3).
    #[must_use]
    pub fn no_earlier_than(self, scheduled: Timestamp) -> Self {
        Self {
            started: self.started.max(scheduled),
            ended: self.ended.max(scheduled),
        }
    }
}

/// How long after a run starts the next one is due, for a plan that runs
/// "every 6 h" rather than on a cron expression. Real time: a change of the
/// clocks for daylight saving time neither shortens nor lengthens it. At
/// least [`MIN_INTERVAL`] and at most [`MAX_DURATION`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Interval(SignedDuration);

impl Interval {
    pub fn new(interval: SignedDuration) -> Result<Self, InvalidValue> {
        if interval < MIN_INTERVAL || interval > MAX_DURATION {
            Err(InvalidValue::new(
                ValueKind::Interval,
                format_duration(interval),
            ))
        } else {
            Ok(Self(interval))
        }
    }

    /// Reads an interval written as a length of time is (`6h`, `90 minutes`,
    /// `1d 12h`). Text that is no length of time, and one out of the limits
    /// [`Interval::new`] holds, are each refused as
    /// [`ValueKind::Interval`], with the text as written.
    pub fn parse(text: &str) -> Result<Self, InvalidValue> {
        length_of(text)
            .and_then(|length| Self::new(length).ok())
            .ok_or_else(|| InvalidValue::new(ValueKind::Interval, text))
    }

    pub fn get(self) -> SignedDuration {
        self.0
    }
}

/// What a schedule's moments are: those of a cron expression, or one
/// interval after each run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Cadence {
    Cron(CronExpression),
    Every(Interval),
}

impl From<CronExpression> for Cadence {
    fn from(cron: CronExpression) -> Self {
        Self::Cron(cron)
    }
}

impl From<Interval> for Cadence {
    fn from(interval: Interval) -> Self {
        Self::Every(interval)
    }
}

impl Cadence {
    /// The first moment strictly after `after`: a cron expression's next
    /// moment on the wall clock of `zone`, or the interval after `after`.
    pub fn moment_after(&self, after: Timestamp, zone: &TimeZone) -> Result<Timestamp, NoNextRun> {
        match self {
            Self::Cron(cron) => cron.next_after(after, zone),
            Self::Every(interval) => after.checked_add(interval.get()).map_err(|_| NoNextRun),
        }
    }

    /// The moment of the run a plan may miss after the run `since`: the
    /// schedule's first moment strictly after the run ended, since a run
    /// still going at a moment stands in for that moment's run. A cron
    /// expression's moments are fixed on the wall clock of `zone`; an
    /// interval's are counted from when the run started, as the scheduler
    /// counts them, `started + k × interval`, one interval on at the
    /// earliest. The count is a division, never a loop.
    fn moment_after_run(
        &self,
        since: CountedFrom,
        zone: &TimeZone,
    ) -> Result<Timestamp, NoNextRun> {
        match self {
            Self::Cron(cron) => cron.next_after(since.ended, zone),
            Self::Every(interval) => {
                let step = interval.get().as_nanos();
                let ran = since.started.duration_until(since.ended).as_nanos().max(0);
                let after = ran
                    .checked_div(step)
                    .and_then(|whole| whole.checked_add(1))
                    .and_then(|count| count.checked_mul(step))
                    .and_then(SignedDuration::try_from_nanos_i128)
                    .ok_or(NoNextRun)?;
                since.started.checked_add(after).map_err(|_| NoNextRun)
            }
        }
    }
}

/// A schedule has no moment left that an instant can hold: its next one is
/// past the year 5000, where the search for one gives up, or past the last
/// instant `jiff` knows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NoNextRun;

impl std::fmt::Display for NoNextRun {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the schedule has no next run")
    }
}

impl std::error::Error for NoNextRun {}

/// The time zone a schedule's cron expression is read in, when it isn't the
/// machine's local time (§5): `UTC`, or a zone of the IANA time zone
/// database by its name. An `every` schedule may name one too, and it plays
/// no part there: an interval is real time (decision 60).
///
/// The domain reads no database: the adapter that read the name looks it up
/// and hands over the zone it found, which keeps the name the database
/// spells it with.
///
/// Two are equal when they name the same zone: the rules a zone was loaded
/// with depend on the copy of the database that was read (the system's, or
/// the one built in), and a configuration names the zone, not its rules.
#[derive(Clone, Debug)]
pub struct ScheduleZone {
    name: String,
    zone: TimeZone,
}

impl PartialEq for ScheduleZone {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name
    }
}

impl Eq for ScheduleZone {}

impl ScheduleZone {
    /// `zone` as a schedule's zone, under the name it has in the database it
    /// was looked up in (`europe/berlin` was found as `Europe/Berlin`). A
    /// zone with no such name, a fixed offset (`+02:00`), a POSIX TZ string
    /// or the database's "unknown", names no zone, and `written`, the text
    /// it was read from, is refused as [`ValueKind::TimeZone`].
    pub fn new(written: &str, zone: TimeZone) -> Result<Self, InvalidValue> {
        let name = zone
            .iana_name()
            .ok_or_else(|| InvalidValue::new(ValueKind::TimeZone, written))?
            .to_owned();
        Ok(Self { name, zone })
    }

    /// The zone's name as the database spells it, which is how it is written.
    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn zone(&self) -> &TimeZone {
        &self.zone
    }
}

/// When a plan runs, and how it behaves when the moment is missed or isn't
/// convenient. Built from its cron expression or interval, with the defaults
/// of §6.1 for the rest: the machine's local time, no jitter, a run that was
/// missed is made up for once, and any power source will do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Schedule {
    cadence: Cadence,
    zone: Option<ScheduleZone>,
    jitter: Option<SignedDuration>,
    catch_up: bool,
    on_ac_power: bool,
}

impl Schedule {
    pub fn new(cadence: impl Into<Cadence>) -> Self {
        Self {
            cadence: cadence.into(),
            zone: None,
            jitter: None,
            catch_up: true,
            on_ac_power: false,
        }
    }

    /// Reads the cron expression on the wall clock of `zone` rather than the
    /// machine's local time (§5).
    pub fn with_zone(self, zone: ScheduleZone) -> Self {
        Self {
            zone: Some(zone),
            ..self
        }
    }

    /// Spreads runs over up to `jitter` after the expression's moment, so
    /// that machines on the same expression don't all start at once. Not below
    /// zero and at most [`MAX_DURATION`].
    pub fn with_jitter(self, jitter: SignedDuration) -> Result<Self, InvalidValue> {
        let jitter = within_limits(jitter)?;
        Ok(Self {
            jitter: Some(jitter),
            ..self
        })
    }

    /// Whether a run missed while the agent was off or asleep is made up for
    /// once the agent is back (§5).
    pub fn with_catch_up(self, catch_up: bool) -> Self {
        Self { catch_up, ..self }
    }

    /// Whether a run waits for the machine to be on AC power (§5).
    pub fn with_on_ac_power(self, on_ac_power: bool) -> Self {
        Self {
            on_ac_power,
            ..self
        }
    }

    pub fn cadence(&self) -> &Cadence {
        &self.cadence
    }

    /// The cron expression, for a schedule that has one.
    pub fn cron(&self) -> Option<&CronExpression> {
        match &self.cadence {
            Cadence::Cron(cron) => Some(cron),
            Cadence::Every(_) => None,
        }
    }

    /// The time zone the schedule names; `None` for the machine's local
    /// time.
    pub fn zone(&self) -> Option<&ScheduleZone> {
        self.zone.as_ref()
    }

    pub fn jitter(&self) -> Option<SignedDuration> {
        self.jitter
    }

    pub fn catch_up(&self) -> bool {
        self.catch_up
    }

    pub fn on_ac_power(&self) -> bool {
        self.on_ac_power
    }

    /// When a plan on this schedule becomes overdue (§3.1, decision 243),
    /// counting from `since`: its last successful backup, or, before it had
    /// one, when it was first scheduled. The run the plan may miss is the
    /// schedule's first moment after `since` ended, an interval's counted
    /// from when `since` started, as the scheduler counts it; jitter may
    /// start that run as late as just before the moment after it; and a
    /// backup has [`OVERDUE_GRACE`] from then to make up for it, as a laptop
    /// that wakes and catches up does. None when the schedule has no moment
    /// left (with jitter, none after the missed one either), or the instant
    /// is past the last one there is. A cron expression is read on the wall
    /// clock of the schedule's zone, or else of `machine`.
    pub fn overdue_at(&self, machine: &TimeZone, since: CountedFrom) -> Option<Timestamp> {
        let zone = self.zone.as_ref().map_or(machine, ScheduleZone::zone);
        let missed = self.cadence.moment_after_run(since, zone).ok()?;
        // The delay the scheduler may draw for the missed moment's run: the
        // jitter, cut short of the moment after it (`next_run`'s stretch).
        let delay = match self.jitter {
            None => SignedDuration::ZERO,
            Some(jitter) => {
                let next = self.cadence.moment_after(missed, zone).ok()?;
                let gap = missed
                    .duration_until(next)
                    .checked_sub(SignedDuration::from_millis(1))?;
                jitter.min(gap)
            }
        };
        missed
            .checked_add(delay)
            .and_then(|run| run.checked_add(OVERDUE_GRACE))
            .ok()
    }
}

#[cfg(test)]
mod tests {
    use std::assert_matches;

    use jiff::tz::TimeZoneDatabase;

    use super::*;

    impl Schedule {
        /// Whether a plan on this schedule, counted from `since`, is
        /// overdue at `now`: its [`overdue_at`](Self::overdue_at) has come.
        fn is_overdue(&self, machine: &TimeZone, since: Timestamp, now: Timestamp) -> bool {
            self.overdue_at(machine, CountedFrom::instant(since))
                .is_some_and(|due| due <= now)
        }
    }

    fn cron(text: &str) -> CronExpression {
        CronExpression::parse(text).unwrap()
    }

    fn at(text: &str) -> Timestamp {
        text.parse().unwrap()
    }

    fn zone(name: &str) -> TimeZone {
        TimeZone::get(name).unwrap()
    }

    /// The moment of `expression` after `after`, on the wall clock of `zone`.
    fn next(expression: &str, after: &str, zone_name: &str) -> Timestamp {
        cron(expression)
            .next_after(at(after), &zone(zone_name))
            .unwrap()
    }

    #[test]
    fn a_cron_expression_has_five_fields_or_is_a_nickname() {
        for text in [
            "0 * * * *",
            "*/5 * * * *",
            "0 3 * * 0",
            "30 2 1 1 *",
            "0 9-17 * * MON-FRI",
            "15,45 */6 1-7 jan,jul sun",
            "0 0 L * *",
            // Rare is not never: this one fires once every four years.
            "0 0 29 2 *",
            "@hourly",
            "@daily",
            "@weekly",
            "@monthly",
            "@yearly",
        ] {
            assert_eq!(CronExpression::parse(text).unwrap().as_str(), text);
        }
    }

    #[test]
    fn anything_else_is_not_a_cron_expression() {
        for text in [
            "",
            "   ",
            "soon",
            "* * * *",
            "61 * * * *",
            "0 24 * * *",
            "0 * 32 * *",
            "0 * * 13 *",
            "0 * * * 8",
            "*/0 * * * *",
            "@reboot",
            // A field for seconds, and one for a year, are not allowed.
            "0 0 * * * *",
            "0 0 0 * * * 2030",
            // Well-formed, and never fires: no February has a 30th or 31st,
            // and no April, June, September or November a 31st.
            "0 0 30 2 *",
            "0 0 31 2 *",
            "0 0 31 4 *",
            "0 0 31 6,9,11 *",
        ] {
            assert_eq!(
                CronExpression::parse(text),
                Err(InvalidValue::new(ValueKind::Cron, text)),
                "{text:?}"
            );
        }
    }

    #[test]
    fn a_day_or_month_name_or_an_l_where_it_doesnt_belong_is_not_a_cron_expression() {
        for text in [
            // A month's name in the day-of-week field, a day's in the minutes.
            "0 0 * * jan",
            "mon * * * *",
            // "L" in the day-of-week field says the last of which weekday.
            "0 0 1 * L",
            "0 0 * * 1,L",
        ] {
            assert_eq!(
                CronExpression::parse(text),
                Err(InvalidValue::new(ValueKind::Cron, text)),
                "{text:?}"
            );
        }
    }

    #[test]
    fn a_cron_expression_is_at_most_512_bytes() {
        let padded = |bytes: usize| format!("{:<bytes$}", "0 * * * *");
        let widest = padded(512);
        let one_over = padded(513);
        assert_eq!(widest.len(), 512);
        assert_eq!(
            CronExpression::parse(&widest).unwrap().as_str(),
            widest.as_str()
        );
        assert_eq!(
            CronExpression::parse(&one_over),
            Err(InvalidValue::new(ValueKind::Cron, one_over.as_str()))
        );
    }

    #[test]
    fn a_schedule_that_says_nothing_else_catches_up_and_runs_on_any_power() {
        let schedule = Schedule::new(cron("0 * * * *"));
        assert_eq!(
            schedule.cron().map(CronExpression::as_str),
            Some("0 * * * *")
        );
        assert_eq!(schedule.jitter(), None);
        assert!(schedule.catch_up());
        assert!(!schedule.on_ac_power());
    }

    #[test]
    fn a_schedule_keeps_what_it_was_told() {
        let schedule = Schedule::new(cron("0 3 * * 0"))
            .with_jitter(SignedDuration::from_mins(5))
            .unwrap()
            .with_catch_up(false)
            .with_on_ac_power(true);
        assert_eq!(
            schedule.cron().map(CronExpression::as_str),
            Some("0 3 * * 0")
        );
        assert_eq!(schedule.jitter(), Some(SignedDuration::from_mins(5)));
        assert!(!schedule.catch_up());
        assert!(schedule.on_ac_power());

        let back_again = schedule.with_catch_up(true).with_on_ac_power(false);
        assert!(back_again.catch_up());
        assert!(!back_again.on_ac_power());
    }

    #[test]
    fn a_jitter_is_zero_or_more_and_at_most_366_days() {
        let second = SignedDuration::from_secs(1);
        for fine in [SignedDuration::ZERO, second, MAX_DURATION] {
            let schedule = Schedule::new(cron("@daily")).with_jitter(fine).unwrap();
            assert_eq!(schedule.jitter(), Some(fine));
        }
        for refused in [-second, MAX_DURATION + second] {
            assert_matches!(
                Schedule::new(cron("@daily")).with_jitter(refused),
                Err(InvalidValue {
                    kind: ValueKind::Duration,
                    ..
                })
            );
        }
    }

    #[test]
    fn a_schedule_runs_on_a_cron_expression_or_an_interval() {
        let on_cron = Schedule::new(cron("@daily"));
        assert_eq!(on_cron.cadence(), &Cadence::Cron(cron("@daily")));
        assert_eq!(on_cron.cron(), Some(&cron("@daily")));

        let every = Interval::new(SignedDuration::from_hours(6)).unwrap();
        let on_interval = Schedule::new(every);
        assert_eq!(on_interval.cadence(), &Cadence::Every(every));
        assert_eq!(on_interval.cron(), None);
        assert!(on_interval.catch_up());
    }

    #[test]
    fn an_interval_is_one_minute_to_366_days() {
        for fine in [MIN_INTERVAL, SignedDuration::from_hours(6), MAX_DURATION] {
            assert_eq!(Interval::new(fine).unwrap().get(), fine);
        }
        let nanosecond = SignedDuration::from_nanos(1);
        for refused in [
            SignedDuration::ZERO,
            -MIN_INTERVAL,
            MIN_INTERVAL - nanosecond,
            MAX_DURATION + nanosecond,
        ] {
            assert_eq!(
                Interval::new(refused),
                Err(InvalidValue::new(
                    ValueKind::Interval,
                    super::super::format_duration(refused)
                )),
                "{refused:?}"
            );
        }
    }

    #[test]
    fn an_interval_is_written_as_a_length_of_time() {
        for (text, length) in [
            ("6h", SignedDuration::from_hours(6)),
            ("1m", MIN_INTERVAL),
            ("90 minutes", SignedDuration::from_mins(90)),
            ("1d 12h", SignedDuration::from_hours(36)),
            ("366 days", MAX_DURATION),
        ] {
            assert_eq!(Interval::parse(text).unwrap().get(), length, "{text:?}");
        }
    }

    #[test]
    fn an_interval_that_is_no_length_of_time_or_out_of_its_limits_is_refused_as_an_interval() {
        for text in [
            "",
            "soon",
            "1 parsec",
            "-6h",
            "1 month",
            "59s",
            "0s",
            "366 days 1ns",
            "367 days",
            "1000000 years",
        ] {
            assert_eq!(
                Interval::parse(text),
                Err(InvalidValue::new(ValueKind::Interval, text)),
                "{text:?}"
            );
        }
    }

    fn named(name: &str) -> ScheduleZone {
        let zone = TimeZoneDatabase::bundled().get(name).unwrap();
        ScheduleZone::new(name, zone).unwrap()
    }

    #[test]
    fn a_schedule_zone_keeps_the_name_its_zone_has_in_the_database() {
        for (written, name) in [
            ("utc", "UTC"),
            ("europe/BERLIN", "Europe/Berlin"),
            (
                "America/Argentina/Buenos_Aires",
                "America/Argentina/Buenos_Aires",
            ),
            ("Etc/GMT+5", "Etc/GMT+5"),
        ] {
            let zone = TimeZoneDatabase::bundled().get(written).unwrap();
            let found = ScheduleZone::new(written, zone).unwrap();
            assert_eq!(found.name(), name, "{written:?}");
            assert_eq!(found.zone().iana_name(), Some(name), "{written:?}");
        }
        let utc = ScheduleZone::new("UTC", TimeZone::UTC).unwrap();
        assert_eq!((utc.name(), utc.zone()), ("UTC", &TimeZone::UTC));
    }

    #[test]
    fn a_zone_with_no_name_in_the_database_is_refused() {
        for (written, zone) in [
            ("+02:00", TimeZone::fixed(Offset::constant(2))),
            (
                "EST5EDT,M3.2.0,M11.1.0",
                TimeZone::posix("EST5EDT,M3.2.0,M11.1.0").unwrap(),
            ),
            ("Etc/Unknown", TimeZone::unknown()),
        ] {
            assert_eq!(
                ScheduleZone::new(written, zone),
                Err(InvalidValue::new(ValueKind::TimeZone, written)),
                "{written:?}"
            );
        }
    }

    #[test]
    fn two_schedule_zones_are_equal_when_they_name_the_same_zone() {
        assert_eq!(named("Europe/Berlin"), named("europe/berlin"));
        assert_ne!(named("Europe/Berlin"), named("Europe/Paris"));
    }

    #[test]
    fn a_schedule_runs_on_the_machines_local_time_unless_it_names_a_zone() {
        let local = Schedule::new(cron("30 2 * * *"));
        assert_eq!(local.zone(), None);
        let berlin = named("Europe/Berlin");
        let zoned = local.with_zone(berlin.clone());
        assert_eq!(zoned.zone(), Some(&berlin));
        assert_eq!(zoned.cron(), Some(&cron("30 2 * * *")));
        assert!(zoned.catch_up());
        // An interval keeps the zone it names, which plays no part in it.
        let every = Schedule::new(Interval::new(SignedDuration::from_hours(6)).unwrap())
            .with_zone(berlin.clone());
        assert_eq!(every.zone(), Some(&berlin));
    }

    #[test]
    fn an_interval_counts_real_time_across_a_change_of_the_clocks() {
        let every = Cadence::Every(Interval::new(SignedDuration::from_hours(6)).unwrap());
        let berlin = zone("Europe/Berlin");
        // 00:30 in winter time, then the clocks go forward an hour at 02:00.
        assert_eq!(
            every.moment_after(at("2026-03-29T00:30+01:00"), &berlin),
            Ok(at("2026-03-29T07:30+02:00"))
        );
        assert_eq!(
            every.moment_after(at("2026-10-25T00:30+02:00"), &berlin),
            Ok(at("2026-10-25T05:30+01:00"))
        );
        assert_eq!(every.moment_after(Timestamp::MAX, &berlin), Err(NoNextRun));
    }

    #[test]
    fn a_cron_cadence_runs_at_the_expression_s_moments() {
        let daily = Cadence::from(cron("0 3 * * *"));
        assert_eq!(
            daily.moment_after(at("2026-06-10T03:00+02:00"), &zone("Europe/Berlin")),
            Ok(at("2026-06-11T03:00+02:00"))
        );
    }

    #[test]
    fn the_next_moment_is_strictly_after_the_instant_given() {
        let berlin = "Europe/Berlin";
        assert_eq!(
            next("0 3 * * *", "2026-06-10T03:00+02:00", berlin),
            at("2026-06-11T03:00+02:00")
        );
        assert_eq!(
            next("0 3 * * *", "2026-06-10T02:59:59.999999999+02:00", berlin),
            at("2026-06-10T03:00+02:00")
        );
        assert_eq!(
            next("0 3 * * *", "2026-06-10T03:00:00.001+02:00", berlin),
            at("2026-06-11T03:00+02:00")
        );
    }

    #[test]
    fn midnight_and_new_year_roll_over_to_the_next_day() {
        assert_eq!(
            next("0 0 * * *", "2026-06-10T23:59:59Z", "UTC"),
            at("2026-06-11T00:00Z")
        );
        assert_eq!(
            next("0 0 * * *", "2026-06-11T00:00Z", "UTC"),
            at("2026-06-12T00:00Z")
        );
        assert_eq!(
            next("0 0 1 1 *", "2026-12-31T23:59:59Z", "UTC"),
            at("2027-01-01T00:00Z")
        );
        assert_eq!(
            next("59 23 31 12 *", "2026-12-31T23:59Z", "UTC"),
            at("2027-12-31T23:59Z")
        );
    }

    #[test]
    fn a_day_a_month_lacks_waits_for_a_month_that_has_it() {
        assert_eq!(
            next("0 0 31 * *", "2026-04-01T00:00Z", "UTC"),
            at("2026-05-31T00:00Z")
        );
        assert_eq!(
            next("0 0 30 * *", "2026-01-31T00:00Z", "UTC"),
            at("2026-03-30T00:00Z")
        );
        assert_eq!(
            next("0 0 L * *", "2026-02-01T00:00Z", "UTC"),
            at("2026-02-28T00:00Z")
        );
        assert_eq!(
            next("0 0 L * *", "2028-02-01T00:00Z", "UTC"),
            at("2028-02-29T00:00Z")
        );
    }

    #[test]
    fn a_day_of_week_range_from_sunday_to_sunday_runs_on_sundays_only() {
        // 2026-06-08 is a Monday.
        assert_eq!(
            next("0 3 * * SUN-SUN", "2026-06-08T03:00Z", "UTC"),
            at("2026-06-14T03:00Z")
        );
        assert_eq!(
            next("0 3 * * SUN-SUN", "2026-06-14T03:00Z", "UTC"),
            at("2026-06-21T03:00Z")
        );
    }

    #[test]
    fn the_leap_day_comes_once_in_four_years() {
        assert_eq!(
            next("0 0 29 2 *", "2026-03-01T00:00Z", "UTC"),
            at("2028-02-29T00:00Z")
        );
        assert_eq!(
            next("0 0 29 2 *", "2028-02-29T00:00Z", "UTC"),
            at("2032-02-29T00:00Z")
        );
    }

    #[test]
    fn a_time_the_clocks_skip_runs_when_they_jump() {
        // Berlin goes from 02:00 winter time to 03:00 summer time.
        let berlin = "Europe/Berlin";
        assert_eq!(
            next("30 2 * * *", "2026-03-28T02:30+01:00", berlin),
            at("2026-03-29T03:00+02:00")
        );
        assert_eq!(
            next("30 2 * * *", "2026-03-29T03:00+02:00", berlin),
            at("2026-03-30T02:30+02:00")
        );
        // Sydney goes from 02:00 standard time to 03:00 summer time in October.
        assert_eq!(
            next("30 2 * * *", "2026-10-03T02:30+10:00", "Australia/Sydney"),
            at("2026-10-04T03:00+11:00")
        );
    }

    #[test]
    fn the_moments_the_clocks_skip_run_once_when_they_jump() {
        let berlin = "Europe/Berlin";
        assert_eq!(
            next("*/15 * * * *", "2026-03-29T01:45+01:00", berlin),
            at("2026-03-29T03:00+02:00")
        );
        assert_eq!(
            next("*/15 * * * *", "2026-03-29T03:00+02:00", berlin),
            at("2026-03-29T03:15+02:00")
        );
        // 02:00 is skipped and 03:00 is the jump itself: one run for both.
        assert_eq!(
            next("0 2,3 * * *", "2026-03-29T01:00+01:00", berlin),
            at("2026-03-29T03:00+02:00")
        );
        assert_eq!(
            next("0 2,3 * * *", "2026-03-29T03:00+02:00", berlin),
            at("2026-03-30T02:00+02:00")
        );
    }

    #[test]
    fn a_time_the_clocks_repeat_runs_once_the_first_time_round() {
        // Berlin goes from 03:00 summer time back to 02:00 winter time.
        let berlin = "Europe/Berlin";
        assert_eq!(
            next("30 2 * * *", "2026-10-24T02:30+02:00", berlin),
            at("2026-10-25T02:30+02:00")
        );
        assert_eq!(
            next("30 2 * * *", "2026-10-25T02:30+02:00", berlin),
            at("2026-10-26T02:30+01:00")
        );
    }

    #[test]
    fn the_moments_the_clocks_repeat_run_once() {
        let berlin = "Europe/Berlin";
        assert_eq!(
            next("*/30 * * * *", "2026-10-25T02:00+02:00", berlin),
            at("2026-10-25T02:30+02:00")
        );
        assert_eq!(
            next("*/30 * * * *", "2026-10-25T02:30+02:00", berlin),
            at("2026-10-25T03:00+01:00")
        );
        // From the second time round, whose moments ran the first time.
        assert_eq!(
            next("*/30 * * * *", "2026-10-25T02:15+01:00", berlin),
            at("2026-10-25T03:00+01:00")
        );
        assert_eq!(
            next("0 * * * *", "2026-10-25T01:30+02:00", berlin),
            at("2026-10-25T02:00+02:00")
        );
        assert_eq!(
            next("0 * * * *", "2026-10-25T02:00+02:00", berlin),
            at("2026-10-25T03:00+01:00")
        );
    }

    #[test]
    fn a_zone_without_daylight_saving_time_keeps_its_wall_clock() {
        for (after, then) in [
            ("2026-03-28T02:30+09:00", "2026-03-29T02:30+09:00"),
            ("2026-10-24T02:30+09:00", "2026-10-25T02:30+09:00"),
        ] {
            assert_eq!(next("30 2 * * *", after, "Asia/Tokyo"), at(then));
        }
        assert_eq!(
            next("30 2 * * *", "2026-03-28T02:30Z", "UTC"),
            at("2026-03-29T02:30Z")
        );
    }

    #[test]
    fn an_expression_with_no_moment_left_has_no_next_run() {
        let utc = zone("UTC");
        assert_eq!(
            cron("0 0 1 1 *").next_after(at("5000-01-01T00:00Z"), &utc),
            Err(NoNextRun)
        );
        assert_eq!(
            cron("@daily").next_after(Timestamp::MAX, &utc),
            Err(NoNextRun)
        );
    }

    fn hourly() -> Schedule {
        Schedule::new(cron("0 * * * *"))
    }

    /// Every two hours, so the hour of grace is shorter than the gap to the
    /// next moment and the two can't be taken for each other.
    fn two_hourly() -> Schedule {
        Schedule::new(cron("0 */2 * * *"))
    }

    #[test]
    fn a_plan_is_overdue_only_once_the_hour_after_the_run_it_missed_passed() {
        let utc = zone("UTC");
        let success = at("2027-01-15T05:10:00Z");
        // The first moment after the success (06:00) is the run it missed;
        // a backup has until 07:00 to make up for it, not until 08:00.
        assert!(!two_hourly().is_overdue(&utc, success, at("2027-01-15T06:59:59Z")));
        assert!(two_hourly().is_overdue(&utc, success, at("2027-01-15T07:00:00Z")));
    }

    #[test]
    fn a_success_that_started_on_a_moment_counts_from_the_moment_after_it() {
        let utc = zone("UTC");
        let success = at("2027-01-15T05:00:00Z");
        assert!(!hourly().is_overdue(&utc, success, at("2027-01-15T06:59:59Z")));
        assert!(hourly().is_overdue(&utc, success, at("2027-01-15T07:00:00Z")));
    }

    #[test]
    fn overdue_reads_a_cron_on_the_schedules_own_zone_before_the_machines() {
        // Daily at 09:00 in Berlin (08:00 UTC in winter); the machine's zone
        // is New York, whose 09:00 is 14:00 UTC. The success started on the
        // 14th's run, so the 15th's at 08:00 UTC is the one it may miss.
        let berlin = ScheduleZone::new("Europe/Berlin", zone("Europe/Berlin")).unwrap();
        let daily = Schedule::new(cron("0 9 * * *")).with_zone(berlin);
        let success = at("2027-01-14T08:00:00Z");
        let new_york = zone("America/New_York");
        assert!(!daily.is_overdue(&new_york, success, at("2027-01-15T08:59:59Z")));
        assert!(daily.is_overdue(&new_york, success, at("2027-01-15T09:00:00Z")));
    }

    #[test]
    fn a_daily_plan_is_overdue_an_hour_after_the_run_it_missed() {
        let daily = Schedule::new(cron("0 2 * * *"));
        let utc = zone("UTC");
        let success = at("2027-01-14T02:00:30Z");
        // The 15th's 02:00 run is the one it missed; the hour of grace is a
        // laptop that wakes and catches up.
        assert!(!daily.is_overdue(&utc, success, at("2027-01-15T02:59:59Z")));
        assert!(daily.is_overdue(&utc, success, at("2027-01-15T03:00:00Z")));
    }

    #[test]
    fn an_interval_is_overdue_an_hour_after_the_interval_from_the_success() {
        let every = Schedule::new(Interval::new(SignedDuration::from_hours(6)).unwrap());
        let success = at("2027-01-15T00:00:00Z");
        let utc = zone("UTC");
        assert!(!every.is_overdue(&utc, success, at("2027-01-15T06:59:59Z")));
        assert!(every.is_overdue(&utc, success, at("2027-01-15T07:00:00Z")));
    }

    /// The run a success counts from: queued at `started`, ended at `ended`.
    fn ran(started: &str, ended: &str) -> CountedFrom {
        CountedFrom {
            started: at(started),
            ended: at(ended),
        }
    }

    fn six_hourly() -> Schedule {
        Schedule::new(Interval::new(SignedDuration::from_hours(6)).unwrap())
    }

    #[test]
    fn an_interval_counts_from_when_its_last_success_started_however_long_it_ran() {
        // The run fired at 00:00 and its backup ran until 04:00; the
        // scheduler planned the next run at 06:00, the one the plan missed.
        let success = ran("2027-01-15T00:00:00Z", "2027-01-15T04:00:00Z");
        assert_eq!(
            six_hourly().overdue_at(&zone("UTC"), success),
            Some(at("2027-01-15T07:00:00Z"))
        );
    }

    #[test]
    fn an_interval_backup_still_going_at_its_next_moment_counts_from_the_one_after_its_end() {
        let utc = zone("UTC");
        // The 06:00 run found the backup still going; the 12:00 one is the
        // run the plan missed.
        let outlasted = ran("2027-01-15T00:00:00Z", "2027-01-15T07:00:00Z");
        assert_eq!(
            six_hourly().overdue_at(&utc, outlasted),
            Some(at("2027-01-15T13:00:00Z"))
        );
        // A backup that ends on a moment was still going at it.
        let on_the_moment = ran("2027-01-15T00:00:00Z", "2027-01-15T06:00:00Z");
        assert_eq!(
            six_hourly().overdue_at(&utc, on_the_moment),
            Some(at("2027-01-15T13:00:00Z"))
        );
        // Days of moments passed while it ran are counted at once.
        let days = ran("2027-01-15T00:00:00Z", "2027-01-20T05:59:59Z");
        assert_eq!(
            six_hourly().overdue_at(&utc, days),
            Some(at("2027-01-20T07:00:00Z"))
        );
    }

    #[test]
    fn an_interval_success_that_ended_before_it_started_counts_one_interval_from_its_start() {
        // A clock set back while the backup ran.
        let set_back = ran("2027-01-15T04:00:00Z", "2027-01-14T20:00:00Z");
        assert_eq!(
            six_hourly().overdue_at(&zone("UTC"), set_back),
            Some(at("2027-01-15T11:00:00Z"))
        );
    }

    #[test]
    fn a_cron_plan_counts_from_when_its_last_success_ended() {
        // The 04:00 moment fell while the backup ran from 03:30 to 04:10, so
        // the 06:00 run is the one the plan missed.
        let success = ran("2027-01-15T03:30:00Z", "2027-01-15T04:10:00Z");
        assert_eq!(
            two_hourly().overdue_at(&zone("UTC"), success),
            Some(at("2027-01-15T07:00:00Z"))
        );
    }

    #[test]
    fn an_interval_whose_missed_moment_is_past_the_last_time_has_no_overdue_instant() {
        // A backup that ran 6 and a half hours from 7 hours before the last
        // time there is: its missed moment, 12 hours on, is past it.
        let late = CountedFrom {
            started: Timestamp::MAX - SignedDuration::from_hours(7),
            ended: Timestamp::MAX - SignedDuration::from_mins(30),
        };
        assert_eq!(six_hourly().overdue_at(&zone("UTC"), late), None);
    }

    #[test]
    fn a_schedule_with_no_moment_left_is_never_overdue() {
        let utc = zone("UTC");
        let late = Timestamp::MAX;
        assert!(!hourly().is_overdue(&utc, late, Timestamp::MAX));
    }

    #[test]
    fn jitter_puts_back_the_run_a_plan_may_miss_before_its_hour_of_grace() {
        let jittered = two_hourly()
            .with_jitter(SignedDuration::from_mins(59))
            .unwrap();
        let utc = zone("UTC");
        // The 04:00 run drawn to 04:58; the 06:00 one may start as late as
        // 06:59, and its hour of grace runs from there.
        let success = at("2027-01-15T04:58:00Z");
        assert!(!jittered.is_overdue(&utc, success, at("2027-01-15T07:58:59Z")));
        assert!(jittered.is_overdue(&utc, success, at("2027-01-15T07:59:00Z")));
    }

    #[test]
    fn jitter_past_the_gap_between_moments_delays_only_to_just_before_the_next() {
        let every = Schedule::new(Interval::new(SignedDuration::from_mins(10)).unwrap())
            .with_jitter(SignedDuration::from_hours(1))
            .unwrap();
        let utc = zone("UTC");
        // Moments at 00:10 and 00:20; the 00:10 run may start as late as
        // 00:19:59.999 and is given its hour of grace from there.
        let success = at("2027-01-15T00:00:00Z");
        assert!(!every.is_overdue(&utc, success, at("2027-01-15T01:19:59.998Z")));
        assert!(every.is_overdue(&utc, success, at("2027-01-15T01:19:59.999Z")));
    }

    #[test]
    fn a_plan_becomes_overdue_an_hour_after_the_first_moment_since_it_was_counted_from() {
        let utc = zone("UTC");
        assert_eq!(
            two_hourly().overdue_at(&utc, CountedFrom::instant(at("2027-01-15T05:10:00Z"))),
            Some(at("2027-01-15T07:00:00Z"))
        );
        let jittered = two_hourly()
            .with_jitter(SignedDuration::from_mins(59))
            .unwrap();
        assert_eq!(
            jittered.overdue_at(&utc, CountedFrom::instant(at("2027-01-15T04:58:00Z"))),
            Some(at("2027-01-15T07:59:00Z"))
        );
    }

    #[test]
    fn a_schedule_with_no_moment_left_has_no_overdue_instant() {
        assert_eq!(
            hourly().overdue_at(&zone("UTC"), CountedFrom::instant(Timestamp::MAX)),
            None
        );
        // The missed moment is half an hour before the last time there is;
        // its hour of grace runs past it.
        let every = Schedule::new(Interval::new(SignedDuration::from_hours(6)).unwrap());
        let late = Timestamp::MAX - SignedDuration::from_mins(390);
        assert_eq!(
            every.overdue_at(&zone("UTC"), CountedFrom::instant(late)),
            None
        );
    }

    #[test]
    fn a_schedule_whose_jitter_needs_a_moment_past_the_last_time_has_no_overdue_instant() {
        // The missed moment is an hour and a half before the last time there
        // is, and the moment after it, which bounds the jitter, past it.
        let every = Schedule::new(Interval::new(SignedDuration::from_hours(6)).unwrap())
            .with_jitter(SignedDuration::from_mins(10))
            .unwrap();
        let late = Timestamp::MAX - SignedDuration::from_mins(450);
        assert_eq!(
            every.overdue_at(&zone("UTC"), CountedFrom::instant(late)),
            None
        );
        assert!(
            Schedule::new(Interval::new(SignedDuration::from_hours(6)).unwrap())
                .overdue_at(&zone("UTC"), CountedFrom::instant(late))
                .is_some(),
            "without the jitter it has one"
        );
    }

    #[test]
    fn a_schedule_whose_grace_runs_past_the_last_time_is_never_overdue() {
        let every = Schedule::new(Interval::new(SignedDuration::from_hours(6)).unwrap());
        let success = Timestamp::MAX - SignedDuration::from_mins(390);
        assert!(!every.is_overdue(&zone("UTC"), success, Timestamp::MAX));
        // A run missed an hour before the last time there is still counts.
        let success = Timestamp::MAX - SignedDuration::from_hours(7);
        assert!(every.is_overdue(&zone("UTC"), success, Timestamp::MAX));
    }
}
