use super::*;

impl RunMaintenance {
    /// Runs the prepared job to its end, playing the engine's events into
    /// the operation, and records the outcome. The operation is already
    /// running, so the engine's own `Started` changes nothing.
    ///
    /// A forget or rewrite that names more snapshots than one engine job
    /// takes ([`MAX_JOB_IDS`]) runs as several jobs one after the other, as
    /// one operation with one summary. Each job removes or rewrites only
    /// snapshots the selection named, so a run that ends partway (a failure,
    /// a cancel) leaves the earlier jobs' work done and the rest untouched;
    /// the operation says so in a warning, and a later run selects what is
    /// left.
    pub async fn execute(
        &self,
        prepared: PreparedMaintenance,
        cancel: impl Future<Output = ()> + Send,
    ) -> Finished {
        let PreparedMaintenance {
            mut operation,
            job,
            partition: _,
            lease,
            // Held until the run ends, however it ends, the future dropped
            // with it: the queue's next run waits for this one's end.
            place: _place,
        } = prepared;
        // The log has had the operation running since `start` stored it, so
        // the news can go out now, once however many jobs the run takes (#305).
        announce_start(self.events.as_deref(), &operation, None).await;
        let mut result = None;
        let mut recording_errors = Vec::new();
        let mut cancel = pin!(cancel.fuse());
        let ruled = crate::locations::ruled_positions(&job);
        // The repository a check reads the stats of once it has a result.
        let checked = match &job {
            Job::Check(check) => check
                .repository
                .entry
                .as_ref()
                .map(|saved| (saved.alias.clone(), check.repository.clone())),
            _ => None,
        };
        let jobs = split(job);
        let total: usize = jobs.iter().map(names).sum();
        let last = jobs.len().saturating_sub(1);
        // What the jobs finished so far reported, merged into one.
        let mut done: Option<EngineResult> = None;
        for (index, job) in jobs.into_iter().enumerate() {
            // A cancel that came while the last job was finishing is seen
            // before another worker is started.
            if index > 0 && futures::poll!(cancel.as_mut()).is_ready() {
                note_partial(&mut operation, done.as_ref(), total);
                let _ = operation.cancel(self.clock.now());
                break;
            }
            // The repository a prune's question is answered for.
            let repository = job.access().and_then(|access| access.id.clone());
            let running = match self.engine.run(operation.id(), job).await {
                Ok(running) => running,
                Err(error) => {
                    note_partial(&mut operation, done.as_ref(), total);
                    let _ = operation.fail(FailureReason::from(error), self.clock.now());
                    break;
                }
            };
            match self
                .play(
                    &mut operation,
                    running,
                    cancel.as_mut(),
                    done.as_ref(),
                    total,
                    &ruled,
                    repository.as_ref(),
                    lease,
                )
                .await
            {
                Played::Reported(reported) => {
                    let merged = merge(done.take(), reported);
                    if index == last {
                        if operation.succeed(self.clock.now()).is_ok() {
                            result = Some(merged);
                        }
                        break;
                    }
                    done = Some(merged);
                }
                Played::Ended => break,
            }
        }
        // A check that ended with a result reads the stats before its end is
        // recorded, so it still holds the repository meanwhile (I7, decision
        // 104). A read that fails is the daemon's to note, never the check's.
        // A cancel meanwhile stops only the read: the check's outcome stands
        // and is recorded at once.
        let stats_failed = match (&self.stats, checked, &result) {
            (Some(stats), Some((alias, access)), Some(_)) => {
                let mut read = pin!(stats.read_with(operation.id(), &alias, access).fuse());
                select_biased! {
                    read = read => read.err(),
                    () = cancel.as_mut() => None,
                }
            }
            _ => None,
        };
        self.end_deletion(&operation).await;
        self.record(&operation, &result, &mut recording_errors)
            .await;
        announce_end(self.events.as_deref(), &operation).await;
        Finished {
            operation,
            result,
            recording_errors,
            stats_failed,
        }
    }

    /// Plays one engine job's events into the operation until it reports a
    /// result (the operation is left running for the caller to settle) or
    /// the operation ends: failed, or canceled. `done` is what the jobs
    /// before this one finished, `total` how many snapshots the whole run
    /// names, and `ruled` the positions of the repository's locations that
    /// have a rule. A prune's question is answered for `repository`, under
    /// `lease`, the lease the run started under.
    #[expect(
        clippy::too_many_arguments,
        reason = "one run's state, passed down from `execute` alone"
    )]
    async fn play(
        &self,
        operation: &mut Operation,
        running: RunningJob,
        mut cancel: Pin<&mut (impl FusedFuture<Output = ()> + Send)>,
        done: Option<&EngineResult>,
        total: usize,
        ruled: &[u8],
        repository: Option<&RepositoryId>,
        lease: Option<LeaseEpoch>,
    ) -> Played {
        let RunningJob {
            events,
            mut control,
        } = running;
        // A cancel made before the engine was up is honored at once, not
        // raced against the events the engine already has ready: the client
        // was told it was accepted.
        if futures::poll!(cancel.as_mut()).is_ready() {
            control.stop().await;
            note_partial(operation, done, total);
            let _ = operation.cancel(self.clock.now());
            return Played::Ended;
        }
        let mut events = events.fuse();
        loop {
            select_biased! {
                event = events.next() => {
                    let Some(event) = event else {
                        note_partial(operation, done, total);
                        let _ = operation.fail(
                            FailureReason::EngineExited { exit_code: None },
                            self.clock.now(),
                        );
                        return Played::Ended;
                    };
                    match event {
                        // The operation started before the engine did; its
                        // own `Started` is news from someone else's run.
                        // A dump's header and pieces are a download's, and
                        // a look at locks a listing's, never a maintenance
                        // run's.
                        EngineEvent::Started { .. }
                        | EngineEvent::Dumping(_)
                        | EngineEvent::Piece(_)
                        | EngineEvent::Locks(_) => {}
                        // A prune at its first delete asks, and is answered
                        // as the run started, under the same lease. A cancel
                        // there before the answer is given, already or once
                        // the lease is checked, is honored instead: the
                        // client was told it was accepted, so the prune is
                        // told no and stopped.
                        EngineEvent::DeletionAsked(ask) => {
                            // Marked first, a standalone machine too: no
                            // pairing starts from here to the run's end. A
                            // prune that can't be marked, or meets a pairing
                            // under way, deletes nothing, and says why (I1,
                            // #2214, #2215); a cancel there, or
                            // already, wins, and the run's end drops a mark
                            // that was made.
                            let marked = self.marked_deleting(operation).await;
                            let answer = if futures::poll!(cancel.as_mut()).is_ready() {
                                Err(None)
                            } else if let Err(reason) = marked {
                                Err(Some(reason))
                            } else {
                                let answer = self.deletion(operation, repository, lease).await;
                                if futures::poll!(cancel.as_mut()).is_ready() {
                                    Err(None)
                                } else {
                                    Ok(answer)
                                }
                            };
                            match answer {
                                Ok(answer) => ask.answer(answer),
                                Err(failure) => {
                                    ask.answer(Deletion::Refused);
                                    control.stop().await;
                                    note_partial(operation, done, total);
                                    let now = self.clock.now();
                                    let _ = match failure {
                                        Some(reason) => operation.fail(reason, now),
                                        None => operation.cancel(now),
                                    };
                                    return Played::Ended;
                                }
                            }
                        }
                        EngineEvent::Progress(_) => {
                            let _ = operation.report_progress();
                        }
                        EngineEvent::Warning(warning) => {
                            let _ = operation.record_warning(warning);
                        }
                        EngineEvent::Succeeded(reported) => return Played::Reported(reported),
                        // A run of several jobs keeps the first job's choice:
                        // the operation says once where it went.
                        EngineEvent::Located(record) => {
                            if operation.locations().is_none() {
                                let _ = operation.record_locations(record, |position| {
                                    ruled.contains(&position)
                                });
                            }
                        }
                        EngineEvent::Failed(reason) => {
                            // The hub's own prune was refused under its own
                            // lease, not a hub's: it says so (decision 207).
                            let reason = match reason {
                                FailureReason::LeaseLapsed if self.owners.is_some() => {
                                    FailureReason::HubLeaseLapsed
                                }
                                reason => reason,
                            };
                            note_partial(operation, done, total);
                            let _ = operation.fail(reason, self.clock.now());
                            return Played::Ended;
                        }
                    }
                }
                () = cancel => {
                    control.stop().await;
                    note_partial(operation, done, total);
                    let _ = operation.cancel(self.clock.now());
                    return Played::Ended;
                }
            }
        }
    }
}

impl RunMaintenance {
    /// Drops a prune's mark that it deletes as its run ends, however it
    /// ends, so a pairing may start again (#2214). One that can't be
    /// dropped is logged; it stops counting once the run's worker has
    /// exited, and the next start drops it.
    async fn end_deletion(&self, operation: &Operation) {
        let Some(guard) = &self.deletions else {
            return;
        };
        if operation.kind() != OperationKind::Prune {
            return;
        }
        if let Err(error) = guard.end_deletion(operation.id()).await {
            log::warn!(
                "couldn't drop the mark that a prune is deleting ({}): pairing waits until the \
                 prune's worker has exited, and the daemon's next start drops it",
                error.code()
            );
        }
    }
}

/// How one engine job ended, as `execute` plays it.
enum Played {
    /// The job reported this result; the operation is still running.
    Reported(EngineResult),
    /// The operation ended: failed, or canceled.
    Ended,
}

/// The job as the engine jobs that do it: a forget or rewrite is cut into
/// jobs of at most [`MAX_JOB_IDS`] snapshots each, in order (one job when they
/// all fit, and one naming none stays that one); any other job stays whole.
fn split(job: Job) -> Vec<Job> {
    match job {
        Job::Forget(ForgetJob { repository, ids }) => parts(ids)
            .into_iter()
            .map(|ids| {
                Job::Forget(ForgetJob {
                    repository: repository.clone(),
                    ids,
                })
            })
            .collect(),
        Job::Rewrite(RewriteJob {
            repository,
            ids,
            tags,
        }) => parts(ids)
            .into_iter()
            .map(|ids| {
                Job::Rewrite(RewriteJob {
                    repository: repository.clone(),
                    ids,
                    tags: tags.clone(),
                })
            })
            .collect(),
        job => vec![job],
    }
}

/// `ids` in consecutive parts of at most [`MAX_JOB_IDS`], each ID moved once;
/// no ids make one empty part, so a job is never lost.
fn parts(ids: Vec<SnapshotId>) -> Vec<Vec<SnapshotId>> {
    if ids.is_empty() {
        return vec![ids];
    }
    let mut rest = ids.into_iter();
    std::iter::from_fn(|| {
        let part: Vec<SnapshotId> = rest.by_ref().take(MAX_JOB_IDS).collect();
        (!part.is_empty()).then_some(part)
    })
    .collect()
}

/// The result of the jobs so far with the next one's added: the snapshots
/// removed or created, in order. Any other result stands alone.
fn merge(done: Option<EngineResult>, next: EngineResult) -> EngineResult {
    match (done, next) {
        (Some(EngineResult::Forget(mut all)), EngineResult::Forget(next)) => {
            all.removed.extend(next.removed);
            EngineResult::Forget(all)
        }
        (Some(EngineResult::Rewrite(mut all)), EngineResult::Rewrite(next)) => {
            all.created.extend(next.created);
            EngineResult::Rewrite(all)
        }
        (_, next) => next,
    }
}

/// How many snapshots a job names; none for a job that names none.
fn names(job: &Job) -> usize {
    match job {
        Job::Forget(job) => job.ids.len(),
        Job::Rewrite(job) => job.ids.len(),
        _ => 0,
    }
}

/// The run an other-hosts warning names, as `WarningKind::OtherHosts` says:
/// a forget, an adoption or a prune. A check only reads, so it warns of none.
pub(super) fn other_hosts_during(kind: OperationKind) -> Option<&'static str> {
    match kind {
        OperationKind::Forget => Some("forget"),
        OperationKind::Adopt => Some("adopt"),
        OperationKind::Prune => Some("prune"),
        _ => None,
    }
}

/// Warns that the run ends with some of its jobs already done, which stay
/// done. Called before the operation ends, while it can still take a
/// warning. The warning carries no English (§8.4): `during` is `forget` or
/// `adopt` and `detail` is `<done>/<total>`, how many snapshots the finished
/// jobs handled of how many the run names, which are the arguments of
/// `WarningCode::MaintenancePartial`.
fn note_partial(operation: &mut Operation, done: Option<&EngineResult>, total: usize) {
    let (during, handled) = match done {
        Some(EngineResult::Forget(done)) => ("forget", done.removed.len()),
        Some(EngineResult::Rewrite(done)) => ("adopt", done.created.len()),
        _ => return,
    };
    let _ = operation.record_warning(Warning {
        kind: WarningKind::MaintenancePartial,
        item: None,
        during: during.to_owned(),
        detail: format!("{handled}/{total}"),
    });
}

#[cfg(test)]
mod tests;

#[cfg(test)]
#[cfg(feature = "fakes")]
mod cancel_tests;

#[cfg(test)]
#[cfg(feature = "fakes")]
mod hub_tests;
