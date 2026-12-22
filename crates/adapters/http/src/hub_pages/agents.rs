//! The agents the hub lists, approves, rejects and removes (§16, decisions
//! 120 and 193; #2075).

use api::ErrorCode;
use app::pairing::{ApprovalAsk, ApprovalsAsk, RemovalAsk};
use axum::extract::{Path, Request, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use domain::access::step_up::StepUpConfirmation;
use domain::fleet::{
    AgentRecord, AgentStatus, ApprovalRefused, ApprovalSelection, ApprovalsRefused, Fingerprint,
    FirstRepositories, Leaving, ListedAgent, PairingSummary, PublicKey, RemovalRefused,
};
use domain::{AgentId, Timestamp, Uuid};

use super::tokens::ask_refusal;
use super::{beyond_loopback, hub_refusal, not_a_hub, pairing_of, peer_of, session_of};
use crate::AppState;

/// Every agent the hub has registered, oldest first, as a
/// [`api::HubAgentsDto`]: the page's Machines tab lists them.
pub(super) async fn agents(State(state): State<AppState>) -> Response {
    let Some(pairing) = pairing_of(&state) else {
        return not_a_hub();
    };
    match pairing.agents_listed().await {
        Ok(listed) => axum::Json(api::HubAgentsDto {
            machines: listed
                .agents
                .iter()
                .map(|agent| agent_dto(agent, listed.at))
                .collect(),
        })
        .into_response(),
        Err(error) => hub_refusal(&error),
    }
}

/// The waiting agent the path names approved, under the key the
/// [`api::ApproveAgentDto`] holds: the one the person compared. Answered
/// with the agent as a [`api::HubAgentDto`].
pub(super) async fn approve(
    State(state): State<AppState>,
    Path(id): Path<String>,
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
    let session = session_of(&request);
    // No agent ID was ever made from a path that isn't one.
    let Ok(agent_id) = Uuid::parse_str(&id).map(AgentId::from_uuid) else {
        return crate::refused(StatusCode::NOT_FOUND, ErrorCode::MachineUnknown);
    };
    // Bounded by the API's body limit, as a token's ask is.
    let Ok(body) = axum::body::to_bytes(request.into_body(), usize::MAX).await else {
        return crate::refused(StatusCode::BAD_REQUEST, ErrorCode::InvalidBody);
    };
    let Ok(api::ApproveAgentDto { key, confirmation }) = serde_json::from_slice(&body) else {
        return crate::refused(StatusCode::BAD_REQUEST, ErrorCode::InvalidBody);
    };
    let Ok(agent_key) = PublicKey::from_hex(&key) else {
        return crate::refused(StatusCode::BAD_REQUEST, ErrorCode::InvalidBody);
    };
    let ask = ApprovalAsk {
        agent_id,
        agent_key,
        peer,
        beyond_loopback: beyond,
        confirmation: StepUpConfirmation::parse(confirmation).ok(),
        session,
    };
    match pairing.approve_asked(ask).await {
        Ok(Ok(record)) => {
            // The approval stands whether or not its hold reads; one that
            // doesn't is left out of the answer, as the list then fails.
            let held_after_leaving = pairing
                .held_after_leaving(record.agent_id)
                .await
                .unwrap_or_else(|error| {
                    log::warn!(
                        "the approved machine's hold after leaving can't be read: {error:?}"
                    );
                    None
                });
            let refused_connection = pairing.refused_connection(record.agent_id);
            let summary = pairing.summary_of(&record).await.unwrap_or_else(|error| {
                log::warn!("the approved machine's summary can't be read: {error:?}");
                None
            });
            let listed = ListedAgent {
                record,
                looks_like: None,
                second_machine_at: None,
                old_hub_gone: None,
                held_after_leaving,
                refused_connection,
                intake: None,
                summary,
            };
            let at = approved_at(&listed.record);
            axum::Json(agent_dto(&listed, at)).into_response()
        }
        Ok(Err(ApprovalRefused::Unknown)) => {
            crate::refused(StatusCode::NOT_FOUND, ErrorCode::MachineUnknown)
        }
        Ok(Err(ApprovalRefused::AlreadyApproved)) => {
            crate::refused(StatusCode::CONFLICT, ErrorCode::MachineApprovedAlready)
        }
        // A machine waiting after a recovery whose name an agent the
        // registry holds has, named so the person finds it, with when the
        // hub last heard from it as an instant the page writes in its
        // viewer's zone (decision 185).
        Ok(Err(ApprovalRefused::HostnameTaken { holder, last_seen })) => crate::refused_with(
            StatusCode::CONFLICT,
            ErrorCode::WaitingNameTaken,
            vec![
                ("holder", api::MsgArg::Text(holder.as_str().to_owned())),
                (
                    "last_seen",
                    api::MsgArg::Timestamp {
                        utc_ms: last_seen.as_millisecond(),
                        zone: None,
                    },
                ),
            ],
        ),
        Err(refused) => ask_refusal(refused),
    }
}

/// The machines waiting after a recovery that the [`api::ApproveAgentsDto`]
/// chose, each under the key the person compared, approved together with
/// one step-up, or none (decision 185, item 4). Answered with a
/// [`api::HubAgentsDto`] of the machines approved, in the order chosen.
pub(super) async fn approve_list(State(state): State<AppState>, request: Request) -> Response {
    let Some(pairing) = pairing_of(&state) else {
        return not_a_hub();
    };
    let peer = match peer_of(&request) {
        Ok(peer) => peer,
        Err(refused) => return *refused,
    };
    let beyond = beyond_loopback(request.headers(), peer);
    // Bounded by the API's body limit, as a token's ask is.
    let Ok(body) = axum::body::to_bytes(request.into_body(), usize::MAX).await else {
        return crate::refused(StatusCode::BAD_REQUEST, ErrorCode::InvalidBody);
    };
    let Ok(api::ApproveAgentsDto {
        machines,
        confirmation,
    }) = serde_json::from_slice(&body)
    else {
        return crate::refused(StatusCode::BAD_REQUEST, ErrorCode::InvalidBody);
    };
    let chosen = machines
        .iter()
        .map(|machine| {
            let agent_id = Uuid::parse_str(&machine.machine_id).ok()?;
            let key = PublicKey::from_hex(&machine.key).ok()?;
            Some((AgentId::from_uuid(agent_id), key))
        })
        .collect::<Option<Vec<_>>>()
        .and_then(|chosen| ApprovalSelection::new(chosen).ok());
    let Some(chosen) = chosen else {
        return crate::refused(StatusCode::BAD_REQUEST, ErrorCode::InvalidBody);
    };
    let ask = ApprovalsAsk {
        chosen,
        peer,
        beyond_loopback: beyond,
        confirmation: StepUpConfirmation::parse(confirmation).ok(),
    };
    // Run on its own task: a browser that goes away midway, as on a
    // reload, drops this request, and the list may be applied by then, so
    // it goes on to be logged and told.
    let summary_pairing = pairing.clone();
    match tokio::spawn(async move { pairing.approve_list_asked(ask).await }).await {
        Ok(Ok(Ok(approved))) => {
            let mut machines = Vec::with_capacity(approved.len());
            for record in approved {
                let at = approved_at(&record);
                let summary = summary_pairing
                    .summary_of(&record)
                    .await
                    .unwrap_or_else(|error| {
                        log::warn!("an approved machine's summary can't be read: {error:?}");
                        None
                    });
                let listed = ListedAgent {
                    record,
                    looks_like: None,
                    second_machine_at: None,
                    old_hub_gone: None,
                    // A machine back after a recovery never told this
                    // hub of a hold.
                    held_after_leaving: None,
                    // A waiting machine isn't in the registry until the
                    // list commits, so the hub holds no refused
                    // connection for it.
                    refused_connection: None,
                    intake: None,
                    summary,
                };
                machines.push(agent_dto(&listed, at));
            }
            axum::Json(api::HubAgentsDto { machines }).into_response()
        }
        Ok(Ok(Err(refused))) => list_refusal(refused),
        Ok(Err(refused)) => ask_refusal(refused),
        Err(stopped) => {
            log::error!("the approval of a list stopped before its end: {stopped}");
            crate::refused(StatusCode::INTERNAL_SERVER_ERROR, ErrorCode::InternalError)
        }
    }
}

/// The answer to a list the hub refused, naming the first machine that
/// blocks it.
fn list_refusal(refused: ApprovalsRefused) -> Response {
    let machine_id = |agent_id: AgentId| {
        (
            "machine_id",
            api::MsgArg::Text(agent_id.as_uuid().to_string()),
        )
    };
    let (code, args) = match refused {
        ApprovalsRefused::NotWaiting { agent_id } => {
            (ErrorCode::ApprovalNotWaiting, vec![machine_id(agent_id)])
        }
        ApprovalsRefused::Shared { hostname } => (
            ErrorCode::ApprovalSelectionShared,
            vec![("hostname", api::MsgArg::Text(hostname.as_str().to_owned()))],
        ),
        ApprovalsRefused::HostnameTaken {
            agent_id,
            hostname,
            holder,
            last_seen,
        } => (
            ErrorCode::ApprovalNameTaken,
            vec![
                machine_id(agent_id),
                ("hostname", api::MsgArg::Text(hostname.as_str().to_owned())),
                ("holder", api::MsgArg::Text(holder.as_str().to_owned())),
                (
                    "last_seen",
                    api::MsgArg::Timestamp {
                        utc_ms: last_seen.as_millisecond(),
                        zone: None,
                    },
                ),
            ],
        ),
    };
    crate::refused_with(StatusCode::CONFLICT, code, args)
}

/// The agent the path names removed, waiting or approved, under the key the
/// [`api::RemoveAgentDto`] holds: the one the person saw, or the machine
/// waiting after a recovery under them, dropped with no tombstone. Answered
/// `204 No Content` either way; no step-up is asked.
pub(super) async fn remove(
    State(state): State<AppState>,
    Path(id): Path<String>,
    request: Request,
) -> Response {
    leave(&state, &id, request, Leaving::Removed).await
}

/// The agent the path names rejected while it waits, as [`remove`] removes
/// it, or refused `machine-approved-already` once another tab approved it:
/// the approval and the rejection decide on the same record, so one wins.
pub(super) async fn reject(
    State(state): State<AppState>,
    Path(id): Path<String>,
    request: Request,
) -> Response {
    leave(&state, &id, request, Leaving::Rejected).await
}

/// The agent `id` names rejected or removed, as `leaving` asks.
async fn leave(state: &AppState, id: &str, request: Request, leaving: Leaving) -> Response {
    let Some(pairing) = pairing_of(state) else {
        return not_a_hub();
    };
    let peer = match peer_of(&request) {
        Ok(peer) => peer,
        Err(refused) => return *refused,
    };
    let beyond = beyond_loopback(request.headers(), peer);
    // No agent ID was ever made from a path that isn't one.
    let Ok(agent_id) = Uuid::parse_str(id).map(AgentId::from_uuid) else {
        return crate::refused(StatusCode::NOT_FOUND, ErrorCode::MachineUnknown);
    };
    // Bounded by the API's body limit, as an approval's is.
    let Ok(body) = axum::body::to_bytes(request.into_body(), usize::MAX).await else {
        return crate::refused(StatusCode::BAD_REQUEST, ErrorCode::InvalidBody);
    };
    let Ok(api::RemoveAgentDto { key }) = serde_json::from_slice(&body) else {
        return crate::refused(StatusCode::BAD_REQUEST, ErrorCode::InvalidBody);
    };
    let Ok(agent_key) = PublicKey::from_hex(&key) else {
        return crate::refused(StatusCode::BAD_REQUEST, ErrorCode::InvalidBody);
    };
    let ask = RemovalAsk {
        agent_id,
        agent_key,
        leaving,
        beyond_loopback: beyond,
    };
    match pairing.remove_asked(ask).await {
        Ok(Ok(_)) => StatusCode::NO_CONTENT.into_response(),
        Ok(Err(RemovalRefused::Unknown)) => {
            crate::refused(StatusCode::NOT_FOUND, ErrorCode::MachineUnknown)
        }
        Ok(Err(RemovalRefused::Approved)) => {
            crate::refused(StatusCode::CONFLICT, ErrorCode::MachineApprovedAlready)
        }
        Err(refused) => ask_refusal(refused),
    }
}

/// When the agent's status began: approved just now, for one the hub
/// approved this moment.
fn approved_at(record: &AgentRecord) -> Timestamp {
    match record.status {
        AgentStatus::Pending { since } => since,
        AgentStatus::Approved { at } => at,
    }
}

/// How many more seconds after `now` the hub shows a note it shows until
/// `until`, a statement or a hold, rounded up, so a page that reads the
/// list again then no longer finds it (#2078); none once it ended.
fn shown_for(until: Timestamp, now: Timestamp) -> u64 {
    let left = now.duration_until(until);
    let whole = u64::try_from(left.as_secs()).unwrap_or(0);
    if left.subsec_nanos() > 0 {
        whole.saturating_add(1)
    } else {
        whole
    }
}

/// What the machine said pairing changes on it, as the page lists it.
fn summary_dto(summary: &PairingSummary) -> api::PairingSummaryDto {
    let names = |list: &FirstRepositories| {
        list.names()
            .iter()
            .map(|alias| alias.as_str().to_owned())
            .collect()
    };
    api::PairingSummaryDto {
        pausing: names(&summary.pausing),
        pausing_more: summary.pausing.more(),
        hub_commands: summary.hub_commands,
        left_out: names(&summary.left_out),
        left_out_more: summary.left_out.more(),
    }
}

/// The agent as the page lists it, `now` the time the list was read.
fn agent_dto(listed: &ListedAgent, now: Timestamp) -> api::HubAgentDto {
    let record = &listed.record;
    let (status, since) = match record.status {
        AgentStatus::Pending { since } => (api::AgentStatusDto::Pending, since),
        AgentStatus::Approved { at } => (api::AgentStatusDto::Approved, at),
    };
    // A clock set back shows no wait rather than a negative one.
    let seconds_ago = u64::try_from(since.duration_until(now).as_secs()).unwrap_or(0);
    api::HubAgentDto {
        machine_id: record.agent_id.as_uuid().to_string(),
        hostname: record.hostname.as_str().to_owned(),
        name_key: record.hostname_key().as_str().to_owned(),
        key: record.key.to_hex(),
        fingerprint: Fingerprint::of_key(&record.key).to_string(),
        status,
        since: since.to_string(),
        seconds_ago,
        looks_like: listed.looks_like.as_ref().map(|like| api::LookalikeDto {
            machine_id: like.agent_id.as_uuid().to_string(),
            hostname: like.hostname.as_str().to_owned(),
            last_seen: like.last_seen.to_string(),
        }),
        second_machine_at: listed.second_machine_at.map(|at| at.to_string()),
        old_hub_gone: listed.old_hub_gone.as_ref().map(|heard| {
            let said = &heard.statement;
            api::OldHubGoneDto {
                fingerprint: said
                    .hub
                    .as_ref()
                    .map(|hub| Fingerprint::of_key(hub).to_string()),
                stated_at: said.stated_at.to_string(),
                hold_until: said.hold_until.map(|until| until.to_string()),
                shown_for: shown_for(heard.shown_until, now),
            }
        }),
        held_after_leaving: listed
            .held_after_leaving
            .map(|until| api::HeldAfterLeavingDto {
                until: until.to_string(),
                held_for: shown_for(until, now),
            }),
        refused_connection: listed
            .refused_connection
            .as_ref()
            .map(super::machines::refused_connection_dto),
        summary: listed.summary.as_ref().map(summary_dto),
        recovered: listed.intake.is_some(),
        shares_name: listed
            .intake
            .as_ref()
            .is_some_and(|flags| flags.shares_name),
        shares_id: listed.intake.as_ref().is_some_and(|flags| flags.shares_id),
    }
}
