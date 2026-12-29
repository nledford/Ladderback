//! Tests of the page's reads of a machine's run's log (decision 204,
//! point 7).

use super::*;

/// The page's read of the log of `operation` on `machine`, below `before`
/// when given.
fn read_log(
    peer: IpAddr,
    headers: &[(&str, String)],
    machine: &AgentRecord,
    operation: &str,
    before: Option<&str>,
) -> Request {
    let mut path =
        api::machine_operation_log_path(&machine.agent_id.as_uuid().to_string(), operation);
    if let Some(before) = before {
        path.push_str(&format!("?before={before}"));
    }
    build(Method::GET, &path, peer, headers, "")
}

fn failed() -> String {
    backup().as_uuid().hyphenated().to_string()
}

/// A read the hub can't send is refused at once by its code, and a path
/// or a `before` that isn't one by its own; nothing is sent.
#[tokio::test]
async fn a_read_the_hub_cant_send_is_refused_by_its_code() {
    let daemon = Daemon::hub(false);
    let unknown = agent(2, "laptop", true, now());
    assert_eq!(
        refusal(
            daemon
                .send(read_log(LOOPBACK, &[], &unknown, &failed(), None))
                .await
        )
        .await,
        (StatusCode::NOT_FOUND, "machine-unknown".to_owned())
    );
    let machine = agent(1, "macbook", true, now());
    daemon.registry.hold(machine.clone());
    assert_eq!(
        refusal(
            daemon
                .send(read_log(LOOPBACK, &[], &machine, &failed(), None))
                .await
        )
        .await,
        (StatusCode::CONFLICT, "run-log-on-machine".to_owned())
    );
    for (accepts, code) in [
        (None, "run-log-unsupported"),
        (Some(Accepts::commands_only()), "run-log-unsupported"),
        (Some(Accepts::none()), "run-log-not-sent"),
    ] {
        let (machine, mut queue) = live(&daemon, accepts).await;
        assert_eq!(
            refusal(
                daemon
                    .send(read_log(LOOPBACK, &[], &machine, &failed(), None))
                    .await
            )
            .await,
            (StatusCode::CONFLICT, code.to_owned())
        );
        assert!(queue.try_recv().is_err(), "nothing was sent");
    }
    let (machine, mut queue) = live(&daemon, Some(Accepts::all())).await;
    assert_eq!(
        refusal(
            daemon
                .send(read_log(LOOPBACK, &[], &machine, "nightly", None))
                .await
        )
        .await,
        (StatusCode::NOT_FOUND, "operation-unknown".to_owned())
    );
    // A cursor that isn't one line number is refused, naming it.
    for before in ["ten", "-1", "", "3&before=2"] {
        let response = daemon
            .send(read_log(LOOPBACK, &[], &machine, &failed(), Some(before)))
            .await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST, "{before:?}");
        let cursor = before.split('&').next().unwrap_or_default();
        assert_eq!(
            json(response).await,
            serde_json::json!({
                "code": "invalid-cursor",
                "args": {"cursor": {"type": "text", "value": cursor}},
            }),
            "{before:?}"
        );
    }
    assert_eq!(
        refusal(
            daemon
                .send(read_log(REMOTE, &[], &machine, &failed(), None))
                .await
        )
        .await,
        (StatusCode::FORBIDDEN, "pairing-needs-sign-in".to_owned())
    );
    assert!(queue.try_recv().is_err(), "nothing was sent");
}

/// A machine's own `read-busy` is answered as the hub's own busy refusal
/// is, HTTP 429, so the page hears one kind of busy whoever was.
#[tokio::test]
async fn a_machines_own_busy_answer_is_too_many_requests() {
    for refused in [
        ReadAskRefused::Busy,
        ReadAskRefused::Refused(ErrorCode::ReadBusy),
    ] {
        assert_eq!(
            refusal(read_refused(refused, &failed())).await,
            (StatusCode::TOO_MANY_REQUESTS, "read-busy".to_owned()),
            "{refused:?}"
        );
    }
    // Any other refusal of the machine's stays a conflict.
    assert_eq!(
        refusal(read_refused(
            ReadAskRefused::Refused(ErrorCode::ReadKindNotAccepted),
            &failed()
        ))
        .await
        .0,
        StatusCode::CONFLICT
    );
}

/// A machine that doesn't answer in 15 seconds is answered
/// `run-log-no-answer`.
#[tokio::test]
async fn a_live_machine_that_doesnt_answer_in_15_seconds_is_no_answer() {
    use futures::StreamExt as _;

    let daemon = Daemon::hub(false);
    let (machine, mut queue) = live(&daemon, Some(Accepts::all())).await;
    let asked = daemon.send(read_log(LOOPBACK, &[], &machine, &failed(), Some("40")));
    let waited = async {
        let sent = queue.next().await.expect("the hub sent the read");
        let payload = api::sync::ReadPayload::from_bytes(&sent.payload).unwrap();
        assert_eq!(
            (payload.kind.as_str(), payload.op_id, payload.before),
            ("op-log", failed(), Some(40))
        );
        daemon.clock.advance(domain::fleet::READ_ANSWER_WITHIN);
    };
    let (response, ()) = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        futures::future::join(asked, waited),
    )
    .await
    .expect("the route answered within 5 seconds");
    assert_eq!(
        refusal(response).await,
        (StatusCode::GATEWAY_TIMEOUT, "run-log-no-answer".to_owned())
    );
}

/// With one read in flight to a machine and one waiting for its turn, a
/// third is refused `429 read-busy` at once, and isn't sent.
#[tokio::test]
async fn a_third_read_of_a_busy_machine_is_refused_at_once() {
    let daemon = Daemon::hub(false);
    let (machine, mut queue) = live(&daemon, Some(Accepts::all())).await;
    let mut first = std::pin::pin!(daemon.send(read_log(LOOPBACK, &[], &machine, &failed(), None)));
    let mut second =
        std::pin::pin!(daemon.send(read_log(LOOPBACK, &[], &machine, &failed(), None)));
    assert!(futures::poll!(first.as_mut()).is_pending());
    assert!(futures::poll!(second.as_mut()).is_pending());
    let third = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        daemon.send(read_log(LOOPBACK, &[], &machine, &failed(), None)),
    )
    .await
    .expect("the third read was answered at once");
    assert_eq!(
        refusal(third).await,
        (StatusCode::TOO_MANY_REQUESTS, "read-busy".to_owned())
    );
    assert!(queue.try_recv().is_ok(), "the first read went");
    assert!(queue.try_recv().is_err(), "only the first read went");
}

/// A page the machine sends is passed on `200`, newest first, and never
/// cached; one it refuses is passed on by its code.
#[tokio::test]
async fn the_page_a_live_machine_sends_is_passed_on_uncached() {
    use app::ports::{OperationStore as _, RunLogStore as _};
    use domain::daemon_log::{LogLevel, LogLine};
    use domain::execution::{FailureReason, Operation, OperationKind, Target, Trigger};

    let daemon = Daemon::hub(false);
    let (machine, mut channel, answers) = answering_machine(&daemon).await;
    let run_log = Arc::new(app::fakes::InMemoryRunLog::default());
    let mut run = Operation::queue(
        backup(),
        OperationKind::Fake,
        Trigger::Manual,
        Target {
            plan: None,
            repository: None,
        },
        now(),
    );
    run.start(now()).unwrap();
    run_log.operations().save(&run, None).await.unwrap();
    let lines = ["one", "two"]
        .iter()
        .map(|text| {
            LogLine::new(
                now(),
                LogLevel::Error,
                "ladderback::worker",
                format_args!("{text}"),
            )
        })
        .collect();
    run_log
        .keep(
            &[domain::run_log::RunLines {
                operation: backup(),
                lines,
                lost: 0,
            }],
            now(),
        )
        .await
        .unwrap();
    run.fail(
        FailureReason::EngineFailed {
            detail: "unreachable".to_owned(),
        },
        now(),
    )
    .unwrap();
    run_log.operations().save(&run, None).await.unwrap();
    let answers = answers.with_reads(app::hub_commands::HubReads {
        operations: run_log.operations(),
        run_logs: run_log,
    });
    let unknown = Uuid::from_u128(0x0f).hyphenated().to_string();
    for (operation, status) in [(failed(), StatusCode::OK), (unknown, StatusCode::NOT_FOUND)] {
        let (response, answered) = tokio::time::timeout(
            std::time::Duration::from_secs(5),
            futures::future::join(
                daemon.send(read_log(LOOPBACK, &[], &machine, &operation, None)),
                answers.answer_next(&mut channel),
            ),
        )
        .await
        .expect("the route answered within 5 seconds");
        answered.unwrap();
        assert_eq!(response.status(), status);
        assert_eq!(
            response
                .headers()
                .get("cache-control")
                .map(|v| v.to_str().unwrap()),
            Some("no-store")
        );
        let body = json(response).await;
        if status == StatusCode::OK {
            let page: api::MachineRunLogDto = serde_json::from_value(body).unwrap();
            let messages: Vec<&str> = page
                .lines
                .iter()
                .map(|line| line.message.as_str())
                .collect();
            assert_eq!(messages, ["two", "one"]);
            assert_eq!(page.next, None);
        } else {
            assert_eq!(body["code"], "operation-unknown");
        }
    }
}

/// Only a signed-in session reads a machine's log when sign-in is on: a
/// read without one is refused and nothing is sent; a session's is sent.
#[tokio::test]
async fn only_a_session_reads_a_machines_log() {
    use futures::StreamExt as _;

    let on = Daemon::hub(true);
    let (machine, mut queue) = live(&on, Some(Accepts::all())).await;
    let unsigned = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        on.send(read_log(LOOPBACK, &[], &machine, &failed(), None)),
    )
    .await
    .expect("an unsigned read is refused within 5 s");
    assert_eq!(unsigned.status(), StatusCode::UNAUTHORIZED);
    assert!(queue.try_recv().is_err(), "nothing was sent");
    let session = on.signed_in().await;
    let asked = on.send(read_log(LOOPBACK, &session, &machine, &failed(), None));
    let waited = async {
        let sent = queue.next().await.expect("the hub sent the read");
        let payload = api::sync::ReadPayload::from_bytes(&sent.payload).unwrap();
        assert_eq!(payload.op_id, failed());
        on.clock.advance(domain::fleet::READ_ANSWER_WITHIN);
    };
    let (response, ()) = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        futures::future::join(asked, waited),
    )
    .await
    .expect("the route answered within 5 seconds");
    assert_eq!(
        refusal(response).await,
        (StatusCode::GATEWAY_TIMEOUT, "run-log-no-answer".to_owned())
    );
}
