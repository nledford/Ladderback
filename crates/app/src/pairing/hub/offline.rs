//! The hub's offline alerts (technical design §7.2, §11; §16, decision
//! 168): every [`MACHINES_WATCHED_EVERY`], the hub tells its notification
//! rules, once, of each approved machine offline for
//! [`OFFLINE_ALERT_AFTER`](domain::fleet::OFFLINE_ALERT_AFTER) on its
//! monotonic clock, with `machine.offline`, and of each that came back
//! after such an alert, with `machine.online`. It tells each view of the
//! Recovery Kit recorded since, by the page or by `ladderback
//! recovery-kit`, with `hub.recovery_kit_viewed`, and its confirmation with
//! `hub.recovery_kit_confirmed` (decision 120, "The recovery key"), and
//! each claim of a machine it refused and hasn't told, with
//! `repo.claim_rejected` (decision 210).

use std::sync::{Arc, Mutex, PoisonError};

use domain::fleet::{AgentStatus, KitView};
use domain::notifications::{Event, EventKind};
use domain::{AgentId, SignedDuration, Timestamp};

use super::HubPairing;
use crate::conditions;
use crate::notifications::{Notify, Report};
use crate::ports::{KeptRefusal, StoreError};

/// How often the hub watches its machines for offline alerts: an alert
/// goes out at most this long after the machine has been offline 15
/// minutes, and a return at most this long after it came back.
pub const MACHINES_WATCHED_EVERY: SignedDuration = SignedDuration::from_secs(30);

/// Watches the hub's machines and tells its notification rules when one
/// has stayed offline, and when one it alerted came back.
pub struct WatchMachines {
    pairing: Arc<HubPairing>,
    notify: Arc<Notify>,
    /// The views of the kit this watch has sent but couldn't mark told:
    /// they aren't sent again while the daemon runs, and are marked told
    /// at a later watch.
    sent_views: Mutex<Vec<KitView>>,
    /// The numbers of the refused claims this watch has sent but couldn't
    /// mark told, kept as the kit's views are.
    sent_refusals: Mutex<Vec<u64>>,
}

impl WatchMachines {
    pub fn new(pairing: Arc<HubPairing>, notify: Arc<Notify>) -> Self {
        Self {
            pairing,
            notify,
            sent_views: Mutex::new(Vec::new()),
            sent_refusals: Mutex::new(Vec::new()),
        }
    }

    /// Tells each alert now due, the returns first, then each view of the
    /// kit, then each refused claim not yet told, and returns what telling
    /// them left to report. An offline alert no rule sent, as while none
    /// sends `machine.offline` or the configuration can't be read, is due
    /// again at the next watch. Machines that can't be read leave the
    /// kit's views to tell.
    pub async fn watch(&self) -> Vec<Report> {
        let mut reports = match self.pairing.alerts_due().await {
            Ok(due) => self.tell_alerts(due).await,
            Err(error) => {
                log::warn!("the hub couldn't read its machines to watch them: {error:?}");
                Vec::new()
            }
        };
        reports.extend(self.tell_kit_views().await);
        reports.extend(self.tell_refusals().await);
        reports
    }

    /// Tells each refused claim not yet told and not sent already, and
    /// marks them told, whether or not a rule sends them, as the kit's
    /// views are: only a configuration that can't be read leaves them due
    /// at the next watch. Refusals sent whose marking failed are kept here
    /// and marked at the next watch, never sent again (decision 210).
    async fn tell_refusals(&self) -> Vec<Report> {
        let untold = match self.pairing.untold_refusals().await {
            Ok(untold) => untold,
            Err(error) => {
                log::warn!("the hub couldn't read the claims it refused: {error:?}");
                return Vec::new();
            }
        };
        // Taken out while the refusals are told, and put back after: the
        // daemon runs one watch at a time. A refusal sent and not yet
        // marked that has ended since needs no marking, so what is kept
        // never outgrows the refusals still untold.
        let mut sent = std::mem::take(&mut *self.refusals_sent());
        sent.retain(|number| untold.iter().any(|refusal| refusal.number == *number));
        let due: Vec<KeptRefusal> = untold
            .into_iter()
            .filter(|refusal| !sent.contains(&refusal.number))
            .collect();
        let mut reports = Vec::new();
        if !due.is_empty() {
            let (told, telling) = self.tell_refused(due).await;
            sent.extend(told);
            reports = telling;
        }
        if !sent.is_empty() {
            match self.pairing.refusals_told(&sent).await {
                Ok(()) => sent.clear(),
                Err(error) => {
                    log::warn!("the hub couldn't mark the claims it refused told: {error:?}");
                }
            }
        }
        *self.refusals_sent() = sent;
        reports
    }

    /// Tells each of `due` by the hub's configuration, read once, so what
    /// names its repository and what tells it read the same one. Returns
    /// the numbers of the refusals told and what telling them left to
    /// report: a configuration that can't be read tells none.
    async fn tell_refused(&self, due: Vec<KeptRefusal>) -> (Vec<u64>, Vec<Report>) {
        let config = match self.notify.config().await {
            Ok(config) => config,
            Err(error) => return (Vec::new(), vec![Report::ConfigUnavailable(error)]),
        };
        let events = match self.pairing.refusal_events(due, &config).await {
            Ok(events) => events,
            Err(error) => {
                log::warn!("the hub couldn't read the machines it refused: {error:?}");
                return (Vec::new(), Vec::new());
            }
        };
        let (told, events): (Vec<u64>, Vec<Event>) = events.into_iter().unzip();
        let (_, reports) = self.notify.tell_machines_under(&config, &events).await;
        (told, reports)
    }

    /// Tells the machines' events `due`.
    async fn tell_alerts(&self, due: Vec<(AgentId, Event)>) -> Vec<Report> {
        let (agents, events): (Vec<AgentId>, Vec<Event>) = due.into_iter().unzip();
        let (sent, reports) = self.notify.tell_machines(&events).await;
        for ((agent, event), sent) in agents.into_iter().zip(&events).zip(sent) {
            if !sent && event.kind == EventKind::MachineOffline {
                self.pairing.alert_untold(agent, event.at);
            }
        }
        reports
    }

    /// Tells each view of the kit not yet told and not sent already,
    /// oldest first, and marks them told, whether or not a rule sends
    /// them: only a configuration that can't be read leaves them due at
    /// the next watch. Views sent whose marking failed are kept here and
    /// marked at the next watch, never sent again.
    async fn tell_kit_views(&self) -> Vec<Report> {
        let untold = match self.pairing.kit_views_due().await {
            Ok(untold) => untold,
            Err(error) => {
                log::warn!("the hub couldn't read the recovery kit's views: {error:?}");
                return Vec::new();
            }
        };
        // Taken out while the views are told, and put back after: the
        // daemon runs one watch at a time.
        let mut sent = std::mem::take(&mut *self.sent());
        let mut already = sent.clone();
        let due: Vec<KitView> = untold
            .into_iter()
            .filter(|view| match already.iter().position(|kept| kept == view) {
                Some(at) => {
                    already.remove(at);
                    false
                }
                None => true,
            })
            .collect();
        let mut reports = Vec::new();
        if !due.is_empty() {
            let events: Vec<Event> = due.iter().cloned().map(Event::of_kit).collect();
            let (_, told) = self.notify.tell_machines(&events).await;
            let unread = told
                .iter()
                .any(|report| matches!(report, Report::ConfigUnavailable(_)));
            reports = told;
            if !unread {
                sent.extend(due);
            }
        }
        if !sent.is_empty() {
            match self.pairing.kit_views_told(&sent).await {
                Ok(()) => sent.clear(),
                Err(error) => {
                    log::warn!("the hub couldn't mark the recovery kit's views told: {error:?}");
                }
            }
        }
        *self.sent() = sent;
        reports
    }

    fn sent(&self) -> std::sync::MutexGuard<'_, Vec<KitView>> {
        self.sent_views
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn refusals_sent(&self) -> std::sync::MutexGuard<'_, Vec<u64>> {
        self.sent_refusals
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests;

impl HubPairing {
    /// The machines' events due now, each with its machine: the returns
    /// first, in the order they came back, then the machines offline for
    /// 15 minutes, by machine ID. Each machine is named by the hostname it
    /// paired under.
    async fn alerts_due(&self) -> Result<Vec<(AgentId, Event)>, StoreError> {
        // Held so that no connection goes live or away while the watch
        // pairs each machine with whether it is online.
        let _telling = self.presence.telling.lock().await;
        let records = self.registry.agents().await?;
        let approved: Vec<(AgentId, bool)> = records
            .iter()
            .filter(|record| matches!(record.status, AgentStatus::Approved { .. }))
            .map(|record| (record.agent_id, self.is_online(record.agent_id)))
            .collect();
        let due = self
            .presence
            .alerts()
            .due(&approved, conditions::sample(self.clock.as_ref()));
        let hostname = |agent: AgentId| {
            records
                .iter()
                .find(|record| record.agent_id == agent)
                .map(|record| record.hostname.clone())
        };
        let online = due.online.into_iter().filter_map(|(agent, at)| {
            hostname(agent).map(|machine| (agent, Event::machine_online(machine, at)))
        });
        let offline = due.offline.into_iter().filter_map(|(agent, since)| {
            hostname(agent).map(|machine| (agent, Event::machine_offline(machine, since)))
        });
        Ok(online.chain(offline).collect())
    }

    /// No rule sent the machine `agent`'s `machine.offline` of a machine
    /// offline since `since`: it is due again at the next watch while the
    /// machine stays offline.
    fn alert_untold(&self, agent: AgentId, since: Timestamp) {
        self.presence.alerts().untold(agent, since);
    }
}
