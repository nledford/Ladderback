//! Whether each repository a paired machine uses holds another agent's
//! tagged snapshots, as the machine tells its hub with every report
//! (technical design §7.3, I1; §16, decisions 62 and 156). The hub grants
//! `agent:<id>` only for a repository no other agent uses, and only the
//! machine can see whose snapshots a repository holds.
//!
//! Every listing the daemon runs (the Snapshots page, a preview, a prune's
//! look for other hosts) passes through [`NoteListings`], which keeps, for
//! the repository the listing opened, when it was listed and the newest
//! snapshot another agent tagged. Before each sync session,
//! [`ListingsDue`] lists each repository the machine asks to maintain that
//! has no listing standing: none since the daemon started, one for another
//! machine ID, or one older than
//! [`LISTING_LASTS`](domain::maintenance::LISTING_LASTS). Each report
//! judges the newest snapshot's time against the `Clock` port's now, so a
//! snapshot stops counting 30 days after it was made without another
//! listing. A repository with no listing standing is reported as holding
//! another agent's snapshots: the hub then refuses the claim, which only
//! ever keeps a lease from being granted or renewed. A repository whose
//! listing failed is listed again only once its wait has passed: 5
//! minutes after the first failure, twice as long after each one after,
//! at most 6 hours ([`FailedListings`], #2217); while it waits it has no
//! listing standing, so it is still reported as holding them.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};

use async_trait::async_trait;
use domain::maintenance::{FailedListings, OtherAgentsSnapshots, RepositoryReport, listing_stands};
use domain::planning::{Maintenance, RepositoryConfig};
use domain::{AgentId, OperationId, RepositoryId, Timestamp, Uuid};
use futures::StreamExt;

use crate::ports::{
    Clock, ConfigStore, Engine, EngineError, EngineEvent, EngineResult, Job, OperationStore,
    Random, RunningJob, SnapshotSummary,
};
use crate::snapshots::ListSnapshots;

/// What the daemon's listings showed of other agents' snapshots, by
/// repository, and each repository's streak of failed listings, while its
/// listings fail.
#[derive(Debug, Default)]
pub struct OthersSnapshots {
    seen: Mutex<BTreeMap<RepositoryId, Seen>>,
    /// The repositories whose last listing failed, each with its streak of
    /// failures, until any listing of it succeeds: the Snapshots page's as
    /// well as one before a sync (decision 210, #2217).
    failing: Mutex<BTreeMap<RepositoryId, Failing>>,
}

/// A repository's streak of failed listings, and its entry in the
/// configuration as the last of them read it: an entry changed since may
/// mend what failed, so it is listed again without waiting (#2217).
#[derive(Debug)]
struct Failing {
    streak: FailedListings,
    entry: RepositoryConfig,
}

/// One repository's last listing: the machine ID it was judged for, when
/// it started on the machine's clock, and the newest snapshot another agent
/// tagged in it.
#[derive(Clone, Copy, Debug)]
struct Seen {
    agent: AgentId,
    at: Timestamp,
    others: OtherAgentsSnapshots,
}

impl OthersSnapshots {
    /// Keeps what a listing of `repository`, run for the machine `agent`
    /// and started `at` on its clock, showed: `snapshots`, in place of any
    /// earlier listing of it. The listing succeeded, so a streak of failed
    /// listings of it ends.
    pub fn listed(
        &self,
        repository: RepositoryId,
        agent: AgentId,
        at: Timestamp,
        snapshots: &[SnapshotSummary],
    ) {
        let others = OtherAgentsSnapshots::of(
            &agent,
            snapshots
                .iter()
                .map(|snapshot| (snapshot.time, snapshot.tags.as_slice())),
        );
        self.seen
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(repository.clone(), Seen { agent, at, others });
        self.failing
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&repository);
    }

    /// Notes that a listing of `repository`, its entry in the configuration
    /// `entry`, failed at `now`, which doubles the wait before the next;
    /// whether it starts a streak, as one whose last listing succeeded
    /// does.
    fn failed(&self, repository: &RepositoryId, entry: &RepositoryConfig, now: Timestamp) -> bool {
        let mut failing = self.failing.lock().unwrap_or_else(PoisonError::into_inner);
        match failing.get_mut(repository) {
            Some(known) => {
                known.streak = known.streak.again(now);
                known.entry.clone_from(entry);
                false
            }
            None => {
                failing.insert(
                    repository.clone(),
                    Failing {
                        streak: FailedListings::first(now),
                        entry: entry.clone(),
                    },
                );
                true
            }
        }
    }

    /// Whether a listing of `repository`, its entry in the configuration
    /// now `entry`, may run at `now`: none of it failed since one last
    /// succeeded, its entry changed since the last failure, a reference
    /// to where its password is included, or the wait after that failure
    /// has passed (#2217). A secret that changed behind the same reference
    /// waits.
    fn retry_due(
        &self,
        repository: &RepositoryId,
        entry: &RepositoryConfig,
        now: Timestamp,
    ) -> bool {
        self.failing
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(repository)
            .is_none_or(|failing| failing.entry != *entry || failing.streak.retry_due(now))
    }

    /// The listing of `repository` that stands for the machine `agent` at
    /// `now`: its last, when it was judged for `agent` and is no older than
    /// [`LISTING_LASTS`](domain::maintenance::LISTING_LASTS).
    fn standing(
        &self,
        repository: &RepositoryId,
        agent: &AgentId,
        now: Timestamp,
    ) -> Option<OtherAgentsSnapshots> {
        self.seen
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(repository)
            .filter(|seen| seen.agent == *agent && listing_stands(seen.at, now))
            .map(|seen| seen.others)
    }

    /// Whether the machine `agent` has to list `repository` at `now` to
    /// know whose snapshots it holds: no listing of it stands.
    pub fn due(&self, repository: &RepositoryId, agent: &AgentId, now: Timestamp) -> bool {
        self.standing(repository, agent, now).is_none()
    }

    /// Whether the last listing of `repository` judged for the machine
    /// `agent`, however old, showed another agent's snapshots still recent
    /// at `now`: a second owner may then prune it with a `keep-delete` this
    /// machine doesn't know (#2185). A repository never listed for `agent`
    /// shows none: a standalone machine lists only when a person or a prune
    /// asks, and the long budget then rests on its warning (I1).
    pub fn shows_others(&self, repository: &RepositoryId, agent: &AgentId, now: Timestamp) -> bool {
        self.seen
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(repository)
            .is_some_and(|seen| seen.agent == *agent && seen.others.recent_at(now))
    }

    /// What the machine `agent` reports of `repository`, which it asks
    /// `request` of, at `now` on its clock: whether it holds another
    /// agent's recent snapshots, as its last listing showed. One with no
    /// listing standing does.
    pub fn report(
        &self,
        repository: RepositoryId,
        request: Maintenance,
        agent: &AgentId,
        now: Timestamp,
    ) -> RepositoryReport {
        let holds_other_agents_snapshots = self
            .standing(&repository, agent, now)
            .is_none_or(|others| others.recent_at(now));
        RepositoryReport {
            repository,
            request,
            holds_other_agents_snapshots,
            floor: None,
        }
    }
}

/// An engine that notes, of each listing it runs, what [`OthersSnapshots`]
/// keeps: the repository the listing opened, when it opened it, and the
/// snapshots it found. Every event passes on as it came.
pub struct NoteListings {
    inner: Arc<dyn Engine>,
    seen: Arc<OthersSnapshots>,
    agent: AgentId,
    clock: Arc<dyn Clock>,
}

impl NoteListings {
    /// Runs every job on `inner`, keeping in `seen` what its listings show,
    /// judged for the machine `agent`, as of their start on `clock`.
    pub fn new(
        inner: Arc<dyn Engine>,
        seen: Arc<OthersSnapshots>,
        agent: AgentId,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            inner,
            seen,
            agent,
            clock,
        }
    }
}

#[async_trait]
impl Engine for NoteListings {
    async fn run(&self, op: OperationId, job: Job) -> Result<RunningJob, EngineError> {
        if !matches!(job, Job::Ls(_)) {
            return self.inner.run(op, job).await;
        }
        let running = self.inner.run(op, job).await?;
        let seen = Arc::clone(&self.seen);
        let agent = self.agent;
        let clock = Arc::clone(&self.clock);
        // The repository the listing opened, as its start reports it: the
        // one its snapshots are of, and when it opened it, so a snapshot
        // made while the listing ran is never counted as seen.
        let mut opened = None;
        let events = running
            .events
            .inspect(move |event| match event {
                EngineEvent::Started { repository, .. } => {
                    opened = repository.clone().map(|id| (id, clock.now()));
                }
                EngineEvent::Succeeded(EngineResult::Snapshots(snapshots)) => {
                    if let Some((repository, at)) = opened.take() {
                        seen.listed(repository, agent, at, snapshots);
                    }
                }
                _ => {}
            })
            .boxed();
        Ok(RunningJob {
            events,
            control: running.control,
        })
    }
}

/// The listings a paired machine runs before each sync session (decision
/// 156), so that its report of a repository it asks to maintain says what
/// the repository holds rather than the "holds another agent's snapshots"
/// of one it hasn't listed.
pub struct ListingsDue {
    config: Arc<dyn ConfigStore>,
    operations: Arc<dyn OperationStore>,
    seen: Arc<OthersSnapshots>,
    listing: ListSnapshots,
    random: Arc<dyn Random>,
    agent: AgentId,
    clock: Arc<dyn Clock>,
}

impl ListingsDue {
    /// Listings of the repositories `config` asks to maintain here, through
    /// `listing`, whose engine notes them in `seen`, each under an
    /// operation ID drawn from `random`, unless `operations` has a
    /// maintenance of the repository running; judged for the machine
    /// `agent` on `clock`.
    pub fn new(
        config: Arc<dyn ConfigStore>,
        operations: Arc<dyn OperationStore>,
        seen: Arc<OthersSnapshots>,
        listing: ListSnapshots,
        random: Arc<dyn Random>,
        agent: AgentId,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            config,
            operations,
            seen,
            listing,
            random,
            agent,
            clock,
        }
    }

    /// Where these listings are noted: what the sync reports of each
    /// repository.
    pub fn seen(&self) -> &Arc<OthersSnapshots> {
        &self.seen
    }

    /// Lists, once each, every repository the configuration asks to
    /// maintain here (`local`) whose ID it records and that has no listing
    /// standing on the clock now: none of it, one for another machine ID,
    /// or one older than
    /// [`LISTING_LASTS`](domain::maintenance::LISTING_LASTS). None is
    /// listed while a maintenance of it runs here. A listing that fails is
    /// tried again at the first call once its wait has passed
    /// ([`FailedListings`], #2217); nothing here fails the sync, whose
    /// report then says the repository holds another agent's snapshots.
    pub async fn list(&self) {
        let config = match self.config.load().await {
            Ok(config) => config,
            // The sync's own read of the configuration fails the session
            // and says why.
            Err(_) => return,
        };
        for (alias, entry) in config.repositories() {
            let Some(id) = &entry.id else { continue };
            let now = self.clock.now();
            if entry.maintenance != Maintenance::Local
                || !self.seen.due(id, &self.agent, now)
                || !self.seen.retry_due(id, entry, now)
            {
                continue;
            }
            // A repository a maintenance holds is listed at a later sync,
            // once the maintenance has ended (decision 156).
            match self.operations.running_maintenance(Some(id)).await {
                Ok(None) => {}
                Ok(Some(_)) => continue,
                Err(error) => {
                    self.failed(id, entry, &format!("{error:?}"));
                    continue;
                }
            }
            let op = match self.random.token() {
                Ok(token) => {
                    let mut bytes = [0; 16];
                    for (byte, drawn) in bytes.iter_mut().zip(token) {
                        *byte = drawn;
                    }
                    OperationId::from_uuid(Uuid::from_bytes(bytes))
                }
                Err(error) => {
                    self.failed(id, entry, &format!("{error:?}"));
                    continue;
                }
            };
            // A listing that succeeds ends its repository's streak of
            // failures as the engine notes it in `seen`, as any other
            // listing does.
            if let Err(error) = self.listing.list(op, alias, entry).await {
                self.failed(id, entry, &format!("{error:?}"));
            }
        }
    }

    /// Since when each repository's listing has failed, while it does: the
    /// time of the first failure of its streak, on the machine's clock,
    /// until a listing of it succeeds, here or anywhere else the daemon
    /// lists it (decision 210).
    pub fn failing_since(&self) -> BTreeMap<RepositoryId, Timestamp> {
        self.seen
            .failing
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .map(|(repository, failing)| (repository.clone(), failing.streak.since()))
            .collect()
    }

    /// Warns that the listing of `repository`, its entry in the
    /// configuration `entry`, failed for `why`, unless its last listing
    /// failed too.
    fn failed(&self, repository: &RepositoryId, entry: &RepositoryConfig, why: &str) {
        if self.seen.failed(repository, entry, self.clock.now()) {
            log::warn!(
                "repository {} couldn't be listed before the sync with the hub, which is told \
                 that it may hold another machine's snapshots until a listing succeeds: {why}",
                repository.as_str()
            );
        }
    }
}

#[cfg(test)]
mod tests;
