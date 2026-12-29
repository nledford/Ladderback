//! Operations route handlers.

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use domain::execution::Trigger;
use serde::Deserialize;

use crate::{
    AppState, CancelError, Canceller, HistoryError, LookupError, StartError, StartedOperation,
    api_tokens, invalid_argument, refused, refused_with, repositories, run_log_before, unavailable,
};

/// The body `POST /api/v1/operations` takes.
#[derive(Deserialize)]
pub(crate) struct RunPlanBody {
    plan: String,
}

/// Starts a backup of the plan the body names: the M1b slice of the
/// operations API. The answer is the operation's ID; what the operation
/// reports arrives over the events WebSocket. A run an API token asked for
/// is recorded with that token's label and ID (decision 93); any other is a
/// run by hand.
pub(crate) async fn run_plan(
    State(state): State<AppState>,
    token: Option<axum::Extension<api_tokens::TokenOf>>,
    body: Result<axum::Json<RunPlanBody>, axum::extract::rejection::JsonRejection>,
) -> Response {
    let plan = match body {
        Ok(axum::Json(RunPlanBody { plan })) => plan,
        Err(_) => return refused(StatusCode::BAD_REQUEST, api::ErrorCode::InvalidBody),
    };
    let trigger = match token {
        Some(axum::Extension(token)) => Trigger::ApiToken {
            id: token.grant.id,
            label: token.grant.label,
        },
        None => Trigger::Manual,
    };
    match state.operations.start_backup(plan.clone(), trigger).await {
        Ok(operation) => (
            StatusCode::ACCEPTED,
            axum::Json(StartedOperation { operation }),
        )
            .into_response(),
        Err(StartError::UnknownPlan) => refused_with(
            StatusCode::NOT_FOUND,
            api::ErrorCode::PlanUnknown,
            vec![("plan", api::MsgArg::Text(plan))],
        ),
        Err(StartError::SecretRefused(secret)) => repositories::secret_refusal(&secret),
        Err(StartError::Unavailable { code, args, detail }) => unavailable(code, args, detail),
        Err(StartError::KeyFilesNotLeftOut) => refused_with(
            StatusCode::CONFLICT,
            api::ErrorCode::KeyFilesNotLeftOut,
            Vec::new(),
        ),
        Err(StartError::RunWaiting) => refused_with(
            StatusCode::CONFLICT,
            api::ErrorCode::PlanRunWaiting,
            vec![("plan", api::MsgArg::Text(plan))],
        ),
    }
}

/// The query the history route takes: the keyset cursor, the page size and
/// the plan filter (technical design §3.2). All optional.
#[derive(Deserialize, Default)]
pub(crate) struct HistoryParams {
    after: Option<String>,
    limit: Option<String>,
    plan: Option<String>,
    since: Option<String>,
    until: Option<String>,
}

/// One page of the operation history, newest first, including running
/// operations: the page's initial state, which a client that then subscribes
/// closes the gap a late subscriber has (§4.2).
pub(crate) async fn list_operations(
    State(state): State<AppState>,
    granted: Option<axum::Extension<api_tokens::Granted>>,
    axum::extract::Query(params): axum::extract::Query<HistoryParams>,
) -> Response {
    let limit = match api::OPERATIONS_LIMITS.parse(params.limit.as_deref()) {
        Ok(limit) => limit,
        Err(_) => return invalid_argument("limit", api::ArgumentProblem::Invalid),
    };
    let window = match api::TimeWindow::parse(params.since.as_deref(), params.until.as_deref()) {
        Ok(window) => window,
        Err(error) => return invalid_argument(error.field(), api::ArgumentProblem::Invalid),
    };
    let limit = u64::try_from(limit).unwrap_or(u64::MAX);
    match state
        .operations
        .history(params.plan, params.after.clone(), Some(limit), window)
        .await
    {
        Ok(page) => {
            let page = match granted {
                Some(axum::Extension(api_tokens::Granted(held))) => api::OperationsPageDto {
                    items: page
                        .items
                        .into_iter()
                        .map(|summary| api_tokens::summary_shown(held, summary))
                        .collect(),
                    ..page
                },
                None => page,
            };
            (StatusCode::OK, axum::Json(page)).into_response()
        }
        Err(HistoryError::BadCursor) => refused_with(
            StatusCode::BAD_REQUEST,
            api::ErrorCode::InvalidCursor,
            params
                .after
                .map_or_default(|cursor| vec![("cursor", api::MsgArg::Text(cursor))]),
        ),
        Err(HistoryError::Unavailable) => refused(
            StatusCode::SERVICE_UNAVAILABLE,
            api::ErrorCode::OperationLogUnavailable,
        ),
    }
}

/// The recent log: the daemon log's newest lines, newest first (#618).
pub(crate) async fn recent_log(State(state): State<AppState>) -> Response {
    let answer = app::recent_log::answer(state.recent_log.as_ref());
    (StatusCode::OK, axum::Json(answer)).into_response()
}
/// One operation's detail: what happened, with its warnings, each as the
/// program asking may see it: its path, and the engine's words of a failure,
/// only with Snapshot contents.
pub(crate) async fn get_operation(
    State(state): State<AppState>,
    granted: Option<axum::Extension<api_tokens::Granted>>,
    axum::extract::Path(id): axum::extract::Path<String>,
) -> Response {
    match state.operations.operation(id.clone()).await {
        Ok(detail) => {
            let detail = match granted {
                Some(axum::Extension(api_tokens::Granted(held))) => api::OperationDetailDto {
                    operation: api_tokens::summary_shown(held, detail.operation),
                    warnings: detail
                        .warnings
                        .into_iter()
                        .map(|warning| api_tokens::warning_shown(held, warning))
                        .collect(),
                },
                None => detail,
            };
            (StatusCode::OK, axum::Json(detail)).into_response()
        }
        Err(LookupError::Unknown) => refused_with(
            StatusCode::NOT_FOUND,
            api::ErrorCode::OperationUnknown,
            vec![("operation", api::MsgArg::Text(id))],
        ),
    }
}
/// One page of an operation's own log (§16, decision 204): the newest lines
/// below `before`, newest first, as the daemon log masked them (I4). An
/// operation the history doesn't know is refused as `get_operation` refuses
/// it.
pub(crate) async fn get_operation_log(
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    axum::extract::Query(query): axum::extract::Query<Vec<(String, String)>>,
) -> Response {
    let before = match run_log_before(query) {
        Ok(before) => before,
        Err(refused) => return *refused,
    };
    let known = match domain::OperationId::parse(&id) {
        Some(operation) if state.operations.operation(id.clone()).await.is_ok() => Some(operation),
        _ => None,
    };
    let Some(operation) = known else {
        return refused_with(
            StatusCode::NOT_FOUND,
            api::ErrorCode::OperationUnknown,
            vec![("operation", api::MsgArg::Text(id))],
        );
    };
    match state.run_logs.page(operation, before).await {
        Ok(page) => (StatusCode::OK, axum::Json(app::run_log::answer(&page))).into_response(),
        Err(error) => {
            log::error!("could not read operation {id}'s log: {error:?}");
            unavailable(api::ErrorCode::Unknown, Vec::new(), None)
        }
    }
}

/// Cancels a running operation (§4.2): the empty JSON body the JSON-body
/// rule asks of every mutating method, and a polite cancel — the worker
/// stops, the finally-hooks run, the operation ends canceled. An API token
/// cancels backups only; anything else it is refused as needing a session.
pub(crate) async fn cancel_operation(
    State(state): State<AppState>,
    token: Option<axum::Extension<api_tokens::TokenOf>>,
    axum::extract::Path(id): axum::extract::Path<String>,
    body: Result<axum::Json<serde_json::Value>, axum::extract::rejection::JsonRejection>,
) -> Response {
    if body.is_err() {
        return refused(StatusCode::BAD_REQUEST, api::ErrorCode::InvalidBody);
    }
    let by = match token {
        Some(_) => Canceller::ApiToken,
        None => Canceller::Session,
    };
    match state.operations.cancel(id.clone(), by).await {
        Err(CancelError::SessionOnly) => api_tokens::permission_refused(api_tokens::SESSION_ONLY),
        Ok(()) => (StatusCode::OK, axum::Json(serde_json::json!({}))).into_response(),
        Err(CancelError::Unknown) => refused_with(
            StatusCode::NOT_FOUND,
            api::ErrorCode::OperationUnknown,
            vec![("operation", api::MsgArg::Text(id))],
        ),
        Err(CancelError::NotRunning) => refused_with(
            StatusCode::CONFLICT,
            api::ErrorCode::OperationNotRunning,
            vec![("operation", api::MsgArg::Text(id))],
        ),
    }
}
