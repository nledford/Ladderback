//! The machine routes, `/api/v1/machine` (§7.1, §16 decisions 144, 150 and
//! 154): the start page reads whether this machine's data folder was copied
//! from another computer, or its hub refused it as a second computer or
//! removed it, and, for any of them, asks for a new machine ID. The routes
//! aren't in the API tokens' scope table, so only a session (or anyone,
//! with sign-in off) reaches them, and the request checks hold the change
//! to the page's own origin.

use std::sync::Arc;

use api::{ErrorCode, MachineDto, MachineStandingDto};
use app::machine::{NewIdError, Standing, TakeNewId};
use app::ports::config_unusable;
use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use domain::fleet::Hostname;

use crate::{AppState, refused, refused_detailed, refused_with};

/// The routes' paths.
pub(crate) const MACHINE_PATH: &str = "/api/v1/machine";
pub(crate) const NEW_ID_PATH: &str = "/api/v1/machine/new-id";

/// Where this machine stands, and what takes a new machine ID for a copied
/// data folder or a machine its hub refused or removed. Without one, as in
/// a test's daemon that never checked, the machine stands as usual and no
/// new ID can be taken. Who the machine is, which the route tells beside
/// its standing, is none until the composition gives it.
#[derive(Clone, Default)]
pub struct MachineRoute {
    take: Option<Arc<TakeNewId>>,
    identity: Option<Arc<MachineIdentity>>,
}

/// Who this machine is, as the route tells it (§16, decision 175): the
/// machine ID it runs under, its hostname when it is one a hub takes, and
/// its IANA time zone when it has one. A hub's dashboard shows them on its
/// own card.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MachineIdentity {
    pub machine_id: String,
    pub hostname: Option<Hostname>,
    pub zone: Option<String>,
}

impl MachineIdentity {
    /// Who this machine is, from its machine ID, the `hostname` its
    /// operating system tells, kept only when it passes the rule a pairing
    /// hostname does (decision 120, "Hostnames"), and its IANA zone.
    pub fn new(machine_id: String, hostname: &str, zone: Option<String>) -> Self {
        Self {
            machine_id,
            hostname: Hostname::parse(hostname).ok(),
            zone,
        }
    }
}

impl MachineRoute {
    pub fn new(take: Arc<TakeNewId>) -> Self {
        Self {
            take: Some(take),
            identity: None,
        }
    }

    /// The route, telling who this machine is.
    #[must_use]
    pub fn with_identity(self, identity: MachineIdentity) -> Self {
        Self {
            identity: Some(Arc::new(identity)),
            ..self
        }
    }

    fn standing(&self) -> Standing {
        self.take
            .as_ref()
            .map_or(Standing::Same, |take| take.standing())
    }
}

/// Where the machine of `route` stands, and who it is, as the routes answer.
/// A copied data folder tells whether it is a hub's, which takes no new ID
/// (decision 137).
async fn answer(route: &MachineRoute) -> Response {
    let standing = match route.standing() {
        Standing::Same => MachineStandingDto::Same,
        Standing::Copied => MachineStandingDto::Copied,
        Standing::NewIdTaken => MachineStandingDto::NewIdTaken,
        Standing::RefusedByHub => MachineStandingDto::RefusedByHub,
        Standing::RemovedByHub => MachineStandingDto::RemovedByHub,
        Standing::Unread => MachineStandingDto::Unread,
    };
    let hub = match (&route.take, standing) {
        (Some(take), MachineStandingDto::Copied) => match take.is_hub().await {
            Ok(hub) => hub,
            // The page then offers a new ID, whose request reads the key
            // files again and is refused if they still can't be read.
            Err(error) => {
                log::warn!("couldn't tell whether this data folder is a hub's: {error:?}");
                false
            }
        },
        _ => false,
    };
    let identity = route.identity.as_deref();
    let dto = MachineDto {
        standing,
        machine_id: identity.map(|identity| identity.machine_id.clone()),
        hostname: identity
            .and_then(|identity| identity.hostname.as_ref())
            .map(|hostname| hostname.as_str().to_owned()),
        zone: identity.and_then(|identity| identity.zone.clone()),
        hub,
    };
    (StatusCode::OK, Json(dto)).into_response()
}

/// `GET /api/v1/machine`: where this machine stands, and who it is.
pub(crate) async fn read(State(state): State<AppState>) -> Response {
    answer(&state.machine).await
}

/// `POST /api/v1/machine/new-id`: takes a new machine ID for a copied data
/// folder, or a machine its hub refused as a second computer or removed,
/// giving up its maintenance first, then answers as the read does. Any
/// other machine, or one that took a new ID already, keeps its ID.
pub(crate) async fn take_new_id(State(state): State<AppState>) -> Response {
    let Some(take) = &state.machine.take else {
        return refused(StatusCode::CONFLICT, ErrorCode::MachineNotCopied);
    };
    match take.take().await {
        Ok(id) => {
            log::warn!(
                "took the new machine ID {} for this computer, as its data folder was copied from another computer or its hub refused it as a second computer or removed it, and turned off its maintenance of every repository: restart Ladderback to start using it",
                id.as_uuid()
            );
            answer(&state.machine).await
        }
        Err(NewIdError::NotCopied) => refused(StatusCode::CONFLICT, ErrorCode::MachineNotCopied),
        // On a hub copied from another computer, only `hub-recover` records
        // this one (decision 137).
        Err(NewIdError::Hub) => refused(StatusCode::CONFLICT, ErrorCode::HubTakesNoNewId),
        // The configuration's refusal, `503` with its `config-*` code, as
        // every route that changes the configuration answers it.
        Err(NewIdError::Config(error)) => config_unusable(error, |code, args, detail| {
            refused_detailed(StatusCode::SERVICE_UNAVAILABLE, code, args, detail)
        }),
        // As turning maintenance off answers it: the operation that keeps
        // this machine maintaining a repository (I1).
        Err(NewIdError::Busy { running }) => refused_with(
            StatusCode::CONFLICT,
            ErrorCode::MaintenanceBusy,
            vec![(
                "operation",
                api::MsgArg::Text(running.as_uuid().hyphenated().to_string()),
            )],
        ),
        // The log's own words say what it couldn't read, as turning
        // maintenance off tells it.
        Err(NewIdError::Log(
            app::ports::StoreError::Unavailable { detail }
            | app::ports::StoreError::Corrupt { detail },
        )) => refused_detailed(
            StatusCode::SERVICE_UNAVAILABLE,
            ErrorCode::OperationFailed,
            Vec::new(),
            Some(detail),
        ),
        Err(NewIdError::Machine(error)) => {
            // The system's words stay in the daemon's log.
            log::warn!("no new machine ID was taken: {}", error.detail);
            refused(
                StatusCode::INTERNAL_SERVER_ERROR,
                ErrorCode::OperationFailed,
            )
        }
        Err(NewIdError::AgentKey(error)) => {
            // The key files' error stays in the daemon's log.
            log::warn!("no new agent key was made: {error:?}");
            refused(
                StatusCode::INTERNAL_SERVER_ERROR,
                ErrorCode::OperationFailed,
            )
        }
    }
}

#[cfg(test)]
mod tests;
