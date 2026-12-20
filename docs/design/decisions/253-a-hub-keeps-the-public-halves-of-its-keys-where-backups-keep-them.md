# Decision 253: How does a hub restored from its own backup name the hub key it replaced?

**The hub writes the public half of each hub key it uses to `hub-public-keys` in its data folder, a file that holds no secret and that backups keep. A first recovery takes the replaced key from `hub-key`, and when that file doesn't exist, from the newest line of `hub-public-keys`. A replaced key found either way is trusted exactly as [decision 194](194-a-holder-renews-only-the-lease-it-proves-it-holds.md) trusts one read from `hub-key`: neither the wire nor the machine changes. This amends decision 194, "A first recovery whose `hub-key` was lost"** (decided by the maintainer 2026-12-19, recorded 2026-12-20; §7.1, §7.3, I1, I4; #2005).

## Why

Decision 194 renews a lease only when its holder's floor is proven, signed by the hub's current key or by a key a kept recovery replaced. `hub-recover` learns the key the first recovery replaces only from `hub-key`, and every backup leaves out the files matching `hub-key*` ([decision 120](120-agent-hub-connection-security.md), "How a backup leaves them out"). A hub restored from its own backup, the usual way back from a lost disk, therefore never knows that key: each holder is refused `Unproven`, and nothing is maintained on its repositories for up to 7 days and an hour, until the leases run out.

The key's public half is no secret, and the backup already keeps the registry decision 194 relies on. Keeping the public half beside it closes the gap.

## The decision

1. **The file.** `hub-public-keys` holds one public key a line, written as `hub-recovery-key` is (decision 120, "What each holds"), oldest first. It keeps the newest 16: the oldest are let go of, and the file is replaced whole by a rename, as `hub-recoveries` is under `MAX_RECOVERIES`. Its name lies outside every exclusion glob, so a plan over the data folder keeps it. It holds public halves only: never a seed, a private key or anything derived from one, so I4 is untouched.
2. **At each start.** When the newest line isn't the public half of `hub-key`, the hub adds that line, so a hub upgraded from a release without the file has it at its first start, before any loss. A start that finds the file damaged replaces it with the current key's line, logs that it did, and starts.
3. **At a recovery.** The recovery adds the key it hands over to only after `hub-recoveries` keeps the recovery (`finish_kept`), so a recovery cut short leaves no line for a key no machine was ever handed over to.
4. **Which key a recovery replaces.** When a recovery is already kept, the replaced key is the last kept recovery's `new_hub_key`, as today, and the file isn't read. A first recovery takes it from `hub-key`. Only when `hub-key` doesn't exist does it read the newest line of `hub-public-keys`. A `hub-key` that is damaged or that others can read keeps no replaced key, as today: such a key counts as lost or leaked, and its line in the file isn't trusted in its place.
5. **Reading the file.** It is read as the other key files are. One that others can read or write refuses the recovery before anything changes, as an unreadable `hub-key` does, and the person corrects its mode and runs `hub-recover` again. A damaged one counts as missing. The key found is kept as the last field of the recovery's line in `hub-recoveries`, as decision 194 has it, and is never sent to a machine.
6. **The same rule as before.** A floor that key signed proves a lease only within 7 days and an hour of the recovery's `made_at`, and only when it says `held`, by decision 194's rule. A report still counts only with its proof ([decision 137](137-a-hub-moves-by-handover-never-by-copy.md)); a machine's word never names a hub key.
7. **A key known neither way** still costs the pause decision 194 describes, and `hub-recover` and the deferral say until when (#1900).

## What it proves, and what it doesn't

- **It proves** what `hub-key` proved: which key the hub used, on the word of the hub's own restored data folder. That folder comes back from repository storage, which isn't trusted; what keeps the storage from planting a line is the repository password, under which rustic encrypts and authenticates every snapshot. Without it, storage can only withhold newer snapshots, the older-backup case below.
- **The limit.** Anyone who can write a snapshot of the hub's data folder, such as a machine that shares the hub's backup repository and holds its password, could plant a key of its own in the file. They could already rewrite the registry in the same snapshot, so this decision gives them nothing new.
- **It doesn't prove** that the restored folder is the newest. A backup older than a later key keeps the older key, whose holders' floors were signed by the newer one: they prove nothing, and the hub pauses as today.
- **It doesn't make a replaced key safe.** The key may be the leaked one. What bounds it is decision 194: its trust ends 7 days and an hour after the recovery, and a holder that released its lease after the backup reports `held: false` and is refused (#1709).
- **It doesn't bind** a hub key to the recovery key. Only a signature by the recovery key could.

## Rejected

- **Option C, the authenticated holder's word, for the window after a recovery:** safe for honest machines, but it puts a time-window exception into decision 137's "a report counts only with its proof", to save a pause this decision removes without one.
- **Option D, the binding `Paired` carries:** `Paired` is signed by the hub key it vouches for, so any machine can make one for a key of its own; it proves no more than option C, at a wire field's cost.
- **Falling back to the file for a damaged or exposed `hub-key`:** it would trust a key decision 194 counts as lost or leaked.
- **A file named `hub-keys` or `hub-key.pub`:** the `hub-key*` glob would leave it out of backups.
- **Asking the person for the old key's fingerprint:** 64 hex digits are too long to type, and a short prefix can be ground.

A recovery key that signs every hub key the hub uses stays a direction for when key rotation by handover is built: it would also cover a backup older than a rotation, at the cost of a wire field and a machine change.

## Cost and known limits

- About 100 production lines: the file's format and capped read in `domain::fleet::key_files`, the write at start and after a kept recovery, the fallback in `recover.rs`, and a test that a backup of the data folder keeps the file. The user guide's pages on recovery (`hub.md`, `hub-maintenance.md`) change with that pull request.
- A hub recovered onto an empty disk ([decision 185](185-a-hub-recovered-onto-an-empty-disk-takes-its-machines-back-pending.md)) gains nothing: it has no folder to restore, and its hold already runs 7 days and an hour.
- A hub that lost its disk before upgrading to a release that writes the file has no line to read, and pauses as today.
- `db rebuild` doesn't touch the file, which isn't in the database.
