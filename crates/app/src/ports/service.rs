use std::path::PathBuf;

use async_trait::async_trait;
use domain::service::ServicePath;

/// The user's service manager (operations §12): systemd's user manager on
/// Linux, launchd on macOS. It keeps the service file and runs what the file
/// names in the background, now and from each login on. The service runs
/// `program serve` and nothing else; its file names no secret, and the
/// manager is never handed one (I4).
///
/// Contract (checked by `contract::service`):
/// - after [`install`](Self::install) the service runs, and its file names
///   the program and `serve`;
/// - [`prepare`](Self::prepare) writes the new file without stopping or
///   starting the service, and [`start`](Self::start) stops the old one and
///   starts the file `prepare` wrote;
/// - when `prepare` says `restart_uses_file`, a restart of the running
///   service after `prepare` uses the new file, so the service's own exit
///   and restart replaces it without `start`;
/// - installing over an installed service replaces its file and starts it
///   again: one service runs, and it runs the new file;
/// - after [`remove`](Self::remove) the service does not run and its file is
///   gone; removing a service that is not installed is
///   [`Removed::NotInstalled`], not an error, and asks the manager nothing;
/// - a manager that refuses is a [`ServiceError`] with its words.
///
/// Neither replaces nor removes a file at the service file's place that
/// `install-service` didn't write ([`ServiceProblem::NotOurs`]).
#[async_trait]
pub trait ServiceManager: Send + Sync {
    /// Writes the service file for `program`, replacing an installed
    /// service's own, and tells the manager about the new file without
    /// stopping or starting the service. `replaced` says whether an
    /// installed service's file was replaced.
    async fn prepare(&self, program: &ServicePath) -> Result<Installed, ServiceError>;

    /// Stops the service if it runs and starts it on the file
    /// [`prepare`](Self::prepare) wrote.
    async fn start(&self) -> Result<(), ServiceError>;

    /// Writes the service file for `program` and starts the service at once,
    /// stopping an installed service first.
    async fn install(&self, program: &ServicePath) -> Result<Installed, ServiceError> {
        let installed = self.prepare(program).await?;
        self.start().await?;
        Ok(installed)
    }

    /// Has the manager stop the service, and removes its file.
    async fn remove(&self) -> Result<Removed, ServiceError>;
}

/// What an install did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Installed {
    /// The service file.
    pub file: PathBuf,
    /// Whether a service was installed before, and is replaced.
    pub replaced: bool,
    /// Whether the manager uses the new file when the running service
    /// restarts itself after `prepare`, without [`ServiceManager::start`]
    /// stopping it. false asks for `start` to load the file (launchd keeps
    /// its loaded job until bootout and bootstrap while the new file differs).
    pub restart_uses_file: bool,
}

/// What a removal did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Removed {
    /// The service was stopped and its file removed.
    Removed { file: PathBuf },
    /// There was no service file: nothing was asked of the manager.
    NotInstalled { file: PathBuf },
}

/// Why an install or a removal did not finish. What was done before it
/// stays done: a file written stays written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServiceError {
    /// The service file.
    pub file: PathBuf,
    pub problem: ServiceProblem,
}

/// What went wrong, with the platform's own words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ServiceProblem {
    /// The service file couldn't be read, written or removed.
    File { detail: String },
    /// The manager's program could not be started. `command` is the command
    /// line, as a person would type it.
    ManagerMissing { command: String, detail: String },
    /// The manager's program ended with an error; `said` is what it printed
    /// on its standard error, perhaps cut short.
    ManagerRefused { command: String, said: String },
    /// The manager's program had not ended after `seconds`, and was stopped.
    ManagerSilent { command: String, seconds: u64 },
    /// The manager was asked to stop the service with `command`, and still
    /// had it after `seconds`. The service file was left as it was, and an
    /// install started no new service.
    StillStopping { command: String, seconds: u64 },
    /// The file at the service file's place was not written by
    /// `install-service`: a unit written by hand, or a link such as
    /// systemd's mask. It is left as it is, and the manager asked nothing.
    NotOurs,
}

/// What the daemon tells the service manager that runs it (operations §12;
/// §16, decision 201): that it is ready, once its scheduler has passed, and
/// that it is still alive, which feeds the manager's watchdog. systemd's
/// notification socket on Linux; launchd has no watchdog and is told
/// nothing.
///
/// Contract (checked by `contract::service_notices`):
/// - each notice told is heard by the manager, in the order it was told;
/// - [`watchdog`](Self::watchdog) is how long the manager waits for the
///   next [`Notice::Alive`] before it restarts the service, `None` when it
///   keeps no watchdog for this process;
/// - a manager that can't be reached is a [`NotHeard`] with the platform's
///   words, and the notice is lost: a later one is tried afresh.
pub trait ServiceNotices: Send + Sync {
    /// Tells the manager `notice`. It never waits for the manager: a manager
    /// that can't take it now hasn't heard it.
    fn tell(&self, notice: Notice) -> Result<(), NotHeard>;

    /// How long the manager waits for the next [`Notice::Alive`] before it
    /// restarts the service; `None` when it keeps no watchdog for it.
    fn watchdog(&self) -> Option<domain::SignedDuration>;
}

/// What the daemon tells its service manager.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Notice {
    /// The daemon is ready: its scheduler has passed. systemd's `READY=1`,
    /// which ends the service's start and starts its watchdog.
    Ready,
    /// The daemon is alive: its scheduler passes. systemd's `WATCHDOG=1`,
    /// which feeds its watchdog.
    Alive,
}

/// The manager didn't hear a notice; `detail` is the platform's words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotHeard {
    pub detail: String,
}
