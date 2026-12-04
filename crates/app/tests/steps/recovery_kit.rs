//! Steps for `features/fleet/recovery_kit.feature`: the hub's Recovery Kit
//! asked for on its page, with the step-up, and confirmed there or by the
//! command (§16, decisions 120, "The recovery key", and 121, "The Recovery
//! Kit").

use std::net::{IpAddr, Ipv4Addr};
use std::sync::Arc;

use app::access::Access;
use app::fakes::{
    InMemoryAdminPassword, InMemoryApiTokenStore, InMemorySessionStore, SeededRandom,
};
use app::pairing::{
    KitAsk, KitAskRefused, KitConfirmRefused, KitConfirmation, KitDownload, KitGroupAsk,
    RecoveryKit, RecoveryKitCommand, TokenAskRefused,
};
use app::ports::{Clock, Identity, KitViews as _};
use cucumber::{given, then, when};
use domain::SignedDuration;
use domain::access::Token;
use domain::access::step_up::StepUpConfirmation;
use domain::fleet::{
    Fingerprint, KitAct, KitView, KitViewer, KitWay, OsUserName, SeedFile, SeedGroup, SeedText,
    TypedGroup,
};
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

    /// Asks for the kit as its page does, on loopback, in the person's
    /// session.
    async fn ask_for_kit(&mut self, hybrid: bool, confirmation: &str) {
        let ask = KitAsk {
            peer: IpAddr::V4(Ipv4Addr::LOCALHOST),
            beyond_loopback: false,
            hybrid,
            confirmation: StepUpConfirmation::parse(confirmation.to_owned()).ok(),
            session: Some(page_session()),
        };
        self.kit = Some(self.hub().pairing.recovery_kit_asked(ask).await);
    }

    /// Asks for the kit's Download as its page does once its step-up opened
    /// the kit, on loopback, in the person's session.
    async fn download_kit(&self) -> Result<(), KitAskRefused> {
        self.download_kit_in(page_session()).await
    }

    /// Asks for the kit's Download as the page of `session` does.
    async fn download_kit_in(&self, session: Token) -> Result<(), KitAskRefused> {
        let ask = KitDownload {
            peer: IpAddr::V4(Ipv4Addr::LOCALHOST),
            hybrid: true,
            session: Some(session),
        };
        self.hub().pairing.recovery_kit_downloaded(ask).await
    }

    /// Shows the kit as `ladderback recovery-kit`, run by `nick`, does.
    async fn show_kit_by_command(&mut self) {
        let hub = self.hub();
        let command = RecoveryKitCommand::new(
            hub.identity.clone(),
            Arc::new(app::fakes::FakeSigning),
            hub.clock.clone(),
            hub.kit_views.clone(),
            Arc::new(SeededRandom::new(9)),
        );
        let user = OsUserName::parse(USER).expect("a user");
        self.kit = Some(command.show(user).await);
    }

    /// The command `ladderback recovery-kit --confirm` runs, as `nick`.
    fn confirm_command(&self) -> RecoveryKitCommand {
        let hub = self.hub();
        RecoveryKitCommand::new(
            hub.identity.clone(),
            Arc::new(app::fakes::FakeSigning),
            hub.clock.clone(),
            hub.kit_views.clone(),
            Arc::new(SeededRandom::new(9)),
        )
    }

    /// The group the confirmation asked for.
    fn asked_group(&self) -> SeedGroup {
        match self.kit_group.as_ref().expect("a group asked for") {
            Ok(group) => *group,
            Err(refused) => panic!("no group was asked for: {refused:?}"),
        }
    }

    /// The seed's group `group`, as the kit shows it.
    async fn group_of_seed(&self, group: SeedGroup) -> String {
        let seed = self
            .hub()
            .identity
            .seed(SeedFile::RecoverySeed)
            .await
            .unwrap()
            .expect("the seed is still kept");
        SeedText::of(&seed).group(group).to_owned()
    }

    /// A group of four Crockford characters that isn't the one asked for.
    async fn wrong_group(&self) -> String {
        let right = self.group_of_seed(self.asked_group()).await;
        if right == "ZZZZ" { "0000" } else { "ZZZZ" }.to_owned()
    }

    /// Confirms the kit as its page does, on loopback, with `password` and
    /// `group`.
    async fn confirm_on_page(&mut self, password: &str, group: String) {
        let confirmation = KitConfirmation {
            peer: IpAddr::V4(Ipv4Addr::LOCALHOST),
            hybrid: true,
            session: Some(page_session()),
            confirmation: StepUpConfirmation::parse(password.to_owned()).ok(),
            group: TypedGroup::parse(group),
        };
        self.kit_confirmed = Some(
            self.hub()
                .pairing
                .recovery_kit_confirmed(confirmation)
                .await,
        );
    }

    /// Confirms the kit as `ladderback recovery-kit --confirm` does, with
    /// `typed` for the group it asks for.
    async fn confirm_by_command(&mut self, typed: Typed) {
        let command = self.confirm_command();
        let group = command.group_to_ask().await.expect("a group to ask for");
        self.kit_group = Some(Ok(group));
        let text = match typed {
            Typed::Right => self.group_of_seed(group).await,
            Typed::Wrong => self.wrong_group().await,
        };
        let user = OsUserName::parse(USER).expect("a user");
        let typed = TypedGroup::parse(text).expect("a group");
        self.kit_confirmed = Some(command.confirm(user, group, &typed).await);
    }
}

/// What the person types for the group asked for.
enum Typed {
    Right,
    Wrong,
}

/// The session of the person's browser on the hub.
fn page_session() -> Token {
    Token::from_bytes([4; domain::access::TOKEN_BYTES])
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
    agent.pairing.ask_for_kit(true, PASSWORD).await;
}

#[when("the person opens the recovery kit after confirming with a wrong password")]
async fn opens_with_wrong_password(agent: &mut Agent) {
    agent.pairing.ask_for_kit(true, "not-the-password").await;
}

#[when(
    "a request that looks like loopback asks for the recovery kit with the hub key's fingerprint as the step-up"
)]
async fn asks_with_fingerprint(agent: &mut Agent) {
    let world = &mut agent.pairing;
    let fingerprint = Fingerprint::of_key(world.hub().keys.key()).to_string();
    world.ask_for_kit(true, &fingerprint).await;
}

#[when(
    "a signed-in browser that offers only X25519 asks for the recovery kit with the admin password"
)]
async fn asks_without_hybrid(agent: &mut Agent) {
    agent.pairing.ask_for_kit(false, PASSWORD).await;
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
    world.ask_for_kit(true, PASSWORD).await;
    world.shown_kit();
    assert_eq!(world.download_kit().await, Ok(()));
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
        act: KitAct::Viewed,
        way,
        at,
        viewer,
        peer,
    }
}

#[when("the person downloads the kit 9 minutes and 59 seconds later")]
async fn downloads_just_inside(agent: &mut Agent) {
    let world = &mut agent.pairing;
    world.shown_kit();
    world
        .hub()
        .clock
        .advance(SignedDuration::from_secs(9 * 60 + 59));
    world.kit_download = Some(world.download_kit().await);
}

#[when("the person downloads the kit 10 minutes after opening it")]
async fn downloads_just_past(agent: &mut Agent) {
    let world = &mut agent.pairing;
    world.hub().clock.advance(SignedDuration::from_secs(1));
    world.kit_download = Some(world.download_kit().await);
}

#[when("another session of the admin downloads the kit")]
async fn another_session_downloads(agent: &mut Agent) {
    let world = &mut agent.pairing;
    world.shown_kit();
    let another = Token::from_bytes([5; domain::access::TOKEN_BYTES]);
    world.kit_download = Some(world.download_kit_in(another).await);
}

#[then("the hub records the download as a view of the kit")]
async fn download_recorded(agent: &mut Agent) {
    let world = &agent.pairing;
    assert_eq!(world.kit_download, Some(Ok(())));
    let hub = world.hub();
    let last = hub.kit_views.last().await.unwrap();
    assert_eq!(last, Some(view_by(KitWay::Download, hub.clock.now())));
}

#[then("the hub refuses the download until the kit is opened again with the password")]
async fn download_refused(agent: &mut Agent) {
    let world = &mut agent.pairing;
    assert_eq!(world.kit_download, Some(Err(KitAskRefused::NotOpened)));
    let views = world.hub().kit_views.untold().await.unwrap().len();
    world.ask_for_kit(true, PASSWORD).await;
    world.shown_kit();
    assert_eq!(world.download_kit().await, Ok(()));
    assert_eq!(
        world.hub().kit_views.untold().await.unwrap().len(),
        views + 2,
        "the page's view and the Download's"
    );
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
        Arc::new(SeededRandom::new(9)),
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

#[when("the person goes to the kit's confirmation")]
async fn goes_to_confirmation(agent: &mut Agent) {
    let world = &mut agent.pairing;
    let ask = KitGroupAsk {
        hybrid: true,
        session: Some(page_session()),
    };
    world.kit_group = Some(world.hub().pairing.kit_group_asked(ask).await);
    // A refusal is read as the kit's.
    if let Some(Err(refused)) = &world.kit_group {
        world.kit = Some(Err(refused.clone()));
    }
}

#[then("the hub asks for one of the 13 groups by its number and sends none of the seed")]
async fn asks_for_a_group(agent: &mut Agent) {
    let group = agent.pairing.asked_group();
    assert!((1..=13).contains(&group.number()), "{group:?}");
    // The answer is the group's number, and nothing else.
    assert_eq!(
        format!("{group:?}"),
        format!("SeedGroup({})", group.number())
    );
}

#[when(
    "the person confirms with their password and the group asked for, in small letters with Crockford's aliases and a hyphen"
)]
async fn confirms_loosely(agent: &mut Agent) {
    let world = &mut agent.pairing;
    let right = world.group_of_seed(world.asked_group()).await;
    let loose: String = right
        .chars()
        .map(|c| match c {
            '0' => 'O',
            '1' => 'l',
            c => c.to_ascii_lowercase(),
        })
        .collect();
    let (head, tail) = loose.split_at(2);
    world
        .confirm_on_page(PASSWORD, format!("{head}-{tail}"))
        .await;
}

#[when("the person confirms with their password and the group asked for")]
async fn confirms(agent: &mut Agent) {
    let world = &mut agent.pairing;
    let right = world.group_of_seed(world.asked_group()).await;
    world.confirm_on_page(PASSWORD, right).await;
}

#[when("the person confirms with a wrong password and the group asked for")]
async fn confirms_with_wrong_password(agent: &mut Agent) {
    let world = &mut agent.pairing;
    let right = world.group_of_seed(world.asked_group()).await;
    world.confirm_on_page("not-the-password", right).await;
}

#[when("the person confirms with their password and a group that isn't the one asked for")]
async fn confirms_wrong_group(agent: &mut Agent) {
    let world = &mut agent.pairing;
    let wrong = world.wrong_group().await;
    world.confirm_on_page(PASSWORD, wrong).await;
}

#[then("the hub deletes the seed file")]
async fn seed_deleted(agent: &mut Agent) {
    let world = &agent.pairing;
    assert_eq!(world.kit_confirmed, Some(Ok(())));
    assert!(
        matches!(
            world.hub().identity.seed(SeedFile::RecoverySeed).await,
            Ok(None)
        ),
        "the seed file is gone"
    );
}

/// The seed stays in its file.
async fn seed_stays(agent: &Agent) {
    assert!(
        agent
            .pairing
            .hub()
            .identity
            .seed(SeedFile::RecoverySeed)
            .await
            .unwrap()
            .is_some(),
        "the seed file stays"
    );
}

#[then("the hub refuses the group and the seed file stays")]
async fn refused_group(agent: &mut Agent) {
    assert_eq!(
        agent.pairing.kit_confirmed,
        Some(Err(KitConfirmRefused::WrongGroup))
    );
    seed_stays(agent).await;
    assert_eq!(agent.pairing.hub().kit_views.untold().await, Ok(vec![]));
}

#[then("the seed file stays")]
async fn the_seed_stays(agent: &mut Agent) {
    seed_stays(agent).await;
}

#[then("the next confirmation from that address waits, as after a wrong password")]
async fn next_waits(agent: &mut Agent) {
    let world = &mut agent.pairing;
    let right = world.group_of_seed(world.asked_group()).await;
    world.confirm_on_page(PASSWORD, right).await;
    assert_eq!(
        world.kit_confirmed,
        Some(Err(KitConfirmRefused::Kit(KitAskRefused::Asked(
            TokenAskRefused::StepUpWait { seconds: 1 }
        ))))
    );
    seed_stays(agent).await;
}

#[then("the hub refuses the confirmation as a step-up that failed")]
async fn refused_confirmation_step_up(agent: &mut Agent) {
    assert_eq!(
        agent.pairing.kit_confirmed,
        Some(Err(KitConfirmRefused::Kit(KitAskRefused::Asked(
            TokenAskRefused::StepUpFailed
        ))))
    );
}

#[then(
    regex = r"^the hub raises hub.recovery_kit_confirmed once, naming the (page|command) and holding no seed$"
)]
async fn raised_confirmed(agent: &mut Agent, way: String) {
    let sent = super::offline_alerts::sent(agent);
    let hub = agent.pairing.hub();
    let (way, viewer, peer) = if way == "page" {
        (
            KitWay::Page,
            KitViewer::Admin,
            Some(IpAddr::V4(Ipv4Addr::LOCALHOST)),
        )
    } else {
        (
            KitWay::Command,
            KitViewer::OsUser(OsUserName::parse(USER).unwrap()),
            None,
        )
    };
    let events: Vec<(EventKind, Option<KitView>)> = sent
        .iter()
        .map(|notification| (notification.event.kind, notification.event.kit_view.clone()))
        .collect();
    assert_eq!(
        events,
        [(
            EventKind::HubRecoveryKitConfirmed,
            Some(KitView {
                act: KitAct::Confirmed,
                way,
                at: hub.clock.now(),
                viewer,
                peer,
            })
        )]
    );
}

#[when(
    "the person runs the hub's recovery-kit command to confirm and types a group that isn't the one asked for"
)]
async fn command_wrong_group(agent: &mut Agent) {
    agent.pairing.confirm_by_command(Typed::Wrong).await;
}

#[when("the person runs the hub's recovery-kit command to confirm and types the group asked for")]
async fn command_right_group(agent: &mut Agent) {
    agent.pairing.confirm_by_command(Typed::Right).await;
}
