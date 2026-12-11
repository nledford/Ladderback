## 7. Multiple computers

**In every build from the MVP's release.** The hub this section describes, `serve --hub`, pairing, the sync protocol and their pages and commands, ships in every build from the MVP's first release candidate, the first release with the hub and the first to ship protocol 1; decision 88 applies from then ([decision 122](decisions/122-hub-out-of-releases-until-m8.md) as amended). Without a hub, an agent maintains a repository as §7.3 says for that case.

**Becoming the hub** ([decision 136](decisions/136-an-installed-machine-becomes-the-hub.md)). Any installed machine becomes the hub in place, by the command line or, after M8, a form in Settings; a hub can also run beside a machine, as a second Ladderback it pairs with. From the MVP's release, hub mode is `hub` in the `[serve]` table of `config.toml`, with the listening address (`listen`) and the allowed host names (`allowed-hosts`), read at start, and a command-line flag (`serve --hub`, `--hub=false`, `--listen`, `--allowed-host`) overrides its key ([decision 167](decisions/167-hub-mode-in-the-serve-table.md)): Settings then shows the value read-only and says the command line sets it. Hub mode turned off while any machine is paired, approved or waiting, stays on, and the daemon names those machines at start. Moving a machine's data into a container is not supported until #1050.

Each part is a file of its own:

- [7.1 Pairing and identity](multi-machine/pairing.md#71-pairing-and-identity)
- [7.2 Sync protocol (`/sync/v1`, WebSocket, JSON, versioned)](multi-machine/sync-protocol.md#72-sync-protocol-syncv1-websocket-json-versioned): the messages, signed messages and the hub's commands
  - [7.2.1 The handshake, the hub's keys and recovery](multi-machine/handshake.md#721-the-handshake-the-hubs-keys-and-recovery)
  - [7.2.2 Connections, reports and alerts](multi-machine/reports.md#722-connections-reports-and-alerts)
  - [7.2.3 Leases, versions and the recovery chain](multi-machine/versions.md#723-leases-versions-and-the-recovery-chain)
- [7.3 Repository maintenance: exactly one owner](multi-machine/maintenance.md#73-repository-maintenance-exactly-one-owner): repository identity, aliases, owners, requests and grants
  - [7.3.1 Leases and paused maintenance](multi-machine/leases.md#731-leases-and-paused-maintenance)
  - [7.3.2 Hub moves and the start window](multi-machine/hub-moves.md#732-hub-moves-and-the-start-window)
  - [7.3.3 Without a hub](multi-machine/without-a-hub.md#733-without-a-hub)
  - [7.3.4 Snapshot ownership, forget, prune and check](multi-machine/forget-and-prune.md#734-snapshot-ownership-forget-prune-and-check)
