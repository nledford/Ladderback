# The hub's commands

From 0.7.0, a paired machine takes two commands from its hub: run one of its plans' backups now, and cancel a backup it runs. The hub's pages don't offer them for a paired machine yet (see [Known limits](#known-limits)); this page says what a machine takes, and how to turn the commands off on it.

## What the hub can ask

- **Run a plan now.** The machine starts a backup of one of its own plans, as its own **Back up now** does. A plan whose backup already runs or waits answers with that backup, so asking twice is harmless. The machine's **Operations** page says the hub started it.
- **Cancel a backup.** Only a backup: a forget, a prune or a check is canceled on the machine's own page.

Nothing else. The hub can't change a plan, read a file, restore, or touch maintenance, and a command carries no password, path or plan contents. [Decision 176](https://github.com/nledford/Ladderback/blob/main/docs/design/decisions/176-the-hub-runs-and-cancels-a-machines-backups.md) has the whole design.

## Who can ask

Only a person signed in on the hub's web UI. No API token, AI agent or script can send a command. With sign-in off, only the hub's own computer can ask ([Sign-in](remote-access.md#sign-in)).

## When a command is refused

The hub sends a command only to a machine connected to it now, and waits at most 20 seconds for its answer. Nothing waits to be sent later: a machine that is offline is refused at once, with its plan's next scheduled run, so a backup never starts hours after you asked. A machine that doesn't answer in time may or may not have acted; its page shows what it runs once it reports.

Each refusal says why, such as a machine that runs an earlier release, which takes no commands, or one with the commands turned off. A machine runs at most one backup of a plan that its hub started every 5 minutes, and 12 an hour; past that, the refusal says when to ask again.

## Turning the commands off

A machine takes the hub's commands unless its `config.toml` says otherwise. To turn them off, set this in the `[agent]` table of that machine's `config.toml`, in its settings folder ([Install](install.md#where-ladderback-keeps-your-files) lists it):

```toml
[agent]
allow-hub-commands = false
```

It controls both commands, run and cancel, and nothing else: the machine still reports to its hub, and its schedules and its own **Back up now** go on. The hub can't turn it back on. Turning it off takes effect at once, since the machine reads the setting for each command; turning it on again takes effect the next time the machine connects to its hub. A `config.toml` the machine can't read counts as off.

## Known limits

- **The hub's pages have no button to run or cancel a paired machine's backup yet** ([#1461](https://github.com/nledford/Ladderback/issues/1461)). The hub's own card backs up the hub itself ([The hub's dashboard](hub-dashboard.md#backing-up-from-the-hubs-own-card)).
- **A command asked as its machine reconnects can go unanswered** ([#1686](https://github.com/nledford/Ladderback/issues/1686)): the machine runs it, but the hub says it didn't answer.
