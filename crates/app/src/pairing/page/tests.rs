use std::net::{IpAddr, Ipv4Addr};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use api::{ErrorCode, PairedHubDto, PairingSummaryDto, PairingTokenReadDto, TokenCertificateDto};
use domain::access::step_up::StepUpConfirmation;
use domain::fleet::{AgentStatus, Fingerprint, HubAddress, PairingToken, TokenTls};
use domain::planning::{
    AgentConfig, AgentSettings, GroupBy, Hooks, HubCommands, Maintenance, RepositoryConfig,
    RepositorySettings,
};
use domain::secrets::SecretRef;
use domain::{AgentId, RepositoryAlias, RepositoryId, Timestamp, Uuid};

use super::*;
use crate::fakes::{
    FakeClock, FakeSigning, InMemoryAdminPassword, InMemoryAgentRegistry, InMemoryApiTokenStore,
    InMemoryConfigStore, InMemoryIdentity, InMemoryLeaseCache, InMemorySessionStore,
    LoopbackHubConnector, SeededRandom,
};
use crate::pairing::{AgentPairing, HubPairing, Refusal};
use crate::ports::{AgentRegistry, ConfigStore, HubConnector, HubLink, Identity, LinkError};

const PASSWORD: &str = "demo-admin-pass";

/// A hub in this process, a machine's key files, the connector between
/// them, and the machine's page's pairing.
struct World {
    hub: Arc<HubPairing>,
    registry: Arc<InMemoryAgentRegistry>,
    identity: Arc<InMemoryIdentity>,
    connector: Arc<LoopbackHubConnector>,
    /// How many times the page told the reports it paired.
    paired: Arc<AtomicUsize>,
}

fn clock() -> Arc<FakeClock> {
    Arc::new(FakeClock::new(
        Timestamp::from_second(1_800_000_000).unwrap(),
    ))
}

fn hub_pairing(seed: u64) -> (Arc<HubPairing>, Arc<InMemoryAgentRegistry>) {
    let registry = Arc::new(InMemoryAgentRegistry::new());
    let hub = HubPairing::new(
        registry.clone(),
        Arc::new(InMemoryIdentity::default()),
        Arc::new(FakeSigning),
        Arc::new(SeededRandom::new(seed)),
        clock(),
        "0.0.0-test".to_owned(),
    );
    (Arc::new(hub), registry)
}

fn world() -> World {
    let (hub, registry) = hub_pairing(1);
    World {
        connector: Arc::new(LoopbackHubConnector::to(hub.clone())),
        hub,
        registry,
        identity: Arc::new(InMemoryIdentity::default()),
        paired: Arc::default(),
    }
}

fn agent_id() -> AgentId {
    AgentId::from_uuid(Uuid::from_u128(1))
}

/// The machine named "laptop", with a machine ID.
fn laptop() -> PairingAs {
    named("laptop", Ok(agent_id()))
}

fn named(hostname: &'static str, agent_id: Result<AgentId, String>) -> PairingAs {
    PairingAs {
        agent_id: Box::new(move || agent_id.clone()),
        hostname: Box::new(move || crate::pairing::own_name(None, || hostname.to_owned())),
        zone: None,
        config: None,
    }
}

impl World {
    /// The machine's page's pairing, as `machine`, with sign-in off.
    fn page_as(&self, machine: PairingAs) -> PairFromPage {
        let agent = AgentPairing::new(
            self.identity.clone(),
            Arc::new(FakeSigning),
            Arc::new(SeededRandom::new(9_000)),
            Arc::new(InMemoryLeaseCache::default()),
            Arc::new(crate::fakes::InMemoryOutbox::new(
                domain::fleet::OutboxEpoch::from_uuid(domain::Uuid::nil()),
            )),
            clock(),
            Arc::new(crate::fakes::InMemoryDriveFlush::default()),
        );
        let paired = self.paired.clone();
        PairFromPage::new(
            PairWithHub::new(agent, self.connector.clone()),
            machine,
            Arc::new(move || {
                paired.fetch_add(1, Ordering::SeqCst);
            }),
        )
    }

    fn page(&self) -> PairFromPage {
        self.page_as(laptop())
    }

    /// The same, with sign-in on.
    fn signed_in_page(&self) -> PairFromPage {
        self.page().with_access(Arc::new(Access::new(
            Arc::new(InMemoryAdminPassword::with(PASSWORD)),
            Arc::new(SeededRandom::new(7)),
            clock(),
            Arc::new(InMemoryApiTokenStore::new()),
            Arc::new(InMemorySessionStore::new()),
        )))
    }

    /// A CA-checked token for this world's hub at `address`.
    async fn token_at(&self, address: &str) -> PairingToken {
        token_of(&self.hub, address).await
    }

    async fn token(&self) -> PairingToken {
        self.token_at("https://hub.example:9443").await
    }

    fn sent_nothing(&self) -> bool {
        self.connector.routes().is_empty()
    }
}

async fn token_of(hub: &HubPairing, address: &str) -> PairingToken {
    let keys = hub.keys().await.unwrap();
    hub.make_token(
        &keys,
        HubAddress::parse(address).unwrap(),
        TokenTls::Ca,
        None,
    )
    .await
    .unwrap()
}

fn fingerprint_of(token: &PairingToken) -> String {
    Fingerprint::of_key(token.hub_key()).to_string()
}

/// An ask from the machine's own computer, confirmed by `confirmation`.
fn on_loopback(token: PairingToken, confirmation: &str) -> PageAsk {
    PageAsk {
        token,
        peer: IpAddr::V4(Ipv4Addr::LOCALHOST),
        beyond_loopback: false,
        confirmation: StepUpConfirmation::parse(confirmation.to_owned()).ok(),
        consent: true,
    }
}

/// A configuration store that can't be read, as a broken `config.toml`.
struct BrokenConfig;

#[async_trait::async_trait]
impl ConfigStore for BrokenConfig {
    async fn load(&self) -> Result<AgentConfig, crate::ports::ConfigError> {
        Err(crate::ports::ConfigError::SchemaMissing {
            file: "config.toml".to_owned(),
        })
    }

    async fn save(&self, _: &AgentConfig) -> Result<(), crate::ports::ConfigError> {
        self.load().await.map(|_| ())
    }

    async fn record_id(
        &self,
        _: &domain::RepositoryAlias,
        _: &RepositoryConfig,
        _: &RepositoryId,
    ) -> Result<(), crate::ports::RecordError> {
        Err(crate::ports::RecordError::Store(
            self.load().await.unwrap_err(),
        ))
    }
}

/// The page shows the hub a token names, as the machine would pin it,
/// before anything is sent: the token is read, not used.
#[tokio::test]
async fn a_token_read_shows_its_hub_and_sends_nothing() {
    let world = world();
    let token = world.token().await;
    let shown = world.page().read(&token).await;
    assert_eq!(
        shown,
        Ok(PairingTokenReadDto {
            hub: PairedHubDto {
                address: "https://hub.example:9443".to_owned(),
                fingerprint: fingerprint_of(&token),
                certificate: Some(TokenCertificateDto::Ca),
                summary: None,
            },
            consent_default: true,
        })
    );
    assert!(world.sent_nothing());
    assert_eq!(world.identity.pin().await.unwrap(), None);
}

/// The review says what pairing changes on this machine from its config:
/// repositories whose maintenance pauses, whether it takes hub commands,
/// and repositories the report leaves out (#2219).
#[tokio::test]
async fn a_token_read_says_what_pairing_changes_from_the_machines_config() {
    let world = world();
    let config_store = Arc::new(InMemoryConfigStore::new());
    let alias = |name: &str| RepositoryAlias::parse(name).unwrap();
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
    let repositories = [
        (
            alias("photos"),
            entry(
                "photos",
                Some(RepositoryId::parse(&"01".repeat(32)).unwrap()),
                Maintenance::Local,
            ),
        ),
        (alias("spare"), entry("spare", None, Maintenance::Hub)),
    ]
    .into_iter()
    .collect();
    let config = AgentConfig::new(
        AgentSettings::default(),
        Hooks::default(),
        repositories,
        vec![],
    )
    .unwrap();
    config_store.save(&config).await.unwrap();
    let mut machine = laptop();
    machine.config = Some(config_store);
    let token = world.token().await;
    let shown = world.page_as(machine).read(&token).await.unwrap();
    assert_eq!(
        shown.hub.summary,
        Some(PairingSummaryDto {
            pausing: vec!["photos".to_owned()],
            pausing_more: 0,
            hub_commands: true,
            left_out: vec!["spare".to_owned()],
            left_out_more: 0,
            consent: false,
        })
    );
    assert!(world.sent_nothing());
}

/// A plain address off this computer would show the token to the network:
/// the read says so, as `pair` does, and nothing is sent.
#[tokio::test]
async fn a_token_at_a_plain_address_off_this_computer_is_refused_when_read() {
    let world = world();
    let token = world.token_at("http://192.0.2.7:9898").await;
    assert_eq!(
        world.page().read(&token).await,
        Err(Unpaired::Refused(Refusal {
            code: ErrorCode::PlainAddress,
            args: Vec::new(),
            detail: None,
        }))
    );
    assert!(world.sent_nothing());
}

/// A machine paired with one hub reads another's token as `pair` refuses
/// it, naming both keys, before the person confirms anything.
#[tokio::test]
async fn a_token_for_another_hub_is_refused_when_read() {
    let world = world();
    let page = world.page();
    page.pair(on_loopback(
        world.token().await,
        &fingerprint_of(&world.token().await),
    ))
    .await
    .unwrap();
    let (other, _) = hub_pairing(2);
    let token = token_of(&other, "https://other.example:9443").await;
    let routes = world.connector.routes().len();
    let shown = page.read(&token).await;
    let Err(Unpaired::Refused(refusal)) = shown else {
        panic!("{shown:?}");
    };
    assert_eq!(refusal.code, ErrorCode::PinnedToAnotherHub);
    assert_eq!(world.connector.routes().len(), routes);
}

/// With sign-in off, on loopback, the token's hub key's fingerprint
/// confirms the pairing: the machine pins the hub, the hub holds it
/// waiting, and the machine's reports are told, to ask after it.
#[tokio::test]
async fn pairing_from_the_page_uses_the_configs_commands_default_for_consent() {
    for (commands, expected) in [(HubCommands::On, true), (HubCommands::Off, false)] {
        let world = world();
        let store = Arc::new(InMemoryConfigStore::new());
        let config = AgentConfig::new(
            AgentSettings {
                hub_commands: commands,
                ..Default::default()
            },
            Hooks::default(),
            Default::default(),
            vec![],
        )
        .unwrap();
        store.save(&config).await.unwrap();
        let mut machine = laptop();
        machine.config = Some(store);
        let token = world.token().await;
        let fingerprint = fingerprint_of(&token);
        world
            .page_as(machine)
            .pair(on_loopback(token, &fingerprint))
            .await
            .unwrap();
        assert_eq!(
            world
                .identity
                .pin()
                .await
                .unwrap()
                .unwrap()
                .consents_to_commands(),
            expected
        );
    }
}

/// The token read offers `allow-hub-commands` as the default answer, on
/// unless the config says false; an unreadable config offers no consent
/// (decision 259; #2221).
#[tokio::test]
async fn a_token_read_offers_the_configured_consent_default() {
    let world = world();
    let token = world.token().await;
    assert!(world.page().read(&token).await.unwrap().consent_default);

    for (commands, expected) in [(HubCommands::On, true), (HubCommands::Off, false)] {
        let store = Arc::new(InMemoryConfigStore::new());
        let config = AgentConfig::new(
            AgentSettings {
                hub_commands: commands,
                ..Default::default()
            },
            Hooks::default(),
            Default::default(),
            vec![],
        )
        .unwrap();
        store.save(&config).await.unwrap();
        let mut machine = laptop();
        machine.config = Some(store);
        assert_eq!(
            world
                .page_as(machine)
                .read(&token)
                .await
                .unwrap()
                .consent_default,
            expected,
            "{commands:?}"
        );
    }

    let mut machine = laptop();
    machine.config = Some(Arc::new(BrokenConfig));
    assert!(
        !world
            .page_as(machine)
            .read(&token)
            .await
            .unwrap()
            .consent_default
    );
}

/// The person's answer on the page, not the configured default, is written
/// to the pin as consent to this hub's commands (decision 259; #2221).
#[tokio::test]
async fn the_persons_answer_to_the_consent_question_writes_the_pin() {
    for (commands, consent) in [(HubCommands::On, false), (HubCommands::Off, true)] {
        let world = world();
        let store = Arc::new(InMemoryConfigStore::new());
        let config = AgentConfig::new(
            AgentSettings {
                hub_commands: commands,
                ..Default::default()
            },
            Hooks::default(),
            Default::default(),
            vec![],
        )
        .unwrap();
        store.save(&config).await.unwrap();
        let mut machine = laptop();
        machine.config = Some(store);
        let token = world.token().await;
        let fingerprint = fingerprint_of(&token);
        let mut ask = on_loopback(token, &fingerprint);
        ask.consent = consent;
        world.page_as(machine).pair(ask).await.unwrap();
        assert_eq!(
            world
                .identity
                .pin()
                .await
                .unwrap()
                .unwrap()
                .consents_to_commands(),
            consent,
            "config {commands:?}, answer {consent}"
        );
    }
}

/// Pairing again with a token from the same hub updates the consent to the
/// new answer (decision 259; #2221).
#[tokio::test]
async fn pairing_again_with_the_same_hub_updates_the_consent() {
    let world = world();
    let page = world.page();
    for consent in [true, false, true] {
        let token = world.token().await;
        let fingerprint = fingerprint_of(&token);
        let mut ask = on_loopback(token, &fingerprint);
        ask.consent = consent;
        page.pair(ask).await.unwrap();
        assert_eq!(
            world
                .identity
                .pin()
                .await
                .unwrap()
                .unwrap()
                .consents_to_commands(),
            consent,
            "answer {consent}"
        );
    }
}

#[tokio::test]
async fn with_sign_in_off_the_hub_keys_fingerprint_confirms_a_pairing() {
    let world = world();
    let token = world.token().await;
    let fingerprint = fingerprint_of(&token);
    let paired = world
        .page()
        .pair(on_loopback(token, &fingerprint))
        .await
        .unwrap();
    assert!(!paired.approved);
    assert_eq!(world.identity.pin().await.unwrap(), Some(paired.pin));
    let agents = world.registry.agents().await.unwrap();
    assert_eq!(agents.len(), 1);
    assert_eq!(agents[0].hostname.as_str(), "laptop");
    assert!(matches!(agents[0].status, AgentStatus::Pending { .. }));
    assert_eq!(world.paired.load(Ordering::SeqCst), 1);
}

/// A confirmation that isn't the token's hub key's fingerprint, or none,
/// pairs nothing and sends nothing.
#[tokio::test]
async fn a_wrong_confirmation_pairs_nothing() {
    let world = world();
    for typed in ["AAAA-BBBB-CCCC-DDDD-EEEE", ""] {
        let token = world.token().await;
        assert_eq!(
            world.page().pair(on_loopback(token, typed)).await,
            Err(PageRefused::StepUpFailed),
            "{typed:?}"
        );
    }
    assert!(world.sent_nothing());
    assert_eq!(world.identity.pin().await.unwrap(), None);
    assert_eq!(world.paired.load(Ordering::SeqCst), 0);
}

/// From beyond loopback with sign-in off, no confirmation helps: the
/// fingerprint is no password (decision 120).
#[tokio::test]
async fn beyond_loopback_with_sign_in_off_nothing_pairs() {
    let world = world();
    let token = world.token().await;
    let fingerprint = fingerprint_of(&token);
    let ask = PageAsk {
        beyond_loopback: true,
        ..on_loopback(token, &fingerprint)
    };
    assert_eq!(world.page().pair(ask).await, Err(PageRefused::NeedsSignIn));
    assert!(world.sent_nothing());
}

/// With sign-in on, the admin password confirms a pairing, from beyond
/// loopback too; the hub key's fingerprint doesn't.
#[tokio::test]
async fn with_sign_in_on_the_admin_password_confirms_a_pairing() {
    let world = world();
    let page = world.signed_in_page();
    let token = world.token().await;
    let fingerprint = fingerprint_of(&token);
    assert_eq!(
        page.pair(on_loopback(token, &fingerprint)).await,
        Err(PageRefused::StepUpFailed)
    );
    assert!(world.sent_nothing());
    // From another address: the wrong one above made its own wait.
    let ask = PageAsk {
        beyond_loopback: true,
        peer: IpAddr::V4(Ipv4Addr::new(192, 0, 2, 7)),
        ..on_loopback(world.token().await, PASSWORD)
    };
    page.pair(ask).await.unwrap();
    assert_eq!(world.registry.agents().await.unwrap().len(), 1);
}

/// A machine ID that can't be read, or a computer name no hub takes, is
/// said before anything is sent.
#[tokio::test]
async fn a_machine_that_cant_name_itself_sends_nothing() {
    let world = world();
    let token = world.token().await;
    let fingerprint = fingerprint_of(&token);
    let refused = world
        .page_as(named("laptop", Err("the disk is full".to_owned())))
        .pair(on_loopback(token.clone(), &fingerprint))
        .await;
    assert_eq!(
        refused,
        Err(PageRefused::NoMachineId("the disk is full".to_owned()))
    );
    let refused = world
        .page_as(named("", Ok(agent_id())))
        .pair(on_loopback(token, &fingerprint))
        .await;
    assert_eq!(
        refused,
        Err(PageRefused::NotAHostname(NotAHostname(String::new())))
    );
    assert!(world.sent_nothing());
}

/// Two hubs' connectors, the second reached at `other.example` and the
/// first at every other host.
struct TwoHubs {
    first: Arc<LoopbackHubConnector>,
    second: Arc<LoopbackHubConnector>,
}

#[async_trait::async_trait]
impl HubConnector for TwoHubs {
    async fn connect(
        &self,
        route: &domain::fleet::HubRoute,
    ) -> Result<Box<dyn HubLink>, LinkError> {
        if route.host == "other.example" {
            self.second.connect(route).await
        } else {
            self.first.connect(route).await
        }
    }

    async fn connect_any_key(
        &self,
        route: &domain::fleet::HubRoute,
    ) -> Result<(Box<dyn HubLink>, domain::fleet::Fingerprint), LinkError> {
        if route.host == "other.example" {
            self.second.connect_any_key(route).await
        } else {
            self.first.connect_any_key(route).await
        }
    }
}

/// Two pairings asked at once, each with another hub's token, pair the
/// machine with one hub only: the second waits for the first, then finds
/// the hub this machine pins now and sends the other hub nothing, so no
/// hub holds a machine that pins another.
#[tokio::test]
async fn two_pairings_at_once_pin_one_hub_and_send_the_other_nothing() {
    let world = world();
    let (other, other_registry) = hub_pairing(2);
    let other_connector = Arc::new(LoopbackHubConnector::to(other.clone()));
    let agent = AgentPairing::new(
        world.identity.clone(),
        Arc::new(FakeSigning),
        Arc::new(SeededRandom::new(9_000)),
        Arc::new(InMemoryLeaseCache::default()),
        Arc::new(crate::fakes::InMemoryOutbox::new(
            domain::fleet::OutboxEpoch::from_uuid(domain::Uuid::nil()),
        )),
        clock(),
        Arc::new(crate::fakes::InMemoryDriveFlush::default()),
    );
    let page = PairFromPage::new(
        PairWithHub::new(
            agent,
            Arc::new(TwoHubs {
                first: world.connector.clone(),
                second: other_connector.clone(),
            }),
        ),
        laptop(),
        Arc::new(|| {}),
    );
    let first = world.token().await;
    let first_key = *first.hub_key();
    let first_fingerprint = fingerprint_of(&first);
    let second = token_of(&other, "https://other.example:9443").await;
    let second_fingerprint = fingerprint_of(&second);
    // The first waits on its hub's answers while the second is asked. A
    // bound turns answers never let go into a failure, not a hang.
    world.connector.hold_answers();
    let (one, two, ()) = tokio::time::timeout(std::time::Duration::from_secs(5), async {
        tokio::join!(
            page.pair(on_loopback(first, &first_fingerprint)),
            page.pair(on_loopback(second, &second_fingerprint)),
            async {
                for _ in 0..100 {
                    tokio::task::yield_now().await;
                }
                world.connector.let_answers_go();
            },
        )
    })
    .await
    .expect("both pairings end once the held answers are let go");
    assert!(one.is_ok(), "{one:?}");
    let Err(PageRefused::Unpaired(Unpaired::Refused(refusal))) = two else {
        panic!("{two:?}");
    };
    assert_eq!(refusal.code, ErrorCode::PinnedToAnotherHub);
    assert!(other_connector.routes().is_empty());
    assert!(other_registry.agents().await.unwrap().is_empty());
    assert_eq!(
        world.identity.pin().await.unwrap().map(|pin| pin.hub_key),
        Some(first_key)
    );
}

/// An ask's `Debug` names it and shows where it came from, and shows
/// neither the token nor the confirmation (I4).
#[tokio::test]
async fn an_asks_debug_shows_neither_its_token_nor_its_confirmation() {
    let world = world();
    let token = world.token().await;
    let text = token.to_text().expose().to_owned();
    let shown = format!("{:?}", on_loopback(token, PASSWORD));
    assert_eq!(
        shown,
        "PageAsk { peer: 127.0.0.1, beyond_loopback: false, .. }"
    );
    assert!(!shown.contains(&text));
}

/// A pairing tells what the hub said of the machine, so its page shows it
/// after a reload; a refused one tells nothing.
#[tokio::test]
async fn a_pairing_tells_what_the_hub_said_of_the_machine() {
    let world = world();
    let heard = Arc::new(crate::pairing::HeardFromHub::default());
    let page = world.page().hearing(heard.clone());
    let token = world.token().await;
    let hub_key = *token.hub_key();
    page.pair(on_loopback(token, "AAAA-BBBB-CCCC-DDDD-EEEE"))
        .await
        .unwrap_err();
    assert_eq!(heard.of(&hub_key), None);
    let token = world.token().await;
    let fingerprint = fingerprint_of(&token);
    let paired = page.pair(on_loopback(token, &fingerprint)).await.unwrap();
    assert_eq!(
        heard.of(&hub_key),
        Some(api::MachineHeardDto {
            approved: false,
            fingerprint: Fingerprint::of_key(&paired.agent_key).to_string(),
            held_as: None,
        })
    );
}
