//! The hub's reads and the machine's answers between the core's types and
//! their payloads (`api::sync::reads`; §16, decision 204, points 4 and 5):
//! a read's ID and operation as their text, and a page of a run's log as
//! many of its lines, newest first, as fit one frame.

use api::sync::{AgentFrame, MAX_FRAME_BYTES, ReadLinePayload, ReadPayload, ReadResultPayload};
use api::{ErrorCode, LogLevelDto, LogLineDto};
use domain::OperationId;
use domain::daemon_log::{CUT, LogLine};
use domain::fleet::{
    HubRead, ReadId, ReadKind, ReadRequest, SIGNATURE_BYTES, WireName, read_kind, read_result_kind,
};
use domain::run_log::RunLogPage;

use super::{WireRefused, encoded, uuid};
use crate::hub_commands::ReadAnswer;
use crate::recent_log::line_dto;

/// The kind and the bytes of the hub's read `id` of `read`, which it signs.
pub fn read_payload(id: ReadId, read: &HubRead) -> (WireName, Vec<u8>) {
    let payload = match read {
        HubRead::OpLog { op, before } => ReadPayload {
            read_id: id.as_uuid().hyphenated().to_string(),
            kind: ReadKind::OpLog.wire_name().to_owned(),
            op_id: op.as_uuid().hyphenated().to_string(),
            before: *before,
        },
    };
    (read_kind(), payload.to_bytes())
}

/// The read a signed message of `kind` holding `bytes` asks for; none when
/// `kind` isn't a read's. A read of a kind this build doesn't know is read
/// with no [`HubRead`], so the machine refuses it by its ID.
pub fn read_read(kind: &WireName, bytes: &[u8]) -> Result<Option<ReadRequest>, WireRefused> {
    if *kind != read_kind() {
        return Ok(None);
    }
    let payload = ReadPayload::from_bytes(bytes).map_err(|_| WireRefused)?;
    let id = ReadId::from_uuid(uuid(&payload.read_id)?);
    let read = match ReadKind::from_wire_name(&payload.kind) {
        Some(ReadKind::OpLog) => Some(HubRead::OpLog {
            op: OperationId::from_uuid(uuid(&payload.op_id)?),
            before: payload.before,
        }),
        None => None,
    };
    Ok(Some(ReadRequest { id, read }))
}

/// The bytes of the machine's `answer` to the read `id`, which it signs:
/// within one frame of [`MAX_FRAME_BYTES`] once signed, as many of a
/// page's lines as fit, newest first, the first cut at a character
/// boundary when even it alone doesn't, and the `before` that reads on
/// from the oldest line it holds when more are left.
pub fn read_result_payload(id: ReadId, answer: &ReadAnswer) -> Vec<u8> {
    let read_id = id.as_uuid().hyphenated().to_string();
    match answer {
        ReadAnswer::Page(page) => fitted(read_id, page),
        ReadAnswer::Refused(code) => ReadResultPayload {
            read_id,
            lines: None,
            next: None,
            let_go: None,
            lost: None,
            written: None,
            code: Some(api::sync::code_name(*code)),
        }
        .to_bytes(),
    }
}

/// The bytes of a `ReadResult` of `read_id` holding as many of `page`'s
/// lines as fit one frame, and the run's counts.
fn fitted(read_id: String, page: &RunLogPage) -> Vec<u8> {
    // The bytes of the answer with no line, room kept for the largest
    // `next`, and a frame's bytes beyond its payload's.
    let empty = ReadResultPayload {
        read_id,
        lines: Some(Vec::new()),
        next: Some(u64::MAX),
        let_go: Some(page.let_go),
        lost: Some(page.lost),
        written: Some(page.written),
        code: None,
    };
    let room = payload_room().saturating_sub(empty.to_bytes().len());
    let mut lines = Vec::new();
    let mut used = 0_usize;
    for line in &page.lines {
        let payload = line_payload(line);
        // Each line after the first takes a comma too.
        let separator = usize::from(!lines.is_empty());
        let bytes = line_bytes(&payload).saturating_add(separator);
        if used.saturating_add(bytes) <= room {
            used = used.saturating_add(bytes);
            lines.push(payload);
        } else {
            if lines.is_empty() {
                lines.push(cut(payload, room));
            }
            break;
        }
    }
    let next = if lines.len() < page.lines.len() {
        lines.last().map(|line| line.number)
    } else {
        page.next
    };
    ReadResultPayload {
        lines: Some(lines),
        next,
        ..empty
    }
    .to_bytes()
}

/// The most bytes a `ReadResult`'s payload holds so its frame, with its
/// payload in base64, the largest sequence number and a signature, is at
/// most [`MAX_FRAME_BYTES`].
fn payload_room() -> usize {
    let frame = AgentFrame::Signed {
        kind: read_result_kind().as_str().to_owned(),
        seq: u64::MAX,
        payload: String::new(),
        signature: encoded(&[0; SIGNATURE_BYTES]),
    };
    let encoded_room = MAX_FRAME_BYTES.saturating_sub(frame.to_text().len());
    // Unpadded base64 writes 4 characters for each 3 bytes, and 2 or 3 for
    // the 1 or 2 left over: `room` bytes need ⌈4·room/3⌉ characters.
    encoded_room.saturating_mul(3) / 4
}

fn line_payload(line: &LogLine) -> ReadLinePayload {
    let dto = line_dto(line);
    ReadLinePayload {
        number: dto.number,
        at: dto.at,
        level: level_name(dto.level).to_owned(),
        source: dto.source,
        message: dto.message,
        cut: false,
    }
}

/// The bytes `line` takes in a payload's JSON.
fn line_bytes(line: &ReadLinePayload) -> usize {
    serde_json::to_vec(line).map_or(usize::MAX, |bytes| bytes.len())
}

/// `line`, its message cut at a character boundary, and marked cut with
/// [`CUT`] after it, to take at most `room` bytes: the longest such cut.
/// A line whose message, cut to nothing, still takes more is kept so, as
/// a source and a time alone always fit one frame.
fn cut(line: ReadLinePayload, room: usize) -> ReadLinePayload {
    let message = line.message.clone();
    let with = |end: usize| ReadLinePayload {
        message: format!("{}{CUT}", message.get(..end).unwrap_or_default()),
        cut: true,
        ..line.clone()
    };
    let ends: Vec<usize> = message
        .char_indices()
        .map(|(start, _)| start)
        .chain(std::iter::once(message.len()))
        .collect();
    // The number of ends whose cut fits: those of a shorter message fit
    // whenever a longer one's does.
    let fitting = ends.partition_point(|end| line_bytes(&with(*end)) <= room);
    let end = fitting
        .checked_sub(1)
        .and_then(|last| ends.get(last))
        .copied()
        .unwrap_or(0);
    with(end)
}

/// A level's wire name, as [`LogLevelDto`] writes it.
fn level_name(level: LogLevelDto) -> &'static str {
    match level {
        LogLevelDto::Error => "error",
        LogLevelDto::Warn => "warn",
        LogLevelDto::Info => "info",
        LogLevelDto::Debug => "debug",
        LogLevelDto::Trace => "trace",
    }
}

/// A page of a run's log the hub read from a machine: its lines, newest
/// first, as the hub passes them on and never keeps (I4), the `before`
/// that reads the older ones, when there are any, and the run's counts, as
/// the machine's own page shows them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReadPage {
    pub lines: Vec<LogLineDto>,
    pub next: Option<u64>,
    pub let_go: u64,
    pub lost: u64,
    pub written: u64,
}

/// The machine's answer to the hub's read, as `bytes` of its `ReadResult`
/// say: a page, or the code it refused with. A refusal's code is one a
/// machine refuses a read with; any other is read as
/// [`ErrorCode::ReadKindNotAccepted`], so a machine can't have the hub say
/// what it doesn't mean. An answer the hub can't read, as one with a line
/// of a level this build doesn't know, or with both lines and a code, is
/// read as [`ErrorCode::RunLogNoAnswer`], a code no machine sends: the
/// read is answered and the connection kept. So is one whose read's ID is
/// readable but whose body has another shape, as `"lines": "bad"`. A
/// payload that isn't JSON, or has no readable read's ID, is refused.
pub fn read_read_result(
    bytes: &[u8],
) -> Result<(ReadId, Result<ReadPage, ErrorCode>), WireRefused> {
    let value: serde_json::Value = serde_json::from_slice(bytes).map_err(|_| WireRefused)?;
    let read_id = value
        .get("read_id")
        .and_then(serde_json::Value::as_str)
        .ok_or(WireRefused)?;
    let id = ReadId::from_uuid(uuid(read_id)?);
    let Ok(payload) = serde_json::from_value::<ReadResultPayload>(value) else {
        return Ok((id, Err(ErrorCode::RunLogNoAnswer)));
    };
    let answer = match (payload.lines, payload.code) {
        (Some(lines), None) => lines
            .into_iter()
            .map(line_of)
            .collect::<Option<_>>()
            .map(|lines| ReadPage {
                lines,
                next: payload.next,
                let_go: payload.let_go.unwrap_or(0),
                lost: payload.lost.unwrap_or(0),
                written: payload.written.unwrap_or(0),
            })
            .ok_or(ErrorCode::RunLogNoAnswer),
        (None, Some(name)) => Err(serde_json::from_value(serde_json::Value::String(name))
            .ok()
            .filter(|code| READ_REFUSALS.contains(code))
            .unwrap_or(ErrorCode::ReadKindNotAccepted)),
        _ => Err(ErrorCode::RunLogNoAnswer),
    };
    Ok((id, answer))
}

/// The codes a machine refuses the hub's read with.
pub(crate) const READ_REFUSALS: [ErrorCode; 4] = [
    ErrorCode::OperationUnknown,
    ErrorCode::RunLogNotSent,
    ErrorCode::ReadKindNotAccepted,
    ErrorCode::ReadBusy,
];

fn line_of(line: ReadLinePayload) -> Option<LogLineDto> {
    let level = serde_json::from_value(serde_json::Value::String(line.level)).ok()?;
    Some(LogLineDto {
        at: line.at,
        level,
        source: line.source,
        message: line.message,
        number: line.number,
    })
}

#[cfg(test)]
mod tests;
