//! Tests of approving, rejecting and removing an agent.

use super::*;

#[tokio::test]
async fn on_loopback_the_fingerprint_approves_the_agent_under_the_key_compared_once() {
    let daemon = Daemon::hub(false);
    let waiting = agent(2, "laptop", false, now());
    // The hub key is made while no agent is registered, as on a real hub.
    let fingerprint = daemon.fingerprint().await;
    daemon.registry.hold(waiting.clone());
    let response = daemon
        .send(approve(LOOPBACK, &[], &waiting, &fingerprint))
        .await;
    assert_eq!(response.status(), StatusCode::OK);
    let answered: api::HubAgentDto = serde_json::from_value(json(response).await).unwrap();
    assert_eq!(answered.status, api::AgentStatusDto::Approved);
    assert_eq!(answered.hostname, "laptop");
    assert_eq!(answered.key, waiting.key.to_hex());
    let kept = daemon.registry.agent(waiting.agent_id).await.unwrap();
    assert!(kept.is_some_and(|kept| !kept.is_pending()));
    let again = daemon
        .send(approve(LOOPBACK, &[], &waiting, &fingerprint))
        .await;
    assert_eq!(
        refusal(again).await,
        (StatusCode::CONFLICT, "machine-approved-already".to_owned())
    );
}

#[tokio::test]
async fn an_agent_or_key_that_never_paired_is_unknown_and_approves_nothing() {
    let daemon = Daemon::hub(false);
    let waiting = agent(2, "laptop", false, now());
    // The hub key is made while no agent is registered, as on a real hub.
    let fingerprint = daemon.fingerprint().await;
    daemon.registry.hold(waiting.clone());
    let other_key = AgentRecord {
        key: agent(3, "laptop", false, now()).key,
        ..waiting.clone()
    };
    let never = agent(4, "desktop", false, now());
    for asked in [&other_key, &never] {
        assert_eq!(
            refusal(
                daemon
                    .send(approve(LOOPBACK, &[], asked, &fingerprint))
                    .await
            )
            .await,
            (StatusCode::NOT_FOUND, "machine-unknown".to_owned())
        );
    }
    let body = serde_json::json!({ "key": waiting.key.to_hex(), "confirmation": fingerprint });
    let not_an_id = api::machine_approval_path("laptop");
    let not_an_id = build(Method::POST, &not_an_id, LOOPBACK, &[], &body.to_string());
    assert_eq!(
        refusal(daemon.send(not_an_id).await).await,
        (StatusCode::NOT_FOUND, "machine-unknown".to_owned())
    );
    let path = api::machine_approval_path(&waiting.agent_id.as_uuid().to_string());
    let not_a_key = serde_json::json!({ "key": "laptop", "confirmation": fingerprint }).to_string();
    let not_a_key = build(Method::POST, &path, LOOPBACK, &[], &not_a_key);
    assert_eq!(
        refusal(daemon.send(not_a_key).await).await,
        (StatusCode::BAD_REQUEST, "invalid-body".to_owned())
    );
    let kept = daemon.registry.agent(waiting.agent_id).await.unwrap();
    assert!(kept.is_some_and(|kept| kept.is_pending()));
}

#[tokio::test]
async fn an_approval_is_confirmed_as_a_token_is() {
    let daemon = Daemon::hub(false);
    let waiting = agent(2, "laptop", false, now());
    // The hub key is made while no agent is registered, as on a real hub.
    let fingerprint = daemon.fingerprint().await;
    daemon.registry.hold(waiting.clone());
    // Nothing typed, too: no sitting stands beyond loopback with sign-in
    // off, and the page says to set an admin password.
    for confirmation in [fingerprint.as_str(), ""] {
        assert_eq!(
            refusal(
                daemon
                    .send(approve(REMOTE, &[], &waiting, confirmation))
                    .await
            )
            .await,
            (StatusCode::FORBIDDEN, "pairing-needs-sign-in".to_owned()),
            "confirmed by {confirmation:?}"
        );
    }
    let wrong = if fingerprint == "0000-0000-0000-0000-0000" {
        "1111-1111-1111-1111-1111"
    } else {
        "0000-0000-0000-0000-0000"
    };
    let former_key_id = daemon.former_key_id().await;
    for wrong in [wrong, former_key_id.as_str()] {
        assert_eq!(
            refusal(daemon.send(approve(LOOPBACK, &[], &waiting, wrong)).await).await,
            (StatusCode::FORBIDDEN, "step-up-failed".to_owned()),
            "{wrong}"
        );
    }
    let kept = daemon.registry.agent(waiting.agent_id).await.unwrap();
    assert!(kept.is_some_and(|kept| kept.is_pending()));
}

#[tokio::test]
async fn with_sign_in_on_only_a_session_lists_or_approves_and_confirms_with_the_password() {
    let daemon = Daemon::hub(true);
    let waiting = agent(2, "laptop", false, now());
    // The hub key is made while no agent is registered, as on a real hub.
    daemon.pairing.as_ref().unwrap().hub_key().await.unwrap();
    daemon.registry.hold(waiting.clone());
    for path in [api::HUB_MACHINES_PATH, api::HUB_DASHBOARD_PATH] {
        let list = build(Method::GET, path, LOOPBACK, &[], "");
        assert_eq!(daemon.send(list).await.status(), StatusCode::UNAUTHORIZED);
    }
    let unsigned = daemon
        .send(approve(LOOPBACK, &[], &waiting, PASSWORD))
        .await;
    assert_eq!(unsigned.status(), StatusCode::UNAUTHORIZED);
    let created = daemon
        .access
        .as_ref()
        .unwrap()
        .create_api_token(
            ApiTokenLabel::new("assistant".to_owned()).unwrap(),
            TokenPermissions::new(Permission::ALL.iter().fold(Permissions::NONE, |held, row| {
                held.with(*row, Some(row.level())).unwrap()
            }))
            .unwrap(),
        )
        .await
        .unwrap();
    let bearer = [("authorization", format!("Bearer {}", created.text.expose()))];
    for request in [
        build(Method::GET, api::HUB_MACHINES_PATH, LOOPBACK, &bearer, ""),
        build(Method::GET, api::HUB_DASHBOARD_PATH, LOOPBACK, &bearer, ""),
        approve(LOOPBACK, &bearer, &waiting, PASSWORD),
    ] {
        assert_eq!(
            refusal(daemon.send(request).await).await,
            (StatusCode::FORBIDDEN, "api-token-permission".to_owned())
        );
    }
    let session = daemon.signed_in().await;
    let wrong = daemon
        .send(approve(REMOTE, &session, &waiting, "not-it"))
        .await;
    assert_eq!(
        refusal(wrong).await,
        (StatusCode::FORBIDDEN, "step-up-failed".to_owned())
    );
    let peer = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 12));
    let approved = daemon
        .send(approve(peer, &session, &waiting, PASSWORD))
        .await;
    assert_eq!(approved.status(), StatusCode::OK);
}

fn reject(peer: IpAddr, headers: &[(&str, String)], agent: &AgentRecord) -> Request {
    let body = serde_json::json!({ "key": agent.key.to_hex() });
    let path = api::machine_rejection_path(&agent.agent_id.as_uuid().to_string());
    build(Method::POST, &path, peer, headers, &body.to_string())
}

#[tokio::test]
async fn on_loopback_a_waiting_or_approved_agent_is_removed_under_its_key_once() {
    let daemon = Daemon::hub(false);
    let approved = agent(1, "macbook", true, now());
    let waiting = agent(2, "laptop", false, now());
    daemon.registry.hold(approved.clone());
    daemon.registry.hold(waiting.clone());
    let rekeyed = AgentRecord {
        key: domain::fleet::PublicKey::from_bytes([0x55; 32]).unwrap(),
        ..approved.clone()
    };
    assert_eq!(
        refusal(daemon.send(remove(LOOPBACK, &[], &rekeyed)).await).await,
        (StatusCode::NOT_FOUND, "machine-unknown".to_owned()),
        "another key removes nothing"
    );
    for removed in [&approved, &waiting] {
        let response = daemon.send(remove(LOOPBACK, &[], removed)).await;
        assert_eq!(response.status(), StatusCode::NO_CONTENT);
        let kept = daemon.registry.agent(removed.agent_id).await.unwrap();
        assert_eq!(kept, None);
        let tombstone = daemon.registry.tombstone(removed.agent_id).await.unwrap();
        assert_eq!(tombstone.map(|kept| kept.key), Some(removed.key));
        assert_eq!(
            refusal(daemon.send(remove(LOOPBACK, &[], removed)).await).await,
            (StatusCode::NOT_FOUND, "machine-unknown".to_owned())
        );
    }
    let not_an_id = api::machine_removal_path("laptop");
    let body = serde_json::json!({ "key": waiting.key.to_hex() }).to_string();
    let not_an_id = build(Method::POST, &not_an_id, LOOPBACK, &[], &body);
    assert_eq!(
        refusal(daemon.send(not_an_id).await).await,
        (StatusCode::NOT_FOUND, "machine-unknown".to_owned())
    );
    let path = api::machine_removal_path(&waiting.agent_id.as_uuid().to_string());
    for body in [
        r#"{"key":"laptop"}"#,
        r#"{"key":"aa","confirmation":"x"}"#,
        "",
    ] {
        let bad = build(Method::POST, &path, LOOPBACK, &[], body);
        assert_eq!(
            refusal(daemon.send(bad).await).await,
            (StatusCode::BAD_REQUEST, "invalid-body".to_owned()),
            "{body:?}"
        );
    }
}

/// A rejection takes a waiting agent, and leaves one another tab approved
/// in between approved, with no tombstone: only a removal takes it.
#[tokio::test]
async fn a_rejection_takes_a_waiting_agent_and_leaves_an_approved_one() {
    let daemon = Daemon::hub(false);
    let approved = agent(1, "macbook", true, now());
    let waiting = agent(2, "laptop", false, now());
    daemon.registry.hold(approved.clone());
    daemon.registry.hold(waiting.clone());
    assert_eq!(
        refusal(daemon.send(reject(LOOPBACK, &[], &approved)).await).await,
        (StatusCode::CONFLICT, "machine-approved-already".to_owned())
    );
    let kept = daemon.registry.agent(approved.agent_id).await.unwrap();
    assert_eq!(kept, Some(approved.clone()));
    let tombstone = daemon.registry.tombstone(approved.agent_id).await.unwrap();
    assert_eq!(tombstone, None);
    let rejected = daemon.send(reject(LOOPBACK, &[], &waiting)).await;
    assert_eq!(rejected.status(), StatusCode::NO_CONTENT);
    assert_eq!(daemon.registry.agent(waiting.agent_id).await.unwrap(), None);
    assert_eq!(
        refusal(daemon.send(reject(LOOPBACK, &[], &waiting)).await).await,
        (StatusCode::NOT_FOUND, "machine-unknown".to_owned())
    );
    assert_eq!(
        refusal(daemon.send(reject(REMOTE, &[], &approved)).await).await,
        (StatusCode::FORBIDDEN, "pairing-needs-sign-in".to_owned())
    );
}

#[tokio::test]
async fn beyond_loopback_with_sign_in_off_no_agent_is_removed() {
    let daemon = Daemon::hub(false);
    let waiting = agent(2, "laptop", false, now());
    daemon.registry.hold(waiting.clone());
    assert_eq!(
        refusal(daemon.send(remove(REMOTE, &[], &waiting)).await).await,
        (StatusCode::FORBIDDEN, "pairing-needs-sign-in".to_owned())
    );
    assert!(
        daemon
            .registry
            .agent(waiting.agent_id)
            .await
            .unwrap()
            .is_some()
    );
}

#[tokio::test]
async fn with_sign_in_on_only_a_session_removes_and_without_a_step_up() {
    let daemon = Daemon::hub(true);
    let waiting = agent(2, "laptop", false, now());
    daemon.registry.hold(waiting.clone());
    let unsigned = daemon.send(remove(LOOPBACK, &[], &waiting)).await;
    assert_eq!(unsigned.status(), StatusCode::UNAUTHORIZED);
    let created = daemon
        .access
        .as_ref()
        .unwrap()
        .create_api_token(
            ApiTokenLabel::new("assistant".to_owned()).unwrap(),
            TokenPermissions::new(Permission::ALL.iter().fold(Permissions::NONE, |held, row| {
                held.with(*row, Some(row.level())).unwrap()
            }))
            .unwrap(),
        )
        .await
        .unwrap();
    let bearer = [("authorization", format!("Bearer {}", created.text.expose()))];
    assert_eq!(
        refusal(daemon.send(remove(LOOPBACK, &bearer, &waiting)).await).await,
        (StatusCode::FORBIDDEN, "api-token-permission".to_owned())
    );
    let session = daemon.signed_in().await;
    let removed = daemon.send(remove(REMOTE, &session, &waiting)).await;
    assert_eq!(removed.status(), StatusCode::NO_CONTENT);
}

/// Machine `n`, paired with the token whose text is `token`, through the
/// daemon's hub.
async fn pair_with(daemon: &Daemon, token: &str, n: u8, hostname: &str) -> AgentRecord {
    let token = domain::fleet::PairingToken::parse(token).unwrap();
    let agent_id = AgentId::from_uuid(Uuid::from_bytes([n; 16]));
    let pairing = app::pairing::AgentPairing::new(
        Arc::new(InMemoryIdentity::default()),
        Arc::new(FakeSigning),
        Arc::new(SeededRandom::new(9_000 + u64::from(n))),
        Arc::new(app::fakes::InMemoryLeaseCache::default()),
        Arc::new(app::fakes::InMemoryOutbox::new(
            domain::fleet::OutboxEpoch::from_uuid(domain::Uuid::nil()),
        )),
        clock(),
        Arc::new(app::fakes::InMemoryDriveFlush::default()),
    );
    app::pairing::PairWithHub::new(
        pairing,
        Arc::new(app::fakes::LoopbackHubConnector::to(Arc::clone(
            daemon.pairing.as_ref().unwrap(),
        ))),
    )
    .pair(token, agent_id, Hostname::parse(hostname).unwrap(), None)
    .await
    .unwrap();
    daemon.registry.agent(agent_id).await.unwrap().unwrap()
}

#[tokio::test]
async fn the_password_that_made_a_token_approves_its_machine_in_that_session_alone() {
    let daemon = Daemon::hub(true);
    let session = daemon.signed_in().await;
    let made = daemon.send(make(LOOPBACK, &session, &ask(PASSWORD))).await;
    assert_eq!(made.status(), StatusCode::CREATED);
    let made: api::PairingTokenDto = serde_json::from_value(json(made).await).unwrap();
    let waiting = pair_with(&daemon, &made.token, 2, "laptop").await;
    // Another session has no sitting of its own, and leaves this one be.
    let other = daemon.signed_in().await;
    assert_eq!(
        refusal(daemon.send(approve(LOOPBACK, &other, &waiting, "")).await).await,
        (StatusCode::FORBIDDEN, "step-up-failed".to_owned())
    );
    let approved = daemon.send(approve(REMOTE, &session, &waiting, "")).await;
    assert_eq!(approved.status(), StatusCode::OK);
    let kept = daemon.registry.agent(waiting.agent_id).await.unwrap();
    assert!(kept.is_some_and(|kept| !kept.is_pending()));
}

/// Approving a machine held after leaving its previous hub answers it with
/// its hold and when that ends, as the list does, the hold running on
/// after the approval (#2078).
#[tokio::test]
async fn approving_a_held_machine_answers_it_with_its_hold() {
    use app::ports::OwnershipRegistry as _;
    let daemon = Daemon::hub(false);
    let waiting = agent(2, "laptop", false, now());
    // The hub key is made while no agent is registered, as on a real hub.
    let fingerprint = daemon.fingerprint().await;
    daemon.registry.hold(waiting.clone());
    let until = Timestamp::from_second(1_800_003_600).unwrap();
    daemon
        .owners
        .hear_hold_after_leaving(waiting.agent_id, until, now())
        .await
        .unwrap();
    let response = daemon
        .send(approve(LOOPBACK, &[], &waiting, &fingerprint))
        .await;
    assert_eq!(response.status(), StatusCode::OK);
    let answered: api::HubAgentDto = serde_json::from_value(json(response).await).unwrap();
    assert_eq!(
        answered.held_after_leaving,
        Some(api::HeldAfterLeavingDto {
            until: until.to_string(),
            held_for: 3_600,
        })
    );
}

/// Machine `n` waiting after a recovery from the Recovery Kit under the
/// name `hostname`, taken in at `at`, as the record a person sees in its
/// row: its machine ID and key.
pub(super) async fn waiting_after_recovery(
    daemon: &Daemon,
    n: u8,
    hostname: &str,
    at: Timestamp,
) -> AgentRecord {
    let record = agent(n, hostname, false, at);
    let taken = daemon
        .registry
        .take_intake(
            &domain::fleet::IntakeRequest {
                agent_id: record.agent_id,
                key: record.key,
                hostname: record.hostname.clone(),
                kind: domain::fleet::BindingKind::TlsExporter,
                from: domain::fleet::IntakeFrom::Proxied,
                counter: 1,
                machine: None,
            },
            at,
        )
        .await
        .unwrap();
    assert!(taken.decided.is_ok(), "{taken:?}");
    record
}

/// A machine waiting after a recovery is approved on the hub's page by its
/// machine ID and key, as a paired one is, through the same route and
/// step-up: the hub answers it approved and keeps it in its registry, and
/// it no longer waits.
#[tokio::test]
async fn a_machine_waiting_after_a_recovery_is_approved_by_its_machine_id_and_key() {
    let daemon = Daemon::hub(false);
    let fingerprint = daemon.fingerprint().await;
    let waiting = waiting_after_recovery(&daemon, 2, "laptop", now()).await;
    let response = daemon
        .send(approve(LOOPBACK, &[], &waiting, &fingerprint))
        .await;
    assert_eq!(response.status(), StatusCode::OK);
    let answered: api::HubAgentDto = serde_json::from_value(json(response).await).unwrap();
    assert_eq!(answered.status, api::AgentStatusDto::Approved);
    assert_eq!(answered.hostname, "laptop");
    assert_eq!(answered.key, waiting.key.to_hex());
    assert!(!answered.recovered, "approved, it waits no more");
    let kept = daemon.registry.agent(waiting.agent_id).await.unwrap();
    assert!(kept.is_some_and(|kept| !kept.is_pending()));
    assert_eq!(daemon.registry.intake(now()).await.unwrap().entries, []);
}

/// A waiting machine whose name a registered machine holds is refused on
/// the page with `waiting-name-taken`, a code of its own, not pairing's
/// `hostname-taken`: it names the machine holding the name, with when the
/// hub last heard from it as an instant the page writes as it writes its
/// other times, and the waiting machine stays waiting.
#[tokio::test]
async fn approving_a_waiting_machine_whose_name_is_taken_is_refused_naming_the_holder() {
    let daemon = Daemon::hub(false);
    let fingerprint = daemon.fingerprint().await;
    let holder = agent(1, "Laptop", true, now());
    daemon.registry.hold(holder.clone());
    let waiting = waiting_after_recovery(&daemon, 2, "laptop", now()).await;
    let response = daemon
        .send(approve(LOOPBACK, &[], &waiting, &fingerprint))
        .await;
    assert_eq!(response.status(), StatusCode::CONFLICT);
    let body: api::ErrorDto = serde_json::from_value(json(response).await).unwrap();
    assert_eq!(body.code, api::ErrorCode::WaitingNameTaken, "{body:?}");
    assert_eq!(
        body.args,
        std::collections::BTreeMap::from([
            ("holder".to_owned(), api::MsgArg::Text("Laptop".to_owned())),
            (
                "last_seen".to_owned(),
                api::MsgArg::Timestamp {
                    utc_ms: holder.last_seen.as_millisecond(),
                    zone: None,
                }
            ),
        ])
    );
    let still = daemon.registry.intake(now()).await.unwrap();
    assert_eq!(still.entries.len(), 1);
}

/// Rejecting or removing a machine waiting after a recovery, by its
/// machine ID and key, drops it with no tombstone and answers as for a
/// paired one; under another key it is unknown and stays.
#[tokio::test]
async fn rejecting_or_removing_a_waiting_machine_drops_it_and_keeps_no_tombstone() {
    let daemon = Daemon::hub(false);
    let laptop = waiting_after_recovery(&daemon, 2, "laptop", now()).await;
    let nas = waiting_after_recovery(&daemon, 3, "nas", now()).await;
    let rekeyed = AgentRecord {
        key: agent(4, "laptop", false, now()).key,
        ..laptop.clone()
    };
    assert_eq!(
        refusal(daemon.send(reject(LOOPBACK, &[], &rekeyed)).await).await,
        (StatusCode::NOT_FOUND, "machine-unknown".to_owned()),
        "another key rejects nothing"
    );
    let rejected = daemon.send(reject(LOOPBACK, &[], &laptop)).await;
    assert_eq!(rejected.status(), StatusCode::NO_CONTENT);
    let removed = daemon.send(remove(LOOPBACK, &[], &nas)).await;
    assert_eq!(removed.status(), StatusCode::NO_CONTENT);
    assert_eq!(daemon.registry.intake(now()).await.unwrap().entries, []);
    for gone in [&laptop, &nas] {
        assert_eq!(
            daemon.registry.tombstone(gone.agent_id).await.unwrap(),
            None
        );
        assert_eq!(daemon.registry.agent(gone.agent_id).await.unwrap(), None);
    }
    assert_eq!(
        refusal(daemon.send(reject(LOOPBACK, &[], &laptop)).await).await,
        (StatusCode::NOT_FOUND, "machine-unknown".to_owned())
    );
}

/// Approving a machine whose connection the hub refuses answers it with
/// that refusal, as the list does (#2031).
#[tokio::test]
async fn approving_a_refused_machine_answers_it_with_its_refusal() {
    let daemon = Daemon::hub(false);
    let waiting = agent(2, "laptop", false, now());
    let fingerprint = daemon.fingerprint().await;
    daemon.registry.hold(waiting.clone());
    let pairing = daemon.pairing.clone().unwrap();
    let mut session = pairing
        .session(None, domain::fleet::IntakeFrom::Proxied)
        .await
        .unwrap();
    let connect = api::sync::AgentFrame::Connect {
        reads: None,
        machine_id: waiting.agent_id.as_uuid().hyphenated().to_string(),
        machine_nonce: "A".repeat(43),
        binding_kind: 0,
        machine_version: Some("0.4.0".to_owned()),
    };
    pairing.step(&mut session, &connect).await;
    pairing
        .unreadable(&mut session, r#"{"type":"proof"}"#)
        .await;
    let response = daemon
        .send(approve(LOOPBACK, &[], &waiting, &fingerprint))
        .await;
    assert_eq!(response.status(), StatusCode::OK);
    let answered: api::HubAgentDto = serde_json::from_value(json(response).await).unwrap();
    let refused = answered.refused_connection.expect("the refusal");
    assert_eq!(refused.machine_version.as_deref(), Some("0.4.0"));
    assert_eq!(refused.older, api::RefusedOlderDto::Machine);
}
