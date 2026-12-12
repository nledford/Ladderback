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
use std::sync::{Arc, Mutex, PoisonError};

use domain::maintenance::{
    EpochLower, HOLD_AFTER_LEAVING, HeldLeases, LeaseEpoch, MaintenanceStanding, NoLease,
    OldHubGone, Ownership, PruneHolds, RepoGrants, ReportPlan, ReportedHold, RepositoryReport,
    StandingFacts,
};
use domain::planning::AgentConfig;
use domain::{RepositoryAlias, RepositoryId, SignedDuration, Timestamp};
use futures::future::join_all;

use crate::notifications::{Notify, Report};
use crate::ports::{Clock, ConfigStore, Identity, LeaseCache, StoreError};
use crate::recovery_hold::{CountedHold, HoldStanding};
/// Which repositories `config` uses that a report to the hub names, and
/// which it leaves out: the sync's report and the pause each repository's
/// standing shows come from this one plan (#2046).
pub fn report_plan(config: &AgentConfig) -> ReportPlan {
    todo!()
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
        }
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
        // pin, before the hold, but judged after the hold: a forked machine
        // that then left is held after leaving, the stronger fact, as it
        // has no hub at all, and the hold refuses even a check (decisions
        // 212 and 213).
        let pin = self.identity.pin().await;
        let left = self
            .cache
            .hold_after_leaving()
            .await
            .map_err(|_| NoLease::HoldAfterLeavingUnreadable)?;
        if let Some(until) = left.and_then(|hold| hold.holds(self.now())) {
            return Err(NoLease::HeldAfterLeaving { until });
        }
        match pin {
            Ok(None) => return Ok(None),
            Ok(Some(pin)) if pin.fork().is_some() && !reads_only => {
                return Err(NoLease::HubForked);
            }
            Err(_) if !reads_only => return Err(NoLease::NoneHeld),
            _ => {}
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
        let refused = held.take(grants, recovery_number, asked_at);
        self.cache.save(&held).await?;
        *self.taken.lock().unwrap_or_else(PoisonError::into_inner) = Some((asked_at, monotonic));
        Ok(refused)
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

    /// Lets go of the lease on `repository` at `epoch`, once the hub has the
    /// machine's release.
    pub async fn released(
        &self,
        repository: &RepositoryId,
        epoch: LeaseEpoch,
    ) -> Result<(), StoreError> {
        let mut held = self.cache.load().await?;
        held.released(repository, epoch);
        self.cache.save(&held).await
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
    /// when each repository's listing has failed, while it does. A
    /// repository past the first
    /// [`MAX_REPORTED_REPOSITORIES`](crate::pairing::MAX_REPORTED_REPOSITORIES)
    /// by ID is left out of the report, as the sync leaves it out.
    pub async fn standings(
        &self,
        config: &AgentConfig,
        approved: Option<bool>,
        listing_failing: &BTreeMap<RepositoryId, Timestamp>,
    ) -> BTreeMap<RepositoryAlias, MaintenanceStanding> {
        let now = self.now();
        let left = self.cache.hold_after_leaving().await;
        let hold_unreadable = left.is_err();
        let left = left.ok().flatten();
        let holding = hold_unreadable || left.and_then(|hold| hold.holds(now)).is_some();
        let pin = self.identity.pin().await;
        if !holding && !matches!(pin, Ok(Some(_))) {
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
        let reported: BTreeSet<&RepositoryId> = config
            .repositories()
            .values()
            .filter_map(|entry| entry.id.as_ref())
            .collect();
        let reported: BTreeSet<&RepositoryId> = reported
            .into_iter()
            .take(crate::pairing::MAX_REPORTED_REPOSITORIES)
            .collect();
        config
            .repositories()
            .iter()
            .map(|(alias, entry)| {
                let repository = entry.id.as_ref();
                let facts = StandingFacts {
                    request: entry.maintenance,
                    approved,
                    left_out: repository.is_some_and(|id| !reported.contains(id)),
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
mod tests;
