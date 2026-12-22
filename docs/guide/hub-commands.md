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

The answer is kept in the machine's `hub-pin` file, bound to the fingerprint of the hub key it paired with. A different hub, or a recovery that changes the hub key, starts with no consent, and the hub's approval screen says the machine asks first. If the file has no room left for it, the machine pairs, refuses the commands and says so.

To change the answer, give the machine its hub's address with the answer, or pair it again with a token from the same hub:

```sh
ladderback pair https://nas.example.com:9898 --hub-commands=false
```

The machine keeps the answer only once the hub at that address answered and proved its key. Refusing then takes effect at once, since the machine reads the answer for each command; allowing takes effect the next time the machine connects to its hub. When the hub doesn't answer, the command fails and says that what the hub can do is as it was. To refuse the commands without the hub, do one of these on the machine, with its Ladderback stopped:

- **Leave the hub:** `ladderback unpair` ([Leaving a hub](hub.md#leaving-a-hub)).
- **Stay paired:** set `allow-hub-commands = false` in the `[agent]` table of `config.toml`, then run the migration script below.

Changing `allow-hub-commands` alone changes nothing on a machine that is paired already. The answer controls both commands and the hub's reads of run logs, and nothing else: the machine still reports to its hub, and its schedules and its own **Back up now** go on.

A machine that refuses its hub's commands says so in its log each time Ladderback starts, and when it follows a hub that was recovered, with the command that allows them.

Existing pairings have no consent line yet. Stop Ladderback on the machine ([how, on each system](running-as-a-service.md#going-back-to-an-earlier-release)), carry them over with the migration script, and start it again:

```sh
python3 scripts/migrate-hub-consent.py
```

It reads `hub-pin` and `config.toml`, grants consent to the pinned hub when `allow-hub-commands` is on, and removes a stale consent line when it is off; it writes the pin atomically and is safe to run again. It changes nothing and fails while Ladderback runs, or when the pin has no room for the line. It names the `hub-pin` file it looked at: if that isn't this machine's, as when you run it as another user, name the right folders with `--data-dir` and `--config-dir`. Without it, the machine takes no commands until it pairs again. The script is in the [Ladderback repository](https://github.com/nledford/Ladderback/blob/main/scripts/migrate-hub-consent.py); `--dry-run` shows what it would do.

## Known limits

- **The hub's pages have no button to run or cancel a paired machine's backup yet** ([#1461](https://github.com/nledford/Ladderback/issues/1461)). The hub's own card backs up the hub itself ([The hub's dashboard](hub-dashboard.md#backing-up-from-the-hubs-own-card)).
