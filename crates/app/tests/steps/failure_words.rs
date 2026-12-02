//! Steps for `features/fleet/failure_words.feature`: a paired machine's
//! failure reaches its hub in the machine's own words, and its warnings as
//! codes with their counts (§7.2; §16, decision 187). A backup is its
//! events, as the agent's operations announce them and its recorder makes
//! them reports; a machine of another release puts its report in the
//! outbox as that release reads it.

use std::collections::BTreeMap;

use super::Agent;
use super::sync_replay::first;
use api::{ErrorCode, MsgArg, UiEvent, WarningCode, WarningCount};
use app::ports::ReportInbox;
use cucumber::{given, then};
use domain::fleet::{
    AgentReport, EpochSeconds, FailureWords, Happening, OPERATIONS_SHOWN, ReportedOperation,
    ReportedOutcome, WarningCounts, WireName, latest_operations,
};
use domain::{OperationId, Uuid};

/// The hub's one operation of the agent, as its dashboard reads it.
async fn held(agent: &mut Agent) -> ReportedOperation {
    let id = agent.pairing.first().agent_id;
    let inbox = agent.pairing.hub().inbox.clone();
    let latest = inbox.latest(id, 10).await.expect("the hub's reports");
    let operations = latest_operations(&latest.reports, OPERATIONS_SHOWN);
    let [operation] = operations.as_slice() else {
        panic!("{operations:?}")
    };
    operation.clone()
}

/// The words the hub holds beside a failure's code.
async fn failure(agent: &mut Agent) -> (String, FailureWords) {
    match held(agent).await.outcome {
        ReportedOutcome::Failed { code, words } => (code.as_str().to_owned(), words),
        other => panic!("{other:?}"),
    }
}

/// `count` warnings of `code`, as an end tells them.
fn warnings(code: WarningCode, count: usize) -> WarningCount {
    WarningCount {
        code,
        count: u64::try_from(count).expect("a count"),
    }
}

fn started(operation: &str, time: &dyn Fn(i64) -> String) -> UiEvent {
    UiEvent::OperationStarted {
        operation: operation.to_owned(),
        repository: Some("nas".to_owned()),
        started_at: time(0),
    }
}

fn failed(
    operation: &str,
    time: &dyn Fn(i64) -> String,
    code: ErrorCode,
    args: Vec<MsgArg>,
) -> UiEvent {
    UiEvent::OperationFailed {
        operation: operation.to_owned(),
        code,
        args,
        finished_at: time(42),
        warnings: Vec::new(),
    }
}

fn text(text: &str) -> MsgArg {
    MsgArg::Text(text.to_owned())
}

/// A warning code by its wire name, as the scenario names it.
fn warning_code(name: &str) -> WarningCode {
    serde_json::from_value(serde_json::Value::String(name.to_owned())).expect("a warning code")
}

/// Eighteen warning codes, in order, which a scenario numbers from 1.
const CODES: [WarningCode; 18] = [
    WarningCode::SourceUnreadable,
    WarningCode::LocationSkipped,
    WarningCode::SecretFileReadable,
    WarningCode::SecretFileWritable,
    WarningCode::LocationPlainHttpCredentials,
    WarningCode::LocationEveryRuled,
    WarningCode::LocationLastRuledNoRetry,
    WarningCode::LocationRuleNameUnreadable,
    WarningCode::LocationRuleMixedLink,
    WarningCode::HookWarning,
    WarningCode::MaintenancePartial,
    WarningCode::CheckWarning,
    WarningCode::CheckError,
    WarningCode::MaintenanceOtherHosts,
    WarningCode::GlobNeverMatches,
    WarningCode::NotificationUndelivered,
    WarningCode::CoreDumpsOn,
    WarningCode::DebuggerAttachAllowed,
];

/// The first `codes` of [`CODES`], the code numbered n with n warnings.
fn numbered(codes: usize) -> Vec<WarningCount> {
    CODES
        .iter()
        .take(codes)
        .enumerate()
        .map(|(n, code)| warnings(*code, n + 1))
        .collect()
}

fn wire_name(code: WarningCode) -> String {
    match serde_json::to_value(code) {
        Ok(serde_json::Value::String(name)) => name,
        other => panic!("{other:?}"),
    }
}

#[given(
    regex = r#"^the agent ran a backup whose plan's hook (\d+) exited with status (\d+), the engine saying "([^"]*)"$"#
)]
async fn hook_failed(agent: &mut Agent, position: String, status: String, words: String) {
    first(agent)
        .run(1, |operation, time| {
            vec![
                started(operation, time),
                failed(
                    operation,
                    time,
                    ErrorCode::HookFailed,
                    vec![
                        text("plan"),
                        text(&position),
                        text("exit"),
                        text(&status),
                        text(&words),
                    ],
                ),
            ]
        })
        .await;
}

#[given(
    regex = r#"^the agent ran a backup with (\d+) warnings "([^"]*)" and (\d+) warning "([^"]*)"$"#
)]
async fn backup_with_warnings(
    agent: &mut Agent,
    many: usize,
    code: String,
    few: usize,
    other: String,
) {
    let (code, other) = (warning_code(&code), warning_code(&other));
    first(agent)
        .run(1, |operation, time| {
            vec![
                started(operation, time),
                UiEvent::OperationSucceeded {
                    operation: operation.to_owned(),
                    finished_at: time(42),
                    warnings: vec![warnings(other, few), warnings(code, many)],
                },
            ]
        })
        .await;
}

#[given(
    regex = r"^the agent ran a backup that failed with (\d+) bytes of the engine's words, each character 3 bytes$"
)]
async fn long_words(agent: &mut Agent, bytes: usize) {
    let words = "€".repeat(bytes / 3);
    first(agent)
        .run(1, |operation, time| {
            vec![
                started(operation, time),
                failed(operation, time, ErrorCode::Unknown, vec![text(&words)]),
            ]
        })
        .await;
}

#[given(
    regex = r"^the agent ran a backup with warnings of (\d+) codes, the code numbered n having n warnings$"
)]
async fn many_codes(agent: &mut Agent, codes: usize) {
    first(agent)
        .run(1, |operation, time| {
            vec![
                started(operation, time),
                UiEvent::OperationSucceeded {
                    operation: operation.to_owned(),
                    finished_at: time(42),
                    warnings: numbered(codes),
                },
            ]
        })
        .await;
}

#[given(
    "the agent ran a backup that failed with arguments too long for any frame, and 16 codes of warning"
)]
async fn too_long(agent: &mut Agent) {
    let long = "p".repeat(4096);
    first(agent)
        .run(1, |operation, time| {
            vec![
                started(operation, time),
                UiEvent::OperationFailed {
                    operation: operation.to_owned(),
                    code: ErrorCode::HookFailed,
                    args: vec![
                        text("plan"),
                        text(&long),
                        text("exit"),
                        text("3"),
                        text(&long),
                    ],
                    finished_at: time(42),
                    warnings: numbered(16),
                },
            ]
        })
        .await;
}

/// The end of a backup that failed with `code`, as a machine of another
/// release puts it in its outbox: the code alone.
fn code_alone(code: &str) -> AgentReport {
    AgentReport {
        op_id: OperationId::from_uuid(Uuid::from_u128(0x0b)),
        happening: Happening::Failed {
            code: WireName::parse(code).expect("a code"),
            words: FailureWords::none(),
        },
        at: EpochSeconds::from_seconds(1_800_000_042),
        warnings: WarningCounts::none(),
    }
}

#[given(
    regex = r#"^the agent runs a release that reports a failure's code alone, and ran a backup that failed with "([^"]*)"$"#
)]
#[given(
    regex = r#"^the agent runs a newer release, and ran a backup that failed with its code "([^"]*)"$"#
)]
async fn other_release(agent: &mut Agent, code: String) {
    first(agent).append(code_alone(&code)).await;
}

#[then(
    regex = r#"^the hub holds the backup's failure as "([^"]*)", with the position "([^"]*)" and the exit status "([^"]*)"$"#
)]
async fn holds_failure(agent: &mut Agent, code: String, position: String, status: String) {
    let (held, words) = failure(agent).await;
    assert_eq!(held, code);
    let args: BTreeMap<String, MsgArg> =
        serde_json::from_str(words.args.as_deref().expect("the failure's arguments")).unwrap();
    assert_eq!(args.get("position"), Some(&text(&position)));
    assert_eq!(args.get("exit_code"), Some(&text(&status)));
    assert_eq!(args.get("level"), Some(&text("plan")));
}

#[then(regex = r#"^the hub holds the engine's words "([^"]*)" beside it$"#)]
async fn holds_words(agent: &mut Agent, words: String) {
    let (_, held) = failure(agent).await;
    assert_eq!(
        held.detail.as_ref().map(|detail| detail.as_str()),
        Some(words.as_str())
    );
}

#[then(
    regex = r#"^the hub holds the backup's warnings as (\d+) "([^"]*)" and (\d+) "([^"]*)", and none more$"#
)]
async fn holds_warnings(agent: &mut Agent, many: u64, code: String, few: u64, other: String) {
    let warnings = held(agent).await.warnings;
    let counts: Vec<(&str, u64)> = warnings
        .counts()
        .iter()
        .map(|count| (count.code.as_str(), count.count.get()))
        .collect();
    assert_eq!(counts, [(code.as_str(), many), (other.as_str(), few)]);
    assert_eq!(warnings.more(), 0);
}

#[then(
    regex = r"^the hub holds the first (\d+) bytes of the engine's words, (\d+) whole characters$"
)]
async fn holds_cut_words(agent: &mut Agent, bytes: usize, characters: usize) {
    let (_, words) = failure(agent).await;
    let detail = words.detail.expect("the engine's words");
    assert_eq!(detail.as_str().len(), bytes);
    assert_eq!(detail.as_str(), "€".repeat(characters));
}

#[then(regex = r"^the hub holds the warnings of the codes numbered (\d+) down to (\d+)$")]
async fn holds_codes(agent: &mut Agent, from: usize, to: usize) {
    let warnings = held(agent).await.warnings;
    let counts: Vec<(String, u64)> = warnings
        .counts()
        .iter()
        .map(|count| (count.code.as_str().to_owned(), count.count.get()))
        .collect();
    let expected: Vec<(String, u64)> = (to..=from)
        .rev()
        .map(|n| {
            let code = n
                .checked_sub(1)
                .and_then(|i| CODES.get(i))
                .expect("the scenario numbers its codes from 1 to the catalog's count");
            (wire_name(*code), u64::try_from(n).unwrap())
        })
        .collect();
    assert_eq!(counts, expected);
}

#[then(regex = r"^the hub counts (\d+) warnings of other codes$")]
async fn counts_more(agent: &mut Agent, more: u64) {
    assert_eq!(held(agent).await.warnings.more(), more);
}

#[then(regex = r#"^the hub holds the backup's failure as "([^"]*)", with no words beside it$"#)]
async fn holds_code_alone(agent: &mut Agent, code: String) {
    let (held, words) = failure(agent).await;
    assert_eq!(held, code);
    assert_eq!(words, FailureWords::none());
}

#[then("the hub counts every warning of the backup with the rest")]
async fn counts_every_warning(agent: &mut Agent) {
    let warnings = held(agent).await.warnings;
    assert!(warnings.counts().is_empty(), "{warnings:?}");
    assert_eq!(warnings.more(), (1..=16).sum::<u64>());
}
