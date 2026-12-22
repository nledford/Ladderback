//! The Fleet context's primitives for pairing an agent with its hub and for
//! the sync handshake (technical design §3.1, §7.1; §16, decisions 120 and
//! 121): Ed25519 keys and signatures as the protocol accepts them, the bytes
//! every signature covers, how a key is shown to a person, and the pairing
//! token. Rules only: the signing itself is the `Signing` port's, and every
//! seed and nonce comes from the `Random` port.

mod commands;
mod coverage;
mod fingerprint;
mod greeting;
mod handshake;
mod high_impact;
mod hostname;
mod hub_contact;
mod intake;
mod key_files;
mod keys;
mod machine;
mod one_hub;
mod outbox;
mod own_address;
mod pairing_guard;
mod pairing_summary;
mod pin;
mod plans;
mod presence;
mod reads;
mod recovery;
mod recovery_chain;
mod recovery_hold;
mod recovery_kit;
mod refusal;
mod registry;
mod reported;
mod repository_attention;
mod route;
mod same_sitting;
mod shapes;
mod signed;
mod token;
mod version;
mod zone;

pub use commands::{
    Accepts, COMMAND_ANSWER_WITHIN, COMMAND_LIFE, COMMANDS_REMEMBERED_FOR, CommandId, CommandKind,
    CommandRequest, HUB_COMMANDS_PER_HOUR, HUB_RUN_SPACING, HUB_RUNS_PER_HOUR, HubCommand, HubRun,
    MAX_ACCEPTS, MAX_COMMANDS_IN_FLIGHT, MAX_COMMANDS_REMEMBERED, TooManyAccepted, cancel_op_kind,
    command_fresh, command_result_kind, hub_command_admitted, hub_run_admitted, run_plan_kind,
};
pub use coverage::{
    Attention, Coverage, CoveredMachine, CoveredPlan, LastGoodBackup, PAST_DUE_AFTER, PlanCadence,
    REPORT_GRACE, UNSCHEDULED_LIMIT, coverage,
};
pub use fingerprint::{Fingerprint, TokenId, TypedFingerprint};
pub use greeting::{
    AgentEnvelope, Approval, FIRST_SEQUENCE, GENERATION, Hello, HubEnvelope, MAX_EXPIRY_AHEAD,
    MESSAGE_LIFE, PROTOCOLS, Protocols, Welcome, WelcomeRefused, hello_kind, welcome_kind,
};
pub use handshake::{
    BindingKind, Challenge, Connect, HANDSHAKES, Holder, Pair, PairAnswer, Paired, Proof, Refused,
};
pub use high_impact::needs_sign_in;
pub use hostname::{Hostname, InvalidHostname, MAX_HOSTNAME_BYTES};
pub use hub_contact::{HUB_UNREACHABLE_ALERT_AFTER, HubContact};
pub use intake::{
    ApprovalSelection, ApprovalsRefused, DroppedBy, INTAKE_LIMIT, INTAKE_PER_ADDRESS, Intake,
    IntakeApproval, IntakeApprovalView, IntakeApprovals, IntakeApprovalsView, IntakeApproved,
    IntakeEntry, IntakeFlags, IntakeFrom, IntakeRead, IntakeRefusal, IntakeRequest, IntakeView,
    InvalidIntakeFrom, SelectionInvalid, decide_intake, decide_intake_approval,
    decide_intake_approvals, intake_flags,
};
pub use key_files::{
    COUNTER_LOCK_FILE, ConnectionCounter, CounterRefused, KeyFile, LEFT_OUT_OF_BACKUPS,
    MAX_TLS_KEY_BYTES, SeedFile, TlsKey, TlsKeyRefused, is_left_out, left_out_globs, one_line,
};
pub use keys::{
    KEY_BYTES, KeyRefused, PublicKey, SIGNATURE_BYTES, SMALL_ORDER_KEYS, Signature,
    SignatureRefused, SigningSeed,
};
pub use machine::{
    IdentifierMatch, InvalidMachineFingerprint, InvalidMachineIdentifier,
    MAX_MACHINE_IDENTIFIER_BYTES, MachineCheck, MachineFingerprint, MachineIdentifier,
    SecondMachine,
};
pub use one_hub::{OneHubRefused, PinPresence, decide_one_hub};
pub use outbox::{
    Ack, AckRefused, AgentReport, FailureDetail, FailureWords, Happening, Ingest, MAX_EPOCHS_HELD,
    MAX_FAILURE_DETAIL_BYTES, MAX_OUTBOX_REPORTS, MAX_REPORTS_HELD, MAX_WARNING_CODES,
    OutboxAdmission, OutboxEpoch, OutboxPosition, ReportSeq, SEND_WINDOW, WarningCount,
    WarningCounts, ack_kind, admit, check_ack, diverges, fresh_on_hub_time, grants_kind, ingest,
    release_kind, released_kind, report_kind, repos_kind, starts_new_epoch, withheld_kind,
};
pub use own_address::HubOwnAddress;
pub use pairing_guard::{
    DELETION_HOLDS, DeletionMarker, PAIRING_ATTEMPT_LAPSES, PairBlocked, PairingAttempt,
    PairingAttemptId, PairingUnderway, decide_deletion, decide_pairing_start, decide_pin,
    deletion_hold_file,
};
pub use pairing_summary::{
    FirstRepositories, MAX_COUNTED, MAX_SUMMARY_REPOSITORIES, PairingSummary,
};
pub use pin::{FRESH_PAIRING, ForkId, ForkedHubs, HubPin, KeptFork, MAX_PIN_BYTES, PinRefused};
pub use plans::{
    LastRun, LastRunOutcome, MAX_CONDITIONS_REPORTED, MAX_PLANS_REPORTED, MAX_SKIPS_REPORTED,
    OverdueAt, PlansReport, ReportedPlan, ReportedProgress, ReportedSkips, plans_ack_kind,
    plans_kind, progress_kind, progress_shown,
};
pub use presence::{
    DueAlerts, HEARTBEAT_EVERY, OFFLINE_ALERT_AFTER, OfflineAlerts, SILENCE_LIMIT,
    heartbeat_ack_kind, heartbeat_kind,
};
pub use reads::{
    HubRead, READ_ANSWER_WITHIN, READ_STORES_WITHIN, ReadId, ReadKind, ReadRequest, read_kind,
    read_result_kind,
};
pub use recovery::{
    HubRecoveries, MAX_RECOVERIES, MAX_RECOVERIES_BYTES, Recovery, RecoveryRefused,
};
pub use recovery_chain::{ChainRefused, Followed, follow_recoveries, fork_against, fork_between};
pub use recovery_hold::{HOLD, HoldRefused, MAX_HOLD_BYTES, RecoveryHold};
pub use recovery_kit::{
    KIT_GROUP_ASKED_FOR, KIT_IN_BROWSER_FOR, KIT_OPENED_FOR, KitAct, KitGroupAsks, KitOpenings,
    KitView, KitViewer, KitWay, MAX_KIT_GROUP_ASKS, MAX_OS_USER_BYTES, MAX_TYPED_GROUP_BYTES,
    MAX_UNTOLD_KIT_VIEWS, MAX_WRONG_KIT_GROUPS, OsUserName, SEED_CHARACTERS, SEED_GROUPS,
    SeedGroup, SeedText, TypedGroup, kit_shown_in_browser,
};
pub use refusal::{Older, RefusedConnection, VersionMismatch};
pub use registry::{
    AgentRecord, AgentStatus, ApprovalRefused, HostnameKey, HostnameSkeleton, HubModeOffRefused,
    LONGEST_TOKEN_LIFE, Leaving, ListedAgent, Lookalike, PENDING_LIFE, PENDING_LIMIT, PairRefusal,
    PairRequest, Pairing, PairingView, ProofRefusal, ProofRequest, ProofView, Proved, Removal,
    RemovalRefused, SHORTEST_TOKEN_LIFE, TOKEN_LIFE, TokenLifeRefused, TokenRecord, TokenUse,
    Tombstone, UNUSED_TOKEN_LIMIT, UnusedTokensFull, admits_unused_token, decide_approval,
    decide_hub_mode_off, decide_pairing, decide_proof, decide_removal, list_agents, token_life,
    voids_tokens_for_new_key,
};
pub use reported::{
    OPERATIONS_SHOWN, REPORTS_READ, ReportedOperation, ReportedOutcome, latest_operations,
};
pub use repository_attention::{RepositoryAttention, RepositoryCondition};
pub use route::{HubRoute, RouteRefused, RouteSession, is_loopback};
pub use same_sitting::SameSittings;
pub use shapes::{MAX_READS, MAX_READS_NAME_BYTES, Shape, ShapesRead};
pub use signed::{
    Binding, EpochSeconds, Handshakes, InvalidWireName, LABEL_PREFIX, MAX_WIRE_NAME_BYTES, Nonce,
    PayloadDigest, SignedBytes, SignedMessage, WireName,
};
pub use token::{
    HubAddress, HubScheme, InvalidHubAddress, MAX_ADDRESS_BYTES, PairingToken, TOKEN_PREFIX,
    TOKEN_VERSION, TokenRefused, TokenTls,
};
pub use version::{InvalidVersion, MAX_VERSION_BYTES, MachineVersion};
pub use zone::{InvalidZoneName, MAX_ZONE_BYTES, MachineZone};
