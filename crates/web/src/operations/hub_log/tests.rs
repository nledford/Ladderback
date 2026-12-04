use std::collections::BTreeMap;

use api::{
    ErrorCode, LogLevelDto, LogLineDto, MachineOperationDto, MachineOutcomeDto, MachineWarningDto,
};

use super::{
    NoPage, OPERATIONS_HEADING_ID, OpenLog, Reading, RunTime, back_to, button_id, expanded,
    has_log, join, log_url, press, refusal_clears, worth_again,
};

fn run(outcome: MachineOutcomeDto, warnings: usize, more: Option<u64>) -> MachineOperationDto {
    MachineOperationDto {
        operation: "0194f3a2-0000-7000-8000-000000000001".to_owned(),
        started_at: None,
        ended_at: None,
        outcome,
        code: None,
        args: BTreeMap::new(),
        detail: None,
        warnings: (0..warnings)
            .map(|_| MachineWarningDto {
                code: "file-unreadable".to_owned(),
                count: 1,
            })
            .collect(),
        more_warnings: more,
    }
}

#[test]
fn a_failed_run_has_a_log() {
    assert!(has_log(&run(MachineOutcomeDto::Failed, 0, None)));
}

#[test]
fn a_run_that_ended_with_warnings_has_a_log() {
    assert!(has_log(&run(MachineOutcomeDto::Succeeded, 1, None)));
    assert!(has_log(&run(MachineOutcomeDto::Canceled, 0, Some(3))));
}

#[test]
fn a_running_or_clean_run_has_none() {
    assert!(!has_log(&run(MachineOutcomeDto::Running, 2, None)));
    assert!(!has_log(&run(MachineOutcomeDto::Succeeded, 0, None)));
    assert!(!has_log(&run(MachineOutcomeDto::Succeeded, 0, Some(0))));
    assert!(!has_log(&run(MachineOutcomeDto::Canceled, 0, None)));
}

#[test]
fn the_newest_page_and_an_older_one_have_their_addresses() {
    let machine = "0194f3a2-6b1c-7d2e-8f30-415263748596";
    let operation = "0194f3a2-0000-7000-8000-000000000001";
    assert_eq!(
        log_url("https://hub:9443", machine, operation, None),
        "https://hub:9443/api/v1/hub/machines/0194f3a2-6b1c-7d2e-8f30-415263748596/operations/0194f3a2-0000-7000-8000-000000000001/log"
    );
    assert_eq!(
        log_url("", machine, operation, Some(41)),
        "/api/v1/hub/machines/0194f3a2-6b1c-7d2e-8f30-415263748596/operations/0194f3a2-0000-7000-8000-000000000001/log?before=41"
    );
}

/// An ID is written as one segment of the path, whatever it holds.
#[test]
fn an_id_is_written_as_one_segment() {
    assert_eq!(
        log_url("", "a/b c", "é?", None),
        "/api/v1/hub/machines/a%2Fb%20c/operations/%C3%A9%3F/log"
    );
    assert_eq!(button_id("a b"), "run-log-button-a%20b");
}

#[test]
fn each_run_has_its_own_log_button() {
    assert_ne!(button_id("one"), button_id("two"));
}

fn run_of(operation: &str, started: Option<&str>, ended: Option<&str>) -> MachineOperationDto {
    MachineOperationDto {
        operation: operation.to_owned(),
        started_at: started.map(str::to_owned),
        ended_at: ended.map(str::to_owned),
        ..run(MachineOutcomeDto::Failed, 0, None)
    }
}

const STARTED: &str = "2026-11-15T09:00:00Z";
const ENDED: &str = "2026-11-15T09:05:00Z";

#[test]
fn pressing_a_log_opens_that_run_named_by_when_it_ended() {
    let opened = press(None, &run_of("one", Some(STARTED), Some(ENDED)));
    assert_eq!(
        opened,
        Some(OpenLog {
            operation: "one".to_owned(),
            when: RunTime::Ended(ENDED.to_owned()),
        })
    );
}

/// A run whose end the machine didn't report is named by its start, and
/// one with neither by nothing.
#[test]
fn a_run_with_no_end_is_named_by_its_start_or_by_nothing() {
    let started = press(None, &run_of("one", Some(STARTED), None));
    assert_eq!(
        started.map(|open| open.when),
        Some(RunTime::Started(STARTED.to_owned()))
    );
    let unknown = press(None, &run_of("one", None, None));
    assert_eq!(unknown.map(|open| open.when), Some(RunTime::Unknown));
}

#[test]
fn pressing_the_open_runs_log_again_closes_it() {
    let row = run_of("one", Some(STARTED), Some(ENDED));
    let open = press(None, &row);
    assert_eq!(press(open.as_ref(), &row), None);
}

/// One log at a time: another run's Log replaces the one shown.
#[test]
fn pressing_another_runs_log_shows_that_one_in_its_place() {
    let open = press(None, &run_of("one", Some(STARTED), Some(ENDED)));
    let other = press(open.as_ref(), &run_of("two", Some(STARTED), None));
    assert_eq!(
        other,
        Some(OpenLog {
            operation: "two".to_owned(),
            when: RunTime::Started(STARTED.to_owned()),
        })
    );
}

#[test]
fn only_the_shown_runs_log_button_is_expanded() {
    let open = press(None, &run_of("one", Some(STARTED), Some(ENDED)));
    assert!(expanded(open.as_ref(), "one"));
    assert!(!expanded(open.as_ref(), "two"));
    assert!(!expanded(None, "one"));
}

#[test]
fn back_to_the_run_goes_to_its_log_button_while_the_table_shows_it() {
    let rows = [run_of("two", None, None), run_of("one", None, None)];
    assert_eq!(back_to("one", &rows), button_id("one"));
}

/// A run that left the table, or that no longer has a Log, hands focus to
/// the operations' heading.
#[test]
fn back_to_a_run_the_table_no_longer_shows_goes_to_the_operations_heading() {
    let rows = [
        run_of("two", None, None),
        MachineOperationDto {
            operation: "three".to_owned(),
            ..run(MachineOutcomeDto::Running, 0, None)
        },
    ];
    assert_eq!(back_to("one", &rows), OPERATIONS_HEADING_ID);
    assert_eq!(back_to("three", &rows), OPERATIONS_HEADING_ID);
}

#[test]
fn only_a_reading_that_may_bring_a_page_soon_is_worth_asking_again() {
    assert!(worth_again(NoPage::Refused(ErrorCode::RunLogNoAnswer)));
    assert!(worth_again(NoPage::Refused(ErrorCode::ReadBusy)));
    for code in [
        ErrorCode::RunLogOnMachine,
        ErrorCode::RunLogUnsupported,
        ErrorCode::RunLogNotSent,
        ErrorCode::OperationUnknown,
        ErrorCode::ReadKindNotAccepted,
    ] {
        assert!(!worth_again(NoPage::Refused(code)), "{code:?}");
    }
}

/// A hub that didn't answer at all, as when the reader's connection
/// dropped, is asked again without closing the panel.
#[test]
fn a_hub_that_didnt_answer_is_worth_asking_again() {
    assert!(worth_again(NoPage::Unreachable));
}

fn line(message: &str) -> LogLineDto {
    LogLineDto {
        at: "2026-11-15T09:00:01.250Z".to_owned(),
        level: LogLevelDto::Info,
        source: "ladderback::backup".to_owned(),
        message: message.to_owned(),
        number: 1,
    }
}

#[test]
fn the_newest_page_replaces_the_lines_shown_and_an_older_one_goes_under_them() {
    let mut shown = vec![line("old")];
    assert_eq!(join(&mut shown, None, vec![line("b"), line("a")]), 2);
    assert_eq!(shown, vec![line("b"), line("a")]);
    assert_eq!(join(&mut shown, Some(7), vec![line("z")]), 1);
    assert_eq!(shown, vec![line("b"), line("a"), line("z")]);
}

#[test]
fn a_second_reading_waits_for_the_first_to_come_back() {
    let mut reading = Reading::default();
    assert!(reading.begin(None));
    assert!(reading.in_flight());
    assert!(!reading.begin(Some(3)));
    assert_eq!(reading.again(), None);
    reading.end();
    assert!(!reading.in_flight());
    assert!(reading.begin(Some(3)));
}

#[test]
fn try_again_reads_the_page_that_failed() {
    let mut reading = Reading::default();
    assert!(reading.begin(None));
    reading.end();
    assert!(reading.begin(Some(41)));
    reading.end();
    assert_eq!(reading.again(), Some(41));
}

#[test]
fn a_refused_newest_page_lets_go_of_the_lines_an_older_one_keeps_them() {
    assert!(refusal_clears(None));
    assert!(!refusal_clears(Some(41)));
}
