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
