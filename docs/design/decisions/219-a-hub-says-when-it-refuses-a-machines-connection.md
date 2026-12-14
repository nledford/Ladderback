# Decision 219: A hub says when it refuses a machine's connection, and why

**Each side names its build in the handshake's first frame, as an optional unsigned field of at most 64 bytes: `machine_version` in `Connect`, the pairing's included, and `hub_version` in `Challenge`, the names `Hello` and `Welcome` use ([decision 163](163-the-wire-and-stored-names-say-machine.md)). When a machine's frame doesn't read as one of the hub's build, the hub's transport closes the connection `version-mismatch <hub release>` if the machine named another build or none, and `protocol-error` if it named the hub's own. While the handshake goes on, the hub keeps the refusal of a machine it registered, waiting or approved, and its pages show it with both builds and which side to upgrade, until one of that machine's connections gets past the handshake** (recorded 2026-12-12; #2031, part 1).

**Amended 2026-12-13 (#2031, part 2):** the machine now says it too. Its page and `hub-status` show a refusal of its build with both builds and the side to upgrade, and it tells its own rules `hub.refused` once a streak ([operations.md §11, "As built: refused-build alerts"](../operations.md)).

**Amended 2026-12-13 (#2210):** a machine that can't read a frame from the hub whose `Challenge` proved it closes the connection `version-mismatch <its build>` through `HubLink::close`, and the hub keeps that close as it keeps its own refusals, so a hub newer than its machine shows it Refused too. No build goes to a hub whose `Challenge` didn't prove it. The hub takes the close only on a connection past its `Welcome`, whose machine proved itself, and before it goes live: the machine closes only once its `Hello` is answered, and a close in the handshake could come from any device naming a machine's ID.

An approved machine's refusal now clears when its connection goes live or sends any frame after the `Welcome`, even one the hub can't read, since that proves the machine read it; not when the hub sends its `Welcome`, so a machine that can't read the `Welcome` on each retry stays one streak; a waiting machine's still clears at its `Welcome`, which ends its connection.

## Why

- **A silent refusal looked like an outage.** A machine on one release and a hub on another (#2024) closed `protocol-error` in the transport, before the hub's pairing saw the frame: neither side said that an upgrade would fix it.
- **The transport decides, not `step`.** A frame that doesn't parse never reaches `HubPairing::step`, so the typed close is decided where the frame is read: `step` answers `Unreadable` for a message it can't read or take, and the transport asks `HubPairing::unreadable`, which reads a first frame leniently for its machine ID and build.
- **Only what didn't read.** A message the hub read and won't take (a machine removed while connected, or registered since its proof) closes `protocol-error` as before and records nothing: the hub knows why, and it isn't a skew.
- **Same build, a fault.** Two sides of one build that can't read each other's frames have a bug, not a skew: naming an upgrade would mislead.

## Consequences

- **Wire, handshake 1 in place ([decision 203](203-handshake-1-carries-the-recovery-chain-and-the-machine-key.md)):** both fields are optional and skipped when absent; an absent `version` means a build older than this check. Every released build ignores a field it doesn't know.
- **An unproved peer learns the release only.** The `Challenge` and the close name the hub's release, never its commit or whether it had changes, as a page before sign-in ([web-ui.md](../components/web-ui.md)); the record keeps both builds whole.
- **The close reason** is an owned `CloseReason` of at most 123 bytes, a WebSocket close frame's limit, at the longest build.
- **The record** is in memory, by machine ID, only for IDs the registry holds, so the registry bounds it; a restart drops it, and the next attempt sets it again. A removal drops it, and so does a `Pair` the hub takes. A frame that doesn't read after the `Welcome` closes the same way and records nothing. Nothing is recorded while the machine holds a live connection, which proves the builds read each other's frames, and going live clears one recorded before. A refusal is decided under the lock that going live and a removal take, so neither lands between its check and its record. The first refusal of a streak is logged; the browsers are told when one starts, changes or clears, never at each attempt.
- **The pages:** the dashboard card's fact **Connection: Refused**, an error alert on the machine's page, and a note on its row in Settings → Machines, each naming both builds and the side to upgrade. `machine-refused` tells open pages to read again.
- **Lists of what each side reads (`reads`) are left to the first change that needs one** (#2046, part 3): a build without them reads as "none", so no frame shape changes until then.

## Known limits

- **A waiting machine's close comes too late.** The hub ends a waiting machine's connection with its `Welcome`, so the close of a machine that can't read that `Welcome` reaches no session and the hub keeps nothing. Once approved, its next connection is refused and shown.
- **Any device on the network can mark a registered machine Refused while it is offline,** by sending a frame that doesn't read under its ID, until that machine's next connection clears it. The builds the page names are that device's word, unauthenticated, so the upgrade it says may be wrong. It unlocks, grants and hides nothing.
