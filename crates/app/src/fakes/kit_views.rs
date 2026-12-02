use std::sync::{Mutex, PoisonError};

use async_trait::async_trait;
use domain::fleet::{KitAct, KitView, MAX_UNTOLD_KIT_VIEWS};

use crate::ports::{HeldKitViews, KitViews, KitViewsError};

/// The views of the Recovery Kit in memory.
#[derive(Debug, Default)]
pub struct InMemoryKitViews {
    kept: Mutex<Kept>,
    /// Held while one caller holds the views, and by each write.
    hold: futures::lock::Mutex<()>,
}

#[derive(Debug, Default)]
struct Kept {
    untold: Vec<KitView>,
    last: Option<KitView>,
    /// What each write fails with from now on, when it fails.
    refused: Option<KitViewsError>,
}

impl InMemoryKitViews {
    /// Each `record` and `told` fails with `error` from now on, or, with
    /// `None`, succeeds again.
    pub fn refuse_writes(&self, error: Option<KitViewsError>) {
        self.kept().refused = error;
    }

    fn kept(&self) -> std::sync::MutexGuard<'_, Kept> {
        self.kept.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Records `view`, the views being held.
    fn recorded(&self, view: KitView) -> Result<(), KitViewsError> {
        let mut kept = self.kept();
        if let Some(error) = &kept.refused {
            return Err(error.clone());
        }
        kept.untold.push(view.clone());
        let over = kept.untold.len().saturating_sub(MAX_UNTOLD_KIT_VIEWS);
        kept.untold.drain(..over);
        if view.act == KitAct::Viewed {
            kept.last = Some(view);
        }
        Ok(())
    }
}

/// The views while one caller holds them.
struct Held<'a> {
    views: &'a InMemoryKitViews,
    _hold: futures::lock::MutexGuard<'a, ()>,
}

#[async_trait]
impl HeldKitViews for Held<'_> {
    async fn record(&mut self, view: KitView) -> Result<(), KitViewsError> {
        self.views.recorded(view)
    }

    async fn untold(&mut self) -> Result<Vec<KitView>, KitViewsError> {
        Ok(self.views.kept().untold.clone())
    }
}

#[async_trait]
impl KitViews for InMemoryKitViews {
    async fn record(&self, view: KitView) -> Result<(), KitViewsError> {
        let _hold = self.hold.lock().await;
        self.recorded(view)
    }

    async fn untold(&self) -> Result<Vec<KitView>, KitViewsError> {
        Ok(self.kept().untold.clone())
    }

    async fn told(&self, views: &[KitView]) -> Result<(), KitViewsError> {
        let _hold = self.hold.lock().await;
        let mut kept = self.kept();
        if let Some(error) = &kept.refused {
            return Err(error.clone());
        }
        for view in views {
            if let Some(at) = kept.untold.iter().position(|untold| untold == view) {
                kept.untold.remove(at);
            }
        }
        Ok(())
    }

    async fn last(&self) -> Result<Option<KitView>, KitViewsError> {
        Ok(self.kept().last.clone())
    }

    async fn held(&self) -> Result<Box<dyn HeldKitViews + '_>, KitViewsError> {
        Ok(Box::new(Held {
            views: self,
            _hold: self.hold.lock().await,
        }))
    }
}
