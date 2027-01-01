//! HTTP adapter (technical design §4.2). In M0 it serves the embedded web
//! UI; the REST API and the events WebSocket follow in M1b. Every request
//! passes the request checks of §10.1 first.

#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unimplemented,
    clippy::todo,
    clippy::unreachable
)]

mod api_tokens;
mod body_limit;
mod downloads;
mod dry_runs;
mod full_disk_access;
mod handed;
mod hub_pages;
mod listener;
mod machine;
mod machine_pairing;
mod maintenance;
mod plans;
mod precompressed;
mod profiles;
mod proposals;
mod proxy_auth;
#[cfg(unix)]
mod proxy_socket;
mod repositories;
mod request_checks;
mod response_headers;
mod restart;
mod restores;
mod routes;
mod serving;
mod sign_in;
mod sync;

use std::borrow::Cow;
#[cfg(debug_assertions)]
use std::path::{Component, Path};
use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::extract::State;
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, Uri, header};
use axum::middleware::{from_fn, from_fn_with_state};
use axum::response::{IntoResponse, Response};
use precompressed::Encoding;
#[cfg(not(debug_assertions))]
use rust_embed::RustEmbed;
// The release build embeds `crates/web/dist` through rust-embed (`ReleaseUi`);
// a debug build reads it from disk. Cargo can't make a dependency depend on
// `debug_assertions`, so a debug build references the crate only to quiet
// `cargo::unused_dependencies`, which would otherwise warn on every debug
// build. The lint stays on for every other dependency.
#[cfg(debug_assertions)]
use rust_embed as _;
use serde::Serialize;

pub use api_tokens::{status_shown, summary_shown, warning_shown};
pub use downloads::{DownloadRefusal, DownloadStart, Downloads, HandOff};
pub use dry_runs::{DryRuns, DryRunsError};
pub use full_disk_access::{FullDiskAccessRoute, SettingsOpener, SettingsUnopened};
pub use handed::{BuiltInTls, Handed, HandedIo, HandedListener, HandedPeer, handed};
pub use listener::{GatedListener, PeerAddr};
pub use machine::{MachineIdentity, MachineRoute};
pub use maintenance::{MaintenanceRefusal, MaintenanceRequest, MaintenanceStarted};
pub use plans::{Plans, PlansError};
pub use profiles::{Profiles, ProfilesError};
pub use proposals::{Approval, Proposals, ProposalsError};
pub use proxy_auth::{InvalidProxyAdminUser, ProxyAuth, ProxyPeer};
#[cfg(unix)]
pub use proxy_socket::{ProxySocket, ProxySocketListener, ProxySocketRefusal, proxied};
pub use repositories::{Repositories, RepositoriesError, SecretRefusal};
pub use request_checks::{
    Exposure, InvalidHostName, RequestChecks, StartupRefusal, proxied_hosts, startup_rule,
    validate_host_name,
};
pub use restart::{Restart, RestartAsker, Work, asked_by};
pub use restores::{RestoreRefusal, RestoreStart, Restores};
pub use serving::{ServedListener, serve_connections};
pub use sign_in::{COOKIE_NAME, CSRF_HEADER, SignIn};
pub use sync::SyncHub;

use app::ports::EventBus;
use async_trait::async_trait;
use domain::execution::Trigger;
use routes::catalog::{list_plans, list_repositories, read_status};
use routes::events::events;
use routes::operations::{
    cancel_operation, get_operation, get_operation_log, list_operations, recent_log, run_plan,
};
use routes::snapshots::{find_in_snapshots, list_snapshots, read_folder};

/// What the `/api/v1` routes run against (technical design §4.2): the
/// daemon's event bus, operations, catalog and repositories, wired by the
/// composition root.
#[derive(Clone)]
pub struct AppState {
    /// Where the daemon's live updates come from.
    pub events: Arc<dyn EventBus>,
    /// How a request starts an operation.
    pub operations: Arc<dyn Operations>,
    /// How a request reads the configuration's plans, repositories and
    /// snapshots.
    pub catalog: Arc<dyn Catalog>,
    /// How a request tests, connects and initializes a repository.
    pub repositories: Arc<dyn Repositories>,
    /// How a request reads, creates, changes and deletes a plan.
    pub plans: Arc<dyn Plans>,
    /// How a request previews a profile's import and exports a plan as one.
    pub profiles: Arc<dyn Profiles>,
    /// How a request previews and starts a restore (§10.4).
    pub restores: Arc<dyn Restores>,
    /// How a request proposes configuration changes, and reads and
    /// withdraws proposals (decision 89).
    pub proposals: Arc<dyn Proposals>,
    /// How a request dry-runs a draft plan, and reads and sets the dry-run
    /// allowlist (decision 89, point 13).
    pub dry_runs: Arc<dyn DryRuns>,
    /// How a request confirms a download and fetches it by its ticket
    /// (§10.4).
    pub downloads: Arc<dyn Downloads>,
    /// Whether sign-in is on, and the sessions it has started (§10.1).
    pub sign_in: SignIn,
    /// Who can reach the daemon at the address it listens on, which the
    /// session route tells the page (§10.1).
    pub exposure: Exposure,
    /// The build the daemon runs, which the session route tells a page that
    /// may see the pages (decision 90).
    pub build: api::BuildDto,
    /// Whether a restart is offered, and the one asked for (decision 94).
    pub restart: Restart,
    /// The available update the release check found, which the session
    /// route tells with the build (decision 107).
    pub updates: Arc<app::updates::UpdateNotice>,
    /// The newest lines of the daemon's own log, which the Log page reads
    /// (#618).
    pub recent_log: Arc<dyn app::ports::RecentLogStore>,
    /// Each run's own log, which an operation's page reads a page at a time
    /// (§9 `op_logs`; §16, decision 204).
    pub run_logs: Arc<dyn app::ports::RunLogStore>,
    /// What AI agents may do without a token, which holds a request
    /// `ladderback mcp` marks when sign-in is off (§10.5).
    pub without_token: Arc<app::without_token::WithoutToken>,
    /// What the Full Disk Access probe found, and what opens System
    /// Settings' pane for it: neither off macOS (§16, decision 115).
    pub full_disk_access: FullDiskAccessRoute,
    /// Where this machine stands, and what takes a new machine ID for a data
    /// folder copied from another computer (§7.1, §16 decision 144).
    pub machine: MachineRoute,
    /// What `/sync/` serves: the hub's handshake under `serve --hub`, and
    /// nothing otherwise (§16, decision 122).
    pub sync: SyncHub,
    /// Whether this machine is paired with a hub, and with which, which
    /// `GET /api/v1/pairing` and `pairing_state` read (components §4.6).
    pub pairing: Arc<app::pairing::PairingState>,
}

impl axum::extract::FromRef<AppState> for SignIn {
    fn from_ref(state: &AppState) -> Self {
        state.sign_in.clone()
    }
}

impl axum::extract::FromRef<AppState> for Arc<app::without_token::WithoutToken> {
    fn from_ref(state: &AppState) -> Self {
        Arc::clone(&state.without_token)
    }
}

impl axum::extract::FromRef<AppState> for Exposure {
    fn from_ref(state: &AppState) -> Self {
        state.exposure
    }
}

/// What a page that may see the pages is told of the daemon (#502): the
/// build it runs, and the update its release check found, when there is
/// one (decision 107). The address of the update's notes is built from its
/// version, never taken from the release feed's answer.
#[derive(Clone, Debug)]
pub(crate) struct Running {
    pub(crate) build: api::BuildDto,
    pub(crate) update: Option<api::AvailableUpdateDto>,
}

impl axum::extract::FromRef<AppState> for Running {
    fn from_ref(state: &AppState) -> Self {
        Self {
            build: state.build.clone(),
            update: state
                .updates
                .available()
                .map(|version| api::AvailableUpdateDto {
                    version: version.to_string(),
                    release_notes: version.release_notes(),
                }),
        }
    }
}

/// The operations the API asks of the daemon (technical design §4.2): the
/// M1b start-by-plan route, maintenance (its history groups, its previews
/// and its start), and E2's cancel and history.
///
/// A call is dropped when its client hangs up before the answer, so a start
/// writes the operation log, and takes a repository's slot (I7), on a task of
/// its own: an operation it began goes on without the client, and one it did
/// not begin has stored nothing.
#[async_trait]
pub trait Operations: Send + Sync {
    /// Starts a backup of the plan named in the request, started by
    /// `trigger` (by hand, or by an API token), returning the operation's
    /// ID.
    async fn start_backup(&self, plan: String, trigger: Trigger) -> Result<String, StartError>;
    /// Starts maintenance (forget, prune, check or adopt) on the repository
    /// named in the request, returning the operation's ID and whether it
    /// waits for its turn in the maintenance queue. A forget or an
    /// adoption that carries the `selection` its preview named runs only if
    /// it would act on that selection still. Refusals are typed: an unknown
    /// repository or kind, a busy repository (I7), a policy that would keep
    /// nothing, or a selection the repository no longer matches.
    async fn start_maintenance(
        &self,
        repository: String,
        request: MaintenanceRequest,
        selection: Option<String>,
    ) -> Result<MaintenanceStarted, MaintenanceRefusal>;

    /// What `request` would do to the repository, told before it starts: a
    /// read of the repository that takes no maintenance slot and writes
    /// nothing. A forget's and an adoption's preview names the selection a
    /// start can carry.
    async fn preview(
        &self,
        repository: String,
        request: MaintenanceRequest,
    ) -> Result<api::MaintenancePreviewDto, MaintenanceRefusal>;

    /// The repository's snapshots grouped by who owns them, read live like
    /// a snapshot listing: the history the maintenance runs act on.
    async fn groups(
        &self,
        repository: String,
    ) -> Result<api::SnapshotGroupsDto, MaintenanceRefusal>;

    /// The repository's stats as last read and kept (§16, decision 104): a
    /// read of the history, never of the repository.
    async fn stats(
        &self,
        repository: String,
    ) -> Result<api::RepositoryStatsDto, MaintenanceRefusal>;

    /// Reads the repository's stats now and keeps the reading: a read of the
    /// repository like the groups, which takes no maintenance slot, is
    /// refused for nothing that runs on it and writes nothing to the
    /// operation log.
    async fn read_stats(
        &self,
        repository: String,
    ) -> Result<api::StatsReadingDto, MaintenanceRefusal>;

    /// One page of the operation history, newest first, including running
    /// operations. `after` is the opaque `next` of the previous page;
    /// `plan` lists one plan's operations only; `window` bounds queued-at
    /// (since inclusive, until exclusive); the route validates `limit`
    /// against the shared 1..200 rule, and a bad or foreign cursor is
    /// `HistoryError::BadCursor`.
    async fn history(
        &self,
        plan: Option<String>,
        after: Option<String>,
        limit: Option<u64>,
        window: api::TimeWindow,
    ) -> Result<api::OperationsPageDto, HistoryError>;

    /// One operation's detail.
    async fn operation(&self, id: String) -> Result<api::OperationDetailDto, LookupError>;

    /// Cancels a running operation. Finished operations, unknown IDs and an
    /// operation `by` may not stop are typed refusals, not errors.
    async fn cancel(&self, id: String, by: Canceller) -> Result<(), CancelError>;
}

/// Who asks for a cancel: a request with a session (or any request, with
/// sign-in off), or an API token, which cancels backups only (§10.1,
/// decision 93).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Canceller {
    Session,
    ApiToken,
}

/// Why a request couldn't start an operation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StartError {
    /// No plan by that name is configured.
    UnknownPlan,
    /// The plan's repository has a secret that cannot be resolved, or a
    /// setting with a reference that is not valid: the refusal says which,
    /// as the repository routes and the snapshot listing tell it.
    SecretRefused(SecretRefusal),
    /// A plan may be there but cannot be started just now, because its
    /// configuration cannot be read or used: `code` is the `config-*` code
    /// a save of it is refused with, `args` the arguments it declares and
    /// `detail` the store's own words, as [`CatalogError::Unavailable`]
    /// carries them.
    Unavailable {
        code: api::ErrorCode,
        args: Vec<(&'static str, api::MsgArg)>,
        detail: Option<String>,
    },
    /// The plan's sources hold the data folder while it holds a secret key
    /// file that no glob can leave out, its path not being UTF-8 (§16,
    /// decision 120, "A copied data folder"): refused rather than back the
    /// keys up.
    KeyFilesNotLeftOut,
    /// A run of the plan is waiting for its turn already, and backs up the
    /// sources as they are when it starts: a plan never has two runs
    /// waiting (§16, decision 75, point 4), so nothing was queued.
    RunWaiting,
}

/// The catalog the API asks of the daemon (§4.2): the plans the operations
/// page can start, the repositories the snapshots page can show, and one
/// repository's snapshots, fetched live — nothing stores them.
#[async_trait]
pub trait Catalog: Send + Sync {
    /// The configured plans, in the order they were written.
    async fn plans(&self) -> Result<api::PlansDto, CatalogError>;

    /// The configured repositories, in the order of their aliases.
    async fn repositories(&self) -> Result<api::RepositoriesDto, CatalogError>;

    /// One repository's snapshots, newest first.
    async fn snapshots(&self, alias: String) -> Result<api::SnapshotsDto, SnapshotsError>;

    /// The page of the folder `folder` of the snapshot `snapshot`, in the
    /// repository `alias`, that starts at position `from` and holds at most
    /// `most` entries (§16, decision 102), read live.
    async fn folder(
        &self,
        alias: String,
        snapshot: domain::SnapshotId,
        folder: domain::browse::FolderPath,
        from: u64,
        most: u64,
    ) -> Result<api::FolderDto, FolderError>;

    /// The entries whose names match `pattern` in the newest snapshots of
    /// the repository `alias`, of `plan` alone when it names one, within
    /// `caps` (§16, decision 132), read live.
    async fn find(
        &self,
        alias: String,
        pattern: domain::find::NamePattern,
        plan: Option<domain::PlanId>,
        caps: domain::find::SearchCaps,
    ) -> Result<api::FindDto, SnapshotsError>;

    /// The status summary (§4.6), read now, with `full_disk_access`, what
    /// the Full Disk Access probe found, as its own.
    async fn status(
        &self,
        full_disk_access: api::FullDiskAccessStateDto,
    ) -> Result<api::StatusDto, CatalogError>;
}

/// Why a catalog request couldn't be answered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CatalogError {
    /// The configuration cannot be read or used, so nothing is known: `code`
    /// is the `config-*` code a save of it is refused with, `args` the
    /// arguments it declares (a mistake's file and line), and `detail` the
    /// store's own words (the setting and what is wrong with it), which
    /// never hold a value of the file (I4).
    Unavailable {
        code: api::ErrorCode,
        args: Vec<(&'static str, api::MsgArg)>,
        detail: Option<String>,
    },
}

/// Why a snapshot listing couldn't be answered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SnapshotsError {
    /// The configuration has no repository by that name.
    Unknown,
    /// The repository's secrets cannot be resolved, or a setting with a
    /// reference is not valid: the refusal says which.
    SecretRefused(SecretRefusal),
    /// No repository is at the location: it is a folder on this machine
    /// holding nothing of a repository (decision 53).
    RepositoryNotFound,
    /// No repository's config file was found at the location, and nothing
    /// tells whether it is empty or out of reach (#525). `detail` is the
    /// engine's own words, masked.
    RepositoryConfigNotFound { detail: String },
    /// The engine ran the read and failed in its own words, with no more
    /// specific code (`operation-failed`), as the maintenance routes tell
    /// such a failure. `detail` is those words, which the engine masked of
    /// every secret of the repository (I4).
    OperationFailed { detail: String },
    /// The snapshots cannot be read just now: the configuration cannot be
    /// read or used (its `config-*` code, arguments and the store's words,
    /// as [`CatalogError::Unavailable`] carries them), or the engine cannot
    /// be started (`engine-unavailable`, its words only in the log).
    Unavailable {
        code: api::ErrorCode,
        args: Vec<(&'static str, api::MsgArg)>,
        detail: Option<String>,
    },
    /// No turn came free, or the read didn't end, within the read timeout
    /// (`repository-read-timed-out`).
    TimedOut,
}

/// Why a folder of a snapshot couldn't be read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FolderError {
    /// Refused as a listing of the repository's snapshots would be: no
    /// repository by that name, a secret, or nothing to read it with.
    Repository(SnapshotsError),
    /// The repository holds no snapshot by that ID.
    SnapshotUnknown,
    /// The snapshot holds no folder at that path.
    FolderUnknown,
}

/// Why a history request couldn't be answered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HistoryError {
    /// `after` isn't an operation's ID, so it can name no place to continue
    /// from. The text as sent becomes the refusal's argument.
    BadCursor,
    /// The operation log could not be read.
    Unavailable,
}

/// Why an operation couldn't be read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LookupError {
    /// The log has no operation with this ID.
    Unknown,
}

/// Why an operation couldn't be canceled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CancelError {
    /// The log has no operation with this ID.
    Unknown,
    /// The operation has already ended, so there is nothing to stop.
    NotRunning,
    /// An API token asked, and the operation is not a backup: only a
    /// session may stop it.
    SessionOnly,
}

/// What the same route answers: the started operation's ID, unenveloped.
#[derive(Serialize)]
pub(crate) struct StartedOperation {
    pub(crate) operation: String,
}

/// A file of the built web UI.
#[derive(Clone, Debug)]
pub struct Asset {
    pub bytes: Cow<'static, [u8]>,
}

/// Where the web UI's files come from: the UI build, or a map in tests.
pub trait AssetSource: Send + Sync + 'static {
    /// `path` is relative to the UI root, without a leading slash.
    fn get(&self, path: &str) -> Option<Asset>;
}

/// The trunk build output of `crates/web`. A release build embeds it in the
/// binary; a debug build reads it as the daemon runs, from the
/// `crates/web/dist` of the checkout the crate was compiled in.
pub struct EmbeddedUi;

#[cfg(not(debug_assertions))]
#[derive(RustEmbed)]
#[folder = "../../web/dist"]
#[allow_missing = true]
struct ReleaseUi;

// A debug build doesn't use rust-embed's disk mode (#47). That mode takes the
// folder from CARGO_MANIFEST_DIR inside its derive macro, a read rustc doesn't
// record, and checks each file against the folder path as it was when the
// macro ran. A build cache that shares compiled crates between checkouts (mbx
// does) therefore keyed the crate on its sources alone and restored the copy
// another checkout had compiled, which looks for the UI in that checkout. And
// a crate compiled before `trunk build` has a folder path with `..` in it that
// no file matches, so its daemon answered 503 after the build. Here `env!`
// puts CARGO_MANIFEST_DIR in the crate's dep-info, so a cache keys the crate
// on its checkout's path, and nothing in the crate depends on whether the
// folder existed when it was compiled. A release build embeds the files, and a
// cache keys the crate on their contents.
#[cfg(debug_assertions)]
const UI_FOLDER: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../web/dist");

impl AssetSource for EmbeddedUi {
    #[cfg(not(debug_assertions))]
    fn get(&self, path: &str) -> Option<Asset> {
        ReleaseUi::get(path).map(|file| Asset { bytes: file.data })
    }

    #[cfg(debug_assertions)]
    fn get(&self, path: &str) -> Option<Asset> {
        read_ui_file(Path::new(UI_FOLDER), path)
    }
}

/// A file of the web UI as a debug build reads it: from `folder`, when it is
/// asked for. `None` when the UI isn't built, and for a `path` that is not a
/// plain relative file path.
#[cfg(debug_assertions)]
fn read_ui_file(folder: &Path, path: &str) -> Option<Asset> {
    // `serve` already refuses `..`, `%` and backslashes. This is the function
    // that touches the disk, so it doesn't rely on its caller to keep a lookup
    // inside the folder.
    if !Path::new(path)
        .components()
        .all(|part| matches!(part, Component::Normal(_)))
    {
        return None;
    }
    let bytes = std::fs::read(folder.join(path)).ok()?;
    Some(Asset {
        bytes: Cow::Owned(bytes),
    })
}

/// Routes for the web UI and the API: files by path, `index.html` for any
/// other extensionless path (the client-side router handles it), the
/// live-updates WebSocket under `/api/v1`, the operations routes — start,
/// history, one operation, cancel — the catalog routes the pages read: the
/// plans, the repositories, one repository's snapshots — the routes that
/// maintain a repository: its history by owner, a preview of each run and
/// the start of one — the routes that test, connect and initialize a
/// repository, the routes that read, create, change and delete a plan, the
/// session route that signs in and out, the route that signs out everywhere,
/// the sign-in settings' route, and the route that sets the admin password. A
/// request that fails `checks` never reaches a
/// route; with sign-in on, neither does an API request without a live
/// session, or a changed one without its CSRF token; and neither does one
/// whose body is over the limit of its class of route (§10.1). Every
/// response, a refusal included, carries the security headers. Serve it
/// with [`serve_connections`] through a [`GatedListener`]: with sign-in on,
/// a sign-in without its connection's address is refused.
pub fn router(assets: Arc<dyn AssetSource>, mut checks: RequestChecks, state: AppState) -> Router {
    let gate = sign_in::Gate {
        sign_in: state.sign_in.clone(),
        without_token: Arc::clone(&state.without_token),
        proxy_auth: checks.proxy_auth.take(),
    };
    let hub = state.sync.clone();
    let routes = Router::new()
        .route(
            sign_in::SESSION_PATH,
            axum::routing::get(sign_in::current)
                .post(sign_in::sign_in)
                .delete(sign_in::sign_out),
        )
        .route(
            sign_in::SESSIONS_PATH,
            axum::routing::delete(sign_in::sign_out_everywhere),
        )
        .route(
            sign_in::ADMIN_PASSWORD_PATH,
            axum::routing::post(sign_in::set_password),
        )
        .route(
            api_tokens::TOKENS_PATH,
            axum::routing::get(api_tokens::list).post(api_tokens::create),
        )
        .route(
            "/api/v1/tokens/{id}",
            axum::routing::delete(api_tokens::revoke),
        )
        .route(
            "/api/v1/tokens/{id}/permissions",
            axum::routing::put(api_tokens::change_permissions),
        )
        .route(
            api_tokens::PERMISSIONS_PATH,
            axum::routing::get(api_tokens::permissions),
        )
        // A session's only: the route table names no permission for it, so
        // neither a token nor an AI agent changes what AI agents may do
        // without a token (decision 127).
        .route(
            api_tokens::WITHOUT_TOKEN_PATH,
            axum::routing::get(api_tokens::without_token).put(api_tokens::change_without_token),
        )
        .route(
            sign_in::settings::SETTINGS_PATH,
            axum::routing::get(sign_in::settings::read).put(sign_in::settings::change),
        )
        .route(sign_in::EVENTS_PATH, axum::routing::get(events))
        .route(
            "/api/v1/operations",
            axum::routing::get(list_operations).post(run_plan),
        )
        .route("/api/v1/log", axum::routing::get(recent_log))
        .route(
            full_disk_access::FULL_DISK_ACCESS_PATH,
            axum::routing::get(full_disk_access::read),
        )
        .route(
            full_disk_access::CHECK_PATH,
            axum::routing::post(full_disk_access::check),
        )
        .route(
            full_disk_access::SETTINGS_PATH,
            axum::routing::post(full_disk_access::open_settings),
        )
        .route(machine::MACHINE_PATH, axum::routing::get(machine::read))
        .route(
            machine::NEW_ID_PATH,
            axum::routing::post(machine::take_new_id),
        )
        .route("/api/v1/operations/{id}", axum::routing::get(get_operation))
        .route(
            "/api/v1/operations/{id}/log",
            axum::routing::get(get_operation_log),
        )
        .route(
            "/api/v1/operations/{id}/cancel",
            axum::routing::post(cancel_operation),
        )
        .route(
            "/api/v1/plans",
            axum::routing::get(list_plans).post(plans::create),
        )
        .route("/api/v1/status", axum::routing::get(read_status))
        // Outside `/api/v1/plans/{id}`, so a plan whose ID is `dry-run`
        // stays reachable there.
        .route("/api/v1/dry-runs", axum::routing::post(dry_runs::dry_run))
        // A session's only: the scope table names no scope for it, so no
        // token, and so no proposal, sets the allowlist (decision 89).
        .route(
            "/api/v1/settings/dry-run-allowlist",
            axum::routing::get(dry_runs::allowlist).put(dry_runs::set_allowlist),
        )
        .route(
            "/api/v1/plans/{id}",
            axum::routing::get(plans::read)
                .put(plans::change)
                .delete(plans::delete),
        )
        .route(
            "/api/v1/plans/{id}/profile",
            axum::routing::get(profiles::export),
        )
        .route(
            "/api/v1/proposals",
            axum::routing::get(proposals::list).post(proposals::propose),
        )
        .route(
            "/api/v1/proposals/{id}",
            axum::routing::get(proposals::read),
        )
        .route(
            "/api/v1/proposals/{id}/withdraw",
            axum::routing::post(proposals::withdraw),
        )
        // A session's only: the scope table names none of these, so a
        // token is refused before it reaches them (decision 89, point 7).
        .route(
            "/api/v1/proposals/{id}/review",
            axum::routing::get(proposals::review),
        )
        .route(
            "/api/v1/proposals/{id}/forget-preview",
            axum::routing::post(proposals::forget_preview),
        )
        .route(
            "/api/v1/proposals/{id}/approve",
            axum::routing::post(proposals::approve),
        )
        .route(
            "/api/v1/proposals/{id}/reject",
            axum::routing::post(proposals::reject),
        )
        // `body_limit` bounds this body by its own class, over the 2 MiB
        // axum's JSON extractor would otherwise allow.
        .route(
            body_limit::PROFILE_PREVIEW_PATH,
            axum::routing::post(profiles::preview).layer(axum::extract::DefaultBodyLimit::max(
                usize::try_from(body_limit::PROFILE_BODY_LIMIT).unwrap_or(usize::MAX),
            )),
        )
        .route(
            "/api/v1/repositories",
            axum::routing::get(list_repositories).post(repositories::connect_repository),
        )
        // Underscore-prefixed, so no alias (a slug) can ever be one of them.
        .route(
            "/api/v1/repositories/_test",
            axum::routing::post(repositories::test_repository),
        )
        .route(
            "/api/v1/repositories/_init",
            axum::routing::post(repositories::init_repository),
        )
        .route(
            repositories::NOTES_PATH,
            axum::routing::get(repositories::notes),
        )
        .route(
            "/api/v1/repositories/{alias}/init",
            axum::routing::post(repositories::create_saved_repository),
        )
        .route(
            "/api/v1/repositories/{alias}/test",
            axum::routing::post(repositories::test_saved_repository),
        )
        .route(
            "/api/v1/repositories/{alias}/snapshots",
            axum::routing::get(list_snapshots),
        )
        .route(
            "/api/v1/repositories/{alias}/snapshots/{snapshot}/folder",
            axum::routing::get(read_folder),
        )
        .route(
            "/api/v1/repositories/{alias}/find",
            axum::routing::get(find_in_snapshots),
        )
        // For a session only: no API token scope opens either (§10.5).
        .route(
            "/api/v1/repositories/{alias}/snapshots/{snapshot}/restore",
            axum::routing::post(restores::start),
        )
        .route(
            "/api/v1/repositories/{alias}/snapshots/{snapshot}/restore/preview",
            axum::routing::post(restores::preview),
        )
        .route(
            "/api/v1/repositories/{alias}/snapshots/{snapshot}/download",
            axum::routing::post(downloads::start),
        )
        .route(
            "/api/v1/downloads/{ticket}",
            axum::routing::get(downloads::fetch),
        )
        .route(
            "/api/v1/repositories/{alias}/groups",
            axum::routing::get(maintenance::groups),
        )
        .route(
            "/api/v1/repositories/{alias}/stats",
            axum::routing::get(maintenance::stats).post(maintenance::read_stats),
        )
        .route(
            "/api/v1/repositories/{alias}/maintenance",
            axum::routing::post(maintenance::start),
        )
        .route(
            "/api/v1/repositories/{alias}/maintenance/preview",
            axum::routing::post(maintenance::preview),
        )
        .route(
            "/api/v1/repositories/{alias}/maintainer",
            axum::routing::put(repositories::change_maintainer),
        )
        .route(
            restart::RESTART_PATH,
            axum::routing::get(restart::read)
                .post(restart::ask)
                .delete(restart::cancel),
        );
    // The hub's own routes under `/api/v1/hub` are the page's, behind every
    // check the others are, and so are this machine's own pairing state and
    // its pairing from the page.
    let routes = machine_pairing::routes(hub_pages::routes(routes));
    let app = routes
        .with_state(state)
        .fallback(move |method: Method, uri: Uri, headers: HeaderMap| {
            serve_ui(Arc::clone(&assets), method, uri, headers)
        })
        .layer(from_fn(body_limit::enforce))
        .layer(from_fn_with_state(gate, sign_in::enforce))
        .layer(from_fn_with_state(checks, request_checks::enforce));
    // With it, they are the agents', behind a check of their own.
    let app = sync::in_front_of(app, &hub);
    outer_layers(app)
}

/// What wraps every route, the hub's included: a handler's panic answered
/// `500` rather than a dropped connection, inside the security headers on
/// every response, that answer's included.
fn outer_layers(app: Router) -> Router {
    app.layer(tower_http::catch_panic::CatchPanicLayer::custom(panicked))
        .layer(from_fn(response_headers::add))
}

/// The answer to a request whose handler panicked (§13.5): `500` with the
/// API's error envelope, and one ERROR line in the log. Neither shows what
/// the panic carried or anything of the request: a panic's message holds
/// whatever the code had in hand, a secret included (I4). The process's
/// panic hook runs before this: the daemon's (`panic_report::install` in
/// `src/main.rs`, #1384) writes one line with the place and the thread to
/// stderr, never the message.
fn panicked(_payload: Box<dyn std::any::Any + Send + 'static>) -> Response {
    log::error!("a request's handler panicked; it was answered 500 internal-error");
    refused(
        StatusCode::INTERNAL_SERVER_ERROR,
        api::ErrorCode::InternalError,
    )
}

/// The most one message from an events client may hold. The UI sends pings,
/// which a control frame keeps to 125 bytes, and the library's default of
/// 64 MiB would let a client make the daemon buffer that much.
const EVENTS_CLIENT_MAX_MESSAGE: usize = 1024;

/// How often an events stream opened with a session, an API token or, with
/// sign-in off, as an AI agent's asks whether it may go on: a session that
/// has ended (signed out, unused too long, or the admin password set anew),
/// a token revoked or one that no longer has Backups, or AI agents without a
/// token no longer allowed Backups, stops its stream within this long.
const SESSION_RECHECK: std::time::Duration = std::time::Duration::from_secs(5);

/// Whether this machine is paired with a hub, and with which, as its pin
/// says (components §4.6). A pin that can't be read is `unknown`, told in
/// the daemon's log; the error names the key file, never its text (I4).
pub(crate) async fn read_pairing(State(state): State<AppState>) -> Response {
    match state.pairing.read().await {
        Ok(answer) => (StatusCode::OK, axum::Json(answer)).into_response(),
        Err(error) => {
            log::error!("could not read this machine's pin of its hub: {error:?}");
            unavailable(api::ErrorCode::Unknown, Vec::new(), None)
        }
    }
}

/// The line number an operation's log query names in `before`, whose page
/// is the one below it: none without one, and a cursor that isn't one line
/// number, or a second `before`, refused as an invalid cursor naming the
/// first.
pub(crate) fn run_log_before(query: Vec<(String, String)>) -> Result<Option<u64>, Box<Response>> {
    let mut cursors = query
        .into_iter()
        .filter_map(|(name, cursor)| (name == "before").then_some(cursor));
    let Some(cursor) = cursors.next() else {
        return Ok(None);
    };
    match (cursor.parse::<u64>(), cursors.next()) {
        (Ok(before), None) => Ok(Some(before)),
        _ => Err(Box::new(refused_with(
            StatusCode::BAD_REQUEST,
            api::ErrorCode::InvalidCursor,
            vec![("cursor", api::MsgArg::Text(cursor))],
        ))),
    }
}

/// What the daemon can't answer just now, as the configuration or the engine
/// stands: 503 with the code, its arguments and the store's words. A
/// configuration is refused as a save of it is, wherever it is read.
fn unavailable(
    code: api::ErrorCode,
    args: Vec<(&'static str, api::MsgArg)>,
    detail: Option<String>,
) -> Response {
    refused_detailed(StatusCode::SERVICE_UNAVAILABLE, code, args, detail)
}

/// The refusal of a query parameter: 400 `invalid-arguments`, naming the
/// parameter and what is wrong with it, never the value given.
fn invalid_argument(field: &'static str, problem: api::ArgumentProblem) -> Response {
    refused_with(
        StatusCode::BAD_REQUEST,
        api::ErrorCode::InvalidArguments,
        vec![
            ("field", api::MsgArg::Text(field.to_owned())),
            ("problem", api::MsgArg::Text(problem.as_str().to_owned())),
        ],
    )
}

/// No repository at the repository's location, a configuration to correct
/// rather than a daemon that is unavailable: 404, as `repository-not-found`
/// for an empty folder, or as `repository-config-not-found` with the
/// engine's masked words, `detail`, when no config file was found (#525).
fn no_repository(detail: Option<String>) -> Response {
    let code = match detail {
        None => api::ErrorCode::RepositoryNotFound,
        Some(_) => api::ErrorCode::RepositoryConfigNotFound,
    };
    refused_detailed(StatusCode::NOT_FOUND, code, Vec::new(), detail)
}

/// The refusal of a read of a repository that ran out of time: no turn came
/// free, or the worker didn't answer, within the read timeout.
fn read_timed_out() -> Response {
    refused_with(
        StatusCode::GATEWAY_TIMEOUT,
        api::ErrorCode::RepositoryReadTimedOut,
        Vec::new(),
    )
}

/// The refusal of a snapshot the repository doesn't hold, naming it as the
/// request did.
fn snapshot_unknown(snapshot: String) -> Response {
    refused_with(
        StatusCode::NOT_FOUND,
        api::ErrorCode::SnapshotUnknown,
        vec![("snapshot", api::MsgArg::Text(snapshot))],
    )
}

/// The refusal of a folder the snapshot doesn't hold, naming it as the
/// request did.
fn folder_unknown(path: String) -> Response {
    refused_with(
        StatusCode::NOT_FOUND,
        api::ErrorCode::FolderUnknown,
        vec![("path", api::MsgArg::Text(path))],
    )
}

/// A typed refusal (§10.1) with `status`.
fn refused(status: StatusCode, code: api::ErrorCode) -> Response {
    refused_with(status, code, Vec::new())
}

/// A typed refusal carrying the arguments its code declares, named as
/// [`ErrorCode::args`](api::ErrorCode::args) names them.
fn refused_with(
    status: StatusCode,
    code: api::ErrorCode,
    args: Vec<(&'static str, api::MsgArg)>,
) -> Response {
    refused_detailed(status, code, args, None)
}

/// A typed refusal that also carries the sender's own words, when it has
/// some: the engine's message, which the UI shows as it came.
fn refused_detailed(
    status: StatusCode,
    code: api::ErrorCode,
    args: Vec<(&'static str, api::MsgArg)>,
    detail: Option<String>,
) -> Response {
    (status, axum::Json(api::ErrorDto::new(code, args, detail))).into_response()
}

/// [`serve`] in a debug build, whose UI files are read from disk as each is
/// asked for (`read_ui_file`): on Tokio's blocking pool, so a slow read
/// doesn't stop the runtime's other tasks (#1147). A task that fails there is
/// a panic of `serve`'s (the runtime cancels a blocking task only as it shuts
/// down, when nobody reads the answer), answered as a handler's panic is.
#[cfg(debug_assertions)]
async fn serve_ui(
    assets: Arc<dyn AssetSource>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
) -> Response {
    tokio::task::spawn_blocking(move || serve(assets.as_ref(), &method, &uri, &headers))
        .await
        .unwrap_or_else(|_| panicked(Box::new(())))
}

/// [`serve`] in a release build, whose UI files are in memory: in place.
#[cfg(not(debug_assertions))]
async fn serve_ui(
    assets: Arc<dyn AssetSource>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
) -> Response {
    serve(assets.as_ref(), &method, &uri, &headers)
}

/// The router's fallback: the UI's files, and its page for every client-side
/// route, each as the copy the request's `headers` accept when the build kept
/// one. A path whose first segment is the API's is never the UI's, so one no
/// route serves is `route-unknown` (404) whatever its method: a program that
/// asks for a route this daemon lacks gets an error it can read, never the
/// page as a success (#1063).
fn serve(assets: &dyn AssetSource, method: &Method, uri: &Uri, headers: &HeaderMap) -> Response {
    let path = uri.path().trim_start_matches('/');
    let first = path.split_once('/').map_or(path, |(first, _)| first);
    if first == API_SEGMENT {
        // An answer of the API is never stored, as the response headers make
        // every one under `/api/`; this one also answers `/api` and `//api/…`.
        let mut response = refused(StatusCode::NOT_FOUND, api::ErrorCode::RouteUnknown);
        response
            .headers_mut()
            .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
        return response;
    }
    if method != Method::GET && method != Method::HEAD {
        return (
            StatusCode::METHOD_NOT_ALLOWED,
            [(header::ALLOW, HeaderValue::from_static("GET, HEAD"))],
        )
            .into_response();
    }
    // UI file names are plain: no parent segments, escapes or backslashes.
    // Refusing these keeps every lookup inside the UI folder whatever the
    // asset source does with a path.
    if path.split('/').any(|segment| segment == "..") || path.contains(['%', '\\']) {
        return StatusCode::NOT_FOUND.into_response();
    }
    if !path.is_empty()
        && let Some(asset) = assets.get(path)
    {
        return file(assets, path, asset, headers);
    }
    // A missing UI file is a 404; any other path is a client-side route, and
    // routes can contain dots (hostnames such as `nas.example.com`).
    let is_file_request = path
        .rsplit_once('.')
        .is_some_and(|(_, extension)| UI_FILE_EXTENSIONS.contains(&extension));
    if is_file_request {
        return StatusCode::NOT_FOUND.into_response();
    }
    match assets.get(INDEX) {
        Some(index) => file(assets, INDEX, index, headers),
        None => (
            StatusCode::SERVICE_UNAVAILABLE,
            "This build of Ladderback has no web UI. Build crates/web with trunk, then rebuild Ladderback.",
        )
            .into_response(),
    }
}

const INDEX: &str = "index.html";

/// The first path segment the API keeps for itself.
const API_SEGMENT: &str = "api";

/// The kinds of file a trunk build of the UI contains.
const UI_FILE_EXTENSIONS: &[&str] = &[
    "css",
    "html",
    "ico",
    "js",
    "json",
    "map",
    "png",
    "svg",
    "txt",
    "wasm",
    "webmanifest",
    "woff2",
];

/// The answer for the UI's file at `path`, whose bytes are `asset`: the copy
/// of it the request's `accepts` prefers, when the build kept one, or the
/// file itself, each with its own length. Every other header is the file's:
/// its type, its caching and, for the page, the policy that names its script
/// by the hash of the page itself.
fn file(assets: &dyn AssetSource, path: &str, asset: Asset, accepts: &HeaderMap) -> Response {
    let content_type = if path == INDEX {
        HeaderValue::from_static("text/html; charset=utf-8")
    } else {
        // A MIME type is always valid header text; a file served with the
        // generic type is the worst a failure here can cause.
        HeaderValue::from_str(
            mime_guess::from_path(path)
                .first_or_octet_stream()
                .essence_str(),
        )
        .unwrap_or_else(|_| HeaderValue::from_static("application/octet-stream"))
    };
    // A file whose name carries its content hash gets a new name when it
    // changes, so it can be cached for good; any other, index.html included,
    // must be revalidated, or a new release hides behind the cached copy.
    let cache_control = HeaderValue::from_static(if carries_content_hash(path) {
        "public, max-age=31536000, immutable"
    } else {
        "no-cache"
    });
    // The entry page starts the application with a script of its own, so its
    // policy names that script by its hash (§10.1).
    let policy = (path == INDEX).then(|| response_headers::page_policy(&asset.bytes));
    let chosen = negotiate(assets, path, asset, accepts);
    let mut response = (
        [
            (header::CONTENT_TYPE, content_type),
            (header::CACHE_CONTROL, cache_control),
            (
                header::CONTENT_LENGTH,
                HeaderValue::from(chosen.bytes.len()),
            ),
        ],
        Body::from(chosen.bytes),
    )
        .into_response();
    let headers = response.headers_mut();
    if let Some(encoding) = chosen.encoding {
        headers.insert(
            header::CONTENT_ENCODING,
            HeaderValue::from_static(encoding.token()),
        );
    }
    // A file the build kept a copy of answers each request by its
    // Accept-Encoding, so a cache keeps one answer per value of it, whichever
    // this one is: a cache that kept the Brotli copy as the file would hand
    // it to a client that can't read it.
    if chosen.has_copies {
        headers.insert(header::VARY, HeaderValue::from_static("accept-encoding"));
    }
    if let Some(policy) = policy {
        headers.insert(header::CONTENT_SECURITY_POLICY, policy);
    }
    response
}

/// What a request gets of a UI file: its bytes, and their coding.
struct Chosen {
    bytes: Cow<'static, [u8]>,
    /// `None` for the file itself.
    encoding: Option<Encoding>,
    /// Whether the build kept any copy of the file, the one sent or not.
    has_copies: bool,
}

/// The copy of the file at `path` the request's `accepts` prefers, when the
/// build kept one, and the file's own `asset` otherwise.
fn negotiate(assets: &dyn AssetSource, path: &str, asset: Asset, accepts: &HeaderMap) -> Chosen {
    let copy = |encoding: Encoding| assets.get(&format!("{path}{}", encoding.suffix()));
    let preferred = precompressed::preferred(accepts);
    for encoding in preferred.into_iter().flatten() {
        if let Some(copy) = copy(encoding) {
            return Chosen {
                bytes: copy.bytes,
                encoding: Some(encoding),
                has_copies: true,
            };
        }
    }
    let has_copies = [Encoding::Brotli, Encoding::Gzip]
        .into_iter()
        .filter(|encoding| !preferred.contains(&Some(*encoding)))
        .any(|encoding| copy(encoding).is_some());
    Chosen {
        bytes: asset.bytes,
        encoding: None,
        has_copies,
    }
}

/// Whether `path` names a file by its content, as `trunk build` names each
/// file it hashes: `<stem>-<hash>.<extension>`, or `<stem>-<hash>_bg.wasm`
/// for the module. The hash is 64 bits in lowercase hex: 16 digits, or fewer
/// for the script and the module, whose hash Trunk doesn't pad. Asking for at
/// least 8 keeps a name such as `icon-192.png` out; a hash under 8 digits
/// comes once in 2^36 builds and costs only revalidation.
fn carries_content_hash(path: &str) -> bool {
    let Some((_, tail)) = path.rsplit_once('-') else {
        return false;
    };
    let digits = tail
        .bytes()
        .take_while(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
        .count();
    (8..=16).contains(&digits) && matches!(tail.as_bytes().get(digits), Some(b'.' | b'_'))
}

#[cfg(test)]
mod tests;
