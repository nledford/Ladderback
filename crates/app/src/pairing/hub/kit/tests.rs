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
        download: true,
    };
    let shown = format!("{ask:?}");
    assert!(
        shown.contains("KitAsk") && shown.contains("127.0.0.1") && shown.contains("download"),
        "{shown}"
    );
    assert!(!shown.contains(canary), "{shown}");
}

const PASSWORD: &str = "demo-admin-pass";

/// The seed's time: the hub's clock starts here.
fn start() -> Timestamp {
    Timestamp::from_second(1_800_000_000).unwrap()
}

/// Views that pass the hub's clock `by` as each is recorded, as a slow
/// disk would.
struct SlowViews {
    kept: crate::fakes::InMemoryKitViews,
    clock: Arc<crate::fakes::FakeClock>,
    by: domain::SignedDuration,
}

#[async_trait::async_trait]
impl KitViews for SlowViews {
    async fn record(&self, view: KitView) -> Result<(), KitViewsError> {
        self.clock.advance(self.by);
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
        download: false,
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
    );
    clock.advance(domain::fleet::KIT_IN_BROWSER_FOR);
    assert!(
        command
            .show(OsUserName::parse("nick").unwrap())
            .await
            .is_ok()
    );
}
