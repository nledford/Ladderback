use super::read::{in_listing_turn, list_with_activity};
use super::*;
use crate::ports::{RepositoryKey, ScheduleStore};
use domain::fleet::{DeletionMarker, PairingUnderway};
use domain::repository_activity::{
    LockCheck, ResticActivity, ResticJudgment, restic_activity, restic_writing,
};

impl RunMaintenance {
    /// Whether a manual check reads every pack's data. It doesn't: a check a
    /// person starts reads the repository's structure only. A scheduled one
    /// reads what its entry's `read-data-subset` says (decision 184).
    const CHECK_READS_DATA: bool = false;

    /// Decides what the run does, from reads alone: the configuration, the
    /// repository's ID and, for a forget, an adoption or a prune, its
    /// snapshots, which also tell the other hosts a run warns of (§7.3).
    /// Nothing is stored, no I7 slot is taken and no engine job is left
    /// running, so a caller that is dropped here, because the client that
    /// asked went away, has left nothing behind. Every refusal that doesn't
    /// need the slot (an unknown repository, one this agent doesn't maintain,
    /// a policy that keeps nothing, an adoption that matches no group, a
    /// listing that failed) is made here, before the log is touched, and each
    /// read gives up after [`READ_TIMEOUT`].
    pub async fn assess(
        &self,
        op: OperationId,
        alias: &RepositoryAlias,
        kind: MaintenanceKind,
    ) -> Result<MaintenanceAssessment, MaintenanceError> {
        self.assess_with(op, alias, kind, None, None)
            .await
            .map_err(Unassessed::error)
    }

    /// [`assess`](Self::assess) for a run the repository's own schedule
    /// started (decision 184): the operation is recorded with `trigger`, a
    /// check reads what the entry's `[check]` table says, and every refusal
    /// is the one a person's run would meet. What a prune's assessment finds
    /// of restic is kept in `judgments`, whatever becomes of the prune after
    /// it (decision 255, point 10).
    pub async fn assess_scheduled(
        &self,
        op: OperationId,
        alias: &RepositoryAlias,
        kind: ScheduledMaintenance,
        trigger: Trigger,
        judgments: &dyn ScheduleStore,
    ) -> Result<MaintenanceAssessment, MaintenanceError> {
        self.scheduled_assessment(op, alias, kind, trigger, judgments)
            .await
            .map_err(Unassessed::error)
    }

    /// [`assess_scheduled`](Self::assess_scheduled), a refusal while restic
    /// still writes telling the repository the assessment opened.
    pub(super) async fn scheduled_assessment(
        &self,
        op: OperationId,
        alias: &RepositoryAlias,
        kind: ScheduledMaintenance,
        trigger: Trigger,
        judgments: &dyn ScheduleStore,
    ) -> Result<MaintenanceAssessment, Unassessed> {
        let kind = match kind {
            ScheduledMaintenance::Check => MaintenanceKind::Check,
            ScheduledMaintenance::Prune => MaintenanceKind::Prune,
        };
        let scheduled = Scheduled { trigger, judgments };
        self.assess_with(op, alias, kind, None, Some(scheduled))
            .await
    }

    /// [`assess`](Self::assess) for a run a person reviewed: refused with
    /// [`MaintenanceError::SelectionChanged`], before the slot is taken, when
    /// what the run would act on is not what `selection` names. Nothing is
    /// removed or rewritten then. A prune and a check select nothing, so a
    /// selection holds them to nothing.
    pub async fn assess_previewed(
        &self,
        op: OperationId,
        alias: &RepositoryAlias,
        kind: MaintenanceKind,
        selection: &SelectionToken,
    ) -> Result<MaintenanceAssessment, MaintenanceError> {
        self.assess_with(op, alias, kind, Some(selection), None)
            .await
            .map_err(Unassessed::error)
    }

    async fn assess_with(
        &self,
        op: OperationId,
        alias: &RepositoryAlias,
        kind: MaintenanceKind,
        held: Option<&SelectionToken>,
        scheduled: Option<Scheduled<'_>>,
    ) -> Result<MaintenanceAssessment, Unassessed> {
        self.machine_maintains(&kind)?;
        // Only reads run before the slot is taken, and none before this
        // agent is found to maintain the repository.
        let config = self.maintained(alias).await?;
        let (access, mut warnings) = self.identified(op, &config, alias).await?;
        // A scheduled prune looks for restic before the lease and the rest
        // may refuse it, so what it finds is kept whatever becomes of it
        // (decision 255, point 10). Restic's own refusal still comes last.
        let looked = match &scheduled {
            Some(scheduled) if matches!(kind, MaintenanceKind::Prune) => {
                let look = self.look_for_restic(op, &access).await;
                self.keep_judgment(alias, access.id.as_ref(), &look, scheduled.judgments)
                    .await;
                Some(look)
            }
            _ => None,
        };
        let reads_only = matches!(kind, MaintenanceKind::Check);
        self.leased(alias, access.id.as_ref(), Claim::Judge, reads_only)
            .await?;
        // A scheduled prune the hub holds waits for it rather than ends
        // (decision 184, point 5); the hold is judged again as it takes
        // its slot, as a person's prune's is.
        if matches!(kind, MaintenanceKind::Prune) && scheduled.is_none() {
            self.unheld(alias, access.id.as_ref()).await?;
        }

        let (other_hosts, partition, job) = match kind {
            MaintenanceKind::Forget => {
                let (listed, forget) = self.forget_of(op, &config, alias, &access).await?;
                held_to(held, || forget.selection())?;
                (
                    // The forget's own listing tells the hosts.
                    self.other_hosts_in(&config, alias, &listed).await,
                    Some(listed.partition),
                    Job::Forget(ForgetJob {
                        repository: access,
                        ids: forget.removal(),
                    }),
                )
            }
            MaintenanceKind::Adopt(adoption) => {
                let (listed, snapshots) = self
                    .adoption_of(op, &config, alias, &access, &adoption)
                    .await?;
                let adopt = AdoptPreview {
                    into: adoption.into.clone(),
                    snapshots,
                };
                held_to(held, || adopt.selection())?;
                let ids = adopt
                    .snapshots
                    .iter()
                    .map(|snapshot| snapshot.id.clone())
                    .collect();
                let tags = PlanTags::new(adoption.into, self.agent);
                (
                    self.other_hosts_in(&config, alias, &listed).await,
                    Some(listed.partition),
                    Job::Rewrite(RewriteJob {
                        repository: access,
                        ids,
                        tags,
                    }),
                )
            }
            MaintenanceKind::Prune => (
                {
                    let look = match looked {
                        Some(look) => look,
                        None => self.look_for_restic(op, &access).await,
                    };
                    let (other_hosts, unchecked) = self
                        .listed_other_hosts(&config, alias, &access, look)
                        .await
                        .map_err(|error| match error {
                            MaintenanceError::ResticActive => Unassessed::ResticActive {
                                repository: access.id.clone(),
                            },
                            error => Unassessed::Refused(error),
                        })?;
                    warnings.extend(unchecked);
                    other_hosts
                },
                None,
                Job::Prune(PruneJob {
                    repository: access,
                    keep_delete: scheduled_keep_delete(&config, alias, scheduled.is_some()),
                }),
            ),
            MaintenanceKind::Check => (
                // A check only reads, so it lists nothing and warns of nothing.
                OtherHosts::default(),
                None,
                Job::Check(CheckJob {
                    repository: access,
                    read: scheduled_read(&config, alias, scheduled.is_some()),
                }),
            ),
        };

        Ok(MaintenanceAssessment {
            operation: op,
            alias: alias.clone(),
            job,
            partition,
            other_hosts,
            warnings,
            trigger: scheduled.map_or(Trigger::Manual, |scheduled| scheduled.trigger),
        })
    }

    /// What `kind` would do, decided from a read of the repository and told
    /// before anything runs: a read like a snapshot listing, so it takes no
    /// I7 slot and writes nothing to the operation log. A forget and an
    /// adoption return the snapshots they would act on and a selection a
    /// later [`assess_previewed`](Self::assess_previewed) can be held to.
    /// The decision is the one [`assess`](Self::assess) makes, so what a
    /// person reviews is what a run acts on.
    pub async fn preview(
        &self,
        op: OperationId,
        alias: &RepositoryAlias,
        kind: &MaintenanceKind,
    ) -> Result<Previewed, MaintenanceError> {
        self.machine_maintains(kind)?;
        let (preview, other_hosts, warnings) = match kind {
            MaintenanceKind::Check => {
                // A check needs nothing of the repository to say what it
                // does, only that this agent maintains it. It only reads, so
                // it lists nothing and warns of nothing.
                self.maintained(alias).await?;
                Ok::<_, MaintenanceError>((
                    MaintenancePreview::Check(CheckPreview {
                        read_data: Self::CHECK_READS_DATA,
                    }),
                    OtherHosts::default(),
                    Vec::new(),
                ))
            }
            MaintenanceKind::Forget => {
                let config = self.maintained(alias).await?;
                let access = self.open(&config, alias).await?;
                let (listed, forget) = self.forget_of(op, &config, alias, &access).await?;
                Ok((
                    MaintenancePreview::Forget(forget),
                    self.other_hosts_in(&config, alias, &listed).await,
                    Vec::new(),
                ))
            }
            MaintenanceKind::Adopt(adoption) => {
                let config = self.maintained(alias).await?;
                let access = self.open(&config, alias).await?;
                let (listed, snapshots) = self
                    .adoption_of(op, &config, alias, &access, adoption)
                    .await?;
                Ok((
                    MaintenancePreview::Adopt(AdoptPreview {
                        into: adoption.into.clone(),
                        snapshots,
                    }),
                    self.other_hosts_in(&config, alias, &listed).await,
                    Vec::new(),
                ))
            }
            MaintenanceKind::Prune => {
                // Opened as the prune opens it, so through the cache.
                let config = self.maintained(alias).await?;
                let (access, _) = self.identified(op, &config, alias).await?;
                let look = self.look_for_restic(op, &access).await;
                let (other_hosts, unchecked) = self
                    .listed_other_hosts(&config, alias, &access, look)
                    .await?;
                let keep_delete = default_keep_delete();
                let job = Job::PrunePlan(PruneJob {
                    repository: access,
                    keep_delete,
                });
                let EngineResult::PrunePlan(plan) =
                    run_read(self.engine.as_ref(), self.clock.as_ref(), op, job).await?
                else {
                    return Err(MaintenanceError::Failed(FailureReason::EngineExited {
                        exit_code: None,
                    }));
                };
                Ok((
                    MaintenancePreview::Prune(PrunePreview {
                        packs_marked: plan.packs_marked,
                        packs_deleted: plan.packs_deleted,
                        packs_recovered: plan.packs_recovered,
                        bytes_deleted: plan.bytes_deleted,
                        keep_delete,
                    }),
                    other_hosts,
                    unchecked.into_iter().collect(),
                ))
            }
        }?;
        Ok(Previewed {
            preview,
            other_hosts,
            warnings,
        })
    }

    /// What a forget would do to the repository `alias` under the
    /// configuration `before` and under `after`, from one listing of it, as
    /// a proposal's forget preview tells it (§16, decision 89, point 8). A
    /// side under which this agent doesn't maintain the repository forgets
    /// nothing and isn't evaluated; with neither, the repository isn't
    /// read. A side whose forget a policy keeping nothing would refuse is
    /// told as such, beside the other side. A read like
    /// [`preview`](Self::preview): no I7 slot, nothing in the operation
    /// log, nothing removed. Its listing holds one of `turns`, the daemon's
    /// turns to list a repository (#710).
    pub async fn compare_forget(
        &self,
        op: OperationId,
        before: &AgentConfig,
        after: &AgentConfig,
        alias: &RepositoryAlias,
        turns: &ReadTurns,
    ) -> Result<ForgetComparison, MaintenanceError> {
        let maintains = |config: &AgentConfig| {
            config
                .repository(alias)
                .is_some_and(|entry| Ownership::owned_here(entry.maintenance))
        };
        let before_plans = maintains(before).then(|| plans_of(before, alias));
        let after_plans = maintains(after).then(|| plans_of(after, alias));
        // The repository is opened as the configuration a forget would
        // then run under holds it.
        let config = match (&before_plans, &after_plans) {
            (None, None) => {
                return Ok(ForgetComparison {
                    before: ForgetSide::NotMaintained,
                    after: ForgetSide::NotMaintained,
                });
            }
            (_, Some(_)) => after,
            (Some(_), None) => before,
        };
        // A copied data folder's forget would take the other computer's
        // snapshots for its own: told as its forget preview is (decision
        // 144), before the repository is opened.
        self.machine_maintains(&MaintenanceKind::Forget)?;
        let access = self.open(config, alias).await?;
        // The listing holds one of the daemon's turns to list. The turn
        // ends with the listing; the retention reads after it run in the
        // daemon, not in a worker reading the whole index. Its snapshots
        // are partitioned for each side's plans, then dropped before the
        // retention reads.
        let (snapshots, _) =
            in_listing_turn(self.clock.as_ref(), turns, self.listed(op, access.clone())).await?;
        let partitioned = |plans: Vec<ManagedPlan>| {
            let partition = ForgetSelection::partition(&snapshots, &self.agent, &plans);
            (plans, partition)
        };
        let before_side = before_plans.map(partitioned);
        let after_side = after_plans.map(partitioned);
        drop(snapshots);
        let mut opened = None;
        let mut side = async |plans_side: Option<(Vec<ManagedPlan>, Partition)>| {
            let Some((plans, partition)) = plans_side else {
                return Ok(ForgetSide::NotMaintained);
            };
            // A policy keeping nothing refuses that side's forget, which
            // then removes nothing; the other side is still told.
            match self
                .forget_over(op, &access, &mut opened, &plans, &partition)
                .await
            {
                Ok(preview) => Ok(ForgetSide::Forgets(preview)),
                Err(MaintenanceError::KeepsNothing { plan }) => {
                    Ok(ForgetSide::KeepsNothing { plan })
                }
                Err(error) => Err(error),
            }
        };
        let before = side(before_side).await?;
        let after = side(after_side).await?;
        Ok(ForgetComparison { before, after })
    }

    /// The repository's snapshots grouped by who owns them (§7.3), as a
    /// read: every plan of this agent on the repository, the history no plan
    /// of this agent owns, and for each group of it the plans that could
    /// take it. A read, so it is answered whoever maintains the repository.
    pub async fn groups(
        &self,
        op: OperationId,
        alias: &RepositoryAlias,
    ) -> Result<RepositoryGroups, MaintenanceError> {
        let config = self.load().await?;
        let access = self.open(&config, alias).await?;
        let managed = plans_of(&config, alias);
        let listed = self.partitioned(op, access, &managed).await?;
        let other_hosts = self.other_hosts_in(&config, alias, &listed).await;
        let partition = listed.partition;
        let plans = repository_plans(&config, alias);
        // Only an unmanaged group is matched by a plan's sources, so only
        // then does the engine's own spelling of them need asking. A plan
        // whose sources can't be read claims nothing.
        let normalized: Vec<Plan> = if partition.unmanaged.is_empty() {
            Vec::new()
        } else {
            self.normalized(&plans)
                .await
                .into_iter()
                .filter_map(|(_, result)| result.ok())
                .collect()
        };
        // Which plan takes orphaned history is the person's choice, so every
        // plan of the repository is offered, to a group an adoption can name:
        // it names both tags, so a group missing one can't be adopted.
        let every_plan: Vec<PlanId> = plans.iter().map(|plan| plan.id.clone()).collect();
        let mut owned = partition.managed;
        let claimants = AdoptSelection::claimants(
            &partition.unmanaged,
            config.agent(),
            &self.hostname,
            &normalized,
        );
        Ok(RepositoryGroups {
            plans: managed
                .iter()
                .map(|plan| PlanHistory {
                    plan: plan.plan.clone(),
                    snapshots: owned
                        .iter()
                        .position(|group| group.plan == plan.plan)
                        .map_or_default(|at| owned.swap_remove(at).snapshots),
                })
                .collect(),
            orphaned: partition
                .orphaned
                .into_iter()
                .map(|group| OrphanedHistory {
                    adopt_into: if group.agent.is_some() && group.plan.is_some() {
                        every_plan.clone()
                    } else {
                        Vec::new()
                    },
                    group,
                })
                .collect(),
            unmanaged: partition
                .unmanaged
                .into_iter()
                .zip(claimants)
                .map(|(group, adopt_into)| UnmanagedHistory { group, adopt_into })
                .collect(),
            other_hosts,
        })
    }

    /// The configuration, as it is now.
    pub(super) async fn load(&self) -> Result<AgentConfig, MaintenanceError> {
        self.config
            .load()
            .await
            .map_err(|error| MaintenanceError::Unavailable(Box::new(error)))
    }

    /// The configuration, once it shows that this agent maintains the
    /// repository `alias` (I1, §7.3): refused with
    /// [`MaintenanceError::NotOwner`] otherwise, before anything else is
    /// asked of the repository.
    pub(super) async fn maintained(
        &self,
        alias: &RepositoryAlias,
    ) -> Result<AgentConfig, SlotRefused> {
        let config = self
            .config
            .load()
            .await
            .map_err(|error| SlotRefused::Unavailable(Box::new(error)))?;
        let repository = config
            .repository(alias)
            .ok_or(SlotRefused::UnknownRepository)?;
        if !Ownership::owned_here(repository.maintenance) {
            return Err(SlotRefused::NotOwner);
        }
        Ok(config)
    }

    /// The access to the repository `alias` names in `config`. The access
    /// names the repository ID the configuration recorded for it, when it
    /// recorded one, so the engine opens that repository or none (§7.3),
    /// and the entry it was made from, so the ID it opens is recorded in an
    /// entry that records none (§6.1, decision 57).
    async fn open(
        &self,
        config: &AgentConfig,
        alias: &RepositoryAlias,
    ) -> Result<RepositoryAccess, MaintenanceError> {
        Ok(self.resolved(config, alias).await?.access)
    }

    /// As [`open`](Self::open), with what reading the secrets told.
    async fn resolved(
        &self,
        config: &AgentConfig,
        alias: &RepositoryAlias,
    ) -> Result<ResolvedRepository, MaintenanceError> {
        let repository = config
            .repository(alias)
            .ok_or(MaintenanceError::UnknownRepository)?;
        self.resolve
            .resolve_saved(alias, repository)
            .await
            .map_err(MaintenanceError::Resolve)
    }

    /// As [`open`](Self::open), with the access naming the repository's ID,
    /// as a run opens it: the ID names the repository in the log, which is
    /// what I7 holds it by, and the engine gives a job the repository's
    /// cache by it. A read reports it. Comes with what reading the secrets
    /// told, which a run carries (#386).
    async fn identified(
        &self,
        op: OperationId,
        config: &AgentConfig,
        alias: &RepositoryAlias,
    ) -> Result<(RepositoryAccess, Vec<Warning>), MaintenanceError> {
        let ResolvedRepository {
            mut access,
            warnings,
        } = self.resolved(config, alias).await?;
        let id = identify(
            self.engine.as_ref(),
            self.clock.as_ref(),
            op,
            access.clone(),
        )
        .await?;
        access.id = Some(id);
        Ok((
            access,
            warnings.iter().map(SecretWarning::warning).collect(),
        ))
    }

    /// Refuses a run on `repository`, the one the configuration's `alias`
    /// opened, while this machine is paired with a hub and holds no live
    /// lease on it, and logs why (I1, §7.3). Otherwise it answers the
    /// lease's epoch, `None` when the machine isn't paired. On the hub, its
    /// own registry of owners decides too, and a repository whose ID isn't
    /// known is refused: with [`Claim::Take`], the run claims the
    /// repository there, in the step that decides machines' claims; with
    /// [`Claim::Judge`], as an assessment asks, it is judged without
    /// writing anything. Either is refused while a machine holds it, the
    /// start window waits for a machine whose reports named it, or the hub
    /// is in recovery mode (I1; decision 207). A hub pairs with no other
    /// hub (I10), but a pairing it keeps all the same refuses as it does a
    /// machine, as that hub's machines may hold the repository.
    pub(super) async fn leased(
        &self,
        alias: &RepositoryAlias,
        repository: Option<&RepositoryId>,
        claim: Claim,
        reads_only: bool,
    ) -> Result<Option<LeaseEpoch>, SlotRefused> {
        let refused = |why: NoLease| {
            let (code, because) = no_lease_because(&why);
            log::warn!(
                "maintenance of {} refused ({code}): this machine {because}",
                alias.as_str(),
            );
            SlotRefused::NoLease(why)
        };
        let paired = match &self.leases {
            Some(leases) if reads_only => leases.permits_check(repository).await,
            Some(leases) => leases.permits(repository).await,
            None => Ok(None),
        };
        let paired = paired.map_err(refused)?;
        let Some(owners) = &self.owners else {
            return Ok(paired);
        };
        let Some(repository) = repository else {
            log::warn!(
                "maintenance of {} refused (maintenance-no-lease): this machine runs the hub, \
                 which claims only a repository whose ID it knows",
                alias.as_str(),
            );
            return Err(SlotRefused::NoLease(NoLease::NoneHeld));
        };
        let judged = match claim {
            Claim::Take => owners
                .claim_own(self.agent, repository)
                .await
                .map(|claimed| claimed.map(Some)),
            Claim::Judge => owners.would_claim(self.agent, repository).await,
        };
        judged.map_err(SlotRefused::Store)?.map_err(refused)
    }

    /// Refuses a prune of `repository` the hub holds, as another machine
    /// may be backing up to it (§7.3, layer 2; §16, decision 166): checked
    /// at the start only, as a backup that starts later reads the index the
    /// prune left. A machine that isn't paired is never held. A refusal is
    /// logged.
    pub(super) async fn unheld(
        &self,
        alias: &RepositoryAlias,
        repository: Option<&RepositoryId>,
    ) -> Result<(), SlotRefused> {
        let Some(leases) = &self.leases else {
            return Ok(());
        };
        if leases.prune_held(repository).await {
            log::warn!(
                "prune of {} refused (maintenance-prune-held): this machine is paired with a \
                 hub, and another machine may be backing up to the repository",
                alias.as_str()
            );
            return Err(SlotRefused::PruneHeld);
        }
        Ok(())
    }

    /// Marks `operation`, a prune at its first delete, as deleting on the
    /// guard, when one is set, so no pairing starts until its run ends
    /// (I1, #2214). Whether it may go on: one that can't be marked deletes
    /// nothing, and the refusal is logged with why; one that meets a
    /// pairing under way isn't marked, and deletes nothing (#2215).
    pub(super) async fn marked_deleting(&self, operation: &Operation) -> Result<(), FailureReason> {
        let Some(guard) = &self.deletions else {
            return Ok(());
        };
        let Some(repository) = operation.repository_alias() else {
            log::warn!(
                "a prune deletes nothing: it names no repository, so it can't be marked as \
                 deleting"
            );
            return Err(FailureReason::DeletionUnmarked);
        };
        let marker = DeletionMarker {
            operation: operation.id(),
            repository: repository.clone(),
            since: self.clock.now(),
        };
        match guard.begin_deletion(&marker).await {
            Ok(Ok(())) => Ok(()),
            Ok(Err(PairingUnderway)) => {
                log::warn!(
                    "prune of {} deletes nothing: a pairing of this machine is under way, and \
                     its new hub may let another machine maintain the repository",
                    repository.as_str()
                );
                Err(FailureReason::PairingUnderway)
            }
            Err(error) => {
                log::warn!(
                    "prune of {} deletes nothing: it couldn't be marked as deleting ({})",
                    repository.as_str(),
                    error.code()
                );
                Err(FailureReason::DeletionUnmarked)
            }
        }
    }

    /// Whether a prune that has come to its first delete may delete: while
    /// this machine may still maintain `repository` under `started`, the
    /// lease the run started under, judged again now, never renewed (§7.3;
    /// §16, decision 161). A lease granted again since, at a new epoch, may
    /// have let another machine maintain the repository meanwhile, so it
    /// refuses, as does a machine paired or unpaired since. On the hub, the
    /// lease is the hub's own in its registry of owners (decision 207), and
    /// a pairing it keeps all the same refuses as it does a machine (I10).
    /// A machine that isn't paired, and wasn't, and isn't the hub, always
    /// may. A refusal is logged with why.
    pub(super) async fn deletion(
        &self,
        operation: &Operation,
        repository: Option<&RepositoryId>,
        started: Option<LeaseEpoch>,
    ) -> Deletion {
        if self.leases.is_none() && self.owners.is_none() {
            return Deletion::Permitted;
        }
        let alias = operation
            .repository_alias()
            .map_or("the repository", RepositoryAlias::as_str);
        let paired = match &self.leases {
            Some(leases) => leases.permits(repository).await,
            None => Ok(None),
        };
        let judged = match (paired, &self.owners) {
            // On the hub, its own registry judges once a pairing it keeps,
            // if any, permits too (decisions 185 and 207, I10).
            (Ok(_), Some(owners)) => {
                let Some(repository) = repository else {
                    log::warn!(
                        "prune of {alias} deletes nothing (maintenance-hub-lease-lapsed): the \
                         hub doesn't know the repository's ID"
                    );
                    return Deletion::Refused;
                };
                match owners.own_lease(self.agent, repository).await {
                    Ok(own) => own,
                    Err(error) => {
                        log::warn!(
                            "prune of {alias} deletes nothing (maintenance-hub-lease-lapsed): \
                             the hub couldn't read its registry of owners ({})",
                            error.code()
                        );
                        return Deletion::Refused;
                    }
                }
            }
            (paired, _) => paired,
        };
        let why = match judged {
            Ok(now) if now == started => return Deletion::Permitted,
            Ok(now) => match (started, now, self.owners.is_some()) {
                (Some(_), Some(_), _) => {
                    "holds a lease granted since the run started, not the one \
                                       it started under"
                }
                (Some(_), None, true) => {
                    "runs the hub, whose own lease on the repository lapsed since the run \
                     started"
                }
                (Some(_), None, false) => "was unpaired from its hub since the run started",
                (None, _, true) => "runs the hub, which held no lease when the run started",
                (None, _, false) => "was paired with a hub since the run started",
            }
            .to_owned(),
            Err(why) => no_lease_because(&why).1.to_owned(),
        };
        let code = if self.owners.is_some() {
            "maintenance-hub-lease-lapsed"
        } else {
            "maintenance-lease-lapsed"
        };
        log::warn!("prune of {alias} deletes nothing ({code}): this machine {why}");
        Deletion::Refused
    }

    /// The repository's snapshots, from one listing, with the ID of the
    /// repository it opened.
    async fn listed(
        &self,
        op: OperationId,
        access: RepositoryAccess,
    ) -> Result<(Vec<Snapshot>, Option<RepositoryId>), MaintenanceError> {
        let (listed, opened) = list(self.engine.as_ref(), self.clock.as_ref(), op, access).await?;
        Ok((listed.iter().map(selected).collect(), opened))
    }

    /// The repository's snapshots partitioned by who owns them, from one
    /// listing. The listing and the copies the partition is made from are
    /// dropped before this returns, so the long reads that follow (a plan's
    /// retention) don't hold them.
    async fn partitioned(
        &self,
        op: OperationId,
        access: RepositoryAccess,
        plans: &[ManagedPlan],
    ) -> Result<Listed, MaintenanceError> {
        let (snapshots, opened) = self.listed(op, access).await?;
        Ok(Listed {
            partition: ForgetSelection::partition(&snapshots, &self.agent, plans),
            opened,
        })
    }

    /// What a forget would do to the repository, from one listing of it. A
    /// preview and a run are both made from this value, so what a person
    /// reviews is what a run removes (I6).
    async fn forget_of(
        &self,
        op: OperationId,
        config: &AgentConfig,
        alias: &RepositoryAlias,
        access: &RepositoryAccess,
    ) -> Result<(Listed, ForgetPreview), MaintenanceError> {
        let plans = plans_of(config, alias);
        let listed = self.partitioned(op, access.clone(), &plans).await?;
        let forget = self
            .forget_over(op, access, &mut None, &plans, &listed.partition)
            .await?;
        Ok((listed, forget))
    }

    /// What each of `plans`' policies would remove of its group in
    /// `partition`. Retention opens the repository in process once, kept in
    /// `opened` for the next evaluation.
    async fn forget_over(
        &self,
        op: OperationId,
        access: &RepositoryAccess,
        opened: &mut Option<RepositoryAccess>,
        plans: &[ManagedPlan],
        partition: &Partition,
    ) -> Result<ForgetPreview, MaintenanceError> {
        let mut removals = Vec::new();
        for plan in plans {
            let Some(group) = partition
                .managed
                .iter()
                .find(|group| group.plan == plan.plan)
            else {
                // A plan with no snapshots has nothing a policy could
                // remove, so its policy refuses nothing.
                continue;
            };
            // Checked per group, before anything is selected: a policy that
            // would keep nothing removes the plan's whole history, which is
            // the user's decision to make explicitly, not a rule's.
            if plan.policy.keeps_nothing() {
                return Err(MaintenanceError::KeepsNothing {
                    plan: plan.plan.clone(),
                });
            }
            // An empty policy keeps everything (§6.1), so the plan loses
            // nothing. It is never evaluated: rustic's retention refuses a
            // policy that sets no `keep-*` option.
            if plan.policy.is_empty() {
                continue;
            }
            let at = match opened.take() {
                Some(at) => at,
                None => self.in_process(op, access).await?,
            };
            let ids = within_read_timeout(
                self.clock.as_ref(),
                self.retention
                    .removes(&at, &plan.policy, &group.snapshots)
                    .map(|answer| answer.map_err(|error| retention_failed(error, &plan.plan))),
            )
            .await?;
            *opened = Some(at);
            removals.push((plan.plan.clone(), ids));
        }
        Ok(ForgetPreview::new(partition, removals))
    }

    /// The snapshots an adoption would rewrite, newest first, from one
    /// listing of the repository.
    async fn adoption_of(
        &self,
        op: OperationId,
        config: &AgentConfig,
        alias: &RepositoryAlias,
        access: &RepositoryAccess,
        adoption: &Adoption,
    ) -> Result<(Listed, Vec<Snapshot>), MaintenanceError> {
        // Only a plan of this repository can take history: a plan of another
        // repository, or none at all, would leave the rewritten snapshots
        // orphaned again.
        let plans = repository_plans(config, alias);
        if !plans.iter().any(|plan| plan.id == adoption.into) {
            return Err(MaintenanceError::UnknownPlan {
                plan: adoption.into.clone(),
            });
        }
        let managed = plans_of(config, alias);
        let listed = self.partitioned(op, access.clone(), &managed).await?;
        let partition = &listed.partition;
        let group = match &adoption.from {
            AdoptionSource::Orphaned { agent, plan } => {
                AdoptSelection::orphaned(partition, agent, plan)
                    .ok_or(MaintenanceError::AdoptionNoMatch)?
                    .snapshots
                    .clone()
            }
            AdoptionSource::Unmanaged => {
                let mut normalized = Vec::new();
                for (id, result) in self.normalized(&plans).await {
                    match result {
                        Ok(plan) => normalized.push(plan),
                        // Only the destination has to be readable: a plan
                        // whose sources can't be read matches nothing.
                        Err(error) if id == adoption.into => return Err(sources_failed(error)),
                        Err(_) => {}
                    }
                }
                let into = normalized
                    .iter()
                    .find(|plan| plan.id == adoption.into)
                    .ok_or(MaintenanceError::UnknownPlan {
                        plan: adoption.into.clone(),
                    })?;
                AdoptSelection::unmanaged(
                    partition,
                    config.agent(),
                    &self.hostname,
                    into,
                    &normalized,
                )
                .map_err(|refusal| match refusal {
                    AdoptionRefusal::NoMatch => MaintenanceError::AdoptionNoMatch,
                    AdoptionRefusal::Ambiguous { plans } => {
                        MaintenanceError::AdoptionAmbiguous { plans }
                    }
                })?
                .snapshots
                .clone()
            }
        };
        Ok((listed, group))
    }

    /// Each of `plans` with its sources as the engine records them, so
    /// matching an unmanaged group compares like with like: rustic resolves
    /// symlinks when it records a snapshot's paths. A plan whose sources
    /// can't be read (a drive that is not mounted, a folder renamed) fails
    /// alone, and the others are unaffected.
    async fn normalized(&self, plans: &[Plan]) -> Vec<(PlanId, Result<Plan, SourcesError>)> {
        futures::future::join_all(plans.iter().map(|plan| async {
            let normalized = self
                .sources
                .normalized(&plan.sources)
                .await
                .map(|sources| Plan {
                    sources,
                    ..plan.clone()
                });
            (plan.id.clone(), normalized)
        }))
        .await
    }

    /// Whether this machine, paired with a hub, holds no live lease on
    /// `opened`, the ID of the repository the job opened, so it forgets and
    /// prunes nothing there and warns of no other host (#1671): never for a
    /// machine that isn't paired. Judged by the opened ID, as a run judges
    /// its lease, so an entry that records no ID agrees with the run (#2453).
    async fn unleased(&self, opened: Option<&RepositoryId>) -> bool {
        match &self.leases {
            Some(leases) => leases.permits(opened).await.is_err(),
            None => false,
        }
    }

    /// The other hosts of the repository `alias` among the snapshots of
    /// `listed`, one listing of it (§7.3); none on a paired machine that
    /// holds no lease on the repository the listing opened.
    async fn other_hosts_in(
        &self,
        config: &AgentConfig,
        alias: &RepositoryAlias,
        listed: &Listed,
    ) -> OtherHosts {
        if self.unleased(listed.opened.as_ref()).await {
            return OtherHosts::default();
        }
        let partition = &listed.partition;
        let snapshots = partition
            .managed
            .iter()
            .flat_map(|group| &group.snapshots)
            .chain(partition.orphaned.iter().flat_map(|group| &group.snapshots))
            .chain(
                partition
                    .unmanaged
                    .iter()
                    .flat_map(|group| &group.snapshots),
            );
        OtherHosts::of(
            config,
            alias,
            &self.agent,
            &self.hostname,
            self.clock.now(),
            snapshots,
        )
    }

    /// The other hosts of the repository `alias`, for a run that lists
    /// nothing of its own (a prune), from its `look` for restic, which also
    /// refuses the prune while restic still writes to the repository (#2173)
    /// and warns when its locks couldn't be looked at. Only a repository this
    /// agent maintains gets this far. A paired machine that holds no lease
    /// on it still looks at restic, so its preview tells restic writes there
    /// (#2399), but warns of no other host.
    async fn listed_other_hosts(
        &self,
        config: &AgentConfig,
        alias: &RepositoryAlias,
        access: &RepositoryAccess,
        look: ResticLook,
    ) -> Result<(OtherHosts, Option<Warning>), MaintenanceError> {
        let (listed, warning) = look.quiet.map_err(|refused| match refused {
            ResticRefusal::Active => {
                log_restic_active(alias);
                MaintenanceError::ResticActive
            }
            ResticRefusal::Unlisted(error) => error,
        })?;
        if self.unleased(access.id.as_ref()).await {
            return Ok((OtherHosts::default(), warning));
        }
        let snapshots: Vec<Snapshot> = listed.iter().map(selected).collect();
        Ok((
            OtherHosts::of(
                config,
                alias,
                &self.agent,
                &self.hostname,
                self.clock.now(),
                &snapshots,
            ),
            warning,
        ))
    }

    /// Lists the repository and judges whether restic still writes to it,
    /// which refuses a prune of it (#2173): a lock restic refreshed in the
    /// last 30 minutes, or a restic snapshot newer than Ladderback's first
    /// and within 7 days of now. Locks that couldn't be looked at, as a remote
    /// backend's, let it go ahead with a warning. The listing comes back.
    /// A listing that fails after it saw a fresh lock refuses all the same;
    /// one that fails otherwise leaves restic unjudged, and says why. The
    /// caller logs the refusal where it applies it.
    pub(super) async fn look_for_restic(
        &self,
        op: OperationId,
        access: &RepositoryAccess,
    ) -> ResticLook {
        let began = self.clock.now();
        let judged = |activity| {
            Some(ResticJudgment {
                activity,
                began,
                ended: self.clock.now(),
            })
        };
        let (listed, locks) = list_with_activity(
            self.engine.as_ref(),
            self.clock.as_ref(),
            op,
            access.clone(),
        )
        .await;
        let listed = match listed {
            Ok(listed) => listed,
            // A lock restic holds refuses whatever the snapshots say.
            Err(_) if locks == Some(LockCheck::Fresh) => {
                return ResticLook {
                    judgment: judged(ResticActivity::Active),
                    quiet: Err(ResticRefusal::Active),
                };
            }
            Err(error) => {
                return ResticLook {
                    judgment: None,
                    quiet: Err(ResticRefusal::Unlisted(error)),
                };
            }
        };
        // A listing that succeeds telling nothing of the locks couldn't look.
        let activity = restic_activity(
            listed
                .iter()
                .map(|snapshot| (snapshot.time, snapshot.program_version.as_str())),
            locks.unwrap_or(LockCheck::Unchecked),
            self.clock.now(),
        );
        ResticLook {
            judgment: judged(activity),
            quiet: match activity {
                ResticActivity::Active => Err(ResticRefusal::Active),
                ResticActivity::LocksUnchecked => Ok((listed, Some(restic_unchecked()))),
                ResticActivity::Quiet => Ok((listed, None)),
            },
        }
    }

    /// Keeps in `judgments` what a scheduled prune's `look` found of restic
    /// in `repository`, the one `alias` opened (decision 255, point 10), and
    /// tells live pages when it begins, changes or ends what the repository
    /// needs attention for. A judgment the store refuses is logged: it never
    /// decides what becomes of the prune.
    pub(super) async fn keep_judgment(
        &self,
        alias: &RepositoryAlias,
        repository: Option<&RepositoryId>,
        look: &ResticLook,
        judgments: &dyn ScheduleStore,
    ) {
        let (Some(repository), Some(judgment)) = (repository, &look.judgment) else {
            return;
        };
        // Judgments that can't be read cost only a hint: the status summary
        // reports them itself.
        let writing = async || {
            let known = judgments
                .restic_judgments(RepositoryKey::Id(repository))
                .await;
            restic_writing(&known.unwrap_or_default())
        };
        let before = writing().await;
        if let Err(error) = judgments
            .record_restic_judgment(repository, alias, judgment)
            .await
        {
            log::warn!(
                "what the scheduled prune of {} found of restic couldn't be kept ({}), so the \
                 status summary may not say whether restic writes there",
                alias.as_str(),
                error.code()
            );
            return;
        }
        if writing().await != before {
            announce_topics(self.events.as_deref(), &[Topic::RepositoryAttention]).await;
        }
    }
}

/// What makes a run a scheduled one: its trigger, and where what its prune
/// finds of restic is kept.
struct Scheduled<'a> {
    trigger: Trigger,
    judgments: &'a dyn ScheduleStore,
}

/// A prune's look at whether restic still writes to its repository (#2173).
pub(super) struct ResticLook {
    /// What it found and when; `None` when the listing failed, having seen
    /// no lock restic holds.
    judgment: Option<ResticJudgment>,
    /// The repository's snapshots, with the warning of locks that couldn't
    /// be looked at, or why the prune can't go ahead.
    pub(super) quiet: Result<(Vec<SnapshotSummary>, Option<Warning>), ResticRefusal>,
}

/// One listing of a repository: its snapshots partitioned by who owns
/// them, and the ID of the repository it opened, which the lease is judged
/// by (#2453): an entry may record none (decision 57).
struct Listed {
    partition: Partition,
    opened: Option<RepositoryId>,
}

/// Why a prune's look at restic (#2173) didn't let it go ahead.
pub(super) enum ResticRefusal {
    /// Restic still writes to the repository.
    Active,
    /// The listing failed, having seen no lock restic holds, so restic
    /// couldn't be judged.
    Unlisted(MaintenanceError),
}

/// Logs the prune of `alias` refused while restic still writes to it.
pub(super) fn log_restic_active(alias: &RepositoryAlias) {
    log::warn!(
        "prune of {} refused (maintenance-restic-active): restic is still writing to the \
         repository",
        alias.as_str()
    );
}

/// That a prune goes ahead without knowing whether restic writes to its
/// repository (#2173).
pub(super) fn restic_unchecked() -> Warning {
    Warning {
        kind: WarningKind::ResticLocksUnchecked,
        item: None,
        during: "prune".to_owned(),
        detail: String::new(),
    }
}

/// The plans of `config` that back up the repository `alias`, with their
/// retention policies: what a forget run on that repository manages.
fn plans_of(config: &AgentConfig, alias: &RepositoryAlias) -> Vec<ManagedPlan> {
    config
        .plans()
        .iter()
        .filter(|plan| plan.repository == *alias)
        .map(|plan| ManagedPlan {
            plan: plan.id.clone(),
            policy: plan.retention.clone(),
        })
        .collect()
}

/// The plans of `config` that back up the repository `alias`.
fn repository_plans(config: &AgentConfig, alias: &RepositoryAlias) -> Vec<Plan> {
    config
        .plans()
        .iter()
        .filter(|plan| plan.repository == *alias)
        .cloned()
        .collect()
}

/// Refuses a run that is held to a selection other than the one it would
/// now act on: the repository changed after the person reviewed it. `now`
/// is only worked out when the run is held to one: it reads every snapshot
/// of the selection.
fn held_to(
    held: Option<&SelectionToken>,
    now: impl FnOnce() -> SelectionToken,
) -> Result<(), MaintenanceError> {
    match held {
        Some(held) if *held != now() => Err(MaintenanceError::SelectionChanged),
        _ => Ok(()),
    }
}

/// One snapshot of a listing, as the selection reads it.
fn selected(summary: &SnapshotSummary) -> Snapshot {
    Snapshot {
        id: summary.id.clone(),
        time: summary.time,
        offset: summary.offset,
        hostname: summary.hostname.clone(),
        label: summary.label.clone(),
        tags: summary.tags.clone(),
        paths: summary.paths.clone(),
    }
}

#[cfg(test)]
#[cfg(feature = "fakes")]
mod config_tests;

#[cfg(test)]
#[cfg(feature = "fakes")]
mod secret_tests;

#[cfg(test)]
#[cfg(feature = "fakes")]
mod restic_tests;

/// How long a prune of `alias` keeps what it marks: its entry's `[prune]`
/// table's `keep-delete` for a `scheduled` run (decision 184), the default
/// for one a person starts.
fn scheduled_keep_delete(
    config: &AgentConfig,
    alias: &RepositoryAlias,
    scheduled: bool,
) -> KeepDelete {
    let prune = config
        .repository(alias)
        .and_then(|entry| entry.schedules.prune.as_ref());
    match prune {
        Some(prune) if scheduled => prune.keep_delete,
        _ => default_keep_delete(),
    }
}

/// What a check of `alias` reads: what its entry's `[check]` table says for
/// a `scheduled` run (decision 184), the structure only for one a person
/// starts.
fn scheduled_read(config: &AgentConfig, alias: &RepositoryAlias, scheduled: bool) -> DataRead {
    let check = config
        .repository(alias)
        .and_then(|entry| entry.schedules.check.as_ref());
    match check {
        Some(check) if scheduled => check.read,
        _ => DataRead::Structure,
    }
}
