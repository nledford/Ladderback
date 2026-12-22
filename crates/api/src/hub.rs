//! The hub's own routes under `/api/v1/hub` (§16, decisions 120, 121 and
//! 193): its key, and the pairing tokens its page makes, lists and
//! revokes. Every daemon also answers which hub it is paired with, at
//! [`PAIRING_PATH`].

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::MsgArg;

/// Where the hub's key is read: `GET`, answered 404 by a daemon that isn't
/// a hub.
pub const HUB_PATH: &str = "/api/v1/hub";

/// Where the page makes a pairing token: `POST` a [`MakePairingTokenDto`];
/// and lists the unused ones: `GET`, answered with a [`PairingTokensDto`].
/// A token is revoked at its own path below this one: `DELETE`.
pub const PAIRING_TOKENS_PATH: &str = "/api/v1/hub/pairing-tokens";

/// Where a machine says whether it is paired with a hub, and with which:
/// `GET`, answering a [`PairingDto`] (components §4.6, `pairing_state`).
/// Its own page pairs it there with a token: `POST` a [`PairWithHubDto`],
/// answered 201 with a [`MachinePairedDto`] (§16, decision 193).
pub const PAIRING_PATH: &str = "/api/v1/pairing";

/// Where the machine's own page reads a pasted pairing token before
/// anything is sent to the hub: `POST` a [`PairingTokenTextDto`], answered
/// with a [`PairingTokenReadDto`] naming the hub, what pairing changes on
/// this machine, and the default consent offered to the page's question
/// (§16, decisions 193 and 260; #2221). The token goes in the body, never
/// the address (I4).
pub const PAIRING_TOKEN_PATH: &str = "/api/v1/pairing/token";

/// Where the machine's own page reads how its pairing stands: `GET`,
/// answered with a [`MachinePairingDto`], and 404 by a daemon that can't
/// pair from its page, as one serving as a hub (§16, decision 193). Only a
/// session reaches it, never an API token.
pub const MACHINE_PAIRING_PATH: &str = "/api/v1/pairing/machine";

/// The certificate a pairing token's address shows: the hub's own, which
/// the token pins, or one a certificate authority signed, as a proxy's in
/// front of the hub is (decision 120, "Binding to the TLS session").
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case")]
pub enum TokenCertificateDto {
    Pinned,
    #[default]
    Ca,
}

/// The hub's key as a person compares it and, with sign-in off, types it
/// for a step-up: its fingerprint in full (20 Crockford base32 characters
/// in groups of four), the one ID a screen shows for it; the certificate a
/// token is offered first, the hub's own when the page came over the hub's
/// built-in TLS; and the fingerprint of that certificate, when the hub
/// serves one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct HubDto {
    pub fingerprint: String,
    #[serde(default)]
    pub certificate: TokenCertificateDto,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub own_certificate: Option<String>,
}

/// Whether this machine is paired with a hub: true once the hub accepted
/// its pairing, whether or not a person has approved it there yet. A paired
/// machine names its hub.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct PairingDto {
    pub paired: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hub: Option<PairedHubDto>,
}

/// The hub a machine is paired with, as the machine pinned it: the address
/// it reaches the hub at, the fingerprint of the hub's key in full (as
/// [`HubDto`] has it, for a person to compare with the hub's page), and the
/// certificate the machine trusts there, none for a plain `http://` address.
/// All of it is public: the pin holds no secret, and no token is kept once
/// used (I4).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct PairedHubDto {
    pub address: String,
    pub fingerprint: String,
    /// How the hub's certificate is checked: absent for a plain `http://`
    /// address, which isn't encrypted and shows no certificate; the hub key
    /// still proves the hub.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub certificate: Option<TokenCertificateDto>,
}

/// A pairing token asked for: the address agents will use, the certificate
/// that address shows (a certificate authority's when absent), its life in
/// minutes (15 when absent, 5 to 1440), and the step-up confirmation: the
/// admin password with sign-in on, the hub key's key ID otherwise. The
/// confirmation is never logged or shown (I4): its `Debug` hides it.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct MakePairingTokenDto {
    pub address: String,
    #[serde(default)]
    pub certificate: TokenCertificateDto,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub life_minutes: Option<u32>,
    pub confirmation: String,
}

impl std::fmt::Debug for MakePairingTokenDto {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MakePairingTokenDto")
            .field("address", &self.address)
            .field("certificate", &self.certificate)
            .field("life_minutes", &self.life_minutes)
            .finish_non_exhaustive()
    }
}

/// A pairing token as the machine's page sends it to be read, pasted as the
/// person pasted it. Its `Debug` hides the token (I4).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct PairingTokenTextDto {
    pub token: String,
}

impl std::fmt::Debug for PairingTokenTextDto {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PairingTokenTextDto")
            .finish_non_exhaustive()
    }
}

/// What the machine's page reads of a pasted token before anything is sent
/// to the hub: the hub it names, what pairing changes on this machine
/// (#2219), and the default answer offered to the question whether this hub
/// may run and cancel backups on this machine and read their run logs, from
/// `allow-hub-commands` (decision 260; #2221). Without a summary, the
/// machine can't tell, as when its configuration can't be read.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct PairingTokenReadDto {
    pub hub: PairedHubDto,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<PairingSummaryDto>,
    /// The default answer offered to the consent question (decision 260; #2221).
    pub consent_default: bool,
}

/// The machine's page pairing it with the hub a token names, once the
/// person confirmed what [`PAIRING_TOKEN_PATH`] read of it: the token as
/// pasted, the step-up confirmation, the admin password with sign-in on and
/// the token's hub key's fingerprint otherwise (§16, decisions 120 and
/// 193), and the person's answer to whether this hub may run and cancel this
/// machine's backups and read their run logs, as the review the person
/// confirmed said it (decision 260; #2221). Its `Debug` hides the token and
/// the confirmation (I4).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct PairWithHubDto {
    pub token: String,
    pub confirmation: String,
    pub consent: bool,
}

impl std::fmt::Debug for PairWithHubDto {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PairWithHubDto").finish_non_exhaustive()
    }
}

/// What a pairing from the machine's page came to: whether the hub holds
/// the machine approved already, as a machine that pairs again may be, or
/// waiting for a person's approval there; this machine's key fingerprint
/// in full, for the person to compare with the hub's screen; the hostname
/// the hub holds it under, when that isn't this machine's own; the hub it
/// now pins; and whether the person let that hub run commands here but the
/// machine's key file had no room to keep it, so it refuses them
/// (decision 260).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct MachinePairedDto {
    pub approved: bool,
    pub fingerprint: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub held_as: Option<String>,
    pub hub: PairedHubDto,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub consent_not_kept: bool,
}

/// How this machine's pairing stands, as its page shows it: the hub it
/// pins, none when it hasn't paired; what that hub last said of it, since
/// the daemon started, none before the hub has said anything; and the two
/// hubs recovered from one Recovery Kit it saw, while it keeps them; and
/// the hub refusing this machine's build, until a connection passes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct MachinePairingDto {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hub: Option<PairedHubDto>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub heard: Option<MachineHeardDto>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fork: Option<MachineForkDto>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refused: Option<MachineRefusedDto>,
}

/// The pinned hub's connections refused because the two builds don't
/// read each other's messages, as this machine's page says it (#2031):
/// which side runs the older build, the hub's build when it named one that
/// reads, this machine's, and since when (RFC 3339) the refusals have run,
/// as the machine's sync last saw it since the daemon started.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct MachineRefusedDto {
    pub older: OlderBuildDto,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hub: Option<String>,
    pub machine: String,
    pub since: String,
}

/// Which side of two builds that don't read each other's messages runs
/// the older one, as far as the hub's build tells, so which a person
/// upgrades: `hub-version-mismatch`'s `older` (#2031).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum OlderBuildDto {
    /// This machine runs an older release than the hub.
    Machine,
    /// The hub runs an older release than this machine.
    Hub,
    /// The same release in another build, or a version that doesn't read
    /// as SemVer: neither is older by release.
    AnotherBuild,
    /// The hub named no build: it runs a release from before builds were
    /// named, older than this machine's.
    UnnamedHub,
    /// The hub named a build that doesn't read.
    Unknown,
}

impl OlderBuildDto {
    /// The side as `hub-version-mismatch`'s `older` names it.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Machine => "machine",
            Self::Hub => "hub",
            Self::AnotherBuild => "another-build",
            Self::UnnamedHub => "unnamed-hub",
            Self::Unknown => "unknown",
        }
    }
}

/// Two hubs recovered from one Recovery Kit, as this machine's page names
/// them (decision 212): the hub it follows, or, when it follows neither,
/// one of the two, by its key fingerprint in full and the number of the
/// recovery that made it; the other the same way; when the machine first
/// saw them (RFC 3339); and whether it follows neither.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct MachineForkDto {
    pub hub: String,
    pub number: u32,
    pub other: String,
    pub other_number: u32,
    pub seen_at: String,
    pub follows_neither: bool,
}

/// What the pinned hub last said of this machine: whether it holds it
/// approved or waiting for a person's approval, this machine's key
/// fingerprint in full, and the hostname the hub holds it under when that
/// isn't this machine's own, as the pairing learned it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct MachineHeardDto {
    pub approved: bool,
    pub fingerprint: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub held_as: Option<String>,
}

/// A pairing token made, shown once: its text, its token ID, the hub key's
/// fingerprint it carries, its address, when it lapses (RFC 3339), how
/// many seconds it has left by the hub's clock, which the page counts down
/// on its own monotonic clock, and the certificate its address shows. Its
/// `Debug` hides the text (I4).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct PairingTokenDto {
    pub token: String,
    pub token_id: String,
    pub fingerprint: String,
    pub address: String,
    pub expires_at: String,
    pub seconds_left: u64,
    /// The certificate the token's address shows, as it was made: none for
    /// a plain `http://` address, which shows no certificate.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub certificate: Option<TokenCertificateDto>,
}

impl std::fmt::Debug for PairingTokenDto {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PairingTokenDto")
            .field("token_id", &self.token_id)
            .field("fingerprint", &self.fingerprint)
            .field("address", &self.address)
            .field("certificate", &self.certificate)
            .field("expires_at", &self.expires_at)
            .field("seconds_left", &self.seconds_left)
            .finish_non_exhaustive()
    }
}

/// The unused pairing tokens, oldest first, as the page lists them: `GET`
/// [`PAIRING_TOKENS_PATH`] (decision 193). A used token and a lapsed one
/// aren't listed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct PairingTokensDto {
    pub tokens: Vec<UnusedPairingTokenDto>,
}

/// An unused pairing token as the page lists it: its token ID, when it was
/// made and when it lapses (RFC 3339), and how many seconds it has left by
/// the hub's clock. It never holds the token's text, which the hub doesn't
/// keep (I4).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct UnusedPairingTokenDto {
    pub token_id: String,
    pub made_at: String,
    pub expires_at: String,
    pub seconds_left: u64,
}

/// Where the page reads the machines the hub has registered: `GET`,
/// answered with a [`HubAgentsDto`].
pub const HUB_MACHINES_PATH: &str = "/api/v1/hub/machines";

/// Where the page approves the waiting machine `machine_id`: `POST` an
/// [`ApproveAgentDto`], answered with the machine's [`HubAgentDto`].
pub fn machine_approval_path(machine_id: &str) -> String {
    format!("{HUB_MACHINES_PATH}/{machine_id}/approval")
}

/// Where the page approves, in one list with one step-up, the machines
/// waiting after the hub's recovery from its Recovery Kit that a person
/// chose: `POST` an [`ApproveAgentsDto`], answered with a [`HubAgentsDto`]
/// of the machines approved, in the order chosen. Every machine is
/// approved, or none is (decision 185, item 4).
pub const MACHINE_APPROVALS_PATH: &str = "/api/v1/hub/machines/approvals";

/// Where the page removes the machine `machine_id`, waiting or approved:
/// `POST` a [`RemoveAgentDto`], answered `204 No Content`.
pub fn machine_removal_path(machine_id: &str) -> String {
    format!("{HUB_MACHINES_PATH}/{machine_id}/removal")
}

/// Where the page rejects the machine `machine_id` while it waits for
/// approval: `POST` a [`RemoveAgentDto`], answered `204 No Content`, or
/// refused `machine-approved-already` once another tab approved it.
pub fn machine_rejection_path(machine_id: &str) -> String {
    format!("{HUB_MACHINES_PATH}/{machine_id}/rejection")
}

/// Where the hub's page runs a plan on the machine `machine_id` (§16,
/// decision 176): `POST` a [`MachineRunDto`], answered `202 Accepted` with
/// a [`MachineCommandDoneDto`] naming the run, new or already running.
pub fn machine_runs_path(machine_id: &str) -> String {
    format!("{HUB_MACHINES_PATH}/{machine_id}/runs")
}

/// Where the hub's page cancels the backup `operation` on the machine
/// `machine_id`: `POST`, answered with a [`MachineCommandDoneDto`].
pub fn machine_cancel_path(machine_id: &str, operation: &str) -> String {
    format!("{HUB_MACHINES_PATH}/{machine_id}/operations/{operation}/cancel")
}

/// Where the hub's page reads a page of the run `operation`'s log from the
/// machine `machine_id` (§16, decision 204, point 7): `GET`, the newest
/// page, or with `?before=<number>` the page below that line, answered
/// with a [`MachineRunLogDto`].
pub fn machine_operation_log_path(machine_id: &str, operation: &str) -> String {
    format!("{HUB_MACHINES_PATH}/{machine_id}/operations/{operation}/log")
}

/// A page of a machine's run's log, as the machine sent it to the hub
/// (decision 204, point 4): as many of its lines as fit one frame, newest
/// first, masked on the machine (I4); `next`, the `before` that reads the
/// older lines, absent on the last page; and the run's counts, as on
/// [`crate::OperationLogDto`], so the hub says of a run with no line what
/// the machine's own page says. A line too long for a frame ends cut, with
/// `…`. The hub keeps none of it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct MachineRunLogDto {
    pub lines: Vec<crate::LogLineDto>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<u64>,
    pub let_go: u64,
    pub lost: u64,
    pub written: u64,
}

/// A run of the machine's plan `plan` asked for on the hub's page.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct MachineRunDto {
    pub plan: String,
}

/// What a command did on the machine: the operation that runs the plan, or
/// that was canceled.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct MachineCommandDoneDto {
    pub operation: String,
}

/// A command a machine takes from its hub, by its wire name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum MachineCommandDto {
    RunPlan,
    CancelOp,
}

/// Whether a registered agent waits for a person's approval or has it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AgentStatusDto {
    Pending,
    Approved,
}

/// The agent a waiting agent's hostname looks like (decision 120,
/// "Hostnames"): its agent ID, its hostname and when the hub last heard
/// from it (RFC 3339).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct LookalikeDto {
    pub machine_id: String,
    pub hostname: String,
    pub last_seen: String,
}

/// One agent the hub has registered, as a person compares it with the
/// machine's own screen: its agent ID, its hostname, its key (64 hex
/// digits, which an approval names back) and that key's fingerprint in full;
/// whether it waits or is approved, since when (RFC 3339) and how many
/// seconds ago that was by the hub's clock, so a browser whose clock is
/// wrong still shows it right; while it waits, the agent its hostname looks
/// like; and when the hub last refused a second computer that connected
/// under its agent ID (RFC 3339), until a person has the hub forget the
/// computer it took; and, while the hub shows it, what the machine's person
/// said of the hub it left (#2078); and, while it runs, the hold after
/// leaving the machine told the hub of. A machine waiting after a recovery
/// from the Recovery Kit is `recovered`, waiting under its own machine ID
/// and key with no token, and flagged when another waiting machine, or a
/// registered one, `shares-name` with it, or another waiting machine
/// `shares-id` with it (§16, decision 185). Its `name-key` is what the hub
/// compares hostnames by (decision 120, "Hostnames"): two rows with one are
/// one name on the hub, however their hostnames are written.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct HubAgentDto {
    pub machine_id: String,
    pub hostname: String,
    pub name_key: String,
    pub key: String,
    pub fingerprint: String,
    pub status: AgentStatusDto,
    pub since: String,
    pub seconds_ago: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub looks_like: Option<LookalikeDto>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub second_machine_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub old_hub_gone: Option<OldHubGoneDto>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub held_after_leaving: Option<HeldAfterLeavingDto>,
    /// Its connection the hub last refused because their builds don't
    /// read each other's frames, until a later connection goes live or
    /// sends any frame after the `Welcome` (a waiting machine's: until the
    /// hub sends its `Welcome`) (#2031).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refused_connection: Option<RefusedConnectionDto>,
    /// What the machine's latest `Hello` said pairing changes on it
    /// (#2218); absent when it didn't say, or before it connected.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<PairingSummaryDto>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub recovered: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub shares_name: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub shares_id: bool,
}

/// What a machine's `Hello` said pairing changes on it (#2218): the first
/// repositories whose maintenance from it is paused until its hub grants it,
/// whether the pin consents to its hub's commands (decision 260), and the
/// first repositories its report to the hub leaves out, each list at most
/// four names with how many more it has. A machine's own page reads its own
/// the same way (#2219).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct PairingSummaryDto {
    pub pausing: Vec<String>,
    pub pausing_more: u64,
    pub hub_commands: bool,
    pub left_out: Vec<String>,
    pub left_out_more: u64,
    /// Whether the machine lists `consent` in its `Hello` (#2220): it asks
    /// first before it takes a hub's commands, so `hub-commands` is only the
    /// answer it offers. False on a machine's own page.
    #[serde(default)]
    pub consent: bool,
}

/// The hold after leaving a machine told its next hub of, as that hub keeps
/// it (#2078): when it ends, on the hub's clock (RFC 3339), and how many
/// more seconds that is from this answer, rounded up: a page that shows it
/// reads the list again then. Until it ends the hub maintains none of the
/// repositories the machine reports, nor any while the machine is approved
/// and hasn't reported since.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct HeldAfterLeavingDto {
    pub until: String,
    pub held_for: u64,
}

/// What a machine's person said at its terminal (`ladderback
/// old-hub-gone`), as its hub heard it (#2078): the fingerprint of the hub
/// the machine left, when the machine couldn't say none; when they said it
/// that hub is gone for good; and when the hold it ended would have run
/// out, none for a hold that couldn't be read. Both times are the machine's
/// clock's (RFC 3339): their word, not proof. `shown-for` is how many more
/// seconds, from this answer and rounded up, the hub shows it by its own
/// clock: a page that shows it reads the list again then.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct OldHubGoneDto {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fingerprint: Option<String>,
    pub stated_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hold_until: Option<String>,
    pub shown_for: u64,
}

/// The agents the hub has registered, oldest first.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct HubAgentsDto {
    pub machines: Vec<HubAgentDto>,
}

/// Where the hub's dashboard reads its approved machines and their latest
/// operations (§4.3, #569): `GET`, answered with a [`HubMachinesDto`].
pub const HUB_DASHBOARD_PATH: &str = "/api/v1/hub/dashboard";

/// How a machine's operation came out, as far as the hub heard.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum MachineOutcomeDto {
    /// It started, and the hub heard no end yet.
    Running,
    Succeeded,
    Failed,
    // The wire keeps the British spelling: changing it would change the API.
    #[serde(rename = "cancelled")]
    Canceled,
}

/// One of a machine's latest operations, from its reports (§7.2): when it
/// started and ended by the machine's clock (RFC 3339), either unknown when
/// the hub didn't take that report, how it came out, the wire name of the
/// error code it failed with, which can be one the hub doesn't know, and
/// the machine's own words for it: the code's arguments as the machine
/// typed them and the engine's words, masked on the machine (decision
/// 187). Its warnings, at most 16 codes with their counts, the most
/// frequent first, and how many warnings of other codes there were. A
/// machine of a release before decision 187 sends the code alone.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct MachineOperationDto {
    pub operation: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_at: Option<String>,
    pub outcome: MachineOutcomeDto,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub args: BTreeMap<String, MsgArg>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<MachineWarningDto>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub more_warnings: Option<u64>,
}

/// How many warnings of one code a machine's operation had, the code by
/// its wire name, which can be one the hub doesn't know (decision 187).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct MachineWarningDto {
    pub code: String,
    pub count: u64,
}

/// One approved machine on the hub's dashboard: when the hub last heard
/// from it (RFC 3339), whether it is online, its IANA time zone when it
/// gave one, its version of Ladderback once it gave one, how many of its
/// reports the hub let go of past the cap, and its latest operations,
/// newest first. Online means the hub holds the machine's sync connection,
/// which it closes once the machine sent nothing for 90 seconds (§16,
/// decision 159).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct HubMachineDto {
    pub machine_id: String,
    pub hostname: String,
    pub last_seen: String,
    #[serde(default)]
    pub online: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub zone: Option<String>,
    /// Its version of Ladderback, as its latest `Hello` gave it; none
    /// before it gave one (#1707).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<MachineVersionDto>,
    pub reports_dropped: u64,
    pub operations: Vec<MachineOperationDto>,
    /// Its plans as it last reported them; none before it reported any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plans: Option<MachinePlansDto>,
    /// The latest progress of the operation it runs, while the hub's
    /// reports say it runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub progress: Option<MachineProgressDto>,
    /// The commands the machine takes from the hub while it is online;
    /// none while it is offline (§16, decision 176).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub accepts: Vec<MachineCommandDto>,
    /// Whether it is covered, as the hub decides on its own clock
    /// (decision 198); left out by a hub before decision 198, read as
    /// none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub coverage: Option<crate::CoverageDto>,
    /// Its repositories that need attention for what they hold, beside its
    /// coverage (§16, decision 231): for another machine, the first its
    /// plans relay (#2235); left out when none does.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub repository_attention: Vec<crate::RepositoryAttentionDto>,
    /// How many more of its repositories' conditions its plans counted
    /// than they named (#2235): the machine needs attention while it is
    /// above 0, whatever `repository_attention` names (I11). Left out at
    /// 0, and by a hub before #2235.
    #[serde(default, skip_serializing_if = "crate::is_zero")]
    pub repository_attention_left_out: u64,
    /// The claims of its last report of its repositories the hub refused
    /// (decision 210); left out when there are none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub refused_claims: Vec<RefusedClaimDto>,
    /// Its connection the hub last refused because their builds don't
    /// read each other's frames, until a later connection goes live or
    /// sends any frame after the `Welcome` (a waiting machine's: until the
    /// hub sends its `Welcome`) (#2031); left out when there is none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refused_connection: Option<RefusedConnectionDto>,
}

/// A machine's connection the hub refused because their builds don't read
/// each other's frames (#2031): when, on the hub's clock (RFC 3339), the
/// hub's build and the machine's, each as written and left out when it
/// named none, and which side runs the older release.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct RefusedConnectionDto {
    pub at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hub_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine_version: Option<String>,
    pub older: RefusedOlderDto,
}

/// Which side of a refused connection runs the older build, so which a
/// person upgrades: the machine, the hub, neither by release (two builds
/// of one release, or a version that doesn't read as SemVer), or the
/// machine, which named no build because it is older than the check.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RefusedOlderDto {
    Machine,
    Hub,
    AnotherBuild,
    BeforeTheCheck,
}

/// A machine's claim the hub refused (decision 210): the repository by the
/// hub's own alias for it, else its short ID, and why. A claim another
/// machine's lease holds names that machine by its hostname (`holder`),
/// none once the hub removed it; then, while its lease still binds, when it
/// stops binding (`until`, RFC 3339).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct RefusedClaimDto {
    pub repository: String,
    pub reason: RefusedClaimReasonDto,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub holder: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<String>,
}

/// Why the hub refused a machine's claim: another machine holds the
/// repository's lease (`held`), or other machines use it, so only the hub
/// may maintain it (`shared`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RefusedClaimReasonDto {
    Held,
    Shared,
}

/// A machine's version of Ladderback, as it wrote it (`0.6.0`,
/// `0.6.0+3f937cf`), and whether it is older or newer than the hub's own
/// by SemVer precedence, build metadata ignored: none when it is the
/// hub's release, or when either doesn't read as SemVer (#1707).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct MachineVersionDto {
    pub version: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub against_hub: Option<AgainstHubDto>,
}

/// How a machine's version stands against the hub's own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AgainstHubDto {
    Older,
    Newer,
}

/// The hub's approved machines, oldest first, and when it read them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct HubMachinesDto {
    pub machines: Vec<HubMachineDto>,
    /// When the hub read them, on its clock (RFC 3339): a page counts each
    /// machine's `review-at` from it, never from its own clock (decision
    /// 198). Left out by a hub before decision 198, read as none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub read_at: Option<String>,
}

/// An approval asked for: the key the person compared (64 hex digits, as
/// [`HubAgentDto::key`]), so the hub approves that agent with that key and
/// no other, and the step-up confirmation: the admin password with sign-in
/// on, the hub key's key ID otherwise. The confirmation is never logged or
/// shown (I4): its `Debug` hides it.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct ApproveAgentDto {
    pub key: String,
    pub confirmation: String,
}

impl std::fmt::Debug for ApproveAgentDto {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ApproveAgentDto")
            .field("key", &self.key)
            .finish_non_exhaustive()
    }
}

/// One machine waiting after the hub's recovery that a person chose in a
/// list: its machine ID and the key they compared (64 hex digits, as
/// [`HubAgentDto::key`]).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct ChosenMachineDto {
    pub machine_id: String,
    pub key: String,
}

/// An approval of several machines waiting after the hub's recovery, asked
/// for in one list: from 1 to 20 machines, each once, in the order chosen,
/// and one step-up confirmation, as [`ApproveAgentDto::confirmation`]. The
/// confirmation is never logged or shown (I4): its `Debug` hides it.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct ApproveAgentsDto {
    pub machines: Vec<ChosenMachineDto>,
    pub confirmation: String,
}

impl std::fmt::Debug for ApproveAgentsDto {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ApproveAgentsDto")
            .field("machines", &self.machines)
            .finish_non_exhaustive()
    }
}

/// A rejection or removal asked for: the key the person saw in the
/// machine's row (64 hex digits, as [`HubAgentDto::key`]), so the hub
/// removes that agent with that key and no other. No step-up: a removal
/// only takes authority away.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct RemoveAgentDto {
    pub key: String,
}

/// Where the hub's page reads whether the hub is in recovery mode (§7.3,
/// decision 137): `GET`, answered with a [`HubRecoveryDto`].
pub const HUB_RECOVERY_PATH: &str = "/api/v1/hub/recovery";

/// Where a person ends recovery mode, once the old hub is stopped or gone:
/// `POST` with an [`EndRecoveryDto`], answered `204` whether or not the hub
/// was in recovery mode.
pub const HUB_RECOVERY_CONFIRMATION_PATH: &str = "/api/v1/hub/recovery/confirmation";

/// Whether the hub is in recovery mode: a machine proved a lease above
/// what the hub counts, so it grants and renews no lease until a person
/// confirms the old hub is stopped or gone. `needs-handover` when the hub
/// runs on another computer than its data folder records: then no
/// confirmation ends it, only `ladderback hub-recover` (decision 137).
///
/// `hold-seconds-left`, the whole seconds the hub's recovery hold still
/// runs, is absent when there is no hold or it has run; while it runs the
/// hub grants no lease and maintains nothing of its own, and nothing ends
/// it early. `hold-unreadable` when the hold's file can't be read, which
/// holds every grant until a person mends the file and restarts the hub
/// (decision 185).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct HubRecoveryDto {
    pub recovering: bool,
    #[serde(default)]
    pub needs_handover: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hold_seconds_left: Option<u64>,
    #[serde(default)]
    pub hold_unreadable: bool,
}

/// The end of recovery mode asked for, with the step-up confirmation, as
/// [`ApproveAgentDto::confirmation`]. Its `Debug` hides it (I4).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct EndRecoveryDto {
    pub confirmation: String,
}

impl std::fmt::Debug for EndRecoveryDto {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EndRecoveryDto").finish_non_exhaustive()
    }
}

/// Where the Recovery Kit's page asks for the kit: `POST` with an
/// [`OpenRecoveryKitDto`], answered with a [`RecoveryKitDto`], or refused
/// `403` with `kit-command-only` or `step-up-failed`, or `410` with
/// `recovery-kit-confirmed` (§16, decisions 120 and 121, "The Recovery
/// Kit"). `GET` answers how the kit stands for the page that asks, with a
/// [`RecoveryKitStateDto`]. The address holds no seed, and no answer is
/// cached.
pub const HUB_RECOVERY_KIT_PATH: &str = "/api/v1/hub/recovery-kit";

/// The step-up that opens the Recovery Kit: the admin password, entered
/// again. Its `Debug` hides it (I4).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct OpenRecoveryKitDto {
    pub confirmation: String,
}

impl std::fmt::Debug for OpenRecoveryKitDto {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OpenRecoveryKitDto").finish_non_exhaustive()
    }
}

/// Where the Recovery Kit's page asks for its Download: `POST` with no
/// body, answered `204 No Content` once the hub recorded the Download as a
/// view of the kit, after which the page makes the file from the kit it
/// shows; or refused `403` with `kit-command-only` or
/// `recovery-kit-not-open`, or `410` with `recovery-kit-confirmed` (§16,
/// decision 121, "The Recovery Kit"). It asks for no password: the step-up
/// that opened the kit covers it for 10 minutes, in that session alone.
/// The answer holds none of the seed.
pub const HUB_RECOVERY_KIT_DOWNLOAD_PATH: &str = "/api/v1/hub/recovery-kit/download";

/// Where the Recovery Kit's confirmation asks which group of the seed to
/// type back: `POST` with no body, answered with a [`KitGroupDto`], or
/// refused `403` with `kit-command-only` or `410` with
/// `recovery-kit-confirmed` (§16, decision 120, "The recovery key"). Each
/// ask picks a new group at random, which the hub keeps for the session
/// for 10 minutes.
pub const HUB_RECOVERY_KIT_GROUP_PATH: &str = "/api/v1/hub/recovery-kit/group";

/// The group of the seed the confirmation asks for, by its number alone,
/// from 1 to `groups`: never any of the seed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct KitGroupDto {
    pub group: u8,
    pub groups: u8,
}

/// Where the Recovery Kit is confirmed: `POST` with a
/// [`ConfirmRecoveryKitDto`], answered `204 No Content` once the hub has
/// deleted its copy of the seed, or refused `403` with `kit-command-only`,
/// `step-up-failed` or `recovery-kit-group-wrong`, `409` with
/// `recovery-kit-group-lapsed`, or `410` with `recovery-kit-confirmed`.
pub const HUB_RECOVERY_KIT_CONFIRMATION_PATH: &str = "/api/v1/hub/recovery-kit/confirmation";

/// The Recovery Kit's confirmation: the admin password, entered again, and
/// the group the hub asked for, as typed. Its `Debug` hides both (I4).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct ConfirmRecoveryKitDto {
    pub confirmation: String,
    pub group: String,
}

impl std::fmt::Debug for ConfirmRecoveryKitDto {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ConfirmRecoveryKitDto")
            .finish_non_exhaustive()
    }
}

/// The Recovery Kit: the recovery seed in its 13 groups of four, the
/// recovery key's and the hub key's fingerprints, when the seed was made
/// (RFC 3339) and the number of the recovery that made it. Its `Debug`
/// hides the seed (I4).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct RecoveryKitDto {
    pub seed: Vec<String>,
    pub recovery_key: String,
    pub hub_key: String,
    pub made_at: String,
    pub recovery_number: u32,
}

impl std::fmt::Debug for RecoveryKitDto {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RecoveryKitDto")
            .field("recovery_key", &self.recovery_key)
            .field("hub_key", &self.hub_key)
            .field("made_at", &self.made_at)
            .field("recovery_number", &self.recovery_number)
            .finish_non_exhaustive()
    }
}

/// How the Recovery Kit stands, for the page that asks: where it may be
/// shown, which says too whether the hub still holds the seed, so the kit
/// waits to be confirmed; whether this page may confirm it now; and the
/// kit's last view, none before the first, or that its views can't be read
/// because their file is damaged. It holds none of the seed (I4).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct RecoveryKitStateDto {
    pub shown: KitShownDto,
    pub confirms: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_view: Option<KitViewDto>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub views_damaged: bool,
}

/// Where the Recovery Kit may be shown now: on this page once its step-up
/// holds (`here`), or only by `ladderback recovery-kit` on the hub's
/// computer, since sign-in is off, the connection may not carry the seed,
/// or the 7 days are over (`lapsed`); or nowhere, since the kit was
/// confirmed and the hub no longer holds the seed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum KitShownDto {
    Here,
    SignInOff,
    Connection,
    Lapsed,
    Confirmed,
}

/// One view of the Recovery Kit: how, when (RFC 3339), by which
/// operating-system user for the command (none for the signed-in admin)
/// and from which address (none for the command).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct KitViewDto {
    pub way: KitWayDto,
    pub at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub peer: Option<String>,
}

/// How the Recovery Kit was viewed, as `hub.recovery_kit_viewed` names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum KitWayDto {
    Page,
    Download,
    Command,
}

/// A machine's plans as it last reported them (§7.2): at most
/// `domain::fleet::MAX_PLANS_REPORTED`, in its configuration's order, and
/// how many more it has; and its repositories whose scheduled runs of one
/// kind were skipped in a row, at most `domain::fleet::MAX_SKIPS_REPORTED`
/// in its configuration's order, each of which makes it need attention
/// (decision 184, point 6), left out when there are none.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct MachinePlansDto {
    pub plans: Vec<MachinePlanDto>,
    pub left_out: u64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skipped_in_a_row: Vec<MachineSkippedInARowDto>,
}

/// A machine's repository, by its alias on that machine, whose scheduled
/// runs of one kind were skipped in a row: which kind, why the newest of
/// them was skipped, and when, by the machine's clock (RFC 3339).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct MachineSkippedInARowDto {
    pub repository: String,
    pub kind: crate::ScheduledMaintenanceDto,
    pub reason: crate::SkipReasonDto,
    pub skipped_at: String,
}

/// One of a machine's plans: its ID, its last run, when its last successful
/// backup ended, and its next planned run, by the machine's clock (RFC
/// 3339), each none when it has none.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct MachinePlanDto {
    pub plan: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_run: Option<MachinePlanRunDto>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_success: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_run: Option<String>,
}

/// A plan's last run: when it last changed (RFC 3339) and its status, as
/// the history page names it: `queued`, `running`, `succeeded`,
/// `succeeded-with-warnings`, `failed` or `cancelled`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct MachinePlanRunDto {
    pub at: String,
    pub status: String,
}

/// The latest progress of a machine's running operation `operation`, as
/// the local Operations page shows one (decision 83): its step, what it
/// counts, how far it came of its total, and when the machine heard it
/// (RFC 3339).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct MachineProgressDto {
    pub operation: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step: Option<crate::OperationStep>,
    pub unit: crate::ProgressUnit,
    pub current: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total: Option<u64>,
    pub at: String,
}
