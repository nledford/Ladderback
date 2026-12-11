# Decision 213: A machine that leaves its hub maintains nothing until every lease that hub could have granted has run out

**`ladderback unpair` keeps a hold after leaving in the same transaction that drops the hub's leases, epoch floors, verdicts and pauses: until 7 days and an hour after the machine left, on its own clock, it maintains nothing, on any repository, paired with a new hub or not. One hold covers the whole machine and names the hub left when its pin can be read. Leaving again keeps whichever hold ends later. Every maintenance gate refuses while it runs (`maintenance-held-after-leaving`, naming when it ends), and the repository list and the Snapshots page show each repository the machine asks to maintain as held after leaving, until that time** (recorded 2026-12-08; #2078, slice 2).

**Amended 2026-12-09 ([decision 217](217-a-person-ends-the-hold-after-leaving-at-the-machines-terminal.md), #2078):** `ladderback old-hub-gone` ends the hold at once, at the machine's terminal, once the person says the hub it left is gone and no other machine maintains under its leases. It also ends a hold that can't be read, which had no way out but a restore.

**Amended 2026-12-10 ([decision 218](218-the-next-hub-honors-a-machines-hold-after-leaving.md), #2078):** the next hub now honors the hold. The machine's `Hello` tells it how much of the hold is left, and that hub maintains nothing of its own on the repositories the machine reports until the hold ends on its own clock.

## Why

- **Unpairing opened an I1 window.** A machine that left its hub maintained its `local` repositories at once, while a lease the hub granted another machine could still run for up to 7 days, an hour more past its expiry while the hub counts it. Until now the guide and `hub-recover`'s message asked the person to wait that long before unpairing, which nothing enforced.
- **The whole machine, not the repositories it held.** Another machine of the old hub's fleet may hold a lease on a repository this one never held, nor asked for, and this machine can't know which: the hold covers every repository.
- **7 days and an hour from leaving, on the machine's clock.** The hub grants nothing after the machine left it if it is lost, and the hub counts each lease it granted an hour past its expiry (decision 147). That bounds the hold only because every holder caps what it receives: a machine keeps a grant's life, its expiry less the hub's clock when it signed, for no more than a lease's life, 7 days, from its request. A hub renews to the later of the expiry it gave before and a lease's life from now, so one whose clock once ran fast signs a longer life, which the holder cuts back (amends [decision 151](151-a-paired-machine-maintains-only-under-its-hubs-lease.md)). The machine reads no hub's clock once it left, so its own is the one it has.
- **Checks are held too.** A check is maintenance under I1, as [decision 151](151-a-paired-machine-maintains-only-under-its-hubs-lease.md) says, so the hold refuses it as it refuses a forget or a prune. Backups go on.
- **A new hub's grant doesn't end it.** A new hub knows nothing of the old hub's leases, so its grant can't prove that no other machine still holds one on the same repository.
- **Never shortened.** A second `unpair` from a clock set back would otherwise end the hold before the first hub's leases ran out.

## Consequences

- The `LeaseCache` port gains `hold_after_leaving()` and `leave(hold)`; migration `0017_machine_hold_after_leaving.sql` adds the one-row table `machine_hold_after_leaving (id, hub_key, left_at, until)`.
- `MaintenanceStanding` gives `HeldAfterLeaving { until }` before every other reason, a live lease included, for each repository the machine asks to maintain, with the time it left as `since`; the wire's `maintenance-standing` carries `reason = held-after-leaving` and `until`.
- `unpair`'s done message says when the hold ends, in the person's zone; the guide and `hub-recover`'s message no longer ask for a manual wait.
- **A hold that can't be read refuses.** A machine whose store can't say whether it left a hub maintains nothing, paired or not (`maintenance-hold-after-leaving-unreadable`), and shows each repository it asks to maintain paused `hold-after-leaving-unreadable`, so the page never says nothing is paused while runs are refused.
- **The hold reaches the disk before the pin is forgotten.** On macOS a commit's sync can stop in the drive's cache, so `leave` flushes the drive after its commit, as the hub does before it signs a grant (decision 178); a flush that fails fails `unpair`, which keeps the pin.
- **An `unpair` that keeps the hold but can't finish** (its outbox can't be emptied or its pin forgotten) says the machine is now held until that time and is still paired with the hub, and to run `unpair` again, which keeps the later hold and finishes.

## Known limits

- **A clock set forward ends the hold early.** The machine's wall clock is the only one it keeps across restarts; a clock set forward past the hold ends it, as it ends any lease the machine holds.
- **Leaving a hub that is still running holds this machine even when no other machine could hold a lease**, as with a fleet of one: the machine can't tell, and the cost is a week without maintenance.
- **A data folder restored from before the unpair comes back with no hold.** The hold lives in the data folder's database, so a copy from before the machine left holds that hub's pin and leases again, not the hold.
- **A machine that unpaired on an earlier release gets no hold when it upgrades.** That release's `unpair` dropped the leases and pin and kept nothing to set a hold from, so the upgrade can't tell it ever left.
- **A machine that turns hub mode on during its hold** is held for its own maintenance, but still grants leases to its machines (#2045).
- **A prune already deleting runs to its end.** The hold refuses each run that starts while it runs, and stops none already running.
- **The bound needs the whole fleet on this release.** A machine on an earlier release keeps a hub's signed life uncapped, so a hub whose clock once ran fast can still grant it a lease that outlives the hold. Before 1.0 a hub and its machines upgrade together ([§7.2](../multi-machine/versions.md#723-leases-versions-and-the-recovery-chain)), and a newer hub refuses that release's protocol anyway.
- **A lease kept from before this release keeps its stored end**, which is uncapped. It ends at the latest 7 days after its next renewal on this release, since each renewal replaces it.
- **An old hub that keeps running can renew another machine's lease past the hold.** The machine that left can't stop its old hub, so another machine of that fleet may keep a live lease, and both maintain one repository once the hold ends; only detaching it online, with the hub told, closes that (#2045).
