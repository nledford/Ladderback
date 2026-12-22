# The hub's commands

From 0.7.0, a paired machine takes two commands from its hub: run one of its plans' backups now, and cancel a backup it runs. The hub's pages don't offer them for a paired machine yet (see [Known limits](#known-limits)); this page says what a machine takes, and how its person consents to them for one hub.

## What the hub can ask

- **Run a plan now.** The machine starts a backup of one of its own plans, as its own **Back up now** does. A plan whose backup already runs or waits answers with that backup, so asking twice is harmless. The machine's **Operations** page says the hub started it.
- **Cancel a backup.** Only a backup: a forget, a prune or a check is canceled on the machine's own page.

Nothing else. The hub can't change a plan, read a file, restore, or touch maintenance, and a command carries no password, path or plan contents. [Decision 176](https://github.com/nledford/Ladderback/blob/main/docs/design/decisions/176-the-hub-runs-and-cancels-a-machines-backups.md) has the whole design.

## Who can ask

Only a person signed in on the hub's web UI. No API token, AI agent or script can send a command. With sign-in off, only the hub's own computer can ask ([Sign-in](remote-access.md#sign-in)).

## When a command is refused

The hub sends a command only to a machine connected to it now, and waits at most 20 seconds for its answer. Nothing waits to be sent later: a machine that is offline is refused at once, with its plan's next scheduled run, so a backup never starts hours after you asked. A machine that doesn't answer in time may or may not have acted; its page shows what it runs once it reports.

Each refusal says why, such as a machine that runs an earlier release, which takes no commands, or one that hasn't consented to this hub's commands. A machine runs at most one backup of a plan that its hub started every 5 minutes, and 12 an hour; past that, the refusal says when to ask again.

## Consent to the commands

When a machine pairs from its terminal or its own page, it asks whether this hub may run and cancel backups on that machine and read their run logs. The `[agent] allow-hub-commands` setting in its `config.toml` (on unless set to `false`) is the answer offered; an unreadable configuration offers no consent. At the terminal, `--hub-commands` grants without asking and `--hub-commands=false` refuses; on the page, the review's checkbox carries the answer.

The answer is kept in the machine's `hub-pin` file, bound to the fingerprint of the hub key it paired with. A different hub, or a recovery that changes the hub key, starts with no consent, and the hub's approval screen says the machine asks first. Pairing again with a token from the same hub updates the answer; Settings will change it with a step-up once #2222 lands. It controls both commands and the hub's reads of run logs, and nothing else: the machine still reports to its hub, and its schedules and its own **Back up now** go on.

Existing pairings have no consent line yet. While Ladderback is stopped on the machine, carry them over with the migration script:

```sh
python3 scripts/migrate-hub-consent.py
```

It reads `hub-pin` and `config.toml`, grants consent to the pinned hub when `allow-hub-commands` is on, and removes a stale consent line when it is off; it writes the pin atomically and is safe to run again. Without it, the machine takes no commands until it pairs again. The script is in the [Ladderback repository](https://github.com/nledford/Ladderback/blob/main/scripts/migrate-hub-consent.py); `--data-dir`, `--config-dir` and `--dry-run` are its options.

## Known limits

- **The hub's pages have no button to run or cancel a paired machine's backup yet** ([#1461](https://github.com/nledford/Ladderback/issues/1461)). The hub's own card backs up the hub itself ([The hub's dashboard](hub-dashboard.md#backing-up-from-the-hubs-own-card)).
