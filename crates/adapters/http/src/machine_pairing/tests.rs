use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;

use app::access::Access;
use app::fakes::{
    FakeClock, FakeSigning, InMemoryAdminPassword, InMemoryAgentRegistry, InMemoryApiTokenStore,
    InMemoryIdentity, InMemoryLeaseCache, InMemorySessionStore, LoopbackHubConnector, SeededRandom,
};
use app::pairing::{AgentPairing, HubPairing, PairFromPage, PairWithHub, PairingAs, PairingState};
use app::ports::AgentRegistry as _;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::header::{HOST, SET_COOKIE};
use axum::http::{Method, StatusCode};
use domain::fleet::{AgentStatus, Fingerprint, HubAddress, PairingToken, TokenTls};
use domain::{AgentId, Timestamp, Uuid};
use http_body_util::BodyExt;
use tower::ServiceExt;

use super::*;
use crate::request_checks::tests::{NoUi, test_state};
use crate::{RequestChecks, SignIn, router};

const PASSWORD: &str = "demo-admin-pass";
const LOOPBACK: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);
const REMOTE: IpAddr = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 10));
const HUB_ADDRESS: &str = "https://hub.example:9443";

fn clock() -> Arc<FakeClock> {
    Arc::new(FakeClock::new(
        Timestamp::from_second(1_800_000_000).unwrap(),
    ))
}

fn hub(seed: u64) -> (Arc<HubPairing>, Arc<InMemoryAgentRegistry>) {
    let registry = Arc::new(InMemoryAgentRegistry::new());
    let hub = HubPairing::new(
        Arc::clone(&registry) as _,
        Arc::new(InMemoryIdentity::default()),
        Arc::new(FakeSigning),
        Arc::new(SeededRandom::new(seed)),
        clock(),
        "0.5.0-hub".to_owned(),
    );
    (Arc::new(hub), registry)
}

/// A machine's daemon that may pair from its page, with sign-in on when
/// `access` is given, and the hub its tokens name, in this process.
struct Daemon {
    hub: Arc<HubPairing>,
    registry: Arc<InMemoryAgentRegistry>,
    connector: Arc<LoopbackHubConnector>,
    pairing: Arc<PairingState>,
    access: Option<Arc<Access>>,
}

impl Daemon {
    fn machine(sign_in: bool) -> Self {
        let access = sign_in.then(|| {
            Arc::new(Access::new(
                Arc::new(InMemoryAdminPassword::with(PASSWORD)),
                Arc::new(SeededRandom::new(7)),
                clock(),
                Arc::new(InMemoryApiTokenStore::new()),
                Arc::new(InMemorySessionStore::new()),
            ))
        });
        let (hub, registry) = hub(5);
        let connector = Arc::new(LoopbackHubConnector::to(Arc::clone(&hub)));
        let identity = Arc::new(InMemoryIdentity::default());
        let agent = AgentPairing::new(
            Arc::clone(&identity) as _,
            Arc::new(FakeSigning),
            Arc::new(SeededRandom::new(9_000)),
            Arc::new(InMemoryLeaseCache::default()),
            clock(),
        );
        let page = PairFromPage::new(
            PairWithHub::new(agent, Arc::clone(&connector) as _),
            PairingAs {
                agent_id: Box::new(|| Ok(AgentId::from_uuid(Uuid::from_u128(1)))),
                hostname: Box::new(|| "laptop".to_owned()),
                zone: None,
            },
            Arc::new(|| {}),
        );
        let page = match &access {
            Some(access) => page.with_access(Arc::clone(access)),
            None => page,
        };
        Self {
            hub,
            registry,
            connector,
            pairing: Arc::new(PairingState::new(identity).with_page(Arc::new(page))),
            access,
        }
    }

    /// A daemon whose page can't pair, as one serving as a hub.
    fn cant_pair() -> Self {
        Self {
            pairing: Arc::new(PairingState::new(Arc::new(InMemoryIdentity::default()))),
            ..Self::machine(false)
        }
    }

    async fn send(&self, request: Request) -> Response {
        let mut state = test_state();
        if let Some(access) = &self.access {
            state.sign_in = SignIn::On(Arc::clone(access));
        }
        state.pairing = Arc::clone(&self.pairing);
        router(
            Arc::new(NoUi),
            RequestChecks::new(["hub.example".to_owned()]),
            state,
        )
        .oneshot(request)
        .await
        .unwrap()
    }

    /// A token for the daemon's hub, as its terminal would print it.
    async fn token(&self) -> PairingToken {
        token_of(&self.hub).await
    }

    /// A session's `Cookie` header and its CSRF token.
    async fn signed_in(&self) -> [(&'static str, String); 2] {
        let body = serde_json::json!({ "password": PASSWORD }).to_string();
        let response = self
            .send(build(Method::POST, "/api/v1/session", LOOPBACK, &[], &body))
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

    fn sent_nothing(&self) -> bool {
        self.connector.routes().is_empty()
    }
}

async fn token_of(hub: &HubPairing) -> PairingToken {
    let keys = hub.keys().await.unwrap();
    hub.make_token(
        &keys,
        HubAddress::parse(HUB_ADDRESS).unwrap(),
        TokenTls::Ca,
        None,
    )
    .await
    .unwrap()
}

fn fingerprint_of(token: &PairingToken) -> String {
    Fingerprint::of_key(token.hub_key()).to_string()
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
        .header(HOST, "127.0.0.1:9898")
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

fn read(peer: IpAddr, token: &str) -> Request {
    let body = serde_json::json!({ "token": token }).to_string();
    build(Method::POST, api::PAIRING_TOKEN_PATH, peer, &[], &body)
}

fn pair_with(
    peer: IpAddr,
    headers: &[(&str, String)],
    token: &PairingToken,
    confirmation: &str,
) -> Request {
    let body = serde_json::json!({
        "token": token.to_text().expose(),
        "confirmation": confirmation,
    })
    .to_string();
    build(Method::POST, api::PAIRING_PATH, peer, headers, &body)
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

/// A pasted token is read, not used: the page shows the hub it names, by
/// address, key fingerprint and certificate, and nothing reaches the hub.
#[tokio::test]
async fn a_pasted_token_shows_its_hub_before_anything_is_sent() {
    let daemon = Daemon::machine(false);
    let token = daemon.token().await;
    let response = daemon.send(read(LOOPBACK, token.to_text().expose())).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        json(response).await,
        serde_json::json!({
            "address": HUB_ADDRESS,
            "fingerprint": fingerprint_of(&token),
            "certificate": "ca",
        })
    );
    assert!(daemon.sent_nothing());
}

/// What isn't a whole token is refused as one, as the terminal refuses it.
#[tokio::test]
async fn a_pasted_text_that_isnt_a_token_is_refused() {
    let daemon = Daemon::machine(false);
    assert_eq!(
        refusal(daemon.send(read(LOOPBACK, "lbpt1-not-a-token")).await).await,
        (StatusCode::BAD_REQUEST, "token-malformed".to_owned())
    );
}

/// On loopback with sign-in off, the hub key's fingerprint the review
/// showed confirms the pairing: the machine answers its own key in full
/// and waits for approval, and its pairing state names the hub.
#[tokio::test]
async fn on_loopback_the_hubs_fingerprint_pairs_the_machine() {
    let daemon = Daemon::machine(false);
    let token = daemon.token().await;
    let response = daemon
        .send(pair_with(LOOPBACK, &[], &token, &fingerprint_of(&token)))
        .await;
    assert_eq!(response.status(), StatusCode::CREATED);
    let paired = json(response).await;
    let agents = daemon.registry.agents().await.unwrap();
    assert_eq!(agents.len(), 1);
    assert!(matches!(agents[0].status, AgentStatus::Pending { .. }));
    assert_eq!(
        paired,
        serde_json::json!({
            "approved": false,
            "fingerprint": Fingerprint::of_key(&agents[0].key).to_string(),
            "hub": {
                "address": HUB_ADDRESS,
                "fingerprint": fingerprint_of(&token),
                "certificate": "ca",
            },
        })
    );
    let state = daemon
        .send(build(Method::GET, api::PAIRING_PATH, LOOPBACK, &[], ""))
        .await;
    assert_eq!(json(state).await["paired"], true);
}

/// A confirmation that isn't the hub key's fingerprint pairs nothing.
#[tokio::test]
async fn a_wrong_confirmation_is_refused_and_sends_nothing() {
    let daemon = Daemon::machine(false);
    let token = daemon.token().await;
    assert_eq!(
        refusal(
            daemon
                .send(pair_with(LOOPBACK, &[], &token, "AAAA-BBBB-CCCC-DDDD-EEEE"))
                .await
        )
        .await,
        (StatusCode::FORBIDDEN, "step-up-failed".to_owned())
    );
    assert!(daemon.sent_nothing());
}

/// Beyond loopback with sign-in off, by peer or by `Host`, nothing pairs.
#[tokio::test]
async fn beyond_loopback_with_sign_in_off_nothing_pairs() {
    let daemon = Daemon::machine(false);
    let token = daemon.token().await;
    let fingerprint = fingerprint_of(&token);
    let remote_peer = pair_with(REMOTE, &[], &token, &fingerprint);
    let mut remote_host = pair_with(LOOPBACK, &[], &token, &fingerprint);
    remote_host
        .headers_mut()
        .insert(HOST, "hub.example:9898".parse().unwrap());
    for request in [remote_peer, remote_host] {
        assert_eq!(
            refusal(daemon.send(request).await).await,
            (StatusCode::FORBIDDEN, "pairing-needs-sign-in".to_owned())
        );
    }
    assert!(daemon.sent_nothing());
}

/// With sign-in on, a session's admin password pairs, from beyond
/// loopback too.
#[tokio::test]
async fn with_sign_in_on_the_admin_password_pairs() {
    let daemon = Daemon::machine(true);
    let session = daemon.signed_in().await;
    let token = daemon.token().await;
    let response = daemon
        .send(pair_with(REMOTE, &session, &token, PASSWORD))
        .await;
    assert_eq!(response.status(), StatusCode::CREATED);
    assert_eq!(daemon.registry.agents().await.unwrap().len(), 1);
}

/// A machine paired with one hub reads another's token as refused, naming
/// both keys, before the person confirms anything.
#[tokio::test]
async fn a_token_for_another_hub_names_both() {
    let daemon = Daemon::machine(false);
    let token = daemon.token().await;
    let response = daemon
        .send(pair_with(LOOPBACK, &[], &token, &fingerprint_of(&token)))
        .await;
    assert_eq!(response.status(), StatusCode::CREATED);
    let (other, _) = hub(6);
    let other_token = token_of(&other).await;
    let response = daemon
        .send(read(LOOPBACK, other_token.to_text().expose()))
        .await;
    assert_eq!(response.status(), StatusCode::CONFLICT);
    let body = json(response).await;
    assert_eq!(body["code"], "pinned-to-another-hub");
    assert_eq!(body["args"]["pinned"]["value"], fingerprint_of(&token));
    assert_eq!(body["args"]["token"]["value"], fingerprint_of(&other_token));
}

/// A daemon whose page can't pair answers both routes as unknown.
#[tokio::test]
async fn a_daemon_that_cant_pair_from_its_page_answers_its_routes_as_unknown() {
    let daemon = Daemon::cant_pair();
    let token = daemon.token().await;
    for request in [
        read(LOOPBACK, token.to_text().expose()),
        pair_with(LOOPBACK, &[], &token, &fingerprint_of(&token)),
    ] {
        assert_eq!(
            refusal(daemon.send(request).await).await,
            (StatusCode::NOT_FOUND, "route-unknown".to_owned())
        );
    }
}
