//! Steps for the untagged scenarios of `features/fleet/old_hub_gone.feature`:
//! the person says, at the machine's terminal, that the hub it left is
//! gone, which ends the hold after leaving and keeps their statement
//! (§7.3, I1; §16, decision 213; #2078).

use app::pairing::{HoldToEnd, OldHubGoneRefused};
use app::ports::{Clock as _, Identity as _, LeaseCache as _};
use cucumber::{given, then, when};
use domain::maintenance::{
    HOLD_AFTER_LEAVING, HoldAfterLeaving, HoldEnding, LeaseEpoch, NoLease, OldHubGone,
};
use domain::{SignedDuration, Timestamp};

use super::leaving::{left_asking, other_grants, paired_asking, repository};
use super::{Agent, PairingWorld};

/// How the person's saying that the hub the agent left is gone ended.
#[derive(Debug)]
pub(super) enum Said {
    /// The hold ended, and this statement is kept.
    Ended(OldHubGone),
    /// The machine never left a hub.
    NotHeld,
    /// The hold ran out at this time.
    RanOut(Timestamp),
    /// The person said so already, in this statement.
    Already(OldHubGone),
    /// Nothing changed, for this reason.
    Refused(OldHubGoneRefused),
}

impl PairingWorld {
    /// What the first agent keeps of the person's statement.
    async fn statement(&self) -> Option<OldHubGone> {
        self.first().leases.old_hub_gone().await.unwrap()
    }

    fn said_gone(&self) -> &Said {
        self.said_gone
            .as_ref()
            .expect("the person said the hub is gone")
    }
}

/// The person says, and confirms, that the hub the first agent left is
/// gone, as `ladderback old-hub-gone --yes` does.
async fn says_gone(world: &mut PairingWorld) {
    let pairing = world.first().pairing();
    let said = match pairing.hold_to_end().await {
        Ok(HoldToEnd::Running(running)) => match pairing.end_hold(running).await {
            Ok(said) => Said::Ended(said),
            Err(refused) => Said::Refused(refused),
        },
        Ok(HoldToEnd::NotHeld) => Said::NotHeld,
        Ok(HoldToEnd::RanOut { until }) => Said::RanOut(until),
        Ok(HoldToEnd::Already(said)) => Said::Already(said),
        Err(refused) => Said::Refused(refused),
    };
    world.said_gone = Some(said);
}

#[when("the person says the hub the agent left is gone")]
async fn person_says_gone(agent: &mut Agent) {
    says_gone(&mut agent.pairing).await;
}

#[given(
    expr = "an agent whose hub pin couldn't be read when it left its hub, and asks to maintain {string}"
)]
async fn left_unnamed(agent: &mut Agent, alias: String) {
    paired_asking(agent, "laptop".to_owned(), alias).await;
    let world = &mut agent.pairing;
    let first = world.first().clone();
    // What `unpair` keeps when it can't read the pin: a hold naming no hub.
    let hold = first
        .leases
        .leave(&HoldAfterLeaving::on_leaving(None, first.clock.now()))
        .await
        .unwrap();
    first.identity.forget_pin().await.unwrap();
    world.left = Some(Ok(hold));
}

#[given(
    expr = "an agent paired under the hostname {string} that kept its hold but couldn't forget its pin"
)]
async fn held_still_paired(agent: &mut Agent, hostname: String) {
    super::paired_under(agent, hostname, String::new()).await;
    let world = &mut agent.pairing;
    let first = world.first().clone();
    let hub = first.identity.pin().await.unwrap().map(|pin| pin.hub_key);
    assert!(hub.is_some(), "the agent pins its hub");
    let hold = first
        .leases
        .leave(&HoldAfterLeaving::on_leaving(hub, first.clock.now()))
        .await
        .unwrap();
    world.left = Some(Ok(hold));
}

#[given(
    expr = "an agent that left its hub, whose hold can't be read, and asks to maintain {string}"
)]
async fn left_unreadable(agent: &mut Agent, alias: String) {
    left_asking(agent, alias).await;
    agent
        .pairing
        .first()
        .leases
        .damage_hold(app::fakes::HoldDamage::Whole);
}

#[given("an agent that left its hub, and its person said that hub is gone")]
async fn left_and_said(agent: &mut Agent) {
    left_asking(agent, "photos".to_owned()).await;
    says_gone(&mut agent.pairing).await;
    assert!(
        matches!(agent.pairing.said_gone(), Said::Ended(_)),
        "{:?}",
        agent.pairing.said_gone
    );
}

#[given("an agent that left its hub, and its person said that hub is gone 2 hours ago")]
async fn left_and_said_earlier(agent: &mut Agent) {
    left_and_said(agent).await;
    agent
        .pairing
        .first()
        .clock
        .advance(SignedDuration::from_hours(2));
}

#[given(expr = "the other hub granted the agent a lease on {string}")]
async fn other_granted(agent: &mut Agent, alias: String) {
    other_grants(agent, alias).await;
}

#[when("the agent pairs with its first hub's token again")]
async fn pairs_with_first_again(agent: &mut Agent) {
    let world = &mut agent.pairing;
    world.token = Some(world.hub().token().await);
    let first = world.first().clone();
    world.outcome = world.pair(&first, None, false).await;
}

/// The statement the person's saying kept, as the agent keeps it: made
/// now, ending the hold the agent left with.
async fn kept_now(world: &PairingWorld) -> OldHubGone {
    let Said::Ended(said) = world.said_gone() else {
        panic!("the hold ended: {:?}", world.said_gone);
    };
    let kept = world.statement().await;
    assert_eq!(kept, Some(*said));
    assert_eq!(said.stated_at, world.first().clock.now());
    *said
}

#[then(
    "the agent keeps that its person said so now, naming the hub it left and the end of the hold, 7 days and an hour after it left"
)]
async fn keeps_named(agent: &mut Agent) {
    let world = &agent.pairing;
    let said = kept_now(world).await;
    let hold = world.hold();
    assert_eq!(said.hub, Some(*world.hub().keys.key()));
    assert_eq!(said.hold_until, Some(hold.until));
    assert_eq!(
        hold.left_at.checked_add(HOLD_AFTER_LEAVING).ok(),
        Some(hold.until)
    );
}

#[then(
    "the agent keeps that its person said so now, naming no hub, and the end of the hold, 7 days and an hour after it left"
)]
async fn keeps_unnamed(agent: &mut Agent) {
    let world = &agent.pairing;
    let said = kept_now(world).await;
    let hold = world.hold();
    assert_eq!(said.hub, None);
    assert_eq!(said.hold_until, Some(hold.until));
    assert_eq!(
        hold.left_at.checked_add(HOLD_AFTER_LEAVING).ok(),
        Some(hold.until)
    );
}

#[then("the agent keeps that its person said so now, naming no hub and no end")]
async fn keeps_nothing_named(agent: &mut Agent) {
    let said = kept_now(&agent.pairing).await;
    assert_eq!(said.hub, None);
    assert_eq!(said.hold_until, None);
}

#[then(expr = "the agent maintains {string} under the other hub's lease")]
async fn maintains_under_other(agent: &mut Agent, _alias: String) {
    let world = &agent.pairing;
    assert!(
        matches!(world.said_gone(), Said::Ended(_)),
        "{:?}",
        world.said_gone
    );
    let (leases, _) = world.first_leases();
    assert_eq!(
        leases.permits(Some(&repository())).await,
        Ok(Some(LeaseEpoch::FIRST))
    );
}

#[then("the agent is told it holds nothing after leaving, and keeps no statement")]
async fn told_not_held(agent: &mut Agent) {
    let world = &agent.pairing;
    assert!(
        matches!(world.said_gone(), Said::NotHeld),
        "{:?}",
        world.said_gone
    );
    assert_eq!(world.statement().await, None);
}

#[then("the agent is told its hold ran out, and keeps no statement")]
async fn told_ran_out(agent: &mut Agent) {
    let world = &agent.pairing;
    let until = world.hold().until;
    assert!(
        matches!(world.said_gone(), Said::RanOut(ran_out) if *ran_out == until),
        "{:?}",
        world.said_gone
    );
    assert_eq!(world.statement().await, None);
}

#[then("the agent is told it was said 2 hours ago, and keeps that statement")]
async fn told_already(agent: &mut Agent) {
    let world = &agent.pairing;
    let Said::Already(said) = world.said_gone() else {
        panic!("said already: {:?}", world.said_gone);
    };
    let two_hours_ago = world
        .first()
        .clock
        .now()
        .checked_sub(SignedDuration::from_hours(2))
        .unwrap();
    assert_eq!(said.stated_at, two_hours_ago);
    assert_eq!(world.statement().await, Some(*said));
}

#[then("the agent is told to run unpair again, and is still held after leaving")]
async fn told_unpair_again(agent: &mut Agent) {
    let world = &agent.pairing;
    let hub = *world.hub().keys.key();
    assert!(
        matches!(
            world.said_gone(),
            Said::Refused(OldHubGoneRefused::StillPaired { hub: named }) if *named == hub
        ),
        "{:?}",
        world.said_gone
    );
    let hold = world.hold();
    assert_eq!(
        world.first().leases.hold_after_leaving().await.unwrap(),
        Some(hold)
    );
    let (leases, _) = world.first_leases();
    assert_eq!(
        leases.permits(Some(&repository())).await,
        Err(NoLease::HeldAfterLeaving { until: hold.until })
    );
    assert_eq!(world.statement().await, None);
}

#[then("the agent keeps no statement")]
async fn keeps_no_statement(agent: &mut Agent) {
    assert_eq!(agent.pairing.statement().await, None);
}

/// The hub learns of a statement only from the machine that keeps it: the
/// agent pinned its first hub again with none kept, so it has none to tell.
#[then("the agent's first hub is never told it was said to be gone")]
async fn first_never_told(agent: &mut Agent) {
    let world = &agent.pairing;
    assert!(matches!(world.outcome, Some(Ok(_))), "{:?}", world.outcome);
    let pin = world.first().identity.pin().await.unwrap().expect("a pin");
    assert_eq!(pin.hub_key, *world.hub().keys.key());
    assert_eq!(world.statement().await, None);
}

#[given("a day passes on the agent's clock")]
fn a_day_passes(agent: &mut Agent) {
    agent
        .pairing
        .first()
        .clock
        .advance(SignedDuration::from_hours(24));
}

/// The hold covers both hubs: it names neither, so the person is asked
/// about every hub left since it began, as the agent left its first hub,
/// and it runs to the later end (#2078).
#[then("the person is asked about every hub the agent left since it left its first hub, a day ago")]
async fn asked_about_every_hub(agent: &mut Agent) {
    let world = &agent.pairing;
    let first = world.first();
    let now = first.clock.now();
    let found = first.pairing().hold_to_end().await;
    let Ok(HoldToEnd::Running(running)) = found else {
        panic!("a running hold: {found:?}");
    };
    assert_eq!(
        running.ending(),
        &HoldEnding::Kept(HoldAfterLeaving {
            left_at: now - SignedDuration::from_hours(24),
            until: now + HOLD_AFTER_LEAVING,
            hub: None,
        })
    );
}
