//! Steps for `features/fleet/hub_reads_run_log.feature`: a person on the
//! hub reads a run's log a page at a time from a connected machine, which
//! answers from the run log it keeps (§16, decision 204, points 4 to 8).
//! The machine is the one `hub_commands` connects, its run log and
//! operation log kept in memory; the hub reads through
//! [`HubPairing::read_asked`](app::pairing::HubPairing::read_asked), and
//! the machine answers through its use case.

use std::sync::Arc;

use api::sync::{ReadPayload, ReadResultPayload};
use app::fakes::{InMemoryOperationStore, InMemoryRunLog};
use app::hub_commands::HubReads;
use app::pairing::{ReadAsk, ReadAskRefused, ReadPage};
use app::ports::{Clock, OperationStore, RunLogStore};
use cucumber::{given, then, when};
use domain::daemon_log::{CUT, LogLevel, LogLine};
use domain::execution::{FailureReason, Operation, OperationKind, Target, Trigger};
use domain::fleet::{HubRead, MAX_COMMANDS_IN_FLIGHT, read_kind, read_result_kind};
use domain::run_log::RunLines;
use domain::{OperationId, SignedDuration, Uuid};
use futures::FutureExt;
use futures::future::{Either, join3, select};

use super::{Agent, Side, connected, live_side, payload_of, side};

/// The machine's run log and operation log, the hub's reads of them and
/// what the hub told the people who asked.
pub(super) struct ReadSide {
    run_log: Arc<InMemoryRunLog>,
    /// Whether the machine runs a release that answers no read.
    no_logs: bool,
    /// The backups the machine ran, oldest first, with the messages each
    /// logged, oldest first.
    ran: Vec<(OperationId, Vec<String>)>,
    /// The reads made so far.
    reads: u128,
    /// The machine's operations and run logs as they were before the last
    /// read.
    before: Option<String>,
    /// What the hub told each person who asked, in order.
    told: Vec<Result<ReadPage, ReadAskRefused>>,
    /// Whether the machine heard a second read before it answered the first.
    overlapped: Option<bool>,
}

impl Default for ReadSide {
    fn default() -> Self {
        Self {
            run_log: Arc::new(InMemoryRunLog::with_operations(Arc::new(
                InMemoryOperationStore::default(),
            ))),
            no_logs: false,
            ran: Vec::new(),
            reads: 0,
            before: None,
            told: Vec::new(),
            overlapped: None,
        }
    }
}

impl ReadSide {
    /// Whether the machine answers its hub's reads.
    pub(super) fn sends_logs(&self) -> bool {
        !self.no_logs
    }

    /// Where the machine answers its hub's reads from.
    pub(super) fn hub_reads(&self) -> HubReads {
        HubReads {
            operations: self.run_log.operations(),
            run_logs: Arc::clone(&self.run_log) as Arc<dyn RunLogStore>,
        }
    }

    /// Whether the hub told anyone of a read since the last command was
    /// asked.
    pub(super) fn told_any(&self) -> bool {
        !self.told.is_empty()
    }

    /// Forgets what the hub told of reads, as a command is asked: what the
    /// person hears next is the command's.
    pub(super) fn forget_told(&mut self) {
        self.told.clear();
    }

    /// The code of the hub's last refusal, by its name on the wire.
    pub(super) fn refused_code(&self) -> Option<String> {
        let Some(Err(refused)) = self.told.last() else {
            return None;
        };
        serde_json::to_value(refused.code())
            .ok()
            .and_then(|name| name.as_str().map(str::to_owned))
    }

    fn logged(&self) -> &(OperationId, Vec<String>) {
        self.ran.last().expect("the machine ran a backup")
    }

    /// The payload of the hub's next read of `op`'s newest page, as the
    /// hub signs it.
    fn read_of(&mut self, op: OperationId) -> Vec<u8> {
        self.reads += 1;
        ReadPayload {
            read_id: Uuid::from_u128((0x0192_u128 << 112) | self.reads)
                .hyphenated()
                .to_string(),
            kind: "op-log".to_owned(),
            op_id: op.as_uuid().hyphenated().to_string(),
            before: None,
        }
        .to_bytes()
    }

    /// The last page the hub showed.
    fn page(&self) -> &ReadPage {
        match self.told.last() {
            Some(Ok(page)) => page,
            told => panic!("the hub showed no page: {told:?}"),
        }
    }

    /// Everything the machine keeps of its runs, as text to compare.
    async fn snapshot(&self) -> String {
        let operations = self.run_log.operations();
        let mut kept = String::new();
        for (op, _) in &self.ran {
            let operation = operations.get(*op).await.expect("the operation log");
            let mut before = None;
            loop {
                let page = self.run_log.page(*op, before).await.expect("the run log");
                kept.push_str(&format!("{operation:?}\n{page:?}\n"));
                before = page.next;
                if before.is_none() {
                    break;
                }
            }
        }
        kept
    }
}

/// The machine ran a backup that failed, its log the `count` lines
/// `message` writes, oldest first.
async fn ran_failed(agent: &mut Agent, count: usize, message: impl Fn(usize) -> String) {
    let side = side(agent);
    let now = side.clock.now();
    let id = OperationId::from_uuid(Uuid::from_u128(
        (0x0193_u128 << 112) | (side.reads.ran.len() as u128 + 1),
    ));
    let mut operation = Operation::queue(
        id,
        OperationKind::Fake,
        Trigger::Manual,
        Target {
            plan: None,
            repository: None,
        },
        now,
    );
    operation.start(now).expect("the backup starts");
    let operations = side.reads.run_log.operations();
    operations
        .save(&operation, None)
        .await
        .expect("the operation is kept");
    let messages: Vec<String> = (1..=count).map(message).collect();
    let lines = messages
        .iter()
        .map(|text| {
            LogLine::new(
                now,
                LogLevel::Error,
                "ladderback::worker",
                format_args!("{text}"),
            )
        })
        .collect();
    side.reads
        .run_log
        .keep(
            &[RunLines {
                operation: id,
                lines,
                lost: 0,
            }],
            now,
        )
        .await
        .expect("the lines are kept");
    operation
        .fail(
            FailureReason::EngineFailed {
                detail: "the repository couldn't be reached".to_owned(),
            },
            now + SignedDuration::from_secs(1),
        )
        .expect("the backup fails");
    operations
        .save(&operation, None)
        .await
        .expect("the operation is kept");
    side.reads.ran.push((id, messages));
}

#[given(expr = "the machine ran a backup that failed, which logged {int} line(s)")]
async fn ran_logging(agent: &mut Agent, count: usize) {
    ran_failed(agent, count, |n| format!("line {n} of the backup")).await;
}

#[given(
    expr = "the machine ran a backup that failed, which logged {int} line(s) of {int} characters"
)]
async fn ran_logging_long(agent: &mut Agent, count: usize, characters: usize) {
    ran_failed(agent, count, |n| {
        // Two bytes a character past the first, so a cut must find a
        // character's boundary.
        let mut text = format!("{n:05}");
        text.extend(std::iter::repeat_n('é', characters.saturating_sub(5)));
        text
    })
    .await;
}

#[given("the machine runs a release that sends no logs and is connected to its hub")]
async fn no_logs_connected(agent: &mut Agent) {
    side(agent).reads.no_logs = true;
    connected(agent).await;
}

#[then("the machine told its hub it takes its commands and sends its runs' logs")]
async fn takes_reads(agent: &mut Agent) {
    assert_eq!(
        side(agent).hello().accepts,
        Some(vec![
            "run-plan".to_owned(),
            "cancel-op".to_owned(),
            "read-op-log".to_owned(),
        ])
    );
}

/// The ask of a person on the hub to read the page of `op`'s log below
/// `before`.
fn read_ask(agent: &Agent, op: OperationId, before: Option<u64>) -> ReadAsk {
    ReadAsk {
        agent: agent
            .pairing
            .first
            .as_ref()
            .expect("the first agent")
            .agent_id,
        read: HubRead::OpLog { op, before },
        beyond_loopback: false,
    }
}

/// A person on the hub reads the page of `op`'s log below `before`; the
/// machine, while connected, answers what reaches it, and the hub tells
/// the person what it heard.
async fn person_reads(agent: &mut Agent, op: OperationId, before: Option<u64>) {
    let ask = read_ask(agent, op, before);
    let pairing = agent.pairing.hub().pairing.clone();
    let side = live_side(agent).await;
    side.reads.before = Some(side.reads.snapshot().await);
    let asked = std::pin::pin!(pairing.read_asked(ask));
    let told = match (side.channel.as_mut(), side.answer.as_ref()) {
        (Some(channel), Some(answer)) => {
            let answering = std::pin::pin!(answer.answer_next(channel));
            match select(asked, answering).await {
                Either::Left((told, _)) => told,
                Either::Right((answered, asked)) => {
                    side.answered = Some(answered);
                    // The answer is already on the link, so the hub hears
                    // it at once.
                    tokio::time::timeout(std::time::Duration::from_secs(5), asked)
                        .await
                        .expect("the hub heard the machine's answer within 5 seconds")
                }
            }
        }
        _ => asked.await,
    };
    side.reads.told.push(told);
}

#[given("a person on the hub opened that backup's log")]
#[when("a person on the hub opens that backup's log")]
async fn person_opens(agent: &mut Agent) {
    let op = side(agent).reads.logged().0;
    person_reads(agent, op, None).await;
}

#[when("the person reads older lines of that backup's log")]
async fn person_reads_older(agent: &mut Agent) {
    let side = side(agent);
    let op = side.reads.logged().0;
    let before = side.reads.page().next.expect("older lines");
    person_reads(agent, op, Some(before)).await;
}

#[when("a person on the hub opens the log of an operation the machine never ran")]
async fn person_opens_unknown(agent: &mut Agent) {
    let op = OperationId::from_uuid(Uuid::from_u128(0x0194_u128 << 112));
    person_reads(agent, op, None).await;
}

#[when(
    "a person on the hub opens that backup's log, which the machine hears and doesn't answer for 20 seconds"
)]
async fn person_opens_unanswered(agent: &mut Agent) {
    let op = side(agent).reads.logged().0;
    let ask = read_ask(agent, op, None);
    let hub = agent.pairing.hub();
    let (pairing, clock) = (hub.pairing.clone(), hub.clock.clone());
    let side = live_side(agent).await;
    let channel = side.channel.as_mut().expect("a connection to the hub");
    let silent = async {
        channel.listen().await.expect("the machine hears the read");
        clock.advance(SignedDuration::from_secs(20));
    };
    let (told, ()) = futures::future::join(pairing.read_asked(ask), silent).await;
    side.reads.told.push(told);
}

#[when("two people on the hub open that backup's log at once")]
async fn two_open(agent: &mut Agent) {
    let op = side(agent).reads.logged().0;
    let (first, second) = (read_ask(agent, op, None), read_ask(agent, op, None));
    let pairing = agent.pairing.hub().pairing.clone();
    let side = live_side(agent).await;
    let channel = side.channel.as_mut().expect("a connection to the hub");
    let answer = side.answer.as_ref().expect("the machine's use case");
    let machine = async {
        let heard = channel.listen().await.expect("the machine hears a read");
        // Every ask has run as far as it can: a second read sent before
        // the first's answer is on the link now.
        tokio::task::yield_now().await;
        let overlapped = channel.listen().now_or_never().is_some();
        answer
            .answer_heard(channel, &heard)
            .await
            .expect("the machine answers the first read");
        if !overlapped {
            answer
                .answer_next(channel)
                .await
                .expect("the machine answers the second read");
        }
        overlapped
    };
    // The hub's clock stands still, so an answer that never comes would
    // leave both asks waiting forever: fail within a bound instead.
    let (one, two, overlapped) = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        join3(
            pairing.read_asked(first),
            pairing.read_asked(second),
            machine,
        ),
    )
    .await
    .expect("both people heard the machine's answers within 5 seconds");
    side.reads.told.extend([one, two]);
    side.reads.overlapped = Some(overlapped);
}

#[when(
    expr = "the hub sends the machine {int} reads of that backup's log while it waits for the hub's answer"
)]
async fn reads_ahead(agent: &mut Agent, count: usize) {
    let side = live_side(agent).await;
    let op = side.reads.logged().0;
    for _ in 0..count {
        let payload = side.reads.read_of(op);
        side.connector.send_command(read_kind(), payload);
    }
    side.connector.send_commands_ahead();
    let channel = side.channel.as_mut().expect("a connection to the hub");
    channel.send_heartbeat(None).await.expect("a heartbeat");
    channel
        .receive_heartbeat_ack()
        .await
        .expect("the machine keeps its connection");
    let answer = side.answer.as_ref().expect("the machine's use case");
    answer
        .answer_held(channel)
        .await
        .expect("the machine answers what it holds");
}

#[when("the hub sends the machine a read of that backup's log")]
async fn hub_sends_read(agent: &mut Agent) {
    let side = live_side(agent).await;
    let op = side.reads.logged().0;
    let payload = side.reads.read_of(op);
    side.send(read_kind(), payload).await;
}

/// The machine's answers to its hub's reads, in order.
fn read_results(side: &Side) -> Vec<ReadResultPayload> {
    side.connector
        .sent()
        .iter()
        .filter_map(|text| payload_of(text))
        .filter(|(kind, _)| *kind == read_result_kind().as_str())
        .map(|(_, payload)| ReadResultPayload::from_bytes(&payload).expect("an answer"))
        .collect()
}

/// The messages `page` shows, as the machine's lines numbered `numbers`.
fn assert_lines(side: &Side, page: &ReadPage, numbers: &[u64]) {
    let (_, messages) = side.reads.logged();
    let shown: Vec<(u64, &str)> = page
        .lines
        .iter()
        .map(|line| (line.number, line.message.as_str()))
        .collect();
    let expected: Vec<(u64, &str)> = numbers
        .iter()
        .map(|number| {
            let index = usize::try_from(*number - 1).expect("a line's index");
            (
                *number,
                messages.get(index).expect("a logged line").as_str(),
            )
        })
        .collect();
    assert_eq!(shown, expected);
}

#[then(expr = "the hub showed the person that backup's {int} lines, newest first")]
async fn showed_all(agent: &mut Agent, count: u64) {
    let side = side(agent);
    let numbers: Vec<u64> = (1..=count).rev().collect();
    assert_lines(side, side.reads.page(), &numbers);
    assert_eq!(side.reads.page().next, None);
}

#[then(expr = "the hub showed both people that backup's {int} lines")]
async fn showed_both(agent: &mut Agent, count: u64) {
    let side = side(agent);
    let numbers: Vec<u64> = (1..=count).rev().collect();
    assert_eq!(side.reads.told.len(), 2, "{:?}", side.reads.told);
    for told in &side.reads.told {
        let page = told.as_ref().expect("a page");
        assert_lines(side, page, &numbers);
    }
}

#[then("the hub showed the person the newest of that backup's lines that fit one frame")]
async fn showed_newest(agent: &mut Agent) {
    let side = side(agent);
    let logged = side.reads.logged().1.len() as u64;
    let page = side.reads.page();
    let shown = page.lines.len() as u64;
    assert!(shown > 1 && shown < logged, "{shown} of {logged} lines");
    let numbers: Vec<u64> = (logged - shown + 1..=logged).rev().collect();
    assert_lines(side, page, &numbers);
    assert_eq!(page.next, Some(logged - shown + 1));
}

#[then("the hub showed the person the lines just before those")]
async fn showed_older(agent: &mut Agent) {
    let side = side(agent);
    let newer = side
        .reads
        .told
        .iter()
        .rev()
        .nth(1)
        .and_then(|told| told.as_ref().ok())
        .expect("the page before");
    let page = side.reads.page();
    let top = newer.next.expect("older lines") - 1;
    let shown = page.lines.len() as u64;
    assert!(shown > 1, "{shown} lines");
    let numbers: Vec<u64> = (top + 1 - shown..=top).rev().collect();
    assert_lines(side, page, &numbers);
}

#[then("the hub showed the person that line, cut at a character boundary and marked cut")]
async fn showed_cut(agent: &mut Agent) {
    let side = side(agent);
    let (_, messages) = side.reads.logged();
    let page = side.reads.page();
    let [line] = page.lines.as_slice() else {
        panic!("one line: {:?}", page.lines);
    };
    let kept = line
        .message
        .strip_suffix(CUT)
        .expect("the line is marked cut");
    let whole = messages.first().expect("the logged line");
    assert!(kept.len() > 1000, "{} bytes kept", kept.len());
    assert!(whole.starts_with(kept) && kept.len() < whole.len());
}

#[then("the machine's operations and run logs are as they were before the read")]
async fn unchanged(agent: &mut Agent) {
    let side = side(agent);
    let after = side.reads.snapshot().await;
    assert_eq!(side.reads.before.as_deref(), Some(after.as_str()));
}

#[then("the machine heard no read")]
async fn heard_no_read(agent: &mut Agent) {
    let side = live_side(agent).await;
    let channel = side.channel.as_mut().expect("a connection to the hub");
    assert!(
        channel.listen().now_or_never().is_none(),
        "a read reached it"
    );
    assert!(read_results(side).is_empty());
}

#[then(expr = "the machine refused the read with {string}")]
async fn refused_read(agent: &mut Agent, code: String) {
    let side = side(agent);
    let result = read_results(side).last().cloned().expect("an answer");
    assert_eq!(result.code, Some(code));
    assert_eq!(result.lines, None);
}

#[then("the machine heard the second read only once it answered the first")]
async fn one_in_flight(agent: &mut Agent) {
    assert_eq!(side(agent).reads.overlapped, Some(false));
}

#[then(expr = "the machine answered {int} reads with that backup's lines")]
async fn answered_pages(agent: &mut Agent, count: usize) {
    let side = side(agent);
    assert_eq!(count, MAX_COMMANDS_IN_FLIGHT);
    // The backup's lines as a page holds them: newest first, each with
    // its number within the run.
    let (_, messages) = side.reads.logged();
    let expected: Vec<(u64, String)> = (1_u64..)
        .zip(messages.iter().cloned())
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    let results = read_results(side);
    for read in 1..=count as u128 {
        let read_id = Uuid::from_u128((0x0192_u128 << 112) | read)
            .hyphenated()
            .to_string();
        let answers: Vec<_> = results
            .iter()
            .filter(|result| result.read_id == read_id)
            .collect();
        let [answer] = answers.as_slice() else {
            panic!("one answer to read {read}: {results:?}");
        };
        let shown: Vec<(u64, String)> = answer
            .lines
            .as_ref()
            .unwrap_or_else(|| panic!("read {read} was answered with no lines: {answer:?}"))
            .iter()
            .map(|line| (line.number, line.message.clone()))
            .collect();
        assert_eq!(shown, expected, "read {read}");
    }
}

#[then(expr = "the machine refused the 9th read with {string}")]
async fn refused_ninth(agent: &mut Agent, code: String) {
    let side = side(agent);
    let ninth = Uuid::from_u128((0x0192_u128 << 112) | 9)
        .hyphenated()
        .to_string();
    let results = read_results(side);
    let answers: Vec<_> = results
        .iter()
        .filter(|result| result.read_id == ninth)
        .collect();
    let [answer] = answers.as_slice() else {
        panic!("one answer to the 9th read: {results:?}");
    };
    assert_eq!(answer.code.as_ref(), Some(&code));
}
