mod agents_page;
mod approval;
mod approvals;
mod commands;
mod reads;
mod recovery_kit;
mod recovery_mode;
mod tokens;

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;

use app::access::Access;
use app::fakes::{
    FakeClock, FakeSigning, InMemoryAdminPassword, InMemoryAgentRegistry, InMemoryApiTokenStore,
    InMemoryIdentity, InMemoryOwnershipRegistry, InMemoryReportInbox, InMemorySessionStore,
    SeededRandom,
};
use app::ownership::RepositoryOwners;
use app::pairing::{CommandQueue, HubPairing, ReadAskRefused};
use app::ports::{AgentRegistry as _, KitViews as _, OutboxEntry, ReportInbox as _, Signing as _};
use axum::body::Body;
use axum::http::header::{HOST, SET_COOKIE};
use axum::http::{Method, StatusCode};
use domain::access::api_token::{ApiTokenLabel, TokenPermissions};
use domain::access::permissions::{Permission, Permissions};
use domain::fleet::{
    Accepts, AgentRecord, AgentReport, AgentStatus, EpochSeconds, Fingerprint, Happening, Hostname,
    HubOwnAddress, LastRun, LastRunOutcome, MachineFingerprint, MachineVersion, OutboxEpoch,
    PlansReport, ReportSeq, ReportedPlan, SeedFile, SigningSeed, WireName,
};
use domain::{AgentId, OperationId, Timestamp, Uuid};
use http_body_util::BodyExt;
use tower::ServiceExt;

use super::*;
use crate::request_checks::tests::{NoUi, test_state};
use crate::{RequestChecks, SignIn, SyncHub, router};

const PASSWORD: &str = "demo-admin-pass";
const LOOPBACK: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);
const REMOTE: IpAddr = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 10));
const ADDRESS: &str = "https://hub.example:9443";
/// The certificate of the hub's built-in TLS, when a test's hub serves it.
const CERTIFICATE: Fingerprint = Fingerprint::from_digest([0x3c; 32]);
/// The `Host` a page at the hub's own address sends: its port, 8080, and a
/// name its certificate carries.
const OWN_HOST: &str = "127.0.0.1:8080";

/// The host names the test's hub admits: its own name and a proxy's.
const ALLOWED_HOSTS: [&str; 2] = ["hub.example", "ladder.example"];

/// The address of the hub's built-in TLS, when a test's hub serves it: it
/// listens on 8080, and its certificate carries loopback's names and every
/// allowed host, as `certificate_names` makes them.
fn own_address() -> HubOwnAddress {
    HubOwnAddress::new(
        8080,
        ["127.0.0.1", "::1", "localhost"]
            .into_iter()
            .chain(ALLOWED_HOSTS)
            .map(str::to_owned)
            .collect(),
    )
}

fn clock() -> Arc<FakeClock> {
    Arc::new(FakeClock::new(
        Timestamp::from_second(1_800_000_000).unwrap(),
    ))
}

/// A daemon serving as a hub, with sign-in on when `access` is given, and
/// its built-in TLS with `certificate` when that is given.
struct Daemon {
    pairing: Option<Arc<HubPairing>>,
    registry: Arc<InMemoryAgentRegistry>,
    access: Option<Arc<Access>>,
    certificate: Option<Fingerprint>,
    inbox: Arc<InMemoryReportInbox>,
    /// The registry of maintenance owners the hub decides leases in.
    owners: Arc<InMemoryOwnershipRegistry>,
    /// The hub's clock.
    clock: Arc<FakeClock>,
    /// The hub's key files.
    identity: Arc<InMemoryIdentity>,
    /// Where the hub records each view of its Recovery Kit.
    kit_views: Arc<app::fakes::InMemoryKitViews>,
    /// What the hub tells its browsers.
    told: Arc<app::event_bus::BroadcastEventBus>,
}

impl Daemon {
    fn hub(sign_in: bool) -> Self {
        Self::hub_on(sign_in, false)
    }

    /// A hub that started on another machine than the one its data folder
    /// records when `elsewhere` (decision 137).
    fn hub_on(sign_in: bool, elsewhere: bool) -> Self {
        Self::hub_with(sign_in, elsewhere, None)
    }

    /// A hub held by `hold`, its recovery hold (decision 185).
    fn hub_held(hold: Arc<app::recovery_hold::CountedHold>) -> Self {
        Self::hub_with(false, false, Some(hold))
    }

    fn hub_with(
        sign_in: bool,
        elsewhere: bool,
        hold: Option<Arc<app::recovery_hold::CountedHold>>,
    ) -> Self {
        let access = sign_in.then(|| {
            Arc::new(Access::new(
                Arc::new(InMemoryAdminPassword::with(PASSWORD)),
                Arc::new(SeededRandom::new(7)),
                clock(),
                Arc::new(InMemoryApiTokenStore::new()),
                Arc::new(InMemorySessionStore::new()),
            ))
        });
        let registry = Arc::new(InMemoryAgentRegistry::new());
        let hub_clock = clock();
        let identity = Arc::new(InMemoryIdentity::default());
        // The recovery seed is kept at the hub's time, as its file's would be.
        identity.keeps_at(app::ports::Clock::now(&*hub_clock));
        let pairing = HubPairing::new(
            Arc::clone(&registry) as _,
            Arc::clone(&identity) as _,
            Arc::new(FakeSigning),
            Arc::new(SeededRandom::new(5)),
            hub_clock.clone(),
            "0.5.0-hub".to_owned(),
        );
        let inbox = Arc::new(InMemoryReportInbox::default());
        let kit_views = Arc::new(app::fakes::InMemoryKitViews::default());
        let told = Arc::new(app::event_bus::BroadcastEventBus::new());
        let pairing = pairing
            .with_inbox(Arc::clone(&inbox) as _)
            .with_kit_views(Arc::clone(&kit_views) as _)
            .with_events(Arc::clone(&told) as _);
        let owners = Arc::new(InMemoryOwnershipRegistry::new());
        let held = RepositoryOwners::new(
            Arc::clone(&registry) as _,
            Arc::clone(&owners) as _,
            clock(),
            Arc::new(app::fakes::InMemoryDriveFlush::default()),
        )
        .on_another_machine(elsewhere);
        let held = match hold {
            Some(hold) => held.with_hold(hold),
            None => held,
        };
        let pairing = pairing.with_owners(Arc::new(held));
        let pairing = match &access {
            Some(access) => pairing.with_access(Arc::clone(access)),
            None => pairing,
        };
        Self {
            pairing: Some(Arc::new(pairing)),
            registry,
            access,
            certificate: None,
            inbox,
            owners,
            clock: hub_clock,
            identity,
            kit_views,
            told,
        }
    }

    /// A hub with sign-in off serving its built-in TLS.
    fn hub_on_tls() -> Self {
        Self {
            certificate: Some(CERTIFICATE),
            ..Self::hub(false)
        }
    }

    fn not_a_hub() -> Self {
        Self {
            pairing: None,
            registry: Arc::new(InMemoryAgentRegistry::new()),
            access: None,
            certificate: None,
            inbox: Arc::new(InMemoryReportInbox::default()),
            owners: Arc::new(InMemoryOwnershipRegistry::new()),
            clock: clock(),
            identity: Arc::default(),
            kit_views: Arc::default(),
            told: Arc::new(app::event_bus::BroadcastEventBus::new()),
        }
    }

    async fn send(&self, request: Request) -> Response {
        let mut state = test_state();
        if let Some(access) = &self.access {
            state.sign_in = SignIn::On(Arc::clone(access));
        }
        if let Some(pairing) = &self.pairing {
            state.sync = SyncHub::serving(Arc::clone(pairing));
        }
        if let Some(certificate) = self.certificate {
            state.sync = state.sync.with_certificate(certificate, own_address());
        }
        router(
            Arc::new(NoUi),
            RequestChecks::new(ALLOWED_HOSTS.map(str::to_owned)),
            state,
        )
        .oneshot(request)
        .await
        .unwrap()
    }

    /// The hub key's fingerprint, which confirms with sign-in off.
    async fn fingerprint(&self) -> String {
        let key = self.pairing.as_ref().unwrap().hub_key().await.unwrap();
        Fingerprint::of_key(&key).to_string()
    }

    /// The hub key's key ID, which confirmed with sign-in off before the
    /// fingerprint did (#1344): the first 8 hex digits of its SHA-256.
    async fn former_key_id(&self) -> String {
        let key = self.pairing.as_ref().unwrap().hub_key().await.unwrap();
        let digest = Fingerprint::of_key(&key).full_hex();
        digest.get(..8).unwrap().to_uppercase()
    }

    /// A session's `Cookie` header and its CSRF token.
    async fn signed_in(&self) -> [(&'static str, String); 2] {
        self.signed_in_with(&[]).await
    }

    /// A session's `Cookie` header and its CSRF token, signed in with
    /// `headers` on the sign-in's request.
    async fn signed_in_with(&self, headers: &[(&str, String)]) -> [(&'static str, String); 2] {
        let body = serde_json::json!({ "password": PASSWORD }).to_string();
        let response = self
            .send(build(
                Method::POST,
                "/api/v1/session",
                LOOPBACK,
                headers,
                &body,
            ))
            .await;
        assert_eq!(response.status(), StatusCode::OK);
        let cookie = response.headers()[SET_COOKIE].to_str().unwrap().to_owned();
        let pair = cookie.split(';').next().unwrap().to_owned();
        let body = json(response).await;
        [
            ("cookie", pair),
            (
                "x-csrf-token",
                body["csrf-token"].as_str().unwrap().to_owned(),
            ),
        ]
    }
}

fn build(
    method: Method,
    path: &str,
    peer: IpAddr,
    headers: &[(&str, String)],
    body: &str,
) -> Request {
    let mut builder = Request::builder()
        .method(method)
        .uri(path)
        .header(HOST, "127.0.0.1:8080")
        .header("content-type", "application/json");
    for (name, value) in headers {
        builder = builder.header(*name, value);
    }
    let mut request = builder.body(Body::from(body.to_owned())).unwrap();
    request
        .extensions_mut()
        .insert(ConnectInfo(crate::PeerAddr(SocketAddr::new(peer, 50_000))));
    request
}

/// `request` as it comes over the hub's built-in TLS.
fn over_tls(mut request: Request) -> Request {
    request.extensions_mut().insert(crate::BuiltInTls {
        exporter: Some([9; 32]),
    });
    request
}

fn ask(confirmation: &str) -> String {
    serde_json::json!({ "address": ADDRESS, "confirmation": confirmation }).to_string()
}

fn make(peer: IpAddr, headers: &[(&str, String)], body: &str) -> Request {
    build(Method::POST, api::PAIRING_TOKENS_PATH, peer, headers, body)
}

async fn json(response: Response) -> serde_json::Value {
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null)
}

async fn refusal(response: Response) -> (StatusCode, String) {
    let status = response.status();
    let body = json(response).await;
    (status, body["code"].as_str().unwrap_or_default().to_owned())
}

/// An agent the hub holds, `n` its agent ID's and key's seed, approved at
/// or pending since `at`.
fn agent(n: u8, hostname: &str, approved: bool, at: Timestamp) -> AgentRecord {
    AgentRecord {
        agent_id: AgentId::from_uuid(Uuid::from_bytes([n; 16])),
        key: FakeSigning
            .public_key(&SigningSeed::from_bytes([n; 32]))
            .unwrap(),
        hostname: Hostname::parse(hostname).unwrap(),
        status: if approved {
            AgentStatus::Approved { at }
        } else {
            AgentStatus::Pending { since: at }
        },
        counter: 1,
        last_seen: at,
        zone: None,
        version: None,
    }
}

fn approve(
    peer: IpAddr,
    headers: &[(&str, String)],
    waiting: &AgentRecord,
    confirmation: &str,
) -> Request {
    let body = serde_json::json!({ "key": waiting.key.to_hex(), "confirmation": confirmation });
    let path = api::machine_approval_path(&waiting.agent_id.as_uuid().to_string());
    build(Method::POST, &path, peer, headers, &body.to_string())
}

fn now() -> Timestamp {
    Timestamp::from_second(1_800_000_000).unwrap()
}

fn remove(peer: IpAddr, headers: &[(&str, String)], agent: &AgentRecord) -> Request {
    let body = serde_json::json!({ "key": agent.key.to_hex() });
    let path = api::machine_removal_path(&agent.agent_id.as_uuid().to_string());
    build(Method::POST, &path, peer, headers, &body.to_string())
}

/// The approved machine 1, live on the hub taking `accepts`: the queue of
/// the hub's commands to it.
async fn live(daemon: &Daemon, accepts: Option<Accepts>) -> (AgentRecord, CommandQueue) {
    let machine = agent(1, "macbook", true, now());
    daemon.registry.hold(machine.clone());
    let queue = daemon
        .pairing
        .as_ref()
        .unwrap()
        .went_live_taking(machine.agent_id, 1, Box::new(|| {}), accepts)
        .await;
    (machine, queue)
}

fn run(peer: IpAddr, headers: &[(&str, String)], machine: &AgentRecord, plan: &str) -> Request {
    let path = api::machine_runs_path(&machine.agent_id.as_uuid().to_string());
    let body = serde_json::json!({ "plan": plan }).to_string();
    build(Method::POST, &path, peer, headers, &body)
}

fn cancel(peer: IpAddr, headers: &[(&str, String)], machine: &AgentRecord) -> Request {
    let operation = Uuid::from_u128(0x0e).hyphenated().to_string();
    let path = api::machine_cancel_path(&machine.agent_id.as_uuid().to_string(), &operation);
    build(Method::POST, &path, peer, headers, "")
}

/// The backup the machine of [`answering_machine`] starts for any plan,
/// and cancels.
fn backup() -> OperationId {
    OperationId::from_uuid(Uuid::from_u128(0x0e))
}

/// The plan runner of [`answering_machine`]: a backup of any plan starts
/// as [`backup`], which it cancels.
struct Runs;

#[async_trait::async_trait]
impl app::hub_commands::HubRuns for Runs {
    async fn going(&self, _plan: &domain::PlanId) -> Option<OperationId> {
        None
    }

    async fn queue(
        &self,
        _plan: &domain::PlanId,
        _asked_by: Option<domain::access::SessionTag>,
    ) -> Result<OperationId, app::hub_commands::HubRunRefused> {
        Ok(backup())
    }

    async fn cancel(
        &self,
        operation: &OperationId,
    ) -> Result<(), app::hub_commands::HubCancelRefused> {
        if *operation == backup() {
            Ok(())
        } else {
            Err(app::hub_commands::HubCancelRefused::Unknown)
        }
    }
}

/// A machine paired with `daemon`'s hub and approved there, live on its
/// connection: its record, the connection, and its answers to the hub's
/// commands.
async fn answering_machine(
    daemon: &Daemon,
) -> (
    AgentRecord,
    app::pairing::AgentChannel,
    app::hub_commands::AnswerHubCommands,
) {
    use app::pairing::{AgentPairing, ConnectToHub, PairWithHub};

    let pairing = Arc::clone(daemon.pairing.as_ref().unwrap());
    let keys = pairing.keys().await.unwrap();
    let tls = domain::fleet::TokenTls::Pinned(Fingerprint::from_digest([7; 32]));
    let address = domain::fleet::HubAddress::parse(ADDRESS).unwrap();
    let token = pairing.make_token(&keys, address, tls, None).await.unwrap();
    let connector = Arc::new(app::fakes::LoopbackHubConnector::to(Arc::clone(&pairing)));
    let identity: Arc<dyn app::ports::Identity> = Arc::new(InMemoryIdentity::default());
    let agent = AgentId::from_uuid(Uuid::from_u128(1));
    let hostname = Hostname::parse("laptop").unwrap();
    let machine = AgentPairing::new(
        identity.clone(),
        Arc::new(FakeSigning),
        Arc::new(SeededRandom::new(9)),
        Arc::new(app::fakes::InMemoryLeaseCache::default()),
        Arc::new(app::fakes::InMemoryOutbox::new(
            domain::fleet::OutboxEpoch::from_uuid(domain::Uuid::nil()),
        )),
        Arc::new(app::fakes::FakeClock::new(
            domain::Timestamp::from_second(1_800_000_000).unwrap(),
        )),
        Arc::new(app::fakes::InMemoryDriveFlush::default()),
    );
    PairWithHub::new(machine, connector.clone())
        .pair_with_commands_consent(token, agent, hostname.clone(), None, true)
        .await
        .unwrap();
    let waiting = daemon.registry.agent(agent).await.unwrap().unwrap();
    pairing.approve(&waiting).await.unwrap().unwrap();
    let machine_clock = Arc::new(FakeClock::new(now()));
    let (_, mut channel) = ConnectToHub::new(
        Arc::clone(&identity),
        Arc::new(FakeSigning),
        Arc::new(SeededRandom::new(77)),
        machine_clock.clone(),
        connector,
        "0.6.0-agent".to_owned(),
        None,
    )
    .connect_accepting(agent, hostname, None, None, Some(Accepts::all()))
    .await
    .unwrap();
    // Its first message makes its connection live on the hub.
    channel
        .send_plans(&domain::fleet::PlansReport::of(Vec::new()))
        .await
        .unwrap();
    channel.receive_plans_ack().await.unwrap();
    let answers = app::hub_commands::AnswerHubCommands::new(
        identity,
        Arc::new(app::fakes::InMemoryCommandLedger::default()),
        Arc::new(Runs),
        machine_clock,
    );
    let record = daemon.registry.agent(agent).await.unwrap().unwrap();
    (record, channel, answers)
}
