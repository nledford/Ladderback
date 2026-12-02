//! The `KitViews` port's contract: views are told oldest first, each once,
//! by which views were told and not by how many, the last stays after it
//! is told, and at most [`MAX_UNTOLD_KIT_VIEWS`] wait untold, the newest.

use domain::Timestamp;
use domain::fleet::{KitView, KitViewer, KitWay, MAX_UNTOLD_KIT_VIEWS, OsUserName};

use crate::ports::KitViews;

/// The view `way` made `second` seconds after the suite's start.
fn view(second: i64, way: KitWay) -> KitView {
    let (viewer, peer) = match (way, OsUserName::parse("nick")) {
        (KitWay::Command, Some(user)) => (KitViewer::OsUser(user), None),
        _ => (
            KitViewer::Admin,
            Some(std::net::IpAddr::from([192, 0, 2, 7])),
        ),
    };
    KitView {
        way,
        at: Timestamp::from_second(1_800_000_000 + second).unwrap_or(Timestamp::UNIX_EPOCH),
        viewer,
        peer,
    }
}

/// Runs every case against `views`, which must hold no view.
pub async fn run(views: &dyn KitViews) {
    assert_eq!(views.last().await, Ok(None));
    assert_eq!(views.untold().await, Ok(vec![]));
    told_oldest_first(views).await;
    the_newest_untold_are_kept(views).await;
    told_by_the_views_not_by_their_count(views).await;
}

async fn told_oldest_first(views: &dyn KitViews) {
    let page = view(1, KitWay::Page);
    let download = view(2, KitWay::Download);
    let command = view(3, KitWay::Command);
    for each in [&page, &download, &command] {
        assert_eq!(views.record(each.clone()).await, Ok(()));
    }
    assert_eq!(
        views.untold().await,
        Ok(vec![page.clone(), download.clone(), command.clone()])
    );
    assert_eq!(views.last().await, Ok(Some(command.clone())));
    assert_eq!(views.told(&[page.clone(), download.clone()]).await, Ok(()));
    assert_eq!(views.untold().await, Ok(vec![command.clone()]));
    assert_eq!(views.last().await, Ok(Some(command.clone())));
    assert_eq!(
        views.told(&[page, command.clone(), command.clone()]).await,
        Ok(()),
        "a view told again, or no longer untold, marks nothing"
    );
    assert_eq!(views.untold().await, Ok(vec![]));
    assert_eq!(views.last().await, Ok(Some(command)));
}

async fn the_newest_untold_are_kept(views: &dyn KitViews) {
    let many: Vec<KitView> = (10..)
        .take(MAX_UNTOLD_KIT_VIEWS + 1)
        .map(|second| view(second, KitWay::Page))
        .collect();
    for each in &many {
        assert_eq!(views.record(each.clone()).await, Ok(()));
    }
    assert_eq!(
        views.untold().await.as_deref().ok(),
        many.get(1..),
        "only the newest {MAX_UNTOLD_KIT_VIEWS} wait untold"
    );
    assert_eq!(views.last().await, Ok(many.last().cloned()));
}

/// Telling the views read before a view was recorded, or before the oldest
/// was let go of, leaves the new view untold.
async fn told_by_the_views_not_by_their_count(views: &dyn KitViews) {
    let read = views.untold().await.unwrap_or_default();
    assert_eq!(read.len(), MAX_UNTOLD_KIT_VIEWS, "the suite left them full");
    let later = view(500, KitWay::Command);
    assert_eq!(views.record(later.clone()).await, Ok(()));
    assert_eq!(views.told(&read).await, Ok(()));
    assert_eq!(
        views.untold().await,
        Ok(vec![later.clone()]),
        "the view recorded while the others were told, though it pushed the oldest out, waits"
    );
    let during = view(501, KitWay::Download);
    assert_eq!(views.record(during.clone()).await, Ok(()));
    assert_eq!(views.told(std::slice::from_ref(&later)).await, Ok(()));
    assert_eq!(views.untold().await, Ok(vec![during.clone()]));
    assert_eq!(views.last().await, Ok(Some(during)));
}
