//! The user's service manager (operations §12): a systemd user unit on
//! Linux, a launchd agent on macOS, behind `app`'s `ServiceManager` port.
//!
//! The service file is written here, from a template with two inputs: the
//! program's path, and on macOS the home folder its log goes in. Both are
//! [`ServicePath`]s, absolute, text, with no `..`, no control character and
//! no quote or backslash, and each is quoted by its file's own rules
//! (`files`). Nothing of the environment goes into the file, so no secret
//! can (I4). A file at the service file's place is replaced or removed only
//! when it is a file with the template's mark line: one written by hand, or
//! systemd's mask, is left as it is.
//!
//! The manager is run as `systemctl --user …` or `launchctl …`, and asked
//! whether the user lingers as `loginctl show-user …`, by name from the
//! `PATH`, as a shell would, with an environment of only the variables it
//! needs to find the user's manager and speak the user's language
//! ([`Environment`]), through the spawn gate (decision 58), with argv only.

mod files;
pub(crate) mod manager;
mod notices;
mod program;

use std::ffi::OsString;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;

use app::ports::{Installed, Removed, ServiceError, ServiceManager, ServiceProblem};
use async_trait::async_trait;
use domain::service::ServicePath;

use files::{LAUNCHD_MARK, SYSTEMD_MARK};
pub use files::{launchd_plist, systemd_unit};
pub use manager::Environment;
pub use notices::SystemdNotices;
pub use program::program_path;

/// The unit's name under systemd.
pub const SYSTEMD_UNIT: &str = "ladderback.service";

/// The agent's label under launchd, and its plist's name without `.plist`.
pub const LAUNCHD_LABEL: &str = "io.github.nledford.ladderback";

/// How long the manager's program may take to answer one call that doesn't
/// wait for the service to stop. `systemctl` waits 25 s for an answer from
/// the manager itself.
const MANAGER_LIMIT: Duration = Duration::from_secs(30);

/// How long the service manager gives the agent to stop before it sends
/// SIGKILL: the service file's `TimeoutStopSec` and `ExitTimeOut`. Longer
/// than the agent's own limit on its stop, 65 s, so the manager never cuts a
/// stop short (decision 92, #543).
pub const KILL_AFTER: Duration = Duration::from_secs(75);

/// How long systemd waits for the agent to feed its watchdog before it
/// stops it, with SIGTERM, and starts it again: the unit's `WatchdogSec`
/// (§16, decision 201). The agent feeds it while its scheduler passes, at
/// least twice within it, and it outlasts a feed and the agent's whole stop
/// together, so a stop the agent makes of itself, which feeds no more, is
/// never cut short (`src/shutdown.rs` checks both). launchd has none.
pub const WATCHDOG: Duration = Duration::from_secs(90);

/// How long systemd waits for the agent to say it is ready, at its
/// scheduler's first pass, before it stops it and, by `Restart=always`,
/// starts it again 10 s later: the unit's `TimeoutStartSec` (decision 201).
/// It outlasts the longest way to that pass, 2 minutes for the keyring
/// service (decision 116), 2 for the network, a minute for each `command`
/// secret of the first plan, and the store's migrations, so a start that
/// passes it hung.
pub const START_LIMIT: Duration = Duration::from_mins(15);

/// The status the agent exits with after an orderly stop asked for as a
/// restart (EX_TEMPFAIL). The managers start the agent again after any exit
/// they didn't ask for (#1035); this status is the one `SuccessExitStatus=`
/// keeps from marking the systemd unit failed (decision 94).
pub const RESTART_STATUS: u8 = 75;

/// The argument the service files pass after `serve`: it tells the agent a
/// service manager runs it and starts it again after a restart, so Settings
/// offers one (decision 94).
pub const SERVICE_MANAGED: &str = "--service-managed";

/// The exit codes of `launchctl print` for an agent that isn't loaded: 113
/// ("Could not find service"), and 3 (`ESRCH`, "No such process") from
/// older releases.
const NOT_LOADED: [i32; 2] = [113, 3];

/// How often launchd is asked whether an agent it was told to stop is gone.
const STOP_CHECK_EVERY: Duration = Duration::from_millis(100);

/// How long a service told to stop may take to go: [`KILL_AFTER`], the
/// time to reap the program after the manager's SIGKILL, and some to spare.
/// `systemctl stop` and `disable --now` return only once the unit has
/// stopped, so each is given this, not [`MANAGER_LIMIT`]. launchd's
/// `bootout` returns once launchd has sent the agent's program SIGTERM, not
/// once it has ended, and launchd keeps the label, refusing a `bootstrap`
/// of it ("Bootstrap failed: 5: Input/output error"), until it has: an agent
/// still loaded after this is one launchd will not let go of.
const STOP_LIMIT: Duration = Duration::from_secs(85);

/// How much of a file at the service file's place is read to find the mark
/// line, which the template puts in its first few lines.
const MARK_WITHIN: u64 = 4096;

/// Why there is no service manager to install a service with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unavailable {
    /// The program runs as root (its effective user ID is 0), as under
    /// `sudo`: the service would be root's, with root's files, not the
    /// user's it was meant for.
    AsRoot,
    /// No home folder: `HOME` is unset, empty, or not a path a service file
    /// may name.
    NoHome,
    /// This platform has no manager Ladderback knows.
    Unsupported,
}

/// What is at the service file's place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Found {
    Nothing,
    /// A file with the template's mark line: `install-service` wrote it.
    Ours,
    /// Anything else: a file without the mark line, a link, a folder.
    NotOurs,
}

/// Which manager, and what it needs.
#[derive(Clone, Debug)]
enum Kind {
    Systemd,
    Launchd {
        /// The user's ID: the agent lives in the `gui/<uid>` domain.
        uid: u32,
        /// Where the agent's log goes.
        log: ServicePath,
        /// How an agent told to stop is waited for.
        stop: StopWait,
    },
}

/// The service of one user's service manager.
#[derive(Clone, Debug)]
pub struct UserService {
    kind: Kind,
    /// The unit's name or the agent's label.
    name: String,
    /// The service file.
    file: PathBuf,
    environment: Environment,
    limit: Duration,
}

/// How an agent launchd was told to stop is waited for: checked `every`
/// so often, for `limit` at most.
#[derive(Clone, Copy, Debug)]
struct StopWait {
    every: Duration,
    limit: Duration,
}

impl UserService {
    /// This platform's manager for the user whose environment `env` reads,
    /// and the variables `vars` the manager is run with, before
    /// [`Environment`] keeps the ones it needs.
    ///
    /// # Errors
    ///
    /// The program runs as root, there is no home folder, or the platform
    /// has no manager Ladderback knows.
    pub fn of_this_platform(
        env: impl Fn(&str) -> Option<OsString>,
        vars: impl IntoIterator<Item = (OsString, OsString)>,
    ) -> Result<Self, Unavailable> {
        #[cfg(unix)]
        let as_root = nix::unistd::geteuid().is_root();
        #[cfg(not(unix))]
        let as_root = false;
        Self::of_platform(env, vars, as_root)
    }

    /// [`Self::of_this_platform`], for a program that runs as root when
    /// `as_root`.
    fn of_platform(
        env: impl Fn(&str) -> Option<OsString>,
        vars: impl IntoIterator<Item = (OsString, OsString)>,
        as_root: bool,
    ) -> Result<Self, Unavailable> {
        if as_root {
            return Err(Unavailable::AsRoot);
        }
        let home = env("HOME")
            .and_then(|home| ServicePath::parse(Path::new(&home)).ok())
            .ok_or(Unavailable::NoHome)?;
        let environment = Environment::keeping(vars);
        if cfg!(target_os = "macos") {
            #[cfg(unix)]
            let uid = nix::unistd::getuid().as_raw();
            #[cfg(not(unix))]
            let uid = 0;
            Self::launchd(&home, LAUNCHD_LABEL, uid, environment)
        } else if cfg!(target_os = "linux") {
            // A relative XDG_CONFIG_HOME is ignored, as the specification says.
            let config = env("XDG_CONFIG_HOME")
                .map(PathBuf::from)
                .filter(|dir| dir.is_absolute())
                .unwrap_or_else(|| Path::new(home.as_str()).join(".config"));
            Ok(Self::systemd(
                &config.join("systemd/user"),
                SYSTEMD_UNIT,
                environment,
            ))
        } else {
            Err(Unavailable::Unsupported)
        }
    }

    /// A systemd user unit named `name`, whose file goes in `unit_folder`.
    pub fn systemd(unit_folder: &Path, name: &str, environment: Environment) -> Self {
        Self {
            kind: Kind::Systemd,
            name: name.to_owned(),
            file: unit_folder.join(name),
            environment,
            limit: MANAGER_LIMIT,
        }
    }

    /// A launchd agent labeled `label` in `gui/<uid>`, whose plist goes in
    /// `home/Library/LaunchAgents` and log in `home/Library/Logs`.
    ///
    /// # Errors
    ///
    /// The home folder's log path can't be named by a service file.
    pub fn launchd(
        home: &ServicePath,
        label: &str,
        uid: u32,
        environment: Environment,
    ) -> Result<Self, Unavailable> {
        let home = Path::new(home.as_str());
        let log = ServicePath::parse(&home.join("Library/Logs/ladderback.log"))
            .map_err(|_| Unavailable::NoHome)?;
        Ok(Self {
            kind: Kind::Launchd {
                uid,
                log,
                stop: StopWait {
                    every: STOP_CHECK_EVERY,
                    limit: STOP_LIMIT,
                },
            },
            name: label.to_owned(),
            file: home
                .join("Library/LaunchAgents")
                .join(format!("{label}.plist")),
            environment,
            limit: MANAGER_LIMIT,
        })
    }

    /// The same service, with `limit` for each call of the manager that
    /// doesn't wait for the service to stop.
    #[must_use]
    pub fn with_limit(self, limit: Duration) -> Self {
        Self { limit, ..self }
    }

    /// The service file.
    pub fn file(&self) -> &Path {
        &self.file
    }

    /// Whether to tell the user how to keep the service running while they
    /// are logged out (`loginctl enable-linger`, #546). systemd stops a
    /// user's services when the user's last session ends, unless the user
    /// lingers, so it tells unless `loginctl show-user <uid> -p Linger`
    /// says `Linger=yes`: a check that can't say (`loginctl` isn't on the
    /// `PATH`, fails, or doesn't answer within the limit) tells too. A
    /// launchd agent has no lingering to tell of, and nothing is asked.
    pub async fn should_hint_lingering(&self) -> bool {
        match self.kind {
            Kind::Systemd => {}
            Kind::Launchd { .. } => return false,
        }
        #[cfg(unix)]
        let uid = nix::unistd::getuid().as_raw();
        #[cfg(not(unix))]
        let uid = 0;
        let args: [OsString; 4] = [
            "show-user".into(),
            uid.to_string().into(),
            "-p".into(),
            "Linger".into(),
        ];
        let lingers = match manager::run("loginctl", &args, &self.environment, self.limit).await {
            Ok(manager::Ended::Succeeded { out }) => out.lines().any(|line| line == "Linger=yes"),
            Ok(manager::Ended::Failed { .. }) | Err(_) => false,
        };
        !lingers
    }

    /// Whether the person must grant the installed program Full Disk Access
    /// for its backups to read everything (§16, decision 115): a launchd
    /// agent on macOS, where nothing can ask for the grant; never a systemd
    /// service.
    pub fn needs_full_disk_access(&self) -> bool {
        matches!(self.kind, Kind::Launchd { .. })
    }

    /// The process the manager runs the service in, as `systemctl --user
    /// show -p MainPID` or `launchctl print` names it: `None` when it runs
    /// none, or the manager can't say (#459).
    pub async fn process(&self) -> Option<u32> {
        let (program, args): (_, Vec<OsString>) = match &self.kind {
            Kind::Systemd => (
                "systemctl",
                Vec::from(
                    ["--user", "show", "-p", "MainPID", "--value", &self.name].map(OsString::from),
                ),
            ),
            Kind::Launchd { uid, .. } => (
                "launchctl",
                vec!["print".into(), format!("gui/{uid}/{}", self.name).into()],
            ),
        };
        let Ok(manager::Ended::Succeeded { out }) =
            manager::run(program, &args, &self.environment, self.limit).await
        else {
            return None;
        };
        let named = match self.kind {
            // systemd names 0 for a unit that runs no process.
            Kind::Systemd => Some(out.trim()),
            // The agent's own `pid`, at the top level of what `print` says,
            // one tab in; an agent launchd has loaded but not running has none.
            Kind::Launchd { .. } => out.lines().find_map(|line| line.strip_prefix("\tpid = ")),
        };
        named?.parse().ok().filter(|pid| *pid != 0)
    }
}

#[async_trait]
impl ServiceManager for UserService {
    async fn install(&self, program: &ServicePath) -> Result<Installed, ServiceError> {
        match &self.kind {
            Kind::Systemd => {
                let installed = self.prepare(program).await?;
                self.start().await?;
                Ok(installed)
            }
            Kind::Launchd { uid, log, stop } => {
                let replaced = match self.found()? {
                    Found::Nothing => false,
                    Found::Ours => true,
                    Found::NotOurs => return Err(self.error(ServiceProblem::NotOurs)),
                };
                let agent = format!("gui/{uid}/{}", self.name);
                self.boot_out(&agent, *stop).await?;
                self.write(&launchd_plist(&self.name, program, log))?;
                self.call("launchctl", &["enable", &agent]).await?;
                let file = self.file.clone().into_os_string();
                self.call_os(
                    "launchctl",
                    vec!["bootstrap".into(), format!("gui/{uid}").into(), file],
                )
                .await?;
                Ok(Installed {
                    file: self.file.clone(),
                    replaced,
                    restart_uses_file: true,
                })
            }
        }
    }

    async fn prepare(&self, program: &ServicePath) -> Result<Installed, ServiceError> {
        let replaced = match self.found()? {
            Found::Nothing => false,
            Found::Ours => true,
            Found::NotOurs => return Err(self.error(ServiceProblem::NotOurs)),
        };
        let restart_uses_file = match &self.kind {
            Kind::Systemd => {
                self.write(&systemd_unit(program))?;
                self.call("systemctl", &["--user", "daemon-reload"]).await?;
                let file = self.file.clone().into_os_string();
                self.call_os("systemctl", vec!["--user".into(), "enable".into(), file])
                    .await?;
                true
            }
            Kind::Launchd { uid, log, .. } => {
                let agent = format!("gui/{uid}/{}", self.name);
                let plist = launchd_plist(&self.name, program, log);
                // launchd keeps the job it loaded at bootstrap: it uses the
                // new plist on a restart only when the running agent loaded
                // the same one, so the old file already matches it.
                let same = std::fs::read_to_string(&self.file).is_ok_and(|old| old == plist);
                self.write(&plist)?;
                self.call("launchctl", &["enable", &agent]).await?;
                same
            }
        };
        Ok(Installed {
            file: self.file.clone(),
            replaced,
            restart_uses_file,
        })
    }

    async fn start(&self) -> Result<(), ServiceError> {
        match &self.kind {
            Kind::Systemd => {
                // The stop is waited for (#542); the start isn't: a
                // `Type=notify` start lasts until the agent's scheduler first
                // passes, and never ends for an agent refused the data folder
                // another Ladderback holds (decision 201).
                self.call_stopping("systemctl", &["--user", "stop", &self.name])
                    .await?;
                self.call("systemctl", &["--user", "start", "--no-block", &self.name])
                    .await?;
            }
            Kind::Launchd { uid, stop, .. } => {
                let agent = format!("gui/{uid}/{}", self.name);
                self.boot_out(&agent, *stop).await?;
                let file = self.file.clone().into_os_string();
                self.call_os(
                    "launchctl",
                    vec!["bootstrap".into(), format!("gui/{uid}").into(), file],
                )
                .await?;
            }
        }
        Ok(())
    }

    async fn remove(&self) -> Result<Removed, ServiceError> {
        match self.found()? {
            Found::Nothing => {
                return Ok(Removed::NotInstalled {
                    file: self.file.clone(),
                });
            }
            Found::Ours => {}
            Found::NotOurs => return Err(self.error(ServiceProblem::NotOurs)),
        }
        match &self.kind {
            Kind::Systemd => {
                self.call_stopping("systemctl", &["--user", "disable", "--now", &self.name])
                    .await?;
                self.remove_file()?;
                self.call("systemctl", &["--user", "daemon-reload"]).await?;
            }
            Kind::Launchd { uid, stop, .. } => {
                let agent = format!("gui/{uid}/{}", self.name);
                self.boot_out(&agent, *stop).await?;
                self.remove_file()?;
            }
        }
        // A temporary file an install that stopped part way left beside it.
        match std::fs::remove_file(self.temporary()) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(self.file_error(&error)),
        }
        Ok(Removed::Removed {
            file: self.file.clone(),
        })
    }
}

impl UserService {
    fn error(&self, problem: ServiceProblem) -> ServiceError {
        ServiceError {
            file: self.file.clone(),
            problem,
        }
    }

    fn file_error(&self, error: &std::io::Error) -> ServiceError {
        self.error(ServiceProblem::File {
            detail: error.to_string(),
        })
    }

    /// What is at the service file's place. A link is never followed: a
    /// link, systemd's mask among them, is not a file `install-service`
    /// wrote.
    fn found(&self) -> Result<Found, ServiceError> {
        let metadata = match std::fs::symlink_metadata(&self.file) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Found::Nothing);
            }
            Err(error) => return Err(self.file_error(&error)),
        };
        if !metadata.is_file() {
            return Ok(Found::NotOurs);
        }
        let mut head = Vec::new();
        std::fs::File::open(&self.file)
            .and_then(|file| file.take(MARK_WITHIN).read_to_end(&mut head))
            .map_err(|error| self.file_error(&error))?;
        let (mark, line) = match self.kind {
            Kind::Systemd => (SYSTEMD_MARK, 0),
            Kind::Launchd { .. } => (LAUNCHD_MARK, 2),
        };
        if String::from_utf8_lossy(&head).lines().nth(line) == Some(mark) {
            Ok(Found::Ours)
        } else {
            Ok(Found::NotOurs)
        }
    }

    /// The file a write goes to before it is renamed over the service file.
    fn temporary(&self) -> PathBuf {
        let name = self.file.file_name().unwrap_or_default().to_string_lossy();
        self.file.with_file_name(format!(".{name}.tmp"))
    }

    /// Writes `text` to a new file beside the service file and renames it
    /// over it: a link at the service file's place is replaced, never
    /// written through. The new file is its user's alone until it is
    /// written, then 0644 whatever the umask: whoever could write it could
    /// change what the service runs as its user. A write that stops part way
    /// takes its new file with it.
    fn write(&self, text: &str) -> Result<(), ServiceError> {
        let folder = self.file.parent().unwrap_or(Path::new("/"));
        // A folder it makes is its user's alone, as the XDG base directory
        // specification asks; one already there keeps its mode.
        let mut folders = std::fs::DirBuilder::new();
        folders.recursive(true);
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut folders, 0o700);
        folders
            .create(folder)
            .map_err(|error| self.file_error(&error))?;
        let temporary = self.temporary();
        match std::fs::remove_file(&temporary) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(self.file_error(&error)),
        }
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        // Opened and closed while no child starts: one forked meanwhile
        // would hold it (decision 58). The outer result is the opening, the
        // inner one what came after it.
        let filled = spawn_gate::hold(|| {
            let mut file = options.open(&temporary)?;
            Ok(
                std::io::Write::write_all(&mut file, text.as_bytes()).and_then(|()| {
                    #[cfg(unix)]
                    file.set_permissions(std::os::unix::fs::PermissionsExt::from_mode(0o644))?;
                    Ok(())
                }),
            )
        })
        .map_err(|error: std::io::Error| self.file_error(&error))?;
        if let Err(error) = filled.and_then(|()| std::fs::rename(&temporary, &self.file)) {
            // Best effort: the error said is the write's, not this one's.
            let _ = std::fs::remove_file(&temporary);
            return Err(self.file_error(&error));
        }
        Ok(())
    }

    fn remove_file(&self) -> Result<(), ServiceError> {
        std::fs::remove_file(&self.file).map_err(|error| self.file_error(&error))
    }

    /// Whether launchd has `agent` loaded. `print` says "not loaded" by
    /// ending with [`NOT_LOADED`]; any other failure is a refusal, so a
    /// manager that can't answer never lets the file of a running agent go.
    async fn loaded(&self, agent: &str) -> Result<bool, ServiceError> {
        let args: [OsString; 2] = ["print".into(), agent.into()];
        match manager::run("launchctl", &args, &self.environment, self.limit)
            .await
            .map_err(|problem| self.error(problem))?
        {
            manager::Ended::Succeeded { .. } => Ok(true),
            manager::Ended::Failed {
                code: Some(code), ..
            } if NOT_LOADED.contains(&code) => Ok(false),
            manager::Ended::Failed { said, .. } => {
                Err(self.error(ServiceProblem::ManagerRefused {
                    command: manager::shown("launchctl", &args),
                    said,
                }))
            }
        }
    }

    /// Has launchd stop `agent` when it has it loaded, then waits until it
    /// no longer knows it: `bootout` returns before the agent's program has
    /// ended, and launchd refuses a `bootstrap` of the label until it has.
    /// It asks every `stop.every`, for `stop.limit` at most; an agent still
    /// loaded then is [`ServiceProblem::StillStopping`]. An agent launchd is
    /// still letting go of, as a rerun after that finds it, is booted out
    /// again: launchd answers that `bootout` with 0 too.
    async fn boot_out(&self, agent: &str, stop: StopWait) -> Result<(), ServiceError> {
        if !self.loaded(agent).await? {
            return Ok(());
        }
        let bootout = ["bootout", agent];
        self.call("launchctl", &bootout).await?;
        let deadline = tokio::time::Instant::now() + stop.limit;
        while self.loaded(agent).await? {
            if tokio::time::Instant::now() >= deadline {
                return Err(self.error(ServiceProblem::StillStopping {
                    command: manager::shown("launchctl", &bootout.map(OsString::from)),
                    seconds: stop.limit.as_secs(),
                }));
            }
            tokio::time::sleep(stop.every).await;
        }
        Ok(())
    }

    async fn call(&self, program: &str, args: &[&str]) -> Result<(), ServiceError> {
        self.call_os(program, args.iter().map(OsString::from).collect())
            .await
    }

    /// [`Self::call`], for a call that returns only once the service has
    /// stopped: it is given [`STOP_LIMIT`].
    async fn call_stopping(&self, program: &str, args: &[&str]) -> Result<(), ServiceError> {
        let args = args.iter().map(OsString::from).collect();
        self.call_within(program, args, STOP_LIMIT).await
    }

    /// Runs the manager's `program` with `args`; an error is a refusal.
    async fn call_os(&self, program: &str, args: Vec<OsString>) -> Result<(), ServiceError> {
        self.call_within(program, args, self.limit).await
    }

    async fn call_within(
        &self,
        program: &str,
        args: Vec<OsString>,
        limit: Duration,
    ) -> Result<(), ServiceError> {
        match manager::run(program, &args, &self.environment, limit).await {
            Ok(manager::Ended::Succeeded { .. }) => Ok(()),
            Ok(manager::Ended::Failed { said, .. }) => {
                Err(self.error(ServiceProblem::ManagerRefused {
                    command: manager::shown(program, &args),
                    said,
                }))
            }
            Err(problem) => Err(self.error(problem)),
        }
    }
}

#[cfg(test)]
#[cfg(unix)]
mod tests;
