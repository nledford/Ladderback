//! The sync loop the daemon runs lists the repositories a machine asks to
//! maintain only on a connection its hub holds approved, and claims them
//! on that same connection only after listing them: a machine its hub
//! holds pending, or removed, lists nothing (§7.3; §16, decision 156;
//! #2216).

use super::*;

/// What a run of the sync loop of `leasing`'s machine, listing through a
/// fresh engine as a daemon just started does, did over `waits` of its
/// waits: the listings of `photos`, the connections it opened and the
/// reports of its repositories it sent, in that order.
async fn run_for(leasing: &Leasing, waits: usize) -> (usize, usize, usize) {
    let engine = Arc::new(crate::fakes::ListingEngine::default());
    let sync = listing_first(leasing, engine.clone(), leasing.connector.clone());
    let running = tokio::spawn(async move { sync.run().await });
    for _ in 0..waits {
        let next = next_wait(&leasing.machine_clock).await;
        leasing.machine_clock.advance(next);
    }
    // Lets what the last wake made due run to its next wait.
    next_wait(&leasing.machine_clock).await;
    running.abort();
    let connects = leasing
        .connector
        .sent()
        .iter()
        .filter(|text| matches!(AgentFrame::from_text(text), Ok(AgentFrame::Connect { .. })))
        .count();
    (
        engine.listings(&photos()),
        connects,
        sent_of(&leasing.connector, &domain::fleet::repos_kind()).len(),
    )
}

/// A machine its hub holds pending connects again and again, and lists
/// and claims nothing.
#[tokio::test]
async fn i1_a_machine_its_hub_holds_pending_lists_and_claims_nothing() {
    let leasing = leasing(Timestamp::from_second(1_800_000_000).unwrap()).await;
    leasing
        .hub
        .registry
        .hold_pending(agent_id(1), leasing.hub.clock.now());
    let (listed, connects, claims) = run_for(&leasing, 5).await;
    assert!(connects >= 5, "{connects} connections");
    assert_eq!((listed, claims), (0, 0));
}

/// A daemon just started, its hub holding it approved, lists `photos` on
/// its first connection, then claims it there and is granted its lease: a
/// claim before the listing would say the repository may hold another
/// agent's snapshots, and the hub would grant nothing.
#[tokio::test]
async fn i1_a_restarted_approved_machine_lists_then_claims_on_its_first_connection() {
    use crate::ports::OwnershipRegistry as _;

    let leasing = leasing(Timestamp::from_second(1_800_000_000).unwrap()).await;
    let (listed, connects, claims) = run_for(&leasing, 3).await;
    assert_eq!((listed, connects), (1, 1));
    assert!(claims >= 1, "no claim was sent");
    let held = leasing.owners.ownership(&photos()).await.unwrap();
    let lease = held
        .binding(leasing.hub.clock.now())
        .expect("the hub granted a lease");
    assert_eq!(lease.holder, agent_id(1));
}

/// A machine its hub removed is refused at each connection, and lists and
/// claims nothing.
#[tokio::test]
async fn i1_a_machine_its_hub_removed_lists_and_claims_nothing() {
    let leasing = leasing(Timestamp::from_second(1_800_000_000).unwrap()).await;
    let approved = leasing
        .hub
        .registry
        .agent(agent_id(1))
        .await
        .unwrap()
        .unwrap();
    leasing
        .hub
        .registry
        .remove(
            agent_id(1),
            approved.key,
            domain::fleet::Leaving::Removed,
            leasing.hub.clock.now(),
        )
        .await
        .unwrap()
        .unwrap();
    let (listed, connects, claims) = run_for(&leasing, 5).await;
    assert!(connects >= 5, "{connects} connections");
    assert_eq!((listed, claims), (0, 0));
}
