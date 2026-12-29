//! The hub's terminal commands (§16, decision 121, "From a terminal"):
//! `pairing-token` on the hub, and `pair` and `hub-status` on the agent.

use std::io;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

use api::MsgArg;
use app::hub_tls::{HubTlsKey, TlsKeyRefusal};
use app::leases::MaintenanceLeases;
use app::ownership::RepositoryOwners;
use app::pairing::{
    AgentPairing, AgentPairingError, AskedName, ConnectFailure, ConnectToHub, Connected, Followed,
    HelloName, HubModeRefused, HubPairing, HubPairingError, HubStart, NamedForApproval,
    NotAHostname, PairFailure, PairFromPage, PairWithHub, PairingAs, Refusal, Unconnected,
    Unpaired, forked_after, hello_name, hostname_or_own, may_pair,
};
use app::ports::{
    AgentRegistry as _, ConfigStore, DeletionGuard, EventBus, Identity as _, IdentityError,
    Signing as _, StoreError, ThisMachine as _,
};
use app::sync::{LiveProgress, ReadPlans, RecordReports, SyncWithHub};
use domain::execution::data_folder::DATABASE_FILE;
use domain::fleet::{
    AgentStatus, Approval, ApprovalRefused, Fingerprint, Hostname, HubAddress, HubPin, HubRoute,
    HubScheme, KeyFile, MachineZone, PairingToken, RouteRefused, RouteSession, TokenId, TokenTls,
    is_loopback,
};
use domain::{SignedDuration, Timestamp};
use futures::StreamExt as _;
use l10n::{Localizer, MessageId, PosixEnv, msg};
use platform::data_dir_lock::{DataDirLock, LockError};
use platform::identity::FileIdentity;
use platform::kit_views::FileKitViews;
use platform::random::OsRandom;
use platform::{SystemClock, dirs, terminal};
use signing_adapter::AwsLcSigning;
use store::{OpenError, SqliteStore};
use tls_adapter::{RcgenTlsKeys, WebSocketHubConnector};

use crate::composition::{Refused, startup, upgrade};
use crate::confirm::{Question, confirmed};
use crate::output::{escaped, refusal_line, to_stderr, to_stdout};
use crate::{finish, say, text};

mod old_hub_gone;
mod recover;
mod recovery_kit;

pub(crate) use old_hub_gone::old_hub_gone;
pub(crate) use recover::{KitGiven, hub_recover};
pub(crate) use recovery_kit::recovery_kit;

/// The most bytes a pasted token's line may have: a token is at most a few
/// hundred characters, and a paste may carry spaces and quotes around it.
const PASTE_MAX_BYTES: usize = 2048;

/// What `pairing-token` was asked to do.
pub(crate) enum TokenAsk {
    Make {
        address: String,
        ttl_minutes: Option<i64>,
        /// The `https://` address is a proxy's, whose certificate a
        /// certificate authority signed, rather than the hub's own.
        certificate_authority: bool,
    },
    List,
    Revoke(String),
    /// List the machines waiting for approval.
    Pending,
    /// Approve the machine with this hostname, once the person confirms or
    /// gave `--yes`.
    Approve {
        hostname: String,
        yes: bool,
    },
    /// Forget the computer the hub took under the machine with this
    /// hostname, so the next one to connect as it is taken (decision 150).
    ForgetComputer(String),
}

/// The hub's registry of maintenance owners over `store`. `standing` is
/// where the machine stands: a hub on another computer than its data
/// folder records is in recovery mode until the recovery handover
/// (decision 137). While `hold` runs, it refuses every claim (decision
/// 185); a command that grants nothing passes none. The daemon gives the
/// same registry to its pairing and to its own maintenance, which claims
/// there, so they share one start window (decision 207). `named` is the
/// machine the hub runs as and its hostname, when known, so a claim its own
/// lease refuses names the hub (decision 210).
pub(crate) fn hub_owners(
    store: &Arc<SqliteStore>,
    standing: app::machine::Standing,
    hold: Option<Arc<app::recovery_hold::CountedHold>>,
    named: Option<(domain::AgentId, Hostname)>,
) -> Arc<RepositoryOwners> {
    let owners = RepositoryOwners::new(
        Arc::<SqliteStore>::clone(store),
        Arc::<SqliteStore>::clone(store),
        Arc::new(SystemClock),
        Arc::<SqliteStore>::clone(store),
    )
    .on_another_machine(standing == app::machine::Standing::Copied);
    let owners = match named {
        Some((hub, hostname)) => owners.named(hub, hostname),
        None => owners,
    };
    Arc::new(match hold {
        Some(hold) => owners.with_hold(hold),
        None => owners,
    })
}

/// The hub's pairing over `store` and the key files in `data_dir`, taking
/// its approved agents' reports into `store` (§7.2) and deciding their
/// claims by `owners` ([`hub_owners`]).
pub(crate) fn hub_pairing(
    data_dir: &Path,
    store: Arc<SqliteStore>,
    owners: Arc<RepositoryOwners>,
) -> HubPairing {
    HubPairing::new(
        store.clone(),
        Arc::new(FileIdentity::in_data_dir(data_dir)),
        Arc::new(AwsLcSigning),
        Arc::new(OsRandom),
        Arc::new(SystemClock),
        build_info::SHOWN.as_str().to_owned(),
    )
    .with_inbox(store)
    .with_owners(owners)
    .with_kit_views(Arc::new(FileKitViews::in_data_dir(data_dir)))
}

/// The refusal line of a start as a hub on this machine, whose data folder
/// is `data_dir`, while it is paired with a hub, or can't read whether it
/// is; `None` when it may serve as one. A hub reports to no other hub, so
/// a machine leaves its hub with `ladderback unpair` first (I10; decisions
/// 169 and 207).
pub(crate) fn paired_hub_refusal(
    localizer: &Localizer,
    runtime: &tokio::runtime::Runtime,
    data_dir: &Path,
) -> Option<String> {
    let identity = FileIdentity::in_data_dir(data_dir);
    let detail = match runtime.block_on(app::pairing::hub_mode_allowed(&identity)) {
        Ok(()) => return None,
        Err(HubModeRefused::Paired) => None,
        Err(HubModeRefused::Unreadable(error)) => Some(format!("{error:?}")),
    };
    match &detail {
        None => log::error!("this machine didn't start as a hub: it is paired with a hub (I10)"),
        Some(detail) => log::error!(
            "this machine didn't start as a hub: its hub pin couldn't be read ({detail}) (I10)"
        ),
    }
    Some(refusal_line(
        localizer,
        api::ErrorCode::HubPairedWithAHub,
        &[],
        detail.as_deref(),
    ))
}

/// Whether this machine, whose data folder is `data_dir` and database
/// `store`, serves as a hub as `ladderback pair` runs, so it pairs with no
/// hub (I10): its `config.toml` at `config_file` turns hub mode on, or a
/// machine is paired with it, which keeps hub mode on (decision 167). A
/// registry that can't be read counts as paired when the hub key shows
/// this machine was a hub, as [`hub_mode_kept_on`] counts it. A
/// `config.toml` that is there and can't be used is the error: whether it
/// turns hub mode on is unknown, so the pairing doesn't go ahead.
#[expect(
    clippy::result_large_err,
    reason = "the configuration adapter's own error, met once per pairing and turned into its message by config_refused"
)]
async fn serves_as_hub(
    store: &SqliteStore,
    data_dir: &Path,
    config_file: Option<&Path>,
) -> Result<bool, app::ports::ConfigError> {
    if let Some(file) = config_file
        && crate::check_keyring::read_config(file)?.serve().hub
    {
        return Ok(true);
    }
    Ok(match store.agents().await {
        Ok(records) => domain::fleet::decide_hub_mode_off(&records, Timestamp::now()).is_err(),
        Err(_) => data_dir.join(KeyFile::HubKey.file_name()).exists(),
    })
}

/// Whether a machine is paired with this one by the database in `data_dir`
/// as it stands: read alone, never made or migrated, since `pair` looks
/// before the person confirms (#2219). One that can't be read yet says no
/// here, and [`serves_as_hub`] decides once `pair` opens it.
async fn known_to_serve_machines(data_dir: &Path) -> bool {
    let Ok(store) = SqliteStore::open_read_only(&data_dir.join(DATABASE_FILE)).await else {
        return false;
    };
    let records = store.agents().await;
    store.close().await;
    records.is_ok_and(|records| {
        domain::fleet::decide_hub_mode_off(&records, Timestamp::now()).is_err()
    })
}

/// Whether hub mode, turned off by config.toml or `--hub=false`, stays on
/// (§16, decision 167), saying why on stderr and in the log when it does or
/// when the paired machines can't be read. It stays on while a machine is
/// paired, naming each, so none loses its hub. A registry that can't be read
/// keeps it on only when the hub key in `data_dir` shows this machine was a
/// hub; a machine that never was stays one that isn't.
pub(crate) fn hub_mode_kept_on(
    localizer: &Localizer,
    runtime: &tokio::runtime::Runtime,
    store: &SqliteStore,
    data_dir: Option<&Path>,
) -> io::Result<bool> {
    let records = match runtime.block_on(store.agents()) {
        Ok(records) => records,
        Err(error) => {
            let was_a_hub =
                data_dir.is_some_and(|dir| dir.join(KeyFile::HubKey.file_name()).exists());
            let (message, words) = if was_a_hub {
                (msg::CLI_WARN_HUB_MODE_UNREAD_KEPT_ON, "stays on")
            } else {
                (msg::CLI_WARN_HUB_MODE_UNREAD_OFF, "is off")
            };
            log::warn!(
                "hub mode {words}: the machines paired with this hub couldn't be read ({error})"
            );
            say(localizer, message, &[("detail", text(&error))])?;
            return Ok(was_a_hub);
        }
    };
    let Err(kept) = domain::fleet::decide_hub_mode_off(&records, Timestamp::now()) else {
        return Ok(false);
    };
    log::warn!(
        "hub mode stays on: {} machine(s) are paired with this hub",
        kept.paired.len()
    );
    say(
        localizer,
        msg::CLI_WARN_HUB_MODE_KEPT_ON,
        &[(
            "count",
            MsgArg::Count(u64::try_from(kept.paired.len()).unwrap_or(u64::MAX)),
        )],
    )?;
    for hostname in &kept.paired {
        say(
            localizer,
            msg::CLI_WARN_HUB_MODE_PAIRED_MACHINE,
            &[("hostname", text(hostname.as_str()))],
        )?;
    }
    Ok(true)
}

/// The hub's TLS key in `data_dir`, from which its built-in TLS serves a
/// certificate (§16, decision 120, "The hub key").
pub(crate) fn hub_tls_key(data_dir: &Path) -> HubTlsKey {
    HubTlsKey::new(
        Arc::new(FileIdentity::in_data_dir(data_dir)),
        Arc::new(RcgenTlsKeys),
    )
}

/// Why the hub's TLS key can't serve and how to fix it, for the daemon's
/// log, which is in English (decision 120, "The hub key"). It names the
/// key file and none of the key (I4).
pub(crate) fn tls_key_unserved(refusal: &TlsKeyRefusal) -> String {
    let file = domain::fleet::KeyFile::HubTlsKey;
    match refusal {
        TlsKeyRefusal::Missing => format!(
            "its key file `{file}` in the data folder is missing; restore it from your backup of the data folder, then restart the hub"
        ),
        TlsKeyRefusal::AnotherKey => format!(
            "its key file `{file}` in the data folder holds another key than the one this hub made; restore it from your backup of the data folder, then restart the hub"
        ),
        TlsKeyRefusal::NotAKey | TlsKeyRefusal::Identity(IdentityError::Damaged { .. }) => {
            format!(
                "its key file `{file}` in the data folder holds no key the hub can serve; restore it from your backup of the data folder, then restart the hub"
            )
        }
        TlsKeyRefusal::Identity(IdentityError::Exposed { file, mode }) => format!(
            "its key file `{file}` can be read or changed by other users (mode {mode:04o}); make it its owner's only, as `chmod 600` does, then restart the hub"
        ),
        other => format!("{other:?}; fix what this names, then restart the hub"),
    }
}

/// The hub's keys at its start: made on a first start and read after that,
/// so a key file the hub can't read stops the start here, not at the first
/// machine or token that asks (decision 120, "The key's life"). The hub
/// key's fingerprint is logged, the one every machine pins; a key file
/// gone while machines are registered is logged as the reason `/sync/v1`
/// refuses every machine, and the hub runs without it ("The hub key").
pub(crate) async fn keys_at_start(pairing: &HubPairing) -> Result<(), HubPairingError> {
    match pairing.start().await? {
        HubStart::Keys(keys) => log::info!("the hub's key {}", Fingerprint::of_key(keys.key())),
        HubStart::Unserved(file) => log::error!("{}", keys_unserved(file)),
    }
    Ok(())
}

/// Why the hub serves no machine with its key file gone, and how to fix it,
/// for the daemon's log, which is in English. It names the key file and
/// none of the key (I4).
fn keys_unserved(file: domain::fleet::KeyFile) -> String {
    format!(
        "the hub's key file `{file}` in the data folder is missing while machines are registered, so the hub made no new key and refuses every machine at {} until the file is restored; restore it from your backup of the data folder, then restart the hub. This machine's own backups go on",
        api::sync::PATH
    )
}

/// Says why the hub's keys stopped its start, and the exit status of that.
pub(crate) fn start_refused(
    localizer: &Localizer,
    error: &HubPairingError,
) -> io::Result<ExitCode> {
    let (id, args) = start_refusal(error);
    say(localizer, id, &args)?;
    Ok(ExitCode::FAILURE)
}

/// The message that says why `error` stopped the hub's start, and its
/// arguments. A text that came from the system is [`escaped`], and none
/// carries a key (I4).
fn start_refusal(error: &HubPairingError) -> (MessageId, Vec<(&'static str, MsgArg)>) {
    match error {
        HubPairingError::Identity(identity @ IdentityError::Exposed { .. }) => (
            msg::CLI_KEY_FILE_EXPOSED,
            exposed(identity).unwrap_or_default(),
        ),
        HubPairingError::Identity(IdentityError::Damaged { file }) => {
            (msg::CLI_HUB_KEY_FILE_DAMAGED, vec![("file", text(file))])
        }
        HubPairingError::Identity(IdentityError::Unavailable { file, detail }) => (
            msg::CLI_HUB_KEY_FILE_UNAVAILABLE,
            vec![("file", text(file)), ("detail", text(escaped(detail)))],
        ),
        HubPairingError::Registry(
            StoreError::Unavailable { detail } | StoreError::Corrupt { detail },
        ) => (
            msg::CLI_HUB_REGISTRY_FAILED,
            vec![("detail", text(escaped(detail)))],
        ),
        other => (
            msg::CLI_HUB_KEYS_FAILED,
            vec![("detail", text(format!("{other:?}")))],
        ),
    }
}

fn runtime(localizer: &Localizer) -> io::Result<Result<tokio::runtime::Runtime, ExitCode>> {
    match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => Ok(Ok(runtime)),
        Err(error) => {
            say(
                localizer,
                msg::CLI_CANNOT_START_RUNTIME,
                &[("detail", text(error))],
            )?;
            Ok(Err(ExitCode::FAILURE))
        }
    }
}

/// `ladderback pairing-token`: makes one token, lists the unused ones, or
/// revokes one. It writes the hub's store from its own process, so it runs
/// while the daemon is stopped (§9: one process per data folder), and it
/// never waits for the pairing.
pub(crate) fn pairing_token(ask: TokenAsk) -> ExitCode {
    let localizer = Localizer::new(&PosixEnv::from_process().preferences());
    finish(&localizer, run_pairing_token(&localizer, ask))
}

fn run_pairing_token(localizer: &Localizer, ask: TokenAsk) -> io::Result<ExitCode> {
    let Some(data_dir) = dirs::data_dir() else {
        say(localizer, msg::CLI_NO_DATA_DIR, &[])?;
        return Ok(ExitCode::FAILURE);
    };
    let runtime = match runtime(localizer)? {
        Ok(runtime) => runtime,
        Err(code) => return Ok(code),
    };
    runtime.block_on(on_the_hub(localizer, &data_dir, ask))
}

async fn on_the_hub(localizer: &Localizer, data_dir: &Path, ask: TokenAsk) -> io::Result<ExitCode> {
    if let Err(error) = std::fs::create_dir_all(data_dir) {
        return refused(localizer, &error.to_string());
    }
    let lock = match DataDirLock::acquire(data_dir) {
        Ok(lock) => lock,
        Err(LockError::InUse { .. }) => {
            say(
                localizer,
                daemon_running(&ask),
                &[("path", text(data_dir.display()))],
            )?;
            return Ok(ExitCode::FAILURE);
        }
        Err(LockError::Unavailable { detail }) => return refused(localizer, &detail),
    };
    match upgrade::under(&lock, data_dir).await {
        Ok(copy) => upgrade::tell(localizer, copy.as_ref())?,
        Err(refusal) => return said_refusal(localizer, &refusal),
    }
    let database = data_dir.join(DATABASE_FILE);
    let store = match SqliteStore::open(&database).await {
        Ok(store) => Arc::new(store),
        Err(error) => return log_refused(localizer, &database, &error),
    };
    // The command reports no machine's leases, so it reads no standing,
    // and grants nothing and shows no hold, so it reads none.
    let pairing = hub_pairing(
        data_dir,
        Arc::clone(&store),
        hub_owners(&store, app::machine::Standing::Same, None, None),
    );
    // The zone this computer is in, which the person reads times in.
    let zone = domain::TimeZone::system();
    let said = match ask {
        TokenAsk::Make {
            address,
            ttl_minutes,
            certificate_authority,
        } => {
            let tls = (!certificate_authority).then(|| hub_tls_key(data_dir));
            make(
                localizer,
                &pairing,
                &store,
                &address,
                ttl_minutes,
                tls,
                &zone,
            )
            .await
        }
        TokenAsk::List => list(localizer, &store, &zone).await,
        TokenAsk::Revoke(id) => revoke(localizer, &pairing, &id).await,
        TokenAsk::Pending => pending(localizer, &pairing, &zone).await,
        TokenAsk::Approve { hostname, yes } => approve(localizer, &pairing, &hostname, yes).await,
        TokenAsk::ForgetComputer(hostname) => forget_computer(localizer, &pairing, &hostname).await,
    };
    store.close().await;
    said
}

/// The message `ask` refuses with while the daemon holds the data folder:
/// what this terminal would have done, and that the daemon must stop first.
fn daemon_running(ask: &TokenAsk) -> MessageId {
    match ask {
        TokenAsk::Make { .. } => msg::CLI_PAIRING_TOKEN_MAKE_DAEMON_RUNNING,
        TokenAsk::List => msg::CLI_PAIRING_TOKEN_LIST_DAEMON_RUNNING,
        TokenAsk::Revoke(_) => msg::CLI_PAIRING_TOKEN_REVOKE_DAEMON_RUNNING,
        TokenAsk::Pending => msg::CLI_PAIRING_TOKEN_PENDING_DAEMON_RUNNING,
        TokenAsk::Approve { .. } => msg::CLI_PAIRING_TOKEN_APPROVE_DAEMON_RUNNING,
        TokenAsk::ForgetComputer(_) => msg::CLI_PAIRING_TOKEN_FORGET_DAEMON_RUNNING,
    }
}

/// Makes a token for `address`. An `https://` address is the hub's own,
/// whose certificate the token pins, when `tls` is its TLS key, and a
/// proxy's, checked against a certificate authority, when it is `None`.
async fn make(
    localizer: &Localizer,
    pairing: &HubPairing,
    store: &SqliteStore,
    address: &str,
    ttl_minutes: Option<i64>,
    tls: Option<HubTlsKey>,
    zone: &domain::TimeZone,
) -> io::Result<ExitCode> {
    let Ok(address) = HubAddress::parse(address) else {
        say(
            localizer,
            msg::CLI_PAIRING_TOKEN_BAD_ADDRESS,
            &[("address", text(address))],
        )?;
        return Ok(ExitCode::from(2));
    };
    // The route `pair` will take: a token it would refuse isn't made, and a
    // plain address off loopback is warned about, as `pair` refuses it.
    let route = match HubRoute::of(&address, TokenTls::Ca) {
        Ok(route) => Some(route),
        Err(RouteRefused::PlainOffLoopback) => None,
        Err(RouteRefused::Malformed) => {
            say(
                localizer,
                msg::CLI_PAIRING_TOKEN_BAD_ADDRESS,
                &[("address", text(address.as_str()))],
            )?;
            return Ok(ExitCode::from(2));
        }
    };
    let life = match ttl_minutes.map(|minutes| minutes.checked_mul(60)) {
        None => None,
        Some(Some(seconds)) => Some(SignedDuration::from_secs(seconds)),
        Some(None) => {
            say(localizer, msg::CLI_PAIRING_TOKEN_BAD_TTL, &[])?;
            return Ok(ExitCode::from(2));
        }
    };
    let keys = match pairing.keys().await {
        Ok(keys) => keys,
        Err(error) => return hub_refused(localizer, &error),
    };
    // The hub's built-in TLS serves an `https://` address unless it is a
    // proxy's: its key is taken (made at the hub's first start, or here when
    // the hub never started) and its certificate pinned, so no certificate
    // authority is needed.
    let certificate = match (&route, tls) {
        (Some(route), Some(tls)) if route.session == RouteSession::Ca => {
            match tls.start(store).await {
                Ok(served) => TokenTls::Pinned(served.fingerprint),
                Err(refusal) => return tls_refused(localizer, &refusal),
            }
        }
        _ => TokenTls::Ca,
    };
    let token = match pairing
        .make_token(&keys, address.clone(), certificate, life)
        .await
    {
        Ok(token) => token,
        Err(error) => return hub_refused(localizer, &error),
    };
    if let TokenTls::Pinned(fingerprint) = certificate {
        say(
            localizer,
            msg::CLI_PAIRING_TOKEN_PINNED,
            &[("fingerprint", text(fingerprint))],
        )?;
    }
    match route {
        None => say(localizer, msg::CLI_PAIRING_TOKEN_PLAIN, &[])?,
        Some(route) if is_loopback(&route.host) => {
            say(localizer, msg::CLI_PAIRING_TOKEN_LOOPBACK, &[])?;
        }
        Some(_) => {}
    }
    say(
        localizer,
        msg::CLI_PAIRING_TOKEN_HUB_KEY,
        &[("fingerprint", text(Fingerprint::of_key(keys.key())))],
    )?;
    to_stdout(&format!("{}\n", token.to_text().expose()))?;
    let id = match AwsLcSigning.public_key(token.pairing_seed()) {
        Ok(key) => TokenId::of_pairing_key(&key),
        Err(error) => return refused(localizer, &format!("{error:?}")),
    };
    let expires = match store.unused_tokens(Timestamp::now()).await {
        Ok(tokens) => tokens
            .iter()
            .find(|record| record.id() == id)
            .map(|record| record.expires_at),
        Err(error) => return refused(localizer, &format!("{error:?}")),
    };
    let Some(expires) = expires else {
        return refused(localizer, "the token just made isn't among the unused ones");
    };
    let (expires, offset) = written_at(expires, zone);
    say(
        localizer,
        msg::CLI_PAIRING_TOKEN_MADE,
        &[("id", text(id)), ("expires", expires), ("offset", offset)],
    )?;
    // A hub rebuilt elsewhere keeps no IP address, so a name serves its
    // machines better (§16, decision 186).
    if address.names_an_ip() {
        say(localizer, msg::CLI_PAIRING_TOKEN_NAME_OVER_IP, &[])?;
    }
    Ok(ExitCode::SUCCESS)
}

async fn list(
    localizer: &Localizer,
    store: &SqliteStore,
    zone: &domain::TimeZone,
) -> io::Result<ExitCode> {
    let tokens = match store.unused_tokens(Timestamp::now()).await {
        Ok(tokens) => tokens,
        Err(error) => return refused(localizer, &format!("{error:?}")),
    };
    if tokens.is_empty() {
        say(localizer, msg::CLI_PAIRING_TOKEN_NONE, &[])?;
    }
    for token in tokens {
        let (expires, offset) = written_at(token.expires_at, zone);
        let args = [
            ("id", text(token.id())),
            ("expires", expires),
            ("offset", offset),
        ];
        to_stdout(&format!(
            "{}\n",
            localizer.message(msg::CLI_PAIRING_TOKEN_LISTED, &args)
        ))?;
    }
    Ok(ExitCode::SUCCESS)
}

async fn revoke(localizer: &Localizer, pairing: &HubPairing, id: &str) -> io::Result<ExitCode> {
    let Some(token_id) = TokenId::parse(id) else {
        say(
            localizer,
            msg::CLI_PAIRING_TOKEN_NO_SUCH,
            &[("id", text(id))],
        )?;
        return Ok(ExitCode::from(2));
    };
    match pairing.revoke_token(token_id).await {
        Ok(true) => {
            say(
                localizer,
                msg::CLI_PAIRING_TOKEN_REVOKED,
                &[("id", text(token_id))],
            )?;
            Ok(ExitCode::SUCCESS)
        }
        Ok(false) => {
            say(
                localizer,
                msg::CLI_PAIRING_TOKEN_NO_SUCH,
                &[("id", text(token_id))],
            )?;
            Ok(ExitCode::FAILURE)
        }
        Err(error) => hub_refused(localizer, &error),
    }
}

/// `pairing-token --pending`: one line per machine waiting for approval,
/// its agent ID, key fingerprint, since when it waits in the person's
/// `zone` and, last, since it alone may hold spaces, its hostname. The
/// columns are separated by two spaces.
async fn pending(
    localizer: &Localizer,
    pairing: &HubPairing,
    zone: &domain::TimeZone,
) -> io::Result<ExitCode> {
    let agents = match pairing.pending().await {
        Ok(agents) => agents,
        Err(error) => return hub_refused(localizer, &error),
    };
    if agents.is_empty() {
        say(localizer, msg::CLI_PAIRING_TOKEN_NONE_WAITING, &[])?;
    }
    for agent in agents {
        let since = match agent.status {
            AgentStatus::Pending { since } => since,
            AgentStatus::Approved { at } => at,
        };
        let (since, offset) = written_at(since, zone);
        let args = [
            ("agent_id", text(agent.agent_id.as_uuid())),
            ("fingerprint", text(Fingerprint::of_key(&agent.key))),
            ("since", since),
            ("offset", offset),
            ("hostname", text(agent.hostname)),
        ];
        to_stdout(&format!(
            "{}\n",
            localizer.message(msg::CLI_PAIRING_TOKEN_WAITING, &args)
        ))?;
    }
    Ok(ExitCode::SUCCESS)
}

/// What `pairing-token --approve` asks before it approves.
const APPROVE: Question = Question {
    ask: msg::CLI_PAIRING_TOKEN_APPROVE_CONFIRM,
    declined: msg::CLI_PAIRING_TOKEN_APPROVE_DECLINED,
    no_terminal: msg::CLI_PAIRING_TOKEN_APPROVE_NO_TERMINAL,
};

/// `pairing-token --approve`: names the machine with its agent ID and key
/// fingerprint, for the person to compare with that machine's screen, and
/// once they confirm approves it as named (decision 120, "Pending
/// approval"): the one machine waiting after a recovery under the name,
/// even beside an approved machine holding it, or else a registered
/// agent; a name two waiting machines share, or one waiting and a pending
/// machine share, is refused (decision 185).
async fn approve(
    localizer: &Localizer,
    pairing: &HubPairing,
    hostname: &str,
    yes: bool,
) -> io::Result<ExitCode> {
    let found = match Hostname::parse(hostname) {
        Ok(name) => match pairing.named_for_approval(&name).await {
            Ok(found) => found,
            Err(error) => return hub_refused(localizer, &error),
        },
        Err(_) => NamedForApproval::Nobody,
    };
    let agent = match found {
        NamedForApproval::One(agent) => agent,
        NamedForApproval::Nobody => {
            return approval_refused(localizer, ApprovalRefused::Unknown, hostname);
        }
        NamedForApproval::Shared => {
            let (message, args) = shared_name_refusal(hostname);
            say(localizer, message, &args)?;
            return Ok(ExitCode::FAILURE);
        }
    };
    let name = agent.hostname.to_string();
    if !agent.is_pending() {
        return approval_refused(localizer, ApprovalRefused::AlreadyApproved, &name);
    }
    say(
        localizer,
        msg::CLI_PAIRING_TOKEN_APPROVE_WAITING,
        &[
            ("hostname", text(&name)),
            ("agent_id", text(agent.agent_id.as_uuid())),
            ("fingerprint", text(Fingerprint::of_key(&agent.key))),
        ],
    )?;
    let summary = match pairing.summary_of(&agent).await {
        Ok(summary) => summary,
        Err(error) => return hub_refused(localizer, &error),
    };
    say_pairing_summary(localizer, summary.as_ref())?;
    if !confirmed(localizer, &APPROVE, terminal::stdin_is_terminal(), yes)? {
        return Ok(ExitCode::FAILURE);
    }
    match pairing.approve(&agent).await {
        Ok(Ok(_)) => {
            say(
                localizer,
                msg::CLI_PAIRING_TOKEN_APPROVED,
                &[("hostname", text(&name))],
            )?;
            Ok(ExitCode::SUCCESS)
        }
        Ok(Err(refused)) => approval_refused(localizer, refused, &name),
        Err(error) => hub_refused(localizer, &error),
    }
}

/// Says what pairing changes on the machine `summary` describes, as it said
/// when it last connected, or that it hasn't said, before
/// `pairing-token --approve` asks.
fn say_pairing_summary(
    localizer: &Localizer,
    summary: Option<&domain::fleet::PairingSummary>,
) -> io::Result<()> {
    for (id, args) in pairing_summary_lines(summary) {
        say(localizer, id, &args)?;
    }
    Ok(())
}

/// A line of a terminal: its message and what its variables read.
type Line = (MessageId, Vec<(&'static str, MsgArg)>);

/// The messages that say a list with none of it, all of it, or the first of
/// it and how many more.
struct ListMessages {
    none: MessageId,
    all: MessageId,
    first: MessageId,
}

impl ListMessages {
    fn line(&self, list: &domain::fleet::FirstRepositories) -> Line {
        let names = list
            .names()
            .iter()
            .map(domain::RepositoryAlias::as_str)
            .collect::<Vec<_>>()
            .join(", ");
        match (names.is_empty(), list.more()) {
            (true, _) => (self.none, Vec::new()),
            (false, 0) => (self.all, vec![("names", text(names))]),
            (false, more) => (
                self.first,
                vec![("names", text(names)), ("more", MsgArg::Count(more))],
            ),
        }
    }
}

/// The messages that say a pairing summary to one reader: the person at the
/// hub (#2218), or at the machine that pairs (#2219).
struct SummaryMessages {
    pauses: ListMessages,
    left_out: ListMessages,
}

impl SummaryMessages {
    /// The lines of `summary`, in order, `commands` said of the hub's.
    fn lines(&self, summary: &domain::fleet::PairingSummary, commands: MessageId) -> [Line; 3] {
        [
            self.pauses.line(&summary.pausing),
            (commands, Vec::new()),
            self.left_out.line(&summary.left_out),
        ]
    }
}

/// What `pairing-token --approve` says of a waiting machine.
const OF_A_WAITING_MACHINE: SummaryMessages = SummaryMessages {
    pauses: ListMessages {
        none: msg::CLI_PAIRING_TOKEN_APPROVE_SUMMARY_PAUSES_NONE,
        all: msg::CLI_PAIRING_TOKEN_APPROVE_SUMMARY_PAUSES,
        first: msg::CLI_PAIRING_TOKEN_APPROVE_SUMMARY_PAUSES_MORE,
    },
    left_out: ListMessages {
        none: msg::CLI_PAIRING_TOKEN_APPROVE_SUMMARY_LEFT_OUT_NONE,
        all: msg::CLI_PAIRING_TOKEN_APPROVE_SUMMARY_LEFT_OUT,
        first: msg::CLI_PAIRING_TOKEN_APPROVE_SUMMARY_LEFT_OUT_MORE,
    },
};

/// What `pair` says of the machine it runs on.
const OF_THIS_MACHINE: SummaryMessages = SummaryMessages {
    pauses: ListMessages {
        none: msg::CLI_PAIR_SUMMARY_PAUSES_NONE,
        all: msg::CLI_PAIR_SUMMARY_PAUSES,
        first: msg::CLI_PAIR_SUMMARY_PAUSES_MORE,
    },
    left_out: ListMessages {
        none: msg::CLI_PAIR_SUMMARY_LEFT_OUT_NONE,
        all: msg::CLI_PAIR_SUMMARY_LEFT_OUT,
        first: msg::CLI_PAIR_SUMMARY_LEFT_OUT_MORE,
    },
};

/// The lines [`say_pairing_summary`] says, in order.
fn pairing_summary_lines(summary: Option<&domain::fleet::PairingSummary>) -> Vec<Line> {
    let Some(summary) = summary else {
        return vec![(msg::CLI_PAIRING_TOKEN_APPROVE_SUMMARY_UNKNOWN, Vec::new())];
    };
    let commands = if summary.asks_consent() {
        msg::CLI_PAIRING_TOKEN_APPROVE_SUMMARY_COMMANDS_ASK
    } else if summary.hub_commands {
        msg::CLI_PAIRING_TOKEN_APPROVE_SUMMARY_COMMANDS_ON
    } else {
        msg::CLI_PAIRING_TOKEN_APPROVE_SUMMARY_COMMANDS_OFF
    };
    let mut lines = vec![(msg::CLI_PAIRING_TOKEN_APPROVE_SUMMARY_SAID, Vec::new())];
    lines.extend(OF_A_WAITING_MACHINE.lines(summary, commands));
    lines
}

/// What `pair` says pairing changes on this machine, in order (#2219). Of
/// the hub's commands it says the answer it will keep once that is
/// `settled`, and otherwise that the person is asked (decision 260).
fn own_summary_lines(summary: &domain::fleet::PairingSummary, settled: Option<bool>) -> [Line; 3] {
    let commands = match settled {
        Some(true) => msg::CLI_PAIR_SUMMARY_COMMANDS_ON,
        Some(false) => msg::CLI_PAIR_SUMMARY_COMMANDS_OFF,
        None => msg::CLI_PAIR_SUMMARY_COMMANDS_ASKED,
    };
    OF_THIS_MACHINE.lines(summary, commands)
}

/// Whether the hub may run commands on this machine, once `pair` needn't
/// ask: the person's `--hub-commands`, or else `offered`, the
/// configuration's answer, when `yes` or nobody at a terminal leaves nobody
/// to ask (decision 260).
fn settled_consent(
    hub_commands: Option<bool>,
    offered: bool,
    at_terminal: bool,
    yes: bool,
) -> Option<bool> {
    hub_commands.or_else(|| (yes || !at_terminal).then_some(offered))
}

/// `pairing-token --forget-computer`: forgets the computer the hub took
/// under the machine named `hostname`, so the next one to connect as it is
/// taken in its place: the way back for a machine refused as a second
/// computer (decision 150).
async fn forget_computer(
    localizer: &Localizer,
    pairing: &HubPairing,
    hostname: &str,
) -> io::Result<ExitCode> {
    let found = match Hostname::parse(hostname) {
        Ok(name) => match pairing.agent_named(&name).await {
            Ok(found) => found,
            Err(error) => return hub_refused(localizer, &error),
        },
        Err(_) => None,
    };
    let Some(agent) = found else {
        say(
            localizer,
            msg::CLI_PAIRING_TOKEN_FORGET_UNKNOWN,
            &[("hostname", text(hostname))],
        )?;
        return Ok(ExitCode::FAILURE);
    };
    if let Err(error) = pairing.forget_machine(&agent).await {
        return hub_refused(localizer, &error);
    }
    say(
        localizer,
        msg::CLI_PAIRING_TOKEN_FORGOT_COMPUTER,
        &[("hostname", text(agent.hostname.as_str()))],
    )?;
    Ok(ExitCode::SUCCESS)
}

fn approval_refused(
    localizer: &Localizer,
    refused: ApprovalRefused,
    hostname: &str,
) -> io::Result<ExitCode> {
    let (message, args) = approval_refusal(&refused, hostname);
    say(localizer, message, &args)?;
    Ok(ExitCode::FAILURE)
}

/// What `pairing-token --approve` says when the hub approved nothing of
/// the machine named `hostname`: a machine waiting after a recovery whose
/// name a registered machine holds is refused naming that machine, as the
/// hub's page refuses it (decision 185).
fn approval_refusal(
    refused: &ApprovalRefused,
    hostname: &str,
) -> (MessageId, Vec<(&'static str, MsgArg)>) {
    let message = match refused {
        ApprovalRefused::Unknown => msg::CLI_PAIRING_TOKEN_APPROVE_UNKNOWN,
        ApprovalRefused::AlreadyApproved => msg::CLI_PAIRING_TOKEN_APPROVE_ALREADY,
        ApprovalRefused::HostnameTaken { holder, .. } => {
            return (
                msg::CLI_PAIRING_TOKEN_APPROVE_HOSTNAME_TAKEN,
                vec![("hostname", text(hostname)), ("holder", text(holder))],
            );
        }
    };
    (message, vec![("hostname", text(hostname))])
}

/// What `pairing-token --approve` says when two or more machines wait
/// under `hostname` after a recovery: only the hub's page, which shows each
/// one's machine ID and key, tells them apart (§5, Q7).
fn shared_name_refusal(hostname: &str) -> (MessageId, Vec<(&'static str, MsgArg)>) {
    (
        msg::CLI_PAIRING_TOKEN_APPROVE_SHARED,
        vec![("hostname", text(hostname))],
    )
}

fn hub_refused(localizer: &Localizer, error: &HubPairingError) -> io::Result<ExitCode> {
    if let HubPairingError::Identity(identity) = error
        && let Some(args) = exposed(identity)
    {
        say(localizer, msg::CLI_KEY_FILE_EXPOSED, &args)?;
        return Ok(ExitCode::FAILURE);
    }
    let id = match error {
        HubPairingError::TokenLife => msg::CLI_PAIRING_TOKEN_BAD_TTL,
        HubPairingError::TooManyUnusedTokens => msg::CLI_PAIRING_TOKEN_TOO_MANY,
        _ => return refused(localizer, &format!("{error:?}")),
    };
    say(localizer, id, &[])?;
    Ok(ExitCode::FAILURE)
}

fn tls_refused(localizer: &Localizer, refusal: &TlsKeyRefusal) -> io::Result<ExitCode> {
    if let TlsKeyRefusal::Identity(identity) = refusal
        && let Some(args) = exposed(identity)
    {
        say(localizer, msg::CLI_KEY_FILE_EXPOSED, &args)?;
        return Ok(ExitCode::FAILURE);
    }
    match refusal {
        TlsKeyRefusal::Missing
        | TlsKeyRefusal::AnotherKey
        | TlsKeyRefusal::NotAKey
        | TlsKeyRefusal::Identity(IdentityError::Damaged { .. }) => {
            say(localizer, msg::CLI_PAIRING_TOKEN_NO_TLS_KEY, &[])?;
            Ok(ExitCode::FAILURE)
        }
        _ => refused(localizer, &format!("{refusal:?}")),
    }
}

/// The arguments of `cli-key-file-exposed` when `error` refused a key file
/// other users can read or change.
fn exposed(error: &IdentityError) -> Option<Vec<(&'static str, MsgArg)>> {
    match error {
        IdentityError::Exposed { file, mode } => Some(key_file_exposed(*file, *mode)),
        _ => None,
    }
}

/// The arguments of `cli-key-file-exposed`: the key file's name and its
/// mode in octal, as `chmod` takes it (#1137).
fn key_file_exposed(file: KeyFile, mode: u32) -> Vec<(&'static str, MsgArg)> {
    vec![("file", text(file)), ("mode", text(format!("{mode:04o}")))]
}

/// Writes `refusal` on standard error.
fn say_refused(localizer: &Localizer, refusal: &Refusal) -> io::Result<()> {
    to_stderr(&refusal_line(
        localizer,
        refusal.code,
        &refusal.args,
        refusal.detail.as_deref(),
    ))
}

fn refused(localizer: &Localizer, detail: &str) -> io::Result<ExitCode> {
    say(
        localizer,
        msg::CLI_HUB_COMMAND_FAILED,
        &[("detail", text(detail))],
    )?;
    Ok(ExitCode::FAILURE)
}

/// The operation log a hub command can't open, said as the daemon says it
/// (§16, decisions 165 and 170).
fn log_refused(localizer: &Localizer, path: &Path, error: &OpenError) -> io::Result<ExitCode> {
    said_refusal(localizer, &startup::log_refused(path, error))
}

/// Says `refusal`, and the exit status of a refusal.
fn said_refusal(localizer: &Localizer, refusal: &Refused) -> io::Result<ExitCode> {
    say(localizer, refusal.message, &refusal.args)?;
    Ok(ExitCode::FAILURE)
}

/// What `pair` was asked: the address to use instead of the token's, the
/// hostname to pair under instead of the machine's, and whether a pairing
/// with no terminal to ask on goes ahead.
pub(crate) struct PairAsk {
    pub(crate) address: Option<String>,
    pub(crate) hostname: Option<String>,
    pub(crate) yes: bool,
    /// Whether the hub may run commands on this machine; none when the
    /// person didn't say.
    pub(crate) hub_commands: Option<bool>,
}

/// `ladderback pair`: reads a token at the terminal without echo, or as
/// standard input, says what it read, and once the person confirms pairs
/// this machine with the hub, which holds it pending.
pub(crate) fn pair(ask: PairAsk, plain: bool) -> ExitCode {
    // Core dumps and debugger attach are off before the token is read
    // (decision 98): a Ctrl-\ at the prompt dumps nothing.
    let localizer = crate::start_protected(plain, None, None);
    finish(&localizer, run_pair(&localizer, ask))
}

fn run_pair(localizer: &Localizer, ask: PairAsk) -> io::Result<ExitCode> {
    let Some(data_dir) = dirs::data_dir() else {
        say(localizer, msg::CLI_NO_DATA_DIR, &[])?;
        return Ok(ExitCode::FAILURE);
    };
    let runtime = match runtime(localizer)? {
        Ok(runtime) => runtime,
        Err(code) => return Ok(code),
    };
    // Before a token is asked for: a folder an earlier release left is
    // upgraded first, or the pairing is refused while it can't be.
    match runtime.block_on(upgrade::unheld(&data_dir, upgrade::Scope::Folder)) {
        Ok(copy) => upgrade::tell(localizer, copy.as_ref())?,
        Err(refusal) => return said_refusal(localizer, &refusal),
    }
    let mut commands_pending = false;
    if let Some(address) = ask.address.as_deref()
        && let Some(code) = follow(
            localizer,
            &runtime,
            &data_dir,
            address,
            ask.hostname.clone(),
            ask.hub_commands,
            &mut commands_pending,
        )?
    {
        return Ok(code);
    }
    let mut resolved = false;
    let outcome = (|| -> io::Result<ExitCode> {
        let at_terminal = terminal::stdin_is_terminal();
        if at_terminal {
            to_stderr(&format!(
                "{} ",
                localizer.message(msg::CLI_PAIR_PROMPT, &[])
            ))?;
        }
        let pasted = read_pasted();
        if at_terminal {
            to_stderr("\n")?;
        }
        let (count, mut token) = match pasted {
            Ok(line) => match PairingToken::parse_pasted(&line) {
                Ok(token) => (line.chars().count(), token),
                Err(_) => {
                    say(localizer, msg::CLI_PAIR_UNREADABLE_TOKEN, &[])?;
                    return Ok(ExitCode::from(2));
                }
            },
            Err(_) => {
                say(localizer, msg::CLI_PAIR_UNREADABLE_TOKEN, &[])?;
                return Ok(ExitCode::from(2));
            }
        };
        if let Some(address) = ask.address {
            let Ok(parsed) = HubAddress::parse(&address) else {
                say(
                    localizer,
                    msg::CLI_PAIRING_TOKEN_BAD_ADDRESS,
                    &[("address", text(address))],
                )?;
                return Ok(ExitCode::from(2));
            };
            token = token.with_address(parsed);
        }
        let Some(hostname) = hostname_or_said(localizer, ask.hostname)? else {
            return Ok(ExitCode::from(2));
        };
        // Each kind of address has its own whole sentence, not a phrase put
        // into one. A plain address shows no certificate, so its sentence
        // names none.
        let read = match (token.address().scheme(), token.tls()) {
            (HubScheme::Http, _) => msg::CLI_PAIR_READ_PLAIN,
            (HubScheme::Https, TokenTls::Ca) => msg::CLI_PAIR_READ_CA,
            (HubScheme::Https, TokenTls::Pinned(_)) => msg::CLI_PAIR_READ_PINNED,
        };
        say(
            localizer,
            read,
            &[
                (
                    "count",
                    MsgArg::Count(u64::try_from(count).unwrap_or(u64::MAX)),
                ),
                ("address", text(token.address().as_str())),
                ("fingerprint", text(Fingerprint::of_key(token.hub_key()))),
            ],
        )?;
        let config = match runtime.block_on(asks_to_pair(localizer, &data_dir, &token))? {
            Ok(config) => config,
            Err(code) => return Ok(code),
        };
        let summary = own_summary(&config);
        let offered = summary.hub_commands;
        let settled = settled_consent(ask.hub_commands, offered, at_terminal, ask.yes);
        for (id, args) in own_summary_lines(&summary, settled) {
            say(localizer, id, &args)?;
        }
        if !confirmed(localizer, &PAIR, at_terminal, ask.yes)? {
            return Ok(ExitCode::FAILURE);
        }
        let consent = match settled {
            Some(consent) => consent,
            None => crate::confirm::command_consent(localizer, offered)?,
        };
        let code =
            runtime.block_on(on_the_agent(localizer, &data_dir, token, hostname, consent))?;
        if code == ExitCode::SUCCESS {
            resolved = true;
        }
        Ok(code)
    })();
    if commands_pending && !resolved {
        say(localizer, msg::CLI_PAIR_COMMANDS_NOT_KEPT, &[])?;
    }
    outcome
}

/// What `pair` asks before it sends anything.
const PAIR: Question = Question {
    ask: msg::CLI_PAIR_CONFIRM,
    declined: msg::CLI_PAIR_NOT_CONFIRMED,
    no_terminal: msg::CLI_PAIR_NO_TERMINAL,
};

/// This machine's configuration, once nothing it keeps refuses `token`; the
/// refusal said otherwise, before the person is told what pairing changes
/// or asked (#2219). The pairing checks all of it again, since it may change
/// before the answer.
async fn asks_to_pair(
    localizer: &Localizer,
    data_dir: &Path,
    token: &PairingToken,
) -> io::Result<Result<domain::planning::AgentConfig, ExitCode>> {
    // No folder for a config.toml is no config.toml, so no repository.
    let config = match dirs::config_dir() {
        Some(folder) => match crate::check_keyring::read_config(&folder.join("config.toml")) {
            Ok(config) => config,
            Err(error) => return config_unusable(localizer, error).map(Err),
        },
        None => domain::planning::AgentConfig::default(),
    };
    let hub = config.serve().hub || known_to_serve_machines(data_dir).await;
    match may_pair(&FileIdentity::in_data_dir(data_dir), hub, token).await {
        Ok(()) => Ok(Ok(config)),
        Err(error) => unpaired(
            localizer,
            &PairFailure::from(error),
            token.address().as_str(),
        )
        .map(Err),
    }
}

/// Says that `pair` can't tell whether this machine serves as a hub, as its
/// `config.toml` can't be used.
fn config_unusable(localizer: &Localizer, error: app::ports::ConfigError) -> io::Result<ExitCode> {
    let refused = startup::config_refused(error);
    say(localizer, refused.message, &refused.args)?;
    say(localizer, msg::CLI_PAIR_CONFIG_UNUSABLE, &[])?;
    Ok(ExitCode::FAILURE)
}

/// Says why `pair` didn't pair with the hub at `address`.
fn unpaired(localizer: &Localizer, failure: &PairFailure, address: &str) -> io::Result<ExitCode> {
    match failure.said(address) {
        Unpaired::KeyFileExposed { file, mode } => say(
            localizer,
            msg::CLI_KEY_FILE_EXPOSED,
            &key_file_exposed(file, mode),
        )?,
        Unpaired::Refused(refusal) => say_refused(localizer, &refusal)?,
    }
    Ok(ExitCode::FAILURE)
}

async fn on_the_agent(
    localizer: &Localizer,
    data_dir: &Path,
    token: PairingToken,
    hostname: AskedName,
    consent: bool,
) -> io::Result<ExitCode> {
    let agent_id = match platform::agent_id::load_or_create(data_dir) {
        Ok(id) => id,
        Err(error) => return refused(localizer, &error.to_string()),
    };
    // Holding the data folder's lock, kept until the pairing ends, no
    // daemon starts a prune meanwhile, and the database is brought up to
    // date. Without it, another Ladderback, perhaps an older daemon, has
    // the database: it is opened as it is, and markers it can't read
    // refuse the pairing (I1, #2214).
    let held = match DataDirLock::acquire(data_dir) {
        Ok(lock) => Some(lock),
        Err(LockError::InUse { .. }) => None,
        Err(error) => return said_refusal(localizer, &startup::lock_refused(data_dir, error)),
    };
    // The leases and epoch floors a new hub replaces are in the database.
    let database = data_dir.join(DATABASE_FILE);
    let opened = match &held {
        Some(_) => SqliteStore::open(&database).await,
        None => SqliteStore::open_unmigrated(&database).await,
    };
    let store = match opened {
        Ok(store) => Arc::new(store),
        Err(error) => return log_refused(localizer, &database, &error),
    };
    let connector = WebSocketHubConnector::new();
    let pairing = AgentPairing::new(
        Arc::new(FileIdentity::in_data_dir(data_dir)),
        Arc::new(AwsLcSigning),
        Arc::new(OsRandom),
        Arc::<SqliteStore>::clone(&store),
        Arc::<SqliteStore>::clone(&store),
        Arc::new(SystemClock),
        Arc::<SqliteStore>::clone(&store),
    );
    // A prune's marker counts while its worker may still delete, which one
    // may after its daemon died: the markers decide, with or without the
    // lock. With it, the marks of the prunes whose worker has ended go.
    if held.is_some() {
        drop(store.drop_markers().await);
    }
    let pairing =
        pairing.with_deletion_guard(Arc::<SqliteStore>::clone(&store) as Arc<dyn DeletionGuard>);
    // A hub pairs with no other hub (I10), and a machine that can't tell
    // whether it is one pairs with none either.
    let config_file = dirs::config_dir().map(|folder| folder.join("config.toml"));
    let pairing = match serves_as_hub(&store, data_dir, config_file.as_deref()).await {
        Ok(true) => pairing.serving_as_hub(),
        Ok(false) => pairing,
        Err(error) => {
            store.close().await;
            return config_unusable(localizer, error);
        }
    };
    let address = token.address().as_str().to_owned();
    let asked = hostname.clone().into_hostname();
    let outcome = PairWithHub::new(pairing, Arc::new(connector))
        .with_version(own_build())
        .pair_with_commands_consent(token, agent_id, hostname, machine_zone(), consent)
        .await;
    store.close().await;
    match outcome {
        Ok(paired) => {
            let fingerprint = ("fingerprint", text(Fingerprint::of_key(&paired.agent_key)));
            let (one_name, held_name) = if paired.approved {
                (msg::CLI_PAIR_APPROVED, msg::CLI_PAIR_APPROVED_HELD)
            } else {
                (msg::CLI_PAIR_PENDING, msg::CLI_PAIR_PENDING_HELD)
            };
            match &paired.held_as {
                Some(held) => say(
                    localizer,
                    held_name,
                    &[
                        ("held", text(escaped(held.as_str()))),
                        ("asked", text(escaped(asked.as_str()))),
                        fingerprint,
                    ],
                )?,
                None => say(localizer, one_name, &[fingerprint])?,
            }
            if paired.consent_not_kept {
                say(localizer, msg::CLI_PAIR_CONSENT_NOT_KEPT, &[])?;
            }
            Ok(ExitCode::SUCCESS)
        }
        Err(failure) => unpaired(localizer, &failure, &address),
    }
}

/// `ladderback pair <address>` before any token is read: a machine that
/// paired follows its hub to the new address, which needs no token
/// (decision 120, "Addresses and the transport statement"), and keeps what
/// `hub_commands` says of that hub's commands, when the person said it
/// (decision 260). `None` when the pairing with a token follows, which then
/// gives the exit code.
fn follow(
    localizer: &Localizer,
    runtime: &tokio::runtime::Runtime,
    data_dir: &Path,
    address: &str,
    hostname: Option<String>,
    hub_commands: Option<bool>,
    commands_pending: &mut bool,
) -> io::Result<Option<ExitCode>> {
    let agent_id = platform::agent_id::load(data_dir).ok().flatten();
    let identity = Arc::new(FileIdentity::in_data_dir(data_dir));
    let connecting = connecting(identity, data_dir);
    let followed = runtime.block_on(connecting.follow(
        agent_id,
        address,
        hostname,
        own_name,
        machine_zone(),
        pairing_summary_here(),
    ));
    match followed {
        Followed::NeedsToken => Ok(None),
        Followed::NotAnAddress => {
            say(
                localizer,
                msg::CLI_PAIRING_TOKEN_BAD_ADDRESS,
                &[("address", text(address))],
            )?;
            Ok(Some(ExitCode::from(2)))
        }
        Followed::NotAHostname(name) => {
            say_not_a_hostname(localizer, name)?;
            Ok(Some(ExitCode::from(2)))
        }
        Followed::Kept(connected) => {
            say(
                localizer,
                msg::CLI_PAIR_ADDRESS_KEPT,
                &[("address", text(address))],
            )?;
            say_connected(localizer, &connected)?;
            let Some(granted) = hub_commands else {
                return Ok(Some(ExitCode::SUCCESS));
            };
            let kept =
                runtime.block_on(connecting.answer_commands(&connected.pin.hub_key, granted));
            commands_answered(localizer, kept, granted, address).map(Some)
        }
        Followed::PairsAgain(failure) => {
            let _ = say_unconnected(localizer, &failure, address)?;
            // The pairing with a token that follows may still keep the
            // answer; run_pair says so when that pairing doesn't.
            *commands_pending = hub_commands.is_some();
            Ok(None)
        }
        Followed::NotKept(failure) => {
            let code = say_unconnected(localizer, &failure, address)?;
            say(localizer, msg::CLI_PAIR_ADDRESS_NOT_KEPT, &[])?;
            if hub_commands.is_some() {
                say(localizer, msg::CLI_PAIR_COMMANDS_NOT_KEPT, &[])?;
            }
            Ok(Some(code))
        }
    }
}

/// Says whether this machine `kept` that its hub at `address` may run
/// commands on it, or not, as `granted`. One it didn't keep fails the
/// command: the person asked for it, and the hub can do what it could.
fn commands_answered(
    localizer: &Localizer,
    kept: Result<(), ConnectFailure>,
    granted: bool,
    address: &str,
) -> io::Result<ExitCode> {
    if let Err(failure) = kept {
        let code = if failure == ConnectFailure::PinFull {
            say(localizer, msg::CLI_PAIR_COMMANDS_NO_ROOM, &[])?;
            ExitCode::FAILURE
        } else {
            say_unconnected(localizer, &failure, address)?
        };
        say(localizer, msg::CLI_PAIR_COMMANDS_NOT_KEPT, &[])?;
        return Ok(code);
    }
    let said = if granted {
        msg::CLI_PAIR_COMMANDS_ALLOWED
    } else {
        msg::CLI_PAIR_COMMANDS_REFUSED
    };
    say(localizer, said, &[])?;
    Ok(ExitCode::SUCCESS)
}

/// `hostname`, or the machine's, when it is one; `None` once it said why
/// it isn't.
fn hostname_or_said(
    localizer: &Localizer,
    hostname: Option<String>,
) -> io::Result<Option<AskedName>> {
    match hostname_or_own(hostname, own_name) {
        Ok(hostname) => Ok(Some(hostname)),
        Err(name) => {
            say_not_a_hostname(localizer, name)?;
            Ok(None)
        }
    }
}

/// The name this machine goes by when the person gives none: the
/// configured `[agent] hostname`, or else the computer's own (#2179). A
/// config.toml that can't be read names none here; what reads it for its
/// own use says why.
fn own_name() -> Result<AskedName, NotAHostname> {
    let configured = dirs::config_dir()
        .and_then(|folder| crate::check_keyring::read_config(&folder.join("config.toml")).ok());
    app::pairing::own_name(
        configured
            .as_ref()
            .and_then(|config| config.agent().hostname.as_ref()),
        platform::hostname,
    )
}

/// What pairing changes on this machine, from its config; none when that
/// can't be read. `hub-status` and `pair <address>` never open the operation
/// log, and before the person confirms `pair` only looks in it for paired
/// machines, so what the report leaves out is worked out without the epoch
/// floors kept there: a machine near the most pages a report takes may
/// leave out more, which its daemon says only as it next connects, days
/// later when it holds a connection now.
fn pairing_summary_here() -> Option<domain::fleet::PairingSummary> {
    let folder = dirs::config_dir()?;
    let config = crate::check_keyring::read_config(&folder.join("config.toml")).ok()?;
    Some(own_summary(&config))
}

/// What pairing changes on this machine by `config`, without the epoch
/// floors ([`pairing_summary_here`]).
fn own_summary(config: &domain::planning::AgentConfig) -> domain::fleet::PairingSummary {
    let plan = app::leases::report_plan(config, true, &domain::maintenance::HeldLeases::default());
    app::pairing::pairing_summary(config, &plan)
}

/// Says that `name` isn't a hostname a hub takes.
fn say_not_a_hostname(localizer: &Localizer, NotAHostname(name): NotAHostname) -> io::Result<()> {
    say(
        localizer,
        msg::CLI_PAIR_BAD_HOSTNAME,
        &[("name", text(name))],
    )
}

/// The machine zone of the time zone this machine runs in, which it tells
/// its hub; none when the zone has no IANA name.
fn machine_zone() -> Option<MachineZone> {
    MachineZone::of(&domain::TimeZone::system())
}

/// Connecting this machine to its hub, on the pin and keys in `identity`,
/// telling the fingerprint of the computer it runs on, none when its
/// identifier can't be read (decision 150).
fn connecting(identity: Arc<FileIdentity>, data_dir: &Path) -> ConnectToHub {
    let machine = platform::this_machine::SystemMachine::in_data_dir(data_dir)
        .identifier()
        .ok();
    ConnectToHub::new(
        identity,
        Arc::new(AwsLcSigning),
        Arc::new(OsRandom),
        Arc::new(SystemClock),
        Arc::new(WebSocketHubConnector::new()),
        build_info::SHOWN.as_str().to_owned(),
        machine,
    )
}

/// Pairing this machine from its own page (decision 193): through the same
/// [`PairWithHub`] as `ladderback pair`, on the key files in `data_dir` and
/// the lease cache in `store`, with the admin password as its step-up when
/// `sign_in` is on. What pairing changes on the machine is read from
/// `config` and `leases`. Each pairing tells `paired`, which the reports
/// wait on, and `heard`, which the reports tell too, what the hub said of
/// the machine.
pub(crate) fn page_pairing(
    data_dir: &Path,
    store: Arc<SqliteStore>,
    config: Arc<dyn ConfigStore>,
    leases: Arc<MaintenanceLeases>,
    sign_in: &http_adapter::SignIn,
    paired: Arc<tokio::sync::Notify>,
    heard: Arc<app::pairing::HeardFromHub>,
) -> PairFromPage {
    let pairing = AgentPairing::new(
        Arc::new(FileIdentity::in_data_dir(data_dir)),
        Arc::new(AwsLcSigning),
        Arc::new(OsRandom),
        Arc::<SqliteStore>::clone(&store),
        Arc::<SqliteStore>::clone(&store),
        Arc::new(SystemClock),
        Arc::<SqliteStore>::clone(&store),
    )
    .with_deletion_guard(store);
    let ids = data_dir.to_owned();
    let page = PairFromPage::new(
        PairWithHub::new(pairing, Arc::new(WebSocketHubConnector::new())).with_version(own_build()),
        PairingAs {
            agent_id: Box::new(move || {
                platform::agent_id::load_or_create(&ids).map_err(|error| error.to_string())
            }),
            hostname: Box::new(own_name),
            zone: machine_zone(),
        },
        Arc::new(move || paired.notify_one()),
    )
    .hearing(heard)
    .with_summary(config, leases);
    match sign_in {
        http_adapter::SignIn::On(access) => page.with_access(Arc::clone(access)),
        http_adapter::SignIn::Off { .. } => page,
    }
}

/// How often a daemon on a machine that hasn't paired looks for its pairing.
const PAIRING_POLL: std::time::Duration = std::time::Duration::from_secs(30);

/// What a session reads to ask for the leases on the repositories this
/// machine maintains (§7.3): which they are, from `config`, and what
/// `listings` showed of other agents' snapshots in each, listing before the
/// session each whose listing doesn't stand (decision 156); and `leases`,
/// the ones its maintenance reads, which it takes the hub's grants into, so
/// both judge a lease by one floor (I1).
pub(crate) struct Maintained {
    pub(crate) config: Arc<dyn app::ports::ConfigStore>,
    pub(crate) listings: Arc<app::others_snapshots::ListingsDue>,
    pub(crate) leases: Arc<MaintenanceLeases>,
    /// The backups this machine runs, which each heartbeat names so the
    /// hub holds other machines' prunes of their repositories (§7.3, layer
    /// 2; §16, decision 166).
    pub(crate) running: Arc<app::running::RunningBackups>,
    /// What starts, finds and cancels the backups the hub asks for (§7.2).
    pub(crate) runs: Arc<dyn app::hub_commands::HubRuns>,
    /// The scheduler's pulse: the machine holds no connection to its hub
    /// while it is stale (§16, decision 196).
    pub(crate) pulse: Arc<app::pulse::Pulse>,
    /// Told each time the machine's page pairs it, so the reports look for
    /// the pairing at once rather than at their next [`PAIRING_POLL`].
    pub(crate) paired: Arc<tokio::sync::Notify>,
    /// Told what the hub says of the machine at each connection, which the
    /// machine's page shows.
    pub(crate) heard: Arc<app::pairing::HeardFromHub>,
    /// The machine's own notification rules, told when its hub has been
    /// unreachable 15 minutes and when it is reachable again (§16,
    /// decision 199): none when no notification can be sent.
    pub(crate) notify: Option<Arc<app::notifications::Notify>>,
}

/// This machine's reports to its hub (§7.2): once it paired, a recorder
/// keeps each operation's start and end in the outbox in `store`, and a
/// session replays them to the hub whenever it holds one the hub hasn't
/// acknowledged. A session also tells the hub the plans `plans` reads when
/// they changed, and the progress of the operation running, which the
/// recorder keeps from the same events. Neither touches the machine's
/// operations, so a machine that can't reach its hub backs up on schedule
/// all the same. A machine paired when this starts records from `early`,
/// the events since its caller subscribed before starting the scheduler.
/// One that hasn't paired drops them, looks for its pairing every
/// [`PAIRING_POLL`], and keeps no report until then. Each session tells
/// `standing` what the hub made of this machine: refused, signed, as a
/// second computer under its machine ID, or taken (decision 150), and
/// tells the hub, of each repository it uses, whether
/// `maintained.listings` saw another agent's recent snapshots in it, after
/// listing each it maintains whose listing doesn't stand (§7.3, decision
/// 156). Runs until aborted.
pub(crate) async fn reporting(
    data_dir: PathBuf,
    events: Arc<dyn EventBus>,
    early: futures::stream::BoxStream<'static, api::UiEvent>,
    store: Arc<SqliteStore>,
    maintained: Maintained,
    standing: Arc<app::machine::MachineStanding>,
    plans: Option<ReadPlans>,
) {
    let Maintained {
        config,
        listings,
        leases,
        running,
        runs,
        pulse,
        paired,
        heard,
        notify,
    } = maintained;
    let identity = Arc::new(FileIdentity::in_data_dir(&data_dir));
    let mut early = Some(early);
    let (agent_id, pin) = loop {
        if let Ok(Some(agent_id)) = platform::agent_id::load(&data_dir)
            && let Ok(Some(pin)) = identity.pin().await
        {
            break (agent_id, pin);
        }
        early = None;
        tokio::select! {
            () = tokio::time::sleep(PAIRING_POLL) => {}
            () = paired.notified() => {}
        }
    };
    // The name the pin keeps, which the machine paired under, or for a pin
    // kept before it held one, the name the machine goes by, worked out
    // only then (#2179).
    if let Some(unread) = pin.paired_as_unread() {
        log::warn!(
            "the name this machine paired under, {unread:?}, isn't one this release reads, so its hub hears the name it goes by"
        );
    }
    let configured = match pin.paired_as() {
        Some(_) => None,
        None => config
            .load()
            .await
            .ok()
            .and_then(|config| config.agent().hostname.clone()),
    };
    let Ok(hostname) = hello_name(pin.paired_as(), None, || {
        app::pairing::own_name(configured.as_ref(), platform::hostname)
    })
    .map(HelloName::into_hostname) else {
        log::warn!(
            "this machine's name isn't one a hub takes, so its reports aren't sent to its hub"
        );
        return;
    };
    let recorder = RecordReports::new(store.clone());
    let progress = Arc::new(LiveProgress::new());
    let mut happened = match early {
        Some(early) => early,
        None => events.subscribe().await,
    };
    let recording = async {
        while let Some(event) = happened.next().await {
            progress.hear(&event);
            if let Err(error) = recorder.record(&event).await {
                log::warn!("a report for the hub couldn't be kept in the outbox: {error:?}");
            }
        }
    };
    // The hub reads a run's log a page at a time from the same database,
    // which a read never changes (decision 204, I9).
    let answer = Arc::new(
        app::hub_commands::AnswerHubCommands::new(
            Arc::clone(&identity) as Arc<dyn app::ports::Identity>,
            Arc::<SqliteStore>::clone(&store) as Arc<dyn app::ports::CommandLedger>,
            runs,
            Arc::new(SystemClock),
        )
        .with_reads(app::hub_commands::HubReads {
            operations: Arc::<SqliteStore>::clone(&store),
            run_logs: Arc::<SqliteStore>::clone(&store),
        }),
    );
    let mut syncing = SyncWithHub::new(
        connecting(identity, &data_dir),
        Arc::<SqliteStore>::clone(&store),
        Arc::new(SystemClock),
        agent_id,
        hostname,
        machine_zone(),
    )
    // A maintenance running here keeps its repository's lease from a
    // release, as its operation log says; a release goes out only once
    // the database's drive holds it (decision 178).
    .with_leases(
        config,
        leases,
        Arc::<SqliteStore>::clone(&store),
        Arc::clone(listings.seen()),
        store,
    )
    .with_listings(listings)
    .with_standing(standing)
    .with_heard(heard)
    .with_progress(Arc::clone(&progress))
    .with_running(running)
    .with_commands(answer)
    .with_pulse(pulse);
    if let Some(plans) = plans {
        syncing = syncing.with_plans(plans);
    }
    if let Some(notify) = notify {
        let localizer = Localizer::new(&PosixEnv::from_process().preferences());
        syncing = syncing.with_hub_alerts(
            notify,
            Arc::new(move |report| {
                log::warn!(
                    "{}",
                    crate::composition::startup::report_line(&localizer, &report)
                );
            }),
        );
    }
    tokio::join!(recording, syncing.run());
}

/// Says where the hub holds this machine.
fn say_connected(localizer: &Localizer, connected: &Connected) -> io::Result<()> {
    match connected.approval {
        Approval::Pending => say(
            localizer,
            msg::CLI_HUB_STATUS_PENDING,
            &[(
                "fingerprint",
                text(Fingerprint::of_key(&connected.agent_key)),
            )],
        ),
        Approval::Approved => say(localizer, msg::CLI_HUB_STATUS_APPROVED, &[]),
    }
}

/// Says why this machine didn't connect to its hub at `address`, the
/// first it tried.
fn say_unconnected(
    localizer: &Localizer,
    failure: &ConnectFailure,
    address: &str,
) -> io::Result<ExitCode> {
    match failure.said(address) {
        Unconnected::NotPaired => say(localizer, msg::CLI_HUB_STATUS_NOT_PAIRED, &[])?,
        Unconnected::KeyFileExposed { file, mode } => say(
            localizer,
            msg::CLI_KEY_FILE_EXPOSED,
            &key_file_exposed(file, mode),
        )?,
        Unconnected::HubUnproved => say(
            localizer,
            msg::CLI_HUB_STATUS_HUB_UNPROVED,
            &[("address", text(address))],
        )?,
        Unconnected::Refused(refusal) => say_refused(localizer, &refusal)?,
    }
    Ok(ExitCode::FAILURE)
}

/// `ladderback hub-status`: connects to the hub this machine pinned at
/// pairing, proves who it is, and says whether the hub holds it waiting for
/// approval or has approved it.
pub(crate) fn hub_status(hostname: Option<String>) -> ExitCode {
    let localizer = Localizer::new(&PosixEnv::from_process().preferences());
    finish(&localizer, run_hub_status(&localizer, hostname))
}

fn run_hub_status(localizer: &Localizer, hostname: Option<String>) -> io::Result<ExitCode> {
    let Some(data_dir) = dirs::data_dir() else {
        say(localizer, msg::CLI_NO_DATA_DIR, &[])?;
        return Ok(ExitCode::FAILURE);
    };
    let runtime = match runtime(localizer)? {
        Ok(runtime) => runtime,
        Err(code) => return Ok(code),
    };
    runtime.block_on(connect_to_hub(localizer, &data_dir, hostname))
}

async fn connect_to_hub(
    localizer: &Localizer,
    data_dir: &Path,
    hostname: Option<String>,
) -> io::Result<ExitCode> {
    // A folder an earlier release left has its key files upgraded first, or
    // the check is refused while they can't be; the operation log, which
    // the check never opens, is left. Otherwise a status check writes
    // nothing: a machine with no agent ID never paired, and gets none from
    // asking.
    match upgrade::unheld(data_dir, upgrade::Scope::Keys).await {
        Ok(copy) => upgrade::tell(localizer, copy.as_ref())?,
        Err(refusal) => return said_refusal(localizer, &refusal),
    }
    let agent_id = match platform::agent_id::load(data_dir) {
        Ok(Some(id)) => id,
        Ok(None) => {
            say(localizer, msg::CLI_HUB_STATUS_NOT_PAIRED, &[])?;
            return Ok(ExitCode::FAILURE);
        }
        Err(error) => return refused(localizer, &error.to_string()),
    };
    let identity = Arc::new(FileIdentity::in_data_dir(data_dir));
    // The address a failure names, the first tried; the use case reads the
    // pin it trusts.
    let pin = identity.pin().await.ok().flatten();
    let address = pin
        .as_ref()
        .and_then(|pin| pin.addresses().next())
        .map_or_else(String::new, |address| address.as_str().to_owned());
    // The name the pin keeps goes before `--hostname`, which is said to be
    // set aside (#2179); the name the machine goes by is worked out only
    // for a pin that keeps none.
    let paired_as = pin.as_ref().and_then(HubPin::paired_as);
    let hostname = match hello_name(paired_as, hostname, own_name) {
        Ok(HelloName::Paired {
            hostname,
            set_aside: Some(asked),
        }) => {
            say(
                localizer,
                msg::CLI_HUB_STATUS_HOSTNAME_SET_ASIDE,
                &[
                    ("asked", text(escaped(&asked))),
                    ("paired", text(escaped(hostname.as_str()))),
                ],
            )?;
            hostname
        }
        Ok(name) => name.into_hostname(),
        Err(name) => {
            say_not_a_hostname(localizer, name)?;
            return Ok(ExitCode::from(2));
        }
    };
    let outcome = connecting(Arc::clone(&identity), data_dir)
        .connect_with_summary(agent_id, hostname, machine_zone(), pairing_summary_here())
        .await;
    // Two hubs recovered from one Recovery Kit that the pin keeps are said
    // after the connection, from the pin read again: one this connection
    // kept isn't in the pin it connected with (decision 212).
    let (code, failure) = match outcome {
        Ok(connected) => {
            say_connected(localizer, &connected)?;
            (ExitCode::SUCCESS, None)
        }
        Err(failure) => (
            say_unconnected(localizer, &failure, &address)?,
            Some(failure),
        ),
    };
    if let Ok(Some(pin)) = identity.pin().await
        && let Some(refusal) = forked_after(failure.as_ref(), &pin)
    {
        say_refused(localizer, &refusal)?;
    }
    Ok(code)
}

/// `ladderback unpair`: leaves the hub this machine pinned, once the person
/// confirms, while the daemon is stopped (decision 169). It drops every
/// lease and epoch floor the machine took from that hub, then forgets the
/// pin, so the machine stands alone and maintains its own repositories
/// again; the hub isn't told, and its lease expiry stays the guarantee on
/// its side (I1).
pub(crate) fn unpair(yes: bool) -> ExitCode {
    let localizer = Localizer::new(&PosixEnv::from_process().preferences());
    finish(&localizer, run_unpair(&localizer, yes))
}

fn run_unpair(localizer: &Localizer, yes: bool) -> io::Result<ExitCode> {
    let Some(data_dir) = dirs::data_dir() else {
        say(localizer, msg::CLI_NO_DATA_DIR, &[])?;
        return Ok(ExitCode::FAILURE);
    };
    let runtime = match runtime(localizer)? {
        Ok(runtime) => runtime,
        Err(code) => return Ok(code),
    };
    runtime.block_on(leave_hub(localizer, &data_dir, yes))
}

/// What `unpair` asks before it changes anything.
const UNPAIR: Question = Question {
    ask: msg::CLI_UNPAIR_CONFIRM,
    declined: msg::CLI_UNPAIR_DECLINED,
    no_terminal: msg::CLI_UNPAIR_NO_TERMINAL,
};

async fn leave_hub(localizer: &Localizer, data_dir: &Path, yes: bool) -> io::Result<ExitCode> {
    let identity = Arc::new(FileIdentity::in_data_dir(data_dir));
    // A machine that never paired has nothing to leave, and nothing is
    // written to its data folder.
    if let Ok(None) = identity.pin().await {
        say(localizer, msg::CLI_UNPAIR_NOT_PAIRED, &[])?;
        return Ok(ExitCode::SUCCESS);
    }
    // The daemon holds the hub's leases in memory and takes its grants: it
    // stops first, and the lock keeps it from starting meanwhile.
    let lock = match DataDirLock::acquire(data_dir) {
        Ok(lock) => lock,
        Err(LockError::InUse { .. }) => {
            say(
                localizer,
                msg::CLI_UNPAIR_DAEMON_RUNNING,
                &[("path", text(data_dir.display()))],
            )?;
            return Ok(ExitCode::FAILURE);
        }
        Err(LockError::Unavailable { detail }) => return refused(localizer, &detail),
    };
    match upgrade::under(&lock, data_dir).await {
        Ok(copy) => upgrade::tell(localizer, copy.as_ref())?,
        Err(refusal) => return said_refusal(localizer, &refusal),
    }
    // A pin that can't be read still pins the hub, and is left the same
    // way: only the hub can't be named.
    let fingerprint = match identity.pin().await {
        Ok(Some(pin)) => {
            let fingerprint = Fingerprint::of_key(&pin.hub_key);
            say(
                localizer,
                msg::CLI_UNPAIR_PAIRED,
                &[
                    ("address", text(pin.address.as_str())),
                    ("fingerprint", text(fingerprint)),
                ],
            )?;
            Some(fingerprint)
        }
        Ok(None) => {
            say(localizer, msg::CLI_UNPAIR_NOT_PAIRED, &[])?;
            return Ok(ExitCode::SUCCESS);
        }
        Err(IdentityError::Damaged { .. }) => {
            say(localizer, msg::CLI_UNPAIR_PIN_UNREADABLE, &[])?;
            None
        }
        Err(error) => return identity_refused(localizer, &error),
    };
    if !confirmed(localizer, &UNPAIR, terminal::stdin_is_terminal(), yes)? {
        return Ok(ExitCode::FAILURE);
    }
    // The leases and epoch floors the hub granted are in the database.
    let store = match SqliteStore::open(&data_dir.join(DATABASE_FILE)).await {
        Ok(store) => Arc::new(store),
        Err(error) => return log_refused(localizer, &data_dir.join(DATABASE_FILE), &error),
    };
    let left = AgentPairing::new(
        identity,
        Arc::new(AwsLcSigning),
        Arc::new(OsRandom),
        Arc::<SqliteStore>::clone(&store),
        Arc::<SqliteStore>::clone(&store),
        Arc::new(SystemClock),
        Arc::<SqliteStore>::clone(&store),
    )
    .leave()
    .await;
    store.close().await;
    match left {
        Ok(hold) => {
            let (until, offset) = written_at(hold.until, &domain::TimeZone::system());
            match fingerprint {
                Some(fingerprint) => say(
                    localizer,
                    msg::CLI_UNPAIR_DONE,
                    &[
                        ("fingerprint", text(fingerprint)),
                        ("until", until),
                        ("offset", offset),
                    ],
                )?,
                None => say(
                    localizer,
                    msg::CLI_UNPAIR_DONE_UNNAMED,
                    &[("until", until), ("offset", offset)],
                )?,
            }
            Ok(ExitCode::SUCCESS)
        }
        Err(AgentPairingError::HeldStillPaired { until, cause }) => {
            let (until, offset) = written_at(until, &domain::TimeZone::system());
            say(
                localizer,
                msg::CLI_UNPAIR_HELD_STILL_PAIRED,
                &[
                    ("until", until),
                    ("offset", offset),
                    ("detail", text(format!("{cause:?}"))),
                ],
            )?;
            Ok(ExitCode::FAILURE)
        }
        Err(AgentPairingError::Identity(error)) => identity_refused(localizer, &error),
        Err(error) => refused(localizer, &format!("{error:?}")),
    }
}

/// Says why a key file stopped a command: its name and mode when others
/// can read or change it, the error itself otherwise.
fn identity_refused(localizer: &Localizer, error: &IdentityError) -> io::Result<ExitCode> {
    match exposed(error) {
        Some(args) => {
            say(localizer, msg::CLI_KEY_FILE_EXPOSED, &args)?;
            Ok(ExitCode::FAILURE)
        }
        None => refused(localizer, &format!("{error:?}")),
    }
}

/// A time as the person at this terminal reads it: the instant, which the
/// catalog writes in `zone`, and that zone's offset from UTC at the
/// instant. A zone with no IANA name is read as UTC, with UTC's offset, so
/// the time and the offset beside it never disagree.
fn written_at(at: Timestamp, zone: &domain::TimeZone) -> (MsgArg, MsgArg) {
    let named = MachineZone::of(zone).and_then(|name| api::IanaZone::new(name.as_str()).ok());
    let offset = if named.is_some() {
        zone.to_offset(at)
    } else {
        domain::Offset::UTC
    };
    (
        MsgArg::Timestamp {
            utc_ms: at.as_millisecond(),
            zone: named,
        },
        text(api::ClockOffset::new(offset)),
    )
}

/// The token as pasted, read until it reads as a token, a blank line comes
/// or it grows past what a token takes, so a token wrapped across lines
/// reads whole and none of it is left for the shell (decision 121). Echo
/// stays off, and what the terminal queued stays queued, across the lines.
fn read_pasted() -> io::Result<String> {
    let mut input = terminal::SecretInput::stdin()?;
    let mut pasted = String::new();
    loop {
        let line = input.read_line(PASTE_MAX_BYTES)?;
        let line = line.trim();
        if line.is_empty() {
            return Ok(pasted);
        }
        pasted.push_str(line);
        if pasted.len() > PASTE_MAX_BYTES || PairingToken::parse_pasted(&pasted).is_ok() {
            return Ok(pasted);
        }
    }
}

/// This machine's build as its pairing `Connect` names it (#2031): none
/// when it doesn't read as a version.
fn own_build() -> Option<domain::fleet::MachineVersion> {
    domain::fleet::MachineVersion::parse(build_info::SHOWN.as_str()).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Hub runs that never start or cancel anything.
    struct NoRuns;

    #[async_trait::async_trait]
    impl app::hub_commands::HubRuns for NoRuns {
        async fn going(&self, _plan: &domain::PlanId) -> Option<domain::OperationId> {
            None
        }

        async fn queue(
            &self,
            _plan: &domain::PlanId,
            _asked_by: Option<domain::access::SessionTag>,
        ) -> Result<domain::OperationId, app::hub_commands::HubRunRefused> {
            Err(app::hub_commands::HubRunRefused::Refused)
        }

        async fn cancel(
            &self,
            _operation: &domain::OperationId,
        ) -> Result<(), app::hub_commands::HubCancelRefused> {
            Err(app::hub_commands::HubCancelRefused::Unknown)
        }
    }

    /// Pins a hub at an address nothing answers on in the data folder
    /// `data`, as a pairing does.
    async fn pin_in(data: &Path) {
        use domain::fleet::{Fingerprint, HubPin, TokenTls};

        const KEY: &str = "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a";
        let key = domain::fleet::PublicKey::from_hex(KEY).unwrap();
        FileIdentity::in_data_dir(data)
            .write_pin(&HubPin::new(
                key,
                TokenTls::Pinned(Fingerprint::from_digest([0x5a; 32])),
                key,
                HubAddress::parse("https://127.0.0.1:1").unwrap(),
            ))
            .await
            .unwrap();
    }

    /// This machine's reports on the data folder `data` and `store`, from
    /// the events of `events` since `early` subscribed, woken by `paired`.
    fn reporting_in(
        data: &Path,
        store: &Arc<SqliteStore>,
        events: &Arc<dyn EventBus>,
        early: futures::stream::BoxStream<'static, api::UiEvent>,
        paired: Arc<tokio::sync::Notify>,
    ) -> tokio::task::JoinHandle<()> {
        let config = Arc::new(app::fakes::InMemoryConfigStore::default());
        let listings = Arc::new(app::others_snapshots::ListingsDue::new(
            config.clone(),
            Arc::clone(store) as Arc<dyn app::ports::OperationStore>,
            Arc::default(),
            app::snapshots::ListSnapshots::new(
                Arc::new(app::fakes::ListingEngine::default()),
                Arc::new(SystemClock),
                app::secrets::ResolveRepository::new(Arc::new(app::fakes::FakeSecrets::default())),
                Arc::default(),
            ),
            Arc::new(app::fakes::SeededRandom::new(1)),
            domain::AgentId::from_uuid(domain::Uuid::from_u128(1)),
            Arc::new(SystemClock),
        ));
        tokio::spawn(reporting(
            data.to_owned(),
            Arc::clone(events),
            early,
            Arc::clone(store),
            Maintained {
                config,
                listings,
                leases: Arc::new(MaintenanceLeases::new(
                    Arc::new(FileIdentity::in_data_dir(data)),
                    Arc::<SqliteStore>::clone(store),
                    Arc::new(SystemClock),
                )),
                running: Arc::default(),
                runs: Arc::new(NoRuns),
                paired,
                heard: Arc::default(),
                // A scheduler that passed: the sync isn't held for it.
                pulse: {
                    let pulse = Arc::new(app::pulse::Pulse::new(Arc::new(SystemClock)));
                    pulse.passed();
                    pulse
                },
                notify: None,
            },
            Arc::default(),
            None,
        ))
    }

    /// An operation's start, as the scheduler publishes it.
    fn a_start() -> api::UiEvent {
        api::UiEvent::OperationStarted {
            operation: "0190f3a0-0000-7000-8000-000000000001".to_owned(),
            repository: None,
            started_at: "2027-01-15T08:00:00Z".to_owned(),
        }
    }

    /// Whether `store`'s outbox comes to hold a report within 5 seconds,
    /// `events` publishing an operation's start each time it looks when
    /// `again`.
    async fn kept_within_5_s(store: &SqliteStore, events: &Arc<dyn EventBus>, again: bool) -> bool {
        use app::ports::Outbox as _;

        tokio::time::timeout(std::time::Duration::from_secs(5), async {
            loop {
                if again {
                    events.publish(a_start()).await;
                }
                if !store.unacknowledged(None, 1).await.unwrap().is_empty() {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        })
        .await
        .is_ok()
    }

    /// A paired machine's reporting keeps the start of an operation the
    /// scheduler began before the reporting task first ran, on the events
    /// it was subscribed to before the scheduler started (§7.2).
    #[tokio::test]
    async fn a_start_published_before_reporting_runs_is_kept_for_the_hub() {
        let data = tempfile::tempdir().unwrap();
        platform::agent_id::load_or_create(data.path()).unwrap();
        pin_in(data.path()).await;
        let store = Arc::new(
            SqliteStore::open(&data.path().join("store.db"))
                .await
                .unwrap(),
        );
        let events: Arc<dyn EventBus> = Arc::new(app::event_bus::BroadcastEventBus::new());
        let early = events.subscribe().await;
        let task = reporting_in(data.path(), &store, &events, early, Arc::default());
        events.publish(a_start()).await;
        let kept = kept_within_5_s(&store, &events, false).await;
        task.abort();
        assert!(kept, "the start wasn't kept in the outbox");
    }

    /// A machine its own page pairs reports at once, not at its next look
    /// for a pairing [`PAIRING_POLL`] later: the page's pairing wakes its
    /// reports (decision 193).
    #[tokio::test]
    async fn a_pairing_from_the_page_wakes_the_reports_at_once() {
        let data = tempfile::tempdir().unwrap();
        platform::agent_id::load_or_create(data.path()).unwrap();
        let store = Arc::new(
            SqliteStore::open(&data.path().join("store.db"))
                .await
                .unwrap(),
        );
        let events: Arc<dyn EventBus> = Arc::new(app::event_bus::BroadcastEventBus::new());
        let early = events.subscribe().await;
        let paired = Arc::new(tokio::sync::Notify::new());
        let task = reporting_in(data.path(), &store, &events, early, Arc::clone(&paired));
        // Its first look finds no pairing.
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        pin_in(data.path()).await;
        paired.notify_one();
        let kept = kept_within_5_s(&store, &events, true).await;
        task.abort();
        assert!(kept, "the reports didn't start once the page paired");
    }

    /// A line of the three that carry a time, rendered in English with the
    /// narrow no-break space before `AM` folded to a plain one.
    fn said_in_english(id: MessageId, args: &[(&str, MsgArg)]) -> String {
        let localizer = Localizer::new(&["en-US".parse().expect("a locale")]);
        localizer
            .message(id, args)
            .into_text()
            .replace(['\u{202f}', '\u{a0}'], " ")
    }

    fn at(text: &str) -> Timestamp {
        text.parse().expect("an instant")
    }

    /// `--list` writes a token's lapse time in the person's zone, in
    /// words, with the zone's offset beside it (#1309).
    #[test]
    fn a_token_listed_lapses_at_the_time_in_the_persons_zone_with_its_offset() {
        let zone = domain::TimeZone::get("America/New_York").expect("a zone");
        let (expires, offset) = written_at(at("2026-11-22T11:59:26.17Z"), &zone);
        let args = [
            ("id", text("01a20320")),
            ("expires", expires),
            ("offset", offset),
        ];
        assert_eq!(
            said_in_english(msg::CLI_PAIRING_TOKEN_LISTED, &args),
            "01a20320  usable until November 22, 2026 at 6:59 AM (-05:00)"
        );
    }

    /// The offset beside a time is the zone's at that instant, so one zone
    /// reads -05:00 in winter and -04:00 in summer, and a half-hour zone
    /// keeps its half hour.
    #[test]
    fn the_offset_beside_a_time_is_the_zones_at_that_instant() {
        let read = |zone: &str, instant: &str| {
            let zone = domain::TimeZone::get(zone).expect("a zone");
            let (since, offset) = written_at(at(instant), &zone);
            let args = [
                ("agent_id", text("0190")),
                ("fingerprint", text("FP2F-TBBW-YJDQ-3NF8-A15V")),
                ("since", since),
                ("offset", offset),
                ("hostname", text("e2e laptop")),
            ];
            said_in_english(msg::CLI_PAIRING_TOKEN_WAITING, &args)
        };
        assert_eq!(
            read("America/New_York", "2026-07-04T16:00:00Z"),
            "0190  FP2F-TBBW-YJDQ-3NF8-A15V  waiting since July 4, 2026 at 12:00 PM (-04:00)  e2e laptop"
        );
        assert_eq!(
            read("Asia/Kolkata", "2026-11-22T11:59:26Z"),
            "0190  FP2F-TBBW-YJDQ-3NF8-A15V  waiting since November 22, 2026 at 5:29 PM (+05:30)  e2e laptop"
        );
    }

    /// A zone with no IANA name can't be passed to the formatter, which
    /// then writes UTC's time, so the offset beside it is UTC's too: the
    /// time and its label never disagree.
    #[test]
    fn a_zone_with_no_name_is_read_in_utc_with_utcs_offset() {
        let zone = domain::TimeZone::fixed(domain::Offset::constant(2));
        let (expires, offset) = written_at(at("2026-11-22T11:59:26Z"), &zone);
        let args = [
            ("id", text("01a20320")),
            ("expires", expires),
            ("offset", offset),
        ];
        assert_eq!(
            said_in_english(msg::CLI_PAIRING_TOKEN_LISTED, &args),
            "01a20320  usable until November 22, 2026 at 11:59 AM (+00:00)"
        );
    }

    /// A hub's signed refusal other than one a proof may get is a lost link
    /// whose text still names the hub's code, so the person can report it.
    #[test]
    fn a_refusal_a_proof_cannot_get_is_said_with_the_hubs_code() {
        for name in ["hostname-taken", "generation-lower", "token-used"] {
            let failure = ConnectFailure::Refused(domain::fleet::Refused {
                code: domain::fleet::WireName::parse(name).unwrap(),
                holder: None,
                signature: domain::fleet::Signature::from_bytes([0; 64]).unwrap(),
            });
            let Unconnected::Refused(refusal) = failure.said("https://hub.example") else {
                panic!("{name} is said by its code");
            };
            let text = l10n::Localizer::new(&[]).error(
                refusal.code,
                &refusal.args,
                refusal.detail.as_deref(),
            );
            assert!(text.text().contains(name), "{name}: {text}");
        }
    }

    /// The line `id` says with `args`, in English.
    fn line_in_english(said: &(MessageId, Vec<(&'static str, MsgArg)>)) -> String {
        Localizer::new(&["en-US".parse().expect("a locale")])
            .message(said.0, &said.1)
            .into_text()
    }

    /// `--approve` keeps its words for a machine nobody registered and one
    /// approved already, and refuses a waiting machine whose name a
    /// registered machine holds in words of its own, naming that machine,
    /// and saying the waiting one stays waiting (decision 185).
    #[test]
    fn an_approval_refused_for_a_taken_name_names_the_machine_holding_it() {
        assert_eq!(
            approval_refusal(&ApprovalRefused::Unknown, "laptop").0,
            msg::CLI_PAIRING_TOKEN_APPROVE_UNKNOWN
        );
        assert_eq!(
            approval_refusal(&ApprovalRefused::AlreadyApproved, "laptop").0,
            msg::CLI_PAIRING_TOKEN_APPROVE_ALREADY
        );
        let taken = approval_refusal(
            &ApprovalRefused::HostnameTaken {
                holder: Hostname::parse("LAPTOP").unwrap(),
                last_seen: at("2026-12-10T09:00:00Z"),
            },
            "laptop",
        );
        assert_ne!(taken.0, msg::CLI_PAIRING_TOKEN_APPROVE_UNKNOWN);
        assert_ne!(taken.0, msg::CLI_PAIRING_TOKEN_APPROVE_ALREADY);
        let line = line_in_english(&taken);
        assert!(line.contains("laptop"), "{line}");
        assert!(line.contains("LAPTOP"), "{line}");
    }

    /// Two machines waiting under one name after a recovery are refused at
    /// the terminal, naming it and pointing to the hub's page, where each
    /// shows its machine ID and key (§5, Q7).
    #[test]
    fn a_name_two_waiting_machines_share_is_refused_pointing_to_the_hubs_page() {
        let shared = shared_name_refusal("laptop");
        assert_ne!(shared.0, msg::CLI_PAIRING_TOKEN_APPROVE_UNKNOWN);
        let line = line_in_english(&shared);
        assert!(line.contains("laptop"), "{line}");
        assert!(line.contains("page"), "{line}");
    }

    /// While the daemon holds the data folder, `--forget-computer` is
    /// refused in words of its own, saying what it would have done.
    #[test]
    fn a_running_hub_refuses_to_forget_a_computer_in_words_of_its_own() {
        let forget = TokenAsk::ForgetComputer("e2e-laptop".to_owned());
        assert_eq!(
            daemon_running(&forget),
            msg::CLI_PAIRING_TOKEN_FORGET_DAEMON_RUNNING
        );
    }

    /// A key file refused for its mode is named by its file and its mode as
    /// `chmod` takes it, never in decimal (#1137).
    #[test]
    fn an_exposed_key_file_is_said_by_its_name_and_octal_mode() {
        let said = exposed(&IdentityError::Exposed {
            file: domain::fleet::KeyFile::AgentKey,
            mode: 0o644,
        });
        assert_eq!(
            said,
            Some(vec![
                ("file", MsgArg::Text("machine-key".to_owned())),
                ("mode", MsgArg::Text("0644".to_owned())),
            ])
        );
        assert_eq!(
            exposed(&IdentityError::Damaged {
                file: domain::fleet::KeyFile::AgentKey
            }),
            None
        );
    }

    /// Each way a key file stops the hub's start is said by the message
    /// that names it, and a system's text is escaped.
    #[test]
    fn each_way_the_keys_stop_the_start_has_its_own_message() {
        use domain::fleet::KeyFile;
        let file = KeyFile::HubKey;
        let (id, args) = start_refusal(&HubPairingError::Identity(IdentityError::Damaged { file }));
        assert_eq!(id, msg::CLI_HUB_KEY_FILE_DAMAGED);
        assert_eq!(args, vec![("file", MsgArg::Text("hub-key".to_owned()))]);
        let (id, _) = start_refusal(&HubPairingError::Identity(IdentityError::Exposed {
            file,
            mode: 0o644,
        }));
        assert_eq!(id, msg::CLI_KEY_FILE_EXPOSED);
        let (id, args) = start_refusal(&HubPairingError::Identity(IdentityError::Unavailable {
            file,
            detail: "denied\u{1b}[31m".to_owned(),
        }));
        assert_eq!(id, msg::CLI_HUB_KEY_FILE_UNAVAILABLE);
        assert_eq!(
            args,
            vec![
                ("file", MsgArg::Text("hub-key".to_owned())),
                ("detail", MsgArg::Text("denied\\u{1b}[31m".to_owned())),
            ]
        );
        let (id, _) = start_refusal(&HubPairingError::TokenLife);
        assert_eq!(id, msg::CLI_HUB_KEYS_FAILED);
    }

    /// Approving a machine says each part of its pairing summary, with
    /// counts past the first four, or that it hasn't said (#2218).
    #[test]
    fn approving_says_each_part_of_the_summary_or_that_the_machine_hasnt_said() {
        let summary = |pausing: &[&str], hub_commands, left_out: &[&str]| {
            let aliases = |names: &[&str]| {
                names
                    .iter()
                    .map(|name| domain::RepositoryAlias::parse(name).expect("an alias"))
                    .collect()
            };
            domain::fleet::PairingSummary::new(aliases(pausing), hub_commands, aliases(left_out))
        };
        let names = |names: &str| ("names", MsgArg::Text(names.to_owned()));
        assert_eq!(
            pairing_summary_lines(None),
            [(msg::CLI_PAIRING_TOKEN_APPROVE_SUMMARY_UNKNOWN, vec![])]
        );
        assert_eq!(
            pairing_summary_lines(Some(&summary(&["photos", "docs"], false, &["spare"]))),
            [
                (msg::CLI_PAIRING_TOKEN_APPROVE_SUMMARY_SAID, vec![]),
                (
                    msg::CLI_PAIRING_TOKEN_APPROVE_SUMMARY_PAUSES,
                    vec![names("photos, docs")],
                ),
                (msg::CLI_PAIRING_TOKEN_APPROVE_SUMMARY_COMMANDS_OFF, vec![]),
                (
                    msg::CLI_PAIRING_TOKEN_APPROVE_SUMMARY_LEFT_OUT,
                    vec![names("spare")],
                ),
            ]
        );
        // A machine that asks first says nothing of its configuration's
        // answer, on or off (#2220).
        for offered in [true, false] {
            let asking = summary(&[], offered, &[]).with_consent(true);
            let lines = pairing_summary_lines(Some(&asking));
            assert_eq!(
                lines.get(2),
                Some(&(msg::CLI_PAIRING_TOKEN_APPROVE_SUMMARY_COMMANDS_ASK, vec![])),
                "{offered}"
            );
        }
        let six = ["a", "b", "c", "d", "e", "f"];
        assert_eq!(
            pairing_summary_lines(Some(&summary(&six, true, &six[..5]))),
            [
                (msg::CLI_PAIRING_TOKEN_APPROVE_SUMMARY_SAID, vec![]),
                (
                    msg::CLI_PAIRING_TOKEN_APPROVE_SUMMARY_PAUSES_MORE,
                    vec![names("a, b, c, d"), ("more", MsgArg::Count(2))],
                ),
                (msg::CLI_PAIRING_TOKEN_APPROVE_SUMMARY_COMMANDS_ON, vec![]),
                (
                    msg::CLI_PAIRING_TOKEN_APPROVE_SUMMARY_LEFT_OUT_MORE,
                    vec![names("a, b, c, d"), ("more", MsgArg::Count(1))],
                ),
            ]
        );
        assert_eq!(
            pairing_summary_lines(Some(&summary(&[], true, &[]))),
            [
                (msg::CLI_PAIRING_TOKEN_APPROVE_SUMMARY_SAID, vec![]),
                (msg::CLI_PAIRING_TOKEN_APPROVE_SUMMARY_PAUSES_NONE, vec![]),
                (msg::CLI_PAIRING_TOKEN_APPROVE_SUMMARY_COMMANDS_ON, vec![]),
                (msg::CLI_PAIRING_TOKEN_APPROVE_SUMMARY_LEFT_OUT_NONE, vec![]),
            ]
        );
    }

    /// `pair` settles the hub's commands without asking by the person's own
    /// answer first, whatever the configuration offers, and by the
    /// configuration's only when nobody is asked (decision 260).
    #[test]
    fn the_persons_answer_on_the_hubs_commands_comes_before_the_configurations() {
        for offered in [true, false] {
            for (at_terminal, yes) in [(true, false), (true, true), (false, true), (false, false)] {
                for said in [true, false] {
                    assert_eq!(
                        settled_consent(Some(said), offered, at_terminal, yes),
                        Some(said)
                    );
                }
            }
            assert_eq!(settled_consent(None, offered, true, false), None);
            assert_eq!(settled_consent(None, offered, true, true), Some(offered));
            assert_eq!(settled_consent(None, offered, false, true), Some(offered));
        }
    }

    /// `pair` says each part of what pairing changes on this machine, with
    /// counts past the first four (#2219).
    #[test]
    fn pairing_says_each_part_of_the_machines_own_summary() {
        let summary = |pausing: &[&str], hub_commands, left_out: &[&str]| {
            let aliases = |names: &[&str]| {
                names
                    .iter()
                    .map(|name| domain::RepositoryAlias::parse(name).expect("an alias"))
                    .collect()
            };
            domain::fleet::PairingSummary::new(aliases(pausing), hub_commands, aliases(left_out))
        };
        let names = |names: &str| ("names", MsgArg::Text(names.to_owned()));
        assert_eq!(
            own_summary_lines(&summary(&["photos", "docs"], true, &["spare"]), Some(false)),
            [
                (msg::CLI_PAIR_SUMMARY_PAUSES, vec![names("photos, docs")]),
                (msg::CLI_PAIR_SUMMARY_COMMANDS_OFF, vec![]),
                (msg::CLI_PAIR_SUMMARY_LEFT_OUT, vec![names("spare")]),
            ]
        );
        let six = ["a", "b", "c", "d", "e", "f"];
        assert_eq!(
            own_summary_lines(&summary(&six, false, &six[..5]), Some(true)),
            [
                (
                    msg::CLI_PAIR_SUMMARY_PAUSES_MORE,
                    vec![names("a, b, c, d"), ("more", MsgArg::Count(2))],
                ),
                (msg::CLI_PAIR_SUMMARY_COMMANDS_ON, vec![]),
                (
                    msg::CLI_PAIR_SUMMARY_LEFT_OUT_MORE,
                    vec![names("a, b, c, d"), ("more", MsgArg::Count(1))],
                ),
            ]
        );
        assert_eq!(
            own_summary_lines(&summary(&[], true, &[]), None),
            [
                (msg::CLI_PAIR_SUMMARY_PAUSES_NONE, vec![]),
                (msg::CLI_PAIR_SUMMARY_COMMANDS_ASKED, vec![]),
                (msg::CLI_PAIR_SUMMARY_LEFT_OUT_NONE, vec![]),
            ]
        );
    }

    /// A registry the hub can't read stops its start with the message that
    /// names the registry, not the keys, and the database's text escaped.
    #[test]
    fn a_registry_that_stops_the_start_is_said_as_the_registry() {
        let (id, args) = start_refusal(&HubPairingError::Registry(StoreError::Unavailable {
            detail: "locked\u{1b}[31m".to_owned(),
        }));
        assert_eq!(id, msg::CLI_HUB_REGISTRY_FAILED);
        assert_eq!(
            args,
            vec![("detail", MsgArg::Text("locked\\u{1b}[31m".to_owned()))]
        );
        let (id, args) = start_refusal(&HubPairingError::Registry(StoreError::Corrupt {
            detail: "a row".to_owned(),
        }));
        assert_eq!(id, msg::CLI_HUB_REGISTRY_FAILED);
        assert_eq!(args, vec![("detail", MsgArg::Text("a row".to_owned()))]);
    }

    /// A machine pinned to another hub is told so in words of their own,
    /// naming both hubs' key fingerprints and the command that leaves the
    /// hub it pins, never in the error's debug text (#1637; decision 169).
    #[test]
    fn a_pin_on_another_hub_names_both_keys_and_the_way_out() {
        let key = |byte| domain::fleet::PublicKey::from_bytes([byte; 32]).expect("a key");
        let failure = app::pairing::PairFailure::Pairing(AgentPairingError::PinnedToAnotherHub {
            pinned: key(7),
            token: key(9),
        });
        let Unpaired::Refused(refusal) = failure.said("https://hub.example") else {
            panic!("a pin on another hub is said by its code");
        };
        assert_ne!(refusal.code, api::ErrorCode::Unknown);
        assert_eq!(refusal.detail, None);
        let localizer = Localizer::new(&["en-US".parse().expect("a locale")]);
        let said = refusal_line(&localizer, refusal.code, &refusal.args, None);
        for expected in [
            Fingerprint::of_key(&key(7)).to_string(),
            Fingerprint::of_key(&key(9)).to_string(),
            "ladderback unpair".to_owned(),
        ] {
            assert!(said.contains(&expected), "{expected}: {said}");
        }
    }

    /// The database in the data folder `data`, holding a machine paired with
    /// this one under the ID `id`, written as the hub's registry keeps it:
    /// one whose ID isn't an agent ID can't be read.
    async fn store_holding(data: &Path, id: Option<&str>) -> SqliteStore {
        use sqlx::{ConnectOptions as _, Connection as _};

        let path = data.join(DATABASE_FILE);
        let store = SqliteStore::open(&path).await.unwrap();
        if let Some(id) = id {
            let mut raw = sqlx::sqlite::SqliteConnectOptions::new()
                .filename(&path)
                .connect()
                .await
                .unwrap();
            sqlx::query(
                "INSERT INTO machines (id, pubkey, hostname, hostname_key, status, status_at,
                     counter, last_seen)
                   VALUES (?1,
                     x'd75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a',
                     'laptop', 'laptop', 'approved', 10, '00000000000000000000', 20)",
            )
            .bind(id)
            .execute(&mut raw)
            .await
            .unwrap();
            raw.close().await.unwrap();
        }
        store
    }

    /// A machine that a machine is paired with serves as a hub as
    /// `ladderback pair` judges it, whatever its config.toml says, since
    /// that machine keeps its hub mode on (I10; decision 167).
    #[tokio::test]
    async fn i10_a_machine_another_is_paired_with_serves_as_a_hub() {
        let alone = tempfile::tempdir().unwrap();
        let store = store_holding(alone.path(), None).await;
        assert_eq!(
            serves_as_hub(&store, alone.path(), None).await.ok(),
            Some(false),
            "no machine is paired with it"
        );
        let paired = tempfile::tempdir().unwrap();
        let store =
            store_holding(paired.path(), Some("00000000-0000-0000-0000-000000000001")).await;
        assert_eq!(
            serves_as_hub(&store, paired.path(), None).await.ok(),
            Some(true)
        );
    }

    /// Before it asks the person, `ladderback pair` knows a machine that
    /// others are paired with by its database alone, which it neither makes
    /// nor takes for one while it can't read it (I10; #2219).
    #[tokio::test]
    async fn i10_a_machine_others_are_paired_with_is_known_before_pair_asks() {
        let data = tempfile::tempdir().unwrap();
        assert!(!known_to_serve_machines(data.path()).await, "no database");
        assert!(!data.path().join(DATABASE_FILE).exists(), "none is made");
        let _alone = store_holding(data.path(), None).await;
        assert!(!known_to_serve_machines(data.path()).await, "none paired");
        let paired = tempfile::tempdir().unwrap();
        let _store =
            store_holding(paired.path(), Some("00000000-0000-0000-0000-000000000001")).await;
        assert!(known_to_serve_machines(paired.path()).await);
    }

    /// A machine whose registry of paired machines can't be read serves as
    /// a hub as `ladderback pair` judges it while its hub key shows it was
    /// one, as hub mode is kept on (I10; decision 167).
    #[tokio::test]
    async fn i10_a_registry_that_cant_be_read_serves_as_a_hub_while_the_hub_key_is_there() {
        let data = tempfile::tempdir().unwrap();
        let store = store_holding(data.path(), Some("not an agent ID")).await;
        assert_eq!(
            serves_as_hub(&store, data.path(), None).await.ok(),
            Some(false),
            "a machine that never was a hub"
        );
        std::fs::write(data.path().join(KeyFile::HubKey.file_name()), b"").unwrap();
        assert_eq!(
            serves_as_hub(&store, data.path(), None).await.ok(),
            Some(true),
            "a machine that was a hub"
        );
    }

    /// `ladderback pair` judges hub mode by config.toml: on when it turns
    /// hub mode on, off when there is none, and unknown, so refused, when
    /// it is there and can't be used (I10).
    #[tokio::test]
    async fn i10_a_config_toml_that_cant_be_used_leaves_hub_mode_unknown() {
        let data = tempfile::tempdir().unwrap();
        let store = store_holding(data.path(), None).await;
        let config = data.path().join("config.toml");
        assert_eq!(
            serves_as_hub(&store, data.path(), Some(&config)).await.ok(),
            Some(false),
            "no config.toml"
        );
        std::fs::write(&config, "schema = 1\n\n[serve]\nhub = true\n").unwrap();
        assert_eq!(
            serves_as_hub(&store, data.path(), Some(&config)).await.ok(),
            Some(true),
            "hub mode on"
        );
        std::fs::write(&config, "schema = 1\n\n[serve\nhub = true\n").unwrap();
        assert!(
            serves_as_hub(&store, data.path(), Some(&config))
                .await
                .is_err(),
            "a config.toml that can't be used"
        );
    }
}
