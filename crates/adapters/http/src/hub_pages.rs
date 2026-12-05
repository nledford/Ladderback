//! The hub's own routes under `/api/v1/hub` (§16, decisions 120, 121 and
//! 193): the key its page shows, the pairing tokens the page makes, lists
//! and cancels (revoking one from the list is the same cancel), the agents
//! it lists, approves, rejects and removes, and its recovery mode, which the
//! page reads and a person ends (decision 137). A daemon not serving as a
//! hub answers them as it does any unknown path.
//!
//! Making a token, approving an agent and ending recovery mode are
//! high-impact actions: a session's only (no API token permission opens
//! them, so a token is refused before it gets here), confirmed by a fresh
//! step-up each time, and refused from beyond loopback while sign-in is off
//! (decision 120, "Who may make a token, approve or re-key"). Canceling a
//! token, rejecting or removing an agent only take authority away: a
//! session's only too, and refused beyond loopback while sign-in is off,
//! but with no step-up (decisions 154 and 193). Listing the unused tokens,
//! as listing the agents, changes nothing and needs a session alone.
//!
//! The Recovery Kit and its confirmation are a session's only too, under
//! the kit's rules: sign-in on, and a connection that may carry the seed.
//! Opening the kit and confirming it each take a step-up of their own; the
//! kit's Download is covered by the step-up that opened it, for a while.

use std::net::IpAddr;
use std::sync::Arc;

use api::ErrorCode;
use app::hub_commands::CommandAnswer;
use app::pairing::{
    ApprovalAsk, CommandAsk, CommandAskRefused, HubPairing, HubPairingError, KitAsk, KitAskRefused,
    KitConfirmRefused, KitConfirmation, KitDownload, KitGroupAsk, KitShown, Machine, MadeToken,
    ReadAsk, ReadAskRefused, RecoveryAsk, RemovalAsk, TokenAsk, TokenAskRefused, progress_dto,
    time_of,
};
use app::ports::KitViewsError;
use axum::Router;
use axum::extract::{ConnectInfo, Path, Request, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use domain::access::SessionTag;
use domain::access::step_up::StepUpConfirmation;
use domain::execution::skipped::SkipReason;
use domain::fleet::{
    AgentRecord, AgentStatus, ApprovalRefused, Fingerprint, HubAddress, HubCommand, HubRead,
    HubRoute, HubScheme, KitView, KitViewer, KitWay, Leaving, ListedAgent, PlansReport, PublicKey,
    RemovalRefused, ReportedOutcome, RouteRefused, SEED_GROUPS, TokenId, TokenTls, TypedGroup,
};
use domain::planning::ScheduledMaintenance;
use domain::{AgentId, OperationId, PlanId, SignedDuration, Timestamp, Uuid};

use crate::AppState;

/// The path of one pairing token the page cancels: `DELETE`.
const PAIRING_TOKEN_PATH: &str = "/api/v1/hub/pairing-tokens/{id}";

/// The path the page approves one waiting machine at: `POST`, as
/// [`api::machine_approval_path`] names it.
const MACHINE_APPROVAL_PATH: &str = "/api/v1/hub/machines/{id}/approval";

/// The path the page removes one machine at, waiting or approved: `POST`,
/// as [`api::machine_removal_path`] names it.
const MACHINE_REMOVAL_PATH: &str = "/api/v1/hub/machines/{id}/removal";

/// The path the page rejects one waiting machine at: `POST`, as
/// [`api::machine_rejection_path`] names it.
const MACHINE_REJECTION_PATH: &str = "/api/v1/hub/machines/{id}/rejection";

/// The path the page runs a plan on one machine at: `POST`, as
/// [`api::machine_runs_path`] names it.
const MACHINE_RUNS_PATH: &str = "/api/v1/hub/machines/{id}/runs";

/// The path the page cancels one machine's backup at: `POST`, as
/// [`api::machine_cancel_path`] names it.
const MACHINE_CANCEL_PATH: &str = "/api/v1/hub/machines/{id}/operations/{operation}/cancel";

/// The path the page reads a page of one machine's run's log at: `GET`, as
/// [`api::machine_operation_log_path`] names it.
const MACHINE_OPERATION_LOG_PATH: &str = "/api/v1/hub/machines/{id}/operations/{operation}/log";

/// `routes` with the hub's own.
pub(crate) fn routes(routes: Router<AppState>) -> Router<AppState> {
    routes
        .route(api::HUB_PATH, axum::routing::get(hub))
        .route(
            api::PAIRING_TOKENS_PATH,
            axum::routing::post(make_token).get(unused_tokens),
        )
        .route(PAIRING_TOKEN_PATH, axum::routing::delete(cancel_token))
        .route(api::HUB_MACHINES_PATH, axum::routing::get(agents))
        .route(api::HUB_DASHBOARD_PATH, axum::routing::get(machines))
        .route(MACHINE_APPROVAL_PATH, axum::routing::post(approve))
        .route(MACHINE_REMOVAL_PATH, axum::routing::post(remove))
        .route(MACHINE_REJECTION_PATH, axum::routing::post(reject))
        .route(MACHINE_RUNS_PATH, axum::routing::post(run_plan))
        .route(MACHINE_CANCEL_PATH, axum::routing::post(cancel_operation))
        .route(
            MACHINE_OPERATION_LOG_PATH,
            axum::routing::get(operation_log),
        )
        .route(api::HUB_RECOVERY_PATH, axum::routing::get(recovery))
        .route(
            api::HUB_RECOVERY_CONFIRMATION_PATH,
            axum::routing::post(end_recovery),
        )
        .route(
            api::HUB_RECOVERY_KIT_PATH,
            axum::routing::get(kit_state).post(recovery_kit),
        )
        .route(
            api::HUB_RECOVERY_KIT_DOWNLOAD_PATH,
            axum::routing::post(kit_download),
        )
        .route(
            api::HUB_RECOVERY_KIT_GROUP_PATH,
            axum::routing::post(kit_group),
        )
        .route(
            api::HUB_RECOVERY_KIT_CONFIRMATION_PATH,
            axum::routing::post(confirm_kit),
        )
}

/// The hub's pairing, or none when this daemon doesn't serve as a hub.
fn pairing_of(state: &AppState) -> Option<Arc<HubPairing>> {
    state.sync.pairing().cloned()
}

/// The answer a daemon not serving as a hub gives the hub's routes: the
/// one an unknown path gets.
fn not_a_hub() -> Response {
    crate::refused(StatusCode::NOT_FOUND, ErrorCode::RouteUnknown)
}

/// The hub key's fingerprint, and the certificate a token is offered
/// first ([`offered_first`]).
async fn hub(State(state): State<AppState>, request: Request) -> Response {
    let Some(pairing) = pairing_of(&state) else {
        return not_a_hub();
    };
    let own = state.sync.certificate();
    let certificate = offered_first(&state.sync, &request);
    match pairing.hub_key().await {
        Ok(key) => axum::Json(api::HubDto {
            fingerprint: Fingerprint::of_key(&key).to_string(),
            certificate,
            own_certificate: own.map(|fingerprint| fingerprint.to_string()),
        })
        .into_response(),
        Err(error) => hub_refusal(&error),
    }
}

/// The certificate a token is offered first (decision 195, amending 121):
/// the hub's own only when the page came over its built-in TLS at its own
/// address, the `Host` naming one of its certificate's names and the port
/// it listens on; a certificate authority's otherwise, as through a proxy,
/// whose address can't verify a pinned token (decision 120), and while the
/// hub serves no certificate of its own.
fn offered_first(sync: &crate::SyncHub, request: &Request) -> api::TokenCertificateDto {
    let scheme = if request.extensions().get::<crate::BuiltInTls>().is_some() {
        HubScheme::Https
    } else {
        HubScheme::Http
    };
    // A request without a `Host` names its address in its request line, as
    // the request checks read it.
    let host = match request.headers().get(axum::http::header::HOST) {
        Some(host) => host.to_str().ok(),
        None => request
            .uri()
            .authority()
            .map(|authority| authority.as_str()),
    };
    let own = sync
        .own_address()
        .zip(host)
        .is_some_and(|(address, host)| address.matches(scheme, host));
    if own {
        api::TokenCertificateDto::Pinned
    } else {
        api::TokenCertificateDto::Ca
    }
}

/// A pairing token for a [`api::MakePairingTokenDto`], answered 201 with a
/// [`api::PairingTokenDto`].
async fn make_token(State(state): State<AppState>, request: Request) -> Response {
    let Some(pairing) = pairing_of(&state) else {
        return not_a_hub();
    };
    let peer = match peer_of(&request) {
        Ok(peer) => peer,
        Err(refused) => return *refused,
    };
    let beyond = beyond_loopback(request.headers(), peer);
    let session = session_of(&request);
    // The body limit has already read the body, bounded by the API's limit
    // (`body_limit`), so this only takes the bytes it holds.
    let Ok(body) = axum::body::to_bytes(request.into_body(), usize::MAX).await else {
        return crate::refused(StatusCode::BAD_REQUEST, ErrorCode::InvalidBody);
    };
    let Ok(api::MakePairingTokenDto {
        address,
        certificate,
        life_minutes,
        confirmation,
    }) = serde_json::from_slice(&body)
    else {
        return crate::refused(StatusCode::BAD_REQUEST, ErrorCode::InvalidBody);
    };
    // A pinned token names the certificate the hub serves: one that
    // serves none has nothing to pin, so a pinned ask is no ask it reads.
    let tls = match certificate {
        api::TokenCertificateDto::Ca => TokenTls::Ca,
        api::TokenCertificateDto::Pinned => match state.sync.certificate() {
            Some(fingerprint) => TokenTls::Pinned(fingerprint),
            None => return crate::refused(StatusCode::BAD_REQUEST, ErrorCode::InvalidBody),
        },
    };
    // A pinned certificate is served over TLS: an `http://` address has
    // none to pin.
    let Ok(address) = HubAddress::parse(&address) else {
        return crate::refused(StatusCode::BAD_REQUEST, ErrorCode::HubAddressInvalid);
    };
    if matches!(tls, TokenTls::Pinned(_))
        && HubRoute::of(&address, tls) == Err(RouteRefused::Malformed)
    {
        return crate::refused(StatusCode::BAD_REQUEST, ErrorCode::HubAddressInvalid);
    }
    let ask = TokenAsk {
        address,
        tls,
        life: life_minutes.map(|minutes| SignedDuration::from_mins(i64::from(minutes))),
        peer,
        beyond_loopback: beyond,
        // Checked after the sign-in rule: beyond loopback with sign-in off,
        // no confirmation helps.
        confirmation: StepUpConfirmation::parse(confirmation).ok(),
        session,
    };
    match pairing.make_token_asked(ask).await {
        Ok(made) => (StatusCode::CREATED, axum::Json(token_dto(&made))).into_response(),
        Err(refused) => ask_refusal(refused),
    }
}

/// The connection's address: a wrong password counts in its waits, as a
/// sign-in's does. Without it, refused as a sign-in is.
pub(crate) fn peer_of(request: &Request) -> Result<IpAddr, Box<Response>> {
    match request
        .extensions()
        .get::<ConnectInfo<crate::PeerAddr>>()
        .copied()
    {
        Some(ConnectInfo(crate::PeerAddr(peer))) => Ok(peer.ip()),
        None => {
            log::error!(
                "a request that counts its connection's address came without it; the server must be served with its connect info"
            );
            Err(Box::new(crate::unavailable(
                ErrorCode::SignInUnavailable,
                Vec::new(),
                None,
            )))
        }
    }
}

/// The session that asked, with sign-in on: none with it off.
fn session_of(request: &Request) -> Option<domain::access::Token> {
    request
        .extensions()
        .get::<crate::sign_in::SessionOf>()
        .map(|session| session.token.clone())
}

/// The answer to an ask the hub refused before doing it.
fn ask_refusal(refused: TokenAskRefused) -> Response {
    match refused {
        TokenAskRefused::NeedsSignIn => {
            crate::refused(StatusCode::FORBIDDEN, ErrorCode::PairingNeedsSignIn)
        }
        TokenAskRefused::StepUpFailed => {
            crate::refused(StatusCode::FORBIDDEN, ErrorCode::StepUpFailed)
        }
        TokenAskRefused::StepUpWait { seconds } => crate::sign_in::wait_refused(seconds),
        TokenAskRefused::StepUpUnavailable(detail) => {
            // The platform's words name files of the data folder: the log
            // keeps them for whoever runs the daemon, not for whoever asked.
            log::warn!("the admin password could not be checked: {detail}");
            crate::unavailable(ErrorCode::SignInUnavailable, Vec::new(), None)
        }
        TokenAskRefused::Hub(error) => hub_refusal(&error),
    }
}

/// Every agent the hub has registered, oldest first, as a
/// [`api::HubAgentsDto`]: the page's Machines tab lists them.
async fn agents(State(state): State<AppState>) -> Response {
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

/// Every approved machine, oldest first, with its latest operations, and
/// when the hub read them, as a [`api::HubMachinesDto`]: the page's
/// dashboard shows them.
async fn machines(State(state): State<AppState>) -> Response {
    let Some(pairing) = pairing_of(&state) else {
        return not_a_hub();
    };
    match pairing.machines_read().await {
        Ok(read) => axum::Json(api::HubMachinesDto {
            machines: read.machines.iter().map(machine_dto).collect(),
            read_at: Some(read.at.to_string()),
        })
        .into_response(),
        Err(error) => hub_refusal(&error),
    }
}

fn machine_dto(machine: &Machine) -> api::HubMachineDto {
    let record = &machine.record;
    api::HubMachineDto {
        machine_id: record.agent_id.as_uuid().to_string(),
        hostname: record.hostname.as_str().to_owned(),
        last_seen: record.last_seen.to_string(),
        online: machine.online,
        zone: record.zone.as_ref().map(|zone| zone.as_str().to_owned()),
        version: record
            .version
            .as_ref()
            .map(|version| api::MachineVersionDto {
                version: version.as_str().to_owned(),
                against_hub: match machine.against_hub {
                    Some(std::cmp::Ordering::Less) => Some(api::AgainstHubDto::Older),
                    Some(std::cmp::Ordering::Greater) => Some(api::AgainstHubDto::Newer),
                    Some(std::cmp::Ordering::Equal) | None => None,
                },
            }),
        reports_dropped: machine.reports_dropped,
        operations: machine
            .operations
            .iter()
            .map(|operation| {
                let (outcome, failure) = match &operation.outcome {
                    ReportedOutcome::Running => (api::MachineOutcomeDto::Running, None),
                    ReportedOutcome::Succeeded => (api::MachineOutcomeDto::Succeeded, None),
                    ReportedOutcome::Failed { code, words } => {
                        (api::MachineOutcomeDto::Failed, Some((code, words)))
                    }
                    ReportedOutcome::Canceled => (api::MachineOutcomeDto::Canceled, None),
                };
                let words = failure.map(|(_, words)| words);
                api::MachineOperationDto {
                    operation: operation.op_id.as_uuid().to_string(),
                    started_at: operation.started_at.and_then(time_of),
                    ended_at: operation.ended_at.and_then(time_of),
                    outcome,
                    code: failure.map(|(code, _)| code.as_str().to_owned()),
                    // The store keeps the arguments as the wire read them:
                    // arguments that don't read show the code alone.
                    args: words
                        .and_then(|words| words.args.as_deref())
                        .and_then(|args| serde_json::from_str(args).ok())
                        .unwrap_or_default(),
                    detail: words
                        .and_then(|words| words.detail.as_ref())
                        .map(|detail| detail.as_str().to_owned()),
                    warnings: operation
                        .warnings
                        .counts()
                        .iter()
                        .map(|count| api::MachineWarningDto {
                            code: count.code.as_str().to_owned(),
                            count: count.count.get(),
                        })
                        .collect(),
                    more_warnings: Some(operation.warnings.more()).filter(|more| *more > 0),
                }
            })
            .collect(),
        plans: machine.plans.as_ref().map(plans_dto),
        progress: machine.progress.as_ref().map(progress_dto),
        accepts: machine
            .accepts
            .kinds()
            .map(|kind| match kind {
                domain::fleet::CommandKind::RunPlan => api::MachineCommandDto::RunPlan,
                domain::fleet::CommandKind::CancelOp => api::MachineCommandDto::CancelOp,
            })
            .collect(),
        coverage: Some(app::status::coverage_dto(&machine.coverage)),
    }
}

/// A machine's plans as the dashboard shows them, with its repositories'
/// scheduled runs skipped in a row (decision 184, point 6).
fn plans_dto(plans: &PlansReport) -> api::MachinePlansDto {
    api::MachinePlansDto {
        plans: plans
            .plans()
            .iter()
            .map(|plan| api::MachinePlanDto {
                plan: plan.plan.as_str().to_owned(),
                last_run: plan.last.and_then(|last| {
                    time_of(last.at).map(|at| api::MachinePlanRunDto {
                        at,
                        status: last.outcome.wire_name().to_owned(),
                    })
                }),
                last_success: plan.last_success.and_then(time_of),
                next_run: plan.next_run.and_then(time_of),
            })
            .collect(),
        left_out: plans.left_out(),
        skipped_in_a_row: plans
            .skipped()
            .iter()
            .filter_map(|skips| {
                Some(api::MachineSkippedInARowDto {
                    repository: skips.repository.as_str().to_owned(),
                    kind: match skips.kind {
                        ScheduledMaintenance::Check => api::ScheduledMaintenanceDto::Check,
                        ScheduledMaintenance::Prune => api::ScheduledMaintenanceDto::Prune,
                    },
                    reason: match skips.reason {
                        SkipReason::HeldByBackups => api::SkipReasonDto::HeldByBackups,
                        SkipReason::RunGoing => api::SkipReasonDto::RunGoing,
                        SkipReason::OnBattery => api::SkipReasonDto::OnBattery,
                        SkipReason::Restart => api::SkipReasonDto::Restart,
                    },
                    skipped_at: time_of(skips.skipped_at)?,
                })
            })
            .collect(),
    }
}

/// The waiting agent the path names approved, under the key the
/// [`api::ApproveAgentDto`] holds: the one the person compared. Answered
/// with the agent as a [`api::HubAgentDto`].
async fn approve(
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
            let listed = ListedAgent {
                record,
                looks_like: None,
                second_machine_at: None,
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
        Err(refused) => ask_refusal(refused),
    }
}

/// Whether the hub is in recovery mode, as a [`api::HubRecoveryDto`]: the
/// Machines tab shows its notice while it is, and, when only the recovery
/// handover ends it, says so and offers no confirmation (decision 137).
/// It says how long the hub's recovery hold still runs, too (decision 185).
async fn recovery(State(state): State<AppState>) -> Response {
    use app::recovery_hold::HoldStanding;

    let Some(pairing) = pairing_of(&state) else {
        return not_a_hub();
    };
    match pairing.recovering().await {
        Ok(recovering) => {
            let hold = pairing.hold();
            axum::Json(api::HubRecoveryDto {
                recovering,
                needs_handover: pairing.needs_handover(),
                // The hold counts whole seconds run, so what is left is
                // whole seconds too.
                hold_seconds_left: match hold {
                    HoldStanding::Running { left } => Some(left.as_secs().unsigned_abs()),
                    HoldStanding::None | HoldStanding::Unreadable => None,
                },
                hold_unreadable: hold == HoldStanding::Unreadable,
            })
            .into_response()
        }
        Err(error) => hub_refusal(&error),
    }
}

/// The Recovery Kit for an [`api::OpenRecoveryKitDto`], answered with a
/// [`api::RecoveryKitDto`] (decisions 120 and 121, "The Recovery Kit"),
/// only over a connection [`kit_protected`] allows.
async fn recovery_kit(State(state): State<AppState>, request: Request) -> Response {
    let Some(pairing) = pairing_of(&state) else {
        return not_a_hub();
    };
    let peer = match peer_of(&request) {
        Ok(peer) => peer,
        Err(refused) => return *refused,
    };
    let beyond = beyond_loopback(request.headers(), peer);
    let protected = kit_protected(&request, beyond);
    let session = session_of(&request);
    // Bounded by the API's body limit, as a token's ask is.
    let Ok(body) = axum::body::to_bytes(request.into_body(), usize::MAX).await else {
        return crate::refused(StatusCode::BAD_REQUEST, ErrorCode::InvalidBody);
    };
    let Ok(api::OpenRecoveryKitDto { confirmation }) = serde_json::from_slice(&body) else {
        return crate::refused(StatusCode::BAD_REQUEST, ErrorCode::InvalidBody);
    };
    let ask = KitAsk {
        peer,
        beyond_loopback: beyond,
        hybrid: protected,
        confirmation: StepUpConfirmation::parse(confirmation).ok(),
        session,
    };
    match pairing.recovery_kit_asked(ask).await {
        // These copies of the seed, and the body serde writes, aren't wiped
        // when dropped: only `SeedText` is (I4).
        Ok(kit) => axum::Json(api::RecoveryKitDto {
            seed: kit.seed.groups().map(str::to_owned).collect(),
            recovery_key: kit.recovery_key.to_string(),
            hub_key: kit.hub_key.to_string(),
            made_at: kit.made_at.to_string(),
            recovery_number: kit.recovery_number,
        })
        .into_response(),
        Err(refused) => kit_ask_refusal(refused),
    }
}

/// How the kit stands for the page that asks, answered with a
/// [`api::RecoveryKitStateDto`] that holds none of the seed (I4): whether
/// the page may show and confirm it over this connection, and its last view.
async fn kit_state(State(state): State<AppState>, request: Request) -> Response {
    let Some(pairing) = pairing_of(&state) else {
        return not_a_hub();
    };
    let peer = match peer_of(&request) {
        Ok(peer) => peer,
        Err(refused) => return *refused,
    };
    let beyond = beyond_loopback(request.headers(), peer);
    match pairing
        .recovery_kit_state(kit_protected(&request, beyond))
        .await
    {
        Ok(kit) => axum::Json(api::RecoveryKitStateDto {
            shown: match kit.shown {
                KitShown::Here => api::KitShownDto::Here,
                KitShown::SignInOff => api::KitShownDto::SignInOff,
                KitShown::Connection => api::KitShownDto::Connection,
                KitShown::Lapsed => api::KitShownDto::Lapsed,
                KitShown::Confirmed => api::KitShownDto::Confirmed,
            },
            confirms: kit.confirms,
            last_view: kit.last_view.as_ref().map(kit_view_dto),
            views_damaged: kit.views_damaged,
        })
        .into_response(),
        Err(error) => kit_refusal(&error),
    }
}

/// Whether `request`, from beyond loopback or not as `beyond` says, came
/// over a connection the kit may cross: one over the built-in TLS only
/// when it negotiated the hybrid key exchange. Without it, a request from
/// beyond loopback, as through a proxy on this machine, only from a page
/// served over HTTPS, so the seed never crosses plain HTTP; on loopback it
/// stays on this machine. A session's request is judged by its session,
/// signed in from a page served over HTTPS or not, whose `Secure` cookie a
/// browser sends over HTTPS alone: the state's GET carries no `Origin`, so
/// the kit's reads and asks are judged alike. Without a session, only with
/// sign-in off, by the request's `Origin`.
fn kit_protected(request: &Request, beyond: bool) -> bool {
    if let Some(tls) = request.extensions().get::<crate::BuiltInTls>() {
        return tls.exporter.is_some();
    }
    !beyond
        || match request.extensions().get::<crate::sign_in::SessionOf>() {
            Some(session) => session.secure,
            None => crate::sign_in::over_https(request.headers()),
        }
}

/// The answer to a refused kit, or a refused ask of its confirmation.
fn kit_ask_refusal(refused: KitAskRefused) -> Response {
    match refused {
        KitAskRefused::CommandOnly => {
            crate::refused(StatusCode::FORBIDDEN, ErrorCode::KitCommandOnly)
        }
        KitAskRefused::NoSeed => crate::refused(StatusCode::GONE, ErrorCode::RecoveryKitConfirmed),
        KitAskRefused::Asked(TokenAskRefused::Hub(error)) => kit_refusal(&error),
        KitAskRefused::Asked(refused) => ask_refusal(refused),
        KitAskRefused::NotOpened => {
            crate::refused(StatusCode::FORBIDDEN, ErrorCode::RecoveryKitNotOpen)
        }
    }
}

/// The kit's Download, recorded as a view of the kit and answered `204 No
/// Content`, with none of the seed: the page then makes the file from the
/// kit it shows (decision 121, "The Recovery Kit"). No file is sent, so
/// the answer has no `Content-Disposition`. It asks for no password: the
/// step-up that opened the kit covers it in that session, for a while.
async fn kit_download(State(state): State<AppState>, request: Request) -> Response {
    let Some(pairing) = pairing_of(&state) else {
        return not_a_hub();
    };
    let peer = match peer_of(&request) {
        Ok(peer) => peer,
        Err(refused) => return *refused,
    };
    let beyond = beyond_loopback(request.headers(), peer);
    let ask = KitDownload {
        peer,
        hybrid: kit_protected(&request, beyond),
        session: session_of(&request),
    };
    match pairing.recovery_kit_downloaded(ask).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(refused) => kit_ask_refusal(refused),
    }
}

/// The group of the seed the kit's confirmation asks for, answered with a
/// [`api::KitGroupDto`] that holds its number alone (decision 120, "The
/// recovery key"). The hub picks it and keeps it for the session, so the
/// confirmation never names which group it checks. It is refused under
/// the kit's rules, but not after the 7 days, since it shows no seed.
async fn kit_group(State(state): State<AppState>, request: Request) -> Response {
    let Some(pairing) = pairing_of(&state) else {
        return not_a_hub();
    };
    let peer = match peer_of(&request) {
        Ok(peer) => peer,
        Err(refused) => return *refused,
    };
    let beyond = beyond_loopback(request.headers(), peer);
    let ask = KitGroupAsk {
        hybrid: kit_protected(&request, beyond),
        session: session_of(&request),
    };
    match pairing.kit_group_asked(ask).await {
        Ok(group) => axum::Json(api::KitGroupDto {
            group: group.number(),
            groups: u8::try_from(SEED_GROUPS).unwrap_or(u8::MAX),
        })
        .into_response(),
        Err(refused) => kit_ask_refusal(refused),
    }
}

/// The kit confirmed by the [`api::ConfirmRecoveryKitDto`]: the group its
/// session was asked for, typed back, with the admin password entered
/// again, whatever step-up opened the kit. Answered `204 No Content` once
/// the hub deleted its copy of the seed; a wrong group deletes nothing and
/// counts against the address's sign-in waits.
async fn confirm_kit(State(state): State<AppState>, request: Request) -> Response {
    let Some(pairing) = pairing_of(&state) else {
        return not_a_hub();
    };
    let peer = match peer_of(&request) {
        Ok(peer) => peer,
        Err(refused) => return *refused,
    };
    let beyond = beyond_loopback(request.headers(), peer);
    let hybrid = kit_protected(&request, beyond);
    let session = session_of(&request);
    // Bounded by the API's body limit, as a token's ask is.
    let Ok(body) = axum::body::to_bytes(request.into_body(), usize::MAX).await else {
        return crate::refused(StatusCode::BAD_REQUEST, ErrorCode::InvalidBody);
    };
    let Ok(api::ConfirmRecoveryKitDto {
        confirmation,
        group,
    }) = serde_json::from_slice(&body)
    else {
        return crate::refused(StatusCode::BAD_REQUEST, ErrorCode::InvalidBody);
    };
    let confirmation = KitConfirmation {
        peer,
        hybrid,
        session,
        confirmation: StepUpConfirmation::parse(confirmation).ok(),
        group: TypedGroup::parse(group),
    };
    match pairing.recovery_kit_confirmed(confirmation).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(KitConfirmRefused::Kit(refused)) => kit_ask_refusal(refused),
        Err(KitConfirmRefused::NotAsked) => {
            crate::refused(StatusCode::CONFLICT, ErrorCode::RecoveryKitGroupLapsed)
        }
        Err(KitConfirmRefused::WrongGroup) => {
            crate::refused(StatusCode::FORBIDDEN, ErrorCode::RecoveryKitGroupWrong)
        }
    }
}

/// What kept the hub from showing or confirming the kit. A damaged file
/// of views is the person's to move aside, so the page says so; the rest
/// is told in the daemon's log.
fn kit_refusal(error: &HubPairingError) -> Response {
    if let HubPairingError::KitViews(KitViewsError::Damaged) = error {
        log::error!(
            "the hub didn't show or confirm the Recovery Kit: the file hub-recovery-kit-views in its data folder holds no views; move it aside"
        );
        return crate::unavailable(ErrorCode::RecoveryKitViewsDamaged, Vec::new(), None);
    }
    log::error!("the hub couldn't show or confirm the Recovery Kit: {error:?}");
    crate::unavailable(ErrorCode::HubUnavailable, Vec::new(), None)
}

/// A view of the kit as Settings reads it: how, when, by which
/// operating-system user for the command, and from which address.
fn kit_view_dto(view: &KitView) -> api::KitViewDto {
    api::KitViewDto {
        way: match view.way {
            KitWay::Page => api::KitWayDto::Page,
            KitWay::Download => api::KitWayDto::Download,
            KitWay::Command => api::KitWayDto::Command,
        },
        at: view.at.to_string(),
        user: match &view.viewer {
            KitViewer::Admin => None,
            KitViewer::OsUser(user) => Some(user.as_str().to_owned()),
        },
        peer: view.peer.map(|peer| peer.to_string()),
    }
}

/// Recovery mode ended, once the step-up the [`api::EndRecoveryDto`] holds
/// confirms a person's word that the old hub is stopped or gone: answered
/// `204` whether or not the hub was in recovery mode (decision 137).
async fn end_recovery(State(state): State<AppState>, request: Request) -> Response {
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
    let Ok(api::EndRecoveryDto { confirmation }) = serde_json::from_slice(&body) else {
        return crate::refused(StatusCode::BAD_REQUEST, ErrorCode::InvalidBody);
    };
    let ask = RecoveryAsk {
        peer,
        beyond_loopback: beyond,
        confirmation: StepUpConfirmation::parse(confirmation).ok(),
    };
    match pairing.end_recovery_asked(ask).await {
        // On another machine than its data folder records, only the
        // recovery handover ends recovery mode (decision 137).
        Ok(app::ownership::RecoveryEnd::NeedsHandover) => {
            crate::refused(StatusCode::CONFLICT, ErrorCode::RecoveryNeedsHandover)
        }
        Ok(_) => StatusCode::NO_CONTENT.into_response(),
        Err(refused) => ask_refusal(refused),
    }
}

/// The agent the path names removed, waiting or approved, under the key the
/// [`api::RemoveAgentDto`] holds: the one the person saw. Answered `204 No
/// Content`; no step-up is asked.
async fn remove(
    State(state): State<AppState>,
    Path(id): Path<String>,
    request: Request,
) -> Response {
    leave(&state, &id, request, Leaving::Removed).await
}

/// The agent the path names rejected while it waits, as [`remove`] removes
/// it, or refused `machine-approved-already` once another tab approved it:
/// the approval and the rejection decide on the same record, so one wins.
async fn reject(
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

/// The run of the plan the [`api::MachineRunDto`] names on the machine the
/// path names (decision 176): `202 Accepted` with the backup that runs it,
/// new or already running, or the refusal of the hub or of the machine.
async fn run_plan(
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
async fn cancel_operation(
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
async fn operation_log(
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
fn read_refused(refused: ReadAskRefused, operation: &str) -> Response {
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

/// When the agent's status began: approved just now, for one the hub
/// approved this moment.
fn approved_at(record: &AgentRecord) -> Timestamp {
    match record.status {
        AgentStatus::Pending { since } => since,
        AgentStatus::Approved { at } => at,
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
    }
}

/// The token as the page shows it, once. Its life left is the hub's own
/// count, which the page counts down on its monotonic clock, so a browser
/// whose clock is wrong still shows it right. A plain address shows no
/// certificate, so its token names none (#1343).
fn token_dto(made: &MadeToken) -> api::PairingTokenDto {
    api::PairingTokenDto {
        token: made.token.to_text().expose().to_owned(),
        token_id: made.id.to_string(),
        fingerprint: Fingerprint::of_key(&made.hub_key).to_string(),
        address: made.token.address().as_str().to_owned(),
        expires_at: made.expires_at.to_string(),
        seconds_left: u64::try_from(made.left.as_secs()).unwrap_or(0),
        certificate: match (made.token.address().scheme(), made.token.tls()) {
            (HubScheme::Http, _) => None,
            (HubScheme::Https, TokenTls::Pinned(_)) => Some(api::TokenCertificateDto::Pinned),
            (HubScheme::Https, TokenTls::Ca) => Some(api::TokenCertificateDto::Ca),
        },
    }
}

/// The unused pairing tokens, oldest first, as a [`api::PairingTokensDto`]:
/// the page's Machines tab lists them, never their text (I4).
async fn unused_tokens(State(state): State<AppState>) -> Response {
    let Some(pairing) = pairing_of(&state) else {
        return not_a_hub();
    };
    match pairing.unused_tokens_listed().await {
        Ok(listed) => axum::Json(api::PairingTokensDto {
            tokens: listed
                .tokens
                .iter()
                .map(|token| api::UnusedPairingTokenDto {
                    token_id: token.id().to_string(),
                    made_at: token.made_at.to_string(),
                    expires_at: token.expires_at.to_string(),
                    seconds_left: u64::try_from(
                        token.expires_at.duration_since(listed.at).as_secs(),
                    )
                    .unwrap_or(0),
                })
                .collect(),
        })
        .into_response(),
        Err(error) => hub_refusal(&error),
    }
}

/// Cancels, or revokes, the unused token `id`: 204, or 404
/// `pairing-token-unknown` when none is waiting by that ID. It only takes
/// authority away, so no step-up is asked, but beyond loopback sign-in must
/// be on (decisions 154 and 193).
async fn cancel_token(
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
    let unknown = || crate::refused(StatusCode::NOT_FOUND, ErrorCode::PairingTokenUnknown);
    let Some(id) = TokenId::parse(&id) else {
        return unknown();
    };
    match pairing.revoke_token_asked(id, beyond).await {
        Ok(true) => StatusCode::NO_CONTENT.into_response(),
        Ok(false) => unknown(),
        Err(refused) => ask_refusal(refused),
    }
}

/// What the hub couldn't do, by its kind; what it couldn't read or keep is
/// told in the daemon's log, not to whoever asked.
fn hub_refusal(error: &HubPairingError) -> Response {
    match error {
        HubPairingError::TokenLife => {
            crate::refused(StatusCode::BAD_REQUEST, ErrorCode::PairingTokenLife)
        }
        HubPairingError::TooManyUnusedTokens => {
            crate::refused(StatusCode::CONFLICT, ErrorCode::PairingTokenLimit)
        }
        other => {
            log::error!("the hub could not make, list or cancel a pairing token: {other:?}");
            crate::unavailable(ErrorCode::HubUnavailable, Vec::new(), None)
        }
    }
}

/// Whether a request came from beyond loopback: its `Host` isn't a loopback
/// name, or its connection's peer isn't a loopback address. A proxy on
/// this machine forwarding a remote browser shows a loopback peer, so the
/// `Host` it forwards counts too.
pub(crate) fn beyond_loopback(headers: &HeaderMap, peer: std::net::IpAddr) -> bool {
    !(peer.is_loopback() && crate::request_checks::host_is_loopback(headers))
}

#[cfg(test)]
mod tests;
