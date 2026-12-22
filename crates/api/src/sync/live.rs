//! The payloads of what the agent tells its hub live (§7.2, #1440): the
//! snapshot of its plans, which the hub acknowledges, and the progress of an
//! operation it runs, which it doesn't.

use serde::{Deserialize, Deserializer, Serialize};

use super::{UnreadableFrame, written};

/// The payload of the agent's `PlansSnapshot`: its plans in its
/// configuration's order, at most `domain::fleet::MAX_PLANS_REPORTED` and
/// as many as fit one frame, and how many more it has; and its
/// repositories whose scheduled runs of one kind were skipped in a row
/// (`skipped`, decision 184), at most `domain::fleet::MAX_SKIPS_REPORTED`,
/// left out when there are none, so the snapshot reads as a release
/// before it wrote it. A hub before it reads past `skipped`. And its
/// repositories' conditions (`repos`, decision 231; #2235), at most
/// `domain::fleet::MAX_CONDITIONS_REPORTED`, with how many it has in all
/// (`repos_total`), each left out when there are none: a snapshot from a
/// machine before them reads as relaying none, and a hub before them reads
/// past both.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlansPayload {
    pub plans: Vec<PlanPayload>,
    pub left_out: u64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skipped: Vec<SkippedPayload>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub repos: Vec<ConditionPayload>,
    #[serde(default, skip_serializing_if = "crate::is_zero")]
    pub repos_total: u64,
}

/// A repository's condition (decision 231) as a machine relays it: the
/// repository's alias on the machine, its ID once the entry records one
/// (`id`), the condition by its wire name (`index-incomplete`,
/// `packs-missing`, `restic-writing`) and whether the machine itself ends
/// it (`here`).
/// Keys are short so the conditions take little of the frame.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConditionPayload {
    pub repo: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub condition: String,
    pub here: bool,
}

/// A repository whose scheduled runs of one kind were skipped in a row:
/// its alias, the kind (`check`, `prune`), why the newest of them was
/// skipped (`held-by-backups`, `run-going`, `on-battery`), and when, in
/// seconds since the Unix epoch. Keys are short so the skips take little
/// of the frame.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkippedPayload {
    pub repo: String,
    pub kind: String,
    pub reason: String,
    pub at: u64,
}

/// One plan of a `PlansSnapshot`: its ID, its last run, when its last
/// successful backup ended (`ok`, #1693), its next run, and, for a plan
/// with a schedule, when it becomes overdue (`overdue`, decision 198), in
/// seconds since the Unix epoch, each left out when it has none. `overdue`
/// is `null` for a plan whose schedule has no moment left, so the hub
/// tells it from a plan without a schedule, and from a machine before
/// decision 198, which leaves it out. `ok` is short so a full snapshot
/// still fits one frame. A field a later release adds is read past, as a
/// 0.6.0 hub reads past `ok` and `overdue`, which a 0.6.0 machine leaves
/// out.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanPayload {
    pub plan: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last: Option<LastRunPayload>,
    #[serde(rename = "ok", default, skip_serializing_if = "Option::is_none")]
    pub last_success: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<u64>,
    /// Left out (`None`) for a plan without a schedule; `null`
    /// (`Some(None)`) for one whose schedule has no moment left.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "told"
    )]
    pub overdue: Option<Option<u64>>,
}

/// A field whose `null` is told apart from its absence, which `default`
/// reads as `None`: present, it is `Some`, `null` or not.
fn told<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Option<u64>>, D::Error> {
    Option::deserialize(deserializer).map(Some)
}

/// A plan's last run: when it last changed, and its outcome by its wire
/// name (`succeeded`, `failed`, …).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LastRunPayload {
    pub at: u64,
    pub outcome: String,
}

/// The payload of the hub's `PlansAck`: it keeps the snapshot. Empty; the
/// signed message's place in the session says which snapshot it answers.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlansAckPayload {}

/// The payload of the agent's `Heartbeat` (§16, decisions 159 and 166):
/// the backups it runs, each with the repository it backs up to, which the
/// hub's prune guard reads. `running_ops` is left out when the agent can't
/// tell, which the hub reads as "unknown", never as "nothing running". A
/// field a later release adds is read past.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeartbeatPayload {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub running_ops: Option<Vec<RunningOpPayload>>,
}

/// One operation a `Heartbeat` names: its ID, its kind by its wire name
/// (`backup`), and the ID of the repository it writes to, left out while
/// the agent doesn't know it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunningOpPayload {
    pub op_id: String,
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repo_id: Option<String>,
}

/// The payload of the hub's `HeartbeatAck`: it heard the heartbeat, and
/// `prune_held` names the repositories whose prune it holds, as another
/// machine is backing up to them (§16, decision 166). Left out when the
/// hub can't tell, which holds every prune. The signed message's place in
/// the session says which heartbeat it answers. A field a later release
/// adds is read past.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeartbeatAckPayload {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prune_held: Option<Vec<String>>,
}

/// The payload of the agent's `Progress`: the latest progress of the
/// operation `op_id`, its step and unit by their wire names, how far it
/// came of its total, and when the agent heard it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProgressPayload {
    pub op_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step: Option<String>,
    pub unit: String,
    pub current: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total: Option<u64>,
    pub at: u64,
}

macro_rules! payload_bytes {
    ($($payload:ty),+) => {$(
        impl $payload {
            /// The payload `bytes` hold.
            pub fn from_bytes(bytes: &[u8]) -> Result<Self, UnreadableFrame> {
                serde_json::from_slice(bytes).map_err(|_| UnreadableFrame)
            }

            /// The payload's bytes, which its sender signs.
            pub fn to_bytes(&self) -> Vec<u8> {
                written(self).into_bytes()
            }
        }
    )+};
}

payload_bytes!(
    PlansPayload,
    PlansAckPayload,
    ProgressPayload,
    HeartbeatPayload,
    HeartbeatAckPayload
);
