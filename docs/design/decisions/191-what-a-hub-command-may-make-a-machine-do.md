# Decision 191: What a hub command may make a machine do

**Amended by [decision 259](259-consent-to-hub-commands-is-given-to-one-hub.md)** (2026-12-22, #2220): the off switch is the pin's `consent` bound to the pinned hub key's fingerprint; `allow-hub-commands` is only the default answer pairing offers.

**What a hub command may make a machine do becomes safety invariant I9 in §0. A hub command only starts or cancels a backup, until `RestoreRequest` adds a restore into a new folder. The machine acts on a command only while `allow-hub-commands` is on, and only when it was signed on its connection, requested within 15 minutes of the hub's time and not already remembered. It runs only a plan its configuration names, at most 12 hub backups an hour and one per plan every 5 minutes. A cancel reaches any running or waiting backup, whoever started it. No command reaches maintenance or a restore in place, and none carries a plan's contents, a path, a repository's settings or a secret** (recorded 2026-11-30, §0, §7.2; #1751; the maintainer's decision). It states the bounds [decision 176](176-the-hub-runs-and-cancels-a-machines-backups.md) built as an invariant, and changes no behavior.

## Why

- **The bounds had no invariant.** Since #1683 a hub can start and cancel a machine's backups. Code and decision 176 bounded that, but §0 named none of it, so a later change could widen what a command reaches with no invariant's test to stop it.
- **A buggy or stale hub, not a hostile one.** Under [decision 182](182-the-default-deployment-is-a-home-network.md), a hub holding the key is the person's own server. I9 guards against that server sending what it shouldn't, or sending it again; the machine's own defense against its hub is `allow-hub-commands = false`.
- **Three bounds had no test.** An audit of origin/main `0c088bca8` found every bound held, and that three had no test: a replayed command answered through the use case, a hub's backup running no forget or prune, and a full ledger leaving the schedule and Back up now running.

## Decided

1. **The row.** I9 in §0 states the rule above, enforced in `app` (`AnswerHubCommands::answer`, `AgentChannel::take`), `domain` (`domain::fleet`), `store` (the command ledger) and the composition root (the plan runner's `HubRuns`), each test named in the row.
2. **The off switch governs taking a command.** As in decision 176, the machine reads `allow-hub-commands` for every command it takes. A backup the hub's command already queued still runs once the setting is turned off, as does one resumed after an orderly stop ([decision 73](73-the-persistent-queue-and-the-scheduler-loop.md)).
3. **The cancel's scope.** A hub may cancel any running or waiting backup: a scheduled one, a person's, or its own, as decision 176 built it. A run canceled from the hub counts as a run a person canceled for I8.
4. **The missing tests.** `app`'s unit tests of `AnswerHubCommands` pin a replayed command (`command-replayed`, nothing run) and a full ledger (every command refused, `command-rate-limited`, until the oldest ID is forgotten); the composition root's `hub_runs.rs` pins that the hub's backup asks the engine for the backup alone and evaluates no retention, and that a full ledger, on the database the operation log shares, leaves the schedule and Back up now running. `fleet/hub_commands.feature` gains the full ledger's refusal and its end.

## Rejected

- **A limit on how often a hub may cancel.** One cancel per backup is enough to stop a machine's backups, so a limit bounds nothing.
- **A row without a decision.** An invariant can't be weakened by a change, so adding one is a design decision of its own, recorded here.

## Known limits

- **Commands still to come.** `RestoreRequest` (M9, #575; [decision 109](109-restore.md)) restores into a new folder only, and only on a machine that sets `allow-hub-restore = true`; `FetchLog` ([decision 187](187-the-hub-shows-a-machines-failure-in-the-machines-own-words.md)) reads a run's log and changes nothing; `UpdatePlan` is reserved for after 1.0. None is built. When one lands, I9's row names it and its bounds.
- **An unrecorded run isn't counted.** The machine records a hub's run in `hub_runs` once the backup is queued. Should that write fail, the backup runs uncounted, so the run limits don't count it, and the machine logs the error (decision 176, "Known limits").
- **No forget or prune is shown by none asked for by the time the hub's backup has ended.** The test's runner drops the channel on which a run's end reaches the scheduler, so a forget started from there after the end is out of its reach; nothing in the hub's path starts one.
