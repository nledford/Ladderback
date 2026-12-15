use super::*;
use crate::maintenance::{HeldLease, Pause};

fn repository() -> RepositoryId {
    RepositoryId::parse(&"a".repeat(64)).unwrap()
}

fn at(seconds: i64) -> Timestamp {
    Timestamp::from_second(1_800_000_000 + seconds).unwrap()
}

fn epoch(number: u64) -> LeaseEpoch {
    LeaseEpoch::new(number).unwrap()
}

fn nas() -> Hostname {
    Hostname::parse("nas").unwrap()
}

/// A machine approved by its hub that asks to maintain the repository,
/// reported it and listed it.
fn asked() -> StandingFacts {
    StandingFacts {
        request: Maintenance::Local,
        approved: Some(true),
        left_out: false,
        listing_failing_since: None,
        held_after_leaving: None,
        hold_unreadable: false,
        forked_since: None,
    }
}

/// Leases holding the lease at epoch 3 until `ends` on the machine's clock.
fn leased_until(ends: i64) -> HeldLeases {
    HeldLeases::from_parts(
        [(
            repository(),
            HeldLease {
                epoch: epoch(3),
                ends_at: at(ends),
            },
        )],
        [],
        [],
    )
}

fn with_verdict(held: HeldLeases, verdict: Verdict) -> HeldLeases {
    held.with_verdicts([(
        repository(),
        KeptVerdict {
            verdict,
            told: false,
            refused_at: None,
        },
    )])
}

fn reason(held: &HeldLeases, facts: &StandingFacts) -> PauseReason {
    match MaintenanceStanding::of(held, Some(&repository()), facts, at(0)) {
        MaintenanceStanding::Paused { reason, .. } => reason,
        other => panic!("paused, not {other:?}"),
    }
}

#[test]
fn a_repository_not_asked_of_this_machine_is_not_its_own_whatever_else_holds() {
    for request in [Maintenance::Hub, Maintenance::None] {
        let facts = StandingFacts {
            request,
            approved: Some(false),
            ..asked()
        };
        assert_eq!(
            MaintenanceStanding::of(&leased_until(60), Some(&repository()), &facts, at(0)),
            MaintenanceStanding::NotOurs { left_out: false }
        );
        assert_eq!(
            MaintenanceStanding::of(&HeldLeases::default(), None, &facts, at(0)),
            MaintenanceStanding::NotOurs { left_out: false }
        );
    }
}

#[test]
fn a_live_lease_maintains_until_it_ends_whatever_else_holds() {
    let facts = StandingFacts {
        left_out: true,
        listing_failing_since: Some(at(-5)),
        ..asked()
    };
    let held = with_verdict(leased_until(60), Verdict::Deferred);
    assert_eq!(
        MaintenanceStanding::of(&held, Some(&repository()), &facts, at(59)),
        MaintenanceStanding::Maintaining {
            epoch: epoch(3),
            until: at(60)
        }
    );
}

#[test]
fn an_entry_with_no_recorded_id_is_paused_with_no_date() {
    let facts = StandingFacts {
        approved: Some(false),
        ..asked()
    };
    assert_eq!(
        MaintenanceStanding::of(&leased_until(-60), None, &facts, at(0)),
        MaintenanceStanding::Paused {
            reason: PauseReason::NoRecordedId,
            since: None
        }
    );
}

#[test]
fn a_pending_machine_awaits_its_approval_before_any_other_reason() {
    let facts = StandingFacts {
        approved: Some(false),
        left_out: true,
        listing_failing_since: Some(at(-5)),
        ..asked()
    };
    let held = with_verdict(leased_until(-60), Verdict::Deferred);
    assert_eq!(reason(&held, &facts), PauseReason::AwaitingApproval);
}

#[test]
fn a_repository_past_the_report_is_left_out_before_a_failing_listing() {
    let facts = StandingFacts {
        left_out: true,
        listing_failing_since: Some(at(-5)),
        ..asked()
    };
    let held = with_verdict(HeldLeases::default(), Verdict::Deferred);
    assert_eq!(reason(&held, &facts), PauseReason::LeftOutOfReport);
}

#[test]
fn a_failing_listing_comes_before_the_refusal_it_causes() {
    let facts = StandingFacts {
        listing_failing_since: Some(at(-5)),
        ..asked()
    };
    let held = with_verdict(HeldLeases::default(), Verdict::Refused { held_by: None });
    assert_eq!(
        reason(&held, &facts),
        PauseReason::ListingFailing { since: at(-5) }
    );
}

#[test]
fn a_refusal_names_its_holder_or_none() {
    for held_by in [Some(nas()), None] {
        let held = with_verdict(
            leased_until(-60),
            Verdict::Refused {
                held_by: held_by.clone(),
            },
        );
        assert_eq!(
            reason(&held, &asked()),
            PauseReason::Refused { held_by, at: None }
        );
    }
}

#[test]
fn a_refusal_carries_when_it_was_refused_and_the_pause_keeps_its_own_date() {
    let facts = asked();
    let refused_at = at(-86_400);
    let held = leased_until(-2 * 86_400).with_verdicts([(
        repository(),
        KeptVerdict {
            verdict: Verdict::Refused {
                held_by: Some(nas()),
            },
            told: false,
            refused_at: Some(refused_at),
        },
    )]);
    assert_eq!(
        reason(&held, &facts),
        PauseReason::Refused {
            held_by: Some(nas()),
            at: Some(refused_at),
        }
    );
    assert_eq!(
        held.paused_since(&repository(), at(0)),
        Some(at(-2 * 86_400))
    );
}

#[test]
fn a_deferred_claim_is_deferred() {
    let held = with_verdict(HeldLeases::default(), Verdict::Deferred);
    assert_eq!(reason(&held, &asked()), PauseReason::Deferred);
}

#[test]
fn a_lease_that_ran_out_with_no_verdict_has_expired() {
    assert_eq!(
        reason(&leased_until(0), &asked()),
        PauseReason::LeaseExpired
    );
}

#[test]
fn a_machine_with_no_lease_and_no_verdict_awaits_a_grant_approved_or_not_yet_heard() {
    for approved in [Some(true), None] {
        let facts = StandingFacts {
            approved,
            ..asked()
        };
        assert_eq!(
            reason(&HeldLeases::default(), &facts),
            PauseReason::AwaitingGrant
        );
    }
}

#[test]
fn a_pause_is_dated_from_the_pause_noted_or_the_lease_that_ran_out() {
    let noted = HeldLeases::default().with_pauses([(
        repository(),
        Pause {
            since: at(-90),
            alerted: false,
        },
    )]);
    assert_eq!(
        MaintenanceStanding::of(&noted, Some(&repository()), &asked(), at(0)),
        MaintenanceStanding::Paused {
            reason: PauseReason::AwaitingGrant,
            since: Some(at(-90))
        }
    );
    assert_eq!(
        MaintenanceStanding::of(&leased_until(-30), Some(&repository()), &asked(), at(0)),
        MaintenanceStanding::Paused {
            reason: PauseReason::LeaseExpired,
            since: Some(at(-30))
        }
    );
}

/// A machine that left its hub at `at(-60)`.
fn left() -> StandingFacts {
    StandingFacts {
        held_after_leaving: Some(crate::maintenance::HoldAfterLeaving::on_leaving(
            None,
            at(-60),
        )),
        ..asked()
    }
}

#[test]
fn a_hold_after_leaving_comes_before_a_live_lease_and_every_other_reason() {
    let facts = StandingFacts {
        approved: Some(false),
        left_out: true,
        listing_failing_since: Some(at(-5)),
        ..left()
    };
    let until = facts.held_after_leaving.map(|hold| hold.until);
    let held = with_verdict(leased_until(60), Verdict::Deferred);
    for repository in [Some(repository()), None] {
        assert_eq!(
            MaintenanceStanding::of(&held, repository.as_ref(), &facts, at(0)),
            MaintenanceStanding::Paused {
                reason: PauseReason::HeldAfterLeaving {
                    until: until.unwrap()
                },
                since: Some(at(-60))
            }
        );
    }
}

#[test]
fn a_hold_after_leaving_doesnt_make_a_repository_not_asked_of_this_machine_its_own() {
    let facts = StandingFacts {
        request: Maintenance::Hub,
        ..left()
    };
    assert_eq!(
        MaintenanceStanding::of(&leased_until(60), Some(&repository()), &facts, at(0)),
        MaintenanceStanding::NotOurs { left_out: false }
    );
}

#[test]
fn a_hold_after_leaving_that_ran_out_gives_way_to_the_lease() {
    let facts = left();
    let until = facts.held_after_leaving.unwrap().until;
    let held = HeldLeases::from_parts(
        [(
            repository(),
            HeldLease {
                epoch: epoch(3),
                ends_at: until + crate::SignedDuration::from_hours(1),
            },
        )],
        [],
        [],
    );
    assert_eq!(
        MaintenanceStanding::of(&held, Some(&repository()), &facts, until),
        MaintenanceStanding::Maintaining {
            epoch: epoch(3),
            until: until + crate::SignedDuration::from_hours(1)
        }
    );
    assert_eq!(
        reason(&HeldLeases::default(), &facts),
        PauseReason::HeldAfterLeaving { until }
    );
}

/// A machine that can't read whether it left a hub says so before a live
/// lease, and before a hold it read, on each repository it asks to
/// maintain, and only on those (decision 213).
#[test]
fn a_hold_that_cant_be_read_comes_before_a_live_lease_on_repositories_asked_of_this_machine() {
    let facts = StandingFacts {
        hold_unreadable: true,
        ..left()
    };
    for repository in [Some(repository()), None] {
        assert_eq!(
            MaintenanceStanding::of(&leased_until(60), repository.as_ref(), &facts, at(0)),
            MaintenanceStanding::Paused {
                reason: PauseReason::HoldAfterLeavingUnreadable,
                since: None
            }
        );
    }
    let theirs = StandingFacts {
        request: Maintenance::Hub,
        ..facts
    };
    assert_eq!(
        MaintenanceStanding::of(&leased_until(60), Some(&repository()), &theirs, at(0)),
        MaintenanceStanding::NotOurs { left_out: false }
    );
}

/// A machine that saw two hubs recovered from one Recovery Kit maintains
/// nothing, its live lease and any other reason notwithstanding, since it
/// first saw them (decision 212); one not asked to maintain the
/// repository isn't paused for it. A hold after leaving a hub, or one the
/// machine can't read, still comes first: leaving is the stronger fact, as
/// the machine then has no hub at all (decision 213).
#[test]
fn a_forked_recovery_pauses_maintenance_before_any_reason_but_the_hold_after_leaving() {
    let forked = StandingFacts {
        forked_since: Some(at(-30)),
        approved: Some(false),
        listing_failing_since: Some(at(-60)),
        ..asked()
    };
    for held in [leased_until(60), HeldLeases::default()] {
        assert_eq!(
            MaintenanceStanding::of(&held, Some(&repository()), &forked, at(0)),
            MaintenanceStanding::Paused {
                reason: PauseReason::HubForked,
                since: Some(at(-30)),
            }
        );
    }
    let not_ours = StandingFacts {
        request: Maintenance::Hub,
        ..forked
    };
    assert_eq!(
        MaintenanceStanding::of(&leased_until(60), Some(&repository()), &not_ours, at(0)),
        MaintenanceStanding::NotOurs { left_out: false }
    );
    let forked_and_left = StandingFacts {
        forked_since: Some(at(-30)),
        ..left()
    };
    let until = forked_and_left.held_after_leaving.unwrap().until;
    assert_eq!(
        MaintenanceStanding::of(
            &leased_until(60),
            Some(&repository()),
            &forked_and_left,
            at(0)
        ),
        MaintenanceStanding::Paused {
            reason: PauseReason::HeldAfterLeaving { until },
            since: Some(at(-60)),
        }
    );
    let forked_and_unreadable = StandingFacts {
        hold_unreadable: true,
        ..forked
    };
    assert_eq!(
        MaintenanceStanding::of(
            &leased_until(60),
            Some(&repository()),
            &forked_and_unreadable,
            at(0)
        ),
        MaintenanceStanding::Paused {
            reason: PauseReason::HoldAfterLeavingUnreadable,
            since: None,
        }
    );
    // Once the hold has run, the fork the machine still keeps pauses it.
    assert_eq!(
        MaintenanceStanding::of(
            &leased_until(60),
            Some(&repository()),
            &forked_and_left,
            until
        ),
        MaintenanceStanding::Paused {
            reason: PauseReason::HubForked,
            since: Some(at(-30)),
        }
    );
}

/// A `hub` or `none` repository the report leaves out says so, whatever
/// else holds, so its row can tell that the hub doesn't know this machine
/// uses it (#2211).
#[test]
fn a_repository_not_asked_of_this_machine_and_left_out_says_so() {
    for request in [Maintenance::Hub, Maintenance::None] {
        let facts = StandingFacts {
            request,
            left_out: true,
            hold_unreadable: true,
            ..asked()
        };
        assert_eq!(
            MaintenanceStanding::of(&leased_until(60), Some(&repository()), &facts, at(0)),
            MaintenanceStanding::NotOurs { left_out: true },
            "{request:?}"
        );
    }
}
