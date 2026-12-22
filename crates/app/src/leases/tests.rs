use std::sync::Arc;

use domain::fleet::{HubAddress, HubPin, KeyFile, PublicKey, TokenTls};
use domain::maintenance::{EpochFloor, Grant, HeldLeases, Pause};
use domain::{SignedDuration, Timestamp};

use super::*;
use crate::fakes::{FakeClock, InMemoryIdentity, InMemoryLeaseCache};
use crate::ports::IdentityError;

fn repository(digit: char) -> RepositoryId {
    RepositoryId::parse(&digit.to_string().repeat(64)).unwrap()
}

fn start() -> Timestamp {
    Timestamp::from_second(1_800_000_000).unwrap()
}

fn epoch(number: u64) -> LeaseEpoch {
    LeaseEpoch::new(number).unwrap()
}

async fn paired() -> Arc<InMemoryIdentity> {
    let identity = Arc::new(InMemoryIdentity::default());
    let key = |byte| PublicKey::from_bytes([byte; 32]).unwrap();
    let pin = HubPin::new(
        key(7),
        TokenTls::Ca,
        key(9),
        HubAddress::parse("https://hub.example:9898").unwrap(),
    );
    identity.write_pin(&pin).await.unwrap();
    identity
}

/// The hub's grant of `photos` at epoch 1 for 7 days, signed at `signed_at`.
fn grants(signed_at: Timestamp) -> RepoGrants {
    RepoGrants {
        generation: 1,
        signed_at,
        grants: vec![Grant {
            repository: repository('a'),
            epoch: epoch(1),
            expires_at: signed_at
                .checked_add(SignedDuration::from_hours(7 * 24))
                .unwrap(),
            signature: domain::fleet::Signature::from_bytes([0; 64]).unwrap(),
        }],
        refused: Vec::new(),
        deferred: Vec::new(),
    }
}

struct Machine {
    leases: MaintenanceLeases,
    cache: Arc<InMemoryLeaseCache>,
    clock: Arc<FakeClock>,
}

fn machine(identity: Arc<InMemoryIdentity>) -> Machine {
    let cache = Arc::new(InMemoryLeaseCache::default());
    let clock = Arc::new(FakeClock::new(start()));
    Machine {
        leases: MaintenanceLeases::new(identity, cache.clone(), clock.clone()),
        cache,
        clock,
    }
}

#[tokio::test]
async fn a_machine_that_isnt_paired_maintains_without_a_lease() {
    let machine = machine(Arc::new(InMemoryIdentity::default()));
    assert_eq!(
        machine.leases.permits(Some(&repository('a'))).await,
        Ok(None)
    );
    assert_eq!(machine.leases.permits(None).await, Ok(None));
}

#[tokio::test]
async fn i1_a_paired_machine_with_no_grant_maintains_nothing() {
    let machine = machine(paired().await);
    assert_eq!(
        machine.leases.permits(Some(&repository('a'))).await,
        Err(NoLease::NoneHeld)
    );
}

#[tokio::test]
async fn i1_a_paired_machine_maintains_only_while_its_lease_holds() {
    let machine = machine(paired().await);
    let refused = machine
        .leases
        .take(&grants(start()), 0, start())
        .await
        .unwrap();
    assert_eq!(refused, vec![]);
    // It says which lease it holds, so a check later can tell the same
    // lease from one granted again since (decision 161).
    assert_eq!(
        machine.leases.permits(Some(&repository('a'))).await,
        Ok(Some(epoch(1)))
    );
    assert_eq!(
        machine.leases.permits(Some(&repository('b'))).await,
        Err(NoLease::NoneHeld)
    );
    // A repository whose ID its entry never recorded can't hold a lease.
    assert_eq!(machine.leases.permits(None).await, Err(NoLease::NoneHeld));
    machine.clock.advance(SignedDuration::from_hours(7 * 24));
    assert_eq!(
        machine.leases.permits(Some(&repository('a'))).await,
        Err(NoLease::RanOut)
    );
}

#[tokio::test]
async fn i1_a_pin_that_cant_be_read_maintains_nothing() {
    let machine = machine(Arc::new(InMemoryIdentity::unreadable(
        IdentityError::Damaged {
            file: KeyFile::HubPin,
        },
    )));
    assert_eq!(
        machine.leases.permits(Some(&repository('a'))).await,
        Err(NoLease::NoneHeld)
    );
}

/// A pin that can't be read may be one whose forked recovery is the line
/// it can't read: a live lease then permits a check alone, never a prune
/// or a forget (I1; decision 212).
#[tokio::test]
async fn i1_a_pin_that_cant_be_read_permits_only_checks_under_a_live_lease() {
    let machine = machine(paired().await);
    machine
        .leases
        .take(&grants(start()), 0, start())
        .await
        .unwrap();
    let unreadable = MaintenanceLeases::new(
        Arc::new(InMemoryIdentity::unreadable(IdentityError::Damaged {
            file: KeyFile::HubPin,
        })),
        machine.cache.clone(),
        machine.clock.clone(),
    );
    assert_eq!(
        unreadable.permits(Some(&repository('a'))).await,
        Err(NoLease::NoneHeld)
    );
    assert_eq!(
        unreadable.permits_check(Some(&repository('a'))).await,
        Ok(Some(epoch(1)))
    );
}

#[tokio::test]
async fn grants_and_floors_are_kept_and_released() {
    let machine = machine(paired().await);
    machine
        .leases
        .take(&grants(start()), 0, start())
        .await
        .unwrap();
    assert_eq!(
        machine.leases.held().await.unwrap(),
        vec![(repository('a'), epoch(1))]
    );
    let kept = machine.cache.load().await.unwrap();
    assert_eq!(kept.holds(&repository('a'), start()), Ok(epoch(1)));
    machine
        .leases
        .released(&repository('a'), epoch(1))
        .await
        .unwrap();
    assert_eq!(machine.leases.held().await.unwrap(), vec![]);
    let floors: Vec<EpochFloor> = machine
        .cache
        .load()
        .await
        .unwrap()
        .floors()
        .map(|(_, floor)| *floor)
        .collect();
    assert_eq!(floors.len(), 1);
    assert_ne!(machine.cache.load().await.unwrap(), HeldLeases::default());
}

/// A wall clock set back after a grant doesn't lengthen the lease: the
/// machine counts at least the monotonic time that passed since it took
/// the grant, so its lease still runs out on the hub's time (I1).
#[tokio::test]
async fn i1_a_clock_set_back_doesnt_lengthen_a_lease() {
    let machine = machine(paired().await);
    machine.clock.advance(SignedDuration::from_hours(24));
    let asked_at = machine.clock.now();
    machine
        .leases
        .take(&grants(asked_at), 0, asked_at)
        .await
        .unwrap();
    machine.clock.advance(SignedDuration::from_hours(6 * 24));
    machine.clock.set_back(SignedDuration::from_hours(3 * 24));
    assert_eq!(
        machine.leases.permits(Some(&repository('a'))).await,
        Ok(Some(epoch(1)))
    );
    machine.clock.advance(SignedDuration::from_hours(24));
    assert_eq!(
        machine.leases.permits(Some(&repository('a'))).await,
        Err(NoLease::RanOut)
    );
}

/// A cache that kept a pause of `photos` since the start, not yet told.
async fn kept_pause(cache: &InMemoryLeaseCache) {
    let paused = HeldLeases::default().with_pauses([(
        repository('a'),
        Pause {
            since: start(),
            alerted: false,
        },
    )]);
    cache.save_pauses(&paused).await.unwrap();
}

/// A read notes nothing: the pause is noted where it begins, when
/// maintenance is turned on (#1671), or else by the watch, which keeps its
/// date.
#[tokio::test]
async fn a_paired_machine_notes_and_reads_its_pauses_now() {
    let machine = machine(paired().await);
    assert_eq!(machine.leases.paused(Some(&repository('a'))).await, None);
    assert_eq!(machine.cache.load().await.unwrap().pauses().count(), 0);
    assert_eq!(machine.leases.watch(&[repository('a')]).await, Ok(vec![]));
    machine.clock.advance(SignedDuration::from_hours(24));
    assert_eq!(
        machine.leases.paused(Some(&repository('a'))).await,
        Some(start())
    );
    assert_eq!(machine.leases.paused(None).await, None);
    machine.clock.advance(SignedDuration::from_hours(13 * 24));
    assert_eq!(
        machine.leases.watch(&[repository('a')]).await,
        Ok(vec![(repository('a'), start())])
    );
    assert_eq!(machine.leases.told(&repository('a'), start()).await, Ok(()));
    assert_eq!(
        machine
            .cache
            .load()
            .await
            .unwrap()
            .pauses()
            .collect::<Vec<_>>(),
        vec![(
            &repository('a'),
            &Pause {
                since: start(),
                alerted: true
            }
        )]
    );
    assert_eq!(machine.leases.watch(&[repository('a')]).await, Ok(vec![]));
}

#[tokio::test]
async fn a_machine_that_isnt_paired_is_never_paused_and_drops_what_it_noted() {
    let machine = machine(Arc::new(InMemoryIdentity::default()));
    kept_pause(&machine.cache).await;
    assert_eq!(machine.leases.paused(Some(&repository('a'))).await, None);
    machine.clock.advance(SignedDuration::from_hours(30 * 24));
    assert_eq!(machine.leases.watch(&[repository('a')]).await, Ok(vec![]));
    assert_eq!(machine.cache.load().await.unwrap().pauses().count(), 0);
}

/// A watch whose pin can't be read notes nothing, and says why in the log
/// rather than nothing at all (#1671).
#[tokio::test]
async fn a_pin_that_cant_be_read_notes_nothing_and_says_so_in_the_log() {
    let machine = machine(Arc::new(InMemoryIdentity::unreadable(
        IdentityError::Damaged {
            file: KeyFile::HubPin,
        },
    )));
    kept_pause(&machine.cache).await;
    assert_eq!(machine.leases.paused(Some(&repository('a'))).await, None);
    machine.clock.advance(SignedDuration::from_hours(30 * 24));
    crate::test_log::capture_the_log();
    assert_eq!(machine.leases.watch(&[repository('a')]).await, Ok(vec![]));
    assert_eq!(machine.cache.load().await.unwrap().pauses().count(), 1);
    assert_eq!(
        logged(),
        vec![(
            log::Level::Warn,
            "the maintenance watch noted no pause: this machine's hub pin can't be read \
             (Damaged { file: HubPin })"
                .to_owned()
        )]
    );
}

/// What `app::leases` logged since the capture began.
fn logged() -> Vec<(log::Level, String)> {
    crate::test_log::logged_by("app::leases")
}

/// A paired machine's watch says in one line what it found: how many of
/// the repositories it asks to maintain are paused (#1671).
#[tokio::test]
async fn a_paired_machines_watch_says_what_it_found_in_one_line() {
    let machine = machine(paired().await);
    machine
        .leases
        .take(&grants(start()), 0, start())
        .await
        .unwrap();
    crate::test_log::capture_the_log();
    assert_eq!(
        machine
            .leases
            .watch(&[repository('a'), repository('b')])
            .await,
        Ok(vec![])
    );
    assert_eq!(
        logged(),
        vec![(
            log::Level::Info,
            "the maintenance watch found 1 of the 2 repositories this machine asks to \
             maintain paused, for want of a lease from its hub"
                .to_owned()
        )]
    );
}

/// A machine that isn't paired has nothing to watch, and says nothing.
#[tokio::test]
async fn a_machine_that_isnt_paired_watches_without_a_line() {
    let machine = machine(Arc::new(InMemoryIdentity::default()));
    crate::test_log::capture_the_log();
    assert_eq!(machine.leases.watch(&[repository('a')]).await, Ok(vec![]));
    assert_eq!(logged(), vec![]);
}

/// A cache whose pauses can't be written, as a read-only database.
struct PausesUnwritable;

#[async_trait::async_trait]
impl LeaseCache for PausesUnwritable {
    async fn load(&self) -> Result<HeldLeases, StoreError> {
        Ok(HeldLeases::default())
    }

    async fn save(&self, _leases: &HeldLeases) -> Result<(), StoreError> {
        Ok(())
    }

    async fn save_pauses(&self, _leases: &HeldLeases) -> Result<(), StoreError> {
        Err(StoreError::Unavailable {
            detail: "read-only".to_owned(),
        })
    }

    async fn hold_after_leaving(
        &self,
    ) -> Result<Option<domain::maintenance::HoldAfterLeaving>, StoreError> {
        Ok(None)
    }

    async fn leave(
        &self,
        hold: &domain::maintenance::HoldAfterLeaving,
    ) -> Result<domain::maintenance::HoldAfterLeaving, StoreError> {
        Ok(*hold)
    }

    async fn old_hub_gone(&self) -> Result<Option<domain::maintenance::OldHubGone>, StoreError> {
        Ok(None)
    }

    async fn end_hold(
        &self,
        _: &domain::maintenance::HoldEnding,
        _: domain::Timestamp,
    ) -> Result<crate::ports::HoldEnded, StoreError> {
        Ok(crate::ports::HoldEnded::NotKept)
    }

    async fn drop_old_hub_gone(&self, _: &domain::fleet::PublicKey) -> Result<(), StoreError> {
        Ok(())
    }
}

/// Turns maintenance of `photos` on (`maintain_here`) or off on a machine
/// keeping `leases`, as the Snapshots page's toggle does.
#[expect(clippy::result_large_err, reason = "the use case's own error")]
async fn turn(
    config: Arc<crate::fakes::InMemoryConfigStore>,
    leases: Arc<MaintenanceLeases>,
    maintain_here: bool,
) -> Result<domain::planning::Maintenance, crate::repositories::MaintainerError> {
    crate::repositories::ChangeMaintainer::new(
        config,
        Arc::new(crate::fakes::InMemoryOperationStore::new()),
        Arc::default(),
    )
    .with_leases(leases)
    .change(&RepositoryAlias::parse("photos").unwrap(), maintain_here)
    .await
}

/// A paired machine that turns maintenance on for a repository its hub
/// doesn't lease it notes the pause there and then, so every page says it
/// at once rather than after the next watch (#1671); the watch keeps that
/// date.
#[tokio::test]
async fn turning_maintenance_on_without_a_lease_notes_the_pause_at_once() {
    let machine = machine(paired().await);
    let leases = Arc::new(machine.leases);
    let config = photos(domain::planning::Maintenance::None).await;
    assert_eq!(
        turn(config, leases.clone(), true).await,
        Ok(domain::planning::Maintenance::Local)
    );
    assert_eq!(leases.paused(Some(&repository('a'))).await, Some(start()));
    machine.clock.advance(SignedDuration::from_hours(1));
    assert_eq!(leases.watch(&[repository('a')]).await, Ok(vec![]));
    assert_eq!(leases.paused(Some(&repository('a'))).await, Some(start()));
}

/// Turning maintenance on while holding a live lease notes no pause (I1:
/// a held lease is never shown paused).
#[tokio::test]
async fn turning_maintenance_on_with_a_lease_notes_no_pause() {
    let machine = machine(paired().await);
    machine
        .leases
        .take(&grants(start()), 0, start())
        .await
        .unwrap();
    let leases = Arc::new(machine.leases);
    let config = photos(domain::planning::Maintenance::None).await;
    turn(config, leases.clone(), true).await.unwrap();
    assert_eq!(leases.paused(Some(&repository('a'))).await, None);
    assert_eq!(machine.cache.load().await.unwrap().pauses().count(), 0);
}

/// Turning maintenance off drops the pause, so none is left behind for a
/// repository this machine no longer asks to maintain.
#[tokio::test]
async fn turning_maintenance_off_drops_its_pause() {
    let machine = machine(paired().await);
    let leases = Arc::new(machine.leases);
    let config = photos(domain::planning::Maintenance::None).await;
    turn(config.clone(), leases.clone(), true).await.unwrap();
    assert_eq!(machine.cache.load().await.unwrap().pauses().count(), 1);
    turn(config, leases.clone(), false).await.unwrap();
    assert_eq!(machine.cache.load().await.unwrap().pauses().count(), 0);
}

/// A machine that isn't paired is never paused, so turning maintenance on
/// notes nothing.
#[tokio::test]
async fn turning_maintenance_on_unpaired_notes_nothing() {
    let machine = machine(Arc::new(InMemoryIdentity::default()));
    let leases = Arc::new(machine.leases);
    let config = photos(domain::planning::Maintenance::None).await;
    turn(config, leases.clone(), true).await.unwrap();
    assert_eq!(machine.cache.load().await.unwrap().pauses().count(), 0);
}

/// A pause the toggle can't save leaves maintenance on, and the log says
/// so by the failure's code alone (I4); the next watch notes it.
#[tokio::test]
async fn a_pause_the_toggle_cant_note_leaves_maintenance_on_and_says_so() {
    let leases = Arc::new(MaintenanceLeases::new(
        paired().await,
        Arc::new(PausesUnwritable),
        Arc::new(FakeClock::new(start())),
    ));
    let config = photos(domain::planning::Maintenance::None).await;
    crate::test_log::capture_the_log();
    assert_eq!(
        turn(config.clone(), leases, true).await,
        Ok(domain::planning::Maintenance::Local)
    );
    let saved = config.load().await.unwrap();
    assert_eq!(
        saved
            .repository(&RepositoryAlias::parse("photos").unwrap())
            .map(|entry| entry.maintenance),
        Some(domain::planning::Maintenance::Local)
    );
    assert_eq!(
        crate::test_log::logged_by("app::repositories::maintainer"),
        vec![(
            log::Level::Warn,
            "maintenance was turned on or off, but its pause couldn't be noted \
             (store-unavailable); the next maintenance watch notes it"
                .to_owned()
        )]
    );
}

/// A cache that can't be read at all, whose failure names a value nobody
/// checked (I4).
struct Unreadable;

#[async_trait::async_trait]
impl LeaseCache for Unreadable {
    async fn load(&self) -> Result<HeldLeases, StoreError> {
        Err(StoreError::Unavailable {
            detail: "demo-canary-detail".to_owned(),
        })
    }

    async fn save(&self, _leases: &HeldLeases) -> Result<(), StoreError> {
        self.load().await.map(drop)
    }

    async fn save_pauses(&self, _leases: &HeldLeases) -> Result<(), StoreError> {
        self.load().await.map(drop)
    }

    async fn hold_after_leaving(
        &self,
    ) -> Result<Option<domain::maintenance::HoldAfterLeaving>, StoreError> {
        self.load().await.map(|_| None)
    }

    async fn leave(
        &self,
        hold: &domain::maintenance::HoldAfterLeaving,
    ) -> Result<domain::maintenance::HoldAfterLeaving, StoreError> {
        self.load().await.map(|_| *hold)
    }

    async fn old_hub_gone(&self) -> Result<Option<domain::maintenance::OldHubGone>, StoreError> {
        Ok(None)
    }

    async fn end_hold(
        &self,
        _: &domain::maintenance::HoldEnding,
        _: domain::Timestamp,
    ) -> Result<crate::ports::HoldEnded, StoreError> {
        Ok(crate::ports::HoldEnded::NotKept)
    }

    async fn drop_old_hub_gone(&self, _: &domain::fleet::PublicKey) -> Result<(), StoreError> {
        Ok(())
    }
}

/// A cache whose leases can't be read, but which reads that the machine
/// never left a hub.
pub(crate) struct LeasesUnreadable;

#[async_trait::async_trait]
impl LeaseCache for LeasesUnreadable {
    async fn load(&self) -> Result<HeldLeases, StoreError> {
        Unreadable.load().await
    }

    async fn save(&self, _leases: &HeldLeases) -> Result<(), StoreError> {
        Unreadable.load().await.map(drop)
    }

    async fn save_pauses(&self, _leases: &HeldLeases) -> Result<(), StoreError> {
        Unreadable.load().await.map(drop)
    }

    async fn hold_after_leaving(
        &self,
    ) -> Result<Option<domain::maintenance::HoldAfterLeaving>, StoreError> {
        Ok(None)
    }

    async fn leave(
        &self,
        hold: &domain::maintenance::HoldAfterLeaving,
    ) -> Result<domain::maintenance::HoldAfterLeaving, StoreError> {
        Unreadable.leave(hold).await
    }

    async fn old_hub_gone(&self) -> Result<Option<domain::maintenance::OldHubGone>, StoreError> {
        Ok(None)
    }

    async fn end_hold(
        &self,
        _: &domain::maintenance::HoldEnding,
        _: domain::Timestamp,
    ) -> Result<crate::ports::HoldEnded, StoreError> {
        Ok(crate::ports::HoldEnded::NotKept)
    }

    async fn drop_old_hub_gone(&self, _: &domain::fleet::PublicKey) -> Result<(), StoreError> {
        Ok(())
    }
}

/// A configuration that can't be read.
pub(crate) struct ConfigUnreadable;

fn config_error() -> crate::ports::ConfigError {
    crate::ports::ConfigError::Unavailable {
        file: "config.toml".to_owned(),
        detail: "demo-canary-detail".to_owned(),
    }
}

#[async_trait::async_trait]
impl ConfigStore for ConfigUnreadable {
    async fn load(&self) -> Result<domain::planning::AgentConfig, crate::ports::ConfigError> {
        Err(config_error())
    }

    async fn save(
        &self,
        _config: &domain::planning::AgentConfig,
    ) -> Result<(), crate::ports::ConfigError> {
        Err(config_error())
    }

    async fn record_id(
        &self,
        _alias: &RepositoryAlias,
        _read: &domain::planning::RepositoryConfig,
        _id: &RepositoryId,
    ) -> Result<(), crate::ports::RecordError> {
        Err(crate::ports::RecordError::Store(config_error()))
    }
}

/// A configuration that keeps `photos` (ID `a`), asking `maintenance` of
/// it.
async fn photos(
    maintenance: domain::planning::Maintenance,
) -> Arc<crate::fakes::InMemoryConfigStore> {
    photos_with(maintenance, Some(repository('a'))).await
}

/// A configuration that keeps `photos`, of the ID `id` when it records
/// one, asking `maintenance` of it.
async fn photos_with(
    maintenance: domain::planning::Maintenance,
    id: Option<RepositoryId>,
) -> Arc<crate::fakes::InMemoryConfigStore> {
    use std::collections::BTreeMap;

    use domain::planning::{
        AgentConfig, AgentSettings, GroupBy, Hooks, RepositoryConfig, RepositorySettings,
    };
    use domain::secrets::SecretRef;
    let entry = RepositoryConfig {
        locations: Default::default(),
        id,
        settings: RepositorySettings {
            repository: "/srv/photos".to_owned(),
            repo_hot: None,
            password: SecretRef::Env("DEMO_PASSWORD".to_owned()),
            options: BTreeMap::new(),
            options_hot: BTreeMap::new(),
            options_cold: BTreeMap::new(),
        },
        maintenance,
        group_by: GroupBy::default(),
        hooks: Hooks::default(),
        schedules: Default::default(),
    };
    let config = AgentConfig::new(
        AgentSettings::default(),
        Hooks::default(),
        BTreeMap::from([(RepositoryAlias::parse("photos").unwrap(), entry)]),
        vec![],
    )
    .unwrap();
    let store = crate::fakes::InMemoryConfigStore::new();
    store.save(&config).await.unwrap();
    Arc::new(store)
}

/// The pause watch of a paired machine over `config` and `cache`.
async fn watching(config: Arc<dyn ConfigStore>, cache: Arc<dyn LeaseCache>) -> WatchPauses {
    let leases = Arc::new(MaintenanceLeases::new(
        paired().await,
        cache,
        Arc::new(FakeClock::new(start())),
    ));
    let notify = Arc::new(Notify::new(
        config.clone(),
        Arc::new(crate::fakes::InMemoryOperationStore::new()),
        Arc::new(crate::fakes::FakeSecrets::default()),
        Arc::new(crate::fakes::RecordingNotifier::new()),
    ));
    WatchPauses::new(config, leases, notify)
}

/// A watch whose lease cache can't be read notes nothing, and says so in
/// the log by the failure's code alone (#1671, I4).
#[tokio::test]
async fn a_watch_whose_cache_cant_be_read_says_so_in_the_log() {
    let watch = watching(
        photos(domain::planning::Maintenance::Local).await,
        Arc::new(Unreadable),
    )
    .await;
    crate::test_log::capture_the_log();
    assert_eq!(watch.watch().await, vec![]);
    assert_eq!(
        logged(),
        vec![(
            log::Level::Warn,
            "the maintenance watch noted no pause: the lease cache can't be read or written \
             (store-unavailable)"
                .to_owned()
        )]
    );
}

/// A watch that finds repositories maintained here that record no ID,
/// whose pause it can't note, says so in the log (#1671).
#[tokio::test]
async fn a_watch_says_in_the_log_what_it_maintains_with_no_id() {
    let watch = watching(
        photos_with(domain::planning::Maintenance::Local, None).await,
        Arc::new(InMemoryLeaseCache::default()),
    )
    .await;
    crate::test_log::capture_the_log();
    assert_eq!(watch.watch().await, vec![]);
    assert_eq!(
        logged(),
        vec![
            (
                log::Level::Warn,
                "the maintenance watch can't note a pause for 1 of the repositories maintained \
                 here: their entries record no repository ID"
                    .to_owned()
            ),
            (
                log::Level::Info,
                "the maintenance watch found 0 of the 0 repositories this machine asks to \
                 maintain paused, for want of a lease from its hub"
                    .to_owned()
            ),
        ]
    );
}

/// A machine that isn't paired is never paused, so a watch of an entry
/// that records no ID says nothing of it.
#[tokio::test]
async fn an_unpaired_watch_says_nothing_of_what_it_maintains_with_no_id() {
    let config: Arc<dyn ConfigStore> =
        photos_with(domain::planning::Maintenance::Local, None).await;
    let leases = Arc::new(MaintenanceLeases::new(
        Arc::new(InMemoryIdentity::default()),
        Arc::new(InMemoryLeaseCache::default()),
        Arc::new(FakeClock::new(start())),
    ));
    let notify = Arc::new(Notify::new(
        config.clone(),
        Arc::new(crate::fakes::InMemoryOperationStore::new()),
        Arc::new(crate::fakes::FakeSecrets::default()),
        Arc::new(crate::fakes::RecordingNotifier::new()),
    ));
    let watch = WatchPauses::new(config, leases, notify);
    crate::test_log::capture_the_log();
    assert_eq!(watch.watch().await, vec![]);
    assert_eq!(logged(), vec![]);
}

/// A watch whose configuration can't be read notes nothing, and says so in
/// the log (#1671).
#[tokio::test]
async fn a_watch_whose_configuration_cant_be_read_says_so_in_the_log() {
    let watch = watching(
        Arc::new(ConfigUnreadable),
        Arc::new(InMemoryLeaseCache::default()),
    )
    .await;
    crate::test_log::capture_the_log();
    assert_eq!(watch.watch().await, vec![]);
    assert_eq!(
        logged(),
        vec![(
            log::Level::Warn,
            "the maintenance watch noted no pause: the configuration can't be read".to_owned()
        )]
    );
}

#[tokio::test]
async fn i1_a_watch_keeps_the_lease_a_grant_took_and_the_grant_keeps_the_pauses() {
    let machine = machine(paired().await);
    kept_pause(&machine.cache).await;
    let refused = machine
        .leases
        .take(&grants(start()), 0, start())
        .await
        .unwrap();
    assert_eq!(refused, vec![]);
    assert_eq!(machine.cache.load().await.unwrap().pauses().count(), 1);
    // The grant clears the pause at once; the next watch drops it.
    assert_eq!(machine.leases.paused(Some(&repository('a'))).await, None);
    assert_eq!(machine.leases.watch(&[repository('a')]).await, Ok(vec![]));
    let kept = machine.cache.load().await.unwrap();
    assert_eq!(kept.pauses().count(), 0);
    assert_eq!(kept.leases().count(), 1);
}

/// A machine that isn't paired has no hub to hold its prune; a paired one
/// that heard no answer yet, or whose pin can't be read, holds them all
/// (§16, decision 166).
#[tokio::test]
async fn a_prune_is_held_by_a_hub_only_and_by_one_never_heard() {
    let lone = machine(Arc::new(InMemoryIdentity::default()));
    lone.leases.heard_holds(None);
    assert!(!lone.leases.prune_held(Some(&repository('a'))).await);
    assert!(!lone.leases.prune_held(None).await);

    let fresh = machine(paired().await);
    assert!(fresh.leases.prune_held(Some(&repository('a'))).await);

    let unreadable = machine(Arc::new(InMemoryIdentity::unreadable(
        IdentityError::Damaged {
            file: KeyFile::HubPin,
        },
    )));
    unreadable.leases.heard_holds(Some(Vec::new()));
    assert!(unreadable.leases.prune_held(Some(&repository('a'))).await);
}

/// The hub's latest answer holds the prunes it names, every prune when it
/// didn't say, and stands 90 seconds on either clock; a repository whose
/// ID isn't known is held.
#[tokio::test]
async fn the_hubs_latest_answer_holds_a_prune_while_it_stands() {
    let machine = machine(paired().await);
    machine.leases.heard_holds(Some(vec![repository('b')]));
    assert!(!machine.leases.prune_held(Some(&repository('a'))).await);
    assert!(machine.leases.prune_held(Some(&repository('b'))).await);
    assert!(machine.leases.prune_held(None).await);

    machine.leases.heard_holds(None);
    assert!(machine.leases.prune_held(Some(&repository('a'))).await);

    machine.leases.heard_holds(Some(Vec::new()));
    machine.clock.advance(SignedDuration::from_secs(89));
    assert!(!machine.leases.prune_held(Some(&repository('a'))).await);
    machine.clock.advance(SignedDuration::from_secs(1));
    assert!(machine.leases.prune_held(Some(&repository('a'))).await);

    machine.leases.heard_holds(Some(Vec::new()));
    machine.clock.suspend(SignedDuration::from_secs(90));
    assert!(
        machine.leases.prune_held(Some(&repository('a'))).await,
        "the wall clock passed 90 seconds while asleep"
    );

    machine.leases.heard_holds(Some(Vec::new()));
    machine.clock.set_back(SignedDuration::from_secs(1));
    assert!(
        machine.leases.prune_held(Some(&repository('a'))).await,
        "the wall clock went back"
    );
}

/// The hub's own maintenance claims no lease: the machine that runs it
/// maintains as one that isn't paired, so the hub's recovery hold must
/// refuse it here, until the hold has run (§7.3, I1; decision 185).
#[tokio::test]
async fn i1_the_hubs_own_maintenance_waits_for_its_recovery_hold() {
    let identity = Arc::new(InMemoryIdentity::default());
    identity
        .write_recovery_hold(&domain::fleet::RecoveryHold::new(start()))
        .await
        .unwrap();
    let cache = Arc::new(InMemoryLeaseCache::default());
    let clock = Arc::new(FakeClock::new(start()));
    let hold = Arc::new(CountedHold::read(identity.clone(), clock.clone()).await);
    let leases = MaintenanceLeases::new(identity, cache, clock.clone()).with_hold(hold);

    assert_eq!(
        leases.permits(Some(&repository('a'))).await,
        Err(NoLease::RecoveryHold)
    );
    clock.advance(domain::fleet::HOLD - SignedDuration::from_secs(1));
    assert_eq!(
        leases.permits(Some(&repository('a'))).await,
        Err(NoLease::RecoveryHold),
        "1 s before the hold has run"
    );
    clock.advance(SignedDuration::from_secs(1));
    assert_eq!(leases.permits(Some(&repository('a'))).await, Ok(None));
}

#[tokio::test]
async fn i1_a_hold_file_that_cant_be_read_holds_the_hubs_own_maintenance() {
    let identity = Arc::new(InMemoryIdentity::default());
    identity.refuse_hold(Some(IdentityError::Damaged {
        file: KeyFile::HubRecoveryHold,
    }));
    let clock = Arc::new(FakeClock::new(start()));
    let hold = Arc::new(CountedHold::read(identity.clone(), clock.clone()).await);
    let leases = MaintenanceLeases::new(
        identity,
        Arc::new(InMemoryLeaseCache::default()),
        clock.clone(),
    )
    .with_hold(hold);
    clock.advance(domain::fleet::HOLD);
    assert_eq!(leases.permits(None).await, Err(NoLease::HoldUnreadable));
}

/// A configuration that asks to maintain the repositories `0` to `count -
/// 1`, each an alias `repo-<n>` of the ID `<n>` in hexadecimal, and
/// `unopened`, whose entry records no ID, and keeps `kept` without
/// maintaining it; with a rule that sends `repo.claim_rejected` to a
/// webhook.
fn many(count: u8) -> domain::planning::AgentConfig {
    use std::collections::{BTreeMap, BTreeSet};

    use domain::notifications::{
        Channel, ChannelKind, ChannelName, EventKind, Notifications, Rule, RuleName,
    };
    use domain::planning::{
        AgentConfig, AgentSettings, GroupBy, Hooks, Maintenance, RepositoryConfig,
        RepositorySettings,
    };
    use domain::secrets::SecretRef;
    let entry = |location: &str, id: Option<RepositoryId>, maintenance| RepositoryConfig {
        locations: Default::default(),
        id,
        settings: RepositorySettings {
            repository: format!("/srv/{location}"),
            repo_hot: None,
            password: SecretRef::Env("DEMO_PASSWORD".to_owned()),
            options: BTreeMap::new(),
            options_hot: BTreeMap::new(),
            options_cold: BTreeMap::new(),
        },
        maintenance,
        group_by: GroupBy::default(),
        hooks: Hooks::default(),
        schedules: Default::default(),
    };
    let mut repositories: BTreeMap<RepositoryAlias, RepositoryConfig> = (0..count)
        .map(|n| {
            (
                RepositoryAlias::parse(&format!("repo-{n}")).unwrap(),
                entry(&format!("repo-{n}"), Some(numbered(n)), Maintenance::Local),
            )
        })
        .collect();
    repositories.insert(
        RepositoryAlias::parse("unopened").unwrap(),
        entry("unopened", None, Maintenance::Local),
    );
    repositories.insert(
        RepositoryAlias::parse("kept").unwrap(),
        entry("kept", Some(repository('f')), Maintenance::None),
    );
    let channel = ChannelName::parse("ops").unwrap();
    let notifications = Notifications::new(
        BTreeMap::from([(
            channel.clone(),
            Channel::new(
                ChannelKind::Webhook,
                SecretRef::Env("DEMO_OPS_URL".to_owned()),
                None,
            )
            .unwrap(),
        )]),
        BTreeMap::from([(
            RuleName::parse("ops").unwrap(),
            Rule::new(
                BTreeSet::from([EventKind::RepoClaimRejected]),
                channel,
                BTreeSet::new(),
                None,
            )
            .unwrap(),
        )]),
    )
    .unwrap();
    AgentConfig::new(
        AgentSettings::default(),
        Hooks::default(),
        repositories,
        vec![],
    )
    .unwrap()
    .with_notifications(notifications)
    .unwrap()
}

/// The repository ID of the number `n`, in hexadecimal, so IDs sort as
/// their numbers do.
fn numbered(n: u8) -> RepositoryId {
    RepositoryId::parse(&format!("{n:064x}")).unwrap()
}

fn alias(name: &str) -> RepositoryAlias {
    RepositoryAlias::parse(name).unwrap()
}

/// A paired machine says where it stands on each repository its
/// configuration keeps: one it keeps without maintaining isn't its own,
/// one with no ID is paused with no date, one past the most a report to a
/// hub before pages names is left out of it, and one whose listing fails
/// says since when (decision 210, #2213).
#[tokio::test]
async fn a_paired_machine_says_where_it_stands_on_each_repository() {
    use domain::maintenance::{MaintenanceStanding, PauseReason};

    let machine = machine(paired().await);
    let config = many(10);
    let failing = std::collections::BTreeMap::from([(numbered(1), start())]);
    // A hub that reads pages takes all eleven: none is left out.
    machine.leases.heard_hub_reads_pages(true);
    let paged = machine
        .leases
        .standings(&config, Some(true), &failing)
        .await;
    assert_eq!(
        paged.get(&alias("kept")),
        Some(&MaintenanceStanding::NotOurs { left_out: false })
    );
    assert!(matches!(
        paged.get(&alias("repo-9")),
        Some(MaintenanceStanding::Paused {
            reason: PauseReason::AwaitingGrant,
            ..
        })
    ));
    machine.leases.heard_hub_reads_pages(false);
    let standings = machine
        .leases
        .standings(&config, Some(true), &failing)
        .await;
    assert_eq!(standings.len(), 12);
    assert_eq!(
        standings.get(&alias("kept")),
        Some(&MaintenanceStanding::NotOurs { left_out: true })
    );
    assert_eq!(
        standings.get(&alias("unopened")),
        Some(&MaintenanceStanding::Paused {
            reason: PauseReason::NoRecordedId,
            since: None
        })
    );
    let reason = |name: &str| match standings.get(&alias(name)) {
        Some(MaintenanceStanding::Paused { reason, .. }) => reason.clone(),
        other => panic!("{name} paused, not {other:?}"),
    };
    assert_eq!(reason("repo-0"), PauseReason::AwaitingGrant);
    assert_eq!(
        reason("repo-1"),
        PauseReason::ListingFailing { since: start() }
    );
    // The report names the first nine IDs of the ten it maintains and the
    // one it keeps: `repo-9` and the kept one are past it, by ID.
    assert_eq!(reason("repo-8"), PauseReason::AwaitingGrant);
    assert_eq!(reason("repo-9"), PauseReason::LeftOutOfReport);

    let pending = machine
        .leases
        .standings(&config, Some(false), &failing)
        .await;
    assert_eq!(
        pending.get(&alias("repo-0")),
        Some(&MaintenanceStanding::Paused {
            reason: PauseReason::AwaitingApproval,
            since: None
        })
    );
}

/// A machine that isn't paired, or whose pin can't be read, says nothing
/// of where it stands.
#[tokio::test]
async fn a_machine_that_isnt_paired_says_nothing_of_where_it_stands() {
    let config = many(1);
    let failing = std::collections::BTreeMap::new();
    let unpaired = machine(Arc::new(InMemoryIdentity::default()));
    assert!(
        unpaired
            .leases
            .standings(&config, Some(true), &failing)
            .await
            .is_empty()
    );
    let unreadable = machine(Arc::new(InMemoryIdentity::unreadable(
        IdentityError::Damaged {
            file: KeyFile::HubPin,
        },
    )));
    assert!(
        unreadable
            .leases
            .standings(&config, Some(true), &failing)
            .await
            .is_empty()
    );
}

/// A paired machine that never left a hub, but whose leases can't be read,
/// says nothing of where it stands, rather than that nothing is paused: only
/// an unreadable hold after leaving says so without its leases (decision
/// 213).
#[tokio::test]
async fn a_paired_machine_whose_leases_cant_be_read_says_nothing_of_where_it_stands() {
    let leases = MaintenanceLeases::new(
        paired().await,
        Arc::new(LeasesUnreadable),
        Arc::new(FakeClock::new(start())),
    );
    assert!(
        leases
            .standings(&many(1), Some(true), &std::collections::BTreeMap::new())
            .await
            .is_empty()
    );
}

/// The hub's answer refusing `repo-0` held by `nas`, `repo-1` as shared,
/// and `repo-2` deferred.
fn refusing() -> RepoGrants {
    RepoGrants {
        generation: 1,
        signed_at: start(),
        grants: vec![],
        refused: vec![
            domain::maintenance::Refusal {
                repository: numbered(0),
                held_by: Some(domain::fleet::Hostname::parse("nas").unwrap()),
            },
            domain::maintenance::Refusal {
                repository: numbered(1),
                held_by: None,
            },
        ],
        deferred: vec![numbered(2)],
    }
}

/// The rules over `config`, and what their channels were sent.
async fn rules(
    config: domain::planning::AgentConfig,
) -> (Notify, Arc<crate::fakes::RecordingNotifier>) {
    let store = crate::fakes::InMemoryConfigStore::new();
    store.save(&config).await.unwrap();
    let secrets = Arc::new(crate::fakes::FakeSecrets::default());
    secrets.set_env("DEMO_OPS_URL", "https://ops.example/hook");
    let notifier = Arc::new(crate::fakes::RecordingNotifier::new());
    let notify = Notify::new(
        Arc::new(store),
        Arc::new(crate::fakes::InMemoryOperationStore::new()),
        secrets,
        notifier.clone(),
    );
    (notify, notifier)
}

/// Each refusal is told once, naming the repository by its alias and the
/// holder the hub named, and not again while the hub refuses it; a
/// deferral is told nothing (decision 210).
#[tokio::test]
async fn each_refusal_is_told_once_by_alias_with_its_holder() {
    let machine = machine(paired().await);
    let config = many(3);
    let (notify, notifier) = rules(config.clone()).await;
    machine.leases.take(&refusing(), 0, start()).await.unwrap();
    assert_eq!(machine.leases.tell_refusals(&config, &notify).await, vec![]);
    let told: Vec<_> = notifier
        .delivered()
        .into_iter()
        .map(|sent| {
            (
                sent.event.kind,
                sent.event.repository,
                sent.event.holder,
                sent.event.at,
            )
        })
        .collect();
    assert_eq!(
        told,
        vec![
            (
                domain::notifications::EventKind::RepoClaimRejected,
                Some(alias("repo-0")),
                Some(domain::fleet::Hostname::parse("nas").unwrap()),
                start(),
            ),
            (
                domain::notifications::EventKind::RepoClaimRejected,
                Some(alias("repo-1")),
                None,
                start(),
            ),
        ]
    );
    machine.clock.advance(SignedDuration::from_hours(1));
    machine.leases.take(&refusing(), 0, start()).await.unwrap();
    assert_eq!(machine.leases.tell_refusals(&config, &notify).await, vec![]);
    assert_eq!(notifier.delivered().len(), 2);
}

/// A refusal no channel took, or one the configuration names by no alias,
/// stays untold, so the next sync tells it.
#[tokio::test]
async fn a_refusal_no_channel_took_is_told_again() {
    let machine = machine(paired().await);
    let config = many(3);
    let store = crate::fakes::InMemoryConfigStore::new();
    store.save(&config).await.unwrap();
    // No secret for the webhook's address: the channel takes nothing.
    let notifier = Arc::new(crate::fakes::RecordingNotifier::new());
    let failing = Notify::new(
        Arc::new(store),
        Arc::new(crate::fakes::InMemoryOperationStore::new()),
        Arc::new(crate::fakes::FakeSecrets::default()),
        notifier.clone(),
    );
    machine.leases.take(&refusing(), 0, start()).await.unwrap();
    assert_eq!(
        machine.leases.tell_refusals(&config, &failing).await.len(),
        2
    );
    let (notify, notifier) = rules(many(1)).await;
    assert_eq!(
        machine.leases.tell_refusals(&many(1), &notify).await,
        vec![]
    );
    assert_eq!(notifier.delivered().len(), 1);
    let (notify, notifier) = rules(config.clone()).await;
    assert_eq!(machine.leases.tell_refusals(&config, &notify).await, vec![]);
    assert_eq!(notifier.delivered().len(), 1);
}

/// The hold of a machine that left its hub at the start.
fn left() -> domain::maintenance::HoldAfterLeaving {
    domain::maintenance::HoldAfterLeaving::on_leaving(None, start())
}

/// A machine that left its hub maintains nothing, on any repository, until
/// every lease that hub could have granted has run out, then maintains on
/// its own (I1; decision 213).
#[tokio::test]
async fn i1_a_machine_that_left_its_hub_maintains_nothing_until_the_hold_ends() {
    let machine = machine(Arc::new(InMemoryIdentity::default()));
    let hold = machine.cache.leave(&left()).await.unwrap();
    let refused = Err(NoLease::HeldAfterLeaving { until: hold.until });
    assert_eq!(
        machine.leases.permits(Some(&repository('a'))).await,
        refused
    );
    assert_eq!(machine.leases.permits(None).await, refused);
    machine
        .clock
        .advance(domain::maintenance::HOLD_AFTER_LEAVING - SignedDuration::from_millis(1));
    assert_eq!(
        machine.leases.permits(Some(&repository('a'))).await,
        refused
    );
    machine.clock.advance(SignedDuration::from_millis(1));
    assert_eq!(
        machine.leases.permits(Some(&repository('a'))).await,
        Ok(None)
    );
}

/// A new hub's live lease doesn't end the hold: the machine takes it, and
/// maintains under it only once the hold has run (I1; decision 213).
#[tokio::test]
async fn i1_a_new_hubs_grant_doesnt_end_the_hold() {
    let machine = machine(paired().await);
    let hold = machine.cache.leave(&left()).await.unwrap();
    machine
        .leases
        .take(&grants(start()), 0, start())
        .await
        .unwrap();
    assert_eq!(
        machine.leases.permits(Some(&repository('a'))).await,
        Err(NoLease::HeldAfterLeaving { until: hold.until })
    );
    assert_eq!(
        machine.leases.held().await.unwrap(),
        [(repository('a'), epoch(1))]
    );
}

/// A machine whose cache can't be read can't tell whether it left a hub, so
/// it maintains nothing, paired or not, as no lease would let it, and says
/// so on each repository it asks to maintain, rather than that nothing is
/// paused (I1; decision 213).
#[tokio::test]
async fn i1_a_machine_whose_cache_cant_be_read_maintains_nothing_and_says_so() {
    use domain::maintenance::{MaintenanceStanding, PauseReason};

    let leases = MaintenanceLeases::new(
        Arc::new(InMemoryIdentity::default()),
        Arc::new(Unreadable),
        Arc::new(FakeClock::new(start())),
    );
    assert_eq!(
        leases.permits(Some(&repository('a'))).await,
        Err(NoLease::HoldAfterLeavingUnreadable)
    );
    let standings = leases
        .standings(&many(1), Some(true), &std::collections::BTreeMap::new())
        .await;
    let unreadable = MaintenanceStanding::Paused {
        reason: PauseReason::HoldAfterLeavingUnreadable,
        since: None,
    };
    assert_eq!(standings.get(&alias("repo-0")), Some(&unreadable));
    assert_eq!(standings.get(&alias("unopened")), Some(&unreadable));
    assert_eq!(
        standings.get(&alias("kept")),
        Some(&MaintenanceStanding::NotOurs { left_out: false })
    );
}

/// A machine that left its hub says each repository it asks to maintain
/// is held after leaving, since it left and until the hold ends, paired
/// with a new hub or not, and says nothing more once the hold has run
/// while it stands alone (decision 213).
#[tokio::test]
async fn a_machine_that_left_its_hub_says_its_repositories_are_held() {
    use domain::maintenance::{MaintenanceStanding, PauseReason};

    let config = many(1);
    let failing = std::collections::BTreeMap::new();
    let held = |hold: domain::maintenance::HoldAfterLeaving| MaintenanceStanding::Paused {
        reason: PauseReason::HeldAfterLeaving { until: hold.until },
        since: Some(hold.left_at),
    };
    for identity in [Arc::new(InMemoryIdentity::default()), paired().await] {
        let machine = machine(identity);
        let hold = machine.cache.leave(&left()).await.unwrap();
        let standings = machine
            .leases
            .standings(&config, Some(true), &failing)
            .await;
        assert_eq!(standings.get(&alias("repo-0")), Some(&held(hold)));
        assert_eq!(standings.get(&alias("unopened")), Some(&held(hold)));
        assert_eq!(
            standings.get(&alias("kept")),
            Some(&MaintenanceStanding::NotOurs { left_out: false })
        );
    }
    let machine = machine(Arc::new(InMemoryIdentity::default()));
    machine.cache.leave(&left()).await.unwrap();
    machine
        .clock
        .advance(domain::maintenance::HOLD_AFTER_LEAVING);
    assert!(
        machine
            .leases
            .standings(&config, Some(true), &failing)
            .await
            .is_empty()
    );
}

/// A machine that left its hub sends no report to any hub, so while the
/// hold after leaving runs, a repository past what a report names isn't
/// left out of one (#2211).
#[tokio::test]
async fn an_unpaired_machine_holding_after_leaving_leaves_nothing_out_of_a_report() {
    use domain::maintenance::MaintenanceStanding;

    let machine = machine(Arc::new(InMemoryIdentity::default()));
    machine.cache.leave(&left()).await.unwrap();
    let standings = machine
        .leases
        .standings(&hub_first(9), Some(true), &Default::default())
        .await;
    for name in ["hub-0", "hub-1", "hub-2"] {
        assert_eq!(
            standings.get(&alias(name)),
            Some(&MaintenanceStanding::NotOurs { left_out: false }),
            "{name}"
        );
    }
}

/// A machine never paired whose lease store can't be read sends no report,
/// so it leaves nothing out of one (#2211).
#[tokio::test]
async fn a_never_paired_machine_whose_store_cant_be_read_leaves_nothing_out_of_a_report() {
    use domain::maintenance::MaintenanceStanding;

    let leases = MaintenanceLeases::new(
        Arc::new(InMemoryIdentity::default()),
        Arc::new(Unreadable),
        Arc::new(FakeClock::new(start())),
    );
    let standings = leases
        .standings(&hub_first(9), None, &Default::default())
        .await;
    for name in ["hub-0", "hub-1", "hub-2"] {
        assert_eq!(
            standings.get(&alias(name)),
            Some(&MaintenanceStanding::NotOurs { left_out: false }),
            "{name}"
        );
    }
}

/// An identity whose pin, read once, is forgotten as the machine leaves its
/// hub between the reads of `permits` or `standings`: the hold is kept first,
/// then the pin goes, as `leave` does.
///
/// A standing that races unpair reads the hold kept before the pin goes away,
/// so the page does not briefly lose the repository's standing (decision 213).
#[tokio::test]
async fn a_standing_racing_unpair_sees_the_hold() {
    use domain::maintenance::{MaintenanceStanding, PauseReason};

    let cache = Arc::new(InMemoryLeaseCache::default());
    let identity = Arc::try_unwrap(paired().await).unwrap();
    let leases = MaintenanceLeases::new(
        Arc::new(LeavesWhilePinRead {
            identity,
            cache: cache.clone(),
        }),
        cache,
        Arc::new(FakeClock::new(start())),
    );
    let hold = left();
    let standings = leases
        .standings(&many(1), Some(true), &std::collections::BTreeMap::new())
        .await;
    assert_eq!(
        standings.get(&alias("repo-0")),
        Some(&MaintenanceStanding::Paused {
            reason: PauseReason::HeldAfterLeaving { until: hold.until },
            since: Some(hold.left_at),
        })
    );
}

struct LeavesWhilePinRead {
    identity: InMemoryIdentity,
    cache: Arc<InMemoryLeaseCache>,
}

#[async_trait::async_trait]
impl Identity for LeavesWhilePinRead {
    async fn seed(
        &self,
        file: domain::fleet::SeedFile,
    ) -> Result<Option<domain::fleet::SigningSeed>, IdentityError> {
        self.identity.seed(file).await
    }

    async fn keep_seed(
        &self,
        file: domain::fleet::SeedFile,
        seed: domain::fleet::SigningSeed,
    ) -> Result<domain::fleet::SigningSeed, IdentityError> {
        self.identity.keep_seed(file, seed).await
    }

    async fn forget_recovery_seed(&self) -> Result<(), IdentityError> {
        self.identity.forget_recovery_seed().await
    }

    async fn recovery_seed_made(&self) -> Result<Option<Timestamp>, IdentityError> {
        self.identity.recovery_seed_made().await
    }

    async fn renew_agent_key(&self, seed: domain::fleet::SigningSeed) -> Result<(), IdentityError> {
        self.identity.renew_agent_key(seed).await
    }

    async fn recovery_key(&self) -> Result<Option<PublicKey>, IdentityError> {
        self.identity.recovery_key().await
    }

    async fn keep_recovery_key(&self, key: PublicKey) -> Result<PublicKey, IdentityError> {
        self.identity.keep_recovery_key(key).await
    }

    async fn tls_key(&self) -> Result<Option<domain::fleet::TlsKey>, IdentityError> {
        self.identity.tls_key().await
    }

    async fn keep_tls_key(
        &self,
        key: domain::fleet::TlsKey,
    ) -> Result<domain::fleet::TlsKey, IdentityError> {
        self.identity.keep_tls_key(key).await
    }

    async fn pin(&self) -> Result<Option<HubPin>, IdentityError> {
        self.cache.leave(&left()).await.unwrap();
        self.identity.forget_pin().await?;
        self.identity.pin().await
    }

    async fn write_pin(&self, pin: &HubPin) -> Result<(), IdentityError> {
        self.identity.write_pin(pin).await
    }

    async fn forget_pin(&self) -> Result<(), IdentityError> {
        self.identity.forget_pin().await
    }

    async fn begin_attempt(&self) -> Result<crate::ports::Attempt, IdentityError> {
        self.identity.begin_attempt().await
    }

    async fn recoveries(&self) -> Result<domain::fleet::HubRecoveries, IdentityError> {
        self.identity.recoveries().await
    }

    async fn write_recoveries(
        &self,
        recoveries: &domain::fleet::HubRecoveries,
    ) -> Result<(), IdentityError> {
        self.identity.write_recoveries(recoveries).await
    }

    async fn stage_seed(
        &self,
        file: domain::fleet::SeedFile,
        seed: &domain::fleet::SigningSeed,
    ) -> Result<(), IdentityError> {
        self.identity.stage_seed(file, seed).await
    }

    async fn staged_seed(
        &self,
        file: domain::fleet::SeedFile,
    ) -> Result<Option<domain::fleet::SigningSeed>, IdentityError> {
        self.identity.staged_seed(file).await
    }

    async fn promote_seed(&self, file: domain::fleet::SeedFile) -> Result<(), IdentityError> {
        self.identity.promote_seed(file).await
    }

    async fn discard_staged_seed(
        &self,
        file: domain::fleet::SeedFile,
    ) -> Result<(), IdentityError> {
        self.identity.discard_staged_seed(file).await
    }

    async fn replace_recovery_key(&self, key: PublicKey) -> Result<(), IdentityError> {
        self.identity.replace_recovery_key(key).await
    }

    async fn recovery_hold(&self) -> Result<Option<domain::fleet::RecoveryHold>, IdentityError> {
        self.identity.recovery_hold().await
    }

    async fn write_recovery_hold(
        &self,
        hold: &domain::fleet::RecoveryHold,
    ) -> Result<(), IdentityError> {
        self.identity.write_recovery_hold(hold).await
    }
}

/// A check that reads no pin because the machine left its hub while it ran
/// still sees the hold that leaving kept first, so it never maintains
/// during the hold (I1; decision 213).
#[tokio::test]
async fn i1_a_check_racing_unpair_sees_the_hold() {
    let cache = Arc::new(InMemoryLeaseCache::default());
    let identity = Arc::try_unwrap(paired().await).unwrap();
    let leases = MaintenanceLeases::new(
        Arc::new(LeavesWhilePinRead {
            identity,
            cache: cache.clone(),
        }),
        cache.clone(),
        Arc::new(FakeClock::new(start())),
    );
    let until = left().until;
    assert_eq!(
        leases.permits(Some(&repository('a'))).await,
        Err(NoLease::HeldAfterLeaving { until })
    );
}

/// A machine that left its hub, whose leases can't be read, still says its
/// repositories are held, rather than nothing (decision 213).
#[tokio::test]
async fn a_held_machine_whose_leases_cant_be_read_says_its_repositories_are_held() {
    use domain::maintenance::{MaintenanceStanding, PauseReason};

    let hold = left();
    let leases = MaintenanceLeases::new(
        Arc::new(InMemoryIdentity::default()),
        Arc::new(HeldLeasesUnreadable(hold)),
        Arc::new(FakeClock::new(start())),
    );
    let standings = leases
        .standings(&many(1), Some(true), &std::collections::BTreeMap::new())
        .await;
    assert_eq!(
        standings.get(&alias("repo-0")),
        Some(&MaintenanceStanding::Paused {
            reason: PauseReason::HeldAfterLeaving { until: hold.until },
            since: Some(hold.left_at),
        })
    );
}

/// A cache whose leases can't be read, but whose hold after leaving reads.
struct HeldLeasesUnreadable(domain::maintenance::HoldAfterLeaving);

#[async_trait::async_trait]
impl LeaseCache for HeldLeasesUnreadable {
    async fn load(&self) -> Result<HeldLeases, StoreError> {
        Unreadable.load().await
    }

    async fn save(&self, _leases: &HeldLeases) -> Result<(), StoreError> {
        Unreadable.load().await.map(drop)
    }

    async fn save_pauses(&self, _leases: &HeldLeases) -> Result<(), StoreError> {
        Unreadable.load().await.map(drop)
    }

    async fn hold_after_leaving(
        &self,
    ) -> Result<Option<domain::maintenance::HoldAfterLeaving>, StoreError> {
        Ok(Some(self.0))
    }

    async fn leave(
        &self,
        hold: &domain::maintenance::HoldAfterLeaving,
    ) -> Result<domain::maintenance::HoldAfterLeaving, StoreError> {
        Ok(*hold)
    }

    async fn old_hub_gone(&self) -> Result<Option<domain::maintenance::OldHubGone>, StoreError> {
        Ok(None)
    }

    async fn end_hold(
        &self,
        _: &domain::maintenance::HoldEnding,
        _: domain::Timestamp,
    ) -> Result<crate::ports::HoldEnded, StoreError> {
        Ok(crate::ports::HoldEnded::NotKept)
    }

    async fn drop_old_hub_gone(&self, _: &domain::fleet::PublicKey) -> Result<(), StoreError> {
        Ok(())
    }
}

/// A paired machine whose pin keeps a forked recovery seen at `seen_at`.
async fn forked(seen_at: Timestamp) -> Arc<InMemoryIdentity> {
    let identity = paired().await;
    let mut pin = identity.pin().await.unwrap().unwrap();
    let key = |byte| PublicKey::from_bytes([byte; 32]).unwrap();
    let other = domain::fleet::Recovery {
        number: 3,
        made_at: domain::fleet::EpochSeconds::from_seconds(1_800_000_000),
        old_recovery_key: key(8),
        new_recovery_key: key(10),
        new_hub_key: key(11),
        handover_signature: domain::fleet::Signature::from_bytes([0; 64]).unwrap(),
        rotation_signature: domain::fleet::Signature::from_bytes([0; 64]).unwrap(),
    };
    assert_eq!(pin.keep_fork(other, seen_at), Ok(true));
    identity.write_pin(&pin).await.unwrap();
    identity
}

/// A machine that saw two hubs recovered from one Recovery Kit runs
/// nothing but checks, and a check still needs its live lease (I1;
/// decision 212).
#[tokio::test]
async fn i1_a_machine_that_saw_a_forked_recovery_runs_only_checks() {
    let split = machine(forked(start()).await);
    split
        .leases
        .take(&grants(start()), 0, start())
        .await
        .unwrap();
    assert_eq!(
        split.leases.permits(Some(&repository('a'))).await,
        Err(NoLease::HubForked)
    );
    assert_eq!(
        split.leases.permits_check(Some(&repository('a'))).await,
        Ok(Some(epoch(1)))
    );
    assert_eq!(
        split.leases.permits_check(Some(&repository('b'))).await,
        Err(NoLease::NoneHeld)
    );
    // An unforked machine's check is permitted as any run is.
    let plain = machine_with_lease().await;
    assert_eq!(
        plain.leases.permits_check(Some(&repository('a'))).await,
        Ok(Some(epoch(1)))
    );
    assert_eq!(
        plain.leases.permits_check(Some(&repository('b'))).await,
        Err(NoLease::NoneHeld)
    );
    let unpaired = machine(Arc::new(InMemoryIdentity::default()));
    assert_eq!(unpaired.leases.permits_check(None).await, Ok(None));
}

async fn machine_with_lease() -> Machine {
    let machine = machine(paired().await);
    machine
        .leases
        .take(&grants(start()), 0, start())
        .await
        .unwrap();
    machine
}

/// A machine that saw two hubs recovered from one Recovery Kit says its
/// maintenance is paused for it on every repository it maintains, since it
/// first saw them, its live lease notwithstanding (decision 212).
#[tokio::test]
async fn a_machine_that_saw_a_forked_recovery_says_its_maintenance_is_paused_for_it() {
    use domain::maintenance::{MaintenanceStanding, PauseReason};

    let seen = start().checked_sub(SignedDuration::from_hours(1)).unwrap();
    let machine = machine(forked(seen).await);
    machine
        .leases
        .take(&grants(start()), 0, start())
        .await
        .unwrap();
    let standings = machine
        .leases
        .standings(&many(2), Some(true), &std::collections::BTreeMap::new())
        .await;
    let paused = MaintenanceStanding::Paused {
        reason: PauseReason::HubForked,
        since: Some(seen),
    };
    assert_eq!(standings.get(&alias("repo-0")), Some(&paused));
    assert_eq!(standings.get(&alias("repo-1")), Some(&paused));
    assert_eq!(
        standings.get(&alias("kept")),
        Some(&MaintenanceStanding::NotOurs { left_out: false })
    );
}

/// A forked machine that then left its hub is held after leaving, not
/// paused for the fork: leaving is the stronger fact, as the machine then
/// has no hub at all, and the hold refuses even a check, which the fork
/// alone permits. A hold it can't read refuses as unreadable, fork or not
/// (I1; decisions 212 and 213).
#[tokio::test]
async fn i1_a_forked_machine_that_left_its_hub_is_held_after_leaving() {
    use domain::maintenance::{MaintenanceStanding, PauseReason};

    let machine = machine(forked(start()).await);
    machine
        .leases
        .take(&grants(start()), 0, start())
        .await
        .unwrap();
    let hold = machine.cache.leave(&left()).await.unwrap();
    let held = Err(NoLease::HeldAfterLeaving { until: hold.until });
    assert_eq!(machine.leases.permits(Some(&repository('a'))).await, held);
    assert_eq!(
        machine.leases.permits_check(Some(&repository('a'))).await,
        held
    );
    let standings = machine
        .leases
        .standings(&many(1), Some(true), &std::collections::BTreeMap::new())
        .await;
    assert_eq!(
        standings.get(&alias("repo-0")),
        Some(&MaintenanceStanding::Paused {
            reason: PauseReason::HeldAfterLeaving { until: hold.until },
            since: Some(hold.left_at),
        })
    );

    let unreadable = MaintenanceLeases::new(
        forked(start()).await,
        Arc::new(Unreadable),
        Arc::new(FakeClock::new(start())),
    );
    assert_eq!(
        unreadable.permits(Some(&repository('a'))).await,
        Err(NoLease::HoldAfterLeavingUnreadable)
    );
    assert_eq!(
        unreadable.permits_check(Some(&repository('a'))).await,
        Err(NoLease::HoldAfterLeavingUnreadable)
    );
}

/// The statement that the hub left is gone is told the hub only while it
/// stands on the machine's clock: until the hold it ended would have run
/// out, and not at that moment (#2078).
#[tokio::test]
async fn the_statement_is_told_only_while_it_stands_on_the_machines_clock() {
    use domain::maintenance::{HOLD_AFTER_LEAVING, HoldAfterLeaving, HoldEnding, OldHubGone};
    let machine = machine(paired().await);
    assert_eq!(machine.leases.old_hub_gone().await, None);
    let hub = PublicKey::from_bytes([7; 32]).unwrap();
    let hold = machine
        .cache
        .leave(&HoldAfterLeaving::on_leaving(Some(hub), start()))
        .await
        .unwrap();
    let ending = HoldEnding::Kept(hold);
    machine.cache.end_hold(&ending, start()).await.unwrap();
    let stated = OldHubGone::stated(&ending, start());
    assert_eq!(machine.leases.old_hub_gone().await, Some(stated));
    machine.clock.advance(
        HOLD_AFTER_LEAVING
            .checked_sub(SignedDuration::from_secs(1))
            .unwrap(),
    );
    assert_eq!(machine.leases.old_hub_gone().await, Some(stated));
    machine.clock.advance(SignedDuration::from_secs(1));
    assert_eq!(machine.leases.old_hub_gone().await, None);
}

/// A statement that can't be read is told the hub as none, and the log
/// says so by the error's code alone (I4, #2078).
#[tokio::test]
async fn a_statement_that_cant_be_read_is_told_as_none_and_logged() {
    let error = StoreError::Unavailable {
        detail: "canary-secret-value".to_owned(),
    };
    let leases = MaintenanceLeases::new(
        paired().await,
        Arc::new(StatementUnreadable),
        Arc::new(FakeClock::new(start())),
    );
    crate::test_log::capture_the_log();
    assert_eq!(leases.old_hub_gone().await, None);
    assert_eq!(
        logged(),
        vec![(
            log::Level::Warn,
            format!(
                "the hub isn't told the hub this machine left is gone: that statement can't be read ({})",
                error.code()
            )
        )]
    );
}

/// The hold after leaving is told the hub, while it runs on the machine's
/// clock, as what is left of it in whole seconds, rounded up so the hub
/// never keeps it shorter, naming the hub it left (#2078).
#[tokio::test]
async fn a_running_hold_is_told_as_the_whole_seconds_left_naming_its_hub() {
    use domain::maintenance::{HOLD_AFTER_LEAVING, HoldAfterLeaving, ReportedHold};
    let machine = machine(Arc::new(InMemoryIdentity::default()));
    let hub = PublicKey::from_bytes([7; 32]).unwrap();
    machine
        .cache
        .leave(&HoldAfterLeaving::on_leaving(Some(hub), start()))
        .await
        .unwrap();
    let whole = u64::try_from(HOLD_AFTER_LEAVING.as_secs()).unwrap();
    assert_eq!(
        machine.leases.reported_hold().await,
        ReportedHold::heard(whole, Some(hub))
    );
    machine.clock.advance(SignedDuration::from_millis(1_500));
    assert_eq!(
        machine.leases.reported_hold().await,
        ReportedHold::heard(whole - 1, Some(hub))
    );
}

/// A hold is told until it runs out on the machine's clock, a millisecond
/// left as a whole second, and not at its end (#2078).
#[tokio::test]
async fn a_hold_that_ran_out_is_told_as_none() {
    use domain::maintenance::{HOLD_AFTER_LEAVING, ReportedHold};
    let machine = machine(Arc::new(InMemoryIdentity::default()));
    machine.cache.leave(&left()).await.unwrap();
    machine
        .clock
        .advance(HOLD_AFTER_LEAVING - SignedDuration::from_millis(1));
    assert_eq!(
        machine.leases.reported_hold().await,
        ReportedHold::heard(1, None)
    );
    machine.clock.advance(SignedDuration::from_millis(1));
    assert_eq!(machine.leases.reported_hold().await, None);
}

/// A machine that never left a hub, or whose hold a statement ended, tells
/// none (#2078).
#[tokio::test]
async fn no_hold_is_told_as_none() {
    use domain::maintenance::HoldEnding;
    let machine = machine(paired().await);
    assert_eq!(machine.leases.reported_hold().await, None);
    let hold = machine.cache.leave(&left()).await.unwrap();
    machine
        .cache
        .end_hold(&HoldEnding::Kept(hold), start())
        .await
        .unwrap();
    assert_eq!(machine.leases.reported_hold().await, None);
}

/// A hold that can't be read is told as the whole hold, naming no hub, so
/// the next hub holds as long as any lease could run; the log names the
/// error by its code alone (I1, I4, #2078).
#[tokio::test]
async fn i1_a_hold_that_cant_be_read_is_told_whole_naming_no_hub_and_logged_by_its_code() {
    use domain::maintenance::{HOLD_AFTER_LEAVING, ReportedHold};
    let leases = MaintenanceLeases::new(
        paired().await,
        Arc::new(Unreadable),
        Arc::new(FakeClock::new(start())),
    );
    crate::test_log::capture_the_log();
    assert_eq!(
        leases.reported_hold().await,
        ReportedHold::heard(u64::try_from(HOLD_AFTER_LEAVING.as_secs()).unwrap(), None)
    );
    let code = StoreError::Unavailable {
        detail: String::new(),
    }
    .code();
    let lines = logged();
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(
        lines
            .iter()
            .all(|(_, line)| line.contains(code) && !line.contains("demo-canary-detail")),
        "{lines:?}"
    );
}

/// A cache whose statement that the hub left is gone can't be read.
struct StatementUnreadable;

#[async_trait::async_trait]
impl LeaseCache for StatementUnreadable {
    async fn load(&self) -> Result<HeldLeases, StoreError> {
        Ok(HeldLeases::default())
    }

    async fn save(&self, _leases: &HeldLeases) -> Result<(), StoreError> {
        Ok(())
    }

    async fn save_pauses(&self, _leases: &HeldLeases) -> Result<(), StoreError> {
        Ok(())
    }

    async fn hold_after_leaving(
        &self,
    ) -> Result<Option<domain::maintenance::HoldAfterLeaving>, StoreError> {
        Ok(None)
    }

    async fn leave(
        &self,
        hold: &domain::maintenance::HoldAfterLeaving,
    ) -> Result<domain::maintenance::HoldAfterLeaving, StoreError> {
        Ok(*hold)
    }

    async fn old_hub_gone(&self) -> Result<Option<domain::maintenance::OldHubGone>, StoreError> {
        Err(StoreError::Unavailable {
            detail: "canary-secret-value".to_owned(),
        })
    }

    async fn end_hold(
        &self,
        _: &domain::maintenance::HoldEnding,
        _: domain::Timestamp,
    ) -> Result<crate::ports::HoldEnded, StoreError> {
        Ok(crate::ports::HoldEnded::NotKept)
    }

    async fn drop_old_hub_gone(&self, _: &domain::fleet::PublicKey) -> Result<(), StoreError> {
        Ok(())
    }
}

/// A configuration whose entries `hub-0` to `hub-2` give the repositories
/// with the 3 lowest IDs to the hub, and `local-3` onward ask to maintain
/// the next `local` IDs; each alias sorts ahead of the ID order.
fn hub_first(local: u8) -> domain::planning::AgentConfig {
    use std::collections::BTreeMap;

    use domain::planning::{
        AgentConfig, AgentSettings, GroupBy, Hooks, Maintenance, RepositoryConfig,
        RepositorySettings,
    };
    use domain::secrets::SecretRef;
    let entry = |n: u8, maintenance| RepositoryConfig {
        locations: Default::default(),
        id: Some(numbered(n)),
        settings: RepositorySettings {
            repository: format!("/srv/{n}"),
            repo_hot: None,
            password: SecretRef::Env("DEMO_PASSWORD".to_owned()),
            options: BTreeMap::new(),
            options_hot: BTreeMap::new(),
            options_cold: BTreeMap::new(),
        },
        maintenance,
        group_by: GroupBy::default(),
        hooks: Hooks::default(),
        schedules: Default::default(),
    };
    let repositories = (0..3)
        .map(|n| (format!("hub-{n}"), entry(n, Maintenance::Hub)))
        .chain((3..3 + local).map(|n| (format!("local-{n}"), entry(n, Maintenance::Local))))
        .map(|(name, entry)| (alias(&name), entry))
        .collect();
    AgentConfig::new(
        AgentSettings::default(),
        Hooks::default(),
        repositories,
        vec![],
    )
    .unwrap()
}

/// The repositories a machine maintains itself come first in its report
/// to a hub that doesn't read pages: with 3 it gives to the hub, lowest by
/// ID, and 10 of its own, the first 9 of its own wait for a grant and only
/// the 10th, and the hub's, are left out (#2046).
#[tokio::test]
async fn a_repository_given_to_the_hub_never_leaves_out_one_the_machine_maintains() {
    use domain::maintenance::{MaintenanceStanding, PauseReason};

    let machine = machine(paired().await);
    machine.leases.heard_hub_reads_pages(false);
    let standings = machine
        .leases
        .standings(&hub_first(10), Some(true), &Default::default())
        .await;
    let reason = |name: &str| match standings.get(&alias(name)) {
        Some(MaintenanceStanding::Paused { reason, .. }) => reason.clone(),
        other => panic!("{name} paused, not {other:?}"),
    };
    for n in 3..12 {
        assert_eq!(reason(&format!("local-{n}")), PauseReason::AwaitingGrant);
    }
    assert_eq!(reason("local-12"), PauseReason::LeftOutOfReport);
    assert_eq!(
        standings.get(&alias("hub-0")),
        Some(&MaintenanceStanding::NotOurs { left_out: true })
    );
}

/// Until a session hears from its hub, as after a restart with the hub out
/// of reach, the machine plans the one page of 9 a hub before pages takes:
/// with 10 of its own, the 10th is left out, and so is the first one it
/// gives to the hub, so the page warns rather than hides it (#2213).
#[tokio::test]
async fn until_a_session_hears_its_hub_the_machine_plans_one_page_of_9() {
    use domain::maintenance::{MaintenanceStanding, PauseReason};

    let machine = machine(paired().await);
    let standings = machine
        .leases
        .standings(&hub_first(10), Some(true), &Default::default())
        .await;
    assert!(matches!(
        standings.get(&alias("local-11")),
        Some(MaintenanceStanding::Paused {
            reason: PauseReason::AwaitingGrant,
            ..
        })
    ));
    assert!(matches!(
        standings.get(&alias("local-12")),
        Some(MaintenanceStanding::Paused {
            reason: PauseReason::LeftOutOfReport,
            ..
        })
    ));
    assert_eq!(
        standings.get(&alias("hub-0")),
        Some(&MaintenanceStanding::NotOurs { left_out: true })
    );
}

/// To a hub that reads pages, as a session says, every one of 13
/// repositories is in the report, so none is left out (#2213).
#[tokio::test]
async fn to_a_hub_that_reads_pages_no_repository_of_13_is_left_out() {
    use domain::maintenance::{MaintenanceStanding, PauseReason};

    let machine = machine(paired().await);
    machine.leases.heard_hub_reads_pages(true);
    let standings = machine
        .leases
        .standings(&hub_first(10), Some(true), &Default::default())
        .await;
    for n in 3..13 {
        assert!(
            matches!(
                standings.get(&alias(&format!("local-{n}"))),
                Some(MaintenanceStanding::Paused {
                    reason: PauseReason::AwaitingGrant,
                    ..
                })
            ),
            "local-{n}"
        );
    }
    assert_eq!(
        standings.get(&alias("hub-0")),
        Some(&MaintenanceStanding::NotOurs { left_out: false })
    );
}

/// To a hub that doesn't read pages, the plan names the machine's own
/// repositories, by ID, ahead of those it gives to the hub, and leaves out
/// what's past 9.
#[test]
fn the_report_plan_names_the_machines_own_repositories_first() {
    use domain::planning::Maintenance;

    let plan = report_plan(&hub_first(10), false, &HeldLeases::default());
    assert_eq!(
        plan.pages().concat(),
        (3..12)
            .map(|n| (numbered(n), Maintenance::Local))
            .collect::<Vec<_>>()
    );
    assert!(plan.leaves_out(&numbered(12)));
    assert!(plan.leaves_out(&numbered(0)));
}

/// A backup leans on its lease and a sync releases it, never both at once,
/// so a lease a long backup took its budget from isn't released while the
/// backup runs, and none is taken from a lease being released (I3, #2185).
#[test]
fn i3_a_lease_a_backup_leans_on_isnt_released_until_the_backup_ends() {
    let machine = machine(Arc::new(InMemoryIdentity::default()));
    let (a, b) = (repository('a'), repository('b'));
    let first = machine.leases.lean(&a).expect("nothing releases it");
    let second = machine.leases.lean(&a).expect("two backups may lean");
    assert!(machine.leases.begin_release(&a).is_none());
    let other = machine
        .leases
        .begin_release(&b)
        .expect("nothing leans on it");
    assert!(machine.leases.lean(&b).is_none());
    drop(first);
    assert!(
        machine.leases.begin_release(&a).is_none(),
        "one still leans"
    );
    drop(second);
    let releasing = machine.leases.begin_release(&a).expect("nothing leans now");
    assert!(machine.leases.lean(&a).is_none());
    drop(releasing);
    drop(other);
    assert!(machine.leases.lean(&a).is_some());
    assert!(machine.leases.lean(&b).is_some());
}

/// What a sync may release: the leases the machine holds, and the
/// releases it held back of others; a repository it holds a lease on again
/// is released at the epoch it holds, as one held back at another epoch
/// ended at the hub when this one was granted (I1; #2561).
#[tokio::test]
async fn i1_a_lease_held_again_is_released_at_its_own_epoch_not_one_held_back() {
    let machine = machine(paired().await);
    let (a, b) = (repository('a'), repository('b'));
    machine.leases.hold_back(&a, epoch(3));
    machine.leases.hold_back(&b, epoch(2));
    machine
        .leases
        .take(&grants(start()), 0, start())
        .await
        .unwrap();
    assert_eq!(
        machine.leases.to_release().await.unwrap(),
        vec![(a, epoch(1)), (b, epoch(2))]
    );
}

#[tokio::test]
async fn i3_a_lease_permits_until_it_ends_on_the_machines_clock() {
    let unpaired = machine(Arc::new(InMemoryIdentity::default()));
    assert_eq!(
        unpaired.leases.permits_until(Some(&repository('a'))).await,
        Ok(None)
    );
    let machine = machine(paired().await);
    assert_eq!(
        machine.leases.permits_until(Some(&repository('a'))).await,
        Err(NoLease::NoneHeld)
    );
    machine
        .leases
        .take(&grants(start()), 0, start())
        .await
        .unwrap();
    let ends = start()
        .checked_add(SignedDuration::from_hours(7 * 24))
        .unwrap();
    assert_eq!(
        machine.leases.permits_until(Some(&repository('a'))).await,
        Ok(Some(ends))
    );
    // A wall clock set back a day ends the lease a day earlier on it.
    machine.clock.advance(SignedDuration::from_hours(2));
    machine.clock.set_back(SignedDuration::from_hours(24));
    assert_eq!(
        machine.leases.permits_until(Some(&repository('a'))).await,
        Ok(Some(ends - SignedDuration::from_hours(24)))
    );
}

/// Each write of the leases that changes which repositories' maintenance is
/// paused, and since when, is announced on the daemon's coalesced bus once
/// the cache has it (decision 251, rule 4); a write that leaves the pauses
/// as they were, and a lease running out with time alone, say nothing.
#[tokio::test]
async fn a_write_that_turns_a_pause_announces_the_maintained_repositories() {
    use api::Topic;

    let identity = paired().await;
    let cache = Arc::new(InMemoryLeaseCache::default());
    let clock = Arc::new(FakeClock::new(start()));
    let mut hints = crate::event_bus::HeardHints::on(clock.clone()).await;
    let leases =
        MaintenanceLeases::new(identity, cache, clock.clone()).with_events(hints.bus.clone());
    let maintained = || vec![vec![Topic::MaintainedRepositories]];
    let none = Vec::<Vec<Topic>>::new;

    leases.watch(&[repository('a')]).await.unwrap();
    assert_eq!(hints.told().await, maintained(), "a pause noted");
    leases.watch(&[repository('a')]).await.unwrap();
    assert_eq!(hints.told().await, none(), "the same pause");

    leases.take(&grants(start()), 0, start()).await.unwrap();
    assert_eq!(hints.told().await, maintained(), "a grant ends it");
    leases.take(&grants(start()), 0, start()).await.unwrap();
    assert_eq!(hints.told().await, none(), "the same grant");

    clock.advance(SignedDuration::from_hours(7 * 24));
    leases.watch(&[repository('a')]).await.unwrap();
    assert_eq!(
        hints.told().await,
        none(),
        "a lease that ran out was paused since it ended already"
    );

    leases.turned(&repository('b'), true).await.unwrap();
    assert_eq!(hints.told().await, maintained(), "turned on here");
    leases.turned(&repository('b'), false).await.unwrap();
    assert_eq!(hints.told().await, maintained(), "turned off here");
}
