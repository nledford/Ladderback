//! A paired machine's side of repository ownership (technical design §7.3,
//! I1; §16, decision 151): the leases its hub grants it, kept in its
//! database, and whether it may maintain a repository now. A paired machine
//! runs a forget, a prune, a check or an adoption only while it holds a
//! live lease on the repository, judged on the hub's time, from the moment
//! it is paired: one that hasn't heard a grant yet, or can't reach its hub
//! once its lease ran out, maintains nothing. A machine that isn't paired
//! maintains what it asks for, as before. Backups and previews never ask.
//!
//! It also keeps the hub's latest answer to its heartbeat, which says the
//! prunes the hub holds while another machine is backing up (§7.3, layer 2;
//! §16, decision 166), in memory only: a paired machine starts no prune the
//! answer holds, nor one when it heard no answer in the last 90 seconds.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use api::Topic;
use domain::maintenance::{
    EpochLower, HOLD_AFTER_LEAVING, HeldLeases, LeaseEpoch, MAX_REPORT_PAGES, MaintenanceNeeds,
    MaintenanceStanding, NoLease, OldHubGone, Ownership, PinnedHub, PruneHolds, RepoGrants,
    ReportPlan, ReportedHold, RepositoryReport, StandingFacts, maintenance_needs,
};
use domain::planning::AgentConfig;
use domain::{RepositoryAlias, RepositoryId, SignedDuration, Timestamp};
use futures::future::join_all;

use crate::announce::announce_topics;
use crate::notifications::{Notify, Report};
use crate::ports::{Clock, ConfigStore, EventBus, Identity, LeaseCache, StoreError};
use crate::recovery_hold::{CountedHold, HoldStanding};

/// Which repositories `config` uses that a report to the hub names, page
/// by page, and which it leaves out: the sync's report and the pause each
/// repository's standing shows come from this one plan (#2046). To a hub
/// that reads pages (`paged`), at most [`MAX_REPORT_PAGES`] pages, each
/// filled while [`page_fits`](crate::pairing::page_fits), counting each
/// repository `held` keeps a floor on with its floor; to one that doesn't,
/// one page of at most
/// [`MAX_REPORTED_REPOSITORIES`](crate::pairing::MAX_REPORTED_REPOSITORIES)
/// (#2213).
pub fn report_plan(config: &AgentConfig, paged: bool, held: &HeldLeases) -> ReportPlan {
    if paged {
        ReportPlan::of(config, MAX_REPORT_PAGES, |page| {
            crate::pairing::page_fits(
                page.iter()
                    .map(|(id, request)| crate::pairing::weighs_most(*request, held.has_floor(id))),
            )
        })
    } else {
        ReportPlan::of(config, 1, |page| {
            page.len() <= crate::pairing::MAX_REPORTED_REPOSITORIES
        })
    }
}

/// Each repository whose maintenance `held` keeps paused at `now`, and
/// since when: what the status shows of each (decision 158).
fn paused_at(held: &HeldLeases, now: Timestamp) -> BTreeMap<&RepositoryId, Timestamp> {
    held.leases()
        .map(|(repository, _)| repository)
        .chain(held.pauses().map(|(repository, _)| repository))
        .filter_map(|repository| Some((repository, held.paused_since(repository, now)?)))
        .collect()
}

/// The machine's leases.
pub struct MaintenanceLeases {
    identity: Arc<dyn Identity>,
    cache: Arc<dyn LeaseCache>,
    clock: Arc<dyn Clock>,
    /// When this process last took its hub's grants, on the machine's wall
    /// clock and on its monotonic clock.
    taken: Mutex<Option<(Timestamp, SignedDuration)>>,
    /// The hub's latest answer to this process's heartbeat, and when it
    /// came; none before the first.
    holds: Mutex<Option<PruneHolds>>,
    /// The hub's recovery hold, on the machine that runs the hub: while it
    /// runs, the hub's own maintenance waits for it (§7.3, decision 185).
    hold: Option<Arc<CountedHold>>,
    /// Whether the hub, at this process's last session, read reports in
    /// pages; until a session says, it is taken not to, so the standings
    /// err toward warning of a repository left out (#2213).
    hub_reads_pages: AtomicBool,
    /// The repositories whose lease a running backup took a long budget
    /// from, and those whose lease a sync is releasing now: one excludes
    /// the other (§7.3, the long-backup guard's first layer; #2185); and
    /// the releases a sync held back.
    leans: Arc<Mutex<Leans>>,
    /// Where a write that turns a pause is announced; none where nothing
    /// shows the status.
    events: Option<Arc<dyn EventBus>>,
}

/// The backups that lean on a lease, by repository, the releases under
/// way, and the epoch of each lease whose release a sync held back.
#[derive(Debug, Default)]
struct Leans {
    backups: BTreeMap<RepositoryId, usize>,
    releasing: BTreeSet<RepositoryId>,
    /// A held-back lease is out of the cache once a hub's grants leave it
    /// out, so nothing runs under it; it is kept here only to be released,
    /// and a daemon that stops forgets it, leaving it to run out at the hub
    /// (#2561). A hub that withholds its grants, or an older hub, leaves it
    /// in the cache, as before.
    held_back: BTreeMap<RepositoryId, LeaseEpoch>,
}

/// A running backup's lean on the lease of its repository, which no sync
/// releases until this is dropped, as the backup ends.
#[must_use = "a lean dropped at once lets the lease be released"]
#[derive(Debug)]
pub struct Leaning {
    repository: RepositoryId,
    leans: Arc<Mutex<Leans>>,
}

/// A sync's release of the lease of a repository under way, which no
/// backup leans on until this is dropped.
#[must_use = "a release dropped at once lets a backup lean on the lease"]
#[derive(Debug)]
pub struct Releasing {
    repository: RepositoryId,
    leans: Arc<Mutex<Leans>>,
}

impl Drop for Leaning {
    fn drop(&mut self) {
        let mut leans = self.leans.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(count) = leans.backups.get_mut(&self.repository) {
            *count = count.saturating_sub(1);
            if *count == 0 {
                leans.backups.remove(&self.repository);
            }
        }
    }
}

impl Drop for Releasing {
    fn drop(&mut self) {
        self.leans
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .releasing
            .remove(&self.repository);
    }
}

impl MaintenanceLeases {
    pub fn new(
        identity: Arc<dyn Identity>,
        cache: Arc<dyn LeaseCache>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            identity,
            cache,
            clock,
            taken: Mutex::new(None),
            holds: Mutex::new(None),
            hold: None,
            hub_reads_pages: AtomicBool::new(false),
            leans: Arc::default(),
            events: None,
        }
    }

    /// A backup's lean on the lease of `repository`, which keeps a sync
    /// from releasing it while the backup runs, as a running maintenance
    /// does; none while a sync releases it, as the backup then mustn't
    /// take a long budget from it (§7.3; #2185).
    pub fn lean(&self, repository: &RepositoryId) -> Option<Leaning> {
        let mut leans = self.leans.lock().unwrap_or_else(PoisonError::into_inner);
        if leans.releasing.contains(repository) {
            return None;
        }
        let count = leans.backups.entry(repository.clone()).or_default();
        *count = count.saturating_add(1);
        Some(Leaning {
            repository: repository.clone(),
            leans: Arc::clone(&self.leans),
        })
    }

    /// A sync's release of the lease of `repository` under way; none
    /// while a backup leans on it, and the lease is then kept until it
    /// ends or runs out.
    pub fn begin_release(&self, repository: &RepositoryId) -> Option<Releasing> {
        let mut leans = self.leans.lock().unwrap_or_else(PoisonError::into_inner);
        if leans.backups.contains_key(repository) {
            return None;
        }
        leans.releasing.insert(repository.clone());
        Some(Releasing {
            repository: repository.clone(),
            leans: Arc::clone(&self.leans),
        })
    }

    /// Holds back the release of the lease on `repository` at `epoch`, which
    /// a running backup leans on or a running maintenance keeps: the first
    /// sync after it ends sends it ([`Self::to_release`]), so the hub can
    /// grant the repository at once rather than when the lease runs out
    /// (#2561).
    pub fn hold_back(&self, repository: &RepositoryId, epoch: LeaseEpoch) {
        self.leans
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .held_back
            .insert(repository.clone(), epoch);
    }

    /// [`Self::permits`], with when the lease it permits under ends on the
    /// machine's wall clock: `None` when the machine needs no lease. A wall
    /// clock set back since the lease was taken moves the end back with it
    /// (the machine's own count of time), so the end is never later than the hub's (I1).
    pub async fn permits_until(
        &self,
        repository: Option<&RepositoryId>,
    ) -> Result<Option<Timestamp>, NoLease> {
        if self.permits(repository).await?.is_none() {
            return Ok(None);
        }
        let repository = repository.ok_or(NoLease::NoneHeld)?;
        let held = self.cache.load().await.map_err(|_| NoLease::NoneHeld)?;
        let lease = held.lease(repository).ok_or(NoLease::NoneHeld)?;
        // The lease is judged on the machine's own count of time, never
        // behind its wall clock: the wall clock's end is earlier by as much.
        let ahead = self.now().duration_since(self.clock.now());
        Ok(Some(
            lease.ends_at.checked_sub(ahead).unwrap_or(Timestamp::MIN),
        ))
    }

    /// The leases of the machine that runs the hub, whose maintenance of
    /// its own waits for the hub's recovery `hold` (§7.3, decision 185):
    /// that maintenance claims no lease, so the hold that refuses every
    /// claim must also refuse it here.
    #[must_use]
    pub fn with_hold(self, hold: Arc<CountedHold>) -> Self {
        Self {
            hold: Some(hold),
            ..self
        }
    }

    /// With `events`, where a write of the leases that turns a repository's
    /// pause is announced (decision 251).
    #[must_use]
    pub fn with_events(self, events: Arc<dyn EventBus>) -> Self {
        Self {
            events: Some(events),
            ..self
        }
    }

    /// Tells the daemon's clients that the maintained repositories' status
    /// changed when the write from `before` to `after` turned a pause:
    /// a repository's maintenance paused or no longer, or since another
    /// time (decision 251, rule 4). A lease that runs out with time alone
    /// is no write, and says nothing.
    async fn tell_turned(&self, before: &HeldLeases, after: &HeldLeases) {
        let Some(events) = self.events.as_deref() else {
            return;
        };
        let now = self.now();
        if paused_at(before, now) != paused_at(after, now) {
            announce_topics(Some(events), &[Topic::MaintainedRepositories]).await;
        }
    }

    /// Keeps whether the hub this session reached reads reports in pages,
    /// which the standings' plan follows, as the report does (#2213).
    pub fn heard_hub_reads_pages(&self, paged: bool) {
        self.hub_reads_pages.store(paged, Ordering::Relaxed);
    }

    /// Keeps `held`, the prunes the hub's answer to a heartbeat holds, as
    /// of now, in place of the answer before: `None` when the answer
    /// didn't say, which holds every prune (§16, decision 166).
    pub fn heard_holds(&self, held: Option<Vec<RepositoryId>>) {
        let heard = PruneHolds::heard(held, self.clock.now(), self.clock.monotonic());
        *self.holds.lock().unwrap_or_else(PoisonError::into_inner) = Some(heard);
    }

    /// The hold after leaving this machine keeps, to tell the hub it pins,
    /// while it runs on the machine's clock (#2078): what is left of it and
    /// the hub it names. A hold that can't be read is told as the whole
    /// [`HOLD_AFTER_LEAVING`], naming no hub, its read failure logged by its
    /// code alone (I4); none when there is none, or it has run out.
    pub async fn reported_hold(&self) -> Option<ReportedHold> {
        match self.cache.hold_after_leaving().await {
            Ok(hold) => hold.and_then(|hold| hold.reported(self.now())),
            Err(error) => {
                log::warn!(
                    "the hub is told this machine is held after leaving for the whole hold: that hold can't be read ({})",
                    error.code()
                );
                ReportedHold::heard(HOLD_AFTER_LEAVING.as_secs().unsigned_abs(), None)
            }
        }
    }

    /// The person's statement that the hub this machine left is gone, to
    /// tell the hub it pins, while it stands on the machine's clock
    /// (#2078): none when there is none or it no longer stands, and none
    /// when it can't be read, which is logged by its code alone (I4).
    pub async fn old_hub_gone(&self) -> Option<OldHubGone> {
        match self.cache.old_hub_gone().await {
            Ok(said) => said.filter(|said| said.stands(self.clock.now())),
            Err(error) => {
                log::warn!(
                    "the hub isn't told the hub this machine left is gone: that statement can't be read ({})",
                    error.code()
                );
                None
            }
        }
    }

    /// Whether the hub holds this machine's prune of `repository`, known by
    /// its ID when its entry recorded one, now: never while it isn't
    /// paired; while it is, when the hub's latest answer holds it or
    /// didn't say, or no answer came in the last
    /// [`HOLDS_STAND_FOR`](domain::maintenance::HOLDS_STAND_FOR). A
    /// repository whose ID isn't known, or a pin that can't be read, is
    /// held, as the lease check refuses them.
    pub async fn prune_held(&self, repository: Option<&RepositoryId>) -> bool {
        match self.identity.pin().await {
            Ok(None) => return false,
            Err(_) => return true,
            Ok(Some(_)) => {}
        }
        let Some(repository) = repository else {
            return true;
        };
        let holds = self.holds.lock().unwrap_or_else(PoisonError::into_inner);
        holds
            .as_ref()
            .is_none_or(|holds| holds.holds(repository, self.clock.now(), self.clock.monotonic()))
    }

    /// The machine's time a lease is judged at: its wall clock, but never
    /// less than the monotonic time that passed since this process last
    /// took its hub's grants, so a wall clock set back since doesn't
    /// lengthen a lease (I1). One set back while the daemon was stopped
    /// is caught only once a grant is taken again.
    fn now(&self) -> Timestamp {
        let wall = self.clock.now();
        let taken = *self.taken.lock().unwrap_or_else(PoisonError::into_inner);
        taken
            .and_then(|(at, monotonic)| at.checked_add(self.clock.monotonic() - monotonic).ok())
            .map_or(wall, |counted| wall.max(counted))
    }

    /// Whether this machine may maintain `repository`, known by its ID when
    /// its entry recorded one, now: always when it isn't paired with a hub,
    /// answering `None`; when it is, only while it holds a live lease on it,
    /// answering the lease's epoch, which a grant after the lease lapsed
    /// never repeats (§7.3). A repository whose ID isn't known can't be
    /// granted one, and a pin or a cache that can't be read refuses, as no
    /// lease would. While the hub's recovery hold runs, nothing is
    /// permitted, paired or not (decision 185), nor while the hold after
    /// leaving a hub runs, whatever a new hub granted, or can't be read
    /// (decision 213); while the pin keeps a forked recovery, only a check
    /// is (decision 212, [`Self::permits_check`]).
    pub async fn permits(
        &self,
        repository: Option<&RepositoryId>,
    ) -> Result<Option<LeaseEpoch>, NoLease> {
        self.permits_reading(repository, false).await
    }

    /// [`Self::permits`] for a check, which only reads: a machine that saw
    /// two hubs recovered from one Recovery Kit still runs it under its
    /// lease, while it runs nothing else (decision 212), and so does one
    /// whose pin can't be read, as its fork may be the line it can't read.
    pub async fn permits_check(
        &self,
        repository: Option<&RepositoryId>,
    ) -> Result<Option<LeaseEpoch>, NoLease> {
        self.permits_reading(repository, true).await
    }

    /// [`Self::permits`], for a run that only reads when `reads_only`. A
    /// machine whose pin keeps a forked recovery, or can't be read, permits
    /// only that.
    async fn permits_reading(
        &self,
        repository: Option<&RepositoryId>,
        reads_only: bool,
    ) -> Result<Option<LeaseEpoch>, NoLease> {
        match self.hold.as_ref().map(|hold| hold.standing()) {
            Some(HoldStanding::Running { .. }) => return Err(NoLease::RecoveryHold),
            Some(HoldStanding::Unreadable) => return Err(NoLease::HoldUnreadable),
            Some(HoldStanding::None) | None => {}
        }
        // The pin is read before the hold: leaving keeps the hold before it
        // forgets the pin, so a pin read as gone means the hold reads too.
        // A forked recovery is a line of the pin, so it is read with the
        // pin, before the hold, but judged after the hold (decisions 212
        // and 213).
        let pinned = match self.identity.pin().await {
            Ok(None) => PinnedHub::NoHub,
            Ok(Some(pin)) => PinnedHub::Hub {
                forked: pin.fork().is_some(),
            },
            Err(_) => PinnedHub::Unreadable,
        };
        let left = self
            .cache
            .hold_after_leaving()
            .await
            .map_err(|_| NoLease::HoldAfterLeavingUnreadable)?;
        match maintenance_needs(left.as_ref(), pinned, reads_only, self.now())? {
            MaintenanceNeeds::Nothing => return Ok(None),
            MaintenanceNeeds::Lease => {}
        }
        let repository = repository.ok_or(NoLease::NoneHeld)?;
        let held = self.cache.load().await.map_err(|_| NoLease::NoneHeld)?;
        held.holds(repository, self.now()).map(Some)
    }

    /// Takes the hub's `grants`, its answer to a request the machine sent
    /// at `asked_at` on its own clock under the hub's `recovery_number`, as
    /// every lease the machine holds, and keeps them. The grants refused as
    /// below a floor are returned.
    pub async fn take(
        &self,
        grants: &RepoGrants,
        recovery_number: u32,
        asked_at: Timestamp,
    ) -> Result<Vec<EpochLower>, StoreError> {
        let monotonic = self.clock.monotonic();
        let mut held = self.cache.load().await?;
        let before = held.clone();
        let refused = held.take(grants, recovery_number, asked_at);
        self.cache.save(&held).await?;
        *self.taken.lock().unwrap_or_else(PoisonError::into_inner) = Some((asked_at, monotonic));
        self.tell_turned(&before, &held).await;
        Ok(refused)
    }

    /// The [`report_plan`] of `config`, to a hub that reads pages when
    /// `paged`, by the floors the machine keeps now.
    pub async fn report_plan(
        &self,
        config: &AgentConfig,
        paged: bool,
    ) -> Result<ReportPlan, StoreError> {
        Ok(report_plan(config, paged, &self.cache.load().await?))
    }

    /// `reports`, each with the floor the machine holds on its repository
    /// and the hub's proof of it, judged at the machine's time, so a hub
    /// restored from an older copy learns of the epochs it gave since.
    pub async fn with_floors(
        &self,
        reports: Vec<RepositoryReport>,
    ) -> Result<Vec<RepositoryReport>, StoreError> {
        let held = self.cache.load().await?;
        let now = self.now();
        Ok(reports
            .into_iter()
            .map(|report| RepositoryReport {
                floor: held.reported_floor(&report.repository, now),
                ..report
            })
            .collect())
    }

    /// Every lease the machine holds, live or not, by repository.
    pub async fn held(&self) -> Result<Vec<(RepositoryId, LeaseEpoch)>, StoreError> {
        Ok(self
            .cache
            .load()
            .await?
            .leases()
            .map(|(repository, lease)| (repository.clone(), lease.epoch))
            .collect())
    }

    /// Every lease the machine may release, by repository: those it holds,
    /// live or not, and those whose release a sync held back since this
    /// process started ([`Self::hold_back`]). A repository it holds a lease
    /// on is named once, with the epoch it holds: a lease held back at an
    /// earlier epoch ended at the hub when that one was granted.
    pub async fn to_release(&self) -> Result<Vec<(RepositoryId, LeaseEpoch)>, StoreError> {
        let mut leases = self
            .leans
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .held_back
            .clone();
        leases.extend(self.held().await?);
        Ok(leases.into_iter().collect())
    }

    /// Forgets the release of `repository` held back, once the hub answered
    /// a release of it: until then a sync that fails keeps it for the next
    /// (#2561). One held back at an earlier epoch than the one released
    /// ended at the hub when that one was granted.
    pub fn forget_held_back(&self, repository: &RepositoryId) {
        self.leans
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .held_back
            .remove(repository);
    }

    /// Lets go of the lease on `repository` at `epoch`, once the hub has the
    /// machine's release.
    pub async fn released(
        &self,
        repository: &RepositoryId,
        epoch: LeaseEpoch,
    ) -> Result<(), StoreError> {
        let mut held = self.cache.load().await?;
        let before = held.clone();
        held.released(repository, epoch);
        self.cache.save(&held).await?;
        self.tell_turned(&before, &held).await;
        Ok(())
    }

    /// Since when this machine's maintenance of `repository`, known by its
    /// ID when its entry recorded one, is paused for want of a lease, now
    /// (decision 158): `None` while it isn't paired, holds a live lease on
    /// it, or hasn't noted the pause yet. A repository whose ID isn't
    /// known, a pin or a cache that can't be read says none: the page
    /// shows nothing it can't tell, and a run is refused regardless.
    pub async fn paused(&self, repository: Option<&RepositoryId>) -> Option<Timestamp> {
        let Ok(Some(_)) = self.identity.pin().await else {
            return None;
        };
        let held = self.cache.load().await.ok()?;
        held.paused_since(repository?, self.now())
    }

    /// Where this machine stands on maintaining each repository `config`
    /// keeps, now, by alias (decision 210): none while it isn't paired, or
    /// its pin or its cache can't be read, as [`paused`](Self::paused)
    /// says none, unless the hold after leaving a hub runs or can't be
    /// read, which it says paired or not, its leases read or not, as
    /// [`permits`](Self::permits) refuses (decision 213). `approved` is
    /// whether its hub last said it holds the
    /// machine approved, none before it said; `listing_failing` is since
    /// when each repository's listing has failed, while it does. While the
    /// machine is paired, a repository its [`report_plan`] leaves out says
    /// so, as the sync leaves it out of the report; unpaired, it sends no
    /// report, so it leaves nothing out.
    pub async fn standings(
        &self,
        config: &AgentConfig,
        approved: Option<bool>,
        listing_failing: &BTreeMap<RepositoryId, Timestamp>,
    ) -> BTreeMap<RepositoryAlias, MaintenanceStanding> {
        let now = self.now();
        // The pin is read before the hold: leaving keeps the hold before it
        // forgets the pin, so a pin read as gone means the hold reads too.
        let pin = self.identity.pin().await;
        let reports = matches!(pin.as_ref(), Ok(Some(_)));
        let left = self.cache.hold_after_leaving().await;
        let hold_unreadable = left.is_err();
        let left = left.ok().flatten();
        let holding = hold_unreadable || left.and_then(|hold| hold.holds(now)).is_some();
        if !holding && !reports {
            return BTreeMap::new();
        }
        let forked_since = pin
            .ok()
            .flatten()
            .and_then(|pin| pin.fork().map(|fork| fork.seen_at));
        let held = match self.cache.load().await {
            Ok(held) => held,
            Err(_) if holding => HeldLeases::default(),
            Err(_) => return BTreeMap::new(),
        };
        let plan = report_plan(config, self.hub_reads_pages.load(Ordering::Relaxed), &held);
        config
            .repositories()
            .iter()
            .map(|(alias, entry)| {
                let repository = entry.id.as_ref();
                let facts = StandingFacts {
                    request: entry.maintenance,
                    approved,
                    left_out: reports && repository.is_some_and(|id| plan.leaves_out(id)),
                    listing_failing_since: repository
                        .and_then(|id| listing_failing.get(id))
                        .copied(),
                    held_after_leaving: left,
                    hold_unreadable,
                    forked_since,
                };
                let standing = MaintenanceStanding::of(&held, repository, &facts, now);
                (alias.clone(), standing)
            })
            .collect()
    }

    /// Tells the channels of every rule that sends `repo.claim_rejected`
    /// of each claim the hub refused that they weren't told of yet, by the
    /// repository's alias in `config`, naming the holder when the hub did
    /// (§11, decision 210), and notes each a channel took as told, so it is
    /// told once while the hub refuses it. The refusals are told at once,
    /// so a slow channel holds them up for one delivery, not one each.
    /// Returns what telling them left to report. A cache that can't be read
    /// tells nothing; the next sync tries again.
    pub async fn tell_refusals(&self, config: &AgentConfig, notify: &Notify) -> Vec<Report> {
        let Ok(held) = self.cache.load().await else {
            return Vec::new();
        };
        let now = self.now();
        let deliveries = held
            .untold_refusals()
            .into_iter()
            .filter_map(|(repository, holder)| {
                let (alias, _) = config
                    .repositories()
                    .iter()
                    .find(|(_, entry)| entry.id.as_ref() == Some(&repository))?;
                Some(async move {
                    let (taken, left) = notify.tell_claim_rejected(alias, holder, now).await;
                    (repository, taken, left)
                })
            });
        let mut reports = Vec::new();
        let mut taken = Vec::new();
        for (repository, took, left) in join_all(deliveries).await {
            reports.extend(left);
            if took {
                taken.push(repository);
            }
        }
        if !taken.is_empty() {
            self.note_told(&taken).await;
        }
        reports
    }

    /// Notes the refusals of `repositories` as told, on the leases as they
    /// are kept now: they are read again after the channels were told, so
    /// nothing taken meanwhile is written over (I1).
    async fn note_told(&self, repositories: &[RepositoryId]) {
        let saved = match self.cache.load().await {
            Ok(mut held) => {
                for repository in repositories {
                    held.told_refusal(repository);
                }
                self.cache.save(&held).await
            }
            Err(error) => Err(error),
        };
        if let Err(error) = saved {
            log::warn!(
                "the refusals told couldn't be noted ({error}); the next sync may tell them again"
            );
        }
    }

    /// Whether this machine is paired with a hub, so its maintenance can be
    /// paused: false when it isn't, or its pin can't be read.
    pub async fn paired(&self) -> bool {
        matches!(self.identity.pin().await, Ok(Some(_)))
    }

    /// Notes, now, which of `maintained`, the repositories the
    /// configuration asks this machine to maintain, are paused for want of
    /// a lease, and returns each pause an earlier watch noted that has
    /// lasted [`PAUSE_ALERT_AFTER`](domain::maintenance::PAUSE_ALERT_AFTER)
    /// and wasn't [`told`](Self::told) yet, by repository and since when.
    /// A machine that isn't paired drops every pause; one whose pin can't
    /// be read notes nothing and says why in the log. A paired machine's
    /// watch logs one line of what it found (#1671). Only the pauses are
    /// saved, so a grant taken meanwhile stands (I1).
    pub async fn watch(
        &self,
        maintained: &[RepositoryId],
    ) -> Result<Vec<(RepositoryId, Timestamp)>, StoreError> {
        let (maintained, paired) = match self.identity.pin().await {
            Ok(Some(_)) => (maintained, true),
            Ok(None) => (&[][..], false),
            Err(error) => {
                log::warn!(
                    "the maintenance watch noted no pause: this machine's hub pin can't be read ({error:?})"
                );
                return Ok(Vec::new());
            }
        };
        let mut held = self.cache.load().await?;
        let before = held.clone();
        let due = held.watch(maintained, self.now());
        if held != before {
            self.cache.save_pauses(&held).await?;
            self.tell_turned(&before, &held).await;
        }
        if paired {
            log::info!(
                "the maintenance watch found {} of the {} repositories this machine asks to maintain paused, for want of a lease from its hub",
                held.pauses().count(),
                maintained.len()
            );
        }
        Ok(due)
    }

    /// Notes that the notification rules took the alert of the pause of
    /// `repository` since `since`, so no watch returns it again. Only the
    /// pauses are saved (I1).
    pub async fn told(
        &self,
        repository: &RepositoryId,
        since: Timestamp,
    ) -> Result<(), StoreError> {
        let mut held = self.cache.load().await?;
        let before = held.clone();
        held.told(repository, since);
        if held != before {
            self.cache.save_pauses(&held).await?;
        }
        Ok(())
    }

    /// Notes, now, that maintenance of `repository` was just turned on
    /// (`maintained`) or off here, so a paired machine that holds no live
    /// lease on it says it is paused from that moment, not from the next
    /// watch, and one turned off leaves no pause behind (#1671). A machine
    /// that isn't paired, or whose pin can't be read, notes nothing. Only
    /// the pauses are saved (I1).
    pub async fn turned(
        &self,
        repository: &RepositoryId,
        maintained: bool,
    ) -> Result<(), StoreError> {
        let Ok(Some(_)) = self.identity.pin().await else {
            return Ok(());
        };
        let mut held = self.cache.load().await?;
        let before = held.clone();
        held.turned(repository, maintained, self.now());
        if held != before {
            self.cache.save_pauses(&held).await?;
            self.tell_turned(&before, &held).await;
        }
        Ok(())
    }
}

/// Tells the notification rules, once, of each repository whose
/// maintenance on this machine has been paused for want of a lease for
/// [`PAUSE_ALERT_AFTER`](domain::maintenance::PAUSE_ALERT_AFTER), with
/// `repo.maintenance_paused` (§11, decision 158). The daemon watches every
/// 15 minutes, as it asks its hub for grants.
pub struct WatchPauses {
    config: Arc<dyn ConfigStore>,
    leases: Arc<MaintenanceLeases>,
    notify: Arc<Notify>,
}

impl WatchPauses {
    pub fn new(
        config: Arc<dyn ConfigStore>,
        leases: Arc<MaintenanceLeases>,
        notify: Arc<Notify>,
    ) -> Self {
        Self {
            config,
            leases,
            notify,
        }
    }

    /// Notes the pause of each repository this machine is asked to
    /// maintain and knows the ID of, and tells the rules of each that has
    /// lasted long enough. Returns what telling them left to report. A
    /// pause is noted as told only once a rule's channel took it, so one
    /// every channel failed is told again at the next watch; one a grant
    /// ended since the watch read the leases isn't told. A configuration or
    /// a cache that can't be read notes nothing and tells nothing, and
    /// says so in the log by its code alone (I4); the next watch tries
    /// again.
    pub async fn watch(&self) -> Vec<Report> {
        let Ok(config) = self.config.load().await else {
            log::warn!("the maintenance watch noted no pause: the configuration can't be read");
            return Vec::new();
        };
        let owned: Vec<(&RepositoryAlias, Option<&RepositoryId>)> = config
            .repositories()
            .iter()
            .filter(|(_, entry)| Ownership::owned_here(entry.maintenance))
            .map(|(alias, entry)| (alias, entry.id.as_ref()))
            .collect();
        let maintained: Vec<(&RepositoryAlias, &RepositoryId)> = owned
            .iter()
            .filter_map(|(alias, id)| id.map(|id| (*alias, id)))
            .collect();
        // A pause is kept by ID, so one of an entry that records none can't
        // be noted, though its maintenance is refused all the same (#1671).
        let unidentified = owned.len().saturating_sub(maintained.len());
        if unidentified > 0 && self.leases.paired().await {
            log::warn!(
                "the maintenance watch can't note a pause for {unidentified} of the repositories maintained here: their entries record no repository ID"
            );
        }
        let ids: Vec<RepositoryId> = maintained.iter().map(|(_, id)| (*id).clone()).collect();
        let due = match self.leases.watch(&ids).await {
            Ok(due) => due,
            Err(error) => {
                log::warn!(
                    "the maintenance watch noted no pause: the lease cache can't be read or written ({})",
                    error.code()
                );
                return Vec::new();
            }
        };
        let mut reports = Vec::new();
        for (repository, since) in due {
            let alias = maintained
                .iter()
                .find(|(_, id)| **id == repository)
                .map(|(alias, _)| *alias);
            let Some(alias) = alias else {
                continue;
            };
            if self.leases.paused(Some(&repository)).await != Some(since) {
                continue;
            }
            let (taken, told) = self.notify.tell_paused(alias, since).await;
            reports.extend(told);
            // A cache that can't be written leaves the pause untold, so the
            // next watch tells it again.
            if taken && self.leases.told(&repository, since).await.is_err() {
                log::warn!("a pause told to the notification rules couldn't be noted as told");
            }
        }
        reports
    }
}

#[cfg(test)]
pub(crate) mod tests;
