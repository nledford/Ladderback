use api::LogLevelDto;
use api::sync::AgentFrame;
use domain::Timestamp;
use domain::daemon_log::{LogLevel, LogLine};
use domain::fleet::SIGNATURE_BYTES;

use super::*;

fn id() -> ReadId {
    ReadId::from_uuid(domain::Uuid::from_u128(
        0x0192_0000_0000_4000_8000_0000_0000_0001,
    ))
}

fn op() -> OperationId {
    OperationId::from_uuid(domain::Uuid::from_u128(
        0x0193_0000_0000_4000_8000_0000_0000_0001,
    ))
}

/// Line `number` of a run, saying `message`.
fn line(number: u64, message: &str) -> LogLine {
    LogLine::new(
        Timestamp::from_second(1_800_000_000).unwrap(),
        LogLevel::Warn,
        "ladderback::worker",
        format_args!("{message}"),
    )
    .numbered(number)
}

/// The page of `count` lines saying `message`, newest first, with `next`.
fn page(count: u64, message: &str, next: Option<u64>) -> RunLogPage {
    RunLogPage {
        lines: (1..=count).rev().map(|n| line(n, message)).collect(),
        next,
        let_go: 0,
        lost: 0,
        written: 0,
    }
}

/// The text of the signed frame that carries `payload`, as the machine
/// sends it: the largest sequence number and a signature's length.
fn frame_bytes(payload: &[u8]) -> usize {
    AgentFrame::Signed {
        kind: read_result_kind().as_str().to_owned(),
        seq: u64::MAX,
        payload: encoded(payload),
        signature: encoded(&[0; SIGNATURE_BYTES]),
    }
    .to_text()
    .len()
}

fn answered(payload: &[u8]) -> Result<ReadPage, ErrorCode> {
    let (read, answer) = read_read_result(payload).unwrap();
    assert_eq!(read, id());
    answer
}

/// The answer to [`page`] with no line: what the frame holds beyond its
/// lines, room kept for the largest `next`.
fn empty() -> ReadResultPayload {
    ReadResultPayload {
        read_id: id().as_uuid().hyphenated().to_string(),
        lines: Some(Vec::new()),
        next: Some(u64::MAX),
        let_go: Some(0),
        lost: Some(0),
        written: Some(0),
        code: None,
    }
}

#[test]
fn a_read_goes_as_its_payload_and_back() {
    let read = HubRead::OpLog {
        op: op(),
        before: Some(41),
    };
    let (kind, payload) = read_payload(id(), &read);
    assert_eq!(kind, read_kind());
    let request = read_read(&kind, &payload).unwrap().unwrap();
    assert_eq!(
        request,
        ReadRequest {
            id: id(),
            read: Some(read),
        }
    );
}

#[test]
fn a_message_of_another_kind_is_no_read() {
    let (_, payload) = read_payload(
        id(),
        &HubRead::OpLog {
            op: op(),
            before: None,
        },
    );
    assert_eq!(read_read(&read_result_kind(), &payload), Ok(None));
}

/// A kind this build doesn't know is read with its ID, so the machine can
/// refuse it by that ID.
#[test]
fn a_read_of_a_kind_this_build_doesnt_know_keeps_its_id() {
    let payload = ReadPayload {
        read_id: id().as_uuid().hyphenated().to_string(),
        kind: "op-warnings".to_owned(),
        op_id: op().as_uuid().hyphenated().to_string(),
        before: None,
    }
    .to_bytes();
    let request = read_read(&read_kind(), &payload).unwrap().unwrap();
    assert_eq!(
        request,
        ReadRequest {
            id: id(),
            read: None
        }
    );
}

#[test]
fn a_short_page_goes_whole_newest_first() {
    let payload = read_result_payload(id(), &ReadAnswer::Page(page(3, "short", Some(9))));
    let read = answered(&payload).unwrap();
    let numbers: Vec<u64> = read.lines.iter().map(|line| line.number).collect();
    assert_eq!(numbers, [3, 2, 1]);
    assert_eq!(read.next, Some(9));
    let first = read.lines.first().unwrap();
    assert_eq!(first.message, "short");
    assert_eq!(first.level, LogLevelDto::Warn);
    assert_eq!(first.source, "ladderback::worker");
}

/// A page with more lines than fit one frame sends the newest that fit,
/// and the `before` that reads on from the oldest it sent: the frame holds
/// as many as fit, and one more would not.
#[test]
fn a_long_page_sends_the_newest_lines_that_fit_one_frame() {
    let message = "x".repeat(100);
    let payload = read_result_payload(id(), &ReadAnswer::Page(page(100, &message, None)));
    assert!(frame_bytes(&payload) <= MAX_FRAME_BYTES);
    let read = answered(&payload).unwrap();
    let sent = read.lines.len() as u64;
    assert!(sent > 10 && sent < 100, "{sent} lines");
    let numbers: Vec<u64> = read.lines.iter().map(|line| line.number).collect();
    let expected: Vec<u64> = (100 - sent + 1..=100).rev().collect();
    assert_eq!(numbers, expected);
    assert_eq!(read.next, Some(100 - sent + 1));
    // One more line, as long as the others, would not have fit.
    let one_more = serde_json::to_vec(&line_payload(&line(1, &message)))
        .unwrap()
        .len();
    assert!(frame_bytes(&payload) + (one_more + 1) * 4 / 3 > MAX_FRAME_BYTES);
}

/// The lines sent are exactly as many as fit once the comma between each
/// two is counted: for each length of line, `n` lines of `bytes` take
/// `n·bytes + n − 1` of the payload's room.
#[test]
fn the_lines_that_fit_count_the_commas_between_them() {
    let empty = empty();
    let room = payload_room() - empty.to_bytes().len();
    for length in 0..120 {
        let message = "x".repeat(length);
        // Lines 99 down: every number sent takes 2 digits.
        let payload = read_result_payload(id(), &ReadAnswer::Page(page(99, &message, None)));
        let bytes = line_bytes(&line_payload(&line(99, &message)));
        let sent = answered(&payload).unwrap().lines.len();
        assert_eq!(sent, (room + 1) / (bytes + 1), "lines of {bytes} bytes");
    }
}

#[test]
fn a_page_that_fits_whole_keeps_its_next() {
    let payload = read_result_payload(id(), &ReadAnswer::Page(page(1, "one", None)));
    assert_eq!(answered(&payload).unwrap().next, None);
}

/// A line too long for a frame alone is cut at a character boundary,
/// marked cut, and still fits.
#[test]
fn a_line_too_long_for_a_frame_is_cut_at_a_character_boundary() {
    let message = "é".repeat(2000);
    let payload = read_result_payload(id(), &ReadAnswer::Page(page(2, &message, None)));
    assert!(frame_bytes(&payload) <= MAX_FRAME_BYTES);
    let sent = ReadResultPayload::from_bytes(&payload).unwrap();
    let lines = sent.lines.unwrap();
    let [cut_line] = lines.as_slice() else {
        panic!("one line: {lines:?}");
    };
    assert!(cut_line.cut);
    assert_eq!(cut_line.number, 2);
    let kept = cut_line.message.strip_suffix(CUT).unwrap();
    assert!(message.starts_with(kept));
    assert!(kept.len() > 2000, "{} bytes kept", kept.len());
    // The longest cut: one more character would not fit.
    let longer = ReadLinePayload {
        message: format!("{kept}é{CUT}"),
        ..cut_line.clone()
    };
    let empty = empty();
    let room = payload_room() - empty.to_bytes().len();
    assert!(line_bytes(cut_line) <= room);
    assert!(line_bytes(&longer) > room);
    assert_eq!(sent.next, Some(2));
}

#[test]
fn a_line_that_fits_is_not_marked_cut() {
    let payload = read_result_payload(id(), &ReadAnswer::Page(page(1, "fits", None)));
    let sent = ReadResultPayload::from_bytes(&payload).unwrap();
    assert!(!sent.lines.unwrap().first().unwrap().cut);
}

#[test]
fn each_refusal_a_machine_sends_goes_and_back() {
    for code in READ_REFUSALS {
        let payload = read_result_payload(id(), &ReadAnswer::Refused(code));
        assert_eq!(answered(&payload), Err(code));
    }
}

/// A machine can't have the hub tell a person what a read is never
/// refused with.
#[test]
fn a_refusal_with_any_other_code_is_read_as_a_kind_not_accepted() {
    let payload = read_result_payload(id(), &ReadAnswer::Refused(ErrorCode::PlanUnknown));
    assert_eq!(answered(&payload), Err(ErrorCode::ReadKindNotAccepted));
    let unknown = ReadResultPayload {
        read_id: id().as_uuid().hyphenated().to_string(),
        lines: None,
        next: None,
        let_go: None,
        lost: None,
        written: None,
        code: Some("not-a-code".to_owned()),
    }
    .to_bytes();
    assert_eq!(answered(&unknown), Err(ErrorCode::ReadKindNotAccepted));
}

/// An answer the hub can't read is heard as no answer, a code no machine
/// sends, and keeps the read's ID, so the hub answers the read and keeps
/// the connection.
#[test]
fn an_answer_with_both_lines_and_a_code_or_neither_is_heard_as_no_answer() {
    let read_id = id().as_uuid().hyphenated().to_string();
    for (lines, code) in [
        (Some(Vec::new()), Some("operation-unknown".to_owned())),
        (None, None),
    ] {
        let payload = ReadResultPayload {
            read_id: read_id.clone(),
            lines,
            next: None,
            let_go: None,
            lost: None,
            written: None,
            code,
        }
        .to_bytes();
        assert_eq!(answered(&payload), Err(ErrorCode::RunLogNoAnswer));
    }
}

#[test]
fn a_line_of_a_level_this_build_doesnt_know_is_heard_as_no_answer() {
    let payload = ReadResultPayload {
        read_id: id().as_uuid().hyphenated().to_string(),
        lines: Some(vec![ReadLinePayload {
            level: "loud".to_owned(),
            ..line_payload(&line(1, "a"))
        }]),
        next: None,
        let_go: None,
        lost: None,
        written: None,
        code: None,
    }
    .to_bytes();
    assert_eq!(answered(&payload), Err(ErrorCode::RunLogNoAnswer));
}

/// An answer with no readable read's ID can't be matched to a read.
#[test]
fn an_answer_with_no_readable_id_is_refused() {
    let payload = ReadResultPayload {
        read_id: "not-a-uuid".to_owned(),
        lines: None,
        next: None,
        let_go: None,
        lost: None,
        written: None,
        code: Some("operation-unknown".to_owned()),
    }
    .to_bytes();
    assert!(read_read_result(&payload).is_err());
    assert!(read_read_result(b"not json").is_err());
}

/// An answer whose read's ID is readable but whose body has another shape
/// is heard as no answer, so the read is answered and the connection kept.
#[test]
fn an_answer_of_another_shape_with_a_readable_id_is_no_answer() {
    let read = id().as_uuid().to_string();
    for body in [
        format!(r#"{{"read_id":"{read}","lines":"bad"}}"#),
        format!(r#"{{"read_id":"{read}","next":"older"}}"#),
        format!(r#"{{"read_id":"{read}","lines":[{{"n":1}}]}}"#),
    ] {
        assert_eq!(
            answered(body.as_bytes()),
            Err(ErrorCode::RunLogNoAnswer),
            "{body}"
        );
    }
}

/// JSON with no read's ID, or one that isn't text, can't be matched to a
/// read: it stays refused.
#[test]
fn an_answer_whose_id_isnt_text_is_refused() {
    assert!(read_read_result(br#"{"lines":[]}"#).is_err());
    assert!(read_read_result(br#"{"read_id":7,"lines":[]}"#).is_err());
}

/// A page carries the run's counts, so the hub says of a run whose lines
/// are gone, or that wrote none, what the machine's own page says.
#[test]
fn a_page_carries_the_runs_counts_and_back() {
    let payload = read_result_payload(
        id(),
        &ReadAnswer::Page(RunLogPage {
            lines: Vec::new(),
            next: None,
            let_go: 7,
            lost: 3,
            written: 7,
        }),
    );
    let read = answered(&payload).unwrap();
    assert_eq!((read.let_go, read.lost, read.written), (7, 3, 7));
    assert!(read.lines.is_empty());
}

#[test]
fn each_level_goes_by_its_wire_name() {
    for (level, dto) in [
        (LogLevel::Error, LogLevelDto::Error),
        (LogLevel::Warn, LogLevelDto::Warn),
        (LogLevel::Info, LogLevelDto::Info),
        (LogLevel::Debug, LogLevelDto::Debug),
        (LogLevel::Trace, LogLevelDto::Trace),
    ] {
        let logged = LogLine::new(
            Timestamp::from_second(1_800_000_000).unwrap(),
            level,
            "s",
            format_args!("m"),
        )
        .numbered(1);
        let payload = read_result_payload(
            id(),
            &ReadAnswer::Page(RunLogPage {
                lines: vec![logged],
                next: None,
                let_go: 0,
                lost: 0,
                written: 0,
            }),
        );
        assert_eq!(
            answered(&payload).unwrap().lines.first().unwrap().level,
            dto
        );
    }
}
