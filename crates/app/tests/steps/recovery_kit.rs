//! Steps for `features/fleet/recovery_kit.feature`: the hub's Recovery Kit
//! asked for on its page, with the step-up (§16, decisions 120, "The
//! recovery key", and 121, "The Recovery Kit").

use std::net::{IpAddr, Ipv4Addr};
use std::sync::Arc;

use app::access::Access;
use app::fakes::{
    InMemoryAdminPassword, InMemoryApiTokenStore, InMemorySessionStore, SeededRandom,
};
use app::pairing::{KitAsk, KitAskRefused, RecoveryKit, RecoveryKitCommand, TokenAskRefused};
use app::ports::{Clock, Identity};
use cucumber::{given, then, when};
use domain::SignedDuration;
use domain::access::step_up::StepUpConfirmation;
use domain::fleet::{Fingerprint, KitView, KitViewer, KitWay, OsUserName, SeedFile, SeedText};
use domain::notifications::EventKind;

use super::{Agent, Hub, PairingWorld};

const PASSWORD: &str = "demo-admin-pass";

impl PairingWorld {
    fn kit(&self) -> &Result<RecoveryKit, KitAskRefused> {
        self.kit.as_ref().expect("a kit asked for")
    }

    fn shown_kit(&self) -> &RecoveryKit {
        match self.kit() {
            Ok(kit) => kit,
            Err(refused) => panic!("the kit was refused: {refused:?}"),
        }
    }

    /// Asks for the kit as its page does, on loopback, or as its Download
    /// does when `download`.
    async fn ask_for_kit(&mut self, hybrid: bool, confirmation: &str, download: bool) {
        let ask = KitAsk {
            peer: IpAddr::V4(Ipv4Addr::LOCALHOST),
            beyond_loopback: false,
            hybrid,
            confirmation: StepUpConfirmation::parse(confirmation.to_owned()).ok(),
            download,
        };
        self.kit = Some(self.hub().pairing.recovery_kit_asked(ask).await);
    }

    /// Shows the kit as `ladderback recovery-kit`, run by `nick`, does.
    async fn show_kit_by_command(&mut self) {
        let hub = self.hub();
        let command = RecoveryKitCommand::new(
            hub.identity.clone(),
            Arc::new(app::fakes::FakeSigning),
            hub.clock.clone(),
            hub.kit_views.clone(),
        );
        let user = OsUserName::parse(USER).expect("a user");
        self.kit = Some(command.show(user).await);
    }
}

/// The operating-system user who runs the command.
const USER: &str = "nick";

async fn hub_with_sign_in() -> Hub {
    let clock = Arc::new(app::fakes::FakeClock::new(
        domain::Timestamp::from_second(1_800_000_000).unwrap(),
    ));
    let access = Access::new(
        Arc::new(InMemoryAdminPassword::with(PASSWORD)),
        Arc::new(SeededRandom::new(3)),
        clock,
        Arc::new(InMemoryApiTokenStore::new()),
        Arc::new(InMemorySessionStore::new()),
    );
    Hub::with_access(1, Some(Arc::new(access))).await
}

#[given("a hub with sign-in on that has just made its recovery seed")]
async fn just_made(agent: &mut Agent) {
    agent.pairing.hub = Some(hub_with_sign_in().await);
}

#[given("a hub with sign-in off and an unconfirmed recovery seed")]
async fn sign_in_off(agent: &mut Agent) {
    agent.pairing.hub = Some(Hub::new(1).await);
}

#[given(
    regex = r"^a hub with sign-in on whose recovery seed has been unconfirmed for (\d+) days?(?: and (\d+) hours)?$"
)]
async fn unconfirmed_for(agent: &mut Agent, days: i64, hours: String) {
    agent.pairing.hub = Some(hub_with_sign_in().await);
    let hours = if hours.is_empty() {
        0
    } else {
        hours.parse::<i64>().unwrap()
    };
    agent
        .pairing
        .hub()
        .clock
        .advance(SignedDuration::from_hours(days * 24 + hours));
}

#[given("a hub with sign-in on whose recovery kit was confirmed")]
async fn confirmed(agent: &mut Agent) {
    agent.pairing.hub = Some(hub_with_sign_in().await);
    agent
        .pairing
        .hub()
        .identity
        .forget_recovery_seed()
        .await
        .unwrap();
}

#[when("the person opens the recovery kit after confirming with their password")]
async fn opens_with_password(agent: &mut Agent) {
    agent.pairing.ask_for_kit(true, PASSWORD, false).await;
}

#[when("the person opens the recovery kit after confirming with a wrong password")]
async fn opens_with_wrong_password(agent: &mut Agent) {
    agent
        .pairing
        .ask_for_kit(true, "not-the-password", false)
        .await;
}

#[when(
    "a request that looks like loopback asks for the recovery kit with the hub key's fingerprint as the step-up"
)]
async fn asks_with_fingerprint(agent: &mut Agent) {
    let world = &mut agent.pairing;
    let fingerprint = Fingerprint::of_key(world.hub().keys.key()).to_string();
    world.ask_for_kit(true, &fingerprint, false).await;
}

#[when(
    "a signed-in browser that offers only X25519 asks for the recovery kit with the admin password"
)]
async fn asks_without_hybrid(agent: &mut Agent) {
    agent.pairing.ask_for_kit(false, PASSWORD, false).await;
}

#[then("the kit shows the seed in 13 groups of four")]
async fn shows_groups(agent: &mut Agent) {
    let world = &agent.pairing;
    let kit = world.shown_kit();
    let seed = world
        .hub()
        .identity
        .seed(SeedFile::RecoverySeed)
        .await
        .unwrap()
        .expect("the seed is still kept");
    let groups: Vec<&str> = kit.seed.groups().collect();
    assert_eq!(groups.len(), 13);
    assert!(groups.iter().all(|group| group.len() == 4), "{groups:?}");
    assert_eq!(kit.seed.expose(), SeedText::of(&seed).expose());
}

#[then("the kit shows the recovery key's fingerprint and the hub key's fingerprint")]
async fn shows_fingerprints(agent: &mut Agent) {
    let world = &agent.pairing;
    let kit = world.shown_kit();
    let hub = world.hub();
    assert_eq!(
        kit.recovery_key,
        Fingerprint::of_key(hub.keys.recovery_key())
    );
    assert_eq!(kit.hub_key, Fingerprint::of_key(hub.keys.key()));
}

#[then("the kit shows when the seed was made and the recovery number 0")]
async fn shows_made_and_number(agent: &mut Agent) {
    let world = &agent.pairing;
    let kit = world.shown_kit();
    assert_eq!(kit.made_at, world.hub().clock.now());
    assert_eq!(kit.recovery_number, 0);
}

#[then("the hub refuses the kit as a step-up that failed")]
async fn refused_step_up(agent: &mut Agent) {
    assert_eq!(
        agent.pairing.kit().as_ref().err(),
        Some(&KitAskRefused::Asked(TokenAskRefused::StepUpFailed))
    );
}

#[then("the hub refuses the kit as available by the hub's own command only")]
async fn refused_command_only(agent: &mut Agent) {
    assert_eq!(
        agent.pairing.kit().as_ref().err(),
        Some(&KitAskRefused::CommandOnly)
    );
}

#[then("the hub says it no longer holds the seed and can't show it")]
async fn no_seed(agent: &mut Agent) {
    assert_eq!(
        agent.pairing.kit().as_ref().err(),
        Some(&KitAskRefused::NoSeed)
    );
}

#[when("the person opens the kit's page, downloads it and runs the hub's recovery-kit command")]
async fn views_three_ways(agent: &mut Agent) {
    let world = &mut agent.pairing;
    world.ask_for_kit(true, PASSWORD, false).await;
    world.shown_kit();
    world.ask_for_kit(true, PASSWORD, true).await;
    world.shown_kit();
    world.show_kit_by_command().await;
    world.shown_kit();
}

/// The view `way` this scenario's person made: the page and the download
/// by the signed-in admin on loopback, the command by its user.
fn view_by(way: KitWay, at: domain::Timestamp) -> KitView {
    let (viewer, peer) = match way {
        KitWay::Command => (KitViewer::OsUser(OsUserName::parse(USER).unwrap()), None),
        KitWay::Page | KitWay::Download => {
            (KitViewer::Admin, Some(IpAddr::V4(Ipv4Addr::LOCALHOST)))
        }
    };
    KitView {
        way,
        at,
        viewer,
        peer,
    }
}

#[then("the hub raises hub.recovery_kit_viewed three times naming each way and holding no seed")]
async fn raised_for_each_way(agent: &mut Agent) {
    let sent = super::offline_alerts::sent(agent);
    let hub = agent.pairing.hub();
    let now = hub.clock.now();
    let views: Vec<Option<KitView>> = sent
        .iter()
        .map(|notification| {
            assert_eq!(notification.event.kind, EventKind::HubRecoveryKitViewed);
            notification.event.kit_view.clone()
        })
        .collect();
    assert_eq!(
        views,
        [KitWay::Page, KitWay::Download, KitWay::Command].map(|way| Some(view_by(way, now)))
    );
    let seed = hub
        .identity
        .seed(SeedFile::RecoverySeed)
        .await
        .unwrap()
        .expect("the seed is still kept");
    let text = SeedText::of(&seed);
    for notification in &sent {
        let shown = format!("{notification:?}");
        assert!(!shown.contains(text.expose()), "{shown}");
        assert!(!shown.contains(seed.to_hex().as_str()), "{shown}");
    }
}

#[then("Settings shows the command's view as the kit's last")]
async fn last_view_is_the_commands(agent: &mut Agent) {
    let hub = agent.pairing.hub();
    assert_eq!(
        hub.pairing.last_kit_view().await,
        Ok(Some(view_by(KitWay::Command, hub.clock.now())))
    );
}

#[then("the hub raises no hub.recovery_kit_viewed")]
async fn raised_none(agent: &mut Agent) {
    let sent = super::offline_alerts::sent(agent);
    assert!(sent.is_empty(), "{sent:?}");
    assert_eq!(agent.pairing.hub().pairing.last_kit_view().await, Ok(None));
}

#[given(
    regex = r"^a hub with sign-in off whose recovery seed has been unconfirmed for (\d+) days$"
)]
async fn sign_in_off_unconfirmed_for(agent: &mut Agent, days: i64) {
    agent.pairing.hub = Some(Hub::new(1).await);
    agent
        .pairing
        .hub()
        .clock
        .advance(SignedDuration::from_hours(days * 24));
}

#[when("the person runs the hub's recovery-kit command")]
async fn runs_the_command(agent: &mut Agent) {
    agent.pairing.show_kit_by_command().await;
}

#[when("the person runs the recovery-kit command on a machine that isn't a hub")]
async fn runs_the_command_off_a_hub(agent: &mut Agent) {
    let views = Arc::new(app::fakes::InMemoryKitViews::default());
    let command = RecoveryKitCommand::new(
        Arc::new(app::fakes::InMemoryIdentity::default()),
        Arc::new(app::fakes::FakeSigning),
        Arc::new(app::fakes::FakeClock::new(
            domain::Timestamp::from_second(1_800_000_000).unwrap(),
        )),
        views.clone(),
    );
    agent.pairing.kit = Some(command.show(OsUserName::parse(USER).unwrap()).await);
    assert_eq!(
        app::ports::KitViews::last(views.as_ref()).await,
        Ok(None),
        "a kit that wasn't shown records no view"
    );
}

#[then("the command says this machine isn't a hub")]
async fn says_not_a_hub(agent: &mut Agent) {
    assert_eq!(
        agent.pairing.kit().as_ref().err(),
        Some(&KitAskRefused::Asked(TokenAskRefused::Hub(
            app::pairing::HubPairingError::KeyMissing {
                file: domain::fleet::KeyFile::HubKey,
            }
        )))
    );
}

#[then("Settings shows no view of the kit")]
async fn no_view(agent: &mut Agent) {
    assert_eq!(agent.pairing.hub().pairing.last_kit_view().await, Ok(None));
}
