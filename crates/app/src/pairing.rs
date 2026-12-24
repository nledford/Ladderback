//! Pairing an agent with its hub (§7.1; §16, decision 120, "The handshake",
//! "Pairing" and "Pending approval"): the hub's side and the agent's, one
//! step per message, so the transport that carries the messages holds no
//! rule of its own.

mod agent;
mod channel;
mod client;
mod connection;
mod heard;
mod hub;
mod machine;
mod old_hub_gone;
mod page;
mod proven;
mod session;
mod state;
mod summary;
pub(crate) mod wire;

pub use agent::{
    AgentHandshake, AgentPairing, AgentPairingError, AwaitingPaired, ChallengeRefused,
    HubModeRefused, PairedHub, hub_mode_allowed, may_pair,
};
pub use channel::{AgentChannel, ChannelError, HubGrants};
pub use client::{PairFailure, PairWithHub};
pub use connection::{
    AfterLeaving, ConnectFailure, ConnectToHub, Connected, ForkMarkFailed, Forked,
};
pub(crate) use connection::{Introduction, Takes};
pub use heard::HeardFromHub;
pub use hub::{
    AgentsListed, ApprovalAsk, ApprovalsAsk, CloseConnection, CommandAsk, CommandAskRefused,
    CommandQueue, HelloAnswer, HubHandshake, HubKeys, HubPairing, HubPairingError, HubRecovery,
    HubStart, KitAsk, KitAskRefused, KitConfirmRefused, KitConfirmation, KitDownload, KitGroupAsk,
    KitShown, KitState, MACHINES_WATCHED_EVERY, Machine, MachineRecorded, MadeToken,
    MessageRefused, NamedForApproval, OutgoingCommand, ProofAnswer, ReadAsk, ReadAskRefused,
    RecoverRefused, Recovered, RecoveryAsk, RecoveryKit, RecoveryKitCommand, RefusedBecause,
    RefusedClaim, RemovalAsk, TokenAsk, TokenAskRefused, UnusedTokens, WatchMachines, progress_dto,
    proven_floors, signed_grants, time_of,
};
pub use hub::{Folder, KitClaim, KitFingerprint, MIN_NUMBERS_LEFT, kit_recovery_number};
pub use machine::{
    AskedName, Followed, HelloName, NotAHostname, Refusal, Unconnected, Unpaired, forked,
    forked_after, hello_name, hostname_or_own, own_name,
};
pub use old_hub_gone::{HoldToEnd, OldHubGoneRefused, RunningHold};
pub use page::{PageAsk, PageRefused, PairFromPage, PairingAs, paired_shown};
pub use proven::{BuildMismatch, HubBuild};
pub use session::{
    BINDING_UNAVAILABLE, CloseReason, HubSession, HubStep, OUTBOX_DIVERGED, PROTOCOL_ERROR,
    SEQUENCE_ERROR, VERSION_MISMATCH,
};
pub use state::PairingState;
pub(crate) use summary::summary_now;
pub use summary::{pairing_summary, pairing_summary_dto};
pub use wire::{MAX_REPORTED_REPOSITORIES, ReadPage, page_fits, weighs_most};
pub(crate) use wire::{fitted, plans_in_one_frame};

#[cfg(test)]
mod tests;
