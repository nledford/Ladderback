//! Tests of the hub's certificate offers and of the pairing tokens it makes, lists and revokes.

use super::*;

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
        (Method::POST, api::HUB_RECOVERY_KIT_DOWNLOAD_PATH.to_owned()),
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
