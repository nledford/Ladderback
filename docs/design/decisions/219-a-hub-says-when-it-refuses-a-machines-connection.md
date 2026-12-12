# Decision 219: A hub says when it refuses a machine's connection, and why

**Each side names its build in the handshake's first frame, `Connect` and `Challenge`, as an optional unsigned `version` of at most 64 bytes. When a machine's frame doesn't read as one of the hub's build, the hub's transport closes the connection `version-mismatch <hub build>` if the machine named another build or none, and `protocol-error` if it named the hub's own. While the handshake goes on, the hub keeps the refusal of a machine it registered, waiting or approved, and its pages show it with both builds and which side to upgrade, until one of that machine's connections gets past the handshake** (recorded 2026-12-12; #2031, part 1).

## Why

- **A silent refusal looked like an outage.** A machine on one release and a hub on another (#2024) closed `protocol-error` in the transport, before the hub's pairing saw the frame: neither side said that an upgrade would fix it.
- **The transport decides, not `step`.** A frame that doesn't parse never reaches `HubPairing::step`, so the typed close is decided where the frame is read: `step` answers `Unreadable` for a message it can't read or take, and the transport asks `HubPairing::unreadable`, which reads a first frame leniently for its machine ID and build.
- **Same build, a fault.** Two sides of one build that can't read each other's frames have a bug, not a skew: naming an upgrade would mislead.

## Consequences

- **Wire, handshake 1 in place ([decision 203](203-handshake-1-carries-the-recovery-chain-and-the-machine-key.md)):** both fields are optional and skipped when absent; an absent `version` means a build older than this check. Every released build ignores a field it doesn't know.
- **The close reason** is an owned `CloseReason` of at most 123 bytes, a WebSocket close frame's limit, at the longest build.
- **The record** is in memory, by machine ID, only for IDs the registry holds, so the registry bounds it; a restart drops it, and the next attempt sets it again. A removal drops it. A frame that doesn't read after the `Welcome` closes the same way and records nothing. The first refusal of a streak is logged.
- **The pages:** the dashboard card's fact **Connection: Refused**, an error alert on the machine's page, and a note on its row in Settings → Machines, each naming both builds and the side to upgrade. `machine-refused` tells open pages to read again.
- **Lists of what each side reads (`reads`) are left to the first change that needs one** (#2046, part 3): a build without them reads as "none", so no frame shape changes until then.

## Known limits

- **Any device on the network can mark a registered machine Refused** by sending a frame that doesn't read under its ID, until that machine's next connection clears it. That labels the machine only: it unlocks, grants and hides nothing.
- **The machine says nothing yet:** its side, `hub-status` and `hub.refused`, is #2031's part 2.
