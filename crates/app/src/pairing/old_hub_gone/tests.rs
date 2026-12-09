use std::sync::{Arc, Mutex, PoisonError};

use domain::fleet::{Challenge, HubPin, PublicKey};
use domain::maintenance::{HOLD_AFTER_LEAVING, HeldLeases, HoldAfterLeaving};
use domain::{SignedDuration, Timestamp};

use super::*;
use crate::fakes::{
    FakeClock, FakeSigning, HoldDamage, InMemoryIdentity, InMemoryLeaseCache, SeededRandom,
};
use crate::pairing::tests::{
    EXPORTER, Hub, agent, agent_id, laptop, outbox, pair, paired_at, pinned,
};
use crate::pairing::{AgentHandshake, AgentPairingError};
use crate::ports::{Clock, DriveFlush, HoldEnded, Identity, LeaseCache};

/// A machine on `identity` and `leases`, on its own `clock`.
fn machine(
    identity: Arc<dyn Identity>,
    leases: Arc<dyn LeaseCache>,
    clock: Arc<FakeClock>,
) -> AgentPairing {
    machine_on(
        identity,
        leases,
        clock,
        Arc::new(crate::fakes::InMemoryDriveFlush::default()),
    )
}

/// [`machine`], its leases kept on `drive`.
fn machine_on(
    identity: Arc<dyn Identity>,
    leases: Arc<dyn LeaseCache>,
    clock: Arc<FakeClock>,
    drive: Arc<dyn DriveFlush>,
) -> AgentPairing {
    AgentPairing::new(
        identity,
        Arc::new(FakeSigning),
        Arc::new(SeededRandom::new(9_100)),
        leases,
        Arc::new(outbox()),
        clock,
        drive,
    )
}

/// A machine that paired with `hub` and left it, as `unpair` does: its key
/// files, its leases and its clock.
async fn left(
    hub: &Hub,
) -> (
    Arc<InMemoryIdentity>,
    Arc<InMemoryLeaseCache>,
    Arc<FakeClock>,
) {
    let identity = Arc::new(InMemoryIdentity::default());
    pair(hub, &agent(identity.clone()), hub.token(pinned()).await)
        .await
        .unwrap();
    let leases = Arc::new(InMemoryLeaseCache::default());
    let clock = Arc::new(FakeClock::new(paired_at()));
    machine(identity.clone(), leases.clone(), clock.clone())
        .leave()
        .await
        .unwrap();
    (identity, leases, clock)
}

async fn hub_key(hub: &Hub) -> PublicKey {
    *hub.pairing.keys().await.unwrap().key()
}

/// The hold and the statement `leases` keep.
async fn kept(leases: &InMemoryLeaseCache) -> (Option<HoldAfterLeaving>, Option<OldHubGone>) {
    (
        leases.hold_after_leaving().await.unwrap(),
        leases.old_hub_gone().await.unwrap(),
    )
}

/// The hold to end, or what was found instead.
fn running(found: Result<HoldToEnd, OldHubGoneRefused>) -> RunningHold {
    match found {
        Ok(HoldToEnd::Running(running)) => running,
        other => panic!("a running hold: {other:?}"),
    }
}

#[tokio::test]
async fn i1_a_machine_that_left_its_hub_ends_the_hold_naming_that_hub() {
    let hub = Hub::new(1);
    let (identity, leases, clock) = left(&hub).await;
    let hold = leases.hold_after_leaving().await.unwrap().unwrap();
    assert_eq!(hold.hub, Some(hub_key(&hub).await));
    clock.advance(SignedDuration::from_hours(2));
    let gone = machine(identity, leases.clone(), clock.clone());
    let running = running(gone.hold_to_end().await);
    assert_eq!(running.ending(), &HoldEnding::Kept(hold));
    let said = OldHubGone {
        hub: hold.hub,
        stated_at: clock.now(),
        hold_until: Some(hold.until),
    };
    assert_eq!(gone.end_hold(running).await, Ok(said));
    assert_eq!(kept(&leases).await, (None, Some(said)));
}

#[tokio::test]
async fn a_machine_that_never_left_a_hub_has_no_hold_to_end() {
    let leases = Arc::new(InMemoryLeaseCache::default());
    let gone = machine(
        Arc::new(InMemoryIdentity::default()),
        leases.clone(),
        Arc::new(FakeClock::new(paired_at())),
    );
    assert!(
        matches!(gone.hold_to_end().await, Ok(HoldToEnd::NotHeld)),
        "nothing to end"
    );
    assert_eq!(kept(&leases).await, (None, None));
}

#[tokio::test]
async fn a_hold_that_ran_out_isnt_ended_again() {
    let hub = Hub::new(1);
    let (identity, leases, clock) = left(&hub).await;
    let hold = leases.hold_after_leaving().await.unwrap().unwrap();
    clock.advance(HOLD_AFTER_LEAVING);
    let gone = machine(identity, leases.clone(), clock);
    let found = gone.hold_to_end().await;
    assert!(
        matches!(found, Ok(HoldToEnd::RanOut { until }) if until == hold.until),
        "{found:?}"
    );
    assert_eq!(kept(&leases).await, (Some(hold), None));
}

#[tokio::test]
async fn saying_it_twice_keeps_the_first_statement() {
    let hub = Hub::new(1);
    let (identity, leases, clock) = left(&hub).await;
    let gone = machine(identity, leases.clone(), clock.clone());
    let said = gone
        .end_hold(running(gone.hold_to_end().await))
        .await
        .unwrap();
    clock.advance(SignedDuration::from_hours(2));
    let found = gone.hold_to_end().await;
    assert!(
        matches!(found, Ok(HoldToEnd::Already(kept)) if kept == said),
        "{found:?}"
    );
    assert_eq!(kept(&leases).await, (None, Some(said)));
}

/// A machine that kept its hold but couldn't forget its pin still pins the
/// hub the hold names: it leaves it first, so that hub is never told it is
/// gone.
#[tokio::test]
async fn i1_a_machine_still_pinning_the_hub_its_hold_names_is_told_to_unpair_again() {
    let hub = Hub::new(1);
    let identity = Arc::new(InMemoryIdentity::default());
    pair(&hub, &agent(identity.clone()), hub.token(pinned()).await)
        .await
        .unwrap();
    let leases = Arc::new(InMemoryLeaseCache::default());
    let clock = Arc::new(FakeClock::new(paired_at()));
    let key = hub_key(&hub).await;
    let hold = leases
        .leave(&HoldAfterLeaving::on_leaving(Some(key), clock.now()))
        .await
        .unwrap();
    let gone = machine(identity, leases.clone(), clock);
    assert_eq!(
        gone.hold_to_end().await.err(),
        Some(OldHubGoneRefused::StillPaired { hub: key })
    );
    assert_eq!(kept(&leases).await, (Some(hold), None));
}

/// The machine paired with the next hub since it left: that hub's lease
/// counts once the hold ends.
#[tokio::test]
async fn i1_a_machine_pinning_another_hub_ends_the_hold() {
    let first = Hub::new(1);
    let (identity, leases, clock) = left(&first).await;
    let next = Hub::new(2);
    pair(&next, &agent(identity.clone()), next.token(pinned()).await)
        .await
        .unwrap();
    let hold = leases.hold_after_leaving().await.unwrap().unwrap();
    let gone = machine(identity, leases.clone(), clock);
    let running = running(gone.hold_to_end().await);
    assert_eq!(running.ending(), &HoldEnding::Kept(hold));
    let said = gone.end_hold(running).await.unwrap();
    assert_eq!(said.hub, Some(hub_key(&first).await));
    assert_eq!(kept(&leases).await, (None, Some(said)));
}

#[tokio::test]
async fn i1_a_machine_whose_pin_cant_be_read_ends_nothing() {
    let leases = Arc::new(InMemoryLeaseCache::default());
    let clock = Arc::new(FakeClock::new(paired_at()));
    let hold = leases
        .leave(&HoldAfterLeaving::on_leaving(None, clock.now()))
        .await
        .unwrap();
    let error = IdentityError::Damaged {
        file: domain::fleet::KeyFile::HubPin,
    };
    let gone = machine(
        Arc::new(InMemoryIdentity::unreadable(error.clone())),
        leases.clone(),
        clock,
    );
    assert_eq!(
        gone.hold_to_end().await.err(),
        Some(OldHubGoneRefused::PinUnreadable(error))
    );
    assert_eq!(kept(&leases).await, (Some(hold), None));
}

/// A hold kept when the pin couldn't be read names no hub, and ends all
/// the same.
#[tokio::test]
async fn i1_a_hold_naming_no_hub_ends_naming_none() {
    let leases = Arc::new(InMemoryLeaseCache::default());
    let clock = Arc::new(FakeClock::new(paired_at()));
    let hold = leases
        .leave(&HoldAfterLeaving::on_leaving(None, clock.now()))
        .await
        .unwrap();
    let gone = machine(
        Arc::new(InMemoryIdentity::default()),
        leases.clone(),
        clock.clone(),
    );
    let said = gone
        .end_hold(running(gone.hold_to_end().await))
        .await
        .unwrap();
    assert_eq!(
        said,
        OldHubGone {
            hub: None,
            stated_at: clock.now(),
            hold_until: Some(hold.until),
        }
    );
}

/// A hold that can't be read has no other way out: it ends, and the
/// statement names no hub and no end.
#[tokio::test]
async fn i1_a_hold_that_cant_be_read_ends_naming_no_hub_and_no_end() {
    let hub = Hub::new(1);
    let (identity, leases, clock) = left(&hub).await;
    leases.damage_hold(HoldDamage::Whole);
    let gone = machine(identity, leases.clone(), clock.clone());
    let running = running(gone.hold_to_end().await);
    assert_eq!(running.ending(), &HoldEnding::Unreadable);
    let said = OldHubGone {
        hub: None,
        stated_at: clock.now(),
        hold_until: None,
    };
    assert_eq!(gone.end_hold(running).await, Ok(said));
    assert_eq!(kept(&leases).await, (None, Some(said)));
}

/// A cache whose statement can't be read.
struct StatementUnreadable(InMemoryLeaseCache);

/// A cache whose hold the store can't reach for now, as when the database
/// is busy: it reads fine once it can.
struct HoldUnavailable(InMemoryLeaseCache);

fn unavailable() -> StoreError {
    StoreError::Unavailable {
        detail: "database is locked".to_owned(),
    }
}

#[async_trait::async_trait]
impl LeaseCache for HoldUnavailable {
    async fn load(&self) -> Result<HeldLeases, StoreError> {
        self.0.load().await
    }

    async fn save(&self, leases: &HeldLeases) -> Result<(), StoreError> {
        self.0.save(leases).await
    }

    async fn save_pauses(&self, leases: &HeldLeases) -> Result<(), StoreError> {
        self.0.save_pauses(leases).await
    }

    async fn hold_after_leaving(&self) -> Result<Option<HoldAfterLeaving>, StoreError> {
        Err(unavailable())
    }

    async fn leave(&self, hold: &HoldAfterLeaving) -> Result<HoldAfterLeaving, StoreError> {
        self.0.leave(hold).await
    }

    async fn old_hub_gone(&self) -> Result<Option<OldHubGone>, StoreError> {
        self.0.old_hub_gone().await
    }

    async fn end_hold(&self, ending: &HoldEnding, now: Timestamp) -> Result<HoldEnded, StoreError> {
        self.0.end_hold(ending, now).await
    }

    async fn drop_old_hub_gone(&self, hub: &PublicKey) -> Result<(), StoreError> {
        self.0.drop_old_hub_gone(hub).await
    }
}

/// A hold the store couldn't reach for now isn't one that can't be read:
/// nothing ends, and the command runs again.
#[tokio::test]
async fn i1_a_hold_the_store_cant_reach_for_now_ends_nothing() {
    let leases = Arc::new(HoldUnavailable(InMemoryLeaseCache::default()));
    let clock = Arc::new(FakeClock::new(paired_at()));
    let hold = leases
        .leave(&HoldAfterLeaving::on_leaving(None, clock.now()))
        .await
        .unwrap();
    let gone = machine(Arc::new(InMemoryIdentity::default()), leases.clone(), clock);
    assert_eq!(
        gone.hold_to_end().await.err(),
        Some(OldHubGoneRefused::Store(unavailable()))
    );
    assert_eq!(leases.0.hold_after_leaving().await.unwrap(), Some(hold));
    assert_eq!(leases.0.old_hub_gone().await.unwrap(), None);
}

fn damaged() -> StoreError {
    StoreError::Corrupt {
        detail: "machine_old_hub_gone".to_owned(),
    }
}

#[async_trait::async_trait]
impl LeaseCache for StatementUnreadable {
    async fn load(&self) -> Result<HeldLeases, StoreError> {
        self.0.load().await
    }

    async fn save(&self, leases: &HeldLeases) -> Result<(), StoreError> {
        self.0.save(leases).await
    }

    async fn save_pauses(&self, leases: &HeldLeases) -> Result<(), StoreError> {
        self.0.save_pauses(leases).await
    }

    async fn hold_after_leaving(&self) -> Result<Option<HoldAfterLeaving>, StoreError> {
        self.0.hold_after_leaving().await
    }

    async fn leave(&self, hold: &HoldAfterLeaving) -> Result<HoldAfterLeaving, StoreError> {
        self.0.leave(hold).await
    }

    async fn old_hub_gone(&self) -> Result<Option<OldHubGone>, StoreError> {
        Err(damaged())
    }

    async fn end_hold(&self, ending: &HoldEnding, now: Timestamp) -> Result<HoldEnded, StoreError> {
        self.0.end_hold(ending, now).await
    }

    async fn drop_old_hub_gone(&self, hub: &PublicKey) -> Result<(), StoreError> {
        self.0.drop_old_hub_gone(hub).await
    }
}

#[tokio::test]
async fn a_statement_that_cant_be_read_ends_nothing() {
    let leases = Arc::new(StatementUnreadable(InMemoryLeaseCache::default()));
    let clock = Arc::new(FakeClock::new(paired_at()));
    let hold = leases
        .leave(&HoldAfterLeaving::on_leaving(None, clock.now()))
        .await
        .unwrap();
    let gone = machine(Arc::new(InMemoryIdentity::default()), leases.clone(), clock);
    assert_eq!(
        gone.hold_to_end().await.err(),
        Some(OldHubGoneRefused::StatementUnreadable(damaged()))
    );
    assert_eq!(leases.hold_after_leaving().await.unwrap(), Some(hold));
}

/// The person was shown one hold, and the machine left a hub again before
/// they confirmed: the hold kept now isn't the one shown, and stays.
#[tokio::test]
async fn i1_a_hold_other_than_the_one_shown_isnt_ended() {
    let hub = Hub::new(1);
    let (identity, leases, clock) = left(&hub).await;
    let gone = machine(identity, leases.clone(), clock.clone());
    let running = running(gone.hold_to_end().await);
    clock.advance(SignedDuration::from_hours(1));
    let later = leases
        .leave(&HoldAfterLeaving::on_leaving(None, clock.now()))
        .await
        .unwrap();
    assert_eq!(
        gone.end_hold(running).await,
        Err(OldHubGoneRefused::NotKept)
    );
    assert_eq!(kept(&leases).await, (Some(later), None));
}

/// The hold ran out while the person was asked: it is no longer one to end.
#[tokio::test]
async fn a_hold_that_runs_out_while_the_person_is_asked_isnt_ended() {
    let hub = Hub::new(1);
    let (identity, leases, clock) = left(&hub).await;
    let hold = leases.hold_after_leaving().await.unwrap().unwrap();
    let gone = machine(identity, leases.clone(), clock.clone());
    let running = running(gone.hold_to_end().await);
    clock.advance(HOLD_AFTER_LEAVING);
    assert_eq!(
        gone.end_hold(running).await,
        Err(OldHubGoneRefused::RanOut { until: hold.until })
    );
    assert_eq!(kept(&leases).await, (Some(hold), None));
}

/// The race of §6 (a): a pairing that holds the attempt's lock, between
/// its `Pair` and its pin, makes the command end nothing.
#[tokio::test]
async fn i1_a_pairing_under_way_makes_the_command_end_nothing() {
    let hub = Hub::new(1);
    let (identity, leases, clock) = left(&hub).await;
    let hold = leases.hold_after_leaving().await.unwrap().unwrap();
    let pairing = identity.begin_attempt().await.unwrap();
    let gone = machine(identity.clone(), leases.clone(), clock);
    assert_eq!(
        gone.hold_to_end().await.err(),
        Some(OldHubGoneRefused::Identity(IdentityError::AttemptInFlight))
    );
    assert_eq!(kept(&leases).await, (Some(hold), None));
    drop(pairing);
}

/// The race of §6 (b): a pairing with the hub left that wrote its pin
/// before the command ran makes it refuse, as still paired with that hub.
#[tokio::test]
async fn i1_a_pairing_with_the_hub_left_that_finished_first_makes_the_command_refuse() {
    let hub = Hub::new(1);
    let (identity, leases, clock) = left(&hub).await;
    let hold = leases.hold_after_leaving().await.unwrap().unwrap();
    pair(&hub, &agent(identity.clone()), hub.token(pinned()).await)
        .await
        .unwrap();
    let gone = machine(identity, leases.clone(), clock);
    assert_eq!(
        gone.hold_to_end().await.err(),
        Some(OldHubGoneRefused::StillPaired {
            hub: hub_key(&hub).await
        })
    );
    assert_eq!(kept(&leases).await.0, Some(hold));
}

/// Key files whose pin read lets a pairing with the hub left answer that
/// hub's `Challenge` first, at the moment a command without the lock would
/// race it, and keeps how that pairing ended.
struct PairsWhilePinRead {
    identity: Arc<InMemoryIdentity>,
    pairing: AgentPairing,
    handshake: Mutex<Option<(AgentHandshake, Challenge)>>,
    answered: Mutex<Option<Result<(), AgentPairingError>>>,
}

#[async_trait::async_trait]
impl Identity for PairsWhilePinRead {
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
        let started = self
            .handshake
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some((handshake, challenge)) = started {
            let answered = self
                .pairing
                .answer_challenge(handshake, &challenge, Some(EXPORTER))
                .await
                .map(|_| ());
            *self.answered.lock().unwrap_or_else(PoisonError::into_inner) = Some(answered);
        }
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

/// The race of §6 (c): a pairing with the hub left that reaches its `Pair`
/// while the command reads the pin is refused, since the command holds
/// the attempt's lock, so the hub left is never pinned again and told it
/// is gone; the command ends the hold.
#[tokio::test]
async fn i1_a_pairing_racing_the_command_is_refused_and_pins_nothing() {
    let hub = Hub::new(1);
    let (identity, leases, clock) = left(&hub).await;
    let pairing = agent(identity.clone());
    let keys = hub.pairing.keys().await.unwrap();
    let (connect, handshake) = pairing
        .connect(hub.token(pinned()).await, agent_id(), laptop(), None)
        .await
        .unwrap();
    let (challenge, _) = hub
        .pairing
        .challenge(&keys, &connect, Some(EXPORTER))
        .unwrap();
    let racing = Arc::new(PairsWhilePinRead {
        identity: identity.clone(),
        pairing,
        handshake: Mutex::new(Some((handshake, challenge))),
        answered: Mutex::new(None),
    });
    let gone = machine(racing.clone(), leases.clone(), clock);
    let said = gone
        .end_hold(running(gone.hold_to_end().await))
        .await
        .unwrap();
    assert_eq!(said.hub, Some(hub_key(&hub).await));
    let answered = racing
        .answered
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .take();
    assert_eq!(
        answered,
        Some(Err(AgentPairingError::Identity(
            IdentityError::AttemptInFlight
        )))
    );
    assert_eq!(identity.pin().await.unwrap(), None);
    assert_eq!(kept(&leases).await, (None, Some(said)));
}

/// The command keeps the attempt's lock from its read until the hold
/// ends, and lets it go then.
#[tokio::test]
async fn i1_no_pairing_starts_while_the_person_is_asked() {
    let hub = Hub::new(1);
    let (identity, leases, clock) = left(&hub).await;
    let gone = machine(identity.clone(), leases, clock);
    let running = running(gone.hold_to_end().await);
    assert_eq!(
        identity.begin_attempt().await.err(),
        Some(IdentityError::AttemptInFlight)
    );
    gone.end_hold(running).await.unwrap();
    assert!(identity.begin_attempt().await.is_ok());
}

/// Pairing again with the hub a statement names says that hub runs: the
/// statement goes before the pin is written, so that hub is never told it
/// is gone. Pairing with another hub keeps it, so that hub learns of it
/// (D13).
#[tokio::test]
async fn pairing_with_the_hub_said_to_be_gone_drops_the_statement_alone() {
    let first = Hub::new(1);
    let (identity, leases, clock) = left(&first).await;
    let gone = machine(identity.clone(), leases.clone(), clock.clone());
    gone.end_hold(running(gone.hold_to_end().await))
        .await
        .unwrap();
    let again = machine(identity.clone(), leases.clone(), clock);
    pair(&first, &again, first.token(pinned()).await)
        .await
        .unwrap();
    assert_eq!(leases.old_hub_gone().await.unwrap(), None);

    let (identity, leases, clock) = left(&Hub::new(3)).await;
    let gone = machine(identity.clone(), leases.clone(), clock.clone());
    let said = gone
        .end_hold(running(gone.hold_to_end().await))
        .await
        .unwrap();
    let next = Hub::new(2);
    pair(
        &next,
        &machine(identity, leases.clone(), clock),
        next.token(pinned()).await,
    )
    .await
    .unwrap();
    assert_eq!(leases.old_hub_gone().await.unwrap(), Some(said));
}

/// A machine that left hub A, paired with hub B and left it too, all
/// within A's hold: the hold covers both, names neither, and runs from
/// leaving A. Ending it says so (I1, #2078).
#[tokio::test]
async fn i1_a_hold_covering_two_hubs_ends_naming_neither() {
    let first = Hub::new(1);
    let (identity, leases, clock) = left(&first).await;
    let at_first = leases.hold_after_leaving().await.unwrap().unwrap();
    let next = Hub::new(2);
    pair(&next, &agent(identity.clone()), next.token(pinned()).await)
        .await
        .unwrap();
    clock.advance(SignedDuration::from_hours(24));
    let gone = machine(identity, leases.clone(), clock.clone());
    gone.leave().await.unwrap();
    let both = HoldAfterLeaving {
        left_at: at_first.left_at,
        until: clock.now() + HOLD_AFTER_LEAVING,
        hub: None,
    };
    let running = running(gone.hold_to_end().await);
    assert_eq!(running.ending(), &HoldEnding::Kept(both));
    let said = gone.end_hold(running).await.unwrap();
    assert_eq!(said.hub, None);
    assert_eq!(said.hold_until, Some(both.until));
}

/// A hold naming no hub, and the pin of a hub paired with when it began or
/// before: that is a hub it left, and the machine didn't finish leaving.
/// One paired with after it began is a later hub (#2078).
#[tokio::test]
async fn i1_a_hold_naming_no_hub_and_the_pin_of_a_hub_it_left_is_told_to_unpair_again() {
    let hub = Hub::new(1);
    let key = hub_key(&hub).await;
    let at_pairing = paired_at();
    for (left_at, paired, refused) in [
        (at_pairing, Some(at_pairing), true),
        (
            at_pairing + SignedDuration::from_millis(1),
            Some(at_pairing),
            true,
        ),
        (at_pairing, None, true),
        (
            at_pairing - SignedDuration::from_millis(1),
            Some(at_pairing),
            false,
        ),
    ] {
        let identity = Arc::new(InMemoryIdentity::default());
        pair(&hub, &agent(identity.clone()), hub.token(pinned()).await)
            .await
            .unwrap();
        let mut pin = identity.pin().await.unwrap().unwrap();
        pin.paired_at = paired;
        identity.write_pin(&pin).await.unwrap();
        let leases = Arc::new(InMemoryLeaseCache::default());
        let hold = leases
            .leave(&HoldAfterLeaving::on_leaving(None, left_at))
            .await
            .unwrap();
        let gone = machine(identity, leases.clone(), Arc::new(FakeClock::new(left_at)));
        let found = gone.hold_to_end().await;
        if refused {
            assert_eq!(
                found.err(),
                Some(OldHubGoneRefused::StillPaired { hub: key }),
                "{left_at} {paired:?}"
            );
            assert_eq!(kept(&leases).await, (Some(hold), None));
        } else {
            assert_eq!(running(found).ending(), &HoldEnding::Kept(hold));
        }
    }
}

/// A hold that can't be read, and a pin: the pin may be of the hub left,
/// so nothing ends. `unpair` replaces the hold first (#2078).
#[tokio::test]
async fn i1_a_hold_that_cant_be_read_with_a_pin_ends_nothing() {
    let hub = Hub::new(1);
    let identity = Arc::new(InMemoryIdentity::default());
    pair(&hub, &agent(identity.clone()), hub.token(pinned()).await)
        .await
        .unwrap();
    let leases = Arc::new(InMemoryLeaseCache::default());
    let clock = Arc::new(FakeClock::new(paired_at()));
    leases
        .leave(&HoldAfterLeaving::on_leaving(None, clock.now()))
        .await
        .unwrap();
    leases.damage_hold(HoldDamage::Whole);
    let gone = machine(identity, leases.clone(), clock);
    assert_eq!(
        gone.hold_to_end().await.err(),
        Some(OldHubGoneRefused::PairedHoldUnreadable {
            hub: hub_key(&hub).await
        })
    );
    assert!(leases.hold_after_leaving().await.is_err(), "still damaged");
    assert_eq!(leases.old_hub_gone().await.unwrap(), None);
}

/// `unpair` over a hold that can't be read keeps a new one naming no hub
/// and forgets the pin, so the command can end it (#2078).
#[tokio::test]
async fn i1_leaving_over_a_hold_that_cant_be_read_is_the_way_out_of_it() {
    let hub = Hub::new(1);
    let identity = Arc::new(InMemoryIdentity::default());
    pair(&hub, &agent(identity.clone()), hub.token(pinned()).await)
        .await
        .unwrap();
    let leases = Arc::new(InMemoryLeaseCache::default());
    let clock = Arc::new(FakeClock::new(paired_at()));
    leases
        .leave(&HoldAfterLeaving::on_leaving(None, clock.now()))
        .await
        .unwrap();
    leases.damage_hold(HoldDamage::Whole);
    clock.advance(SignedDuration::from_hours(1));
    let gone = machine(identity.clone(), leases.clone(), clock.clone());
    let hold = gone.leave().await.unwrap();
    assert_eq!(hold, HoldAfterLeaving::on_leaving(None, clock.now()));
    assert_eq!(identity.pin().await.unwrap(), None);
    let running = running(gone.hold_to_end().await);
    assert_eq!(running.ending(), &HoldEnding::Kept(hold));
}

/// A drive that sees, as it is flushed, what the machine keeps: the
/// statement, and the hub it pins. It fails each flush while told to.
struct Watching {
    leases: Arc<InMemoryLeaseCache>,
    identity: Arc<InMemoryIdentity>,
    seen: Mutex<Vec<(Option<OldHubGone>, Option<PublicKey>)>>,
    fails: bool,
}

#[async_trait::async_trait]
impl DriveFlush for Watching {
    async fn flush(&self) -> Result<(), StoreError> {
        let statement = self.leases.old_hub_gone().await.unwrap();
        let pinned = self.identity.pin().await.unwrap().map(|pin| pin.hub_key);
        self.seen
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((statement, pinned));
        if self.fails {
            return Err(unavailable());
        }
        Ok(())
    }
}

/// Pairing again with the hub said to be gone flushes the statement's drop
/// to the drive before it writes the pin, so a power cut never keeps the
/// statement beside that hub's pin; a flush that fails writes no pin
/// (#2078).
#[tokio::test]
async fn i1_pairing_with_the_hub_said_to_be_gone_flushes_its_drop_before_the_pin() {
    for fails in [false, true] {
        let first = Hub::new(1);
        let (identity, leases, clock) = left(&first).await;
        let gone = machine(identity.clone(), leases.clone(), clock.clone());
        gone.end_hold(running(gone.hold_to_end().await))
            .await
            .unwrap();
        let drive = Arc::new(Watching {
            leases: leases.clone(),
            identity: identity.clone(),
            seen: Mutex::new(Vec::new()),
            fails,
        });
        let again = machine_on(identity.clone(), leases.clone(), clock, drive.clone());
        let paired = pair(&first, &again, first.token(pinned()).await).await;
        assert_eq!(
            *drive.seen.lock().unwrap_or_else(PoisonError::into_inner),
            vec![(None, None)],
            "flushed once, after the drop and before the pin"
        );
        let pinned = identity.pin().await.unwrap().map(|pin| pin.hub_key);
        if fails {
            assert!(
                matches!(paired, Err(AgentPairingError::Leases(_))),
                "{paired:?}"
            );
            assert_eq!(pinned, None, "the pin stays as it was");
        } else {
            paired.unwrap();
            assert_eq!(pinned, Some(hub_key(&first).await));
        }
    }
}

/// A cache whose step of the command, or of pairing again, fails.
struct StepFails {
    leases: InMemoryLeaseCache,
    end: bool,
    drop: bool,
}

#[async_trait::async_trait]
impl LeaseCache for StepFails {
    async fn load(&self) -> Result<HeldLeases, StoreError> {
        self.leases.load().await
    }

    async fn save(&self, leases: &HeldLeases) -> Result<(), StoreError> {
        self.leases.save(leases).await
    }

    async fn save_pauses(&self, leases: &HeldLeases) -> Result<(), StoreError> {
        self.leases.save_pauses(leases).await
    }

    async fn hold_after_leaving(&self) -> Result<Option<HoldAfterLeaving>, StoreError> {
        self.leases.hold_after_leaving().await
    }

    async fn leave(&self, hold: &HoldAfterLeaving) -> Result<HoldAfterLeaving, StoreError> {
        self.leases.leave(hold).await
    }

    async fn old_hub_gone(&self) -> Result<Option<OldHubGone>, StoreError> {
        self.leases.old_hub_gone().await
    }

    async fn end_hold(&self, ending: &HoldEnding, now: Timestamp) -> Result<HoldEnded, StoreError> {
        if self.end {
            return Err(unavailable());
        }
        self.leases.end_hold(ending, now).await
    }

    async fn drop_old_hub_gone(&self, hub: &PublicKey) -> Result<(), StoreError> {
        if self.drop {
            return Err(unavailable());
        }
        self.leases.drop_old_hub_gone(hub).await
    }
}

/// A store that fails to end the hold refuses as the store, and the hold
/// and the absence of a statement stay as they were.
#[tokio::test]
async fn i1_a_store_that_fails_to_end_the_hold_ends_nothing() {
    let leases = Arc::new(StepFails {
        leases: InMemoryLeaseCache::default(),
        end: true,
        drop: false,
    });
    let clock = Arc::new(FakeClock::new(paired_at()));
    let hold = leases
        .leave(&HoldAfterLeaving::on_leaving(None, clock.now()))
        .await
        .unwrap();
    let gone = machine(Arc::new(InMemoryIdentity::default()), leases.clone(), clock);
    let running = running(gone.hold_to_end().await);
    assert_eq!(
        gone.end_hold(running).await,
        Err(OldHubGoneRefused::Store(unavailable()))
    );
    assert_eq!(kept(&leases.leases).await, (Some(hold), None));
}

/// Pairing again with the hub said to be gone, when the statement can't
/// be dropped: the pairing fails, and no pin of that hub is written beside
/// the statement, which stays (#2078).
#[tokio::test]
async fn i1_pairing_with_the_hub_said_to_be_gone_pins_nothing_when_the_drop_fails() {
    let first = Hub::new(1);
    let identity = Arc::new(InMemoryIdentity::default());
    pair(
        &first,
        &agent(identity.clone()),
        first.token(pinned()).await,
    )
    .await
    .unwrap();
    let leases = Arc::new(StepFails {
        leases: InMemoryLeaseCache::default(),
        end: false,
        drop: true,
    });
    let clock = Arc::new(FakeClock::new(paired_at()));
    let gone = machine(identity.clone(), leases.clone(), clock);
    gone.leave().await.unwrap();
    let said = gone
        .end_hold(running(gone.hold_to_end().await))
        .await
        .unwrap();
    let paired = pair(&first, &gone, first.token(pinned()).await).await;
    assert!(
        matches!(paired, Err(AgentPairingError::Leases(_))),
        "{paired:?}"
    );
    assert_eq!(identity.pin().await.unwrap(), None, "the old pin stays");
    assert_eq!(leases.old_hub_gone().await.unwrap(), Some(said));
}
