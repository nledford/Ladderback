# When a check finds damage

A check reads the repository and says what it found on the **Snapshots** page, under **Maintenance of** the repository: nothing wrong, things to tidy, or errors. The repository is checked every Sunday at 03:00 by the machine that maintains it, and **Check the repository** runs one now.

## What the check found

- **Things to tidy.** Something the next prune removes, such as packs no index lists, which a backup that stopped before it saved its index leaves. No snapshot's data depends on them unless the check also found an error. A pack no index lists can also belong to a backup still running during the check; the backup lists it when it ends. Nothing to do: let the next prune run.
- **Data waiting for a prune to bring it back.** Snapshots use data that only packs a prune marked for deletion hold, because a backup ran while that prune did. Nothing is lost, but until then the snapshots that use it can't be restored whole. Let the next prune run after the wait before deleting has passed; it brings the data back.
- **Data no index lists.** Snapshots use data that no index of the repository lists, so they may not restore whole. This is damage, and restoring that data needs the index repaired. Until then a prune on the repository, and its preview, are refused with nothing changed, since a prune could lose more. The repository also needs attention, as [When a repository needs attention](#when-a-repository-needs-attention) says.
- **Another error.** A part of the repository, or of this machine's copy of it, that couldn't be read or didn't match. Check the disk or the service the repository is on, then check the repository again: a network that dropped during the check gives an error that the next check doesn't find. While a pack file the prune would keep or repack is gone from storage, or isn't the size the index says, a prune on the repository, and its preview, are refused with nothing changed, since a prune could lose more; a missing pack the index marks for deletion refuses nothing until a prune brings it back into the index because a snapshot uses it again, and that prune is refused. A refused prune names only the first lost pack it met; a check names every one.

## When a repository needs attention

From the first backup, check, restore, download or prune that meets data no index lists, the repository needs attention on the machine whose operation met it: on that machine's **Snapshots** page, in a warning under **Maintenance of** the repository that says what to do next, in that machine's status, as its AI agent reads it, and, when that machine is a hub, on its own card in the dashboard. Nothing dismisses it: only a check that starts after that, runs to its end and finds the index whole ends it, and the warning's **Check** *repository* **now** button opens the review of one. On a machine whose maintenance of the repository isn't `local`, the attention says so: for now, only setting it to `local` there and running a check ends it.

A check that finds packs the index lists gone from storage, or not the size the index says, and a prune refused for one, make the repository need attention the same way, in the same places, with its own words. Packs only marked for deletion don't count. Nothing dismisses it either: first check that the disk or the service the repository is on still holds its files, then check the repository. Only a check that starts after that, runs to its end and finds every pack ends it, even if it couldn't read every snapshot's folders.

## What to do about damage

Keep the repository's files as they are, and keep its backups running: a backup saves again any data the index doesn't list, so new snapshots don't depend on what is damaged.

Don't repair the repository with the rustic command line or restic, and don't prune or forget on it with them either ([decision 222](https://github.com/nledford/Ladderback/blob/main/docs/design/decisions/222-no-program-but-the-owner-maintains-a-repository.md)). The obvious command is the dangerous one: `rustic repair index` rebuilds the index from what each pack holds, and after a prune that stopped partway, when a pack is listed both as kept and as marked for deletion, it keeps the mark and loses the data for good. The check's own advice from rustic, "To repair: rustic repair index", isn't shown for that reason.

Instead, [open an issue](https://github.com/nledford/Ladderback/issues/new/choose) with what the check found, the check's entry on the **Operations** page, and whether a prune ran or stopped recently. Don't attach the repository's password or a backend key.

## Known limits

- **A machine that only backs up to a damaged repository keeps its attention after the repository is whole again.** It can't check the repository itself, and the hub doesn't yet pass on the clean check of the machine that maintains it. Until then the attention ends there only once maintenance moves to that machine and its own check is clean.
- **Only the machine whose operation met the damage shows it.** Other machines that back up to the repository don't, and another machine's card on the hub doesn't say yet that one of its repositories is damaged; that machine's status does, as its AI agent reads it. A paired machine has no dashboard.
- **A check from an earlier release doesn't end missing packs.** Checks before this release didn't count the packs gone from storage, so a check run since the update is the one that ends the attention.
- **A refused prune preview doesn't count.** The preview's dialog says the prune is refused, but nothing is logged, so the repository doesn't need attention for it. Reading a snapshot's folders and listing snapshots don't count either. A backup, check, restore, download or prune that meets the damage does.
- **Renaming the repository's entry brings the attention back** after a clean check, since the checks are read under the new name. Run a check again to end it.
- **Ladderback can't repair a repository yet.** A guarded repair run by the repository's maintenance owner, with its backups and maintenance held, is planned ([#2172](https://github.com/nledford/Ladderback/issues/2172)), and this page will then say how to run it ([#2166](https://github.com/nledford/Ladderback/issues/2166)).
