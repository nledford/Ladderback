//! The download routes' side of the wiring (technical design §10.4): the
//! download use case of `app` over the runner's engine, configuration and
//! operation log, its refusals as the typed ones the routes answer with, and
//! the sweep that gives up the downloads nobody fetched in time.

use std::sync::{Arc, Weak};

use app::download::{Download, DownloadAsk, DownloadError, Downloads};
use app::maintenance::MaintenanceError;
use app::ports::{Clock, ConfigStore, Random, SecretResolver};
use async_trait::async_trait;
use domain::restore::download::DownloadTicket;
use domain::{RepositoryAlias, SignedDuration};
use http_adapter::{DownloadRefusal, DownloadStart, HandOff, MaintenanceRefusal, SignIn};
use secrets::SystemSecrets;

use super::plan_runner::PlanRunner;
use super::{maintenance, new_operation, runs};

/// How often the downloads whose minute ran out are given up, when no
/// other download asks first: their engine jobs stop and their turns are
/// free again (§10.4).
const SWEEP_EVERY: SignedDuration = SignedDuration::from_secs(10);

/// The downloads of the agent: one use case, so two at a time in all.
pub(super) struct DownloadService {
    downloads: Arc<Downloads>,
    config: Arc<dyn ConfigStore>,
    /// What a refusal reads the repository's secrets again through.
    secrets: Arc<SystemSecrets>,
    runs: runs::Runs,
}

impl DownloadService {
    /// Downloads over `runner`'s parts, confirmed as `sign_in` says: by the
    /// admin password with sign-in on, by the snapshot's short ID with it
    /// off, their tickets drawn from `random` and their minutes kept by
    /// `clock`. Starts the sweep, on `clock` too, which ends once the
    /// service is dropped.
    pub(super) fn new(
        runner: &PlanRunner,
        sign_in: &SignIn,
        random: Arc<dyn Random>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        let downloads = Downloads::new(
            Arc::clone(&runner.engine),
            Arc::clone(&clock),
            Arc::clone(&runner.config),
            runner.resolve.as_ref().clone(),
            random,
            Arc::clone(&runner.store),
        );
        let downloads = Arc::new(match sign_in {
            SignIn::On(access) => downloads.with_access(Arc::clone(access)),
            SignIn::Off { .. } => downloads,
        });
        tokio::spawn(sweep(Arc::downgrade(&downloads), clock));
        Self {
            downloads,
            config: Arc::clone(&runner.config),
            secrets: Arc::clone(&runner.secrets),
            runs: runner.runs.clone(),
        }
    }
}

/// Gives up the expired downloads every [`SWEEP_EVERY`] by `clock` while
/// `downloads` lives.
async fn sweep(downloads: Weak<Downloads>, clock: Arc<dyn Clock>) {
    loop {
        clock.sleep(SWEEP_EVERY).await;
        let Some(downloads) = downloads.upgrade() else {
            return;
        };
        downloads.give_up_expired().await;
    }
}

/// Why a download was refused, as the typed refusal the route answers
/// with. What reading the repository or the configuration refused is told
/// as the maintenance reads tell it.
async fn refusal(
    config: &dyn ConfigStore,
    secrets: &dyn SecretResolver,
    alias: &RepositoryAlias,
    error: DownloadError,
) -> DownloadRefusal {
    let read = match error {
        DownloadError::StepUpFailed => return DownloadRefusal::StepUpFailed,
        DownloadError::StepUpWait { seconds } => return DownloadRefusal::StepUpWait { seconds },
        DownloadError::StepUpUnavailable(detail) => {
            return DownloadRefusal::StepUpUnavailable(detail);
        }
        DownloadError::RandomUnavailable => {
            return DownloadRefusal::TicketUnavailable(
                "the platform gave no random bytes for the download's ticket".to_owned(),
            );
        }
        DownloadError::Busy => return DownloadRefusal::Busy,
        DownloadError::SnapshotUnknown => return DownloadRefusal::SnapshotUnknown,
        DownloadError::EntryUnknown => return DownloadRefusal::EntryUnknown,
        // A start never answers `TicketUnknown`: only a fetch does.
        DownloadError::TicketUnknown | DownloadError::UnknownRepository => {
            MaintenanceError::UnknownRepository
        }
        DownloadError::Config(error) => MaintenanceError::Unavailable(error),
        DownloadError::Resolve(error) => MaintenanceError::Resolve(error),
        DownloadError::Read(error) => error,
    };
    DownloadRefusal::Repository(maintenance::refusal(config, secrets, alias, read).await)
}

#[async_trait]
impl http_adapter::Downloads for DownloadService {
    /// Confirms the download on a task of its own, as a restore's start
    /// does: a client that hangs up can't drop the record of the download
    /// halfway, and the route waits for its answer. While a restart waits
    /// for the running operations, none is confirmed, as no restore starts
    /// then; one being handed over doesn't hold the restart off, which cuts
    /// it short.
    async fn start(
        &self,
        repository: String,
        start: DownloadStart,
    ) -> Result<DownloadTicket, DownloadRefusal> {
        if self.runs.held() {
            return Err(DownloadRefusal::Repository(
                MaintenanceRefusal::Unavailable {
                    code: api::ErrorCode::RestartPending,
                    args: Vec::new(),
                    detail: None,
                },
            ));
        }
        let alias = RepositoryAlias::parse(&repository)
            .map_err(|_| DownloadRefusal::Repository(MaintenanceRefusal::UnknownRepository))?;
        let DownloadStart {
            snapshot,
            entry,
            format,
            address,
            confirmation,
        } = start;
        let ask = DownloadAsk {
            alias: alias.clone(),
            snapshot,
            entry,
            format,
            address,
            confirmation,
        };
        let operation = new_operation();
        let downloads = Arc::clone(&self.downloads);
        let config = Arc::clone(&self.config);
        let secrets = Arc::clone(&self.secrets);
        let started = tokio::spawn(async move {
            match downloads.start(operation, ask).await {
                Ok(ticket) => Ok(ticket),
                Err(error) => Err(refusal(config.as_ref(), secrets.as_ref(), &alias, error).await),
            }
        });
        started.await.unwrap_or_else(|_| {
            Err(DownloadRefusal::Repository(
                MaintenanceRefusal::Unavailable {
                    code: api::ErrorCode::OperationFailed,
                    args: Vec::new(),
                    detail: None,
                },
            ))
        })
    }

    /// The download under `ticket`; how it ends is written to the log on a
    /// task of its own, once its pieces end or are dropped. Downloads whose
    /// minute ran out are given up by the sweep, never by this request, so
    /// a browser that hangs up can't leave one running in the log.
    async fn fetch(&self, ticket: DownloadTicket) -> Option<HandOff> {
        let Download {
            file_name,
            shape,
            pieces,
            recorded,
        } = self.downloads.fetch(&ticket).ok()?;
        tokio::spawn(recorded);
        Some(HandOff {
            file_name,
            shape,
            pieces,
        })
    }
}
