# Decision 217: A person ends a machine's hold after leaving at its terminal, saying the hub it left is gone

**`ladderback old-hub-gone`, run at the machine's terminal while its daemon is stopped, ends the hold after leaving at once, once the person confirms that the hub the machine left is gone for good and that no other machine still maintains under its leases. In the same transaction it keeps their statement: the key of the hub the hold named, when they said it and when the hold would have run out. The daemon says the statement in its log at each start while it stands, and the next hub the machine pairs with is told it** (telling the hub ships in slice 3b, with this one; recorded 2026-12-09; #2078, slice 3).

## Why

- **The hold is right when the old hub may still run, and a week lost when it doesn't.** [Decision 213](213-a-machine-that-leaves-its-hub-holds-its-maintenance.md) holds the whole machine because it can't tell. The person often can: the hub was lost 7 days and an hour ago or more, every other machine of its fleet left it too (each is then held itself), or this machine shares no repository with them. They vouch for it, as `hub-recover` asks them to vouch that the old hub is stopped.
- **Their word, not proof.** [Decision 99](99-who-is-trusted.md) trusts the person and every program running as them, so `--yes` from a script is allowed. The defense is accountability: the statement is kept, logged at each start while it stands, and shown to the next hub.
- **At the terminal only, with the daemon stopped.** The data folder's lock keeps the daemon, `unpair` and a second `old-hub-gone` out. No web, HTTP or MCP route ends a hold.
- **Under the connection attempt's lock.** `pair` holds it from its `Pair` to its pin write, so no pairing pins the old hub between the command's read of the pin and the end of the hold; another attempt under way makes the command refuse.

## Consequences

- The `LeaseCache` port gains `old_hub_gone()`, `end_hold(ending, now)` and `drop_old_hub_gone(hub)`; migration `0019_machine_old_hub_gone.sql` adds the one-row table `machine_old_hub_gone (id, hub_key, stated_at, hold_until)`.
- `end_hold` deletes only the hold the person was shown, matched on `left_at`, `until` and the hub NULL-safely, and refuses a hold that ran out while they were asked; nothing changes then.
- **A hold covering more than one hub names none.** Leaving a hub while the hold still runs keeps one hold, from the earlier leave to the later end, and names a hub only when both leaves name the same one. The command then asks the person to vouch for every hub the machine left since the hold began, so a statement about the later hub never ends a hold the earlier hub's leases still need.
- **Only a damaged hold is one that can't be read,** and it is ended too, with no hub and no end recorded, once the machine pins no hub. A store that fails for now ends nothing. While a pin is readable, the command refuses, saying to run `unpair` and then the command again: `unpair` replaces a damaged hold with one naming no hub: over its times where they still read, kept as any running hold is, so a clock set back never shortens it; otherwise running 7 days and an hour from then.
- **A pin of a hub the hold covers refuses,** saying to run `unpair` again: the hub a named hold names, or, for a hold naming none, a hub paired with no later than the hold began. A pin that can't be read refuses too.
- **Pairing again with the hub a statement names flushes the drop to the drive before the pin is written,** as `unpair` flushes the hold, so a power cut never keeps the statement beside that hub's pin.
- No running hold is a no-op that exits 0 and says why: never left a hub, the hold ran out, or the person already said so.
- **The next `unpair` drops the statement,** in its own transaction; pairing with a new hub keeps it, so that hub learns it. **Pairing again with the hub it names drops it:** that hub answered, so it isn't gone, and is never told it was.
- The messages that say a machine is held name the command.

## Known limits

- **A wrong statement is undone only by pairing with that hub again,** or by setting maintenance to `none` on the repositories it shares.
- **A statement naming no hub survives pairing with any hub:** the machine can't tell whether it is the hub it left.
- **A hold naming no hub keeps only when it began.** If the machine left hub A, paired with B and couldn't forget B's pin as it left it, B's pin was paired after the hold began, so the command ends the hold while the machine still pins B. B's ledger still governs the machine, so I1 holds, but the statement says B is gone while it pins B.
- **Leaving again with no pin names no hub,** so `unpair` run twice turns a named hold into one naming none, and the person vouches for every hub left since.
- **A statement dropped as the machine pairs again with the hub it names is lost if a later step of that pairing fails.** The hold is already ended, so I1 holds; the cost is that the next hub the machine pairs with isn't told.
- **A hold naming no hub makes the person vouch for every hub the machine left since it began,** not only the last: the machine can't tell which of them still grant leases.
- **A data folder restored from before the statement brings the hold back,** which is safe; the next hub keeps showing what it was told until its own end.
