use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use api::sync::{AgentFrame, HubFrame};
use async_trait::async_trait;
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use domain::fleet::{
    AgentStatus, HubAddress, HubRoute, KEY_BYTES, PairingToken, RouteRefused, RouteSession,
    TokenTls,
};

use super::*;
use crate::fakes::InMemoryIdentity;
use crate::pairing::session::{BINDING_UNAVAILABLE, HubStep};
use crate::pairing::tests::{EXPORTER, Hub, agent, agent_id, laptop, pinned};
use crate::ports::{AgentRegistry, Clock as _, DeletionGuard as _, HubLink, Identity};

/// What the agent sent, and the routes it connected to.
#[derive(Default)]
struct Wiretap {
    routes: Mutex<Vec<HubRoute>>,
    sent: Mutex<Vec<String>>,
}

/// A connector to a hub in this process: each frame goes through its text
/// to the hub's session and its answer back.
struct Loopback {
    hub: Arc<Hub>,
    exporter: Option<[u8; KEY_BYTES]>,
    tap: Arc<Wiretap>,
}

struct LoopLink {
    hub: Arc<Hub>,
    exporter: Option<[u8; KEY_BYTES]>,
    tap: Arc<Wiretap>,
    session: Option<crate::pairing::HubSession>,
    inbox: VecDeque<String>,
    closed: Option<String>,
}

#[async_trait]
impl HubConnector for Loopback {
    async fn connect_any_key(
        &self,
        _: &domain::fleet::HubRoute,
    ) -> Result<(Box<dyn HubLink>, domain::fleet::Fingerprint), LinkError> {
        panic!("this double never meets another TLS key")
    }

    async fn connect(&self, route: &HubRoute) -> Result<Box<dyn HubLink>, LinkError> {
        self.tap.routes.lock().unwrap().push(route.clone());
        Ok(Box::new(LoopLink {
            hub: self.hub.clone(),
            exporter: self.exporter,
            tap: self.tap.clone(),
            session: None,
            inbox: VecDeque::new(),
            closed: None,
        }))
    }
}

#[async_trait]
impl HubLink for LoopLink {
    fn exporter(&self) -> Option<[u8; KEY_BYTES]> {
        self.exporter
    }

    async fn send(&mut self, frame: &AgentFrame) -> Result<(), LinkError> {
        let text = frame.to_text();
        self.tap.sent.lock().unwrap().push(text.clone());
        if self.session.is_none() {
            self.session = Some(
                self.hub
                    .pairing
                    .session(self.exporter, domain::fleet::IntakeFrom::Proxied)
                    .await
                    .unwrap(),
            );
        }
        let session = self.session.as_mut().unwrap();
        let read = AgentFrame::from_text(&text).unwrap();
        match self.hub.pairing.step(session, &read).await {
            HubStep::Reply(frame) | HubStep::Last(frame) => self.inbox.push_back(frame.to_text()),
            HubStep::Replies(frames) => {
                self.inbox.extend(frames.iter().map(HubFrame::to_text));
            }
            HubStep::Wait => {}
            HubStep::Close(reason) => self.closed = Some(reason.as_str().to_owned()),
            HubStep::Unreadable => {
                let reason = self.hub.pairing.unreadable(session, &text).await;
                self.closed = Some(reason.as_str().to_owned());
            }
            HubStep::Fail(error) => panic!("the hub failed: {error:?}"),
        }
        Ok(())
    }

    async fn receive(&mut self) -> Result<HubFrame, LinkError> {
        match self.inbox.pop_front() {
            Some(text) => HubFrame::from_text(&text).map_err(|_| LinkError::Unreadable),
            None => Err(LinkError::Closed {
                reason: self.closed.clone(),
            }),
        }
    }

    async fn close(&mut self, reason: &str) -> Result<(), LinkError> {
        if let Some(session) = self.session.as_mut() {
            self.hub.pairing.machine_closed(session, reason).await;
        }
        Ok(())
    }
}

struct Setup {
    hub: Arc<Hub>,
    identity: Arc<InMemoryIdentity>,
    tap: Arc<Wiretap>,
    client: PairWithHub,
}

fn setup(exporter: Option<[u8; KEY_BYTES]>) -> Setup {
    let hub = Arc::new(Hub::new(1));
    let identity = Arc::new(InMemoryIdentity::default());
    let tap = Arc::new(Wiretap::default());
    let connector = Loopback {
        hub: hub.clone(),
        exporter,
        tap: tap.clone(),
    };
    let client = PairWithHub::new(agent(identity.clone()), Arc::new(connector));
    Setup {
        hub,
        identity,
        tap,
        client,
    }
}

fn at(token: PairingToken, address: &str) -> PairingToken {
    token.with_address(HubAddress::parse(address).unwrap())
}

/// A CA-checked token pairs over a session the hub doesn't bind to, and a
/// pinned one over the hub's own TLS: the agent pins the hub and the hub
/// keeps it pending (decision 120, "Pairing").
#[tokio::test]
async fn a_token_pairs_through_the_frames_and_pins_the_hub() {
    for (tls, exporter, session) in [
        (TokenTls::Ca, None, RouteSession::Ca),
        (
            pinned(),
            Some(EXPORTER),
            RouteSession::Pinned(match pinned() {
                TokenTls::Pinned(fingerprint) => fingerprint,
                TokenTls::Ca => panic!("a pinned token"),
            }),
        ),
    ] {
        let setup = setup(exporter);
        let token = setup.hub.token(tls).await;
        let paired = setup
            .client
            .pair(token, agent_id(), laptop(), None)
            .await
            .unwrap();
        assert_eq!(
            setup.identity.pin().await.unwrap(),
            Some(paired.pin.clone())
        );
        let routes = setup.tap.routes.lock().unwrap().clone();
        assert_eq!(
            routes.iter().map(|route| route.session).collect::<Vec<_>>(),
            [session]
        );
        let agents = setup.hub.registry.agents().await.unwrap();
        assert_eq!(agents.len(), 1);
        assert!(matches!(agents[0].status, AgentStatus::Pending { .. }));
    }
}

/// Pairing again with the same hub updates the pin's consent in either
/// direction, always bound to that hub's key (#2220).
#[tokio::test]
async fn pairing_again_updates_consent_for_the_same_hub() {
    let setup = setup(None);
    let token = setup.hub.token(TokenTls::Ca).await;
    setup
        .client
        .pair_with_commands_consent(token, agent_id(), laptop(), None, false)
        .await
        .unwrap();
    let pin = setup.identity.pin().await.unwrap().unwrap();
    assert!(!pin.consents_to_commands());
    assert!(!pin.to_text().contains("consent ="));

    let token = setup.hub.token(TokenTls::Ca).await;
    setup
        .client
        .pair_with_commands_consent(token, agent_id(), laptop(), None, true)
        .await
        .unwrap();
    let pin = setup.identity.pin().await.unwrap().unwrap();
    assert!(pin.consents_to_commands());
    assert!(pin.to_text().contains("consent ="), "{}", pin.to_text());

    let token = setup.hub.token(TokenTls::Ca).await;
    setup
        .client
        .pair_with_commands_consent(token, agent_id(), laptop(), None, false)
        .await
        .unwrap();
    let pin = setup.identity.pin().await.unwrap().unwrap();
    assert!(!pin.consents_to_commands());
    assert!(!pin.to_text().contains("consent ="));
}

/// A plain address off this computer would show the token to the network:
/// nothing connects and nothing is sent.
#[tokio::test]
async fn a_plain_address_off_this_computer_is_never_connected_to() {
    let setup = setup(None);
    let token = at(setup.hub.token(TokenTls::Ca).await, "http://192.0.2.7:9898");
    let failure = setup.client.pair(token, agent_id(), laptop(), None).await;
    assert_eq!(
        failure,
        Err(PairFailure::Route(RouteRefused::PlainOffLoopback))
    );
    assert!(setup.tap.routes.lock().unwrap().is_empty());
    let loopback = at(setup.hub.token(TokenTls::Ca).await, "http://127.0.0.1:9898");
    setup
        .client
        .pair(loopback, agent_id(), laptop(), None)
        .await
        .unwrap();
    let routes = setup.tap.routes.lock().unwrap().clone();
    assert_eq!(routes[0].session, RouteSession::Plain);
}

/// A pinned token on a session without the hub's own TLS: the hub closes
/// with `binding-unavailable` after the `Connect`, which carries nothing
/// of the token.
#[tokio::test]
async fn a_hub_without_the_binding_closes_before_anything_of_the_token() {
    let setup = setup(None);
    let token = setup.hub.token(pinned()).await;
    let seed = URL_SAFE_NO_PAD.encode(token.pairing_seed().expose());
    let failure = setup.client.pair(token, agent_id(), laptop(), None).await;
    assert_eq!(
        failure,
        Err(PairFailure::Link(LinkError::Closed {
            reason: Some(BINDING_UNAVAILABLE.to_owned()),
        }))
    );
    let sent = setup.tap.sent.lock().unwrap().clone();
    assert_eq!(sent.len(), 1);
    assert!(sent[0].contains("\"connect\""), "{sent:?}");
    assert!(!sent[0].contains(&seed));
    assert_eq!(setup.identity.pin().await.unwrap(), None);
}

/// A hub that answers out of turn, or with a frame that doesn't read, is a
/// dropped connection: nothing is pinned.
#[tokio::test]
async fn a_hub_answering_out_of_turn_is_a_dropped_connection() {
    struct Scripted(Mutex<Option<HubFrame>>);
    #[async_trait]
    impl HubConnector for Scripted {
        async fn connect_any_key(
            &self,
            _: &domain::fleet::HubRoute,
        ) -> Result<(Box<dyn HubLink>, domain::fleet::Fingerprint), LinkError> {
            panic!("this double never meets another TLS key")
        }

        async fn connect(&self, _: &HubRoute) -> Result<Box<dyn HubLink>, LinkError> {
            Ok(Box::new(ScriptedLink(self.0.lock().unwrap().take())))
        }
    }
    struct ScriptedLink(Option<HubFrame>);
    #[async_trait]
    impl HubLink for ScriptedLink {
        fn exporter(&self) -> Option<[u8; KEY_BYTES]> {
            None
        }
        async fn send(&mut self, _: &AgentFrame) -> Result<(), LinkError> {
            Ok(())
        }
        async fn receive(&mut self) -> Result<HubFrame, LinkError> {
            self.0.take().ok_or(LinkError::Closed { reason: None })
        }
        async fn close(&mut self, _: &str) -> Result<(), LinkError> {
            Ok(())
        }
    }
    let hub = Hub::new(1);
    let out_of_turn = HubFrame::Paired {
        recovery_key: "A".repeat(43),
        signature: "A".repeat(86),
        hostname: None,
        status: None,
    };
    let unreadable = HubFrame::Challenge {
        reads: None,
        hub_nonce: "short".to_owned(),
        hub_key: String::new(),
        hub_handshakes: 1,
        hub_proof: String::new(),
        handovers: Vec::new(),
        recoveries: Vec::new(),
        hub_version: None,
    };
    for frame in [out_of_turn, unreadable] {
        let identity = Arc::new(InMemoryIdentity::default());
        let client = PairWithHub::new(
            agent(identity.clone()),
            Arc::new(Scripted(Mutex::new(Some(frame)))),
        );
        let token = hub.token(TokenTls::Ca).await;
        let failure = client.pair(token, agent_id(), laptop(), None).await;
        assert_eq!(failure, Err(PairFailure::OutOfTurn));
        assert_eq!(identity.pin().await.unwrap(), None);
    }
}

/// A machine pinned to another hub stops before it connects.
#[tokio::test]
async fn a_machine_pinned_to_another_hub_never_connects() {
    let setup = setup(None);
    let other = Hub::new(2);
    let token = setup.hub.token(TokenTls::Ca).await;
    setup
        .client
        .pair(token, agent_id(), laptop(), None)
        .await
        .unwrap();
    let routes_before = setup.tap.routes.lock().unwrap().len();
    let failure = setup
        .client
        .pair(other.token(TokenTls::Ca).await, agent_id(), laptop(), None)
        .await;
    assert!(
        matches!(
            failure,
            Err(PairFailure::Pairing(
                AgentPairingError::PinnedToAnotherHub { .. }
            ))
        ),
        "{failure:?}"
    );
    assert_eq!(setup.tap.routes.lock().unwrap().len(), routes_before);
}

/// Pairing names the machine's build in its `Connect`, so a hub that
/// can't read its `Pair` says which side to upgrade (#2031).
#[tokio::test]
async fn pairing_names_the_machines_build() {
    let mut setup = setup(None);
    setup.client = setup
        .client
        .with_version(domain::fleet::MachineVersion::parse("0.8.0").ok());
    let token = setup.hub.token(TokenTls::Ca).await;
    setup
        .client
        .pair(token, agent_id(), laptop(), None)
        .await
        .unwrap();
    let sent = setup.tap.sent.lock().unwrap();
    let first = AgentFrame::from_text(sent.first().unwrap()).unwrap();
    let AgentFrame::Connect {
        machine_version, ..
    } = first
    else {
        panic!("{first:?}");
    };
    assert_eq!(machine_version.as_deref(), Some("0.8.0"));
}

/// A machine that can't read whether a prune of it is deleting can't tell
/// whether a pairing is safe: it pairs with nothing and connects nowhere,
/// and the person isn't told the failure is unknown (I1, #2214).
#[tokio::test]
async fn a_machine_that_cant_read_its_prunes_marks_never_connects() {
    let hub = Arc::new(Hub::new(1));
    let tap = Arc::new(Wiretap::default());
    let guard = Arc::new(crate::fakes::InMemoryDeletionGuard::default());
    guard.fail(crate::ports::StoreError::Unavailable {
        detail: "the database is busy".to_owned(),
    });
    let client = PairWithHub::new(
        agent(Arc::new(InMemoryIdentity::default())).with_deletion_guard(guard),
        Arc::new(Loopback {
            hub: hub.clone(),
            exporter: None,
            tap: tap.clone(),
        }),
    );
    let failure = client
        .pair(hub.token(TokenTls::Ca).await, agent_id(), laptop(), None)
        .await;
    let Err(failure) = failure else {
        panic!("the machine paired");
    };
    assert!(
        matches!(
            failure,
            PairFailure::Pairing(AgentPairingError::Deletions(_))
        ),
        "{failure:?}"
    );
    assert!(tap.routes.lock().unwrap().is_empty());
}

/// What a prune that came to its first delete met, each time the pairing
/// waited on its link.
type Met = Arc<Mutex<Vec<Result<(), domain::fleet::PairingUnderway>>>>;

/// A connector whose connection takes eleven minutes to open, longer than
/// an attempt lives unrenewed, and whose link answers nothing: each time
/// the pairing waits on it, a prune comes to its first delete.
struct SlowSilent {
    clock: Arc<crate::fakes::FakeClock>,
    guard: Arc<crate::fakes::InMemoryDeletionGuard>,
    met: Met,
}

struct SilentLink {
    clock: Arc<crate::fakes::FakeClock>,
    guard: Arc<crate::fakes::InMemoryDeletionGuard>,
    met: Met,
}

#[async_trait]
impl HubConnector for SlowSilent {
    async fn connect_any_key(
        &self,
        _: &HubRoute,
    ) -> Result<(Box<dyn HubLink>, domain::fleet::Fingerprint), LinkError> {
        panic!("this double never meets another TLS key")
    }

    async fn connect(&self, _: &HubRoute) -> Result<Box<dyn HubLink>, LinkError> {
        self.clock.advance(domain::SignedDuration::from_mins(11));
        Ok(Box::new(SilentLink {
            clock: self.clock.clone(),
            guard: self.guard.clone(),
            met: self.met.clone(),
        }))
    }
}

#[async_trait]
impl HubLink for SilentLink {
    fn exporter(&self) -> Option<[u8; KEY_BYTES]> {
        None
    }

    async fn send(&mut self, _: &AgentFrame) -> Result<(), LinkError> {
        Ok(())
    }

    async fn receive(&mut self) -> Result<HubFrame, LinkError> {
        let met = self
            .guard
            .begin_deletion(&prune_at(1, self.clock.now()))
            .await
            .unwrap();
        self.met.lock().unwrap().push(met);
        Err(LinkError::Closed { reason: None })
    }

    async fn close(&mut self, _: &str) -> Result<(), LinkError> {
        Ok(())
    }
}

fn prune_at(n: u128, since: domain::Timestamp) -> domain::fleet::DeletionMarker {
    domain::fleet::DeletionMarker {
        operation: domain::OperationId::from_uuid(domain::Uuid::from_u128(n)),
        repository: domain::RepositoryAlias::parse("demo").unwrap(),
        since,
    }
}

/// A pairing renews its attempt once its connection opens, however long
/// that took, so a prune that comes to its first delete while it waits for
/// the hub deletes nothing; and a pairing that fails ends its attempt, so
/// the next prune deletes (I1, #2215).
#[tokio::test]
async fn a_pairing_keeps_its_attempt_renewed_while_it_waits_and_ends_it_when_it_fails() {
    let hub = Arc::new(Hub::new(1));
    let clock = Arc::new(crate::fakes::FakeClock::new(
        domain::Timestamp::from_second(1_800_000_000).unwrap(),
    ));
    let guard = Arc::new(crate::fakes::InMemoryDeletionGuard::default());
    let met = Met::default();
    let pairing = agent_on(&clock, &guard, Arc::new(InMemoryIdentity::default()));
    let client = PairWithHub::new(
        pairing,
        Arc::new(SlowSilent {
            clock: clock.clone(),
            guard: guard.clone(),
            met: met.clone(),
        }),
    );
    let failure = client
        .pair(hub.token(TokenTls::Ca).await, agent_id(), laptop(), None)
        .await;
    assert!(matches!(failure, Err(PairFailure::Link(_))), "{failure:?}");
    assert_eq!(
        *met.lock().unwrap(),
        [Err(domain::fleet::PairingUnderway)],
        "the prune met the pairing"
    );
    assert_eq!(guard.kept(), Vec::new(), "the prune marked nothing");
    assert_eq!(
        guard.begin_deletion(&prune_at(2, clock.now())).await,
        Ok(Ok(())),
        "the failed pairing ended its attempt"
    );
}

/// A pairing that pairs ends its attempt (#2215).
#[tokio::test]
async fn a_pairing_that_pairs_ends_its_attempt() {
    let hub = Arc::new(Hub::new(1));
    let guard = Arc::new(crate::fakes::InMemoryDeletionGuard::default());
    let client = PairWithHub::new(
        agent(Arc::new(InMemoryIdentity::default())).with_deletion_guard(guard.clone()),
        Arc::new(Loopback {
            hub: hub.clone(),
            exporter: None,
            tap: Arc::new(Wiretap::default()),
        }),
    );
    client
        .pair(hub.token(TokenTls::Ca).await, agent_id(), laptop(), None)
        .await
        .unwrap();
    assert_eq!(
        guard
            .begin_deletion(&prune_at(1, crate::pairing::tests::paired_at()))
            .await,
        Ok(Ok(()))
    );
}

/// An agent on `clock`, keeping its pairing attempt on `guard` and its key
/// files in `identity`.
fn agent_on(
    clock: &Arc<crate::fakes::FakeClock>,
    guard: &Arc<crate::fakes::InMemoryDeletionGuard>,
    identity: Arc<InMemoryIdentity>,
) -> AgentPairing {
    agent_flushing(
        clock,
        guard,
        identity,
        Arc::new(crate::fakes::InMemoryDriveFlush::default()),
    )
}

/// An agent as [`agent_on`]'s, flushing its drive through `drive`.
fn agent_flushing(
    clock: &Arc<crate::fakes::FakeClock>,
    guard: &Arc<crate::fakes::InMemoryDeletionGuard>,
    identity: Arc<InMemoryIdentity>,
    drive: Arc<dyn crate::ports::DriveFlush>,
) -> AgentPairing {
    AgentPairing::new(
        identity,
        Arc::new(crate::fakes::FakeSigning),
        Arc::new(crate::fakes::SeededRandom::new(9_000)),
        Arc::new(crate::fakes::InMemoryLeaseCache::default()),
        Arc::new(crate::pairing::tests::outbox()),
        clock.clone(),
        drive,
    )
    .with_deletion_guard(guard.clone())
}

/// A connector to the hub in this process whose answer to the `Pair`
/// arrives eleven minutes late, as to a machine that slept meanwhile, by
/// when the attempt has lapsed and a prune of the machine has begun
/// deleting.
struct LateAnswer {
    hub: Loopback,
    clock: Arc<crate::fakes::FakeClock>,
    guard: Arc<crate::fakes::InMemoryDeletionGuard>,
    /// Whether the prune ends, its deletion done, before the answer comes.
    ends: bool,
}

struct LateAnswerLink {
    link: Box<dyn HubLink>,
    clock: Arc<crate::fakes::FakeClock>,
    guard: Arc<crate::fakes::InMemoryDeletionGuard>,
    ends: bool,
    received: usize,
}

#[async_trait]
impl HubConnector for LateAnswer {
    async fn connect_any_key(
        &self,
        _: &HubRoute,
    ) -> Result<(Box<dyn HubLink>, domain::fleet::Fingerprint), LinkError> {
        panic!("this double never meets another TLS key")
    }

    async fn connect(&self, route: &HubRoute) -> Result<Box<dyn HubLink>, LinkError> {
        Ok(Box::new(LateAnswerLink {
            link: self.hub.connect(route).await?,
            clock: self.clock.clone(),
            guard: self.guard.clone(),
            ends: self.ends,
            received: 0,
        }))
    }
}

#[async_trait]
impl HubLink for LateAnswerLink {
    fn exporter(&self) -> Option<[u8; KEY_BYTES]> {
        self.link.exporter()
    }

    async fn send(&mut self, frame: &AgentFrame) -> Result<(), LinkError> {
        self.link.send(frame).await
    }

    async fn receive(&mut self) -> Result<HubFrame, LinkError> {
        let frame = self.link.receive().await;
        self.received += 1;
        if self.received == 2 {
            self.clock.advance(domain::SignedDuration::from_mins(11));
            let prune = prune_at(1, self.clock.now());
            self.guard.hold(prune.operation);
            assert_eq!(
                self.guard.begin_deletion(&prune).await,
                Ok(Ok(())),
                "the lapsed attempt stops no prune"
            );
            if self.ends {
                self.guard.end_deletion(prune.operation).await.unwrap();
                self.guard.release(prune.operation);
            }
        }
        frame
    }

    async fn close(&mut self, reason: &str) -> Result<(), LinkError> {
        self.link.close(reason).await
    }
}

/// A pairing whose attempt lapsed during its last wait, while a prune began
/// deleting, pins no hub: it checks its attempt once more before it pins,
/// so the new hub's pin never meets a deletion under way (I1, #2215).
#[tokio::test]
async fn a_pairing_whose_attempt_lapsed_while_a_prune_began_deleting_pins_no_hub() {
    let hub = Arc::new(Hub::new(1));
    let clock = Arc::new(crate::fakes::FakeClock::new(
        domain::Timestamp::from_second(1_800_000_000).unwrap(),
    ));
    let guard = Arc::new(crate::fakes::InMemoryDeletionGuard::default());
    let identity = Arc::new(InMemoryIdentity::default());
    let client = PairWithHub::new(
        agent_on(&clock, &guard, identity.clone()),
        Arc::new(LateAnswer {
            hub: Loopback {
                hub: hub.clone(),
                exporter: None,
                tap: Arc::new(Wiretap::default()),
            },
            clock: clock.clone(),
            guard: guard.clone(),
            ends: false,
        }),
    );
    let failure = client
        .pair(hub.token(TokenTls::Ca).await, agent_id(), laptop(), None)
        .await;
    assert!(
        matches!(
            failure,
            Err(PairFailure::Pairing(AgentPairingError::StoppedAfterPair))
        ),
        "{failure:?}"
    );
    assert_eq!(identity.pin().await.unwrap(), None);
}

/// A drive whose flush, as the pin is written, takes eleven minutes, as
/// one that stalls or a machine that sleeps meanwhile, while a prune of the
/// machine comes to its first delete.
struct StallingDrive {
    clock: Arc<crate::fakes::FakeClock>,
    guard: Arc<crate::fakes::InMemoryDeletionGuard>,
    met: Arc<Mutex<Vec<String>>>,
}

#[async_trait]
impl crate::ports::DriveFlush for StallingDrive {
    async fn flush(&self) -> Result<(), crate::ports::StoreError> {
        self.clock.advance(domain::SignedDuration::from_mins(11));
        let prune = prune_at(1, self.clock.now());
        self.guard.hold(prune.operation);
        let met = self.guard.begin_deletion(&prune).await;
        self.met.lock().unwrap().push(format!("{met:?}"));
        Ok(())
    }
}

/// A drive flush before the pin that takes longer than the attempt lasts,
/// a prune marking meanwhile: the pairing pins nothing and says so (I1,
/// #2215).
#[tokio::test]
async fn a_pairing_whose_flush_outlasts_its_attempt_while_a_prune_marks_pins_nothing() {
    let hub = Arc::new(Hub::new(1));
    let clock = Arc::new(crate::fakes::FakeClock::new(
        domain::Timestamp::from_second(1_800_000_000).unwrap(),
    ));
    let guard = Arc::new(crate::fakes::InMemoryDeletionGuard::default());
    let identity = Arc::new(InMemoryIdentity::default());
    let met = Arc::new(Mutex::new(Vec::new()));
    let drive = Arc::new(StallingDrive {
        clock: clock.clone(),
        guard: guard.clone(),
        met: met.clone(),
    });
    let client = PairWithHub::new(
        agent_flushing(&clock, &guard, identity.clone(), drive),
        Arc::new(Loopback {
            hub: hub.clone(),
            exporter: None,
            tap: Arc::new(Wiretap::default()),
        }),
    );
    let paired = client
        .pair(hub.token(TokenTls::Ca).await, agent_id(), laptop(), None)
        .await;
    assert!(
        matches!(
            paired,
            Err(PairFailure::Pairing(AgentPairingError::StoppedAfterPair))
        ),
        "{paired:?}"
    );
    assert_eq!(identity.pin().await.unwrap(), None, "no pin");
    assert_eq!(
        *met.lock().unwrap(),
        ["Ok(Ok(()))"],
        "the prune marked, its attempt lapsed"
    );
}

/// An identity whose pin write takes eleven minutes, as a drive that stalls
/// or a machine that sleeps as it writes, while a prune of the machine
/// comes to its first delete.
fn stalling_pin_write(
    identity: &InMemoryIdentity,
    clock: &Arc<crate::fakes::FakeClock>,
    guard: &Arc<crate::fakes::InMemoryDeletionGuard>,
) -> Arc<Mutex<Vec<String>>> {
    let met = Arc::new(Mutex::new(Vec::new()));
    identity.before_pin_write(Arc::new(StallingPinWrite {
        clock: clock.clone(),
        guard: guard.clone(),
        met: met.clone(),
    }));
    met
}

/// The stall [`stalling_pin_write`] puts in the pin's write.
struct StallingPinWrite {
    clock: Arc<crate::fakes::FakeClock>,
    guard: Arc<crate::fakes::InMemoryDeletionGuard>,
    met: Arc<Mutex<Vec<String>>>,
}

impl std::fmt::Debug for StallingPinWrite {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("StallingPinWrite")
    }
}

impl crate::fakes::BeforePinWrite for StallingPinWrite {
    fn run(&self) {
        self.clock.advance(domain::SignedDuration::from_mins(11));
        let prune = prune_at(1, self.clock.now());
        self.guard.hold(prune.operation);
        let begun = futures::executor::block_on(self.guard.begin_deletion(&prune));
        self.met.lock().unwrap().push(format!("{begun:?}"));
    }
}

/// A pin write that outlasts the attempt, a prune coming to delete as it is
/// written: the pairing holds the guard as a lock from its last check to
/// the pin on disk, not as a lease, so the prune is refused, marking
/// nothing, and the pairing pins (I1, #2215).
#[tokio::test]
async fn a_prune_meeting_a_pin_written_over_ten_minutes_is_refused() {
    let hub = Arc::new(Hub::new(1));
    let clock = Arc::new(crate::fakes::FakeClock::new(
        domain::Timestamp::from_second(1_800_000_000).unwrap(),
    ));
    let guard = Arc::new(crate::fakes::InMemoryDeletionGuard::default());
    let identity = Arc::new(InMemoryIdentity::default());
    let met = stalling_pin_write(&identity, &clock, &guard);
    let client = PairWithHub::new(
        agent_on(&clock, &guard, identity.clone()),
        Arc::new(Loopback {
            hub: hub.clone(),
            exporter: None,
            tap: Arc::new(Wiretap::default()),
        }),
    );
    client
        .pair(hub.token(TokenTls::Ca).await, agent_id(), laptop(), None)
        .await
        .unwrap();
    assert!(identity.pin().await.unwrap().is_some(), "pinned");
    let met = met.lock().unwrap().clone();
    assert_eq!(
        met.len(),
        1,
        "a prune came to delete as the pin was written"
    );
    assert!(met[0].starts_with("Err("), "the prune was marked: {met:?}");
    assert_eq!(guard.kept(), Vec::new(), "nothing marked");
}

/// The machine sleeps once its `Pair` is sent, longer than its attempt
/// lasts, and a prune deletes and ends meanwhile: when the answer comes, the
/// pairing pins nothing and says so, as its attempt lapsed (I1, #2215).
#[tokio::test]
async fn a_pairing_whose_attempt_lapsed_while_a_prune_deleted_and_ended_pins_no_hub() {
    let hub = Arc::new(Hub::new(1));
    let clock = Arc::new(crate::fakes::FakeClock::new(
        domain::Timestamp::from_second(1_800_000_000).unwrap(),
    ));
    let guard = Arc::new(crate::fakes::InMemoryDeletionGuard::default());
    let identity = Arc::new(InMemoryIdentity::default());
    let client = PairWithHub::new(
        agent_on(&clock, &guard, identity.clone()),
        Arc::new(LateAnswer {
            hub: Loopback {
                hub: hub.clone(),
                exporter: None,
                tap: Arc::new(Wiretap::default()),
            },
            clock: clock.clone(),
            guard: guard.clone(),
            ends: true,
        }),
    );
    let failure = client
        .pair(hub.token(TokenTls::Ca).await, agent_id(), laptop(), None)
        .await;
    assert!(
        matches!(
            failure,
            Err(PairFailure::Pairing(AgentPairingError::StoppedAfterPair))
        ),
        "{failure:?}"
    );
    assert_eq!(identity.pin().await.unwrap(), None);
}

/// A guard whose pin hold can't be read, as a database another process
/// keeps locked past the busy timeout.
struct UnreadableHold(Arc<crate::fakes::InMemoryDeletionGuard>);

#[async_trait]
impl crate::ports::DeletionGuard for UnreadableHold {
    async fn begin_deletion(
        &self,
        marker: &domain::fleet::DeletionMarker,
    ) -> Result<Result<(), domain::fleet::PairingUnderway>, crate::ports::StoreError> {
        self.0.begin_deletion(marker).await
    }

    async fn end_deletion(
        &self,
        operation: domain::OperationId,
    ) -> Result<(), crate::ports::StoreError> {
        self.0.end_deletion(operation).await
    }

    async fn deleting(
        &self,
    ) -> Result<Vec<domain::fleet::DeletionMarker>, crate::ports::StoreError> {
        self.0.deleting().await
    }

    async fn drop_markers(&self) -> Result<u64, crate::ports::StoreError> {
        self.0.drop_markers().await
    }

    async fn begin_pairing(
        &self,
        attempt: &domain::fleet::PairingAttempt,
    ) -> Result<Result<(), domain::fleet::PairBlocked>, crate::ports::StoreError> {
        self.0.begin_pairing(attempt).await
    }

    async fn end_pairing(
        &self,
        holder: domain::fleet::PairingAttemptId,
    ) -> Result<(), crate::ports::StoreError> {
        self.0.end_pairing(holder).await
    }

    async fn hold_for_pin(
        &self,
        _: &domain::fleet::PairingAttempt,
    ) -> Result<
        Result<Box<dyn crate::ports::PinHold>, domain::fleet::PairBlocked>,
        crate::ports::StoreError,
    > {
        Err(crate::ports::StoreError::Unavailable {
            detail: "database is locked".to_owned(),
        })
    }
}

/// A pin hold that can't be read stops the pairing, its `Pair` sent,
/// writing no pin, and says the database couldn't be read: not a prune nor
/// another pairing (#2215).
#[tokio::test]
async fn a_pairing_whose_pin_hold_cant_be_read_pins_nothing_and_says_so() {
    let hub = Arc::new(Hub::new(1));
    let identity = Arc::new(InMemoryIdentity::default());
    let guard = Arc::new(crate::fakes::InMemoryDeletionGuard::default());
    let client = PairWithHub::new(
        agent(identity.clone()).with_deletion_guard(Arc::new(UnreadableHold(guard))),
        Arc::new(Loopback {
            hub: hub.clone(),
            exporter: None,
            tap: Arc::new(Wiretap::default()),
        }),
    );
    let failure = client
        .pair(hub.token(TokenTls::Ca).await, agent_id(), laptop(), None)
        .await;
    assert!(
        matches!(
            failure,
            Err(PairFailure::Pairing(
                AgentPairingError::StoppedAfterPairUnreadable
            ))
        ),
        "{failure:?}"
    );
    assert_eq!(identity.pin().await.unwrap(), None);
}
