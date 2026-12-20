//! Steps for the scenarios of `features/fleet/pairing.feature` in which a
//! prune deletes (I1; §7.3; #2214): this machine's prune runs as
//! `prune_guard.feature`'s does, marking its deletion on the machine's
//! guard, and the machine pairs while it deletes, after it ended, or after
//! a daemon that stopped mid-deletion starts again. A pairing under way
//! keeps its attempt on the same guard, and the prune meets it (#2215).

use std::sync::Arc;

use app::fakes::InMemoryDeletionGuard;
use app::pairing::{AgentHandshake, AgentPairingError};
use app::ports::{Clock as _, DeletionGuard};
use cucumber::{given, then, when};
use domain::fleet::DeletionMarker;
use domain::{OperationId, RepositoryAlias, SignedDuration, Uuid};
use futures::channel::oneshot;
use futures::future::{self, Either};

use super::{Agent, EXPORTER, Machine};
use crate::prune_guard_steps::{WhileDeleting, run_prune};

/// The operation the prune scenarios run, and the repository they prune.
fn prune_operation() -> OperationId {
    OperationId::from_uuid(Uuid::from_u128(0xcc))
}

fn pruned() -> RepositoryAlias {
    RepositoryAlias::parse("demo").expect("an alias")
}

/// The machine that pairs, keeping its prunes' markers on `guard`.
fn machine(guard: &Arc<InMemoryDeletionGuard>) -> Machine {
    let mut machine = Machine::new(1, "laptop");
    machine.guard = Some(Arc::clone(guard) as Arc<dyn DeletionGuard>);
    machine
}

/// The guard this machine's prunes and pairings share, kept on the prune
/// world so a later step finds the same one.
fn guard(agent: &mut Agent) -> Arc<InMemoryDeletionGuard> {
    let guard = Arc::new(InMemoryDeletionGuard::default());
    // The prune's worker takes its hold before it asks to delete, and
    // keeps it until it exits.
    guard.hold(prune_operation());
    agent.prune_guard.guard = Some(Arc::clone(&guard));
    guard
}

fn kept_guard(agent: &Agent) -> Arc<InMemoryDeletionGuard> {
    Arc::clone(
        agent
            .prune_guard
            .guard
            .as_ref()
            .expect("a Given set up the guard"),
    )
}

#[when("this machine pairs with the token while a prune of the repository deletes")]
async fn pairs_while_deleting(agent: &mut Agent) {
    let guard = guard(agent);
    let (deleting, deletes) = oneshot::channel();
    let (end, ends) = oneshot::channel();
    agent.prune_guard.while_deleting = Some(WhileDeleting { deleting, ends });
    let machine = machine(&guard);
    let (prune_world, pairing_world) = (&mut agent.prune_guard, &mut agent.pairing);
    let pairs = async {
        let started = deletes.await.is_ok();
        assert!(started, "the prune deletes");
        let outcome = pairing_world.pair(&machine, None, false).await;
        let _ = end.send(());
        outcome
    };
    let ((), outcome) = futures::join!(run_prune(prune_world), pairs);
    pairing_world.outcome = outcome;
    pairing_world.first = Some(machine);
}

#[given("this machine pruned the repository")]
async fn pruned_before(agent: &mut Agent) {
    guard(agent);
    run_prune(&mut agent.prune_guard).await;
}

#[given("this machine's daemon stopped while a prune of the repository was deleting")]
async fn stopped_mid_deletion(agent: &mut Agent) {
    guard(agent);
    let (deleting, deletes) = oneshot::channel();
    // The deletion never ends: the run's future is dropped as it deletes.
    let (_end, ends) = oneshot::channel::<()>();
    agent.prune_guard.while_deleting = Some(WhileDeleting { deleting, ends });
    let run = Box::pin(run_prune(&mut agent.prune_guard));
    match future::select(run, deletes).await {
        Either::Right((started, _dropped)) => assert!(started.is_ok(), "the prune deletes"),
        Either::Left(((), _)) => panic!("the prune ended before it deleted"),
    }
}

#[given("the prune's worker has ended since")]
fn worker_ended_since(agent: &mut Agent) {
    kept_guard(agent).release(prune_operation());
}

#[when("the prune's worker ends")]
fn worker_ends(agent: &mut Agent) {
    kept_guard(agent).release(prune_operation());
}

#[when("this machine's daemon starts again")]
async fn daemon_starts(agent: &mut Agent) {
    let guard = kept_guard(agent);
    app::maintenance::sweep_deletions(guard.as_ref()).await;
}

#[when("this machine pairs with the token")]
async fn machine_pairs(agent: &mut Agent) {
    let machine = machine(&kept_guard(agent));
    let world = &mut agent.pairing;
    world.pair_and_keep(&machine).await;
    world.first = Some(machine);
}

#[then("the pairing waits for the prune that is deleting, naming its repository and operation")]
fn refused_while_deleting(agent: &mut Agent) {
    match agent.pairing.outcome.as_ref() {
        Some(Err(AgentPairingError::MaintenanceDeleting {
            operation,
            repository,
        })) => {
            assert_eq!(*operation, prune_operation());
            assert_eq!(*repository, pruned());
        }
        other => panic!("the pairing wasn't refused for the prune: {other:?}"),
    }
}

#[then("the prune's marker is kept")]
fn marker_kept(agent: &mut Agent) {
    let kept: Vec<OperationId> = kept_guard(agent)
        .kept()
        .iter()
        .map(|marker| marker.operation)
        .collect();
    assert_eq!(kept, [prune_operation()]);
}

#[then("the prune's marker is gone")]
async fn marker_gone(agent: &mut Agent) {
    let guard = kept_guard(agent);
    let markers: Vec<DeletionMarker> = guard.deleting().await.expect("the markers read");
    assert_eq!(markers, Vec::new());
    assert_eq!(
        guard.kept(),
        Vec::new(),
        "the marker is kept, if not counted"
    );
}

/// The pairing under way: another process's, the page's or `pair`'s, on
/// this machine, so what it draws differs from a later pairing's.
fn under_way_on(guard: &Arc<InMemoryDeletionGuard>) -> Machine {
    let mut machine = machine(guard);
    machine.seed = 0x0bad_5eed;
    machine
}

/// A pairing of this machine with the world's token sends its `Connect`
/// and waits for the hub, the hub's `Challenge` never read: its attempt is
/// kept on the machine's guard, as by a pairing in progress or one whose
/// process died. Its clock is set by `clock_moves` first.
async fn connects(
    agent: &mut Agent,
    clock_moves: impl FnOnce(&Machine),
) -> (Machine, domain::fleet::Connect, AgentHandshake) {
    let guard = guard(agent);
    let machine = under_way_on(&guard);
    clock_moves(&machine);
    let token = agent.pairing.token.clone().expect("a token");
    let (connect, handshake) = machine
        .pairing()
        .connect(token, machine.agent_id, machine.hostname.clone(), None)
        .await
        .expect("the pairing begins");
    (machine, connect, handshake)
}

fn minutes(n: i64) -> SignedDuration {
    SignedDuration::from_mins(n)
}

#[given("a pairing of this machine with the token is under way")]
async fn under_way(agent: &mut Agent) {
    connects(agent, |_| {}).await;
}

#[given(
    "a pairing of this machine with the token began 15 minutes ago and renewed a minute ago, waiting for the hub's answer"
)]
async fn renewed_since(agent: &mut Agent) {
    let (machine, connect, handshake) =
        connects(agent, |machine| machine.clock.set_back(minutes(15))).await;
    machine.clock.advance(minutes(14));
    let hub = agent.pairing.hub();
    let (challenge, _hub_side) = hub
        .pairing
        .challenge(&hub.keys, &connect, Some(EXPORTER))
        .expect("the hub's challenge");
    machine
        .pairing()
        .answer_challenge(handshake, &challenge, Some(EXPORTER))
        .await
        .expect("the pairing sends its Pair");
}

#[given("a pairing of this machine with the token stopped without ending 11 minutes ago")]
async fn stopped_since(agent: &mut Agent) {
    connects(agent, |machine| machine.clock.set_back(minutes(11))).await;
}

#[given(
    "a pairing of this machine with the token stopped without ending, and the clock was set back 11 minutes since"
)]
async fn stopped_before_set_back(agent: &mut Agent) {
    connects(agent, |machine| machine.clock.advance(minutes(11))).await;
}

#[then("the pairing is refused, as another pairing of this machine is under way")]
fn refused_underway(agent: &mut Agent) {
    match agent.pairing.outcome.as_ref() {
        Some(Err(AgentPairingError::Underway)) => {}
        other => panic!("the pairing wasn't refused as under way: {other:?}"),
    }
}

#[when(
    "this machine pairs with the token, sleeping 11 minutes once its request reached the hub while a prune of the repository deletes and ends"
)]
async fn sleeps_after_pair(agent: &mut Agent) {
    let guard = guard(agent);
    let machine = machine(&guard);
    let token = agent.pairing.token.clone().expect("a token");
    let pairing = machine.pairing();
    let (connect, handshake) = pairing
        .connect(token, machine.agent_id, machine.hostname.clone(), None)
        .await
        .expect("the pairing begins");
    let hub = agent.pairing.hub();
    let (challenge, hub_side) = hub
        .pairing
        .challenge(&hub.keys, &connect, Some(EXPORTER))
        .expect("the hub's challenge");
    let (pair, awaiting) = pairing
        .answer_challenge(handshake, &challenge, Some(EXPORTER))
        .await
        .expect("the pairing sends its Pair");
    let answer = hub
        .pairing
        .pair(&hub.keys, &hub_side, &pair)
        .await
        .expect("the hub answers");
    machine.clock.advance(minutes(11));
    let begun = guard
        .begin_deletion(&DeletionMarker {
            operation: prune_operation(),
            repository: pruned(),
            since: machine.clock.now(),
        })
        .await
        .expect("the guard reads");
    assert_eq!(begun, Ok(()), "the prune deletes while the machine sleeps");
    guard
        .end_deletion(prune_operation())
        .await
        .expect("the prune ends");
    guard.release(prune_operation());
    agent.pairing.outcome = Some(pairing.take_answer(awaiting, &answer).await);
    agent.pairing.first = Some(machine);
}

#[then("the pairing stops after its request reached the hub, saying the hub may list this machine")]
fn stopped_after_pair(agent: &mut Agent) {
    match agent.pairing.outcome.as_ref() {
        Some(Err(AgentPairingError::StoppedAfterPair)) => {}
        other => panic!("the pairing didn't stop after its request: {other:?}"),
    }
}
