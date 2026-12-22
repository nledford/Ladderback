use std::assert_matches;
use std::ffi::OsString;
use std::path::Path;
use std::process::Command;
use std::time::Duration;

use app::contract;
use app::contract::service::ServiceHarness;
use app::ports::{Installed, Removed, ServiceManager, ServiceProblem};
use async_trait::async_trait;
use domain::service::ServicePath;
use testkit::service_manager::FakeServiceManagers;

use super::{
    Environment, Kind, LAUNCHD_LABEL, STOP_LIMIT, SYSTEMD_UNIT, StopWait, Unavailable, UserService,
};
use super::{launchd_plist, systemd_unit};

fn path(text: &str) -> ServicePath {
    ServicePath::parse(Path::new(text)).unwrap()
}

fn os(text: &str) -> OsString {
    OsString::from(text)
}

#[test]
fn the_systemd_unit_is_the_golden_one() {
    assert_eq!(
        systemd_unit(&path("/home/demo/.local/bin/ladderback")),
        include_str!("../../tests/golden/ladderback.service")
    );
}

/// Files the service-run agent creates are its user's alone (#1139).
#[test]
fn the_systemd_unit_makes_the_agents_files_owner_only() {
    let unit = systemd_unit(&path("/home/demo/.local/bin/ladderback"));
    let service = unit.split("[Service]\n").nth(1).unwrap();
    let service = service.split("\n[").next().unwrap();
    assert!(service.lines().any(|line| line == "UMask=0077"), "{unit}");
}

#[test]
fn the_launchd_plist_is_the_golden_one() {
    assert_eq!(
        launchd_plist(
            LAUNCHD_LABEL,
            &path("/Users/demo/.local/bin/ladderback"),
            &path("/Users/demo/Library/Logs/ladderback.log"),
        ),
        include_str!("../../tests/golden/io.github.nledford.ladderback.plist")
    );
}

/// The `ExecStart=` line of the unit for `program`.
fn exec_start(program: &str) -> String {
    systemd_unit(&path(program))
        .lines()
        .find(|line| line.starts_with("ExecStart="))
        .unwrap()
        .to_owned()
}

#[test]
fn the_unit_keeps_what_systemd_would_read_in_the_program_path_as_text() {
    // `%` is a specifier, doubled to stay text. systemd never expands a
    // variable in the path it runs, so `$` is left as it is, and `:` stops
    // it expanding one in the program's argv[0].
    assert_eq!(
        exec_start("/home/demo/My Apps/50% $HOME/ladderback"),
        r#"ExecStart=:"/home/demo/My Apps/50%% $HOME/ladderback" serve --service-managed"#
    );
}

#[test]
fn a_program_path_can_not_add_a_setting_or_a_command_to_the_unit() {
    let unit = systemd_unit(&path("/home/demo/a ; /bin/sh -c evil/ladderback"));
    assert_eq!(
        unit.lines()
            .filter(|line| line.starts_with("ExecStart"))
            .count(),
        1
    );
    assert!(
        unit.contains(r#"ExecStart=:"/home/demo/a ; /bin/sh -c evil/ladderback" serve"#),
        "{unit}"
    );
}

#[test]
fn the_plist_escapes_what_xml_would_read_in_its_paths() {
    let plist = launchd_plist(
        LAUNCHD_LABEL,
        &path("/Users/demo/R&D <tools>/ladderback"),
        &path("/Users/demo/Library/Logs/ladderback.log"),
    );
    assert!(
        plist.contains("<string>/Users/demo/R&amp;D &lt;tools&gt;/ladderback</string>"),
        "{plist}"
    );
    assert!(!plist.contains("<tools>"));
}

#[test]
fn the_manager_is_run_with_no_variable_it_does_not_need() {
    let kept = Environment::keeping([
        (os("PATH"), os("/usr/bin:/bin")),
        (os("HOME"), os("/home/demo")),
        (os("XDG_RUNTIME_DIR"), os("/run/user/1000")),
        (
            os("DBUS_SESSION_BUS_ADDRESS"),
            os("unix:path=/run/user/1000/bus"),
        ),
        (os("LANG"), os("en_US.UTF-8")),
        (os("RESTIC_PASSWORD"), os("CANARY-password")),
        (os("AWS_SECRET_ACCESS_KEY"), os("CANARY-key")),
        (os("LADDERBACK_CONFIG_DIR"), os("/srv/demo")),
    ]);
    let names: Vec<_> = kept.kept().iter().map(|(name, _)| name.clone()).collect();
    assert_eq!(
        names,
        [
            "PATH",
            "HOME",
            "XDG_RUNTIME_DIR",
            "DBUS_SESSION_BUS_ADDRESS",
            "LANG"
        ]
        .map(os)
    );
}

#[test]
fn as_root_there_is_no_user_service() {
    // `sudo` keeps or sets a HOME, and the service would still be root's.
    for home in [Some("/home/demo"), Some("/root"), None] {
        let env = |name: &str| (name == "HOME").then(|| home.map(OsString::from)).flatten();
        assert_eq!(
            UserService::of_platform(env, [], true).err(),
            Some(Unavailable::AsRoot),
            "{home:?}"
        );
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn a_user_who_is_not_root_has_a_user_service() {
    let env = |name: &str| (name == "HOME").then(|| os("/home/demo"));
    assert!(UserService::of_platform(env, [], false).is_ok());
}

#[test]
fn with_no_home_there_is_no_service() {
    for home in [None, Some(""), Some("relative/home")] {
        let env = |name: &str| (name == "HOME").then(|| home.map(OsString::from)).flatten();
        assert_eq!(
            UserService::of_platform(env, [], false).err(),
            Some(Unavailable::NoHome),
            "{home:?}"
        );
    }
}

#[cfg(target_os = "linux")]
#[test]
fn the_unit_goes_in_the_users_systemd_folder() {
    let env = |name: &str| match name {
        "HOME" => Some(os("/home/demo")),
        "XDG_CONFIG_HOME" => Some(os("/srv/demo-config")),
        _ => None,
    };
    let service = UserService::of_platform(env, [], false).unwrap();
    assert_eq!(
        service.file(),
        Path::new("/srv/demo-config/systemd/user/ladderback.service")
    );
    // A relative XDG_CONFIG_HOME is ignored, as the specification says.
    let env = |name: &str| match name {
        "HOME" => Some(os("/home/demo")),
        "XDG_CONFIG_HOME" => Some(os("demo-config")),
        _ => None,
    };
    let service = UserService::of_platform(env, [], false).unwrap();
    assert_eq!(
        service.file(),
        Path::new("/home/demo/.config/systemd/user/ladderback.service")
    );
}

#[cfg(target_os = "macos")]
#[test]
fn the_plist_goes_in_the_users_launch_agents() {
    let env = |name: &str| (name == "HOME").then(|| os("/Users/demo"));
    let service = UserService::of_platform(env, [], false).unwrap();
    assert_eq!(
        service.file(),
        Path::new("/Users/demo/Library/LaunchAgents/io.github.nledford.ladderback.plist")
    );
}

/// Which manager a test runs.
#[derive(Clone, Copy, Debug)]
enum Which {
    Systemd,
    Launchd,
}

/// The real adapter, run against the stand-in managers in a scratch folder.
struct Faked {
    service: UserService,
    fakes: FakeServiceManagers,
    name: &'static str,
    scratch: tempfile::TempDir,
}

impl Faked {
    fn new(which: Which) -> Self {
        Self::with_vars(which, [])
    }

    /// With `vars` in the environment the manager is handed, beside a `PATH`
    /// holding the stand-ins only.
    fn with_vars(which: Which, vars: impl IntoIterator<Item = (OsString, OsString)>) -> Self {
        let scratch = tempfile::tempdir().unwrap();
        let fakes = FakeServiceManagers::install(&scratch.path().join("managers"));
        let mut all: Vec<_> = vars.into_iter().collect();
        all.push((os("PATH"), fakes.bin().into_os_string()));
        let environment = Environment::keeping(all);
        let home = scratch.path().join("home");
        let (service, name) = match which {
            Which::Systemd => (
                UserService::systemd(
                    &home.join(".config/systemd/user"),
                    SYSTEMD_UNIT,
                    environment,
                ),
                SYSTEMD_UNIT,
            ),
            Which::Launchd => (
                UserService::launchd(
                    &ServicePath::parse(&home).unwrap(),
                    LAUNCHD_LABEL,
                    501,
                    environment,
                )
                .unwrap(),
                LAUNCHD_LABEL,
            ),
        };
        Self {
            service,
            fakes,
            name,
            scratch,
        }
    }

    /// A program in the scratch folder, by its folder's name.
    fn program(&self, folder: &str) -> ServicePath {
        ServicePath::parse(&self.scratch.path().join(folder).join("ladderback")).unwrap()
    }

    /// The same, asking every millisecond whether an agent launchd was told
    /// to stop is gone, for `limit` at most.
    fn stopping_within(mut self, limit: Duration) -> Self {
        if let Kind::Launchd { stop, .. } = &mut self.service.kind {
            *stop = StopWait {
                every: Duration::from_millis(1),
                limit,
            };
        }
        self
    }
}

#[async_trait]
impl ServiceHarness for Faked {
    fn manager(&self) -> &dyn ServiceManager {
        &self.service
    }

    fn programs(&self) -> [ServicePath; 2] {
        [self.program("first"), self.program("second")]
    }

    async fn runs(&self) -> bool {
        self.fakes.runs(self.name)
    }

    fn file_text(&self) -> Option<String> {
        std::fs::read_to_string(self.service.file()).ok()
    }
}

#[tokio::test]
async fn the_systemd_service_meets_the_contract_with_a_stand_in_manager() {
    contract::service::run(&Faked::new(Which::Systemd)).await;
}

#[tokio::test]
async fn the_launchd_service_meets_the_contract_with_a_stand_in_manager() {
    contract::service::run(&Faked::new(Which::Launchd)).await;
}

/// The unit is stopped, waited for as #542 asks, then started without
/// waiting: a `Type=notify` start lasts until the agent's scheduler first
/// passes, minutes after a wait for the keyring or a migration, and never
/// ends for an agent refused the data folder another Ladderback holds,
/// which `install-service` names rather than fails on (#459, decision 201).
#[tokio::test]
async fn systemd_is_asked_to_load_enable_stop_and_start_the_unit_without_waiting_for_it() {
    let faked = Faked::new(Which::Systemd);
    let file = faked.service.file().display().to_string();
    faked.service.install(&faked.program("bin")).await.unwrap();
    assert_eq!(
        faked.fakes.commands(),
        [
            "systemctl --user daemon-reload".to_owned(),
            format!("systemctl --user enable {file}"),
            "systemctl --user stop ladderback.service".to_owned(),
            "systemctl --user start --no-block ladderback.service".to_owned(),
        ]
    );
    faked.service.remove().await.unwrap();
    assert_eq!(
        faked.fakes.commands()[4..],
        [
            "systemctl --user disable --now ladderback.service".to_owned(),
            "systemctl --user daemon-reload".to_owned(),
        ]
    );
}

#[tokio::test]
async fn launchd_boots_the_old_agent_out_before_it_boots_the_new_one_in() {
    let faked = Faked::new(Which::Launchd);
    let file = faked.service.file().display().to_string();
    let agent = format!("gui/501/{LAUNCHD_LABEL}");
    faked.service.install(&faked.program("bin")).await.unwrap();
    faked.service.install(&faked.program("bin")).await.unwrap();
    assert_eq!(
        faked.fakes.commands(),
        [
            format!("launchctl print {agent}"),
            format!("launchctl enable {agent}"),
            format!("launchctl bootstrap gui/501 {file}"),
            format!("launchctl print {agent}"),
            format!("launchctl bootout {agent}"),
            format!("launchctl print {agent}"),
            format!("launchctl enable {agent}"),
            format!("launchctl bootstrap gui/501 {file}"),
        ]
    );
}

#[tokio::test]
async fn a_restart_uses_the_prepared_file_when_the_manager_reloads_it() {
    let systemd = Faked::new(Which::Systemd);
    systemd
        .service
        .install(&systemd.program("first"))
        .await
        .unwrap();
    let prepared = systemd
        .service
        .prepare(&systemd.program("second"))
        .await
        .unwrap();
    assert!(prepared.restart_uses_file, "systemd reloaded the unit");

    let launchd = Faked::new(Which::Launchd);
    launchd
        .service
        .install(&launchd.program("first"))
        .await
        .unwrap();
    let same = launchd
        .service
        .prepare(&launchd.program("first"))
        .await
        .unwrap();
    assert!(
        same.restart_uses_file,
        "the loaded plist matches the prepared one"
    );
    let changed = launchd
        .service
        .prepare(&launchd.program("second"))
        .await
        .unwrap();
    assert!(
        !changed.restart_uses_file,
        "launchd needs a bootout and bootstrap for a changed plist"
    );
}

/// What a long wait for launchd to let an agent go means here: longer than
/// any test waits.
const PATIENT: Duration = Duration::from_secs(60);

/// An agent no wait sees go.
const NEVER: u32 = 1_000_000;

/// The calls after the first `count`.
fn commands_after(faked: &Faked, count: usize) -> Vec<String> {
    faked.fakes.commands().split_off(count)
}

#[tokio::test]
async fn a_reinstall_boots_the_new_agent_in_only_once_launchd_has_let_the_old_one_go() {
    let faked = Faked::new(Which::Launchd).stopping_within(PATIENT);
    let file = faked.service.file().display().to_string();
    let agent = format!("gui/501/{LAUNCHD_LABEL}");
    faked
        .service
        .install(&faked.program("first"))
        .await
        .unwrap();
    let before = faked.fakes.commands().len();
    faked.fakes.stop_slowly(3);
    let installed = faked.service.install(&faked.program("second")).await;
    assert_matches!(installed, Ok(Installed { replaced: true, .. }));
    assert!(faked.fakes.runs(LAUNCHD_LABEL));
    assert_eq!(
        commands_after(&faked, before),
        [
            format!("launchctl print {agent}"),
            format!("launchctl bootout {agent}"),
            format!("launchctl print {agent}"),
            format!("launchctl print {agent}"),
            format!("launchctl print {agent}"),
            format!("launchctl print {agent}"),
            format!("launchctl enable {agent}"),
            format!("launchctl bootstrap gui/501 {file}"),
        ]
    );
}

#[tokio::test]
async fn a_reinstall_whose_old_agent_launchd_never_lets_go_starts_nothing_and_says_so() {
    let faked = Faked::new(Which::Launchd).stopping_within(Duration::from_millis(300));
    faked
        .service
        .install(&faked.program("first"))
        .await
        .unwrap();
    let first = faked.file_text();
    let before = faked.fakes.commands().len();
    faked.fakes.stop_slowly(NEVER);
    let error = faked
        .service
        .install(&faked.program("second"))
        .await
        .unwrap_err();
    assert_matches!(
        error.problem,
        ServiceProblem::StillStopping { ref command, .. }
            if *command == format!("launchctl bootout gui/501/{LAUNCHD_LABEL}")
    );
    let after = commands_after(&faked, before);
    assert!(
        after.len() >= 3,
        "launchd was asked after the bootout: {after:?}"
    );
    assert!(
        !after.iter().any(|call| call.contains(" bootstrap ")),
        "{after:?}"
    );
    assert_eq!(faked.file_text(), first, "the old service file stays");
}

#[tokio::test]
async fn a_removal_is_done_only_once_launchd_has_let_the_agent_go() {
    let faked = Faked::new(Which::Launchd).stopping_within(PATIENT);
    let agent = format!("gui/501/{LAUNCHD_LABEL}");
    faked.service.install(&faked.program("bin")).await.unwrap();
    let before = faked.fakes.commands().len();
    faked.fakes.stop_slowly(3);
    assert_matches!(faked.service.remove().await, Ok(Removed::Removed { .. }));
    assert!(!faked.fakes.runs(LAUNCHD_LABEL));
    assert_eq!(faked.file_text(), None);
    assert_eq!(
        commands_after(&faked, before),
        [
            format!("launchctl print {agent}"),
            format!("launchctl bootout {agent}"),
            format!("launchctl print {agent}"),
            format!("launchctl print {agent}"),
            format!("launchctl print {agent}"),
            format!("launchctl print {agent}"),
        ]
    );
}

#[tokio::test]
async fn a_removal_whose_agent_launchd_never_lets_go_keeps_the_file_and_says_so() {
    let faked = Faked::new(Which::Launchd).stopping_within(Duration::from_millis(300));
    faked.service.install(&faked.program("bin")).await.unwrap();
    faked.fakes.stop_slowly(NEVER);
    let error = faked.service.remove().await.unwrap_err();
    assert_matches!(
        error.problem,
        ServiceProblem::StillStopping { ref command, .. }
            if *command == format!("launchctl bootout gui/501/{LAUNCHD_LABEL}")
    );
    assert!(faked.service.file().exists());
}

#[tokio::test]
async fn a_removal_whose_check_on_the_stopping_agent_fails_keeps_the_file_and_says_so() {
    let faked = Faked::new(Which::Launchd).stopping_within(PATIENT);
    let agent = format!("gui/501/{LAUNCHD_LABEL}");
    faked.service.install(&faked.program("bin")).await.unwrap();
    let before = faked.fakes.commands().len();
    faked.fakes.stop_slowly(NEVER);
    // launchd stops answering once it has been told to boot the agent out.
    faked
        .fakes
        .refuse_after_bootout("Could not talk to launchd");
    let removed = faked.service.remove().await;
    assert_matches!(
        removed.unwrap_err().problem,
        ServiceProblem::ManagerRefused { ref command, .. }
            if *command == format!("launchctl print {agent}")
    );
    // The check refused is the one on the stopping agent, after the boot-out.
    assert_eq!(
        commands_after(&faked, before),
        [
            format!("launchctl print {agent}"),
            format!("launchctl bootout {agent}"),
            format!("launchctl print {agent}"),
        ]
    );
    assert!(faked.service.file().exists());
}

#[tokio::test]
async fn removing_no_service_asks_the_manager_nothing() {
    for which in [Which::Systemd, Which::Launchd] {
        let faked = Faked::new(which);
        assert_matches!(
            faked.service.remove().await,
            Ok(Removed::NotInstalled { .. })
        );
        assert_eq!(faked.fakes.commands(), Vec::<String>::new(), "{which:?}");
    }
}

#[tokio::test]
async fn a_refusal_is_the_managers_command_and_words() {
    let faked = Faked::new(Which::Systemd);
    faked
        .fakes
        .refuse("Failed to connect to bus: No medium found");
    let error = faked
        .service
        .install(&faked.program("bin"))
        .await
        .unwrap_err();
    assert_eq!(error.file, faked.service.file());
    assert_eq!(
        error.problem,
        ServiceProblem::ManagerRefused {
            command: "systemctl --user daemon-reload".to_owned(),
            said: "Failed to connect to bus: No medium found".to_owned(),
        }
    );
}

#[tokio::test]
async fn a_refused_removal_keeps_the_file() {
    for (which, words) in [
        (Which::Systemd, "Failed to connect to bus: No medium found"),
        (
            Which::Launchd,
            "Boot-out failed: 1: Operation not permitted",
        ),
    ] {
        let faked = Faked::new(which);
        faked.service.install(&faked.program("bin")).await.unwrap();
        faked.fakes.refuse(words);
        let error = faked.service.remove().await.unwrap_err();
        assert_matches!(
            error.problem,
            ServiceProblem::ManagerRefused { .. },
            "{which:?}"
        );
        assert!(faked.service.file().exists(), "{which:?}");
    }
}

#[tokio::test]
async fn an_agent_launchd_does_not_know_is_removed_without_a_bootout() {
    // `print` ends 113, "Could not find service", for an agent that isn't
    // loaded; older releases end 3, "No such process".
    for code in [113, 3] {
        let faked = Faked::new(Which::Launchd);
        faked.service.install(&faked.program("bin")).await.unwrap();
        faked.fakes.refuse_ending("Could not find service", code);
        assert_matches!(
            faked.service.remove().await,
            Ok(Removed::Removed { .. }),
            "{code}"
        );
        assert!(!faked.service.file().exists(), "{code}");
        assert!(
            !faked
                .fakes
                .commands()
                .iter()
                .any(|call| call.contains("bootout")),
            "{code}"
        );
    }
}

#[tokio::test]
async fn a_manager_that_is_not_on_the_path_is_named() {
    let mut faked = Faked::new(Which::Systemd);
    let empty = faked.scratch.path().join("empty");
    std::fs::create_dir_all(&empty).unwrap();
    faked.service.environment = Environment::keeping([(os("PATH"), empty.into_os_string())]);
    let error = faked
        .service
        .install(&faked.program("bin"))
        .await
        .unwrap_err();
    assert_matches!(
        &error.problem,
        ServiceProblem::ManagerMissing { command, detail }
            if command == "systemctl --user daemon-reload" && !detail.is_empty(),
        "{error:?}"
    );
}

#[tokio::test]
async fn a_manager_that_does_not_answer_is_stopped_at_the_limit() {
    let faked = Faked::new(Which::Systemd);
    let service = faked.service.clone().with_limit(Duration::from_millis(500));
    faked.fakes.hang();
    let started = std::time::Instant::now();
    let error = service.install(&faked.program("bin")).await.unwrap_err();
    assert!(
        started.elapsed() < Duration::from_secs(20),
        "it waited out the hang"
    );
    assert_eq!(
        error.problem,
        ServiceProblem::ManagerSilent {
            command: "systemctl --user daemon-reload".to_owned(),
            seconds: 0,
        }
    );
}

/// What `loginctl` is asked: whether this user lingers (#546).
fn linger_check() -> String {
    format!(
        "loginctl show-user {} -p Linger",
        nix::unistd::getuid().as_raw()
    )
}

#[tokio::test]
async fn a_user_who_lingers_is_not_told_how_to_keep_the_service_running() {
    let faked = Faked::new(Which::Systemd);
    faked.fakes.linger();
    assert!(!faked.service.should_hint_lingering().await);
    assert_eq!(faked.fakes.commands(), [linger_check()]);
}

#[tokio::test]
async fn a_user_who_does_not_linger_is_told_how_to_keep_the_service_running() {
    let faked = Faked::new(Which::Systemd);
    assert!(faked.service.should_hint_lingering().await);
    assert_eq!(faked.fakes.commands(), [linger_check()]);
}

/// A check that can't say whether the user lingers tells, as every install
/// did before the check: better a hint the user doesn't need than a service
/// that stops at logout unannounced.
#[tokio::test]
async fn a_linger_check_that_fails_still_tells_how_to_keep_the_service_running() {
    let refused = Faked::new(Which::Systemd);
    refused.fakes.linger();
    refused
        .fakes
        .refuse_linger_check("Failed to get user: User ID 1000 is not logged in or lingering");
    assert!(refused.service.should_hint_lingering().await, "refused");
    assert_eq!(refused.fakes.commands(), [linger_check()]);

    let mut missing = Faked::new(Which::Systemd);
    let empty = missing.scratch.path().join("empty");
    std::fs::create_dir_all(&empty).unwrap();
    missing.service.environment = Environment::keeping([(os("PATH"), empty.into_os_string())]);
    assert!(
        missing.service.should_hint_lingering().await,
        "not on the PATH"
    );

    let silent = Faked::new(Which::Systemd);
    silent.fakes.linger();
    silent.fakes.hang();
    let service = silent
        .service
        .clone()
        .with_limit(Duration::from_millis(500));
    assert!(service.should_hint_lingering().await, "no answer");
}

#[tokio::test]
async fn launchd_has_no_lingering_to_tell_of() {
    let faked = Faked::new(Which::Launchd);
    assert!(!faked.service.should_hint_lingering().await);
    assert_eq!(faked.fakes.commands(), Vec::<String>::new());
}

/// Nothing can ask macOS for Full Disk Access, so installing a launchd
/// agent says to grant it (§16, decision 115); a systemd service has no such
/// grant.
#[test]
fn only_a_launchd_agent_needs_full_disk_access() {
    assert!(Faked::new(Which::Launchd).service.needs_full_disk_access());
    assert!(!Faked::new(Which::Systemd).service.needs_full_disk_access());
}

/// The process the manager runs the service in is the one it names, and
/// none once the service stops or when the manager can't say (#459).
#[tokio::test]
async fn the_services_process_is_the_one_its_manager_names() {
    for which in [Which::Systemd, Which::Launchd] {
        let faked = Faked::new(which);
        assert_eq!(
            faked.service.process().await,
            None,
            "{which:?} not installed"
        );
        faked.service.install(&faked.program("bin")).await.unwrap();
        let runs = faked.fakes.process(faked.name).expect("the service runs");
        assert_eq!(faked.service.process().await, Some(runs), "{which:?}");
        faked
            .fakes
            .refuse("Failed to connect to bus: No medium found");
        assert_eq!(faked.service.process().await, None, "{which:?} refused");
    }
}

#[tokio::test]
async fn a_removed_service_runs_no_process() {
    for which in [Which::Systemd, Which::Launchd] {
        let faked = Faked::new(which);
        faked.service.install(&faked.program("bin")).await.unwrap();
        faked.service.remove().await.unwrap();
        assert_eq!(faked.service.process().await, None, "{which:?}");
    }
}

/// `systemctl stop` and `disable --now` return only once the unit has
/// stopped, which systemd gives up to its `TimeoutStopSec`: they are waited
/// for while it stops, not given up at one call's limit (#543).
#[tokio::test]
async fn systemd_is_waited_for_while_the_unit_stops() {
    let faked = Faked::new(Which::Systemd);
    let service = faked.service.clone().with_limit(Duration::from_secs(1));
    faked.fakes.stop_taking(Duration::from_millis(1_500));
    service.install(&faked.program("bin")).await.unwrap();
    assert!(faked.fakes.runs(SYSTEMD_UNIT));
    service.remove().await.unwrap();
    assert!(!faked.fakes.runs(SYSTEMD_UNIT));
}

/// The seconds the service file's manager gives the service to stop before
/// it kills it: systemd's `TimeoutStopSec`, launchd's `ExitTimeOut`.
fn kill_after_in(file: &str, systemd: bool) -> u64 {
    let mut lines = file.lines().map(str::trim);
    let value = if systemd {
        lines.find_map(|line| line.strip_prefix("TimeoutStopSec="))
    } else {
        lines
            .by_ref()
            .find(|line| *line == "<key>ExitTimeOut</key>")
            .and_then(|_| lines.next())
            .and_then(|line| line.strip_prefix("<integer>"))
            .and_then(|line| line.strip_suffix("</integer>"))
    };
    value
        .unwrap_or_else(|| panic!("no stop timeout in {file}"))
        .parse()
        .unwrap()
}

/// A service told to stop takes up to what its file gives it; a call that
/// waits for that stop waits longer, or a service taking all of it would be
/// reported as a manager that didn't answer, or as one not letting it go.
#[test]
fn a_stop_is_waited_for_longer_than_the_manager_gives_the_service() {
    let unit = systemd_unit(&path("/home/demo/.local/bin/ladderback"));
    let plist = launchd_plist(
        LAUNCHD_LABEL,
        &path("/Users/demo/.local/bin/ladderback"),
        &path("/Users/demo/Library/Logs/ladderback.log"),
    );
    for kill_after in [kill_after_in(&unit, true), kill_after_in(&plist, false)] {
        assert!(
            STOP_LIMIT > Duration::from_secs(kill_after),
            "{STOP_LIMIT:?} isn't past the {kill_after} s the manager gives"
        );
    }
}

#[tokio::test]
async fn the_manager_never_sees_a_secret_of_the_environment() {
    for which in [Which::Systemd, Which::Launchd] {
        let faked = Faked::with_vars(
            which,
            [
                (os("RESTIC_PASSWORD"), os("CANARY-password")),
                (os("LANG"), os("en_US.UTF-8")),
            ],
        );
        faked.service.install(&faked.program("bin")).await.unwrap();
        faked.service.remove().await.unwrap();
        let calls = faked.fakes.calls();
        assert!(
            calls.contains("LANG"),
            "the environment was recorded: {calls}"
        );
        assert!(!calls.contains("CANARY"), "{which:?}: {calls}");
    }
}

#[tokio::test]
async fn a_file_that_can_not_be_written_is_named_with_the_systems_words() {
    let faked = Faked::new(Which::Systemd);
    // A file where the unit's folder should be.
    let folder = faked.service.file().parent().unwrap().to_path_buf();
    std::fs::create_dir_all(folder.parent().unwrap()).unwrap();
    std::fs::write(&folder, "").unwrap();
    let error = faked
        .service
        .install(&faked.program("bin"))
        .await
        .unwrap_err();
    assert_matches!(
        &error.problem,
        ServiceProblem::File { detail } if !detail.is_empty(),
        "{error:?}"
    );
    assert_eq!(faked.fakes.commands(), Vec::<String>::new());
}

/// A file at the service file's place that `install-service` didn't write.
fn not_ours(faked: &Faked, text: &str) -> std::path::PathBuf {
    let file = faked.service.file().to_path_buf();
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, text).unwrap();
    file
}

#[tokio::test]
async fn a_service_file_written_by_hand_is_neither_replaced_nor_removed() {
    let by_hand = "[Service]\nExecStart=/usr/local/bin/my-backups\n";
    for which in [Which::Systemd, Which::Launchd] {
        let faked = Faked::new(which);
        let file = not_ours(&faked, by_hand);
        let installed = faked.service.install(&faked.program("bin")).await;
        assert_eq!(
            installed.unwrap_err().problem,
            ServiceProblem::NotOurs,
            "{which:?}"
        );
        let removed = faked.service.remove().await;
        assert_eq!(
            removed.unwrap_err().problem,
            ServiceProblem::NotOurs,
            "{which:?}"
        );
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            by_hand,
            "{which:?}"
        );
        assert_eq!(faked.fakes.commands(), Vec::<String>::new(), "{which:?}");
    }
}

#[tokio::test]
async fn a_file_that_only_mentions_install_service_is_not_ours() {
    // The mark is a line of its own, not a word anywhere in the file.
    let faked = Faked::new(Which::Systemd);
    let file = not_ours(
        &faked,
        "[Unit]\nDescription=# Written by `ladderback install-service`; `ladderback remove-service` removes it.\n",
    );
    let removed = faked.service.remove().await;
    assert_eq!(removed.unwrap_err().problem, ServiceProblem::NotOurs);
    assert!(file.exists());
}

#[tokio::test]
async fn a_masked_unit_stays_masked() {
    // `systemctl --user mask` puts a link to /dev/null at the unit's place.
    let faked = Faked::new(Which::Systemd);
    let file = faked.service.file().to_path_buf();
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::os::unix::fs::symlink("/dev/null", &file).unwrap();
    let removed = faked.service.remove().await;
    assert_eq!(removed.unwrap_err().problem, ServiceProblem::NotOurs);
    let installed = faked.service.install(&faked.program("bin")).await;
    assert_eq!(installed.unwrap_err().problem, ServiceProblem::NotOurs);
    assert_eq!(std::fs::read_link(&file).unwrap(), Path::new("/dev/null"));
    assert_eq!(faked.fakes.commands(), Vec::<String>::new());
}

#[tokio::test]
async fn an_install_never_writes_through_a_link_at_the_files_place() {
    // Not even to a file `install-service` wrote: a link is not its file.
    let faked = Faked::new(Which::Systemd);
    faked.service.install(&faked.program("bin")).await.unwrap();
    let file = faked.service.file().to_path_buf();
    let elsewhere = faked.scratch.path().join("elsewhere");
    std::fs::rename(&file, &elsewhere).unwrap();
    let written = std::fs::read_to_string(&elsewhere).unwrap();
    std::os::unix::fs::symlink(&elsewhere, &file).unwrap();
    let installed = faked.service.install(&faked.program("other")).await;
    assert_eq!(installed.unwrap_err().problem, ServiceProblem::NotOurs);
    assert_eq!(std::fs::read_to_string(&elsewhere).unwrap(), written);
    assert!(std::fs::symlink_metadata(&file).unwrap().is_symlink());
}

#[tokio::test]
async fn a_removal_takes_a_temporary_file_left_beside_the_service_file() {
    for which in [Which::Systemd, Which::Launchd] {
        let faked = Faked::new(which);
        faked.service.install(&faked.program("bin")).await.unwrap();
        let file = faked.service.file();
        let name = file.file_name().unwrap().to_string_lossy();
        let left = file.with_file_name(format!(".{name}.tmp"));
        std::fs::write(&left, "half a unit").unwrap();
        faked.service.remove().await.unwrap();
        assert!(!left.exists(), "{which:?}");
    }
}

/// On macOS a file can be made immutable without root (`chflags uchg`), so a
/// rename over it fails after the temporary file is written.
#[cfg(target_os = "macos")]
#[tokio::test]
async fn a_write_that_fails_leaves_no_temporary_file() {
    let flags = |flag: &str, file: &Path| {
        let done = Command::new("chflags")
            .arg(flag)
            .arg(file)
            .status()
            .unwrap();
        assert!(done.success());
    };
    let faked = Faked::new(Which::Systemd);
    faked.service.install(&faked.program("bin")).await.unwrap();
    let file = faked.service.file().to_path_buf();
    flags("uchg", &file);
    let installed = faked.service.install(&faked.program("other")).await;
    flags("nouchg", &file);
    assert_matches!(installed.unwrap_err().problem, ServiceProblem::File { .. });
    let left: Vec<_> = std::fs::read_dir(file.parent().unwrap())
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(left, vec![file.file_name().unwrap().to_owned()]);
}

#[tokio::test]
async fn the_service_file_can_be_changed_by_its_user_alone() {
    use std::os::unix::fs::PermissionsExt;

    use nix::sys::stat::{Mode, umask};

    let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
    for which in [Which::Systemd, Which::Launchd] {
        let faked = Faked::new(which);
        // A umask that leaves the group its write bit: whoever shares the
        // group could change what the service runs.
        let before = umask(Mode::from_bits_truncate(0o002));
        let installed = faked.service.install(&faked.program("bin")).await;
        umask(before);
        installed.unwrap();
        let file = faked.service.file();
        assert_eq!(mode(file), 0o644, "{which:?}");
        // The folders it made, as the XDG base directory specification asks.
        assert_eq!(mode(file.parent().unwrap()), 0o700, "{which:?}");
    }
}

// The real manager: only when a person asks for it.

/// Whether the real manager may be asked to run a service: only when a
/// person asks for it, since it runs a service in their session.
fn real_manager_is_safe_here() -> bool {
    std::env::var_os("LADDERBACK_TEST_REAL_SERVICE_MANAGER").is_some_and(|value| !value.is_empty())
}

/// The real adapter and the real manager, on a service of its own name that
/// runs a program from a scratch folder.
struct Real {
    service: UserService,
    name: String,
    scratch: tempfile::TempDir,
}

impl Real {
    /// A program that runs until it is told to stop, then takes about 2 s
    /// to end, as the daemon does while it shuts down: the manager has the
    /// service until then, and an install or a removal that didn't wait
    /// for it would race it. Once its trap is set it leaves a file,
    /// [`Real::started`], beside itself. Under systemd it says it is ready
    /// first, as the unit's `Type=notify` asks, with `systemd-notify
    /// --exec`, which sends it from the service's main process and then
    /// becomes the program.
    fn program(&self, folder: &str) -> ServicePath {
        let program = self.scratch.path().join(folder).join("ladderback");
        std::fs::create_dir_all(program.parent().unwrap()).unwrap();
        let body = format!(
            "trap '/bin/sleep 2; exit 0' TERM\n: > '{}'\nwhile :; do /bin/sleep 1; done\n",
            Self::started(&program).display()
        );
        let script = if cfg!(target_os = "linux") {
            let file = program.with_file_name("body");
            std::fs::write(&file, body).unwrap();
            format!(
                "#!/bin/sh\nexec systemd-notify --exec --ready \\; /bin/sh '{}'\n",
                file.display()
            )
        } else {
            format!("#!/bin/sh\n{body}")
        };
        spawn_gate::hold(|| {
            std::fs::write(&program, script).unwrap();
            std::fs::set_permissions(
                &program,
                std::os::unix::fs::PermissionsExt::from_mode(0o755),
            )
            .unwrap();
        });
        ServicePath::parse(&program).unwrap()
    }

    /// The file `program` leaves once it would take its time to stop.
    fn started(program: &Path) -> std::path::PathBuf {
        program.with_file_name("started")
    }
}

#[async_trait]
impl ServiceHarness for Real {
    fn manager(&self) -> &dyn ServiceManager {
        &self.service
    }

    fn programs(&self) -> [ServicePath; 2] {
        [self.program("first"), self.program("second")]
    }

    /// Whether the manager has the service, and then, once the program the
    /// service file names has started: an install over it, the contract's
    /// next step, must find it running, not still starting, when a stop
    /// would end it at once.
    async fn runs(&self) -> bool {
        let name = self.name.clone();
        let loaded = tokio::task::spawn_blocking(move || real_runs(&name))
            .await
            .unwrap();
        let Some(text) = self.file_text().filter(|_| loaded) else {
            return loaded;
        };
        let program = ["first", "second"]
            .map(|folder| self.scratch.path().join(folder).join("ladderback"))
            .into_iter()
            .find(|program| text.contains(&*program.to_string_lossy()))
            .unwrap();
        let started = Self::started(&program);
        for _ in 0..200 {
            if started.exists() {
                return true;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        false
    }

    fn file_text(&self) -> Option<String> {
        std::fs::read_to_string(self.service.file()).ok()
    }
}

/// Whether systemd has the service, once its start is over: a `Type=notify`
/// start, which `install` doesn't wait for, lasts until the program says
/// it is ready.
#[cfg(target_os = "linux")]
fn real_runs(name: &str) -> bool {
    for _ in 0..200 {
        let Ok(output) = Command::new("systemctl")
            .args(["--user", "is-active", name])
            .output()
        else {
            return false;
        };
        match String::from_utf8_lossy(&output.stdout).trim() {
            "active" => return true,
            "activating" => std::thread::sleep(Duration::from_millis(50)),
            _ => return false,
        }
    }
    false
}

/// Whether `systemd-notify` can say a program is ready from the process it
/// becomes (`--exec`, systemd 254 and later), as a `Type=notify` unit's
/// main process must.
#[cfg(target_os = "linux")]
fn notify_can_exec() -> bool {
    Command::new("systemd-notify")
        .arg("--help")
        .output()
        .is_ok_and(|output| String::from_utf8_lossy(&output.stdout).contains("--exec"))
}

#[cfg(target_os = "macos")]
fn real_runs(name: &str) -> bool {
    let uid = nix::unistd::getuid().as_raw();
    Command::new("launchctl")
        .arg("print")
        .arg(format!("gui/{uid}/{name}"))
        .output()
        .is_ok_and(|output| output.status.success())
}

/// The real adapter, on a service named for this test run whose file goes in
/// `scratch`. Making it asks the manager nothing.
#[cfg(target_os = "linux")]
fn real_service(scratch: &Path) -> (UserService, String) {
    let name = format!("ladderback-contract-{}.service", std::process::id());
    let service = UserService::systemd(
        &scratch.join("units"),
        &name,
        Environment::keeping(std::env::vars_os()),
    );
    (service, name)
}

/// Whether the user's manager answers: there is a user session.
#[cfg(target_os = "linux")]
fn real_manager_answers() -> bool {
    Command::new("systemctl")
        .args(["--user", "show-environment"])
        .output()
        .is_ok_and(|output| output.status.success())
}

/// The real adapter, on a service labeled for this test run whose plist
/// and log go in `scratch`. Making it asks the manager nothing.
#[cfg(target_os = "macos")]
fn real_service(scratch: &Path) -> (UserService, String) {
    let uid = nix::unistd::getuid().as_raw();
    let name = format!("{LAUNCHD_LABEL}.contract-{}", std::process::id());
    let home = ServicePath::parse(&scratch.join("home")).unwrap();
    let service =
        UserService::launchd(&home, &name, uid, Environment::keeping(std::env::vars_os())).unwrap();
    (service, name)
}

/// Whether the user's manager answers: there is a GUI session.
#[cfg(target_os = "macos")]
fn real_manager_answers() -> bool {
    let uid = nix::unistd::getuid().as_raw();
    Command::new("launchctl")
        .arg("print")
        .arg(format!("gui/{uid}"))
        .output()
        .is_ok_and(|output| output.status.success())
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[tokio::test]
async fn the_real_manager_meets_the_contract() {
    let scratch = tempfile::tempdir().unwrap();
    let (service, name) = real_service(scratch.path());
    if !real_manager_is_safe_here() {
        testkit::skip!(
            "asks the real user service manager to run a service; set \
             LADDERBACK_TEST_REAL_SERVICE_MANAGER=1 to run it"
        );
    }
    if !real_manager_answers() {
        testkit::skip!("no user service manager answers here (no user session?)");
    }
    #[cfg(target_os = "linux")]
    if !notify_can_exec() {
        testkit::skip!(
            "systemd-notify has no --exec (systemd 254 and later), so the test's \
             program can't say it is ready from the service's main process"
        );
    }
    let real = Real {
        service,
        name,
        scratch,
    };
    contract::service::run(&real).await;
}
