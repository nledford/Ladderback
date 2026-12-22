use domain::fleet::Hostname;
use domain::notifications::{Attempt, Event, EventKind, Ping};
use domain::planning::Locale;
use domain::{OperationId, PlanId, RepositoryAlias, Timestamp, Uuid};

use super::*;

const OPERATION: u128 = 0x0193_0000_0000_7000_8000_0000_0000_0001;

fn localizer() -> Localizer {
    Localizer::new(&["en-US".parse().expect("a locale")]).with_isolation(false)
}

fn event(kind: EventKind) -> Event {
    Event {
        kind,
        operation: Some(OperationId::from_uuid(Uuid::from_u128(OPERATION))),
        plan: PlanId::parse("demo-plan").ok(),
        repository: RepositoryAlias::parse("demo-repo").ok(),
        at: Timestamp::from_second(1_800_000_000).expect("a time"),
        codes: vec!["operation-failed"],
        attempt: (kind == EventKind::BackupRetrying).then_some(Attempt { number: 2, of: 3 }),
        machine: None,
        holder: None,
        kit_view: None,
        fork: None,
    }
}

#[test]
fn a_server_on_the_local_network_over_plain_http_is_an_address() {
    for url in [
        "http://10.0.0.2:8080/demo-topic",
        "http://192.168.1.20/demo-topic",
        "http://ntfy.home.arpa/demo-topic",
        "http://127.0.0.1:2586/demo-topic",
        "https://ntfy.example.com/demo-topic",
    ] {
        assert_eq!(address(url).map(|url| url.to_string()), Ok(url.to_owned()));
    }
}

#[test]
fn a_url_that_is_not_http_with_a_host_is_no_address() {
    for url in [
        "ftp://127.0.0.1/demo",
        "file:///etc/hosts",
        "not a url",
        "",
        "http://",
    ] {
        assert_eq!(address(url), Err(NotifyError::InvalidAddress), "{url:?}");
    }
}

#[test]
fn a_url_longer_than_8_kib_is_no_address() {
    // Technical design §11: a URL longer than 8 KiB is not sent to.
    let base = "https://ntfy.example.com/";
    let longest = format!("{base}{}", "a".repeat(8 * 1024 - base.len()));
    assert_eq!(longest.len(), MAX_URL_BYTES);
    assert!(address(&longest).is_ok(), "an 8 KiB URL is taken");
    let longer = format!("{longest}a");
    assert_eq!(address(&longer), Err(NotifyError::InvalidAddress));
}

#[test]
fn only_a_success_status_is_a_delivery() {
    for code in [200, 201, 204, 299] {
        assert_eq!(status(code), Ok(()), "{code}");
    }
    for code in [100, 199, 300, 301, 307, 400, 404, 500] {
        assert_eq!(
            status(code),
            Err(NotifyError::Rejected { status: code }),
            "{code}"
        );
    }
}

#[test]
fn a_check_is_pinged_at_its_url_or_at_start_or_fail_of_it() {
    let check = |text: &str| Url::parse(text).expect("a URL");
    let pinged = |text: &str, ping| ping_url(check(text), ping).to_string();
    let base = "https://hc.example.com/ping/demo-check";
    assert_eq!(pinged(base, Ping::Success), base);
    assert_eq!(pinged(base, Ping::Start), format!("{base}/start"));
    assert_eq!(pinged(base, Ping::Fail), format!("{base}/fail"));
    assert_eq!(
        pinged(&format!("{base}/"), Ping::Fail),
        format!("{base}/fail")
    );
    assert_eq!(
        pinged(&format!("{base}?create=1"), Ping::Start),
        format!("{base}/start?create=1")
    );
}

#[test]
fn a_webhook_is_posted_every_fact_of_the_event() {
    let body = webhook_body(&event(EventKind::BackupFailed), "demo text");
    assert_eq!(
        body,
        serde_json::json!({
            "event": "backup.failed",
            "message": "demo text",
            "operation": "01930000-0000-7000-8000-000000000001",
            "plan": "demo-plan",
            "repository": "demo-repo",
            "code": "operation-failed",
            "time": "2027-01-15T08:00:00Z",
            "attempt": null,
            "attempts": null,
        })
    );
}

#[test]
fn a_webhook_is_posted_which_retry_is_planned_and_when_it_runs() {
    let body = webhook_body(&event(EventKind::BackupRetrying), "demo text");
    assert_eq!(body["event"], "backup.retrying");
    assert_eq!(body["attempt"], 2);
    assert_eq!(body["attempts"], 3);
    assert_eq!(body["time"], "2027-01-15T08:00:00Z");
    assert_eq!(body["code"], "operation-failed");
}

#[test]
fn a_webhook_is_posted_the_codes_of_a_backups_warnings_as_its_code() {
    let warned = Event {
        codes: vec!["source-unreadable", "hook-warning"],
        ..event(EventKind::BackupWarning)
    };
    let body = webhook_body(&warned, "demo text");
    assert_eq!(body["event"], "backup.warning");
    assert_eq!(body["code"], "source-unreadable, hook-warning");
}

#[test]
fn a_fact_the_event_lacks_is_null_in_a_webhook_body() {
    let mut event = event(EventKind::BackupStarted);
    event.plan = None;
    event.repository = None;
    event.codes = Vec::new();
    let body = webhook_body(&event, "");
    for key in ["plan", "repository", "code", "attempt", "attempts"] {
        assert_eq!(body[key], serde_json::Value::Null, "{key}");
    }
}

#[test]
fn a_default_message_names_the_plan_or_the_repository_and_the_code() {
    let localizer = localizer();
    let says = |kind| default_message(&localizer, &event(kind));
    assert_eq!(
        says(EventKind::BackupStarted),
        "The backup of demo-plan started."
    );
    assert_eq!(
        says(EventKind::BackupSucceeded),
        "The backup of demo-plan succeeded."
    );
    assert!(
        says(EventKind::BackupWarning)
            .starts_with("The backup of demo-plan succeeded with warnings.")
    );
    assert_eq!(
        says(EventKind::BackupFailed),
        "The backup of demo-plan failed (operation-failed)."
    );
    assert_eq!(
        says(EventKind::BackupRetrying),
        "The backup of demo-plan failed (operation-failed). Retry 2 of 3 runs at Jan 15, 2027, 8:00\u{202f}AM UTC."
    );
    assert_eq!(
        says(EventKind::ForgetFailed),
        "Forgetting old snapshots in demo-repo failed (operation-failed)."
    );
    assert_eq!(
        says(EventKind::PruneFailed),
        "The prune of demo-repo failed (operation-failed)."
    );
    assert_eq!(
        says(EventKind::CheckFailed),
        "The check of demo-repo failed (operation-failed)."
    );
    assert_eq!(
        says(EventKind::RestoreFailed),
        "Restoring files from demo-repo failed (operation-failed)."
    );
}

#[test]
fn japanese_retry_notification_keeps_the_attempts_and_time() {
    let localizer = Localizer::new(&["ja".parse().expect("a locale")]).with_isolation(false);
    let message = default_message(&localizer, &event(EventKind::BackupRetrying));
    assert!(
        message.contains("demo-plan のバックアップに失敗しました（operation-failed）"),
        "{message}"
    );
    assert!(message.contains("3 回のうち 2 回目"), "{message}");
    assert!(message.contains("2027"), "{message}");
    assert!(message.contains("UTC"), "{message}");
    assert_eq!(
        title(&localizer, EventKind::BackupRetrying),
        "バックアップを再試行します"
    );
}

#[test]
fn a_default_message_without_a_plan_repository_or_code_names_the_operation_and_none() {
    let localizer = localizer();
    let mut backup = event(EventKind::BackupFailed);
    backup.plan = None;
    backup.codes = Vec::new();
    assert_eq!(
        default_message(&localizer, &backup),
        "The backup of 01930000-0000-7000-8000-000000000001 failed (none)."
    );
    let mut check = event(EventKind::CheckFailed);
    check.repository = None;
    assert_eq!(
        default_message(&localizer, &check),
        "The check of 01930000-0000-7000-8000-000000000001 failed (operation-failed)."
    );
}

#[test]
fn the_notifier_writes_default_messages_without_isolation_marks() {
    let notifier = HttpNotifier::new(
        Localizer::new(&["en-US".parse().expect("a locale")]),
        Duration::from_secs(1),
    )
    .expect("a client");
    let notification = Notification {
        destination: app::ports::Destination {
            kind: ChannelKind::Webhook,
            url: domain::secrets::SecretValue::new("http://127.0.0.1:9/demo"),
            auth: None,
        },
        event: event(EventKind::BackupStarted),
        message: Message::Default,
        locale: None,
    };
    assert_eq!(
        notifier.text(&notification),
        "The backup of demo-plan started."
    );
}

/// The default message of a backup's start, in the agent's `locale`, if any.
fn default_for(locale: Option<&str>) -> Notification {
    Notification {
        destination: app::ports::Destination {
            kind: ChannelKind::Webhook,
            url: domain::secrets::SecretValue::new("http://127.0.0.1:9/demo"),
            auth: None,
        },
        event: event(EventKind::BackupStarted),
        message: Message::Default,
        locale: locale.map(|locale| Locale::parse(locale).expect("a locale")),
    }
}

#[test]
fn a_default_message_is_written_in_the_agents_locale_and_else_in_the_systems() {
    let notifier = HttpNotifier::new(localizer(), Duration::from_secs(1)).expect("a client");
    let english = "The backup of demo-plan started.";
    let pseudo = default_message(
        &Localizer::new(&["en-XA".parse().expect("a locale")]),
        &event(EventKind::BackupStarted),
    );
    assert_ne!(pseudo, english);
    assert_eq!(notifier.text(&default_for(Some("en-XA"))), pseudo);
    assert_eq!(notifier.text(&default_for(None)), english);
    assert_eq!(notifier.text(&default_for(Some("en-XA"))), pseudo);
    // A locale without a catalog falls to the system's.
    assert_eq!(notifier.text(&default_for(Some("de-DE"))), english);
}

#[test]
fn an_agents_locale_without_a_catalog_falls_back_to_the_systems() {
    let system = Localizer::new(&["en-XA".parse().expect("a locale")]);
    let pseudo = default_message(&system, &event(EventKind::BackupStarted));
    let notifier = HttpNotifier::new(system, Duration::from_secs(1)).expect("a client");
    assert_eq!(notifier.text(&default_for(Some("de-DE"))), pseudo);
}

#[test]
fn a_custom_message_is_sent_as_it_is_up_to_4_kib() {
    let notifier = HttpNotifier::new(localizer(), Duration::from_secs(1)).expect("a client");
    let notification = |text: String| Notification {
        destination: app::ports::Destination {
            kind: ChannelKind::Ntfy,
            url: domain::secrets::SecretValue::new("http://127.0.0.1:9/demo"),
            auth: None,
        },
        event: event(EventKind::BackupStarted),
        message: Message::Custom(text),
        locale: None,
    };
    // Technical design §11: a message is cut to 4 KiB.
    let text = "a".repeat(4 * 1024);
    assert_eq!(notifier.text(&notification(text.clone())), text);
    assert_eq!(notifier.text(&notification(format!("{text}b"))), text);
}

#[test]
fn a_long_message_is_cut_at_a_character_boundary() {
    assert_eq!(capped("demo".to_owned()), "demo");
    // A two-byte character straddles the cap: it is left out whole.
    let text = format!("{}é", "a".repeat(MAX_MESSAGE_BYTES - 1));
    let cut = capped(text);
    assert_eq!(cut.len(), MAX_MESSAGE_BYTES - 1);
    assert!(cut.chars().all(|c| c == 'a'));
}

#[test]
fn a_client_error_says_nothing_but_that_the_client_failed() {
    assert_eq!(
        ClientError.to_string(),
        "the notifications client couldn't be built"
    );
}

#[test]
fn each_event_has_a_title_that_says_what_happened() {
    let localizer = localizer();
    let titles: Vec<String> = EventKind::ALL
        .into_iter()
        .map(|kind| title(&localizer, kind))
        .collect();
    assert_eq!(
        titles,
        [
            "Backup started",
            "Backup succeeded",
            "Backup finished with warnings",
            "Backup failed",
            "Backup will be retried",
            "Backup missed",
            "Backup overdue",
            "Forgetting old snapshots failed",
            "Prune failed",
            "Check failed",
            "Restore failed",
            "Maintenance paused",
            "Maintenance claim refused",
            "Machine offline",
            "Machine back online",
            "Hub unreachable",
            "Hub reachable again",
            "Two hubs recovered from one Recovery Kit",
            "Hub refuses this machine's build",
            "Recovery Kit viewed",
            "Recovery Kit confirmed",
        ]
    );
}

#[test]
fn printable_ascii_is_a_header_as_it_is_and_other_text_an_encoded_word() {
    assert_eq!(header_text("Backup failed"), "Backup failed");
    assert_eq!(header_text("~ !"), "~ !");
    // ntfy decodes an RFC 2047 encoded word in any header it reads.
    assert_eq!(header_text("Café 1"), "=?UTF-8?Q?Caf=C3=A9_1?=");
    assert_eq!(header_text("a\tb"), "=?UTF-8?Q?a=09b?=");
    assert_eq!(header_text("a\u{7f}"), "=?UTF-8?Q?a=7F?=");
    // Plain text that looks like an encoded word is encoded, so ntfy reads
    // it as it was written.
    assert_eq!(header_text("=?x?="), "=?UTF-8?Q?=3D=3Fx=3F=3D?=");
}

/// The request that delivers a backup's failure to an ntfy topic, in the
/// agent's `locale`, if any, with `message`.
fn ntfy_request(locale: Option<&str>, message: Message) -> reqwest::Request {
    let notifier = HttpNotifier::new(localizer(), Duration::from_secs(1)).expect("a client");
    let notification = Notification {
        destination: app::ports::Destination {
            kind: ChannelKind::Ntfy,
            url: domain::secrets::SecretValue::new("http://127.0.0.1:9/canary-topic-url"),
            auth: None,
        },
        event: event(EventKind::BackupFailed),
        message,
        locale: locale.map(|locale| Locale::parse(locale).expect("a locale")),
    };
    notifier
        .request(
            address(notification.destination.url.expose()).expect("an address"),
            &notification,
        )
        .build()
        .expect("a request")
}

fn header<'a>(request: &'a reqwest::Request, name: &str) -> &'a str {
    request
        .headers()
        .get(name)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default()
}

#[test]
fn an_ntfy_topic_is_sent_the_events_title_and_its_name_as_a_tag() {
    for message in [Message::Default, Message::Custom("demo text".to_owned())] {
        let request = ntfy_request(None, message);
        assert_eq!(header(&request, "Title"), "Backup failed");
        assert_eq!(header(&request, "Tags"), "backup.failed");
    }
}

#[test]
fn an_ntfy_title_is_written_in_the_agents_locale_whatever_the_message() {
    let pseudo = title(
        &Localizer::new(&["en-XA".parse().expect("a locale")]),
        EventKind::BackupFailed,
    );
    assert_ne!(pseudo, "Backup failed");
    for message in [Message::Default, Message::Custom("demo text".to_owned())] {
        let request = ntfy_request(Some("en-XA"), message);
        assert_eq!(header(&request, "Title"), header_text(&pseudo));
        assert_eq!(header(&request, "Tags"), "backup.failed");
    }
}

#[test]
fn paused_maintenance_says_which_repository_and_since_when_and_posts_no_operation() {
    let localizer = localizer();
    let paused = Event::maintenance_paused(
        RepositoryAlias::parse("demo-repo").expect("an alias"),
        Timestamp::from_second(1_800_000_000).expect("a time"),
    );
    assert_eq!(
        default_message(&localizer, &paused),
        "Maintenance of demo-repo from this machine has been paused since Jan 15, 2027, 8:00\u{202f}AM UTC, because it holds no lease on the repository from its hub."
    );
    let body = webhook_body(&paused, "");
    assert_eq!(body["event"], "repo.maintenance_paused");
    assert_eq!(body["operation"], serde_json::Value::Null);
    assert_eq!(body["repository"], "demo-repo");
    assert_eq!(body["time"], "2027-01-15T08:00:00Z");
}

#[test]
fn a_refused_claim_names_the_repository_and_its_holder_and_posts_the_holder() {
    let localizer = localizer();
    let refused = Event::claim_rejected(
        RepositoryAlias::parse("demo-repo").expect("an alias"),
        Some(Hostname::parse("Nick's NAS").expect("a hostname")),
        Timestamp::from_second(1_800_000_000).expect("a time"),
    );
    assert_eq!(
        default_message(&localizer, &refused),
        "The hub refused this machine's claim to maintain demo-repo: Nick's NAS maintains it. Turn maintenance of demo-repo off here, or leave it to the hub."
    );
    let body = webhook_body(&refused, "");
    assert_eq!(body["event"], "repo.claim_rejected");
    assert_eq!(body["repository"], "demo-repo");
    assert_eq!(body["holder"], "Nick's NAS");
    assert_eq!(body.get("machine"), None);
    let shared = Event::claim_rejected(
        RepositoryAlias::parse("demo-repo").expect("an alias"),
        None,
        Timestamp::from_second(1_800_000_000).expect("a time"),
    );
    assert_eq!(
        default_message(&localizer, &shared),
        "The hub refused this machine's claim to maintain demo-repo: another machine maintains or may still use it, so only the hub may maintain it. Turn maintenance of demo-repo off here, or leave it to the hub."
    );
    assert_eq!(webhook_body(&shared, "").get("holder"), None);
}

#[test]
fn the_hubs_refused_claim_names_the_claimant_the_repository_and_its_holder() {
    let localizer = localizer();
    let laptop = Hostname::parse("demo-laptop").expect("a hostname");
    let repository = RepositoryAlias::parse("demo-repo").expect("an alias");
    let at = Timestamp::from_second(1_800_000_000).expect("a time");
    let refused = Event::machine_claim_rejected(
        laptop.clone(),
        repository.clone(),
        Some(Hostname::parse("Nick's NAS").expect("a hostname")),
        at,
    );
    assert_eq!(
        default_message(&localizer, &refused),
        "The hub refused a claim by the machine demo-laptop to maintain demo-repo: Nick's NAS maintains it."
    );
    let body = webhook_body(&refused, "");
    assert_eq!(body["event"], "repo.claim_rejected");
    assert_eq!(body["repository"], "demo-repo");
    assert_eq!(body["machine"], "demo-laptop");
    assert_eq!(body["holder"], "Nick's NAS");
    let shared = Event::machine_claim_rejected(laptop, repository, None, at);
    assert_eq!(
        default_message(&localizer, &shared),
        "The hub refused a claim by the machine demo-laptop to maintain demo-repo: another machine uses it, so only the hub may maintain it."
    );
    assert_eq!(webhook_body(&shared, "").get("holder"), None);
}

#[test]
fn an_overdue_plan_says_which_plan_and_since_when_and_posts_no_operation() {
    let localizer = localizer();
    let overdue = Event::overdue(
        PlanId::parse("demo-plan").expect("a plan ID"),
        RepositoryAlias::parse("demo-repo").ok(),
        Timestamp::from_second(1_800_000_000).expect("a time"),
    );
    assert_eq!(
        default_message(&localizer, &overdue),
        "demo-plan has been overdue since Jan 15, 2027, 8:00\u{202f}AM UTC: it missed a scheduled \
         backup, and no backup has made up for it. You won't be told again until a backup of it \
         succeeds, unless Ladderback restarts before it has noted that every channel took this."
    );
    let body = webhook_body(&overdue, "");
    assert_eq!(body["event"], "backup.overdue");
    assert_eq!(body["plan"], "demo-plan");
    assert_eq!(body["operation"], serde_json::Value::Null);
    assert_eq!(body["time"], "2027-01-15T08:00:00Z");
}

#[test]
fn a_machine_offline_says_which_machine_and_since_when_and_posts_the_machine() {
    let localizer = localizer();
    let offline = Event::machine_offline(
        Hostname::parse("Nick's laptop").expect("a hostname"),
        Timestamp::from_second(1_800_000_000).expect("a time"),
    );
    assert_eq!(
        default_message(&localizer, &offline),
        "The machine Nick's laptop has been offline since Jan 15, 2027, 8:00\u{202f}AM UTC."
    );
    let body = webhook_body(&offline, "");
    assert_eq!(body["event"], "machine.offline");
    assert_eq!(body["machine"], "Nick's laptop");
    assert_eq!(body["operation"], serde_json::Value::Null);
    assert_eq!(body["repository"], serde_json::Value::Null);
    assert_eq!(body["time"], "2027-01-15T08:00:00Z");
}

#[test]
fn a_machine_back_online_says_which_machine_and_when() {
    let localizer = localizer();
    let online = Event::machine_online(
        Hostname::parse("laptop").expect("a hostname"),
        Timestamp::from_second(1_800_000_000).expect("a time"),
    );
    assert_eq!(
        default_message(&localizer, &online),
        "The machine laptop came back online at Jan 15, 2027, 8:00\u{202f}AM UTC."
    );
    let body = webhook_body(&online, "");
    assert_eq!(body["event"], "machine.online");
    assert_eq!(body["machine"], "laptop");
}

#[test]
fn a_hub_unreachable_says_which_machine_and_since_when_and_posts_the_machine() {
    let localizer = localizer();
    let unreachable = Event::hub_unreachable(
        Hostname::parse("laptop").expect("a hostname"),
        Timestamp::from_second(1_800_000_000).expect("a time"),
    );
    assert_eq!(
        default_message(&localizer, &unreachable),
        "The machine laptop hasn't reached its hub since Jan 15, 2027, 8:00\u{202f}AM UTC."
    );
    let body = webhook_body(&unreachable, "");
    assert_eq!(body["event"], "hub.unreachable");
    assert_eq!(body["machine"], "laptop");
    assert_eq!(body["time"], "2027-01-15T08:00:00Z");
}

#[test]
fn a_hub_reachable_again_says_which_machine_and_when() {
    let localizer = localizer();
    let reachable = Event::hub_reachable(
        Hostname::parse("laptop").expect("a hostname"),
        Timestamp::from_second(1_800_000_000).expect("a time"),
    );
    assert_eq!(
        default_message(&localizer, &reachable),
        "The machine laptop reached its hub again at Jan 15, 2027, 8:00\u{202f}AM UTC."
    );
    let body = webhook_body(&reachable, "");
    assert_eq!(body["event"], "hub.reachable");
    assert_eq!(body["machine"], "laptop");
}

fn kit_view(way: domain::fleet::KitWay) -> Event {
    use domain::fleet::{KitView, KitViewer, KitWay, OsUserName};
    let (viewer, peer) = match way {
        KitWay::Command => (
            KitViewer::OsUser(OsUserName::parse("nick").expect("a user")),
            None,
        ),
        KitWay::Page | KitWay::Download => (
            KitViewer::Admin,
            Some(std::net::IpAddr::from([192, 0, 2, 7])),
        ),
    };
    Event::of_kit(KitView {
        act: domain::fleet::KitAct::Viewed,
        way,
        at: Timestamp::from_second(1_800_000_000).expect("a time"),
        viewer,
        peer,
    })
}

#[test]
fn a_view_of_the_recovery_kit_says_how_by_whom_and_from_where() {
    use domain::fleet::KitWay;
    let localizer = localizer();
    assert_eq!(
        default_message(&localizer, &kit_view(KitWay::Page)),
        "The hub's Recovery Kit was shown on its page to admin from 192.0.2.7 at Jan 15, 2027, 8:00\u{202f}AM UTC."
    );
    assert_eq!(
        default_message(&localizer, &kit_view(KitWay::Download)),
        "The hub's Recovery Kit was downloaded by admin from 192.0.2.7 at Jan 15, 2027, 8:00\u{202f}AM UTC."
    );
    assert_eq!(
        default_message(&localizer, &kit_view(KitWay::Command)),
        "The hub's Recovery Kit was shown by ladderback recovery-kit to the user nick at Jan 15, 2027, 8:00\u{202f}AM UTC."
    );
    assert_eq!(
        title(&localizer, EventKind::HubRecoveryKitViewed),
        "Recovery Kit viewed"
    );
    let body = webhook_body(&kit_view(KitWay::Download), "");
    assert_eq!(body["event"], "hub.recovery_kit_viewed");
    assert_eq!(body["way"], "download");
    assert_eq!(body["user"], "admin");
    assert_eq!(body["peer"], "192.0.2.7");
    assert_eq!(body["time"], "2027-01-15T08:00:00Z");
    let body = webhook_body(&kit_view(KitWay::Command), "");
    assert_eq!(body["way"], "command");
    assert_eq!(body["user"], "nick");
    assert_eq!(body["peer"], serde_json::Value::Null);
    assert_eq!(
        webhook_body(&event(EventKind::BackupFailed), "").get("way"),
        None
    );
}

#[test]
fn a_confirmation_of_the_recovery_kit_says_where_by_whom_and_that_the_seed_is_gone() {
    use domain::fleet::{KitAct, KitWay};
    let localizer = localizer();
    let confirmed = |way| {
        let mut event = kit_view(way);
        event.kind = EventKind::HubRecoveryKitConfirmed;
        if let Some(view) = event.kit_view.as_mut() {
            view.act = KitAct::Confirmed;
        }
        event
    };
    assert_eq!(
        default_message(&localizer, &confirmed(KitWay::Page)),
        "The hub's Recovery Kit was confirmed on its page by admin from 192.0.2.7 at Jan 15, 2027, 8:00\u{202f}AM UTC, and the hub deleted its copy of the recovery seed."
    );
    assert_eq!(
        default_message(&localizer, &confirmed(KitWay::Command)),
        "The hub's Recovery Kit was confirmed by ladderback recovery-kit --confirm as the user nick at Jan 15, 2027, 8:00\u{202f}AM UTC, and the hub deleted its copy of the recovery seed."
    );
    assert_eq!(
        title(&localizer, EventKind::HubRecoveryKitConfirmed),
        "Recovery Kit confirmed"
    );
    let body = webhook_body(&confirmed(KitWay::Command), "");
    assert_eq!(body["event"], "hub.recovery_kit_confirmed");
    assert_eq!(body["way"], "command");
    assert_eq!(body["user"], "nick");
}

/// `hub.forked` names the machine, both hubs by key fingerprint and
/// recovery number, and when the machine first saw them; its title names
/// nothing of the event, and its webhook body only the event's usual keys
/// (decision 212).
#[test]
fn a_hub_forked_names_both_hubs_and_when_the_machine_saw_them() {
    use domain::fleet::{Fingerprint, ForkedHubs, PublicKey};

    let localizer = localizer();
    let key = |byte: u8| PublicKey::from_hex(&format!("{byte:02x}").repeat(32)).expect("a key");
    let forked = Event::hub_forked(
        Hostname::parse("laptop").expect("a hostname"),
        &ForkedHubs {
            hub: key(0x11),
            number: 3,
            other: key(0x22),
            other_number: 7,
            seen_at: Timestamp::from_second(1_800_000_000).expect("a time"),
            follows_neither: false,
        },
    );
    let (hub, other) = (
        Fingerprint::of_key(&key(0x11)),
        Fingerprint::of_key(&key(0x22)),
    );
    assert_eq!(
        default_message(&localizer, &forked),
        format!(
            "The machine laptop saw on Jan 15, 2027, 8:00\u{202f}AM UTC that two hubs were \
             recovered from one Recovery Kit: the hub whose key is {hub}, under recovery 3, and \
             the hub whose key is {other}, under recovery 7. It runs nothing in its repositories \
             but checks until a token from the hub you keep pairs it again."
        )
    );
    assert_eq!(
        title(&localizer, EventKind::HubForked),
        "Two hubs recovered from one Recovery Kit"
    );
    let body = webhook_body(&forked, "");
    assert_eq!(body["event"], "hub.forked");
    assert_eq!(body["machine"], "laptop");
    assert_eq!(body["time"], "2027-01-15T08:00:00Z");
    assert_eq!(body["code"], "hub-forked");
    assert!(
        body.get("hub").is_none() && body.get("other").is_none(),
        "{body}"
    );
}

/// `hub.refused` names the machine and since when its hub refuses its
/// build, and says its page names the side to upgrade (#2031).
#[test]
fn a_hub_refused_names_the_machine_and_since_when() {
    let localizer = localizer();
    let refused = Event::hub_refused(
        Hostname::parse("laptop").expect("a hostname"),
        Timestamp::from_second(1_800_000_000).expect("a time"),
    );
    assert_eq!(
        default_message(&localizer, &refused),
        "The hub of the machine laptop has refused this machine's build since Jan 15, 2027, \
         8:00\u{202f}AM UTC: one of them needs upgrading, and the machine's page says which."
    );
    assert_eq!(
        title(&localizer, EventKind::HubRefused),
        "Hub refuses this machine's build"
    );
    let body = webhook_body(&refused, "");
    assert_eq!(body["event"], "hub.refused");
    assert_eq!(body["machine"], "laptop");
    assert_eq!(body["time"], "2027-01-15T08:00:00Z");
    assert_eq!(body["code"], "hub-version-mismatch");
}
