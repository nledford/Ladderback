//! Tests of opening and confirming the Recovery Kit.

use super::*;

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
    let from_https = signed_in_over_https(&daemon).await;
    let elsewhere = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 11));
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

/// A session signed in from a page served over HTTPS, as through a proxy
/// that serves HTTPS, and that page's `Origin`, which a browser sends on
/// each of its requests but a same-origin GET.
async fn signed_in_over_https(daemon: &Daemon) -> Vec<(&'static str, String)> {
    let mut headers = daemon.signed_in_with(&[https_origin()]).await.to_vec();
    headers.push(https_origin());
    headers
}

/// Behind a proxy that serves HTTPS, the page's GET of how the kit stands
/// carries no `Origin`, as no same-origin GET does: the hub judges the
/// connection by the session's sign-in, from a page served over HTTPS, so
/// the state offers the kit and its confirmation, and the kit opens. A
/// session signed in over plain HTTP is offered neither and opens nothing,
/// whatever `Origin` its asks carry, so the state and the asks agree.
#[tokio::test]
async fn behind_an_https_proxy_the_kit_is_judged_by_the_sessions_sign_in() {
    let daemon = Daemon::hub(true);
    daemon.pairing.as_ref().unwrap().keys().await.unwrap();
    let secure = signed_in_over_https(&daemon).await;
    let read = |headers: &[(&str, String)]| {
        let no_origin: Vec<_> = headers
            .iter()
            .filter(|(name, _)| *name != "origin")
            .cloned()
            .collect();
        build(
            Method::GET,
            api::HUB_RECOVERY_KIT_PATH,
            REMOTE,
            &no_origin,
            "",
        )
    };
    let state: api::RecoveryKitStateDto =
        serde_json::from_value(json(daemon.send(read(&secure)).await).await).unwrap();
    assert_eq!(
        (state.shown, state.confirms),
        (api::KitShownDto::Here, true)
    );
    assert_eq!(
        daemon
            .send(open_kit(REMOTE, &secure, PASSWORD))
            .await
            .status(),
        StatusCode::OK
    );
    let mut plain = daemon.signed_in().await.to_vec();
    plain.push(https_origin());
    let state: api::RecoveryKitStateDto =
        serde_json::from_value(json(daemon.send(read(&plain)).await).await).unwrap();
    assert_eq!(
        (state.shown, state.confirms),
        (api::KitShownDto::Connection, false)
    );
    assert_eq!(
        refusal(daemon.send(open_kit(REMOTE, &plain, PASSWORD)).await).await,
        (StatusCode::FORBIDDEN, "kit-command-only".to_owned())
    );
}

#[tokio::test]
async fn a_proxy_sessions_secure_cookie_does_not_prove_the_recovery_kit_transport() {
    let daemon = Daemon::hub(true);
    let pairing = daemon.pairing.unwrap();
    pairing.keys().await.unwrap();
    let access = daemon.access.unwrap();
    let session = access.sign_in_from_proxy().await.unwrap();
    let headers = [
        (
            "cookie",
            format!("__Host-ladderback-session={}", session.token.to_text()),
        ),
        ("x-csrf-token", session.csrf.to_text()),
        ("remote-user", "demo-admin".to_owned()),
    ];
    let mut state = test_state();
    state.sign_in = SignIn::On(access);
    state.sync = SyncHub::serving(pairing);
    let proxy = crate::ProxyAuth::new("demo-admin".to_owned(), 1000).unwrap();
    let checks = RequestChecks::new(ALLOWED_HOSTS.map(str::to_owned)).with_proxy_auth(proxy);
    let mut request = open_kit(REMOTE, &headers, PASSWORD);
    request
        .extensions_mut()
        .insert(crate::ProxyPeer { uid: 1000 });
    let response = router(Arc::new(NoUi), checks, state)
        .oneshot(request)
        .await
        .unwrap();
    assert_eq!(
        refusal(response).await,
        (StatusCode::FORBIDDEN, "kit-command-only".to_owned())
    );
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

/// Asks for the kit's Download, which takes no body.
fn download_kit(peer: IpAddr, headers: &[(&str, String)]) -> Request {
    build(
        Method::POST,
        api::HUB_RECOVERY_KIT_DOWNLOAD_PATH,
        peer,
        headers,
        "",
    )
}

/// The kit's Download asks for no password of its own: the session whose
/// step-up opened the kit gets it, recorded as a view, and the answer is
/// `204` with no body, `no-store`, and none of the seed in any header. No
/// file is sent, so there is no `Content-Disposition`: the page makes the
/// file from the kit it shows. A session that didn't open the kit, and a
/// hub with sign-in off, get no Download (decisions 120 and 121).
#[tokio::test]
async fn the_kits_download_is_recorded_and_answered_with_none_of_the_seed() {
    let daemon = Daemon::hub(true);
    daemon.pairing.as_ref().unwrap().keys().await.unwrap();
    let session = daemon.signed_in().await;
    assert_eq!(
        refusal(daemon.send(download_kit(LOOPBACK, &session)).await).await,
        (StatusCode::FORBIDDEN, "recovery-kit-not-open".to_owned()),
        "not opened yet"
    );
    let opened = daemon.send(open_kit(LOOPBACK, &session, PASSWORD)).await;
    assert_eq!(opened.status(), StatusCode::OK);
    let kit: api::RecoveryKitDto = serde_json::from_value(json(opened).await).unwrap();
    let downloaded = daemon.send(download_kit(LOOPBACK, &session)).await;
    assert_eq!(downloaded.status(), StatusCode::NO_CONTENT);
    assert_eq!(
        downloaded.headers().get("cache-control").unwrap(),
        "no-store"
    );
    assert!(downloaded.headers().get("content-disposition").is_none());
    let whole = kit.seed.concat();
    for (name, value) in downloaded.headers() {
        let value = String::from_utf8_lossy(value.as_bytes()).to_uppercase();
        let bare: String = value.chars().filter(char::is_ascii_alphanumeric).collect();
        assert!(!bare.contains(&whole), "{name} holds the seed");
        for group in &kit.seed {
            assert!(!value.contains(group.as_str()), "{name} holds a group");
        }
    }
    let body = axum::body::to_bytes(downloaded.into_body(), usize::MAX)
        .await
        .unwrap();
    assert!(body.is_empty(), "{body:?}");
    let state = daemon
        .send(build(
            Method::GET,
            api::HUB_RECOVERY_KIT_PATH,
            LOOPBACK,
            &session,
            "",
        ))
        .await;
    let state: api::RecoveryKitStateDto = serde_json::from_value(json(state).await).unwrap();
    assert_eq!(
        state.last_view.map(|view| view.way),
        Some(api::KitWayDto::Download)
    );
    let another = daemon.signed_in().await;
    assert_eq!(
        refusal(daemon.send(download_kit(LOOPBACK, &another)).await).await,
        (StatusCode::FORBIDDEN, "recovery-kit-not-open".to_owned()),
        "another session"
    );
    let off = Daemon::hub(false);
    off.pairing.as_ref().unwrap().keys().await.unwrap();
    assert_eq!(
        refusal(off.send(download_kit(LOOPBACK, &[])).await).await,
        (StatusCode::FORBIDDEN, "kit-command-only".to_owned())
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
    let session = signed_in_over_https(&daemon).await;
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
    let from_https = session.clone();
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
    let session = signed_in_over_https(&daemon).await;
    let other = daemon.signed_in().await;
    let peer = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 31));
    let headers = session.clone();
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

/// How the kit stands is read with no step-up and isn't cached: it says
/// the kit waits, whether this page may show and confirm it, and names its
/// last view, from where; it holds none of the seed. A page from beyond
/// loopback over plain HTTP may do neither, and with sign-in off only the
/// command does.
#[tokio::test]
async fn how_the_kit_stands_is_read_with_its_last_view_and_none_of_the_seed() {
    let daemon = Daemon::hub(true);
    daemon.pairing.as_ref().unwrap().keys().await.unwrap();
    let session = daemon.signed_in().await;
    let read = |peer, headers: &[(&str, String)]| {
        build(Method::GET, api::HUB_RECOVERY_KIT_PATH, peer, headers, "")
    };
    let before = daemon.send(read(LOOPBACK, &session)).await;
    assert_eq!(before.status(), StatusCode::OK);
    assert_eq!(before.headers().get("cache-control").unwrap(), "no-store");
    let state: api::RecoveryKitStateDto = serde_json::from_value(json(before).await).unwrap();
    assert_eq!(
        state,
        api::RecoveryKitStateDto {
            shown: api::KitShownDto::Here,
            confirms: true,
            last_view: None,
            views_damaged: false,
        }
    );
    let from_https = signed_in_over_https(&daemon).await;
    let opened = daemon.send(open_kit(REMOTE, &from_https, PASSWORD)).await;
    assert_eq!(opened.status(), StatusCode::OK);
    let kit: api::RecoveryKitDto = serde_json::from_value(json(opened).await).unwrap();
    let after = daemon.send(read(REMOTE, &from_https)).await;
    let text = String::from_utf8(
        after
            .into_body()
            .collect()
            .await
            .unwrap()
            .to_bytes()
            .to_vec(),
    )
    .unwrap();
    for group in &kit.seed {
        assert!(!text.contains(group.as_str()), "{text}");
    }
    let state: api::RecoveryKitStateDto = serde_json::from_str(&text).unwrap();
    assert_eq!(
        state.last_view,
        Some(api::KitViewDto {
            way: api::KitWayDto::Page,
            at: app::ports::Clock::now(daemon.clock.as_ref()).to_string(),
            user: None,
            peer: Some(REMOTE.to_string()),
        })
    );
    assert!(
        state.shown == api::KitShownDto::Here && state.confirms,
        "{state:?}"
    );
    let plain = daemon.send(read(REMOTE, &session)).await;
    let state: api::RecoveryKitStateDto = serde_json::from_value(json(plain).await).unwrap();
    assert_eq!(
        (state.shown, state.confirms),
        (api::KitShownDto::Connection, false)
    );
    let off = Daemon::hub(false);
    off.pairing.as_ref().unwrap().keys().await.unwrap();
    let state: api::RecoveryKitStateDto =
        serde_json::from_value(json(off.send(read(LOOPBACK, &[])).await).await).unwrap();
    assert_eq!(
        state,
        api::RecoveryKitStateDto {
            shown: api::KitShownDto::SignInOff,
            confirms: false,
            last_view: None,
            views_damaged: false,
        }
    );
    daemon.clock.advance(domain::fleet::KIT_IN_BROWSER_FOR);
    let lapsed: api::RecoveryKitStateDto =
        serde_json::from_value(json(daemon.send(read(LOOPBACK, &session)).await).await).unwrap();
    assert_eq!(
        (lapsed.shown, lapsed.confirms),
        (api::KitShownDto::Lapsed, true)
    );
    app::ports::Identity::forget_recovery_seed(&*daemon.identity)
        .await
        .unwrap();
    let confirmed: api::RecoveryKitStateDto =
        serde_json::from_value(json(daemon.send(read(LOOPBACK, &session)).await).await).unwrap();
    assert_eq!(
        (confirmed.shown, confirmed.confirms),
        (api::KitShownDto::Confirmed, false)
    );
}

/// The command's view names its operating-system user and no address.
#[test]
fn the_commands_view_names_its_user_and_no_address() {
    let at = domain::Timestamp::from_second(1_800_000_000).unwrap();
    let view = domain::fleet::KitView {
        act: domain::fleet::KitAct::Viewed,
        way: domain::fleet::KitWay::Command,
        at,
        viewer: domain::fleet::KitViewer::OsUser(domain::fleet::OsUserName::parse("nick").unwrap()),
        peer: None,
    };
    assert_eq!(
        super::super::kit_view_dto(&view),
        api::KitViewDto {
            way: api::KitWayDto::Command,
            at: "2027-01-15T08:00:00Z".to_owned(),
            user: Some("nick".to_owned()),
            peer: None,
        }
    );
    let download = domain::fleet::KitView {
        way: domain::fleet::KitWay::Download,
        viewer: domain::fleet::KitViewer::Admin,
        peer: Some(REMOTE),
        ..view
    };
    assert_eq!(
        super::super::kit_view_dto(&download).way,
        api::KitWayDto::Download
    );
}
