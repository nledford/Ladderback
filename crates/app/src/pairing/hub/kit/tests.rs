use std::net::Ipv4Addr;

use super::*;
use crate::ports::KitViewsError;

#[test]
fn an_ask_for_the_kit_never_shows_its_password_in_debug() {
    let canary = "canary-admin-pass";
    let ask = KitAsk {
        peer: IpAddr::V4(Ipv4Addr::LOCALHOST),
        beyond_loopback: false,
        hybrid: true,
        confirmation: StepUpConfirmation::parse(canary.to_owned()).ok(),
        session: Some(Token::from_bytes([7; domain::access::TOKEN_BYTES])),
    };
    let shown = format!("{ask:?}");
    assert!(
        shown.contains("KitAsk") && shown.contains("127.0.0.1") && shown.contains("hybrid"),
        "{shown}"
    );
    assert!(!shown.contains(canary), "{shown}");
    assert!(!shown.contains("session"), "{shown}");
    let download = KitDownload {
        peer: IpAddr::V4(Ipv4Addr::LOCALHOST),
        hybrid: true,
        session: Some(Token::from_bytes([7; domain::access::TOKEN_BYTES])),
    };
    let shown = format!("{download:?}");
    assert!(
        shown.contains("KitDownload") && shown.contains("127.0.0.1") && shown.contains("hybrid"),
        "{shown}"
    );
    assert!(!shown.contains("session"), "{shown}");
}

const PASSWORD: &str = "demo-admin-pass";

/// The seed's time: the hub's clock starts here.
fn start() -> Timestamp {
    Timestamp::from_second(1_800_000_000).unwrap()
}

/// Views that pass the hub's clock `by` as each is recorded, as a slow
/// disk would, and let other tasks run before each record and hold.
struct SlowViews {
    kept: crate::fakes::InMemoryKitViews,
    clock: Arc<crate::fakes::FakeClock>,
    by: domain::SignedDuration,
}

#[async_trait::async_trait]
impl KitViews for SlowViews {
    async fn record(&self, view: KitView) -> Result<(), KitViewsError> {
        self.clock.advance(self.by);
        tokio::task::yield_now().await;
        self.kept.record(view).await
    }

    async fn untold(&self) -> Result<Vec<KitView>, KitViewsError> {
        self.kept.untold().await
    }

    async fn told(&self, views: &[KitView]) -> Result<(), KitViewsError> {
        self.kept.told(views).await
    }

    async fn last(&self) -> Result<Option<KitView>, KitViewsError> {
        self.kept.last().await
    }

    async fn held(&self) -> Result<Box<dyn crate::ports::HeldKitViews + '_>, KitViewsError> {
        tokio::task::yield_now().await;
        self.kept.held().await
    }
}

/// A hub with sign-in on whose recovery seed was made at [`start`], its
/// clock `since` later, keeping its views in `views` when given.
async fn hub(
    since: domain::SignedDuration,
    views: Option<Arc<dyn KitViews>>,
) -> (HubPairing, Arc<crate::fakes::FakeClock>) {
    let clock = Arc::new(crate::fakes::FakeClock::new(start()));
    let identity = Arc::new(crate::fakes::InMemoryIdentity::default());
    identity.keeps_at(start());
    let access = crate::access::Access::new(
        Arc::new(crate::fakes::InMemoryAdminPassword::with(PASSWORD)),
        Arc::new(crate::fakes::SeededRandom::new(3)),
        clock.clone(),
        Arc::new(crate::fakes::InMemoryApiTokenStore::new()),
        Arc::new(crate::fakes::InMemorySessionStore::new()),
    );
    let pairing = HubPairing::new(
        Arc::new(crate::fakes::InMemoryAgentRegistry::new()),
        identity,
        Arc::new(crate::fakes::FakeSigning),
        Arc::new(crate::fakes::SeededRandom::new(1)),
        clock.clone(),
        "0.5.0-hub".to_owned(),
    )
    .with_access(Arc::new(access));
    let pairing = match views {
        Some(views) => pairing.with_kit_views(views),
        None => pairing,
    };
    pairing.keys().await.unwrap();
    clock.advance(since);
    (pairing, clock)
}

fn ask() -> KitAsk {
    KitAsk {
        peer: IpAddr::V4(Ipv4Addr::LOCALHOST),
        beyond_loopback: false,
        hybrid: true,
        confirmation: StepUpConfirmation::parse(PASSWORD.to_owned()).ok(),
        session: Some(session(1)),
    }
}

fn refused_by_views(error: KitViewsError) -> KitAskRefused {
    KitAskRefused::from(HubPairingError::KitViews(error))
}

/// A view that can't be recorded shows nothing, on the page and by the
/// command, and a hub that keeps no views shows no kit.
#[tokio::test]
async fn a_view_that_cant_be_recorded_shows_nothing() {
    let views = Arc::new(crate::fakes::InMemoryKitViews::default());
    let damaged = KitViewsError::Damaged;
    views.refuse_writes(Some(damaged.clone()));
    let (pairing, clock) = hub(domain::SignedDuration::ZERO, Some(views.clone())).await;
    assert_eq!(
        pairing.recovery_kit_asked(ask()).await.err(),
        Some(refused_by_views(damaged.clone()))
    );
    let command = RecoveryKitCommand::new(
        Arc::clone(&pairing.identity),
        Arc::new(crate::fakes::FakeSigning),
        clock,
        views.clone(),
        Arc::new(crate::fakes::SeededRandom::new(1)),
    );
    let user = OsUserName::parse("nick").unwrap();
    assert_eq!(
        command.show(user).await.err(),
        Some(refused_by_views(damaged))
    );
    assert_eq!(views.last().await, Ok(None));
    let (unkept, _) = hub(domain::SignedDuration::ZERO, None).await;
    assert_eq!(
        unkept.recovery_kit_asked(ask()).await.err(),
        Some(refused_by_views(KitViewsError::NotKept))
    );
}

/// The 7 days are read again once the view is recorded: a kit asked for
/// in its last second, whose view took longer, isn't shown in a browser,
/// while the command shows it at any time.
#[tokio::test]
async fn the_seven_days_are_read_again_just_before_the_kit_is_shown() {
    let clock_views = |clock| SlowViews {
        kept: crate::fakes::InMemoryKitViews::default(),
        clock,
        by: domain::SignedDuration::from_secs(2),
    };
    let last_second = domain::fleet::KIT_IN_BROWSER_FOR - domain::SignedDuration::from_secs(1);
    let (pairing, clock) = hub(last_second, None).await;
    let views = Arc::new(clock_views(clock.clone()));
    let pairing = pairing.with_kit_views(views.clone());
    assert_eq!(
        pairing.recovery_kit_asked(ask()).await.err(),
        Some(KitAskRefused::CommandOnly)
    );
    assert_eq!(
        views.untold().await.map(|untold| untold.len()),
        Ok(1),
        "the view recorded is told"
    );
    let (pairing, clock) = hub(domain::SignedDuration::ZERO, None).await;
    let pairing = pairing.with_kit_views(Arc::new(clock_views(clock.clone())));
    assert!(pairing.recovery_kit_asked(ask()).await.is_ok());
    let command = RecoveryKitCommand::new(
        Arc::clone(&pairing.identity),
        Arc::new(crate::fakes::FakeSigning),
        clock.clone(),
        Arc::new(clock_views(clock.clone())),
        Arc::new(crate::fakes::SeededRandom::new(1)),
    );
    clock.advance(domain::fleet::KIT_IN_BROWSER_FOR);
    assert!(
        command
            .show(OsUserName::parse("nick").unwrap())
            .await
            .is_ok()
    );
}

/// The kit's Download asked for by `byte`'s session, on a protected
/// connection.
fn download(byte: u8) -> KitDownload {
    KitDownload {
        peer: PEER,
        hybrid: true,
        session: Some(session(byte)),
    }
}

/// The step-up that opened the kit's page covers its Download for 10
/// minutes, for the session it opened the kit for alone, and each
/// Download is recorded as a view of its own, by the admin from its
/// address. A step-up that failed opens nothing.
#[tokio::test]
async fn the_kits_step_up_covers_its_download_for_ten_minutes() {
    let views = Arc::new(crate::fakes::InMemoryKitViews::default());
    let (pairing, clock) = hub(domain::SignedDuration::ZERO, Some(views.clone())).await;
    assert_eq!(
        pairing.recovery_kit_downloaded(download(1)).await,
        Err(KitAskRefused::NotOpened),
        "not opened yet"
    );
    pairing.recovery_kit_asked(ask()).await.unwrap();
    let opened = clock.now();
    assert_eq!(pairing.recovery_kit_downloaded(download(1)).await, Ok(()));
    assert_eq!(
        views.last().await,
        Ok(Some(KitView {
            act: KitAct::Viewed,
            way: KitWay::Download,
            at: opened,
            viewer: KitViewer::Admin,
            peer: Some(PEER),
        }))
    );
    assert_eq!(
        pairing.recovery_kit_downloaded(download(2)).await,
        Err(KitAskRefused::NotOpened),
        "another session"
    );
    let no_session = KitDownload {
        session: None,
        ..download(1)
    };
    assert_eq!(
        pairing.recovery_kit_downloaded(no_session).await,
        Err(KitAskRefused::NotOpened)
    );
    clock.advance(domain::fleet::KIT_OPENED_FOR - domain::SignedDuration::from_secs(1));
    assert_eq!(
        pairing.recovery_kit_downloaded(download(1)).await,
        Ok(()),
        "just inside"
    );
    clock.advance(domain::SignedDuration::from_secs(1));
    assert_eq!(
        pairing.recovery_kit_downloaded(download(1)).await,
        Err(KitAskRefused::NotOpened),
        "just past"
    );
    let wrong = KitAsk {
        confirmation: StepUpConfirmation::parse("not-it".to_owned()).ok(),
        session: Some(session(3)),
        ..ask()
    };
    assert!(pairing.recovery_kit_asked(wrong).await.is_err());
    assert_eq!(
        pairing.recovery_kit_downloaded(download(3)).await,
        Err(KitAskRefused::NotOpened),
        "a step-up that failed"
    );
    let untold = views.untold().await.unwrap();
    let ways: Vec<KitWay> = untold.iter().map(|view| view.way).collect();
    assert_eq!(
        ways,
        [KitWay::Page, KitWay::Download, KitWay::Download],
        "the page's view, then one per Download"
    );
}

/// The Download is refused as the page is: without the hybrid exchange,
/// after the 7 days, even inside the 10 minutes, and once the kit was
/// confirmed; and a Download whose view can't be recorded is refused.
#[tokio::test]
async fn the_download_keeps_the_kits_rules() {
    let views = Arc::new(crate::fakes::InMemoryKitViews::default());
    let last_minute = domain::fleet::KIT_IN_BROWSER_FOR - domain::SignedDuration::from_mins(1);
    let (pairing, clock) = hub(last_minute, Some(views.clone())).await;
    pairing.recovery_kit_asked(ask()).await.unwrap();
    let classical = KitDownload {
        hybrid: false,
        ..download(1)
    };
    assert_eq!(
        pairing.recovery_kit_downloaded(classical).await,
        Err(KitAskRefused::CommandOnly)
    );
    views.refuse_writes(Some(KitViewsError::Damaged));
    assert_eq!(
        pairing.recovery_kit_downloaded(download(1)).await,
        Err(refused_by_views(KitViewsError::Damaged))
    );
    views.refuse_writes(None);
    assert_eq!(views.untold().await.map(|untold| untold.len()), Ok(1));
    clock.advance(domain::SignedDuration::from_mins(1));
    assert_eq!(
        pairing.recovery_kit_downloaded(download(1)).await,
        Err(KitAskRefused::CommandOnly),
        "the 7 days are over"
    );
    assert_eq!(
        views.untold().await.map(|untold| untold.len()),
        Ok(1),
        "a Download after the 7 days records no view"
    );
    let (pairing, identity, _, _) = confirming_hub(Draws::of(&[draw_of(7)])).await;
    pairing.recovery_kit_asked(ask()).await.unwrap();
    identity.forget_recovery_seed().await.unwrap();
    assert_eq!(
        pairing.recovery_kit_downloaded(download(1)).await,
        Err(KitAskRefused::NoSeed)
    );
}

/// With sign-in off only the command shows the kit, its Download included.
#[tokio::test]
async fn with_sign_in_off_the_download_is_the_commands() {
    let clock = Arc::new(crate::fakes::FakeClock::new(start()));
    let identity = Arc::new(crate::fakes::InMemoryIdentity::default());
    identity.keeps_at(start());
    let off = HubPairing::new(
        Arc::new(crate::fakes::InMemoryAgentRegistry::new()),
        identity,
        Arc::new(crate::fakes::FakeSigning),
        Arc::new(crate::fakes::SeededRandom::new(1)),
        clock,
        "0.5.0-hub".to_owned(),
    )
    .with_kit_views(Arc::new(crate::fakes::InMemoryKitViews::default()));
    off.keys().await.unwrap();
    assert_eq!(
        off.recovery_kit_downloaded(download(1)).await,
        Err(KitAskRefused::CommandOnly)
    );
}

/// [`hub`] `since` its seed was made, keeping its views in [`SlowViews`]
/// that take 2 seconds each, its kit opened by [`ask`].
async fn slow_opened_hub(
    since: domain::SignedDuration,
) -> (HubPairing, Arc<SlowViews>, Arc<crate::fakes::FakeClock>) {
    let (pairing, clock) = hub(since, None).await;
    let views = Arc::new(SlowViews {
        kept: crate::fakes::InMemoryKitViews::default(),
        clock: clock.clone(),
        by: domain::SignedDuration::from_secs(2),
    });
    let pairing = pairing.with_kit_views(views.clone());
    pairing.recovery_kit_asked(ask()).await.unwrap();
    (pairing, views, clock)
}

/// The 7 days are read again once the Download's view is recorded: a
/// Download asked for in their last second, whose view took longer, makes
/// no file, and its view is told.
#[tokio::test]
async fn the_seven_days_are_read_again_just_before_the_download() {
    let five_seconds_left =
        domain::fleet::KIT_IN_BROWSER_FOR - domain::SignedDuration::from_secs(5);
    let (pairing, views, clock) = slow_opened_hub(five_seconds_left).await;
    clock.advance(domain::SignedDuration::from_secs(2));
    assert_eq!(
        pairing.recovery_kit_downloaded(download(1)).await,
        Err(KitAskRefused::CommandOnly)
    );
    assert_eq!(views.untold().await.map(|untold| untold.len()), Ok(2));
}

/// The opening is read again once the Download's view is recorded: a
/// Download asked for in the opening's last second, whose view took
/// longer, makes no file, and its view is told.
#[tokio::test]
async fn the_opening_is_read_again_just_before_the_download() {
    let (pairing, views, clock) = slow_opened_hub(domain::SignedDuration::ZERO).await;
    clock.advance(domain::fleet::KIT_OPENED_FOR - domain::SignedDuration::from_secs(1));
    assert_eq!(
        pairing.recovery_kit_downloaded(download(1)).await,
        Err(KitAskRefused::NotOpened)
    );
    assert_eq!(views.untold().await.map(|untold| untold.len()), Ok(2));
}

/// Draws given in turn: the last again once they run out.
struct Draws(std::sync::Mutex<Vec<u64>>);

impl Draws {
    fn of(draws: &[u64]) -> Arc<Self> {
        let mut draws = draws.to_vec();
        draws.reverse();
        Arc::new(Self(std::sync::Mutex::new(draws)))
    }
}

impl Random for Draws {
    fn draw(&self) -> domain::execution::next_run::RandomDraw {
        let mut draws = self.0.lock().unwrap();
        let draw = if draws.len() > 1 {
            draws.pop().unwrap()
        } else {
            draws[0]
        };
        domain::execution::next_run::RandomDraw::new(draw)
    }

    fn token(&self) -> Result<[u8; domain::access::TOKEN_BYTES], crate::ports::RandomUnavailable> {
        Ok([7; domain::access::TOKEN_BYTES])
    }
}

/// The draw that picks group `number`.
fn draw_of(number: u64) -> u64 {
    (u64::MAX / 13) * (number - 1) + 13
}

/// A hub with sign-in on, keeping its views, whose groups come from
/// `draws`; and its identity, views and clock.
async fn confirming_hub(
    draws: Arc<Draws>,
) -> (
    HubPairing,
    Arc<crate::fakes::InMemoryIdentity>,
    Arc<crate::fakes::InMemoryKitViews>,
    Arc<crate::fakes::FakeClock>,
) {
    confirming_hub_over(
        draws,
        Arc::new(crate::fakes::InMemoryAdminPassword::with(PASSWORD)),
    )
    .await
}

/// [`confirming_hub`] whose admin password is checked by `password`.
async fn confirming_hub_over(
    draws: Arc<Draws>,
    password: Arc<dyn crate::ports::AdminPassword>,
) -> (
    HubPairing,
    Arc<crate::fakes::InMemoryIdentity>,
    Arc<crate::fakes::InMemoryKitViews>,
    Arc<crate::fakes::FakeClock>,
) {
    let clock = Arc::new(crate::fakes::FakeClock::new(start()));
    let identity = Arc::new(crate::fakes::InMemoryIdentity::default());
    identity.keeps_at(start());
    let access = crate::access::Access::new(
        password,
        Arc::new(crate::fakes::SeededRandom::new(3)),
        clock.clone(),
        Arc::new(crate::fakes::InMemoryApiTokenStore::new()),
        Arc::new(crate::fakes::InMemorySessionStore::new()),
    );
    let views = Arc::new(crate::fakes::InMemoryKitViews::default());
    let pairing = HubPairing::new(
        Arc::new(crate::fakes::InMemoryAgentRegistry::new()),
        identity.clone(),
        Arc::new(crate::fakes::FakeSigning),
        draws,
        clock.clone(),
        "0.5.0-hub".to_owned(),
    )
    .with_access(Arc::new(access))
    .with_kit_views(views.clone());
    pairing.keys().await.unwrap();
    (pairing, identity, views, clock)
}

fn session(byte: u8) -> Token {
    Token::from_bytes([byte; domain::access::TOKEN_BYTES])
}

fn group_ask(byte: u8) -> KitGroupAsk {
    KitGroupAsk {
        hybrid: true,
        session: Some(session(byte)),
    }
}

const PEER: IpAddr = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 9));

fn confirmation(byte: u8, password: &str, group: &str) -> KitConfirmation {
    KitConfirmation {
        peer: PEER,
        hybrid: true,
        session: Some(session(byte)),
        confirmation: StepUpConfirmation::parse(password.to_owned()).ok(),
        group: TypedGroup::parse(group.to_owned()),
    }
}

/// Group `number` of the seed `identity` holds, as the kit shows it.
async fn group_of(identity: &crate::fakes::InMemoryIdentity, number: u8) -> String {
    let seed = identity
        .seed(SeedFile::RecoverySeed)
        .await
        .unwrap()
        .unwrap();
    SeedText::of(&seed)
        .group(SeedGroup::new(number).unwrap())
        .to_owned()
}

/// A group other than group `number`, of four Crockford characters.
async fn not_group_of(identity: &crate::fakes::InMemoryIdentity, number: u8) -> String {
    let right = group_of(identity, number).await;
    if right == "ZZZZ" {
        "0000".to_owned()
    } else {
        "ZZZZ".to_owned()
    }
}

#[test]
fn an_ask_or_a_confirmation_never_shows_its_session_password_or_group_in_debug() {
    let ask = format!("{:?}", group_ask(1));
    assert!(
        ask.contains("KitGroupAsk") && ask.contains("hybrid"),
        "{ask}"
    );
    assert!(!ask.contains("Token("), "{ask}");
    let canary = "canary-admin-pass";
    let shown = format!("{:?}", confirmation(1, canary, "QX7Z"));
    assert!(
        shown.contains("KitConfirmation") && shown.contains("192.0.2.9"),
        "{shown}"
    );
    assert!(
        !shown.contains(canary) && !shown.contains("QX7Z"),
        "{shown}"
    );
}

/// The group asked for is the hub's draw over all 13, kept per session, and
/// a new ask of the same session asks for a new one.
#[tokio::test]
async fn the_group_asked_for_is_drawn_and_kept_per_session() {
    let (pairing, ..) = confirming_hub(Draws::of(&[draw_of(7), draw_of(13), draw_of(1)])).await;
    assert_eq!(
        pairing
            .kit_group_asked(group_ask(1))
            .await
            .map(SeedGroup::number),
        Ok(7)
    );
    assert_eq!(
        pairing
            .kit_group_asked(group_ask(2))
            .await
            .map(SeedGroup::number),
        Ok(13)
    );
    assert_eq!(
        pairing
            .kit_group_asked(group_ask(1))
            .await
            .map(SeedGroup::number),
        Ok(1)
    );
    let now = pairing.clock.now();
    let mut groups = pairing.kit_groups();
    assert_eq!(
        groups.of(&session(1).digest(), now).map(SeedGroup::number),
        Some(1)
    );
    assert_eq!(
        groups.of(&session(2).digest(), now).map(SeedGroup::number),
        Some(13)
    );
}

/// The group is asked only where the kit's page may be used, and only
/// while the hub holds the seed; the 7 days don't count, since the ask
/// shows no seed.
#[tokio::test]
async fn a_group_is_asked_with_sign_in_on_a_protected_connection_while_the_seed_stands() {
    let (pairing, identity, _, clock) = confirming_hub(Draws::of(&[draw_of(4)])).await;
    let no_session = KitGroupAsk {
        hybrid: true,
        session: None,
    };
    let classical = KitGroupAsk {
        hybrid: false,
        session: Some(session(1)),
    };
    for ask in [no_session, classical] {
        assert_eq!(
            pairing.kit_group_asked(ask).await,
            Err(KitAskRefused::CommandOnly)
        );
    }
    clock.advance(domain::fleet::KIT_IN_BROWSER_FOR);
    assert_eq!(
        pairing
            .kit_group_asked(group_ask(1))
            .await
            .map(SeedGroup::number),
        Ok(4)
    );
    identity.forget_recovery_seed().await.unwrap();
    assert_eq!(
        pairing.kit_group_asked(group_ask(1)).await,
        Err(KitAskRefused::NoSeed)
    );
    let off = HubPairing::new(
        Arc::new(crate::fakes::InMemoryAgentRegistry::new()),
        Arc::new(crate::fakes::InMemoryIdentity::default()),
        Arc::new(crate::fakes::FakeSigning),
        Draws::of(&[draw_of(4)]),
        clock.clone(),
        "0.5.0-hub".to_owned(),
    );
    off.keys().await.unwrap();
    assert_eq!(
        off.kit_group_asked(group_ask(1)).await,
        Err(KitAskRefused::CommandOnly)
    );
}

/// The right group, with the password, after the 7 days too, records the
/// confirmation and then deletes the seed; the kit and a new ask then
/// have no seed.
#[tokio::test]
async fn the_right_group_with_the_password_deletes_the_seed() {
    let (pairing, identity, views, clock) = confirming_hub(Draws::of(&[draw_of(7)])).await;
    clock.advance(domain::SignedDuration::from_hours(8 * 24));
    pairing.kit_group_asked(group_ask(1)).await.unwrap();
    let right = group_of(&identity, 7).await.to_lowercase();
    assert_eq!(
        pairing
            .recovery_kit_confirmed(confirmation(1, PASSWORD, &right))
            .await,
        Ok(())
    );
    assert!(
        matches!(identity.seed(SeedFile::RecoverySeed).await, Ok(None)),
        "the seed file is gone"
    );
    assert_eq!(
        views.untold().await,
        Ok(vec![KitView {
            act: KitAct::Confirmed,
            way: KitWay::Page,
            at: clock.now(),
            viewer: KitViewer::Admin,
            peer: Some(PEER),
        }])
    );
    assert_eq!(views.last().await, Ok(None), "a confirmation is no view");
    assert_eq!(
        pairing.kit_group_asked(group_ask(1)).await,
        Err(KitAskRefused::NoSeed)
    );
    assert_eq!(
        pairing
            .recovery_kit_confirmed(confirmation(1, PASSWORD, &right))
            .await,
        Err(KitConfirmRefused::Kit(KitAskRefused::NoSeed))
    );
}

/// The group is the one the hub asked this session for: another group of
/// the seed, the right group for another session, or one with no ask, or
/// one whose ask lapsed, confirms nothing.
#[tokio::test]
async fn only_the_group_this_session_was_asked_for_confirms_the_kit() {
    let (pairing, identity, views, clock) =
        confirming_hub(Draws::of(&[draw_of(7), draw_of(2)])).await;
    pairing.kit_group_asked(group_ask(1)).await.unwrap();
    pairing.kit_group_asked(group_ask(2)).await.unwrap();
    let seventh = group_of(&identity, 7).await;
    let second = group_of(&identity, 2).await;
    assert_eq!(
        pairing
            .recovery_kit_confirmed(confirmation(3, PASSWORD, &seventh))
            .await,
        Err(KitConfirmRefused::NotAsked)
    );
    if seventh != second {
        assert_eq!(
            pairing
                .recovery_kit_confirmed(confirmation(2, PASSWORD, &seventh))
                .await,
            Err(KitConfirmRefused::WrongGroup)
        );
    }
    clock.advance(domain::fleet::KIT_GROUP_ASKED_FOR);
    assert_eq!(
        pairing
            .recovery_kit_confirmed(confirmation(1, PASSWORD, &seventh))
            .await,
        Err(KitConfirmRefused::NotAsked)
    );
    assert!(
        identity
            .seed(SeedFile::RecoverySeed)
            .await
            .unwrap()
            .is_some()
    );
    assert_eq!(views.untold().await, Ok(vec![]));
}

/// A wrong group deletes nothing and counts against the address's sign-in
/// waits as a wrong password does, never starting them over; a wrong
/// password confirms nothing, whatever the group.
#[tokio::test]
async fn a_wrong_group_deletes_nothing_and_shares_the_sign_in_waits() {
    let (pairing, identity, views, clock) = confirming_hub(Draws::of(&[draw_of(7)])).await;
    pairing.kit_group_asked(group_ask(1)).await.unwrap();
    let right = group_of(&identity, 7).await;
    let wrong = not_group_of(&identity, 7).await;
    let step_up = |refused| Err(KitConfirmRefused::Kit(KitAskRefused::Asked(refused)));
    assert_eq!(
        pairing
            .recovery_kit_confirmed(confirmation(1, "not-it", &right))
            .await,
        step_up(TokenAskRefused::StepUpFailed)
    );
    clock.advance(domain::SignedDuration::from_secs(1));
    assert_eq!(
        pairing
            .recovery_kit_confirmed(confirmation(1, PASSWORD, &wrong))
            .await,
        Err(KitConfirmRefused::WrongGroup)
    );
    clock.advance(domain::SignedDuration::from_secs(1));
    assert_eq!(
        pairing
            .recovery_kit_confirmed(confirmation(1, PASSWORD, &right))
            .await,
        step_up(TokenAskRefused::StepUpWait { seconds: 1 }),
        "the wrong group made the second failure in a row, a 2-second wait"
    );
    let too_long = KitConfirmation {
        group: None,
        ..confirmation(1, PASSWORD, "")
    };
    clock.advance(domain::SignedDuration::from_secs(1));
    assert_eq!(
        pairing.recovery_kit_confirmed(too_long).await,
        Err(KitConfirmRefused::WrongGroup)
    );
    let nothing_typed = KitConfirmation {
        confirmation: None,
        ..confirmation(1, PASSWORD, &right)
    };
    clock.advance(domain::SignedDuration::from_secs(4));
    assert_eq!(
        pairing.recovery_kit_confirmed(nothing_typed).await,
        step_up(TokenAskRefused::StepUpFailed)
    );
    assert!(
        identity
            .seed(SeedFile::RecoverySeed)
            .await
            .unwrap()
            .is_some()
    );
    assert_eq!(views.untold().await, Ok(vec![]));
    assert_eq!(
        pairing
            .recovery_kit_confirmed(confirmation(1, PASSWORD, &right))
            .await,
        Ok(())
    );
}

/// The page's rules refuse the confirmation before the step-up, so a
/// wrong password counts nothing against the waits; the 7 days don't.
#[tokio::test]
async fn the_confirmation_is_the_commands_alone_without_sign_in_or_the_hybrid() {
    let (pairing, identity, _, _) = confirming_hub(Draws::of(&[draw_of(7)])).await;
    pairing.kit_group_asked(group_ask(1)).await.unwrap();
    let right = group_of(&identity, 7).await;
    for _ in 0..3 {
        let classical = KitConfirmation {
            hybrid: false,
            ..confirmation(1, "not-it", &right)
        };
        assert_eq!(
            pairing.recovery_kit_confirmed(classical).await,
            Err(KitConfirmRefused::Kit(KitAskRefused::CommandOnly))
        );
        let no_session = KitConfirmation {
            session: None,
            ..confirmation(1, "not-it", &right)
        };
        assert_eq!(
            pairing.recovery_kit_confirmed(no_session).await,
            Err(KitConfirmRefused::Kit(KitAskRefused::CommandOnly))
        );
    }
    assert_eq!(
        pairing
            .recovery_kit_confirmed(confirmation(1, PASSWORD, &right))
            .await,
        Ok(()),
        "no wait was counted"
    );
}

/// A confirmation that can't be recorded deletes nothing, on the page and
/// by the command.
#[tokio::test]
async fn a_confirmation_that_cant_be_recorded_deletes_nothing() {
    let (pairing, identity, views, clock) = confirming_hub(Draws::of(&[draw_of(7)])).await;
    pairing.kit_group_asked(group_ask(1)).await.unwrap();
    let right = group_of(&identity, 7).await;
    views.refuse_writes(Some(KitViewsError::Damaged));
    assert_eq!(
        pairing
            .recovery_kit_confirmed(confirmation(1, PASSWORD, &right))
            .await,
        Err(KitConfirmRefused::Kit(refused_by_views(
            KitViewsError::Damaged
        )))
    );
    let command = RecoveryKitCommand::new(
        identity.clone(),
        Arc::new(crate::fakes::FakeSigning),
        clock,
        views.clone(),
        Draws::of(&[draw_of(7)]),
    );
    let group = command.group_to_ask().await.unwrap();
    assert_eq!(
        command
            .confirm(
                OsUserName::parse("nick").unwrap(),
                group,
                &TypedGroup::parse(right).unwrap()
            )
            .await,
        Err(KitConfirmRefused::Kit(refused_by_views(
            KitViewsError::Damaged
        )))
    );
    assert!(
        identity
            .seed(SeedFile::RecoverySeed)
            .await
            .unwrap()
            .is_some()
    );
}

/// `--confirm` asks for the group the hub draws, deletes the seed on the
/// right one, recorded as the user's, and changes nothing on a wrong one;
/// it says when the machine isn't a hub, and when the kit was confirmed.
#[tokio::test]
async fn the_command_confirms_the_kit_with_the_group_it_drew() {
    let (pairing, identity, views, clock) = confirming_hub(Draws::of(&[draw_of(1)])).await;
    let command = RecoveryKitCommand::new(
        identity.clone(),
        Arc::new(crate::fakes::FakeSigning),
        clock.clone(),
        views.clone(),
        Draws::of(&[draw_of(13), draw_of(5)]),
    );
    let nick = || OsUserName::parse("nick").unwrap();
    let thirteenth = command.group_to_ask().await.unwrap();
    assert_eq!(thirteenth.number(), 13);
    let wrong = not_group_of(&identity, 13).await;
    assert_eq!(
        command
            .confirm(nick(), thirteenth, &TypedGroup::parse(wrong).unwrap())
            .await,
        Err(KitConfirmRefused::WrongGroup)
    );
    assert_eq!(views.untold().await, Ok(vec![]));
    let fifth = command.group_to_ask().await.unwrap();
    assert_eq!(fifth.number(), 5);
    let right = format!(" {} ", group_of(&identity, 5).await.to_lowercase());
    assert_eq!(
        command
            .confirm(nick(), fifth, &TypedGroup::parse(right.clone()).unwrap())
            .await,
        Ok(())
    );
    assert!(
        matches!(identity.seed(SeedFile::RecoverySeed).await, Ok(None)),
        "the seed file is gone"
    );
    assert_eq!(
        views.untold().await,
        Ok(vec![KitView {
            act: KitAct::Confirmed,
            way: KitWay::Command,
            at: clock.now(),
            viewer: KitViewer::OsUser(nick()),
            peer: None,
        }])
    );
    assert_eq!(command.group_to_ask().await, Err(KitAskRefused::NoSeed));
    assert_eq!(
        command
            .confirm(nick(), fifth, &TypedGroup::parse(right).unwrap())
            .await,
        Err(KitConfirmRefused::Kit(KitAskRefused::NoSeed))
    );
    assert_eq!(
        pairing.recovery_kit_asked(ask()).await.err(),
        Some(KitAskRefused::NoSeed)
    );
    let not_a_hub = RecoveryKitCommand::new(
        Arc::new(crate::fakes::InMemoryIdentity::default()),
        Arc::new(crate::fakes::FakeSigning),
        clock,
        views,
        Draws::of(&[draw_of(5)]),
    );
    assert_eq!(
        not_a_hub.group_to_ask().await,
        Err(KitAskRefused::from(HubPairingError::KeyMissing {
            file: KeyFile::HubKey,
        }))
    );
}

/// The confirmation a page made with `peer` at `at`.
fn page_confirmation(at: Timestamp) -> KitView {
    KitView {
        act: KitAct::Confirmed,
        way: KitWay::Page,
        at,
        viewer: KitViewer::Admin,
        peer: Some(PEER),
    }
}

/// A right password at sign-in starts the address's waits over but not
/// the page's count of wrong groups: after 5, the page refuses the right
/// group, and asks for none, until the hub restarts, while the command
/// still confirms the kit.
#[tokio::test]
async fn five_wrong_groups_leave_the_confirmation_to_the_command() {
    let (pairing, identity, views, clock) = confirming_hub(Draws::of(&[draw_of(7)])).await;
    let right = group_of(&identity, 7).await;
    let wrong = not_group_of(&identity, 7).await;
    let access = pairing.access.clone().unwrap();
    let password = StepUpConfirmation::parse(PASSWORD.to_owned()).unwrap();
    for attempt in 1..=domain::fleet::MAX_WRONG_KIT_GROUPS {
        pairing.kit_group_asked(group_ask(1)).await.unwrap();
        assert_eq!(
            pairing
                .recovery_kit_confirmed(confirmation(1, PASSWORD, &wrong))
                .await,
            Err(KitConfirmRefused::WrongGroup),
            "{attempt}"
        );
        clock.advance(domain::SignedDuration::from_secs(1));
        access
            .sign_in(PEER, password.as_password(), false, true)
            .await
            .unwrap();
    }
    let command_only = Err(KitConfirmRefused::Kit(KitAskRefused::CommandOnly));
    assert_eq!(
        pairing
            .recovery_kit_confirmed(confirmation(1, PASSWORD, &right))
            .await,
        command_only
    );
    assert_eq!(
        pairing.kit_group_asked(group_ask(2)).await,
        Err(KitAskRefused::CommandOnly)
    );
    assert!(
        identity
            .seed(SeedFile::RecoverySeed)
            .await
            .unwrap()
            .is_some()
    );
    let command = RecoveryKitCommand::new(
        identity.clone(),
        Arc::new(crate::fakes::FakeSigning),
        clock,
        views,
        Draws::of(&[draw_of(7)]),
    );
    let group = command.group_to_ask().await.unwrap();
    assert_eq!(
        command
            .confirm(
                OsUserName::parse("nick").unwrap(),
                group,
                &TypedGroup::parse(right).unwrap()
            )
            .await,
        Ok(())
    );
}

/// A confirmation recorded whose seed can't be deleted is refused, and
/// isn't due to be told while the seed file stands; confirmed again once
/// the seed can be deleted, it is recorded once and then due.
#[tokio::test]
async fn a_confirmation_whose_seed_cant_be_deleted_is_refused_and_told_once_it_is() {
    let (pairing, identity, views, _) = confirming_hub(Draws::of(&[draw_of(7)])).await;
    let right = group_of(&identity, 7).await;
    let refused = crate::ports::IdentityError::Unavailable {
        file: KeyFile::RecoverySeed,
        detail: "Operation not permitted".to_owned(),
    };
    identity.refuse_forget(Some(refused.clone()));
    pairing.kit_group_asked(group_ask(1)).await.unwrap();
    let first_at = pairing.clock.now();
    assert_eq!(
        pairing
            .recovery_kit_confirmed(confirmation(1, PASSWORD, &right))
            .await,
        Err(KitConfirmRefused::from(HubPairingError::Identity(refused)))
    );
    assert!(
        identity
            .seed(SeedFile::RecoverySeed)
            .await
            .unwrap()
            .is_some()
    );
    assert_eq!(views.untold().await, Ok(vec![page_confirmation(first_at)]));
    assert_eq!(pairing.kit_views_due().await, Ok(vec![]));
    identity.refuse_forget(None);
    pairing.kit_group_asked(group_ask(1)).await.unwrap();
    assert_eq!(
        pairing
            .recovery_kit_confirmed(confirmation(1, PASSWORD, &right))
            .await,
        Ok(())
    );
    assert!(matches!(
        identity.seed(SeedFile::RecoverySeed).await,
        Ok(None)
    ));
    assert_eq!(
        pairing.kit_views_due().await,
        Ok(vec![page_confirmation(first_at)]),
        "recorded once, and due now that the seed is gone"
    );
}

/// An admin password whose check waits, once `entered` is notified, until
/// `go` is.
struct GatedPassword {
    kept: crate::fakes::InMemoryAdminPassword,
    entered: tokio::sync::Notify,
    go: tokio::sync::Notify,
}

#[async_trait::async_trait]
impl crate::ports::AdminPassword for GatedPassword {
    async fn verify(
        &self,
        attempt: &domain::access::Password,
    ) -> Result<bool, crate::ports::AdminPasswordError> {
        self.entered.notify_one();
        self.go.notified().await;
        self.kept.verify(attempt).await
    }

    async fn set(
        &self,
        password: &domain::access::Password,
    ) -> Result<(), crate::ports::AdminPasswordError> {
        self.kept.set(password).await
    }

    fn fingerprint(
        &self,
    ) -> Result<domain::access::PasswordFingerprint, crate::ports::AdminPasswordError> {
        self.kept.fingerprint()
    }
}

/// A group typed back answers the ask it was typed for: a new ask of the
/// session while the password is checked leaves the answer to the old one
/// confirming nothing, and the page asks again.
#[tokio::test]
async fn an_answer_to_an_ask_made_again_while_it_was_checked_confirms_nothing() {
    let password = Arc::new(GatedPassword {
        kept: crate::fakes::InMemoryAdminPassword::with(PASSWORD),
        entered: tokio::sync::Notify::new(),
        go: tokio::sync::Notify::new(),
    });
    let (pairing, identity, views, _) =
        confirming_hub_over(Draws::of(&[draw_of(7), draw_of(2)]), password.clone()).await;
    pairing.kit_group_asked(group_ask(1)).await.unwrap();
    let seventh = group_of(&identity, 7).await;
    let asked_again = async {
        // Bounded, so a confirmation that never checks the password fails
        // the test rather than hanging it.
        let _ = tokio::time::timeout(
            std::time::Duration::from_secs(5),
            password.entered.notified(),
        )
        .await;
        let again = pairing.kit_group_asked(group_ask(1)).await;
        password.go.notify_one();
        again
    };
    let (confirmed, again) = tokio::join!(
        pairing.recovery_kit_confirmed(confirmation(1, PASSWORD, &seventh)),
        asked_again
    );
    assert_eq!(again.map(SeedGroup::number), Ok(2));
    assert_eq!(confirmed, Err(KitConfirmRefused::NotAsked));
    assert!(
        identity
            .seed(SeedFile::RecoverySeed)
            .await
            .unwrap()
            .is_some()
    );
    assert_eq!(views.untold().await, Ok(vec![]));
}

/// Two confirmations at once, by the command and by another, record one
/// confirmation, which is told once; both say the kit is confirmed.
#[tokio::test]
async fn two_confirmations_at_once_record_one() {
    let (_, identity, _, clock) = confirming_hub(Draws::of(&[draw_of(7)])).await;
    let views = Arc::new(SlowViews {
        kept: crate::fakes::InMemoryKitViews::default(),
        clock: clock.clone(),
        by: domain::SignedDuration::ZERO,
    });
    let command = RecoveryKitCommand::new(
        identity.clone(),
        Arc::new(crate::fakes::FakeSigning),
        clock.clone(),
        views.clone(),
        Draws::of(&[draw_of(7)]),
    );
    let group = command.group_to_ask().await.unwrap();
    let typed = TypedGroup::parse(group_of(&identity, 7).await).unwrap();
    let nick = || OsUserName::parse("nick").unwrap();
    let (first, second) = tokio::join!(
        command.confirm(nick(), group, &typed),
        command.confirm(nick(), group, &typed)
    );
    assert_eq!((first, second), (Ok(()), Ok(())));
    assert!(matches!(
        identity.seed(SeedFile::RecoverySeed).await,
        Ok(None)
    ));
    assert_eq!(
        views.untold().await.map(|untold| untold.len()),
        Ok(1),
        "one confirmation is recorded"
    );
}

/// A hub whose recovery 1 was kept and then cut short before its seeds took
/// their files' places: the key files, the recovery kept, the recovery seed
/// it replaced, and the kit's command over them.
async fn recovered_but_not_finished() -> (
    Arc<crate::fakes::InMemoryIdentity>,
    domain::fleet::Recovery,
    SigningSeed,
    RecoveryKitCommand,
) {
    let clock = Arc::new(crate::fakes::FakeClock::new(start()));
    let identity = Arc::new(crate::fakes::InMemoryIdentity::default());
    identity.keeps_at(start());
    let views = Arc::new(crate::fakes::InMemoryKitViews::default());
    let old = SigningSeed::from_bytes([2; 32]);
    identity
        .keep_seed(SeedFile::HubKey, SigningSeed::from_bytes([1; 32]))
        .await
        .unwrap();
    identity
        .keep_seed(SeedFile::RecoverySeed, old.clone())
        .await
        .unwrap();
    identity
        .keep_recovery_key(crate::fakes::FakeSigning.public_key(&old).unwrap())
        .await
        .unwrap();
    identity.refuse_promote(Some(crate::ports::IdentityError::Damaged {
        file: KeyFile::HubKey,
    }));
    let recovered = crate::pairing::HubRecovery::new(
        identity.clone(),
        Arc::new(crate::fakes::FakeSigning),
        clock.clone(),
        views.clone(),
        Arc::new(crate::fakes::SeededRandom::new(5)),
        Arc::new(crate::fakes::FakeThisMachine::new(Some("hub")).with_recorded("hub")),
    )
    .recover(old.clone(), OsUserName::parse("nick").unwrap())
    .await;
    assert!(
        matches!(
            recovered,
            Err(crate::pairing::RecoverRefused::KeptNotFinished(_))
        ),
        "{recovered:?}"
    );
    identity.refuse_promote(None);
    let recovery = identity.recoveries().await.unwrap().last().unwrap().clone();
    let command = RecoveryKitCommand::new(
        identity.clone(),
        Arc::new(crate::fakes::FakeSigning),
        clock,
        views,
        Arc::new(crate::fakes::SeededRandom::new(1)),
    );
    (identity, recovery, old, command)
}

/// The recovery seed `identity` holds makes `key`, and none is staged.
async fn holds_recovery_seed_of(
    identity: &crate::fakes::InMemoryIdentity,
    key: &domain::fleet::PublicKey,
) {
    let seed = identity
        .seed(SeedFile::RecoverySeed)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        crate::fakes::FakeSigning.public_key(&seed).as_ref(),
        Ok(key)
    );
    assert!(matches!(
        identity.staged_seed(SeedFile::RecoverySeed).await,
        Ok(None)
    ));
}

/// The command shows the kit of a recovery cut short once it was kept, never
/// the seed it replaced under its number.
#[tokio::test]
async fn the_kit_shown_after_a_recovery_cut_short_is_the_new_seeds() {
    let (identity, recovery, _, command) = recovered_but_not_finished().await;
    let kit = command
        .show(OsUserName::parse("nick").unwrap())
        .await
        .unwrap();
    assert_eq!(kit.recovery_number, 1);
    assert_eq!(
        kit.recovery_key,
        Fingerprint::of_key(&recovery.new_recovery_key)
    );
    assert_eq!(kit.hub_key, Fingerprint::of_key(&recovery.new_hub_key));
    holds_recovery_seed_of(&identity, &recovery.new_recovery_key).await;
}

/// The group `--confirm` asks for is the new seed's: asking finishes a
/// recovery cut short first.
#[tokio::test]
async fn the_group_asked_after_a_recovery_cut_short_is_the_new_seeds() {
    let (identity, recovery, _, command) = recovered_but_not_finished().await;
    command.group_to_ask().await.unwrap();
    holds_recovery_seed_of(&identity, &recovery.new_recovery_key).await;
}

/// A group of the seed a recovery replaced doesn't confirm the kit, even
/// when the recovery was cut short once it was kept, and deletes nothing.
#[tokio::test]
async fn the_old_seeds_group_confirms_nothing_after_a_recovery_cut_short() {
    let (identity, recovery, old, command) = recovered_but_not_finished().await;
    let group = SeedGroup::new(1).unwrap();
    let typed = TypedGroup::parse(SeedText::of(&old).group(group).to_owned()).unwrap();
    assert_eq!(
        command
            .confirm(OsUserName::parse("nick").unwrap(), group, &typed)
            .await,
        Err(KitConfirmRefused::WrongGroup)
    );
    holds_recovery_seed_of(&identity, &recovery.new_recovery_key).await;
}

/// The keys a pairing token is signed with are the ones a recovery cut short
/// once it was kept handed over to.
#[tokio::test]
async fn the_keys_after_a_recovery_cut_short_are_the_new_ones() {
    let (identity, recovery, _, _) = recovered_but_not_finished().await;
    let pairing = HubPairing::new(
        Arc::new(crate::fakes::InMemoryAgentRegistry::new()),
        identity,
        Arc::new(crate::fakes::FakeSigning),
        Arc::new(crate::fakes::SeededRandom::new(1)),
        Arc::new(crate::fakes::FakeClock::new(start())),
        "0.5.0-hub".to_owned(),
    );
    let keys = pairing.keys().await.unwrap();
    assert_eq!(*keys.key(), recovery.new_hub_key);
    assert_eq!(*keys.recovery_key(), recovery.new_recovery_key);
}

/// A `hub-recoveries` that can't be read shows no kit on the page and
/// records no view of one.
#[tokio::test]
async fn damaged_recoveries_record_no_view() {
    let views = Arc::new(crate::fakes::InMemoryKitViews::default());
    let clock = Arc::new(crate::fakes::FakeClock::new(start()));
    let identity = Arc::new(crate::fakes::InMemoryIdentity::default());
    identity.keeps_at(start());
    let access = crate::access::Access::new(
        Arc::new(crate::fakes::InMemoryAdminPassword::with(PASSWORD)),
        Arc::new(crate::fakes::SeededRandom::new(3)),
        clock.clone(),
        Arc::new(crate::fakes::InMemoryApiTokenStore::new()),
        Arc::new(crate::fakes::InMemorySessionStore::new()),
    );
    let pairing = HubPairing::new(
        Arc::new(crate::fakes::InMemoryAgentRegistry::new()),
        identity.clone(),
        Arc::new(crate::fakes::FakeSigning),
        Arc::new(crate::fakes::SeededRandom::new(1)),
        clock,
        "0.5.0-hub".to_owned(),
    )
    .with_access(Arc::new(access))
    .with_kit_views(views.clone());
    pairing.keys().await.unwrap();
    let damaged = crate::ports::IdentityError::Damaged {
        file: KeyFile::HubRecoveries,
    };
    // The step-up reads the hub's keys, which reads it once whole.
    identity.refuse_recoveries(Some((1, damaged.clone())));
    assert_eq!(
        pairing.recovery_kit_asked(ask()).await.err(),
        Some(KitAskRefused::from(HubPairingError::Identity(damaged)))
    );
    assert_eq!(views.last().await, Ok(None));
}

/// How the kit stands for its page: it waits while the hub holds the seed;
/// the page shows it only with sign-in on, over a connection that may carry
/// it, until its seventh day ends, and confirms it after that too, until
/// the page has taken its wrong groups; the last view is named. Once the
/// seed is gone, nothing waits and the page offers neither.
#[tokio::test]
async fn the_kits_state_says_what_its_page_may_do() {
    let views = Arc::new(crate::fakes::InMemoryKitViews::default());
    let (pairing, clock) = hub(domain::SignedDuration::ZERO, Some(views.clone())).await;
    let state = |shown, confirms, last_view| KitState {
        shown,
        confirms,
        last_view,
        views_damaged: false,
    };
    assert_eq!(
        pairing.recovery_kit_state(true).await,
        Ok(state(KitShown::Here, true, None))
    );
    assert_eq!(
        pairing.recovery_kit_state(false).await,
        Ok(state(KitShown::Connection, false, None))
    );
    pairing.recovery_kit_asked(ask()).await.unwrap();
    let viewed = KitView {
        act: KitAct::Viewed,
        way: KitWay::Page,
        at: clock.now(),
        viewer: KitViewer::Admin,
        peer: Some(IpAddr::V4(Ipv4Addr::LOCALHOST)),
    };
    clock.advance(domain::fleet::KIT_IN_BROWSER_FOR - domain::SignedDuration::from_secs(1));
    assert_eq!(
        pairing.recovery_kit_state(true).await,
        Ok(state(KitShown::Here, true, Some(viewed.clone())))
    );
    clock.advance(domain::SignedDuration::from_secs(1));
    assert_eq!(
        pairing.recovery_kit_state(true).await,
        Ok(state(KitShown::Lapsed, true, Some(viewed.clone())))
    );
    for _ in 0..domain::fleet::MAX_WRONG_KIT_GROUPS {
        pairing.kit_groups().wrong_group();
    }
    assert_eq!(
        pairing.recovery_kit_state(true).await,
        Ok(state(KitShown::Lapsed, false, Some(viewed.clone())))
    );
    pairing.identity.forget_recovery_seed().await.unwrap();
    assert_eq!(
        pairing.recovery_kit_state(true).await,
        Ok(state(KitShown::Confirmed, false, Some(viewed)))
    );
}

/// With sign-in off the kit waits, and only the command shows or confirms
/// it; a seed whose time is after the hub's clock isn't shown in a browser.
#[tokio::test]
async fn with_sign_in_off_or_a_seed_from_the_future_the_page_shows_no_kit() {
    let clock = Arc::new(crate::fakes::FakeClock::new(start()));
    let identity = Arc::new(crate::fakes::InMemoryIdentity::default());
    identity.keeps_at(start());
    let off = HubPairing::new(
        Arc::new(crate::fakes::InMemoryAgentRegistry::new()),
        identity,
        Arc::new(crate::fakes::FakeSigning),
        Arc::new(crate::fakes::SeededRandom::new(1)),
        clock.clone(),
        "0.5.0-hub".to_owned(),
    )
    .with_kit_views(Arc::new(crate::fakes::InMemoryKitViews::default()));
    off.keys().await.unwrap();
    assert_eq!(
        off.recovery_kit_state(true).await,
        Ok(KitState {
            shown: KitShown::SignInOff,
            confirms: false,
            last_view: None,
            views_damaged: false,
        })
    );
    let (on, clock) = hub(domain::SignedDuration::ZERO, None).await;
    clock.set_back(domain::SignedDuration::from_secs(1));
    assert_eq!(
        on.recovery_kit_state(true).await,
        Ok(KitState {
            shown: KitShown::Lapsed,
            confirms: true,
            last_view: None,
            views_damaged: false,
        })
    );
}

/// Views that can't be read, as a damaged file or a refusing disk leaves
/// them.
struct UnreadViews(KitViewsError);

#[async_trait::async_trait]
impl KitViews for UnreadViews {
    async fn record(&self, _view: KitView) -> Result<(), KitViewsError> {
        Err(self.0.clone())
    }

    async fn untold(&self) -> Result<Vec<KitView>, KitViewsError> {
        Err(self.0.clone())
    }

    async fn told(&self, _views: &[KitView]) -> Result<(), KitViewsError> {
        Err(self.0.clone())
    }

    async fn last(&self) -> Result<Option<KitView>, KitViewsError> {
        Err(self.0.clone())
    }

    async fn held(&self) -> Result<Box<dyn crate::ports::HeldKitViews + '_>, KitViewsError> {
        Err(self.0.clone())
    }
}

/// A damaged file of views hides neither that the kit waits nor what the
/// page may do: the state says the views can't be read, so the page says
/// to move the file aside. A disk that refuses the read fails the state,
/// and the page reads it again.
#[tokio::test]
async fn a_damaged_file_of_views_still_says_how_the_kit_stands() {
    let (damaged, _) = hub(
        domain::SignedDuration::ZERO,
        Some(Arc::new(UnreadViews(KitViewsError::Damaged))),
    )
    .await;
    assert_eq!(
        damaged.recovery_kit_state(true).await,
        Ok(KitState {
            shown: KitShown::Here,
            confirms: true,
            last_view: None,
            views_damaged: true,
        })
    );
    let refused = KitViewsError::Unavailable {
        detail: "Input/output error".to_owned(),
    };
    let (unavailable, _) = hub(
        domain::SignedDuration::ZERO,
        Some(Arc::new(UnreadViews(refused.clone()))),
    )
    .await;
    assert_eq!(
        unavailable.recovery_kit_state(true).await,
        Err(HubPairingError::KitViews(refused))
    );
}
