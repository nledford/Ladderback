use super::*;
use crate::Uuid;

fn agent(n: u128) -> AgentId {
    AgentId::from_uuid(Uuid::from_u128(n))
}

fn repository(digit: char) -> RepositoryId {
    RepositoryId::parse(&digit.to_string().repeat(64)).unwrap()
}

fn at(seconds: i64) -> Timestamp {
    Timestamp::from_second(1_800_000_000 + seconds).unwrap()
}

fn epoch(number: u64) -> LeaseEpoch {
    LeaseEpoch::new(number).unwrap()
}

fn plus(time: Timestamp, by: SignedDuration) -> Timestamp {
    time.checked_add(by).unwrap()
}

fn report(digit: char, request: Maintenance) -> RepositoryReport {
    RepositoryReport {
        repository: repository(digit),
        request,
        holds_other_agents_snapshots: false,
        floor: None,
    }
}

/// `holder`'s lease at `epoch`, granted at `granted`.
fn held(holder: u128, number: u64, granted: Timestamp) -> RepositoryOwnership {
    RepositoryOwnership {
        repository: repository('a'),
        last_epoch: Some(epoch(number)),
        lease: Some(Lease {
            holder: agent(holder),
            epoch: epoch(number),
            expires_at: plus(granted, LEASE_LIFE),
        }),
    }
}

#[test]
fn epochs_start_at_1_and_only_rise() {
    assert_eq!(LeaseEpoch::new(0), None);
    assert_eq!(LeaseEpoch::new(1), Some(LeaseEpoch::FIRST));
    assert_eq!(epoch(7).get(), 7);
    assert_eq!(epoch(7).next(), Some(epoch(8)));
    assert_eq!(epoch(u64::MAX).next(), None);
}

#[test]
fn a_lease_binds_until_the_grace_past_its_expiry() {
    let lease = Lease {
        holder: agent(1),
        epoch: LeaseEpoch::FIRST,
        expires_at: at(0),
    };
    let end = plus(at(0), LEASE_GRACE);
    assert!(lease.binds(at(-1)));
    assert!(lease.binds(at(0)));
    assert!(lease.binds(plus(end, SignedDuration::from_nanos(-1))));
    assert!(!lease.binds(end));
    let last = Lease {
        expires_at: Timestamp::MAX,
        ..lease
    };
    assert!(
        last.binds(Timestamp::MAX),
        "a grace past the last time saturates"
    );
}

/// A lease binds at each instant before it stops binding, and at none
/// from then on; past the last time there is, it saturates there.
#[test]
fn a_lease_stops_binding_when_its_grace_ends() {
    let lease = Lease {
        holder: agent(1),
        epoch: LeaseEpoch::FIRST,
        expires_at: at(0),
    };
    let until = lease.binds_until();
    assert_eq!(until, plus(at(0), LEASE_GRACE));
    for now in [
        at(-1),
        at(0),
        plus(until, SignedDuration::from_nanos(-1)),
        until,
        plus(until, SignedDuration::from_nanos(1)),
    ] {
        assert_eq!(lease.binds(now), now < until, "at {now}");
    }
    let last = Lease {
        expires_at: Timestamp::MAX,
        ..lease
    };
    assert_eq!(last.binds_until(), Timestamp::MAX);
}

#[test]
fn a_report_counts_for_its_life() {
    let end = plus(at(0), REPORT_LIFE);
    assert!(report_counts(at(0), at(0)));
    assert!(report_counts(
        at(0),
        plus(end, SignedDuration::from_nanos(-1))
    ));
    assert!(!report_counts(at(0), end));
    assert!(report_counts(Timestamp::MAX, Timestamp::MAX));
}

#[test]
fn a_repository_is_shared_when_another_reports_it_or_holds_its_snapshots() {
    let alone = report('a', Maintenance::Local);
    assert!(!alone.shared(false));
    assert!(alone.shared(true));
    let tagged = RepositoryReport {
        holds_other_agents_snapshots: true,
        ..alone
    };
    assert!(tagged.shared(false));
}

#[test]
fn a_report_keeps_one_entry_per_repository_the_last_named() {
    let reports = RepositoryReports::new([
        report('b', Maintenance::Local),
        report('a', Maintenance::Hub),
        report('b', Maintenance::None),
    ]);
    assert_eq!(
        reports.entries(),
        [
            report('a', Maintenance::Hub),
            report('b', Maintenance::None)
        ]
    );
}

#[test]
fn the_first_claim_is_granted_a_lease_of_7_days_at_epoch_1() {
    let mut ownership = RepositoryOwnership::new(repository('a'));
    let lease = Lease {
        holder: agent(1),
        epoch: LeaseEpoch::FIRST,
        expires_at: plus(at(0), SignedDuration::from_hours(7 * 24)),
    };
    assert_eq!(
        ownership.claim(agent(1), Maintenance::Local, false, at(0)),
        ClaimOutcome::Granted(lease)
    );
    assert_eq!(ownership.lease, Some(lease));
    assert_eq!(ownership.last_epoch, Some(LeaseEpoch::FIRST));
    assert_eq!(ownership.binding(at(0)), Some(&lease));
}

#[test]
fn a_lease_granted_near_the_last_time_runs_to_it_and_binds() {
    let near_end = plus(Timestamp::MAX, SignedDuration::from_hours(-24));
    let mut ownership = RepositoryOwnership::new(repository('a'));
    let lease = Lease {
        holder: agent(1),
        epoch: LeaseEpoch::FIRST,
        expires_at: Timestamp::MAX,
    };
    assert_eq!(
        ownership.claim(agent(1), Maintenance::Local, false, near_end),
        ClaimOutcome::Granted(lease)
    );
    assert_eq!(
        ownership.claim(agent(2), Maintenance::Local, false, near_end),
        ClaimOutcome::Refused(ClaimRefused::HeldByAnother(agent(1)))
    );
}

/// I1's test (technical design §0): two agents request `local` for one
/// repository, and the second is rejected.
#[test]
fn i1_two_agents_request_local_and_the_second_is_rejected() {
    let mut ownership = RepositoryOwnership::new(repository('a'));
    let granted = ownership.claim(agent(1), Maintenance::Local, false, at(0));
    assert!(matches!(granted, ClaimOutcome::Granted(_)), "{granted:?}");
    let before = ownership.clone();
    assert_eq!(
        ownership.claim(agent(2), Maintenance::Local, false, at(1)),
        ClaimOutcome::Refused(ClaimRefused::HeldByAnother(agent(1)))
    );
    assert_eq!(ownership, before);
}

#[test]
fn the_holders_claim_renews_its_lease_at_the_same_epoch() {
    let mut ownership = held(1, 3, at(0));
    let renewed = Lease {
        holder: agent(1),
        epoch: epoch(3),
        expires_at: plus(at(100), LEASE_LIFE),
    };
    assert_eq!(
        ownership.claim(agent(1), Maintenance::Local, false, at(100)),
        ClaimOutcome::Renewed(renewed)
    );
    assert_eq!(ownership.lease, Some(renewed));
    assert_eq!(ownership.last_epoch, Some(epoch(3)));
}

#[test]
fn a_holder_is_renewed_in_the_grace_past_its_expiry() {
    let mut ownership = held(1, 3, at(0));
    let late = plus(plus(at(0), LEASE_LIFE), SignedDuration::from_mins(30));
    assert_eq!(
        ownership.claim(agent(1), Maintenance::Local, false, late),
        ClaimOutcome::Renewed(Lease {
            holder: agent(1),
            epoch: epoch(3),
            expires_at: plus(late, LEASE_LIFE),
        })
    );
}

#[test]
fn a_renewal_never_moves_an_expiry_earlier() {
    let mut ownership = held(1, 3, at(0));
    let before = ownership.lease;
    let set_back = at(-86_400);
    assert_eq!(
        ownership.claim(agent(1), Maintenance::Local, false, set_back),
        ClaimOutcome::Renewed(before.unwrap())
    );
    assert_eq!(ownership.lease, before);
}

#[test]
fn another_agent_is_refused_until_the_grace_past_the_expiry() {
    let mut ownership = held(1, 3, at(0));
    let end = plus(plus(at(0), LEASE_LIFE), LEASE_GRACE);
    let just_before = plus(end, SignedDuration::from_nanos(-1));
    assert_eq!(
        ownership.claim(agent(2), Maintenance::Local, false, just_before),
        ClaimOutcome::Refused(ClaimRefused::HeldByAnother(agent(1)))
    );
    assert_eq!(ownership.binding(end), None);
    let granted = Lease {
        holder: agent(2),
        epoch: epoch(4),
        expires_at: plus(end, LEASE_LIFE),
    };
    assert_eq!(
        ownership.claim(agent(2), Maintenance::Local, false, end),
        ClaimOutcome::Granted(granted)
    );
    assert_eq!(ownership.last_epoch, Some(epoch(4)));
}

#[test]
fn a_holder_whose_lease_lapsed_is_granted_a_new_epoch() {
    let mut ownership = held(1, 3, at(0));
    let end = plus(plus(at(0), LEASE_LIFE), LEASE_GRACE);
    assert_eq!(
        ownership.claim(agent(1), Maintenance::Local, false, end),
        ClaimOutcome::Granted(Lease {
            holder: agent(1),
            epoch: epoch(4),
            expires_at: plus(end, LEASE_LIFE),
        })
    );
}

#[test]
fn a_shared_repository_is_granted_to_nobody_and_its_lease_is_not_renewed() {
    let mut free = RepositoryOwnership::new(repository('a'));
    assert_eq!(
        free.claim(agent(1), Maintenance::Local, true, at(0)),
        ClaimOutcome::Refused(ClaimRefused::Shared)
    );
    assert_eq!(free, RepositoryOwnership::new(repository('a')));

    let mut ownership = held(1, 3, at(0));
    let before = ownership.clone();
    assert_eq!(
        ownership.claim(agent(1), Maintenance::Local, true, at(100)),
        ClaimOutcome::Unrenewed(before.lease.unwrap())
    );
    assert_eq!(ownership, before);
    assert_eq!(
        ownership.claim(agent(2), Maintenance::Local, true, at(100)),
        ClaimOutcome::Refused(ClaimRefused::HeldByAnother(agent(1)))
    );
}

#[test]
fn a_request_for_the_hub_or_nobody_claims_nothing() {
    for request in [Maintenance::Hub, Maintenance::None] {
        let mut free = RepositoryOwnership::new(repository('a'));
        assert_eq!(
            free.claim(agent(1), request, false, at(0)),
            ClaimOutcome::NoClaim
        );
        assert_eq!(free, RepositoryOwnership::new(repository('a')));
        let mut ownership = held(1, 3, at(0));
        let before = ownership.clone();
        assert_eq!(
            ownership.claim(agent(1), request, false, at(100)),
            ClaimOutcome::NoClaim
        );
        assert_eq!(
            ownership, before,
            "a holder asking {request:?} isn't renewed"
        );
    }
}

#[test]
fn no_lease_is_granted_once_the_epochs_are_spent() {
    let mut ownership = RepositoryOwnership {
        repository: repository('a'),
        last_epoch: Some(epoch(u64::MAX)),
        lease: None,
    };
    let before = ownership.clone();
    assert_eq!(
        ownership.claim(agent(1), Maintenance::Local, false, at(0)),
        ClaimOutcome::Refused(ClaimRefused::EpochsSpent)
    );
    assert_eq!(ownership, before);
}

#[test]
fn the_holders_release_ends_its_lease_and_the_next_grant_is_a_later_epoch() {
    let mut ownership = held(1, 3, at(0));
    assert_eq!(ownership.release(agent(1), epoch(3)), Ok(()));
    assert_eq!(ownership.lease, None);
    assert_eq!(ownership.binding(at(1)), None);
    assert_eq!(ownership.last_epoch, Some(epoch(3)));
    let granted = ownership.claim(agent(2), Maintenance::Local, false, at(1));
    assert_eq!(
        granted,
        ClaimOutcome::Granted(Lease {
            holder: agent(2),
            epoch: epoch(4),
            expires_at: plus(at(1), LEASE_LIFE),
        })
    );
}

#[test]
fn a_release_by_another_agent_or_of_another_epoch_changes_nothing() {
    let mut ownership = held(1, 3, at(0));
    let before = ownership.clone();
    assert_eq!(ownership.release(agent(2), epoch(3)), Err(ReleaseRefused));
    assert_eq!(ownership.release(agent(1), epoch(2)), Err(ReleaseRefused));
    assert_eq!(ownership.release(agent(1), epoch(4)), Err(ReleaseRefused));
    assert_eq!(ownership, before);
    let mut free = RepositoryOwnership::new(repository('a'));
    assert_eq!(
        free.release(agent(1), LeaseEpoch::FIRST),
        Err(ReleaseRefused)
    );
}

/// A start window that holds repository `a`, used by agent 9, who hasn't
/// reported since the start.
fn holding_a() -> StartWindow {
    StartWindow::new([(agent(9), repository('a'))], [])
}

#[test]
fn the_start_window_grants_nobody_a_repository_with_no_lease_binding() {
    let mut free = RepositoryOwnership::new(repository('a'));
    assert_eq!(
        free.claim_proving(
            &holding_a(),
            agent(1),
            Maintenance::Local,
            sharing(false),
            None,
            at(0)
        ),
        ClaimOutcome::Refused(ClaimRefused::Starting)
    );
    assert_eq!(free, RepositoryOwnership::new(repository('a')));
    assert_eq!(
        free.claim_proving(
            &holding_a(),
            agent(1),
            Maintenance::Hub,
            sharing(false),
            None,
            at(0)
        ),
        ClaimOutcome::NoClaim,
        "a report that claims nothing is refused nothing"
    );

    let end = plus(plus(at(0), LEASE_LIFE), LEASE_GRACE);
    let mut lapsed = held(1, 3, at(0));
    let before = lapsed.clone();
    for claimant in [1, 2] {
        assert_eq!(
            lapsed.claim_proving(
                &holding_a(),
                agent(claimant),
                Maintenance::Local,
                sharing(false),
                Some(epoch(3)),
                end
            ),
            ClaimOutcome::Refused(ClaimRefused::Starting),
            "agent {claimant} is granted no lease that ran out"
        );
    }
    assert_eq!(lapsed, before);
}

#[test]
fn a_repository_the_start_window_doesnt_hold_is_decided_as_ever() {
    let mut window = StartWindow::new(
        [(agent(9), repository('a')), (agent(8), repository('b'))],
        [],
    );
    window.heard(agent(8));
    assert!(window.holds(&repository('a')));
    let mut ownership = RepositoryOwnership::new(repository('b'));
    assert_eq!(
        ownership.claim_proving(
            &window,
            agent(1),
            Maintenance::Local,
            sharing(false),
            None,
            at(0)
        ),
        ClaimOutcome::Granted(Lease {
            holder: agent(1),
            epoch: LeaseEpoch::FIRST,
            expires_at: plus(at(0), LEASE_LIFE),
        })
    );
}

/// A start window that holds nothing: the hub's start is long past.
fn no_window() -> StartWindow {
    StartWindow::default()
}

/// The holder's lease is renewed when its report proves it still holds
/// that lease, while the start window holds the repository and after it:
/// a hub restart costs a holder nothing (decision 194).
#[test]
fn a_holder_that_proves_its_lease_is_renewed_in_the_start_window_and_after_it() {
    for window in [holding_a(), no_window()] {
        let mut ownership = held(1, 3, at(0));
        assert_eq!(
            ownership.claim_proving(
                &window,
                agent(1),
                Maintenance::Local,
                sharing(false),
                Some(epoch(3)),
                at(100)
            ),
            ClaimOutcome::Renewed(Lease {
                holder: agent(1),
                epoch: epoch(3),
                expires_at: plus(at(100), LEASE_LIFE),
            }),
            "{window:?}"
        );
    }
    let mut shared = held(1, 3, at(0));
    assert_eq!(
        shared.claim_proving(
            &no_window(),
            agent(1),
            Maintenance::Local,
            sharing(true),
            Some(epoch(3)),
            at(100)
        ),
        ClaimOutcome::Unrenewed(Lease {
            holder: agent(1),
            epoch: epoch(3),
            expires_at: plus(at(0), LEASE_LIFE),
        }),
        "a holder of a repository another agent uses is sent its lease unrenewed"
    );
}

/// #1709: a hub restored from a backup in which agent 1 held epoch 5.
/// Since the backup, agent 1 released it and another agent was granted
/// epoch 6, which the restored hub can't see. Agent 1's report proves no
/// lease it holds at epoch 5, so it isn't renewed, at any time, nor sent
/// its lease unrenewed, which it would take back (I1, decision 194).
#[test]
fn a_holder_that_doesnt_prove_the_leases_epoch_is_refused_at_any_time() {
    for window in [holding_a(), no_window()] {
        for shared in [false, true] {
            for proved in [None, Some(epoch(4)), Some(epoch(6))] {
                let mut restored = held(1, 5, at(0));
                let before = restored.clone();
                assert_eq!(
                    restored.claim_proving(
                        &window,
                        agent(1),
                        Maintenance::Local,
                        sharing(shared),
                        proved,
                        at(100)
                    ),
                    ClaimOutcome::Refused(ClaimRefused::Unproven),
                    "{window:?}, shared {shared}, proved {proved:?}"
                );
                assert_eq!(restored, before, "the lease runs out as it was");
            }
        }
    }
    let mut restored = held(1, 5, at(0));
    assert_eq!(
        restored.claim_proving(
            &no_window(),
            agent(1),
            Maintenance::Hub,
            sharing(false),
            None,
            at(100)
        ),
        ClaimOutcome::NoClaim,
        "a report that claims nothing is refused nothing"
    );
}

/// The rest is decided as before: another agent's claim on a binding lease
/// is refused whatever it proves, a claim with no lease binding waits for
/// the start window, and once it ends is granted the next epoch.
#[test]
fn a_claim_on_anothers_lease_or_on_no_lease_is_decided_as_before() {
    let mut ownership = held(1, 5, at(0));
    for proved in [None, Some(epoch(5))] {
        assert_eq!(
            ownership.claim_proving(
                &no_window(),
                agent(2),
                Maintenance::Local,
                sharing(false),
                proved,
                at(100)
            ),
            ClaimOutcome::Refused(ClaimRefused::HeldByAnother(agent(1))),
            "proved {proved:?}"
        );
    }
    let end = plus(plus(at(0), LEASE_LIFE), LEASE_GRACE);
    let mut lapsed = held(1, 5, at(0));
    assert_eq!(
        lapsed.claim_proving(
            &holding_a(),
            agent(1),
            Maintenance::Local,
            sharing(false),
            None,
            end
        ),
        ClaimOutcome::Refused(ClaimRefused::Starting)
    );
    assert_eq!(
        lapsed.claim_proving(
            &no_window(),
            agent(1),
            Maintenance::Local,
            sharing(false),
            None,
            end
        ),
        ClaimOutcome::Granted(Lease {
            holder: agent(1),
            epoch: epoch(6),
            expires_at: plus(end, LEASE_LIFE),
        })
    );
}

/// Whether another machine uses the repository, with no hold after leaving.
fn sharing(shared: bool) -> Others {
    Others { shared, held: None }
}

/// Agent 9, which reported the repository, is held after leaving until
/// `at(500)`.
fn held_reporting() -> Others {
    Others {
        shared: false,
        held: Some(HeldOver::Reported {
            machine: agent(9),
            until: at(500),
        }),
    }
}

/// An approved machine held after leaving hasn't reported yet.
fn awaited() -> Others {
    Others {
        shared: false,
        held: Some(HeldOver::Awaited),
    }
}

fn refused_for_the_hold() -> ClaimOutcome {
    ClaimOutcome::Refused(ClaimRefused::HeldAfterLeaving {
        machine: agent(9),
        until: at(500),
    })
}

/// While a machine held after leaving reported the repository, another
/// machine's claim with no lease binding is refused for that hold, and no
/// epoch is given; the start window still puts it off first (I1, #2078).
#[test]
fn i1_a_claim_on_a_repository_a_held_machine_reported_is_refused_for_the_hold() {
    let mut free = RepositoryOwnership::new(repository('a'));
    assert_eq!(
        free.claim_proving(
            &no_window(),
            agent(1),
            Maintenance::Local,
            held_reporting(),
            None,
            at(0)
        ),
        refused_for_the_hold()
    );
    assert_eq!(free, RepositoryOwnership::new(repository('a')));
    assert_eq!(
        free.claim_proving(
            &holding_a(),
            agent(1),
            Maintenance::Local,
            held_reporting(),
            None,
            at(0)
        ),
        ClaimOutcome::Refused(ClaimRefused::Starting)
    );
    assert_eq!(
        free.claim_proving(
            &no_window(),
            agent(1),
            Maintenance::Hub,
            held_reporting(),
            None,
            at(0)
        ),
        ClaimOutcome::NoClaim,
        "a report that claims nothing is refused nothing"
    );
}

/// A lease granted before the hub heard the hold is refused to its holder,
/// proved or not, so the hub's answer leaves it out and the holder lets it
/// go; the registry keeps it as it was, binding until it runs out, so
/// another machine's claim is still refused naming its holder (I1, #2078).
#[test]
fn i1_a_lease_granted_before_the_hub_heard_the_hold_is_refused_to_its_holder_and_kept() {
    for proved in [Some(epoch(3)), None] {
        let mut ownership = held(1, 3, at(0));
        let before = ownership.clone();
        assert_eq!(
            ownership.claim_proving(
                &no_window(),
                agent(1),
                Maintenance::Local,
                held_reporting(),
                proved,
                at(100)
            ),
            refused_for_the_hold(),
            "proved {proved:?}"
        );
        assert_eq!(ownership, before, "the lease runs out as it was");
    }
    let mut ownership = held(1, 3, at(0));
    assert_eq!(
        ownership.claim_proving(
            &no_window(),
            agent(2),
            Maintenance::Local,
            held_reporting(),
            None,
            at(100)
        ),
        ClaimOutcome::Refused(ClaimRefused::HeldByAnother(agent(1)))
    );
}

/// While an approved machine held after leaving hasn't reported, a claim
/// with no lease binding is put off as in the start window, and no epoch
/// is given; a holder that proves its lease is renewed (I1, #2078).
#[test]
fn i1_until_a_held_machine_reports_no_lease_is_granted_and_a_proven_one_is_renewed() {
    let mut free = RepositoryOwnership::new(repository('a'));
    assert_eq!(
        free.claim_proving(
            &no_window(),
            agent(1),
            Maintenance::Local,
            awaited(),
            None,
            at(0)
        ),
        ClaimOutcome::Refused(ClaimRefused::Starting)
    );
    assert_eq!(free, RepositoryOwnership::new(repository('a')));
    let mut ownership = held(1, 3, at(0));
    assert_eq!(
        ownership.claim_proving(
            &no_window(),
            agent(1),
            Maintenance::Local,
            awaited(),
            Some(epoch(3)),
            at(100)
        ),
        ClaimOutcome::Renewed(Lease {
            holder: agent(1),
            epoch: epoch(3),
            expires_at: plus(at(100), LEASE_LIFE),
        })
    );
}

/// A claim refused for a hold after leaving is shown as another machine
/// using the repository, and isn't one the hub put off (#2078).
#[test]
fn a_claim_refused_for_a_hold_after_leaving_is_shown_as_shared() {
    let refused = refused_for_the_hold();
    assert_eq!(refused.refused_for(), Some(RefusedFor::Shared));
    assert!(!refused.put_off_by_the_hub());
}

/// The hub's own machine ID, which no machine has.
fn the_hub() -> AgentId {
    agent(100)
}

/// No machine's reports name the repository.
fn unreported() -> BTreeSet<AgentId> {
    BTreeSet::new()
}

/// The hub's own claim on a repository nobody holds is granted a lease of
/// [`LEASE_LIFE`] at the epoch after the last one given, so a machine
/// holding an older lease can tell the hub's is newer (I1, #2027).
#[test]
fn the_hubs_own_claim_is_granted_a_free_repository_at_the_next_epoch() {
    let mut free = RepositoryOwnership::new(repository('a'));
    let first = Lease {
        holder: the_hub(),
        epoch: LeaseEpoch::FIRST,
        expires_at: plus(at(0), LEASE_LIFE),
    };
    assert_eq!(
        free.claim_by_hub(&no_window(), &unreported(), None, the_hub(), at(0)),
        Ok(first)
    );
    assert_eq!(free.lease, Some(first));
    assert_eq!(free.last_epoch, Some(LeaseEpoch::FIRST));

    let mut released = held(1, 3, at(0));
    released.lease = None;
    let granted = released.claim_by_hub(&no_window(), &unreported(), None, the_hub(), at(5));
    assert_eq!(
        granted.map(|lease| lease.epoch),
        Ok(epoch(4)),
        "an epoch is never given twice"
    );
    assert_eq!(released.last_epoch, Some(epoch(4)));
}

/// While a machine's lease binds, an hour past its expiry included, the
/// hub's own claim is refused, naming the holder, and changes nothing;
/// once the hour has passed, the hub is granted the next epoch (I1).
#[test]
fn i1_the_hubs_own_claim_is_refused_while_a_machines_lease_binds() {
    let end = plus(plus(at(0), LEASE_LIFE), LEASE_GRACE);
    for now in [at(1), plus(end, SignedDuration::from_nanos(-1))] {
        let mut ownership = held(1, 3, at(0));
        let before = ownership.clone();
        assert_eq!(
            ownership.claim_by_hub(&no_window(), &unreported(), None, the_hub(), now),
            Err(ClaimRefused::HeldByAnother(agent(1))),
            "refused at {now}"
        );
        assert_eq!(ownership, before, "nothing changed at {now}");
    }
    let mut lapsed = held(1, 3, at(0));
    assert_eq!(
        lapsed.claim_by_hub(&no_window(), &unreported(), None, the_hub(), end),
        Ok(Lease {
            holder: the_hub(),
            epoch: epoch(4),
            expires_at: plus(end, LEASE_LIFE),
        })
    );
}

/// The hub's own lease is renewed at each of its starts, never to an
/// earlier expiry than it had, so a hub clock set back can't shorten the
/// lease a machine's claim waits on.
#[test]
fn the_hubs_own_lease_is_renewed_never_earlier() {
    let mut ownership = held(100, 2, at(0));
    let later = plus(at(0), SignedDuration::from_hours(24));
    assert_eq!(
        ownership.claim_by_hub(&no_window(), &unreported(), None, the_hub(), later),
        Ok(Lease {
            holder: the_hub(),
            epoch: epoch(2),
            expires_at: plus(later, LEASE_LIFE),
        })
    );
    let set_back = plus(at(0), SignedDuration::from_hours(-48));
    assert_eq!(
        ownership.claim_by_hub(&no_window(), &unreported(), None, the_hub(), set_back),
        Ok(Lease {
            holder: the_hub(),
            epoch: epoch(2),
            expires_at: plus(later, LEASE_LIFE),
        }),
        "a clock set back keeps the later expiry"
    );
    assert_eq!(ownership.last_epoch, Some(epoch(2)));
}

/// After the hub's start, its own claim on a repository no lease binds
/// waits for the start window while a machine whose reports named the
/// repository hasn't reported since, as that machine may hold a lease the
/// hub granted after the backup it was restored from (decisions 137 and
/// 207); a lease of its own it still holds is renewed.
#[test]
fn the_hubs_own_claim_waits_for_the_start_window_and_its_own_lease_is_renewed() {
    let reporters = BTreeSet::from([agent(9)]);
    let mut free = RepositoryOwnership::new(repository('a'));
    assert_eq!(
        free.claim_by_hub(&holding_a(), &reporters, None, the_hub(), at(0)),
        Err(ClaimRefused::Starting)
    );
    assert_eq!(free, RepositoryOwnership::new(repository('a')));

    let mut own = held(100, 2, at(0));
    assert_eq!(
        own.claim_by_hub(&holding_a(), &reporters, None, the_hub(), at(10)),
        Ok(Lease {
            holder: the_hub(),
            epoch: epoch(2),
            expires_at: plus(at(10), LEASE_LIFE),
        })
    );
    let mut window = holding_a();
    window.heard(agent(9));
    let mut heard = RepositoryOwnership::new(repository('a'));
    assert!(
        heard
            .claim_by_hub(&window, &reporters, None, the_hub(), at(0))
            .is_ok(),
        "granted once the machine that used it has reported"
    );
}

/// The hub's own claim waits only for the machines whose reports named the
/// repository: one that no awaited machine ever reported is granted at
/// once, even while the window holds every repository for machines'
/// claims (decision 207).
#[test]
fn the_hubs_own_claim_on_a_repository_no_awaited_machine_reported_is_granted_at_once() {
    let window = StartWindow::new([(agent(9), repository('b'))], [agent(8)]);
    assert!(window.holds(&repository('a')), "machines' claims wait");
    let mut free = RepositoryOwnership::new(repository('a'));
    assert!(
        free.claim_by_hub(&window, &unreported(), None, the_hub(), at(0))
            .is_ok(),
        "no machine reported it"
    );
    let mut heard_only = RepositoryOwnership::new(repository('a'));
    assert!(
        heard_only
            .claim_by_hub(&window, &BTreeSet::from([agent(7)]), None, the_hub(), at(0))
            .is_ok(),
        "its one reporter isn't awaited"
    );
}

/// A registry that gave every epoch, which only a tampered database could
/// hold, grants the hub nothing either.
#[test]
fn the_hubs_own_claim_is_refused_once_every_epoch_is_given() {
    let mut spent = RepositoryOwnership {
        repository: repository('a'),
        last_epoch: Some(epoch(u64::MAX)),
        lease: None,
    };
    let before = spent.clone();
    assert_eq!(
        spent.claim_by_hub(&no_window(), &unreported(), None, the_hub(), at(0)),
        Err(ClaimRefused::EpochsSpent)
    );
    assert_eq!(spent, before);
}

#[test]
fn only_a_claim_held_by_another_or_shared_is_a_refusal() {
    let lease = Lease {
        holder: agent(1),
        epoch: epoch(1),
        expires_at: at(0),
    };
    assert_eq!(
        ClaimOutcome::Refused(ClaimRefused::HeldByAnother(agent(2))).refused_for(),
        Some(RefusedFor::HeldBy(agent(2)))
    );
    assert_eq!(
        ClaimOutcome::Refused(ClaimRefused::Shared).refused_for(),
        Some(RefusedFor::Shared)
    );
    for put_off in [
        ClaimRefused::Starting,
        ClaimRefused::Unproven,
        ClaimRefused::EpochsSpent,
        ClaimRefused::Recovering,
        ClaimRefused::Held,
    ] {
        assert_eq!(
            ClaimOutcome::Refused(put_off).refused_for(),
            None,
            "{put_off:?}"
        );
    }
    for answered in [
        ClaimOutcome::Granted(lease),
        ClaimOutcome::Renewed(lease),
        ClaimOutcome::Unrenewed(lease),
        ClaimOutcome::NoClaim,
    ] {
        assert_eq!(answered.refused_for(), None, "{answered:?}");
    }
}

#[test]
fn only_the_hubs_start_recovery_and_hold_put_a_claim_off_for_the_hub_itself() {
    let lease = Lease {
        holder: agent(1),
        epoch: epoch(1),
        expires_at: at(0),
    };
    for own in [
        ClaimRefused::Starting,
        ClaimRefused::Recovering,
        ClaimRefused::Held,
    ] {
        assert!(ClaimOutcome::Refused(own).put_off_by_the_hub(), "{own:?}");
    }
    for other in [
        ClaimOutcome::Refused(ClaimRefused::HeldByAnother(agent(2))),
        ClaimOutcome::Refused(ClaimRefused::Shared),
        ClaimOutcome::Refused(ClaimRefused::Unproven),
        ClaimOutcome::Refused(ClaimRefused::EpochsSpent),
        ClaimOutcome::Granted(lease),
        ClaimOutcome::Renewed(lease),
        ClaimOutcome::Unrenewed(lease),
        ClaimOutcome::NoClaim,
    ] {
        assert!(!other.put_off_by_the_hub(), "{other:?}");
    }
}

/// The hold after leaving of the machine `n`, until `until` on the hub's
/// clock.
fn held_after_leaving(n: u128, until: Timestamp) -> Option<HeardHoldAfterLeaving> {
    Some(HeardHoldAfterLeaving {
        agent_id: agent(n),
        until,
        awaited: false,
    })
}

/// While a machine that left its previous hub is held after leaving, the
/// hub's own claim is refused naming it and the hold's end, before
/// anything else is judged: with no lease binding, nothing is granted and
/// no epoch given (I1, #2078).
#[test]
fn i1_the_hubs_own_claim_is_refused_while_a_machine_is_held_after_leaving() {
    let mut free = RepositoryOwnership::new(repository('a'));
    assert_eq!(
        free.claim_by_hub(
            &no_window(),
            &BTreeSet::from([agent(9)]),
            held_after_leaving(9, at(100)),
            the_hub(),
            at(0)
        ),
        Err(ClaimRefused::HeldAfterLeaving {
            machine: agent(9),
            until: at(100)
        })
    );
    assert_eq!(
        free,
        RepositoryOwnership::new(repository('a')),
        "no epoch given"
    );
}

/// The hold refuses the hub's own claim while its own lease binds, which
/// isn't renewed, so it runs out unless the hold ends first (I1, #2078).
#[test]
fn i1_the_hubs_own_lease_isnt_renewed_while_a_machine_is_held_after_leaving() {
    let mut own = held(100, 2, at(0));
    let before = own.clone();
    assert_eq!(
        own.claim_by_hub(
            &no_window(),
            &BTreeSet::from([agent(9)]),
            held_after_leaving(9, at(100)),
            the_hub(),
            at(10)
        ),
        Err(ClaimRefused::HeldAfterLeaving {
            machine: agent(9),
            until: at(100)
        })
    );
    assert_eq!(own, before, "the hub's own lease isn't renewed");
}

/// The hold is judged before another machine's lease and before the start
/// window: the hub is told of the hold, and nothing changes (#2078).
#[test]
fn the_hold_after_leaving_is_judged_before_another_machines_lease_and_the_start_window() {
    let mut another = held(1, 3, at(0));
    let before = another.clone();
    assert_eq!(
        another.claim_by_hub(
            &no_window(),
            &BTreeSet::from([agent(9)]),
            held_after_leaving(9, at(100)),
            the_hub(),
            at(1)
        ),
        Err(ClaimRefused::HeldAfterLeaving {
            machine: agent(9),
            until: at(100)
        })
    );
    assert_eq!(another, before);

    let mut waiting = RepositoryOwnership::new(repository('a'));
    assert_eq!(
        waiting.claim_by_hub(
            &holding_a(),
            &BTreeSet::from([agent(9)]),
            held_after_leaving(9, at(100)),
            the_hub(),
            at(0)
        ),
        Err(ClaimRefused::HeldAfterLeaving {
            machine: agent(9),
            until: at(100)
        })
    );
}

/// The hub's own maintenance, judged without claiming, runs under its own
/// binding lease, an hour past its expiry included, and with no lease
/// binding answers none; another machine's binding lease refuses it,
/// naming that machine (decisions 161 and 207).
#[test]
fn i1_the_hubs_own_maintenance_runs_only_under_its_own_binding_lease() {
    let own = held(100, 2, at(0));
    let expiry = plus(at(0), LEASE_LIFE);
    let last_bound = plus(expiry, LEASE_GRACE - SignedDuration::from_secs(1));
    assert_eq!(
        own.own_maintenance(None, the_hub(), last_bound),
        Ok(Some(epoch(2)))
    );
    assert_eq!(
        own.own_maintenance(None, the_hub(), plus(expiry, LEASE_GRACE)),
        Ok(None)
    );
    let another = held(1, 3, at(0));
    assert_eq!(
        another.own_maintenance(None, the_hub(), last_bound),
        Err(OwnRefused::HeldBy(agent(1)))
    );
    assert_eq!(
        another.own_maintenance(None, the_hub(), plus(expiry, LEASE_GRACE)),
        Ok(None)
    );
    assert_eq!(
        RepositoryOwnership::new(repository('a')).own_maintenance(None, the_hub(), at(0)),
        Ok(None)
    );
}

/// While a machine that left its previous hub is held after leaving, the
/// hub's own maintenance is refused naming it and the hold's end, before
/// any lease is judged, the hub's own included (I1, #2078).
#[test]
fn i1_the_hubs_own_maintenance_is_refused_while_a_machine_is_held_after_leaving() {
    for ownership in [
        held(100, 2, at(0)),
        held(1, 2, at(0)),
        RepositoryOwnership::new(repository('a')),
    ] {
        assert_eq!(
            ownership.own_maintenance(held_after_leaving(9, at(100)), the_hub(), at(0)),
            Err(OwnRefused::HeldAfterLeaving {
                machine: agent(9),
                until: at(100)
            })
        );
    }
}
