//! What changed of the machines, and what a pause holds and its resume counts.

use super::*;

/// Each machine that came, went or reads otherwise is one change, however
/// much of it changed; machines that read the same are none.
#[test]
fn each_machine_that_came_went_or_changed_is_one_change() {
    let held = vec![machine("demo-a", AT), machine("demo-b", AT)];
    assert_eq!(changes_since(&held, &held), 0);
    let mut later = held.clone();
    if let Some(changed) = later.get_mut(0) {
        changed.last_seen = "2026-11-21T09:00:00Z".to_owned();
        changed.reports_dropped = 2;
        changed.operations.push(MachineOperationDto {
            operation: "op-1".to_owned(),
            started_at: Some(AT.to_owned()),
            ended_at: None,
            outcome: MachineOutcomeDto::Running,
            code: None,
            args: std::collections::BTreeMap::new(),
            detail: None,
            warnings: Vec::new(),
            more_warnings: None,
        });
    }
    assert_eq!(changes_since(&held, &later), 1);
    later.remove(1);
    assert_eq!(changes_since(&held, &later), 2, "one went");
    later.push(machine("demo-c", AT));
    assert_eq!(changes_since(&held, &later), 3, "one came");
}

/// A machine whose card reads the same is no change: when its verdict
/// next changes (`review-at`) isn't on its card, but why it needs
/// attention is.
#[test]
fn a_machine_whose_card_reads_the_same_is_no_change() {
    let failed = |review_at: Option<&str>| HubMachineDto {
        coverage: Some(api::CoverageDto {
            attention: Some(api::AttentionDto::Failed {
                plan: "photos".to_owned(),
            }),
            last_good_backup: None,
            review_at: review_at.map(str::to_owned),
        }),
        ..machine("demo-a", AT)
    };
    let held = vec![failed(Some(AT))];
    assert_eq!(changes_since(&held, &[failed(None)]), 0);
    let covered = HubMachineDto {
        coverage: Some(api::CoverageDto {
            attention: None,
            last_good_backup: None,
            review_at: None,
        }),
        ..machine("demo-a", AT)
    };
    assert_eq!(changes_since(&held, &[covered]), 1);
}

/// A paused dashboard shows the copy and counts what waits; the resume
/// shows the latest and says how many machines changed.
#[test]
fn a_paused_dashboard_holds_its_machines_and_the_resume_counts_them() {
    let fleet = Fleet::new();
    fleet.machines.set(vec![machine("demo-a", AT)]);
    fleet.state.set(State::Ready);
    assert!(!fleet.paused());
    fleet.pause();
    assert!(fleet.paused());
    assert_eq!(fleet.pending_untracked(), 0);
    fleet.machines.set(vec![
        machine("demo-a", AT),
        machine("demo-b", AT),
        machine("demo-c", AT),
    ]);
    assert_eq!(fleet.shown().get_untracked().len(), 1);
    assert_eq!(fleet.pending(), 2);
    assert_eq!(fleet.pending_untracked(), 2);
    assert_eq!(fleet.resume(), resumed(2));
    assert_eq!(fleet.shown().get_untracked().len(), 3);
    assert_eq!(fleet.pending(), 0);
    assert_eq!(fleet.pending_untracked(), 0);
    assert!(!fleet.paused());
}

/// Decision 231: a machine whose only change is a repository that started
/// needing attention is a change, as its card says so.
#[test]
fn a_repository_that_starts_needing_attention_is_a_change() {
    let held = vec![machine("demo-a", AT)];
    let damaged = HubMachineDto {
        repository_attention: vec![api::RepositoryAttentionDto {
            repository: "nas".to_owned(),
            repository_id: None,
            condition: api::RepositoryConditionDto::IndexIncomplete,
            clears_here: true,
            restic_locks_unseen: false,
        }],
        ..machine("demo-a", AT)
    };
    assert_eq!(changes_since(&held, &[damaged]), 1);
}
