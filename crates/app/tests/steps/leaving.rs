//! Steps for the untagged scenarios of `features/fleet/leaving_a_hub.feature`:
//! a machine pinned to one hub stops at another hub's token, and leaves its
//! hub, dropping the leases and epoch floors it took and holding its
//! repositories until every lease of that hub has run out (§7.1, §7.3;
//! §16, decisions 169 and 213).

use std::collections::BTreeMap;
use std::sync::Arc;

use app::fakes::InMemoryLeaseCache;
use app::leases::MaintenanceLeases;
use app::ports::{
    AgentRegistry as _, Clock as _, Identity as _, LeaseCache as _, ReportInbox as _,
};
use app::sync::Synced;
use cucumber::{given, then, when};
use domain::execution::TurnRefusal;
use domain::fleet::Hostname;
use domain::maintenance::{
    EpochFloor, HOLD_AFTER_LEAVING, HeldLease, HeldLeases, HoldAfterLeaving, KeptVerdict,
    LeaseEpoch, MaintenanceStanding, NoLease, PauseReason, Verdict,
};
use domain::planning::{
    AgentConfig, AgentSettings, GroupBy, Hooks, Maintenance, RepositoryConfig, RepositorySettings,
};
use domain::secrets::{SecretRef, SecretValue};
use domain::{RepositoryAlias, RepositoryId, SignedDuration, Timestamp};

use super::sync_replay::first as first_side;
use super::{Agent, Hub, PairingWorld};

pub(super) fn repository() -> RepositoryId {
    RepositoryId::parse(&"a".repeat(64)).unwrap()
}

impl PairingWorld {
    /// The first agent's maintenance leases, judged on its own clock.
    pub(super) fn first_leases(&self) -> (MaintenanceLeases, Arc<InMemoryLeaseCache>) {
        let first = self.first();
        let leases = MaintenanceLeases::new(
            first.identity.clone(),
            first.leases.clone(),
            first.clock.clone(),
        );
        (leases, first.leases.clone())
    }

    /// The hold the first agent kept as it last left its hub.
    pub(super) fn hold(&self) -> HoldAfterLeaving {
        match &self.left {
            Some(Ok(hold)) => *hold,
            other => panic!("the agent left its hub: {other:?}"),
        }
    }

    /// The first agent's time now, plus 7 days and an hour.
    pub(super) fn hold_from_now(&self) -> Timestamp {
        self.first()
            .clock
            .now()
            .checked_add(HOLD_AFTER_LEAVING)
            .unwrap()
    }

    /// Where the first agent stands on maintaining `alias`, its
    /// configuration asking it to maintain the repository here.
    async fn standing(&self, alias: &str) -> MaintenanceStanding {
        let alias = RepositoryAlias::parse(alias).unwrap();
        let (leases, _) = self.first_leases();
        leases
            .standings(&asking(&alias), Some(true), &BTreeMap::new())
            .await
            .remove(&alias)
            .unwrap_or(MaintenanceStanding::NotOurs { left_out: false })
    }
}

/// A configuration that asks to maintain the repository `alias` here.
pub(super) fn asking(alias: &RepositoryAlias) -> AgentConfig {
    let entry = RepositoryConfig {
        locations: Default::default(),
        id: Some(repository()),
        settings: RepositorySettings {
            repository: format!("/srv/{}", alias.as_str()),
            repo_hot: None,
            password: SecretRef::Inline(SecretValue::new("demo-password")),
            options: BTreeMap::new(),
            options_hot: BTreeMap::new(),
            options_cold: BTreeMap::new(),
        },
        maintenance: Maintenance::Local,
        group_by: GroupBy::default(),
        hooks: Hooks::default(),
        schedules: Default::default(),
    };
    AgentConfig::new(
        AgentSettings::default(),
        Hooks::default(),
        BTreeMap::from([(alias.clone(), entry)]),
        Vec::new(),
    )
    .unwrap()
}

#[given("the agent holds a lease its hub granted")]
#[given(expr = "the agent holds a lease its hub granted on {string}")]
async fn holds_a_lease(agent: &mut Agent) {
    let epoch = LeaseEpoch::new(3).unwrap();
    let held = HeldLeases::from_parts(
        [(
            repository(),
            HeldLease {
                epoch,
                ends_at: Timestamp::from_second(1_900_000_000).unwrap(),
            },
        )],
        [(
            repository(),
            EpochFloor {
                recovery_number: 0,
                generation: 1,
                epoch,
            },
        )],
        [],
    );
    let (leases, cache) = agent.pairing.first_leases();
    cache.save(&held).await.unwrap();
    assert_eq!(
        leases.permits(Some(&repository())).await,
        Ok(Some(epoch)),
        "the lease binds before the agent leaves"
    );
}

#[when("the agent pairs with another hub's token")]
async fn pairs_with_another_hub(agent: &mut Agent) {
    let world = &mut agent.pairing;
    let other = Hub::new(500).await;
    world.token = Some(other.token().await);
    let first = world.first().clone();
    world.outcome = world.pair(&first, Some(&other), false).await;
    world.other_hub = Some(other);
}

#[given("the agent's outbox holds 2 reports the hub hasn't acknowledged")]
async fn holds_two_reports(agent: &mut Agent) {
    let side = first_side(agent);
    side.backup(1, true).await;
    assert_eq!(side.waiting().await, 2);
}

#[when("the agent pairs with another hub's token and the other hub approves it")]
async fn pairs_with_another_hub_approved(agent: &mut Agent) {
    pairs_with_another_hub(agent).await;
    let world = &agent.pairing;
    assert!(matches!(world.outcome, Some(Ok(_))), "{:?}", world.outcome);
    other_approves(agent).await;
}

#[given("the agent paired with another hub")]
async fn paired_with_other_waiting(agent: &mut Agent) {
    pairs_with_another_hub(agent).await;
    let world = &agent.pairing;
    assert!(matches!(world.outcome, Some(Ok(_))), "{:?}", world.outcome);
}

#[when("the other hub approves the agent")]
async fn other_approves(agent: &mut Agent) {
    let world = &agent.pairing;
    let other = world.other_hub.as_ref().expect("another hub");
    let id = world.first().agent_id;
    let waiting = other.registry.agent(id).await.unwrap().unwrap();
    other
        .registry
        .approve(id, waiting.key, other.clock.now())
        .await
        .unwrap()
        .unwrap();
}

#[when("the agent syncs with the other hub")]
async fn syncs_with_other(agent: &mut Agent) {
    let world = &mut agent.pairing;
    let other = world.other_hub.as_ref().expect("another hub");
    let connector = world.connector_to(other);
    let machine = world.first.take().expect("the first agent");
    let side = first_side(agent);
    side.connector = connector;
    let outcome = side.sync(&machine).await;
    assert!(
        matches!(outcome, Ok(Synced::Replayed { .. })),
        "{outcome:?}"
    );
    agent.pairing.first = Some(machine);
}

#[then(regex = r#"^the other hub holds no report from "([^"]+)"$"#)]
async fn other_holds_none(agent: &mut Agent, hostname: String) {
    let world = &agent.pairing;
    let machine = world.first();
    assert_eq!(machine.hostname.to_string(), hostname);
    let other = world.other_hub.as_ref().expect("another hub");
    let held = other.inbox.reports(machine.agent_id).await.unwrap();
    assert!(held.is_empty(), "{held:?}");
}

#[when("the agent leaves its hub")]
#[when("the agent leaves the other hub")]
async fn leaves(agent: &mut Agent) {
    let first = agent.pairing.first().clone();
    let left = first.pairing().leave().await;
    agent.pairing.left = Some(left);
}

#[given("the agent left its hub")]
async fn left(agent: &mut Agent) {
    leaves(agent).await;
    agent.pairing.hold();
}

/// What `unpair` did before #2078: it dropped the leases and pauses and
/// forgot the pin, and kept the outbox.
#[given("the agent left its hub on an earlier release, which kept the reports it hadn't sent")]
async fn left_keeping_reports(agent: &mut Agent) {
    let first = agent.pairing.first().clone();
    first.leases.save(&HeldLeases::default()).await.unwrap();
    first
        .leases
        .save_pauses(&HeldLeases::default())
        .await
        .unwrap();
    first.identity.forget_pin().await.unwrap();
    assert_eq!(first_side(agent).waiting().await, 2);
}

#[then("the agent holds no lease and no epoch floor")]
async fn holds_nothing(agent: &mut Agent) {
    let world = &agent.pairing;
    world.hold();
    let held = world.first().leases.load().await.unwrap();
    assert_eq!(held.leases().count(), 0, "{held:?}");
    assert_eq!(held.floors().count(), 0, "{held:?}");
}

#[then("the agent maintains nothing until 7 days and an hour from now")]
async fn maintains_nothing(agent: &mut Agent) {
    let world = &agent.pairing;
    let until = world.hold_from_now();
    assert_eq!(world.hold().until, until);
    let (leases, _) = world.first_leases();
    for repository in [Some(repository()), None] {
        assert_eq!(
            leases.permits(repository.as_ref()).await,
            Err(NoLease::HeldAfterLeaving { until })
        );
    }
}

#[given(
    regex = r#"^an agent paired under the hostname "([^"]+)" that asks to maintain "([^"]+)"$"#
)]
pub(super) async fn paired_asking(agent: &mut Agent, hostname: String, alias: String) {
    super::common::paired_under(agent, hostname, String::new()).await;
    assert_eq!(
        agent.pairing.standing(&alias).await,
        MaintenanceStanding::Paused {
            reason: PauseReason::AwaitingGrant,
            since: None
        },
        "a paired machine with no grant yet awaits one"
    );
}

#[given(expr = "the hub refused the agent's claim of {string}, naming {string}")]
async fn claim_refused(agent: &mut Agent, alias: String, holder: String) {
    let held_by = Some(Hostname::parse(&holder).unwrap());
    let judged = HeldLeases::default().with_verdicts([(
        repository(),
        KeptVerdict {
            verdict: Verdict::Refused {
                held_by: held_by.clone(),
            },
            told: false,
            refused_at: None,
        },
    )]);
    agent.pairing.first().leases.save(&judged).await.unwrap();
    assert!(
        matches!(
            agent.pairing.standing(&alias).await,
            MaintenanceStanding::Paused { reason: PauseReason::Refused { held_by: named, .. }, .. }
                if named == held_by
        ),
        "the claim is refused before the agent leaves"
    );
}

#[then(
    regex = r#"^the agent's maintenance of "([^"]+)" is held after leaving(, until 7 days and an hour from now)?$"#
)]
async fn held_after_leaving(agent: &mut Agent, alias: String, from_now: String) {
    let world = &agent.pairing;
    let hold = world.hold();
    if !from_now.is_empty() {
        assert_eq!(hold.until, world.hold_from_now());
    }
    assert_eq!(
        world.standing(&alias).await,
        MaintenanceStanding::Paused {
            reason: PauseReason::HeldAfterLeaving { until: hold.until },
            since: Some(hold.left_at)
        }
    );
}

#[then(
    regex = r#"^a prune of "([^"]+)" is refused as held after leaving(, saying when the hold ends)?$"#
)]
async fn prune_refused(agent: &mut Agent, alias: String, saying: String) {
    let world = &agent.pairing;
    let until = world.hold().until;
    let (leases, _) = world.first_leases();
    assert_eq!(
        leases.permits(Some(&repository())).await,
        Err(NoLease::HeldAfterLeaving { until })
    );
    if !saying.is_empty() {
        let (code, args) = app::announce::turn_refused(&TurnRefusal::HeldAfterLeaving {
            alias: RepositoryAlias::parse(&alias).unwrap(),
            until,
        });
        assert_eq!(code, api::ErrorCode::MaintenanceHeldAfterLeaving);
        assert!(
            args.contains(&(
                "until",
                api::MsgArg::Timestamp {
                    utc_ms: until.as_millisecond(),
                    zone: None
                }
            )),
            "{args:?}"
        );
    }
}

#[given(expr = "an agent that left its hub and asks to maintain {string}")]
pub(super) async fn left_asking(agent: &mut Agent, alias: String) {
    paired_asking(agent, "laptop".to_owned(), alias).await;
    left(agent).await;
}

#[given("7 days and an hour pass")]
#[when("7 days and an hour pass")]
fn hold_passes(agent: &mut Agent) {
    agent.pairing.first().clock.advance(HOLD_AFTER_LEAVING);
}

#[then(expr = "the agent maintains {string} on its own")]
async fn maintains_alone(agent: &mut Agent, alias: String) {
    let world = &agent.pairing;
    let (leases, _) = world.first_leases();
    assert_eq!(leases.permits(Some(&repository())).await, Ok(None));
    assert!(!leases.prune_held(Some(&repository())).await);
    assert_eq!(
        world.standing(&alias).await,
        MaintenanceStanding::NotOurs { left_out: false },
        "a machine that stands alone says nothing of where it stands"
    );
}

#[given("the agent paired with another hub, which approved it")]
async fn paired_with_other(agent: &mut Agent) {
    pairs_with_another_hub_approved(agent).await;
}

#[when(expr = "the other hub grants the agent a lease on {string}")]
pub(super) async fn other_grants(agent: &mut Agent, _alias: String) {
    let world = &agent.pairing;
    assert!(world.other_hub.is_some(), "another hub");
    let ends_at = world
        .first()
        .clock
        .now()
        .checked_add(SignedDuration::from_hours(7 * 24))
        .unwrap();
    let granted = HeldLeases::from_parts(
        [(
            repository(),
            HeldLease {
                epoch: LeaseEpoch::FIRST,
                ends_at,
            },
        )],
        [],
        [],
    );
    world.first().leases.save(&granted).await.unwrap();
    let (leases, _) = world.first_leases();
    assert_eq!(
        leases.held().await.unwrap(),
        [(repository(), LeaseEpoch::FIRST)],
        "the agent takes the grant"
    );
}

#[given("an agent that left its hub 3 days ago and paired with another hub")]
async fn left_days_ago(agent: &mut Agent) {
    left_asking(agent, "photos".to_owned()).await;
    agent
        .pairing
        .first()
        .clock
        .advance(SignedDuration::from_hours(3 * 24));
    pairs_with_another_hub_approved(agent).await;
}

#[then("the agent pins the other hub's key")]
async fn pins_other(agent: &mut Agent) {
    let world = &agent.pairing;
    assert!(matches!(world.outcome, Some(Ok(_))), "{:?}", world.outcome);
    let other = world.other_hub.as_ref().expect("another hub");
    let pin = world.first().identity.pin().await.unwrap().expect("a pin");
    assert_eq!(pin.hub_key, *other.keys.key());
}
