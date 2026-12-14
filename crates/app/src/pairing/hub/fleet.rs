//! What the hub tells its browsers of its machines, and what its dashboard
//! reads of them (technical design §4.3, §7.2; #569, #1440): that a machine
//! started waiting for approval, was approved, was removed or reported an
//! operation, and each approved machine with its latest operations, its
//! plans, the progress of the operation it runs and whether it is covered,
//! by the hub's clock (decision 198).

use std::cmp::Ordering;

use api::{MachineOutcomeDto, UiEvent};
use domain::fleet::{
    Accepts, AgentRecord, AgentReport, AgentStatus, Coverage, CoveredMachine, CoveredPlan,
    Happening, IntakeEntry, MachineVersion, OPERATIONS_SHOWN, Pairing, PlansReport, REPORTS_READ,
    RefusedConnection, ReportedOperation, ReportedProgress, TokenId, Tombstone, coverage,
    latest_operations, progress_shown,
};
use domain::{AgentId, Timestamp};

use crate::ports::LatestReports;

use super::{HubPairing, HubPairingError};

/// One approved machine as the hub's dashboard shows it: its record,
/// whether it is online (the hub holds its sync connection; decision 159),
/// how many of its reports the hub let go of past the cap, its latest
/// operations, newest first, its plans as it last reported them, the
/// progress of the operation it runs, while its reports say it runs, the
/// commands it takes from the hub while online (decision 176), how its
/// version stands against the hub's own (#1707), and whether it is
/// covered, by the hub's clock (decision 198).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Machine {
    pub record: AgentRecord,
    pub online: bool,
    pub reports_dropped: u64,
    pub operations: Vec<ReportedOperation>,
    pub plans: Option<PlansReport>,
    pub progress: Option<ReportedProgress>,
    pub accepts: Accepts,
    /// The machine's version against the hub's, by SemVer precedence:
    /// none before it gave one, or when either doesn't read as SemVer.
    pub against_hub: Option<Ordering>,
    pub coverage: Coverage,
    /// The claims of its last report of its repositories the hub refused
    /// (decision 210), in order of their repository's name.
    pub refused: Vec<super::RefusedClaim>,
    /// Its connection the hub last refused while it said who it was, until
    /// a later connection goes live or sends any frame after the `Welcome`
    /// (a waiting machine's: until the hub sends its `Welcome`) (#2031).
    pub refused_connection: Option<RefusedConnection>,
}

/// The approved machines, and the instant the hub read them, on its
/// clock: a page counts their coverage's `review_at` from it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MachinesRead {
    pub machines: Vec<Machine>,
    pub at: Timestamp,
}

impl HubPairing {
    /// Tells the browsers `event`, when the hub tells them anything.
    pub(super) async fn tell(&self, event: UiEvent) {
        if let Some(events) = &self.events {
            events.publish(event).await;
        }
    }

    /// Every approved machine, oldest first, with its latest operations:
    /// none of a hub that takes no reports.
    pub async fn machines(&self) -> Result<Vec<Machine>, HubPairingError> {
        Ok(self.machines_read().await?.machines)
    }

    /// [`HubPairing::machines`], with the instant they were read on the
    /// hub's clock, which each one's coverage is decided at.
    pub async fn machines_read(&self) -> Result<MachinesRead, HubPairingError> {
        let hub_version = MachineVersion::parse(&self.version).ok();
        let now = self.clock.now();
        let mut machines = Vec::new();
        let records: Vec<AgentRecord> = self
            .registry
            .agents()
            .await?
            .into_iter()
            .filter(|record| !record.is_pending())
            .collect();
        // The machines first, then their refusals: the reverse of a
        // removal's commit order (decision 210).
        let ids: Vec<AgentId> = records.iter().map(|record| record.agent_id).collect();
        let mut refusals = self.refused_by_machine(&ids, now).await?;
        for record in records {
            let refused = refusals.remove(&record.agent_id).unwrap_or_default();
            let (latest, plans, progress) = match &self.inbox {
                Some(inbox) => (
                    inbox.latest(record.agent_id, REPORTS_READ).await?,
                    inbox.plans(record.agent_id).await?,
                    inbox.progress(record.agent_id).await?,
                ),
                None => (
                    LatestReports {
                        reports: Vec::new(),
                        dropped: 0,
                    },
                    None,
                    None,
                ),
            };
            let operations = latest_operations(&latest.reports, OPERATIONS_SHOWN);
            let against_hub = record
                .version
                .as_ref()
                .zip(hub_version.as_ref())
                .and_then(|(version, hub)| version.against(hub));
            let online = self.is_online(record.agent_id);
            let refused_connection = self.refused_connection(record.agent_id);
            machines.push(Machine {
                coverage: covered(&record, online, plans.as_ref(), now),
                online,
                // A machine that didn't say and one that took none alike
                // show no commands.
                accepts: self.accepts_of(record.agent_id).unwrap_or_default(),
                record,
                reports_dropped: latest.dropped,
                progress: progress_shown(&operations, progress),
                operations,
                plans,
                against_hub,
                refused,
                refused_connection,
            });
        }
        Ok(MachinesRead { machines, at: now })
    }
}

/// Whether the machine of `record`, `online` or not, with `plans` as it
/// last reported them, is covered at `now` (decision 198): one approved but
/// not yet reporting its plans is given `REPORT_GRACE` from its approval.
fn covered(
    record: &AgentRecord,
    online: bool,
    plans: Option<&PlansReport>,
    now: Timestamp,
) -> Coverage {
    let approved_at = match record.status {
        AgentStatus::Approved { at } => Some(at),
        AgentStatus::Pending { .. } => None,
    };
    let covered: Option<Vec<CoveredPlan>> =
        plans.map(|report| report.plans().iter().map(CoveredPlan::reported).collect());
    coverage(
        &CoveredMachine {
            approved_at,
            online,
            plans: covered.as_deref(),
            skips: plans.map_or(&[], PlansReport::skipped),
        },
        now,
    )
}

/// What the browsers hear of `pairing`, made with the token `token`: that
/// its machine waits for approval, and on which token, so that token's
/// dialog follows it (decision 193), unless it paired before with this
/// same request.
pub(super) fn waiting(pairing: &Pairing, token: TokenId, at: Timestamp) -> Option<UiEvent> {
    let record = pairing.record();
    let again = matches!(pairing, Pairing::Repeated(_));
    (record.is_pending() && !again).then(|| UiEvent::MachinePending {
        machine: record.agent_id.as_uuid().to_string(),
        hostname: record.hostname.to_string(),
        token: Some(token.to_string()),
        at: at.to_string(),
    })
}

/// What the browsers hear of `entry`, a machine that began waiting after
/// the hub's recovery from its Recovery Kit (§16, decision 185): that it
/// waits, with no token, since it used none, so no pairing dialog follows
/// it (decision 193).
pub(super) fn waiting_after_recovery(entry: &IntakeEntry) -> UiEvent {
    UiEvent::MachinePending {
        machine: entry.agent_id.as_uuid().to_string(),
        hostname: entry.hostname.to_string(),
        token: None,
        at: entry.entered_at.to_string(),
    }
}

/// What the browsers hear of `agent`, approved at `at`.
pub(super) fn approved(agent: &AgentRecord, at: Timestamp) -> UiEvent {
    UiEvent::MachineApproved {
        machine: agent.agent_id.as_uuid().to_string(),
        hostname: agent.hostname.to_string(),
        at: at.to_string(),
    }
}

/// What the browsers hear of the agent `tombstone` keeps, which a person
/// has just removed or rejected.
pub(super) fn removed(tombstone: &Tombstone) -> UiEvent {
    UiEvent::MachineRemoved {
        machine: tombstone.agent_id.as_uuid().to_string(),
        hostname: tombstone.hostname.to_string(),
        at: tombstone.removed_at.to_string(),
    }
}

/// What the browsers hear of `entry`, a machine waiting after the hub's
/// recovery that a person rejected or removed at `at`: that it left, as a
/// removed agent did (decision 185).
pub(super) fn dropped(entry: &IntakeEntry, at: Timestamp) -> UiEvent {
    UiEvent::MachineRemoved {
        machine: entry.agent_id.as_uuid().to_string(),
        hostname: entry.hostname.to_string(),
        at: at.to_string(),
    }
}

/// What the browsers hear of `report`, taken from `agent`.
pub(super) fn reported(agent: AgentId, report: &AgentReport) -> UiEvent {
    UiEvent::MachineReported {
        machine: agent.as_uuid().to_string(),
        operation: report.op_id.as_uuid().to_string(),
        outcome: match report.happening {
            Happening::Started => MachineOutcomeDto::Running,
            Happening::Succeeded => MachineOutcomeDto::Succeeded,
            Happening::Failed { .. } => MachineOutcomeDto::Failed,
            Happening::Canceled => MachineOutcomeDto::Canceled,
        },
    }
}
