use async_trait::async_trait;
use domain::fleet::KitView;

use crate::ports::{KitViews, KitViewsError};

/// The views of the Recovery Kit in memory.
#[derive(Debug, Default)]
pub struct InMemoryKitViews {}

impl InMemoryKitViews {
    /// Each `record` and `told` fails with `error` from now on, or, with
    /// `None`, succeeds again.
    pub fn refuse_writes(&self, error: Option<KitViewsError>) {
        let _ = error;
        todo!()
    }
}

#[async_trait]
impl KitViews for InMemoryKitViews {
    async fn record(&self, view: KitView) -> Result<(), KitViewsError> {
        let _ = view;
        todo!()
    }

    async fn untold(&self) -> Result<Vec<KitView>, KitViewsError> {
        todo!()
    }

    async fn told(&self, views: &[KitView]) -> Result<(), KitViewsError> {
        let _ = views;
        todo!()
    }

    async fn last(&self) -> Result<Option<KitView>, KitViewsError> {
        todo!()
    }
}
