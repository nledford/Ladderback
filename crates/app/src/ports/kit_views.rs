use async_trait::async_trait;
use domain::fleet::KitView;

/// The views of the hub's Recovery Kit, and its confirmation (§11; §16,
/// decision 120, "The recovery key"): kept in the data folder, where the
/// kit's page and `ladderback recovery-kit` both record one, the command
/// with the daemon running or not. The daemon tells each one not yet told
/// as `hub.recovery_kit_viewed` or `hub.recovery_kit_confirmed`, and
/// Settings shows the last view.
#[async_trait]
pub trait KitViews: Send + Sync {
    /// Keeps `view`, a view or a confirmation, as the newest not yet told,
    /// and a view as the last view. Beyond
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
    /// never viewed. A confirmation is never the last view.
    async fn last(&self) -> Result<Option<KitView>, KitViewsError>;

    /// The views held for the caller alone until what is returned is
    /// dropped: no other record or marking, in this process or another,
    /// is made meanwhile. A confirmation holds them while it reads that
    /// the seed still stands, records itself and deletes the seed, so two
    /// at once record one.
    async fn held(&self) -> Result<Box<dyn HeldKitViews + '_>, KitViewsError>;
}

/// The views of the kit while one caller holds them (see
/// [`KitViews::held`]).
#[async_trait]
pub trait HeldKitViews: Send {
    /// Records `view` as [`KitViews::record`] does.
    async fn record(&mut self, view: KitView) -> Result<(), KitViewsError>;

    /// The views not yet told, oldest first.
    async fn untold(&mut self) -> Result<Vec<KitView>, KitViewsError>;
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
