use super::*;

/// The `keep-delete` a manual prune uses when nothing else says: Ladderback's
/// own, [`KeepDelete::DEFAULT`], the one a created repository's scheduled
/// prune starts with too (decision 184, point 8).
pub fn default_keep_delete() -> KeepDelete {
    KeepDelete::DEFAULT
}

/// How long `assess` waits for each of its reads (the repository's ID, its
/// snapshot list, each plan's retention) before it gives up. A repository
/// that never answers would otherwise hold the caller's request open for ever.
pub const READ_TIMEOUT: SignedDuration = SignedDuration::from_mins(10);

/// Which maintenance operation to run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MaintenanceKind {
    Forget,
    /// Rewrites one foreign group with the tags of `into`, the plan it
    /// becomes history of (§7.3, step 3).
    Adopt(Adoption),
    Prune,
    Check,
}

/// One adoption: the group to rewrite, and the plan it becomes history of.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Adoption {
    pub from: AdoptionSource,
    pub into: PlanId,
}

/// The group an adoption rewrites.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AdoptionSource {
    /// The orphaned group these two tags name: another agent's plan, or a
    /// plan this configuration no longer has.
    Orphaned {
        /// The `ladderback-machine:` tag's text.
        agent: String,
        /// The `ladderback-plan:` tag's text.
        plan: String,
    },
    /// The unmanaged group whose host, label and paths equal the destination
    /// plan's host, label and sources.
    Unmanaged,
}

/// Why a maintenance run was refused before it started. A typed code, never
/// a sentence (§8.4).
#[derive(Debug, PartialEq)]
pub enum MaintenanceError {
    /// The configuration holds no repository under the alias asked for.
    UnknownRepository,
    /// This agent doesn't maintain the repository: its entry doesn't ask for
    /// `local` (I1, §7.3). Refused before the engine is asked anything.
    NotOwner,
    /// This machine is paired with a hub and holds no live lease on the
    /// repository from it (I1, §7.3): it never heard a grant, its hub
    /// granted the lease to no one or another agent, or the lease ran out
    /// on the hub's time. Refused before anything is stored.
    NoLease(NoLease),
    /// The hub holds the prune: this machine is paired with it, and another
    /// machine may be backing up to the repository, or this machine hasn't
    /// heard from its hub in the last 90 seconds (§7.3, layer 2; §16,
    /// decision 166). Refused before anything is stored.
    PruneHeld,
    /// Restic still writes to the repository: a lock it refreshed in the
    /// last 30 minutes, or a snapshot of it newer than Ladderback's first
    /// and within 7 days (#2173). Refused before anything is stored.
    ResticActive,
    /// The configuration couldn't be read or used: the store's own report,
    /// which says where a mistake is and never holds a value of the file,
    /// so a route refuses it as a save of it is refused (#347).
    Unavailable(Box<ConfigError>),
    Resolve(ResolveError),
    /// The repository couldn't be opened to learn its ID or list its
    /// snapshots. `detail` is the engine's own message.
    Engine {
        detail: String,
    },
    /// The listing or the identify failed.
    Failed(FailureReason),
    /// A read of the repository (its ID, its snapshot list, a plan's
    /// retention) was not answered within [`READ_TIMEOUT`], or a request of
    /// it ran out of the repository's own timeout first. Nothing was stored
    /// and the engine was stopped.
    TimedOut,
    /// A plan's policy is set and would keep nothing: the run is refused
    /// before anything is removed, and the plan is named.
    KeepsNothing {
        plan: PlanId,
    },
    /// The configuration holds no plan to adopt into, under the repository
    /// asked about. The argument `plan` names it.
    UnknownPlan {
        plan: PlanId,
    },
    /// The group an adoption named matches no plan of this agent: nothing
    /// was written.
    AdoptionNoMatch,
    /// More than one plan matches the group an adoption named. The plans
    /// are named; which one the history belongs to is the owner's decision.
    AdoptionAmbiguous {
        plans: Vec<PlanId>,
    },
    /// Another maintenance operation, `running`, already holds the
    /// repository (I7): nothing ran and nothing was stored.
    Busy {
        running: OperationId,
    },
    /// The operation log couldn't be written.
    Store(StoreError),
    /// A run was asked to act on the snapshots a preview named, and what it
    /// would act on now is not that: the repository changed in between.
    /// Nothing was removed or rewritten; preview again.
    SelectionChanged,
    /// A plan's retention policy is not one the engine accepts, so what it
    /// would remove can't be told: the run is refused before anything is
    /// removed, and the plan is named.
    InvalidRetention {
        plan: PlanId,
    },
    /// The data folder was copied from another computer, or a new machine
    /// ID was taken for the copy and is used from the next start: this
    /// machine keeps backing up and runs no forget, prune or adoption, nor
    /// previews one, lest it take another computer's snapshots for its own
    /// (I1, I6). Refused before the repository is opened.
    DataFolderCopied,
    /// A restart that waits for the running operations holds the
    /// maintenance queue, and starts no new run until the daemon is back
    /// (decision 94; decision 75, point 8). Nothing was stored.
    RestartPending,
}

/// What the hub does with its own claim on a repository it maintains
/// (decision 207): an assessment judges it and writes nothing; the slot
/// takes it, under the configuration's write lock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Claim {
    Judge,
    Take,
}

/// Why an assessment refused a run.
#[derive(Debug)]
pub(super) enum Unassessed {
    Refused(MaintenanceError),
    /// Restic still writes to `repository`, the one the prune's
    /// assessment opened (#2173): what a scheduled prune refused there
    /// records (#2398).
    ResticActive {
        repository: Option<RepositoryId>,
    },
}

impl Unassessed {
    /// The refusal, as a person's run is told it.
    pub(super) fn error(self) -> MaintenanceError {
        match self {
            Self::Refused(error) => error,
            Self::ResticActive { .. } => MaintenanceError::ResticActive,
        }
    }
}

impl From<MaintenanceError> for Unassessed {
    fn from(error: MaintenanceError) -> Self {
        Self::Refused(error)
    }
}

impl From<SlotRefused> for Unassessed {
    fn from(refused: SlotRefused) -> Self {
        MaintenanceError::from(refused).into()
    }
}

/// Why a run couldn't take its repository's slot (I7), when it started or
/// when its turn came: a start's own refusals, each told as the
/// [`MaintenanceError`] of its name.
#[derive(Debug)]
pub(super) enum SlotRefused {
    UnknownRepository,
    NotOwner,
    NoLease(NoLease),
    PruneHeld,
    ResticActive,
    /// The listing that judges restic again failed, having seen no lock
    /// restic holds (#2173): its own error.
    Unlisted(Box<MaintenanceError>),
    Unavailable(Box<ConfigError>),
    Busy {
        running: OperationId,
    },
    Store(StoreError),
}

impl From<SlotRefused> for MaintenanceError {
    fn from(refused: SlotRefused) -> Self {
        match refused {
            SlotRefused::UnknownRepository => Self::UnknownRepository,
            SlotRefused::NotOwner => Self::NotOwner,
            SlotRefused::NoLease(why) => Self::NoLease(why),
            SlotRefused::PruneHeld => Self::PruneHeld,
            SlotRefused::ResticActive => Self::ResticActive,
            SlotRefused::Unlisted(error) => *error,
            SlotRefused::Unavailable(error) => Self::Unavailable(error),
            SlotRefused::Busy { running } => Self::Busy { running },
            SlotRefused::Store(error) => Self::Store(error),
        }
    }
}

impl SlotRefused {
    /// How a run that waited for its turn ends when this refused it the
    /// slot (decision 75, point 8): failed with the refusal, as a start then
    /// would have been refused, with a configuration that can't be used, or
    /// as a prune's listing that judges restic again failed (#2173).
    /// A start the log itself refused is its error instead: the run stays
    /// queued, and the next start ends it (decision 73).
    pub(super) fn failure(self, alias: &RepositoryAlias) -> Result<FailureReason, StoreError> {
        let alias = alias.clone();
        let refusal = match self {
            Self::UnknownRepository => TurnRefusal::RepositoryUnknown { alias },
            Self::NotOwner => TurnRefusal::NotOwner { alias },
            Self::NoLease(NoLease::RecoveryHold) => TurnRefusal::RecoveryHold { alias },
            Self::NoLease(NoLease::HoldUnreadable) => TurnRefusal::RecoveryHoldUnreadable { alias },
            Self::NoLease(NoLease::HeldBy { machine }) => {
                TurnRefusal::HeldByMachine { alias, machine }
            }
            Self::NoLease(NoLease::HeldByRemoved) => TurnRefusal::HeldByRemovedMachine { alias },
            Self::NoLease(NoLease::HubStarting { machines }) => {
                let (count, machines) = domain::maintenance::named_machines(&machines);
                TurnRefusal::HubStarting {
                    alias,
                    count,
                    machines,
                }
            }
            Self::NoLease(NoLease::HubRecovering) => TurnRefusal::HubRecovering { alias },
            Self::NoLease(NoLease::HeldAfterLeaving { until }) => {
                TurnRefusal::HeldAfterLeaving { alias, until }
            }
            Self::NoLease(NoLease::HoldAfterLeavingUnreadable) => {
                TurnRefusal::HoldAfterLeavingUnreadable { alias }
            }
            Self::NoLease(NoLease::HubForked) => TurnRefusal::HubForked { alias },
            Self::NoLease(NoLease::HeldForMachineThatLeft { machine, until }) => {
                TurnRefusal::HeldForMachineThatLeft {
                    alias,
                    machine,
                    until,
                }
            }
            Self::NoLease(_) => TurnRefusal::NoLease { alias },
            Self::PruneHeld => TurnRefusal::PruneHeld { alias },
            Self::ResticActive => TurnRefusal::ResticActive { alias },
            // Failed as the listing did: a listing fails only as its engine
            // did, couldn't be had, or was given up at the read timeout,
            // which stops the engine with no result.
            Self::Unlisted(error) => {
                return Ok(match *error {
                    MaintenanceError::Failed(reason) => reason,
                    MaintenanceError::Engine { detail } => {
                        FailureReason::EngineUnavailable { detail }
                    }
                    _ => FailureReason::EngineExited { exit_code: None },
                });
            }
            Self::Busy { running } => TurnRefusal::Busy { running },
            Self::Unavailable(_) => return Ok(FailureReason::ConfigUnusable),
            Self::Store(error) => return Err(error),
        };
        Ok(FailureReason::TurnRefused(refusal))
    }
}

/// A maintenance run with every decision made and its I7 slot held: the
/// engine has not been started yet. `execute` runs it to its end.
pub struct PreparedMaintenance {
    pub(super) operation: Operation,
    pub(super) job: Job,
    /// What the forget selection found, for the run's own record; `None`
    /// for prune and check.
    pub(super) partition: Option<Partition>,
    /// The epoch of the lease the run started under; `None` on a machine
    /// that isn't paired. A prune deletes only under the same (§16,
    /// decision 161).
    pub(super) lease: Option<LeaseEpoch>,
    /// The run's place in the maintenance queue, kept until `execute` ends,
    /// however it ends, so the next run waits for this one (decision 75,
    /// point 8); `None` for a run [`RunMaintenance::start`] started outside
    /// the queue.
    pub(super) place: Option<Place>,
}

impl PreparedMaintenance {
    /// The operation as it stands: running, and holding its repository.
    pub fn operation(&self) -> &Operation {
        &self.operation
    }

    /// What the selection found in the repository, when the run is a forget.
    pub fn partition(&self) -> Option<&Partition> {
        self.partition.as_ref()
    }
}

/// A maintenance run with every decision made and nothing held: no row in
/// the log and no engine job left running. [`RunMaintenance::start`] takes
/// its repository's I7 slot.
pub struct MaintenanceAssessment {
    pub(super) operation: OperationId,
    /// The alias the run was asked under, which the log keeps with it.
    pub(super) alias: RepositoryAlias,
    pub(super) job: Job,
    pub(super) partition: Option<Partition>,
    pub(super) other_hosts: OtherHosts,
    /// What reading the repository's secrets told (#386), and that restic's
    /// locks couldn't be looked at (#2173): the run carries them from its
    /// start.
    pub(super) warnings: Vec<Warning>,
    /// What started the run: a person, or the repository's own schedule
    /// (decision 184). The log keeps it with the run.
    pub(super) trigger: Trigger,
}

impl MaintenanceAssessment {
    /// The other hosts the repository holds snapshots from, when it is
    /// maintained here (§7.3): the run carries them as a warning. A check
    /// only reads, so it has none.
    pub fn other_hosts(&self) -> &OtherHosts {
        &self.other_hosts
    }
}

/// An assessed run with its place in the maintenance queue (decision 75,
/// point 8): its turn came at once, or it waits for it, in the log as
/// queued.
pub enum Queued {
    /// Its turn came at once: [`RunMaintenance::start_turn`] takes its
    /// repository's slot, as [`RunMaintenance::start`] does.
    Turn(TurnNow),
    /// It waits for its turn, in the log as queued:
    /// [`RunMaintenance::run_waiting`] runs it once its turn comes.
    Waiting(WaitingMaintenance),
}

/// A maintenance run a repository's own schedule started (decision 184):
/// which, how, when it was due, and when the run after it is due, which
/// bounds how long it waits while it is held.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DueMaintenance {
    pub repository: RepositoryAlias,
    pub kind: ScheduledMaintenance,
    pub trigger: Trigger,
    /// When the run was due: its occurrence, which a skip records.
    pub due: Timestamp,
    /// The next occurrence, when a held run is skipped; `None` when the
    /// schedule has none, and the run waits as long as it is held.
    pub until: Option<Timestamp>,
}

/// How a scheduled run's wait for its place ended
/// ([`RunMaintenance::queue_scheduled`]): it has its place, kept with what
/// admitted its last try, its next occurrence came first and it was
/// skipped, its schedule was gone here after a wait, or its assessment
/// refused it and the refusal was recorded. The place is boxed,
/// as it is much larger than a skip.
pub enum ScheduledStart<G> {
    Queued {
        queued: Box<Queued>,
        admitted: G,
    },
    /// Skipped: `unrecorded` is why the skip couldn't be kept, if it
    /// couldn't; the run is skipped all the same.
    Skipped {
        skipped: SkippedRun,
        unrecorded: Option<StoreError>,
    },
    /// Ended with no skip: after a wait, the configuration no longer
    /// schedules the run here (#1808).
    Unscheduled,
    /// Refused at its assessment, before it took its place, and recorded
    /// as failed as a refusal at its turn is: a prune while restic still
    /// writes to the repository (#2398).
    Ended(Box<Finished>),
}

/// How a scheduled run that had its place ended
/// ([`RunMaintenance::run_scheduled`]).
pub enum ScheduledEnd {
    /// It ran, or ended before it ran as a person's run would: canceled
    /// while it waited, or refused at its turn.
    Finished(Box<Finished>),
    /// Its turn came at once, and its slot refused it, storing nothing:
    /// a refusal while restic writes is [`Self::Finished`], recorded.
    Refused(MaintenanceError),
    /// Its turn found backups holding it: its queued row left the history
    /// for the skipped runs. `unrecorded` is why the store couldn't do
    /// that, if it couldn't: its row is then still queued.
    Skipped {
        skipped: SkippedRun,
        unrecorded: Option<StoreError>,
    },
    /// Its turn found it no longer scheduled here, and its queued row left
    /// the history with no skip.
    Unscheduled,
    /// Its turn found it no longer scheduled here, and its queued row
    /// couldn't be taken out of the history.
    Unrecorded(StoreError),
}

/// A run whose turn came as it took its place.
pub struct TurnNow {
    pub(super) assessment: MaintenanceAssessment,
    pub(super) place: Place,
}

/// A run waiting for its turn, in the log as queued.
pub struct WaitingMaintenance {
    pub(super) assessment: MaintenanceAssessment,
    /// Boxed, as a waiting run is otherwise much larger than one whose turn
    /// came at once.
    pub(super) operation: Box<Operation>,
    pub(super) place: Place,
}

/// What a run would do, decided and not yet done (§7.3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MaintenancePreview {
    /// What each plan's policy lets go, and the history left alone.
    Forget(ForgetPreview),
    /// The snapshots an adoption would rewrite.
    Adopt(AdoptPreview),
    /// What a prune would do, from a dry run of the engine's own plan.
    Prune(PrunePreview),
    /// A check changes nothing.
    Check(CheckPreview),
}

impl MaintenancePreview {
    /// The selection a start must carry for the run to act on what this
    /// preview showed: a forget's and an adoption's; none for a prune or a
    /// check, which select nothing.
    pub fn selection(&self) -> Option<SelectionToken> {
        match self {
            Self::Forget(forget) => Some(forget.selection()),
            Self::Adopt(adopt) => Some(adopt.selection()),
            Self::Prune(_) | Self::Check(_) => None,
        }
    }
}

/// A preview, and the other hosts the repository holds snapshots from when
/// it is maintained here (§7.3), which the person reviewing the run is told
/// of. A check only reads, so its preview names none.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Previewed {
    pub preview: MaintenancePreview,
    pub other_hosts: OtherHosts,
    /// What the preview warns of besides the other hosts: that restic's
    /// locks couldn't be looked at.
    pub warnings: Vec<Warning>,
}

/// The snapshots an adoption would rewrite with the tags of `into`, newest
/// first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AdoptPreview {
    pub into: PlanId,
    pub snapshots: Vec<Snapshot>,
}

impl AdoptPreview {
    /// The fingerprint of what the adoption rewrites and where it goes.
    pub fn selection(&self) -> SelectionToken {
        SelectionToken::of_adoption(
            &self.into,
            self.snapshots.iter().map(|snapshot| &snapshot.id),
        )
    }
}

/// What a prune would do, as the engine's own dry-run plan counts it. The
/// plan is computed again when the prune runs, so these are estimates: the
/// repository can change in between.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PrunePreview {
    /// Packs the prune would mark for deletion: unused ones and ones to
    /// repack.
    pub packs_marked: u64,
    /// Packs it would delete now: marked by an earlier prune and past
    /// `keep_delete`.
    pub packs_deleted: u64,
    /// Packs an earlier prune marked that something uses again: this one
    /// would mark them for recovery, or bring back the ones marked for
    /// recovery at least `keep_delete` ago.
    pub packs_recovered: u64,
    /// The bytes the deletions would free.
    pub bytes_deleted: u64,
    /// How long a pack stays marked before a later prune deletes it (I2).
    pub keep_delete: KeepDelete,
}

/// What a check would do: it reads, and changes nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CheckPreview {
    /// Whether it reads every pack's data. A manual check reads the
    /// repository's structure only.
    pub read_data: bool,
}

/// One plan of this agent, and the snapshots it owns, newest first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlanHistory {
    pub plan: PlanId,
    pub snapshots: Vec<Snapshot>,
}

/// History carrying `ladderback-` tags no plan of this agent owns, and the
/// plans of the repository that could take it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OrphanedHistory {
    pub group: OrphanedGroup,
    pub adopt_into: Vec<PlanId>,
}

/// Untagged history, and the plans whose host, label and sources equal its.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnmanagedHistory {
    pub group: UnmanagedGroup,
    pub adopt_into: Vec<PlanId>,
}

/// A repository's snapshots by who owns them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RepositoryGroups {
    /// Every plan of this agent on the repository, in the configuration's
    /// order, the ones with no snapshots too.
    pub plans: Vec<PlanHistory>,
    pub orphaned: Vec<OrphanedHistory>,
    pub unmanaged: Vec<UnmanagedHistory>,
    /// The hosts other than this one that the repository holds snapshots
    /// from, when it is maintained here (§7.3).
    pub other_hosts: OtherHosts,
}
