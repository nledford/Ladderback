//! Snapshots route handlers.

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde::Deserialize;

use crate::{
    AppState, FolderError, SnapshotsError, folder_unknown, invalid_argument, no_repository,
    read_timed_out, refused_detailed, refused_with, repositories, snapshot_unknown, unavailable,
};

/// One page of one repository's snapshots, newest first, fetched live (§9):
/// a read is safe to run alongside anything, so it takes no slot and stores
/// nothing. The page uses the shared opaque keyset cursor and strict
/// `limit` (decision 259).
pub(crate) async fn list_snapshots(
    State(state): State<AppState>,
    axum::extract::Path(alias): axum::extract::Path<String>,
    axum::extract::Query(params): axum::extract::Query<SnapshotParams>,
) -> Response {
    let limit = match api::SNAPSHOTS_LIMITS.parse(params.limit.as_deref()) {
        Ok(limit) => limit,
        Err(_) => return invalid_argument("limit", api::ArgumentProblem::Invalid),
    };
    let window = match api::TimeWindow::parse(params.since.as_deref(), params.until.as_deref()) {
        Ok(window) => window,
        Err(error) => return invalid_argument(error.field(), api::ArgumentProblem::Invalid),
    };
    let mut filters: Vec<(&str, String)> = window.filters();
    filters.push(("repository", alias.clone()));
    let filters: Vec<(&str, &str)> = filters
        .iter()
        .map(|(name, value)| (*name, value.as_str()))
        .collect();
    let after = match params.after.as_deref() {
        None => None,
        Some(token) => match api::PageCursor::decode(token, "snapshots", &filters) {
            Ok(cursor) => match parse_snapshot_key(cursor.key()) {
                Some(key) => Some(key),
                None => return invalid_cursor(token),
            },
            Err(_) => return invalid_cursor(token),
        },
    };
    match state.catalog.snapshots(alias.clone()).await {
        Ok(snapshots) => {
            let page = page_snapshots(snapshots.items, after, limit, window, &filters);
            (StatusCode::OK, axum::Json(page)).into_response()
        }
        Err(error) => snapshots_refused(alias, error),
    }
}

/// The query the snapshot list takes: the opaque cursor, page size and
/// export window, all optional.
#[derive(Deserialize, Default)]
pub(crate) struct SnapshotParams {
    after: Option<String>,
    limit: Option<String>,
    since: Option<String>,
    until: Option<String>,
}

/// A refused cursor as `400 invalid-cursor`, naming what was sent.
fn invalid_cursor(token: &str) -> Response {
    refused_with(
        StatusCode::BAD_REQUEST,
        api::ErrorCode::InvalidCursor,
        vec![("cursor", api::MsgArg::Text(token.to_owned()))],
    )
}

/// The keyset key of a snapshot: its instant and ID, so equal times order
/// by ID.
fn snapshot_key(time: domain::Timestamp, id: &str) -> String {
    format!("{time}|{id}")
}

/// Reads a snapshot's keyset key, or `None` when it is not one.
fn parse_snapshot_key(key: &str) -> Option<(domain::Timestamp, String)> {
    let (time, id) = key.rsplit_once('|')?;
    let time = time.parse::<domain::Timestamp>().ok()?;
    domain::SnapshotId::parse(id).ok()?;
    Some((time, id.to_owned()))
}

/// The page of snapshots from one live listing: newest first, then by ID,
/// filtered by the export window and continued after the cursor's key.
fn page_snapshots(
    snapshots: Vec<api::SnapshotDto>,
    after: Option<(domain::Timestamp, String)>,
    limit: usize,
    window: api::TimeWindow,
    filters: &[(&str, &str)],
) -> api::SnapshotsDto {
    let mut timed: Vec<(domain::Timestamp, api::SnapshotDto)> = snapshots
        .into_iter()
        .filter_map(|dto| {
            dto.time
                .parse::<domain::Timestamp>()
                .ok()
                .map(|time| (time, dto))
        })
        .collect();
    timed.sort_by(|(a_time, a), (b_time, b)| b_time.cmp(a_time).then_with(|| a.id.cmp(&b.id)));
    timed.retain(|(time, _)| window.contains(*time));
    let start = match after {
        None => 0,
        Some((after_time, after_id)) => timed
            .iter()
            .take_while(|(time, dto)| {
                *time > after_time || (*time == after_time && dto.id <= after_id)
            })
            .count(),
    };
    let mut rest = timed.into_iter().skip(start);
    let mut page = Vec::new();
    for _ in 0..limit {
        let Some(item) = rest.next() else {
            break;
        };
        page.push(item);
    }
    let more = rest.next().is_some();
    let next = if more {
        page.last().map(|(time, dto)| {
            api::PageCursor::new("snapshots", filters, &snapshot_key(*time, &dto.id)).token()
        })
    } else {
        None
    };
    api::SnapshotsDto {
        items: page.into_iter().map(|(_, dto)| dto).collect(),
        next,
    }
}

/// The refusal of a read of the repository `alias` the listing, a folder's
/// page and a search all tell alike.
fn snapshots_refused(alias: String, error: SnapshotsError) -> Response {
    match error {
        SnapshotsError::Unknown => refused_with(
            StatusCode::NOT_FOUND,
            api::ErrorCode::RepositoryUnknown,
            vec![("alias", api::MsgArg::Text(alias))],
        ),
        SnapshotsError::SecretRefused(secret) => repositories::secret_refusal(&secret),
        SnapshotsError::RepositoryNotFound => no_repository(None),
        SnapshotsError::RepositoryConfigNotFound { detail } => no_repository(Some(detail)),
        SnapshotsError::OperationFailed { detail } => refused_detailed(
            StatusCode::UNPROCESSABLE_ENTITY,
            api::ErrorCode::OperationFailed,
            Vec::new(),
            Some(detail),
        ),
        SnapshotsError::Unavailable { code, args, detail } => unavailable(code, args, detail),
        SnapshotsError::TimedOut => read_timed_out(),
    }
}

/// The query the folder route takes: the folder's path in the snapshot, its
/// names joined by `/` (none for the top), the position the page starts at
/// (none for the first) and the most entries the page holds (none for a
/// full page). All optional.
#[derive(Deserialize, Default)]
pub(crate) struct FolderParams {
    path: Option<String>,
    from: Option<String>,
    limit: Option<String>,
}

/// One page of one folder of a snapshot, read live like the listing (§9).
/// The snapshot's ID and the folder's path are parsed here, where they
/// enter: one no snapshot or folder could have is as unknown as one the
/// snapshot happens not to hold.
pub(crate) async fn read_folder(
    State(state): State<AppState>,
    axum::extract::Path((alias, snapshot)): axum::extract::Path<(String, String)>,
    axum::extract::Query(params): axum::extract::Query<FolderParams>,
) -> Response {
    let from = match params.from {
        None => 0,
        Some(cursor) => match cursor.parse::<u64>() {
            Ok(from) => from,
            Err(_) => {
                return refused_with(
                    StatusCode::BAD_REQUEST,
                    api::ErrorCode::InvalidCursor,
                    vec![("cursor", api::MsgArg::Text(cursor))],
                );
            }
        },
    };
    let Ok(most) = number(params.limit) else {
        return invalid_argument("limit", api::ArgumentProblem::Invalid);
    };
    let most = most.unwrap_or(u64::MAX);
    let Ok(id) = domain::SnapshotId::parse(&snapshot) else {
        return snapshot_unknown(snapshot);
    };
    let path = params.path.unwrap_or_default();
    let Ok(folder) = domain::browse::FolderPath::parse(&path) else {
        return folder_unknown(path);
    };
    match state
        .catalog
        .folder(alias.clone(), id, folder, from, most)
        .await
    {
        Ok(page) => (StatusCode::OK, axum::Json(page)).into_response(),
        Err(FolderError::SnapshotUnknown) => snapshot_unknown(snapshot),
        Err(FolderError::FolderUnknown) => folder_unknown(path),
        Err(FolderError::Repository(error)) => snapshots_refused(alias, error),
    }
}

/// The query the search route takes: the pattern a name must match, and
/// optionally the plan whose snapshots alone are searched and the caps on
/// the snapshots read and the matches returned.
#[derive(Deserialize, Default)]
pub(crate) struct FindParams {
    pattern: Option<String>,
    plan: Option<String>,
    snapshots: Option<String>,
    matches: Option<String>,
}

/// A search of a repository's snapshots for entries by name (§16, decision
/// 132), read live like the listing (§9). The pattern, the plan and the caps
/// are parsed here, where they enter; a cap past its most is lowered to it.
pub(crate) async fn find_in_snapshots(
    State(state): State<AppState>,
    axum::extract::Path(alias): axum::extract::Path<String>,
    axum::extract::Query(params): axum::extract::Query<FindParams>,
) -> Response {
    let Some(pattern) = params.pattern else {
        return invalid_argument("pattern", api::ArgumentProblem::Missing);
    };
    let Ok(pattern) = domain::find::NamePattern::parse(&pattern) else {
        return invalid_argument("pattern", api::ArgumentProblem::Invalid);
    };
    let plan = match params.plan.as_deref().map(domain::PlanId::parse) {
        None => None,
        Some(Ok(plan)) => Some(plan),
        Some(Err(_)) => return invalid_argument("plan", api::ArgumentProblem::Invalid),
    };
    let Ok(snapshots) = number(params.snapshots) else {
        return invalid_argument("snapshots", api::ArgumentProblem::Invalid);
    };
    let Ok(matches) = number(params.matches) else {
        return invalid_argument("matches", api::ArgumentProblem::Invalid);
    };
    let caps = domain::find::SearchCaps::clamped(snapshots, matches);
    match state.catalog.find(alias.clone(), pattern, plan, caps).await {
        Ok(found) => (StatusCode::OK, axum::Json(found)).into_response(),
        Err(error) => snapshots_refused(alias, error),
    }
}

/// A query parameter's value, a whole number when it is given; anything
/// else is an error, which the caller refuses as `invalid-arguments`.
fn number(given: Option<String>) -> Result<Option<u64>, std::num::ParseIntError> {
    given.map(|text| text.parse::<u64>()).transpose()
}
