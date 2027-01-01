//! Tests of the commands the hub sends a live machine and its limits on them.

use super::*;

/// The hub keeps the commands a machine's `Hello` said it takes with its
/// live connection (decision 176); a machine whose `Hello` doesn't say, as
/// a 0.6.0 one, is kept apart from one that takes none.
#[tokio::test]
async fn the_hub_keeps_the_commands_a_live_machine_takes() {
    use crate::ports::OutboxEntry;
    use domain::fleet::{Accepts, AgentReport, Happening, OutboxEpoch, ReportSeq};

    let entry = |place| OutboxEntry {
        epoch: OutboxEpoch::from_uuid(Uuid::from_u128(0xe1)),
        seq: ReportSeq::new(place).unwrap(),
        report: AgentReport {
            op_id: domain::OperationId::from_uuid(Uuid::from_u128(0x0b)),
            happening: Happening::Started,
            at: EpochSeconds::from_seconds(1_800_000_000),
            warnings: domain::fleet::WarningCounts::none(),
        },
    };
    for (accepts, kept) in [
        (Some(Accepts::all()), Some(Accepts::all())),
        (Some(Accepts::none()), Some(Accepts::none())),
        (None, None),
    ] {
        let inbox = Arc::new(FullInbox::default());
        let hub = hub_with(1, |pairing| pairing.with_inbox(inbox.clone()));
        let identity = paired(&hub, 1).await;
        let waiting = hub.registry.agent(agent_id(1)).await.unwrap().unwrap();
        hub.pairing.approve(&waiting).await.unwrap().unwrap();
        let connecting = connecting(
            identity,
            Arc::new(LoopbackHubConnector::to(hub.pairing.clone())),
        );
        let (_, mut channel) = connecting
            .connect_accepting(agent_id(1), hostname(1), None, None, accepts)
            .await
            .unwrap();
        channel.send_report(&entry(1)).await.unwrap();
        channel.receive_ack().await.unwrap();
        assert!(hub.pairing.is_online(agent_id(1)));
        assert_eq!(hub.pairing.accepts_of(agent_id(1)), kept);
    }
}

/// The hub's `run-plan` of `photos`.
fn photos_plan() -> domain::fleet::HubCommand {
    domain::fleet::HubCommand::RunPlan {
        plan: domain::PlanId::parse("photos").unwrap(),
    }
}

/// A person's ask on loopback that machine `agent` run `photos`.
fn photos_asked_of(agent: AgentId) -> crate::pairing::CommandAsk {
    crate::pairing::CommandAsk {
        agent,
        command: photos_plan(),
        asked_by: None,
        beyond_loopback: false,
    }
}

/// The hub sends a live machine that takes commands the one a person asked
/// for, and hears the machine's answer: the backup it started (decision
/// 176).
#[tokio::test]
async fn the_hub_hears_the_backup_a_live_machine_started_for_it() {
    let hub = keeping_reports(1);
    let connector = Arc::new(LoopbackHubConnector::to(hub.pairing.clone()));
    let clock = Arc::new(FakeClock::new(hub.clock.now()));
    let sync = sync_taking_commands(&hub, connector, clock).await;
    let asked = async {
        for _ in 0..10_000 {
            if hub.pairing.is_online(agent_id(1)) {
                break;
            }
            tokio::task::yield_now().await;
        }
        hub.pairing
            .command_asked(photos_asked_of(agent_id(1)))
            .await
    };
    let running = std::pin::pin!(sync.run());
    let asked = std::pin::pin!(asked);
    let answered = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        futures::future::select(running, asked),
    )
    .await;
    let Ok(futures::future::Either::Right((answer, _))) = answered else {
        panic!("the hub heard no answer");
    };
    assert_eq!(
        answer,
        Ok(crate::hub_commands::CommandAnswer::Started(
            domain::OperationId::from_uuid(Uuid::from_u128(0x0e))
        ))
    );
}

/// The hub's read of a live machine goes out on its connection, and the
/// machine's answer comes back on it to the person who asked (decision
/// 204, points 4 and 7): here, a refusal of an operation it never ran.
#[tokio::test]
async fn the_hub_hears_the_machines_answer_to_its_read() {
    use crate::pairing::{ReadAsk, ReadAskRefused};
    use domain::fleet::{Accepts, HubRead};

    let hub = keeping_reports(1);
    let identity = approved(&hub).await;
    let connecting = connecting(
        identity,
        Arc::new(LoopbackHubConnector::to(hub.pairing.clone())),
    );
    let (_, mut channel) = connecting
        .connect_accepting(agent_id(1), hostname(1), None, None, Some(Accepts::all()))
        .await
        .unwrap();
    // The hub holds the connection live once it takes a signed message.
    channel.send_heartbeat(None).await.unwrap();
    channel.receive_heartbeat_ack().await.unwrap();
    assert!(hub.pairing.is_online(agent_id(1)));
    let run_log = Arc::new(crate::fakes::InMemoryRunLog::default());
    let answers = crate::hub_commands::AnswerHubCommands::new(
        consenting(&hub).await,
        Arc::new(crate::fakes::InMemoryCommandLedger::default()),
        Arc::new(StartsOne),
        Arc::new(FakeClock::new(hub.clock.now())),
    )
    .with_reads(crate::hub_commands::HubReads {
        operations: run_log.operations(),
        run_logs: run_log,
    });
    let ask = ReadAsk {
        agent: agent_id(1),
        read: HubRead::OpLog {
            op: domain::OperationId::from_uuid(Uuid::from_u128(0x0f)),
            before: None,
        },
        beyond_loopback: false,
    };
    // The hub's clock stands still: an answer that never comes fails here
    // rather than leave the asker waiting forever.
    let (told, answered) = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        futures::future::join(
            hub.pairing.read_asked(ask),
            answers.answer_next(&mut channel),
        ),
    )
    .await
    .expect("the hub heard the machine's answer to its read within 5 seconds");
    answered.unwrap();
    assert_eq!(
        told,
        Err(ReadAskRefused::Refused(api::ErrorCode::OperationUnknown))
    );
}

/// A live machine's connection to `hub`, taking every command and read,
/// that the hub holds live.
async fn live_reader(hub: &Hub) -> crate::pairing::AgentChannel {
    use domain::fleet::Accepts;

    let identity = approved(hub).await;
    let (_, mut channel) = connecting(
        identity,
        Arc::new(LoopbackHubConnector::to(hub.pairing.clone())),
    )
    .connect_accepting(agent_id(1), hostname(1), None, None, Some(Accepts::all()))
    .await
    .unwrap();
    channel.send_heartbeat(None).await.unwrap();
    channel.receive_heartbeat_ack().await.unwrap();
    assert!(hub.pairing.is_online(agent_id(1)));
    channel
}

/// A held connection answers for the hub that proved it, never for the one
/// the machine's pin names by then: after the pin moves to hub B with
/// consent, as a token from the other hub of a forked recovery moves it
/// (decision 212), hub A's command and read on the connection it still
/// holds are refused, and nothing runs (I9, decision 260).
#[tokio::test]
async fn a_hub_the_machine_left_commands_nothing_under_the_consent_to_the_next() {
    use crate::hub_commands::CommandAnswer;
    use crate::pairing::ReadAskRefused;

    let left = keeping_reports(1);
    let mut channel = live_reader(&left).await;
    let next = hub(2);
    let run_log = Arc::new(crate::fakes::InMemoryRunLog::default());
    let identity = consenting(&left).await;
    let answers = crate::hub_commands::AnswerHubCommands::new(
        identity.clone(),
        Arc::new(crate::fakes::InMemoryCommandLedger::default()),
        Arc::new(StartsOne),
        Arc::new(FakeClock::new(left.clock.now())),
    )
    .with_reads(crate::hub_commands::HubReads {
        operations: run_log.operations(),
        run_logs: run_log,
    });
    let left_key = *channel.hub_key();
    assert_eq!(left_key, *left.pairing.keys().await.unwrap().key());
    assert_eq!(
        answers.accepts(&left_key).await,
        domain::fleet::Accepts::all()
    );

    let moved = consenting(&next).await.pin().await.unwrap().unwrap();
    identity.write_pin(&moved).await.unwrap();

    let within = std::time::Duration::from_secs(5);
    let (commanded, answered) = tokio::time::timeout(
        within,
        futures::future::join(
            left.pairing.command_asked(photos_asked_of(agent_id(1))),
            answers.answer_next(&mut channel),
        ),
    )
    .await
    .expect("the machine answered the command within 5 seconds");
    answered.unwrap();
    assert_eq!(
        commanded,
        Ok(CommandAnswer::Refused {
            code: api::ErrorCode::MachineCommandsOff,
            retry_at: None,
        })
    );
    let (read, answered) = tokio::time::timeout(
        within,
        futures::future::join(
            left.pairing.read_asked(read_of_0f()),
            answers.answer_next(&mut channel),
        ),
    )
    .await
    .expect("the machine answered the read within 5 seconds");
    answered.unwrap();
    assert_eq!(read, Err(ReadAskRefused::NotSent));
    assert_eq!(
        answers.accepts(&left_key).await,
        domain::fleet::Accepts::none()
    );
    let next_key = *next.pairing.keys().await.unwrap().key();
    assert_eq!(
        answers.accepts(&next_key).await,
        domain::fleet::Accepts::all()
    );
}

/// The answer given with an address the machine follows is kept for the hub
/// it connected to, either way, and never for another its pin moved to
/// meanwhile, nor in a pin with no room for it (decision 260).
#[tokio::test]
async fn an_answer_on_the_hubs_commands_is_kept_for_the_hub_connected_to() {
    use crate::pairing::ConnectFailure;

    let (hub, other) = (hub(1), self::hub(2));
    let hub_key = *hub.pairing.keys().await.unwrap().key();
    let other_key = *other.pairing.keys().await.unwrap().key();
    let identity = paired(&hub, 1).await;
    let connecting = connecting(
        identity.clone(),
        Arc::new(LoopbackHubConnector::to(hub.pairing.clone())),
    );
    for granted in [true, true, false, false] {
        assert_eq!(connecting.answer_commands(&hub_key, granted).await, Ok(()));
        let pin = identity.pin().await.unwrap().unwrap();
        assert_eq!(pin.consents_to_commands_of(&hub_key), granted);
    }

    let moved = consenting(&other).await.pin().await.unwrap().unwrap();
    identity.write_pin(&moved).await.unwrap();
    assert_eq!(
        connecting.answer_commands(&hub_key, false).await,
        Err(ConnectFailure::PinChanged)
    );
    let pin = identity.pin().await.unwrap().unwrap();
    assert!(pin.consents_to_commands_of(&other_key));

    let mut text = moved.to_text().replace("consent = ", "x = ");
    while text.len() + 14 <= domain::fleet::MAX_PIN_BYTES {
        text.push_str(&format!("x{:07} = 1\n", text.len()));
    }
    let full = HubPin::parse(&text).unwrap();
    identity.write_pin(&full).await.unwrap();
    assert_eq!(
        connecting.answer_commands(&other_key, true).await,
        Err(ConnectFailure::PinFull)
    );
    assert_eq!(identity.pin().await.unwrap(), Some(full));
}

/// The hub's read of the newest page of the run `0x0f` on the machine.
fn read_of_0f() -> crate::pairing::ReadAsk {
    crate::pairing::ReadAsk {
        agent: agent_id(1),
        read: domain::fleet::HubRead::OpLog {
            op: domain::OperationId::from_uuid(Uuid::from_u128(0x0f)),
            before: None,
        },
        beyond_loopback: false,
    }
}

/// A machine that has no answer to the hub's read, as when its operation
/// log can't be read, sends none and keeps its connection: the asker
/// waits on (decision 204, point 5).
#[tokio::test]
async fn a_machine_with_no_answer_to_a_read_sends_none_and_keeps_its_connection() {
    let hub = keeping_reports(1);
    let mut channel = live_reader(&hub).await;
    let run_log = Arc::new(crate::fakes::InMemoryRunLog::default());
    run_log.operations().fails_to_get();
    let answers = crate::hub_commands::AnswerHubCommands::new(
        consenting(&hub).await,
        Arc::new(crate::fakes::InMemoryCommandLedger::default()),
        Arc::new(StartsOne),
        Arc::new(FakeClock::new(hub.clock.now())),
    )
    .with_reads(crate::hub_commands::HubReads {
        operations: run_log.operations(),
        run_logs: run_log,
    });
    let mut asked = std::pin::pin!(hub.pairing.read_asked(read_of_0f()));
    assert!(futures::poll!(asked.as_mut()).is_pending());
    tokio::time::timeout(
        std::time::Duration::from_secs(5),
        answers.answer_next(&mut channel),
    )
    .await
    .expect("the machine heard the read within 5 seconds")
    .unwrap();
    assert!(
        futures::poll!(asked.as_mut()).is_pending(),
        "the machine sent an answer it didn't have"
    );
    channel.send_report(&one_report()).await.unwrap();
    channel.receive_ack().await.unwrap();
}

/// An answer the hub can't make out, here one with neither lines nor a
/// code, is heard as no answer by the person who asked, and the
/// connection still carries the machine's reports after it (decision
/// 204, point 5).
#[tokio::test]
async fn an_answer_the_hub_cant_make_out_leaves_the_connection_open() {
    use crate::hub_commands::Heard;
    use crate::pairing::ReadAskRefused;

    let hub = keeping_reports(1);
    let mut channel = live_reader(&hub).await;
    let mut asked = std::pin::pin!(hub.pairing.read_asked(read_of_0f()));
    assert!(futures::poll!(asked.as_mut()).is_pending());
    let heard = tokio::time::timeout(std::time::Duration::from_secs(5), channel.listen())
        .await
        .expect("the machine heard the read within 5 seconds")
        .unwrap();
    let Heard::Read(read) = heard else {
        panic!("the machine heard {heard:?}, not the read");
    };
    let read_id = read.id.as_uuid().hyphenated().to_string();
    channel
        .send_as_is(
            domain::fleet::read_result_kind(),
            format!(r#"{{"read_id":"{read_id}"}}"#).into_bytes(),
        )
        .await
        .unwrap();
    let told = tokio::time::timeout(std::time::Duration::from_secs(5), asked)
        .await
        .expect("the asker heard within 5 seconds");
    assert_eq!(told, Err(ReadAskRefused::NoAnswer));
    channel.send_report(&one_report()).await.unwrap();
    channel.receive_ack().await.unwrap();
}

/// A command no live machine takes is refused at once, and nothing is kept
/// to send later (decision 176).
#[tokio::test]
async fn the_hub_refuses_at_once_a_command_no_live_machine_takes() {
    use crate::pairing::CommandAskRefused;
    use domain::fleet::Accepts;
    use futures::FutureExt as _;

    let hub = keeping_reports(1);
    let _identity = approved(&hub).await;
    let ask = |agent| hub.pairing.command_asked(photos_asked_of(agent));
    assert_eq!(
        ask(agent_id(2)).await,
        Err(CommandAskRefused::MachineUnknown)
    );
    assert_eq!(
        ask(agent_id(1)).await,
        Err(CommandAskRefused::MachineOffline)
    );
    let _older = hub
        .pairing
        .went_live_taking(agent_id(1), 1, Box::new(|| {}), None)
        .await;
    // Refused at once: an ask the hub sent would wait for an answer.
    assert_eq!(
        ask(agent_id(1)).now_or_never(),
        Some(Err(CommandAskRefused::CommandsUnsupported))
    );
    let _newer = hub
        .pairing
        .went_live_taking(agent_id(1), 2, Box::new(|| {}), Some(Accepts::none()))
        .await;
    assert_eq!(
        ask(agent_id(1)).now_or_never(),
        Some(Err(CommandAskRefused::CommandsOff))
    );
}

/// A command to a machine the hub doesn't hold approved, as one waiting for
/// approval or one removed, is refused as to a machine it doesn't know, and
/// nothing is sent: even while the hub still holds a connection of it, as
/// when the registry changed under a live connection (decision 176).
#[tokio::test]
async fn a_command_to_a_machine_not_approved_is_refused_and_nothing_is_sent() {
    use crate::pairing::CommandAskRefused;
    use domain::fleet::{Accepts, AgentRecord};
    use futures::{FutureExt as _, StreamExt as _};

    let hub = keeping_reports(1);
    let _identity = paired(&hub, 1).await;
    let ask = || hub.pairing.command_asked(photos_asked_of(agent_id(1)));
    assert_eq!(ask().await, Err(CommandAskRefused::MachineUnknown));
    let waiting = hub.registry.agent(agent_id(1)).await.unwrap().unwrap();
    let approved = hub.pairing.approve(&waiting).await.unwrap().unwrap();
    let mut queue = hub
        .pairing
        .went_live_taking(agent_id(1), 1, Box::new(|| {}), Some(Accepts::all()))
        .await;
    hub.registry
        .remove(
            agent_id(1),
            approved.key,
            domain::fleet::Leaving::Removed,
            hub.clock.now(),
        )
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        ask().now_or_never(),
        Some(Err(CommandAskRefused::MachineUnknown)),
        "removed"
    );
    hub.registry.hold(AgentRecord {
        status: AgentStatus::Pending {
            since: hub.clock.now(),
        },
        ..approved
    });
    assert_eq!(
        ask().now_or_never(),
        Some(Err(CommandAskRefused::MachineUnknown)),
        "waiting for approval"
    );
    assert!(
        queue.next().now_or_never().flatten().is_none(),
        "the hub sent a command to a machine it doesn't hold approved"
    );
}

/// A command the live machine doesn't take is refused at once and nothing
/// is sent: one whose `Hello` didn't say, or that takes other commands, runs
/// a release that doesn't take it; one that takes none turned its hub's
/// commands off (decision 176).
#[tokio::test]
async fn a_command_the_live_machine_doesnt_take_is_refused_and_nothing_is_sent() {
    use crate::pairing::CommandAskRefused;
    use domain::fleet::Accepts;
    use futures::{FutureExt as _, StreamExt as _};

    let hub = keeping_reports(1);
    let _identity = approved(&hub).await;
    let only_cancel = Accepts::from_names(["cancel-op"]).unwrap();
    for (connection, accepts, refused) in [
        (1, None, CommandAskRefused::CommandsUnsupported),
        (2, Some(only_cancel), CommandAskRefused::CommandsUnsupported),
        (3, Some(Accepts::none()), CommandAskRefused::CommandsOff),
    ] {
        let mut queue = hub
            .pairing
            .went_live_taking(agent_id(1), connection, Box::new(|| {}), accepts.clone())
            .await;
        assert_eq!(
            hub.pairing
                .command_asked(photos_asked_of(agent_id(1)))
                .now_or_never(),
            Some(Err(refused)),
            "{accepts:?}"
        );
        assert!(
            queue.next().now_or_never().flatten().is_none(),
            "the hub sent a command the machine doesn't take: {accepts:?}"
        );
    }
}

/// When a machine's connection ends, an asker waiting on it hears at once
/// that the machine didn't answer, rather than once the hub's 20 seconds
/// are up (decision 176).
#[tokio::test]
async fn an_asker_waiting_on_a_machine_whose_connection_ends_hears_at_once() {
    use crate::pairing::CommandAskRefused;
    use domain::fleet::Accepts;
    use futures::{FutureExt as _, StreamExt as _};

    let hub = keeping_reports(1);
    let _identity = approved(&hub).await;
    let mut queue = hub
        .pairing
        .went_live_taking(agent_id(1), 1, Box::new(|| {}), Some(Accepts::all()))
        .await;
    let mut asked = Box::pin(hub.pairing.command_asked(photos_asked_of(agent_id(1))));
    assert!(futures::poll!(asked.as_mut()).is_pending());
    assert!(queue.next().now_or_never().flatten().is_some());
    hub.pairing.went_away(agent_id(1), 1).await;
    assert_eq!(asked.now_or_never(), Some(Err(CommandAskRefused::NoAnswer)));
}

/// A run of a plan on a machine offline names the plan's next run on its
/// schedule, as the machine last reported it, when it is still to come; a
/// cancel, a plan reported without one, or one already past, is only
/// offline (decision 176).
#[tokio::test]
async fn a_run_on_a_machine_offline_names_its_next_run_still_to_come() {
    use crate::pairing::CommandAskRefused;
    use crate::ports::ReportInbox as _;
    use domain::fleet::{HubCommand, PlansReport, ReportedPlan};

    let inbox = Arc::new(crate::fakes::InMemoryReportInbox::default());
    let hub = hub_with(1, |pairing| pairing.with_inbox(inbox.clone()));
    let _identity = approved(&hub).await;
    let ask = || hub.pairing.command_asked(photos_asked_of(agent_id(1)));
    assert_eq!(ask().await, Err(CommandAskRefused::MachineOffline));
    let now = hub.clock.now();
    let next = now + SignedDuration::from_hours(1);
    let plans = |plan: &str, next_run: Option<Timestamp>| {
        PlansReport::of(vec![ReportedPlan {
            plan: domain::PlanId::parse(plan).unwrap(),
            last: None,
            last_success: None,
            next_run: next_run.and_then(EpochSeconds::from_timestamp),
            overdue: None,
        }])
    };
    inbox
        .keep_plans(agent_id(1), &plans("photos", Some(next)))
        .await
        .unwrap();
    assert_eq!(
        ask().await,
        Err(CommandAskRefused::MachineOfflineNextRun { next_run: next })
    );
    let cancel = crate::pairing::CommandAsk {
        command: HubCommand::CancelOp {
            op: domain::OperationId::from_uuid(Uuid::from_u128(0x0e)),
        },
        ..photos_asked_of(agent_id(1))
    };
    assert_eq!(
        hub.pairing.command_asked(cancel).await,
        Err(CommandAskRefused::MachineOffline)
    );
    for report in [
        plans("music", Some(next)),
        plans("photos", None),
        plans("photos", Some(now)),
        plans("photos", Some(now - SignedDuration::from_mins(1))),
    ] {
        inbox.keep_plans(agent_id(1), &report).await.unwrap();
        assert_eq!(
            ask().await,
            Err(CommandAskRefused::MachineOffline),
            "{report:?}"
        );
    }
}

/// The hub sends the command signed on the machine's live connection and
/// waits 20 seconds for its answer, then says the machine didn't answer
/// (decision 176).
#[tokio::test]
async fn the_hub_waits_20_seconds_for_a_machines_answer() {
    use crate::pairing::CommandAskRefused;
    use domain::fleet::{Accepts, COMMAND_ANSWER_WITHIN};
    use futures::StreamExt as _;

    let hub = keeping_reports(1);
    let _identity = approved(&hub).await;
    let mut queue = hub
        .pairing
        .went_live_taking(agent_id(1), 1, Box::new(|| {}), Some(Accepts::all()))
        .await;
    let asked = hub.pairing.command_asked(photos_asked_of(agent_id(1)));
    let waited = async {
        let sent = queue.next().await.expect("the hub sent the command");
        let request = crate::pairing::wire::read_command(&sent.kind, &sent.payload)
            .unwrap()
            .unwrap();
        assert_eq!(request.command, photos_plan());
        assert_eq!(
            request.requested_at,
            EpochSeconds::from_timestamp(hub.clock.now()).unwrap()
        );
        hub.clock
            .advance(COMMAND_ANSWER_WITHIN.saturating_sub(SignedDuration::from_secs(1)));
        tokio::task::yield_now().await;
        hub.clock.advance(SignedDuration::from_secs(1));
    };
    let (answer, ()) = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        futures::future::join(asked, waited),
    )
    .await
    .expect("the hub waited past 20 seconds");
    assert_eq!(answer, Err(CommandAskRefused::NoAnswer));
}

/// A command whose asker stopped waiting, as when the person closed the
/// page, no longer waits for the machine's answer: the hub's limit on the
/// commands waiting counts only those still waited on (decision 176).
#[tokio::test]
async fn a_command_no_one_waits_for_leaves_room_for_the_next() {
    use domain::fleet::{Accepts, MAX_COMMANDS_IN_FLIGHT};
    use futures::{FutureExt as _, StreamExt as _};

    let hub = keeping_reports(1);
    let _identity = approved(&hub).await;
    let mut queue = hub
        .pairing
        .went_live_taking(agent_id(1), 1, Box::new(|| {}), Some(Accepts::all()))
        .await;
    for ask in 0..=MAX_COMMANDS_IN_FLIGHT {
        let mut asked = Box::pin(hub.pairing.command_asked(photos_asked_of(agent_id(1))));
        assert!(
            futures::poll!(asked.as_mut()).is_pending(),
            "the hub refused ask {ask}"
        );
        assert!(
            queue.next().now_or_never().flatten().is_some(),
            "the hub sent nothing for ask {ask}"
        );
        drop(asked);
    }
}

/// The hub waits on at most its commands in flight to one machine: one
/// more, while they all wait, is refused with when to ask again, once the
/// wait for an answer is over, and nothing is sent (decision 176).
#[tokio::test]
async fn the_hub_refuses_a_command_past_those_in_flight() {
    use crate::pairing::CommandAskRefused;
    use domain::fleet::{Accepts, COMMAND_ANSWER_WITHIN, MAX_COMMANDS_IN_FLIGHT};
    use futures::{FutureExt as _, StreamExt as _};

    let hub = keeping_reports(1);
    let _identity = approved(&hub).await;
    let mut queue = hub
        .pairing
        .went_live_taking(agent_id(1), 1, Box::new(|| {}), Some(Accepts::all()))
        .await;
    let mut waiting = Vec::new();
    for ask in 0..MAX_COMMANDS_IN_FLIGHT {
        let mut asked = Box::pin(hub.pairing.command_asked(photos_asked_of(agent_id(1))));
        assert!(
            futures::poll!(asked.as_mut()).is_pending(),
            "the hub refused ask {ask}"
        );
        assert!(
            queue.next().now_or_never().flatten().is_some(),
            "the hub sent nothing for ask {ask}"
        );
        waiting.push(asked);
    }
    let refused = futures::poll!(Box::pin(
        hub.pairing.command_asked(photos_asked_of(agent_id(1)))
    ));
    assert_eq!(
        refused,
        std::task::Poll::Ready(Err(CommandAskRefused::Busy {
            retry_at: hub.clock.now() + COMMAND_ANSWER_WITHIN
        }))
    );
    assert!(
        queue.next().now_or_never().flatten().is_none(),
        "the hub sent the refused command"
    );
}

/// The hub sends one machine at most its commands an hour, so its own asks
/// never fill the machine's ledger of the commands it took; the next is
/// refused with when to ask again, an hour after the oldest (decision 176).
#[tokio::test]
async fn the_hub_sends_a_machine_at_most_its_commands_an_hour() {
    use crate::pairing::CommandAskRefused;
    use domain::fleet::{Accepts, HUB_COMMANDS_PER_HOUR};
    use futures::{FutureExt as _, StreamExt as _};

    let hub = keeping_reports(1);
    let _identity = approved(&hub).await;
    let mut queue = hub
        .pairing
        .went_live_taking(agent_id(1), 1, Box::new(|| {}), Some(Accepts::all()))
        .await;
    let mut sent = async || {
        let mut asked = std::pin::pin!(hub.pairing.command_asked(photos_asked_of(agent_id(1))));
        let pending = futures::poll!(asked.as_mut()).is_pending();
        pending && queue.next().now_or_never().flatten().is_some()
    };
    let first = hub.clock.now();
    for ask in 0..HUB_COMMANDS_PER_HOUR {
        assert!(sent().await, "the hub refused ask {ask}");
        hub.clock.advance(SignedDuration::from_secs(1));
    }
    let refused = futures::poll!(Box::pin(
        hub.pairing.command_asked(photos_asked_of(agent_id(1)))
    ));
    assert_eq!(
        refused,
        std::task::Poll::Ready(Err(CommandAskRefused::Busy {
            retry_at: first + SignedDuration::from_hours(1)
        }))
    );
    hub.clock.advance(
        SignedDuration::from_hours(1)
            - SignedDuration::from_secs(i64::try_from(HUB_COMMANDS_PER_HOUR).unwrap()),
    );
    assert!(
        sent().await,
        "the hub refused the ask an hour after the first"
    );
}

/// A command the hub couldn't hand to the machine's connection, as one
/// whose connection is ending, isn't counted in the hour's commands: the
/// machine's next connection takes as many as ever (decision 176).
#[tokio::test]
async fn a_command_the_hub_couldnt_send_isnt_counted() {
    use crate::pairing::CommandAskRefused;
    use domain::fleet::{Accepts, HUB_COMMANDS_PER_HOUR};
    use futures::{FutureExt as _, StreamExt as _};

    let hub = keeping_reports(1);
    let _identity = approved(&hub).await;
    let ending = hub
        .pairing
        .went_live_taking(agent_id(1), 1, Box::new(|| {}), Some(Accepts::all()))
        .await;
    drop(ending);
    for ask in 0..HUB_COMMANDS_PER_HOUR {
        assert_eq!(
            hub.pairing
                .command_asked(photos_asked_of(agent_id(1)))
                .now_or_never(),
            Some(Err(CommandAskRefused::MachineOffline)),
            "ask {ask}"
        );
    }
    let mut queue = hub
        .pairing
        .went_live_taking(agent_id(1), 2, Box::new(|| {}), Some(Accepts::all()))
        .await;
    let mut asked = std::pin::pin!(hub.pairing.command_asked(photos_asked_of(agent_id(1))));
    assert!(
        futures::poll!(asked.as_mut()).is_pending(),
        "the hub refused the first command it could send"
    );
    assert!(queue.next().now_or_never().flatten().is_some());
}
