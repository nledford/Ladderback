use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;

use app::access::Access;
use app::fakes::{
    FakeClock, FakeSigning, InMemoryAdminPassword, InMemoryAgentRegistry, InMemoryApiTokenStore,
    InMemoryIdentity, InMemoryOwnershipRegistry, InMemoryReportInbox, InMemorySessionStore,
    SeededRandom,
};
use app::ownership::RepositoryOwners;
use app::pairing::{CommandQueue, HubPairing};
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
}

impl Daemon {
    fn hub(sign_in: bool) -> Self {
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
        let pairing = pairing
            .with_inbox(Arc::clone(&inbox) as _)
            .with_kit_views(Arc::clone(&kit_views) as _);
        let owners = Arc::new(InMemoryOwnershipRegistry::new());
        let pairing = pairing.with_owners(Arc::new(RepositoryOwners::new(
            Arc::clone(&registry) as _,
            Arc::clone(&owners) as _,
            clock(),
            Arc::new(app::fakes::InMemoryDriveFlush::default()),
        )));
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

#[tokio::test]
async fn the_hub_answers_its_keys_fingerprint_in_full_and_no_other_id() {
    let daemon = Daemon::hub(false);
    let response = daemon
        .send(build(Method::GET, api::HUB_PATH, LOOPBACK, &[], ""))
        .await;
    assert_eq!(response.status(), StatusCode::OK);
    let key = daemon.pairing.as_ref().unwrap().hub_key().await.unwrap();
    let read = json(response).await;
    assert_eq!(
        read,
        serde_json::json!({
            "fingerprint": Fingerprint::of_key(&key).to_string(),
            "certificate": "ca",
        })
    );
}

/// A read of the hub's key by a page whose `Host` is `host`.
fn hub_read_at(host: &str) -> Request {
    let mut request = build(Method::GET, api::HUB_PATH, LOOPBACK, &[], "");
    request.headers_mut().insert(HOST, host.parse().unwrap());
    request
}

/// A read of the hub's key with no `Host`, the address in its request line
/// instead, `https://<authority>/…`.
fn hub_read_by_uri(authority: &str) -> Request {
    let uri = format!("https://{authority}{}", api::HUB_PATH);
    let mut request = build(Method::GET, &uri, LOOPBACK, &[], "");
    request.headers_mut().remove(HOST);
    request
}

/// The certificate `daemon` offers a page first for `request`, which it
/// answers with the certificate's fingerprint when it serves one.
async fn offered(daemon: &Daemon, request: Request) -> api::TokenCertificateDto {
    let response = daemon.send(request).await;
    assert_eq!(response.status(), StatusCode::OK);
    let hub: api::HubDto = serde_json::from_value(json(response).await).unwrap();
    assert_eq!(
        hub.own_certificate,
        daemon
            .certificate
            .map(|certificate| certificate.to_string())
    );
    hub.certificate
}

/// A page that came over the hub's built-in TLS at its own address, a name
/// its certificate carries and the port it listens on, is offered the
/// hub's own certificate first (decision 195). A proxy's name is in the
/// certificate too, as every allowed host is, so a proxy at the hub's own
/// port is offered it as well: decision 195's residual, which fails closed.
#[tokio::test]
async fn a_page_at_the_hubs_own_address_is_offered_its_certificate_first() {
    let daemon = Daemon::hub_on_tls();
    for host in [
        OWN_HOST,
        "[::1]:8080",
        "hub.example:8080",
        "ladder.example:8080",
    ] {
        assert_eq!(
            offered(&daemon, over_tls(hub_read_at(host))).await,
            api::TokenCertificateDto::Pinned,
            "{host}"
        );
    }
}

/// A request with no `Host` is matched by the address in its request line,
/// as the request checks read it.
#[tokio::test]
async fn a_request_without_a_host_is_matched_by_its_request_line() {
    let daemon = Daemon::hub_on_tls();
    for (authority, first) in [
        (OWN_HOST, api::TokenCertificateDto::Pinned),
        ("hub.example:443", api::TokenCertificateDto::Ca),
    ] {
        assert_eq!(
            offered(&daemon, over_tls(hub_read_by_uri(authority))).await,
            first,
            "{authority}"
        );
    }
}

/// A page that came through a proxy, even one re-encrypting to the hub's
/// built-in TLS, is offered a certificate authority's first: the proxy's
/// own name, or the hub's name on the proxy's port (decision 195).
#[tokio::test]
async fn a_page_at_a_proxys_address_is_offered_a_certificate_authoritys_first() {
    let daemon = Daemon::hub_on_tls();
    for host in ["ladder.example", "hub.example", "hub.example:443"] {
        assert_eq!(
            offered(&daemon, over_tls(hub_read_at(host))).await,
            api::TokenCertificateDto::Ca,
            "{host}"
        );
    }
}

/// A page that came in plain shows no certificate to pin, even at the
/// hub's own name and port.
#[tokio::test]
async fn a_plain_page_is_offered_a_certificate_authoritys_first() {
    let daemon = Daemon::hub_on_tls();
    assert_eq!(
        offered(&daemon, hub_read_at(OWN_HOST)).await,
        api::TokenCertificateDto::Ca
    );
}

/// A hub serving no certificate of its own has none to offer, even to a
/// page at its own address over TLS.
#[tokio::test]
async fn a_hub_without_its_own_certificate_offers_a_certificate_authoritys_first() {
    let daemon = Daemon::hub(false);
    assert_eq!(
        offered(&daemon, over_tls(hub_read_at(OWN_HOST))).await,
        api::TokenCertificateDto::Ca
    );
}

/// A pinned ask on a hub serving its built-in TLS makes a token that pins
/// that certificate, and says so; a certificate authority's ask, one that
/// trusts the system's.
#[tokio::test]
async fn a_token_pins_the_hubs_certificate_when_asked_to() {
    let daemon = Daemon::hub_on_tls();
    let fingerprint = daemon.fingerprint().await;
    for (kind, tls, said) in [
        (
            "pinned",
            domain::fleet::TokenTls::Pinned(CERTIFICATE),
            api::TokenCertificateDto::Pinned,
        ),
        (
            "ca",
            domain::fleet::TokenTls::Ca,
            api::TokenCertificateDto::Ca,
        ),
    ] {
        let body = serde_json::json!({
            "address": ADDRESS,
            "certificate": kind,
            "confirmation": fingerprint,
        })
        .to_string();
        let response = daemon.send(make(LOOPBACK, &[], &body)).await;
        assert_eq!(response.status(), StatusCode::CREATED, "{kind}");
        let made: api::PairingTokenDto = serde_json::from_value(json(response).await).unwrap();
        assert_eq!(made.certificate, Some(said));
        let token = domain::fleet::PairingToken::parse(&made.token).unwrap();
        assert_eq!(token.tls(), tls);
    }
}

/// A pinned certificate is served over TLS, so a pinned ask for a plain
/// `http://` address is refused as an address no machine could use.
#[tokio::test]
async fn a_pinned_ask_for_a_plain_address_is_refused() {
    let daemon = Daemon::hub_on_tls();
    let fingerprint = daemon.fingerprint().await;
    let body = serde_json::json!({
        "address": "http://127.0.0.1:9",
        "certificate": "pinned",
        "confirmation": fingerprint,
    })
    .to_string();
    let response = daemon.send(make(LOOPBACK, &[], &body)).await;
    assert_eq!(
        refusal(response).await,
        (StatusCode::BAD_REQUEST, "hub-address-invalid".to_owned())
    );
}

/// A plain `http://` address shows no certificate, so the token made for
/// it names none, even on a hub serving its built-in TLS (#1343).
#[tokio::test]
async fn a_token_for_a_plain_address_names_no_certificate() {
    let daemon = Daemon::hub_on_tls();
    let fingerprint = daemon.fingerprint().await;
    let body = serde_json::json!({
        "address": "http://127.0.0.1:9",
        "confirmation": fingerprint,
    })
    .to_string();
    let response = daemon.send(make(LOOPBACK, &[], &body)).await;
    assert_eq!(response.status(), StatusCode::CREATED);
    let made = json(response).await;
    assert_eq!(made.get("certificate"), None, "{made}");
    assert_eq!(made["address"], "http://127.0.0.1:9");
}

#[tokio::test]
async fn a_daemon_not_serving_as_a_hub_answers_its_routes_as_unknown() {
    let daemon = Daemon::not_a_hub();
    for (method, path) in [
        (Method::GET, api::HUB_PATH.to_owned()),
        (Method::GET, api::HUB_RECOVERY_PATH.to_owned()),
        (Method::POST, api::HUB_RECOVERY_CONFIRMATION_PATH.to_owned()),
        (Method::POST, api::HUB_RECOVERY_KIT_GROUP_PATH.to_owned()),
        (
            Method::POST,
            api::HUB_RECOVERY_KIT_CONFIRMATION_PATH.to_owned(),
        ),
        (Method::POST, api::PAIRING_TOKENS_PATH.to_owned()),
        (Method::GET, api::PAIRING_TOKENS_PATH.to_owned()),
        (
            Method::DELETE,
            format!("{}/0000000000000000", api::PAIRING_TOKENS_PATH),
        ),
    ] {
        let response = daemon
            .send(build(method.clone(), &path, LOOPBACK, &[], &ask("x")))
            .await;
        assert_eq!(
            refusal(response).await,
            (StatusCode::NOT_FOUND, "route-unknown".to_owned()),
            "{method} {path}"
        );
    }
}

#[tokio::test]
async fn on_loopback_the_fingerprint_makes_a_token_shown_once_and_canceled_once() {
    let daemon = Daemon::hub(false);
    let fingerprint = daemon.fingerprint().await.to_lowercase();
    let response = daemon.send(make(LOOPBACK, &[], &ask(&fingerprint))).await;
    assert_eq!(response.status(), StatusCode::CREATED);
    let made: api::PairingTokenDto = serde_json::from_value(json(response).await).unwrap();
    let key = daemon.pairing.as_ref().unwrap().hub_key().await.unwrap();
    assert_eq!(made.fingerprint, Fingerprint::of_key(&key).to_string());
    assert_eq!(made.address, ADDRESS);
    assert_eq!(made.seconds_left, 15 * 60);
    assert_eq!(made.expires_at, "2027-01-15T08:15:00Z");
    let token = domain::fleet::PairingToken::parse(&made.token).expect("the token reads");
    assert_eq!(token.hub_key(), &key);
    // No certificate of the hub's own is served yet, so none is pinned: the
    // token trusts a certificate authority's (decision 121, "The hub's
    // dialog").
    assert_eq!(token.tls(), domain::fleet::TokenTls::Ca);
    let cancel = || {
        build(
            Method::DELETE,
            &format!("{}/{}", api::PAIRING_TOKENS_PATH, made.token_id),
            LOOPBACK,
            &[],
            "",
        )
    };
    assert_eq!(daemon.send(cancel()).await.status(), StatusCode::NO_CONTENT);
    assert_eq!(
        refusal(daemon.send(cancel()).await).await,
        (StatusCode::NOT_FOUND, "pairing-token-unknown".to_owned())
    );
}

fn list_tokens(peer: IpAddr, headers: &[(&str, String)]) -> Request {
    build(Method::GET, api::PAIRING_TOKENS_PATH, peer, headers, "")
}

fn revoke(peer: IpAddr, headers: &[(&str, String)], token_id: &str) -> Request {
    let path = format!("{}/{token_id}", api::PAIRING_TOKENS_PATH);
    build(Method::DELETE, &path, peer, headers, "")
}

// The page lists an unused token by its token ID, when it was made and when
// it lapses, never its text (I4); revoked, it is listed no more.
#[tokio::test]
async fn the_page_lists_an_unused_token_by_its_id_and_times_and_never_its_text() {
    let daemon = Daemon::hub(false);
    let fingerprint = daemon.fingerprint().await;
    let made = daemon.send(make(LOOPBACK, &[], &ask(&fingerprint))).await;
    let made: api::PairingTokenDto = serde_json::from_value(json(made).await).unwrap();
    let listed = daemon.send(list_tokens(LOOPBACK, &[])).await;
    assert_eq!(listed.status(), StatusCode::OK);
    let body = json(listed).await;
    assert!(!body.to_string().contains(&made.token), "{body}");
    let listed: api::PairingTokensDto = serde_json::from_value(body).unwrap();
    assert_eq!(
        listed.tokens,
        vec![api::UnusedPairingTokenDto {
            token_id: made.token_id.clone(),
            made_at: "2027-01-15T08:00:00Z".to_owned(),
            expires_at: "2027-01-15T08:15:00Z".to_owned(),
            seconds_left: 15 * 60,
        }]
    );
    let revoked = daemon.send(revoke(LOOPBACK, &[], &made.token_id)).await;
    assert_eq!(revoked.status(), StatusCode::NO_CONTENT);
    let listed = daemon.send(list_tokens(LOOPBACK, &[])).await;
    assert_eq!(json(listed).await, serde_json::json!({ "tokens": [] }));
}

// Revoking needs no step-up, but beyond loopback it needs sign-in to be on,
// as removing a machine does (decisions 154 and 193). Listing changes
// nothing, so a remote page lists the tokens as it lists the machines.
#[tokio::test]
async fn beyond_loopback_with_sign_in_off_a_token_is_listed_but_not_revoked() {
    let daemon = Daemon::hub(false);
    let fingerprint = daemon.fingerprint().await;
    let made = daemon.send(make(LOOPBACK, &[], &ask(&fingerprint))).await;
    let made: api::PairingTokenDto = serde_json::from_value(json(made).await).unwrap();
    assert_eq!(
        refusal(daemon.send(revoke(REMOTE, &[], &made.token_id)).await).await,
        (StatusCode::FORBIDDEN, "pairing-needs-sign-in".to_owned())
    );
    let listed = daemon.send(list_tokens(REMOTE, &[])).await;
    let listed: api::PairingTokensDto = serde_json::from_value(json(listed).await).unwrap();
    let listed: Vec<_> = listed
        .tokens
        .into_iter()
        .map(|token| token.token_id)
        .collect();
    assert_eq!(listed, vec![made.token_id]);
}

#[tokio::test]
async fn with_sign_in_on_a_session_lists_and_revokes_from_anywhere_without_a_step_up() {
    let daemon = Daemon::hub(true);
    let session = daemon.signed_in().await;
    let made = daemon.send(make(LOOPBACK, &session, &ask(PASSWORD))).await;
    let made: api::PairingTokenDto = serde_json::from_value(json(made).await).unwrap();
    let unsigned = daemon.send(list_tokens(LOOPBACK, &[])).await;
    assert_eq!(unsigned.status(), StatusCode::UNAUTHORIZED);
    let listed = daemon.send(list_tokens(REMOTE, &session)).await;
    let listed: api::PairingTokensDto = serde_json::from_value(json(listed).await).unwrap();
    assert_eq!(listed.tokens.len(), 1);
    let revoked = daemon.send(revoke(REMOTE, &session, &made.token_id)).await;
    assert_eq!(revoked.status(), StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn beyond_loopback_with_sign_in_off_no_token_is_made() {
    let daemon = Daemon::hub(false);
    let fingerprint = daemon.fingerprint().await;
    let remote_peer = make(REMOTE, &[], &ask(&fingerprint));
    let mut remote_host = make(LOOPBACK, &[], &ask(&fingerprint));
    remote_host
        .headers_mut()
        .insert(HOST, "hub.example:8080".parse().unwrap());
    for request in [remote_peer, remote_host] {
        assert_eq!(
            refusal(daemon.send(request).await).await,
            (StatusCode::FORBIDDEN, "pairing-needs-sign-in".to_owned())
        );
    }
}

// Beyond loopback with sign-in off, no confirmation can help: the person
// sets an admin password first, whatever was typed, nothing or too much
// included.
#[tokio::test]
async fn beyond_loopback_with_sign_in_off_any_confirmation_needs_sign_in() {
    let daemon = Daemon::hub(false);
    let oversized = "a".repeat(domain::access::PASSWORD_MAX_BYTES + 1);
    for confirmation in ["", oversized.as_str(), "00000000"] {
        assert_eq!(
            refusal(daemon.send(make(REMOTE, &[], &ask(confirmation))).await).await,
            (StatusCode::FORBIDDEN, "pairing-needs-sign-in".to_owned()),
            "confirmed by {} bytes",
            confirmation.len()
        );
    }
}

#[tokio::test]
async fn a_wrong_fingerprint_or_the_key_id_is_a_step_up_that_failed() {
    let daemon = Daemon::hub(false);
    let wrong = if daemon.fingerprint().await == "0000-0000-0000-0000-0000" {
        "1111-1111-1111-1111-1111"
    } else {
        "0000-0000-0000-0000-0000"
    };
    for confirmation in [wrong.to_owned(), daemon.former_key_id().await] {
        assert_eq!(
            refusal(daemon.send(make(LOOPBACK, &[], &ask(&confirmation))).await).await,
            (StatusCode::FORBIDDEN, "step-up-failed".to_owned()),
            "{confirmation}"
        );
    }
}

// Nothing typed, or more than any password, is no confirmation: refused as
// a wrong one, with sign-in off and on, and in no sign-in wait, so the
// password from the same address still confirms at once.
#[tokio::test]
async fn an_empty_or_oversized_confirmation_is_a_step_up_that_failed_in_no_wait() {
    let oversized = "a".repeat(domain::access::PASSWORD_MAX_BYTES + 1);
    let signed_off = Daemon::hub(false);
    let signed_on = Daemon::hub(true);
    let session = signed_on.signed_in().await;
    for confirmation in ["", oversized.as_str()] {
        assert_eq!(
            refusal(
                signed_off
                    .send(make(LOOPBACK, &[], &ask(confirmation)))
                    .await
            )
            .await,
            (StatusCode::FORBIDDEN, "step-up-failed".to_owned()),
            "sign-in off, confirmed by {} bytes",
            confirmation.len()
        );
        assert_eq!(
            refusal(
                signed_on
                    .send(make(REMOTE, &session, &ask(confirmation)))
                    .await
            )
            .await,
            (StatusCode::FORBIDDEN, "step-up-failed".to_owned()),
            "sign-in on, confirmed by {} bytes",
            confirmation.len()
        );
    }
    let made = signed_on.send(make(REMOTE, &session, &ask(PASSWORD))).await;
    assert_eq!(made.status(), StatusCode::CREATED);
}

// With sign-in off, a request `ladderback mcp` marks as an AI agent's opens
// no hub route: each is a session's only, and the refusal names it.
#[tokio::test]
async fn with_sign_in_off_an_ai_agent_opens_no_hub_route() {
    let daemon = Daemon::hub(false);
    let fingerprint = daemon.fingerprint().await;
    let made = daemon.send(make(LOOPBACK, &[], &ask(&fingerprint))).await;
    assert_eq!(made.status(), StatusCode::CREATED);
    let made: api::PairingTokenDto = serde_json::from_value(json(made).await).unwrap();
    let agent = [(api::AI_AGENT_HEADER, "1".to_owned())];
    let cancel_path = format!("{}/{}", api::PAIRING_TOKENS_PATH, made.token_id);
    for request in [
        make(LOOPBACK, &agent, &ask(&fingerprint)),
        build(Method::DELETE, &cancel_path, LOOPBACK, &agent, ""),
        build(Method::GET, api::HUB_PATH, LOOPBACK, &agent, ""),
        list_tokens(LOOPBACK, &agent),
    ] {
        let route = format!("{} {}", request.method(), request.uri());
        let response = daemon.send(request).await;
        let status = response.status();
        let body = json(response).await;
        assert_eq!(
            (status, body["code"].as_str(), &body["args"]),
            (
                StatusCode::FORBIDDEN,
                Some("without-token-permission"),
                &serde_json::json!({ "permission": { "type": "text", "value": "session" } })
            ),
            "{route}"
        );
    }
    let cancel = build(Method::DELETE, &cancel_path, LOOPBACK, &[], "");
    assert_eq!(daemon.send(cancel).await.status(), StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn with_sign_in_on_a_session_confirms_with_the_password_from_anywhere() {
    let daemon = Daemon::hub(true);
    let session = daemon.signed_in().await;
    // A wrong try counts in its address's sign-in waits, so each try comes
    // from an address of its own.
    let peer = |last| IpAddr::V4(Ipv4Addr::new(192, 0, 2, last));
    let wrong = daemon.send(make(peer(11), &session, &ask("not-it"))).await;
    assert_eq!(
        refusal(wrong).await,
        (StatusCode::FORBIDDEN, "step-up-failed".to_owned())
    );
    let again = daemon.send(make(peer(11), &session, &ask(PASSWORD))).await;
    assert_eq!(
        refusal(again).await,
        (StatusCode::TOO_MANY_REQUESTS, "sign-in-wait".to_owned())
    );
    let fingerprint = daemon.fingerprint().await;
    let by_fingerprint = daemon
        .send(make(peer(12), &session, &ask(&fingerprint)))
        .await;
    assert_eq!(
        refusal(by_fingerprint).await,
        (StatusCode::FORBIDDEN, "step-up-failed".to_owned())
    );
    let made = daemon.send(make(REMOTE, &session, &ask(PASSWORD))).await;
    assert_eq!(made.status(), StatusCode::CREATED);
}

#[tokio::test]
async fn an_api_token_with_every_permission_cant_make_or_cancel_a_token() {
    let daemon = Daemon::hub(true);
    let session = daemon.signed_in().await;
    let made = daemon.send(make(LOOPBACK, &session, &ask(PASSWORD))).await;
    assert_eq!(made.status(), StatusCode::CREATED);
    let made: api::PairingTokenDto = serde_json::from_value(json(made).await).unwrap();
    let created = daemon
        .access
        .as_ref()
        .unwrap()
        .create_api_token(
            ApiTokenLabel::new("assistant".to_owned()).unwrap(),
            TokenPermissions::new(Permission::ALL.iter().fold(Permissions::NONE, |held, row| {
                held.with(*row, Some(row.level())).unwrap()
            }))
            .unwrap(),
        )
        .await
        .unwrap();
    let bearer = [("authorization", format!("Bearer {}", created.text.expose()))];
    let cancel_path = format!("{}/{}", api::PAIRING_TOKENS_PATH, made.token_id);
    for request in [
        make(LOOPBACK, &bearer, &ask(PASSWORD)),
        build(Method::DELETE, &cancel_path, LOOPBACK, &bearer, ""),
        build(Method::GET, api::HUB_PATH, LOOPBACK, &bearer, ""),
        list_tokens(LOOPBACK, &bearer),
    ] {
        assert_eq!(
            refusal(daemon.send(request).await).await,
            (StatusCode::FORBIDDEN, "api-token-permission".to_owned())
        );
    }
    // The token survived the refused cancel: the session still cancels it.
    let cancel = build(Method::DELETE, &cancel_path, LOOPBACK, &session, "");
    assert_eq!(daemon.send(cancel).await.status(), StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn an_ask_the_hub_cant_read_is_refused_by_its_kind() {
    let daemon = Daemon::hub(false);
    let fingerprint = daemon.fingerprint().await;
    let cases = [
        (
            r#"{"address":1}"#.to_owned(),
            StatusCode::BAD_REQUEST,
            "invalid-body",
        ),
        (
            serde_json::json!({ "address": "ftp://hub", "confirmation": fingerprint }).to_string(),
            StatusCode::BAD_REQUEST,
            "hub-address-invalid",
        ),
        (
            serde_json::json!({ "address": ADDRESS, "life-minutes": 4, "confirmation": fingerprint })
                .to_string(),
            StatusCode::BAD_REQUEST,
            "pairing-token-life",
        ),
        // The certificate's kind isn't the page's to choose while the hub
        // serves no certificate of its own: a pinned one is no ask it reads.
        (
            serde_json::json!({ "address": ADDRESS, "certificate": "pinned", "confirmation": fingerprint })
                .to_string(),
            StatusCode::BAD_REQUEST,
            "invalid-body",
        ),
    ];
    for (body, status, code) in cases {
        assert_eq!(
            refusal(daemon.send(make(LOOPBACK, &[], &body)).await).await,
            (status, code.to_owned()),
            "{body}"
        );
    }
}

#[test]
fn a_loopback_peer_and_host_alone_are_on_loopback() {
    let host = |value: &str| {
        let mut headers = HeaderMap::new();
        headers.insert(HOST, value.parse().unwrap());
        headers
    };
    assert!(!beyond_loopback(&host("127.0.0.1:8080"), LOOPBACK));
    assert!(!beyond_loopback(&host("localhost:8080"), LOOPBACK));
    assert!(!beyond_loopback(
        &host("[::1]:8080"),
        "::1".parse().unwrap()
    ));
    assert!(beyond_loopback(&host("127.0.0.1:8080"), REMOTE));
    assert!(beyond_loopback(&host("hub.example:8080"), LOOPBACK));
    assert!(beyond_loopback(&HeaderMap::new(), LOOPBACK));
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

#[tokio::test]
async fn the_page_lists_each_agent_with_its_key_its_wait_its_lookalike_and_a_second_computer() {
    let daemon = Daemon::hub(false);
    let earlier = Timestamp::from_second(1_799_999_400).unwrap();
    let approved = agent(1, "macbook", true, earlier);
    let waiting = agent(2, "rnacbook", false, earlier);
    daemon.registry.hold(approved.clone());
    daemon.registry.hold(waiting.clone());
    // The hub took one computer under the waiting agent's ID and refused
    // a second.
    for computer in ["a", "b"] {
        let fingerprint = MachineFingerprint::from_hex(&computer.repeat(64)).unwrap();
        daemon
            .registry
            .check_machine(waiting.agent_id, Some(&fingerprint), earlier)
            .await
            .unwrap();
    }
    let response = daemon
        .send(build(
            Method::GET,
            api::HUB_MACHINES_PATH,
            LOOPBACK,
            &[],
            "",
        ))
        .await;
    assert_eq!(response.status(), StatusCode::OK);
    let listed: api::HubAgentsDto = serde_json::from_value(json(response).await).unwrap();
    let expected = |record: &AgentRecord, status, looks_like| api::HubAgentDto {
        machine_id: record.agent_id.as_uuid().to_string(),
        hostname: record.hostname.as_str().to_owned(),
        key: record.key.to_hex(),
        fingerprint: Fingerprint::of_key(&record.key).to_string(),
        status,
        since: earlier.to_string(),
        seconds_ago: 600,
        looks_like,
        second_machine_at: None,
    };
    let mut flagged = expected(
        &waiting,
        api::AgentStatusDto::Pending,
        Some(api::LookalikeDto {
            machine_id: approved.agent_id.as_uuid().to_string(),
            hostname: "macbook".to_owned(),
            last_seen: earlier.to_string(),
        }),
    );
    flagged.second_machine_at = Some(earlier.to_string());
    assert_eq!(
        listed.machines,
        [
            expected(&approved, api::AgentStatusDto::Approved, None),
            flagged,
        ]
    );
}

/// The dashboard's route: each approved machine with its latest
/// operations, newest first, a failure's code, a cancel and the count let
/// go of; no waiting machine; and whether it is covered by the hub's clock:
/// one approved 10 minutes ago that hasn't reported its plans needs no
/// attention yet, and is read again 15 minutes after its approval.
#[tokio::test]
async fn the_page_shows_each_approved_machine_with_its_latest_operations() {
    let daemon = Daemon::hub(false);
    let earlier = Timestamp::from_second(1_799_999_400).unwrap();
    let approved = agent(1, "macbook", true, earlier);
    daemon.registry.hold(approved.clone());
    daemon.registry.hold(agent(2, "laptop", false, earlier));
    let failed = Happening::Failed {
        code: WireName::parse("repository-unreachable").unwrap(),
        words: domain::fleet::FailureWords::none(),
    };
    for (seq, n, happening, at) in [
        (1, 1, Happening::Started, 1_799_999_000),
        (2, 1, Happening::Succeeded, 1_799_999_100),
        (3, 2, failed, 1_799_999_200),
        (4, 3, Happening::Canceled, 1_799_999_300),
    ] {
        let entry = OutboxEntry {
            epoch: OutboxEpoch::from_uuid(Uuid::from_u128(0xe1)),
            seq: ReportSeq::new(seq).unwrap(),
            report: AgentReport {
                op_id: OperationId::from_uuid(Uuid::from_u128(n)),
                happening,
                at: EpochSeconds::from_seconds(at),
                warnings: domain::fleet::WarningCounts::none(),
            },
        };
        daemon
            .inbox
            .ingest(approved.agent_id, &entry, now())
            .await
            .unwrap();
    }
    let response = daemon
        .send(build(
            Method::GET,
            api::HUB_DASHBOARD_PATH,
            LOOPBACK,
            &[],
            "",
        ))
        .await;
    assert_eq!(response.status(), StatusCode::OK);
    let shown: api::HubMachinesDto = serde_json::from_value(json(response).await).unwrap();
    let time = |second| Some(Timestamp::from_second(second).unwrap().to_string());
    assert_eq!(
        shown.machines,
        [api::HubMachineDto {
            machine_id: approved.agent_id.as_uuid().to_string(),
            hostname: "macbook".to_owned(),
            last_seen: approved.last_seen.to_string(),
            online: false,
            zone: None,
            version: None,
            reports_dropped: 0,
            operations: vec![
                api::MachineOperationDto {
                    operation: Uuid::from_u128(3).to_string(),
                    started_at: None,
                    ended_at: time(1_799_999_300),
                    outcome: api::MachineOutcomeDto::Canceled,
                    code: None,
                    args: std::collections::BTreeMap::new(),
                    detail: None,
                    warnings: Vec::new(),
                    more_warnings: None,
                },
                api::MachineOperationDto {
                    operation: Uuid::from_u128(2).to_string(),
                    started_at: None,
                    ended_at: time(1_799_999_200),
                    outcome: api::MachineOutcomeDto::Failed,
                    code: Some("repository-unreachable".to_owned()),
                    args: std::collections::BTreeMap::new(),
                    detail: None,
                    warnings: Vec::new(),
                    more_warnings: None,
                },
                api::MachineOperationDto {
                    operation: Uuid::from_u128(1).to_string(),
                    started_at: time(1_799_999_000),
                    ended_at: time(1_799_999_100),
                    outcome: api::MachineOutcomeDto::Succeeded,
                    code: None,
                    args: std::collections::BTreeMap::new(),
                    detail: None,
                    warnings: Vec::new(),
                    more_warnings: None,
                },
            ],
            plans: None,
            progress: None,
            accepts: Vec::new(),
            coverage: Some(api::CoverageDto {
                attention: None,
                last_good_backup: None,
                review_at: time(1_800_000_300),
            }),
        }]
    );
}

/// The dashboard's route tells each machine's version as it wrote it, and
/// whether it is older or newer than the hub's own (`0.5.0-hub` here): no
/// note for the hub's release, whatever its build, nor for a version that
/// doesn't read as SemVer, and no version before the machine gave one
/// (#1707).
#[tokio::test]
async fn the_page_shows_each_machines_version_and_how_it_stands_against_the_hubs() {
    let daemon = Daemon::hub(false);
    let earlier = Timestamp::from_second(1_799_999_400).unwrap();
    let versions = [
        Some("0.4.9"),
        Some("0.5.0-hub+3f937cf"),
        Some("0.6.0"),
        Some("nightly"),
        None,
    ];
    for (n, version) in (1..).zip(versions) {
        daemon.registry.hold(AgentRecord {
            version: version.map(|text| MachineVersion::parse(text).unwrap()),
            ..agent(n, &format!("laptop-{n}"), true, earlier)
        });
    }
    let response = daemon
        .send(build(
            Method::GET,
            api::HUB_DASHBOARD_PATH,
            LOOPBACK,
            &[],
            "",
        ))
        .await;
    assert_eq!(response.status(), StatusCode::OK);
    let shown: api::HubMachinesDto = serde_json::from_value(json(response).await).unwrap();
    let told = |version: &str, against_hub| {
        Some(api::MachineVersionDto {
            version: version.to_owned(),
            against_hub,
        })
    };
    assert_eq!(
        shown
            .machines
            .into_iter()
            .map(|machine| machine.version)
            .collect::<Vec<_>>(),
        [
            told("0.4.9", Some(api::AgainstHubDto::Older)),
            told("0.5.0-hub+3f937cf", None),
            told("0.6.0", Some(api::AgainstHubDto::Newer)),
            told("nightly", None),
            None,
        ]
    );
}

/// A machine's plans as the dashboard reads them: each with its last run,
/// when its last successful backup ended, which the card falls back to
/// while a later run waits or runs (#1693), and its next run.
#[test]
fn a_plan_reads_with_its_last_run_its_last_success_and_its_next_run() {
    let seconds = EpochSeconds::from_seconds;
    let plan = |name: &str| domain::PlanId::parse(name).unwrap();
    let report = PlansReport::from_parts(
        vec![
            ReportedPlan {
                plan: plan("home"),
                last: Some(LastRun {
                    at: seconds(1_800_000_000),
                    outcome: LastRunOutcome::Running,
                }),
                last_success: Some(seconds(1_799_990_000)),
                next_run: Some(seconds(1_800_003_600)),
                overdue: None,
            },
            ReportedPlan {
                plan: plan("photos"),
                last: None,
                last_success: None,
                next_run: None,
                overdue: None,
            },
        ],
        2,
    )
    .unwrap();
    let time = |second| Timestamp::from_second(second).unwrap().to_string();
    assert_eq!(
        plans_dto(&report),
        api::MachinePlansDto {
            plans: vec![
                api::MachinePlanDto {
                    plan: "home".to_owned(),
                    last_run: Some(api::MachinePlanRunDto {
                        at: time(1_800_000_000),
                        status: "running".to_owned(),
                    }),
                    last_success: Some(time(1_799_990_000)),
                    next_run: Some(time(1_800_003_600)),
                },
                api::MachinePlanDto {
                    plan: "photos".to_owned(),
                    last_run: None,
                    last_success: None,
                    next_run: None,
                },
            ],
            left_out: 2,
            skipped_in_a_row: Vec::new(),
        }
    );
}

/// A machine's repositories whose scheduled runs were skipped in a row
/// read with its plans, in its order: each alias, its kind and the reason
/// the newest was skipped, and when (decision 184, point 6).
#[test]
fn a_machines_runs_skipped_in_a_row_read_with_its_plans() {
    use domain::execution::skipped::SkipReason;
    use domain::fleet::ReportedSkips;
    use domain::planning::ScheduledMaintenance;

    let skips = |alias: &str, kind, reason, second| ReportedSkips {
        repository: domain::RepositoryAlias::parse(alias).unwrap(),
        kind,
        reason,
        skipped_at: EpochSeconds::from_seconds(second),
    };
    let report = PlansReport::of(Vec::new()).with_skipped(vec![
        skips(
            "nas",
            ScheduledMaintenance::Check,
            SkipReason::OnBattery,
            1_800_000_000,
        ),
        skips(
            "nas",
            ScheduledMaintenance::Prune,
            SkipReason::HeldByBackups,
            1_800_000_060,
        ),
        skips(
            "usb",
            ScheduledMaintenance::Prune,
            SkipReason::RunGoing,
            1_800_000_120,
        ),
    ]);
    let time = |second| Timestamp::from_second(second).unwrap().to_string();
    let told = |alias: &str, kind, reason, second| api::MachineSkippedInARowDto {
        repository: alias.to_owned(),
        kind,
        reason,
        skipped_at: time(second),
    };
    assert_eq!(
        plans_dto(&report).skipped_in_a_row,
        [
            told(
                "nas",
                api::ScheduledMaintenanceDto::Check,
                api::SkipReasonDto::OnBattery,
                1_800_000_000
            ),
            told(
                "nas",
                api::ScheduledMaintenanceDto::Prune,
                api::SkipReasonDto::HeldByBackups,
                1_800_000_060
            ),
            told(
                "usb",
                api::ScheduledMaintenanceDto::Prune,
                api::SkipReasonDto::RunGoing,
                1_800_000_120
            ),
        ]
    );
}

#[tokio::test]
async fn on_loopback_the_fingerprint_approves_the_agent_under_the_key_compared_once() {
    let daemon = Daemon::hub(false);
    let waiting = agent(2, "laptop", false, now());
    // The hub key is made while no agent is registered, as on a real hub.
    let fingerprint = daemon.fingerprint().await;
    daemon.registry.hold(waiting.clone());
    let response = daemon
        .send(approve(LOOPBACK, &[], &waiting, &fingerprint))
        .await;
    assert_eq!(response.status(), StatusCode::OK);
    let answered: api::HubAgentDto = serde_json::from_value(json(response).await).unwrap();
    assert_eq!(answered.status, api::AgentStatusDto::Approved);
    assert_eq!(answered.hostname, "laptop");
    assert_eq!(answered.key, waiting.key.to_hex());
    let kept = daemon.registry.agent(waiting.agent_id).await.unwrap();
    assert!(kept.is_some_and(|kept| !kept.is_pending()));
    let again = daemon
        .send(approve(LOOPBACK, &[], &waiting, &fingerprint))
        .await;
    assert_eq!(
        refusal(again).await,
        (StatusCode::CONFLICT, "machine-approved-already".to_owned())
    );
}

#[tokio::test]
async fn an_agent_or_key_that_never_paired_is_unknown_and_approves_nothing() {
    let daemon = Daemon::hub(false);
    let waiting = agent(2, "laptop", false, now());
    // The hub key is made while no agent is registered, as on a real hub.
    let fingerprint = daemon.fingerprint().await;
    daemon.registry.hold(waiting.clone());
    let other_key = AgentRecord {
        key: agent(3, "laptop", false, now()).key,
        ..waiting.clone()
    };
    let never = agent(4, "desktop", false, now());
    for asked in [&other_key, &never] {
        assert_eq!(
            refusal(
                daemon
                    .send(approve(LOOPBACK, &[], asked, &fingerprint))
                    .await
            )
            .await,
            (StatusCode::NOT_FOUND, "machine-unknown".to_owned())
        );
    }
    let body = serde_json::json!({ "key": waiting.key.to_hex(), "confirmation": fingerprint });
    let not_an_id = api::machine_approval_path("laptop");
    let not_an_id = build(Method::POST, &not_an_id, LOOPBACK, &[], &body.to_string());
    assert_eq!(
        refusal(daemon.send(not_an_id).await).await,
        (StatusCode::NOT_FOUND, "machine-unknown".to_owned())
    );
    let path = api::machine_approval_path(&waiting.agent_id.as_uuid().to_string());
    let not_a_key = serde_json::json!({ "key": "laptop", "confirmation": fingerprint }).to_string();
    let not_a_key = build(Method::POST, &path, LOOPBACK, &[], &not_a_key);
    assert_eq!(
        refusal(daemon.send(not_a_key).await).await,
        (StatusCode::BAD_REQUEST, "invalid-body".to_owned())
    );
    let kept = daemon.registry.agent(waiting.agent_id).await.unwrap();
    assert!(kept.is_some_and(|kept| kept.is_pending()));
}

#[tokio::test]
async fn an_approval_is_confirmed_as_a_token_is() {
    let daemon = Daemon::hub(false);
    let waiting = agent(2, "laptop", false, now());
    // The hub key is made while no agent is registered, as on a real hub.
    let fingerprint = daemon.fingerprint().await;
    daemon.registry.hold(waiting.clone());
    // Nothing typed, too: no sitting stands beyond loopback with sign-in
    // off, and the page says to set an admin password.
    for confirmation in [fingerprint.as_str(), ""] {
        assert_eq!(
            refusal(
                daemon
                    .send(approve(REMOTE, &[], &waiting, confirmation))
                    .await
            )
            .await,
            (StatusCode::FORBIDDEN, "pairing-needs-sign-in".to_owned()),
            "confirmed by {confirmation:?}"
        );
    }
    let wrong = if fingerprint == "0000-0000-0000-0000-0000" {
        "1111-1111-1111-1111-1111"
    } else {
        "0000-0000-0000-0000-0000"
    };
    let former_key_id = daemon.former_key_id().await;
    for wrong in [wrong, former_key_id.as_str()] {
        assert_eq!(
            refusal(daemon.send(approve(LOOPBACK, &[], &waiting, wrong)).await).await,
            (StatusCode::FORBIDDEN, "step-up-failed".to_owned()),
            "{wrong}"
        );
    }
    let kept = daemon.registry.agent(waiting.agent_id).await.unwrap();
    assert!(kept.is_some_and(|kept| kept.is_pending()));
}

#[tokio::test]
async fn with_sign_in_on_only_a_session_lists_or_approves_and_confirms_with_the_password() {
    let daemon = Daemon::hub(true);
    let waiting = agent(2, "laptop", false, now());
    // The hub key is made while no agent is registered, as on a real hub.
    daemon.pairing.as_ref().unwrap().hub_key().await.unwrap();
    daemon.registry.hold(waiting.clone());
    for path in [api::HUB_MACHINES_PATH, api::HUB_DASHBOARD_PATH] {
        let list = build(Method::GET, path, LOOPBACK, &[], "");
        assert_eq!(daemon.send(list).await.status(), StatusCode::UNAUTHORIZED);
    }
    let unsigned = daemon
        .send(approve(LOOPBACK, &[], &waiting, PASSWORD))
        .await;
    assert_eq!(unsigned.status(), StatusCode::UNAUTHORIZED);
    let created = daemon
        .access
        .as_ref()
        .unwrap()
        .create_api_token(
            ApiTokenLabel::new("assistant".to_owned()).unwrap(),
            TokenPermissions::new(Permission::ALL.iter().fold(Permissions::NONE, |held, row| {
                held.with(*row, Some(row.level())).unwrap()
            }))
            .unwrap(),
        )
        .await
        .unwrap();
    let bearer = [("authorization", format!("Bearer {}", created.text.expose()))];
    for request in [
        build(Method::GET, api::HUB_MACHINES_PATH, LOOPBACK, &bearer, ""),
        build(Method::GET, api::HUB_DASHBOARD_PATH, LOOPBACK, &bearer, ""),
        approve(LOOPBACK, &bearer, &waiting, PASSWORD),
    ] {
        assert_eq!(
            refusal(daemon.send(request).await).await,
            (StatusCode::FORBIDDEN, "api-token-permission".to_owned())
        );
    }
    let session = daemon.signed_in().await;
    let wrong = daemon
        .send(approve(REMOTE, &session, &waiting, "not-it"))
        .await;
    assert_eq!(
        refusal(wrong).await,
        (StatusCode::FORBIDDEN, "step-up-failed".to_owned())
    );
    let peer = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 12));
    let approved = daemon
        .send(approve(peer, &session, &waiting, PASSWORD))
        .await;
    assert_eq!(approved.status(), StatusCode::OK);
}

fn remove(peer: IpAddr, headers: &[(&str, String)], agent: &AgentRecord) -> Request {
    let body = serde_json::json!({ "key": agent.key.to_hex() });
    let path = api::machine_removal_path(&agent.agent_id.as_uuid().to_string());
    build(Method::POST, &path, peer, headers, &body.to_string())
}

fn reject(peer: IpAddr, headers: &[(&str, String)], agent: &AgentRecord) -> Request {
    let body = serde_json::json!({ "key": agent.key.to_hex() });
    let path = api::machine_rejection_path(&agent.agent_id.as_uuid().to_string());
    build(Method::POST, &path, peer, headers, &body.to_string())
}

#[tokio::test]
async fn on_loopback_a_waiting_or_approved_agent_is_removed_under_its_key_once() {
    let daemon = Daemon::hub(false);
    let approved = agent(1, "macbook", true, now());
    let waiting = agent(2, "laptop", false, now());
    daemon.registry.hold(approved.clone());
    daemon.registry.hold(waiting.clone());
    let rekeyed = AgentRecord {
        key: domain::fleet::PublicKey::from_bytes([0x55; 32]).unwrap(),
        ..approved.clone()
    };
    assert_eq!(
        refusal(daemon.send(remove(LOOPBACK, &[], &rekeyed)).await).await,
        (StatusCode::NOT_FOUND, "machine-unknown".to_owned()),
        "another key removes nothing"
    );
    for removed in [&approved, &waiting] {
        let response = daemon.send(remove(LOOPBACK, &[], removed)).await;
        assert_eq!(response.status(), StatusCode::NO_CONTENT);
        let kept = daemon.registry.agent(removed.agent_id).await.unwrap();
        assert_eq!(kept, None);
        let tombstone = daemon.registry.tombstone(removed.agent_id).await.unwrap();
        assert_eq!(tombstone.map(|kept| kept.key), Some(removed.key));
        assert_eq!(
            refusal(daemon.send(remove(LOOPBACK, &[], removed)).await).await,
            (StatusCode::NOT_FOUND, "machine-unknown".to_owned())
        );
    }
    let not_an_id = api::machine_removal_path("laptop");
    let body = serde_json::json!({ "key": waiting.key.to_hex() }).to_string();
    let not_an_id = build(Method::POST, &not_an_id, LOOPBACK, &[], &body);
    assert_eq!(
        refusal(daemon.send(not_an_id).await).await,
        (StatusCode::NOT_FOUND, "machine-unknown".to_owned())
    );
    let path = api::machine_removal_path(&waiting.agent_id.as_uuid().to_string());
    for body in [
        r#"{"key":"laptop"}"#,
        r#"{"key":"aa","confirmation":"x"}"#,
        "",
    ] {
        let bad = build(Method::POST, &path, LOOPBACK, &[], body);
        assert_eq!(
            refusal(daemon.send(bad).await).await,
            (StatusCode::BAD_REQUEST, "invalid-body".to_owned()),
            "{body:?}"
        );
    }
}

/// A rejection takes a waiting agent, and leaves one another tab approved
/// in between approved, with no tombstone: only a removal takes it.
#[tokio::test]
async fn a_rejection_takes_a_waiting_agent_and_leaves_an_approved_one() {
    let daemon = Daemon::hub(false);
    let approved = agent(1, "macbook", true, now());
    let waiting = agent(2, "laptop", false, now());
    daemon.registry.hold(approved.clone());
    daemon.registry.hold(waiting.clone());
    assert_eq!(
        refusal(daemon.send(reject(LOOPBACK, &[], &approved)).await).await,
        (StatusCode::CONFLICT, "machine-approved-already".to_owned())
    );
    let kept = daemon.registry.agent(approved.agent_id).await.unwrap();
    assert_eq!(kept, Some(approved.clone()));
    let tombstone = daemon.registry.tombstone(approved.agent_id).await.unwrap();
    assert_eq!(tombstone, None);
    let rejected = daemon.send(reject(LOOPBACK, &[], &waiting)).await;
    assert_eq!(rejected.status(), StatusCode::NO_CONTENT);
    assert_eq!(daemon.registry.agent(waiting.agent_id).await.unwrap(), None);
    assert_eq!(
        refusal(daemon.send(reject(LOOPBACK, &[], &waiting)).await).await,
        (StatusCode::NOT_FOUND, "machine-unknown".to_owned())
    );
    assert_eq!(
        refusal(daemon.send(reject(REMOTE, &[], &approved)).await).await,
        (StatusCode::FORBIDDEN, "pairing-needs-sign-in".to_owned())
    );
}

#[tokio::test]
async fn beyond_loopback_with_sign_in_off_no_agent_is_removed() {
    let daemon = Daemon::hub(false);
    let waiting = agent(2, "laptop", false, now());
    daemon.registry.hold(waiting.clone());
    assert_eq!(
        refusal(daemon.send(remove(REMOTE, &[], &waiting)).await).await,
        (StatusCode::FORBIDDEN, "pairing-needs-sign-in".to_owned())
    );
    assert!(
        daemon
            .registry
            .agent(waiting.agent_id)
            .await
            .unwrap()
            .is_some()
    );
}

#[tokio::test]
async fn with_sign_in_on_only_a_session_removes_and_without_a_step_up() {
    let daemon = Daemon::hub(true);
    let waiting = agent(2, "laptop", false, now());
    daemon.registry.hold(waiting.clone());
    let unsigned = daemon.send(remove(LOOPBACK, &[], &waiting)).await;
    assert_eq!(unsigned.status(), StatusCode::UNAUTHORIZED);
    let created = daemon
        .access
        .as_ref()
        .unwrap()
        .create_api_token(
            ApiTokenLabel::new("assistant".to_owned()).unwrap(),
            TokenPermissions::new(Permission::ALL.iter().fold(Permissions::NONE, |held, row| {
                held.with(*row, Some(row.level())).unwrap()
            }))
            .unwrap(),
        )
        .await
        .unwrap();
    let bearer = [("authorization", format!("Bearer {}", created.text.expose()))];
    assert_eq!(
        refusal(daemon.send(remove(LOOPBACK, &bearer, &waiting)).await).await,
        (StatusCode::FORBIDDEN, "api-token-permission".to_owned())
    );
    let session = daemon.signed_in().await;
    let removed = daemon.send(remove(REMOTE, &session, &waiting)).await;
    assert_eq!(removed.status(), StatusCode::NO_CONTENT);
}

/// The hub hears a floor it signed above the epoch it counts, as after a
/// restore from an older copy: it enters recovery mode (decision 137).
async fn into_recovery(daemon: &Daemon) {
    use app::ports::OwnershipRegistry as _;
    use domain::maintenance::{LeaseEpoch, ProvenFloor, RepositoryReports, StartWindow};

    let floor = ProvenFloor {
        repository: domain::RepositoryId::parse(&"0a".repeat(32)).unwrap(),
        holder: AgentId::from_uuid(Uuid::from_u128(2)),
        epoch: LeaseEpoch::new(5).unwrap(),
        expires_at: now(),
        held: true,
    };
    daemon
        .owners
        .report(
            floor.holder,
            &RepositoryReports::new([]),
            &[floor],
            now(),
            &StartWindow::new([], []),
        )
        .await
        .unwrap();
}

fn read_recovery(peer: IpAddr, headers: &[(&str, String)]) -> Request {
    build(Method::GET, api::HUB_RECOVERY_PATH, peer, headers, "")
}

fn end_recovery(peer: IpAddr, headers: &[(&str, String)], confirmation: &str) -> Request {
    let body = serde_json::json!({ "confirmation": confirmation }).to_string();
    let path = api::HUB_RECOVERY_CONFIRMATION_PATH;
    build(Method::POST, path, peer, headers, &body)
}

/// Whether the hub answers it is in recovery mode.
async fn recovering(daemon: &Daemon) -> bool {
    let response = daemon.send(read_recovery(LOOPBACK, &[])).await;
    assert_eq!(response.status(), StatusCode::OK);
    let read: api::HubRecoveryDto = serde_json::from_value(json(response).await).unwrap();
    read.recovering
}

/// The page reads whether the hub is in recovery mode, and a person ends
/// it with a step-up confirmed as an approval's is; a second end, or one on
/// a hub not in recovery mode, changes nothing (decision 137).
#[tokio::test]
async fn on_loopback_the_fingerprint_ends_recovery_mode_the_page_reads() {
    let daemon = Daemon::hub(false);
    let fingerprint = daemon.fingerprint().await;
    assert!(!recovering(&daemon).await);
    into_recovery(&daemon).await;
    assert!(recovering(&daemon).await);
    let ended = daemon.send(end_recovery(LOOPBACK, &[], &fingerprint)).await;
    assert_eq!(ended.status(), StatusCode::NO_CONTENT);
    assert!(!recovering(&daemon).await);
    let again = daemon.send(end_recovery(LOOPBACK, &[], &fingerprint)).await;
    assert_eq!(again.status(), StatusCode::NO_CONTENT);
    assert!(!recovering(&daemon).await);
}

/// Ending recovery mode is confirmed as an approval is: refused beyond
/// loopback while sign-in is off, refused with a wrong fingerprint or a
/// body the hub can't read, and the hub stays in recovery mode.
#[tokio::test]
async fn recovery_mode_ends_only_with_a_step_up_that_holds() {
    let daemon = Daemon::hub(false);
    let fingerprint = daemon.fingerprint().await;
    into_recovery(&daemon).await;
    assert_eq!(
        refusal(daemon.send(end_recovery(REMOTE, &[], &fingerprint)).await).await,
        (StatusCode::FORBIDDEN, "pairing-needs-sign-in".to_owned())
    );
    let wrong = if fingerprint == "0000-0000-0000-0000-0000" {
        "1111-1111-1111-1111-1111"
    } else {
        "0000-0000-0000-0000-0000"
    };
    assert_eq!(
        refusal(daemon.send(end_recovery(LOOPBACK, &[], wrong)).await).await,
        (StatusCode::FORBIDDEN, "step-up-failed".to_owned())
    );
    let unreadable = build(
        Method::POST,
        api::HUB_RECOVERY_CONFIRMATION_PATH,
        LOOPBACK,
        &[],
        "{}",
    );
    assert_eq!(
        refusal(daemon.send(unreadable).await).await,
        (StatusCode::BAD_REQUEST, "invalid-body".to_owned())
    );
    assert!(recovering(&daemon).await);
}

/// With sign-in on, only a session reads or ends recovery mode, and it
/// confirms with the password from anywhere; an API token with every
/// permission does neither.
#[tokio::test]
async fn with_sign_in_on_only_a_session_reads_or_ends_recovery_mode() {
    let daemon = Daemon::hub(true);
    daemon.pairing.as_ref().unwrap().hub_key().await.unwrap();
    into_recovery(&daemon).await;
    assert_eq!(
        daemon.send(read_recovery(LOOPBACK, &[])).await.status(),
        StatusCode::UNAUTHORIZED
    );
    let created = daemon
        .access
        .as_ref()
        .unwrap()
        .create_api_token(
            ApiTokenLabel::new("assistant".to_owned()).unwrap(),
            TokenPermissions::new(Permission::ALL.iter().fold(Permissions::NONE, |held, row| {
                held.with(*row, Some(row.level())).unwrap()
            }))
            .unwrap(),
        )
        .await
        .unwrap();
    let bearer = [("authorization", format!("Bearer {}", created.text.expose()))];
    for request in [
        read_recovery(LOOPBACK, &bearer),
        end_recovery(LOOPBACK, &bearer, PASSWORD),
    ] {
        assert_eq!(
            refusal(daemon.send(request).await).await,
            (StatusCode::FORBIDDEN, "api-token-permission".to_owned())
        );
    }
    let session = daemon.signed_in().await;
    let wrong = daemon.send(end_recovery(REMOTE, &session, "not-it")).await;
    assert_eq!(
        refusal(wrong).await,
        (StatusCode::FORBIDDEN, "step-up-failed".to_owned())
    );
    let read = daemon.send(read_recovery(REMOTE, &session)).await;
    let read: api::HubRecoveryDto = serde_json::from_value(json(read).await).unwrap();
    assert!(read.recovering);
    let peer = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 12));
    let ended = daemon.send(end_recovery(peer, &session, PASSWORD)).await;
    assert_eq!(ended.status(), StatusCode::NO_CONTENT);
    let read = daemon.send(read_recovery(REMOTE, &session)).await;
    let read: api::HubRecoveryDto = serde_json::from_value(json(read).await).unwrap();
    assert!(!read.recovering);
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

/// A run or a cancel no live machine takes is refused at once by its
/// code, and a body or path that isn't one by its own (decision 176).
#[tokio::test]
async fn a_command_no_live_machine_takes_is_refused_by_its_code() {
    let daemon = Daemon::hub(false);
    let unknown = agent(2, "laptop", true, now());
    assert_eq!(
        refusal(daemon.send(run(LOOPBACK, &[], &unknown, "photos")).await).await,
        (StatusCode::NOT_FOUND, "machine-unknown".to_owned())
    );
    let machine = agent(1, "macbook", true, now());
    daemon.registry.hold(machine.clone());
    for request in [
        run(LOOPBACK, &[], &machine, "photos"),
        cancel(LOOPBACK, &[], &machine),
    ] {
        assert_eq!(
            refusal(daemon.send(request).await).await,
            (StatusCode::CONFLICT, "machine-offline".to_owned())
        );
    }
    let (machine, _older) = live(&daemon, None).await;
    assert_eq!(
        refusal(daemon.send(run(LOOPBACK, &[], &machine, "photos")).await).await,
        (
            StatusCode::CONFLICT,
            "machine-commands-unsupported".to_owned()
        )
    );
    let (machine, _newer) = live(&daemon, Some(Accepts::none())).await;
    assert_eq!(
        refusal(daemon.send(cancel(LOOPBACK, &[], &machine)).await).await,
        (StatusCode::CONFLICT, "machine-commands-off".to_owned())
    );
    for body in [r#"{"plan":"no such plan!"}"#, r#"{"plan":"a","b":1}"#, ""] {
        let path = api::machine_runs_path(&machine.agent_id.as_uuid().to_string());
        let bad = build(Method::POST, &path, LOOPBACK, &[], body);
        assert_eq!(
            refusal(daemon.send(bad).await).await,
            (StatusCode::BAD_REQUEST, "invalid-body".to_owned()),
            "{body:?}"
        );
    }
    let path = api::machine_cancel_path(&machine.agent_id.as_uuid().to_string(), "nightly");
    assert_eq!(
        refusal(
            daemon
                .send(build(Method::POST, &path, LOOPBACK, &[], ""))
                .await
        )
        .await,
        (StatusCode::NOT_FOUND, "operation-unknown".to_owned())
    );
}

/// A run sent to a live machine that doesn't answer in 20 seconds is
/// answered `machine-no-answer`: whether it ran is unknown (decision 176).
#[tokio::test]
async fn a_live_machine_that_doesnt_answer_in_20_seconds_is_no_answer() {
    use futures::StreamExt as _;

    let daemon = Daemon::hub(false);
    let (machine, mut queue) = live(&daemon, Some(Accepts::all())).await;
    let asked = daemon.send(run(LOOPBACK, &[], &machine, "photos"));
    let waited = async {
        let sent = queue.next().await.expect("the hub sent the command");
        let payload = api::sync::RunPlanPayload::from_bytes(&sent.payload).unwrap();
        assert_eq!(payload.plan_id, "photos");
        assert_eq!(payload.session, None, "sign-in is off: no session asked");
        daemon.clock.advance(domain::fleet::COMMAND_ANSWER_WITHIN);
    };
    let (response, ()) = answered_within(asked, waited).await;
    assert_eq!(
        refusal(response).await,
        (StatusCode::GATEWAY_TIMEOUT, "machine-no-answer".to_owned())
    );
}

/// Beyond loopback with sign-in off no command is sent; with sign-in on
/// only a session sends one, with its CSRF token, and the machine hears
/// which session asked, never a token (decision 176, I4).
#[tokio::test]
async fn only_a_session_sends_a_machine_a_command() {
    use futures::StreamExt as _;

    let off = Daemon::hub(false);
    let (machine, mut queue) = live(&off, Some(Accepts::all())).await;
    assert_eq!(
        refusal(off.send(run(REMOTE, &[], &machine, "photos")).await).await,
        (StatusCode::FORBIDDEN, "pairing-needs-sign-in".to_owned())
    );
    assert!(queue.try_recv().is_err(), "nothing was sent");
    let on = Daemon::hub(true);
    let (machine, mut queue) = live(&on, Some(Accepts::all())).await;
    let unsigned = on.send(run(LOOPBACK, &[], &machine, "photos")).await;
    assert_eq!(unsigned.status(), StatusCode::UNAUTHORIZED);
    let created = on
        .access
        .as_ref()
        .unwrap()
        .create_api_token(
            ApiTokenLabel::new("assistant".to_owned()).unwrap(),
            TokenPermissions::new(Permission::ALL.iter().fold(Permissions::NONE, |held, row| {
                held.with(*row, Some(row.level())).unwrap()
            }))
            .unwrap(),
        )
        .await
        .unwrap();
    let bearer = [("authorization", format!("Bearer {}", created.text.expose()))];
    assert_eq!(
        refusal(on.send(run(LOOPBACK, &bearer, &machine, "photos")).await).await,
        (StatusCode::FORBIDDEN, "api-token-permission".to_owned())
    );
    let session = on.signed_in().await;
    let cookie_only = [session[0].clone()];
    assert_eq!(
        refusal(on.send(cancel(REMOTE, &cookie_only, &machine)).await).await,
        (StatusCode::FORBIDDEN, "csrf-token-invalid".to_owned())
    );
    assert!(queue.try_recv().is_err(), "nothing was sent");
    let asked = on.send(run(REMOTE, &session, &machine, "photos"));
    let waited = async {
        let sent = queue.next().await.expect("the hub sent the command");
        let payload = api::sync::RunPlanPayload::from_bytes(&sent.payload).unwrap();
        let tag = payload.session.expect("the session that asked");
        assert!(domain::access::SessionTag::parse(&tag).is_ok(), "{tag}");
        assert!(!session[0].1.contains(&tag) && !session[1].1.contains(&tag));
        on.clock.advance(domain::fleet::COMMAND_ANSWER_WITHIN);
    };
    let (response, ()) = answered_within(asked, waited).await;
    assert_eq!(response.status(), StatusCode::GATEWAY_TIMEOUT);
}

/// `asked` and `waited` run together, for at most 5 seconds.
async fn answered_within(
    asked: impl Future<Output = Response>,
    waited: impl Future<Output = ()>,
) -> (Response, ()) {
    tokio::time::timeout(
        std::time::Duration::from_secs(5),
        futures::future::join(asked, waited),
    )
    .await
    .expect("the route answered within 5 seconds")
}

/// A run of a plan on a machine offline names the plan and its next run on
/// its schedule, as the machine last reported them (decision 176).
#[tokio::test]
async fn a_run_on_a_machine_offline_names_the_plans_next_run() {
    use domain::fleet::{PlansReport, ReportedPlan};

    let daemon = Daemon::hub(false);
    let machine = agent(1, "macbook", true, now());
    daemon.registry.hold(machine.clone());
    let next = now() + domain::SignedDuration::from_hours(1);
    let plans = PlansReport::of(vec![ReportedPlan {
        plan: domain::PlanId::parse("photos").unwrap(),
        last: None,
        last_success: None,
        next_run: EpochSeconds::from_timestamp(next),
        overdue: None,
    }]);
    daemon
        .inbox
        .keep_plans(machine.agent_id, &plans)
        .await
        .unwrap();
    let response = daemon.send(run(LOOPBACK, &[], &machine, "photos")).await;
    assert_eq!(response.status(), StatusCode::CONFLICT);
    let refused: api::ErrorDto = serde_json::from_value(json(response).await).unwrap();
    assert_eq!(refused.code, ErrorCode::MachineOfflineNextRun);
    assert_eq!(
        refused.args,
        [
            ("plan".to_owned(), api::MsgArg::Text("photos".to_owned())),
            (
                "next-run".to_owned(),
                api::MsgArg::Timestamp {
                    utc_ms: next.as_millisecond(),
                    zone: None,
                },
            ),
        ]
        .into_iter()
        .collect()
    );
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
    let identity = Arc::new(InMemoryIdentity::default());
    let agent = AgentId::from_uuid(Uuid::from_u128(1));
    let hostname = Hostname::parse("laptop").unwrap();
    let machine = AgentPairing::new(
        identity.clone(),
        Arc::new(FakeSigning),
        Arc::new(SeededRandom::new(9)),
        Arc::new(app::fakes::InMemoryLeaseCache::default()),
        Arc::new(app::fakes::FakeClock::new(
            domain::Timestamp::from_second(1_800_000_000).unwrap(),
        )),
    );
    PairWithHub::new(machine, connector.clone())
        .pair(token, agent, hostname.clone(), None)
        .await
        .unwrap();
    let waiting = daemon.registry.agent(agent).await.unwrap().unwrap();
    pairing.approve(&waiting).await.unwrap().unwrap();
    let machine_clock = Arc::new(FakeClock::new(now()));
    let (_, mut channel) = ConnectToHub::new(
        identity,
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
        Arc::new(app::fakes::InMemoryConfigStore::new()),
        Arc::new(app::fakes::InMemoryCommandLedger::default()),
        Arc::new(Runs),
        machine_clock,
    );
    let record = daemon.registry.agent(agent).await.unwrap().unwrap();
    (record, channel, answers)
}

/// A run on a live machine that starts its backup is `202 Accepted` with
/// that backup, and a cancel of it that the machine makes is `200` with it
/// (decision 176).
#[tokio::test]
async fn a_live_machine_starts_and_cancels_the_backup_the_page_asks_for() {
    let daemon = Daemon::hub(false);
    let (machine, mut channel, answers) = answering_machine(&daemon).await;
    let operation = backup().as_uuid().hyphenated().to_string();
    for (request, status) in [
        (run(LOOPBACK, &[], &machine, "photos"), StatusCode::ACCEPTED),
        (cancel(LOOPBACK, &[], &machine), StatusCode::OK),
    ] {
        let (response, answered) = tokio::time::timeout(
            std::time::Duration::from_secs(5),
            futures::future::join(daemon.send(request), answers.answer_next(&mut channel)),
        )
        .await
        .expect("the route answered within 5 seconds");
        answered.unwrap();
        assert_eq!(response.status(), status);
        let done: api::MachineCommandDoneDto =
            serde_json::from_value(json(response).await).unwrap();
        assert_eq!(done.operation, operation);
    }
}

/// The dashboard's answer says when the hub read it, on the hub's clock,
/// so a page counts `review-at` from that instant rather than from its
/// own clock (decision 198).
#[tokio::test]
async fn the_dashboards_answer_says_when_the_hub_read_it() {
    let daemon = Daemon::hub(false);
    let response = daemon
        .send(build(
            Method::GET,
            api::HUB_DASHBOARD_PATH,
            LOOPBACK,
            &[],
            "",
        ))
        .await;
    assert_eq!(response.status(), StatusCode::OK);
    let wire = json(response).await;
    assert_eq!(
        wire.get("read-at").and_then(serde_json::Value::as_str),
        Some(now().to_string().as_str())
    );
}

/// Machine `n`, paired with the token whose text is `token`, through the
/// daemon's hub.
async fn pair_with(daemon: &Daemon, token: &str, n: u8, hostname: &str) -> AgentRecord {
    let token = domain::fleet::PairingToken::parse(token).unwrap();
    let agent_id = AgentId::from_uuid(Uuid::from_bytes([n; 16]));
    let pairing = app::pairing::AgentPairing::new(
        Arc::new(InMemoryIdentity::default()),
        Arc::new(FakeSigning),
        Arc::new(SeededRandom::new(9_000 + u64::from(n))),
        Arc::new(app::fakes::InMemoryLeaseCache::default()),
        clock(),
    );
    app::pairing::PairWithHub::new(
        pairing,
        Arc::new(app::fakes::LoopbackHubConnector::to(Arc::clone(
            daemon.pairing.as_ref().unwrap(),
        ))),
    )
    .pair(token, agent_id, Hostname::parse(hostname).unwrap(), None)
    .await
    .unwrap();
    daemon.registry.agent(agent_id).await.unwrap().unwrap()
}

#[tokio::test]
async fn the_password_that_made_a_token_approves_its_machine_in_that_session_alone() {
    let daemon = Daemon::hub(true);
    let session = daemon.signed_in().await;
    let made = daemon.send(make(LOOPBACK, &session, &ask(PASSWORD))).await;
    assert_eq!(made.status(), StatusCode::CREATED);
    let made: api::PairingTokenDto = serde_json::from_value(json(made).await).unwrap();
    let waiting = pair_with(&daemon, &made.token, 2, "laptop").await;
    // Another session has no sitting of its own, and leaves this one be.
    let other = daemon.signed_in().await;
    assert_eq!(
        refusal(daemon.send(approve(LOOPBACK, &other, &waiting, "")).await).await,
        (StatusCode::FORBIDDEN, "step-up-failed".to_owned())
    );
    let approved = daemon.send(approve(REMOTE, &session, &waiting, "")).await;
    assert_eq!(approved.status(), StatusCode::OK);
    let kept = daemon.registry.agent(waiting.agent_id).await.unwrap();
    assert!(kept.is_some_and(|kept| !kept.is_pending()));
}

fn open_kit(peer: IpAddr, headers: &[(&str, String)], confirmation: &str) -> Request {
    let body = serde_json::json!({ "confirmation": confirmation }).to_string();
    build(
        Method::POST,
        api::HUB_RECOVERY_KIT_PATH,
        peer,
        headers,
        &body,
    )
}

/// A signed-in session opens the Recovery Kit with the admin password,
/// from anywhere, and the answer holds the seed in 13 groups of four and
/// isn't cached; a wrong password, and an API token with every
/// permission, open nothing (decisions 120 and 121).
#[tokio::test]
async fn a_session_opens_the_recovery_kit_with_the_password_alone() {
    let daemon = Daemon::hub(true);
    let keys = daemon.pairing.as_ref().unwrap().keys().await.unwrap();
    let session = daemon.signed_in().await;
    let elsewhere = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 11));
    let mut from_https = session.to_vec();
    from_https.push(https_origin());
    let wrong = daemon
        .send(open_kit(elsewhere, &from_https, "not-it"))
        .await;
    assert_eq!(
        refusal(wrong).await,
        (StatusCode::FORBIDDEN, "step-up-failed".to_owned())
    );
    let opened = daemon.send(open_kit(REMOTE, &from_https, PASSWORD)).await;
    assert_eq!(opened.status(), StatusCode::OK);
    assert_eq!(
        opened.headers().get("cache-control").unwrap(),
        "no-store",
        "no cache keeps the seed"
    );
    let kit: api::RecoveryKitDto = serde_json::from_value(json(opened).await).unwrap();
    assert_eq!(kit.seed.len(), 13);
    assert!(kit.seed.iter().all(|group| group.len() == 4), "{kit:?}");
    assert_eq!(
        kit.recovery_key,
        Fingerprint::of_key(keys.recovery_key()).to_string()
    );
    assert_eq!(kit.hub_key, Fingerprint::of_key(keys.key()).to_string());
    assert_eq!(kit.made_at, "2027-01-15T08:00:00Z");
    assert_eq!(kit.recovery_number, 0);
    let created = daemon
        .access
        .as_ref()
        .unwrap()
        .create_api_token(
            ApiTokenLabel::new("assistant".to_owned()).unwrap(),
            TokenPermissions::new(Permission::ALL.iter().fold(Permissions::NONE, |held, row| {
                held.with(*row, Some(row.level())).unwrap()
            }))
            .unwrap(),
        )
        .await
        .unwrap();
    let bearer = [("authorization", format!("Bearer {}", created.text.expose()))];
    assert_eq!(
        refusal(daemon.send(open_kit(LOOPBACK, &bearer, PASSWORD)).await).await,
        (StatusCode::FORBIDDEN, "api-token-permission".to_owned())
    );
}

/// With sign-in off the kit is refused on loopback too, and over the
/// built-in TLS a session that didn't negotiate the hybrid key exchange
/// is refused while one that did opens it: only the command shows it then.
#[tokio::test]
async fn the_kit_is_the_commands_alone_with_sign_in_off_or_without_the_hybrid() {
    let off = Daemon::hub(false);
    let fingerprint = Fingerprint::of_key(&off.pairing.as_ref().unwrap().hub_key().await.unwrap());
    let refused = off
        .send(open_kit(LOOPBACK, &[], &fingerprint.to_string()))
        .await;
    assert_eq!(
        refusal(refused).await,
        (StatusCode::FORBIDDEN, "kit-command-only".to_owned())
    );
    let on = Daemon::hub(true);
    on.pairing.as_ref().unwrap().keys().await.unwrap();
    let session = on.signed_in().await;
    let mut classical = open_kit(LOOPBACK, &session, PASSWORD);
    classical
        .extensions_mut()
        .insert(crate::BuiltInTls { exporter: None });
    assert_eq!(
        refusal(on.send(classical).await).await,
        (StatusCode::FORBIDDEN, "kit-command-only".to_owned())
    );
    let hybrid = on
        .send(over_tls(open_kit(LOOPBACK, &session, PASSWORD)))
        .await;
    assert_eq!(hybrid.status(), StatusCode::OK);
}

/// Once the kit is confirmed the hub has no seed, and says so.
#[tokio::test]
async fn a_confirmed_kit_is_gone() {
    let daemon = Daemon::hub(true);
    let pairing = daemon.pairing.as_ref().unwrap();
    pairing.keys().await.unwrap();
    let session = daemon.signed_in().await;
    let first = daemon.send(open_kit(LOOPBACK, &session, PASSWORD)).await;
    assert_eq!(first.status(), StatusCode::OK);
    app::ports::Identity::forget_recovery_seed(&*daemon.identity)
        .await
        .unwrap();
    assert_eq!(
        refusal(daemon.send(open_kit(LOOPBACK, &session, PASSWORD)).await).await,
        (StatusCode::GONE, "recovery-kit-confirmed".to_owned())
    );
}

/// The `Origin` of a page served over HTTPS by the host the tests' requests
/// name.
fn https_origin() -> (&'static str, String) {
    ("origin", "https://127.0.0.1:8080".to_owned())
}

/// Without the built-in TLS, a request from beyond loopback that didn't
/// come from a page served over HTTPS, as through a proxy on this machine
/// serving plain HTTP, never carries the seed.
#[tokio::test]
async fn the_kit_never_crosses_plain_http_from_beyond_loopback() {
    let daemon = Daemon::hub(true);
    daemon.pairing.as_ref().unwrap().keys().await.unwrap();
    let session = daemon.signed_in().await;
    assert_eq!(
        refusal(daemon.send(open_kit(REMOTE, &session, PASSWORD)).await).await,
        (StatusCode::FORBIDDEN, "kit-command-only".to_owned())
    );
    let mut plain = session.to_vec();
    plain.push(("origin", "http://127.0.0.1:8080".to_owned()));
    assert_eq!(
        refusal(daemon.send(open_kit(REMOTE, &plain, PASSWORD)).await).await,
        (StatusCode::FORBIDDEN, "kit-command-only".to_owned())
    );
    let mut proxied = open_kit(LOOPBACK, &session, PASSWORD);
    proxied
        .headers_mut()
        .insert(HOST, "ladder.example".parse().unwrap());
    assert_eq!(
        refusal(daemon.send(proxied).await).await,
        (StatusCode::FORBIDDEN, "kit-command-only".to_owned())
    );
    assert_eq!(
        daemon
            .send(open_kit(LOOPBACK, &session, PASSWORD))
            .await
            .status(),
        StatusCode::OK,
        "on loopback the seed stays on this machine"
    );
    assert_eq!(
        daemon.kit_views.untold().await.map(|views| views.len()),
        Ok(1)
    );
}

/// A refused kit is refused before the password is read: a wrong one
/// counts nothing against the address's sign-in waits.
#[tokio::test]
async fn a_wrong_password_on_a_refused_kit_counts_in_no_wait() {
    let daemon = Daemon::hub(true);
    daemon.pairing.as_ref().unwrap().keys().await.unwrap();
    let session = daemon.signed_in().await;
    let peer = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 21));
    let mut classical = open_kit(peer, &session, "not-it");
    classical
        .extensions_mut()
        .insert(crate::BuiltInTls { exporter: None });
    assert_eq!(
        refusal(daemon.send(classical).await).await,
        (StatusCode::FORBIDDEN, "kit-command-only".to_owned())
    );
    app::ports::Identity::forget_recovery_seed(&*daemon.identity)
        .await
        .unwrap();
    assert_eq!(
        refusal(
            daemon
                .send(over_tls(open_kit(peer, &session, "not-it")))
                .await
        )
        .await,
        (StatusCode::GONE, "recovery-kit-confirmed".to_owned())
    );
    let made = daemon.send(make(peer, &session, &ask(PASSWORD))).await;
    assert_eq!(made.status(), StatusCode::CREATED, "no wait for {peer}");
}

/// A file of views that can't be read shows no kit, and the page says to
/// move it aside.
#[tokio::test]
async fn a_damaged_file_of_views_shows_no_kit_and_says_so() {
    let daemon = Daemon::hub(true);
    daemon.pairing.as_ref().unwrap().keys().await.unwrap();
    let session = daemon.signed_in().await;
    daemon
        .kit_views
        .refuse_writes(Some(app::ports::KitViewsError::Damaged));
    assert_eq!(
        refusal(daemon.send(open_kit(LOOPBACK, &session, PASSWORD)).await).await,
        (
            StatusCode::SERVICE_UNAVAILABLE,
            "recovery-kit-views-damaged".to_owned()
        )
    );
    daemon
        .kit_views
        .refuse_writes(Some(app::ports::KitViewsError::Unavailable {
            detail: "demo".to_owned(),
        }));
    assert_eq!(
        refusal(daemon.send(open_kit(LOOPBACK, &session, PASSWORD)).await).await,
        (
            StatusCode::SERVICE_UNAVAILABLE,
            "hub-unavailable".to_owned()
        )
    );
}

/// Asks which group of the seed the kit's confirmation wants.
fn ask_kit_group(peer: IpAddr, headers: &[(&str, String)]) -> Request {
    build(
        Method::POST,
        api::HUB_RECOVERY_KIT_GROUP_PATH,
        peer,
        headers,
        "",
    )
}

fn confirm_kit(
    peer: IpAddr,
    headers: &[(&str, String)],
    confirmation: &str,
    group: &str,
) -> Request {
    let body = serde_json::json!({ "confirmation": confirmation, "group": group }).to_string();
    build(
        Method::POST,
        api::HUB_RECOVERY_KIT_CONFIRMATION_PATH,
        peer,
        headers,
        &body,
    )
}

/// The group the daemon asks the session for, by its number.
async fn asked_group(daemon: &Daemon, peer: IpAddr, headers: &[(&str, String)]) -> u8 {
    let answer = daemon.send(ask_kit_group(peer, headers)).await;
    assert_eq!(answer.status(), StatusCode::OK);
    let wire = json(answer).await;
    let asked: api::KitGroupDto = serde_json::from_value(wire.clone()).unwrap();
    assert_eq!(asked.groups, 13, "{wire}");
    assert!((1..=13).contains(&asked.group), "{wire}");
    asked.group
}

/// Group `number` of the seed the daemon holds, as the kit shows it.
async fn seed_group(daemon: &Daemon, number: u8) -> String {
    let seed = app::ports::Identity::seed(&*daemon.identity, SeedFile::RecoverySeed)
        .await
        .unwrap()
        .expect("the seed is kept");
    domain::fleet::SeedText::of(&seed)
        .group(domain::fleet::SeedGroup::new(number).unwrap())
        .to_owned()
}

/// A group of four Crockford characters that isn't group `number`.
async fn not_seed_group(daemon: &Daemon, number: u8) -> &'static str {
    if seed_group(daemon, number).await == "ZZZZ" {
        "0000"
    } else {
        "ZZZZ"
    }
}

async fn seed_kept(daemon: &Daemon) -> bool {
    app::ports::Identity::seed(&*daemon.identity, SeedFile::RecoverySeed)
        .await
        .unwrap()
        .is_some()
}

/// The ask answers with the group's number alone, and the confirmation
/// takes the password again: the step-up that opened the kit isn't
/// reused. The right group, typed loosely, deletes the seed, and the kit
/// is then gone everywhere.
#[tokio::test]
async fn the_kit_is_confirmed_with_its_own_step_up_and_the_group_asked_for() {
    let daemon = Daemon::hub(true);
    daemon.pairing.as_ref().unwrap().keys().await.unwrap();
    let session = daemon.signed_in().await;
    let opened = daemon.send(open_kit(LOOPBACK, &session, PASSWORD)).await;
    assert_eq!(opened.status(), StatusCode::OK);
    let answer = daemon.send(ask_kit_group(LOOPBACK, &session)).await;
    let text = String::from_utf8(
        axum::body::to_bytes(answer.into_body(), usize::MAX)
            .await
            .unwrap()
            .to_vec(),
    )
    .unwrap();
    let asked: api::KitGroupDto = serde_json::from_str(&text).unwrap();
    let wire: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(
        wire.as_object().map(|fields| fields.len()),
        Some(2),
        "the answer holds the group's number and the count alone: {text}"
    );
    let right = seed_group(&daemon, asked.group).await;
    // Each from an address of its own, whose waits the failure starts.
    let mut from_https = session.to_vec();
    from_https.push(https_origin());
    for (n, password) in [(51, ""), (52, "not-it")] {
        let peer = IpAddr::V4(Ipv4Addr::new(192, 0, 2, n));
        assert_eq!(
            refusal(
                daemon
                    .send(confirm_kit(peer, &from_https, password, &right))
                    .await
            )
            .await,
            (StatusCode::FORBIDDEN, "step-up-failed".to_owned()),
            "{password:?}"
        );
    }
    assert!(seed_kept(&daemon).await);
    let (head, tail) = right.split_at_checked(2).unwrap();
    let loose = format!(" {head}-{tail} ").to_lowercase();
    let confirmed = daemon
        .send(confirm_kit(LOOPBACK, &session, PASSWORD, &loose))
        .await;
    assert_eq!(confirmed.status(), StatusCode::NO_CONTENT);
    assert!(!seed_kept(&daemon).await, "the seed file is gone");
    let told = daemon.kit_views.untold().await.unwrap();
    assert_eq!(
        told.last().map(|view| view.act),
        Some(domain::fleet::KitAct::Confirmed)
    );
    for request in [
        open_kit(LOOPBACK, &session, PASSWORD),
        ask_kit_group(LOOPBACK, &session),
        confirm_kit(LOOPBACK, &session, PASSWORD, &right),
    ] {
        assert_eq!(
            refusal(daemon.send(request).await).await,
            (StatusCode::GONE, "recovery-kit-confirmed".to_owned())
        );
    }
}

/// A wrong group deletes nothing, gets its own code, and makes the next
/// try from that address wait, as a wrong password does; a group not asked
/// of this session is refused as lapsed.
#[tokio::test]
async fn a_wrong_group_of_the_kit_deletes_nothing_and_shares_the_sign_in_waits() {
    let daemon = Daemon::hub(true);
    daemon.pairing.as_ref().unwrap().keys().await.unwrap();
    let session = daemon.signed_in().await;
    let other = daemon.signed_in().await;
    let peer = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 31));
    let mut headers = session.to_vec();
    headers.push(https_origin());
    let number = asked_group(&daemon, peer, &headers).await;
    let right = seed_group(&daemon, number).await;
    assert_eq!(
        refusal(
            daemon
                .send(confirm_kit(LOOPBACK, &other, PASSWORD, &right))
                .await
        )
        .await,
        (StatusCode::CONFLICT, "recovery-kit-group-lapsed".to_owned())
    );
    let wrong = not_seed_group(&daemon, number).await;
    assert_eq!(
        refusal(
            daemon
                .send(confirm_kit(peer, &headers, PASSWORD, wrong))
                .await
        )
        .await,
        (StatusCode::FORBIDDEN, "recovery-kit-group-wrong".to_owned())
    );
    assert!(seed_kept(&daemon).await);
    let (status, code) = refusal(
        daemon
            .send(confirm_kit(peer, &headers, PASSWORD, &right))
            .await,
    )
    .await;
    assert_eq!(
        (status, code.as_str()),
        (StatusCode::TOO_MANY_REQUESTS, "sign-in-wait"),
        "the wrong group made the address wait"
    );
    assert!(seed_kept(&daemon).await);
    assert_eq!(daemon.kit_views.untold().await, Ok(vec![]));
    // The wait is the address's: the session's group stands elsewhere.
    let confirmed = daemon
        .send(confirm_kit(LOOPBACK, &session, PASSWORD, &right))
        .await;
    assert_eq!(confirmed.status(), StatusCode::NO_CONTENT);
    assert!(!seed_kept(&daemon).await);
}

/// The confirmation is refused with `kit-command-only` where the kit is:
/// with sign-in off, over the built-in TLS without the hybrid key
/// exchange, and in plain HTTP from beyond loopback, before the password
/// is read, and always to an API token; it works after the 7 days, since
/// it shows no seed.
#[tokio::test]
async fn the_confirmation_is_the_commands_alone_where_the_kit_is() {
    let off = Daemon::hub(false);
    let fingerprint = Fingerprint::of_key(&off.pairing.as_ref().unwrap().hub_key().await.unwrap());
    for request in [
        ask_kit_group(LOOPBACK, &[]),
        confirm_kit(LOOPBACK, &[], &fingerprint.to_string(), "0000"),
    ] {
        assert_eq!(
            refusal(off.send(request).await).await,
            (StatusCode::FORBIDDEN, "kit-command-only".to_owned())
        );
    }
    let daemon = Daemon::hub(true);
    daemon.pairing.as_ref().unwrap().keys().await.unwrap();
    let session = daemon.signed_in().await;
    daemon.clock.advance(domain::fleet::KIT_IN_BROWSER_FOR);
    let number = asked_group(&daemon, LOOPBACK, &session).await;
    let right = seed_group(&daemon, number).await;
    let classical = |request: Request| {
        let mut request = request;
        request
            .extensions_mut()
            .insert(crate::BuiltInTls { exporter: None });
        request
    };
    let peer = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 41));
    for request in [
        classical(ask_kit_group(LOOPBACK, &session)),
        classical(confirm_kit(peer, &session, "not-it", &right)),
        ask_kit_group(REMOTE, &session),
        confirm_kit(peer, &session, "not-it", &right),
        confirm_kit(peer, &session, "not-it", &right),
    ] {
        assert_eq!(
            refusal(daemon.send(request).await).await,
            (StatusCode::FORBIDDEN, "kit-command-only".to_owned())
        );
    }
    assert!(seed_kept(&daemon).await);
    // An API token with every permission neither asks for the group nor
    // confirms the kit: both are a session's alone.
    let created = daemon
        .access
        .as_ref()
        .unwrap()
        .create_api_token(
            ApiTokenLabel::new("assistant".to_owned()).unwrap(),
            TokenPermissions::new(Permission::ALL.iter().fold(Permissions::NONE, |held, row| {
                held.with(*row, Some(row.level())).unwrap()
            }))
            .unwrap(),
        )
        .await
        .unwrap();
    let bearer = [("authorization", format!("Bearer {}", created.text.expose()))];
    for request in [
        ask_kit_group(LOOPBACK, &bearer),
        confirm_kit(LOOPBACK, &bearer, PASSWORD, "0000"),
    ] {
        assert_eq!(
            refusal(daemon.send(request).await).await,
            (StatusCode::FORBIDDEN, "api-token-permission".to_owned())
        );
    }
    assert!(seed_kept(&daemon).await);
    let confirmed = daemon
        .send(over_tls(confirm_kit(LOOPBACK, &session, PASSWORD, &right)))
        .await;
    assert_eq!(
        confirmed.status(),
        StatusCode::NO_CONTENT,
        "after the 7 days, over the hybrid key exchange"
    );
    assert!(!seed_kept(&daemon).await);
}
