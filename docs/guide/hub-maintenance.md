# Maintenance with a hub

Maintaining a repository means forgetting the snapshots its plans no longer keep, pruning the data no snapshot uses, checking it, and adopting history into a plan. Exactly one machine may maintain a repository, so that two never delete from it at once. Without a hub, you keep it to one: a machine maintains a repository when you tick **Maintain this repository from this machine** as you connect it, or press **Maintain from this machine** for it on the **Snapshots** page, which sets `maintenance = "local"` in its entry in `config.toml`. Once the machine is paired with a hub, the hub makes sure of it too.

The MVP's release is the first with hubs ([The hub](hub.md)).

## Leases

A paired machine maintains a repository it asks to maintain only while it holds the hub's **lease** on it. The machine asks with each report of the repositories it uses, about every 15 minutes while it can reach the hub. The hub grants the first machine that asks a lease of 7 days, and renews it each time that machine asks again and shows, with the record the hub signed when it granted the lease, that it still holds it. Only one machine holds a repository's lease at a time: the hub refuses every other while it holds. A machine waiting for approval is granted nothing.

A machine that can't show the record, because the hub's answer to its grant was lost or the machine forgot its leases, isn't renewed: nobody maintains the repository until its lease runs out on the hub, up to 7 days and an hour, and the hub then grants it again.

A lease runs out on the hub's clock, never the machine's, so a machine whose clock is wrong still stops in time. When its holder stops asking, because it is off, removed from the hub or can't reach it, its lease runs out 7 days after it was last renewed, and an hour later the hub may grant the repository to another machine that asks. A machine that stops maintaining a repository, with **Stop maintaining from this machine**, gives its lease back, so another can have it at once.

## A repository more than one machine uses

The hub grants a lease only on a repository no other machine uses. When a second approved machine reports the same repository, or the repository holds a snapshot another machine made in the last 30 days, the hub grants it to no machine. A machine that held its lease before keeps it until it runs out, unrenewed; after that, no machine maintains the repository.

To tell, a machine lists each repository it asks to maintain at most once a day, before it reports to the hub; until a listing succeeds, the hub counts the repository as used by another machine. When a listing fails, because the repository can't be reached or its password is wrong, the machine tries again 5 minutes later, then waits twice as long after each failure, up to 6 hours. After you fix the cause, maintenance resumes at the next sync once you change the repository's entry in `config.toml`, or at once when you open the repository's **Snapshots** page; a password you change in the keyring, a file or an environment variable the entry already names waits for the machine's next try otherwise. Snapshots the machine's earlier installation made, under another machine ID, count as another machine's until you adopt them into one of its plans.

## When maintenance is paused

A paired machine that holds no lease on a repository it asks to maintain forgets, prunes, checks and adopts nothing there; its backups run as usual. **Forget snapshots** and the other maintenance buttons are refused with the code `maintenance-no-lease`.

The **Repositories** page says why maintenance is paused, in a sentence for each reason: **Maintained from this machine, but paused: its hub refused the claim, because another machine maintains or uses this repository.** when the hub refused the claim, **Maintained from this machine, but paused: its hub hasn't decided on its claim yet, for instance while the hub waits for other machines to report or for this machine to prove its lease.** while the hub puts off its answer, and **Maintained from this machine, but paused: it holds no lease on this repository from its hub.** while the hub hasn't approved this machine or granted a lease, or the lease ran out. The entry recording no repository ID, the machine keeping more repositories than one report can name, and listing the repository failing each have their own sentence too. The **Snapshots** page says since when.

When the hub refused the claim, the **Snapshots** page names the machine that maintains the repository, or says another machine uses it, and offers **Stop maintaining from this machine**; setting the entry's maintenance to `hub` works too.

The pause shows from the moment you turn maintenance on with **Turn on maintenance** for a repository the hub doesn't lease to this machine, for example one it leases to another machine, and the **Snapshots** page warns of it at once. Turning maintenance off ends the pause. A repository whose ID was never recorded shows as paused, with no date, and its maintenance is refused.

Each time the hub refuses a claim, the machine sends the notification event `repo.claim_rejected` once, to each rule that names it, naming the machine that maintains the repository when the hub said, in its `holder` field. The hub sends it too, through its own rules, naming the machine whose claim it refused as well, so one rule on the hub hears of every machine's refused claims. Once maintenance of a repository has been paused for 14 days, the machine sends `repo.maintenance_paused` once, so a machine that lost its hub doesn't go unnoticed.

On the hub's **Dashboard**, the card of a machine whose claims the hub refused says how many under **Maintenance**, and the machine's page names each repository, the machine that maintains it, or that another machine uses it, and what to do on the machine. Removing the machine that holds a repository's lease from the hub doesn't free the repository: the hub keeps that lease until it runs out, at most 7 days and an hour later, since the removed machine may still be maintaining it, and the page says until when.

Upgrade the hub before its machines: a machine refuses the leases of a hub of Ladderback 0.8 or earlier, whose answer doesn't say why it refused a claim, keeps its maintenance paused, and says so in its log, while its backups and their reports go on as usual. A hub of a later release that doesn't read reports in pages still grants its leases, on the first 9 repositories a report names.

`maintenance = "hub"` in a repository's entry leaves it to the hub, and the Repositories page says **Left to the hub to maintain.**

A machine gives its lease back to the hub at its next sync after you leave a repository to the hub or turn its maintenance off, unless a long backup to that repository or its maintenance is running then. A backup that runs longer than 22 hours counts on the lease while it runs, so the machine keeps it, and maintains nothing more under it. It gives the lease back at its first sync after the backup ends, and the hub can then give the repository to another machine at once. If Ladderback on the machine stops before then, the lease runs out on its own instead, at most 7 days and an hour later.

A machine paired with a hub names its repositories in up to 8 pages of a report, the ones it maintains itself first: up to 72 of those, and more of the `hub` and `none` ones, which take less room (9 repositories in all to a hub of an older release, which reads one page). So on a machine with more, a `hub` or `none` row the report leaves out adds a note: **Not in the report to the hub, so the hub doesn't know this machine uses it.** The hub doesn't maintain repositories itself yet, so nothing maintains such a repository. Since it is left to Ladderback, its **Snapshots** page still warns not to run `forget`, `prune`, `rewrite` or `repair` on it with restic or the rustic command line ([Getting started](getting-started.md#5-restore-a-file)).

## When a prune waits for another machine's backup

A prune deletes data that a backup still running elsewhere may be about to use. So on a paired machine, the hub holds a repository's prune while another machine connected to it is backing up to that repository, and the machine refuses the prune before changing anything, with the code `maintenance-prune-held`. For a repository named `demo`, it says: **Another machine may be backing up to the repository demo, so the hub holds its prune, and nothing was changed.** Start the prune again with **Prune unused data** once that backup has finished; a held prune isn't queued.

The hub learns what each machine runs from the heartbeat it sends every 30 seconds. When it can't tell, it holds the prune rather than guess: for up to 30 seconds after the hub starts, while a machine runs more than 16 backups at once, and when this machine hasn't heard from its hub in the last 90 seconds. Update the hub and its machines together: a hub from before this check holds every prune.

## After the hub restarts

After any start, the hub gives no repository to another machine until every machine that used it, and every machine approved before the start, has reported since, or 7 days and an hour have passed. The machine that holds the lease keeps it, renewed as before as long as it shows it still holds it. A machine that was off when the hub restarted therefore doesn't lose its repositories, but while one stays off, no repository gets a new maintainer until those 7 days and an hour are up.

A hub restored from an older backup of its data folder may be shown, by a machine, a lease it granted after that backup. It then grants and renews no lease, and its **Machines** tab says why, until you confirm that the hub that granted it is stopped or gone for good: press **End recovery mode**, and confirm as for a pairing token. Do that only once the old hub can't run again, since two hubs that both grant leases could each give one repository to a different machine.

A backup of the data folder holds the copy of the history, `ladderback.db.daily`, and not `ladderback.db`; one taken before Ladderback copied the history for its backups holds `ladderback.db`. To restore a hub's data folder from a backup:

1. Stop the hub, and restore the data folder.
2. If the backup holds no `ladderback.db`, delete `ladderback.db`, `ladderback.db-wal`, `ladderback.db-shm` and `ladderback.db-journal` in the folder, if they are there, and copy `ladderback.db.daily` to `ladderback.db`. Without it, the hub starts with an empty history ([Install](install.md#where-ladderback-keeps-your-files)).
3. If the backup holds `ladderback.db`, keep that file, and delete only the `ladderback.db-wal`, `ladderback.db-shm` and `ladderback.db-journal` in the folder that the backup doesn't hold.
4. Start the hub.

Once the hub starts again, after a restore from a backup or of its `ladderback.db.daily` alone, and before any machine claims maintenance, approve again each machine its **Machines** tab shows under **Waiting for approval** that you had approved already, comparing its key fingerprint as the first time. The restored hub holds such a machine as waiting again, so it doesn't wait for that machine's report before it gives another machine a repository the first may still maintain.

## Known limits

- **A repository that two machines back up to is maintained by neither.** Making the hub its maintenance owner comes later ([README, roadmap](https://github.com/nledford/Ladderback/blob/main/README.md#roadmap), M9).
- **Forget doesn't run on a schedule**, with a hub or without one, and a prune does only when its repository's entry in `config.toml` gives it a schedule ([Getting started](getting-started.md#known-limits)): a machine that holds the lease runs them when you press their buttons. A scheduled prune waits while another machine backs up to the repository, and is skipped if its next one comes first.
- **A machine that lost its hub maintains nothing** once its leases run out, until it leaves that hub with `ladderback unpair` ([Leaving a hub](hub.md#leaving-a-hub)), and for 7 days and an hour after it leaves, until every lease that hub granted has run out.
