# The hub's dashboard

The hub's **Dashboard** is its start page: **Ladderback** at the top of every page leads there, and so does the link **See the machines on the dashboard** on its **Machines** tab. Notices, such as sign-in being off, come first. Then a sentence says how many machines there are and links each one that needs attention, and a card shows each machine: the hub's own first, marked **This hub**, then each approved machine in the order you approved them. [The hub](hub.md) says how to set one up and pair machines with it.

![The hub's Dashboard with three machines, none of which needs attention: demo-hub, marked This hub, then demo-server and demo-laptop. Each card's title links to the machine's page, says the machine is online now and its latest run succeeded, and shows its last good backup, its next run, its 2 plans and its version. The hub's own card ends with a menu to back it up.](hub-dashboard.png)

## A machine's card

A card is headed by the machine's hostname, which leads to the machine's page, and shows:

- How its latest run came out, or **Running**, first.
- **Needs attention** and why, next, when the machine is offline more than 5 minutes past a planned run, a plan's last run failed, or a planned run is more than 5 minutes past and hasn't run.
- **Online now**, or **Last connected** and when.
- The progress of the operation it runs, while it runs one.
- **Last good backup**: when its last successful backup ended, or **None yet** before any plan has backed up. While a plan waits to run or runs again, the card goes on showing the last backup that succeeded, once the machine runs 0.7.0 or later.
- **Last run** and when, too, when the latest run failed or was canceled, so a failure never hides when the machine last backed up.
- **Next run**, or **Was due** and when, once that run is past and hasn't happened.
- How many **Plans** it has, those it left out of its report included, and how many of them run on a schedule when not all do: **2, 1 scheduled** or **2, none scheduled**.
- **Version**: the version of Ladderback the machine runs, as it last told the hub, or **Not reported yet** until it connects after the hub is upgraded. A version older than the hub's has **Older than the hub.** after it, and a newer one **Newer than the hub.**: then the hub is the one to upgrade. The hub's own card shows the hub's version.

Each time reads as how long ago or how soon it is, in whole minutes, hours or days, such as **2 days ago** or **in 40 minutes**, and moves on as time passes; **Pause live updates** holds it still too.

The cards sit side by side as the window allows, down to one column on a narrow screen.

## Online and offline

A running machine holds one connection to its hub and sends something on it at least every 30 seconds. The hub closes a connection that sent nothing for 90 seconds, so a machine that sleeps, shuts down or loses the network shows when it last connected within 90 seconds. After the hub restarts, each machine shows when it last connected until it connects again.

A machine whose scheduler stops, so it would start no backup, lets go of its connection once its scheduler hasn't run for 5 and a half minutes, and shows offline, so the hub's `machine.offline` alert covers it too. It connects again as soon as its scheduler runs again. A machine that has just started connects once its scheduler has run, which can take minutes when it starts with backups left from before or waits for its keyring.

## Backing up from the hub's own card

**Back up** and the hub's name, on the hub's own card, starts a backup of the plan you choose. When the hub doesn't answer within 15 seconds, the card says **The backup didn't start because the hub couldn't be reached.**, and the button can be pressed again. A paired machine's card has no such button yet ([The hub's commands](hub-commands.md#known-limits)).

## A machine's page

The machine's name, the card's heading, leads to the machine's page, which shows:

- **Plans of** the machine, as it last reported them: how and when each last ran, and when it runs next.
- **Latest operations of** the machine, newest first: when each started and ended, its result, and a failure's error code. A machine keeps its reports while it can't reach the hub and sends them in order once it can. When the hub let go of a machine's oldest reports to stay within its limit, the page says so.
- The progress of the operation the machine runs.

The hub's own page shows its own plans and operations, which its **Plans** and **Operations** pages show too, as on any machine.

A machine reports at most 16 plans, the first in its `config.toml`'s order, and only as many as fit in one message to its hub. The page says how many more plans the machine has, which it doesn't show.

## Times and live updates

Times read in your browser's time zone, with the machine's own beside them when the two differ. **Pause live updates** holds the Dashboard, or a machine's page, still until you press it again. A bookmark of the hub's `/dashboard` from 0.6.0-rc.1 leads to the start page.

## When the hub doesn't answer

When the hub doesn't answer the page, the Dashboard says **The hub didn't answer, so its machines can't be shown. The page asks again in a few seconds.** When it answers but doesn't say which machine it is itself, the Dashboard shows the paired machines without the hub's own card, and says **The hub didn't say which machine it is, so this hub's own machine can't be shown. The page asks again in a few seconds.** The card comes back once the hub answers. A screen reader hears each sentence once when it appears.

## Known limits

- **A machine still on 0.6.0 says Last good backup: None yet while its plan runs again, or after its latest run failed** ([#1693](https://github.com/nledford/Ladderback/issues/1693)): 0.6.0 doesn't tell its hub when a plan last backed up, so the hub knows only the plan's latest run. Upgrade the machine to 0.7.0 and its card keeps its last good backup.
