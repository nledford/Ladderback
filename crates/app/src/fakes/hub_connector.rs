use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::task::{Poll, Waker};

use api::sync::{AgentFrame, HubFrame, MAX_FRAME_BYTES};
use async_trait::async_trait;
use domain::access::Client;
use domain::fleet::{
    Fingerprint, HubRoute, IntakeFrom, KEY_BYTES, RouteSession, SILENCE_LIMIT, WireName,
};
use domain::{AgentId, SignedDuration};

use futures::StreamExt as _;
use futures::future::Either;

use crate::pairing::{CloseReason, CommandQueue, HubPairing, HubSession, HubStep, OutgoingCommand};
use crate::ports::{Clock, HubConnector, HubLink, LinkError};

/// The `tls-exporter` value both ends of a pinned link see.
pub const LOOPBACK_EXPORTER: [u8; KEY_BYTES] = [0xee; KEY_BYTES];

/// The `tls-exporter` value of a link opened to any key
/// ([`HubConnector::connect_any_key`]): its session is another than a
/// pinned link's.
pub const ANY_KEY_EXPORTER: [u8; KEY_BYTES] = [0xdd; KEY_BYTES];

/// A connector to a hub in this process, as `/sync/v1` carries its frames:
/// each frame goes through its text to the hub's session and the answer
/// back, a frame over [`MAX_FRAME_BYTES`] ends the link, and a pinned route
/// has [`LOOPBACK_EXPORTER`] as its session's exporter. With no hub, nothing
/// answers. It keeps the routes it was asked for and the text of every frame
/// it carried to the hub, so a test can tell what left the machine.
pub struct LoopbackHubConnector {
    hub: Option<Arc<HubPairing>>,
    hub_binds: bool,
    /// Where the hub sees each link come from, when the test set it.
    from: Option<IntakeFrom>,
    /// The one host and port the hub answers on, when it answers on one.
    only: Option<(String, u16)>,
    /// Another hub and the host and port it answers on in the hub's place.
    other: Option<(String, u16, Arc<HubPairing>)>,
    /// The host and port where something takes the connection and never
    /// answers.
    silent: Option<(String, u16)>,
    tap: Arc<Tap>,
}

#[derive(Default)]
struct Tap {
    routes: Mutex<Vec<HubRoute>>,
    sent: Mutex<Vec<String>>,
    /// The reason of every close the agent gave, in order.
    closes: Mutex<Vec<String>>,
    /// Whether nothing answers on any route for now, as a hub that is down.
    down: AtomicBool,
    /// How many of the hub's next acknowledgements are lost, each with its
    /// connection.
    losing_acks: AtomicUsize,
    /// How many of the agent's next progresses are lost, each with its
    /// connection, before the hub reads them.
    losing_progresses: AtomicUsize,
    /// Whether each refusal reaches the agent with a signature the hub
    /// didn't make.
    forging: AtomicBool,
    /// Every link the connector opened, in order, as the hub's transport
    /// holds it.
    links: Mutex<Vec<Arc<Held>>>,
    /// The hub's clock, by which a link that sent nothing for
    /// [`SILENCE_LIMIT`] is closed, when the connector watches for it.
    clock: Mutex<Option<Arc<dyn Clock>>>,
    /// The commands the hub sends next, each a kind and its payload, which
    /// the link the agent reads or listens on next signs and delivers.
    commands: Mutex<VecDeque<(WireName, Vec<u8>)>>,
    /// The listens waiting for the hub's next command, each woken when it
    /// sends one.
    listening: Mutex<Vec<Waker>>,
    /// Whether the next command reaches the agent with a signature the hub
    /// didn't make, as one from anyone but the hub it paired with.
    forging_command: AtomicBool,
    /// Whether the hub's commands reach the agent ahead of the hub's next
    /// answer on a live link.
    commands_ahead: AtomicBool,
    /// Whether the links the machine lets go of stay open on the hub's
    /// side, as a machine that went to sleep or hung leaves them.
    quiet: AtomicBool,
    /// Whether the hub's answers are held, as on a slow network: a link
    /// that reads one waits until they are let go.
    holding: AtomicBool,
    /// The reads waiting for the held answers, each woken once they are let
    /// go.
    held_reads: Mutex<Vec<Waker>>,
    /// Whether each heartbeat ends its link unanswered, as a hub whose
    /// heartbeat path fails while its handshakes still hold.
    failing_beats: AtomicBool,
    /// The certificate key the hub presents, when the test set one: a
    /// pinned route to another is refused as [`LinkError::PinMismatch`].
    tls_key: Mutex<Option<Fingerprint>>,
    /// Every route opened to any key, in order.
    any_key_routes: Mutex<Vec<HubRoute>>,
    /// Whether a link opened to any key reaches the hub through a party in
    /// the middle: the hub's session is another than the agent's, so the
    /// hub binds its proof to the exporter of a pinned link.
    relaying: AtomicBool,
    /// Whether each machine's `Hello` waits before it reaches the hub, how
    /// many have waited, and who waits on them.
    hellos: Mutex<HelloGate>,
    /// The agent's frame on each link from which on the hub reads none, as
    /// a hub of another build reads them, 1 its `Connect`; 0 while it reads
    /// every frame (#2031).
    misread_from: AtomicUsize,
    /// The hub's answer on each link from which on the agent reads none, 1
    /// its `Challenge`; 0 while every answer reads (#2031).
    garbled_from: AtomicUsize,
    /// Whether a garbled answer is a frame holding a field that doesn't
    /// read, rather than text that isn't a frame at all.
    garbled_field: AtomicBool,
    /// The faults around a report in pages (#2213).
    pages: pages::PagesTap,
}

/// How the hub's answers reach an agent that can't read them
/// ([`LoopbackHubConnector::garble_answers_from`]), as from a hub of
/// another build.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Garbled {
    /// Text that isn't one of this build's frames.
    NotAFrame,
    /// A frame of this build's shape holding a field that doesn't read.
    FieldUnread,
}

/// The `Hello`s held on their way to the hub, as on a slow network.
#[derive(Default)]
struct HelloGate {
    /// Whether a `Hello` sent now waits.
    holding: bool,
    /// How many `Hello`s have waited.
    held: usize,
    /// The sends whose `Hello` waits, each woken once they are let go.
    sends: Vec<Waker>,
    /// The tests waiting for a `Hello` to be held.
    watching: Vec<Waker>,
}

/// Adds `waker` to `wakers` unless it would wake the same task as one
/// there already.
fn keep_waker(wakers: &mut Vec<Waker>, waker: &Waker) {
    if !wakers.iter().any(|kept| kept.will_wake(waker)) {
        wakers.push(waker.clone());
    }
}

impl Tap {
    /// Now on the hub's clock, when the connector watches it.
    fn heard_now(&self) -> SignedDuration {
        self.clock
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .map_or(SignedDuration::ZERO, |clock| clock.monotonic())
    }

    /// Ready once the hub sent a command no link has taken yet. It looks
    /// with the commands locked, so one sent after it looked wakes it.
    fn command_sent(&self) -> impl Future<Output = ()> + '_ {
        futures::future::poll_fn(|context| {
            let commands = self.commands.lock().unwrap_or_else(PoisonError::into_inner);
            if commands.is_empty() {
                let mut listening = self
                    .listening
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner);
                if !listening
                    .iter()
                    .any(|waker| waker.will_wake(context.waker()))
                {
                    listening.push(context.waker().clone());
                }
                Poll::Pending
            } else {
                Poll::Ready(())
            }
        })
    }

    /// Ready once a `Hello` sent now may reach the hub: at once unless the
    /// `Hello`s are held, and otherwise once they are let go, counted as
    /// held and the tests watching for one woken.
    fn hello_let_go(&self) -> impl Future<Output = ()> + '_ {
        let mut counted = false;
        futures::future::poll_fn(move |context| {
            let (watching, ready) = {
                let mut gate = self.hellos.lock().unwrap_or_else(PoisonError::into_inner);
                if gate.holding {
                    keep_waker(&mut gate.sends, context.waker());
                    let watching = if counted {
                        Vec::new()
                    } else {
                        counted = true;
                        gate.held = gate.held.saturating_add(1);
                        std::mem::take(&mut gate.watching)
                    };
                    (watching, false)
                } else {
                    (Vec::new(), true)
                }
            };
            for waker in watching {
                waker.wake();
            }
            if ready {
                Poll::Ready(())
            } else {
                Poll::Pending
            }
        })
    }

    /// Ready once the hub's answers aren't held. It looks with the waiting
    /// reads locked, so a release after it looked wakes it.
    fn answers_let_go(&self) -> impl Future<Output = ()> + '_ {
        futures::future::poll_fn(|context| {
            let mut waiting = self
                .held_reads
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if self.holding.load(Ordering::SeqCst) {
                if !waiting.iter().any(|waker| waker.will_wake(context.waker())) {
                    waiting.push(context.waker().clone());
                }
                Poll::Pending
            } else {
                Poll::Ready(())
            }
        })
    }
}

/// One link as the hub's transport holds it (decision 159): its number,
/// the hub it reached, the approved machine it syncs for once it does,
/// whether the hub closed it, and when on the hub's clock it last heard a
/// frame.
struct Held {
    connection: u64,
    hub: Arc<HubPairing>,
    live: Mutex<Option<AgentId>>,
    closed: AtomicBool,
    heard: Mutex<SignedDuration>,
}

impl Held {
    /// Closes the link from the hub's side, once: the machine it synced
    /// for, when this closed it and it had gone live.
    fn close(&self) -> Option<AgentId> {
        let live = *self.live.lock().unwrap_or_else(PoisonError::into_inner);
        if self.closed.swap(true, Ordering::SeqCst) {
            return None;
        }
        live
    }

    /// Closes the link from the hub's side and tells the hub it reached
    /// that it went away, once.
    async fn ended(&self) {
        if let Some(agent) = self.close() {
            self.hub.went_away(agent, self.connection).await;
        }
    }
}

/// The number of the next link any connector opens, as the hub's
/// transport numbers its connections.
static NEXT_CONNECTION: AtomicU64 = AtomicU64::new(1);

impl LoopbackHubConnector {
    /// A connector whose every route reaches `hub`.
    pub fn to(hub: Arc<HubPairing>) -> Self {
        Self {
            hub: Some(hub),
            hub_binds: true,
            from: None,
            only: None,
            other: None,
            silent: None,
            tap: Arc::default(),
        }
    }

    /// This connector, its links reaching the hub from `from`: the client
    /// address the hub's built-in TLS sees, or a proxy's (§16, decision
    /// 185).
    #[must_use]
    pub fn from_address(mut self, from: IntakeFrom) -> Self {
        self.from = Some(from);
        self
    }

    /// From now on, each machine's `Hello` waits before it reaches the hub,
    /// once the hub took its proof, until [`Self::release_hellos`]: as a
    /// `Hello` slow on the network, while another connection changes what
    /// the hub holds (§16, decision 185).
    pub fn hold_hellos(&self) {
        let mut gate = self
            .tap
            .hellos
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        gate.holding = true;
        // A new hold counts only the `Hello`s held from now on.
        gate.held = 0;
    }

    /// Waits until a `Hello` is held since the `Hello`s were last held.
    pub async fn hello_held(&self) {
        futures::future::poll_fn(|context| {
            let mut gate = self
                .tap
                .hellos
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if gate.held > 0 {
                Poll::Ready(())
            } else {
                keep_waker(&mut gate.watching, context.waker());
                Poll::Pending
            }
        })
        .await;
    }

    /// The held `Hello`s reach the hub, and none is held after.
    pub fn release_hellos(&self) {
        let sends = {
            let mut gate = self
                .tap
                .hellos
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            gate.holding = false;
            std::mem::take(&mut gate.sends)
        };
        for waker in sends {
            waker.wake();
        }
    }

    /// A connector on whose routes nothing answers.
    pub fn unanswered() -> Self {
        Self {
            hub: None,
            hub_binds: true,
            from: None,
            only: None,
            other: None,
            silent: None,
            tap: Arc::default(),
        }
    }

    /// The hub sees no exporter on any link, as behind a proxy that ends
    /// TLS: the agent's pinned session ends at the proxy.
    #[must_use]
    pub fn behind_a_proxy(mut self) -> Self {
        self.hub_binds = false;
        self
    }

    /// The hub answers only on `host` and `port`, as a hub that moved to a
    /// new address no longer answers at its old one; nothing answers on
    /// any other route.
    #[must_use]
    pub fn only_at(mut self, host: &str, port: u16) -> Self {
        self.only = Some((host.to_owned(), port));
        self
    }

    /// `hub` answers on `host` and `port` in place of the connector's hub,
    /// as a copy of the hub's leaked key files does at an address the
    /// machine was given.
    #[must_use]
    pub fn with_hub_at(mut self, host: &str, port: u16, hub: Arc<HubPairing>) -> Self {
        self.other = Some((host.to_owned(), port, hub));
        self
    }

    /// Something on `host` and `port` takes the connection and then never
    /// answers, as someone holding the address who stalls the machine
    /// does: a read there waits for as long as it is polled.
    #[must_use]
    pub fn silent_at(mut self, host: &str, port: u16) -> Self {
        self.silent = Some((host.to_owned(), port));
        self
    }

    /// The hub presents the certificate key whose fingerprint is `key`, as
    /// a hub rebuilt with a new TLS key does: a pinned route to another key
    /// is refused.
    #[must_use]
    pub fn presenting(self, key: Fingerprint) -> Self {
        self.present(key);
        self
    }

    /// From now on the hub presents the certificate key `key`.
    pub fn present(&self, key: Fingerprint) {
        *self
            .tap
            .tls_key
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(key);
    }

    /// From now on, a link opened to any key passes through a party in the
    /// middle that relays the hub's proof from a session of its own.
    pub fn relay(&self) {
        self.tap.relaying.store(true, Ordering::SeqCst);
    }

    /// The routes opened to any key, in order.
    pub fn any_key_routes(&self) -> Vec<HubRoute> {
        self.tap
            .any_key_routes
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// The routes connected to, in order.
    pub fn routes(&self) -> Vec<HubRoute> {
        self.tap
            .routes
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// The reason of every close the agent gave the hub on an open link,
    /// in order.
    pub fn closes(&self) -> Vec<String> {
        self.tap
            .closes
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// The text of every frame sent to the hub, in order.
    pub fn sent(&self) -> Vec<String> {
        self.tap
            .sent
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Nothing answers on any route while `down`, as a hub that is down or
    /// out of reach, until it is set back.
    pub fn set_down(&self, down: bool) {
        self.tap.down.store(down, Ordering::SeqCst);
    }

    /// The hub's `Welcome` lists no message shapes from now on, signed
    /// again with its key, as from a hub before pages (#2213). Only for a
    /// hub whose signing is [`FakeSigning`](crate::fakes::FakeSigning).
    pub fn before_pages(&self) {
        self.tap.pages.before_pages();
    }

    /// On each link from now on, once the hub took the `page`-th page of a
    /// report, the link drops before the next reaches it (#2213).
    pub fn end_after_report_page(&self, page: usize) {
        self.tap.pages.end_after_report_page(page);
    }

    /// On each link from now on, the hub's `page`-th page of grants and any
    /// after it are lost, and the link drops (#2213).
    pub fn lose_grant_pages_from(&self, page: usize) {
        self.tap.pages.lose_grant_pages_from(page);
    }

    /// How many of the hub's grant pages reached the machine, on every
    /// link, since [`Self::lose_grant_pages_from`] was last called.
    pub fn grant_pages_delivered(&self) -> usize {
        self.tap.pages.grant_pages_delivered()
    }

    /// The hub's next `count` acknowledgements are lost, each with the
    /// connection it was sent on, as when the link drops just after the hub
    /// took a report.
    pub fn lose_acks(&self, count: usize) {
        self.tap.losing_acks.store(count, Ordering::SeqCst);
    }

    /// The agent's next `count` progresses are lost, each with the
    /// connection it was sent on, as when the link drops while one is on
    /// its way: the hub never reads them, and the agent finds the link
    /// closed at its next frame.
    pub fn lose_progresses(&self, count: usize) {
        self.tap.losing_progresses.store(count, Ordering::SeqCst);
    }

    /// Each refusal from now on reaches the agent with a signature the hub
    /// didn't make, as one from anyone but the hub it paired with.
    pub fn forge_refusals(&self) {
        self.tap.forging.store(true, Ordering::SeqCst);
    }

    /// Each heartbeat from now on ends its link unanswered, as a hub that
    /// takes handshakes but fails to answer heartbeats.
    pub fn fail_heartbeats(&self) {
        self.tap.failing_beats.store(true, Ordering::SeqCst);
    }

    /// The hub sends the agent, on the link it holds open, the command of
    /// `kind` holding `payload`, signed for that link as the hub signs its
    /// messages; the agent hears it at its next read, or at once when it
    /// is listening.
    pub fn send_command(&self, kind: WireName, payload: Vec<u8>) {
        self.tap
            .commands
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push_back((kind, payload));
        let listening = std::mem::take(
            &mut *self
                .tap
                .listening
                .lock()
                .unwrap_or_else(PoisonError::into_inner),
        );
        for waker in listening {
            waker.wake();
        }
    }

    /// The next command reaches the agent with a signature the hub didn't
    /// make, as one from anyone but the hub it paired with.
    pub fn forge_next_command(&self) {
        self.tap.forging_command.store(true, Ordering::SeqCst);
    }

    /// From now on, the commands the hub sends reach the agent ahead of
    /// the hub's next answer on a live link, as commands the hub sent while
    /// the agent's message was on its way: the agent takes them while it
    /// waits for that answer.
    pub fn send_commands_ahead(&self) {
        self.tap.commands_ahead.store(true, Ordering::SeqCst);
    }

    /// From now on, the hub can't read the agent's frames on each link
    /// from its `frame`-th on, 1 its `Connect`, as a hub of another build
    /// can't, and closes the link as its transport does (#2031).
    pub fn misread_from(&self, frame: usize) {
        self.tap.misread_from.store(frame, Ordering::SeqCst);
    }

    /// From now on, the agent can't read the hub's answers on each link
    /// from its `answer`-th on, 1 its `Challenge`, which reach it as `how`
    /// says, as from a hub of another build (#2031).
    pub fn garble_answers_from(&self, answer: usize, how: Garbled) {
        self.tap
            .garbled_field
            .store(how == Garbled::FieldUnread, Ordering::SeqCst);
        self.tap.garbled_from.store(answer, Ordering::SeqCst);
    }

    /// The connector closing each link that sent nothing for
    /// [`SILENCE_LIMIT`] by `clock`, the hub's, when asked to
    /// ([`Self::close_silent`]), as the hub's transport does.
    #[must_use]
    pub fn watching(self, clock: Arc<dyn Clock>) -> Self {
        *self
            .tap
            .clock
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(clock);
        self
    }

    /// From now on, a link the machine lets go of stays open on the hub's
    /// side until the hub closes it, as one left by a machine that went to
    /// sleep or hung, whose connection the hub hears no more from and
    /// times out ([`Self::close_silent`]).
    pub fn go_quiet(&self) {
        self.tap.quiet.store(true, Ordering::SeqCst);
    }

    /// The hub's answers are held from now on: a link that reads one waits,
    /// whatever it sent, until [`Self::let_answers_go`].
    pub fn hold_answers(&self) {
        self.tap.holding.store(true, Ordering::SeqCst);
    }

    /// The hub's held answers reach the links waiting for them, and no
    /// answer is held after.
    pub fn let_answers_go(&self) {
        let waiting = {
            let mut waiting = self
                .tap
                .held_reads
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            self.tap.holding.store(false, Ordering::SeqCst);
            std::mem::take(&mut *waiting)
        };
        for waker in waiting {
            waker.wake();
        }
    }

    /// The hub dropping every open link, as a network that went away or a
    /// hub that stopped: the agent finds each closed at its next frame.
    pub async fn drop_links(&self) {
        for held in self.held() {
            held.ended().await;
        }
    }

    /// Every open link ends at once, unheard by the hub, as when the
    /// machine stops in the middle of a handshake: the agent finds each
    /// closed at its next frame.
    pub fn cut_links(&self) {
        for held in self.held() {
            held.closed.store(true, Ordering::SeqCst);
        }
    }

    /// The hub closing each open link that sent nothing for
    /// [`SILENCE_LIMIT`] by the clock it watches ([`Self::watching`]).
    pub async fn close_silent(&self) {
        let clock = self
            .tap
            .clock
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        let Some(clock) = clock else {
            return;
        };
        let now = clock.monotonic();
        for held in self.held() {
            let heard = *held.heard.lock().unwrap_or_else(PoisonError::into_inner);
            if now - heard >= SILENCE_LIMIT {
                held.ended().await;
            }
        }
    }

    /// How many links the hub holds open.
    pub fn open_links(&self) -> usize {
        self.held()
            .iter()
            .filter(|held| !held.closed.load(Ordering::SeqCst))
            .count()
    }

    fn held(&self) -> Vec<Arc<Held>> {
        self.tap
            .links
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

impl LoopbackHubConnector {
    /// A link on `route`, whose session has `exporter` on the agent's side;
    /// the hub's sees the same, unless the connector relays. Where the hub
    /// answers and presents a key other than `pinned`, the route's pin, it
    /// is refused as [`LinkError::PinMismatch`]: a route nothing answers
    /// on is unreachable, whatever its pin.
    async fn open(
        &self,
        route: &HubRoute,
        pinned: Option<Fingerprint>,
        exporter: Option<[u8; KEY_BYTES]>,
        hub_sees: Option<[u8; KEY_BYTES]>,
    ) -> Result<Box<dyn HubLink>, LinkError> {
        self.tap
            .routes
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(route.clone());
        let at = |host: &String, port: &u16| *host == route.host && *port == route.port;
        let up = !self.tap.down.load(Ordering::SeqCst);
        let silent = self
            .silent
            .as_ref()
            .is_some_and(|(host, port)| at(host, port));
        let answering = match &self.other {
            Some((host, port, other)) if at(host, port) => Some(other.clone()),
            _ => self
                .hub
                .clone()
                .filter(|_| silent || self.only.as_ref().is_none_or(|(host, port)| at(host, port))),
        };
        let Some(hub) = answering.filter(|_| up) else {
            return Err(LinkError::Unreachable {
                detail: "nothing answers on this route".to_owned(),
            });
        };
        if let (Some(pin), Some(presented)) = (pinned, self.presented())
            && pin != presented
        {
            return Err(LinkError::PinMismatch);
        }
        let hub_sees = hub_sees.filter(|_| self.hub_binds);
        // Over the hub's own TLS it sees the machine's address, here
        // loopback's; behind a proxy, only that it was proxied.
        let from = self.from.unwrap_or(if hub_sees.is_some() {
            IntakeFrom::Client(Client::of(std::net::Ipv4Addr::LOCALHOST.into()))
        } else {
            IntakeFrom::Proxied
        });
        let session = hub.session(hub_sees, from).await.ok();
        let held = Arc::new(Held {
            connection: NEXT_CONNECTION.fetch_add(1, Ordering::SeqCst),
            hub: hub.clone(),
            live: Mutex::new(None),
            closed: AtomicBool::new(false),
            heard: Mutex::new(self.tap.heard_now()),
        });
        self.tap
            .links
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(held.clone());
        Ok(Box::new(LoopLink {
            hub,
            exporter,
            tap: self.tap.clone(),
            session,
            inbox: VecDeque::new(),
            held,
            reason: None,
            queue: None,
            silent,
            frames_sent: 0,
            answers_read: 0,
            pages: pages::LinkPages::default(),
        }))
    }

    /// The certificate key the hub presents now, when it was set.
    fn presented(&self) -> Option<Fingerprint> {
        *self
            .tap
            .tls_key
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
}

#[async_trait]
impl HubConnector for LoopbackHubConnector {
    async fn connect(&self, route: &HubRoute) -> Result<Box<dyn HubLink>, LinkError> {
        let pinned = match route.session {
            RouteSession::Pinned(pin) => Some(pin),
            RouteSession::Plain | RouteSession::Ca => None,
        };
        let exporter = pinned.map(|_| LOOPBACK_EXPORTER);
        self.open(route, pinned, exporter, exporter).await
    }

    async fn connect_any_key(
        &self,
        route: &HubRoute,
    ) -> Result<(Box<dyn HubLink>, Fingerprint), LinkError> {
        let RouteSession::Pinned(pin) = route.session else {
            return Err(LinkError::TlsRefused {
                detail: "only a pinned route takes any key".to_owned(),
            });
        };
        self.tap
            .any_key_routes
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(route.clone());
        let hub_sees = if self.tap.relaying.load(Ordering::SeqCst) {
            LOOPBACK_EXPORTER
        } else {
            ANY_KEY_EXPORTER
        };
        let link = self
            .open(route, None, Some(ANY_KEY_EXPORTER), Some(hub_sees))
            .await?;
        Ok((link, self.presented().unwrap_or(pin)))
    }
}

struct LoopLink {
    hub: Arc<HubPairing>,
    exporter: Option<[u8; KEY_BYTES]>,
    tap: Arc<Tap>,
    /// `None` once the hub couldn't open one.
    session: Option<HubSession>,
    /// What the hub sent that the agent hasn't read, in the order sent.
    inbox: VecDeque<String>,
    /// The link as the hub holds it: its `closed` is the hub's side.
    held: Arc<Held>,
    reason: Option<String>,
    /// The hub's commands to the agent once the link went live.
    queue: Option<CommandQueue>,
    /// Whether the far end took the connection and never answers: a read
    /// waits for as long as it is polled.
    silent: bool,
    /// How many frames the agent sent on this link.
    frames_sent: usize,
    /// How many of the hub's answers the agent read on this link.
    answers_read: usize,
    /// This link's side of the faults around a report in pages.
    pages: pages::LinkPages,
}

impl LoopLink {
    /// The hub closes the link, `reason` its close reason.
    async fn closed_by_hub(&mut self, reason: Option<&str>) {
        self.reason = reason.map(str::to_owned);
        self.held.ended().await;
    }

    fn closed(&self) -> bool {
        self.held.closed.load(Ordering::SeqCst)
    }

    /// `answer` as it reaches the agent: a refusal with a signature the hub
    /// didn't make, while the connector forges them.
    fn delivered(&self, answer: HubFrame) -> String {
        match answer {
            HubFrame::Refused { code, holder, .. } if self.tap.forging.load(Ordering::SeqCst) => {
                HubFrame::Refused {
                    code,
                    holder,
                    signature: "A".repeat(86),
                }
                .to_text()
            }
            answer => answer.to_text(),
        }
    }
}

/// The machine letting go of the link, as it does once it stops syncing:
/// the hub's transport sees it close and tells the hub, as it does of a
/// link it closed itself, unless the machine went quiet
/// ([`LoopbackHubConnector::go_quiet`]). The hub hears it before the drop
/// returns.
///
/// The `block_on` can't deadlock with the in-memory fakes. It blocks the
/// dropping thread, and on a current-thread runtime every other task with
/// it, so it would hang only if `went_away` waited on one of them: on the
/// hub's `telling` lock while another task held it across a suspension,
/// or on a future another task wakes. Neither happens. Everything that
/// takes `telling` (`went_live`, `went_away`, a removal, the offline
/// alerts) awaits only the registry and the event bus while holding it,
/// which in the tests that build this fake are in-memory ones whose
/// futures finish on their first poll; so no task ever suspends holding
/// the lock, and `went_away` itself finishes in one poll. A registry whose
/// writes wait on I/O would break this.
impl Drop for LoopLink {
    fn drop(&mut self) {
        if self.tap.quiet.load(Ordering::SeqCst) {
            return;
        }
        if let Some(agent) = self.held.close() {
            futures::executor::block_on(self.held.hub.went_away(agent, self.held.connection));
        }
    }
}

#[async_trait]
impl HubLink for LoopLink {
    fn exporter(&self) -> Option<[u8; KEY_BYTES]> {
        self.exporter
    }

    async fn send(&mut self, frame: &AgentFrame) -> Result<(), LinkError> {
        // As the TLS adapter's: a write on a closed connection carries no
        // reason; only a read hears the hub's close.
        if self.closed() {
            return Err(LinkError::Closed { reason: None });
        }
        let text = frame.to_text();
        self.tap
            .sent
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(text.clone());
        *self
            .held
            .heard
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = self.tap.heard_now();
        self.frames_sent = self.frames_sent.saturating_add(1);
        let misread = self.tap.misread_from.load(Ordering::SeqCst);
        if misread != 0 && self.frames_sent >= misread {
            let reason = match self.session.as_mut() {
                Some(session) => Some(self.hub.unreadable(session, &text).await),
                None => None,
            };
            self.closed_by_hub(reason.as_ref().map(CloseReason::as_str))
                .await;
            return Ok(());
        }
        let live = self
            .held
            .live
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_some();
        if live && self.tap.commands_ahead.load(Ordering::SeqCst) {
            self.deliver_commands().await;
        }
        if self.tap.failing_beats.load(Ordering::SeqCst)
            && matches!(frame, AgentFrame::Signed { kind, .. } if kind == "Heartbeat")
        {
            self.closed_by_hub(None).await;
            return Ok(());
        }
        if matches!(frame, AgentFrame::Signed { kind, .. } if kind == "Progress")
            && self
                .tap
                .losing_progresses
                .try_update(Ordering::SeqCst, Ordering::SeqCst, |left| {
                    left.checked_sub(1)
                })
                .is_ok()
        {
            self.closed_by_hub(None).await;
            return Ok(());
        }
        let Some(session) = self.session.as_mut() else {
            self.closed_by_hub(None).await;
            return Ok(());
        };
        let read = match AgentFrame::from_text(&text) {
            Ok(read) if text.len() <= MAX_FRAME_BYTES => read,
            _ => {
                self.closed_by_hub(None).await;
                return Ok(());
            }
        };
        if matches!(&read, AgentFrame::Signed { kind, .. } if kind == "Hello") {
            self.tap.hello_let_go().await;
            // Links cut while it was held: it never reaches the hub. The
            // field is read, not `closed()`, as `session` borrows the link.
            if self.held.closed.load(Ordering::SeqCst) {
                return Err(LinkError::Closed { reason: None });
            }
        }
        // A connection goes live at its first message after the `Welcome`
        // that the hub takes, as the hub's transport has it.
        let syncing = session.syncing_agent();
        let accepts = session.accepts();
        let ends = self.pages.sent(&self.tap.pages, &read);
        let step = self.hub.step(session, &read).await;
        let taken = matches!(
            step,
            HubStep::Reply(_) | HubStep::Replies(_) | HubStep::Wait
        );
        let went_live = syncing.filter(|_| {
            let mut live = self
                .held
                .live
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            let first = taken && live.is_none();
            if first {
                *live = syncing;
            }
            first
        });
        if let Some(agent) = went_live {
            let held = self.held.clone();
            let close = Box::new(move || held.closed.store(true, Ordering::SeqCst));
            self.queue = Some(
                self.hub
                    .went_live_taking(agent, self.held.connection, close, accepts)
                    .await,
            );
        }
        if ends {
            self.closed_by_hub(None).await;
            return Ok(());
        }
        let pages = &mut self.pages;
        let (tap, hub, exporter) = (&self.tap.pages, &self.hub, self.exporter);
        let tapped = match step {
            HubStep::Reply(answer) => pages
                .answered_all(tap, hub, exporter, vec![answer])
                .await
                .map(|mut kept| kept.pop().map_or(HubStep::Wait, HubStep::Reply)),
            HubStep::Replies(answers) => pages
                .answered_all(tap, hub, exporter, answers)
                .await
                .map(HubStep::Replies),
            HubStep::Last(answer) => pages
                .answered_all(tap, hub, exporter, vec![answer])
                .await
                .map(|mut kept| kept.pop().map_or(HubStep::Wait, HubStep::Last)),
            step => Ok(step),
        };
        let step = match tapped {
            Ok(step) => step,
            Err(kept) => {
                for answer in kept {
                    let delivered = self.delivered(answer);
                    self.inbox.push_back(delivered);
                }
                self.closed_by_hub(None).await;
                return Ok(());
            }
        };
        match step {
            HubStep::Reply(answer) => {
                let lost = matches!(&answer, HubFrame::Signed { kind, .. } if kind == "Ack")
                    && self
                        .tap
                        .losing_acks
                        .try_update(Ordering::SeqCst, Ordering::SeqCst, |left| {
                            left.checked_sub(1)
                        })
                        .is_ok();
                if lost {
                    self.closed_by_hub(None).await;
                } else {
                    let delivered = self.delivered(answer);
                    self.inbox.push_back(delivered);
                }
            }
            HubStep::Replies(answers) => {
                for answer in answers {
                    let delivered = self.delivered(answer);
                    self.inbox.push_back(delivered);
                }
            }
            HubStep::Wait => {}
            HubStep::Last(answer) => {
                let delivered = self.delivered(answer);
                self.inbox.push_back(delivered);
                self.closed_by_hub(None).await;
            }
            HubStep::Close(reason) => self.closed_by_hub(Some(reason.as_str())).await,
            HubStep::Unreadable => {
                let reason = self.hub.unreadable(session, &text).await;
                self.closed_by_hub(Some(reason.as_str())).await;
            }
            HubStep::Fail(_) => self.closed_by_hub(None).await,
        }
        Ok(())
    }

    async fn receive(&mut self) -> Result<HubFrame, LinkError> {
        if self.silent {
            return std::future::pending().await;
        }
        self.tap.answers_let_go().await;
        if self.inbox.is_empty() {
            self.deliver_commands().await;
        }
        match self.inbox.pop_front() {
            Some(text) if text.len() <= MAX_FRAME_BYTES => {
                self.answers_read = self.answers_read.saturating_add(1);
                let garbled = self.tap.garbled_from.load(Ordering::SeqCst);
                if garbled != 0 && self.answers_read >= garbled {
                    return if self.tap.garbled_field.load(Ordering::SeqCst) {
                        // A signature that isn't one's 64 bytes.
                        Ok(HubFrame::Signed {
                            kind: "Welcome".to_owned(),
                            seq: 1,
                            expires_at: 0,
                            payload: String::new(),
                            signature: "A".to_owned(),
                        })
                    } else {
                        Err(LinkError::Unreadable)
                    };
                }
                HubFrame::from_text(&text).map_err(|_| LinkError::Unreadable)
            }
            Some(_) => Err(LinkError::Unreadable),
            None => Err(LinkError::Closed {
                reason: self.reason.clone(),
            }),
        }
    }

    /// The agent's close reaches the hub's session with its reason, as the
    /// hub's transport hands it on, unless the hub closed the link first.
    async fn close(&mut self, reason: &str) -> Result<(), LinkError> {
        if self.closed() {
            return Err(LinkError::Closed { reason: None });
        }
        self.tap
            .closes
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(reason.to_owned());
        if let Some(session) = self.session.as_mut() {
            self.hub.machine_closed(session, reason).await;
        }
        self.held.ended().await;
        Ok(())
    }

    /// The next frame the agent hasn't read, or a command the hub sends;
    /// with neither, it waits on an open link for as long as it is polled,
    /// until the hub sends a command, as nothing else reaches a loopback
    /// link unasked.
    async fn listen(&mut self) -> Result<HubFrame, LinkError> {
        loop {
            if self.inbox.is_empty() {
                self.deliver_commands().await;
            }
            if !self.inbox.is_empty() || self.closed() {
                break;
            }
            // A command sent through the connector, or the hub's next, as
            // its transport waits for it.
            let sent = std::pin::pin!(self.tap.command_sent());
            let Some(queue) = self.queue.as_mut() else {
                sent.await;
                continue;
            };
            let next = match futures::future::select(sent, queue.next()).await {
                Either::Left(_) => continue,
                Either::Right((next, _)) => next,
            };
            match next {
                Some(OutgoingCommand { kind, payload }) => self
                    .tap
                    .commands
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push_back((kind, payload)),
                None => self.queue = None,
            }
        }
        self.receive().await
    }
}

impl LoopLink {
    /// Puts each command the hub sends next in the agent's inbox, signed
    /// for this link by the hub, or forged when the connector forges the
    /// next; none while the link is closed or before the hub syncs on it.
    async fn deliver_commands(&mut self) {
        if self.closed() {
            return;
        }
        let mut queued: Vec<_> = self
            .tap
            .commands
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .drain(..)
            .collect();
        if let Some(queue) = self.queue.as_mut() {
            while let Ok(OutgoingCommand { kind, payload }) = queue.try_recv() {
                // As the hub's transport drains its queue: a read no one
                // waits for any longer is passed over.
                if self.hub.still_asked(&kind, &payload) {
                    queued.push((kind, payload));
                }
            }
        }
        let Some(session) = self.session.as_mut() else {
            return;
        };
        for (kind, payload) in queued {
            let Some(frame) = self.hub.command_frame(session, kind, payload).await else {
                continue;
            };
            let frame = match frame {
                HubFrame::Signed {
                    kind,
                    seq,
                    expires_at,
                    payload,
                    ..
                } if self.tap.forging_command.swap(false, Ordering::SeqCst) => HubFrame::Signed {
                    kind,
                    seq,
                    expires_at,
                    payload,
                    signature: "A".repeat(86),
                },
                frame => frame,
            };
            self.inbox.push_back(frame.to_text());
        }
    }
}

mod pages;

#[cfg(test)]
mod tests {
    use api::sync::AgentFrame;
    use domain::Timestamp;
    use domain::fleet::RouteSession;

    use super::*;
    use crate::fakes::{
        FakeClock, FakeSigning, InMemoryAgentRegistry, InMemoryIdentity, SeededRandom,
    };

    fn start() -> Timestamp {
        Timestamp::from_second(1_800_000_000).unwrap()
    }

    fn hub(clock: Arc<FakeClock>) -> Arc<HubPairing> {
        Arc::new(HubPairing::new(
            Arc::new(InMemoryAgentRegistry::new()),
            Arc::new(InMemoryIdentity::default()),
            Arc::new(FakeSigning),
            Arc::new(SeededRandom::new(7)),
            clock,
            "0.0.0-test".to_owned(),
        ))
    }

    fn route() -> HubRoute {
        HubRoute {
            host: "hub.example".to_owned(),
            port: 9443,
            session: RouteSession::Plain,
        }
    }

    /// A `Connect` from agent 1 asking for no binding.
    fn connect() -> AgentFrame {
        AgentFrame::Connect {
            reads: None,
            machine_id: "00000000-0000-0000-0000-000000000001".to_owned(),
            machine_nonce: "A".repeat(43),
            binding_kind: 0,
            machine_version: None,
        }
    }

    /// The hub closes a link once it sent nothing for [`SILENCE_LIMIT`] by
    /// the hub's clock, counted from its last frame, not from its opening.
    #[tokio::test]
    async fn a_link_is_closed_once_silent_for_the_limit_since_its_last_frame() {
        let clock = Arc::new(FakeClock::new(start()));
        let connector = LoopbackHubConnector::to(hub(clock.clone())).watching(clock.clone());
        let mut link = connector.connect(&route()).await.unwrap();
        clock.advance(SignedDuration::from_secs(10));
        assert_eq!(link.send(&connect()).await, Ok(()));
        clock.advance(SILENCE_LIMIT - SignedDuration::from_secs(1));
        connector.close_silent().await;
        assert_eq!(connector.open_links(), 1, "a second short of the limit");
        clock.advance(SignedDuration::from_secs(1));
        connector.close_silent().await;
        assert_eq!(connector.open_links(), 0);
    }

    /// A frame the agent sends over [`MAX_FRAME_BYTES`] ends the link
    /// unread: the hub gives no reason, as it would for a frame out of turn.
    #[tokio::test]
    async fn a_frame_sent_over_the_limit_ends_the_link_unread() {
        let connector = LoopbackHubConnector::to(hub(Arc::new(FakeClock::new(start()))));
        let mut link = connector.connect(&route()).await.unwrap();
        let long = AgentFrame::Pair {
            pairing_key: "A".repeat(43),
            machine_key: "A".repeat(43),
            counter: 0,
            hostname: "a".repeat(MAX_FRAME_BYTES),
            zone: None,
            pairing_signature: "A".repeat(86),
            machine_signature: "A".repeat(86),
        };
        assert_eq!(link.send(&long).await, Ok(()));
        assert_eq!(
            link.receive().await,
            Err(LinkError::Closed { reason: None })
        );
    }

    /// A frame the hub sends over [`MAX_FRAME_BYTES`] reaches the agent as
    /// unreadable.
    #[tokio::test]
    async fn a_frame_received_over_the_limit_is_unreadable() {
        let long = HubFrame::Signed {
            kind: "Welcome".to_owned(),
            seq: 1,
            expires_at: 1,
            payload: "A".repeat(MAX_FRAME_BYTES),
            signature: "A".repeat(86),
        };
        let hub = hub(Arc::new(FakeClock::new(start())));
        let mut link = LoopLink {
            hub: hub.clone(),
            exporter: None,
            tap: Arc::default(),
            session: None,
            inbox: VecDeque::from([long.to_text()]),
            held: Arc::new(Held {
                connection: 0,
                hub,
                live: Mutex::new(None),
                closed: AtomicBool::new(false),
                heard: Mutex::new(SignedDuration::ZERO),
            }),
            reason: None,
            queue: None,
            silent: false,
            frames_sent: 0,
            answers_read: 0,
            pages: pages::LinkPages::default(),
        };
        assert_eq!(link.receive().await, Err(LinkError::Unreadable));
    }

    /// Counts the times it was woken.
    #[derive(Default)]
    struct Woken(AtomicUsize);

    impl std::task::Wake for Woken {
        fn wake(self: Arc<Self>) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    /// A `Hello` from agent 1, whose signature the hub never gets to check.
    fn hello() -> AgentFrame {
        AgentFrame::Signed {
            kind: "Hello".to_owned(),
            seq: 1,
            payload: "A".repeat(40),
            signature: "A".repeat(86),
        }
    }

    /// A `Hello` held on its way while the links are cut never reaches the
    /// hub once let go: its send finds the link closed.
    #[tokio::test]
    async fn a_hello_held_while_the_links_are_cut_finds_its_link_closed() {
        let connector = LoopbackHubConnector::to(hub(Arc::new(FakeClock::new(start()))));
        let mut link = connector.connect(&route()).await.unwrap();
        connector.hold_hellos();
        let hello = hello();
        let mut context = std::task::Context::from_waker(Waker::noop());
        let mut send = std::pin::pin!(link.send(&hello));
        assert!(send.as_mut().poll(&mut context).is_pending(), "held");
        connector.cut_links();
        connector.release_hellos();
        assert_eq!(
            send.as_mut().poll(&mut context),
            Poll::Ready(Err(LinkError::Closed { reason: None }))
        );
    }

    /// A send held on its way, and a test waiting for a `Hello` to be held,
    /// are each woken once there is something to see: a task that is never
    /// woken would wait forever.
    #[tokio::test]
    async fn a_held_hello_wakes_whoever_waits_on_it() {
        let connector = LoopbackHubConnector::to(hub(Arc::new(FakeClock::new(start()))));
        let mut link = connector.connect(&route()).await.unwrap();
        connector.hold_hellos();
        let watcher = Arc::new(Woken::default());
        let watching = Waker::from(Arc::clone(&watcher));
        let mut held = std::pin::pin!(connector.hello_held());
        assert!(
            held.as_mut()
                .poll(&mut std::task::Context::from_waker(&watching))
                .is_pending(),
            "nothing held yet"
        );
        let sender = Arc::new(Woken::default());
        let sending = Waker::from(Arc::clone(&sender));
        let hello = hello();
        let mut send = std::pin::pin!(link.send(&hello));
        assert!(
            send.as_mut()
                .poll(&mut std::task::Context::from_waker(&sending))
                .is_pending(),
            "held"
        );
        assert!(watcher.0.load(Ordering::SeqCst) > 0, "the watcher is woken");
        connector.release_hellos();
        assert!(sender.0.load(Ordering::SeqCst) > 0, "the send is woken");
    }

    /// Once its `Hello`s are held again, the connector waits for a `Hello`
    /// held from then on, not one held before.
    #[tokio::test]
    async fn a_hello_held_before_counts_for_no_later_hold() {
        let connector = LoopbackHubConnector::to(hub(Arc::new(FakeClock::new(start()))));
        let mut link = connector.connect(&route()).await.unwrap();
        connector.hold_hellos();
        let hello = hello();
        let mut context = std::task::Context::from_waker(Waker::noop());
        {
            let mut send = std::pin::pin!(link.send(&hello));
            assert!(send.as_mut().poll(&mut context).is_pending(), "held");
            assert!(
                std::pin::pin!(connector.hello_held())
                    .poll(&mut context)
                    .is_ready()
            );
            connector.release_hellos();
            assert!(send.as_mut().poll(&mut context).is_ready());
        }
        connector.hold_hellos();
        assert!(
            std::pin::pin!(connector.hello_held())
                .poll(&mut context)
                .is_pending(),
            "no Hello held since"
        );
    }

    /// A read waits while the hub's answers are held, whatever already
    /// came, and is woken to take its answer once they are let go.
    #[tokio::test]
    async fn a_read_waits_while_answers_are_held_and_is_woken_once_let_go() {
        let connector = LoopbackHubConnector::to(hub(Arc::new(FakeClock::new(start()))));
        let mut link = connector.connect(&route()).await.unwrap();
        assert_eq!(link.send(&connect()).await, Ok(()));
        connector.hold_answers();
        let woken = Arc::new(Woken::default());
        let waker = Waker::from(woken.clone());
        let mut context = std::task::Context::from_waker(&waker);
        let mut read = std::pin::pin!(link.receive());
        assert!(read.as_mut().poll(&mut context).is_pending());
        assert_eq!(woken.0.load(Ordering::SeqCst), 0);
        connector.let_answers_go();
        assert_eq!(woken.0.load(Ordering::SeqCst), 1, "the held read is woken");
        assert!(matches!(
            read.as_mut().poll(&mut context),
            Poll::Ready(Ok(_))
        ));
    }
}
