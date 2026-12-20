# Decision 256: Can a machine whose new grant was lost get it again before the lease runs out?

**Yes, from the run of the hub that made it. The hub keeps, in memory only, each new grant it sent during this run and whose holder hasn't proved it yet. When that holder claims the repository again without proving the lease (its floor is below the lease's epoch, or it reports none), and the lease still binds to it at that epoch, the hub sends the same lease again, unrenewed: the same epoch and `expires_at`. A start of the hub, a restore included, empties the set, so a hub never resends a grant from before its start. Amends [decision 194](194-a-holder-renews-only-the-lease-it-proves-it-holds.md), its first consequence** (recorded 2026-12-19, the maintainer's choice of the first direction in #2448; §7.3, I1; the known limit for a copy of a data folder accepted by the maintainer 2026-12-20).

## Why

- **A lost answer cost a week of maintenance.** The hub commits a new grant before it answers. If the answer carrying it is lost (the single `RepoGrants`, or any page of a paged answer, #2213), the machine has no floor at the new epoch, so its next claim is refused as `Unproven` and the repository goes unmaintained until the lease runs out: 7 days and an hour from the grant, plus up to one report interval. A probe on the paging branch confirmed it for a lost page, every page, and an unpaged answer (#2448).
- **Decision 194's reason still holds, for a hub that may be rewound.** It refuses to renew a claimant whose floor is below the lease's epoch because a hub restored from a backup may record a lease its holder never saw while another machine holds the next epoch. That risk exists only across a start: within one run, the registry holds only what this run wrote, and the one change it makes to another machine's lease, `end_recovery`, gives an epoch to the machine that proved it. The resend checks that the registry binds the lease to that claimant, so it never hands back an epoch recovery gave to another.

## Decided

1. **What the hub keeps.** A new grant enters an in-memory set, keyed by machine and repository with its epoch, once its flush succeeds, in `RepositoryOwners::grant`: a grant whose flush failed is never signed or sent ([decision 178](178-the-start-window-waits-on-every-approved-machine.md)), and one flushed but then not signed or sent counts as a lost answer. The set belongs to `RepositoryOwners`, made once at each start of the hub with its start window, so whatever reopens the start window, a restart or a restore from a backup, begins with the set empty. Nothing of it is stored.
2. **When it resends.** At a claim (`local`) from a machine the set names, the hub resends only where all of these hold, and otherwise answers as decision 194 does: the claim would otherwise be refused as `Unproven`, its floor on that repository being below the lease's epoch or absent; the registry binds that lease to that claimant, at that epoch, unexpired; and nothing else refuses or puts off a new grant of that repository to that machine at that moment: no hold after leaving heard on it, awaited or reported ([decision 218](218-the-next-hub-honors-a-machines-hold-after-leaving.md)), the repository isn't shared, and the hub is in neither recovery mode nor the recovery hold. It sends the same lease under the answer's `signed_at`, renewing nothing. A machine whose floor is at the lease's epoch and not `held` had the grant and let go of it, and is refused as before.
3. **When it forgets an entry.** Once the holder proves the lease at its epoch, as its renewal requires; once the lease stops binding to it (released, run out, or replaced); and at every start.
4. **The wire doesn't change.** The resent lease is an ordinary grant in `RepoGrants`, and its `lease-entry` is byte for byte the one first sent, `hub_key` and `expires_at` included: the same signed grant. A machine of any release since 0.6.0 takes it and stores its floor; its next report proves the lease, and the next claim renews it.

## Why a resend never makes two holders (I1)

- **It hands out only what a new grant could.** The resend goes only where the hub would grant that machine that repository afresh at that moment, were the lease not bound, and the lease it names is already bound to that claimant alone. Where a hold after leaving is heard, the repository is shared, or the hub is in recovery, another machine may hold the repository, and the hub sends nothing. So the resend makes no holder a new grant couldn't, and a new grant never makes two (§7.3).
- **The machine ends it no later than the hub.** The machine keeps a lease's end from its request plus the time from the answer's `signed_at` to `expires_at` (§7.3), and the resend carries the original `expires_at` under the current `signed_at`, so the machine's lease ends no later than the hub's, as an unrenewed lease sent to a shared repository's holder does (decision 194).
- **Only the run that wrote the lease vouches for it.** Decision 194's counterexample and its rejected case (a grant lost before a backup, then a restore) both need a hub restored from a backup, which starts with an empty set, so the restored hub resends nothing and decision 194's proof alone decides.
- **A machine can't lower its floor.** It refuses a grant below its floor (`epoch-lower`), and the resent epoch is the one its floor is below, so it takes no lease below one it held.

## Alternatives rejected

- **The machine acknowledges each new lease, and the hub counts an unacknowledged grant as not yet given:** a new message and a new stored state on both sides, for what the floor in the next report already proves.
- **Renew a claimant whose floor is below the lease's epoch:** decision 194 rejected it, since a restored hub could make two owners.
- **Store the set:** a stored set survives a restore of the hub's data folder, which brings back the very case decision 194 guards against.

## Known limits

- **A grant lost before a restart of the hub** still waits the 7 days and an hour, as decision 194 says, since the set is empty after the start.
- **A machine that never claims again** before the lease runs out gains nothing; the lease runs out as before.
- **A machine whose own data folder was restored** from before its grant has a floor below the lease's epoch, and is resent the lease: that is safe, since the registry binds the lease to it alone.
- **A copy of a machine's data folder running beside the original,** with the same identity, can be resent the lease while the original already holds it. The copy and the original then both prove and renew the lease for as long as both run, as two copies made after the grant already do under decision 194; today a copy made before the grant is refused as `Unproven`.

## Proof

A property test loses a new grant's answer (one page, every page, or an unpaged answer), then backs up and restores the hub at any point, and shows that no two machines ever hold the repository's lease at once, while a machine whose answer was lost and whose hub kept running regains the lease at its next report (#2448). Its cases include a hold after leaving, awaited and reported; a shared repository; recovery mode and the recovery hold; and `end_recovery` giving the lost grant's epoch to another machine that proved it.
