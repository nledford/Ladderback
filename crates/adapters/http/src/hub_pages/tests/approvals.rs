//! Tests of approving several machines waiting after a recovery in one
//! list, with one step-up, all or none (decision 185, item 4), through the
//! daemon's whole router and its request checks.

use std::collections::BTreeMap;
use std::time::Duration;

use app::ports::EventBus as _;
use axum::http::header::CONTENT_TYPE;
use futures::StreamExt as _;

use super::approval::waiting_after_recovery;
use super::*;

/// The page's ask for `chosen`, in that order, confirmed by `confirmation`.
fn approve_list(
    peer: IpAddr,
    headers: &[(&str, String)],
    chosen: &[&AgentRecord],
    confirmation: &str,
) -> Request {
    let machines: Vec<_> = chosen
        .iter()
        .map(|agent| {
            serde_json::json!({
                "machine-id": agent.agent_id.as_uuid().to_string(),
                "key": agent.key.to_hex(),
            })
        })
        .collect();
    let body = serde_json::json!({ "machines": machines, "confirmation": confirmation });
    send_list(peer, headers, &body)
}

fn send_list(peer: IpAddr, headers: &[(&str, String)], body: &serde_json::Value) -> Request {
    build(
        Method::POST,
        api::MACHINE_APPROVALS_PATH,
        peer,
        headers,
        &body.to_string(),
    )
}

/// The machine IDs and keys of the machines waiting.
async fn still_waiting(daemon: &Daemon) -> Vec<(AgentId, String)> {
    daemon
        .registry
        .intake(now())
        .await
        .unwrap()
        .entries
        .iter()
        .map(|entry| (entry.agent_id, entry.key.to_hex()))
        .collect()
}

fn under(agents: &[&AgentRecord]) -> Vec<(AgentId, String)> {
    agents
        .iter()
        .map(|agent| (agent.agent_id, agent.key.to_hex()))
        .collect()
}

/// The code and arguments of a refusal.
async fn refused_with(response: Response) -> (StatusCode, api::ErrorDto) {
    let status = response.status();
    let body = serde_json::from_value(json(response).await).unwrap();
    (status, body)
}

/// Waits until `done` holds.
async fn until(done: impl Fn() -> bool) {
    while !done() {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

/// The chosen machines are approved together, and answered approved in the
/// order the page sent them, with no hold read: a waiting machine never
/// told the hub of one.
#[tokio::test]
async fn waiting_machines_are_approved_in_one_list_and_answered_in_the_order_sent() {
    let daemon = Daemon::hub(false);
    let fingerprint = daemon.fingerprint().await;
    let laptop = waiting_after_recovery(&daemon, 2, "laptop", now()).await;
    let nas = waiting_after_recovery(&daemon, 3, "nas", now()).await;
    let response = daemon
        .send(approve_list(LOOPBACK, &[], &[&nas, &laptop], &fingerprint))
        .await;
    assert_eq!(response.status(), StatusCode::OK);
    let answered: api::HubAgentsDto = serde_json::from_value(json(response).await).unwrap();
    let shown: Vec<_> = answered
        .machines
        .iter()
        .map(|machine| {
            (
                machine.machine_id.clone(),
                machine.hostname.clone(),
                machine.key.clone(),
                machine.status,
                machine.held_after_leaving.clone(),
                machine.recovered,
            )
        })
        .collect();
    let approved = |agent: &AgentRecord| {
        (
            agent.agent_id.as_uuid().to_string(),
            agent.hostname.as_str().to_owned(),
            agent.key.to_hex(),
            api::AgentStatusDto::Approved,
            None,
            false,
        )
    };
    assert_eq!(shown, [approved(&nas), approved(&laptop)]);
    for agent in [&laptop, &nas] {
        let kept = daemon.registry.agent(agent.agent_id).await.unwrap();
        assert!(kept.is_some_and(|kept| !kept.is_pending()), "{agent:?}");
    }
    assert_eq!(still_waiting(&daemon).await, []);
}

/// A list the hub can't take is refused `invalid-body` before anything is
/// approved: none chosen, more than 20, one machine twice, one machine ID
/// under two keys, a machine ID or key that isn't one, or a field the
/// request doesn't have.
#[tokio::test]
async fn a_list_the_hub_cant_take_is_invalid_body_and_approves_nothing() {
    let daemon = Daemon::hub(false);
    let fingerprint = daemon.fingerprint().await;
    let laptop = waiting_after_recovery(&daemon, 2, "laptop", now()).await;
    let nas = waiting_after_recovery(&daemon, 3, "nas", now()).await;
    let laptop_id = laptop.agent_id.as_uuid().to_string();
    let twenty_one: Vec<AgentRecord> = (10..31)
        .map(|n| agent(n, &format!("m{n}"), false, now()))
        .collect();
    let other_key = AgentRecord {
        key: nas.key,
        ..laptop.clone()
    };
    let lists = [
        approve_list(LOOPBACK, &[], &[], &fingerprint),
        approve_list(
            LOOPBACK,
            &[],
            &twenty_one.iter().collect::<Vec<_>>(),
            &fingerprint,
        ),
        approve_list(LOOPBACK, &[], &[&laptop, &laptop], &fingerprint),
        approve_list(LOOPBACK, &[], &[&laptop, &other_key], &fingerprint),
        send_list(
            LOOPBACK,
            &[],
            &serde_json::json!({
                "machines": [{ "machine-id": "laptop", "key": laptop.key.to_hex() }],
                "confirmation": fingerprint,
            }),
        ),
        send_list(
            LOOPBACK,
            &[],
            &serde_json::json!({
                "machines": [{ "machine-id": laptop_id, "key": "laptop" }],
                "confirmation": fingerprint,
            }),
        ),
        send_list(
            LOOPBACK,
            &[],
            &serde_json::json!({
                "machines": [{ "machine-id": laptop_id, "key": laptop.key.to_hex() }],
                "confirmation": fingerprint,
                "all": true,
            }),
        ),
    ];
    for (n, list) in lists.into_iter().enumerate() {
        assert_eq!(
            refusal(daemon.send(list).await).await,
            (StatusCode::BAD_REQUEST, "invalid-body".to_owned()),
            "list {n}"
        );
    }
    assert_eq!(still_waiting(&daemon).await, under(&[&laptop, &nas]));
    let twenty: Vec<&AgentRecord> = twenty_one.iter().take(20).collect();
    assert_eq!(
        refusal(
            daemon
                .send(approve_list(LOOPBACK, &[], &twenty, &fingerprint))
                .await
        )
        .await,
        (StatusCode::CONFLICT, "approval-not-waiting".to_owned()),
        "20 machines are a list the hub decides on"
    );
}

/// A list holding a machine that no longer waits is refused naming that
/// machine's ID, and nothing is approved.
#[tokio::test]
async fn a_list_holding_a_machine_that_no_longer_waits_names_it() {
    let daemon = Daemon::hub(false);
    let fingerprint = daemon.fingerprint().await;
    let laptop = waiting_after_recovery(&daemon, 2, "laptop", now()).await;
    let gone = agent(4, "nas", false, now());
    let (status, body) = refused_with(
        daemon
            .send(approve_list(LOOPBACK, &[], &[&laptop, &gone], &fingerprint))
            .await,
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body.code, api::ErrorCode::ApprovalNotWaiting, "{body:?}");
    assert_eq!(
        body.args,
        BTreeMap::from([(
            "machine_id".to_owned(),
            api::MsgArg::Text(gone.agent_id.as_uuid().to_string())
        )])
    );
    assert_eq!(still_waiting(&daemon).await, under(&[&laptop]));
    assert_eq!(daemon.registry.agents().await.unwrap(), []);
}

/// A list holding two machines under one name is refused naming the later
/// one, and nothing is approved.
#[tokio::test]
async fn a_list_holding_two_machines_under_one_name_names_the_later() {
    let daemon = Daemon::hub(false);
    let fingerprint = daemon.fingerprint().await;
    let laptop = waiting_after_recovery(&daemon, 2, "laptop", now()).await;
    let stranger = waiting_after_recovery(&daemon, 5, "Laptop", now()).await;
    let (status, body) = refused_with(
        daemon
            .send(approve_list(
                LOOPBACK,
                &[],
                &[&laptop, &stranger],
                &fingerprint,
            ))
            .await,
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(
        body.code,
        api::ErrorCode::ApprovalSelectionShared,
        "{body:?}"
    );
    assert_eq!(
        body.args,
        BTreeMap::from([(
            "hostname".to_owned(),
            api::MsgArg::Text("Laptop".to_owned())
        )])
    );
    assert_eq!(still_waiting(&daemon).await, under(&[&laptop, &stranger]));
    assert_eq!(daemon.registry.agents().await.unwrap(), []);
}

/// A list holding a machine whose name a registered machine holds is
/// refused naming the waiting machine by its ID and name, and the holder
/// with when the hub last heard from it, and nothing is approved.
#[tokio::test]
async fn a_list_holding_a_machine_whose_name_is_taken_names_it_and_the_holder() {
    let daemon = Daemon::hub(false);
    let fingerprint = daemon.fingerprint().await;
    let holder = agent(1, "NAS", true, now());
    daemon.registry.hold(holder.clone());
    let laptop = waiting_after_recovery(&daemon, 2, "laptop", now()).await;
    let nas = waiting_after_recovery(&daemon, 3, "nas", now()).await;
    let (status, body) = refused_with(
        daemon
            .send(approve_list(LOOPBACK, &[], &[&laptop, &nas], &fingerprint))
            .await,
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body.code, api::ErrorCode::ApprovalNameTaken, "{body:?}");
    assert_eq!(
        body.args,
        BTreeMap::from([
            (
                "machine_id".to_owned(),
                api::MsgArg::Text(nas.agent_id.as_uuid().to_string())
            ),
            ("hostname".to_owned(), api::MsgArg::Text("nas".to_owned())),
            ("holder".to_owned(), api::MsgArg::Text("NAS".to_owned())),
            (
                "last_seen".to_owned(),
                api::MsgArg::Timestamp {
                    utc_ms: holder.last_seen.as_millisecond(),
                    zone: None,
                }
            ),
        ])
    );
    assert_eq!(still_waiting(&daemon).await, under(&[&laptop, &nas]));
    assert_eq!(daemon.registry.agents().await.unwrap(), [holder]);
}

/// A list is confirmed as a single approval is: beyond loopback with
/// sign-in off nothing helps, and a wrong or empty confirmation fails.
#[tokio::test]
async fn a_list_is_confirmed_as_a_single_approval_is() {
    let daemon = Daemon::hub(false);
    let fingerprint = daemon.fingerprint().await;
    let laptop = waiting_after_recovery(&daemon, 2, "laptop", now()).await;
    assert_eq!(
        refusal(
            daemon
                .send(approve_list(REMOTE, &[], &[&laptop], &fingerprint))
                .await
        )
        .await,
        (StatusCode::FORBIDDEN, "pairing-needs-sign-in".to_owned())
    );
    let wrong = if fingerprint == "0000-0000-0000-0000-0000" {
        "1111-1111-1111-1111-1111"
    } else {
        "0000-0000-0000-0000-0000"
    };
    for confirmation in [wrong, ""] {
        assert_eq!(
            refusal(
                daemon
                    .send(approve_list(LOOPBACK, &[], &[&laptop], confirmation))
                    .await
            )
            .await,
            (StatusCode::FORBIDDEN, "step-up-failed".to_owned()),
            "confirmed by {confirmation:?}"
        );
    }
    assert_eq!(still_waiting(&daemon).await, under(&[&laptop]));
    let approved = daemon
        .send(approve_list(LOOPBACK, &[], &[&laptop], &fingerprint))
        .await;
    assert_eq!(approved.status(), StatusCode::OK);
}

/// A daemon not serving as a hub answers the list's path as an unknown
/// one.
#[tokio::test]
async fn a_daemon_not_serving_as_a_hub_answers_the_lists_path_as_unknown() {
    let daemon = Daemon::not_a_hub();
    let laptop = agent(2, "laptop", false, now());
    assert_eq!(
        refusal(
            daemon
                .send(approve_list(LOOPBACK, &[], &[&laptop], "0000"))
                .await
        )
        .await,
        (StatusCode::NOT_FOUND, "route-unknown".to_owned())
    );
}

/// With sign-in on, the list's route takes only a session's request, with
/// its CSRF token, from the page's own origin, as JSON: an API token with
/// every permission is refused too, and nothing is approved until the
/// session's own request with the admin password.
#[tokio::test]
async fn with_sign_in_on_only_a_sessions_own_request_approves_a_list() {
    let daemon = Daemon::hub(true);
    daemon.pairing.as_ref().unwrap().hub_key().await.unwrap();
    let laptop = waiting_after_recovery(&daemon, 2, "laptop", now()).await;
    let session = daemon.signed_in().await;
    let [cookie, _] = session.clone();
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
    let unsigned = daemon
        .send(approve_list(LOOPBACK, &[], &[&laptop], PASSWORD))
        .await;
    assert_eq!(unsigned.status(), StatusCode::UNAUTHORIZED);
    let mut foreign = session.to_vec();
    foreign.push(("origin", "http://evil.example".to_owned()));
    let mut plain = approve_list(LOOPBACK, &session, &[&laptop], PASSWORD);
    plain
        .headers_mut()
        .insert(CONTENT_TYPE, "text/plain".parse().unwrap());
    for (request, expected) in [
        (
            approve_list(LOOPBACK, &[cookie], &[&laptop], PASSWORD),
            (StatusCode::FORBIDDEN, "csrf-token-invalid"),
        ),
        (
            approve_list(LOOPBACK, &foreign, &[&laptop], PASSWORD),
            (StatusCode::FORBIDDEN, "origin-not-allowed"),
        ),
        (plain, (StatusCode::UNSUPPORTED_MEDIA_TYPE, "json-required")),
        (
            approve_list(LOOPBACK, &bearer, &[&laptop], PASSWORD),
            (StatusCode::FORBIDDEN, "api-token-permission"),
        ),
    ] {
        assert_eq!(
            refusal(daemon.send(request).await).await,
            (expected.0, expected.1.to_owned())
        );
    }
    assert_eq!(still_waiting(&daemon).await, under(&[&laptop]));
    let approved = daemon
        .send(approve_list(LOOPBACK, &session, &[&laptop], PASSWORD))
        .await;
    assert_eq!(approved.status(), StatusCode::OK);
}

/// A list goes on to its end when the browser that asked goes away midway,
/// as on a reload: every machine is approved and told to the hub's
/// browsers all the same.
#[tokio::test]
async fn a_list_the_browser_abandons_midway_still_approves_and_tells_each_machine() {
    let daemon = Daemon::hub(false);
    let fingerprint = daemon.fingerprint().await;
    let laptop = waiting_after_recovery(&daemon, 2, "laptop", now()).await;
    let nas = waiting_after_recovery(&daemon, 3, "nas", now()).await;
    let mut told = daemon.told.subscribe().await;
    let release = daemon.registry.holds_next_list_approval();
    // Asked until the hub's registry takes the list, then given up.
    tokio::select! {
        response = daemon.send(approve_list(LOOPBACK, &[], &[&laptop, &nas], &fingerprint)) => {
            panic!("answered {} while the registry's answer was held", response.status());
        }
        () = until(|| daemon.registry.list_approval_waits()) => {}
    }
    release.send(()).unwrap();
    let approved = tokio::time::timeout(Duration::from_secs(5), async {
        let mut approved = Vec::new();
        while approved.len() < 2 {
            if let Some(api::UiEvent::MachineApproved { machine, .. }) = told.next().await {
                approved.push(machine);
            }
        }
        approved
    })
    .await
    .expect("every machine is told approved after the request ended");
    assert_eq!(
        approved,
        [laptop, nas].map(|agent| agent.agent_id.as_uuid().to_string())
    );
    assert_eq!(still_waiting(&daemon).await, []);
}

/// A list whose approval stops with a fault of Ladderback's own answers
/// `500 internal-error`, with nothing approved and nothing told, and the
/// hub goes on serving: the same list asked again is approved.
#[tokio::test]
async fn a_list_approval_that_panics_answers_internal_error_and_approves_nothing() {
    let daemon = Daemon::hub(false);
    let fingerprint = daemon.fingerprint().await;
    let laptop = waiting_after_recovery(&daemon, 2, "laptop", now()).await;
    let mut told = daemon.told.subscribe().await;
    daemon.registry.panics_at_next_list_approval();
    assert_eq!(
        refusal(
            daemon
                .send(approve_list(LOOPBACK, &[], &[&laptop], &fingerprint))
                .await
        )
        .await,
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal-error".to_owned()
        )
    );
    assert_eq!(still_waiting(&daemon).await, under(&[&laptop]));
    assert_eq!(daemon.registry.agents().await.unwrap(), []);
    assert!(
        futures::FutureExt::now_or_never(told.next()).is_none(),
        "nothing is told"
    );
    let again = daemon
        .send(approve_list(LOOPBACK, &[], &[&laptop], &fingerprint))
        .await;
    assert_eq!(again.status(), StatusCode::OK);
    assert_eq!(still_waiting(&daemon).await, []);
}
