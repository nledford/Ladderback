use api::IanaZone;
use l10n::Localizer;

use super::{LogNote, notes, written_at};

#[test]
fn a_run_that_keeps_every_line_it_wrote_needs_no_note() {
    assert_eq!(notes(3, 0, 0), []);
}

#[test]
fn a_run_that_wrote_no_line_says_so() {
    assert_eq!(notes(0, 0, 0), [LogNote::NoLines]);
}

#[test]
fn a_run_that_let_go_of_its_oldest_lines_says_how_many() {
    assert_eq!(notes(5012, 12, 0), [LogNote::LetGo(12)]);
    assert_eq!(notes(2, 1, 0), [LogNote::LetGo(1)]);
}

/// Gone from the first line let go that leaves none, not a line later.
#[test]
fn a_run_whose_every_line_was_let_go_says_they_are_gone() {
    assert_eq!(notes(4200, 4200, 0), [LogNote::Gone]);
    assert_eq!(notes(1, 1, 0), [LogNote::Gone]);
}

/// Lines lost while the log was busy are not the run's oldest, and a run
/// that lost every line it wrote still wrote some.
#[test]
fn a_run_that_lost_lines_while_the_log_was_busy_says_how_many_apart() {
    assert_eq!(notes(6, 0, 3), [LogNote::Lost(3)]);
    assert_eq!(notes(5012, 12, 1), [LogNote::LetGo(12), LogNote::Lost(1)]);
    assert_eq!(notes(4, 4, 2), [LogNote::Gone, LogNote::Lost(2)]);
    assert_eq!(notes(0, 0, 5), [LogNote::Lost(5)]);
}

/// A line's time is written as the page writes an instant, in the viewer's
/// zone, not as the wire gives it; one that doesn't parse is shown as it
/// came. It is compared with `instant` itself, not a pinned string: how
/// `instant` words a time, and whether it heeds the zone, depends on which
/// date formatter the build holds (`l10n`'s `icu` feature), and a build of
/// `web` alone, as `cargo mutants` makes, holds another than the
/// workspace's, one that words every time in UTC.
#[test]
fn a_lines_time_is_written_as_the_page_writes_an_instant() {
    let localizer = Localizer::new(&["en-US".parse().unwrap()]);
    let at = "2026-11-09T10:00:02.000Z";
    let new_york = IanaZone::try_from("America/New_York".to_owned()).unwrap();
    let in_utc = written_at(&localizer, at, None);
    let in_new_york = written_at(&localizer, at, Some(&new_york));
    assert_eq!(in_utc, crate::routes::instant(&localizer, at, None));
    assert_eq!(
        in_new_york,
        crate::routes::instant(&localizer, at, Some(&new_york))
    );
    assert_ne!(in_utc, at);
    assert_eq!(written_at(&localizer, "yesterday", None), "yesterday");
}
