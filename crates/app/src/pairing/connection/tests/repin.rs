//! Tests of a machine following its hub to a new TLS key at an address it
//! knows (§16, decision 186): it tries the address again without the pin,
//! and pins the key that session presented only once the hub's proof,
//! bound to that session, shows a hub key it trusts, before it sends its
//! own proof.

use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use domain::fleet::{HubPin, RouteSession};

use super::handshake::CountingPinWrites;
use super::recovery::recover;
use super::*;

/// The certificate key the machine pinned at pairing ([`paired`]'s).
const OLD_KEY: Fingerprint = Fingerprint::from_digest([7; 32]);
/// The certificate key of the hub rebuilt with a new TLS key.
const NEW_KEY: Fingerprint = Fingerprint::from_digest([8; 32]);

async fn pin_of(identity: &InMemoryIdentity) -> HubPin {
    identity.pin().await.unwrap().expect("a pin")
}

fn token_address() -> HubAddress {
    HubAddress::parse("https://hub.example:9443").unwrap()
}

fn kinds(connector: &LoopbackHubConnector) -> Vec<&'static str> {
    connector
        .sent()
        .iter()
        .map(
            |text| match agent_message(&AgentFrame::from_text(text).unwrap()) {
                Ok(AgentMessage::Connect(_)) => "connect",
                Ok(AgentMessage::Proof(_)) => "proof",
                Ok(AgentMessage::Signed(envelope)) if envelope.kind == hello_kind() => "hello",
                Ok(AgentMessage::Signed(_)) => "signed",
                other => panic!("{other:?}"),
            },
        )
        .collect()
}

/// The decision's scenario on fakes: the hub, its hub key intact, presents
/// a new TLS key at the token's address. The machine retries there once
/// without the pin, the hub proves its key on that session, and the
/// machine pins the new key there and is welcomed.
#[tokio::test]
async fn a_hub_with_a_new_tls_key_at_the_same_address_is_followed_on_its_proof() {
    let hub = hub(1);
    let identity = paired(&hub, 1).await;
    let connector = Arc::new(LoopbackHubConnector::to(hub.pairing.clone()).presenting(NEW_KEY));
    let connected = connecting(identity.clone(), connector.clone())
        .connect(agent_id(1), hostname(1), None)
        .await
        .unwrap();
    assert_eq!(connected.approval, Approval::Pending);
    let pin = pin_of(&identity).await;
    assert_eq!(pin.tls_at(&token_address()), TokenTls::Pinned(NEW_KEY));
    assert_eq!(connected.pin, pin);
    let retried: Vec<_> = connector
        .any_key_routes()
        .iter()
        .map(|route| route.session)
        .collect();
    assert_eq!(retried, [RouteSession::Pinned(OLD_KEY)]);
    assert_eq!(kinds(&connector), ["connect", "proof", "hello"]);
    // The next connection checks the new key as pinned, with no retry.
    let again = Arc::new(LoopbackHubConnector::to(hub.pairing.clone()).presenting(NEW_KEY));
    connecting(identity, again.clone())
        .connect(agent_id(1), hostname(1), None)
        .await
        .unwrap();
    assert!(again.any_key_routes().is_empty());
}

/// A hub whose recovery the machine's pinned recovery key reaches, with a
/// new TLS key, is followed to both: its proof shows a hub key the
/// machine trusts.
#[tokio::test]
async fn a_recovered_hub_with_a_new_tls_key_is_followed_to_both() {
    let hub = hub(1);
    let identity = paired(&hub, 1).await;
    recover(&hub).await;
    let connector = Arc::new(LoopbackHubConnector::to(hub.pairing.clone()).presenting(NEW_KEY));
    connecting(identity.clone(), connector)
        .connect(agent_id(1), hostname(1), None)
        .await
        .unwrap();
    let pin = pin_of(&identity).await;
    assert_eq!(pin.recovery_number, 1);
    assert_eq!(pin.tls_at(&token_address()), TokenTls::Pinned(NEW_KEY));
}

/// Another hub at the address, with another TLS key, proves no hub key
/// the machine trusts: the machine sends it nothing after its `Connect`,
/// keeps its pin and says the certificate isn't the pinned one.
#[tokio::test]
async fn an_unknown_key_with_no_trusted_proof_is_refused_and_the_pin_kept() {
    let hub = hub(1);
    let identity = paired(&hub, 1).await;
    let before = pin_of(&identity).await;
    let other = self::hub(2);
    let connector = Arc::new(LoopbackHubConnector::to(other.pairing.clone()).presenting(NEW_KEY));
    let failed = connecting(identity.clone(), connector.clone())
        .connect(agent_id(1), hostname(1), None)
        .await;
    assert_eq!(failed, Err(ConnectFailure::Link(LinkError::PinMismatch)));
    assert_eq!(pin_of(&identity).await, before);
    assert_eq!(kinds(&connector), ["connect"]);
}

/// A party in the middle that presents a key of its own and relays the
/// real hub's proof, made for the hub's session with it, is refused: the
/// proof doesn't hold on the machine's session.
#[tokio::test]
async fn a_proof_bound_to_another_sessions_exporter_is_refused() {
    let hub = hub(1);
    let identity = paired(&hub, 1).await;
    let before = pin_of(&identity).await;
    let connector = Arc::new(LoopbackHubConnector::to(hub.pairing.clone()).presenting(NEW_KEY));
    connector.relay();
    let failed = connecting(identity.clone(), connector.clone())
        .connect(agent_id(1), hostname(1), None)
        .await;
    assert_eq!(failed, Err(ConnectFailure::Link(LinkError::PinMismatch)));
    assert_eq!(pin_of(&identity).await, before);
    assert_eq!(kinds(&connector), ["connect"]);
}

/// A connector whose every pinned connection shows another key, counting
/// the connections it is asked for to any key, none of which answers.
#[derive(Default)]
struct Mismatching {
    any_key: AtomicUsize,
}

#[async_trait]
impl HubConnector for Mismatching {
    async fn connect(&self, _: &HubRoute) -> Result<Box<dyn HubLink>, LinkError> {
        Err(LinkError::PinMismatch)
    }

    async fn connect_any_key(
        &self,
        _: &HubRoute,
    ) -> Result<(Box<dyn HubLink>, Fingerprint), LinkError> {
        self.any_key.fetch_add(1, Ordering::SeqCst);
        Err(LinkError::Unreachable {
            detail: "nothing answers".to_owned(),
        })
    }
}

/// Each attempt retries an address once and no more, and the failure is
/// the pinned connection's.
#[tokio::test]
async fn an_address_is_retried_once_per_attempt() {
    let hub = hub(1);
    let identity = paired(&hub, 1).await;
    let connector = Arc::new(Mismatching::default());
    let connecting = connecting(identity, connector.clone());
    for attempt in 1..=2 {
        let failed = connecting.connect(agent_id(1), hostname(1), None).await;
        assert_eq!(failed, Err(ConnectFailure::Link(LinkError::PinMismatch)));
        assert_eq!(connector.any_key.load(Ordering::SeqCst), attempt);
    }
}

/// An address behind a CA certificate (kind 0) is never retried.
#[tokio::test]
async fn an_address_behind_a_ca_certificate_is_never_retried() {
    let hub = hub(1);
    let identity = paired(&hub, 1).await;
    let mut pin = pin_of(&identity).await;
    pin.tls = TokenTls::Ca;
    identity.write_pin(&pin).await.unwrap();
    let connector = Arc::new(Mismatching::default());
    let failed = connecting(identity.clone(), connector.clone())
        .connect(agent_id(1), hostname(1), None)
        .await;
    assert_eq!(failed, Err(ConnectFailure::Link(LinkError::PinMismatch)));
    assert_eq!(connector.any_key.load(Ordering::SeqCst), 0);
    assert_eq!(pin_of(&identity).await, pin);
}

/// A connection on `connector` that stops right after its first write of
/// the pin, as a machine that stops then does, and what it had sent at
/// each write.
fn stopping_after_the_pin_write(
    identity: &Arc<InMemoryIdentity>,
    connector: &Arc<LoopbackHubConnector>,
) -> (ConnectToHub, Arc<Mutex<Vec<Vec<&'static str>>>>) {
    let sent_at_write = Arc::new(Mutex::new(Vec::new()));
    let counting = Arc::new(CountingPinWrites {
        inner: identity.clone(),
        writes: AtomicUsize::new(0),
        after_write: Some(Box::new({
            let connector = connector.clone();
            let sent_at_write = sent_at_write.clone();
            move || {
                sent_at_write.lock().unwrap().push(kinds(&connector));
                // The machine stops right after the pin is written.
                connector.cut_links();
            }
        })),
    });
    let connecting = ConnectToHub::new(
        counting,
        Arc::new(FakeSigning),
        Arc::new(SeededRandom::new(77)),
        Arc::new(FakeClock::new(
            Timestamp::from_second(1_800_000_030).unwrap(),
        )),
        connector.clone(),
        "0.5.0-agent".to_owned(),
        None,
    );
    (connecting, sent_at_write)
}

/// The new key is pinned before the machine's proof leaves it, and a
/// machine that stops right after the write keeps it: its next connection
/// checks the new key as pinned, with no retry.
#[tokio::test]
async fn the_new_key_is_pinned_before_the_proof_and_survives_a_stop_after_the_write() {
    let hub = hub(1);
    let identity = paired(&hub, 1).await;
    let connector = Arc::new(LoopbackHubConnector::to(hub.pairing.clone()).presenting(NEW_KEY));
    let (stopping, sent_at_write) = stopping_after_the_pin_write(&identity, &connector);
    let stopped = stopping.connect(agent_id(1), hostname(1), None).await;
    assert!(stopped.is_err(), "{stopped:?}");
    assert_eq!(*sent_at_write.lock().unwrap(), [vec!["connect"]]);
    assert_eq!(kinds(&connector), ["connect"]);
    assert_eq!(
        pin_of(&identity).await.tls_at(&token_address()),
        TokenTls::Pinned(NEW_KEY)
    );
    let again = Arc::new(LoopbackHubConnector::to(hub.pairing.clone()).presenting(NEW_KEY));
    connecting(identity, again.clone())
        .connect(agent_id(1), hostname(1), None)
        .await
        .unwrap();
    assert!(again.any_key_routes().is_empty());
    assert_eq!(kinds(&again), ["connect", "proof", "hello"]);
}

/// The address the person gave in these tests, `ladderback pair
/// <address>`; the token's is [`token_address`].
fn given_address() -> HubAddress {
    HubAddress::parse("https://hub-new.example:9443").unwrap()
}

/// A connector to `hub`, rebuilt with a new TLS key, that answers only at
/// [`given_address`]: nothing answers at the token's address any more.
fn moved_with_a_new_key(hub: &Hub) -> Arc<LoopbackHubConnector> {
    Arc::new(
        LoopbackHubConnector::to(hub.pairing.clone())
            .only_at("hub-new.example", 9443)
            .presenting(NEW_KEY),
    )
}

/// Decision 186, Decided 4: at an address the person gives with
/// `ladderback pair <address>`, which the pin doesn't hold yet, a hub with
/// a new TLS key is retried once without the pin. The pin keeps the
/// address with the new key there alone, and the next connection checks
/// that key as pinned, with no retry.
#[tokio::test]
async fn a_new_tls_key_at_an_address_the_person_gives_is_pinned_there_alone() {
    let hub = hub(1);
    let identity = paired(&hub, 1).await;
    let connector = moved_with_a_new_key(&hub);
    connecting(identity.clone(), connector.clone())
        .connect_at(agent_id(1), hostname(1), None, given_address(), None)
        .await
        .unwrap();
    let retried: Vec<_> = connector
        .any_key_routes()
        .into_iter()
        .map(|route| (route.host, route.session))
        .collect();
    assert_eq!(
        retried,
        [("hub-new.example".to_owned(), RouteSession::Pinned(OLD_KEY))]
    );
    let pin = pin_of(&identity).await;
    assert_eq!(pin.given_address, Some(given_address()));
    assert_eq!(pin.tls_at(&given_address()), TokenTls::Pinned(NEW_KEY));
    assert_eq!(pin.tls_at(&token_address()), TokenTls::Pinned(OLD_KEY));
    let again = moved_with_a_new_key(&hub);
    connecting(identity, again.clone())
        .connect(agent_id(1), hostname(1), None)
        .await
        .unwrap();
    assert!(again.any_key_routes().is_empty());
    assert_eq!(kinds(&again), ["connect", "proof", "hello"]);
}

/// Decision 186: at the address the person gave, which the pin already
/// holds, a new TLS key is pinned there alone before the machine's proof
/// leaves it, and a machine that stops right after the write keeps it: its
/// next connection checks the new key as pinned there, with no retry.
#[tokio::test]
async fn a_new_tls_key_at_the_address_the_person_gave_is_pinned_before_the_proof() {
    let hub = hub(1);
    let identity = paired(&hub, 1).await;
    let mut pin = pin_of(&identity).await;
    pin.give_address(given_address()).unwrap();
    identity.write_pin(&pin).await.unwrap();
    let connector = moved_with_a_new_key(&hub);
    let (stopping, sent_at_write) = stopping_after_the_pin_write(&identity, &connector);
    let stopped = stopping.connect(agent_id(1), hostname(1), None).await;
    assert!(stopped.is_err(), "{stopped:?}");
    assert_eq!(*sent_at_write.lock().unwrap(), [vec!["connect"]]);
    assert_eq!(kinds(&connector), ["connect"]);
    let pin = pin_of(&identity).await;
    assert_eq!(pin.tls_at(&given_address()), TokenTls::Pinned(NEW_KEY));
    assert_eq!(pin.tls_at(&token_address()), TokenTls::Pinned(OLD_KEY));
    let again = moved_with_a_new_key(&hub);
    connecting(identity, again.clone())
        .connect(agent_id(1), hostname(1), None)
        .await
        .unwrap();
    assert!(again.any_key_routes().is_empty());
    assert_eq!(kinds(&again), ["connect", "proof", "hello"]);
}

/// What the connection use case logged on this thread since last asked.
fn logged() -> Vec<(log::Level, String)> {
    crate::test_log::logged_by(module_path!().trim_end_matches("::tests::repin"))
}

/// The one line logged, a warning, and the reason it ends with.
fn warned(logged: &[(log::Level, String)]) -> (log::Level, &str) {
    let [(level, line)] = logged else {
        panic!("one line: {logged:?}");
    };
    let reason = line.rsplit(": ").next().unwrap();
    (*level, reason)
}

/// A retry that fails logs one warning naming why, as a closed reason
/// code, nothing of a key (I4); the failure stays the pinned connection's.
#[tokio::test]
async fn a_failed_retry_logs_one_warning_naming_why() {
    let hub = hub(1);
    let identity = paired(&hub, 1).await;
    crate::test_log::capture_the_log();
    let unanswered = connecting(identity.clone(), Arc::new(Mismatching::default()))
        .connect(agent_id(1), hostname(1), None)
        .await;
    assert_eq!(
        unanswered,
        Err(ConnectFailure::Link(LinkError::PinMismatch))
    );
    assert_eq!(
        warned(&logged()),
        (log::Level::Warn, "unreachable"),
        "nothing answered the retry"
    );
    let other = self::hub(2);
    let connector = Arc::new(LoopbackHubConnector::to(other.pairing.clone()).presenting(NEW_KEY));
    let unproved = connecting(identity, connector)
        .connect(agent_id(1), hostname(1), None)
        .await;
    assert_eq!(unproved, Err(ConnectFailure::Link(LinkError::PinMismatch)));
    assert_eq!(
        warned(&logged()),
        (log::Level::Warn, "hub-key-mismatch"),
        "another hub answered the retry"
    );
}

/// A hub at an address the machine knows that presents another TLS key
/// and shows a second recovery from the kit the machine followed from is
/// told as two hubs recovered from one Recovery Kit, not as a certificate
/// that isn't the pinned one, and the pin keeps the other recovery
/// (decision 212).
#[tokio::test]
async fn a_forked_recovery_behind_a_new_tls_key_is_told_as_one() {
    use domain::fleet::{EpochSeconds, HubRecoveries, Recovery, Signature, SigningSeed};

    let hub = hub(1);
    let identity = paired(&hub, 1).await;
    let kit = hub
        .identity
        .seed(SeedFile::RecoverySeed)
        .await
        .unwrap()
        .expect("the hub's recovery seed");
    recover(&hub).await;
    connecting(
        identity.clone(),
        Arc::new(LoopbackHubConnector::to(hub.pairing.clone())),
    )
    .connect(agent_id(1), hostname(1), None)
    .await
    .unwrap();
    let other_key = FakeSigning
        .public_key(&SigningSeed::from_bytes([9; 32]))
        .unwrap();
    let blank = Signature::from_bytes([0; 64]).unwrap();
    let mut other = Recovery {
        number: 1,
        made_at: EpochSeconds::from_seconds(1_800_000_100),
        old_recovery_key: FakeSigning.public_key(&kit).unwrap(),
        new_recovery_key: other_key,
        new_hub_key: other_key,
        handover_signature: blank,
        rotation_signature: blank,
    };
    other.handover_signature = FakeSigning
        .sign(&kit, &other.handover().to_bytes())
        .unwrap();
    other.rotation_signature = FakeSigning
        .sign(&kit, &other.rotation().to_bytes())
        .unwrap();
    hub.identity
        .write_recoveries(&HubRecoveries::default().with(other.clone(), None).unwrap())
        .await
        .unwrap();
    let connector = Arc::new(LoopbackHubConnector::to(hub.pairing.clone()).presenting(NEW_KEY));
    crate::test_log::capture_the_log();
    let failure = connecting(identity.clone(), connector.clone())
        .connect(agent_id(1), hostname(1), None)
        .await
        .unwrap_err();
    assert!(
        matches!(&failure, ConnectFailure::Forked(forked) if forked.other == other),
        "{failure:?}"
    );
    assert_eq!(
        pin_of(&identity).await.fork().map(|kept| &kept.recovery),
        Some(&other)
    );
    // Told on the retry open to any key, before any proof.
    assert_eq!(connector.any_key_routes().len(), 1);
    assert_eq!(kinds(&connector), ["connect"]);
    // The fork is logged once, when it is kept, and the retry's warning
    // names it as why the retry failed (decision 186).
    let first = logged();
    let [(_, kept), retry] = first.as_slice() else {
        panic!("two lines: {first:?}");
    };
    assert!(
        kept.starts_with("two hubs were recovered from one Recovery Kit"),
        "{kept}"
    );
    assert_eq!(
        warned(std::slice::from_ref(retry)),
        (log::Level::Warn, "hub-forked")
    );
    connecting(identity.clone(), connector)
        .connect(agent_id(1), hostname(1), None)
        .await
        .unwrap_err();
    assert_eq!(warned(&logged()), (log::Level::Warn, "hub-forked"));
}
