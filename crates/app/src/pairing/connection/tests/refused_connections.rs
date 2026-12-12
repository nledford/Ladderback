//! Tests of the connections the hub refuses because a machine's build and
//! its own don't read each other's frames (#2031), once the handshake is
//! over.

use super::*;

/// A signed message the hub can't read after its `Welcome`, as a newer
/// build's message of a later shape, closes the connection
/// `version-mismatch` with the hub's build; the hub keeps nothing of it,
/// since the machine got past the handshake.
#[tokio::test]
async fn a_message_the_hub_cant_read_after_its_welcome_closes_and_is_not_kept() {
    let hub = keeping_reports(1);
    let identity = approved(&hub).await;
    let (_, mut channel) = connecting(
        identity,
        Arc::new(LoopbackHubConnector::to(hub.pairing.clone())),
    )
    .connect_channel(agent_id(1), hostname(1), None, None)
    .await
    .unwrap();
    let _ = channel
        .send_as_is(domain::fleet::heartbeat_kind(), b"a later shape".to_vec())
        .await;
    let heard = channel.receive_heartbeat_ack().await;
    assert_eq!(
        heard,
        Err(crate::pairing::ChannelError::Link(LinkError::Closed {
            reason: Some("version-mismatch 0.5.0-hub".to_owned()),
        }))
    );
    assert_eq!(hub.pairing.refused_connection(agent_id(1)), None);
}

/// A machine a person removed while its connection was open reports its
/// repositories: the hub read the report and won't take it, so it closes
/// `protocol-error`, not `version-mismatch`, and records nothing (#2031;
/// decision 120).
#[tokio::test]
async fn a_removed_machines_report_closes_protocol_error_and_is_not_kept() {
    use domain::fleet::Leaving;

    let start = Timestamp::from_second(1_800_000_000).unwrap();
    let leasing = super::leasing(start).await;
    let (_, mut channel) = connecting(
        leasing.identity.clone(),
        Arc::new(LoopbackHubConnector::to(leasing.hub.pairing.clone())),
    )
    .connect_channel(agent_id(1), hostname(1), None, None)
    .await
    .unwrap();
    let record = leasing
        .hub
        .registry
        .agent(agent_id(1))
        .await
        .unwrap()
        .unwrap();
    // Removed in the registry alone, so the connection stays open, as when
    // the removal lands while its report is on the way.
    leasing
        .hub
        .registry
        .remove(agent_id(1), record.key, Leaving::Removed, start)
        .await
        .unwrap()
        .unwrap();
    let _ = channel
        .send_as_is(domain::fleet::repos_kind(), br#"{"repos":[]}"#.to_vec())
        .await;
    let heard = channel.receive_grants().await;
    assert!(
        matches!(
            &heard,
            Err(crate::pairing::ChannelError::Link(LinkError::Closed { reason: Some(reason) }))
                if reason == crate::pairing::PROTOCOL_ERROR
        ),
        "{heard:?}"
    );
    assert_eq!(leasing.hub.pairing.refused_connection(agent_id(1)), None);
}

/// A forged refusal of a machine whose connection has its `Welcome` but
/// isn't live yet is recorded, as nothing proves it yet, and cleared by
/// the first message that connection signs (#2031).
#[tokio::test]
async fn a_refusal_recorded_before_a_connection_goes_live_clears_at_its_first_message() {
    let leasing = super::leasing(Timestamp::from_second(1_800_000_000).unwrap()).await;
    let hub = &leasing.hub;
    let (_, mut channel) = connecting(
        leasing.identity.clone(),
        Arc::new(LoopbackHubConnector::to(hub.pairing.clone())),
    )
    .connect_channel(agent_id(1), hostname(1), None, None)
    .await
    .unwrap();
    assert!(!hub.pairing.is_online(agent_id(1)));
    forge_refusal(hub).await;
    assert!(hub.pairing.refused_connection(agent_id(1)).is_some());
    channel.send_heartbeat(None).await.unwrap();
    channel.receive_heartbeat_ack().await.unwrap();
    assert_eq!(hub.pairing.refused_connection(agent_id(1)), None);
}

/// Another device names machine 1 in a `Connect` with a build of its
/// choosing, then sends a frame the hub can't read.
async fn forge_refusal(hub: &Hub) {
    use domain::fleet::IntakeFrom;

    let mut forged = hub
        .pairing
        .session(None, IntakeFrom::Proxied)
        .await
        .unwrap();
    let connect = AgentFrame::Connect {
        machine_id: agent_id(1).as_uuid().hyphenated().to_string(),
        machine_nonce: "A".repeat(43),
        binding_kind: 0,
        machine_version: Some("99.0.0-from-evil-example".to_owned()),
    };
    assert!(matches!(
        hub.pairing.step(&mut forged, &connect).await,
        crate::pairing::HubStep::Reply(_)
    ));
    let closed = hub
        .pairing
        .unreadable(&mut forged, r#"{"type":"proof"}"#)
        .await;
    assert_eq!(closed.as_str(), "version-mismatch 0.5.0-hub");
}

/// A device on the network that names an online machine's ID in a
/// `Connect`, with a build of its choosing, then sends a frame the hub
/// can't read leaves no refusal on that machine: its live connection proves
/// the two builds read each other's frames (#2031; decision 182).
#[tokio::test]
async fn a_forged_refusal_of_an_online_machine_is_not_kept() {
    use domain::fleet::IntakeFrom;

    let leasing = super::leasing(Timestamp::from_second(1_800_000_000).unwrap()).await;
    let hub = &leasing.hub;
    let (_, mut channel) = connecting(
        leasing.identity.clone(),
        Arc::new(LoopbackHubConnector::to(hub.pairing.clone())),
    )
    .connect_channel(agent_id(1), hostname(1), None, None)
    .await
    .unwrap();
    channel.send_heartbeat(None).await.unwrap();
    channel.receive_heartbeat_ack().await.unwrap();
    assert!(hub.pairing.is_online(agent_id(1)));

    let mut forged = hub
        .pairing
        .session(None, IntakeFrom::Proxied)
        .await
        .unwrap();
    let connect = AgentFrame::Connect {
        machine_id: agent_id(1).as_uuid().hyphenated().to_string(),
        machine_nonce: "A".repeat(43),
        binding_kind: 0,
        machine_version: Some("99.0.0-from-evil-example".to_owned()),
    };
    assert!(matches!(
        hub.pairing.step(&mut forged, &connect).await,
        crate::pairing::HubStep::Reply(_)
    ));
    let closed = hub
        .pairing
        .unreadable(&mut forged, r#"{"type":"proof"}"#)
        .await;
    assert_eq!(closed.as_str(), "version-mismatch 0.5.0-hub");
    assert_eq!(hub.pairing.refused_connection(agent_id(1)), None);
    channel.send_heartbeat(None).await.unwrap();
    channel.receive_heartbeat_ack().await.unwrap();
    assert_eq!(hub.pairing.refused_connection(agent_id(1)), None);
}

/// A forged refusal whose read of the registry is still under way when the
/// machine's connection goes live keeps nothing: the refusal is decided
/// after the read, under the lock going live takes (#2031).
#[tokio::test]
async fn a_forged_refusal_still_reading_when_the_machine_goes_live_is_not_kept() {
    let leasing = super::leasing(Timestamp::from_second(1_800_000_000).unwrap()).await;
    let hub = &leasing.hub;
    let (_, mut channel) = connecting(
        leasing.identity.clone(),
        Arc::new(LoopbackHubConnector::to(hub.pairing.clone())),
    )
    .connect_channel(agent_id(1), hostname(1), None, None)
    .await
    .unwrap();
    let gate = Arc::new(futures::lock::Mutex::new(()));
    let held = gate.lock().await;
    hub.registry.hold_next_read(gate.clone());
    let forging = forge_refusal(hub);
    futures::pin_mut!(forging);
    assert!(
        futures::poll!(forging.as_mut()).is_pending(),
        "the read is held"
    );
    let live = async {
        channel.send_heartbeat(None).await.unwrap();
        channel.receive_heartbeat_ack().await.unwrap();
    };
    futures::pin_mut!(live);
    // The machine's first message after its `Welcome` is on its way while
    // the forged refusal reads the registry.
    let _ = futures::poll!(live.as_mut());
    drop(held);
    futures::join!(forging, live);
    assert!(hub.pairing.is_online(agent_id(1)));
    assert_eq!(hub.pairing.refused_connection(agent_id(1)), None);
}

/// A forged refusal whose read of the registry is under way when a person
/// removes the machine keeps nothing (#2031).
#[tokio::test]
async fn a_forged_refusal_still_reading_when_the_machine_is_removed_is_not_kept() {
    let hub = hub(1);
    let _identity = approved(&hub).await;
    let key = hub.registry.agent(agent_id(1)).await.unwrap().unwrap().key;
    let gate = Arc::new(futures::lock::Mutex::new(()));
    let held = gate.lock().await;
    hub.registry.hold_next_read(gate.clone());
    let forging = forge_refusal(&hub);
    futures::pin_mut!(forging);
    assert!(
        futures::poll!(forging.as_mut()).is_pending(),
        "the read is held"
    );
    let removing = hub
        .pairing
        .remove_now(agent_id(1), key, domain::fleet::Leaving::Removed);
    futures::pin_mut!(removing);
    // The removal is asked while the forged refusal reads the registry.
    let _ = futures::poll!(removing.as_mut());
    drop(held);
    let ((), removed) = futures::join!(forging, removing);
    removed.unwrap().unwrap();
    assert_eq!(hub.pairing.refused_connection(agent_id(1)), None);
}
