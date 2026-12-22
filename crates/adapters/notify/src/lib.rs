//! The notifications adapter (technical design §11): the [`Notifier`] port
//! over HTTP. A webhook is posted a JSON body, an ntfy topic the message's
//! text under the catalog's title for the event, tagged with the event's
//! name, and a healthchecks check is pinged at its URL, or at `/start` or
//! `/fail` of it.
//!
//! The client follows no redirect, reads no answer past its status, and
//! gives up on a delivery after its timeout. It honors the standard proxy
//! variables (`HTTP_PROXY`, `HTTPS_PROXY`, `ALL_PROXY`, `NO_PROXY`, in either
//! case), as the workers do (§10.2); nothing it returns or reports holds the
//! channel's URL, a token, a proxy's credentials or the HTTP library's own
//! text (I4).

#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unreachable,
    clippy::todo,
    clippy::unimplemented
)]

use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use api::MsgArg;
use app::ports::{Credentials, Message, Notification, Notifier, NotifyError};
use async_trait::async_trait;
use domain::notifications::{ChannelKind, Event, EventKind, Ping};
use domain::planning::Locale;
use l10n::{Localizer, MessageId, msg};
use reqwest::header::{CONTENT_TYPE, HeaderValue};
use reqwest::{Client, RequestBuilder, Url, redirect};

/// The longest channel URL taken, in bytes. A URL is read from a secret,
/// which may be a file of any size; no real channel's URL comes near this.
pub const MAX_URL_BYTES: usize = 8 * 1024;

/// The most of a message sent, in bytes; a longer one is cut at a character
/// boundary. A rendered template stays far below it unless it repeats its
/// placeholders hundreds of times.
pub const MAX_MESSAGE_BYTES: usize = 4 * 1024;

/// The HTTP client couldn't be built: its TLS settings couldn't be read
/// from the system. It holds none of the library's text, which may name a
/// proxy's URL with its credentials (I4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClientError;

impl std::fmt::Display for ClientError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the notifications client couldn't be built")
    }
}

impl std::error::Error for ClientError {}

/// Delivers notifications over HTTP, writing a default message in the
/// agent's locale when the notification names one, and else in the words
/// of the system's localizer.
pub struct HttpNotifier {
    client: Client,
    system: Localizer,
    /// The localizer of the agent's locale the last default message was
    /// written in, kept so that the catalogs are read once a locale, not once
    /// a message.
    agents: Mutex<Option<(Locale, Localizer)>>,
}

impl HttpNotifier {
    /// A notifier whose every delivery ends within `timeout`, writing in the
    /// words of `system` when the agent names no locale of its own.
    pub fn new(system: Localizer, timeout: Duration) -> Result<Self, ClientError> {
        // No `.no_proxy()`: the standard proxy variables are honored, read
        // once here. TLS checks certificates with the platform's verifier.
        let client = Client::builder()
            .timeout(timeout)
            .connect_timeout(timeout)
            .redirect(redirect::Policy::none())
            .referer(false)
            .build()
            .map_err(|_| ClientError)?;
        // A localizer writes no isolation marks around a plan's ID or a
        // repository's alias unless asked to: the text goes to a machine,
        // not beside other text in a page.
        Ok(Self {
            client,
            system,
            agents: Mutex::new(None),
        })
    }

    /// The text `notification` says, cut to [`MAX_MESSAGE_BYTES`].
    fn text(&self, notification: &Notification) -> String {
        let text = match &notification.message {
            Message::Custom(text) => text.clone(),
            Message::Default => self.in_locale(notification.locale.as_ref(), |localizer| {
                default_message(localizer, &notification.event)
            }),
        };
        capped(text)
    }

    /// The title `notification` is headed with: the catalog's for its
    /// event, in the agent's locale, whatever the message says.
    fn title(&self, notification: &Notification) -> String {
        self.in_locale(notification.locale.as_ref(), |localizer| {
            title(localizer, notification.event.kind)
        })
    }

    /// What `write` writes with the localizer of the agent's `locale`, when
    /// the agent names one, and else with the system's.
    fn in_locale<T>(&self, locale: Option<&Locale>, write: impl FnOnce(&Localizer) -> T) -> T {
        let Some(locale) = locale else {
            return write(&self.system);
        };
        let mut agents = self.agents.lock().unwrap_or_else(PoisonError::into_inner);
        let (_, localizer) = match agents.take() {
            Some(held) if held.0 == *locale => agents.insert(held),
            _ => agents.insert((locale.clone(), self.localizer(locale))),
        };
        write(localizer)
    }

    /// A localizer for the agent's `locale`, then the system's locales: a
    /// locale without a catalog falls to them.
    fn localizer(&self, locale: &Locale) -> Localizer {
        let preferences: Vec<_> = locale
            .as_str()
            .parse()
            .ok()
            .into_iter()
            .chain(self.system.locales().iter().cloned())
            .collect();
        Localizer::new(&preferences)
    }

    /// The request that delivers `notification` to `url`.
    fn request(&self, url: Url, notification: &Notification) -> RequestBuilder {
        let event = &notification.event;
        let text = self.text(notification);
        let request = match notification.destination.kind {
            ChannelKind::Webhook => self
                .client
                .post(url)
                .header(CONTENT_TYPE, HeaderValue::from_static("application/json"))
                .body(webhook_body(event, &text).to_string()),
            ChannelKind::Ntfy => self
                .client
                .post(url)
                .header(
                    CONTENT_TYPE,
                    HeaderValue::from_static("text/plain; charset=utf-8"),
                )
                .header("Title", header_text(&self.title(notification)))
                .header("Tags", HeaderValue::from_static(event.kind.name()))
                .body(text),
            ChannelKind::Healthchecks => self
                .client
                .post(ping_url(url, event.kind.ping()))
                .header(
                    CONTENT_TYPE,
                    HeaderValue::from_static("text/plain; charset=utf-8"),
                )
                .body(text),
        };
        match &notification.destination.auth {
            None => request,
            Some(Credentials::Bearer(token)) => request.bearer_auth(token.expose()),
            Some(Credentials::Basic { username, password }) => {
                request.basic_auth(username.as_str(), Some(password.expose()))
            }
        }
    }
}

#[async_trait]
impl Notifier for HttpNotifier {
    async fn deliver(&self, notification: &Notification) -> Result<(), NotifyError> {
        let url = address(notification.destination.url.expose())?;
        let response = self
            .request(url, notification)
            .send()
            .await
            .map_err(|error| failure(&error))?;
        // The answer's body is never read: only its status counts, and the
        // response is dropped here with whatever it held.
        status(response.status().as_u16())
    }
}

/// Why a request that got no answer failed, without the library's text.
fn failure(error: &reqwest::Error) -> NotifyError {
    if error.is_timeout() {
        NotifyError::TimedOut
    } else {
        NotifyError::Unreachable
    }
}

/// A 2xx status is a delivery; anything else, a redirect included, is a
/// rejection.
fn status(code: u16) -> Result<(), NotifyError> {
    if (200..300).contains(&code) {
        Ok(())
    } else {
        Err(NotifyError::Rejected { status: code })
    }
}

/// The URL `text` is, when it is an `http` or `https` URL with a host, no
/// longer than [`MAX_URL_BYTES`], or [`NotifyError::InvalidAddress`]. Any
/// host is taken, a private address or a name on the local network as well
/// as a public one: the URL comes from the user's own configuration.
fn address(text: &str) -> Result<Url, NotifyError> {
    if text.len() > MAX_URL_BYTES {
        return Err(NotifyError::InvalidAddress);
    }
    let url = Url::parse(text).map_err(|_| NotifyError::InvalidAddress)?;
    let web = matches!(url.scheme(), "http" | "https");
    let host = url.host_str().is_some_and(|host| !host.is_empty());
    if web && host {
        Ok(url)
    } else {
        Err(NotifyError::InvalidAddress)
    }
}

/// The URL a healthchecks check is pinged at for `ping`: the check's own for
/// a success, `/start` or `/fail` of it otherwise, as healthchecks.io reads
/// them.
fn ping_url(mut url: Url, ping: Ping) -> Url {
    let segment = match ping {
        Ping::Success => return url,
        Ping::Start => "start",
        Ping::Fail => "fail",
    };
    if let Ok(mut segments) = url.path_segments_mut() {
        segments.pop_if_empty().push(segment);
    }
    url
}

/// The JSON a webhook is posted: the event's name and facts, and the
/// message. A fact the event doesn't have is `null`, but for the machine a
/// hub's event names, which only such an event has (decision 122), and the
/// holder a refused claim names (decision 210).
fn webhook_body(event: &Event, message: &str) -> serde_json::Value {
    let mut body = serde_json::json!({
        "event": event.kind.name(),
        "message": message,
        "operation": event.operation.map(|operation| operation.as_uuid().to_string()),
        "plan": event.plan.as_ref().map(|plan| plan.as_str()),
        "repository": event.repository.as_ref().map(|repository| repository.as_str()),
        "code": event.code(),
        "time": event.at.to_string(),
        "attempt": event.attempt.map(|attempt| attempt.number),
        "attempts": event.attempt.map(|attempt| attempt.of),
    });
    if let (Some(machine), Some(fields)) = (&event.machine, body.as_object_mut()) {
        fields.insert("machine".to_owned(), machine.as_str().into());
    }
    if let (Some(holder), Some(fields)) = (&event.holder, body.as_object_mut()) {
        fields.insert("holder".to_owned(), holder.as_str().into());
    }
    if let (Some(view), Some(fields)) = (&event.kit_view, body.as_object_mut()) {
        fields.insert("way".to_owned(), view.way.name().into());
        fields.insert("user".to_owned(), view.viewer.name().into());
        fields.insert(
            "peer".to_owned(),
            view.peer.map(|peer| peer.to_string()).into(),
        );
    }
    body
}

/// The catalog's text for `event`, in the localizer's locale.
fn default_message(localizer: &Localizer, event: &Event) -> String {
    let operation = || {
        event.operation.map_or_else(
            || "none".to_owned(),
            |operation| operation.as_uuid().to_string(),
        )
    };
    let plan = event
        .plan
        .as_ref()
        .map_or_else(operation, |plan| plan.as_str().to_owned());
    let repository = event
        .repository
        .as_ref()
        .map_or_else(operation, |repository| repository.as_str().to_owned());
    let code = event.code().unwrap_or_else(|| "none".to_owned());
    let (id, args): (MessageId, Vec<(&str, MsgArg)>) = match event.kind {
        EventKind::BackupStarted => (
            msg::NOTIFY_BACKUP_STARTED,
            vec![("plan", MsgArg::Text(plan))],
        ),
        EventKind::BackupSucceeded => (
            msg::NOTIFY_BACKUP_SUCCEEDED,
            vec![("plan", MsgArg::Text(plan))],
        ),
        EventKind::BackupWarning => (
            msg::NOTIFY_BACKUP_WARNING,
            vec![("plan", MsgArg::Text(plan))],
        ),
        EventKind::BackupFailed => (
            msg::NOTIFY_BACKUP_FAILED,
            vec![("plan", MsgArg::Text(plan)), ("code", MsgArg::Text(code))],
        ),
        EventKind::BackupRetrying => {
            // Every `backup.retrying` has its attempt; one without says 0.
            let (attempt, attempts) = event
                .attempt
                .map_or((0, 0), |attempt| (attempt.number, attempt.of));
            (
                msg::NOTIFY_BACKUP_RETRYING,
                vec![
                    ("plan", MsgArg::Text(plan)),
                    ("code", MsgArg::Text(code)),
                    ("attempt", MsgArg::Count(attempt.into())),
                    ("attempts", MsgArg::Count(attempts.into())),
                    (
                        "at",
                        MsgArg::Timestamp {
                            utc_ms: event.at.as_millisecond(),
                            zone: None,
                        },
                    ),
                ],
            )
        }
        EventKind::BackupMissed => (
            msg::NOTIFY_BACKUP_MISSED,
            vec![
                ("plan", MsgArg::Text(plan)),
                (
                    "at",
                    MsgArg::Timestamp {
                        utc_ms: event.at.as_millisecond(),
                        zone: None,
                    },
                ),
            ],
        ),
        EventKind::BackupOverdue => (
            msg::NOTIFY_BACKUP_OVERDUE,
            vec![
                ("plan", MsgArg::Text(plan)),
                (
                    "at",
                    MsgArg::Timestamp {
                        utc_ms: event.at.as_millisecond(),
                        zone: None,
                    },
                ),
            ],
        ),
        EventKind::ForgetFailed => (
            msg::NOTIFY_FORGET_FAILED,
            vec![
                ("repository", MsgArg::Text(repository)),
                ("code", MsgArg::Text(code)),
            ],
        ),
        EventKind::PruneFailed => (
            msg::NOTIFY_PRUNE_FAILED,
            vec![
                ("repository", MsgArg::Text(repository)),
                ("code", MsgArg::Text(code)),
            ],
        ),
        EventKind::CheckFailed => (
            msg::NOTIFY_CHECK_FAILED,
            vec![
                ("repository", MsgArg::Text(repository)),
                ("code", MsgArg::Text(code)),
            ],
        ),
        EventKind::RestoreFailed => (
            msg::NOTIFY_RESTORE_FAILED,
            vec![
                ("repository", MsgArg::Text(repository)),
                ("code", MsgArg::Text(code)),
            ],
        ),
        EventKind::RepoMaintenancePaused => (
            msg::NOTIFY_REPO_MAINTENANCE_PAUSED,
            vec![
                ("repository", MsgArg::Text(repository)),
                (
                    "since",
                    MsgArg::Timestamp {
                        utc_ms: event.at.as_millisecond(),
                        zone: None,
                    },
                ),
            ],
        ),
        EventKind::RepoClaimRejected => {
            let holder = event
                .holder
                .as_ref()
                .map(|holder| holder.as_str().to_owned());
            match (&event.machine, holder) {
                // The hub's own event names the claimant (decision 210).
                (Some(claimant), Some(holder)) => (
                    msg::NOTIFY_MACHINE_CLAIM_REJECTED,
                    vec![
                        ("machine", MsgArg::Text(claimant.as_str().to_owned())),
                        ("repository", MsgArg::Text(repository)),
                        ("holder", MsgArg::Text(holder)),
                    ],
                ),
                (Some(claimant), None) => (
                    msg::NOTIFY_MACHINE_CLAIM_REJECTED_SHARED,
                    vec![
                        ("machine", MsgArg::Text(claimant.as_str().to_owned())),
                        ("repository", MsgArg::Text(repository)),
                    ],
                ),
                (None, Some(holder)) => (
                    msg::NOTIFY_REPO_CLAIM_REJECTED,
                    vec![
                        ("repository", MsgArg::Text(repository)),
                        ("holder", MsgArg::Text(holder)),
                    ],
                ),
                (None, None) => (
                    msg::NOTIFY_REPO_CLAIM_REJECTED_SHARED,
                    vec![("repository", MsgArg::Text(repository))],
                ),
            }
        }
        EventKind::MachineOffline => (
            msg::NOTIFY_MACHINE_OFFLINE,
            vec![
                ("machine", MsgArg::Text(machine(event))),
                ("since", instant(event)),
            ],
        ),
        EventKind::MachineOnline => (
            msg::NOTIFY_MACHINE_ONLINE,
            vec![
                ("machine", MsgArg::Text(machine(event))),
                ("at", instant(event)),
            ],
        ),
        EventKind::HubUnreachable => (
            msg::NOTIFY_HUB_UNREACHABLE,
            vec![
                ("machine", MsgArg::Text(machine(event))),
                ("since", instant(event)),
            ],
        ),
        EventKind::HubReachable => (
            msg::NOTIFY_HUB_REACHABLE,
            vec![
                ("machine", MsgArg::Text(machine(event))),
                ("at", instant(event)),
            ],
        ),
        EventKind::HubRefused => (
            msg::NOTIFY_HUB_REFUSED,
            vec![
                ("machine", MsgArg::Text(machine(event))),
                ("since", instant(event)),
            ],
        ),
        EventKind::HubForked => {
            let fork = event.fork;
            let fingerprint = |key: Option<domain::fleet::PublicKey>| {
                key.map_or_else(String::new, |key| {
                    domain::fleet::Fingerprint::of_key(&key).to_string()
                })
            };
            (
                msg::NOTIFY_HUB_FORKED,
                vec![
                    ("machine", MsgArg::Text(machine(event))),
                    ("since", instant(event)),
                    ("hub", MsgArg::Text(fingerprint(fork.map(|fork| fork.hub)))),
                    (
                        "number",
                        MsgArg::Count(fork.map_or(0, |fork| u64::from(fork.number))),
                    ),
                    (
                        "other",
                        MsgArg::Text(fingerprint(fork.map(|fork| fork.other))),
                    ),
                    (
                        "other_number",
                        MsgArg::Count(fork.map_or(0, |fork| u64::from(fork.other_number))),
                    ),
                ],
            )
        }
        EventKind::HubRecoveryKitViewed | EventKind::HubRecoveryKitConfirmed => {
            let view = event.kit_view.as_ref();
            let way = view.map_or("command", |view| view.way.name());
            let user = view.map_or_else(String::new, |view| view.viewer.name().to_owned());
            let peer = view
                .and_then(|view| view.peer)
                .map_or_else(|| "none".to_owned(), |peer| peer.to_string());
            (
                if event.kind == EventKind::HubRecoveryKitConfirmed {
                    msg::NOTIFY_HUB_RECOVERY_KIT_CONFIRMED
                } else {
                    msg::NOTIFY_HUB_RECOVERY_KIT_VIEWED
                },
                vec![
                    ("way", MsgArg::Text(way.to_owned())),
                    ("user", MsgArg::Text(user)),
                    ("peer", MsgArg::Text(peer)),
                    ("at", instant(event)),
                ],
            )
        }
    };
    localizer.message(id, &args).text().to_owned()
}

/// The catalog's title for an event of `kind`, in the localizer's locale.
/// It takes no argument, so nothing of the event, and no secret, can reach
/// it (I4).
fn title(localizer: &Localizer, kind: EventKind) -> String {
    let id = match kind {
        EventKind::BackupStarted => msg::NOTIFY_TITLE_BACKUP_STARTED,
        EventKind::BackupSucceeded => msg::NOTIFY_TITLE_BACKUP_SUCCEEDED,
        EventKind::BackupWarning => msg::NOTIFY_TITLE_BACKUP_WARNING,
        EventKind::BackupFailed => msg::NOTIFY_TITLE_BACKUP_FAILED,
        EventKind::BackupRetrying => msg::NOTIFY_TITLE_BACKUP_RETRYING,
        EventKind::BackupMissed => msg::NOTIFY_TITLE_BACKUP_MISSED,
        EventKind::BackupOverdue => msg::NOTIFY_TITLE_BACKUP_OVERDUE,
        EventKind::ForgetFailed => msg::NOTIFY_TITLE_FORGET_FAILED,
        EventKind::PruneFailed => msg::NOTIFY_TITLE_PRUNE_FAILED,
        EventKind::CheckFailed => msg::NOTIFY_TITLE_CHECK_FAILED,
        EventKind::RestoreFailed => msg::NOTIFY_TITLE_RESTORE_FAILED,
        EventKind::RepoMaintenancePaused => msg::NOTIFY_TITLE_REPO_MAINTENANCE_PAUSED,
        EventKind::RepoClaimRejected => msg::NOTIFY_TITLE_REPO_CLAIM_REJECTED,
        EventKind::MachineOffline => msg::NOTIFY_TITLE_MACHINE_OFFLINE,
        EventKind::MachineOnline => msg::NOTIFY_TITLE_MACHINE_ONLINE,
        EventKind::HubUnreachable => msg::NOTIFY_TITLE_HUB_UNREACHABLE,
        EventKind::HubReachable => msg::NOTIFY_TITLE_HUB_REACHABLE,
        EventKind::HubForked => msg::NOTIFY_TITLE_HUB_FORKED,
        EventKind::HubRefused => msg::NOTIFY_TITLE_HUB_REFUSED,
        EventKind::HubRecoveryKitViewed => msg::NOTIFY_TITLE_HUB_RECOVERY_KIT_VIEWED,
        EventKind::HubRecoveryKitConfirmed => msg::NOTIFY_TITLE_HUB_RECOVERY_KIT_CONFIRMED,
    };
    localizer.message(id, &[]).text().to_owned()
}

/// The hostname of the machine `event` tells of.
fn machine(event: &Event) -> String {
    event
        .machine
        .as_ref()
        .map_or_else(String::new, |machine| machine.as_str().to_owned())
}

/// When `event` happened, read in UTC with the zone's name.
fn instant(event: &Event) -> MsgArg {
    MsgArg::Timestamp {
        utc_ms: event.at.as_millisecond(),
        zone: None,
    }
}

/// `text` as a header's value: as it is when it is printable ASCII, and
/// else as an RFC 2047 encoded word (`=?UTF-8?Q?…?=`), which ntfy decodes,
/// since a header carries no other characters. Text that holds `=?` is
/// encoded too, so that it isn't read as the start of an encoded word.
fn header_text(text: &str) -> String {
    if text.bytes().all(|byte| matches!(byte, b' '..=b'~')) && !text.contains("=?") {
        return text.to_owned();
    }
    let mut encoded = String::from("=?UTF-8?Q?");
    for byte in text.bytes() {
        match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' => encoded.push(char::from(byte)),
            b' ' => encoded.push('_'),
            _ => {
                encoded.push('=');
                for nibble in [byte >> 4, byte & 0x0f] {
                    if let Some(digit) = char::from_digit(u32::from(nibble), 16) {
                        encoded.push(digit.to_ascii_uppercase());
                    }
                }
            }
        }
    }
    encoded.push_str("?=");
    encoded
}

/// `text`, cut at the last character boundary within [`MAX_MESSAGE_BYTES`].
fn capped(mut text: String) -> String {
    let end = text.floor_char_boundary(MAX_MESSAGE_BYTES);
    text.truncate(end);
    text
}

#[cfg(test)]
mod tests;
