//! Telling the machine's own rules of a fork its hub pin keeps (technical
//! design §7.2, §4.2): the held connection looks for one every
//! [`GRANTS_EVERY`], tells it once a rule takes it, and marks it told in the
//! pin.

use domain::SignedDuration;
use domain::fleet::ForkId;
use domain::notifications::Event;

use super::{GRANTS_EVERY, Holding, HubAlerts, SyncFailure, SyncWithHub};
use crate::notifications::Report;
use crate::pairing::{AgentChannel, ForkMarkFailed};

impl SyncWithHub {
    /// Tells the machine's rules of the fork its pin keeps, on the held
    /// `channel`, at the connection's first look and every [`GRANTS_EVERY`]
    /// after: a fork the person gave an address to is found meanwhile. Only
    /// the telling runs while the heartbeat at `beat_at` goes on, so a rule
    /// slow to answer holds up no heartbeat; the mark, which holds the
    /// pairing attempt, runs after it, so no heartbeat's round trip holds
    /// the attempt (decision 212).
    pub(super) async fn look_for_fork(
        &self,
        channel: &mut AgentChannel,
        beat_at: &mut SignedDuration,
        holding: &mut Holding,
    ) -> Result<(), SyncFailure> {
        if self.hub_alerts.is_none() {
            return Ok(());
        }
        let now = self.clock.now();
        // A clock set back counts as time passed.
        if holding
            .fork_looked
            .is_some_and(|at| now.duration_since(at).abs() < GRANTS_EVERY)
        {
            return Ok(());
        }
        holding.fork_looked = Some(now);
        let Some((alerts, id, event)) = self.fork_due(holding).await else {
            return Ok(());
        };
        if let Some(event) = event {
            let told = self
                .beating_while(
                    channel,
                    beat_at,
                    holding,
                    alerts.notify.tell_machines(&[event]),
                )
                .await?;
            if !fork_sent(alerts, holding, id, told) {
                return Ok(());
            }
        }
        self.mark_fork(holding, id).await;
        Ok(())
    }

    /// Tells the machine's rules `hub.forked` of the fork its pin keeps,
    /// once, then marks it told in the pin (decision 212).
    pub(super) async fn tell_fork(&self, holding: &mut Holding) {
        let Some((alerts, id, event)) = self.fork_due(holding).await else {
            return;
        };
        if let Some(event) = event {
            let told = alerts.notify.tell_machines(&[event]).await;
            if !fork_sent(alerts, holding, id, told) {
                return;
            }
        }
        self.mark_fork(holding, id).await;
    }

    /// The fork the pin keeps and hasn't marked told, while the sync tells
    /// the machine's rules, with its `hub.forked`; none for a fork told
    /// whose mark the pin hasn't taken, which is only to mark. A pin that
    /// reads and keeps no untold fork of the one told forgets it.
    async fn fork_due(&self, holding: &mut Holding) -> Option<(&HubAlerts, ForkId, Option<Event>)> {
        let alerts = self.hub_alerts.as_ref()?;
        // A pin that doesn't read says nothing of the fork told.
        let to_tell = self.connect.fork_to_tell().await.ok()?;
        let id = to_tell.as_ref().map(|(id, _)| *id);
        // A pin that keeps no untold fork of the one told, none or another
        // or that one marked, says from now on whether a fork is told, so a
        // later fork of the same keys and instant is told, and its mark's
        // refusal logged.
        if holding.fork_told != id {
            holding.forget_fork();
        }
        let (id, hubs) = to_tell?;
        let event = (holding.fork_told != Some(id))
            .then(|| Event::hub_forked(self.hostname.clone(), &hubs));
        Some((alerts, id, event))
    }

    /// Marks `id` told in the pin. A pin that can't take the mark is
    /// logged once a fork; the fork stays told in memory meanwhile.
    async fn mark_fork(&self, holding: &mut Holding, id: ForkId) {
        match self.connect.fork_told(id).await {
            // The pin keeps the mark, or no longer keeps the fork: it says
            // from now on whether a fork is told, so a later fork of the
            // same keys and instant is told, and its mark's refusal logged.
            Ok(()) => holding.forget_fork(),
            // Another attempt holds the counter, or the pin didn't read:
            // the next look marks it.
            Err(ForkMarkFailed::Read(_)) => {}
            Err(failed) => {
                if holding.fork_mark_warned != Some(id) {
                    log::warn!(
                        "the pin couldn't keep that this machine's rules were told of two hubs \
                         recovered from one Recovery Kit; a restart tells them once more: \
                         {failed:?}"
                    );
                    holding.fork_mark_warned = Some(id);
                }
            }
        }
    }
}

impl Holding {
    /// Leaves it to the pin to say whether a fork is told, and whether its
    /// mark's refusal was logged.
    fn forget_fork(&mut self) {
        self.fork_told = None;
        self.fork_mark_warned = None;
    }
}

/// Takes what telling `hub.forked` of `id` did: what it left to report is
/// reported when it changed, and once a rule sent it, the fork is told in
/// `holding`. A fork no rule sends stays to tell, so a rule added later
/// tells it. Says whether a rule sent it.
fn fork_sent(
    alerts: &HubAlerts,
    holding: &mut Holding,
    id: ForkId,
    (sent, reports): (Vec<bool>, Vec<Report>),
) -> bool {
    if reports != holding.fork_reports {
        reports
            .iter()
            .for_each(|report| (alerts.report)(report.clone()));
        holding.fork_reports = reports;
    }
    let sent = sent.first() == Some(&true);
    if sent {
        holding.fork_told = Some(id);
    }
    sent
}
