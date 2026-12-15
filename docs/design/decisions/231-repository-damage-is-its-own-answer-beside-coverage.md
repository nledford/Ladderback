# Decision 231: Where does a repository's damage stand beside whether its machine is covered?

**Beside it, as its own answer: the status summary lists each configured repository that needs attention for what it holds, with its condition and whether this machine runs the check that ends it, and a machine needs attention when its coverage says so or that list isn't empty. Neither ranks over the other, and nothing dismisses a condition. The first condition is an incomplete index: from the first operation that noticed it until a check that began after that operation ended, ran to its end, walked every snapshot's tree and found nothing no index file lists. Amends [decision 198](198-a-machine-needs-attention-when-it-isnt-covered.md), point 5** (recorded 2026-12-15, the maintainer's call on #2232's review; the rule [decision 223](223-damage-is-never-shown-as-healthy.md) names for I11).

## Why

- **Damage is never shown as healthy (I11).** A backup, a check, a restore, a download or a refused prune that met the damage said so in its own row of the log, where nobody looks. Each of them left the machine covered, so the status summary, the dashboard and MCP said all was well.
- **One ranked slot made either order hide something.** Coverage names the first reason that holds. Damage ranked before a failed plan hid every later failure of a machine that can't clear the damage itself; ranked after, a failing plan hid the damage.
- **Damage is the repository's, and lasts until a check its maintenance owner runs.** A later backup reads its own folder, not the snapshots the damage is in, and a repair is another program's run. A machine that only backs up to the repository can't check it (`maintenance-not-owner`), so the condition says who ends it.
- **Only a check can tell that the index is whole again.** A check that began before the operation that noticed the damage ended may have read the index before the damage. A check whose walk stopped read no pack data, so it may have missed the damage.

## Decided

1. **Its own answer.** `domain::fleet::RepositoryAttention` holds a repository, the ID its entry records, its `RepositoryCondition`, and `clears_here`: whether this machine maintains the repository (`maintenance = "local"`) and so runs the check that ends it. Each later condition (packs missing, pruned elsewhere, a prune left unfinished) is a variant of `RepositoryCondition`, never a rank among a machine's reasons. `coverage` and its order are decision 198's, unchanged.
2. **Where it shows.** The status summary's `repository-attention` lists the configured repositories that need attention, maintained here or not, in alias order: `repository` (the alias, as every status list names it), `repository-id` once the entry records one, `condition` (`index-incomplete`; a condition this release doesn't know reads as `unknown`) and `clears-here`. `HubMachineDto` carries the same list, so the hub's own card says each condition in its own attention mark beside coverage's, and the dashboard's sentence links to the machine once for each. A condition is announced assertively on its own merits, as a failed run is.
3. **Noticing an incomplete index.** An operation notices it when it records the warning `repository-index-incomplete` (a backup, a check), fails with that code (a restore, a download), or is refused as a prune over it (`prune-refused-repository-damaged`). Data only packs a prune marked hold (`repository-data-awaiting-recovery`) is no damage. Operations count for a repository by the ID its entry records, or, for an entry that records none, by the alias the operation logged, which a backup made from the entry logs as a restore does.
4. **Ending it.** A check that started after the newest noticing operation ended, succeeded with or without warnings, walked every tree (`trees-walked`), and counted no data no index file lists (`index-incomplete` 0). A check from before #2204 counts as not walked.
5. **Deriving, not storing.** The state comes from the operation log, at every read of the status summary. Migration 0024 adds two partial indexes so that the read costs the operations that noticed the damage, never the whole log or its warnings.

## Alternatives rejected

- **Ranking damage elsewhere among coverage's reasons:** treats the symptom; whichever place it takes hides something, and the question reopens with each condition M17 adds.
- **One ranked list of machine and repository reasons:** mixes a machine's plans with what a repository holds, and a repository shared by several machines would show its damage once per machine, ranked differently on each.

## Known limits

- **A machine that only backs up to the repository** keeps the condition until its own check is clean once maintenance moves to it, or until the hub relays the owner's clean check by repository ID (M17, a later slice). Its card says the owner's check ends it.
- **The hub's card for another machine** says nothing of it until a machine's report carries it (M17, a later slice).
- **A restored or re-created state database** forgets the damage: the operations that noticed it are gone from the log.
- **A clock corrected backwards** by more than a check takes can count a check that began before the damage was noticed.
- **Browsing, finding and listing files** aren't kept in the log, so they never notice the damage.
- **A check that was queued before the damage was noticed and began after it** isn't counted: the log is read back to the checks queued after the noticing operation ended. The next check counts.
- **A renamed alias of an entry with no recorded ID** starts clear.
