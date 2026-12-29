//! Tests of the commands the page sends a live machine.

use super::*;

/// A run or a cancel no live machine takes is refused at once by its
/// code, and a body or path that isn't one by its own (decision 176).
#[tokio::test]
async fn a_command_no_live_machine_takes_is_refused_by_its_code() {
    let daemon = Daemon::hub(false);
    let unknown = agent(2, "laptop", true, now());
    assert_eq!(
        refusal(daemon.send(run(LOOPBACK, &[], &unknown, "photos")).await).await,
        (StatusCode::NOT_FOUND, "machine-unknown".to_owned())
    );
    let machine = agent(1, "macbook", true, now());
    daemon.registry.hold(machine.clone());
    for request in [
        run(LOOPBACK, &[], &machine, "photos"),
        cancel(LOOPBACK, &[], &machine),
    ] {
        assert_eq!(
            refusal(daemon.send(request).await).await,
            (StatusCode::CONFLICT, "machine-offline".to_owned())
        );
    }
    let (machine, _older) = live(&daemon, None).await;
    assert_eq!(
        refusal(daemon.send(run(LOOPBACK, &[], &machine, "photos")).await).await,
        (
            StatusCode::CONFLICT,
            "machine-commands-unsupported".to_owned()
        )
    );
    let (machine, _newer) = live(&daemon, Some(Accepts::none())).await;
    assert_eq!(
        refusal(daemon.send(cancel(LOOPBACK, &[], &machine)).await).await,
        (StatusCode::CONFLICT, "machine-commands-off".to_owned())
    );
    for body in [r#"{"plan":"no such plan!"}"#, r#"{"plan":"a","b":1}"#, ""] {
        let path = api::machine_runs_path(&machine.agent_id.as_uuid().to_string());
        let bad = build(Method::POST, &path, LOOPBACK, &[], body);
        assert_eq!(
            refusal(daemon.send(bad).await).await,
            (StatusCode::BAD_REQUEST, "invalid-body".to_owned()),
            "{body:?}"
        );
    }
    let path = api::machine_cancel_path(&machine.agent_id.as_uuid().to_string(), "nightly");
    assert_eq!(
        refusal(
            daemon
                .send(build(Method::POST, &path, LOOPBACK, &[], ""))
                .await
        )
        .await,
        (StatusCode::NOT_FOUND, "operation-unknown".to_owned())
    );
}

/// A run sent to a live machine that doesn't answer in 20 seconds is
/// answered `machine-no-answer`: whether it ran is unknown (decision 176).
#[tokio::test]
async fn a_live_machine_that_doesnt_answer_in_20_seconds_is_no_answer() {
    use futures::StreamExt as _;

    let daemon = Daemon::hub(false);
    let (machine, mut queue) = live(&daemon, Some(Accepts::all())).await;
    let asked = daemon.send(run(LOOPBACK, &[], &machine, "photos"));
    let waited = async {
        let sent = queue.next().await.expect("the hub sent the command");
        let payload = api::sync::RunPlanPayload::from_bytes(&sent.payload).unwrap();
        assert_eq!(payload.plan_id, "photos");
        assert_eq!(payload.session, None, "sign-in is off: no session asked");
        daemon.clock.advance(domain::fleet::COMMAND_ANSWER_WITHIN);
    };
    let (response, ()) = answered_within(asked, waited).await;
    assert_eq!(
        refusal(response).await,
        (StatusCode::GATEWAY_TIMEOUT, "machine-no-answer".to_owned())
    );
}

/// Beyond loopback with sign-in off no command is sent; with sign-in on
/// only a session sends one, with its CSRF token, and the machine hears
/// which session asked, never a token (decision 176, I4).
#[tokio::test]
async fn only_a_session_sends_a_machine_a_command() {
    use futures::StreamExt as _;

    let off = Daemon::hub(false);
    let (machine, mut queue) = live(&off, Some(Accepts::all())).await;
    assert_eq!(
        refusal(off.send(run(REMOTE, &[], &machine, "photos")).await).await,
        (StatusCode::FORBIDDEN, "pairing-needs-sign-in".to_owned())
    );
    assert!(queue.try_recv().is_err(), "nothing was sent");
    let on = Daemon::hub(true);
    let (machine, mut queue) = live(&on, Some(Accepts::all())).await;
    let unsigned = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        on.send(run(LOOPBACK, &[], &machine, "photos")),
    )
    .await
    .expect("an unsigned command is refused within 5 s");
    assert_eq!(unsigned.status(), StatusCode::UNAUTHORIZED);
    let created = on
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
    let token_refused = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        on.send(run(LOOPBACK, &bearer, &machine, "photos")),
    )
    .await
    .expect("a token's command is refused within 5 s");
    assert_eq!(
        refusal(token_refused).await,
        (StatusCode::FORBIDDEN, "api-token-permission".to_owned())
    );
    let session = on.signed_in().await;
    let cookie_only = [session[0].clone()];
    let csrf_refused = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        on.send(cancel(REMOTE, &cookie_only, &machine)),
    )
    .await
    .expect("a changed request without CSRF is refused within 5 s");
    assert_eq!(
        refusal(csrf_refused).await,
        (StatusCode::FORBIDDEN, "csrf-token-invalid".to_owned())
    );
    assert!(queue.try_recv().is_err(), "nothing was sent");
    let asked = on.send(run(REMOTE, &session, &machine, "photos"));
    let waited = async {
        let sent = queue.next().await.expect("the hub sent the command");
        let payload = api::sync::RunPlanPayload::from_bytes(&sent.payload).unwrap();
        let tag = payload.session.expect("the session that asked");
        assert!(domain::access::SessionTag::parse(&tag).is_ok(), "{tag}");
        assert!(!session[0].1.contains(&tag) && !session[1].1.contains(&tag));
        on.clock.advance(domain::fleet::COMMAND_ANSWER_WITHIN);
    };
    let (response, ()) = answered_within(asked, waited).await;
    assert_eq!(response.status(), StatusCode::GATEWAY_TIMEOUT);
}

/// `asked` and `waited` run together, for at most 5 seconds.
async fn answered_within(
    asked: impl Future<Output = Response>,
    waited: impl Future<Output = ()>,
) -> (Response, ()) {
    tokio::time::timeout(
        std::time::Duration::from_secs(5),
        futures::future::join(asked, waited),
    )
    .await
    .expect("the route answered within 5 seconds")
}

/// A run of a plan on a machine offline names the plan and its next run on
/// its schedule, as the machine last reported them (decision 176).
#[tokio::test]
async fn a_run_on_a_machine_offline_names_the_plans_next_run() {
    use domain::fleet::{PlansReport, ReportedPlan};

    let daemon = Daemon::hub(false);
    let machine = agent(1, "macbook", true, now());
    daemon.registry.hold(machine.clone());
    let next = now() + domain::SignedDuration::from_hours(1);
    let plans = PlansReport::of(vec![ReportedPlan {
        plan: domain::PlanId::parse("photos").unwrap(),
        last: None,
        last_success: None,
        next_run: EpochSeconds::from_timestamp(next),
        overdue: None,
    }]);
    daemon
        .inbox
        .keep_plans(machine.agent_id, &plans)
        .await
        .unwrap();
    let response = daemon.send(run(LOOPBACK, &[], &machine, "photos")).await;
    assert_eq!(response.status(), StatusCode::CONFLICT);
    let refused: api::ErrorDto = serde_json::from_value(json(response).await).unwrap();
    assert_eq!(refused.code, ErrorCode::MachineOfflineNextRun);
    assert_eq!(
        refused.args,
        [
            ("plan".to_owned(), api::MsgArg::Text("photos".to_owned())),
            (
                "next-run".to_owned(),
                api::MsgArg::Timestamp {
                    utc_ms: next.as_millisecond(),
                    zone: None,
                },
            ),
        ]
        .into_iter()
        .collect()
    );
}

/// A run on a live machine that starts its backup is `202 Accepted` with
/// that backup, and a cancel of it that the machine makes is `200` with it
/// (decision 176).
#[tokio::test]
async fn a_live_machine_starts_and_cancels_the_backup_the_page_asks_for() {
    let daemon = Daemon::hub(false);
    let (machine, mut channel, answers) = answering_machine(&daemon).await;
    let operation = backup().as_uuid().hyphenated().to_string();
    for (request, status) in [
        (run(LOOPBACK, &[], &machine, "photos"), StatusCode::ACCEPTED),
        (cancel(LOOPBACK, &[], &machine), StatusCode::OK),
    ] {
        let (response, answered) = tokio::time::timeout(
            std::time::Duration::from_secs(5),
            futures::future::join(daemon.send(request), answers.answer_next(&mut channel)),
        )
        .await
        .expect("the route answered within 5 seconds");
        answered.unwrap();
        assert_eq!(response.status(), status);
        let done: api::MachineCommandDoneDto =
            serde_json::from_value(json(response).await).unwrap();
        assert_eq!(done.operation, operation);
    }
}

/// The dashboard's answer says when the hub read it, on the hub's clock,
/// so a page counts `review-at` from that instant rather than from its
/// own clock (decision 198).
#[tokio::test]
async fn the_dashboards_answer_says_when_the_hub_read_it() {
    let daemon = Daemon::hub(false);
    let response = daemon
        .send(build(
            Method::GET,
            api::HUB_DASHBOARD_PATH,
            LOOPBACK,
            &[],
            "",
        ))
        .await;
    assert_eq!(response.status(), StatusCode::OK);
    let wire = json(response).await;
    assert_eq!(
        wire.get("read-at").and_then(serde_json::Value::as_str),
        Some(now().to_string().as_str())
    );
}
