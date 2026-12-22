//! The pairing steps that the fleet's feature families share: a hub with a
//! pairing token, an agent paired with it and approved, and the agent
//! connecting to its hub (§7.1, §7.2; §16, decision 120).

use app::ports::{AgentRegistry, Clock};
use cucumber::{given, when};
use domain::fleet::PairingSummary;
use domain::RepositoryAlias;

use super::{Agent, Machine};

#[given(regex = r"^(?:a hub with )?a pairing token$")]
async fn a_token(agent: &mut Agent) {
    agent.pairing.new_token().await;
}

#[given(regex = r#"^an agent paired under the hostname "([^"]+)"( in one Unicode form)?$"#)]
pub(super) async fn paired_under(agent: &mut Agent, hostname: String, one_form: String) {
    let world = &mut agent.pairing;
    world.new_token().await;
    let name = if one_form.is_empty() {
        hostname
    } else {
        "caf\u{e9}".to_owned()
    };
    let machine = Machine::new(1, &name);
    world.pair_and_keep(&machine).await;
    assert!(matches!(world.outcome, Some(Ok(_))), "{:?}", world.outcome);
    world.first = Some(machine);
}

#[given("an agent paired with a hub")]
async fn an_agent_paired(agent: &mut Agent) {
    paired_under(agent, "laptop".to_owned(), String::new()).await;
}

#[given("a person approved the agent on the hub")]
async fn approved(agent: &mut Agent) {
    let world = &agent.pairing;
    let hub = world.hub();
    let id = world.first().agent_id;
    let waiting = hub.registry.agent(id).await.unwrap().unwrap();
    hub.registry
        .approve(id, waiting.key, hub.clock.now())
        .await
        .unwrap()
        .unwrap();
}

#[given(
    regex = r#"^the agent will tell its hub that pairing pauses "([^"]+)" and "([^"]+)", hub commands are on, and "([^"]+)" is left out$"#
)]
async fn will_summarize(agent: &mut Agent, first: String, second: String, left: String) {
    let world = &mut agent.pairing;
    let alias = |name: &str| RepositoryAlias::parse(name).expect("an alias");
    let machine = Machine {
        summary: Some(PairingSummary::new(
            vec![alias(&first), alias(&second)],
            true,
            vec![alias(&left)],
        )),
        ..world.first().clone()
    };
    world.first = Some(machine);
}

#[when(regex = r"^the agent connects to its hub( twice)?$")]
async fn connects(agent: &mut Agent, twice: String) {
    let world = &mut agent.pairing;
    let machine = world.first().clone();
    let times = if twice.is_empty() { 1 } else { 2 };
    for _ in 0..times {
        world.connect(&machine, None).await;
    }
}

#[given("the agent connected to its hub")]
async fn connected_once(agent: &mut Agent) {
    let world = &mut agent.pairing;
    let machine = world.first().clone();
    world.connect(&machine, None).await;
    world.connected();
}
