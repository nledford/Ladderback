//! What a maintenance preview tells a person before they confirm (technical
//! design §4.4): the review it becomes, what confirming sends, the snapshots
//! it names and how many rows a list shows.

use api::{MaintenancePreviewDto, MaintenanceRequestDto, SnapshotDto, WarningDto};

use super::request::Kind;

/// How long a pack stays marked before a later prune deletes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Wait {
    Days(u64),
    Hours(u64),
}

impl Wait {
    /// Whole days when `hours` is a multiple of 24 that is at least 24,
    /// otherwise hours.
    pub(crate) fn of(hours: u64) -> Wait {
        if hours >= 24 && hours.is_multiple_of(24) {
            Wait::Days(hours / 24)
        } else {
            Wait::Hours(hours)
        }
    }
}

/// One thing a preview tells a person, with no text of its own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Fact {
    /// No plan of this agent backs up to the repository, so a forget has
    /// nothing to keep or remove.
    NoPlans,
    /// A forget removes `remove` of the `total` snapshots of `plan`.
    Removes {
        plan: String,
        remove: u64,
        total: u64,
    },
    /// A forget leaves this much history alone (I6).
    LeavesAlone {
        orphaned_groups: u64,
        orphaned_snapshots: u64,
        unmanaged_groups: u64,
        unmanaged_snapshots: u64,
    },
    /// An adoption rewrites `snapshots` into the plan `into`.
    Adopts { into: String, snapshots: u64 },
    /// A prune's dry run.
    Prunes {
        marked: u64,
        deleted: u64,
        recovered: u64,
        bytes: u64,
        wait: Wait,
    },
    /// A check's reach.
    Checks { read_data: bool },
}

/// What the confirmation button commits to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Confirm {
    Forget { snapshots: u64 },
    Adopt { snapshots: u64 },
    Prune,
    Check,
}

/// A preview read for a person: what to show and what confirming sends.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Review {
    pub(crate) kind: Kind,
    /// The request that was previewed.
    pub(crate) request: MaintenanceRequestDto,
    pub(crate) facts: Vec<Fact>,
    /// The snapshots the preview names, for a forget or an adoption: the
    /// plans that lose some, or the plan that takes them.
    pub(crate) listings: Vec<Listing>,
    /// What confirming commits to; `None` when there is nothing to do.
    pub(crate) confirm: Option<Confirm>,
    /// The token the preview named, for a forget or an adoption.
    pub(crate) selection: Option<String>,
    /// What the preview warns of, as the groups do: the other hosts a
    /// repository maintained here holds snapshots from (§7.3).
    pub(crate) warnings: Vec<WarningDto>,
}

impl Review {
    /// The review of `preview`, the answer to `request`.
    pub(crate) fn of(request: &MaintenanceRequestDto, preview: &MaintenancePreviewDto) -> Review {
        let request = request.clone();
        let warnings = preview.warnings().to_vec();
        match preview {
            MaintenancePreviewDto::Forget {
                plans,
                left_alone,
                selection,
                ..
            } => {
                let mut facts: Vec<Fact> = if plans.is_empty() {
                    vec![Fact::NoPlans]
                } else {
                    plans
                        .iter()
                        .map(|plan| Fact::Removes {
                            plan: plan.plan.clone(),
                            remove: plan.remove,
                            total: plan.total,
                        })
                        .collect()
                };
                if left_alone.orphaned.snapshots > 0 || left_alone.unmanaged.snapshots > 0 {
                    facts.push(Fact::LeavesAlone {
                        orphaned_groups: left_alone.orphaned.groups,
                        orphaned_snapshots: left_alone.orphaned.snapshots,
                        unmanaged_groups: left_alone.unmanaged.groups,
                        unmanaged_snapshots: left_alone.unmanaged.snapshots,
                    });
                }
                let removing = plans
                    .iter()
                    .fold(0, |total: u64, plan| total.saturating_add(plan.remove));
                Review {
                    kind: Kind::Forget,
                    request,
                    facts,
                    listings: plans
                        .iter()
                        .filter_map(|plan| Listing::of(&plan.plan, plan.remove, &plan.listed))
                        .collect(),
                    confirm: (removing > 0).then_some(Confirm::Forget {
                        snapshots: removing,
                    }),
                    selection: Some(selection.clone()),
                    warnings,
                }
            }
            MaintenancePreviewDto::Adopt {
                into,
                count,
                listed,
                selection,
                ..
            } => Review {
                kind: Kind::Adopt,
                request,
                facts: vec![Fact::Adopts {
                    into: into.clone(),
                    snapshots: *count,
                }],
                listings: Listing::of(into, *count, listed).into_iter().collect(),
                confirm: (*count > 0).then_some(Confirm::Adopt { snapshots: *count }),
                selection: Some(selection.clone()),
                warnings,
            },
            MaintenancePreviewDto::Prune {
                packs_marked,
                packs_deleted,
                packs_recovered,
                bytes_deleted,
                keep_delete_hours,
                ..
            } => Review {
                kind: Kind::Prune,
                request,
                facts: vec![Fact::Prunes {
                    marked: *packs_marked,
                    deleted: *packs_deleted,
                    recovered: *packs_recovered,
                    bytes: *bytes_deleted,
                    wait: Wait::of(*keep_delete_hours),
                }],
                listings: Vec::new(),
                confirm: (*packs_marked > 0
                    || *packs_deleted > 0
                    || *packs_recovered > 0
                    || *bytes_deleted > 0)
                    .then_some(Confirm::Prune),
                selection: None,
                warnings,
            },
            MaintenancePreviewDto::Check { read_data } => Review {
                kind: Kind::Check,
                request,
                facts: vec![Fact::Checks {
                    read_data: *read_data,
                }],
                listings: Vec::new(),
                confirm: Some(Confirm::Check),
                selection: None,
                warnings,
            },
        }
    }

    /// The request that confirming sends: the previewed request carrying the
    /// preview's token for a forget or an adoption, and none for a prune or
    /// a check.
    pub(crate) fn start_body(&self) -> MaintenanceRequestDto {
        let selection = match self.kind {
            Kind::Forget | Kind::Adopt => self.selection.clone(),
            Kind::Prune | Kind::Check => None,
        };
        MaintenanceRequestDto {
            selection,
            ..self.request.clone()
        }
    }

    /// Whether there is nothing to confirm.
    pub(crate) fn nothing_to_do(&self) -> bool {
        self.confirm.is_none()
    }
}

/// The snapshots a preview names under one plan: the ones a forget removes
/// from it, or the ones an adoption rewrites into it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Listing {
    pub(crate) plan: String,
    /// The snapshots the preview listed, in its order.
    pub(crate) snapshots: Vec<SnapshotDto>,
    /// How many more the run acts on than the preview lists.
    pub(crate) more: u64,
}

impl Listing {
    /// What a preview names for `plan`, of `count` snapshots it acts on of
    /// which it listed `listed`; `None` when there is nothing to name.
    fn of(plan: &str, count: u64, listed: &[SnapshotDto]) -> Option<Listing> {
        let rows = Rows::of(count, listed.len());
        (rows.shown > 0 || rows.more > 0).then(|| Listing {
            plan: plan.to_owned(),
            snapshots: listed.to_vec(),
            more: rows.more,
        })
    }
}

/// How many rows of a list are shown and how many are not.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Rows {
    pub(crate) shown: usize,
    pub(crate) more: u64,
}

impl Rows {
    /// The rows of a list of `listed` items out of `count`.
    pub(crate) fn of(count: u64, listed: usize) -> Rows {
        Rows {
            shown: listed,
            more: count.saturating_sub(u64::try_from(listed).unwrap_or(u64::MAX)),
        }
    }

    /// Whether there is nothing to show and nothing more to say.
    pub(crate) fn is_empty(&self) -> bool {
        self.shown == 0 && self.more == 0
    }
}
