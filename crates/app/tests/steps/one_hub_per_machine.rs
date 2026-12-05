//! Steps for the untagged scenarios of
//! `features/fleet/one_hub_per_machine.feature`: a machine paired with a
//! hub may not serve as one, and a machine serving as a hub pairs with no
//! hub (I10; §16, decisions 120, 169 and 207).

use app::pairing::{AgentPairingError, HubModeRefused, hub_mode_allowed};
use cucumber::{then, when};

use super::{Agent, Machine};

#[when("the agent is asked to serve as a hub")]
async fn asked_to_serve(agent: &mut Agent) {
    let world = &mut agent.pairing;
    let allowed = hub_mode_allowed(world.first().identity.as_ref()).await;
    world.hub_mode = Some(allowed);
}

#[then("hub mode is refused, as the agent is paired with a hub")]
fn hub_mode_refused(agent: &mut Agent) {
    assert_eq!(agent.pairing.hub_mode, Some(Err(HubModeRefused::Paired)));
}

#[then("hub mode is allowed")]
fn hub_mode_allowed_now(agent: &mut Agent) {
    assert_eq!(agent.pairing.hub_mode, Some(Ok(())));
}

#[when("an agent serving as a hub pairs with the token")]
async fn hub_pairs(agent: &mut Agent) {
    let world = &mut agent.pairing;
    let machine = Machine::new(1, "laptop");
    let token = world.token.clone().expect("a token");
    // A pairing that went on past its `Connect` leaves no outcome.
    world.outcome = machine
        .pairing()
        .serving_as_hub()
        .connect(
            token,
            machine.agent_id,
            machine.hostname.clone(),
            machine.zone.clone(),
        )
        .await
        .err()
        .map(Err);
    world.first = Some(machine);
}

#[then("the pairing is refused, as a hub pairs with no other hub")]
fn refused_as_a_hub(agent: &mut Agent) {
    assert!(
        matches!(
            agent.pairing.outcome,
            Some(Err(AgentPairingError::ServingAsHub))
        ),
        "{:?}",
        agent
            .pairing
            .outcome
            .as_ref()
            .map(|outcome| outcome.as_ref().err())
    );
}
