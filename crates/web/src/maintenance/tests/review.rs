//! Tests of the review a preview becomes, what confirming sends, the
//! snapshots it names and the rows of a list (technical design §4.4).

use api::{
    AdoptionFromDto, ForgetPlanDto, LeftAloneDto, MaintenancePreviewDto, MaintenanceRequestDto,
    TallyDto, WarningDto,
};

use super::*;

fn plan(name: &str, total: u64, remove: u64) -> ForgetPlanDto {
    ForgetPlanDto {
        plan: name.to_owned(),
        total,
        remove,
        listed: (0..remove.min(3))
            .map(|n| snapshot(u8::try_from(n).unwrap_or(0)))
            .collect(),
    }
}

fn left(
    orphaned_groups: u64,
    orphaned_snapshots: u64,
    unmanaged_groups: u64,
    unmanaged_snapshots: u64,
) -> LeftAloneDto {
    LeftAloneDto {
        orphaned: TallyDto {
            groups: orphaned_groups,
            snapshots: orphaned_snapshots,
        },
        unmanaged: TallyDto {
            groups: unmanaged_groups,
            snapshots: unmanaged_snapshots,
        },
    }
}

fn forget(plans: Vec<ForgetPlanDto>, left_alone: LeftAloneDto) -> MaintenancePreviewDto {
    MaintenancePreviewDto::Forget {
        plans,
        left_alone,
        selection: "0123456789abcdef".to_owned(),
        warnings: Vec::new(),
    }
}

fn prune(marked: u64, deleted: u64, recovered: u64, bytes: u64) -> MaintenancePreviewDto {
    MaintenancePreviewDto::Prune {
        packs_marked: marked,
        packs_deleted: deleted,
        packs_recovered: recovered,
        bytes_deleted: bytes,
        keep_delete_hours: 144,
        warnings: Vec::new(),
    }
}

fn plain(kind: Kind) -> MaintenanceRequestDto {
    MaintenanceRequestDto {
        kind: kind.wire().to_owned(),
        into: None,
        from: None,
        selection: None,
    }
}

#[test]
fn a_forget_review_lists_each_plan_in_order_even_one_removing_nothing() {
    let preview = forget(
        vec![plan("home", 9, 4), plan("work", 2, 0)],
        left(0, 0, 0, 0),
    );
    let review = Review::of(&plain(Kind::Forget), &preview);
    assert_eq!(review.kind, Kind::Forget);
    assert_eq!(
        review.facts,
        vec![
            Fact::Removes {
                plan: "home".to_owned(),
                remove: 4,
                total: 9
            },
            Fact::Removes {
                plan: "work".to_owned(),
                remove: 0,
                total: 2
            },
        ]
    );
}

#[test]
fn a_forget_review_says_what_it_leaves_alone_once_with_its_tallies() {
    let preview = forget(vec![plan("home", 9, 4)], left(2, 7, 1, 3));
    let review = Review::of(&plain(Kind::Forget), &preview);
    assert_eq!(
        review.facts.last(),
        Some(&Fact::LeavesAlone {
            orphaned_groups: 2,
            orphaned_snapshots: 7,
            unmanaged_groups: 1,
            unmanaged_snapshots: 3,
        })
    );
    assert_eq!(review.facts.len(), 2);
}

#[test]
fn a_forget_review_leaves_alone_a_single_orphaned_snapshot() {
    let preview = forget(vec![plan("home", 9, 4)], left(1, 1, 0, 0));
    let review = Review::of(&plain(Kind::Forget), &preview);
    assert_eq!(review.facts.len(), 2);
}

#[test]
fn a_forget_review_leaves_alone_a_single_unmanaged_snapshot() {
    let preview = forget(vec![plan("home", 9, 4)], left(0, 0, 1, 1));
    let review = Review::of(&plain(Kind::Forget), &preview);
    assert_eq!(review.facts.len(), 2);
}

#[test]
fn a_forget_review_without_history_left_alone_has_no_such_fact() {
    let preview = forget(vec![plan("home", 9, 4)], left(0, 0, 0, 0));
    let review = Review::of(&plain(Kind::Forget), &preview);
    assert_eq!(review.facts.len(), 1);
}

#[test]
fn a_forget_confirmation_counts_the_snapshots_of_every_plan() {
    let preview = forget(
        vec![plan("home", 9, 4), plan("work", 5, 2), plan("misc", 1, 0)],
        left(0, 0, 0, 0),
    );
    let review = Review::of(&plain(Kind::Forget), &preview);
    assert_eq!(review.confirm, Some(Confirm::Forget { snapshots: 6 }));
    assert!(!review.nothing_to_do());
}

#[test]
fn a_forget_removing_one_snapshot_in_total_can_be_confirmed() {
    let preview = forget(
        vec![plan("home", 9, 0), plan("work", 5, 1)],
        left(0, 0, 0, 0),
    );
    let review = Review::of(&plain(Kind::Forget), &preview);
    assert_eq!(review.confirm, Some(Confirm::Forget { snapshots: 1 }));
}

#[test]
fn a_forget_removing_nothing_has_nothing_to_confirm() {
    let preview = forget(
        vec![plan("home", 9, 0), plan("work", 5, 0)],
        left(3, 8, 1, 2),
    );
    let review = Review::of(&plain(Kind::Forget), &preview);
    assert_eq!(review.confirm, None);
    assert!(review.nothing_to_do());
}

#[test]
fn a_forget_review_echoes_the_previews_selection() {
    let preview = forget(vec![plan("home", 9, 4)], left(0, 0, 0, 0));
    let review = Review::of(&plain(Kind::Forget), &preview);
    assert_eq!(review.selection.as_deref(), Some("0123456789abcdef"));
    assert_eq!(review.request, plain(Kind::Forget));
}

#[test]
fn a_review_carries_what_its_preview_warns_of() {
    let warned = vec![WarningDto::other_hosts(1, &["demo-desktop".to_owned()])];
    let previews = [
        (
            plain(Kind::Forget),
            MaintenancePreviewDto::Forget {
                plans: vec![plan("home", 3, 1)],
                left_alone: left(0, 0, 0, 0),
                selection: "0123456789abcdef".to_owned(),
                warnings: warned.clone(),
            },
        ),
        (
            adoption("home", AdoptionFromDto::Unmanaged),
            MaintenancePreviewDto::Adopt {
                into: "home".to_owned(),
                count: 1,
                listed: vec![snapshot(1)],
                selection: "fedcba9876543210".to_owned(),
                warnings: warned.clone(),
            },
        ),
        (
            plain(Kind::Prune),
            MaintenancePreviewDto::Prune {
                packs_marked: 1,
                packs_deleted: 0,
                packs_recovered: 0,
                bytes_deleted: 0,
                keep_delete_hours: 144,
                warnings: warned.clone(),
            },
        ),
    ];
    for (request, preview) in previews {
        assert_eq!(
            Review::of(&request, &preview).warnings,
            warned,
            "{preview:?}"
        );
    }
    let check = MaintenancePreviewDto::Check { read_data: false };
    assert_eq!(Review::of(&plain(Kind::Check), &check).warnings, Vec::new());
}

#[test]
fn an_adoption_review_counts_what_it_rewrites_into_the_plan() {
    let request = adoption("home", AdoptionFromDto::Unmanaged);
    let preview = MaintenancePreviewDto::Adopt {
        into: "home".to_owned(),
        count: 12,
        listed: vec![snapshot(1)],
        selection: "fedcba9876543210".to_owned(),
        warnings: Vec::new(),
    };
    let review = Review::of(&request, &preview);
    assert_eq!(review.kind, Kind::Adopt);
    assert_eq!(
        review.facts,
        vec![Fact::Adopts {
            into: "home".to_owned(),
            snapshots: 12
        }]
    );
    assert_eq!(review.confirm, Some(Confirm::Adopt { snapshots: 12 }));
    assert_eq!(review.selection.as_deref(), Some("fedcba9876543210"));
}

#[test]
fn an_adoption_of_nothing_has_nothing_to_confirm() {
    let request = adoption("home", AdoptionFromDto::Unmanaged);
    let preview = MaintenancePreviewDto::Adopt {
        into: "home".to_owned(),
        count: 0,
        listed: Vec::new(),
        selection: "fedcba9876543210".to_owned(),
        warnings: Vec::new(),
    };
    let review = Review::of(&request, &preview);
    assert_eq!(review.confirm, None);
    assert!(review.nothing_to_do());
}

#[test]
fn an_adoption_of_one_snapshot_can_be_confirmed() {
    let request = adoption("home", AdoptionFromDto::Unmanaged);
    let preview = MaintenancePreviewDto::Adopt {
        into: "home".to_owned(),
        count: 1,
        listed: vec![snapshot(1)],
        selection: "fedcba9876543210".to_owned(),
        warnings: Vec::new(),
    };
    let review = Review::of(&request, &preview);
    assert_eq!(review.confirm, Some(Confirm::Adopt { snapshots: 1 }));
}

#[test]
fn a_prune_review_carries_the_dry_run_and_how_long_packs_wait() {
    let review = Review::of(&plain(Kind::Prune), &prune(3, 2, 1, 4096));
    assert_eq!(review.kind, Kind::Prune);
    assert_eq!(
        review.facts,
        vec![Fact::Prunes {
            marked: 3,
            deleted: 2,
            recovered: 1,
            bytes: 4096,
            wait: Wait::Days(6),
        }]
    );
    assert_eq!(review.confirm, Some(Confirm::Prune));
    assert_eq!(review.selection, None);
}

#[test]
fn a_prune_with_only_marked_packs_can_be_confirmed() {
    let review = Review::of(&plain(Kind::Prune), &prune(1, 0, 0, 0));
    assert_eq!(review.confirm, Some(Confirm::Prune));
}

#[test]
fn a_prune_with_only_deleted_packs_can_be_confirmed() {
    let review = Review::of(&plain(Kind::Prune), &prune(0, 1, 0, 0));
    assert_eq!(review.confirm, Some(Confirm::Prune));
}

#[test]
fn a_prune_with_only_recovered_packs_can_be_confirmed() {
    let review = Review::of(&plain(Kind::Prune), &prune(0, 0, 1, 0));
    assert_eq!(review.confirm, Some(Confirm::Prune));
}

#[test]
fn a_prune_with_only_bytes_to_delete_can_be_confirmed() {
    let review = Review::of(&plain(Kind::Prune), &prune(0, 0, 0, 1));
    assert_eq!(review.confirm, Some(Confirm::Prune));
}

#[test]
fn a_prune_that_changes_nothing_has_nothing_to_confirm() {
    let review = Review::of(&plain(Kind::Prune), &prune(0, 0, 0, 0));
    assert_eq!(review.confirm, None);
    assert!(review.nothing_to_do());
}

#[test]
fn a_check_review_reports_its_reach_and_is_always_confirmable() {
    for read_data in [false, true] {
        let preview = MaintenancePreviewDto::Check { read_data };
        let review = Review::of(&plain(Kind::Check), &preview);
        assert_eq!(review.kind, Kind::Check);
        assert_eq!(review.facts, vec![Fact::Checks { read_data }]);
        assert_eq!(review.confirm, Some(Confirm::Check));
        assert_eq!(review.selection, None);
        assert!(!review.nothing_to_do());
    }
}

#[test]
fn a_forget_starts_with_the_selection_the_preview_named() {
    let preview = forget(vec![plan("home", 9, 4)], left(0, 0, 0, 0));
    let review = Review::of(&plain(Kind::Forget), &preview);
    let body = review.start_body();
    assert_eq!(body.kind, "forget");
    assert_eq!(body.selection.as_deref(), Some("0123456789abcdef"));
}

#[test]
fn an_adoption_starts_with_its_selection_and_keeps_its_plan_and_group() {
    let from = AdoptionFromDto::Orphaned {
        machine: "ladderback-machine:other".to_owned(),
        plan: "ladderback-plan:old".to_owned(),
    };
    let request = adoption("home", from.clone());
    let preview = MaintenancePreviewDto::Adopt {
        into: "home".to_owned(),
        count: 2,
        listed: Vec::new(),
        selection: "fedcba9876543210".to_owned(),
        warnings: Vec::new(),
    };
    let body = Review::of(&request, &preview).start_body();
    assert_eq!(body.kind, "adopt");
    assert_eq!(body.into.as_deref(), Some("home"));
    assert_eq!(body.from, Some(from));
    assert_eq!(body.selection.as_deref(), Some("fedcba9876543210"));
}

#[test]
fn a_prune_starts_without_a_selection_even_when_the_review_holds_one() {
    let mut review = Review::of(&plain(Kind::Prune), &prune(1, 1, 1, 1));
    review.selection = Some("0123456789abcdef".to_owned());
    let body = review.start_body();
    assert_eq!(body.kind, "prune");
    assert_eq!(body.selection, None);
}

#[test]
fn a_check_starts_without_a_selection_even_when_the_review_holds_one() {
    let preview = MaintenancePreviewDto::Check { read_data: false };
    let mut review = Review::of(&plain(Kind::Check), &preview);
    review.selection = Some("0123456789abcdef".to_owned());
    let body = review.start_body();
    assert_eq!(body.kind, "check");
    assert_eq!(body.selection, None);
}

#[test]
fn a_wait_of_whole_days_is_counted_in_days() {
    assert_eq!(Wait::of(24), Wait::Days(1));
    assert_eq!(Wait::of(48), Wait::Days(2));
    assert_eq!(Wait::of(144), Wait::Days(6));
}

#[test]
fn a_wait_that_is_not_whole_days_is_counted_in_hours() {
    assert_eq!(Wait::of(0), Wait::Hours(0));
    assert_eq!(Wait::of(1), Wait::Hours(1));
    assert_eq!(Wait::of(23), Wait::Hours(23));
    assert_eq!(Wait::of(25), Wait::Hours(25));
    assert_eq!(Wait::of(36), Wait::Hours(36));
}

#[test]
fn rows_not_listed_are_counted_as_more() {
    let rows = Rows::of(120, 50);
    assert_eq!(rows.shown, 50);
    assert_eq!(rows.more, 70);
}

#[test]
fn a_list_of_every_row_has_no_more() {
    let rows = Rows::of(3, 3);
    assert_eq!((rows.shown, rows.more), (3, 0));
    let rows = Rows::of(0, 0);
    assert_eq!((rows.shown, rows.more), (0, 0));
}

#[test]
fn one_row_not_listed_is_one_more() {
    let rows = Rows::of(4, 3);
    assert_eq!((rows.shown, rows.more), (3, 1));
}

#[test]
fn a_list_longer_than_its_count_has_no_more() {
    let rows = Rows::of(2, 5);
    assert_eq!((rows.shown, rows.more), (5, 0));
}

#[test]
fn a_forget_review_names_the_snapshots_each_plan_loses_in_the_previews_order() {
    let preview = forget(
        vec![plan("home", 9, 4), plan("work", 2, 0), plan("misc", 5, 2)],
        left(0, 0, 0, 0),
    );
    let review = Review::of(&plain(Kind::Forget), &preview);
    let named: Vec<(&str, usize, u64)> = review
        .listings
        .iter()
        .map(|listing| (listing.plan.as_str(), listing.snapshots.len(), listing.more))
        .collect();
    // `plan()` lists up to three snapshots of the ones a plan removes.
    assert_eq!(named, vec![("home", 3, 1), ("misc", 2, 0)]);
}

#[test]
fn a_listing_keeps_the_snapshots_the_preview_listed() {
    let preview = forget(vec![plan("home", 9, 2)], left(0, 0, 0, 0));
    let review = Review::of(&plain(Kind::Forget), &preview);
    assert_eq!(
        review.listings,
        vec![Listing {
            plan: "home".to_owned(),
            snapshots: vec![snapshot(0), snapshot(1)],
            more: 0,
        }]
    );
}

#[test]
fn a_plan_whose_removals_the_preview_did_not_list_is_still_named() {
    let mut unlisted = plan("home", 9, 4);
    unlisted.listed.clear();
    let review = Review::of(
        &plain(Kind::Forget),
        &forget(vec![unlisted], left(0, 0, 0, 0)),
    );
    assert_eq!(
        review.listings,
        vec![Listing {
            plan: "home".to_owned(),
            snapshots: Vec::new(),
            more: 4,
        }]
    );
}

#[test]
fn an_adoption_review_names_the_snapshots_it_rewrites_into_the_plan() {
    let request = adoption("home", AdoptionFromDto::Unmanaged);
    let preview = MaintenancePreviewDto::Adopt {
        into: "home".to_owned(),
        count: 120,
        listed: vec![snapshot(1), snapshot(2)],
        selection: "fedcba9876543210".to_owned(),
        warnings: Vec::new(),
    };
    let review = Review::of(&request, &preview);
    assert_eq!(
        review.listings,
        vec![Listing {
            plan: "home".to_owned(),
            snapshots: vec![snapshot(1), snapshot(2)],
            more: 118,
        }]
    );
}

#[test]
fn an_adoption_of_nothing_names_nothing() {
    let request = adoption("home", AdoptionFromDto::Unmanaged);
    let preview = MaintenancePreviewDto::Adopt {
        into: "home".to_owned(),
        count: 0,
        listed: Vec::new(),
        selection: "fedcba9876543210".to_owned(),
        warnings: Vec::new(),
    };
    assert_eq!(Review::of(&request, &preview).listings, Vec::new());
}

#[test]
fn a_prune_and_a_check_name_no_snapshots() {
    assert_eq!(
        Review::of(&plain(Kind::Prune), &prune(3, 2, 1, 4096)).listings,
        Vec::new()
    );
    let check = MaintenancePreviewDto::Check { read_data: true };
    assert_eq!(Review::of(&plain(Kind::Check), &check).listings, Vec::new());
}

#[test]
fn a_list_with_nothing_shown_and_nothing_more_is_empty() {
    assert!(Rows::of(0, 0).is_empty());
}

#[test]
fn a_list_with_rows_or_with_more_to_say_is_not_empty() {
    assert!(!Rows::of(3, 3).is_empty());
    assert!(!Rows::of(3, 0).is_empty());
    assert!(!Rows::of(0, 2).is_empty());
}

#[test]
fn a_forget_of_a_repository_no_plan_uses_says_so_and_has_nothing_to_confirm() {
    let review = Review::of(&plain(Kind::Forget), &forget(Vec::new(), left(0, 0, 0, 0)));
    assert_eq!(review.facts, vec![Fact::NoPlans]);
    assert!(review.listings.is_empty());
    assert!(review.nothing_to_do());
}

#[test]
fn a_forget_of_a_repository_no_plan_uses_still_names_the_history_it_leaves_alone() {
    let review = Review::of(&plain(Kind::Forget), &forget(Vec::new(), left(1, 2, 0, 0)));
    assert_eq!(
        review.facts,
        vec![
            Fact::NoPlans,
            Fact::LeavesAlone {
                orphaned_groups: 1,
                orphaned_snapshots: 2,
                unmanaged_groups: 0,
                unmanaged_snapshots: 0,
            },
        ]
    );
}
