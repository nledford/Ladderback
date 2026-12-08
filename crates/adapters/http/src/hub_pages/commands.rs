//! The commands the page sends a live machine, and its run's log, read
//! over the link (decisions 176 and 204; #2075).

use api::ErrorCode;
use app::hub_commands::CommandAnswer;
use app::pairing::{CommandAsk, CommandAskRefused, ReadAsk, ReadAskRefused};
use axum::extract::{Path, Request, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use domain::access::SessionTag;
use domain::fleet::{HubCommand, HubRead};
use domain::{AgentId, OperationId, PlanId, Timestamp, Uuid};

use super::{beyond_loopback, not_a_hub, pairing_of, peer_of};
use crate::AppState;

/// The run of the plan the [`api::MachineRunDto`] names on the machine the
/// path names (decision 176): `202 Accepted` with the backup that runs it,
/// new or already running, or the refusal of the hub or of the machine.
pub(super) async fn run_plan(
    State(state): State<AppState>,
    Path(id): Path<String>,
    session: Option<axum::Extension<crate::sign_in::SessionOf>>,
    request: Request,
) -> Response {
    let Some(pairing) = pairing_of(&state) else {
        return not_a_hub();
    };
    let peer = match peer_of(&request) {
        Ok(peer) => peer,
        Err(refused) => return *refused,
    };
    let beyond = beyond_loopback(request.headers(), peer);
    let Ok(agent) = Uuid::parse_str(&id).map(AgentId::from_uuid) else {
        return crate::refused(StatusCode::NOT_FOUND, ErrorCode::MachineUnknown);
    };
    // Bounded by the API's body limit, as an approval's is.
    let Ok(body) = axum::body::to_bytes(request.into_body(), usize::MAX).await else {
        return crate::refused(StatusCode::BAD_REQUEST, ErrorCode::InvalidBody);
    };
    let Ok(api::MachineRunDto { plan }) = serde_json::from_slice(&body) else {
        return crate::refused(StatusCode::BAD_REQUEST, ErrorCode::InvalidBody);
    };
    let Ok(plan) = PlanId::parse(&plan) else {
        return crate::refused(StatusCode::BAD_REQUEST, ErrorCode::InvalidBody);
    };
    let ask = CommandAsk {
        agent,
        command: HubCommand::RunPlan { plan: plan.clone() },
        asked_by: asked_by(session.as_ref()),
        beyond_loopback: beyond,
    };
    let subject = Subject {
        plan: Some(plan.as_str()),
        operation: None,
    };
    match pairing.command_asked(ask).await {
        Ok(CommandAnswer::Started(operation)) => {
            (StatusCode::ACCEPTED, command_done(operation)).into_response()
        }
        Ok(answer) => machine_answer_refused(&answer, &subject),
        Err(refused) => command_refused(refused, &subject),
    }
}

/// The cancel of the backup the path names on the machine it names
/// (decision 176): `200` with the canceled backup, or the refusal of the
/// hub or of the machine.
pub(super) async fn cancel_operation(
    State(state): State<AppState>,
    Path((id, operation)): Path<(String, String)>,
    session: Option<axum::Extension<crate::sign_in::SessionOf>>,
    request: Request,
) -> Response {
    let Some(pairing) = pairing_of(&state) else {
        return not_a_hub();
    };
    let peer = match peer_of(&request) {
        Ok(peer) => peer,
        Err(refused) => return *refused,
    };
    let beyond = beyond_loopback(request.headers(), peer);
    let Ok(agent) = Uuid::parse_str(&id).map(AgentId::from_uuid) else {
        return crate::refused(StatusCode::NOT_FOUND, ErrorCode::MachineUnknown);
    };
    // No operation ID was ever made from a path that isn't one; the
    // path's text is bounded by the request line's.
    let Ok(op) = Uuid::parse_str(&operation).map(OperationId::from_uuid) else {
        return crate::refused_with(
            StatusCode::NOT_FOUND,
            ErrorCode::OperationUnknown,
            vec![("operation", api::MsgArg::Text(operation))],
        );
    };
    let ask = CommandAsk {
        agent,
        command: HubCommand::CancelOp { op },
        asked_by: asked_by(session.as_ref()),
        beyond_loopback: beyond,
    };
    let subject = Subject {
        plan: None,
        operation: Some(&operation),
    };
    match pairing.command_asked(ask).await {
        Ok(CommandAnswer::Canceled(operation)) => {
            (StatusCode::OK, command_done(operation)).into_response()
        }
        Ok(answer) => machine_answer_refused(&answer, &subject),
        Err(refused) => command_refused(refused, &subject),
    }
}

/// A page of the log of the run the path names, read from the machine it
/// names over the link (decision 204, point 7): `200` with the page, which
/// the hub passes on and keeps nowhere (I4), or why there is none. Like
/// every answer of the API, it is sent `Cache-Control: no-store`.
pub(super) async fn operation_log(
    State(state): State<AppState>,
    Path((id, operation)): Path<(String, String)>,
    axum::extract::Query(query): axum::extract::Query<Vec<(String, String)>>,
    request: Request,
) -> Response {
    let Some(pairing) = pairing_of(&state) else {
        return not_a_hub();
    };
    let before = match crate::run_log_before(query) {
        Ok(before) => before,
        Err(refused) => return *refused,
    };
    let peer = match peer_of(&request) {
        Ok(peer) => peer,
        Err(refused) => return *refused,
    };
    let beyond = beyond_loopback(request.headers(), peer);
    let Ok(agent) = Uuid::parse_str(&id).map(AgentId::from_uuid) else {
        return crate::refused(StatusCode::NOT_FOUND, ErrorCode::MachineUnknown);
    };
    let Ok(op) = Uuid::parse_str(&operation).map(OperationId::from_uuid) else {
        return crate::refused_with(
            StatusCode::NOT_FOUND,
            ErrorCode::OperationUnknown,
            vec![("operation", api::MsgArg::Text(operation))],
        );
    };
    let ask = ReadAsk {
        agent,
        read: HubRead::OpLog { op, before },
        beyond_loopback: beyond,
    };
    match pairing.read_asked(ask).await {
        Ok(page) => (
            StatusCode::OK,
            axum::Json(api::MachineRunLogDto {
                lines: page.lines,
                next: page.next,
                let_go: page.let_go,
                lost: page.lost,
                written: page.written,
            }),
        )
            .into_response(),
        Err(refused) => read_refused(refused, &operation),
    }
}

/// The hub's refusal of a read of the run `operation`'s log, or the
/// machine's, by its kind.
pub(super) fn read_refused(refused: ReadAskRefused, operation: &str) -> Response {
    let code = refused.code();
    match refused {
        ReadAskRefused::NeedsSignIn => crate::refused(StatusCode::FORBIDDEN, code),
        ReadAskRefused::MachineUnknown => crate::refused(StatusCode::NOT_FOUND, code),
        ReadAskRefused::Refused(ErrorCode::OperationUnknown) => crate::refused_with(
            StatusCode::NOT_FOUND,
            code,
            vec![("operation", api::MsgArg::Text(operation.to_owned()))],
        ),
        // The machine's own busy answer is the hub's: too many reads.
        ReadAskRefused::Busy | ReadAskRefused::Refused(ErrorCode::ReadBusy) => {
            crate::refused(StatusCode::TOO_MANY_REQUESTS, code)
        }
        ReadAskRefused::OnMachine
        | ReadAskRefused::Unsupported
        | ReadAskRefused::NotSent
        | ReadAskRefused::Refused(_) => crate::refused(StatusCode::CONFLICT, code),
        ReadAskRefused::NoAnswer => crate::refused(StatusCode::GATEWAY_TIMEOUT, code),
        ReadAskRefused::Unavailable => crate::unavailable(code, Vec::new(), None),
    }
}

/// The session that asked, as the machine hears of it: its tag, never its
/// token (I4). None with sign-in off.
fn asked_by(session: Option<&axum::Extension<crate::sign_in::SessionOf>>) -> Option<SessionTag> {
    session.map(|session| SessionTag::of(&session.token.digest()))
}

/// The backup `operation` a command ran or canceled, as the page reads it.
fn command_done(operation: OperationId) -> axum::Json<api::MachineCommandDoneDto> {
    axum::Json(api::MachineCommandDoneDto {
        operation: operation.as_uuid().hyphenated().to_string(),
    })
}

/// What a command was about, for the arguments of its refusal.
struct Subject<'a> {
    plan: Option<&'a str>,
    operation: Option<&'a str>,
}

/// The machine's `answer` that didn't do what was asked: its refusal, by
/// the code it gave, or `machine-run-refused` for an answer to another
/// command.
fn machine_answer_refused(answer: &CommandAnswer, subject: &Subject<'_>) -> Response {
    let (code, retry_at) = match answer {
        CommandAnswer::Refused { code, retry_at } => (*code, *retry_at),
        CommandAnswer::Started(_) | CommandAnswer::Canceled(_) => {
            log::warn!("a machine answered the hub's command with another's result");
            (ErrorCode::MachineRunRefused, None)
        }
    };
    let status = match code {
        ErrorCode::PlanUnknown | ErrorCode::OperationUnknown => StatusCode::NOT_FOUND,
        ErrorCode::CommandRateLimited => StatusCode::TOO_MANY_REQUESTS,
        _ => StatusCode::CONFLICT,
    };
    let args = code
        .args()
        .iter()
        .filter_map(|spec| {
            let arg = match spec.name {
                "plan" => api::MsgArg::Text(subject.plan?.to_owned()),
                "operation" => api::MsgArg::Text(subject.operation?.to_owned()),
                "retry-at" => time_arg(retry_at?),
                _ => return None,
            };
            Some((spec.name, arg))
        })
        .collect();
    crate::refused_with(status, code, args)
}

/// The hub's refusal of a command about `subject`, by its kind.
fn command_refused(refused: CommandAskRefused, subject: &Subject<'_>) -> Response {
    let code = refused.code();
    match refused {
        CommandAskRefused::NeedsSignIn => crate::refused(StatusCode::FORBIDDEN, code),
        CommandAskRefused::MachineUnknown => crate::refused(StatusCode::NOT_FOUND, code),
        // Only a run of a plan is refused so, and its subject names it.
        CommandAskRefused::MachineOfflineNextRun { next_run } => crate::refused_with(
            StatusCode::CONFLICT,
            code,
            vec![
                (
                    "plan",
                    api::MsgArg::Text(subject.plan.unwrap_or_default().to_owned()),
                ),
                ("next-run", time_arg(next_run)),
            ],
        ),
        CommandAskRefused::MachineOffline
        | CommandAskRefused::CommandsUnsupported
        | CommandAskRefused::CommandsOff => crate::refused(StatusCode::CONFLICT, code),
        CommandAskRefused::Busy { retry_at } => crate::refused_with(
            StatusCode::TOO_MANY_REQUESTS,
            code,
            vec![("retry-at", time_arg(retry_at))],
        ),
        CommandAskRefused::NoAnswer => crate::refused(StatusCode::GATEWAY_TIMEOUT, code),
        CommandAskRefused::Unavailable => crate::unavailable(code, Vec::new(), None),
    }
}

/// `at` as a refusal's time argument.
fn time_arg(at: Timestamp) -> api::MsgArg {
    api::MsgArg::Timestamp {
        utc_ms: at.as_millisecond(),
        zone: None,
    }
}
