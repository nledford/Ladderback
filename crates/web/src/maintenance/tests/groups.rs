//! Tests of which group can be adopted and what the area of the history
//! shows (technical design §4.4).

use api::{AdoptionFromDto, OrphanedGroupDto, PlanGroupDto, SnapshotGroupsDto, UnmanagedGroupDto};

use super::*;

fn orphaned(agent: Option<&str>, plan: Option<&str>) -> OrphanedGroupDto {
    OrphanedGroupDto {
        machine: agent.map(str::to_owned),
        plan: plan.map(str::to_owned),
        count: 2,
        snapshots: vec![snapshot(1), snapshot(2)],
        adopt_into: vec!["home".to_owned()],
    }
}

#[test]
fn an_orphaned_group_is_owned_by_the_tags_it_carries() {
    assert_eq!(
        Owner::of(&orphaned(Some("agent-a"), Some("old"))),
        Owner::Both {
            agent: "agent-a",
            plan: "old"
        }
    );
    assert_eq!(Owner::of(&orphaned(None, Some("old"))), Owner::Plan("old"));
    assert_eq!(
        Owner::of(&orphaned(Some("agent-a"), None)),
        Owner::Agent("agent-a")
    );
    assert_eq!(Owner::of(&orphaned(None, None)), Owner::Neither);
}

#[test]
fn an_orphaned_group_with_both_tags_is_adopted_by_naming_them() {
    let group = orphaned(Some("agent-a"), Some("old"));
    assert_eq!(
        adopt_orphaned(&group, "home"),
        Some(adoption(
            "home",
            AdoptionFromDto::Orphaned {
                machine: "agent-a".to_owned(),
                plan: "old".to_owned(),
            }
        ))
    );
}

#[test]
fn an_orphaned_group_that_lacks_a_tag_cannot_be_named_so_it_has_no_adoption() {
    assert_eq!(adopt_orphaned(&orphaned(None, Some("old")), "home"), None);
    assert_eq!(
        adopt_orphaned(&orphaned(Some("agent-a"), None), "home"),
        None
    );
    assert_eq!(adopt_orphaned(&orphaned(None, None), "home"), None);
}

#[test]
fn an_orphaned_group_with_both_tags_and_a_plan_to_go_to_is_not_stuck() {
    assert_eq!(
        orphaned_stuck(&orphaned(Some("agent-a"), Some("old"))),
        None
    );
}

#[test]
fn an_orphaned_group_that_lacks_a_tag_is_stuck_for_want_of_it() {
    for (carried, group) in [
        ("a plan only", orphaned(None, Some("old"))),
        ("an agent only", orphaned(Some("agent-a"), None)),
        ("neither", orphaned(None, None)),
    ] {
        assert_eq!(orphaned_stuck(&group), Some(Stuck::Untagged), "{carried}");
    }
}

#[test]
fn an_orphaned_group_that_lacks_a_tag_is_untagged_even_with_no_plan_either() {
    let mut group = orphaned(None, Some("old"));
    group.adopt_into.clear();
    assert_eq!(orphaned_stuck(&group), Some(Stuck::Untagged));
}

#[test]
fn an_orphaned_group_with_both_tags_and_no_plan_to_go_to_is_stuck_for_want_of_a_plan() {
    let mut group = orphaned(Some("agent-a"), Some("old"));
    group.adopt_into.clear();
    assert_eq!(orphaned_stuck(&group), Some(Stuck::NoPlan));
}

#[test]
fn an_unmanaged_group_is_stuck_when_no_plan_could_take_it() {
    let group = |adopt_into: Vec<String>| UnmanagedGroupDto {
        hostname: "laptop".to_owned(),
        label: String::new(),
        paths: Vec::new(),
        count: 0,
        snapshots: Vec::new(),
        adopt_into,
    };
    assert!(unmanaged_stuck(&group(Vec::new())));
    assert!(!unmanaged_stuck(&group(vec!["home".to_owned()])));
}

fn groups(plans: usize, orphaned: usize, unmanaged: usize) -> SnapshotGroupsDto {
    SnapshotGroupsDto {
        plans: (0..plans)
            .map(|n| PlanGroupDto {
                plan: format!("plan{n}"),
                count: 0,
                snapshots: Vec::new(),
            })
            .collect(),
        orphaned: (0..orphaned)
            .map(|_| OrphanedGroupDto {
                machine: Some("laptop".to_owned()),
                plan: Some("old".to_owned()),
                count: 0,
                snapshots: Vec::new(),
                adopt_into: Vec::new(),
            })
            .collect(),
        unmanaged: (0..unmanaged)
            .map(|_| UnmanagedGroupDto {
                hostname: "laptop".to_owned(),
                label: String::new(),
                paths: Vec::new(),
                count: 0,
                snapshots: Vec::new(),
                adopt_into: Vec::new(),
            })
            .collect(),
        warnings: Vec::new(),
    }
}

#[test]
fn the_history_area_shows_a_wait_a_read_an_absence_or_an_empty_repository() {
    assert_eq!(shown(None, true), Shown::Loading);
    assert_eq!(shown(None, false), Shown::Nothing);
    for reading in [false, true] {
        assert_eq!(shown(Some(&groups(0, 0, 0)), reading), Shown::Empty);
        for (plans, orphaned, unmanaged) in [(1, 0, 0), (0, 1, 0), (0, 0, 1)] {
            assert_eq!(
                shown(Some(&groups(plans, orphaned, unmanaged)), reading),
                Shown::Lists
            );
        }
    }
}

#[test]
fn adoption_targets_are_offered_only_by_the_maintaining_agent() {
    let targets = vec!["home".to_owned(), "work".to_owned()];
    assert_eq!(
        adoption_targets(true, &targets).collect::<Vec<_>>(),
        vec![(0, &targets[0]), (1, &targets[1])]
    );
    assert!(adoption_targets(false, &targets).next().is_none());
    assert!(adoption_targets(true, &[]).next().is_none());
}
