# The hub's dashboard

The hub's **Dashboard** is its start page: **Ladderback** at the top of every page leads there, and so does the link **See the machines on the dashboard** on its **Machines** tab. Notices, such as sign-in being off, come first. Then a sentence says how many machines there are and links each one that needs attention, and a card shows each machine: the hub's own first, marked **This hub**, then each approved machine in the order you approved them. [The hub](hub.md) says how to set one up and pair machines with it.

![The hub's Dashboard, under a warning that sign-in is off, with three machines, none of which needs attention: demo-hub, marked This hub, then demo-server and demo-laptop. Each card's title links to the machine's page. Each card says the machine's latest run succeeded and it is online now, and shows how long ago its last good backup was, for its plan demo-home, how soon its next run is, its 2 plans and its version, 0.9.0. The hub's own card ends with a menu to back it up.](hub-dashboard.png)

## A machine's card

A card is headed by the machine's hostname, which leads to the machine's page, and shows:

- How its latest run came out, or **Running**, first.
- **Needs attention** and why, next, as the hub decides it. See [When a machine needs attention](#when-a-machine-needs-attention).
- **Online now**, or **Last connected** and when.
- The progress of the operation it runs, while it runs one.
- **Last good backup**: the oldest of its plans' last good backups, so one plan that backs up never hides another that doesn't. When more than one plan counts, the plan is named, as in **3 days ago for photos**. **None yet** means a plan that counts hasn't backed up.
- **Last run** and when, too, when the latest run failed or was canceled, so a failure never hides when the machine last backed up.
- **Next run**, or **Was due** and when, once that run is past and hasn't happened.
- How many **Plans** it has, those it left out of its report included, and how many of them run on a schedule when not all do: **2, 1 scheduled** or **2, none scheduled**.
- **Version**: the version of Ladderback the machine runs, as it last told the hub, or **Not reported yet** until it connects after the hub is upgraded. A version older than the hub's has **Older than the hub.** after it, and a newer one **Newer than the hub.**: then the hub is the one to upgrade. The hub's own card shows the hub's version.

Each time reads as how long ago or how soon it is, in whole minutes, hours or days, such as **2 days ago** or **in 40 minutes**, and moves on as time passes; **Pause live updates** holds it still too.

The cards sit side by side as the window allows, down to one column on a narrow screen.

## When a machine needs attention

The hub decides whether each machine is covered, and the card and the sentence above the cards say why one isn't:

- It hasn't reported its plans 15 minutes after you approved it, or it has no plans.
- A plan's last run failed.
- A plan that runs on a schedule has no backup yet, an hour after its first planned run.
- A plan is overdue: it missed a planned run, and no backup made up for it within an hour. Changing when a plan runs starts this count again if the plan was on time, and leaves an overdue plan overdue until a backup succeeds, unless its new schedule hasn't missed a run yet, as one that runs less often may not have.
- When none of the machine's plans runs on a schedule, a plan has no backup yet, or its last good backup is more than a week old.
- A repository's scheduled checks or prunes didn't run three times or more in a row, each skipped or, for a prune, refused, at least one skipped.

A machine needs attention, too, while one of its repositories does for what it holds: its index doesn't list data a snapshot uses, which a backup, a check, a restore, a download or a prune met. The card says it in its own mark, beside any reason above, and the sentence above the cards links to the machine once for each; nothing dismisses it, and only a check that starts after the damage was met and finds the index whole ends it. On a machine that doesn't maintain the repository, it says so: for now, only a check on that machine ends it, once its maintenance of the repository is `local`. See [When a check finds damage](check-finds-damage.md).

It needs attention, too, once a scheduled prune of a repository it maintains found restic writing there and was refused. Nothing dismisses this either: a later scheduled prune ends it, once restic has made no snapshot for 7 days and holds no lock on the repository. On a storage where Ladderback can't see restic's locks, such as a REST server or one reached through rclone, no prune can end it, since nothing tells whether restic has stopped. It ends there only once the machine no longer prunes the repository on a schedule: when you remove the repository's `[repositories.<alias>.prune]` table from `config.toml`, or stop maintaining it from that machine.

A paired machine's report to the hub names at most four of these reasons. When there are more, the card's last mark says how many, such as **1 more reason in its repositories isn't named here**. When the hub can name none, as when the machine runs a newer Ladderback that knows reasons the hub doesn't, the card says how many there are. To see them all, open the **Snapshots** page in Ladderback on that machine. When two machines report the same damage to one repository, both cards say it, and the sentence above the cards names it once, on the machine whose check ends it. The other machine's link says how many reasons its card gives, or how many aren't named.

When only plans with a schedule count, a plan without one never makes the machine need attention for its age; its last run failing still does. The page reads the machines again when a verdict can next change, and at least once a day, so a plan falling overdue shows without a reload. A reason the page can't name means the page is older than the hub, as one left open across an update is: it reads as needing attention and asks you to reload the page. A machine the hub gave no verdict on needs attention too. So does the hub's own machine while the hub doesn't answer for it.

## Online and offline

A machine stays connected to the hub the whole time Ladderback runs on it, which is how its card can say **Online now**, or else when it last connected. It holds one connection to its hub and sends something on it at least every 30 seconds. The hub closes a connection that sent nothing for 90 seconds, so a machine that sleeps, shuts down or loses the network shows when it last connected within 90 seconds. After the hub restarts, each machine shows when it last connected until it connects again.

A machine whose scheduler stops, so it would start no backup, lets go of its connection once its scheduler hasn't run for 5 and a half minutes, and shows offline, so the hub's `machine.offline` alert covers it too. It connects again as soon as its scheduler runs again. A machine that has just started connects once its scheduler has run, which can take minutes when it starts with backups left from before or waits for its keyring.

## Backing up from the hub's own card

**Back up** and the hub's name, on the hub's own card, starts a backup of the plan you choose. While the hub is asked, a line beside the button says **Starting backup of** the plan, and the button takes no press. Once the hub answers, the line says the plan's backup **started**. When the hub doesn't confirm the start within 15 seconds, a warning in the card says so instead: the backup may still start, so if the card doesn't show it running soon, start it again. When the hub refuses the start, the card says the plan's backup didn't start, then the hub's reason. The line, the warning and the refusal each stay until the card shows a run of that plan since your press, or until you start another backup. A paired machine's card has no such button yet ([The hub's commands](hub-commands.md#known-limits)).

## A machine's page

The machine's name, the card's heading, leads to the machine's page, which shows:

- **Plans of** the machine, as it last reported them: how and when each last ran, and when it runs next.
- **Latest operations of** the machine, newest first: when each started and ended, its result, and a failure's error code. A machine keeps its reports while it can't reach the hub and sends them in order once it can. When the hub let go of a machine's oldest reports to stay within its limit, the page says so.
- The progress of the operation the machine runs.

The hub's own page shows its own plans and operations, which its **Plans** and **Operations** pages show too, as on any machine.

A machine reports at most 16 plans, the first in its `config.toml`'s order, and only as many as fit in one message to its hub. The page says how many more plans the machine has, which it doesn't show.

## Times and live updates

Times read in your browser's time zone, with the machine's own beside them when the two differ. **Pause live updates** holds the Dashboard, or a machine's page, still until you press it again. A bookmark of the hub's `/dashboard` from 0.6.0-rc.1 leads to the start page.

A screen reader hears what changes while the Dashboard is open, once: a machine that comes to need attention, and why, though damage two machines report to one repository is said once; a backup that fails, said first and interrupting, or succeeds; and a machine going offline or coming online. What changes within a few seconds is said together, about 5 seconds after the changes stop and at most 15 seconds after the first, such as **2 machines changed. The backup of documents on demo-desktop failed. demo-laptop went offline.**, naming at most three changes and counting the rest. A machine that goes offline and comes back within those seconds isn't mentioned.

Nothing is said as the page opens. While live updates are paused, nothing is said; when you press the button again, you hear what changed meanwhile. A machine's page says the same of its own machine. A backup's end is heard once the machine next reports its plans, within about a minute.

## When the hub doesn't answer

When the hub doesn't answer the page, the Dashboard says **The hub didn't answer, so its machines can't be shown. The page asks again in a few seconds.** When it answers but doesn't say which machine it is itself, the Dashboard shows the paired machines without the hub's own card, and says **The hub didn't say which machine it is, so this hub's own machine can't be shown. The page asks again in a few seconds.** The card comes back once the hub answers. A screen reader hears each sentence once when it appears.

## Known limits

- **The hub's page for a machine doesn't list what its repositories need attention for.** The links above the cards lead to that page. The machine's card says the reasons the hub can name; to see every one, open the **Snapshots** page in Ladderback on the machine itself.
- **A machine on 0.10 or earlier reports when a plan becomes overdue by the older rule**, a whole run of its schedule behind its last good backup, and the hub reads it as sent. For a plan that runs every hour or less often, that is later than [the rule above](#when-a-machine-needs-attention): the hub flags a daily plan of that machine about a day later. Upgrade the machine.
- **A machine on 0.8.0 or earlier needs attention for a plan's schedule only when a run is more than 5 minutes past while it is offline or nothing runs**: it doesn't tell its hub when a plan becomes overdue, so the hub keeps the older rule for it. A machine still on 0.6.0 also doesn't say when a plan last backed up, so its card may say **None yet** while a plan runs again ([#1693](https://github.com/nledford/Ladderback/issues/1693)). Upgrade the machine.
