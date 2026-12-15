//! What a progress bar tells a screen reader, and when, and how it is drawn
//! (technical design §4.5; §16, decisions 83 and 108). The bar is drawn from
//! every report, so it moves smoothly; what it exposes, its `aria-valuenow`
//! and `aria-valuetext`, is told at most every [`HOLD`], and at once when the
//! step changes, when the bar learns or loses its total, and when it reaches
//! its total. The time left is told once the step has a pace worth telling,
//! measured on the daemon's clock ([`Pace`]).
//! Its tone and size come from the shared vocabulary (`variants.rs`).
//!
//! Pure: the clock is the caller's, a [`Duration`] since any fixed instant
//! (the page's `performance.now()`), so `cargo nextest run -p web` tests it
//! on the host. The glue that holds the one timer and writes the attributes
//! is `components/progress.rs`'s `Progress`.

use std::time::Duration;

use api::{MsgArg, OperationStep, ProgressUnit};
use l10n::{MessageId, msg};

use super::pace::{Left, Pace};
use crate::backend::Progress;
use crate::variants::{Size, Tone};

/// The size a bar is drawn at when its page names none: Small, its track
/// half the text's size thick (0.5em; 0.5rem before it took a size, the
/// same wherever the text is 1rem). The vocabulary has no default size, so
/// each component picks its own.
pub(crate) fn default_size() -> Size {
    Size::Small
}

/// The classes of a bar: its own, which names it, its tone's, which sets
/// the `--tone` its fill is drawn in, and its size's, which sets the
/// `--size` its track's thickness is drawn from.
pub(crate) fn bar_class(tone: Tone, size: Size) -> String {
    format!("progress {} {}", tone.class(), size.class())
}

/// The step a run is in, above a track that shows a percentage: a line of
/// its own, as the bar's words are a line below the track, so the track
/// keeps the room it is given and a long step wraps in its cell.
pub(crate) const STEP: &str = "progress-step block";

/// The track, in Tailwind utilities (decision 117), logical ones only: a
/// Ledger Gray pill half the shared scale's length thick (`--size`, in `em`,
/// so it grows with the reader's text), filling the room it is given up to
/// 16rem, so in a table's cell it never widens its column and fits a small
/// screen. It clips what of its fill lies past its start (`overflow: clip`,
/// which follows its round ends). Under forced colors the mode would paint
/// it the page's own background, so it opts out and takes the color of
/// unavailable text, as a spinner's track does.
pub(crate) const TRACK: &str = "progress-track block-[calc(var(--size)/2)] inline-full \
    max-inline-[16rem] overflow-clip rounded-full bg-surface \
    forced-colors:forced-color-adjust-none forced-colors:bg-[color:GrayText]";

/// The fill, in its tone (`--tone`, set by the tone's class on the bar): a
/// pill as long as its track, slid back past the track's start by the share
/// it doesn't fill ([`fill_shift`]), so its own round end leads and each
/// report eases it over 0.4 s without laying the page out. The start is the
/// left edge, or the right one where the fill runs right to left: the lean
/// (`--progress-lean`, -1 or 1) follows the fill's own direction through
/// `:dir(rtl)`, not Tailwind's `rtl:` variant, which also matches inside a
/// `dir="ltr"` that a `dir="rtl"` holds. `style.css`'s reduced-motion rule
/// keeps only fades, so the fill then jumps to the value. Under forced
/// colors the mode would paint it the page's own background and leave the
/// bar empty, so it opts out and takes `CanvasText`, as the alert's border
/// does: the text's color wherever a bar sits on Canvas.
pub(crate) const FILL: &str = "progress-fill block-full rounded-full bg-(--tone) \
    [--progress-lean:-1] [&:dir(rtl)]:[--progress-lean:1] \
    transition-[transform] duration-400 ease-out \
    forced-colors:forced-color-adjust-none forced-colors:bg-[color:CanvasText]";

/// The transform that draws the fill at `percent` of its track: the fill,
/// a pill as long as its track, slid back past the track's start by the
/// share it doesn't fill, so its own round end leads and a report moves it
/// without laying the page out again. A percentage of a translation is one
/// of the fill's own length, the track's; the lean says which way is back.
pub(crate) fn fill_shift(percent: u8) -> String {
    format!(
        "translateX(calc(var(--progress-lean) * {}%))",
        100u8.saturating_sub(percent)
    )
}

/// The bar's words below the track: its percentage, or the step or that it
/// is working while it has none.
pub(crate) const WORDS: &str = "progress-words";

/// When its run was last heard of, below the bar's words while it has no
/// percentage: a line of its own, so it never runs on from the step.
pub(crate) const REPORTED: &str = "progress-reported block";

/// The least time between two values told to a screen reader, while the
/// step stays the same.
pub(crate) const HOLD: Duration = Duration::from_secs(30);

/// What a bar tells a screen reader: its step, how far it has come when it
/// knows its total, and when its run was heard of when it doesn't.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Told {
    pub(crate) step: Option<OperationStep>,
    pub(crate) measure: Option<Measure>,
    /// When the daemon heard the run, only while there is no measure: with
    /// a percentage, the percentage says the run is alive.
    pub(crate) reported: Option<Heard>,
}

/// What a bar with no percentage says of when the daemon heard its run
/// (§4.5), an exact instant either way, so nothing on the page ticks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Heard {
    /// Its step has counted nothing yet: when the step began. A step that
    /// counts nothing reports only as it begins and ends (a rustic
    /// spinner), so its last report would make a busy run look stopped.
    Since(jiff::Timestamp),
    /// Its step counts: when the daemon last heard a count.
    Last(jiff::Timestamp),
}

/// What `progress` says of when the daemon heard its run, while it has no
/// percentage and the daemon said when: since when its step began while the
/// step has counted nothing, and its last report once it counts. The wire
/// doesn't tell a spinner from a counter, so a count of nothing decides.
pub(crate) fn heard_of(progress: &Progress) -> Option<Heard> {
    if percent(progress.current, progress.total).is_some() {
        None
    } else if progress.current == 0 {
        progress.since.map(Heard::Since)
    } else {
        progress.reported_at.map(Heard::Last)
    }
}

/// `at` as a machine reads it in a `<time>`'s `datetime`, which HTML allows
/// at most three digits of a second.
pub(crate) fn datetime(at: jiff::Timestamp) -> String {
    jiff::Timestamp::from_millisecond(at.as_millisecond())
        .unwrap_or(at)
        .to_string()
}

/// How far a bar with a total has come.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Measure {
    pub(crate) percent: u8,
    pub(crate) current: u64,
    pub(crate) total: u64,
    pub(crate) unit: ProgressUnit,
    pub(crate) left: Option<Left>,
}

/// What the bar does with what it exposes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Next {
    /// Exposes this, now.
    Tell(Told),
    /// Keeps what it exposes until this instant, then asks again.
    WaitUntil(Duration),
    /// Keeps what it exposes: nothing new to tell.
    Keep,
}

/// What a bar exposes, and when it may change it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Teller {
    pace: Pace,
    /// What the bar exposes, and since when.
    told: Option<(Told, Duration)>,
    /// The latest value, held back until [`HOLD`] after the last told.
    held: Option<Told>,
}

impl Teller {
    /// The report `progress` arrives at `now`.
    pub(crate) fn report(&mut self, progress: Progress, now: Duration) -> Next {
        self.pace.observe(&progress);
        // A report the daemon didn't stamp, or of no known operation, measures
        // nothing: no time left is told with it, though the pace goes on from
        // the reports that measure.
        let measures = progress.reported_at.is_some() && progress.run.is_some();
        let value = told_of(&progress, self.pace.left().filter(|_| measures));
        let Some((exposed, since)) = self.told else {
            return self.tell(value, now);
        };
        if value == exposed {
            self.held = None;
            return Next::Keep;
        }
        let due = since.saturating_add(HOLD);
        if now >= due || at_once(&exposed, &value) {
            return self.tell(value, now);
        }
        self.held = Some(value);
        Next::WaitUntil(due)
    }

    /// The wait the last answer asked for is over at `now`.
    pub(crate) fn wake(&mut self, now: Duration) -> Next {
        let (Some(held), Some((_, since))) = (self.held, self.told) else {
            return Next::Keep;
        };
        let due = since.saturating_add(HOLD);
        if now >= due {
            self.tell(held, now)
        } else {
            Next::WaitUntil(due)
        }
    }

    fn tell(&mut self, value: Told, now: Duration) -> Next {
        self.told = Some((value, now));
        self.held = None;
        Next::Tell(value)
    }
}

/// How long a timer set at `now` waits for the instant `due`: rounded up to
/// whole milliseconds, the browser timer's unit, so it never fires before
/// the hold is over only to be set again; nothing once `due` has passed.
pub(crate) fn wait_for(due: Duration, now: Duration) -> Duration {
    let wait = due.saturating_sub(now);
    match wait.subsec_nanos() % 1_000_000 {
        0 => wait,
        part => wait.saturating_add(Duration::from_nanos(u64::from(1_000_000 - part))),
    }
}

/// What `progress` tells, with the time `left` when it has a total, and
/// when its run was heard of when it has none. A count past its total is
/// told as the total, as `percent` holds it (#138).
fn told_of(progress: &Progress, left: Option<Left>) -> Told {
    let measure = progress
        .total
        .zip(percent(progress.current, progress.total))
        .map(|(total, percent)| Measure {
            percent,
            current: progress.current.min(total),
            total,
            unit: progress.unit,
            left,
        });
    Told {
        step: progress.step,
        reported: heard_of(progress),
        measure,
    }
}

/// Whether `value` is told at once, whatever the hold: a new step, a total
/// learned or lost, or the total reached.
fn at_once(exposed: &Told, value: &Told) -> bool {
    let reached = |told: &Told| {
        told.measure
            .is_some_and(|measure| measure.current >= measure.total)
    };
    exposed.step != value.step
        || exposed.measure.is_some() != value.measure.is_some()
        || (reached(value) && !reached(exposed))
}

/// The value text of `told`, worded by `word`: the step and the working
/// text when there is no total, with when its run was heard of, read in
/// `zone`, once known; otherwise the step, the percentage, the amounts and
/// the time left once known. The step is its own message, a whole clause,
/// which the value's message places: the code joins nothing.
pub(crate) fn value_text(
    told: &Told,
    zone: Option<&api::IanaZone>,
    word: impl Fn(MessageId, &[(&str, MsgArg)]) -> String,
) -> String {
    let step = told.step.and_then(step_message);
    let Some(measure) = told.measure else {
        let words = step.unwrap_or(msg::UI_PROGRESS_WORKING);
        let (id, at) = match told.reported {
            None => return word(words, &[]),
            Some(Heard::Last(at)) => (msg::UI_PROGRESS_UNKNOWN_VALUE, at),
            Some(Heard::Since(at)) => (msg::UI_PROGRESS_SINCE_VALUE, at),
        };
        return word(
            id,
            &[
                ("step", MsgArg::Text(word(words, &[]))),
                (
                    "when",
                    MsgArg::Timestamp {
                        utc_ms: at.as_millisecond(),
                        zone: zone.cloned(),
                    },
                ),
            ],
        );
    };
    let amount = |amount| match measure.unit {
        ProgressUnit::Bytes => MsgArg::Bytes(amount),
        ProgressUnit::Count | ProgressUnit::Unknown => MsgArg::Count(amount),
    };
    let (left, minutes, hours) = match measure.left {
        None => ("none", 0, 0),
        Some(Left::Soon) => ("soon", 0, 0),
        Some(Left::Minutes(minutes)) => ("minutes", minutes, 0),
        Some(Left::Hours(hours)) => ("hours", 0, hours),
    };
    word(
        msg::UI_PROGRESS_VALUE,
        &[
            (
                "step",
                MsgArg::Text(step.map_or_else(|| "none".to_owned(), |step| word(step, &[]))),
            ),
            ("percent", MsgArg::Count(u64::from(measure.percent))),
            ("done", amount(measure.current)),
            ("total", amount(measure.total)),
            ("left", MsgArg::Text(left.to_owned())),
            ("minutes", MsgArg::Count(minutes)),
            ("hours", MsgArg::Count(hours)),
        ],
    )
}

/// What clears a timer the page set: the handle it gave.
pub(crate) trait Clear {
    fn clear(self);
}

/// The one timer a bar waits on for its next value: a newer one replaces
/// it, and the bar's going clears it, so a bar that is gone leaves no timer
/// to fire.
#[derive(Debug)]
pub(crate) struct Wake<H: Clear> {
    pending: Option<H>,
}

impl<H: Clear> Default for Wake<H> {
    fn default() -> Self {
        Self { pending: None }
    }
}

impl<H: Clear> Wake<H> {
    /// Waits on `handle`'s timer, clearing the one waited on before.
    pub(crate) fn set(&mut self, handle: H) {
        if let Some(before) = self.pending.replace(handle) {
            before.clear();
        }
    }

    /// Clears the timer waited on, if any: the bar told what it held, or
    /// is going.
    pub(crate) fn clear(&mut self) {
        if let Some(pending) = self.pending.take() {
            pending.clear();
        }
    }
}

/// A run's progress as a whole percent of its total. A total of nothing or
/// zero cannot be a share, so there is none rather than a wrong one. A count
/// past its total is all of it: both come from a worker's report, so the
/// count is held to the total first, and the product is taken in `u128`,
/// where a `u64` times 100 can't overflow.
pub(crate) fn percent(current: u64, total: Option<u64>) -> Option<u8> {
    total.filter(|total| *total > 0).map(|total| {
        let share = u128::from(current.min(total)) * 100 / u128::from(total);
        u8::try_from(share).unwrap_or(100)
    })
}

/// What a bar's Status cell says of its run's progress besides the bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ProgressText {
    /// The step's message above the bar, while the bar shows a percentage.
    pub(crate) above: Option<MessageId>,
    /// What stands beside the bar while it shows no percentage: the step's
    /// message, or that the run is working when it names none this build
    /// knows.
    pub(crate) unknown: MessageId,
}

/// What `progress` says of the step its run is in (§4.4; §16, decision 82).
pub(crate) fn progress_text(progress: &Progress) -> ProgressText {
    let step = progress.step.and_then(step_message);
    let with_percent = percent(progress.current, progress.total).is_some();
    ProgressText {
        above: step.filter(|_| with_percent),
        unknown: step.unwrap_or(msg::UI_PROGRESS_WORKING),
    }
}

/// The message of `step`; `None` for one this build doesn't know.
pub(crate) fn step_message(step: api::OperationStep) -> Option<MessageId> {
    use api::OperationStep as S;
    Some(match step {
        S::ReadingIndex => msg::UI_STEP_READING_INDEX,
        S::GettingSnapshots => msg::UI_STEP_GETTING_SNAPSHOTS,
        S::BackingUp => msg::UI_STEP_BACKING_UP,
        S::ListingPacks => msg::UI_STEP_LISTING_PACKS,
        S::CheckingCache => msg::UI_STEP_CHECKING_CACHE,
        S::CheckingHotRepository => msg::UI_STEP_CHECKING_HOT_REPOSITORY,
        S::CheckingTrees => msg::UI_STEP_CHECKING_TREES,
        S::ReadingPackData => msg::UI_STEP_READING_PACK_DATA,
        S::FindingUsedData => msg::UI_STEP_FINDING_USED_DATA,
        S::MarkingUnusedPacks => msg::UI_STEP_MARKING_UNUSED_PACKS,
        S::Repacking => msg::UI_STEP_REPACKING,
        S::RebuildingIndex => msg::UI_STEP_REBUILDING_INDEX,
        S::DeletingUnusedData => msg::UI_STEP_DELETING_UNUSED_DATA,
        S::DeletingSnapshots => msg::UI_STEP_DELETING_SNAPSHOTS,
        S::SavingSnapshots => msg::UI_STEP_SAVING_SNAPSHOTS,
        S::Unknown => return None,
    })
}

#[cfg(test)]
mod tests {
    use api::{OperationStep, ProgressUnit};
    use l10n::Localizer;

    use super::*;
    use crate::routes::text_with;

    const GIB: u64 = 1 << 30;

    fn at(seconds: u64) -> Duration {
        Duration::from_secs(seconds)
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

    fn heard(raw: &str) -> jiff::Timestamp {
        raw.parse().expect("an RFC 3339 instant")
    }

    /// A report with no total, which the daemon heard at `raw`.
    fn heard_working(current: u64, raw: &str) -> Progress {
        Progress {
            reported_at: Some(heard(raw)),
            ..report(Some(OperationStep::BackingUp), current, None)
        }
    }

    fn backing_up(current: u64, total: u64) -> Progress {
        report(Some(OperationStep::BackingUp), current, Some(total))
    }

    /// A report of the backing-up step, which the daemon stamped `seconds`
    /// after an instant of its own.
    fn stamped(current: u64, total: u64, seconds: i64) -> Progress {
        Progress {
            reported_at: jiff::Timestamp::from_second(1_793_354_400 + seconds).ok(),
            ..backing_up(current, total)
        }
    }

    fn measured(progress: Progress, percent: u8, left: Option<Left>) -> Next {
        Next::Tell(Told {
            step: progress.step,
            measure: Some(Measure {
                percent,
                current: progress.current,
                total: progress.total.unwrap_or_default(),
                unit: progress.unit,
                left,
            }),
            reported: None,
        })
    }

    #[test]
    fn the_first_report_is_told_at_once() {
        let mut teller = Teller::default();
        assert_eq!(
            teller.report(backing_up(2, 10), at(100)),
            measured(backing_up(2, 10), 20, None)
        );
    }

    // A count past its total is all of it in the amounts too, as it is in
    // the share: never "12 of 10" beside 100% (#138).
    #[test]
    fn the_amounts_never_say_more_done_than_the_total() {
        let mut teller = Teller::default();
        assert_eq!(
            teller.report(backing_up(12, 10), at(100)),
            measured(backing_up(10, 10), 100, None)
        );
    }

    /// While the step stays the same, a change waits until 30 s after the
    /// value last told, and then the latest report is told.
    #[test]
    fn a_change_within_thirty_seconds_of_the_last_value_told_waits_for_them() {
        let mut teller = Teller::default();
        teller.report(backing_up(2, 10), at(100));
        assert_eq!(
            teller.report(backing_up(3, 10), at(110)),
            Next::WaitUntil(at(130))
        );
        assert_eq!(
            teller.report(backing_up(4, 10), at(129)),
            Next::WaitUntil(at(130))
        );
        assert_eq!(teller.wake(at(129)), Next::WaitUntil(at(130)));
        assert_eq!(teller.wake(at(130)), measured(backing_up(4, 10), 40, None));
        // The next 30 s run from that value.
        assert_eq!(
            teller.report(backing_up(5, 10), at(131)),
            Next::WaitUntil(at(160))
        );
    }

    /// A report back at the value the bar exposes drops the value held
    /// before it, so the end of the hold tells nothing stale.
    #[test]
    fn a_report_back_at_the_value_told_drops_the_value_held_before_it() {
        let mut teller = Teller::default();
        teller.report(backing_up(2, 10), at(100));
        assert_eq!(
            teller.report(backing_up(3, 10), at(110)),
            Next::WaitUntil(at(130))
        );
        assert_eq!(teller.report(backing_up(2, 10), at(115)), Next::Keep);
        assert_eq!(teller.wake(at(130)), Next::Keep);
    }

    /// A browser's timer counts whole milliseconds, so the wait is rounded
    /// up: a timer that fired before the hold is over would only be set again.
    #[test]
    fn a_wait_lasts_until_the_hold_is_over_in_whole_milliseconds() {
        let now = Duration::from_millis(10_000);
        assert_eq!(
            wait_for(now + Duration::from_micros(19_999_700), now),
            Duration::from_millis(20_000)
        );
        assert_eq!(
            wait_for(now + Duration::from_millis(20_000), now),
            Duration::from_millis(20_000)
        );
        assert_eq!(wait_for(now, now + Duration::from_secs(1)), Duration::ZERO);
    }

    #[test]
    fn a_change_thirty_seconds_or_more_after_the_last_value_told_is_told_at_once() {
        let mut teller = Teller::default();
        teller.report(stamped(2, 10, 100), at(100));
        // 1 in 30 s, 7 to go: 3.5 minutes.
        assert_eq!(
            teller.report(stamped(3, 10, 130), at(130)),
            measured(backing_up(3, 10), 30, Some(Left::Minutes(4)))
        );
        // 2 in 400 s, 6 to go: 20 minutes.
        assert_eq!(
            teller.report(stamped(4, 10, 500), at(500)),
            measured(backing_up(4, 10), 40, Some(Left::Minutes(20)))
        );
    }

    /// Nothing new to tell, nothing to wait for: an unknown size counting on
    /// says the same thing, and so does the same report again.
    #[test]
    fn a_report_that_tells_nothing_new_keeps_what_is_told() {
        let mut teller = Teller::default();
        let working = |current| report(Some(OperationStep::BackingUp), current, None);
        assert_eq!(
            teller.report(working(8), at(100)),
            Next::Tell(Told {
                step: Some(OperationStep::BackingUp),
                measure: None,
                reported: None,
            })
        );
        assert_eq!(teller.report(working(4096), at(101)), Next::Keep);
        assert_eq!(teller.wake(at(200)), Next::Keep);
        let mut same = Teller::default();
        same.report(backing_up(2, 10), at(100));
        assert_eq!(same.report(backing_up(2, 10), at(101)), Next::Keep);
    }

    /// A run with no total that reports again is told when, like any other
    /// change: at most every 30 s, and the time never ticks between reports.
    /// With a percentage, the percentage says the run is alive: when it
    /// last reported is no news of its own.
    #[test]
    fn when_a_run_without_a_total_last_reported_is_told_at_most_every_thirty_seconds() {
        let mut teller = Teller::default();
        let told = |raw| {
            Next::Tell(Told {
                step: Some(OperationStep::BackingUp),
                measure: None,
                reported: Some(Heard::Last(heard(raw))),
            })
        };
        assert_eq!(
            teller.report(heard_working(8, "2026-11-09T10:01:00Z"), at(100)),
            told("2026-11-09T10:01:00Z")
        );
        assert_eq!(
            teller.report(heard_working(16, "2026-11-09T10:01:10Z"), at(110)),
            Next::WaitUntil(at(130))
        );
        assert_eq!(teller.wake(at(130)), told("2026-11-09T10:01:10Z"));
        assert_eq!(teller.wake(at(200)), Next::Keep, "no new report");
        let mut measured_teller = Teller::default();
        let at_total = |raw| Progress {
            reported_at: Some(heard(raw)),
            ..backing_up(2, 10)
        };
        assert_eq!(
            measured_teller.report(at_total("2026-11-09T10:01:00Z"), at(100)),
            measured(backing_up(2, 10), 20, None)
        );
        assert_eq!(
            measured_teller.report(at_total("2026-11-09T10:01:10Z"), at(110)),
            Next::Keep
        );
    }

    #[test]
    fn a_new_step_is_told_at_once() {
        let mut teller = Teller::default();
        teller.report(
            report(Some(OperationStep::ReadingIndex), 3, Some(10)),
            at(100),
        );
        assert_eq!(
            teller.report(backing_up(1, 10), at(101)),
            measured(backing_up(1, 10), 10, None)
        );
        let none = report(None, 2, Some(10));
        assert_eq!(teller.report(none, at(102)), measured(none, 20, None));
    }

    /// A total learned or lost changes what the bar is: a percentage, or the
    /// working text in its place.
    #[test]
    fn a_total_learned_or_lost_is_told_at_once() {
        let mut teller = Teller::default();
        teller.report(report(Some(OperationStep::BackingUp), 8, None), at(100));
        assert_eq!(
            teller.report(backing_up(1, 4), at(101)),
            measured(backing_up(1, 4), 25, None)
        );
        assert_eq!(
            teller.report(report(Some(OperationStep::BackingUp), 9, None), at(102)),
            Next::Tell(Told {
                step: Some(OperationStep::BackingUp),
                measure: None,
                reported: None,
            })
        );
    }

    #[test]
    fn the_end_of_a_step_is_told_at_once() {
        let mut teller = Teller::default();
        teller.report(backing_up(1, 4), at(100));
        assert_eq!(
            teller.report(backing_up(4, 4), at(101)),
            measured(backing_up(4, 4), 100, None)
        );
    }

    /// The time left joins the value told once the pace can say it, and
    /// waits for the hold as any other change does.
    #[test]
    fn the_time_left_is_told_with_the_value_once_known() {
        let mut teller = Teller::default();
        teller.report(stamped(2 * GIB, 20 * GIB, 0), at(0));
        assert_eq!(
            teller.report(stamped(4 * GIB, 20 * GIB, 60), at(60)),
            measured(backing_up(4 * GIB, 20 * GIB), 20, Some(Left::Minutes(8)))
        );
    }

    /// The time left is measured by when the daemon stamped each report, not
    /// when the bar heard it: a bar that hears the latest report again a
    /// minute on tells the same time left (#2329).
    #[test]
    fn a_report_heard_again_later_leaves_the_time_left_as_it_was() {
        let mut teller = Teller::default();
        teller.report(stamped(2 * GIB, 20 * GIB, 0), at(0));
        teller.report(stamped(4 * GIB, 20 * GIB, 60), at(10));
        assert_eq!(
            teller.wake(at(30)),
            measured(backing_up(4 * GIB, 20 * GIB), 20, Some(Left::Minutes(8)))
        );
        assert_eq!(
            teller.report(stamped(4 * GIB, 20 * GIB, 60), at(70)),
            Next::Keep
        );
    }

    /// A report the daemon didn't stamp measures nothing, so it is told
    /// with no time left: never the one the stamped reports before it, of
    /// another measure, had (#2329).
    #[test]
    fn a_report_without_its_instant_is_told_with_no_time_left() {
        let mut teller = Teller::default();
        teller.report(stamped(2 * GIB, 20 * GIB, 0), at(0));
        teller.report(stamped(4 * GIB, 20 * GIB, 60), at(60));
        let unstamped = report(Some(OperationStep::ReadingIndex), 0, Some(100));
        assert_eq!(
            teller.report(unstamped, at(61)),
            measured(unstamped, 0, None)
        );
    }

    /// A report of no known operation measures nothing either, so it is
    /// told with no time left: never the one the operation before it had
    /// (#2330).
    #[test]
    fn a_report_of_no_known_run_is_told_with_no_time_left() {
        let mut teller = Teller::default();
        teller.report(stamped(2 * GIB, 20 * GIB, 0), at(0));
        teller.report(stamped(4 * GIB, 20 * GIB, 60), at(60));
        // Of the same step and rising, so only the run tells it apart; heard
        // once the hold is over, so it is told at once.
        let unknown = Progress {
            run: None,
            ..stamped(5 * GIB, 20 * GIB, 90)
        };
        assert_eq!(
            teller.report(unknown, at(90)),
            measured(backing_up(5 * GIB, 20 * GIB), 25, None)
        );
    }

    /// What `told` reads in English, without the isolation marks a reader
    /// never hears.
    fn english(told: &Told) -> String {
        let localizer = Localizer::new(&[]);
        value_text(told, None, |id, args| text_with(&localizer, id, args))
            .replace(['\u{2068}', '\u{2069}'], "")
    }

    fn told(
        step: Option<OperationStep>,
        unit: ProgressUnit,
        (percent, current, total): (u8, u64, u64),
        left: Option<Left>,
    ) -> Told {
        Told {
            step,
            measure: Some(Measure {
                percent,
                current,
                total,
                unit,
                left,
            }),
            reported: None,
        }
    }

    #[test]
    fn the_value_text_says_the_step_the_percentage_the_amounts_and_the_time_left() {
        let backing_up = Some(OperationStep::BackingUp);
        assert_eq!(
            english(&told(
                backing_up,
                ProgressUnit::Bytes,
                (42, 3_328_599_655, 7_945_689_498),
                Some(Left::Minutes(6))
            )),
            "Backing up… 42%, 3.1 GiB of 7.4 GiB, about 6 minutes left"
        );
        assert_eq!(
            english(&told(
                Some(OperationStep::ReadingIndex),
                ProgressUnit::Count,
                (30, 3, 10),
                None
            )),
            "Reading the index… 30%, 3 of 10"
        );
        assert_eq!(
            english(&told(
                backing_up,
                ProgressUnit::Bytes,
                (99, 99, 100),
                Some(Left::Soon)
            )),
            "Backing up… 99%, 99 B of 100 B, less than a minute left"
        );
        assert_eq!(
            english(&told(
                backing_up,
                ProgressUnit::Count,
                (1, 1, 100),
                Some(Left::Minutes(1))
            )),
            "Backing up… 1%, 1 of 100, about 1 minute left"
        );
        assert_eq!(
            english(&told(
                backing_up,
                ProgressUnit::Count,
                (1, 1, 100),
                Some(Left::Hours(1))
            )),
            "Backing up… 1%, 1 of 100, about 1 hour left"
        );
        assert_eq!(
            english(&told(
                backing_up,
                ProgressUnit::Count,
                (1, 1, 100),
                Some(Left::Hours(3))
            )),
            "Backing up… 1%, 1 of 100, about 3 hours left"
        );
    }

    /// No step this build knows: the value text starts at the percentage. A
    /// unit it doesn't know is a plain number.
    #[test]
    fn the_value_text_without_a_step_or_a_unit_this_build_knows() {
        assert_eq!(
            english(&told(None, ProgressUnit::Count, (25, 1, 4), None)),
            "25%, 1 of 4"
        );
        assert_eq!(
            english(&told(
                Some(OperationStep::Unknown),
                ProgressUnit::Unknown,
                (25, 100, 400),
                None
            )),
            "25%, 100 of 400"
        );
    }

    /// Without a total the value text is the step, or that the operation is
    /// working: never a percentage (#422).
    #[test]
    fn the_value_text_without_a_total_is_the_step_or_working() {
        assert_eq!(
            english(&Told {
                step: Some(OperationStep::ReadingIndex),
                measure: None,
                reported: None,
            }),
            "Reading the index…"
        );
        assert_eq!(
            english(&Told {
                step: None,
                measure: None,
                reported: None,
            }),
            "Working…"
        );
    }

    /// Without a total, once the daemon has said when it heard the run,
    /// the value text says so after the step or the working text: an exact
    /// instant in the page's zone, which never ticks.
    #[test]
    fn the_value_text_without_a_total_says_when_its_run_last_reported() {
        let localizer = Localizer::new(&[]);
        let instant = crate::routes::instant(&localizer, "2026-11-09T10:01:00Z", None)
            .replace(['\u{2068}', '\u{2069}'], "");
        for (step, words) in [
            (Some(OperationStep::BackingUp), "Backing up…"),
            (None, "Working…"),
        ] {
            assert_eq!(
                english(&Told {
                    step,
                    measure: None,
                    reported: Some(Heard::Last(heard("2026-11-09T10:01:00Z"))),
                }),
                format!("{words} Last report at {instant}")
            );
        }
    }

    /// Without a total, a step that has counted nothing says since when it
    /// has been in that step, after the step or the working text.
    #[test]
    fn the_value_text_of_a_step_that_counts_nothing_says_since_when() {
        let localizer = Localizer::new(&[]);
        let instant = crate::routes::instant(&localizer, "2026-11-09T10:01:00Z", None)
            .replace(['\u{2068}', '\u{2069}'], "");
        for (step, words) in [
            (Some(OperationStep::ReadingIndex), "Reading the index…"),
            (None, "Working…"),
        ] {
            assert_eq!(
                english(&Told {
                    step,
                    measure: None,
                    reported: Some(Heard::Since(heard("2026-11-09T10:01:00Z"))),
                }),
                format!("{words} Since {instant}")
            );
        }
    }

    /// HTML's `datetime` allows at most three digits of a second, and the
    /// daemon's clock gives nine.
    #[test]
    fn a_machine_reads_an_instant_to_the_millisecond() {
        assert_eq!(
            datetime(heard("2026-11-09T10:01:00.123456789Z")),
            "2026-11-09T10:01:00.123Z"
        );
        assert_eq!(
            datetime(heard("2026-11-09T10:01:00Z")),
            "2026-11-09T10:01:00Z"
        );
    }

    /// A timer the page set, as its handle: what clears it marks it so.
    #[derive(Debug)]
    struct Timer(std::rc::Rc<std::cell::Cell<bool>>);

    impl Clear for Timer {
        fn clear(self) {
            self.0.set(true);
        }
    }

    fn timer() -> (Timer, std::rc::Rc<std::cell::Cell<bool>>) {
        let cleared = std::rc::Rc::new(std::cell::Cell::new(false));
        (Timer(std::rc::Rc::clone(&cleared)), cleared)
    }

    /// A bar waits on one timer at a time: a new wait clears the one before.
    #[test]
    fn a_new_wait_clears_the_timer_waited_on_before() {
        let (first, first_cleared) = timer();
        let (second, second_cleared) = timer();
        let mut wake = Wake::default();
        wake.set(first);
        assert!(!first_cleared.get());
        wake.set(second);
        assert!(first_cleared.get());
        assert!(!second_cleared.get());
    }

    /// A row that goes away, or a bar that tells at once what it held, leaves
    /// no timer to fire; clearing again clears nothing more.
    #[test]
    fn a_bar_that_goes_away_leaves_no_timer_to_fire() {
        let (waited, cleared) = timer();
        let mut wake = Wake::default();
        wake.set(waited);
        wake.clear();
        assert!(cleared.get());
        wake.clear();
        let (next, next_cleared) = timer();
        wake.set(next);
        assert!(!next_cleared.get());
    }

    /// A run says the step it is in: beside its bar while the bar shows no
    /// percentage, and above it while it shows one, so the percentage is
    /// read as that step's. A step it doesn't know, or none, is working.
    #[test]
    fn a_row_says_its_step_beside_a_bar_with_no_percentage_and_above_one_with_one() {
        use api::OperationStep as S;
        let at = |step, total| {
            progress_text(&Progress {
                total,
                ..report(step, 3, None)
            })
        };
        assert_eq!(
            at(Some(S::BackingUp), None),
            ProgressText {
                above: None,
                unknown: msg::UI_STEP_BACKING_UP,
            }
        );
        assert_eq!(
            at(Some(S::ReadingIndex), Some(10)),
            ProgressText {
                above: Some(msg::UI_STEP_READING_INDEX),
                unknown: msg::UI_STEP_READING_INDEX,
            }
        );
        for step in [None, Some(S::Unknown)] {
            for total in [None, Some(10)] {
                assert_eq!(
                    at(step, total),
                    ProgressText {
                        above: None,
                        unknown: msg::UI_PROGRESS_WORKING,
                    },
                    "{step:?} of {total:?}"
                );
            }
        }
    }

    /// A row says when its run was heard of only while its bar shows no
    /// percentage, and only when the daemon said when: since when its step
    /// began while the step has counted nothing, since such a step reports
    /// only as it begins and ends, and its last report once it counts.
    #[test]
    fn a_row_says_since_when_a_step_that_counts_nothing_began_and_when_a_counting_one_last_reported()
     {
        let began = heard("2026-11-09T10:01:00Z");
        let last = heard("2026-11-09T10:03:00Z");
        let heard_at = |current, total, reported_at| {
            heard_of(&Progress {
                total,
                reported_at,
                since: Some(began),
                ..report(None, current, None)
            })
        };
        assert_eq!(heard_at(0, None, Some(last)), Some(Heard::Since(began)));
        assert_eq!(heard_at(3, None, Some(last)), Some(Heard::Last(last)));
        assert_eq!(
            heard_at(3, Some(0), Some(last)),
            Some(Heard::Last(last)),
            "a total of nothing"
        );
        assert_eq!(heard_at(3, Some(10), Some(last)), None);
        assert_eq!(heard_at(0, Some(10), Some(last)), None, "0 %");
        assert_eq!(heard_at(3, None, None), None);
    }

    #[test]
    fn each_step_has_a_message_of_its_own() {
        use api::OperationStep as S;
        let messages = [
            (S::ReadingIndex, msg::UI_STEP_READING_INDEX),
            (S::GettingSnapshots, msg::UI_STEP_GETTING_SNAPSHOTS),
            (S::BackingUp, msg::UI_STEP_BACKING_UP),
            (S::ListingPacks, msg::UI_STEP_LISTING_PACKS),
            (S::CheckingCache, msg::UI_STEP_CHECKING_CACHE),
            (
                S::CheckingHotRepository,
                msg::UI_STEP_CHECKING_HOT_REPOSITORY,
            ),
            (S::CheckingTrees, msg::UI_STEP_CHECKING_TREES),
            (S::ReadingPackData, msg::UI_STEP_READING_PACK_DATA),
            (S::FindingUsedData, msg::UI_STEP_FINDING_USED_DATA),
            (S::MarkingUnusedPacks, msg::UI_STEP_MARKING_UNUSED_PACKS),
            (S::Repacking, msg::UI_STEP_REPACKING),
            (S::RebuildingIndex, msg::UI_STEP_REBUILDING_INDEX),
            (S::DeletingUnusedData, msg::UI_STEP_DELETING_UNUSED_DATA),
            (S::DeletingSnapshots, msg::UI_STEP_DELETING_SNAPSHOTS),
            (S::SavingSnapshots, msg::UI_STEP_SAVING_SNAPSHOTS),
        ];
        for (step, message) in messages {
            assert_eq!(step_message(step), Some(message), "{step:?}");
        }
        assert_eq!(step_message(S::Unknown), None);
    }

    #[test]
    fn progress_is_a_whole_percent_of_a_known_total_and_none_without_one() {
        assert_eq!(percent(3, Some(4)), Some(75));
        assert_eq!(percent(1, Some(3)), Some(33));
        assert_eq!(
            percent(0, Some(3)),
            Some(0),
            "nothing of a known total is 0%"
        );
        assert_eq!(percent(5, Some(0)), None, "zero of nothing is no share");
        assert_eq!(percent(9, None), None, "a total not known yet is no share");
    }

    // Both numbers come from a worker's report, outside the process, and
    // nothing keeps the count at or under the total: the share stops at 100%
    // rather than wrapping round to a small number, and no product overflows.
    #[test]
    fn progress_is_never_past_a_hundred_percent_nor_wrapped() {
        assert_eq!(
            percent(3, Some(1)),
            Some(100),
            "three of one is all of it, not 44%"
        );
        assert_eq!(
            percent(101, Some(100)),
            Some(100),
            "a count just past its total is all of it, not 101%"
        );
        assert_eq!(
            percent(u64::MAX, Some(u64::MAX)),
            Some(100),
            "all of the largest total is all of it"
        );
        assert_eq!(percent(1, Some(3)), Some(33));
    }

    /// A bar a page names no size for is Small: its track is 0.5em thick,
    /// which is the 0.5rem the bar had before it took a size wherever the
    /// text is 1rem.
    #[test]
    fn a_bar_is_small_unless_its_page_names_another_size() {
        assert_eq!(default_size(), Size::Small);
    }

    /// The bar's own class, which names it, then its tone's, which its fill
    /// takes, and its size's, which its track's thickness is drawn from.
    #[test]
    fn a_bar_takes_its_tone_and_its_size_from_the_shared_vocabulary() {
        for tone in Tone::ALL {
            for size in Size::ALL {
                let class = bar_class(tone, size);
                let classes: Vec<&str> = class.split_whitespace().collect();
                assert_eq!(
                    classes,
                    ["progress", tone.class(), size.class()],
                    "{tone:?} {size:?}"
                );
            }
        }
    }

    // The fill slides back past the track's start by the share it doesn't
    // fill: to the left in a page written left to right, to the right in
    // one written right to left, as the lean its class sets for each
    // direction says.
    #[test]
    fn the_fill_slides_back_past_the_tracks_start_by_the_share_it_does_not_fill() {
        let lean = |variant: &str| {
            FILL.split_whitespace()
                .find_map(|class| {
                    class
                        .strip_prefix(variant)?
                        .strip_prefix("[--progress-lean:")?
                        .strip_suffix(']')
                })
                .unwrap_or_else(|| panic!("FILL sets no {variant}--progress-lean"))
        };
        let drawn =
            |percent, variant| fill_shift(percent).replace("var(--progress-lean)", lean(variant));
        for (percent, left_to_right, right_to_left) in [
            (
                0,
                "translateX(calc(-1 * 100%))",
                "translateX(calc(1 * 100%))",
            ),
            (7, "translateX(calc(-1 * 93%))", "translateX(calc(1 * 93%))"),
            (
                40,
                "translateX(calc(-1 * 60%))",
                "translateX(calc(1 * 60%))",
            ),
            (100, "translateX(calc(-1 * 0%))", "translateX(calc(1 * 0%))"),
        ] {
            assert_eq!(
                drawn(percent, ""),
                left_to_right,
                "{percent}% left to right"
            );
            assert_eq!(
                drawn(percent, "[&:dir(rtl)]:"),
                right_to_left,
                "{percent}% right to left"
            );
        }
    }
}
