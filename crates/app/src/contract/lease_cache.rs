//! The `LeaseCache` contract (technical design §7.3, I1): a machine's
//! leases, epoch floors and each floor's proof read back as kept, across a
//! restart, each save replacing the last whole, and the hub's verdicts on
//! the claims it didn't grant kept with the leases (decision 210), and the
//! hold after leaving a hub kept in the step that drops them, never
//! shortened (decision 213), and the person's statement that the hub left is
//! gone kept in the step that ends that hold, until the machine leaves a hub
//! again or pairs with the hub it names (#2078).

use std::fmt;
use std::sync::Arc;

use async_trait::async_trait;
use domain::fleet::{Hostname, KEY_BYTES, PublicKey, SIGNATURE_BYTES, Signature};
use domain::maintenance::{
    EpochFloor, FloorProof, HeldLease, HeldLeases, HoldAfterLeaving, HoldEnding, KeptVerdict,
    LeaseEpoch, OldHubGone, Pause, Verdict,
};
use domain::{RepositoryId, SignedDuration, Timestamp};

use crate::fakes::HoldDamage;
use crate::ports::{HoldEnded, LeaseCache};

/// Opens a cache: a new, empty one, or the one before opened again on the
/// same place.
#[async_trait]
pub trait LeaseCacheHarness: Send + Sync {
    /// A cache that holds nothing yet.
    async fn empty(&self) -> Arc<dyn LeaseCache>;
    /// The cache [`empty`](Self::empty) last gave, opened again, as after a
    /// restart of the daemon.
    async fn reopened(&self) -> Arc<dyn LeaseCache>;
    /// Damages the hold after leaving the cache [`empty`](Self::empty)
    /// last gave keeps, as `damage` says, so it can't be read whole.
    async fn damage_hold(&self, damage: HoldDamage);
}

pub async fn run(harness: &dyn LeaseCacheHarness) {
    an_empty_cache_holds_nothing(harness).await;
    i1_leases_and_floors_outlive_a_restart(harness).await;
    a_save_replaces_the_last_whole(harness).await;
    pauses_outlive_a_restart_and_a_save_of_the_leases(harness).await;
    i1_a_save_of_the_pauses_leaves_the_leases_as_kept(harness).await;
    verdicts_outlive_a_restart_with_the_leases(harness).await;
    a_save_of_the_pauses_leaves_the_verdicts_as_kept(harness).await;
    no_hold_is_kept_before_the_machine_leaves_a_hub(harness).await;
    i1_leaving_keeps_the_hold_and_drops_everything_the_hub_gave(harness).await;
    i1_the_hold_outlives_a_save_and_a_restart(harness).await;
    i1_leaving_again_never_shortens_the_hold(harness).await;
    i1_leaving_another_hub_while_held_covers_both_naming_neither(harness).await;
    leaving_once_the_hold_ran_out_keeps_the_new_one_whole(harness).await;
    leaving_over_a_hold_that_cant_be_read_keeps_a_new_one_naming_no_hub(harness).await;
    i1_leaving_over_a_hold_whose_key_cant_be_read_never_shortens_it(harness).await;
    the_old_hub_gone(harness).await;
}

/// The statement that the hub left is gone, and the hold it ends (#2078).
async fn the_old_hub_gone(harness: &dyn LeaseCacheHarness) {
    no_statement_is_kept_before_one_is_made(harness).await;
    i1_ending_the_hold_drops_it_and_keeps_the_statement_in_one_step(harness).await;
    i1_a_hold_that_names_no_hub_is_ended_too(harness).await;
    i1_only_the_hold_kept_is_ended(harness).await;
    i1_ending_a_hold_that_cant_be_read_ends_the_one_kept(harness).await;
    i1_ending_a_hold_none_keeps_changes_nothing(harness).await;
    i1_a_hold_that_ran_out_is_not_ended(harness).await;
    i1_ending_over_a_hold_that_cant_be_read(harness).await;
    the_statement_outlives_a_restart_a_save_and_a_save_of_the_pauses(harness).await;
    i1_leaving_again_drops_the_statement(harness).await;
    pairing_with_the_hub_a_statement_names_drops_it_alone(harness).await;
}

/// The value of `result`, after a failed assertion if it is an error.
fn ok<T, E: fmt::Debug>(result: Result<T, E>, what: &str) -> Option<T> {
    let error = result.as_ref().err();
    assert!(error.is_none(), "{what}: {error:?}");
    result.ok()
}

fn repository(digit: char) -> Option<RepositoryId> {
    ok(
        RepositoryId::parse(&digit.to_string().repeat(64)),
        "a repository ID",
    )
}

/// The epoch `number`; every epoch a test names is above 0.
fn epoch(number: u64) -> LeaseEpoch {
    LeaseEpoch::new(number).unwrap_or(LeaseEpoch::FIRST)
}

/// A lease on `photos` at epoch 2, a floor of it with its proof, and a
/// floor alone on `music`, to the millisecond and at the ends of each
/// number's range.
fn kept() -> Option<HeldLeases> {
    let floor = |recovery_number, generation, number| EpochFloor {
        recovery_number,
        generation,
        epoch: epoch(number),
    };
    let ends_at = ok(Timestamp::from_millisecond(1_800_000_000_123), "a time")?;
    let mut signature = [0; SIGNATURE_BYTES];
    signature[..KEY_BYTES].fill(7);
    let proof = FloorProof {
        expires_at: ok(Timestamp::from_second(1_800_604_800), "a time")?,
        signature: ok(Signature::from_bytes(signature), "a signature")?,
    };
    Some(HeldLeases::from_parts(
        [(
            repository('a')?,
            HeldLease {
                epoch: epoch(2),
                ends_at,
            },
        )],
        [
            (repository('a')?, floor(0, 1, 2)),
            (
                repository('b')?,
                floor(u32::MAX, i64::MAX as u64, i64::MAX as u64),
            ),
        ],
        [(repository('a')?, proof)],
    ))
}

async fn an_empty_cache_holds_nothing(harness: &dyn LeaseCacheHarness) {
    let cache = harness.empty().await;
    assert_eq!(
        ok(cache.load().await, "the cache reads"),
        Some(HeldLeases::default())
    );
}

async fn i1_leases_and_floors_outlive_a_restart(harness: &dyn LeaseCacheHarness) {
    let cache = harness.empty().await;
    let kept = kept();
    assert!(kept.is_some(), "the leases to keep");
    let kept = kept.unwrap_or_default();
    ok(cache.save(&kept).await, "the cache keeps");
    let reopened = harness.reopened().await;
    assert_eq!(ok(reopened.load().await, "the cache reads"), Some(kept));
}

async fn a_save_replaces_the_last_whole(harness: &dyn LeaseCacheHarness) {
    let cache = harness.empty().await;
    ok(
        cache.save(&kept().unwrap_or_default()).await,
        "the cache keeps",
    );
    let fewer = HeldLeases::from_parts(
        [],
        repository('a').map(|repository| {
            (
                repository,
                EpochFloor {
                    recovery_number: 0,
                    generation: 1,
                    epoch: epoch(3),
                },
            )
        }),
        [],
    );
    ok(cache.save(&fewer).await, "the cache keeps");
    assert_eq!(ok(cache.load().await, "the cache reads"), Some(fewer));
}

/// A pause of `photos`, told, and one of `music`, not yet, to the
/// millisecond.
fn pauses() -> Option<Vec<(RepositoryId, Pause)>> {
    let at = |ms| ok(Timestamp::from_millisecond(ms), "a time");
    Some(vec![
        (
            repository('a')?,
            Pause {
                since: at(1_800_000_000_123)?,
                alerted: true,
            },
        ),
        (
            repository('b')?,
            Pause {
                since: at(1_800_000_000_456)?,
                alerted: false,
            },
        ),
    ])
}

async fn pauses_outlive_a_restart_and_a_save_of_the_leases(harness: &dyn LeaseCacheHarness) {
    let cache = harness.empty().await;
    let kept = kept().unwrap_or_default();
    let paused = kept.clone().with_pauses(pauses().unwrap_or_default());
    ok(cache.save(&kept).await, "the cache keeps");
    ok(
        cache.save_pauses(&paused).await,
        "the cache keeps the pauses",
    );
    let reopened = harness.reopened().await;
    assert_eq!(
        ok(reopened.load().await, "the cache reads"),
        Some(paused.clone())
    );
    // Taking grants saves the leases alone: the pauses stay.
    ok(
        reopened.save(&HeldLeases::default()).await,
        "the cache keeps",
    );
    assert_eq!(
        ok(reopened.load().await, "the cache reads"),
        Some(HeldLeases::default().with_pauses(pauses().unwrap_or_default()))
    );
}

async fn i1_a_save_of_the_pauses_leaves_the_leases_as_kept(harness: &dyn LeaseCacheHarness) {
    let cache = harness.empty().await;
    let kept = kept().unwrap_or_default();
    ok(cache.save(&kept).await, "the cache keeps");
    // A watch that read no lease saves its pauses: the lease taken
    // meanwhile stays.
    let watched = HeldLeases::default().with_pauses(pauses().unwrap_or_default());
    ok(
        cache.save_pauses(&watched).await,
        "the cache keeps the pauses",
    );
    assert_eq!(
        ok(cache.load().await, "the cache reads"),
        Some(kept.clone().with_pauses(pauses().unwrap_or_default()))
    );
    ok(
        cache.save_pauses(&HeldLeases::default()).await,
        "the cache keeps the pauses",
    );
    assert_eq!(ok(cache.load().await, "the cache reads"), Some(kept));
}

/// The hub's verdicts: `photos` refused, held by a machine whose name is
/// in another script, and told; `music` refused as shared, untold; `films`
/// deferred.
fn verdicts() -> Option<Vec<(RepositoryId, KeptVerdict)>> {
    Some(vec![
        (
            repository('a')?,
            KeptVerdict {
                verdict: Verdict::Refused {
                    held_by: Some(ok(Hostname::parse("ノートパソコン"), "a hostname")?),
                },
                told: true,
                refused_at: Some(ok(Timestamp::from_second(1_800_000_000), "a time")?),
            },
        ),
        (
            repository('b')?,
            KeptVerdict {
                verdict: Verdict::Refused { held_by: None },
                told: false,
                refused_at: Some(ok(Timestamp::from_second(1_800_000_000), "a time")?),
            },
        ),
        (
            repository('c')?,
            KeptVerdict {
                verdict: Verdict::Deferred,
                told: false,
                refused_at: None,
            },
        ),
    ])
}

async fn verdicts_outlive_a_restart_with_the_leases(harness: &dyn LeaseCacheHarness) {
    let cache = harness.empty().await;
    let judged = kept()
        .unwrap_or_default()
        .with_verdicts(verdicts().unwrap_or_default());
    ok(cache.save(&judged).await, "the cache keeps");
    let reopened = harness.reopened().await;
    assert_eq!(ok(reopened.load().await, "the cache reads"), Some(judged));
    // A save of the leases replaces the verdicts whole.
    ok(
        reopened.save(&HeldLeases::default()).await,
        "the cache keeps",
    );
    assert_eq!(
        ok(reopened.load().await, "the cache reads"),
        Some(HeldLeases::default())
    );
}

async fn a_save_of_the_pauses_leaves_the_verdicts_as_kept(harness: &dyn LeaseCacheHarness) {
    let cache = harness.empty().await;
    let judged = HeldLeases::default().with_verdicts(verdicts().unwrap_or_default());
    ok(cache.save(&judged).await, "the cache keeps");
    ok(
        cache.save_pauses(&HeldLeases::default()).await,
        "the cache keeps the pauses",
    );
    assert_eq!(ok(cache.load().await, "the cache reads"), Some(judged));
}

/// The hold of a machine that left the hub whose key is all `byte` at
/// `left_at`, to the millisecond.
fn hold(byte: u8, left_at: i64) -> Option<HoldAfterLeaving> {
    let hub = ok(PublicKey::from_bytes([byte; KEY_BYTES]), "a key")?;
    let left_at = ok(Timestamp::from_millisecond(left_at), "a time")?;
    Some(HoldAfterLeaving {
        left_at,
        until: ok(
            left_at.checked_add(SignedDuration::from_hours(7 * 24 + 1)),
            "a time",
        )?,
        hub: Some(hub),
    })
}

async fn no_hold_is_kept_before_the_machine_leaves_a_hub(harness: &dyn LeaseCacheHarness) {
    let cache = harness.empty().await;
    assert_eq!(
        ok(cache.hold_after_leaving().await, "the cache reads"),
        Some(None)
    );
}

async fn i1_leaving_keeps_the_hold_and_drops_everything_the_hub_gave(
    harness: &dyn LeaseCacheHarness,
) {
    let cache = harness.empty().await;
    let everything = kept()
        .unwrap_or_default()
        .with_pauses(pauses().unwrap_or_default())
        .with_verdicts(verdicts().unwrap_or_default());
    ok(cache.save(&everything).await, "the cache keeps");
    ok(
        cache.save_pauses(&everything).await,
        "the cache keeps the pauses",
    );
    let Some(left) = hold(0x11, 1_800_000_000_123) else {
        return;
    };
    assert_eq!(ok(cache.leave(&left).await, "the cache leaves"), Some(left));
    assert_eq!(
        ok(cache.load().await, "the cache reads"),
        Some(HeldLeases::default())
    );
    assert_eq!(
        ok(cache.hold_after_leaving().await, "the cache reads"),
        Some(Some(left))
    );
    // A hold kept with no hub, its pin unreadable, reads back as one.
    let unnamed = HoldAfterLeaving { hub: None, ..left };
    let later = HoldAfterLeaving {
        until: left.until + SignedDuration::from_millis(1),
        ..unnamed
    };
    assert_eq!(
        ok(cache.leave(&later).await, "the cache leaves"),
        Some(later)
    );
    assert_eq!(
        ok(cache.hold_after_leaving().await, "the cache reads"),
        Some(Some(later))
    );
}

async fn i1_the_hold_outlives_a_save_and_a_restart(harness: &dyn LeaseCacheHarness) {
    let cache = harness.empty().await;
    let Some(left) = hold(0x11, 1_800_000_000_123) else {
        return;
    };
    ok(cache.leave(&left).await, "the cache leaves");
    // Pairing with the next hub saves its leases, and a watch its pauses.
    let next = kept()
        .unwrap_or_default()
        .with_pauses(pauses().unwrap_or_default());
    ok(cache.save(&next).await, "the cache keeps");
    ok(cache.save_pauses(&next).await, "the cache keeps the pauses");
    let reopened = harness.reopened().await;
    assert_eq!(
        ok(reopened.hold_after_leaving().await, "the cache reads"),
        Some(Some(left))
    );
    assert_eq!(ok(reopened.load().await, "the cache reads"), Some(next));
}

async fn i1_leaving_again_never_shortens_the_hold(harness: &dyn LeaseCacheHarness) {
    let cache = harness.empty().await;
    let (Some(first), Some(earlier), Some(later)) = (
        hold(0x11, 1_800_000_000_123),
        hold(0x22, 1_799_000_000_000),
        hold(0x33, 1_800_300_000_000),
    ) else {
        return;
    };
    ok(cache.leave(&first).await, "the cache leaves");
    // A clock set back since: the hold kept ends later, and keeps its end.
    // It now covers two hubs, so it names neither, from the earlier leave.
    ok(
        cache.save(&kept().unwrap_or_default()).await,
        "the cache keeps",
    );
    let both = HoldAfterLeaving {
        left_at: earlier.left_at,
        until: first.until,
        hub: None,
    };
    assert_eq!(
        ok(cache.leave(&earlier).await, "the cache leaves"),
        Some(both)
    );
    assert_eq!(
        ok(cache.hold_after_leaving().await, "the cache reads"),
        Some(Some(both))
    );
    assert_eq!(
        ok(cache.load().await, "the cache reads"),
        Some(HeldLeases::default()),
        "the leases go all the same"
    );
    let all = HoldAfterLeaving {
        until: later.until,
        ..both
    };
    assert_eq!(ok(cache.leave(&later).await, "the cache leaves"), Some(all));
    assert_eq!(
        ok(cache.hold_after_leaving().await, "the cache reads"),
        Some(Some(all))
    );
}

/// Leaving hub B while the hold after leaving hub A still runs: the hold
/// covers both, so ending it vouches for both. It names neither, and runs
/// from leaving A to B's end (#2078).
async fn i1_leaving_another_hub_while_held_covers_both_naming_neither(
    harness: &dyn LeaseCacheHarness,
) {
    let cache = harness.empty().await;
    let (Some(a), Some(b)) = (hold(0x11, 1_800_000_000_123), hold(0x22, 1_800_086_400_123)) else {
        return;
    };
    ok(cache.leave(&a).await, "the cache leaves");
    let both = HoldAfterLeaving {
        left_at: a.left_at,
        until: b.until,
        hub: None,
    };
    assert_eq!(ok(cache.leave(&b).await, "the cache leaves"), Some(both));
    assert_eq!(
        ok(
            harness.reopened().await.hold_after_leaving().await,
            "the cache reads"
        ),
        Some(Some(both))
    );
    // The same hub left again keeps its name.
    let cache = harness.empty().await;
    let Some(again) = hold(0x11, 1_800_086_400_123) else {
        return;
    };
    ok(cache.leave(&a).await, "the cache leaves");
    assert_eq!(
        ok(cache.leave(&again).await, "the cache leaves"),
        Some(HoldAfterLeaving {
            left_at: a.left_at,
            ..again
        })
    );
}

/// A hold that ran out covers nothing: the next leave's hold replaces it
/// whole, naming its own hub.
async fn leaving_once_the_hold_ran_out_keeps_the_new_one_whole(harness: &dyn LeaseCacheHarness) {
    let cache = harness.empty().await;
    let Some(a) = hold(0x11, 1_800_000_000_123) else {
        return;
    };
    let Some(b) = hold(0x22, a.until.as_millisecond()) else {
        return;
    };
    ok(cache.leave(&a).await, "the cache leaves");
    assert_eq!(ok(cache.leave(&b).await, "the cache leaves"), Some(b));
    assert_eq!(
        ok(cache.hold_after_leaving().await, "the cache reads"),
        Some(Some(b))
    );
}

/// Leaving is the way out of a hold that can't be read: a new hold
/// replaces it, naming no hub, from now (#2078).
async fn leaving_over_a_hold_that_cant_be_read_keeps_a_new_one_naming_no_hub(
    harness: &dyn LeaseCacheHarness,
) {
    let cache = harness.empty().await;
    let (Some(a), Some(b)) = (hold(0x11, 1_800_000_000_123), hold(0x22, 1_800_000_060_123)) else {
        return;
    };
    ok(cache.leave(&a).await, "the cache leaves");
    harness.damage_hold(HoldDamage::Whole).await;
    assert!(
        cache.hold_after_leaving().await.is_err(),
        "the damaged hold reads as an error"
    );
    let fresh = HoldAfterLeaving { hub: None, ..b };
    assert_eq!(ok(cache.leave(&b).await, "the cache leaves"), Some(fresh));
    assert_eq!(
        ok(cache.hold_after_leaving().await, "the cache reads"),
        Some(Some(fresh))
    );
}

/// Leaving over a hold whose key can't be read, on a clock set back an
/// hour: the hold keeps its end, from the earlier start, naming no hub
/// (I1, #2078).
async fn i1_leaving_over_a_hold_whose_key_cant_be_read_never_shortens_it(
    harness: &dyn LeaseCacheHarness,
) {
    let cache = harness.empty().await;
    let (Some(a), Some(b)) = (hold(0x11, 1_800_000_000_123), hold(0x22, 1_799_996_400_123)) else {
        return;
    };
    ok(cache.leave(&a).await, "the cache leaves");
    harness.damage_hold(HoldDamage::Key).await;
    assert!(
        cache.hold_after_leaving().await.is_err(),
        "the damaged hold reads as an error"
    );
    let kept = HoldAfterLeaving {
        left_at: b.left_at,
        until: a.until,
        hub: None,
    };
    assert_eq!(ok(cache.leave(&b).await, "the cache leaves"), Some(kept));
    assert_eq!(
        ok(cache.hold_after_leaving().await, "the cache reads"),
        Some(Some(kept))
    );
}

/// One minute after `hold` began, as its person says the hub is gone.
fn stated_at(hold: &HoldAfterLeaving) -> Option<Timestamp> {
    ok(
        hold.left_at.checked_add(SignedDuration::from_mins(1)),
        "a time",
    )
}

/// What the cache keeps of the hold after leaving and the statement.
async fn left_and_said(
    cache: &dyn LeaseCache,
) -> Option<(Option<HoldAfterLeaving>, Option<OldHubGone>)> {
    Some((
        ok(cache.hold_after_leaving().await, "the hold reads")?,
        ok(cache.old_hub_gone().await, "the statement reads")?,
    ))
}

async fn no_statement_is_kept_before_one_is_made(harness: &dyn LeaseCacheHarness) {
    let cache = harness.empty().await;
    assert_eq!(
        ok(cache.old_hub_gone().await, "the cache reads"),
        Some(None)
    );
}

async fn i1_ending_the_hold_drops_it_and_keeps_the_statement_in_one_step(
    harness: &dyn LeaseCacheHarness,
) {
    let cache = harness.empty().await;
    let Some(left) = hold(0x11, 1_800_000_000_123) else {
        return;
    };
    let Some(now) = stated_at(&left) else {
        return;
    };
    ok(cache.leave(&left).await, "the cache leaves");
    let said = OldHubGone {
        hub: left.hub,
        stated_at: now,
        hold_until: Some(left.until),
    };
    assert_eq!(
        ok(
            cache.end_hold(&HoldEnding::Kept(left), now).await,
            "the cache ends the hold"
        ),
        Some(HoldEnded::Ended(said))
    );
    assert_eq!(
        left_and_said(cache.as_ref()).await,
        Some((None, Some(said)))
    );
}

/// A hold kept with its pin unreadable names no hub, and is ended all the
/// same: the match on the hub is NULL-safe.
async fn i1_a_hold_that_names_no_hub_is_ended_too(harness: &dyn LeaseCacheHarness) {
    let cache = harness.empty().await;
    let Some(left) = hold(0x11, 1_800_000_000_123) else {
        return;
    };
    let unnamed = HoldAfterLeaving { hub: None, ..left };
    let Some(now) = stated_at(&unnamed) else {
        return;
    };
    ok(cache.leave(&unnamed).await, "the cache leaves");
    let said = OldHubGone {
        hub: None,
        stated_at: now,
        hold_until: Some(unnamed.until),
    };
    assert_eq!(
        ok(
            cache.end_hold(&HoldEnding::Kept(unnamed), now).await,
            "the cache ends the hold"
        ),
        Some(HoldEnded::Ended(said))
    );
    assert_eq!(
        left_and_said(cache.as_ref()).await,
        Some((None, Some(said)))
    );
}

/// A hold other than the one kept, by when it began, when it ends or the
/// hub it names, named or not, ends nothing: the person was shown another.
async fn i1_only_the_hold_kept_is_ended(harness: &dyn LeaseCacheHarness) {
    let (Some(named), Some(other)) = (hold(0x11, 1_800_000_000_123), hold(0x22, 1_800_000_000_123))
    else {
        return;
    };
    let unnamed = HoldAfterLeaving { hub: None, ..named };
    let Some(now) = stated_at(&named) else {
        return;
    };
    let one_ms = SignedDuration::from_millis(1);
    let pairs = [
        (
            "when it began",
            named,
            HoldAfterLeaving {
                left_at: named.left_at + one_ms,
                ..named
            },
        ),
        (
            "when it ends",
            named,
            HoldAfterLeaving {
                until: named.until + one_ms,
                ..named
            },
        ),
        ("another hub", named, other),
        ("no hub for a named one", named, unnamed),
        ("a hub for an unnamed one", unnamed, named),
    ];
    for (what, kept, shown) in pairs {
        let cache = harness.empty().await;
        ok(cache.leave(&kept).await, "the cache leaves");
        assert_eq!(
            ok(
                cache.end_hold(&HoldEnding::Kept(shown), now).await,
                "the cache answers"
            ),
            Some(HoldEnded::NotKept),
            "{what}"
        );
        assert_eq!(
            left_and_said(cache.as_ref()).await,
            Some((Some(kept), None)),
            "{what}: nothing changed"
        );
    }
}

/// A hold whose row can't be read is ended whatever it is; here, where it
/// reads, the one kept goes, and the statement names no hub and no end.
async fn i1_ending_a_hold_that_cant_be_read_ends_the_one_kept(harness: &dyn LeaseCacheHarness) {
    let cache = harness.empty().await;
    let Some(left) = hold(0x11, 1_800_000_000_123) else {
        return;
    };
    let Some(now) = stated_at(&left) else {
        return;
    };
    ok(cache.leave(&left).await, "the cache leaves");
    let said = OldHubGone {
        hub: None,
        stated_at: now,
        hold_until: None,
    };
    assert_eq!(
        ok(
            cache.end_hold(&HoldEnding::Unreadable, now).await,
            "the cache ends the hold"
        ),
        Some(HoldEnded::Ended(said))
    );
    assert_eq!(
        left_and_said(cache.as_ref()).await,
        Some((None, Some(said)))
    );
}

async fn i1_ending_a_hold_none_keeps_changes_nothing(harness: &dyn LeaseCacheHarness) {
    let Some(left) = hold(0x11, 1_800_000_000_123) else {
        return;
    };
    let Some(now) = stated_at(&left) else {
        return;
    };
    for ending in [HoldEnding::Kept(left), HoldEnding::Unreadable] {
        let cache = harness.empty().await;
        assert_eq!(
            ok(cache.end_hold(&ending, now).await, "the cache answers"),
            Some(HoldEnded::NotKept),
            "{ending:?}"
        );
        assert_eq!(
            left_and_said(cache.as_ref()).await,
            Some((None, None)),
            "{ending:?}"
        );
    }
}

/// A hold that ran out has nothing left to end: the cache ends nothing
/// and keeps no statement, at its end exactly or after (#2078).
async fn i1_a_hold_that_ran_out_is_not_ended(harness: &dyn LeaseCacheHarness) {
    let Some(left) = hold(0x11, 1_800_000_000_123) else {
        return;
    };
    for now in [left.until, left.until + SignedDuration::from_hours(1)] {
        let cache = harness.empty().await;
        ok(cache.leave(&left).await, "the cache leaves");
        assert_eq!(
            ok(
                cache.end_hold(&HoldEnding::Kept(left), now).await,
                "the cache answers"
            ),
            Some(HoldEnded::NotKept),
            "{now}"
        );
        assert_eq!(
            left_and_said(cache.as_ref()).await,
            Some((Some(left), None)),
            "{now}"
        );
    }
}

/// Over a hold that can't be read, the hold read before it was damaged
/// ends nothing, and the damage stays; ending it as unreadable ends it,
/// naming no hub and no end (#2078).
async fn i1_ending_over_a_hold_that_cant_be_read(harness: &dyn LeaseCacheHarness) {
    let cache = harness.empty().await;
    let Some(left) = hold(0x11, 1_800_000_000_123) else {
        return;
    };
    let Some(now) = stated_at(&left) else {
        return;
    };
    ok(cache.leave(&left).await, "the cache leaves");
    harness.damage_hold(HoldDamage::Whole).await;
    assert_eq!(
        ok(
            cache.end_hold(&HoldEnding::Kept(left), now).await,
            "the cache answers"
        ),
        Some(HoldEnded::NotKept)
    );
    assert!(
        cache.hold_after_leaving().await.is_err(),
        "the damaged hold still reads as an error"
    );
    assert_eq!(
        ok(cache.old_hub_gone().await, "the statement reads"),
        Some(None)
    );
    let said = OldHubGone {
        hub: None,
        stated_at: now,
        hold_until: None,
    };
    assert_eq!(
        ok(
            cache.end_hold(&HoldEnding::Unreadable, now).await,
            "the cache ends the hold"
        ),
        Some(HoldEnded::Ended(said))
    );
    assert_eq!(
        left_and_said(cache.as_ref()).await,
        Some((None, Some(said)))
    );
}

/// Pairing with the next hub saves its leases and pauses: the statement
/// stays, so that hub learns of it.
async fn the_statement_outlives_a_restart_a_save_and_a_save_of_the_pauses(
    harness: &dyn LeaseCacheHarness,
) {
    let cache = harness.empty().await;
    let Some(left) = hold(0x11, 1_800_000_000_123) else {
        return;
    };
    let Some(now) = stated_at(&left) else {
        return;
    };
    ok(cache.leave(&left).await, "the cache leaves");
    let ended = ok(
        cache.end_hold(&HoldEnding::Kept(left), now).await,
        "the cache ends the hold",
    );
    let next = kept()
        .unwrap_or_default()
        .with_pauses(pauses().unwrap_or_default());
    ok(cache.save(&next).await, "the cache keeps");
    ok(cache.save_pauses(&next).await, "the cache keeps the pauses");
    let reopened = harness.reopened().await;
    let said = ok(reopened.old_hub_gone().await, "the statement reads");
    assert_eq!(said.flatten().map(HoldEnded::Ended), ended);
    assert!(said.flatten().is_some(), "a statement is kept");
}

async fn i1_leaving_again_drops_the_statement(harness: &dyn LeaseCacheHarness) {
    let cache = harness.empty().await;
    let (Some(first), Some(again)) = (hold(0x11, 1_800_000_000_123), hold(0x22, 1_800_300_000_000))
    else {
        return;
    };
    let Some(now) = stated_at(&first) else {
        return;
    };
    ok(cache.leave(&first).await, "the cache leaves");
    ok(
        cache.end_hold(&HoldEnding::Kept(first), now).await,
        "the cache ends the hold",
    );
    assert_eq!(
        ok(cache.leave(&again).await, "the cache leaves"),
        Some(again)
    );
    assert_eq!(
        left_and_said(cache.as_ref()).await,
        Some((Some(again), None))
    );
}

/// The statement is dropped only when it names the hub the machine pairs
/// with again: one naming another hub, or none, stays.
async fn pairing_with_the_hub_a_statement_names_drops_it_alone(harness: &dyn LeaseCacheHarness) {
    let (Some(named), Some(other)) = (hold(0x11, 1_800_000_000_123), hold(0x22, 1_800_000_000_123))
    else {
        return;
    };
    let Some(now) = stated_at(&named) else {
        return;
    };
    let (Some(a), Some(b)) = (named.hub, other.hub) else {
        return;
    };
    let unnamed = HoldAfterLeaving { hub: None, ..named };
    for (what, left, pairs_with, dropped) in [
        ("the hub it names", named, a, true),
        ("another hub", named, b, false),
        ("a statement naming no hub", unnamed, a, false),
    ] {
        let cache = harness.empty().await;
        ok(cache.leave(&left).await, "the cache leaves");
        let ended = ok(
            cache.end_hold(&HoldEnding::Kept(left), now).await,
            "the cache ends the hold",
        );
        ok(
            cache.drop_old_hub_gone(&pairs_with).await,
            "the cache drops the statement",
        );
        let said = ok(cache.old_hub_gone().await, "the statement reads").flatten();
        if dropped {
            assert_eq!(said, None, "{what}");
        } else {
            assert_eq!(said.map(HoldEnded::Ended), ended, "{what}");
            assert!(said.is_some(), "{what}: kept");
        }
    }
}
