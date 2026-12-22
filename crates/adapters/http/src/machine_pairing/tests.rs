use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use app::access::Access;
use app::fakes::{
    FakeClock, FakeSigning, InMemoryAdminPassword, InMemoryAgentRegistry, InMemoryApiTokenStore,
    InMemoryIdentity, InMemoryLeaseCache, InMemorySessionStore, LoopbackHubConnector, SeededRandom,
};
use app::pairing::{AgentPairing, HubPairing, PairFromPage, PairWithHub, PairingAs, PairingState};
use app::ports::{AdminPassword, AdminPasswordError, AgentRegistry as _, Identity as _};
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::header::{HOST, SET_COOKIE};
use axum::http::{Method, StatusCode};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use domain::access::{Password, PasswordFingerprint};
use domain::fleet::{
    AgentStatus, Fingerprint, HubAddress, KeyFile, PairingToken, TOKEN_PREFIX, TokenTls,
};
use domain::{AgentId, Timestamp, Uuid};
use http_body_util::BodyExt;
use sha2::{Digest as _, Sha256};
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
    identity: Arc<InMemoryIdentity>,
    pairing: Arc<PairingState>,
    access: Option<Arc<Access>>,
    /// What the machine's sync tells the page of its hub.
    heard: Arc<app::pairing::HeardFromHub>,
    /// The marks of the prunes on the machine that are deleting.
    deletions: Arc<app::fakes::InMemoryDeletionGuard>,
}

/// The machine named "laptop", with a machine ID.
fn laptop() -> PairingAs {
    named(
        || "laptop".to_owned(),
        || Ok(AgentId::from_uuid(Uuid::from_u128(1))),
    )
}

fn named(hostname: fn() -> String, agent_id: fn() -> Result<AgentId, String>) -> PairingAs {
    PairingAs {
        agent_id: Box::new(agent_id),
        hostname: Box::new(move || app::pairing::own_name(None, hostname)),
        zone: None,
        config: None,
    }
}

impl Daemon {
    fn machine(sign_in: bool) -> Self {
        Self::of(
            sign_in.then(|| Arc::new(InMemoryAdminPassword::with(PASSWORD)) as _),
            Arc::new(InMemoryIdentity::default()),
            laptop(),
        )
    }

    /// A machine whose config offers consent to hub commands by default, so
    /// the person's answer has to differ from it (#2221).
    fn machine_with_config() -> Self {
        let mut machine = laptop();
        machine.config = Some(Arc::new(app::fakes::InMemoryConfigStore::new()));
        Self::of(None, Arc::new(InMemoryIdentity::default()), machine)
    }

    /// A machine's daemon with sign-in on when `password` is given, its key
    /// files in `identity`, pairing as `machine`.
    fn of(
        password: Option<Arc<dyn AdminPassword>>,
        identity: Arc<InMemoryIdentity>,
        machine: PairingAs,
    ) -> Self {
        let access = password.map(|password| {
            Arc::new(Access::new(
                password,
                Arc::new(SeededRandom::new(7)),
                clock(),
                Arc::new(InMemoryApiTokenStore::new()),
                Arc::new(InMemorySessionStore::new()),
            ))
        });
        let (hub, registry) = hub(5);
        let connector = Arc::new(LoopbackHubConnector::to(Arc::clone(&hub)));
        let deletions = Arc::new(app::fakes::InMemoryDeletionGuard::default());
        let agent = AgentPairing::new(
            Arc::clone(&identity) as _,
            Arc::new(FakeSigning),
            Arc::new(SeededRandom::new(9_000)),
            Arc::new(InMemoryLeaseCache::default()),
            Arc::new(app::fakes::InMemoryOutbox::new(
                domain::fleet::OutboxEpoch::from_uuid(domain::Uuid::nil()),
            )),
            clock(),
            Arc::new(app::fakes::InMemoryDriveFlush::default()),
        )
        .with_deletion_guard(Arc::clone(&deletions) as _);
        let heard = Arc::new(app::pairing::HeardFromHub::default());
        let page = PairFromPage::new(
            PairWithHub::new(agent, Arc::clone(&connector) as _),
            machine,
            Arc::new(|| {}),
        )
        .hearing(Arc::clone(&heard));
        let page = match &access {
            Some(access) => page.with_access(Arc::clone(access)),
            None => page,
        };
        Self {
            hub,
            registry,
            connector,
            pairing: Arc::new(
                PairingState::new(Arc::clone(&identity) as _).with_page(Arc::new(page)),
            ),
            identity,
            access,
            heard,
            deletions,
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
    token_at(hub, HUB_ADDRESS).await
}

async fn token_at(hub: &HubPairing, address: &str) -> PairingToken {
    let keys = hub.keys().await.unwrap();
    hub.make_token(
        &keys,
        HubAddress::parse(address).unwrap(),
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
    consent: bool,
) -> Request {
    let body = serde_json::json!({
        "token": token.to_text().expose(),
        "confirmation": confirmation,
        "consent": consent,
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
            "hub": {
                "address": HUB_ADDRESS,
                "fingerprint": fingerprint_of(&token),
                "certificate": "ca",
            },
            "consent-default": true,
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
        .send(pair_with(
            LOOPBACK,
            &[],
            &token,
            &fingerprint_of(&token),
            true,
        ))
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

/// The person's answer to the pairing question is written to the pin, and
/// pairing again with a token from the same hub updates it to the new answer
/// (decision 259; #2221).
#[tokio::test]
async fn the_persons_answer_to_the_consent_question_writes_and_updates_the_pin() {
    let daemon = Daemon::machine_with_config();
    for consent in [false, true, false] {
        let token = daemon.token().await;
        let response = daemon
            .send(pair_with(
                LOOPBACK,
                &[],
                &token,
                &fingerprint_of(&token),
                consent,
            ))
            .await;
        assert_eq!(response.status(), StatusCode::CREATED, "{consent}");
        assert_eq!(
            daemon
                .identity
                .pin()
                .await
                .unwrap()
                .is_some_and(|pin| pin.consents_to_commands()),
            consent,
            "consent {consent}"
        );
    }
}

/// A confirmation that isn't the hub key's fingerprint pairs nothing.
#[tokio::test]
async fn a_wrong_confirmation_is_refused_and_sends_nothing() {
    let daemon = Daemon::machine(false);
    let token = daemon.token().await;
    assert_eq!(
        refusal(
            daemon
                .send(pair_with(
                    LOOPBACK,
                    &[],
                    &token,
                    "AAAA-BBBB-CCCC-DDDD-EEEE",
                    true
                ))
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
    let remote_peer = pair_with(REMOTE, &[], &token, &fingerprint, true);
    let mut remote_host = pair_with(LOOPBACK, &[], &token, &fingerprint, true);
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
        .send(pair_with(REMOTE, &session, &token, PASSWORD, true))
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
        .send(pair_with(
            LOOPBACK,
            &[],
            &token,
            &fingerprint_of(&token),
            true,
        ))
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
        pair_with(LOOPBACK, &[], &token, &fingerprint_of(&token), true),
    ] {
        assert_eq!(
            refusal(daemon.send(request).await).await,
            (StatusCode::NOT_FOUND, "route-unknown".to_owned())
        );
    }
}

/// The admin password [`PASSWORD`] until it is broken; then it can't be
/// checked, as a damaged hash file can't, in the platform's words, which
/// name a file of the data folder.
#[derive(Default)]
struct Breakable {
    broken: AtomicBool,
}

#[async_trait::async_trait]
impl AdminPassword for Breakable {
    async fn verify(&self, attempt: &Password) -> Result<bool, AdminPasswordError> {
        if self.broken.load(Ordering::SeqCst) {
            return Err(AdminPasswordError::Unreadable(
                "/data/admin-password is damaged".to_owned(),
            ));
        }
        Ok(attempt.expose() == PASSWORD)
    }

    async fn set(&self, _: &Password) -> Result<(), AdminPasswordError> {
        Ok(())
    }

    fn fingerprint(&self) -> Result<PasswordFingerprint, AdminPasswordError> {
        Ok(PasswordFingerprint::new(1))
    }
}

/// Waits, yielding to the daemon's tasks, until `holds`.
async fn until(holds: impl Fn() -> bool) {
    while !holds() {
        tokio::task::yield_now().await;
    }
}

/// A pairing goes on to its end when the browser that asked for it goes
/// away midway, as on a reload: the hub has the token by then, so the
/// machine pins it all the same, and the page reads the pairing it made.
#[tokio::test]
async fn a_pairing_the_browser_abandons_midway_still_pairs() {
    let daemon = Daemon::machine(false);
    let token = daemon.token().await;
    daemon.connector.hold_answers();
    // Asked until the hub hears from the machine, then given up.
    tokio::select! {
        response = daemon.send(pair_with(LOOPBACK, &[], &token, &fingerprint_of(&token), true)) => {
            panic!("answered {} while the hub's answers were held", response.status());
        }
        () = until(|| !daemon.sent_nothing()) => {}
    }
    daemon.connector.let_answers_go();
    let paired = tokio::time::timeout(Duration::from_secs(5), async {
        while !daemon.pairing.read().await.unwrap().paired {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await;
    assert!(paired.is_ok(), "the pairing ended with the request");
    assert_eq!(daemon.registry.agents().await.unwrap().len(), 1);
}

/// A failure of this machine's own, as another pairing holding its key
/// files, answers 503 `unknown`: no gateway failed, and its detail is for
/// the daemon's log, not whoever asked.
#[tokio::test]
async fn a_failure_of_the_machines_own_answers_503_with_no_detail() {
    let daemon = Daemon::machine(false);
    let token = daemon.token().await;
    let _held = daemon.identity.begin_attempt().await.unwrap();
    let response = daemon
        .send(pair_with(
            LOOPBACK,
            &[],
            &token,
            &fingerprint_of(&token),
            true,
        ))
        .await;
    assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    let body = json(response).await;
    assert_eq!(body["code"], "unknown", "{body}");
    assert!(body["detail"].is_null(), "{body}");
}

/// A machine ID that can't be read answers 503 `unknown`, its words kept
/// for the log.
#[tokio::test]
async fn a_machine_id_that_cant_be_read_answers_503() {
    let daemon = Daemon::of(
        None,
        Arc::new(InMemoryIdentity::default()),
        named(
            || "laptop".to_owned(),
            || Err("/data/machine-id: disk full".to_owned()),
        ),
    );
    let token = daemon.token().await;
    let response = daemon
        .send(pair_with(
            LOOPBACK,
            &[],
            &token,
            &fingerprint_of(&token),
            true,
        ))
        .await;
    assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    let body = json(response).await;
    assert_eq!(body["code"], "unknown", "{body}");
    assert!(body["detail"].is_null(), "{body}");
    assert!(daemon.sent_nothing());
}

/// A computer name no hub takes is refused 409, naming it.
#[tokio::test]
async fn a_computer_name_no_hub_takes_is_refused_naming_it() {
    let daemon = Daemon::of(
        None,
        Arc::new(InMemoryIdentity::default()),
        named(String::new, || Ok(AgentId::from_uuid(Uuid::from_u128(1)))),
    );
    let token = daemon.token().await;
    let response = daemon
        .send(pair_with(
            LOOPBACK,
            &[],
            &token,
            &fingerprint_of(&token),
            true,
        ))
        .await;
    assert_eq!(response.status(), StatusCode::CONFLICT);
    let body = json(response).await;
    assert_eq!(body["code"], "hostname-unusable", "{body}");
    assert_eq!(body["args"]["name"]["value"], "", "{body}");
    assert!(daemon.sent_nothing());
}

/// A key file others can read is refused 503, naming the file and its
/// mode in octal, as the terminal says it.
#[tokio::test]
async fn a_key_file_others_can_read_is_named_with_its_mode() {
    let daemon = Daemon::of(
        None,
        Arc::new(InMemoryIdentity::unreadable(
            app::ports::IdentityError::Exposed {
                file: KeyFile::AgentKey,
                mode: 0o644,
            },
        )),
        laptop(),
    );
    let token = daemon.token().await;
    let response = daemon
        .send(pair_with(
            LOOPBACK,
            &[],
            &token,
            &fingerprint_of(&token),
            true,
        ))
        .await;
    assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    let body = json(response).await;
    assert_eq!(body["code"], "key-file-exposed", "{body}");
    assert_eq!(body["args"]["mode"]["value"], "0644", "{body}");
    assert_eq!(body["args"]["file"]["value"], "machine-key", "{body}");
}

/// A token at a plain address off this computer is refused 400 when read,
/// and nothing is sent.
#[tokio::test]
async fn a_token_at_a_plain_address_off_this_computer_is_refused_400() {
    let daemon = Daemon::machine(false);
    let token = token_at(&daemon.hub, "http://192.0.2.7:9898").await;
    assert_eq!(
        refusal(daemon.send(read(LOOPBACK, token.to_text().expose())).await).await,
        (StatusCode::BAD_REQUEST, "plain-address".to_owned())
    );
    assert!(daemon.sent_nothing());
}

/// A token of a later version than this build reads is refused 400 as
/// one, on both routes.
#[tokio::test]
async fn a_token_of_a_later_version_is_refused_as_unsupported() {
    let daemon = Daemon::machine(false);
    let mut bytes = vec![2];
    let sum = Sha256::digest(&bytes);
    bytes.extend_from_slice(sum.get(..4).unwrap());
    let later = format!("{TOKEN_PREFIX}{}", URL_SAFE_NO_PAD.encode(bytes));
    let body =
        serde_json::json!({ "token": later, "confirmation": "x", "consent": true }).to_string();
    for request in [
        read(LOOPBACK, &later),
        build(Method::POST, api::PAIRING_PATH, LOOPBACK, &[], &body),
    ] {
        assert_eq!(
            refusal(daemon.send(request).await).await,
            (StatusCode::BAD_REQUEST, "token-unsupported".to_owned())
        );
    }
}

/// A pairing without the person's consent answer is refused 400, never taken
/// as a silent yes or as the configured default (decision 259; #2221).
#[tokio::test]
async fn a_pairing_without_a_consent_answer_is_refused() {
    let daemon = Daemon::machine(false);
    let token = daemon.token().await;
    let body = serde_json::json!({
        "token": token.to_text().expose(),
        "confirmation": fingerprint_of(&token),
    })
    .to_string();
    assert_eq!(
        refusal(
            daemon
                .send(build(Method::POST, api::PAIRING_PATH, LOOPBACK, &[], &body))
                .await
        )
        .await,
        (StatusCode::BAD_REQUEST, "invalid-body".to_owned())
    );
    assert!(daemon.sent_nothing());
}

/// A body that isn't the route's is refused 400 as one, on both routes.
#[tokio::test]
async fn a_body_that_isnt_the_routes_is_refused() {
    let daemon = Daemon::machine(false);
    for path in [api::PAIRING_TOKEN_PATH, api::PAIRING_PATH] {
        for body in ["not json", r#"{"token": "x", "extra": 1}"#] {
            assert_eq!(
                refusal(
                    daemon
                        .send(build(Method::POST, path, LOOPBACK, &[], body))
                        .await
                )
                .await,
                (StatusCode::BAD_REQUEST, "invalid-body".to_owned()),
                "{path} {body}"
            );
        }
    }
}

/// With sign-in on, neither route answers a request without a session.
#[tokio::test]
async fn with_sign_in_on_a_request_without_a_session_is_refused_401() {
    let daemon = Daemon::machine(true);
    let token = daemon.token().await;
    for request in [
        read(LOOPBACK, token.to_text().expose()),
        pair_with(LOOPBACK, &[], &token, PASSWORD, true),
    ] {
        assert_eq!(
            daemon.send(request).await.status(),
            StatusCode::UNAUTHORIZED
        );
    }
    assert!(daemon.sent_nothing());
}

/// Wrong admin passwords from one address make it wait, as at sign-in:
/// 429 with the seconds to wait, and nothing is sent.
#[tokio::test]
async fn wrong_passwords_make_the_address_wait() {
    let daemon = Daemon::machine(true);
    let session = daemon.signed_in().await;
    let token = daemon.token().await;
    let mut last = (StatusCode::OK, String::new());
    for _ in 0..10 {
        last = refusal(
            daemon
                .send(pair_with(
                    REMOTE,
                    &session,
                    &token,
                    "not-the-password",
                    true,
                ))
                .await,
        )
        .await;
        if last.0 != StatusCode::FORBIDDEN {
            break;
        }
    }
    assert_eq!(
        last,
        (StatusCode::TOO_MANY_REQUESTS, "sign-in-wait".to_owned())
    );
    assert!(daemon.sent_nothing());
}

/// An admin password that can't be checked answers 503
/// `sign-in-unavailable`, its words kept for the log.
#[tokio::test]
async fn an_admin_password_that_cant_be_checked_answers_503() {
    let password = Arc::new(Breakable::default());
    let daemon = Daemon::of(
        Some(Arc::clone(&password) as _),
        Arc::new(InMemoryIdentity::default()),
        laptop(),
    );
    let session = daemon.signed_in().await;
    password.broken.store(true, Ordering::SeqCst);
    let token = daemon.token().await;
    let response = daemon
        .send(pair_with(LOOPBACK, &session, &token, PASSWORD, true))
        .await;
    assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    let body = json(response).await;
    assert_eq!(body["code"], "sign-in-unavailable", "{body}");
    assert!(!body.to_string().contains("/data"), "{body}");
    assert!(daemon.sent_nothing());
}

fn standing(peer: IpAddr, headers: &[(&str, String)]) -> Request {
    build(Method::GET, api::MACHINE_PAIRING_PATH, peer, headers, "")
}

/// The machine's page reads how its pairing stands: nothing before it
/// paired; then the hub it pins and what that hub said of it, so a reload
/// shows the pairing (#1665).
#[tokio::test]
async fn the_page_reads_how_the_machines_pairing_stands() {
    let daemon = Daemon::machine(false);
    let before = daemon.send(standing(LOOPBACK, &[])).await;
    assert_eq!(before.status(), StatusCode::OK);
    assert_eq!(json(before).await, serde_json::json!({}));
    let token = daemon.token().await;
    let paired = daemon
        .send(pair_with(
            LOOPBACK,
            &[],
            &token,
            &fingerprint_of(&token),
            true,
        ))
        .await;
    assert_eq!(paired.status(), StatusCode::CREATED);
    let after = daemon.send(standing(LOOPBACK, &[])).await;
    assert_eq!(after.status(), StatusCode::OK);
    let agents = daemon.registry.agents().await.unwrap();
    assert_eq!(
        json(after).await,
        serde_json::json!({
            "hub": {
                "address": HUB_ADDRESS,
                "fingerprint": fingerprint_of(&token),
                "certificate": "ca",
            },
            "heard": {
                "approved": false,
                "fingerprint": Fingerprint::of_key(&agents[0].key).to_string(),
            },
        })
    );
}

/// The page reads the two hubs of a forked recovery the machine keeps, by
/// their key fingerprints and numbers, with when it first saw them
/// (decision 212).
#[tokio::test]
async fn the_page_reads_the_two_hubs_of_a_forked_recovery() {
    let daemon = Daemon::machine(false);
    let key = |byte| domain::fleet::PublicKey::from_bytes([byte; 32]).unwrap();
    let mut pin = domain::fleet::HubPin::new(
        key(7),
        TokenTls::Ca,
        key(9),
        HubAddress::parse(HUB_ADDRESS).unwrap(),
    );
    pin.recovery_number = 3;
    let signature = || domain::fleet::Signature::from_bytes([0; 64]).unwrap();
    pin.keep_fork(
        domain::fleet::Recovery {
            number: 8,
            made_at: domain::fleet::EpochSeconds::from_seconds(1_800_000_000),
            old_recovery_key: key(2),
            new_recovery_key: key(4),
            new_hub_key: key(5),
            handover_signature: signature(),
            rotation_signature: signature(),
        },
        Timestamp::from_second(1_800_000_000).unwrap(),
    )
    .unwrap();
    daemon.identity.write_pin(&pin).await.unwrap();
    let read = daemon.send(standing(LOOPBACK, &[])).await;
    assert_eq!(read.status(), StatusCode::OK);
    assert_eq!(
        json(read).await["fork"],
        serde_json::json!({
            "hub": Fingerprint::of_key(&key(7)).to_string(),
            "number": 3,
            "other": Fingerprint::of_key(&key(5)).to_string(),
            "other-number": 8,
            "seen-at": "2027-01-15T08:00:00Z",
            "follows-neither": false,
        })
    );
}

/// A daemon whose page can't pair answers the read as an unknown path; and
/// with sign-in on, only a session reads it.
#[tokio::test]
async fn the_machines_pairing_is_read_only_where_and_by_whom_the_page_pairs() {
    assert_eq!(
        refusal(Daemon::cant_pair().send(standing(LOOPBACK, &[])).await).await,
        (StatusCode::NOT_FOUND, "route-unknown".to_owned())
    );
    let daemon = Daemon::machine(true);
    assert_eq!(
        daemon.send(standing(LOOPBACK, &[])).await.status(),
        StatusCode::UNAUTHORIZED
    );
    let session = daemon.signed_in().await;
    assert_eq!(
        daemon.send(standing(LOOPBACK, &session)).await.status(),
        StatusCode::OK
    );
}

/// The page reads the pinned hub refusing this machine's build: the older
/// side as `hub-version-mismatch` names it, the hub's build only when it
/// named one, this machine's, and since when (#2031).
#[tokio::test]
async fn the_page_reads_the_pinned_hub_refusing_the_machines_build() {
    use app::pairing::{BuildMismatch, HubBuild};
    use domain::fleet::MachineVersion;

    let daemon = Daemon::machine(false);
    let key = domain::fleet::PublicKey::from_bytes([7; 32]).unwrap();
    daemon
        .identity
        .write_pin(&domain::fleet::HubPin::new(
            key,
            TokenTls::Ca,
            domain::fleet::PublicKey::from_bytes([9; 32]).unwrap(),
            HubAddress::parse(HUB_ADDRESS).unwrap(),
        ))
        .await
        .unwrap();
    let version = |text| MachineVersion::parse(text).unwrap();
    for (hub, refused) in [
        (
            HubBuild::Unnamed,
            serde_json::json!({
                "older": "unnamed-hub",
                "machine": "0.6.0",
                "since": "2027-01-15T08:00:00Z",
            }),
        ),
        (
            HubBuild::Named(version("0.6.0+other")),
            serde_json::json!({
                "older": "another-build",
                "hub": "0.6.0+other",
                "machine": "0.6.0",
                "since": "2027-01-15T08:00:00Z",
            }),
        ),
    ] {
        daemon.heard.refused(
            &BuildMismatch {
                hub_key: key,
                hub,
                machine: version("0.6.0"),
            },
            Timestamp::from_second(1_800_000_000).unwrap(),
        );
        let read = daemon.send(standing(LOOPBACK, &[])).await;
        assert_eq!(read.status(), StatusCode::OK);
        assert_eq!(json(read).await["refused"], refused);
    }
}

/// A pairing refused while a prune of the machine deletes is the machine's
/// own conflict, not a failure at the hub: nothing was sent (#2214).
#[tokio::test]
async fn a_pairing_while_a_prune_deletes_is_a_conflict_naming_the_prune() {
    use app::ports::DeletionGuard as _;

    let daemon = Daemon::machine(false);
    let operation = domain::OperationId::from_uuid(Uuid::from_u128(0xcc));
    // Its worker holds its deletion hold while it may delete.
    daemon.deletions.hold(operation);
    daemon
        .deletions
        .begin_deletion(&domain::fleet::DeletionMarker {
            operation,
            repository: domain::RepositoryAlias::parse("demo").unwrap(),
            since: domain::Timestamp::UNIX_EPOCH,
        })
        .await
        .unwrap()
        .unwrap();
    let token = daemon.token().await;
    let response = daemon
        .send(pair_with(
            LOOPBACK,
            &[],
            &token,
            &fingerprint_of(&token),
            true,
        ))
        .await;
    assert_eq!(response.status(), StatusCode::CONFLICT);
    let body = json(response).await;
    assert_eq!(body["code"], "pair-maintenance-deleting");
    assert!(daemon.registry.agents().await.unwrap().is_empty());
}

/// A pairing refused while another of the machine is under way is the
/// machine's own conflict too: nothing was sent (#2215).
#[tokio::test]
async fn a_pairing_while_another_is_under_way_is_a_conflict() {
    use app::ports::{Clock as _, DeletionGuard as _};

    let daemon = Daemon::machine(false);
    daemon
        .deletions
        .begin_pairing(&domain::fleet::PairingAttempt {
            holder: domain::fleet::PairingAttemptId::from_uuid(Uuid::from_u128(0xa77e)),
            renewed: clock().now(),
        })
        .await
        .unwrap()
        .unwrap();
    let token = daemon.token().await;
    let response = daemon
        .send(pair_with(
            LOOPBACK,
            &[],
            &token,
            &fingerprint_of(&token),
            true,
        ))
        .await;
    assert_eq!(response.status(), StatusCode::CONFLICT);
    let body = json(response).await;
    assert_eq!(body["code"], "pair-underway");
    assert!(daemon.registry.agents().await.unwrap().is_empty());
}

/// A pairing stopped after its request reached the hub is the machine's
/// own conflict, 409, and one stopped as its database couldn't be read
/// is 503, as `pair-maintenance-unreadable` is (#2215).
#[test]
fn a_pairing_stopped_after_its_request_is_the_machines_own_refusal() {
    for (code, status) in [
        (
            api::ErrorCode::PairStoppedAfterSending,
            StatusCode::CONFLICT,
        ),
        (
            api::ErrorCode::PairStoppedUnreadable,
            StatusCode::SERVICE_UNAVAILABLE,
        ),
    ] {
        let response =
            super::unpaired_refusal(app::pairing::Unpaired::Refused(app::pairing::Refusal {
                code,
                args: Vec::new(),
                detail: None,
            }));
        assert_eq!(response.status(), status, "{code:?}");
    }
}
