//! The machine's side of pairing, as `ladderback pair` and `hub-status` take
//! it at the terminal and the machine's web UI takes it over HTTP (§16,
//! decisions 120 and 121; #1849): the name the machine pairs under, whether
//! `pair <address>` follows the hub it paired with or pairs with a token,
//! and how each failure to pair or to connect is said, in words of its own
//! or by its error code and arguments, so both ask and say the same.

use std::cmp::Ordering;

use api::{ErrorCode, MsgArg, OlderBuildDto};
use domain::fleet::{
    Fingerprint, Hostname, HubAddress, HubPin, KeyFile, MachineZone, PairingSummary, PublicKey,
    RouteRefused, WelcomeRefused,
};
use domain::{AgentId, Timestamp};

use super::agent::{AgentPairingError, ChallengeRefused};
use super::client::PairFailure;
use super::connection::{ConnectFailure, ConnectToHub, Connected};
use super::proven::{BuildMismatch, HubBuild};
use crate::ports::{IdentityError, LinkError};

/// The name a machine pairs under, and whether its person chose it: a name
/// they chose replaces the one a pin of the same hub keeps, and the
/// computer's own name, which nobody chose, doesn't (#2179).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AskedName {
    /// Given with `--hostname` or as the configured `[agent] hostname`.
    Chosen(Hostname),
    /// The computer's own name.
    Computers(Hostname),
}

impl AskedName {
    pub fn into_hostname(self) -> Hostname {
        match self {
            Self::Chosen(hostname) | Self::Computers(hostname) => hostname,
        }
    }
}

impl From<Hostname> for AskedName {
    fn from(hostname: Hostname) -> Self {
        Self::Chosen(hostname)
    }
}

/// The name this machine pairs under: `asked`, the one the person gave, or
/// else `own`, the name it goes by.
pub fn hostname_or_own(
    asked: Option<String>,
    own: impl FnOnce() -> Result<AskedName, NotAHostname>,
) -> Result<AskedName, NotAHostname> {
    match asked {
        Some(name) => Hostname::parse(&name)
            .map(AskedName::Chosen)
            .map_err(|_| NotAHostname(name)),
        None => own(),
    }
}

/// The name this machine goes by when the person gives none: the
/// configured `[agent] hostname`, or else `computer`, the computer's own
/// (#2179). A configured name a hub doesn't take is passed over for the
/// computer's, with a warning naming the setting: it names nothing then.
pub fn own_name(
    configured: Option<&domain::planning::Hostname>,
    computer: impl FnOnce() -> String,
) -> Result<AskedName, NotAHostname> {
    if let Some(configured) = configured {
        match Hostname::parse(configured.as_str()) {
            Ok(hostname) => return Ok(AskedName::Chosen(hostname)),
            Err(_) => log::warn!(
                "[agent] hostname {:?} in config.toml isn't a name a hub takes, so this machine goes by its computer's name",
                configured.as_str()
            ),
        }
    }
    let name = computer();
    Hostname::parse(&name)
        .map(AskedName::Computers)
        .map_err(|_| NotAHostname(name))
}

/// The name a connection's `Hello` carries (#2179).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HelloName {
    /// The name the pin keeps, which the machine paired under; `set_aside`
    /// the name the person asked for, as they gave it, when it is
    /// another, which the kept one goes before.
    Paired {
        hostname: Hostname,
        set_aside: Option<String>,
    },
    /// The name asked for, or the one the machine goes by, for a pin kept
    /// before it held the name it paired under.
    Own(Hostname),
}

impl HelloName {
    pub fn into_hostname(self) -> Hostname {
        match self {
            Self::Paired { hostname, .. } | Self::Own(hostname) => hostname,
        }
    }
}

/// The name a connection's `Hello` carries: `paired_as`, the one the pin
/// keeps, or else `asked`, or else `own`, worked out only then, so a name
/// that can't be used stops nothing while the pin keeps one (#2179).
pub fn hello_name(
    paired_as: Option<&Hostname>,
    asked: Option<String>,
    own: impl FnOnce() -> Result<AskedName, NotAHostname>,
) -> Result<HelloName, NotAHostname> {
    match paired_as {
        Some(hostname) => Ok(HelloName::Paired {
            hostname: hostname.clone(),
            set_aside: asked.filter(|asked| Hostname::parse(asked).ok().as_ref() != Some(hostname)),
        }),
        None => hostname_or_own(asked, own).map(|name| HelloName::Own(name.into_hostname())),
    }
}

/// A name a hub doesn't take as a hostname, as it was given.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotAHostname(pub String);

/// What `pair <address>` came to before any token is read (decision 120,
/// "Addresses and the transport statement").
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Followed {
    /// The machine has no machine ID or holds no pin: it never paired, so
    /// the address goes with the token it pairs with.
    NeedsToken,
    /// The address isn't one a hub can be reached at; nothing was sent.
    NotAnAddress,
    /// The name to pair under isn't one a hub takes; nothing was sent.
    NotAHostname(NotAHostname),
    /// The hub there proved the pinned key and its `Welcome` held: the pin
    /// keeps the address.
    Kept(Box<Connected>),
    /// The hub there no longer knows this machine, or the machine lost its
    /// key: it pairs again, with a token, at that address.
    PairsAgain(ConnectFailure),
    /// Any other failure: the pin keeps the addresses it had, and the
    /// machine stops there.
    NotKept(ConnectFailure),
}

impl ConnectToHub {
    /// `pair <address>` before any token is read, at the terminal or in the
    /// machine's web UI: a machine that paired, `agent_id` its machine ID,
    /// follows its hub to `address` with no token, under `hostname`, or
    /// else `own`, the machine's own name, in the machine zone `zone`,
    /// saying `summary` of what pairing changes on it (#2218). It
    /// follows once the machine holds a pin, one that can't be read
    /// included, as connecting then says why; it keeps `address` only once
    /// the hub there proved the pinned key.
    pub async fn follow(
        &self,
        agent_id: Option<AgentId>,
        address: &str,
        hostname: Option<String>,
        own: impl FnOnce() -> Result<AskedName, NotAHostname> + Send,
        zone: Option<MachineZone>,
        summary: Option<PairingSummary>,
    ) -> Followed {
        let Some(agent_id) = agent_id else {
            return Followed::NeedsToken;
        };
        let paired_as = match self.identity.pin().await {
            Ok(None) => return Followed::NeedsToken,
            Ok(Some(pin)) => pin.paired_as().cloned(),
            Err(_) => None,
        };
        let Ok(address) = HubAddress::parse(address) else {
            return Followed::NotAnAddress;
        };
        let hostname = match hello_name(paired_as.as_ref(), hostname, own) {
            Ok(hostname) => hostname.into_hostname(),
            Err(name) => return Followed::NotAHostname(name),
        };
        followed(
            self.connect_at(agent_id, hostname, zone, address, summary)
                .await,
        )
    }

    /// Keeps in the pin whether the hub of `hub_key`, which this machine
    /// just connected to, may run and cancel its backups and read their run
    /// logs (decision 259). Refused, and the pin left as it is, when it
    /// names another hub by then or has no room for the consent.
    pub async fn answer_commands(
        &self,
        hub_key: &PublicKey,
        granted: bool,
    ) -> Result<(), ConnectFailure> {
        // Held while the pin is read and written, as a connection holds it.
        let attempt = self.identity.begin_attempt().await?;
        let mut pin = self
            .identity
            .pin()
            .await?
            .filter(|pin| pin.hub_key == *hub_key)
            .ok_or(ConnectFailure::PinChanged)?;
        if pin
            .set_commands_consent(granted)
            .map_err(|_| ConnectFailure::PinFull)?
        {
            self.identity.write_pin(&pin).await?;
        }
        drop(attempt);
        Ok(())
    }
}

/// What a connection to the hub at the address the person gave came to.
fn followed(outcome: Result<Connected, ConnectFailure>) -> Followed {
    match outcome {
        Ok(connected) => Followed::Kept(Box::new(connected)),
        Err(failure) if failure.pairs_again() => Followed::PairsAgain(failure),
        Err(failure) => Followed::NotKept(failure),
    }
}

/// A failure as a person reads it: its error code, the arguments the code's
/// message takes, and the system's own words, when it gave some. An HTTP
/// route answers it as `api::ErrorDto::new(code, args, detail)`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refusal {
    pub code: ErrorCode,
    pub args: Vec<(&'static str, MsgArg)>,
    pub detail: Option<String>,
}

impl Refusal {
    /// A refusal of `code`, with no arguments and no detail.
    const fn of(code: ErrorCode) -> Self {
        Self {
            code,
            args: Vec::new(),
            detail: None,
        }
    }
}

/// The forked recovery `pin` keeps, said as `hub-status` says a failure to
/// connect that found it, `hub-forked` (decision 212); none while it keeps
/// none.
pub fn forked(pin: &HubPin) -> Option<Refusal> {
    let hubs = pin.forked_hubs()?;
    Some(forked_refusal(
        &hubs.hub,
        hubs.number,
        &hubs.other,
        hubs.other_number,
    ))
}

/// Two hubs recovered from one Recovery Kit, said by `hub-forked`: the
/// hub of `hub` under recovery `number`, then the hub of `other` under
/// recovery `other_number` (decision 212). Every place that says a fork
/// names it through this, so all name the same two hubs the same way.
fn forked_refusal(hub: &PublicKey, number: u32, other: &PublicKey, other_number: u32) -> Refusal {
    Refusal {
        code: ErrorCode::HubForked,
        args: vec![
            ("hub", text(Fingerprint::of_key(hub))),
            ("number", MsgArg::Count(u64::from(number))),
            ("other", text(Fingerprint::of_key(other))),
            ("other_number", MsgArg::Count(u64::from(other_number))),
        ],
        detail: None,
    }
}

/// Builds that don't read each other's frames, said by
/// `hub-version-mismatch`: which side is older, as far as the hub's build
/// tells, the hub's build, when it named one that reads, and this
/// machine's (#2031). `hub-status`, `pair` and the page all say it through
/// this.
fn mismatch_refusal(mismatch: &BuildMismatch) -> Refusal {
    let mut args = vec![("older", text(older_build(mismatch).as_str()))];
    if let HubBuild::Named(hub) = &mismatch.hub {
        args.push(("hub", text(hub.as_str())));
    }
    args.push(("machine", text(mismatch.machine.as_str())));
    Refusal {
        code: ErrorCode::HubVersionMismatch,
        args,
        detail: None,
    }
}

/// Which side of `mismatch` runs the older build, as far as the hub's
/// build tells: what `hub-version-mismatch` and the page say to upgrade.
pub(super) fn older_build(mismatch: &BuildMismatch) -> OlderBuildDto {
    match &mismatch.hub {
        HubBuild::Named(hub) => match mismatch.machine.against(hub) {
            Some(Ordering::Less) => OlderBuildDto::Machine,
            Some(Ordering::Greater) => OlderBuildDto::Hub,
            Some(Ordering::Equal) | None => OlderBuildDto::AnotherBuild,
        },
        // A hub that named no build runs a release from before builds were
        // named, older than this machine's.
        HubBuild::Unnamed => OlderBuildDto::UnnamedHub,
        HubBuild::Unknown => OlderBuildDto::Unknown,
    }
}

/// How a pairing that failed is said.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unpaired {
    /// A key file other users of this machine can read or change, `mode`
    /// its permission bits: it was refused, never used (#1137).
    KeyFileExposed { file: KeyFile, mode: u32 },
    /// Any other failure, said by its code.
    Refused(Refusal),
}

/// How a connection to the hub that failed is said: in words of its own
/// where the code's advice couldn't be followed, by its code otherwise.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unconnected {
    /// The machine holds no pin, or no agent key: it never paired.
    NotPaired,
    /// A key file other users of this machine can read or change, `mode`
    /// its permission bits: it was refused, never used (#1137).
    KeyFileExposed { file: KeyFile, mode: u32 },
    /// The hub didn't prove the key this machine pinned. Its codes' advice
    /// to pair again can't be followed while the machine holds that pin.
    HubUnproved,
    /// Any other failure, said by its code.
    Refused(Refusal),
}

impl PairFailure {
    /// How `pair` says this failure, the token's hub at `address`. Nothing
    /// names anything of the token but its address (I4).
    pub fn said(&self, address: &str) -> Unpaired {
        match self {
            Self::Pairing(AgentPairingError::Identity(IdentityError::Exposed { file, mode })) => {
                Unpaired::KeyFileExposed {
                    file: *file,
                    mode: *mode,
                }
            }
            _ => Unpaired::Refused(self.refusal(address)),
        }
    }

    /// This failure's code and arguments, the token's hub at `address`.
    fn refusal(&self, address: &str) -> Refusal {
        let at = |code, detail| Refusal {
            code,
            args: vec![("address", text(address))],
            detail,
        };
        let lost = || Refusal::of(ErrorCode::HubConnectionLost);
        match self {
            Self::Route(RouteRefused::PlainOffLoopback) => Refusal::of(ErrorCode::PlainAddress),
            Self::Route(RouteRefused::Malformed) => at(ErrorCode::HubUnreachable, None),
            Self::Link(LinkError::Unreachable { detail }) => {
                at(ErrorCode::HubUnreachable, Some(detail.clone()))
            }
            Self::Link(LinkError::PinMismatch) => at(ErrorCode::HubPinMismatch, None),
            Self::Link(LinkError::Untrusted { detail }) => {
                at(ErrorCode::HubUntrusted, Some(detail.clone()))
            }
            Self::Link(LinkError::TlsRefused { detail }) => {
                at(ErrorCode::HubTlsRefused, Some(detail.clone()))
            }
            Self::Link(LinkError::Closed {
                reason: Some(reason),
            }) => {
                // Before its proof, a peer names only what it can't serve:
                // any other reason would show advice nothing backs.
                wire_code(reason)
                    .filter(|code| *code == ErrorCode::BindingUnavailable)
                    .map_or_else(lost, Refusal::of)
            }
            Self::Link(LinkError::Closed { reason: None } | LinkError::Unreadable)
            | Self::OutOfTurn
            | Self::Pairing(AgentPairingError::Unsigned) => lost(),
            Self::VersionMismatch(mismatch) => mismatch_refusal(mismatch),
            Self::Pairing(AgentPairingError::ServingAsHub) => {
                Refusal::of(ErrorCode::HubPairedWithAHub)
            }
            Self::Pairing(AgentPairingError::MaintenanceDeleting {
                operation,
                repository,
            }) => Refusal {
                code: ErrorCode::PairMaintenanceDeleting,
                args: vec![
                    ("repository", text(repository.as_str())),
                    ("operation", text(operation.as_uuid().to_string())),
                ],
                detail: None,
            },
            Self::Pairing(AgentPairingError::Deletions(_)) => {
                Refusal::of(ErrorCode::PairMaintenanceUnreadable)
            }
            Self::Pairing(AgentPairingError::Underway) => Refusal::of(ErrorCode::PairUnderway),
            Self::Pairing(AgentPairingError::StoppedAfterPair) => {
                Refusal::of(ErrorCode::PairStoppedAfterSending)
            }
            Self::Pairing(AgentPairingError::StoppedAfterPairUnreadable) => {
                Refusal::of(ErrorCode::PairStoppedUnreadable)
            }
            Self::Pairing(AgentPairingError::HubKeyMismatch) => {
                Refusal::of(ErrorCode::HubKeyMismatch)
            }
            Self::Pairing(AgentPairingError::HubProofInvalid) => {
                Refusal::of(ErrorCode::HubProofInvalid)
            }
            Self::Pairing(AgentPairingError::BindingUnavailable) => {
                Refusal::of(ErrorCode::BindingUnavailable)
            }
            Self::Pairing(AgentPairingError::Refused(refusal)) => Refusal {
                code: api::sync::refusal_code(refusal.code.as_str()),
                args: refusal.holder.as_ref().map_or_else(Vec::new, |holder| {
                    vec![
                        ("hostname", text(holder.hostname.as_str())),
                        ("last_seen", text(when(holder.last_seen.seconds()))),
                    ]
                }),
                detail: None,
            },
            Self::Pairing(AgentPairingError::PinnedToAnotherHub { pinned, token }) => Refusal {
                code: ErrorCode::PinnedToAnotherHub,
                args: vec![
                    ("pinned", text(Fingerprint::of_key(pinned))),
                    ("token", text(Fingerprint::of_key(token))),
                ],
                detail: None,
            },
            Self::Pairing(other) => Refusal {
                code: ErrorCode::Unknown,
                args: Vec::new(),
                detail: Some(format!("{other:?}")),
            },
        }
    }
}

impl ConnectFailure {
    /// How `hub-status`, and `pair <address>`, say this failure, the hub at
    /// `address` the first tried. Nothing names anything of the pin but
    /// its address.
    pub fn said(&self, address: &str) -> Unconnected {
        let refused = |code| Unconnected::Refused(Refusal::of(code));
        match self {
            Self::NotPaired => Unconnected::NotPaired,
            Self::Identity(IdentityError::Exposed { file, mode }) => Unconnected::KeyFileExposed {
                file: *file,
                mode: *mode,
            },
            Self::Challenge(
                ChallengeRefused::HubKeyMismatch | ChallengeRefused::HubProofInvalid,
            ) => Unconnected::HubUnproved,
            Self::Route(route) => Unconnected::Refused(PairFailure::Route(*route).refusal(address)),
            Self::Link(LinkError::Closed {
                reason: Some(reason),
            }) if wire_code(reason) == Some(ErrorCode::BindingUnavailable) => {
                refused(ErrorCode::BindingUnavailable)
            }
            Self::Link(LinkError::Closed { .. } | LinkError::Unreadable)
            | Self::OutOfTurn
            | Self::PinChanged
            | Self::Unsigned
            | Self::Welcome(WelcomeRefused::Expiry | WelcomeRefused::Protocols) => {
                refused(ErrorCode::HubLinkLost)
            }
            Self::Link(link) => {
                Unconnected::Refused(PairFailure::Link(link.clone()).refusal(address))
            }
            Self::Challenge(ChallengeRefused::BindingUnavailable) => {
                refused(ErrorCode::BindingUnavailable)
            }
            Self::Challenge(ChallengeRefused::NoCommonHandshake)
            | Self::Welcome(WelcomeRefused::NoCommonProtocol) => {
                refused(ErrorCode::ProtocolOutOfDate)
            }
            Self::Welcome(WelcomeRefused::GenerationLower) => refused(ErrorCode::GenerationLower),
            // A hub refuses a proof only as `proof-refused`, a second
            // computer under the ID as `identity-conflict`, a removed
            // machine as `machine-removed`, and a machine its list of those
            // waiting after a recovery has no room for as
            // `waiting-list-full` (§16, decision 185); any other code,
            // pairing's among them, would show advice for something else.
            Self::Refused(refusal) => match api::sync::refusal_code(refusal.code.as_str()) {
                code @ (ErrorCode::ProofRefused
                | ErrorCode::IdentityConflict
                | ErrorCode::MachineRemoved
                | ErrorCode::WaitingListFull) => refused(code),
                _ => Unconnected::Refused(Refusal {
                    code: ErrorCode::HubLinkLost,
                    args: Vec::new(),
                    detail: Some(refusal.code.as_str().to_owned()),
                }),
            },
            Self::Forked(forked) => Unconnected::Refused(forked_refusal(
                &forked.hub_key,
                forked.number,
                &forked.other.new_hub_key,
                forked.other.number,
            )),
            Self::VersionMismatch(mismatch) => Unconnected::Refused(mismatch_refusal(mismatch)),
            Self::PinFull | Self::Identity(_) | Self::Signing(_) | Self::Random(_) => {
                Unconnected::Refused(Refusal {
                    code: ErrorCode::Unknown,
                    args: Vec::new(),
                    detail: Some(format!("{self:?}")),
                })
            }
        }
    }

    /// Whether a failure to follow the hub leaves pairing again with a
    /// token as the way on: the hub refused the proof, so it no longer
    /// knows this machine, or the machine holds a pin but no key.
    fn pairs_again(&self) -> bool {
        match self {
            Self::NotPaired => true,
            Self::Refused(refusal) => {
                api::sync::refusal_code(refusal.code.as_str()) == ErrorCode::ProofRefused
            }
            _ => false,
        }
    }
}

/// The error code a hub's wire name names, if this build knows it.
fn wire_code(name: &str) -> Option<ErrorCode> {
    serde_json::from_value(serde_json::Value::String(name.to_owned()))
        .ok()
        .filter(|code| *code != ErrorCode::Unknown)
}

/// A moment as `pair` shows it: the date and minute in UTC, or the seconds
/// themselves when they are past the last moment a timestamp holds.
fn when(seconds: u64) -> String {
    i64::try_from(seconds)
        .ok()
        .and_then(|seconds| Timestamp::from_second(seconds).ok())
        .map_or_else(
            || seconds.to_string(),
            |moment| moment.strftime("%Y-%m-%d %H:%M UTC").to_string(),
        )
}

fn text(value: impl std::fmt::Display) -> MsgArg {
    MsgArg::Text(value.to_string())
}

/// The forked recovery `pin` keeps, said after a connection that ended in
/// `failure`, or succeeded when none: none when the failure named that
/// same fork, which it said already, so `hub-status` names it once. The
/// pin keeps the first fork it saw, so a failure naming another is said
/// with the kept one after it (decision 212).
pub fn forked_after(failure: Option<&ConnectFailure>, pin: &HubPin) -> Option<Refusal> {
    let kept = forked(pin)?;
    let named = match failure {
        Some(ConnectFailure::Forked(forked)) => Some(forked_refusal(
            &forked.hub_key,
            forked.number,
            &forked.other.new_hub_key,
            forked.other.number,
        )),
        _ => None,
    };
    (named.as_ref() != Some(&kept)).then_some(kept)
}

#[cfg(test)]
mod tests;
