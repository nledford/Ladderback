//! The hub's reads of its machines: who is sent one, one at a time, the
//! 15-second wait, and answers matched by a read's ID, used once.

use std::sync::Arc;

use api::ErrorCode;
use api::sync::{ReadLinePayload, ReadResultPayload};
use domain::fleet::{
    Accepts, AgentRecord, AgentStatus, Hostname, HubRead, PublicKey, READ_ANSWER_WITHIN, ReadId,
    read_kind, run_plan_kind,
};
use domain::{AgentId, OperationId, SignedDuration, Timestamp, Uuid};
use futures::{FutureExt as _, StreamExt as _};

use super::*;
use crate::fakes::{FakeClock, FakeSigning, InMemoryAgentRegistry, InMemoryIdentity, SeededRandom};
use crate::pairing::hub::presence::CommandQueue;
use crate::pairing::wire::read_read;

struct Hub {
    registry: Arc<InMemoryAgentRegistry>,
    clock: Arc<FakeClock>,
    pairing: Arc<HubPairing>,
}

fn now() -> Timestamp {
    Timestamp::from_second(1_800_000_000).unwrap()
}

fn hub() -> Hub {
    let registry = Arc::new(InMemoryAgentRegistry::new());
    let clock = Arc::new(FakeClock::new(now()));
    let pairing = HubPairing::new(
        registry.clone(),
        Arc::new(InMemoryIdentity::default()),
        Arc::new(FakeSigning),
        Arc::new(SeededRandom::new(1)),
        clock.clone(),
        "0.5.0-hub".to_owned(),
    );
    Hub {
        registry,
        clock,
        pairing: Arc::new(pairing),
    }
}

fn agent(n: u128) -> AgentId {
    AgentId::from_uuid(Uuid::from_u128(n))
}

fn op() -> OperationId {
    OperationId::from_uuid(Uuid::from_u128(0x0193_u128 << 112))
}

/// Machine `n`, as the hub holds it with `status`.
fn record(n: u128, status: AgentStatus) -> AgentRecord {
    AgentRecord {
        agent_id: agent(n),
        key: PublicKey::from_bytes([u8::try_from(n).unwrap(); 32]).unwrap(),
        hostname: Hostname::parse(&format!("laptop-{n}")).unwrap(),
        status,
        counter: 1,
        last_seen: now(),
        zone: None,
        version: None,
    }
}

/// The hub with machine 1 approved.
fn with_approved() -> Hub {
    let hub = hub();
    hub.registry
        .hold(record(1, AgentStatus::Approved { at: now() }));
    hub
}

/// Machine 1 live on connection `connection`, its `Hello` naming
/// `accepts`: the queue of what the hub sends it.
async fn live(hub: &Hub, connection: u64, accepts: Option<Accepts>) -> CommandQueue {
    hub.pairing
        .went_live_taking(agent(1), connection, Box::new(|| {}), accepts)
        .await
}

fn ask() -> ReadAsk {
    ReadAsk {
        agent: agent(1),
        read: HubRead::OpLog {
            op: op(),
            before: None,
        },
        beyond_loopback: false,
    }
}

/// The ID of the read the hub sent next on `queue`, now.
fn sent(queue: &mut CommandQueue) -> ReadId {
    let sent = queue
        .next()
        .now_or_never()
        .flatten()
        .expect("the hub sent a read");
    assert_eq!(sent.kind, read_kind());
    read_read(&sent.kind, &sent.payload)
        .unwrap()
        .expect("a read")
        .id
}

/// The machine's `ReadResult` to `id`: one line, numbered `number`.
fn page_of(id: ReadId, number: u64) -> Vec<u8> {
    ReadResultPayload {
        read_id: id.as_uuid().hyphenated().to_string(),
        lines: Some(vec![ReadLinePayload {
            number,
            at: "2027-01-15T08:00:00.000Z".to_owned(),
            level: "error".to_owned(),
            source: "ladderback::worker".to_owned(),
            message: "the repository couldn't be reached".to_owned(),
            cut: false,
        }]),
        next: None,
        let_go: Some(0),
        lost: Some(0),
        written: Some(1),
        code: None,
    }
    .to_bytes()
}

fn refusal_of(id: ReadId, code: &str) -> Vec<u8> {
    ReadResultPayload {
        read_id: id.as_uuid().hyphenated().to_string(),
        lines: None,
        next: None,
        let_go: None,
        lost: None,
        written: None,
        code: Some(code.to_owned()),
    }
    .to_bytes()
}

/// The machine's `ReadResult` to `id` holding a line of a level this build
/// doesn't know.
fn unreadable_of(id: ReadId) -> Vec<u8> {
    let mut payload = ReadResultPayload::from_bytes(&page_of(id, 1)).unwrap();
    if let Some(line) = payload.lines.as_mut().and_then(|lines| lines.first_mut()) {
        line.level = "loud".to_owned();
    }
    payload.to_bytes()
}

/// What `asked` comes to, failing within 5 seconds rather than waiting on a
/// clock no one moves when `what` never arrives.
async fn heard<T>(asked: impl Future<Output = T>, what: &str) -> T {
    tokio::time::timeout(std::time::Duration::from_secs(5), asked)
        .await
        .unwrap_or_else(|_| panic!("the asker heard {what} within 5 seconds"))
}

fn numbers(page: &ReadPage) -> Vec<u64> {
    page.lines.iter().map(|line| line.number).collect()
}

#[tokio::test]
async fn an_unknown_or_unapproved_machine_is_refused() {
    let hub = hub();
    assert_eq!(
        hub.pairing.read_asked(ask()).await,
        Err(ReadAskRefused::MachineUnknown)
    );
    hub.registry
        .hold(record(1, AgentStatus::Pending { since: now() }));
    assert_eq!(
        hub.pairing.read_asked(ask()).await,
        Err(ReadAskRefused::MachineUnknown)
    );
}

#[tokio::test]
async fn a_read_asked_beyond_loopback_with_sign_in_off_is_refused() {
    let hub = with_approved();
    let mut queue = live(&hub, 1, Some(Accepts::all())).await;
    let beyond = ReadAsk {
        beyond_loopback: true,
        ..ask()
    };
    assert_eq!(
        hub.pairing.read_asked(beyond).await,
        Err(ReadAskRefused::NeedsSignIn)
    );
    assert!(queue.next().now_or_never().flatten().is_none());
}

#[tokio::test]
async fn a_machine_offline_keeps_its_log() {
    let hub = with_approved();
    assert_eq!(
        hub.pairing.read_asked(ask()).await,
        Err(ReadAskRefused::OnMachine)
    );
}

/// A machine whose `accepts` doesn't name the read is sent nothing: one
/// that named nothing at all turned its hub's commands off, and any other
/// runs a release that doesn't send its logs.
#[tokio::test]
async fn a_machine_that_didnt_name_the_read_is_sent_nothing() {
    for (accepts, refused) in [
        (None, ReadAskRefused::Unsupported),
        (Some(Accepts::commands_only()), ReadAskRefused::Unsupported),
        (Some(Accepts::none()), ReadAskRefused::NotSent),
    ] {
        let hub = with_approved();
        let mut queue = live(&hub, 1, accepts.clone()).await;
        assert_eq!(
            hub.pairing.read_asked(ask()).now_or_never(),
            Some(Err(refused)),
            "{accepts:?}"
        );
        assert!(queue.next().now_or_never().flatten().is_none());
    }
}

#[tokio::test]
async fn the_hub_passes_on_the_page_the_machine_answers() {
    let hub = with_approved();
    crate::test_log::capture_the_log();
    let mut queue = live(&hub, 1, Some(Accepts::all())).await;
    let mut asked = Box::pin(hub.pairing.read_asked(ask()));
    assert!(futures::poll!(asked.as_mut()).is_pending());
    let id = sent(&mut queue);
    assert_eq!(
        hub.pairing.take_read_result(agent(1), &page_of(id, 7)),
        Ok(None)
    );
    let logged = crate::test_log::logged_by(module_path!().trim_end_matches("::tests"));
    assert!(
        logged.is_empty(),
        "a page read is passed on, not logged: {logged:?}"
    );
    let page = heard(asked, "the machine's page").await.unwrap();
    assert_eq!(numbers(&page), [7]);
    assert!(hub.pairing.reads.awaited.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_refusal_is_passed_on_by_its_code() {
    for (code, refused) in [
        ("run-log-not-sent", ReadAskRefused::NotSent),
        (
            "operation-unknown",
            ReadAskRefused::Refused(ErrorCode::OperationUnknown),
        ),
        ("read-busy", ReadAskRefused::Refused(ErrorCode::ReadBusy)),
    ] {
        let hub = with_approved();
        let mut queue = live(&hub, 1, Some(Accepts::all())).await;
        let mut asked = Box::pin(hub.pairing.read_asked(ask()));
        assert!(futures::poll!(asked.as_mut()).is_pending());
        let id = sent(&mut queue);
        hub.pairing
            .take_read_result(agent(1), &refusal_of(id, code))
            .unwrap();
        assert_eq!(
            heard(asked, "the machine's refusal").await,
            Err(refused),
            "{code}"
        );
    }
}

/// An answer the hub can't read answers its asker as no answer, and is
/// taken without closing the connection; the hub says so in its log,
/// without the lines the answer held (I4).
#[tokio::test]
async fn an_answer_the_hub_cant_read_is_heard_as_no_answer() {
    let hub = with_approved();
    crate::test_log::capture_the_log();
    let mut queue = live(&hub, 1, Some(Accepts::all())).await;
    let mut asked = Box::pin(hub.pairing.read_asked(ask()));
    assert!(futures::poll!(asked.as_mut()).is_pending());
    let id = sent(&mut queue);
    assert_eq!(
        hub.pairing.take_read_result(agent(1), &unreadable_of(id)),
        Ok(None)
    );
    let logged = crate::test_log::logged_by(module_path!().trim_end_matches("::tests"));
    assert!(
        matches!(logged.as_slice(), [(log::Level::Warn, line)]
            if !line.contains("the repository couldn't be reached")),
        "one warning, without the answer's lines: {logged:?}"
    );
    assert_eq!(
        heard(asked, "no answer").await,
        Err(ReadAskRefused::NoAnswer)
    );
}

/// An answer to a read from another machine, or to a read no one waits
/// for, reaches no one; a second answer to the same read is passed over.
#[tokio::test]
async fn an_answer_is_taken_once_and_only_from_the_machine_read() {
    let hub = with_approved();
    let mut queue = live(&hub, 1, Some(Accepts::all())).await;
    let mut asked = Box::pin(hub.pairing.read_asked(ask()));
    assert!(futures::poll!(asked.as_mut()).is_pending());
    let id = sent(&mut queue);
    hub.pairing
        .take_read_result(agent(2), &page_of(id, 1))
        .unwrap();
    assert!(futures::poll!(asked.as_mut()).is_pending());
    hub.pairing
        .take_read_result(agent(1), &page_of(id, 2))
        .unwrap();
    hub.pairing
        .take_read_result(agent(1), &page_of(id, 3))
        .unwrap();
    assert_eq!(
        numbers(&heard(asked, "the machine's page").await.unwrap()),
        [2]
    );
    assert_eq!(
        hub.pairing.take_read_result(agent(1), b"not json"),
        Err(MessageRefused::Unexpected)
    );
}

#[tokio::test]
async fn the_hub_waits_15_seconds_for_an_answer_and_takes_none_after() {
    let hub = with_approved();
    let mut queue = live(&hub, 1, Some(Accepts::all())).await;
    let mut asked = Box::pin(hub.pairing.read_asked(ask()));
    assert!(futures::poll!(asked.as_mut()).is_pending());
    let id = sent(&mut queue);
    hub.clock
        .advance(READ_ANSWER_WITHIN.saturating_sub(SignedDuration::from_secs(1)));
    assert!(futures::poll!(asked.as_mut()).is_pending());
    hub.clock.advance(SignedDuration::from_secs(1));
    assert_eq!(asked.await, Err(ReadAskRefused::NoAnswer));
    assert!(hub.pairing.reads.awaited.lock().unwrap().is_empty());
    // Too late: no one waits for it.
    assert_eq!(
        hub.pairing.take_read_result(agent(1), &page_of(id, 1)),
        Ok(None)
    );
}

/// A second read of the same machine waits for the first's answer before
/// it is sent; a read of another machine doesn't.
#[tokio::test]
async fn the_hub_has_one_read_in_flight_to_a_machine() {
    let hub = with_approved();
    hub.registry
        .hold(record(2, AgentStatus::Approved { at: now() }));
    let mut queue = live(&hub, 1, Some(Accepts::all())).await;
    let mut other = hub
        .pairing
        .went_live_taking(agent(2), 1, Box::new(|| {}), Some(Accepts::all()))
        .await;
    let mut first = Box::pin(hub.pairing.read_asked(ask()));
    let mut second = Box::pin(hub.pairing.read_asked(ask()));
    let mut elsewhere = std::pin::pin!(hub.pairing.read_asked(ReadAsk {
        agent: agent(2),
        ..ask()
    }));
    assert!(futures::poll!(first.as_mut()).is_pending());
    assert!(futures::poll!(second.as_mut()).is_pending());
    assert!(futures::poll!(elsewhere.as_mut()).is_pending());
    let id = sent(&mut queue);
    assert!(queue.next().now_or_never().is_none(), "a second read went");
    let _ = sent(&mut other);
    hub.pairing
        .take_read_result(agent(1), &page_of(id, 1))
        .unwrap();
    assert_eq!(
        numbers(&heard(first, "the first read's page").await.unwrap()),
        [1]
    );
    assert!(futures::poll!(second.as_mut()).is_pending());
    let again = sent(&mut queue);
    assert_ne!(again, id, "each read has its own ID");
    // A third ask, made while the second is in flight, waits its turn too.
    let mut third = std::pin::pin!(hub.pairing.read_asked(ask()));
    assert!(futures::poll!(third.as_mut()).is_pending());
    assert!(
        queue.next().now_or_never().is_none(),
        "a read went while another was in flight"
    );
    hub.pairing
        .take_read_result(agent(1), &page_of(again, 2))
        .unwrap();
    assert_eq!(
        numbers(&heard(second, "the second read's page").await.unwrap()),
        [2]
    );
    assert!(futures::poll!(third.as_mut()).is_pending());
    let _ = sent(&mut queue);
}

/// An asker that stops waiting, as a page closed, leaves no read awaited,
/// and the next read is sent at once.
#[tokio::test]
async fn a_read_no_one_waits_for_leaves_the_machine_free() {
    let hub = with_approved();
    let mut queue = live(&hub, 1, Some(Accepts::all())).await;
    let mut asked = Box::pin(hub.pairing.read_asked(ask()));
    assert!(futures::poll!(asked.as_mut()).is_pending());
    let _ = sent(&mut queue);
    drop(asked);
    assert!(hub.pairing.reads.awaited.lock().unwrap().is_empty());
    let mut next = std::pin::pin!(hub.pairing.read_asked(ask()));
    assert!(futures::poll!(next.as_mut()).is_pending());
    let _ = sent(&mut queue);
}

/// A read whose asker stopped waiting while it sat in the connection's
/// queue isn't worth sending: the transport passes it over, so the next
/// read isn't held behind it. A read still awaited, and any other
/// command, is.
#[tokio::test]
async fn a_queued_read_no_one_waits_for_is_passed_over() {
    let hub = with_approved();
    let mut queue = live(&hub, 1, Some(Accepts::all())).await;
    let mut asked = Box::pin(hub.pairing.read_asked(ask()));
    assert!(futures::poll!(asked.as_mut()).is_pending());
    let queued = queue
        .next()
        .now_or_never()
        .flatten()
        .expect("the hub queued a read");
    assert!(hub.pairing.still_asked(&queued.kind, &queued.payload));
    drop(asked);
    assert!(!hub.pairing.still_asked(&queued.kind, &queued.payload));
    assert!(hub.pairing.still_asked(&run_plan_kind(), b"{}"));
}

/// A read waiting on a machine whose connection ends is told at once that
/// the machine didn't answer.
#[tokio::test]
async fn a_read_on_a_connection_that_ends_hears_at_once() {
    let hub = with_approved();
    let mut queue = live(&hub, 1, Some(Accepts::all())).await;
    let mut asked = Box::pin(hub.pairing.read_asked(ask()));
    assert!(futures::poll!(asked.as_mut()).is_pending());
    let _ = sent(&mut queue);
    hub.pairing.went_away(agent(1), 1).await;
    assert_eq!(asked.now_or_never(), Some(Err(ReadAskRefused::NoAnswer)));
}

/// The end of a connection lets go only of the reads awaited on it: a read
/// on the machine's newer connection, and a read of another machine, are
/// still answered.
#[tokio::test]
async fn the_end_of_a_connection_lets_go_only_of_its_own_reads() {
    let hub = with_approved();
    hub.registry
        .hold(record(2, AgentStatus::Approved { at: now() }));
    let _stale = live(&hub, 1, Some(Accepts::all())).await;
    let mut queue = live(&hub, 2, Some(Accepts::all())).await;
    let mut other = hub
        .pairing
        .went_live_taking(agent(2), 3, Box::new(|| {}), Some(Accepts::all()))
        .await;
    let mut asked = Box::pin(hub.pairing.read_asked(ask()));
    let mut elsewhere = Box::pin(hub.pairing.read_asked(ReadAsk {
        agent: agent(2),
        ..ask()
    }));
    assert!(futures::poll!(asked.as_mut()).is_pending());
    assert!(futures::poll!(elsewhere.as_mut()).is_pending());
    let id = sent(&mut queue);
    let other_id = sent(&mut other);
    // The connection the newer one replaced ends: the read on the newer
    // one is still awaited.
    hub.pairing.went_away(agent(1), 1).await;
    hub.pairing
        .take_read_result(agent(1), &page_of(id, 1))
        .unwrap();
    assert_eq!(
        numbers(&heard(asked, "the machine's page").await.unwrap()),
        [1]
    );
    // Machine 1 goes: machine 2's read is still awaited.
    let mut again = Box::pin(hub.pairing.read_asked(ask()));
    assert!(futures::poll!(again.as_mut()).is_pending());
    let _ = sent(&mut queue);
    hub.pairing.went_away(agent(1), 2).await;
    assert_eq!(again.now_or_never(), Some(Err(ReadAskRefused::NoAnswer)));
    hub.pairing
        .take_read_result(agent(2), &page_of(other_id, 2))
        .unwrap();
    assert_eq!(
        numbers(&heard(elsewhere, "the other machine's page").await.unwrap()),
        [2]
    );
}

/// An ask waiting for the machine's turn counts that wait in its 15
/// seconds; with one read in flight and one waiting, a third is refused as
/// busy at once, sending nothing.
#[tokio::test]
async fn a_waiting_ask_hears_within_15_seconds_and_a_third_is_busy() {
    let hub = with_approved();
    let mut queue = live(&hub, 1, Some(Accepts::all())).await;
    let mut first = Box::pin(hub.pairing.read_asked(ask()));
    assert!(futures::poll!(first.as_mut()).is_pending());
    let _ = sent(&mut queue);
    hub.clock.advance(SignedDuration::from_secs(10));
    let mut second = Box::pin(hub.pairing.read_asked(ask()));
    assert!(futures::poll!(second.as_mut()).is_pending());
    assert_eq!(
        hub.pairing.read_asked(ask()).now_or_never(),
        Some(Err(ReadAskRefused::Busy))
    );
    assert!(
        queue.next().now_or_never().is_none(),
        "a busy ask sent a read"
    );
    hub.clock.advance(SignedDuration::from_secs(5));
    assert_eq!(first.await, Err(ReadAskRefused::NoAnswer));
    // The second's turn comes 5 seconds into its wait: 10 are left.
    assert!(futures::poll!(second.as_mut()).is_pending());
    let _ = sent(&mut queue);
    hub.clock.advance(SignedDuration::from_secs(9));
    assert!(futures::poll!(second.as_mut()).is_pending());
    hub.clock.advance(SignedDuration::from_secs(1));
    assert_eq!(second.await, Err(ReadAskRefused::NoAnswer));
    // Both ended: the machine is read again.
    let mut again = std::pin::pin!(hub.pairing.read_asked(ask()));
    assert!(futures::poll!(again.as_mut()).is_pending());
    let _ = sent(&mut queue);
}

/// The hub's look at the machine in its registry counts in the ask's 15
/// seconds: one that takes 10 leaves 5 for the answer, and one that
/// doesn't answer within them is heard as the hub unavailable, sending
/// nothing.
#[tokio::test]
async fn the_registrys_look_at_the_machine_counts_in_the_15_seconds() {
    let hub = with_approved();
    let mut queue = live(&hub, 1, Some(Accepts::all())).await;
    hub.registry
        .takes_to_read(hub.clock.clone(), SignedDuration::from_secs(10));
    let mut asked = Box::pin(hub.pairing.read_asked(ask()));
    assert!(futures::poll!(asked.as_mut()).is_pending());
    hub.clock.advance(SignedDuration::from_secs(10));
    assert!(futures::poll!(asked.as_mut()).is_pending());
    let _ = sent(&mut queue);
    hub.clock.advance(SignedDuration::from_secs(5));
    assert_eq!(asked.now_or_never(), Some(Err(ReadAskRefused::NoAnswer)));

    hub.registry
        .takes_to_read(hub.clock.clone(), SignedDuration::from_mins(1));
    let mut asked = Box::pin(hub.pairing.read_asked(ask()));
    assert!(futures::poll!(asked.as_mut()).is_pending());
    hub.clock.advance(READ_ANSWER_WITHIN);
    assert_eq!(asked.now_or_never(), Some(Err(ReadAskRefused::Unavailable)));
    assert!(queue.next().now_or_never().is_none(), "a read was sent");
}

/// A machine removed while its reads wait lets go of them: the read in
/// flight hears no answer, and the ask waiting for its turn is told the
/// machine is unknown, not that its log waits on it.
#[tokio::test]
async fn a_removed_machines_waiting_ask_is_told_it_is_unknown() {
    let hub = with_approved();
    let mut queue = live(&hub, 1, Some(Accepts::all())).await;
    let mut first = Box::pin(hub.pairing.read_asked(ask()));
    let mut second = Box::pin(hub.pairing.read_asked(ask()));
    assert!(futures::poll!(first.as_mut()).is_pending());
    assert!(futures::poll!(second.as_mut()).is_pending());
    let _ = sent(&mut queue);
    let key = record(1, AgentStatus::Approved { at: now() }).key;
    hub.pairing
        .remove_now(agent(1), key, domain::fleet::Leaving::Removed)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        first.now_or_never(),
        Some(Err(ReadAskRefused::NoAnswer)),
        "the read in flight heard at once"
    );
    assert_eq!(
        heard(second, "the refusal").await,
        Err(ReadAskRefused::MachineUnknown)
    );
}

/// A hub that can't read its machines, or make a read's ID, sends nothing.
#[tokio::test]
async fn a_hub_that_cant_read_its_machines_or_make_an_id_is_unavailable() {
    let hub = with_approved();
    let mut queue = live(&hub, 1, Some(Accepts::all())).await;
    hub.registry
        .fails_to_read(crate::ports::StoreError::Unavailable {
            detail: "demo".to_owned(),
        });
    assert_eq!(
        hub.pairing.read_asked(ask()).now_or_never(),
        Some(Err(ReadAskRefused::Unavailable)),
        "refused at once"
    );
    assert!(queue.next().now_or_never().is_none());

    let registry = Arc::new(InMemoryAgentRegistry::new());
    registry.hold(record(1, AgentStatus::Approved { at: now() }));
    let pairing = HubPairing::new(
        registry,
        Arc::new(InMemoryIdentity::default()),
        Arc::new(FakeSigning),
        Arc::new(NoRandomness),
        Arc::new(FakeClock::new(now())),
        "0.5.0-hub".to_owned(),
    );
    let mut queue = pairing
        .went_live_taking(agent(1), 1, Box::new(|| {}), Some(Accepts::all()))
        .await;
    assert_eq!(
        pairing.read_asked(ask()).now_or_never(),
        Some(Err(ReadAskRefused::Unavailable)),
        "refused at once"
    );
    assert!(queue.next().now_or_never().is_none());
}

struct NoRandomness;

impl crate::ports::Random for NoRandomness {
    fn draw(&self) -> domain::execution::next_run::RandomDraw {
        panic!("a read draws no jitter")
    }

    fn token(&self) -> Result<[u8; domain::access::TOKEN_BYTES], crate::ports::RandomUnavailable> {
        Err(crate::ports::RandomUnavailable("no entropy".to_owned()))
    }
}

/// A machine whose connection can take no more is sent no read: a line
/// closed under the hub says the log is on the machine.
#[tokio::test]
async fn a_line_that_takes_no_read_sends_none() {
    let hub = with_approved();
    let queue = live(&hub, 1, Some(Accepts::all())).await;
    drop(queue);
    assert_eq!(
        hub.pairing.read_asked(ask()).await,
        Err(ReadAskRefused::OnMachine)
    );
    assert!(hub.pairing.reads.awaited.lock().unwrap().is_empty());
}

#[test]
fn each_refusal_names_its_code() {
    for (refused, code) in [
        (ReadAskRefused::NeedsSignIn, ErrorCode::PairingNeedsSignIn),
        (ReadAskRefused::MachineUnknown, ErrorCode::MachineUnknown),
        (ReadAskRefused::OnMachine, ErrorCode::RunLogOnMachine),
        (ReadAskRefused::Unsupported, ErrorCode::RunLogUnsupported),
        (ReadAskRefused::NotSent, ErrorCode::RunLogNotSent),
        (ReadAskRefused::NoAnswer, ErrorCode::RunLogNoAnswer),
        (ReadAskRefused::Busy, ErrorCode::ReadBusy),
        (
            ReadAskRefused::Refused(ErrorCode::OperationUnknown),
            ErrorCode::OperationUnknown,
        ),
        (ReadAskRefused::Unavailable, ErrorCode::HubUnavailable),
    ] {
        assert_eq!(refused.code(), code);
    }
}
