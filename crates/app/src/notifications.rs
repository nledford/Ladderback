//! Telling the channels of the rules an event matches (technical design §11).
//!
//! The use case hears the news a run announces once the operation log has it
//! (§4.4), reads the operation from the log, and makes the domain event of
//! it. Each rule that sends the event reads its channel's secrets and sends
//! one notification, in the rule's template or the default text; the
//! deliveries of one event run side by side. A delivery that fails is
//! reported and not tried again, and the next channel and the next event
//! are sent as usual.

use std::collections::BTreeSet;
use std::sync::Arc;

use api::UiEvent;
use domain::execution::OperationStatus;
use domain::fleet::Hostname;
use domain::notifications::{
    Attempt, Auth, ChannelName, Event, EventKind, Matched, Outcome, RuleName, Subject,
};
use domain::planning::{AgentConfig, Locale};
use domain::secrets::{Redactor, SecretRef, SecretValue, SecretWarning};
use domain::{OperationId, PlanId, RepositoryAlias, Timestamp, Uuid};
use futures::StreamExt;
use futures::channel::mpsc;
use futures::future::{self, join_all};
use futures::stream::BoxStream;

use crate::ports::{
    ConfigError, ConfigStore, Credentials, Destination, Message, Notification, Notifier,
    NotifyError, OperationRecord, OperationStore, SecretResolver,
};
use crate::secrets::SecretWarnings;

/// Why a notification wasn't sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unsent {
    /// A secret of its channel (the URL, the token or the password) couldn't
    /// be read. Nothing was sent.
    SecretUnavailable,
    /// The channel didn't take it.
    Delivery(NotifyError),
}

impl Unsent {
    /// The reason, as the `notification-undelivered` warning's `reason`
    /// argument says it.
    pub fn reason(self) -> &'static str {
        match self {
            Self::SecretUnavailable => "secret-unavailable",
            Self::Delivery(error) => error.reason(),
        }
    }
}

/// A notification that wasn't delivered: which event, by which rule, to
/// which channel, and why. It holds no secret (I4).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Undelivered {
    pub event: EventKind,
    pub rule: RuleName,
    pub channel: ChannelName,
    pub reason: Unsent,
}

/// What telling an event leaves for the daemon to say. Reports hold no
/// operation-store error details or secrets (I4).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Report {
    Undelivered(Undelivered),
    ConfigUnavailable(ConfigError),
    /// The operation could not be read, so its event could not be told.
    OperationLogUnavailable,
}

/// Sends the notifications of the agent's rules.
pub struct Notify {
    config: Arc<dyn ConfigStore>,
    operations: Arc<dyn OperationStore>,
    secrets: Arc<dyn SecretResolver>,
    notifier: Arc<dyn Notifier>,
    warned: Option<SecretWarnings>,
}

/// How the news says an operation went: started, ended with an outcome, or
/// failed and is retried; or that a run of a plan was missed.
enum Turn {
    Started,
    Ended(Outcome),
    Retrying(Attempt),
    /// A planned run of the plan, or a run a stop or a crash owed it, was
    /// missed and isn't made up for (#415, decision 183): no operation ran.
    Missed,
}

/// The start or the end of an operation, or the retry planned after its
/// failure, as the news says it: the operation's ID, how it went and when
/// (for a retry, when the retry runs), as the news writes them. A missed
/// run names its plan in place of an operation, and when it was to run.
struct News {
    operation: String,
    turn: Turn,
    at: String,
}

impl News {
    /// What `news` says of an operation's start or end, or of a retry
    /// planned after it failed; `None` for news that is no event (progress,
    /// a warning, an agent coming or going).
    fn of(news: UiEvent) -> Option<Self> {
        let (operation, turn, at) = match news {
            UiEvent::OperationStarted {
                operation,
                started_at,
                ..
            } => (operation, Turn::Started, started_at),
            UiEvent::OperationSucceeded {
                operation,
                finished_at,
                ..
            } => (operation, Turn::Ended(Outcome::Succeeded), finished_at),
            UiEvent::OperationFailed {
                operation,
                finished_at,
                ..
            } => (operation, Turn::Ended(Outcome::Failed), finished_at),
            UiEvent::BackupRetrying {
                operation,
                attempt,
                attempts,
                at,
                ..
            } => (
                operation,
                Turn::Retrying(Attempt {
                    number: attempt,
                    of: attempts,
                }),
                at,
            ),
            UiEvent::BackupMissed { plan, at } => (plan, Turn::Missed, at),
            _ => return None,
        };
        Some(Self {
            operation,
            turn,
            at,
        })
    }
}

impl Notify {
    pub fn new(
        config: Arc<dyn ConfigStore>,
        operations: Arc<dyn OperationStore>,
        secrets: Arc<dyn SecretResolver>,
        notifier: Arc<dyn Notifier>,
    ) -> Self {
        Self {
            config,
            operations,
            secrets,
            notifier,
            warned: None,
        }
    }

    /// Tells `told` each warning reading a channel's secrets gives (§10.2).
    #[must_use]
    pub fn telling(self, told: SecretWarnings) -> Self {
        Self {
            warned: Some(told),
            ..self
        }
    }

    /// Tells the channels of every rule that sends the event `news` is, and
    /// returns what there is to report: each notification that wasn't
    /// delivered, or a configuration or operation log that couldn't be read.
    /// News that is no event (progress, a warning), and an operation the log
    /// doesn't have, tell nothing.
    pub async fn tell(&self, news: UiEvent) -> Vec<Report> {
        match News::of(news) {
            Some(news) => self.told(news).await,
            None => Vec::new(),
        }
    }

    /// Tells the channels of every rule that sends `repo.maintenance_paused`
    /// that this machine's maintenance of `repository` has been paused for
    /// want of a lease since `since`. Returns whether a rule's channel took
    /// it, and what there is to report, as [`Self::tell`] does.
    pub async fn tell_paused(
        &self,
        repository: &RepositoryAlias,
        since: Timestamp,
    ) -> (bool, Vec<Report>) {
        let config = match self.config.load().await {
            Ok(config) => config,
            Err(error) => return (false, vec![Report::ConfigUnavailable(error)]),
        };
        let event = Event::maintenance_paused(repository.clone(), since);
        let matched = config.notifications().matching(&event).count();
        let reports = self.deliver(&config, &event).await;
        (reports.len() < matched, reports)
    }

    /// Tells the channels of every rule that sends `repo.claim_rejected`
    /// that the hub refused this machine's claim of `repository`, noted at
    /// `at`: `held_by` maintains it, or, with none, another machine uses
    /// it (decision 210). Returns whether a rule's channel took it, and
    /// what there is to report, as [`Self::tell`] does.
    pub async fn tell_claim_rejected(
        &self,
        repository: &RepositoryAlias,
        held_by: Option<Hostname>,
        at: Timestamp,
    ) -> (bool, Vec<Report>) {
        let config = match self.config.load().await {
            Ok(config) => config,
            Err(error) => return (false, vec![Report::ConfigUnavailable(error)]),
        };
        let event = Event::claim_rejected(repository.clone(), held_by, at);
        let matched = config.notifications().matching(&event).count();
        let reports = self.deliver(&config, &event).await;
        (reports.len() < matched, reports)
    }

    /// Tells the channels of every rule that sends each of the machines'
    /// `events`, `machine.offline` or `machine.online` (§16, decision 168),
    /// reading the configuration once. Returns, for each event in turn,
    /// whether a rule sends it, whether or not its channel took it, since
    /// each notification is tried once (decision 74), and what there is to
    /// report, as [`Self::tell`] does: a configuration that can't be read
    /// sends none, and is reported once.
    pub async fn tell_machines(&self, events: &[Event]) -> (Vec<bool>, Vec<Report>) {
        if events.is_empty() {
            return (Vec::new(), Vec::new());
        }
        let config = match self.config.load().await {
            Ok(config) => config,
            Err(error) => {
                return (
                    vec![false; events.len()],
                    vec![Report::ConfigUnavailable(error)],
                );
            }
        };
        self.tell_machines_under(&config, events).await
    }

    /// The configuration whose rules this tells, read now.
    #[expect(
        clippy::result_large_err,
        reason = "the configuration store's own error, which the watch reports as it is"
    )]
    pub(crate) async fn config(&self) -> Result<AgentConfig, ConfigError> {
        self.config.load().await
    }

    /// Tells each of `events` as [`Self::tell_machines`] does, by the rules
    /// of `config`, a configuration already read, so what named the events
    /// and what tells them read the same one.
    pub(crate) async fn tell_machines_under(
        &self,
        config: &AgentConfig,
        events: &[Event],
    ) -> (Vec<bool>, Vec<Report>) {
        let mut sent = Vec::with_capacity(events.len());
        let mut reports = Vec::new();
        for event in events {
            sent.push(config.notifications().matching(event).next().is_some());
            reports.extend(self.deliver(config, event).await);
        }
        (sent, reports)
    }

    /// Tells the event `news` is, as [`Self::tell`] does.
    async fn told(&self, news: News) -> Vec<Report> {
        let News {
            operation,
            turn,
            at,
        } = news;
        let config = match self.config.load().await {
            Ok(config) => config,
            Err(error) => return vec![Report::ConfigUnavailable(error)],
        };
        if let Turn::Missed = turn {
            return self.told_missed(&config, &operation, &at).await;
        }
        let notifications = config.notifications();
        if notifications.rules().is_empty() {
            return Vec::new();
        }
        let Ok(id) = Uuid::try_parse(&operation) else {
            return Vec::new();
        };
        let detail = match self.operations.get(OperationId::from_uuid(id)).await {
            Ok(Some(detail)) => detail,
            Ok(None) => return Vec::new(),
            Err(_) => return vec![Report::OperationLogUnavailable],
        };
        let record = &detail.record;
        let at = at.parse::<Timestamp>().ok().or(match turn {
            Turn::Started => record.started_at,
            Turn::Ended(_) => record.finished_at,
            Turn::Retrying(_) | Turn::Missed => None,
        });
        let Some(at) = at else {
            return Vec::new();
        };
        let plan_repository = config
            .plans()
            .iter()
            .find(|plan| record.target.plan.as_ref() == Some(&plan.id))
            .map(|plan| &plan.repository);
        let subject = Subject {
            operation: record.id,
            kind: record.kind,
            target: &record.target,
            repository: record.repository_alias.as_ref().or(plan_repository),
            status: &record.status,
            warnings: &record.warning_kinds,
        };
        let event = match turn {
            Turn::Started => Event::started(subject, at),
            Turn::Ended(outcome) => Event::ended(subject, with_warnings(outcome, record), at),
            Turn::Retrying(attempt) => Event::retrying(subject, attempt, at),
            Turn::Missed => None,
        };
        let Some(event) = event else {
            return Vec::new();
        };
        self.deliver(&config, &event).await
    }

    /// Tells `backup.missed` for the run of the plan `plan` that was to run
    /// at `at`, as the news writes them, on the repository `config` gives
    /// the plan (#415, decision 183). News that names no plan or no time
    /// tells nothing.
    async fn told_missed(&self, config: &AgentConfig, plan: &str, at: &str) -> Vec<Report> {
        let (Ok(plan), Ok(at)) = (PlanId::parse(plan), at.parse::<Timestamp>()) else {
            return Vec::new();
        };
        let repository = config
            .plans()
            .iter()
            .find(|held| held.id == plan)
            .map(|held| held.repository.clone());
        self.deliver(config, &Event::missed(plan, repository, at))
            .await
    }

    /// Tells `backup.overdue` of `plan`, overdue since `at` (decision 252,
    /// point 7), on the repository the configuration gives the plan: to
    /// the rules among `rules` that send it, or to every rule that sends it
    /// when `rules` is `None`. Returns the rules whose channel didn't take
    /// it, which a later try tells again and no other, or `None` when the
    /// configuration can't be read and nothing was tried; and what there is
    /// to report, as [`Self::tell`] does.
    pub async fn tell_overdue(
        &self,
        plan: &PlanId,
        at: Timestamp,
        rules: Option<&BTreeSet<RuleName>>,
    ) -> (Option<BTreeSet<RuleName>>, Vec<Report>) {
        let config = match self.config.load().await {
            Ok(config) => config,
            Err(error) => return (None, vec![Report::ConfigUnavailable(error)]),
        };
        let repository = config
            .plans()
            .iter()
            .find(|held| held.id == *plan)
            .map(|held| held.repository.clone());
        let event = Event::overdue(plan.clone(), repository, at);
        let locale = config.agent().locale.as_ref();
        let deliveries = config
            .notifications()
            .matching(&event)
            .filter(|matched| rules.is_none_or(|rules| rules.contains(matched.rule)))
            .map(|matched| self.send(matched, &event, locale));
        let undelivered: Vec<Undelivered> =
            join_all(deliveries).await.into_iter().flatten().collect();
        let untold = undelivered
            .iter()
            .map(|unsent| unsent.rule.clone())
            .collect();
        (
            Some(untold),
            undelivered.into_iter().map(Report::Undelivered).collect(),
        )
    }

    /// Sends `event` to the channels of every rule of `config` that sends
    /// it, and reports each notification that wasn't delivered.
    async fn deliver(&self, config: &AgentConfig, event: &Event) -> Vec<Report> {
        let locale = config.agent().locale.as_ref();
        let deliveries = config
            .notifications()
            .matching(event)
            .map(|matched| self.send(matched, event, locale));
        join_all(deliveries)
            .await
            .into_iter()
            .flatten()
            .map(Report::Undelivered)
            .collect()
    }

    /// Tells each piece of `news` in turn until the stream ends, giving
    /// `report` what there is to report of each.
    ///
    /// A subscriber's queue on the bus is short and loses its oldest events
    /// once it is full (§4.4), and a delivery can take its whole timeout. So
    /// the starts, ends and planned retries are read off the bus as they
    /// come, while a slow channel is still being told, and wait their turn
    /// here: one per start and end of a run and per retry planned, never per
    /// warning or progress, so a run's warnings can't push another run's end
    /// out of the queue.
    pub async fn run(&self, news: BoxStream<'static, UiEvent>, mut report: impl FnMut(Report)) {
        let (waiting, mut turns) = mpsc::unbounded();
        let read = news
            .filter_map(|next| future::ready(News::of(next).map(Ok)))
            .forward(waiting);
        let tell = async {
            while let Some(next) = turns.next().await {
                for told in self.told(next).await {
                    report(told);
                }
            }
        };
        // The reading can't fail: the turns are read until it ends.
        let (_, ()) = futures::join!(read, tell);
    }

    /// Sends `event` to the channel of `matched`, a default message in the
    /// agent's `locale`, or says why it wasn't.
    async fn send(
        &self,
        matched: Matched<'_>,
        event: &Event,
        locale: Option<&Locale>,
    ) -> Option<Undelivered> {
        let unsent = |reason| Undelivered {
            event: event.kind,
            rule: matched.rule.clone(),
            channel: matched.channel_name.clone(),
            reason,
        };
        let Some(destination) = self.destination(matched).await else {
            return Some(unsent(Unsent::SecretUnavailable));
        };
        let message = match matched.template {
            Some(template) => Message::Custom(template.render(event)),
            None => Message::Default,
        };
        let notification = Notification {
            destination,
            event: event.clone(),
            message,
            locale: locale.cloned(),
        };
        self.notifier
            .deliver(&notification)
            .await
            .err()
            .map(|error| unsent(Unsent::Delivery(error)))
    }

    /// The channel's URL and credentials, read for this delivery, or `None`
    /// when one of its secrets can't be read. What reading them warned of is
    /// told either way, masked of every secret read (I4).
    async fn destination(&self, matched: Matched<'_>) -> Option<Destination> {
        let mut read = ChannelRead::default();
        let destination = self.read_destination(matched, &mut read).await;
        if let Some(told) = &self.warned {
            read.tell(told);
        }
        destination
    }

    async fn read_destination(
        &self,
        matched: Matched<'_>,
        read: &mut ChannelRead,
    ) -> Option<Destination> {
        let secrets = self.secrets.as_ref();
        let channel = matched.channel;
        let url = read.secret(secrets, channel.url()).await?;
        let auth = match channel.auth() {
            None => None,
            Some(Auth::Bearer(token)) => {
                Some(Credentials::Bearer(read.secret(secrets, token).await?))
            }
            Some(Auth::Basic { username, password }) => Some(Credentials::Basic {
                username: username.clone(),
                password: read.secret(secrets, password).await?,
            }),
        };
        Some(Destination {
            kind: channel.kind(),
            url,
            auth,
        })
    }
}

/// The secrets one delivery read, and what reading them warned of, each
/// once.
#[derive(Default)]
struct ChannelRead {
    values: Vec<SecretValue>,
    warnings: Vec<SecretWarning>,
}

impl ChannelRead {
    async fn secret(
        &mut self,
        secrets: &dyn SecretResolver,
        secret: &SecretRef,
    ) -> Option<SecretValue> {
        let resolved = secrets.resolve(secret).await.ok()?;
        for warning in resolved.warnings {
            if !self.warnings.contains(&warning) {
                self.warnings.push(warning);
            }
        }
        self.values.push(resolved.value.clone());
        Some(resolved.value)
    }

    /// Tells `told` each warning, its path masked of every secret read.
    fn tell(self, told: &SecretWarnings) {
        let redactor = Redactor::new(&self.values);
        for warning in &self.warnings {
            told(&warning.masked(&redactor));
        }
    }
}

/// A success the log records with warnings is told as one. The log's status
/// says so whenever the run recorded a warning (`Operation::succeed`), or
/// was given one after it ended (`Operation::attach_warning`).
fn with_warnings(outcome: Outcome, record: &OperationRecord) -> Outcome {
    match outcome {
        Outcome::Succeeded if record.status == OperationStatus::SucceededWithWarnings => {
            Outcome::SucceededWithWarnings
        }
        other => other,
    }
}
