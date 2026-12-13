//! Machines waiting after a recovery approved in one list with one
//! step-up, all or none, each logged and told as a single approval is
//! (decision 185, item 4).

use std::net::{IpAddr, Ipv4Addr};
use std::sync::{Arc, Mutex};

use api::UiEvent;
use async_trait::async_trait;
use domain::access::Client;
use domain::access::step_up::StepUpConfirmation;
use domain::fleet::{
    AgentRecord, AgentStatus, ApprovalSelection, ApprovalsRefused, BindingKind, Fingerprint,
    Hostname, IntakeEntry, IntakeFrom, IntakeRequest, PublicKey,
};
use domain::{AgentId, Timestamp};

use super::super::{fleet, logged};
use super::{NOW, agent_id, lapsed};
use crate::fakes::{FakeClock, FakeSigning, InMemoryAgentRegistry, InMemoryIdentity, SeededRandom};
use crate::pairing::{ApprovalsAsk, HubPairing, TokenAskRefused};
use crate::ports::{AgentRegistry as _, EventBus, EventSubscription};
use crate::test_log::{capture_the_log as capture, logged_by};

/// What the hub's pairing logged on this thread since it was last read.
fn drained() -> Vec<String> {
    logged_by("app::pairing::hub")
        .into_iter()
        .map(|(_, line)| line)
        .collect()
}

/// The events the hub told, in order, each with how many lines its
/// pairing logged since the event before; and those lines.
#[derive(Default)]
struct Told {
    events: Mutex<Vec<(UiEvent, usize)>>,
    lines: Mutex<Vec<String>>,
}

#[async_trait]
impl EventBus for Told {
    async fn publish(&self, event: UiEvent) {
        let lines = drained();
        self.events.lock().unwrap().push((event, lines.len()));
        self.lines.lock().unwrap().extend(lines);
    }

    async fn subscribe_from(&self, _after: Option<api::EventCursor>) -> EventSubscription {
        EventSubscription {
            resync: None,
            stream: Box::pin(futures::stream::empty()),
        }
    }

    async fn subscribe(&self) -> futures::stream::BoxStream<'static, UiEvent> {
        Box::pin(futures::stream::empty())
    }
}

impl Told {
    /// Every line the hub's pairing logged on this thread since
    /// [`capture`].
    fn logged_lines(&self) -> Vec<String> {
        let mut lines = self.lines.lock().unwrap().clone();
        lines.extend(drained());
        lines
    }

    fn events(&self) -> Vec<UiEvent> {
        self.events
            .lock()
            .unwrap()
            .iter()
            .map(|(event, _)| event.clone())
            .collect()
    }
}

struct Hub {
    registry: Arc<InMemoryAgentRegistry>,
    told: Arc<Told>,
    pairing: Arc<HubPairing>,
}

fn now() -> Timestamp {
    Timestamp::from_second(NOW).unwrap()
}

/// A hub with sign-in off, so the hub key's fingerprint confirms on
/// loopback.
fn hub() -> Hub {
    let registry = Arc::new(InMemoryAgentRegistry::new());
    let told = Arc::new(Told::default());
    let pairing = HubPairing::new(
        registry.clone(),
        Arc::new(InMemoryIdentity::default()),
        Arc::new(FakeSigning),
        Arc::new(SeededRandom::new(1)),
        Arc::new(FakeClock::new(now())),
        "0.5.0-hub".to_owned(),
    )
    .with_events(told.clone());
    Hub {
        registry,
        told,
        pairing: Arc::new(pairing),
    }
}

/// The hub key's fingerprint as a step-up, made while no agent is
/// registered, as on a real hub.
async fn fingerprint(hub: &Hub) -> Option<StepUpConfirmation> {
    StepUpConfirmation::parse(fingerprint_text(hub).await).ok()
}

async fn fingerprint_text(hub: &Hub) -> String {
    let key = hub.pairing.hub_key().await.unwrap();
    Fingerprint::of_key(&key).to_string()
}

fn key(n: u8) -> PublicKey {
    PublicKey::from_bytes([n; 32]).unwrap()
}

/// Machine `n` waiting after the recovery under `name`, as it entered.
async fn waits(hub: &Hub, n: u8, name: &str) -> IntakeEntry {
    let request = IntakeRequest {
        agent_id: agent_id(n.into()),
        key: key(n),
        hostname: Hostname::parse(name).unwrap(),
        kind: BindingKind::TlsExporter,
        from: IntakeFrom::Client(Client::V4(n.into())),
        counter: 1,
        machine: None,
    };
    let taken = hub.registry.take_intake(&request, now()).await.unwrap();
    assert!(taken.decided.is_ok(), "{taken:?}");
    waiting(hub)
        .await
        .into_iter()
        .find(|entry| (entry.agent_id, entry.key) == (request.agent_id, request.key))
        .expect("the machine waits")
}

async fn waiting(hub: &Hub) -> Vec<IntakeEntry> {
    hub.registry.intake(now()).await.unwrap().entries
}

/// The page's ask for `chosen`, in that order, from loopback.
fn ask(chosen: &[&IntakeEntry], confirmation: Option<StepUpConfirmation>) -> ApprovalsAsk {
    ApprovalsAsk {
        chosen: ApprovalSelection::new(
            chosen
                .iter()
                .map(|entry| (entry.agent_id, entry.key))
                .collect(),
        )
        .unwrap(),
        peer: IpAddr::V4(Ipv4Addr::LOCALHOST),
        beyond_loopback: false,
        confirmation,
    }
}

/// The agent the registry holds under `agent_id`, approved.
async fn approved(hub: &Hub, agent_id: AgentId) -> AgentRecord {
    let record = hub
        .registry
        .agent(agent_id)
        .await
        .unwrap()
        .expect("the machine is registered");
    assert!(
        matches!(record.status, AgentStatus::Approved { .. }),
        "{record:?}"
    );
    record
}

/// A step-up that fails, or none at all, approves nothing, logs nothing
/// and tells nothing: no sitting stands for a list, since no token was
/// made for its machines.
#[tokio::test]
async fn a_wrong_or_missing_step_up_approves_none_and_changes_nothing() {
    let hub = hub();
    let right = fingerprint_text(&hub).await;
    let laptop = waits(&hub, 1, "laptop").await;
    let nas = waits(&hub, 2, "nas").await;
    let wrong = ["0000-0000-0000-0000-0000", "1111-1111-1111-1111-1111"]
        .into_iter()
        .find(|wrong| *wrong != right)
        .map(|text| StepUpConfirmation::parse(text.to_owned()).ok())
        .unwrap();
    // Would hold an approval that reached the registry.
    let _release = hub.registry.holds_next_list_approval();
    capture();
    for confirmation in [wrong, None] {
        assert_eq!(
            hub.pairing
                .approve_list_asked(ask(&[&laptop, &nas], confirmation))
                .await,
            Err(TokenAskRefused::StepUpFailed)
        );
    }
    assert!(
        !hub.registry.list_approval_waits(),
        "the registry was asked"
    );
    assert_eq!(waiting(&hub).await, [laptop, nas]);
    assert_eq!(hub.registry.agents().await.unwrap(), []);
    assert_eq!(hub.told.events(), []);
    assert_eq!(hub.told.logged_lines(), Vec::<String>::new());
}

/// The right step-up reaches the registry, which a held approval shows
/// by waiting; the list is approved only once the registry answers.
#[tokio::test]
async fn a_right_step_up_reaches_the_registry_and_approves_once_it_answers() {
    let hub = hub();
    let right = fingerprint(&hub).await;
    let laptop = waits(&hub, 1, "laptop").await;
    let release = hub.registry.holds_next_list_approval();
    let pairing = hub.pairing.clone();
    let chosen = ask(&[&laptop], right);
    let asked = tokio::spawn(async move { pairing.approve_list_asked(chosen).await });
    let mut turns = 0;
    while !hub.registry.list_approval_waits() && turns < 1_000 {
        tokio::task::yield_now().await;
        turns += 1;
    }
    assert!(
        hub.registry.list_approval_waits(),
        "the registry wasn't asked"
    );
    assert_eq!(waiting(&hub).await, std::slice::from_ref(&laptop));
    release.send(()).unwrap();
    let answered = asked.await.unwrap();
    assert!(matches!(&answered, Ok(Ok(approved)) if approved.len() == 1));
    assert_eq!(waiting(&hub).await, []);
}

/// An approval that fails inside Ladderback approves nothing and tells
/// nothing: the machines still wait.
#[tokio::test]
async fn a_list_approval_that_panics_approves_and_tells_nothing() {
    let hub = hub();
    let right = fingerprint(&hub).await;
    let laptop = waits(&hub, 1, "laptop").await;
    hub.registry.panics_at_next_list_approval();
    let pairing = hub.pairing.clone();
    let chosen = ask(&[&laptop], right);
    let asked = tokio::spawn(async move { pairing.approve_list_asked(chosen).await }).await;
    assert!(asked.is_err_and(|failed| failed.is_panic()));
    assert_eq!(waiting(&hub).await, std::slice::from_ref(&laptop));
    assert_eq!(hub.registry.agents().await.unwrap(), []);
    assert_eq!(hub.told.events(), []);
    // The same list, asked again, is approved: the failure left nothing
    // half done.
    let again = hub
        .pairing
        .approve_list_asked(ask(&[&laptop], fingerprint(&hub).await))
        .await;
    assert!(matches!(&again, Ok(Ok(approved)) if approved.len() == 1));
    assert_eq!(waiting(&hub).await, []);
}

/// Beyond loopback with sign-in off, even the right fingerprint approves
/// nothing: the person sets an admin password first.
#[tokio::test]
async fn beyond_loopback_with_sign_in_off_a_list_is_refused() {
    let hub = hub();
    let right = fingerprint(&hub).await;
    let laptop = waits(&hub, 1, "laptop").await;
    let mut beyond = ask(&[&laptop], right);
    beyond.beyond_loopback = true;
    assert_eq!(
        hub.pairing.approve_list_asked(beyond).await,
        Err(TokenAskRefused::NeedsSignIn)
    );
    assert_eq!(waiting(&hub).await, [laptop]);
    assert_eq!(hub.registry.agents().await.unwrap(), []);
}

/// Each machine of an approved list is answered, logged and told as a
/// single approval is, in the order chosen.
#[tokio::test]
async fn each_approval_is_answered_logged_and_told_as_a_single_one_is() {
    let hub = hub();
    let right = fingerprint(&hub).await;
    let laptop = waits(&hub, 1, "laptop").await;
    let nas = waits(&hub, 2, "nas").await;
    capture();
    let answered = hub
        .pairing
        .approve_list_asked(ask(&[&nas, &laptop], right))
        .await;
    let nas = approved(&hub, nas.agent_id).await;
    let laptop = approved(&hub, laptop.agent_id).await;
    assert_eq!(answered, Ok(Ok(vec![nas.clone(), laptop.clone()])));
    assert_eq!(
        hub.told.events(),
        [
            fleet::approved(&nas, now()),
            fleet::approved(&laptop, now())
        ]
    );
    let lines = hub.told.logged_lines();
    let approvals: Vec<&String> = lines
        .iter()
        .filter(|line| line.contains(" approved as "))
        .collect();
    assert_eq!(
        approvals,
        [&logged::approved(&nas), &logged::approved(&laptop)]
    );
    assert_eq!(waiting(&hub).await, []);
}

/// An entry the list drops is logged naming the approval that dropped it,
/// even when that approval isn't the first in the list.
#[tokio::test]
async fn each_dropped_line_names_the_approval_that_dropped_it() {
    let hub = hub();
    let right = fingerprint(&hub).await;
    let laptop = waits(&hub, 1, "laptop").await;
    let nas = waits(&hub, 2, "nas").await;
    let stranger = waits(&hub, 3, "Laptop").await;
    capture();
    let answered = hub
        .pairing
        .approve_list_asked(ask(&[&nas, &laptop], right))
        .await;
    assert!(matches!(answered, Ok(Ok(_))), "{answered:?}");
    let laptop = approved(&hub, laptop.agent_id).await;
    let lines = hub.told.logged_lines();
    assert!(
        lines.contains(&logged::dropped_waiting(&stranger, Some(&laptop))),
        "{lines:#?}"
    );
    assert_eq!(waiting(&hub).await, []);
}

/// Every line of an approved list is logged before its first event is
/// told, so a request cut short while the hub tells its browsers has
/// already logged each approval and drop.
#[tokio::test]
async fn every_line_is_logged_before_the_first_event_is_told() {
    let hub = hub();
    let right = fingerprint(&hub).await;
    let laptop = waits(&hub, 1, "laptop").await;
    let nas = waits(&hub, 2, "nas").await;
    waits(&hub, 3, "Laptop").await;
    capture();
    let answered = hub
        .pairing
        .approve_list_asked(ask(&[&laptop, &nas], right))
        .await;
    assert!(matches!(answered, Ok(Ok(_))), "{answered:?}");
    let lines = hub.told.logged_lines().len();
    assert!(lines >= 3, "two approvals and one drop are logged");
    let told: Vec<usize> = hub
        .told
        .events
        .lock()
        .unwrap()
        .iter()
        .map(|(_, logged)| *logged)
        .collect();
    assert_eq!(
        told,
        [lines, 0],
        "lines logged before each event was told, of {lines}"
    );
}

/// A refused list approves nothing and tells nothing. It drops only its
/// chosen entries that can never be approved, each logged with that true
/// reason, and names the first machine that blocks it.
#[tokio::test]
async fn a_refused_list_logs_only_the_unapprovable_entries_it_dropped_and_tells_nothing() {
    let hub = hub();
    let right = fingerprint(&hub).await;
    let laptop = waits(&hub, 1, "laptop").await;
    let nas = waits(&hub, 2, "nas").await;
    // Another machine registered under the NAS's machine ID since.
    hub.registry.hold(AgentRecord {
        agent_id: nas.agent_id,
        key: key(9),
        hostname: Hostname::parse("desktop").unwrap(),
        status: AgentStatus::Approved { at: now() },
        counter: 1,
        last_seen: now(),
        zone: None,
        version: None,
    });
    capture();
    assert_eq!(
        hub.pairing
            .approve_list_asked(ask(&[&laptop, &nas], right))
            .await,
        Ok(Err(ApprovalsRefused::NotWaiting {
            agent_id: nas.agent_id
        }))
    );
    assert_eq!(
        hub.told.logged_lines(),
        [logged::dropped_waiting(&nas, None)]
    );
    assert_eq!(hub.told.events(), []);
    assert_eq!(waiting(&hub).await, std::slice::from_ref(&laptop));
    assert_eq!(hub.registry.agent(laptop.agent_id).await.unwrap(), None);
}

/// A machine that lapsed unlisted is dropped before the list is decided,
/// so the name it held no longer keeps a waiting machine from approval.
#[tokio::test]
async fn machines_that_lapsed_unlisted_are_dropped_before_a_list_is_decided() {
    let hub = hub();
    let right = fingerprint(&hub).await;
    let gone = lapsed(5);
    hub.registry.hold(gone.clone());
    let namesake = waits(&hub, 6, gone.hostname.as_str()).await;
    let answered = hub
        .pairing
        .approve_list_asked(ask(&[&namesake], right))
        .await;
    let namesake = approved(&hub, namesake.agent_id).await;
    assert_eq!(answered, Ok(Ok(vec![namesake])));
    assert_eq!(hub.registry.agent(gone.agent_id).await.unwrap(), None);
}

/// What the page asks for in a list shows in a log without the step-up's
/// confirmation (I4).
#[test]
fn a_list_ask_shows_in_a_log_without_its_confirmation() {
    let chosen = ApprovalSelection::new(vec![(agent_id(1), key(1))]).unwrap();
    let ask = ApprovalsAsk {
        chosen: chosen.clone(),
        peer: IpAddr::V4(Ipv4Addr::LOCALHOST),
        beyond_loopback: true,
        confirmation: StepUpConfirmation::parse("canary-step-up".to_owned()).ok(),
    };
    assert_eq!(
        format!("{ask:?}"),
        format!(
            "ApprovalsAsk {{ chosen: {chosen:?}, peer: 127.0.0.1, beyond_loopback: true, .. }}"
        )
    );
}
