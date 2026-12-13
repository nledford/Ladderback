//! Tests of a machine whose scheduler stalls, and of what each connection tells the page.

use super::*;

/// A listing engine whose listings take `.1` on the machine's clock `.0`,
/// as a slow repository's do.
struct SlowListings(Arc<FakeClock>, crate::fakes::ListingEngine);

#[async_trait]
impl crate::ports::Engine for SlowListings {
    async fn run(
        &self,
        op: domain::OperationId,
        job: crate::ports::Job,
    ) -> Result<crate::ports::RunningJob, crate::ports::EngineError> {
        self.0.advance(SignedDuration::from_mins(6));
        self.1.run(op, job).await
    }
}

/// A machine whose scheduler stalls while it lists renews no lease: it
/// lets go of its connection before it asks (decision 196, I1).
#[tokio::test]
async fn i1_a_machine_whose_scheduler_stalled_while_it_listed_renews_no_lease() {
    use crate::ports::OwnershipRegistry as _;

    let leasing = leasing(Timestamp::from_second(1_800_000_000).unwrap()).await;
    let engine = Arc::new(SlowListings(
        leasing.machine_clock.clone(),
        crate::fakes::ListingEngine::default(),
    ));
    let pulse = Arc::new(crate::pulse::Pulse::new(leasing.machine_clock.clone()));
    pulse.passed();
    let sync = listing_first(
        &leasing,
        engine.clone(),
        Arc::new(LoopbackHubConnector::to(leasing.hub.pairing.clone())),
    )
    .with_pulse(pulse);
    let watched = async {
        for _ in 0..200 {
            if engine.1.listings(&photos()) > 0 && !leasing.hub.pairing.is_online(agent_id(1)) {
                return true;
            }
            tokio::task::yield_now().await;
        }
        false
    };
    let running = std::pin::pin!(sync.run());
    let watched = std::pin::pin!(watched);
    let let_go = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        futures::future::select(running, watched),
    )
    .await;
    assert!(
        matches!(let_go, Ok(futures::future::Either::Right((true, _)))),
        "the machine didn't let go of its connection"
    );
    let held = leasing.owners.ownership(&photos()).await.unwrap();
    assert_eq!(held.binding(leasing.hub.clock.now()), None);
}

/// A machine whose scheduler stalls during a listing that holds its
/// session lets go of its connection at the next heartbeat's turn, rather
/// than beat on through the listing (decision 196).
#[tokio::test]
async fn a_machine_whose_scheduler_stalls_during_a_listing_lets_go_of_its_hub() {
    let leasing = leasing(Timestamp::from_second(1_800_000_000).unwrap()).await;
    let held = Arc::new(HeldListings {
        engine: crate::fakes::ListingEngine::default(),
        begun: tokio::sync::Notify::new(),
        through: tokio::sync::Notify::new(),
    });
    // The scheduler last passed 5 minutes ago: its pulse is fresh still,
    // and goes stale within the next minute.
    let pulse = Arc::new(crate::pulse::Pulse::new(leasing.machine_clock.clone()));
    pulse.passed();
    leasing.machine_clock.advance(SignedDuration::from_mins(5));
    let sync = listing_first(
        &leasing,
        held.clone(),
        Arc::new(LoopbackHubConnector::to(leasing.hub.pairing.clone())),
    )
    .with_pulse(pulse);
    let watched = async {
        held.begun.notified().await;
        assert!(leasing.hub.pairing.is_online(agent_id(1)));
        // 3 minutes of heartbeats, the listing held all along.
        for _ in 0..6 {
            if !leasing.hub.pairing.is_online(agent_id(1)) {
                return true;
            }
            leasing
                .machine_clock
                .advance(domain::fleet::HEARTBEAT_EVERY);
            tokio::task::yield_now().await;
        }
        false
    };
    let running = std::pin::pin!(sync.run());
    let watched = std::pin::pin!(watched);
    let let_go = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        futures::future::select(running, watched),
    )
    .await;
    assert!(
        matches!(let_go, Ok(futures::future::Either::Right((true, _)))),
        "the machine beat on through the listing"
    );
    assert_eq!(
        held.engine.listings(&photos()),
        0,
        "the listing never ended"
    );
}

/// A machine whose scheduler passes holds its connection through a listing
/// that outlasts several heartbeats, beating at each one's turn: only a
/// stalled scheduler ends it there (decision 196).
#[tokio::test]
async fn a_machine_whose_scheduler_passes_beats_on_through_a_listing() {
    let leasing = leasing(Timestamp::from_second(1_800_000_000).unwrap()).await;
    let held = Arc::new(HeldListings {
        engine: crate::fakes::ListingEngine::default(),
        begun: tokio::sync::Notify::new(),
        through: tokio::sync::Notify::new(),
    });
    // The scheduler just passed: its pulse stays fresh for the 3 minutes.
    let pulse = Arc::new(crate::pulse::Pulse::new(leasing.machine_clock.clone()));
    pulse.passed();
    let connector = Arc::new(LoopbackHubConnector::to(leasing.hub.pairing.clone()));
    let sync = listing_first(&leasing, held.clone(), connector.clone()).with_pulse(pulse);
    let heartbeat = domain::fleet::heartbeat_kind();
    let watched = async {
        held.begun.notified().await;
        let before = sent_of(&connector, &heartbeat).len();
        // 3 minutes of heartbeats, the listing held all along.
        for _ in 0..6 {
            if !leasing.hub.pairing.is_online(agent_id(1)) {
                return None;
            }
            leasing
                .machine_clock
                .advance(domain::fleet::HEARTBEAT_EVERY);
            tokio::task::yield_now().await;
        }
        leasing
            .hub
            .pairing
            .is_online(agent_id(1))
            .then(|| sent_of(&connector, &heartbeat).len() - before)
    };
    let running = std::pin::pin!(sync.run());
    let watched = std::pin::pin!(watched);
    let beat = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        futures::future::select(running, watched),
    )
    .await;
    assert!(
        matches!(beat, Ok(futures::future::Either::Right((Some(6), _)))),
        "the machine didn't beat on through the listing: {:?}",
        beat.map(|either| match either {
            futures::future::Either::Right((beats, _)) => beats,
            futures::future::Either::Left(_) => None,
        })
    );
    assert_eq!(held.engine.listings(&photos()), 0, "the listing went on");
}

/// Each connection the reports make tells the machine's page what the hub
/// said of it: waiting, then approved once a person approved it (#1665).
#[tokio::test]
async fn each_connection_tells_the_page_what_the_hub_said_of_the_machine() {
    use crate::pairing::HeardFromHub;
    use crate::sync::SyncWithHub;
    use domain::fleet::OutboxEpoch;

    let hub = hub(1);
    let identity = paired(&hub, 1).await;
    let hub_key = identity.pin().await.unwrap().unwrap().hub_key;
    let heard = Arc::new(HeardFromHub::default());
    let sync = SyncWithHub::new(
        connecting(
            identity.clone(),
            Arc::new(LoopbackHubConnector::to(hub.pairing.clone())),
        ),
        Arc::new(crate::fakes::InMemoryOutbox::new(OutboxEpoch::from_uuid(
            Uuid::from_u128(0xe1),
        ))),
        Arc::new(FakeClock::new(
            Timestamp::from_second(1_800_000_030).unwrap(),
        )),
        agent_id(1),
        hostname(1),
        None,
    )
    .with_heard(heard.clone());
    sync.sync_once().await.unwrap();
    let waiting = hub.registry.agent(agent_id(1)).await.unwrap().unwrap();
    let fingerprint = Fingerprint::of_key(&waiting.key).to_string();
    assert_eq!(
        heard.of(&hub_key),
        Some(api::MachineHeardDto {
            approved: false,
            fingerprint: fingerprint.clone(),
            held_as: None,
        })
    );
    hub.pairing.approve(&waiting).await.unwrap().unwrap();
    sync.sync_once().await.unwrap();
    assert_eq!(
        heard.of(&hub_key),
        Some(api::MachineHeardDto {
            approved: true,
            fingerprint,
            held_as: None,
        })
    );
}

/// The sync tells the page of a hub refusing the machine's build, and a
/// signed refusal the machine read afterwards ends it: the two builds read
/// each other's frames again (#2031).
#[tokio::test]
async fn a_signed_refusal_after_a_refused_build_ends_the_refusal() {
    use crate::pairing::HeardFromHub;
    use crate::sync::SyncWithHub;
    use domain::fleet::OutboxEpoch;

    let hub = hub(1);
    let identity = paired(&hub, 1).await;
    let hub_key = identity.pin().await.unwrap().unwrap().hub_key;
    let heard = Arc::new(HeardFromHub::default());
    let connector = Arc::new(LoopbackHubConnector::to(hub.pairing.clone()));
    let sync = SyncWithHub::new(
        connecting(identity.clone(), connector.clone()),
        Arc::new(crate::fakes::InMemoryOutbox::new(OutboxEpoch::from_uuid(
            Uuid::from_u128(0xe1),
        ))),
        Arc::new(FakeClock::new(
            Timestamp::from_second(1_800_000_030).unwrap(),
        )),
        agent_id(1),
        hostname(1),
        None,
    )
    .with_heard(heard.clone());
    // The agent's second frame is its proof.
    connector.misread_from(2);
    sync.sync_once().await.unwrap_err();
    assert!(heard.refusal(&hub_key).is_some(), "the build was refused");
    connector.misread_from(0);
    let record = hub.registry.agent(agent_id(1)).await.unwrap().unwrap();
    hub.registry
        .remove(
            agent_id(1),
            record.key,
            domain::fleet::Leaving::Removed,
            hub.clock.now(),
        )
        .await
        .unwrap()
        .unwrap();
    sync.sync_once().await.unwrap_err();
    assert_eq!(heard.refusal(&hub_key), None, "the refusal read");
}
