//! Steps for what the hub's dashboard reads of its machines, in the untagged
//! scenarios of `features/fleet/machine_zone.feature`,
//! `features/fleet/machine_version.feature` and
//! `features/fleet/claims_on_the_hubs_page.feature`: the time zone and the
//! version a machine reports, and the claims its browsers hear of (§7.2,
//! §7.3; decision 210).

use std::sync::Arc;

use cucumber::{given, then, when};
use domain::fleet::MachineZone;
use domain::{Offset, TimeZone, TimeZoneDatabase};

use super::{Agent, Hub, Machine};

/// The machine zone a machine whose system zone is `name` reports, as
/// `ladderback` makes it from the system zone.
fn reported_from(name: &str) -> Option<MachineZone> {
    let zone = TimeZoneDatabase::bundled()
        .get(name)
        .expect("a zone the bundled database knows");
    MachineZone::of(&zone)
}

#[when(expr = "a machine in the time zone {string} pairs with the token")]
async fn machine_in_zone_pairs(agent: &mut Agent, zone: String) {
    agent.pairing.pair_in_zone(reported_from(&zone)).await;
}

#[when(
    expr = "a machine in a time zone named {string} that the hub's zone database doesn't know pairs with the token"
)]
async fn machine_in_newer_zone_pairs(agent: &mut Agent, zone: String) {
    assert!(TimeZoneDatabase::bundled().get(&zone).is_err(), "{zone}");
    let reported = MachineZone::parse(&zone).expect("an IANA-shaped name");
    agent.pairing.pair_in_zone(Some(reported)).await;
}

#[given(expr = "a machine paired with its hub from the time zone {string}")]
async fn machine_paired_in_zone(agent: &mut Agent, zone: String) {
    let world = &mut agent.pairing;
    world.new_token().await;
    world.pair_in_zone(reported_from(&zone)).await;
}

#[when(expr = "the machine moves to the time zone {string} and connects to its hub")]
async fn machine_moves(agent: &mut Agent, zone: String) {
    agent.pairing.connect_in_zone(reported_from(&zone)).await;
}

#[when(
    expr = "the machine moves to a time zone named {string} that the hub's zone database doesn't know and connects to its hub"
)]
async fn machine_moves_to_newer_zone(agent: &mut Agent, zone: String) {
    assert!(TimeZoneDatabase::bundled().get(&zone).is_err(), "{zone}");
    let reported = MachineZone::parse(&zone).expect("an IANA-shaped name");
    agent.pairing.connect_in_zone(Some(reported)).await;
}

#[when(
    expr = "the machine's zone becomes a fixed offset of {int} hours and it connects to its hub"
)]
async fn machine_on_fixed_offset(agent: &mut Agent, hours: i8) {
    let fixed = TimeZone::fixed(Offset::constant(hours));
    agent.pairing.connect_in_zone(MachineZone::of(&fixed)).await;
}

#[then(expr = "the hub holds the machine's time zone as {string}")]
async fn hub_holds_zone(agent: &mut Agent, zone: String) {
    let held = agent.pairing.held_zone().await;
    assert_eq!(held.as_ref().map(MachineZone::as_str), Some(zone.as_str()));
}

#[then("the hub holds the machine's time zone as unknown")]
async fn hub_holds_unknown_zone(agent: &mut Agent) {
    assert_eq!(agent.pairing.held_zone().await, None);
}

#[given(expr = "a hub running Ladderback {string}")]
async fn hub_running(agent: &mut Agent, version: String) {
    agent.pairing.hub = Some(Hub::running(1, &version).await);
}

/// The first agent, now running Ladderback `version`, connects to its hub.
async fn connect_running(agent: &mut Agent, version: String) {
    let world = &mut agent.pairing;
    let machine = Machine {
        version,
        ..world.first().clone()
    };
    world.connect(&machine, None).await;
    world.connected();
    world.first = Some(machine);
}

#[when(expr = "the agent, running Ladderback {string}, connects to its hub")]
async fn connects_running(agent: &mut Agent, version: String) {
    connect_running(agent, version).await;
}

/// The first agent's version as the hub's dashboard shows it, and how it
/// stands against the hub's own.
async fn shown_version(agent: &Agent) -> (Option<String>, Option<std::cmp::Ordering>) {
    let first = agent.pairing.first().agent_id;
    let machine = agent
        .pairing
        .hub()
        .pairing
        .machines()
        .await
        .expect("the hub's machines")
        .into_iter()
        .find(|machine| machine.record.agent_id == first)
        .expect("the hub shows the agent");
    (
        machine
            .record
            .version
            .as_ref()
            .map(|version| version.as_str().to_owned()),
        machine.against_hub,
    )
}

#[then(expr = "the hub shows the agent's version {string}, older than the hub's")]
async fn shows_older(agent: &mut Agent, version: String) {
    let shown = shown_version(agent).await;
    assert_eq!(shown, (Some(version), Some(std::cmp::Ordering::Less)));
}

#[then(expr = "the hub shows the agent's version {string}, newer than the hub's")]
async fn shows_newer(agent: &mut Agent, version: String) {
    let shown = shown_version(agent).await;
    assert_eq!(shown, (Some(version), Some(std::cmp::Ordering::Greater)));
}

#[then(expr = "the hub shows the agent's version {string} with no note")]
async fn shows_no_note(agent: &mut Agent, version: String) {
    let (shown, against_hub) = shown_version(agent).await;
    assert_eq!(shown, Some(version));
    assert_ne!(against_hub, Some(std::cmp::Ordering::Less), "older");
    assert_ne!(against_hub, Some(std::cmp::Ordering::Greater), "newer");
}

#[then("the hub shows no version of the agent yet")]
async fn shows_no_version(agent: &mut Agent) {
    assert_eq!(shown_version(agent).await, (None, None));
}

/// The agent connects to its hub, reports that it claims `repository` and
/// takes the hub's answer, as its sync does (§7.2, §7.3).
#[when(expr = "the agent claims the repository {string} and hears the hub's answer")]
async fn agent_claims(agent: &mut Agent, repository: String) {
    let world = &agent.pairing;
    let machine = world.first();
    let digit = repository.len() % 10;
    let reports =
        domain::maintenance::RepositoryReports::new([domain::maintenance::RepositoryReport {
            repository: domain::RepositoryId::parse(&digit.to_string().repeat(64))
                .expect("a repository ID"),
            request: domain::planning::Maintenance::Local,
            holds_other_agents_snapshots: false,
            floor: None,
        }]);
    let (_, mut channel) = machine
        .connecting(world.connector_to(world.hub()))
        .connect_channel(
            machine.agent_id,
            machine.hostname.clone(),
            machine.zone.clone(),
            None,
        )
        .await
        .expect("the agent connects");
    channel
        .send_repos(&[reports.entries().to_vec()])
        .await
        .expect("the report goes");
    channel
        .receive_grants()
        .await
        .expect("the hub answers the report");
}

/// The hub's browsers heard, since the last step that read them, that the
/// hub decided the agent's claims, so a page that shows the claims it
/// refused reads them again (decision 210).
#[then("the hub's browsers were told the claims of the agent changed")]
async fn browsers_told_claims(agent: &mut Agent) {
    use futures::FutureExt as _;
    use futures::StreamExt as _;

    let world = &agent.pairing;
    let machine = world.first().agent_id.as_uuid().to_string();
    let heard = Arc::clone(&world.hub().heard);
    let mut stream = heard.lock().unwrap();
    let mut told = Vec::new();
    while let Some(Some(event)) = stream.next().now_or_never() {
        told.push(event);
    }
    assert!(
        told.contains(&api::UiEvent::MachineClaims { machine }),
        "{told:?}"
    );
}
