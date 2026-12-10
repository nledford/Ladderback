//! The hub's recovery hold as the Machines tab says it (decision 185): the
//! line the hub's answer asks for, its days and hours, what ending recovery
//! mode says, and what a later read announces. Decided here, on the host;
//! `settings/machines.rs` reads the hold and draws it.

use api::{HubRecoveryDto, MsgArg};
use l10n::{Localizer, msg};

use crate::routes::text_with;
use crate::text;

/// The hub's recovery hold as the Machines tab says it (decision 185).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HoldLine {
    /// It runs, this many whole seconds still to go.
    Left(u64),
    /// Its file can't be read, which holds every grant until a person
    /// mends the file and restarts the hub.
    Unreadable,
}

impl HoldLine {
    /// The line the hub's answer asks for: none without a hold.
    pub(crate) fn of(read: &HubRecoveryDto) -> Option<Self> {
        if read.hold_unreadable {
            Some(Self::Unreadable)
        } else {
            read.hold_seconds_left.map(Self::Left)
        }
    }
}

/// `seconds` as whole days and the hours after them, rounded up, so the
/// line never says less than is left: 24 hours make one more day.
pub(crate) fn days_and_hours(seconds: u64) -> (u64, u64) {
    const HOUR: u64 = 3_600;
    const DAY: u64 = 24 * HOUR;
    let days = seconds / DAY;
    let hours = (seconds % DAY).div_ceil(HOUR);
    if hours == 24 {
        (days + 1, 0)
    } else {
        (days, hours)
    }
}

/// What the page says once recovery mode has ended, as the hold stands:
/// the hub grants again now, once its hold has run, or, when it can't read
/// the hold's file, only once a person mends the file and restarts the hub
/// (decision 185).
pub(crate) fn recovery_ended(line: Option<HoldLine>) -> l10n::MessageId {
    match line {
        None => msg::UI_MACHINES_RECOVERY_ENDED,
        Some(HoldLine::Left(_)) => msg::UI_MACHINES_RECOVERY_ENDED_HELD,
        Some(HoldLine::Unreadable) => msg::UI_MACHINES_RECOVERY_ENDED_UNREADABLE,
    }
}

/// What the page says by itself when a later read finds the hold has
/// begun, ended, or become unreadable since the last one; nothing while it
/// only counts down, so the reader isn't told each hour that passes.
pub(crate) fn hold_news(
    localizer: &Localizer,
    was: Option<HoldLine>,
    now: Option<HoldLine>,
) -> Option<String> {
    let kind = |line: Option<HoldLine>| line.map(|line| matches!(line, HoldLine::Unreadable));
    if kind(was) == kind(now) {
        return None;
    }
    Some(match now {
        Some(line) => hold_words(localizer, line),
        None => text(localizer, msg::UI_MACHINES_RECOVERY_HOLD_ENDED),
    })
}

/// The one line of the hub's recovery hold.
pub(crate) fn hold_words(localizer: &Localizer, line: HoldLine) -> String {
    match line {
        HoldLine::Unreadable => text(localizer, msg::UI_MACHINES_RECOVERY_HOLD_UNREADABLE),
        HoldLine::Left(seconds) => match days_and_hours(seconds) {
            (0, hours) => text_with(
                localizer,
                msg::UI_MACHINES_RECOVERY_HOLD_HOURS,
                &[("hours", MsgArg::Count(hours))],
            ),
            (days, hours) => text_with(
                localizer,
                msg::UI_MACHINES_RECOVERY_HOLD_DAYS,
                &[
                    ("days", MsgArg::Count(days)),
                    ("hours", MsgArg::Count(hours)),
                ],
            ),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(seconds: u64) -> String {
        hold_words(&Localizer::new(&[]), HoldLine::Left(seconds))
            .replace(['\u{2068}', '\u{2069}'], "")
    }

    /// The line never says less than is left: a part hour counts as one,
    /// and 24 hours make one more day (decision 185).
    #[test]
    fn the_hold_line_says_whole_days_and_the_hours_after_them_rounded_up() {
        let hold = 7 * 86_400 + 3_600;
        assert_eq!(days_and_hours(hold), (7, 1));
        assert_eq!(days_and_hours(hold - 1), (7, 1));
        assert_eq!(days_and_hours(7 * 86_400), (7, 0));
        assert_eq!(days_and_hours(86_400 - 1), (1, 0));
        assert_eq!(days_and_hours(3_601), (0, 2));
        assert_eq!(days_and_hours(1), (0, 1));
        assert!(
            said(hold).contains("for 7 more days and 1 hour, counted"),
            "{}",
            said(hold)
        );
        assert!(
            said(7 * 86_400).contains("for 7 more days, counted"),
            "{}",
            said(7 * 86_400)
        );
        assert!(said(1).contains("for 1 more hour, counted"), "{}", said(1));
    }

    #[test]
    fn a_hold_the_hub_cant_read_is_its_own_line_and_no_hold_is_none() {
        let mut read = HubRecoveryDto {
            recovering: false,
            needs_handover: false,
            hold_seconds_left: None,
            hold_unreadable: false,
        };
        assert_eq!(HoldLine::of(&read), None);
        read.hold_seconds_left = Some(5);
        assert_eq!(HoldLine::of(&read), Some(HoldLine::Left(5)));
        read.hold_unreadable = true;
        read.hold_seconds_left = None;
        assert_eq!(HoldLine::of(&read), Some(HoldLine::Unreadable));
    }

    /// Ending recovery mode says when the hub grants again: now, once its
    /// hold has run, or once a person mends the hold's file and restarts
    /// the hub (decision 185).
    #[test]
    fn ending_recovery_mode_says_when_the_hub_grants_again() {
        let said = |line| {
            text(&Localizer::new(&[]), recovery_ended(line)).replace(['\u{2068}', '\u{2069}'], "")
        };
        assert_eq!(
            said(None),
            "Recovery mode ended. This hub grants leases again."
        );
        assert_eq!(
            said(Some(HoldLine::Left(5))),
            "Recovery mode ended. This hub grants leases again once its recovery wait has run."
        );
        assert_eq!(
            said(Some(HoldLine::Unreadable)),
            "Recovery mode ended. This hub grants no lease until a person mends its file \
             hub-recovery-hold and restarts the hub."
        );
    }

    /// A later read is said only when the hold begins, ends, or becomes
    /// unreadable, never as it counts down (decision 185).
    #[test]
    fn a_later_read_is_said_only_when_the_hold_begins_ends_or_becomes_unreadable() {
        let localizer = Localizer::new(&[]);
        let news = |was, now| hold_news(&localizer, was, now);
        let left = |seconds| Some(HoldLine::Left(seconds));
        let unreadable = Some(HoldLine::Unreadable);
        assert_eq!(news(None, None), None);
        assert_eq!(news(left(7_200), left(3_600)), None);
        assert_eq!(news(unreadable, unreadable), None);
        assert_eq!(
            news(left(3_600), None).map(|said| said.replace(['\u{2068}', '\u{2069}'], "")),
            Some(
                "This hub's recovery wait has ended, so it grants leases and maintains its own again."
                    .to_owned()
            )
        );
        assert_eq!(news(None, left(3_600)), Some(said(3_600)));
        assert_eq!(news(unreadable, left(3_600)), Some(said(3_600)));
        assert_eq!(
            news(left(3_600), unreadable),
            Some(hold_words(&localizer, HoldLine::Unreadable))
        );
    }
}
