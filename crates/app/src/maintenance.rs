//! The maintenance use case: forget, prune and check, run manually by the
//! repository's local owner (technical design §7.3). Only a repository whose
//! entry asks for `local` is maintained here (I1): any other is refused with
//! [`MaintenanceError::NotOwner`] before the engine or the log is reached,
//! previews included, though its history can still be listed. A maintenance
//! operation takes its repository's I7 slot — `try_start` decides and
//! stores atomically — *before* the engine is started, and fails closed on
//! a refusal; nothing runs and nothing is stored then.
//!
//! Forget is decided, then done: the snapshots are listed (a read, no slot),
//! partitioned by who owns them (I6), each managed group's policy evaluated
//! through the `Retention` port, a policy that would keep nothing refused
//! before anything is removed, and the engine asked to remove exactly the
//! selected snapshots. Untagged and orphaned history is never named.
//!
//! A run is assessed, then started. `assess` is the reads and the decisions,
//! and stores nothing: a caller dropped there has left nothing behind. `start`
//! is the write that takes the slot, and a `start` dropped while it waits for
//! the log may have taken it already, so a caller that can be dropped runs
//! `start` and `execute` on a task of its own (`RunMaintenance::start`).
//!
//! A machine paired with a hub runs a forget, a prune, a check or an
//! adoption only while it holds a live lease on the repository from its
//! hub, judged on the hub's time; one that holds none is refused with
//! [`MaintenanceError::NoLease`] before anything is stored, and the
//! refusal is logged with why (§7.3, I1; §16, decision 151). A preview
//! changes nothing and takes no lock that writes, so it asks for none.

use std::future::Future;
use std::pin::{Pin, pin};
use std::sync::Arc;

use domain::maintenance::{
    AdoptSelection, AdoptionRefusal, ForgetComparison, ForgetPreview, ForgetSelection, ForgetSide,
    LeaseEpoch, ManagedPlan, NoLease, OrphanedGroup, OtherHosts, Ownership, Partition,
    SelectionToken, Snapshot, UnmanagedGroup,
};
use domain::planning::{AgentConfig, DataRead, Plan, ScheduledMaintenance};
use domain::{
    AgentId, OperationId, PlanId, RepositoryAlias, RepositoryId, SignedDuration, SnapshotId,
    Timestamp,
};
use futures::StreamExt;
use futures::future::{FusedFuture, FutureExt};
use futures::select_biased;

use crate::announce::{announce_end, announce_queued, announce_start, announce_topics};
use crate::execution::Finished;
use crate::log_write::save_within_bound;
use crate::ports::{
    CheckJob, Clock, ConfigError, ConfigStore, Deletion, DeletionGuard, Engine, EngineError,
    EngineEvent, EngineResult, EventBus, ForgetJob, Job, MAX_JOB_IDS, NormalizeSources,
    OperationStore, PruneJob, RepositoryAccess, Retention, RetentionError, RewriteJob, RunningJob,
    SnapshotSummary, SourcesError, Start, StoreError,
};
use crate::queue::{MaintenanceQueue, NoPlace, Place};
use crate::reads::ReadTurns;
use crate::repositories::ConfigWrites;
use crate::secrets::{ResolveError, ResolveRepository, ResolvedRepository};
use api::Topic;
use domain::execution::deadline::KeepDelete;
use domain::execution::plan_tags::PlanTags;
use domain::execution::skipped::SkippedRun;
use domain::execution::{
    FailureReason, Operation, OperationKind, Trigger, TurnRefusal, Warning, WarningKind,
};
use domain::secrets::SecretWarning;

mod execute;
mod preview;
mod read;
mod record;
mod scheduled;
mod start;
mod turn;
mod types;

pub use scheduled::ScheduledWaits;
pub use types::*;

use execute::other_hosts_during;
pub(crate) use read::{engine_error, run_read, within, within_read_timeout};
use read::{identify, list, retention_failed, sources_failed};
use start::no_lease_because;
use types::SlotRefused;

/// Runs maintenance manually on the local owner.
pub struct RunMaintenance {
    engine: Arc<dyn Engine>,
    clock: Arc<dyn Clock>,
    store: Arc<dyn OperationStore>,
    resolve: ResolveRepository,
    retention: Arc<dyn Retention>,
    config: Arc<dyn ConfigStore>,
    /// The configuration's write lock, which a start holds while it reads
    /// again that this agent maintains the repository and takes its slot: a
    /// change of who maintains it (`ChangeMaintainer`) runs under the same
    /// lock, so the two never interleave (I1).
    writes: Arc<ConfigWrites>,
    agent: AgentId,
    /// This machine's own name, which the engine records on a snapshot when
    /// neither its plan nor the agent names a host (`Plan::snapshot_host`).
    hostname: String,
    /// A plan's sources as the engine records them, so adoption's matching
    /// compares like with like.
    sources: Arc<dyn NormalizeSources>,
    /// Where the end of each run is announced, when anything listens.
    events: Option<Arc<dyn EventBus>>,
    /// Chooses the location an in-process open of the repository uses, as
    /// the engine's own choice does for every job (decision 80).
    locations: Option<Arc<crate::locations::ChooseLocation>>,
    /// Reads the stats after a check, when set.
    stats: Option<Arc<crate::stats::ReadStats>>,
    /// Where this machine stands: a copied data folder runs no maintenance
    /// but a check (§16, decision 144).
    machine: Arc<crate::machine::MachineStanding>,
    /// The leases from this machine's hub, when it may be paired with one:
    /// a paired machine runs maintenance only while it holds one (I1).
    leases: Option<Arc<crate::leases::MaintenanceLeases>>,
    /// On the hub, its registry of maintenance owners, which its own runs
    /// claim their repository in, as machines' claims are decided there
    /// (I1; decision 207).
    owners: Option<Arc<crate::ownership::RepositoryOwners>>,
    /// The maintenance queue every run takes its turn in, under the limit
    /// `maintenance-concurrency` sets (decision 75, point 8).
    queue: Arc<MaintenanceQueue>,
    /// The backups this machine runs now: a scheduled prune, or a check
    /// that reads data, waits for those to its repository (decision 184,
    /// point 5).
    running: Arc<crate::running::RunningBackups>,
    /// The scheduled runs that wait, the agent's own, which its stop
    /// records as skipped, cut off (decision 184, point 6).
    waits: Arc<ScheduledWaits>,
    /// The daemon's turns to list a repository, which a prune's listing at
    /// its start takes as its other listings do (#710, #2173).
    listings: Arc<ReadTurns>,
    /// Where each prune marks that it deletes, from its first delete to
    /// its run's end, so no pairing starts meanwhile (I1, #2214).
    deletions: Option<Arc<dyn DeletionGuard>>,
}

/// Drops, as the daemon starts, the marker of every prune that was
/// deleting when it stopped and whose worker has exited since (#2214). One
/// whose worker still runs, as one may after its daemon died, is kept and
/// logged: it refuses a pairing until the worker exits, and counts no more
/// from then on, dropped or not.
pub async fn sweep_deletions(guard: &dyn DeletionGuard) {
    match guard.drop_markers().await {
        Ok(0) => {}
        Ok(swept) => log::info!(
            "dropped the marks of {swept} prune(s) that were deleting when the daemon stopped"
        ),
        Err(error) => log::warn!(
            "couldn't drop the marks of the prunes that were deleting when the daemon stopped \
             ({})",
            error.code()
        ),
    }
    // A worker of the daemon that stopped may still be deleting: its mark
    // stays, and refuses a pairing until the worker exits (I1, #2214).
    if let Ok(kept) = guard.deleting().await {
        for marker in kept {
            log::warn!(
                "a prune of {} (operation {}) may still be deleting after the daemon that \
                 started it stopped: pairing waits until its worker ends",
                marker.repository.as_str(),
                marker.operation.as_uuid().hyphenated()
            );
        }
    }
}

impl RunMaintenance {
    #[expect(
        clippy::too_many_arguments,
        reason = "the composition root hands in each port and setting once, at start-up"
    )]
    pub fn new(
        engine: Arc<dyn Engine>,
        clock: Arc<dyn Clock>,
        store: Arc<dyn OperationStore>,
        resolve: ResolveRepository,
        retention: Arc<dyn Retention>,
        config: Arc<dyn ConfigStore>,
        writes: Arc<ConfigWrites>,
        agent: AgentId,
        hostname: String,
        sources: Arc<dyn NormalizeSources>,
    ) -> Self {
        Self {
            engine,
            clock,
            store,
            resolve,
            retention,
            config,
            writes,
            agent,
            hostname,
            sources,
            events: None,
            locations: None,
            stats: None,
            machine: Arc::default(),
            leases: None,
            owners: None,
            queue: Arc::default(),
            running: Arc::default(),
            waits: Arc::default(),
            listings: Arc::default(),
            deletions: None,
        }
    }

    /// Marks each prune as deleting on `guard` before its first delete, and
    /// drops the mark at its run's end; a prune that can't be marked
    /// deletes nothing (I1, #2214).
    pub fn with_deletion_guard(self, guard: Arc<dyn DeletionGuard>) -> Self {
        Self {
            deletions: Some(guard),
            ..self
        }
    }

    /// Opens the repository in-process, to apply a retention policy, at the
    /// location `locations` chooses, never the first by default (decision
    /// 80).
    pub fn with_locations(self, locations: Arc<crate::locations::ChooseLocation>) -> Self {
        Self {
            locations: Some(locations),
            ..self
        }
    }

    /// The access retention opens in-process: the location the choice
    /// makes now, for a repository reached at several, which a listing
    /// before it doesn't decide; the access itself for one location. With no
    /// choice to ask, a repository reached at several isn't opened at all.
    async fn in_process(
        &self,
        op: OperationId,
        access: &RepositoryAccess,
    ) -> Result<RepositoryAccess, MaintenanceError> {
        let several = access
            .entry
            .as_ref()
            .is_some_and(|saved| saved.entry.has_several_locations());
        if !several {
            return Ok(access.clone());
        }
        let Some(locations) = &self.locations else {
            return Err(MaintenanceError::Failed(FailureReason::NoLocationUsable));
        };
        locations
            .locate(op, access.clone())
            .await
            .map(|located| located.access)
            .map_err(|(reason, _)| MaintenanceError::Failed(reason))
    }

    /// Announces how each run ends on `events` (§4.4): once, after the last
    /// write to the log, whether the log took that write or not. A run of
    /// several engine jobs ends once, and so does a run that reads the
    /// repository first; a canceled run is announced as canceled.
    pub fn with_events(mut self, events: Arc<dyn EventBus>) -> Self {
        self.events = Some(events);
        self
    }

    /// Reads the repository's stats after each check that ends with a
    /// result, before its end is recorded (§16, decision 104).
    pub fn with_stats(mut self, stats: Arc<crate::stats::ReadStats>) -> Self {
        self.stats = Some(stats);
        self
    }

    /// Reads where this machine stands before each run and preview: a
    /// copied data folder's are refused (§16, decision 144).
    pub fn with_machine(mut self, machine: Arc<crate::machine::MachineStanding>) -> Self {
        self.machine = machine;
        self
    }

    /// On the hub, claims each run's repository through `owners`, the
    /// hub's registry of maintenance owners, as a machine's claim is
    /// decided there (I1, #2027).
    pub fn with_owners(mut self, owners: Arc<crate::ownership::RepositoryOwners>) -> Self {
        self.owners = Some(owners);
        self
    }

    /// Refuses each run, never a preview, while this machine is paired with
    /// a hub and holds no live lease on the repository (I1, §7.3).
    pub fn with_leases(mut self, leases: Arc<crate::leases::MaintenanceLeases>) -> Self {
        self.leases = Some(leases);
        self
    }

    /// Takes the maintenance queue's limit and places from `queue`, the
    /// agent's one, so the limit holds across every run (decision 75, point
    /// 8).
    pub fn with_queue(self, queue: Arc<MaintenanceQueue>) -> Self {
        Self { queue, ..self }
    }

    /// Reads this machine's running backups from `running`, the agent's
    /// own, so a scheduled prune, or a check that reads data, waits while
    /// one backs up to its repository (decision 184, point 5).
    pub fn with_running(self, running: Arc<crate::running::RunningBackups>) -> Self {
        Self { running, ..self }
    }

    /// Keeps each scheduled run that waits in `waits`, the agent's own, so
    /// a stop of the daemon records the runs it cuts off (decision 184,
    /// point 6).
    pub fn with_waits(self, waits: Arc<ScheduledWaits>) -> Self {
        Self { waits, ..self }
    }

    /// Takes the turns of a prune's listing at its start from `listings`,
    /// the daemon's turns to list a repository, shared with its other
    /// listings (#710).
    pub fn with_listings(self, listings: Arc<ReadTurns>) -> Self {
        Self { listings, ..self }
    }
}
