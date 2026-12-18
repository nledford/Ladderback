//! Steps for `features/fleet/reports_in_pages.feature`: one machine paired
//! with its hub reports its repositories through its own sync, in pages to
//! a hub that reads them, and takes the hub's grants once every page is in
//! (§7.2, §7.3; #2213). The loopback connector drops the link between a
//! report's pages, loses the hub's grant pages, or stands for a hub before
//! pages; nothing here hands the hub or the machine a report or a grant.

use std::collections::BTreeMap;
use std::sync::Arc;

use api::sync::{AgentFrame, ReposPayload};
use app::fakes::{
    FakeClock, InMemoryConfigStore, InMemoryDriveFlush, InMemoryLeaseCache, InMemoryOperationStore,
    InMemoryOutbox, LoopbackHubConnector,
};
use app::leases::MaintenanceLeases;
use app::others_snapshots::OthersSnapshots;
use app::ports::{AgentRegistry as _, Clock as _, ConfigStore as _, OwnershipRegistry as _};
use app::sync::SyncWithHub;
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use cucumber::{given, then, when};
use domain::fleet::OutboxEpoch;
use domain::maintenance::{MaintenanceStanding, PauseReason};
use domain::planning::{
    AgentConfig, AgentSettings, GroupBy, Hooks, Maintenance, RepositoryConfig, RepositorySettings,
};
use domain::secrets::{SecretRef, SecretValue};
use domain::{RepositoryAlias, RepositoryId, Timestamp, Uuid};

use super::{Agent, Machine};

/// The machine's sync, the connector it reaches its hub through, and what
/// it keeps.
#[derive(Default)]
pub(super) struct PagesWorld {
    syncing: Option<Syncing>,
}

struct Syncing {
    connector: Arc<LoopbackHubConnector>,
    sync: SyncWithHub,
    leases: Arc<MaintenanceLeases>,
    configs: Arc<InMemoryConfigStore>,
    others: Arc<OthersSnapshots>,
    clock: Arc<FakeClock>,
    agent_id: domain::AgentId,
    /// The repositories the machine asks to maintain itself, by ID.
    own: Vec<RepositoryId>,
}

fn syncing(agent: &Agent) -> &Syncing {
    agent
        .pairing
        .paged
        .syncing
        .as_ref()
        .expect("a machine paired with its hub")
}

/// The `n`th repository the machine asks to maintain, counted from 0, by
/// ID; each sorts after the one it gives to the hub.
fn own(n: usize) -> RepositoryId {
    RepositoryId::parse(&format!("{:064x}", n + 0x100)).expect("a repository ID")
}

fn given_to_the_hub() -> RepositoryId {
    RepositoryId::parse(&format!("{:064x}", 1)).expect("a repository ID")
}

fn entry(id: &RepositoryId, n: usize, maintenance: Maintenance) -> RepositoryConfig {
    RepositoryConfig {
        locations: Default::default(),
        id: Some(id.clone()),
        settings: RepositorySettings {
            repository: format!("/srv/{n}"),
            repo_hot: None,
            password: SecretRef::Inline(SecretValue::new("demo-password")),
            options: BTreeMap::new(),
            options_hot: BTreeMap::new(),
            options_cold: BTreeMap::new(),
        },
        maintenance,
        group_by: GroupBy::default(),
        hooks: Hooks::default(),
        schedules: Default::default(),
    }
}

#[given("a machine paired with a hub that approved it")]
async fn paired(agent: &mut Agent) {
    let world = &mut agent.pairing;
    let machine = Machine::new(1, "laptop");
    world.new_token().await;
    world.pair_and_keep(&machine).await;
    assert!(matches!(world.outcome, Some(Ok(_))), "{:?}", world.outcome);
    let hub = world.hub();
    let waiting = hub.registry.agent(machine.agent_id).await.unwrap().unwrap();
    hub.registry
        .approve(machine.agent_id, waiting.key, hub.clock.now())
        .await
        .unwrap()
        .unwrap();
    let clock = Arc::new(FakeClock::new(
        Timestamp::from_second(1_800_000_000).unwrap(),
    ));
    let leases = Arc::new(MaintenanceLeases::new(
        machine.identity.clone(),
        Arc::new(InMemoryLeaseCache::default()),
        clock.clone(),
    ));
    let configs = Arc::new(InMemoryConfigStore::new());
    let others = Arc::new(OthersSnapshots::default());
    let connector = world.connector_to(world.hub());
    let sync = SyncWithHub::new(
        machine.connecting(connector.clone()),
        Arc::new(InMemoryOutbox::new(OutboxEpoch::from_uuid(
            Uuid::from_u128(0xf3),
        ))),
        clock.clone(),
        machine.agent_id,
        machine.hostname.clone(),
        machine.zone.clone(),
    )
    .with_leases(
        configs.clone(),
        leases.clone(),
        Arc::new(InMemoryOperationStore::default()),
        others.clone(),
        Arc::new(InMemoryDriveFlush::default()),
    );
    world.paged.syncing = Some(Syncing {
        connector,
        sync,
        leases,
        configs,
        others,
        clock,
        agent_id: machine.agent_id,
        own: Vec::new(),
    });
}

/// The machine asks to maintain `local` repositories itself and gives
/// `hub` others, of lower IDs, to the hub; its listings found no other
/// machine's snapshots on any.
async fn asks_to_maintain(agent: &mut Agent, local: usize, hub: usize) {
    let syncing = agent
        .pairing
        .paged
        .syncing
        .as_mut()
        .expect("a machine paired with its hub");
    syncing.own = (0..local).map(own).collect();
    let entries: BTreeMap<RepositoryAlias, RepositoryConfig> = (0..hub)
        .map(|_| ("hub-0".to_owned(), given_to_the_hub(), Maintenance::Hub))
        .chain(
            syncing
                .own
                .iter()
                .enumerate()
                .map(|(n, id)| (format!("own-{n}"), id.clone(), Maintenance::Local)),
        )
        .enumerate()
        .map(|(n, (name, id, maintenance))| {
            (
                RepositoryAlias::parse(&name).unwrap(),
                entry(&id, n, maintenance),
            )
        })
        .collect();
    let config =
        AgentConfig::new(AgentSettings::default(), Hooks::default(), entries, vec![]).unwrap();
    syncing.configs.save(&config).await.unwrap();
    let now = syncing.clock.now();
    for id in syncing.own.iter().chain(&[given_to_the_hub()]) {
        syncing
            .others
            .listed(id.clone(), syncing.agent_id, now, &[]);
    }
}

#[given(expr = "the machine asks to maintain {int} repositories")]
async fn maintains(agent: &mut Agent, local: usize) {
    asks_to_maintain(agent, local, 0).await;
}

#[given(
    expr = "the machine asks to maintain {int} repositories and gives {int} other, of a lower ID, to the hub"
)]
async fn maintains_and_gives(agent: &mut Agent, local: usize, hub: usize) {
    asks_to_maintain(agent, local, hub).await;
}

#[given("the machine's connection ends once the hub has the first page of its report")]
async fn ends_after_first_page(agent: &mut Agent) {
    syncing(agent).connector.end_after_report_page(1);
}

#[given("the hub's second page of grants is lost with the connection")]
async fn second_grant_page_lost(agent: &mut Agent) {
    syncing(agent).connector.lose_grant_pages_from(2);
}

#[given("the hub runs a build before pages")]
async fn before_pages(agent: &mut Agent) {
    syncing(agent).connector.before_pages();
}

#[when("the machine's sync reports its repositories")]
async fn reports(agent: &mut Agent) {
    // A sync whose link drops fails; what it changed is what the steps
    // after read.
    let _synced = syncing(agent).sync.sync_once().await;
}

/// The pages of the report the machine sent, in order.
fn report_pages(agent: &Agent) -> Vec<ReposPayload> {
    syncing(agent)
        .connector
        .sent()
        .iter()
        .filter_map(|text| match AgentFrame::from_text(text) {
            Ok(AgentFrame::Signed { kind, payload, .. }) if kind == "ReposSnapshot" => {
                let bytes = URL_SAFE_NO_PAD.decode(payload).expect("base64");
                Some(ReposPayload::from_bytes(&bytes).expect("a report"))
            }
            _ => None,
        })
        .collect()
}

#[then(regex = r"^its report went in (\d+) pages?$")]
async fn went_in(agent: &mut Agent, count: usize) {
    let pages = report_pages(agent);
    assert_eq!(pages.len(), count);
    for (n, page) in pages.iter().enumerate() {
        assert_eq!(
            (page.page, page.pages),
            (Some(n as u64 + 1), Some(count as u64))
        );
    }
}

#[then(regex = r"^the hub had (\d+) pages? of its report$")]
async fn hub_had(agent: &mut Agent, count: usize) {
    assert_eq!(report_pages(agent).len(), count);
}

#[then(regex = r"^the machine got (\d+) pages? of the hub's grants$")]
async fn machine_got(agent: &mut Agent, count: usize) {
    assert_eq!(syncing(agent).connector.grant_pages_delivered(), count);
}

#[then("its report went in 1 page, naming no page")]
async fn went_unpaged(agent: &mut Agent) {
    let pages = report_pages(agent);
    let [page] = pages.as_slice() else {
        panic!("one page: {pages:?}");
    };
    assert_eq!((page.page, page.pages), (None, None));
}

async fn held(agent: &Agent) -> Vec<RepositoryId> {
    syncing(agent)
        .leases
        .held()
        .await
        .unwrap()
        .into_iter()
        .map(|(repository, _)| repository)
        .collect()
}

#[then(
    expr = "the machine holds a lease on each of the first {int} repositories it asks to maintain, by ID"
)]
async fn holds_first(agent: &mut Agent, count: usize) {
    assert_eq!(
        held(agent).await,
        syncing(agent)
            .own
            .get(..count)
            .expect("as many as it asks to maintain")
            .to_vec()
    );
}

#[then("the machine holds no lease")]
async fn holds_none(agent: &mut Agent) {
    assert_eq!(held(agent).await, []);
}

#[then("the hub holds no lease on any repository the machine asks to maintain")]
async fn hub_holds_none(agent: &mut Agent) {
    let hub = agent.pairing.hub();
    let registry = &hub
        .owners
        .as_ref()
        .expect("a hub that keeps owners")
        .registry;
    let now = hub.clock.now();
    for id in &syncing(agent).own {
        let ownership = registry.ownership(id).await.unwrap();
        assert_eq!(ownership.binding(now), None, "{id:?}");
    }
}

async fn standing(agent: &Agent, alias: &str) -> MaintenanceStanding {
    let syncing = syncing(agent);
    let config = syncing.configs.load().await.unwrap();
    syncing
        .leases
        .standings(&config, Some(true), &BTreeMap::new())
        .await
        .remove(&RepositoryAlias::parse(alias).unwrap())
        .expect("a standing for each repository the machine keeps")
}

#[then(
    regex = r"^the maintenance standing of the (\d+)(?:st|nd|rd|th) repository it asks to maintain, by ID, is left out of its report$"
)]
async fn left_out(agent: &mut Agent, nth: usize) {
    assert_eq!(
        standing(agent, &format!("own-{}", nth - 1)).await,
        MaintenanceStanding::Paused {
            reason: PauseReason::LeftOutOfReport,
            since: None
        }
    );
}

#[then(
    "the maintenance standing of the repository the machine gives the hub is not its own, and left out of its report"
)]
async fn given_left_out(agent: &mut Agent) {
    assert_eq!(
        standing(agent, "hub-0").await,
        MaintenanceStanding::NotOurs { left_out: true }
    );
}

/// The hub decided the report and counts a lease the machine never took,
/// as when a whole answer is lost: safe, as the machine maintains nothing
/// under it (I1; decision 194 keeps the lease until it runs out).
#[then(
    "the hub holds a lease on each repository the machine asks to maintain, which the machine never took"
)]
async fn hub_holds_each(agent: &mut Agent) {
    let hub = agent.pairing.hub();
    let registry = &hub
        .owners
        .as_ref()
        .expect("a hub that keeps owners")
        .registry;
    let now = hub.clock.now();
    for id in &syncing(agent).own {
        let ownership = registry.ownership(id).await.unwrap();
        assert!(ownership.binding(now).is_some(), "{id:?}");
    }
}
