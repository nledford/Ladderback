use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, PoisonError};

use async_trait::async_trait;
use domain::execution::FailureReason;
use domain::repository_activity::LockCheck;
use domain::{OperationId, RepositoryId, SignedDuration, Timestamp};
use futures::stream::{self, StreamExt};

use crate::ports::{
    Clock, Engine, EngineError, EngineEvent, EngineResult, Job, JobControl, RunningJob,
    SnapshotSummary,
};

/// An engine of repositories and the snapshots each holds: a listing opens
/// the repository its access names and finds that repository's snapshots,
/// or fails when the repository was made to fail. It counts the listings
/// of each repository. Any other job is refused.
#[derive(Default)]
pub struct ListingEngine {
    held: Mutex<BTreeMap<RepositoryId, Vec<SnapshotSummary>>>,
    failing: Mutex<BTreeSet<RepositoryId>>,
    listed: Mutex<BTreeMap<RepositoryId, usize>>,
    /// How long each listing takes, on which clock, once it opened its
    /// repository; none when it ends at once.
    taking: Mutex<Option<(Arc<dyn Clock>, SignedDuration)>>,
}

impl ListingEngine {
    /// Each listing takes `long` on `clock` from now on, between opening
    /// its repository and its end, as one of a large or remote repository.
    pub fn takes(&self, clock: Arc<dyn Clock>, long: SignedDuration) {
        *self.taking.lock().unwrap_or_else(PoisonError::into_inner) = Some((clock, long));
    }

    /// `repository` holds `snapshots` from now on, in place of what it
    /// held.
    pub fn holds(&self, repository: RepositoryId, snapshots: Vec<SnapshotSummary>) {
        self.held
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(repository, snapshots);
    }

    /// Each listing of `repository` fails from now on, or no longer fails.
    pub fn fails(&self, repository: RepositoryId, failing: bool) {
        let mut set = self.failing.lock().unwrap_or_else(PoisonError::into_inner);
        if failing {
            set.insert(repository);
        } else {
            set.remove(&repository);
        }
    }

    /// How many listings of `repository` ran.
    pub fn listings(&self, repository: &RepositoryId) -> usize {
        self.listed
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(repository)
            .copied()
            .unwrap_or(0)
    }
}

struct Stop;

#[async_trait]
impl JobControl for Stop {
    async fn stop(&mut self) {}
}

#[async_trait]
impl Engine for ListingEngine {
    async fn run(&self, _op: OperationId, job: Job) -> Result<RunningJob, EngineError> {
        let Job::Ls(access) = job else {
            return Err(EngineError::Unavailable {
                detail: "the listing engine runs listings only".to_owned(),
            });
        };
        let Some(repository) = access.id else {
            return Err(EngineError::Unavailable {
                detail: "the listing engine lists only a repository whose ID is known".to_owned(),
            });
        };
        *self
            .listed
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .entry(repository.clone())
            .or_default() += 1;
        let failing = self
            .failing
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .contains(&repository);
        let end = if failing {
            EngineEvent::Failed(FailureReason::EngineFailed {
                detail: "the repository couldn't be read".to_owned(),
            })
        } else {
            let snapshots = self
                .held
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .get(&repository)
                .cloned()
                .unwrap_or_default();
            EngineEvent::Succeeded(EngineResult::Snapshots(snapshots))
        };
        let started = EngineEvent::Started {
            index_read_at: Timestamp::UNIX_EPOCH,
            repository: Some(repository),
        };
        let taking = self
            .taking
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        // Once its time has passed, a listing finds no lock in the
        // repository's `locks/`, then ends.
        let end = stream::once(async move {
            if let Some((clock, long)) = taking {
                clock.sleep(long).await;
            }
            stream::iter([EngineEvent::Locks(LockCheck::Absent), end])
        })
        .flatten();
        Ok(RunningJob {
            events: stream::iter([started]).chain(end).boxed(),
            control: Box::new(Stop),
        })
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use domain::secrets::SecretValue;
    use domain::{Timestamp, Uuid};

    use super::*;
    use crate::fakes::FakeClock;
    use crate::ports::RepositoryAccess;

    /// A listing made to take its time ends only once its clock has moved
    /// that far: the steps of `fleet/hub_unreachable_alerts.feature` count
    /// on a listing still running while the hub goes down.
    #[tokio::test]
    async fn a_listing_made_to_take_long_ends_only_once_its_clock_moves_that_far() {
        let clock = Arc::new(FakeClock::new(Timestamp::UNIX_EPOCH));
        let engine = ListingEngine::default();
        engine.takes(clock.clone(), SignedDuration::from_mins(30));
        let repository = RepositoryId::parse(&"a".repeat(64))
            .unwrap_or_else(|e| panic!("a repository ID: {e:?}"));
        let access = RepositoryAccess {
            repository: "/srv/demo/repo".to_owned(),
            repo_hot: None,
            password: SecretValue::new("demo-password"),
            options: BTreeMap::new(),
            options_hot: BTreeMap::new(),
            options_cold: BTreeMap::new(),
            secrets: Vec::new(),
            id: Some(repository),
            entry: None,
        };
        let RunningJob { mut events, .. } = engine
            .run(OperationId::from_uuid(Uuid::from_u128(1)), Job::Ls(access))
            .await
            .unwrap_or_else(|e| panic!("the listing starts: {e:?}"));
        assert!(matches!(
            futures::poll!(events.next()),
            std::task::Poll::Ready(Some(EngineEvent::Started { .. }))
        ));
        let mut next = events.next();
        assert!(futures::poll!(&mut next).is_pending(), "the listing waits");
        clock.advance(SignedDuration::from_mins(29));
        assert!(
            futures::poll!(&mut next).is_pending(),
            "the listing ends before its 30 minutes"
        );
        clock.advance(SignedDuration::from_mins(1));
        assert!(matches!(
            futures::poll!(&mut next),
            std::task::Poll::Ready(Some(EngineEvent::Locks(_)))
        ));
        assert!(matches!(
            futures::poll!(events.next()),
            std::task::Poll::Ready(Some(EngineEvent::Succeeded(_)))
        ));
    }
}
