//! Tests of the hub's acknowledgements and of reports sent again or unlike those taken.

use super::*;

/// The `Ack` in `frame`, sent as `sent` and signed as `signed` change it;
/// any other frame as it is.
fn rewrite_ack(
    forge: &Forge,
    frame: HubFrame,
    signed: fn(&mut HubEnvelope),
    sent: fn(&mut HubEnvelope),
) -> HubFrame {
    let Ok(HubMessage::Signed(mut envelope)) = hub_message(&frame) else {
        return frame;
    };
    if envelope.kind != domain::fleet::ack_kind() {
        return frame;
    }
    signed(&mut envelope);
    let Ok(HubMessage::Signed(mut envelope)) = hub_message(&forge.sign(envelope)) else {
        panic!("a signed frame");
    };
    sent(&mut envelope);
    hub_envelope_frame(&envelope)
}

/// An acknowledgement signed on this connection but out of sequence, or in
/// sequence but not signed for it, is a dropped connection and never acted
/// on (decision 120, "Signed messages after the handshake").
#[tokio::test]
async fn an_ack_out_of_sequence_or_not_signed_for_it_is_not_acted_on() {
    use crate::pairing::ChannelError;

    let hub = keeping_reports(1);
    let identity = approved(&hub).await;
    let entry = one_report();
    let as_sent: Rewrite = |forge, frame| rewrite_ack(forge, frame, |_| {}, |_| {});
    let out_of_sequence: Rewrite = |forge, frame| {
        rewrite_ack(
            forge,
            frame,
            |ack| ack.seq = ack.seq.saturating_add(1),
            |_| {},
        )
    };
    let not_signed_for_it: Rewrite = |forge, frame| {
        rewrite_ack(
            forge,
            frame,
            |ack| ack.seq = ack.seq.saturating_add(1),
            |ack| ack.seq = ack.seq.saturating_sub(1),
        )
    };
    for (rewrite, acted_on) in [
        (as_sent, true),
        (out_of_sequence, false),
        (not_signed_for_it, false),
    ] {
        let connector = Rewriting {
            hub: hub.pairing.clone(),
            hub_identity: hub.identity.clone(),
            rewrite,
        };
        let (_, mut channel) = connecting(identity.clone(), Arc::new(connector))
            .connect_channel(agent_id(1), hostname(1), None, None)
            .await
            .unwrap();
        channel.send_report(&entry).await.unwrap();
        let ack = channel.receive_ack().await;
        if acted_on {
            assert!(ack.is_ok(), "{ack:?}");
        } else {
            assert_eq!(ack, Err(ChannelError::Unsigned));
        }
    }
}

/// Whether the hub's session took the agent's signed messages after each
/// frame of agent 1's connection to `hub`.
async fn syncing_after(hub: &Hub, identity: Arc<InMemoryIdentity>) -> Vec<bool> {
    let connector = Arc::new(Watching {
        hub: Some(hub.pairing.clone()),
        ..Watching::default()
    });
    connecting(identity, connector.clone())
        .connect(agent_id(1), hostname(1), None)
        .await
        .unwrap();
    connector.syncing.lock().unwrap().clone()
}

/// A report the hub gets again on its connection, with the sequence number
/// it was signed with, closes the connection as a sequence error (decision
/// 120, "Signed messages after the handshake").
#[tokio::test]
async fn a_report_sent_again_on_its_connection_closes_it_as_a_sequence_error() {
    let hub = keeping_reports(1);
    let identity = approved(&hub).await;
    let connector = Arc::new(Watching {
        hub: Some(hub.pairing.clone()),
        twice: true,
        ..Watching::default()
    });
    let (_, mut channel) = connecting(identity, connector.clone())
        .connect_channel(agent_id(1), hostname(1), None, None)
        .await
        .unwrap();
    channel.send_report(&one_report()).await.unwrap();
    assert_eq!(
        *connector.closes.lock().unwrap(),
        [crate::pairing::SEQUENCE_ERROR]
    );
}

/// A report unlike the one the hub took at its place closes the connection
/// as `outbox-diverged` (decision 177, §7.2).
#[tokio::test]
async fn a_report_unlike_the_one_taken_at_its_place_closes_as_outbox_diverged() {
    let hub = keeping_reports(1);
    let identity = approved(&hub).await;
    let connector = Arc::new(Watching {
        hub: Some(hub.pairing.clone()),
        ..Watching::default()
    });
    let taken = one_report();
    let (_, mut channel) = connecting(identity, connector.clone())
        .connect_channel(
            agent_id(1),
            hostname(1),
            None,
            Some(domain::fleet::OutboxPosition {
                epoch: taken.epoch,
                next: domain::fleet::ReportSeq::new(2).unwrap(),
            }),
        )
        .await
        .unwrap();
    channel.send_report(&taken).await.unwrap();
    channel.receive_ack().await.unwrap();
    let mut unlike = taken;
    unlike.report.happening = domain::fleet::Happening::Succeeded;
    let _ = channel.send_report(&unlike).await;
    assert_eq!(
        *connector.closes.lock().unwrap(),
        [crate::pairing::OUTBOX_DIVERGED]
    );
}

/// A connection goes on past the `Welcome`, taking the agent's reports,
/// only for an agent a person approved and on a hub that keeps reports;
/// only then does the transport hold it open past the handshake (§7.2).
#[tokio::test]
async fn a_connection_syncs_only_for_an_approved_agent_on_a_hub_that_keeps_reports() {
    let keeping = hub_with(1, |pairing| {
        pairing.with_inbox(Arc::new(crate::fakes::InMemoryReportInbox::default()))
    });
    let identity = paired(&keeping, 1).await;
    assert_eq!(
        syncing_after(&keeping, identity.clone()).await,
        [false, false, false]
    );
    let waiting = keeping.registry.agent(agent_id(1)).await.unwrap().unwrap();
    keeping.pairing.approve(&waiting).await.unwrap().unwrap();
    assert_eq!(
        syncing_after(&keeping, identity).await,
        [false, false, true]
    );

    let keeping_none = hub(2);
    let identity = paired(&keeping_none, 1).await;
    let waiting = keeping_none
        .registry
        .agent(agent_id(1))
        .await
        .unwrap()
        .unwrap();
    keeping_none
        .pairing
        .approve(&waiting)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        syncing_after(&keeping_none, identity).await,
        [false, false, false]
    );
}
