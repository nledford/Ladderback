use super::preview::{ResticRefusal, log_restic_active};
use super::read::in_listing_turn;
use super::*;
use crate::ports::ScheduleStore;

impl RunMaintenance {
    /// Takes the assessed run's repository slot (I7): the operation is stored
    /// as running in the one step that decides it, or refused, naming the
    /// operation that holds the repository, with nothing stored. A run of a
    /// repository this agent no longer maintains is refused with
    /// [`MaintenanceError::NotOwner`], nothing stored. On success the run's
    /// own job has not been started: only `execute` starts it.
    ///
    /// A call dropped while it waits for the log may already have stored the
    /// operation as running, and the row then holds the repository until
    /// something ends it, which only the run does: a start dropped there
    /// leaves the repository held and nobody to run it. So a caller that can
    /// be dropped, as a route's handler is when its client hangs up, never
    /// awaits this on its own future. It assesses first, which is safe to drop,
    /// then starts and runs on a task of its own.
    pub async fn start(
        &self,
        assessment: MaintenanceAssessment,
    ) -> Result<PreparedMaintenance, MaintenanceError> {
        let operation = self.queued(&assessment);
        Ok(self.take_slot(assessment, operation, None, None).await?)
    }

    /// Takes the assessed run's place in the maintenance queue, under
    /// `maintenance-concurrency` as the configuration says now (decision
    /// 75, point 8). A run of a repository that has one going, running or
    /// waiting for its turn, is refused with [`MaintenanceError::Busy`],
    /// naming that one, with nothing stored (I7); while a restart holds the
    /// queue, every run is refused with [`MaintenanceError::RestartPending`],
    /// with nothing stored. A run whose turn comes at once is
    /// [`Queued::Turn`], stored nowhere yet; one that waits is stored as
    /// queued first, [`Queued::Waiting`].
    ///
    /// A call dropped once the queued row is stored leaves it queued until
    /// the next start ends it, so a caller that can be dropped awaits this,
    /// and what follows, on a task of its own, as it does [`Self::start`].
    pub async fn queue(
        &self,
        assessment: MaintenanceAssessment,
    ) -> Result<Queued, MaintenanceError> {
        let limit = self.load().await?.agent().maintenance_concurrency;
        let mut place = self
            .queue
            .unless_going_as(&assessment.alias, assessment.operation, limit)
            .map_err(|refused| match refused {
                NoPlace::Held => MaintenanceError::RestartPending,
                NoPlace::Going(Some(running)) => MaintenanceError::Busy { running },
                // Every run takes its place in the maintenance queue with its
                // operation, so the queue names one; were it ever to name
                // none, the run is refused all the same (I7).
                NoPlace::Going(None) => MaintenanceError::Store(StoreError::Unavailable {
                    detail: "the maintenance queue holds a run of the repository it can't name"
                        .to_owned(),
                }),
            })?;
        if place.turn().now_or_never().is_some() {
            return Ok(Queued::Turn(TurnNow { assessment, place }));
        }
        let operation = self.queued(&assessment);
        self.store
            .save(&operation, None)
            .await
            .map_err(MaintenanceError::Store)?;
        announce_queued(self.events.as_deref(), &operation).await;
        Ok(Queued::Waiting(WaitingMaintenance {
            assessment,
            operation: Box::new(operation),
            place,
        }))
    }

    /// The assessed run as an operation queued now, under the alias it was
    /// asked under.
    pub(super) fn queued(&self, assessment: &MaintenanceAssessment) -> Operation {
        Operation::queue(
            assessment.operation,
            assessment.job.kind(),
            assessment.trigger.clone(),
            assessment.job.target(),
            self.clock.now(),
        )
        .with_repository_alias(assessment.alias.clone())
    }

    /// Judges again whether restic writes to the repository of a prune
    /// whose slot is to be taken, as its assessment judged it (#2173): a
    /// queued prune may wait long after it was assessed. Refuses it while
    /// restic does, and when the listing fails, as the review of a prune
    /// does: restic went unjudged. Otherwise says the warning the run
    /// carries, if any: restic's locks couldn't be looked at, so the prune
    /// goes ahead without knowing. Logs nothing: the refusal is logged
    /// where it is applied. What it finds is kept in `judgments`, a scheduled
    /// prune's, whatever refuses the prune after it (decision 255, point 10).
    async fn restic_still_quiet(
        &self,
        op: OperationId,
        alias: &RepositoryAlias,
        job: &Job,
        judgments: Option<&dyn ScheduleStore>,
    ) -> Result<Option<Warning>, ResticRefusal> {
        let Some(access) = job.access() else {
            return Ok(None);
        };
        // The listing reads the repository's whole index, so it takes its
        // turn with the daemon's other listings (#710).
        let look = in_listing_turn(self.clock.as_ref(), &self.listings, async {
            Ok(self.look_for_restic(op, access).await)
        })
        .await
        .map_err(ResticRefusal::Unlisted)?;
        if let Some(judgments) = judgments {
            self.keep_judgment(alias, access.id.as_ref(), &look, judgments)
                .await;
        }
        look.quiet.map(|(_, warning)| warning)
    }

    /// Takes the repository's slot (I7) for `operation`, the assessed run
    /// as it was queued, and starts it, holding `place` until `execute`
    /// ends. `judgments` keeps what a scheduled prune finds of restic; none
    /// for a person's run.
    pub(super) async fn take_slot(
        &self,
        assessment: MaintenanceAssessment,
        mut operation: Operation,
        place: Option<Place>,
        judgments: Option<&dyn ScheduleStore>,
    ) -> Result<PreparedMaintenance, SlotRefused> {
        let MaintenanceAssessment {
            operation: _,
            alias,
            job,
            partition,
            other_hosts,
            mut warnings,
            trigger: _,
        } = assessment;
        let prune = matches!(job, Job::Prune(_));
        // A prune lists the repository to judge restic again, a read as
        // long as a read may take, so before the configuration's write
        // lock: no edit of a plan and no other repository's start waits for
        // it. Its judgment is applied once the lock is held, after the
        // refusals that come before it. It is as old as the listing's read
        // of the snapshots and the wait for the lock together, and that
        // wait may be long: another holder of the lock, as an approval's
        // read of a forget, may keep it for up to `READ_TIMEOUT`, and the
        // lock isn't fair, so a lock restic takes meanwhile goes unseen.
        let restic = if prune {
            self.restic_still_quiet(operation.id(), &alias, &job, judgments)
                .await
        } else {
            Ok(None)
        };
        // Read again under the configuration's write lock, held until the
        // slot is taken: maintenance turned off after the assessment, or
        // while this waits, refuses the run with nothing stored, and a
        // change of who maintains the repository waits for the run to hold
        // its slot, which keeps it maintained here until it ends (I1).
        let _writing = self.writes.lock().await;
        self.maintained(&alias).await?;
        // The repository the job opens is the one whose lease it needs.
        let opened = job.access().and_then(|access| access.id.as_ref());
        // A held prune is refused before the hub claims anything, so the
        // claim is the last refusal (decision 207).
        if prune {
            self.unheld(&alias, opened).await?;
        }
        let restic = restic.map_err(|refused| match refused {
            ResticRefusal::Active => {
                log_restic_active(&alias);
                SlotRefused::ResticActive
            }
            ResticRefusal::Unlisted(error) => {
                log::warn!(
                    "prune of {} refused: the repository couldn't be listed to judge again \
                     whether restic writes to it: {error:?}",
                    alias.as_str()
                );
                SlotRefused::Unlisted(Box::new(error))
            }
        })?;
        // Said once, though the assessment may have said it too.
        if let Some(warning) = restic
            && !warnings.contains(&warning)
        {
            warnings.push(warning);
        }
        let reads_only = matches!(job, Job::Check(_));
        let lease = self.leased(&alias, opened, Claim::Take, reads_only).await?;
        #[expect(
            clippy::expect_used,
            reason = "the operation is queued, as the run's own and nothing else's, until here"
        )]
        operation
            .start(self.clock.now())
            .expect("a queued operation starts");
        // Stored with the running row, so the run says them from the start:
        // how its secrets were read first, then the other hosts.
        for warning in warnings {
            let _ = operation.record_warning(warning);
        }
        if let Some(warning) =
            other_hosts_during(job.kind()).and_then(|during| other_hosts.warning(during))
        {
            let _ = operation.record_warning(warning);
        }
        match self.store.try_start(&operation).await {
            Ok(Start::Started) => Ok(PreparedMaintenance {
                operation,
                job,
                partition,
                lease,
                place,
            }),
            Ok(Start::Refused { running }) => Err(SlotRefused::Busy { running }),
            Err(error) => Err(SlotRefused::Store(error)),
        }
    }

    /// Refuses anything but a check on a machine whose data folder was
    /// copied from another computer, or that took a new machine ID since it
    /// started: its forget would take the other computer's snapshots for its
    /// own (I1, I6; decision 144). A check only reads, and still runs.
    pub(super) fn machine_maintains(&self, kind: &MaintenanceKind) -> Result<(), MaintenanceError> {
        if matches!(kind, MaintenanceKind::Check) || self.machine.maintains() {
            Ok(())
        } else {
            Err(MaintenanceError::DataFolderCopied)
        }
    }
}

/// Why this machine may not maintain a repository, as its log says after
/// "this machine", and the code its refusal answers.
pub(super) fn no_lease_because(why: &NoLease) -> (&'static str, &'static str) {
    match why {
        NoLease::NoneHeld => (
            "maintenance-no-lease",
            "is paired with a hub and it holds no lease on the repository from its hub",
        ),
        NoLease::RanOut => (
            "maintenance-no-lease",
            "is paired with a hub and its lease on the repository ran out on the hub's time",
        ),
        NoLease::RecoveryHold => (
            "maintenance-recovery-hold",
            "runs a hub recovered onto an empty data folder, whose recovery hold still runs",
        ),
        NoLease::HoldUnreadable => (
            "maintenance-recovery-hold-unreadable",
            "runs a hub that can't read its recovery hold file, so it maintains nothing of its own until a person mends the file and restarts the hub",
        ),
        NoLease::HeldBy { .. } => (
            "maintenance-held-by-machine",
            "runs the hub, and a machine paired with it holds the lease on the repository",
        ),
        NoLease::HeldByRemoved => (
            "maintenance-held-by-removed-machine",
            "runs the hub, and a machine removed from it still holds the lease on the repository",
        ),
        NoLease::HubStarting { .. } => (
            "maintenance-hub-starting",
            "runs a hub that has just started, and waits for machines whose reports named the repository",
        ),
        NoLease::HubRecovering => (
            "maintenance-hub-recovering",
            "runs a hub in recovery mode, which maintains nothing of its own",
        ),
        NoLease::HeldAfterLeaving { .. } => (
            "maintenance-held-after-leaving",
            "left its hub, and maintains nothing until every lease that hub could have granted has run out",
        ),
        NoLease::HoldAfterLeavingUnreadable => (
            "maintenance-hold-after-leaving-unreadable",
            "can't read whether it left a hub, and maintains nothing until it can",
        ),
        NoLease::HubForked => (
            "maintenance-hub-forked",
            "saw two hubs recovered from one Recovery Kit, so it runs nothing but checks until a token pairs it again",
        ),
        NoLease::HeldForMachineThatLeft { .. } => (
            "maintenance-held-for-machine-that-left",
            "runs the hub, and a machine held after leaving its previous hub, whose other machines may still maintain the repository, reported it or hasn't reported to this hub yet",
        ),
    }
}

#[cfg(test)]
#[cfg(feature = "fakes")]
mod place_tests;

/// A start reads again, under the configuration's write lock, that this
/// agent maintains the repository, so a change of who maintains it never
/// lands between that read and the slot (I1, decision 48).
#[cfg(test)]
#[cfg(feature = "fakes")]
mod start_tests;
