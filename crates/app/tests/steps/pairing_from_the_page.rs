//! Steps for `features/fleet/pairing_from_the_machines_page.feature`: a
//! machine pairing from its own page through [`PairFromPage`], with the
//! hub in process on fakes (§16, decisions 121 and 193).

use std::net::{IpAddr, Ipv4Addr};
use std::sync::Arc;

use api::{ErrorCode, MachinePairedDto, MsgArg, PairingSummaryDto, PairingTokenReadDto};
use app::fakes::{InMemoryConfigStore, InMemoryIdentity, LoopbackHubConnector};
use app::pairing::{
    PageAsk, PageRefused, PairFromPage, PairWithHub, PairingAs, Unpaired, paired_shown,
};
use app::ports::{ConfigError, ConfigStore, Identity as _, RecordError};
use cucumber::{given, then, when};
use domain::access::step_up::StepUpConfirmation;
use domain::fleet::{AgentStatus, Fingerprint, MachineVersion, PairingToken};
use domain::planning::{
    AgentConfig, AgentSettings, GroupBy, Hooks, HubCommands, Maintenance, RepositoryConfig,
    RepositorySettings,
};
use domain::secrets::SecretRef;
use domain::{RepositoryAlias, RepositoryId};

use super::{Agent, Hub, Machine, PairingWorld};

/// The machine whose page pairs, and what its page last came to.
#[derive(Default)]
pub struct PageWorld {
    pub(super) machine: Option<Machine>,
    connector: Option<Arc<LoopbackHubConnector>>,
    read: Option<Result<PairingTokenReadDto, Unpaired>>,
    paired: Option<Result<MachinePairedDto, PageRefused>>,
    /// The machine's configuration, from which its pairing review says what
    /// pairing changes on it (#2219).
    config: Arc<InMemoryConfigStore>,
    /// A configuration store that can't be read, as a broken `config.toml`.
    broken_config: bool,
    /// The machine's key files, where the pin holds its consent (#2221).
    identity: Arc<InMemoryIdentity>,
    /// The hub whose token the page read last, when it isn't the world's.
    other: Option<Hub>,
}

/// A configuration store that can't be read, as a broken `config.toml`.
struct UnreadableConfig;

#[async_trait::async_trait]
impl ConfigStore for UnreadableConfig {
    async fn load(&self) -> Result<AgentConfig, ConfigError> {
        Err(ConfigError::SchemaMissing {
            file: "config.toml".to_owned(),
        })
    }

    async fn save(&self, _: &AgentConfig) -> Result<(), ConfigError> {
        self.load().await.map(|_| ())
    }

    async fn record_id(
        &self,
        _: &domain::RepositoryAlias,
        _: &RepositoryConfig,
        _: &RepositoryId,
    ) -> Result<(), RecordError> {
        Err(RecordError::Store(self.load().await.unwrap_err()))
    }
}

impl PairingWorld {
    /// The machine's page's pairing, with sign-in off, through a
    /// connector to the world's hub.
    pub(super) fn page(&mut self) -> PairFromPage {
        let machine = self
            .page
            .machine
            .get_or_insert_with(|| Machine::new(1, "laptop"))
            .clone();
        let machine = Machine {
            identity: Arc::clone(&self.page.identity),
            ..machine
        };
        let hub = Arc::clone(&self.hub().pairing);
        let connector = Arc::clone(
            self.page
                .connector
                .get_or_insert_with(|| Arc::new(LoopbackHubConnector::to(hub))),
        );
        let agent_id = machine.agent_id;
        let hostname = machine.hostname.as_str().to_owned();
        PairFromPage::new(
            PairWithHub::new(machine.pairing(), connector)
                .with_version(MachineVersion::parse(&machine.version).ok()),
            PairingAs {
                agent_id: Box::new(move || Ok(agent_id)),
                hostname: Box::new(move || app::pairing::own_name(None, || hostname.clone())),
                zone: None,
                config: Some(if self.page.broken_config {
                    Arc::new(UnreadableConfig) as Arc<dyn ConfigStore>
                } else {
                    Arc::clone(&self.page.config) as Arc<dyn ConfigStore>
                }),
            },
            Arc::new(|| {}),
        )
    }

    async fn pair_from_page(&mut self, beyond_loopback: bool, confirmation: Option<String>) {
        self.pair_from_page_with_commands(beyond_loopback, confirmation, true)
            .await;
    }

    async fn pair_from_page_with_commands(
        &mut self,
        beyond_loopback: bool,
        confirmation: Option<String>,
        consent: bool,
    ) {
        let token = self.token.clone().expect("a token");
        let confirmation = confirmation.unwrap_or_else(|| hub_fingerprint(&token));
        let ask = PageAsk {
            token,
            peer: if beyond_loopback {
                IpAddr::V4(Ipv4Addr::new(192, 0, 2, 10))
            } else {
                IpAddr::V4(Ipv4Addr::LOCALHOST)
            },
            beyond_loopback,
            confirmation: StepUpConfirmation::parse(confirmation).ok(),
            consent,
        };
        let page = self.page();
        self.page.paired = Some(page.pair(ask).await.map(|paired| paired_shown(&paired)));
    }
}

fn hub_fingerprint(token: &PairingToken) -> String {
    Fingerprint::of_key(token.hub_key()).to_string()
}

#[given(expr = "the machine's config asks to maintain {string} itself and leaves {string} out")]
async fn machine_config_summary(agent: &mut Agent, photos: String, spare: String) {
    let alias = |name: &str| RepositoryAlias::parse(name).expect("a repository alias");
    let entry = |name: &str, id: Option<RepositoryId>, maintenance| RepositoryConfig {
        locations: Default::default(),
        id,
        settings: RepositorySettings {
            repository: format!("/srv/{name}"),
            repo_hot: None,
            password: SecretRef::Env("DEMO_PASSWORD".to_owned()),
            options: Default::default(),
            options_hot: Default::default(),
            options_cold: Default::default(),
        },
        maintenance,
        group_by: GroupBy::default(),
        hooks: Hooks::default(),
        schedules: Default::default(),
    };
    let id = RepositoryId::parse(&"01".repeat(32)).expect("a repository ID");
    let repositories = [
        (alias(&photos), entry(&photos, Some(id), Maintenance::Local)),
        (alias(&spare), entry(&spare, None, Maintenance::Hub)),
    ]
    .into_iter()
    .collect();
    let config = AgentConfig::new(
        AgentSettings::default(),
        Hooks::default(),
        repositories,
        vec![],
    )
    .expect("a config");
    agent
        .pairing
        .page
        .config
        .save(&config)
        .await
        .expect("the config saves");
}

#[when("the person pastes the token on the machine's page")]
async fn pastes(agent: &mut Agent) {
    let world = &mut agent.pairing;
    let token = world.token.clone().expect("a token");
    let page = world.page();
    world.page.read = Some(page.read(&token).await);
}

#[when("the person pastes the token on the machine's page and confirms the hub's key fingerprint")]
async fn pastes_and_confirms(agent: &mut Agent) {
    agent.pairing.pair_from_page(false, None).await;
}

#[given("the machine's config offers no consent to hub commands by default")]
async fn config_refuses_commands(agent: &mut Agent) {
    let config = AgentConfig::new(
        AgentSettings {
            hub_commands: HubCommands::Off,
            ..Default::default()
        },
        Hooks::default(),
        Default::default(),
        vec![],
    )
    .expect("a config");
    agent
        .pairing
        .page
        .config
        .save(&config)
        .await
        .expect("the config saves");
}

#[given("the machine's config can't be read")]
fn config_unreadable(agent: &mut Agent) {
    agent.pairing.page.broken_config = true;
}

#[when(
    expr = "the person pastes the token on the machine's page and answers {string} to whether the hub may run commands"
)]
async fn pastes_and_answers_commands(agent: &mut Agent, answer: String) {
    let consent = match answer.as_str() {
        "yes" => true,
        "no" => false,
        other => panic!("an answer to consent: {other:?}"),
    };
    agent
        .pairing
        .pair_from_page_with_commands(false, None, consent)
        .await;
}

#[when(
    expr = "the person pastes another token from the same hub on the machine's page and answers {string} to whether the hub may run commands"
)]
async fn pastes_again_and_answers_commands(agent: &mut Agent, answer: String) {
    let consent = match answer.as_str() {
        "yes" => true,
        "no" => false,
        other => panic!("an answer to consent: {other:?}"),
    };
    let world = &mut agent.pairing;
    world.token = Some(world.hub().token().await);
    world
        .pair_from_page_with_commands(false, None, consent)
        .await;
}

#[then("the page offers consent to the hub's commands by default")]
fn offers_consent(agent: &mut Agent) {
    let read = agent
        .pairing
        .page
        .read
        .as_ref()
        .expect("a read")
        .as_ref()
        .expect("the hub shown");
    assert!(read.consent_default);
}

#[then("the page offers no consent to the hub's commands by default")]
fn offers_no_consent(agent: &mut Agent) {
    let read = agent
        .pairing
        .page
        .read
        .as_ref()
        .expect("a read")
        .as_ref()
        .expect("the hub shown");
    assert!(!read.consent_default);
}

#[then("the machine's hub-pin holds consent to its hub's commands")]
async fn pin_holds_consent(agent: &mut Agent) {
    let pin = agent
        .pairing
        .page
        .identity
        .pin()
        .await
        .expect("the pin reads")
        .expect("a pin");
    assert!(pin.consents_to_commands(), "no consent in the pin");
}

#[then("the machine's hub-pin holds no consent to its hub's commands")]
async fn pin_holds_no_consent(agent: &mut Agent) {
    let pin = agent
        .pairing
        .page
        .identity
        .pin()
        .await
        .expect("the pin reads")
        .expect("a pin");
    assert!(!pin.consents_to_commands(), "consent in the pin");
}

#[when("the person pastes the token on the machine's page and confirms another fingerprint")]
async fn confirms_another(agent: &mut Agent) {
    agent
        .pairing
        .pair_from_page(false, Some("AAAA-BBBB-CCCC-DDDD-EEEE".to_owned()))
        .await;
}

#[when(
    "the person pastes the token on the machine's page from another computer and confirms the hub's key fingerprint"
)]
async fn from_another_computer(agent: &mut Agent) {
    agent.pairing.pair_from_page(true, None).await;
}

#[when(
    expr = "the person, on a machine running Ladderback {string}, pairs from its page with a hub that can't read its pairing"
)]
async fn pairs_from_page_with_hub_that_cant_read(agent: &mut Agent, version: String) {
    let world = &mut agent.pairing;
    world.page.machine = Some(Machine {
        version,
        ..Machine::new(1, "laptop")
    });
    let connector = Arc::new(LoopbackHubConnector::to(Arc::clone(&world.hub().pairing)));
    // The agent's second frame is its pairing.
    connector.misread_from(2);
    world.page.connector = Some(connector);
    world.pair_from_page(false, None).await;
}

#[then(
    expr = "the page says to upgrade this machine to the hub's {string}, naming its own {string}"
)]
fn page_says_upgrade_machine(agent: &mut Agent, hub: String, machine: String) {
    let Some(Err(PageRefused::Unpaired(Unpaired::Refused(refusal)))) = &agent.pairing.page.paired
    else {
        panic!("refused: {:?}", agent.pairing.page.paired);
    };
    super::refused_for_its_build::assert_upgrade(refusal, "machine", Some(&hub), &machine);
}

#[given("the machine of the page paired with the hub")]
async fn page_paired(agent: &mut Agent) {
    let world = &mut agent.pairing;
    world.pair_from_page(false, None).await;
    assert!(
        matches!(world.page.paired, Some(Ok(_))),
        "{:?}",
        world.page.paired
    );
}

#[when("the person pastes another hub's token on the machine's page")]
async fn pastes_another(agent: &mut Agent) {
    let world = &mut agent.pairing;
    let other = Hub::new(500).await;
    let token = other.token().await;
    let page = world.page();
    world.page.read = Some(page.read(&token).await);
    world.page.other = Some(other);
    world.page.paired = None;
    world.token = Some(token);
}

#[then(
    expr = "the page says what pairing changes on this machine: pauses {string} and leaves {string} out"
)]
fn says_summary(agent: &mut Agent, photos: String, spare: String) {
    let shown = agent
        .pairing
        .page
        .read
        .clone()
        .expect("a read")
        .expect("the hub shown");
    // The summary the daemon read carries the config's commands answer,
    // which the page's review leaves to its checkbox (#2221).
    assert_eq!(
        shown.hub.summary,
        Some(PairingSummaryDto {
            pausing: vec![photos],
            pausing_more: 0,
            hub_commands: true,
            left_out: vec![spare],
            left_out_more: 0,
            consent: false,
        })
    );
}

#[then("the page shows the hub's address and the fingerprint of its key")]
fn shows_the_hub(agent: &mut Agent) {
    let world = &agent.pairing;
    let token = world.token.as_ref().expect("a token");
    let shown = world
        .page
        .read
        .clone()
        .expect("a read")
        .expect("the hub shown");
    assert_eq!(shown.hub.address, token.address().as_str());
    assert_eq!(shown.hub.fingerprint, hub_fingerprint(token));
}

#[then("the machine's page sent nothing to the hub")]
fn sent_nothing(agent: &mut Agent) {
    let world = &agent.pairing;
    if let Some(connector) = &world.page.connector {
        assert!(connector.routes().is_empty(), "{:?}", connector.routes());
    }
}

#[then("the page says the machine waits for approval, with the machine's key fingerprint")]
async fn waits(agent: &mut Agent) {
    let world = &agent.pairing;
    let paired = world
        .page
        .paired
        .clone()
        .expect("a pairing")
        .expect("paired");
    assert!(!paired.approved);
    let agents = world.agents().await;
    let [listed] = agents.as_slice() else {
        panic!("one machine: {agents:?}");
    };
    assert_eq!(
        paired.fingerprint,
        Fingerprint::of_key(&listed.key).to_string()
    );
}

#[then("the hub lists the machine of the page as waiting for approval")]
async fn listed_waiting(agent: &mut Agent) {
    let world = &agent.pairing;
    let machine = world.page.machine.as_ref().expect("the machine");
    let agents = world.agents().await;
    let [listed] = agents.as_slice() else {
        panic!("one machine: {agents:?}");
    };
    assert_eq!(listed.agent_id, machine.agent_id);
    assert_eq!(listed.hostname, machine.hostname);
    assert!(matches!(listed.status, AgentStatus::Pending { .. }));
}

#[then("the page refuses because the step-up failed")]
fn step_up_failed(agent: &mut Agent) {
    assert_eq!(
        agent.pairing.page.paired,
        Some(Err(PageRefused::StepUpFailed))
    );
}

#[then("the page refuses because pairing from beyond loopback needs sign-in")]
fn needs_sign_in(agent: &mut Agent) {
    assert_eq!(
        agent.pairing.page.paired,
        Some(Err(PageRefused::NeedsSignIn))
    );
}

#[then(
    "the page refuses the token, naming the key of the hub it is paired with and the key of the token's hub"
)]
fn names_both(agent: &mut Agent) {
    let world = &agent.pairing;
    let pinned = Fingerprint::of_key(world.hub().keys.key()).to_string();
    let token = hub_fingerprint(world.token.as_ref().expect("a token"));
    let Some(Err(Unpaired::Refused(refusal))) = world.page.read.clone() else {
        panic!("refused: {:?}", world.page.read);
    };
    assert_eq!(refusal.code, ErrorCode::PinnedToAnotherHub);
    assert_eq!(
        refusal.args,
        vec![
            ("pinned", MsgArg::Text(pinned)),
            ("token", MsgArg::Text(token))
        ]
    );
}
