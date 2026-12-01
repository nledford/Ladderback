//! A repository's own maintenance schedules (technical design §6.1, §7.3;
//! decision 184): when its maintenance owner checks and prunes it, how much
//! of its data a scheduled check reads, and how long what a scheduled prune
//! marks is kept before a later one deletes it.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use super::{CronExpression, InvalidValue, Schedule, ValueKind, format_duration, parse_duration};
use crate::execution::deadline::KeepDelete;

/// A maintenance run a repository's own schedule starts (decision 184). A
/// check orders before a prune: the scheduler starts a repository's check
/// before a prune due with it, which then waits while the check waits or
/// is queued (#1907).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ScheduledMaintenance {
    Check,
    Prune,
}

impl ScheduledMaintenance {
    /// The name the store keeps it under.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Check => "check",
            Self::Prune => "prune",
        }
    }

    /// Reads [`as_str`](Self::as_str)'s name back; `None` for any other.
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "check" => Some(Self::Check),
            "prune" => Some(Self::Prune),
            _ => None,
        }
    }
}

/// The schedules of a repository's maintenance: none unless its entry sets
/// one. Kept only where the repository is maintained here.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MaintenanceSchedules {
    /// `[repositories.<alias>.check]`.
    pub check: Option<ScheduledCheck>,
    /// `[repositories.<alias>.prune]`.
    pub prune: Option<ScheduledPrune>,
}

impl MaintenanceSchedules {
    /// The schedule of the run of `kind`, if the entry sets one.
    pub fn schedule(&self, kind: ScheduledMaintenance) -> Option<&Schedule> {
        match kind {
            ScheduledMaintenance::Check => self.check.as_ref().map(|check| &check.schedule),
            ScheduledMaintenance::Prune => self.prune.as_ref().map(|prune| &prune.schedule),
        }
    }

    /// Whether a scheduled run of `kind` waits while backups to the
    /// repository run (decision 184, point 5): a prune always, and a check
    /// that reads data, which competes with them for the same bandwidth. A
    /// check of the structure only never waits for them.
    pub fn waits_for_backups(&self, kind: ScheduledMaintenance) -> bool {
        match kind {
            ScheduledMaintenance::Prune => true,
            ScheduledMaintenance::Check => self
                .check
                .as_ref()
                .is_some_and(|check| check.read != DataRead::Structure),
        }
    }

    /// What a repository created in Ladderback, and so maintained here,
    /// starts with (decision 184, point 8): a check on Sunday at 03:00 that
    /// reads 5% of the data, and a prune an hour later that keeps what it
    /// marks for six days, just under the week between prunes (§7.3). The
    /// prune waits while a scheduled check of the repository waits or is
    /// queued, even when both wait behind backups (#1907); a check skipped
    /// holds nothing. Both are read in the machine's own time. A
    /// repository connected or imported starts with neither: another
    /// machine may already maintain it.
    pub fn for_created_repository() -> Self {
        Self {
            check: Some(ScheduledCheck {
                schedule: Schedule::new(created_cron(CREATED_CHECK)),
                read: DataRead::Share(Share(500)),
            }),
            prune: Some(ScheduledPrune {
                schedule: Schedule::new(created_cron(CREATED_PRUNE)),
                keep_delete: KeepDelete::DEFAULT,
            }),
        }
    }
}

/// When a created repository is checked: Sunday at 03:00.
const CREATED_CHECK: &str = "0 3 * * 0";

/// When a created repository is pruned: an hour after its check.
const CREATED_PRUNE: &str = "0 4 * * 0";

/// One of the created repository's own expressions, read.
#[expect(
    clippy::expect_used,
    reason = "both expressions are this module's constants, and its tests read each one"
)]
fn created_cron(cron: &str) -> CronExpression {
    CronExpression::parse(cron).expect("a created repository's schedule is a valid expression")
}

/// A scheduled check: when it runs, and what it reads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScheduledCheck {
    pub schedule: Schedule,
    /// `read-data-subset`: the structure only when the entry leaves it out.
    pub read: DataRead,
}

/// A scheduled prune: when it runs, and how long what it marks is kept
/// before a later prune deletes it, never less than 23 hours (I2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScheduledPrune {
    pub schedule: Schedule,
    pub keep_delete: KeepDelete,
}

/// Reads a prune's `keep-delete`: a length of time as a jitter is written
/// (`6d`, `36h`), from rustic's own 23 hours (I2) to 366 days.
pub fn parse_keep_delete(text: &str) -> Result<KeepDelete, InvalidValue> {
    let invalid = || InvalidValue::new(ValueKind::KeepDelete, text);
    let length = parse_duration(text).map_err(|_| invalid())?;
    if length > MAX_KEEP_DELETE {
        return Err(invalid());
    }
    KeepDelete::new(length).map_err(|_| invalid())
}

/// The longest `keep-delete`: a year, leap day included. A prune keeps
/// what it marks no longer than a schedule could reasonably wait for.
const MAX_KEEP_DELETE: crate::SignedDuration = crate::SignedDuration::from_hours(366 * 24);

/// The text [`parse_keep_delete`] reads back as `keep_delete`: whole days
/// as days (`"6d"`), as one is most often written, and any other length as
/// a duration is.
pub fn format_keep_delete(keep_delete: KeepDelete) -> String {
    const DAY: i64 = 24 * 60 * 60;
    let length = keep_delete.get();
    if length.subsec_nanos() == 0 && length.as_secs() % DAY == 0 {
        return format!("{}d", length.as_secs() / DAY);
    }
    format_duration(length)
}

/// How much of a repository's data a check reads, beyond its structure.
/// Its text is `read-data-subset`'s, and `structure` for none; the operation
/// log and the worker's job keep it as that text, read back with the same
/// checks, since neither is trusted to hold a valid one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub enum DataRead {
    /// The structure only: the index, the snapshots and the trees.
    #[default]
    Structure,
    /// Every pack.
    All,
    /// A random share of the data, by size.
    Share(Share),
    /// The `n`-th of `m` parts, by pack ID: the runs from `1/m` to `m/m`
    /// read everything once.
    Part(Part),
}

/// A share of a repository's data: more than none and at most all, in
/// hundredths of a percent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Share(u16);

impl Share {
    /// The whole, in hundredths of a percent.
    const WHOLE: u16 = 10_000;

    /// Whether the share is the whole: `100%`.
    pub fn is_whole(self) -> bool {
        self.0 == Self::WHOLE
    }

    /// The share as a percentage, as rustic takes it.
    pub fn percent(self) -> f64 {
        f64::from(self.0) / 100.0
    }
}

/// The `n`-th of `m` parts: `1 <= n <= m`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Part {
    n: u32,
    m: u32,
}

impl Part {
    pub fn n(self) -> u32 {
        self.n
    }

    pub fn m(self) -> u32 {
        self.m
    }
}

impl DataRead {
    /// Reads `read-data-subset`: `all`, a share such as `5%` or `12.5%`
    /// (more than 0, at most 100, with at most two decimals), or a part
    /// such as `2/7` (from `1/m` to `m/m`). `structure` is what leaving the
    /// key out says, and isn't its value.
    pub fn parse_subset(text: &str) -> Result<Self, InvalidValue> {
        let invalid = || InvalidValue::new(ValueKind::DataSubset, text);
        if text.len() > MAX_SUBSET_BYTES {
            return Err(invalid());
        }
        if text == "all" {
            return Ok(Self::All);
        }
        let read = if let Some(number) = text.strip_suffix('%') {
            Share::parse(number).map(Self::Share)
        } else if let Some((n, m)) = text.split_once('/') {
            Part::parse(n, m).map(Self::Part)
        } else {
            None
        };
        read.ok_or_else(invalid)
    }
}

impl DataRead {
    /// Reads `read-data-subset` as a schedule's `[check]` takes it: as
    /// [`parse_subset`](Self::parse_subset), but not a part. rustic reads the
    /// same part `n/m` on every run, so a scheduled check would never read the
    /// other parts; a part comes back once the schedule turns it from run to
    /// run (decision 184).
    pub fn parse_scheduled_subset(text: &str) -> Result<Self, InvalidValue> {
        match Self::parse_subset(text)? {
            Self::Part(_) => Err(InvalidValue::new(ValueKind::DataSubset, text)),
            read => Ok(read),
        }
    }
}

/// The longest `read-data-subset` read. The longest valid one without a
/// leading zero, `4294967295/4294967295`, is 21 bytes; leading zeros are
/// taken, as rustic takes them, up to this length, which bounds the work a
/// hostile value costs.
const MAX_SUBSET_BYTES: usize = 32;

/// A number of ASCII digits only: no sign, no space, no point.
fn digits(text: &str) -> Option<u32> {
    if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

impl Share {
    /// `x` of `x%`: digits, then a point and one or two digits if any.
    fn parse(number: &str) -> Option<Self> {
        let (whole, hundredths) = match number.split_once('.') {
            None => (number, 0),
            Some((whole, fraction)) => {
                let scale = match fraction.len() {
                    1 => 10,
                    2 => 1,
                    _ => return None,
                };
                (whole, digits(fraction)?.checked_mul(scale)?)
            }
        };
        let hundredths = digits(whole)?.checked_mul(100)?.checked_add(hundredths)?;
        let hundredths = u16::try_from(hundredths).ok()?;
        (1..=Self::WHOLE)
            .contains(&hundredths)
            .then_some(Self(hundredths))
    }
}

impl fmt::Display for Share {
    /// `5%`, `12.5%` or `0.01%`: no decimal that is a trailing zero.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (whole, fraction) = (self.0 / 100, self.0 % 100);
        if fraction == 0 {
            write!(f, "{whole}%")
        } else if fraction % 10 == 0 {
            write!(f, "{whole}.{}%", fraction / 10)
        } else {
            write!(f, "{whole}.{fraction:02}%")
        }
    }
}

impl Part {
    /// `n/m`, each digits only, with `1 <= n <= m`.
    fn parse(n: &str, m: &str) -> Option<Self> {
        let (n, m) = (digits(n)?, digits(m)?);
        (1..=m).contains(&n).then_some(Self { n, m })
    }
}

impl fmt::Display for DataRead {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Structure => f.write_str("structure"),
            Self::All => f.write_str("all"),
            Self::Share(share) => share.fmt(f),
            Self::Part(part) => write!(f, "{}/{}", part.n, part.m),
        }
    }
}

impl FromStr for DataRead {
    type Err = InvalidValue;

    /// [`Display`](fmt::Display)'s text read back: `structure`, or a value
    /// of `read-data-subset`.
    fn from_str(text: &str) -> Result<Self, InvalidValue> {
        match text {
            "structure" => Ok(Self::Structure),
            _ => Self::parse_subset(text),
        }
    }
}

impl TryFrom<String> for DataRead {
    type Error = InvalidValue;

    fn try_from(text: String) -> Result<Self, InvalidValue> {
        text.parse()
    }
}

impl From<DataRead> for String {
    fn from(read: DataRead) -> Self {
        read.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> DataRead {
        DataRead::parse_subset(text).unwrap_or_else(|error| panic!("{text}: {error}"))
    }

    #[test]
    fn a_subset_is_all_a_share_or_a_part() {
        assert_eq!(read("all"), DataRead::All);
        assert_eq!(read("5%"), DataRead::Share(Share(500)));
        assert_eq!(read("12.5%"), DataRead::Share(Share(1250)));
        assert_eq!(read("0.01%"), DataRead::Share(Share(1)));
        assert_eq!(read("100%"), DataRead::Share(Share(10_000)));
        assert_eq!(read("2/7"), DataRead::Part(Part { n: 2, m: 7 }));
        assert_eq!(read("1/1"), DataRead::Part(Part { n: 1, m: 1 }));
        assert_eq!(read("7/7"), DataRead::Part(Part { n: 7, m: 7 }));
    }

    #[test]
    fn a_subset_that_reads_nothing_more_than_all_or_no_valid_part_is_refused() {
        for text in [
            "",
            "structure",
            "0%",
            "0.00%",
            "100.01%",
            "101%",
            "5.123%",
            "5",
            "%",
            ".5%",
            "5.%",
            "-5%",
            "+5%",
            " 5%",
            "5 %",
            "1e2%",
            "0/7",
            "8/7",
            "1/0",
            "0/0",
            "/7",
            "1/",
            "1/7/7",
            "-1/7",
            "weekly/year",
            "1G",
            "ALL",
        ] {
            assert_eq!(
                DataRead::parse_subset(text),
                Err(InvalidValue::new(ValueKind::DataSubset, text)),
                "{text:?}"
            );
        }
    }

    #[test]
    fn a_subset_reads_back_from_its_own_text() {
        for (text, written) in [
            ("all", "all"),
            ("5%", "5%"),
            ("5.00%", "5%"),
            ("12.50%", "12.5%"),
            ("0.01%", "0.01%"),
            ("100%", "100%"),
            ("2/7", "2/7"),
        ] {
            let read = read(text);
            assert_eq!(read.to_string(), written);
            assert_eq!(written.parse(), Ok(read));
        }
        assert_eq!(DataRead::Structure.to_string(), "structure");
        assert_eq!("structure".parse(), Ok(DataRead::Structure));
    }

    #[test]
    fn a_scheduled_check_reads_all_or_a_share_but_not_a_part() {
        assert_eq!(DataRead::parse_scheduled_subset("all"), Ok(DataRead::All));
        assert_eq!(
            DataRead::parse_scheduled_subset("5%"),
            Ok(DataRead::Share(Share(500)))
        );
        for text in ["2/7", "1/1", "0%"] {
            assert_eq!(
                DataRead::parse_scheduled_subset(text),
                Err(InvalidValue::new(ValueKind::DataSubset, text)),
                "{text:?}"
            );
        }
    }

    #[test]
    fn a_subset_is_read_up_to_32_bytes_and_no_longer() {
        let longest = format!("{}5%", "0".repeat(30));
        assert_eq!(longest.len(), MAX_SUBSET_BYTES);
        assert_eq!(read(&longest), DataRead::Share(Share(500)));
        let longer = format!("0{longest}");
        assert_eq!(
            DataRead::parse_subset(&longer),
            Err(InvalidValue::new(ValueKind::DataSubset, &longer))
        );
    }

    #[test]
    fn a_scheduled_run_is_kept_under_its_name() {
        for (kind, name) in [
            (ScheduledMaintenance::Check, "check"),
            (ScheduledMaintenance::Prune, "prune"),
        ] {
            assert_eq!(kind.as_str(), name);
            assert_eq!(ScheduledMaintenance::parse(name), Some(kind));
        }
        for other in ["forget", "Check", "PRUNE", ""] {
            assert_eq!(ScheduledMaintenance::parse(other), None, "{other:?}");
        }
    }

    fn hours(n: i64) -> jiff::SignedDuration {
        jiff::SignedDuration::from_hours(n)
    }

    #[test]
    fn a_keep_delete_is_a_length_of_time_from_23_hours_to_366_days() {
        for (text, length) in [
            ("23h", hours(23)),
            ("6d", hours(6 * 24)),
            ("1 week", hours(7 * 24)),
            ("366d", hours(366 * 24)),
        ] {
            let keep = parse_keep_delete(text).unwrap_or_else(|error| panic!("{text}: {error}"));
            assert_eq!(keep.get(), length, "{text}");
            assert_eq!(parse_keep_delete(&format_keep_delete(keep)), Ok(keep));
        }
        for text in [
            "22h 59m 59s",
            "1h",
            "0s",
            "-6d",
            "367d",
            "1 month",
            "six days",
            "",
        ] {
            assert_eq!(
                parse_keep_delete(text),
                Err(InvalidValue::new(ValueKind::KeepDelete, text)),
                "{text:?}"
            );
        }
    }

    fn every_sunday() -> Schedule {
        Schedule::new(super::super::CronExpression::parse("0 4 * * 0").unwrap())
    }

    fn checked(read: DataRead) -> MaintenanceSchedules {
        MaintenanceSchedules {
            check: Some(ScheduledCheck {
                schedule: every_sunday(),
                read,
            }),
            prune: None,
        }
    }

    #[test]
    fn a_scheduled_prune_and_a_check_that_reads_data_wait_for_backups() {
        let pruned = MaintenanceSchedules {
            check: None,
            prune: Some(ScheduledPrune {
                schedule: every_sunday(),
                keep_delete: KeepDelete::MIN,
            }),
        };
        assert!(pruned.waits_for_backups(ScheduledMaintenance::Prune));
        assert!(checked(DataRead::All).waits_for_backups(ScheduledMaintenance::Check));
        assert!(checked(read("5%")).waits_for_backups(ScheduledMaintenance::Check));
    }

    #[test]
    fn each_kind_is_planned_on_its_own_tables_schedule() {
        let hourly = Schedule::new(crate::planning::Interval::parse("1h").expect("an interval"));
        let both = MaintenanceSchedules {
            check: Some(ScheduledCheck {
                schedule: hourly.clone(),
                read: DataRead::Structure,
            }),
            prune: Some(ScheduledPrune {
                schedule: every_sunday(),
                keep_delete: KeepDelete::MIN,
            }),
        };
        assert_eq!(both.schedule(ScheduledMaintenance::Check), Some(&hourly));
        assert_eq!(
            both.schedule(ScheduledMaintenance::Prune),
            Some(&every_sunday())
        );
        let none = MaintenanceSchedules::default();
        assert_eq!(none.schedule(ScheduledMaintenance::Check), None);
        assert_eq!(none.schedule(ScheduledMaintenance::Prune), None);
    }

    #[test]
    fn a_keep_delete_of_whole_days_is_written_in_days_and_any_other_as_a_duration() {
        for (length, text) in [
            (hours(6 * 24), "6d"),
            (hours(24), "1d"),
            (hours(36), "36h"),
            (hours(23), "23h"),
        ] {
            let keep_delete = KeepDelete::new(length).expect("at least 23 hours");
            assert_eq!(format_keep_delete(keep_delete), text);
            assert_eq!(parse_keep_delete(text), Ok(keep_delete));
        }
        let and_a_second = hours(24)
            .checked_add(jiff::SignedDuration::from_secs(1))
            .expect("a length");
        let keep_delete = KeepDelete::new(and_a_second).expect("at least 23 hours");
        assert_eq!(
            parse_keep_delete(&format_keep_delete(keep_delete)),
            Ok(keep_delete)
        );
        assert_ne!(format_keep_delete(keep_delete), "1d");
    }

    #[test]
    fn a_scheduled_check_of_the_structure_only_never_waits_for_backups() {
        assert!(!checked(DataRead::Structure).waits_for_backups(ScheduledMaintenance::Check));
        assert!(!MaintenanceSchedules::default().waits_for_backups(ScheduledMaintenance::Check));
    }

    #[test]
    fn a_share_of_the_whole_is_whole_and_no_other_is() {
        assert!(Share(10_000).is_whole());
        assert!(!Share(9_999).is_whole());
        assert!(!Share(1).is_whole());
    }

    #[test]
    fn a_part_names_its_number_and_its_count() {
        let DataRead::Part(part) = read("2/7") else {
            panic!("not a part");
        };
        assert_eq!((part.n(), part.m()), (2, 7));
    }

    #[test]
    fn a_read_is_kept_as_its_text_and_read_back_with_the_same_checks() {
        for read in [
            DataRead::Structure,
            DataRead::All,
            read("12.5%"),
            read("2/7"),
        ] {
            let text = String::from(read);
            assert_eq!(text, read.to_string());
            assert_eq!(DataRead::try_from(text), Ok(read));
        }
        for text in ["6/5", "0%", "", "Structure"] {
            assert!(DataRead::try_from(text.to_owned()).is_err(), "{text:?}");
        }
    }

    #[test]
    fn a_share_is_told_to_rustic_as_its_percentage() {
        assert!((Share(1250).percent() - 12.5).abs() < f64::EPSILON);
        assert!((Share(1).percent() - 0.01).abs() < f64::EPSILON);
    }

    #[test]
    fn a_created_repository_is_checked_on_sunday_and_pruned_an_hour_later_every_week() {
        let created = MaintenanceSchedules::for_created_repository();
        let (Some(check), Some(prune)) = (&created.check, &created.prune) else {
            panic!("a created repository is checked and pruned: {created:?}");
        };
        let zone = crate::TimeZone::UTC;
        let at = |text: &str| text.parse::<crate::Timestamp>().expect("a time");
        let next = |schedule: &Schedule, after| {
            schedule
                .cadence()
                .moment_after(after, &zone)
                .expect("a next moment")
        };
        // A Wednesday: the next Sunday is the 14th.
        let wednesday = at("2026-06-10T12:00:00Z");
        assert_eq!(next(&check.schedule, wednesday), at("2026-06-14T03:00:00Z"));
        assert_eq!(next(&prune.schedule, wednesday), at("2026-06-14T04:00:00Z"));
        assert_eq!(
            next(&check.schedule, at("2026-06-14T03:00:00Z")),
            at("2026-06-21T03:00:00Z")
        );
        // In the machine's own time, as any schedule that names no zone.
        assert_eq!(
            check.schedule,
            Schedule::new(check.schedule.cadence().clone())
        );
        assert_eq!(
            prune.schedule,
            Schedule::new(prune.schedule.cadence().clone())
        );
        assert_eq!(check.read, read("5%"));
        assert_eq!(
            prune.keep_delete.get(),
            crate::SignedDuration::from_hours(6 * 24)
        );
    }
}
