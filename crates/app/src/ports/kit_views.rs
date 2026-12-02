use async_trait::async_trait;
use domain::fleet::KitView;

/// The views of the hub's Recovery Kit (§11; §16, decision 120, "The
/// recovery key"): kept in the data folder, where the kit's page and
/// `ladderback recovery-kit` both record one, the command with the daemon
/// running or not. The daemon tells each view not yet told as
/// `hub.recovery_kit_viewed`, and Settings shows the last.
#[async_trait]
pub trait KitViews: Send + Sync {
    /// Keeps `view` as the last view and the newest not yet told. Beyond
    /// [`MAX_UNTOLD_KIT_VIEWS`](domain::fleet::MAX_UNTOLD_KIT_VIEWS) untold,
    /// the oldest untold is let go of.
    async fn record(&self, view: KitView) -> Result<(), KitViewsError>;

    /// The views not yet told, oldest first.
    async fn untold(&self) -> Result<Vec<KitView>, KitViewsError>;

    /// Each of `views` was told: for each, the oldest untold view equal to
    /// it is marked told. A view recorded since they were read stays
    /// untold, and one let go of meanwhile marks nothing.
    async fn told(&self, views: &[KitView]) -> Result<(), KitViewsError>;

    /// The last view recorded, told or not, or `None` when the kit was
    /// never viewed.
    async fn last(&self) -> Result<Option<KitView>, KitViewsError>;
}

/// Why the views couldn't be read or written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KitViewsError {
    /// The hub keeps no record of the views, so it shows no kit.
    NotKept,
    /// The file of views doesn't hold views. It is left as it is.
    Damaged,
    /// The operating system refused to read or write the file; `detail` is
    /// its own message.
    Unavailable { detail: String },
}
