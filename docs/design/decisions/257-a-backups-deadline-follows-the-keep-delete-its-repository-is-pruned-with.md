# Decision 257: Which `keep-delete` does a backup's deadline follow?

**The one its repository is pruned with, when this machine prunes it: the shorter of its scheduled prune's `keep-delete` and the 6 days a prune a person starts keeps. Otherwise rustic's 23 hours. Each prune's `keep-pack` follows the longest budget its own `keep-delete` lets a backup run with** (recorded 2026-12-20; #2185; §7.3, the long-backup guard's first and third layers; I3).

## Decided

1. **Pruned here.** A backup takes its repository's `keep-delete` when the entry asks this machine to maintain it (`maintenance = "local"`), the machine runs the maintenance its configuration asks for (not a copied data folder, [decision 144](144-a-copied-data-folder-stops-maintaining.md)), and, paired with a hub, it holds a live lease on the repository ([decision 151](151-a-paired-machine-maintains-only-under-its-hubs-lease.md)). The budget is that `keep-delete` less the margin: 6 days less 1 hour at the defaults.
2. **The shorter of two.** A scheduled prune keeps what it marks for its entry's `keep-delete`, and a prune a person starts for the default 6 days ([decision 184](184-maintenance-runs-on-its-own-schedule.md), point 1). A backup takes the shorter, so a scheduled `keep-delete` of 10 days still gives 6 days less the margin.
3. **Anyone else.** Any other backup, to a repository the hub or nobody maintains, or one this machine maintains without a lease, assumes rustic's 23 hours, as every backup did before. A grant carries no `keep-delete` yet, so a hub-owned repository's agents take it too.
4. **`keep-pack`.** A prune keeps every pack younger than the budget a backup takes under the prune's own `keep-delete`, plus the margin's hour: the shorter of that `keep-delete` and 6 days. The worker refuses a shorter one ([decision 227](227-a-prune-leaves-packs-younger-than-the-longest-backup.md)).

## Why I3 holds across a change of `keep-delete`

- **The prune that deletes is the one that counts.** A pack a backup's index points to is deleted only by a prune at least its own `keep-delete` after the mark, so a backup is safe while no such prune runs with a `keep-delete` shorter than the one its budget came from.
- **A scheduled prune waits.** It waits, and is then skipped, while this machine backs up to its repository (decision 184, point 5), so a lowered `keep-delete` reaches no backup that started under the old one.
- **A prune a person starts keeps 6 days,** never shorter than any budget here. Its `keep-pack` of 6 days leaves that backup's packs alone too.
- **Nothing new is held.** The existing wait already covers the change, and a scenario of `features/execution/deadline.feature` proves it.

## Consequences

- **Space comes back later.** At the defaults, an unused pack younger than 6 days is left for the next prune to mark, so a weekly prune frees it about two weeks after it stopped being used, rather than one.
- **A first backup of a large folder can finish,** if it takes less than 6 days less the margin.

## Known limits

- **The margin is the fixed hour.** No prune's length is recorded yet (#1779).
- **A lease that moves during a backup.** A paired machine that loses its lease mid-backup keeps the budget it started with; the next holder's prune may run with a shorter `keep-delete`. The hub moves a lease only once its holder released it or it ran out.
- **A grant's `keep-delete`.** `RepoGrants` doesn't carry one, so on a hub-owned repository the other agents keep rustic's 23 hours until it does.
