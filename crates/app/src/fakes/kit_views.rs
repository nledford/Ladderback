use std::sync::{Mutex, PoisonError};

use async_trait::async_trait;
use domain::fleet::{KitView, MAX_UNTOLD_KIT_VIEWS};

use crate::ports::{KitViews, KitViewsError};

/// The views of the Recovery Kit in memory.
#[derive(Debug, Default)]
pub struct InMemoryKitViews {
    kept: Mutex<Kept>,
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
}

#[async_trait]
impl KitViews for InMemoryKitViews {
    async fn record(&self, view: KitView) -> Result<(), KitViewsError> {
        let mut kept = self.kept();
        if let Some(error) = &kept.refused {
            return Err(error.clone());
        }
        kept.untold.push(view.clone());
        let over = kept.untold.len().saturating_sub(MAX_UNTOLD_KIT_VIEWS);
        kept.untold.drain(..over);
        kept.last = Some(view);
        Ok(())
    }

    async fn untold(&self) -> Result<Vec<KitView>, KitViewsError> {
        Ok(self.kept().untold.clone())
    }

    async fn told(&self, views: &[KitView]) -> Result<(), KitViewsError> {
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
}
