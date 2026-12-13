//! The connection the agent's loop holds open while the hub has approved it
//! (technical design §7.2, §4.2; §16, decision 159): what is due is told as
//! it comes, with a heartbeat every
//! [`HEARTBEAT_EVERY`], the hub's commands are answered, and the machine's
//! rules are told when the hub can't be reached and when it can again.

use domain::fleet::{ForkId, HEARTBEAT_EVERY, HubContact};
use domain::notifications::Event;
use domain::{SignedDuration, Timestamp};
use futures::future::{Either, select};

use super::{HubAlerts, POLL, SyncFailure, SyncWithHub};
use crate::conditions;
use crate::hub_commands::Heard;
use crate::notifications::Report;
use crate::pairing::{AgentChannel, ChannelError, Connected};

/// What the sync loop keeps from one connection to the next.
#[derive(Default)]
pub(super) struct Holding {
    /// Whether the outbox couldn't be read at the last look, so a streak
    /// of failed reads is logged once.
    pub(super) unreadable: bool,
    /// Whether the configuration couldn't be read for the leases at the
    /// last try, so a streak of those is logged once.
    pub(super) unconfigured: bool,
    /// Whether the hub answered a heartbeat on the connection held now.
    pub(super) answered: bool,
    /// Whether the scheduler's pulse was stale at the last look; none
    /// before the first.
    pub(super) stalled: Option<bool>,
    /// Whether a stale pulse was said in the log, so its return is too.
    pub(super) warned: bool,
    /// When the hub last answered the machine approved, and whether its
    /// outage was told (decision 199).
    pub(super) contact: HubContact,
    /// What telling `hub.unreachable` last left to report, so a streak of
    /// the same is reported once.
    pub(super) alert_reports: Vec<Report>,
    /// The fork a rule was sent `hub.forked` of, kept here until the pin
    /// takes the mark, or a look sees the pin keep no untold fork of it, so
    /// a pin that can't take the mark tells it at most once a daemon start
    /// (decision 212).
    pub(super) fork_told: Option<ForkId>,
    /// What telling `hub.forked` last left to report, so a streak of the
    /// same is reported once.
    pub(super) fork_reports: Vec<Report>,
    /// The fork whose mark the pin refused, said in the log once while
    /// `fork_told` holds it, and forgotten with it.
    pub(super) fork_mark_warned: Option<ForkId>,
    /// When the held connection last looked for a fork to tell, so it
    /// looks again only every [`GRANTS_EVERY`].
    ///
    /// [`GRANTS_EVERY`]: super::GRANTS_EVERY
    pub(super) fork_looked: Option<Timestamp>,
    /// The streak of sessions the pinned hub refused for the machine's
    /// build, until a handshake passes.
    pub(super) refused: Option<super::refused::Refused>,
    /// What telling `hub.refused` last left to report, so a streak of the
    /// same is reported once.
    pub(super) refused_reports: Vec<Report>,
}

impl SyncWithHub {
    /// Holds the approved connection `channel` until it fails: a heartbeat
    /// at once, so the hub shows the machine online, then what is due every
    /// [`POLL`] and a heartbeat every [`HEARTBEAT_EVERY`]; why it ended.
    /// The first answered heartbeat tells the machine's rules
    /// `hub.reachable` when they were told `hub.unreachable`, while the
    /// heartbeats go on (decision 199).
    /// It tells them `hub.forked` of a fork its pin keeps at its first look
    /// and every [`GRANTS_EVERY`] after, while the heartbeats go on
    /// (decision 215).
    ///
    /// [`GRANTS_EVERY`]: super::GRANTS_EVERY
    pub(super) async fn hold(
        &self,
        connected: &Connected,
        mut channel: AgentChannel,
        holding: &mut Holding,
    ) -> SyncFailure {
        let mut beat_at = self.clock.monotonic();
        if let Err(failure) = self.beat(&mut channel, &mut beat_at).await {
            return failure;
        }
        holding.answered = true;
        if let Some(at) = self.answered_beat(holding)
            && let Some(alerts) = &self.hub_alerts
            && let Err(failure) = self
                .beating_while(
                    &mut channel,
                    &mut beat_at,
                    holding,
                    self.tell_reachable(alerts, at),
                )
                .await
        {
            return failure;
        }
        // Each connection asks for the leases at its first look.
        let mut leased_at = None;
        // And looks for a fork to tell at its first look.
        holding.fork_looked = None;
        loop {
            if self.stalled(holding) {
                return SyncFailure::Stalled;
            }
            if let Err(failure) = self
                .tell_due(
                    connected,
                    &mut channel,
                    &mut beat_at,
                    &mut leased_at,
                    holding,
                )
                .await
            {
                return failure;
            }
            if let Err(failure) = self.answer_held(&mut channel).await {
                return failure;
            }
            if let Err(failure) = self
                .look_for_fork(&mut channel, &mut beat_at, holding)
                .await
            {
                return failure;
            }
            if self.clock.monotonic() >= beat_at {
                if let Err(failure) = self.beat(&mut channel, &mut beat_at).await {
                    return failure;
                }
                self.answered_beat(holding);
            }
            let left = beat_at.saturating_sub(self.clock.monotonic());
            // The hub's command, if one comes before the next poll, is
            // answered at once.
            let heard = {
                let sleep = std::pin::pin!(self.clock.sleep(POLL.min(left)));
                let listen = std::pin::pin!(self.listen(&mut channel));
                match select(sleep, listen).await {
                    Either::Left(((), _)) => None,
                    Either::Right((heard, _)) => Some(heard),
                }
            };
            if let Some(heard) = heard
                && let Err(failure) = self.reply(&mut channel, heard).await
            {
                return failure;
            }
        }
    }

    /// `work`, while a heartbeat goes out on `channel` whenever one is due
    /// at `beat_at`, so the hub keeps a connection that waits on it, and
    /// each command the hub sends meanwhile is answered. A scheduler's
    /// pulse gone stale by a heartbeat's turn ends it with
    /// [`SyncFailure::Stalled`] instead (decision 196).
    pub(super) async fn beating_while<T>(
        &self,
        channel: &mut AgentChannel,
        beat_at: &mut SignedDuration,
        holding: &mut Holding,
        work: impl Future<Output = T>,
    ) -> Result<T, SyncFailure> {
        let mut work = std::pin::pin!(work);
        loop {
            let left = beat_at.saturating_sub(self.clock.monotonic());
            let woke = {
                let sleep = std::pin::pin!(self.clock.sleep(left));
                let listen = std::pin::pin!(self.listen(channel));
                match select(work.as_mut(), select(sleep, listen)).await {
                    Either::Left((done, _)) => return Ok(done),
                    Either::Right((Either::Left(((), _)), _)) => None,
                    Either::Right((Either::Right((heard, _)), _)) => Some(heard),
                }
            };
            match woke {
                None if self.stalled(holding) => return Err(SyncFailure::Stalled),
                None => {
                    self.beat(channel, beat_at).await?;
                    self.answered_beat(holding);
                }
                Some(heard) => self.reply(channel, heard).await?,
            }
        }
    }

    /// The hub's next command or read on `channel`, when the sync takes
    /// them; otherwise it never comes, and a frame the hub sends unasked
    /// waits for the next read.
    async fn listen(&self, channel: &mut AgentChannel) -> Result<Heard, ChannelError> {
        if self.commands.is_none() {
            return std::future::pending().await;
        }
        channel.listen().await
    }

    /// Answers `heard`, the hub's command or read, on `channel`, or ends
    /// the connection with why the listen failed.
    async fn reply(
        &self,
        channel: &mut AgentChannel,
        heard: Result<Heard, ChannelError>,
    ) -> Result<(), SyncFailure> {
        let heard = heard.map_err(SyncFailure::Channel)?;
        match &self.commands {
            Some(answer) => answer
                .answer_heard(channel, &heard)
                .await
                .map_err(SyncFailure::Channel),
            None => Ok(()),
        }
    }

    /// Answers each command the hub sent while the machine waited for
    /// another message.
    pub(super) async fn answer_held(&self, channel: &mut AgentChannel) -> Result<(), SyncFailure> {
        match &self.commands {
            Some(answer) => answer
                .answer_held(channel)
                .await
                .map_err(SyncFailure::Channel),
            None => Ok(()),
        }
    }

    /// Sends a heartbeat on `channel`, naming the backups the machine runs,
    /// and waits for the hub's answer, whose prunes held the machine's
    /// leases keep; the next is due [`HEARTBEAT_EVERY`] after.
    async fn beat(
        &self,
        channel: &mut AgentChannel,
        beat_at: &mut SignedDuration,
    ) -> Result<(), SyncFailure> {
        let running = self.running.as_ref().and_then(|running| running.listed());
        channel
            .send_heartbeat(running.as_deref())
            .await
            .map_err(SyncFailure::Channel)?;
        let held = channel
            .receive_heartbeat_ack()
            .await
            .map_err(SyncFailure::Channel)?;
        if let Some(leasing) = &self.leases {
            leasing.leases.heard_holds(held);
        }
        *beat_at = self.clock.monotonic().saturating_add(HEARTBEAT_EVERY);
        Ok(())
    }

    /// Whether the scheduler's pulse is stale, so no connection is held;
    /// never without a pulse. A pulse that goes stale after it was fresh
    /// is said in the log, and its return; one stale from the start, as
    /// before the scheduler's first pass, isn't.
    pub(super) fn stalled(&self, holding: &mut Holding) -> bool {
        let stalled = self.pulse.as_ref().is_some_and(|pulse| pulse.stale());
        let was = holding.stalled.replace(stalled);
        if stalled && was == Some(false) {
            log::warn!(
                "the scheduler hasn't passed for over 5 minutes and 30 seconds: the connection \
                 to the hub is let go of until it passes again, so the hub shows this machine \
                 offline"
            );
            holding.warned = true;
        } else if !stalled && holding.warned {
            log::info!("the scheduler passes again: connecting to the hub");
            holding.warned = false;
        }
        stalled
    }

    /// Tells the machine's rules, through `alerts`, `hub.reachable` at
    /// `at`, when the hub answered a heartbeat again after they were told
    /// `hub.unreachable`.
    async fn tell_reachable(&self, alerts: &HubAlerts, at: Timestamp) {
        let event = Event::hub_reachable(self.hostname.clone(), at);
        let (_, reports) = alerts.notify.tell_machines(&[event]).await;
        reports
            .into_iter()
            .for_each(|report| (alerts.report)(report));
    }

    /// The hub answered a heartbeat on the connection held: the count of
    /// its outage starts over. When the machine's rules were told
    /// `hub.unreachable`, the time it answered, which `hub.reachable`
    /// tells. Only the connection's first answer can return one, since no
    /// alert is told while a connection is held.
    fn answered_beat(&self, holding: &mut Holding) -> Option<Timestamp> {
        self.hub_alerts.as_ref()?;
        holding
            .contact
            .reached(conditions::sample(self.clock.as_ref()))
    }

    /// Tells the machine's rules `hub.unreachable` when it is due; how
    /// long until it falls due, when it is still to come. An alert no rule
    /// sent stays due (decision 199).
    pub(super) async fn alert_unreachable(&self, holding: &mut Holding) -> Option<SignedDuration> {
        let alerts = self.hub_alerts.as_ref()?;
        let now = conditions::sample(self.clock.as_ref());
        if let Some(since) = holding.contact.due(now) {
            let event = Event::hub_unreachable(self.hostname.clone(), since);
            let (sent, reports) = alerts.notify.tell_machines(&[event]).await;
            // Each retry tells the alert again while it stays due: what is
            // left to report is said only when it changes.
            if reports != holding.alert_reports {
                reports
                    .iter()
                    .for_each(|report| (alerts.report)(report.clone()));
                holding.alert_reports = reports;
            }
            if sent.first() == Some(&true) {
                holding.contact.alerted();
            }
        }
        holding.contact.until_due(now)
    }

    /// Tells the machine's rules `hub.unreachable` when it is due, then
    /// waits `next`, or until the alert falls due if sooner, while it tells
    /// them `hub.forked` of a fork the session found or one kept before
    /// (decisions 199, 212 and 215), then `hub.refused` of a streak of
    /// refused sessions not yet told (#2031). A channel slow to take either
    /// holds up no alert due now. It holds up the next connection, and a
    /// `hub.unreachable` that falls due meanwhile or that no rule took, by
    /// what the tellings outlast the wait: at most one channel's telling
    /// for each, its secrets read and its delivery timeout, since the
    /// channels are told together, once a fork and once a streak.
    pub(super) async fn after_session(&self, holding: &mut Holding, next: SignedDuration) {
        // The loop wakes when the alert falls due, not at the next retry
        // only, which can be 5 minutes later.
        let until_due = self.alert_unreachable(holding).await;
        let wait = until_due.map_or(next, |until| until.min(next));
        let tell = async {
            self.tell_fork(holding).await;
            self.tell_refused(holding).await;
        };
        futures::join!(tell, self.clock.sleep(wait));
    }
}
