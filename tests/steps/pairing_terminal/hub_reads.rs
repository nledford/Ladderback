//! The `@e2e` scenarios of `features/fleet/hub_reads_run_log_e2e.feature`:
//! a person signed in on a real hub's page reads a run's log from a real
//! machine's daemon connected to it, and a machine that withdrew its
//! consent to its hub's commands sends none (§16, decision 204).

use std::time::{Duration, Instant};

use cucumber::{given, then, when};
use domain::Uuid;

use super::hub_commands::{machine_id, started_operation};
use super::hub_page::page_commands;
use super::machine_root;
use crate::Agent;
use crate::blocking;
use crate::operations_steps::exchange_at;

/// How long the machine's writer may take to keep a run's lines.
const KEPT_WITHIN: Duration = Duration::from_secs(30);

/// The numbers and messages of a page's lines, in the page's order.
fn lines(page: &serde_json::Value) -> Vec<(u64, String)> {
    page["lines"]
        .as_array()
        .unwrap_or_else(|| panic!("the page's lines: {page}"))
        .iter()
        .map(|line| {
            (
                line["number"].as_u64().expect("a line's number"),
                line["message"]
                    .as_str()
                    .expect("a line's message")
                    .to_owned(),
            )
        })
        .collect()
}

#[given("the machine withdrew its consent to its hub's commands")]
async fn consent_withdrawn(agent: &mut Agent) {
    let pin = testkit::daemon::data_dir(&machine_root(agent)).join("hub-pin");
    let text =
        std::fs::read_to_string(&pin).unwrap_or_else(|error| panic!("{}: {error}", pin.display()));
    let kept: String = text
        .lines()
        .filter(|line| !line.trim_start().starts_with("consent ="))
        .map(|line| format!("{line}\n"))
        .collect();
    std::fs::write(&pin, kept).unwrap_or_else(|error| panic!("{}: {error}", pin.display()));
}

/// The hub's answer to a read of the machine `hostname`'s operation
/// `operation` from the hub's page.
async fn read_on_hub(agent: &Agent, hostname: &str, operation: &str) -> (u16, String) {
    let id = machine_id(agent, hostname).await;
    page_commands(
        agent,
        "GET",
        &api::machine_operation_log_path(&id, operation),
        String::new(),
    )
    .await
}

#[when(expr = "the person reads the log of a run of {string} from the hub's page")]
async fn reads_any(agent: &mut Agent, hostname: String) {
    let operation = Uuid::now_v7().to_string();
    let answer = read_on_hub(agent, &hostname, &operation).await;
    agent.pairing_terminal.page_answer = Some(answer);
}

#[then(
    expr = "the hub's page reads that backup's log from {string}, newest first, as the machine's own page reads it"
)]
async fn reads_backup_log(agent: &mut Agent, hostname: String) {
    let operation = started_operation(agent);
    let ended = format!("operation {operation} ended: ");
    let began = Instant::now();
    let page = loop {
        let (status, body) = read_on_hub(agent, &hostname, &operation).await;
        assert_eq!(status, 200, "the hub read the log: {body}");
        let page: serde_json::Value =
            serde_json::from_str(&body).unwrap_or_else(|error| panic!("{error}: {body}"));
        if lines(&page)
            .first()
            .is_some_and(|(_, message)| message.starts_with(&ended))
        {
            break page;
        }
        assert!(
            began.elapsed() < KEPT_WITHIN,
            "the run's log never said it ended: {page}"
        );
        tokio::time::sleep(Duration::from_millis(200)).await;
    };
    let read = lines(&page);
    assert!(read.len() > 1, "the run wrote more than its end: {page}");
    assert!(
        read.windows(2)
            .all(|pair| pair.first().map(|(n, _)| n) > pair.get(1).map(|(n, _)| n)),
        "newest first: {page}"
    );
    let address = agent
        .pairing_terminal
        .machine_address
        .expect("the machine's daemon serves");
    let path = format!("/api/v1/operations/{operation}/log");
    let (status, body) = blocking(move || exchange_at(address, "GET", &path, "")).await;
    assert_eq!(status, 200, "the machine's own page: {body}");
    let own: serde_json::Value =
        serde_json::from_str(&body).unwrap_or_else(|error| panic!("{error}: {body}"));
    let own = lines(&own);
    // The hub's page fits one frame, so it may hold fewer lines than the
    // machine's own page, and a line too long for the frame is cut at a
    // character boundary and marked cut: each line it holds, its oldest
    // too, is the machine's line of the same number, whole or so cut.
    assert!(
        read.len() <= own.len()
            && read
                .iter()
                .zip(&own)
                .all(|((number, message), (own_number, own_message))| {
                    number == own_number
                        && (message == own_message
                            || message
                                .strip_suffix(domain::daemon_log::CUT)
                                .is_some_and(|kept| own_message.starts_with(kept)))
                }),
        "the hub's page {read:?} is the machine's {own:?}"
    );
}
