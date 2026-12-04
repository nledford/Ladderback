use super::*;
use crate::daemon_log::{LogLevel, READ_MAX_BYTES};

fn line(number: u64, message: &str) -> LogLine {
    let at = Timestamp::from_millisecond(1_800_000_000_000).unwrap();
    LogLine::new(
        at,
        LogLevel::Info,
        "ladderback::worker",
        format_args!("{message}"),
    )
    .numbered(number)
}

fn newest_first(written: u64) -> Vec<LogLine> {
    (1..=written)
        .rev()
        .map(|number| line(number, "said"))
        .collect()
}

fn numbers(page: &RunLogPage) -> Vec<u64> {
    page.lines.iter().map(LogLine::number).collect()
}

fn wrote(written: u64) -> RunCounts {
    RunCounts {
        written,
        ..RunCounts::default()
    }
}

#[test]
fn a_page_is_the_newest_lines_newest_first_and_names_where_the_older_ones_start() {
    let lines = newest_first(250);
    let first = page(&lines, None, wrote(250));
    assert_eq!(first.lines.len(), PAGE_LINES);
    assert_eq!(numbers(&first).first(), Some(&250));
    assert_eq!(numbers(&first).last(), Some(&151));
    assert_eq!(first.next, Some(151));
    let second = page(&lines, first.next, wrote(250));
    assert_eq!(numbers(&second).first(), Some(&150));
    assert_eq!(second.next, Some(51));
    let last = page(&lines, second.next, wrote(250));
    assert_eq!(numbers(&last), (1..=50).rev().collect::<Vec<_>>());
    assert_eq!(last.next, None, "nothing is left below the last page");
}

#[test]
fn a_page_of_exactly_the_lines_left_names_no_next() {
    let lines = newest_first(PAGE_LINES as u64);
    assert_eq!(page(&lines, None, wrote(100)).next, None);
}

#[test]
fn a_page_of_long_lines_stops_within_the_read_cap_and_names_the_next() {
    let long = "x".repeat(4_000);
    let lines: Vec<LogLine> = (1..=20).rev().map(|number| line(number, &long)).collect();
    let read = page(&lines, None, wrote(20));
    let bytes: usize = read.lines.iter().map(LogLine::weight).sum();
    assert!(bytes <= READ_MAX_BYTES);
    assert!(read.lines.len() < 20);
    assert_eq!(read.next, read.lines.last().map(LogLine::number));
}

#[test]
fn a_page_carries_the_runs_counts() {
    let lines = newest_first(3);
    let read = page(
        &lines,
        None,
        RunCounts {
            written: 10,
            let_go: 7,
            lost: 4,
        },
    );
    assert_eq!((read.let_go, read.lost, read.written), (7, 4, 10));
    assert!(!read.gone());
}

#[test]
fn a_run_is_gone_only_when_it_numbered_lines_and_keeps_none() {
    let gone = |let_go, lost, written| {
        page(
            &[],
            None,
            RunCounts {
                written,
                let_go,
                lost,
            },
        )
        .gone()
    };
    assert!(gone(4, 0, 4));
    assert!(!gone(3, 0, 4));
    assert!(!gone(0, 0, 0), "a run that wrote nothing has lost nothing");
    assert!(
        !gone(0, 5, 0),
        "lines lost while the log was busy were never kept"
    );
}

#[test]
fn a_kept_line_counts_its_text_and_its_row() {
    let empty = LogLine::new(
        Timestamp::UNIX_EPOCH,
        LogLevel::Info,
        "ladderback::worker",
        format_args!(""),
    );
    assert_eq!(line_bytes(&empty), 18 + LINE_ROW_BYTES);
    assert_eq!(line_bytes(&line(1, "said")), 22 + LINE_ROW_BYTES);
    assert_eq!(row_bytes(22), 22 + LINE_ROW_BYTES);
}

#[test]
fn a_run_ends_when_it_finished_or_with_no_finish_time_at_its_newest_line_or_start() {
    let at = |seconds: i64| Timestamp::from_second(1_800_000_000 + seconds).unwrap();
    let (started, newest, finished) = (Some(at(0)), Some(at(5)), Some(at(9)));
    assert_eq!(ended(true, finished, newest, started), finished);
    assert_eq!(
        ended(true, None, newest, started),
        newest,
        "ended by recovery"
    );
    assert_eq!(ended(true, None, None, started), started, "keeping no line");
    assert_eq!(ended(false, None, newest, started), None, "still running");
}

#[test]
fn a_run_keeps_its_newest_5000_lines() {
    assert_eq!(oldest_kept(0), 1);
    assert_eq!(oldest_kept(5_000), 1);
    assert_eq!(oldest_kept(5_001), 2);
    assert_eq!(oldest_kept(12_000), 7_001);
}

#[test]
fn a_runs_lines_are_kept_for_exactly_30_days_after_it_ended_and_go_a_second_later() {
    let ended = Timestamp::from_millisecond(1_800_000_000_000).unwrap();
    let at = |delta: SignedDuration| ended.checked_add(delta).unwrap();
    let thirty_days = SignedDuration::from_secs(30 * 24 * 60 * 60);
    assert!(!expired(ended, at(thirty_days)));
    assert!(expired(
        ended,
        at(thirty_days + SignedDuration::from_secs(1))
    ));
    assert!(!expired(ended, at(SignedDuration::from_hours(-1))));
}
