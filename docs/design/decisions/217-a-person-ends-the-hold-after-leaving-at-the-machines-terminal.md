# Decision 217: A person ends a machine's hold after leaving at its terminal, saying the hub it left is gone

**`ladderback old-hub-gone`, run at the machine's terminal while its daemon is stopped, ends the hold after leaving at once, once the person confirms that the hub the machine left is gone for good and that no other machine still maintains under its leases. In the same transaction it keeps their statement: the key of the hub the hold named, when they said it and when the hold would have run out. The daemon says the statement in its log at each start while it stands, and the next hub the machine pairs with is told it** (recorded 2026-12-09; #2078, slice 3).

**Amended 2026-12-10 ([decision 218](218-the-next-hub-honors-a-machines-hold-after-leaving.md), #2078):** a statement the next hub hears in a `Hello` that carries no hold ends the hold that hub keeps for the machine.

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
- **The next hub shows it as the person's word** (slice 3b). The machine's `Hello` carries the statement while it stands; the hub reads it where it enters, keeps it per machine in `hub_old_hubs_gone` (migration `0020`), logs it on first hearing and says it in the machine's note on Settings → Machines, for as long as it still stood then by the machine's clock, each statement at most 7 days and an hour by the hub's, with no dismiss button. An open Machines page reads the list again when the hub keeps a new statement, which it tells as `machine-noted`, and when the first note it shows ends. A statement the hub can't believe, said after its `Hello` or ending a hold longer than 7 days and an hour, is heard as none.

## Known limits

- **A wrong statement is undone only by pairing with that hub again,** or by setting maintenance to `none` on the repositories it shares.
- **A statement naming no hub survives pairing with any hub:** the machine can't tell whether it is the hub it left, and the hub it pairs with is told, which may be the hub it left. A hub ignores a statement naming its own key, neither keeping nor logging it.
- **A hold naming no hub keeps only when it began.** If the machine left hub A, paired with B and couldn't forget B's pin as it left it, B's pin was paired after the hold began, so the command ends the hold while the machine still pins B. B's ledger still governs the machine, so I1 holds, but the statement says B is gone while it pins B.
- **Leaving again with no pin names no hub,** so `unpair` run twice turns a named hold into one naming none, and the person vouches for every hub left since.
- **A statement dropped as the machine pairs again with the hub it names is lost if a later step of that pairing fails.** The hold is already ended, so I1 holds; the cost is that the next hub the machine pairs with isn't told.
- **A hold naming no hub makes the person vouch for every hub the machine left since it began,** not only the last: the machine can't tell which of them still grant leases.
- **The 7 days and an hour bound each statement, not the note.** A machine that makes a new statement at each connection, which an honest daemon can't, keeps its note shown: each new statement is shown afresh. It is only that machine's word.
- **A statement whose machine's clock went back is not heard until that clock passes it.** A clock stepped back between `unpair` and `old-hub-gone` makes the hold look longer than 7 days and an hour after the statement; one stepped back after the statement makes it look said after its `Hello`. The next hub hears none of either until the machine's clock passes when it was said, while the machine's log still says at each start that it tells the next hub.
- **A data folder restored from before the statement brings the hold back,** which is safe; the next hub keeps showing what it was told until its own end.
