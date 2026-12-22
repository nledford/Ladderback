//! Tests of a held connection answering the hub's commands while it beats and lists.

use super::*;

/// The hub's `run-plan` of `photos`, the command `seq`, asked at `at`.
fn run_photos(seq: u128, at: Timestamp) -> Vec<u8> {
    api::sync::RunPlanPayload {
        command_id: Uuid::from_u128((0x0191_u128 << 112) | seq)
            .hyphenated()
            .to_string(),
        requested_at: u64::try_from(at.as_second()).unwrap(),
        plan_id: "photos".to_owned(),
        session: Some("0123456789abcdef".to_owned()),
    }
    .to_bytes()
}

/// A machine answers the hub's command while a listing holds its session,
/// as it beats its heart then (decision 176).
#[tokio::test]
async fn a_session_answers_the_hubs_command_while_a_listing_holds_it() {
    let leasing = leasing(Timestamp::from_second(1_800_000_000).unwrap()).await;
    let held = Arc::new(HeldListings {
        engine: crate::fakes::ListingEngine::default(),
        begun: tokio::sync::Notify::new(),
        through: tokio::sync::Notify::new(),
    });
    let connector = Arc::new(LoopbackHubConnector::to(leasing.hub.pairing.clone()));
    let sync = listing_first(&leasing, held.clone(), connector.clone())
        .with_commands(answering(&leasing.hub, leasing.machine_clock.clone()).await);
    let result_kind = domain::fleet::command_result_kind();
    let watched = async {
        held.begun.notified().await;
        connector.send_command(
            domain::fleet::run_plan_kind(),
            run_photos(1, leasing.hub.clock.now()),
        );
        // The listing holds the session until the command is answered.
        for _ in 0..200 {
            if !sent_of(&connector, &result_kind).is_empty() {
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
    let answered = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        futures::future::select(running, watched),
    )
    .await;
    assert!(
        matches!(answered, Ok(futures::future::Either::Right((true, _)))),
        "the machine didn't answer while it listed"
    );
    assert_eq!(held.engine.listings(&photos()), 0, "the listing went on");
    let results = sent_of(&connector, &result_kind);
    let result = api::sync::CommandResultPayload::from_bytes(&results[0]).unwrap();
    assert_eq!(result.result, "started", "{result:?}");
}

/// A sync that takes its hub's commands says in its `Hello` which it
/// takes, so the hub sends them (decision 176).
#[tokio::test]
async fn a_sync_taking_commands_names_them_in_its_hello() {
    let hub = hub(1);
    let connector = Arc::new(LoopbackHubConnector::to(hub.pairing.clone()));
    let clock = Arc::new(FakeClock::new(hub.clock.now()));
    let sync = sync_taking_commands(&hub, connector.clone(), clock).await;
    sync.sync_once().await.unwrap();
    let hellos = sent_of(&connector, &hello_kind());
    let hello = api::sync::HelloPayload::from_bytes(hellos.last().unwrap()).unwrap();
    assert_eq!(
        hello.accepts,
        Some(vec!["run-plan".to_owned(), "cancel-op".to_owned()])
    );
}

/// A pending machine's `Hello` keeps its pairing summary for approval, and
/// the hub lists it and answers it by the machine's ID and key (#2218).
#[tokio::test]
async fn a_pending_machines_hello_keeps_its_summary_for_approval() {
    let hub = hub(1);
    let identity = paired(&hub, 1).await;
    let connector = Arc::new(LoopbackHubConnector::to(hub.pairing.clone()));
    let summary = domain::fleet::PairingSummary::new(
        vec![domain::RepositoryAlias::parse("photos").unwrap()],
        true,
        vec![domain::RepositoryAlias::parse("spare").unwrap()],
    );
    connecting(identity, connector)
        .connect_with_summary(agent_id(1), hostname(1), None, Some(summary.clone()))
        .await
        .unwrap();
    let listed = hub.pairing.agents().await.unwrap();
    assert_eq!(listed.len(), 1);
    let expected = kept_by_a_machine_that_refuses(summary);
    assert_eq!(listed[0].summary, Some(expected.clone()));
    assert_eq!(
        hub.pairing.summary_of(&listed[0].record).await.unwrap(),
        Some(expected)
    );
}

/// `ladderback pair <address>` on a machine that already paired says in its
/// `Hello` what pairing changes on it, so the hub keeps the summary the
/// machine's daemon gave rather than clearing it (#2218).
#[tokio::test]
async fn a_machine_that_follows_its_hub_says_what_pairing_changes_on_it() {
    let hub = hub(1);
    let identity = paired(&hub, 1).await;
    let summary = domain::fleet::PairingSummary::new(
        vec![domain::RepositoryAlias::parse("photos").unwrap()],
        true,
        vec![],
    );
    let connector = || Arc::new(LoopbackHubConnector::to(hub.pairing.clone()));
    connecting(identity.clone(), connector())
        .connect_with_summary(agent_id(1), hostname(1), None, Some(summary.clone()))
        .await
        .unwrap();
    let followed = connecting(identity, connector())
        .follow(
            Some(agent_id(1)),
            "https://hub-new.example:9443",
            None,
            || panic!("the pin names the machine"),
            None,
            Some(summary.clone()),
        )
        .await;
    assert!(
        matches!(followed, crate::pairing::Followed::Kept(_)),
        "{followed:?}"
    );
    let listed = hub.pairing.agents().await.unwrap();
    assert_eq!(
        listed[0].summary,
        Some(kept_by_a_machine_that_refuses(summary))
    );
}

/// What a hub keeps of `summary` from a machine of this build whose pin
/// holds no consent: it asks first, and refuses the hub's commands.
fn kept_by_a_machine_that_refuses(
    summary: domain::fleet::PairingSummary,
) -> domain::fleet::PairingSummary {
    domain::fleet::PairingSummary {
        hub_commands: false,
        ..summary.with_consent(true)
    }
}

/// A machine's `Hello` says of the hub's commands the answer its pin keeps
/// for that hub, whatever its configuration offers, as an older hub shows
/// it; and none is kept for the hub a recovery it follows hands over to
/// (decision 259).
#[tokio::test]
async fn a_hello_says_the_answer_the_pin_keeps_on_the_hubs_commands() {
    let hub = hub(1);
    let identity = paired(&hub, 1).await;
    let connector = Arc::new(LoopbackHubConnector::to(hub.pairing.clone()));
    let mut kept = Vec::new();
    for (granted, recovered) in [(true, false), (false, false), (true, true)] {
        let mut pin = identity.pin().await.unwrap().unwrap();
        pin.set_commands_consent(granted).unwrap();
        identity.write_pin(&pin).await.unwrap();
        if recovered {
            super::recovery::recover(&hub).await;
        }
        let offered = domain::fleet::PairingSummary::new(vec![], !granted || recovered, vec![]);
        connecting(identity.clone(), connector.clone())
            .connect_with_summary(agent_id(1), hostname(1), None, Some(offered))
            .await
            .unwrap();
        let hellos = sent_of(&connector, &hello_kind());
        let hello = api::sync::HelloPayload::from_bytes(hellos.last().unwrap()).unwrap();
        kept.push(hello.summary.unwrap().hub_commands);
    }
    assert_eq!(kept, [true, false, false]);
}

/// A task's waker that counts how often it was woken.
#[derive(Default)]
struct Woken(std::sync::atomic::AtomicUsize);

impl futures::task::ArcWake for Woken {
    fn wake_by_ref(woken: &Arc<Self>) {
        woken.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }
}

/// A listen already waiting on a live connection is woken by a command
/// the hub sends after it began, with nothing else on the link, no
/// heartbeat or answer, and hears it: `HubLink::listen` hears a command
/// sent unasked whenever it comes (decision 176), and the loopback link
/// keeps that contract.
#[tokio::test]
async fn a_waiting_listen_hears_a_command_the_hub_sends_after_it_began() {
    use std::sync::atomic::Ordering;
    use std::task::{Context, Poll};

    use domain::fleet::{Accepts, HubCommand, run_plan_kind};

    let hub = keeping_reports(1);
    let identity = approved(&hub).await;
    let connector = Arc::new(LoopbackHubConnector::to(hub.pairing.clone()));
    let (_, mut channel) = connecting(identity, connector.clone())
        .connect_accepting(agent_id(1), hostname(1), None, None, Some(Accepts::all()))
        .await
        .unwrap();
    channel.send_report(&one_report()).await.unwrap();
    channel.receive_ack().await.unwrap();
    let woken = Arc::new(Woken::default());
    let waker = futures::task::waker(woken.clone());
    let mut context = Context::from_waker(&waker);
    let mut listening = std::pin::pin!(channel.listen());
    assert!(
        listening.as_mut().poll(&mut context).is_pending(),
        "the hub sent nothing yet"
    );
    assert_eq!(woken.0.load(Ordering::SeqCst), 0, "woken with nothing sent");
    connector.send_command(run_plan_kind(), run_photos(1, hub.clock.now()));
    assert_eq!(
        woken.0.load(Ordering::SeqCst),
        1,
        "the waiting listen wasn't woken by the command"
    );
    let heard = listening.as_mut().poll(&mut context);
    assert!(
        matches!(
            &heard,
            Poll::Ready(Ok(crate::hub_commands::Heard::Command(command)))
                if matches!(command.request.command, HubCommand::RunPlan { .. })
        ),
        "the woken listen didn't hear the command: {heard:?}"
    );
}

/// A connection the machine holds answers the hub's command between its
/// own messages, while it waits for its next poll (decision 176).
#[tokio::test]
async fn a_held_connection_answers_the_hubs_command() {
    let hub = keeping_reports(1);
    let connector = Arc::new(LoopbackHubConnector::to(hub.pairing.clone()));
    let clock = Arc::new(FakeClock::new(hub.clock.now()));
    let sync = sync_taking_commands(&hub, connector.clone(), clock.clone()).await;
    let result_kind = domain::fleet::command_result_kind();
    let heartbeat = domain::fleet::heartbeat_kind();
    let payload = api::sync::RunPlanPayload {
        command_id: Uuid::from_u128((0x0191_u128 << 112) | 1)
            .hyphenated()
            .to_string(),
        requested_at: u64::try_from(hub.clock.now().as_second()).unwrap(),
        plan_id: "photos".to_owned(),
        session: Some("0123456789abcdef".to_owned()),
    }
    .to_bytes();
    let watched = async {
        for _ in 0..10_000 {
            if !sent_of(&connector, &heartbeat).is_empty() {
                break;
            }
            tokio::task::yield_now().await;
        }
        connector.send_command(domain::fleet::run_plan_kind(), payload);
        for _ in 0..200 {
            if !sent_of(&connector, &result_kind).is_empty() {
                return true;
            }
            clock.advance(crate::sync::POLL);
            tokio::task::yield_now().await;
        }
        false
    };
    let running = std::pin::pin!(sync.run());
    let watched = std::pin::pin!(watched);
    let answered = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        futures::future::select(running, watched),
    )
    .await;
    assert!(
        matches!(answered, Ok(futures::future::Either::Right((true, _)))),
        "the machine didn't answer the hub's command"
    );
    let results = sent_of(&connector, &result_kind);
    let result = api::sync::CommandResultPayload::from_bytes(&results[0]).unwrap();
    assert_eq!(result.result, "started", "{result:?}");
}

/// How long [`SlowStart`]'s backups take to start: longer than the hub
/// waits for an answer, and than three heartbeats.
const SLOW_START: SignedDuration = SignedDuration::from_secs(95);

/// The hub's runs for a sync whose backups take [`SLOW_START`] on `clock`
/// to start, as reading a repository's secrets can (a command or a
/// keyring that is slow to answer): each is admitted and queued as the
/// operation `0x0e` at once, and starts that long after.
struct SlowStart {
    clock: Arc<FakeClock>,
}

#[async_trait]
impl crate::hub_commands::HubRuns for SlowStart {
    async fn going(&self, _plan: &domain::PlanId) -> Option<domain::OperationId> {
        None
    }

    async fn queue(
        &self,
        _plan: &domain::PlanId,
        _asked_by: Option<domain::access::SessionTag>,
    ) -> Result<domain::OperationId, crate::hub_commands::HubRunRefused> {
        let clock = self.clock.clone();
        tokio::spawn(async move {
            crate::ports::Clock::sleep(&*clock, SLOW_START).await;
        });
        Ok(domain::OperationId::from_uuid(Uuid::from_u128(0x0e)))
    }

    async fn cancel(
        &self,
        _operation: &domain::OperationId,
    ) -> Result<(), crate::hub_commands::HubCancelRefused> {
        Err(crate::hub_commands::HubCancelRefused::Unknown)
    }
}

/// A held connection answers the hub's `run-plan` once the backup is
/// admitted and queued, not once it has started: a start that takes 95
/// seconds neither keeps the answer past the hub's 20 seconds nor stops
/// the heartbeats every 30, so the hub keeps the machine online and never
/// says it had no answer for a backup that runs (decision 176).
#[tokio::test]
async fn a_held_connection_answers_and_beats_while_the_hubs_backup_starts() {
    use crate::ports::Clock as _;

    let hub = keeping_reports(1);
    let identity = approved(&hub).await;
    let connector = Arc::new(LoopbackHubConnector::to(hub.pairing.clone()));
    let clock = Arc::new(FakeClock::new(hub.clock.now()));
    let sync = crate::sync::SyncWithHub::new(
        connecting(identity, connector.clone()),
        Arc::new(crate::fakes::InMemoryOutbox::new(
            domain::fleet::OutboxEpoch::from_uuid(Uuid::from_u128(0xe1)),
        )),
        clock.clone(),
        agent_id(1),
        hostname(1),
        None,
    )
    .with_commands(Arc::new(crate::hub_commands::AnswerHubCommands::new(
        consenting(&hub).await,
        Arc::new(crate::fakes::InMemoryCommandLedger::default()),
        Arc::new(SlowStart {
            clock: clock.clone(),
        }),
        clock.clone(),
    )));
    let result_kind = domain::fleet::command_result_kind();
    let heartbeat = domain::fleet::heartbeat_kind();
    let watched = async {
        for _ in 0..10_000 {
            if !sent_of(&connector, &heartbeat).is_empty() {
                break;
            }
            tokio::task::yield_now().await;
        }
        connector.send_command(
            domain::fleet::run_plan_kind(),
            run_photos(1, hub.clock.now()),
        );
        let asked = clock.monotonic();
        let beats = sent_of(&connector, &heartbeat).len();
        let mut answered_after = None;
        // Two minutes of the machine's clock, a second at a time.
        for _ in 0..120 {
            for _ in 0..50 {
                tokio::task::yield_now().await;
            }
            if answered_after.is_none() && !sent_of(&connector, &result_kind).is_empty() {
                answered_after = Some(clock.monotonic().saturating_sub(asked));
            }
            clock.advance(SignedDuration::from_secs(1));
        }
        (
            answered_after,
            sent_of(&connector, &heartbeat).len() - beats,
        )
    };
    let running = std::pin::pin!(sync.run());
    let watched = std::pin::pin!(watched);
    let Ok(futures::future::Either::Right(((answered_after, beats), _))) = tokio::time::timeout(
        std::time::Duration::from_secs(10),
        futures::future::select(running, watched),
    )
    .await
    else {
        panic!("the watch didn't end");
    };
    assert!(
        answered_after.is_some_and(|after| after <= SignedDuration::from_secs(20)),
        "the machine answered after {answered_after:?}"
    );
    assert!(beats >= 3, "{beats} heartbeats in two minutes");
    let results = sent_of(&connector, &result_kind);
    let result = api::sync::CommandResultPayload::from_bytes(&results[0]).unwrap();
    assert_eq!(result.result, "started", "{result:?}");
}

/// The kinds of the signed messages the agent sent on `connector`, in
/// order.
fn kinds_sent(connector: &LoopbackHubConnector) -> Vec<WireName> {
    connector
        .sent()
        .iter()
        .filter_map(
            |text| match agent_message(&AgentFrame::from_text(text).ok()?) {
                Ok(AgentMessage::Signed(envelope)) => Some(envelope.kind),
                _ => None,
            },
        )
        .collect()
}

/// A machine answers the hub's commands that came while it replayed its
/// outbox between its windows of reports, not after the whole replay, so
/// none waits on a long backlog past the hub's 20 seconds (decision 176).
#[tokio::test]
async fn a_replay_answers_the_hubs_commands_between_its_windows() {
    use crate::ports::Outbox as _;
    use domain::fleet::{AgentReport, Happening, OutboxEpoch, SEND_WINDOW, report_kind};

    let hub = keeping_reports(1);
    let identity = approved(&hub).await;
    let connector = Arc::new(LoopbackHubConnector::to(hub.pairing.clone()));
    let clock = Arc::new(FakeClock::new(hub.clock.now()));
    let outbox = Arc::new(crate::fakes::InMemoryOutbox::new(OutboxEpoch::from_uuid(
        Uuid::from_u128(0xe1),
    )));
    for number in 0..=SEND_WINDOW {
        outbox
            .append(&AgentReport {
                op_id: domain::OperationId::from_uuid(Uuid::from_u128(
                    0x0b00 + u128::try_from(number).unwrap(),
                )),
                happening: Happening::Started,
                at: EpochSeconds::from_seconds(1_800_000_000),
                warnings: domain::fleet::WarningCounts::none(),
            })
            .await
            .unwrap();
    }
    let sync = crate::sync::SyncWithHub::new(
        connecting(identity, connector.clone()),
        outbox,
        clock.clone(),
        agent_id(1),
        hostname(1),
        None,
    )
    .with_commands(answering(&hub, clock).await);
    connector.send_command(
        domain::fleet::run_plan_kind(),
        run_photos(1, hub.clock.now()),
    );
    connector.send_commands_ahead();
    sync.sync_once().await.unwrap();
    let kinds = kinds_sent(&connector);
    let answered = kinds
        .iter()
        .position(|kind| *kind == domain::fleet::command_result_kind());
    let last_report = kinds.iter().rposition(|kind| *kind == report_kind());
    assert!(
        matches!((answered, last_report), (Some(answered), Some(last)) if answered < last),
        "{kinds:?}"
    );
}

/// A machine holding as many of the hub's commands unanswered as the hub
/// waits on, as through a long replay, keeps its connection when the hub
/// sends another: it drops the oldest, which the hub has stopped waiting
/// for, answers it expired, and answers the rest (decision 176).
#[tokio::test]
async fn a_machine_holding_its_limit_of_commands_answers_the_oldest_expired() {
    use domain::fleet::{Accepts, MAX_COMMANDS_IN_FLIGHT, command_result_kind, run_plan_kind};

    let hub = keeping_reports(1);
    let identity = approved(&hub).await;
    let connector = Arc::new(LoopbackHubConnector::to(hub.pairing.clone()));
    let (_, mut channel) = connecting(identity, connector.clone())
        .connect_accepting(agent_id(1), hostname(1), None, None, Some(Accepts::all()))
        .await
        .unwrap();
    channel.send_report(&one_report()).await.unwrap();
    channel.receive_ack().await.unwrap();
    let sent = u128::try_from(MAX_COMMANDS_IN_FLIGHT).unwrap() + 1;
    for number in 1..=sent {
        connector.send_command(run_plan_kind(), run_photos(number, hub.clock.now()));
    }
    connector.send_commands_ahead();
    channel.send_heartbeat(None).await.unwrap();
    channel
        .receive_heartbeat_ack()
        .await
        .expect("the machine keeps its connection");
    answering(&hub, Arc::new(FakeClock::new(hub.clock.now())))
        .await
        .answer_held(&mut channel)
        .await
        .unwrap();
    let results: Vec<(String, String, Option<String>)> =
        sent_of(&connector, &command_result_kind())
            .iter()
            .map(|bytes| {
                let result = api::sync::CommandResultPayload::from_bytes(bytes).unwrap();
                (result.command_id, result.result, result.code)
            })
            .collect();
    let id = |number: u128| {
        Uuid::from_u128((0x0191_u128 << 112) | number)
            .hyphenated()
            .to_string()
    };
    assert_eq!(
        results
            .first()
            .map(|(id, _, code)| (id.clone(), code.clone())),
        Some((id(1), Some("command-expired".to_owned())))
    );
    let answered: Vec<String> = results.into_iter().map(|(id, ..)| id).collect();
    assert_eq!(answered, (1..=sent).map(id).collect::<Vec<_>>());
}

/// A machine holds as many of the hub's reads unanswered as it does
/// commands, and refuses each read past them at once rather than drop one
/// unanswered: the hub never waits 15 seconds for a read the machine let
/// go. Past twice as many, the oldest refused is forgotten unanswered.
/// This machine answers no read, so each it held is refused as a kind it
/// didn't name.
#[tokio::test]
async fn a_machine_holding_its_limit_of_reads_refuses_the_next_busy() {
    use domain::fleet::{Accepts, MAX_COMMANDS_IN_FLIGHT, read_kind, read_result_kind};

    let most = u128::try_from(MAX_COMMANDS_IN_FLIGHT).unwrap();
    let id = |number: u128| {
        Uuid::from_u128((0x0192_u128 << 112) | number)
            .hyphenated()
            .to_string()
    };
    let busy = |numbers: std::ops::RangeInclusive<u128>| {
        numbers
            .map(|number| (id(number), "read-busy".to_owned()))
            .collect::<Vec<_>>()
    };
    let held = (1..=most).map(|number| (id(number), "read-kind-not-accepted".to_owned()));
    for (sent, refused) in [
        (most, Vec::new()),
        (most + 1, busy(most + 1..=most + 1)),
        (2 * most + 1, busy(most + 2..=2 * most + 1)),
    ] {
        let hub = keeping_reports(1);
        let identity = approved(&hub).await;
        let connector = Arc::new(LoopbackHubConnector::to(hub.pairing.clone()));
        let (_, mut channel) = connecting(identity, connector.clone())
            .connect_accepting(agent_id(1), hostname(1), None, None, Some(Accepts::all()))
            .await
            .unwrap();
        channel.send_report(&one_report()).await.unwrap();
        channel.receive_ack().await.unwrap();
        for number in 1..=sent {
            let payload = api::sync::ReadPayload {
                read_id: id(number),
                kind: "op-log".to_owned(),
                op_id: id(0),
                before: None,
            };
            connector.send_command(read_kind(), payload.to_bytes());
        }
        connector.send_commands_ahead();
        channel.send_heartbeat(None).await.unwrap();
        channel
            .receive_heartbeat_ack()
            .await
            .expect("the machine keeps its connection");
        answering(&hub, Arc::new(FakeClock::new(hub.clock.now())))
            .await
            .answer_held(&mut channel)
            .await
            .unwrap();
        let answered: Vec<(String, String)> = sent_of(&connector, &read_result_kind())
            .iter()
            .map(|bytes| {
                let result = api::sync::ReadResultPayload::from_bytes(bytes).unwrap();
                (result.read_id, result.code.unwrap())
            })
            .collect();
        let expected: Vec<(String, String)> = refused.into_iter().chain(held.clone()).collect();
        assert_eq!(answered, expected, "{sent} reads sent");
    }
}

/// A machine keeps at most as many of the hub's commands unanswered as the
/// hub waits on, and as many of those it dropped to make room: past both,
/// the oldest dropped is forgotten unanswered, the next dropped are each
/// answered expired, and the newest are answered (decision 176).
#[tokio::test]
async fn a_machine_forgets_the_oldest_of_more_commands_dropped_than_it_holds() {
    use domain::fleet::{Accepts, MAX_COMMANDS_IN_FLIGHT, command_result_kind, run_plan_kind};

    let hub = keeping_reports(1);
    let identity = approved(&hub).await;
    let connector = Arc::new(LoopbackHubConnector::to(hub.pairing.clone()));
    let (_, mut channel) = connecting(identity, connector.clone())
        .connect_accepting(agent_id(1), hostname(1), None, None, Some(Accepts::all()))
        .await
        .unwrap();
    channel.send_report(&one_report()).await.unwrap();
    channel.receive_ack().await.unwrap();
    let held = u128::try_from(MAX_COMMANDS_IN_FLIGHT).unwrap();
    let sent = 2 * held + 1;
    for number in 1..=sent {
        connector.send_command(run_plan_kind(), run_photos(number, hub.clock.now()));
    }
    connector.send_commands_ahead();
    channel.send_heartbeat(None).await.unwrap();
    channel
        .receive_heartbeat_ack()
        .await
        .expect("the machine keeps its connection");
    answering(&hub, Arc::new(FakeClock::new(hub.clock.now())))
        .await
        .answer_held(&mut channel)
        .await
        .unwrap();
    let answered: Vec<(String, bool)> = sent_of(&connector, &command_result_kind())
        .iter()
        .map(|bytes| {
            let result = api::sync::CommandResultPayload::from_bytes(bytes).unwrap();
            let expired = result.code.as_deref() == Some("command-expired");
            (result.command_id, expired)
        })
        .collect();
    let id = |number: u128| {
        Uuid::from_u128((0x0191_u128 << 112) | number)
            .hyphenated()
            .to_string()
    };
    let expected: Vec<(String, bool)> = (2..=held + 1)
        .map(|number| (id(number), true))
        .chain((held + 2..=sent).map(|number| (id(number), false)))
        .collect();
    assert_eq!(answered, expected);
}

/// A live connection to the hub that takes its commands and reads, and
/// the connector that carries it.
async fn listening_channel() -> (
    Arc<LoopbackHubConnector>,
    crate::pairing::AgentChannel,
    Timestamp,
) {
    let hub = keeping_reports(1);
    let identity = approved(&hub).await;
    let connector = Arc::new(LoopbackHubConnector::to(hub.pairing.clone()));
    let (_, mut channel) = connecting(identity, connector.clone())
        .connect_accepting(
            agent_id(1),
            hostname(1),
            None,
            None,
            Some(domain::fleet::Accepts::all()),
        )
        .await
        .unwrap();
    channel.send_report(&one_report()).await.unwrap();
    channel.receive_ack().await.unwrap();
    (connector, channel, hub.clock.now())
}

/// The hub's read of the run `0x0f`'s newest page, its ID `0x0192`.
fn read_payload() -> Vec<u8> {
    api::sync::ReadPayload {
        read_id: Uuid::from_u128(0x0192).hyphenated().to_string(),
        kind: "op-log".to_owned(),
        op_id: Uuid::from_u128(0x0f).hyphenated().to_string(),
        before: None,
    }
    .to_bytes()
}

/// A listen given up before the hub sent anything loses nothing: the next
/// listen hears the command the hub sent after it.
#[tokio::test]
async fn a_listen_given_up_loses_no_command() {
    use futures::FutureExt;

    let (connector, mut channel, now) = listening_channel().await;
    assert!(
        channel.listen().now_or_never().is_none(),
        "the hub sent nothing yet"
    );
    connector.send_command(domain::fleet::run_plan_kind(), run_photos(1, now));
    let heard = tokio::time::timeout(std::time::Duration::from_secs(5), channel.listen())
        .await
        .expect("the listen heard the command within 5 seconds");
    assert!(
        matches!(heard, Ok(crate::hub_commands::Heard::Command(_))),
        "{heard:?}"
    );
}

/// The hub's command is heard before its read that came first: a command
/// waits on a budget of its own, a read only shows a page.
#[tokio::test]
async fn a_listen_hears_the_commands_before_the_reads() {
    use futures::FutureExt as _;

    use crate::hub_commands::Heard;

    let (connector, mut channel, now) = listening_channel().await;
    connector.send_command(domain::fleet::read_kind(), read_payload());
    connector.send_command(domain::fleet::run_plan_kind(), run_photos(1, now));
    // The heartbeat's answer comes after both, which the channel keeps.
    connector.send_commands_ahead();
    channel.send_heartbeat(None).await.unwrap();
    channel.receive_heartbeat_ack().await.unwrap();
    // Both are kept already: each listen hears one at once.
    let first = channel
        .listen()
        .now_or_never()
        .expect("the channel kept the command")
        .unwrap();
    let second = channel
        .listen()
        .now_or_never()
        .expect("the channel kept the read")
        .unwrap();
    assert!(matches!(first, Heard::Command(_)), "{first:?}");
    assert!(matches!(second, Heard::Read(_)), "{second:?}");
}

/// A `Read` the agent can't make out ends the connection, as any other
/// unreadable message of the hub's does.
#[tokio::test]
async fn a_read_the_agent_cant_make_out_ends_the_connection() {
    let (connector, mut channel, _) = listening_channel().await;
    connector.send_command(domain::fleet::read_kind(), b"not a read".to_vec());
    let heard = tokio::time::timeout(std::time::Duration::from_secs(5), channel.listen())
        .await
        .expect("the listen heard the read within 5 seconds");
    assert!(
        matches!(heard, Err(crate::pairing::ChannelError::OutOfTurn)),
        "{heard:?}"
    );
}

/// A run log whose pages never come, as a store that stalls: `entered`
/// says a page was asked of it, so a test knows the read reached it.
#[derive(Default)]
struct NeverPages {
    entered: tokio::sync::Notify,
}

#[async_trait]
impl crate::ports::RunLogStore for NeverPages {
    async fn keep(
        &self,
        _runs: &[domain::run_log::RunLines],
        _now: Timestamp,
    ) -> Result<(), crate::ports::StoreError> {
        Ok(())
    }

    async fn sweep(&self, _now: Timestamp) -> Result<(), crate::ports::StoreError> {
        Ok(())
    }

    async fn page(
        &self,
        _operation: domain::OperationId,
        _before: Option<u64>,
    ) -> Result<domain::run_log::RunLogPage, crate::ports::StoreError> {
        self.entered.notify_one();
        std::future::pending().await
    }
}

/// A held connection keeps beating while the hub reads a run's log from a
/// store that never answers: the machine gives the read up, the hub says
/// it had no answer, and the heartbeats, and the leases they renew, go on
/// every 30 seconds (decision 204, "Bounds on a read").
#[tokio::test]
async fn a_held_connection_beats_while_its_run_log_never_answers_a_read() {
    use crate::ports::OperationStore as _;
    use domain::execution::{Operation, OperationKind, Target, Trigger};

    let hub = keeping_reports(1);
    let identity = approved(&hub).await;
    let connector = Arc::new(LoopbackHubConnector::to(hub.pairing.clone()));
    let clock = Arc::new(FakeClock::new(hub.clock.now()));
    let operations = Arc::new(crate::fakes::InMemoryOperationStore::default());
    let run = Operation::queue(
        domain::OperationId::from_uuid(Uuid::from_u128(0x0f)),
        OperationKind::Fake,
        Trigger::Manual,
        Target {
            plan: None,
            repository: None,
        },
        hub.clock.now(),
    );
    operations.save(&run, None).await.unwrap();
    let store = Arc::new(NeverPages::default());
    let sync = crate::sync::SyncWithHub::new(
        connecting(identity, connector.clone()),
        Arc::new(crate::fakes::InMemoryOutbox::new(
            domain::fleet::OutboxEpoch::from_uuid(Uuid::from_u128(0xe1)),
        )),
        clock.clone(),
        agent_id(1),
        hostname(1),
        None,
    )
    .with_commands(Arc::new(
        crate::hub_commands::AnswerHubCommands::new(
            consenting(&hub).await,
            Arc::new(crate::fakes::InMemoryCommandLedger::default()),
            Arc::new(StartsOne),
            clock.clone(),
        )
        .with_reads(crate::hub_commands::HubReads {
            operations,
            run_logs: store.clone(),
        }),
    ));
    let heartbeat = domain::fleet::heartbeat_kind();
    let watched = async {
        for _ in 0..10_000 {
            if !sent_of(&connector, &heartbeat).is_empty() {
                break;
            }
            tokio::task::yield_now().await;
        }
        connector.send_command(domain::fleet::read_kind(), read_payload());
        // The two minutes start once the read has reached the store, so a
        // read never dispatched can't pass for one that stalls.
        store.entered.notified().await;
        let beats = sent_of(&connector, &heartbeat).len();
        // Two minutes of the machine's clock, a second at a time.
        for _ in 0..120 {
            for _ in 0..50 {
                tokio::task::yield_now().await;
            }
            clock.advance(SignedDuration::from_secs(1));
        }
        sent_of(&connector, &heartbeat).len() - beats
    };
    let running = std::pin::pin!(sync.run());
    let watched = std::pin::pin!(watched);
    let Ok(futures::future::Either::Right((beats, _))) = tokio::time::timeout(
        std::time::Duration::from_secs(10),
        futures::future::select(running, watched),
    )
    .await
    else {
        panic!("the watch didn't end");
    };
    assert!(beats >= 3, "{beats} heartbeats in two minutes");
    assert!(
        sent_of(&connector, &domain::fleet::read_result_kind()).is_empty(),
        "the machine answered a read it couldn't read"
    );
}
