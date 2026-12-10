//! Tests of a hold after leaving a machine's `Hello` tells its next hub:
//! what the hub keeps, logs, tells and flushes, and what ends it (§7.3,
//! I1; #2078).

use super::*;
use api::UiEvent;
use domain::maintenance::{HeardHoldAfterLeaving, OldHubGone, ReportedHold};
use futures::StreamExt as _;

use crate::fakes::{InMemoryDriveFlush, InMemoryOwnershipRegistry};
use crate::ownership::RepositoryOwners;
use crate::ports::{EventBus as _, OwnershipRegistry as _};

/// A hub on fakes that decides its machines' leases, and the registry and
/// drive it keeps them on.
struct Owning {
    hub: Hub,
    owners: Arc<InMemoryOwnershipRegistry>,
    drive: Arc<InMemoryDriveFlush>,
    bus: Arc<crate::event_bus::BroadcastEventBus>,
}

fn owning(seed: u64) -> Owning {
    let registry = Arc::new(InMemoryAgentRegistry::new());
    let identity = Arc::new(InMemoryIdentity::default());
    let clock = Arc::new(FakeClock::new(
        Timestamp::from_second(1_800_000_000).unwrap(),
    ));
    let owners = Arc::new(InMemoryOwnershipRegistry::new().with_agents(registry.clone()));
    let drive = Arc::new(InMemoryDriveFlush::default());
    let bus = Arc::new(crate::event_bus::BroadcastEventBus::new());
    let pairing = Arc::new(
        HubPairing::new(
            registry.clone(),
            identity.clone(),
            Arc::new(FakeSigning),
            Arc::new(SeededRandom::new(seed)),
            clock.clone(),
            "0.5.0-hub".to_owned(),
        )
        .with_owners(Arc::new(RepositoryOwners::new(
            registry.clone(),
            owners.clone(),
            clock.clone(),
            drive.clone(),
        )))
        .with_events(bus.clone()),
    );
    Owning {
        hub: Hub {
            registry,
            identity,
            clock,
            pairing,
        },
        owners,
        drive,
        bus,
    }
}

const THREE_DAYS: u64 = 3 * 24 * 3600;

fn held(seconds: u64, hub: Option<PublicKey>) -> AfterLeaving {
    AfterLeaving {
        old_hub_gone: None,
        held: Some(ReportedHold {
            held_for_secs: seconds,
            hub,
        }),
    }
}

/// Machine 1, whose key files are `identity`, connects to `hub`, its
/// `Hello` telling what `leaving` says.
async fn connects(hub: &Hub, identity: &Arc<InMemoryIdentity>, leaving: AfterLeaving) {
    let connector = Arc::new(LoopbackHubConnector::to(hub.pairing.clone()));
    let connected = connecting(identity.clone(), connector)
        .connect_stating(agent_id(1), hostname(1), None, None, None, leaving)
        .await;
    assert!(connected.is_ok(), "{connected:?}");
}

/// The holds `owners` keeps that run at the hub's now.
async fn kept(owning: &Owning) -> Vec<HeardHoldAfterLeaving> {
    owning
        .owners
        .holds_after_leaving(owning.hub.clock.now())
        .await
        .unwrap()
}

fn after(time: Timestamp, seconds: u64) -> Timestamp {
    time.checked_add(SignedDuration::from_secs(i64::try_from(seconds).unwrap()))
        .unwrap()
}

/// A machine waiting for approval tells its next hub its hold after
/// leaving, and the hub keeps it until that long after its own now, on the
/// drive before the `Welcome`; a machine waiting isn't awaited (#2078).
#[tokio::test]
async fn a_waiting_machines_hold_after_leaving_is_kept_and_flushed() {
    let owning = owning(1);
    let identity = paired(&owning.hub, 1).await;
    let flushed = owning.drive.flushed();
    connects(&owning.hub, &identity, held(THREE_DAYS, None)).await;
    assert_eq!(
        kept(&owning).await,
        [HeardHoldAfterLeaving {
            agent_id: agent_id(1),
            until: after(owning.hub.clock.now(), THREE_DAYS),
            awaited: false,
        }]
    );
    assert_eq!(owning.drive.flushed(), flushed + 1, "flushed once");
}

/// A hold naming the hub hearing it as the one left keeps nothing: the
/// machine left this hub, whose own leases it knows (#2078).
#[tokio::test]
async fn a_hold_naming_the_hub_hearing_it_keeps_nothing() {
    let owning = owning(1);
    let identity = paired(&owning.hub, 1).await;
    let own = *owning.hub.pairing.keys().await.unwrap().key();
    connects(&owning.hub, &identity, held(THREE_DAYS, Some(own))).await;
    assert_eq!(kept(&owning).await, []);
    connects(
        &owning.hub,
        &identity,
        held(THREE_DAYS, PublicKey::from_bytes([0x44; KEY_BYTES]).ok()),
    )
    .await;
    assert_eq!(
        kept(&owning).await.len(),
        1,
        "a hold naming another hub is kept"
    );
}

/// A second computer under one machine's ID is refused, and its hold
/// after leaving isn't kept (decision 150; #2078).
#[tokio::test]
async fn a_second_computers_hold_after_leaving_isnt_kept() {
    let owning = owning(1);
    let identity = paired(&owning.hub, 1).await;
    let waiting = owning
        .hub
        .registry
        .agent(agent_id(1))
        .await
        .unwrap()
        .unwrap();
    owning.hub.pairing.approve(&waiting).await.unwrap().unwrap();
    let connector = Arc::new(LoopbackHubConnector::to(owning.hub.pairing.clone()));
    connecting_on(identity.clone(), connector, Some(identifier(1)))
        .connect_stating(
            agent_id(1),
            hostname(1),
            None,
            None,
            None,
            AfterLeaving::default(),
        )
        .await
        .unwrap();
    let copy = copied(&identity).await;
    let connector = Arc::new(LoopbackHubConnector::to(owning.hub.pairing.clone()));
    let refused = connecting_on(copy, connector, Some(identifier(2)))
        .connect_stating(
            agent_id(1),
            hostname(1),
            None,
            None,
            None,
            held(THREE_DAYS, None),
        )
        .await;
    assert!(
        matches!(refused, Err(ConnectFailure::Refused(_))),
        "{refused:?}"
    );
    assert_eq!(kept(&owning).await, []);
}

/// A statement that the hub the machine left is gone, in a `Hello` that
/// carries no hold, ends the hold the hub keeps for it; one in a `Hello`
/// that still carries a hold keeps it, the safe way (#2078).
#[tokio::test]
async fn a_statement_without_a_hold_ends_it_and_one_with_a_hold_keeps_it() {
    let owning = owning(1);
    let identity = paired(&owning.hub, 1).await;
    let statement = OldHubGone {
        hub: None,
        stated_at: Timestamp::from_second(1_800_000_000).unwrap(),
        hold_until: None,
    };
    connects(&owning.hub, &identity, held(THREE_DAYS, None)).await;
    connects(
        &owning.hub,
        &identity,
        AfterLeaving {
            old_hub_gone: Some(statement),
            ..held(THREE_DAYS, None)
        },
    )
    .await;
    assert_eq!(kept(&owning).await.len(), 1, "both: the hold is kept");
    connects(
        &owning.hub,
        &identity,
        AfterLeaving {
            old_hub_gone: Some(statement),
            held: None,
        },
    )
    .await;
    assert_eq!(kept(&owning).await, [], "the statement alone ends it");
}

/// A new hold is logged and told to the browsers once; one heard again is
/// neither, and its drive is flushed only when the end kept moved: later,
/// not the same nor earlier (#2078).
#[tokio::test]
async fn a_new_hold_is_logged_and_told_once_and_flushed_whenever_its_end_moves() {
    let owning = owning(1);
    let mut events = owning.bus.subscribe().await;
    let identity = paired(&owning.hub, 1).await;
    crate::test_log::capture_the_log();
    let flushed = owning.drive.flushed();
    connects(&owning.hub, &identity, held(THREE_DAYS, None)).await;
    assert_eq!(owning.drive.flushed(), flushed + 1, "a new hold");
    owning.hub.clock.advance(SignedDuration::from_secs(60));
    connects(&owning.hub, &identity, held(THREE_DAYS, None)).await;
    assert_eq!(owning.drive.flushed(), flushed + 2, "a later end");
    connects(&owning.hub, &identity, held(24 * 3600, None)).await;
    assert_eq!(
        owning.drive.flushed(),
        flushed + 2,
        "an earlier end changes nothing"
    );
    let logged = crate::test_log::logged_by("app::pairing");
    let told: Vec<_> = logged
        .iter()
        .filter(|(level, line)| *level == log::Level::Info && line.contains("held after leaving"))
        .collect();
    assert_eq!(told.len(), 1, "{logged:?}");
    assert!(
        told.iter()
            .all(|(_, line)| line.contains(&agent_id(1).as_uuid().to_string())),
        "{told:?}"
    );
    let noted = UiEvent::MachineNoted {
        machine: agent_id(1).as_uuid().to_string(),
    };
    let mut heard = Vec::new();
    while let Some(Some(event)) = futures::FutureExt::now_or_never(events.next()) {
        heard.push(event);
    }
    assert_eq!(
        heard.iter().filter(|event| **event == noted).count(),
        1,
        "{heard:?}"
    );
}
