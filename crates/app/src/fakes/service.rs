//! A `ServiceManager` fake: the service file and whether the service runs,
//! in memory. A real manager's file format is its adapter's, so the fake's
//! file is the program and `serve`, as a line. And a `ServiceNotices` fake:
//! the notices the manager heard, in memory.

use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, PoisonError};

use async_trait::async_trait;
use domain::SignedDuration;
use domain::service::ServicePath;

use crate::ports::{
    Installed, NotHeard, Notice, Removed, ServiceError, ServiceManager, ServiceNotices,
    ServiceProblem,
};

/// The service as the fake manager keeps it.
#[derive(Debug, Default)]
struct State {
    /// The service file's text, when there is one.
    file: Option<String>,
    runs: bool,
    /// What the manager says when it refuses the next request.
    refusal: Option<String>,
    /// How many times the manager was asked to start or stop the service.
    asked: usize,
}

/// Keeps the service in memory, at `file`.
pub struct FakeServiceManager {
    file: PathBuf,
    state: Mutex<State>,
}

impl FakeServiceManager {
    pub fn new(file: PathBuf) -> Self {
        Self {
            file,
            state: Mutex::new(State::default()),
        }
    }

    /// Makes the manager refuse what it is asked from now on, saying `words`.
    pub fn refuse(&self, words: &str) {
        self.state().refusal = Some(words.to_owned());
    }

    /// Whether the service runs.
    pub fn runs(&self) -> bool {
        self.state().runs
    }

    /// The service file's text, or `None` when there is none.
    pub fn file_text(&self) -> Option<String> {
        self.state().file.clone()
    }

    /// How many times the manager was asked to start or stop the service.
    pub fn asked(&self) -> usize {
        self.state().asked
    }

    /// Counts a request of the manager, and refuses it when told to.
    fn ask(&self, state: &mut State, command: &str) -> Result<(), ServiceError> {
        state.asked += 1;
        match &state.refusal {
            Some(said) => Err(ServiceError {
                file: self.file.clone(),
                problem: ServiceProblem::ManagerRefused {
                    command: command.to_owned(),
                    said: said.clone(),
                },
            }),
            None => Ok(()),
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[async_trait]
impl ServiceManager for FakeServiceManager {
    async fn prepare(&self, program: &ServicePath) -> Result<Installed, ServiceError> {
        let mut state = self.state();
        let replaced = state.file.is_some();
        state.file = Some(format!("{} serve", program.as_str()));
        Ok(Installed {
            file: self.file.clone(),
            replaced,
            restart_uses_file: true,
        })
    }

    async fn start(&self) -> Result<(), ServiceError> {
        let mut state = self.state();
        self.ask(&mut state, "start")?;
        state.runs = true;
        Ok(())
    }

    async fn remove(&self) -> Result<Removed, ServiceError> {
        let mut state = self.state();
        if state.file.is_none() {
            return Ok(Removed::NotInstalled {
                file: self.file.clone(),
            });
        }
        self.ask(&mut state, "stop")?;
        state.runs = false;
        state.file = None;
        Ok(Removed::Removed {
            file: self.file.clone(),
        })
    }
}

/// A service manager that keeps the notices it heard, with the watchdog it
/// was given; while it is away, it hears none.
pub struct FakeServiceNotices {
    watchdog: Option<SignedDuration>,
    state: Mutex<Notices>,
}

#[derive(Debug, Default)]
struct Notices {
    heard: Vec<Notice>,
    away: bool,
}

impl FakeServiceNotices {
    /// A manager that keeps `watchdog`, or none.
    pub fn new(watchdog: Option<SignedDuration>) -> Self {
        Self {
            watchdog,
            state: Mutex::new(Notices::default()),
        }
    }

    /// The notices heard so far, in order.
    pub fn heard(&self) -> Vec<Notice> {
        self.notices().heard.clone()
    }

    /// The manager can't be reached from now on.
    pub fn go_away(&self) {
        self.notices().away = true;
    }

    /// The manager can be reached again.
    pub fn come_back(&self) {
        self.notices().away = false;
    }

    fn notices(&self) -> MutexGuard<'_, Notices> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl ServiceNotices for FakeServiceNotices {
    fn tell(&self, notice: Notice) -> Result<(), NotHeard> {
        let mut notices = self.notices();
        if notices.away {
            return Err(NotHeard {
                detail: "Connection refused".to_owned(),
            });
        }
        notices.heard.push(notice);
        Ok(())
    }

    fn watchdog(&self) -> Option<SignedDuration> {
        self.watchdog
    }
}

#[cfg(test)]
mod tests {
    use std::assert_matches;
    use std::path::{Path, PathBuf};

    use domain::service::ServicePath;

    use super::FakeServiceManager;
    use crate::ports::{Removed, ServiceManager, ServiceProblem};

    fn fake() -> FakeServiceManager {
        FakeServiceManager::new(PathBuf::from("/home/demo/.config/ladderback.service"))
    }

    fn program() -> ServicePath {
        ServicePath::parse(Path::new("/home/demo/bin/ladderback")).unwrap()
    }

    #[tokio::test]
    async fn a_refusing_manager_starts_nothing_and_says_its_words() {
        let manager = fake();
        manager.refuse("Failed to connect to bus");
        let error = manager.install(&program()).await.unwrap_err();
        assert_matches!(
            error.problem,
            ServiceProblem::ManagerRefused { ref said, .. } if said == "Failed to connect to bus"
        );
        assert!(!manager.runs());
    }

    #[tokio::test]
    async fn removing_no_service_asks_the_manager_nothing() {
        let manager = fake();
        assert_matches!(manager.remove().await, Ok(Removed::NotInstalled { .. }));
        assert_eq!(manager.asked(), 0);
    }

    #[tokio::test]
    async fn an_install_and_a_removal_each_ask_the_manager_once() {
        let manager = fake();
        manager.install(&program()).await.unwrap();
        assert_eq!(manager.asked(), 1);
        manager.remove().await.unwrap();
        assert_eq!(manager.asked(), 2);
    }

    #[tokio::test]
    async fn a_refused_removal_keeps_the_service_and_its_file() {
        let manager = fake();
        manager.install(&program()).await.unwrap();
        manager.refuse("Access denied");
        assert!(manager.remove().await.is_err());
        assert!(manager.runs());
        assert!(manager.file_text().is_some());
    }
}
