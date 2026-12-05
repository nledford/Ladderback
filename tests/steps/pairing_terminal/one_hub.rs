//! Steps for the `@e2e` scenarios of
//! `features/fleet/one_hub_per_machine.feature`: a machine paired with a
//! hub, or whose hub pin can't be read, doesn't start as a hub; a machine
//! whose `config.toml` turns hub mode on, or can't be used, pairs with no
//! hub; and a daemon serving as a hub from `--hub` alone, paired at its
//! terminal, reports to no hub (I10; §16, decisions 120, 169 and 207).

use std::time::Instant;

use cucumber::{given, then, when};

use super::hub_page::page_asks;
use super::staying_connected::SHOWN_WITHIN;
use super::{machine_root, said};
use crate::Agent;
use crate::request_checks_steps::{Outcome, start};

/// Writes the machine's `config.toml`, listening on a free port on
/// loopback, so a daemon that does start never takes `serve`'s default
/// port, with hub mode on when `hub`.
fn write_machine_config(agent: &Agent, hub: bool) {
    let folder = testkit::daemon::config_dir(&machine_root(agent));
    std::fs::create_dir_all(&folder).expect("the machine's config folder");
    let mut text = "schema = 1\n\n[serve]\nlisten = \"127.0.0.1:0\"\n".to_owned();
    if hub {
        text.push_str("hub = true\n");
    }
    std::fs::write(folder.join("config.toml"), text).expect("the machine's config.toml");
}

#[given("the machine's config.toml turns hub mode on")]
fn machine_config_turns_hub_mode_on(agent: &mut Agent) {
    write_machine_config(agent, true);
}

#[given("the machine's config.toml can't be used")]
fn machine_config_cant_be_used(agent: &mut Agent) {
    let folder = testkit::daemon::config_dir(&machine_root(agent));
    std::fs::create_dir_all(&folder).expect("the machine's config folder");
    std::fs::write(
        folder.join("config.toml"),
        "schema = 1\n\n[serve\nhub = true\n",
    )
    .expect("the machine's config.toml");
}

#[given(expr = "the machine's daemon serves as a hub from {string} alone")]
async fn machine_serves_as_hub(agent: &mut Agent, flag: String) {
    write_machine_config(agent, false);
    let (child, outcome, log) =
        start(agent.scratch(), Some(&machine_root(agent)), &[&flag], None).await;
    let Outcome::Listening(address) = outcome else {
        panic!("the machine didn't start as a hub: {outcome:?}");
    };
    agent.pairing_terminal.machine = Some(child);
    agent.pairing_terminal.machine_address = Some(address);
    agent.pairing_terminal.machine_log = Some(log);
}

#[when(expr = "the machine tries to start with {string}")]
async fn machine_tries_to_start(agent: &mut Agent, flags: String) {
    write_machine_config(agent, false);
    let args: Vec<&str> = flags.split(' ').collect();
    let (child, outcome, log) =
        start(agent.scratch(), Some(&machine_root(agent)), &args, None).await;
    agent.pairing_terminal.machine_log = Some(log);
    match outcome {
        Outcome::Listening(address) => {
            agent.pairing_terminal.machine = Some(child);
            agent.pairing_terminal.machine_address = Some(address);
        }
        Outcome::Exited(status, said) => {
            assert!(!status.success(), "{status}: {said}");
            agent.pairing_terminal.refused_start = Some(said);
        }
    }
}

#[then(
    expr = "the machine doesn't start, and says a hub can't be paired with another hub and to run {string}"
)]
fn machine_refused_start(agent: &mut Agent, command: String) {
    assert!(
        agent.pairing_terminal.machine.is_none(),
        "the machine started as a hub"
    );
    let said = agent
        .pairing_terminal
        .refused_start
        .as_deref()
        .expect("a machine that didn't start");
    for expected in ["can't be paired with another hub", command.as_str()] {
        assert!(said.contains(expected), "{expected}: {said}");
    }
}

#[then("the machine's terminal says a hub can't be paired with another hub")]
fn terminal_refused_pairing(agent: &mut Agent) {
    let said = said(agent);
    assert!(!said.success, "{said:?}");
    for expected in ["can't be paired with another hub", "ladderback unpair"] {
        assert!(said.stderr.contains(expected), "{expected}: {said:?}");
    }
    assert!(!said.stderr.contains("HubPairedWithAHub"), "{said:?}");
}

#[then("the machine pins no hub")]
fn pins_no_hub(agent: &mut Agent) {
    assert!(
        !testkit::daemon::data_dir(&machine_root(agent))
            .join("hub-pin")
            .exists(),
        "the machine pins a hub"
    );
}

#[then(
    expr = "the machine doesn't start, and says it couldn't read which hub it is paired with and to run {string}"
)]
fn machine_refused_start_unread(agent: &mut Agent, command: String) {
    assert!(
        agent.pairing_terminal.machine.is_none(),
        "the machine started as a hub"
    );
    let said = agent
        .pairing_terminal
        .refused_start
        .as_deref()
        .expect("a machine that didn't start");
    for expected in [
        "can't be paired with another hub",
        "couldn't read which hub it's paired with",
        command.as_str(),
    ] {
        assert!(said.contains(expected), "{expected}: {said}");
    }
}

#[then("the machine's terminal says to mend its config.toml, and that nothing was sent")]
fn terminal_says_mend_config(agent: &mut Agent) {
    let said = said(agent);
    assert!(!said.success, "{said:?}");
    for expected in ["Nothing was sent", "Mend config.toml"] {
        assert!(said.stderr.contains(expected), "{expected}: {said:?}");
    }
}

/// The hub's page never shows `hostname` online for longer than the
/// machine takes to find a pairing it doesn't hear of, a look every 30
/// seconds, though it lists it as approved.
#[then(expr = "the hub never shows {string} online while the machine looks for its pairing")]
async fn hub_never_shows_online(agent: &mut Agent, hostname: String) {
    let started = Instant::now();
    let mut listed = false;
    while started.elapsed() < SHOWN_WITHIN {
        let (status, body) = page_asks(agent, "GET", api::HUB_DASHBOARD_PATH, String::new()).await;
        assert_eq!(status, 200, "{body}");
        let machines: api::HubMachinesDto =
            serde_json::from_str(&body).unwrap_or_else(|error| panic!("{error}: {body}"));
        for machine in machines.machines.iter().filter(|m| m.hostname == hostname) {
            listed = true;
            assert!(!machine.online, "the hub heard from {hostname}: {body}");
        }
        tokio::time::sleep(std::time::Duration::from_millis(250)).await;
    }
    assert!(listed, "the hub lists {hostname}");
}
