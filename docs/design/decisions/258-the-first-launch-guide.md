# Decision 258: What is the first-launch guide, and what does each of its routes leave saved?

**A first launch is a machine that isn't a hub and whose configuration, read successfully, has neither a repository nor a plan; it is derived and never stored. At first launch `/` sends the page to `/setup`, the first-launch guide, whose routes are Set and forget, I already use rustic and, later, Back up through my hub. Each route leaves ordinary configuration saved through the use cases and routes of the pages that own it, under `ConfigWrites`; the guide keeps no draft, progress record or second write path. Once a plan exists, `/setup` stays open only for the recovery-details step of its route's repository. It is behind sign-in when sign-in is on, and shows every start-page notice** (recorded 2026-12-21, §3.1, §4.4, §10.1; #1394, part of #1393).

**Not built.** It comes with #1393's issues, in M14; nothing of it is built. Until then a new machine's start page says to connect a repository and then add a plan (#1373).

## Why

A new machine's start page tells the person to connect a repository and then add a plan, leaving them to find the Repositories and Plans pages, a cron expression, retention and maintenance before any backup exists. The first-launch guide takes a casual person from an installed machine to a first backup with the Recommended plan ([decision 254](254-the-recommended-plan-and-its-automatic-forget.md)) and ordinary settings the pages show, while a route chooser keeps the advanced rustic import and the later hub pairing out of that path. #1393 sets the routes and rules; #1395 owns the casual values.

The term **first-launch guide** is added to §3.1 before any code or copy uses it.

## Decided

1. **First launch is derived, never stored.** A machine is at first launch only when the configuration read succeeds and shows `repositories` and `plans` both empty, and the hub read answers "not a hub". A failed or timed-out read of either, or a configuration the daemon can't use, isn't first launch: the page stays on `/` with its error. The state is read on every load; there is no flag in SQLite, `config.toml`, a cookie, browser storage or a server session. At first launch `/` sends the page to `/setup`, where the route chooser is shown. A hub's `/` remains its dashboard ([decision 173](173-a-hubs-start-page-is-its-dashboard.md)) and `/setup` leads to it; the machine-or-hub choice is #1407's later work.

2. **Showing, closing and coming back.** The configuration is the guide's only progress. A step that saves a repository moves the guide past that step. Saving the plan doesn't end the route: while the route's repository has no recovery-details acknowledgment (#1403), `/setup` stays open at the recovery-details step, and the repository's page offers the same step. Otherwise a configuration with a plan sends `/setup` to `/`. The guide re-reads the configuration when it opens and before each step, so a reload, a second tab or a daemon restart resumes at the first unfinished step, with every saved step standing and unsaved form input lost.

   A step's save is refused, or the tab moves on to the next unfinished step, when its precondition ("no repository yet", "no plan yet") no longer holds at save time, so two tabs at the same step can't save two repositories or two plans. Leaving the guide saves nothing further: the configuration left is valid. Returning to `/` shows the guide again only while first launch holds; there is no stored dismissal or seen flag.

3. **The start page between steps.** While there is a repository and no plan, the start page says the repository is ready and links to `/setup` to add its plan, in place of #1373's "connect a repository first". It isn't built either; the copy comes with #1394's catalog messages.

4. **The routes.** The chooser offers:
   - **Set and forget** (#1405). It ends with a repository saved, a plan saved with the Recommended values or the person's changes to them (point 7), the first backup started, and the recovery-details step (#1403); `/` then shows the plan and its next run. Decision 254 sets the hourly schedule, keep counts and automatic forget, and #1395 sets the home-folder source, per-OS exclusions and maintenance; the guide uses those named domain values and writes no copy of them.
   - **I already use rustic** (#1399). It ends with rustic profiles imported as ordinary repositories and plans. The web import's trust rule and route are #1399's; until #1399 is built, the route names `ladderback import-profile` and the plan format and saves nothing. An imported profile never turns automatic forget on (decision 254, point 3).
   - **Back up through my hub** (#1406), later. It ends with this machine paired to its hub by the existing pairing flow ([decision 121](121-pairing-a-machine-with-its-hub.md)), pending the hub's approval, then points to the hub's plans or to Set and forget for a plan here; it starts no backup. It appears only when #1406 is built, after the hub gate opens (#1366).

5. **The repository in Set and forget.** The route creates a new repository. If the chosen location already holds one, the guide refuses it, saying it already holds backups, and links to the Repositories page, where the maintenance rule and I1's warning apply. Of the password sources [decision 28](28-repositories-page-and-its-routes.md) as amended by [decision 110](110-repository-keyring.md) offers, the route preselects the system keyring where it is reachable, else the configuration file, with a line saying why; the person may choose another. The Repositories page keeps the configuration file preselected.

6. **No second write path.** Every save is the use case and route of the page that owns it: repositories and plans those of the Repositories and Plans pages ([decision 96](96-plans-edited-in-the-ui.md)), sign-in (#1400) and operating-system permissions (#1401) those of their own pages, such as Settings, all under the same `ConfigWrites` lock where they write the configuration. There is no guide-only API route, second configuration writer or hidden configuration mode. A step saves only on its own action, and a refusal leaves the configuration as it was. A saved configuration compares byte for byte with the one the pages write for the same choices. No secret reaches the URL, a log or the page, except as I4's exceptions allow; the recovery-details step follows #1403's secret rule.

7. **Defaults point to their owners.** The casual values are decision 254's and #1395's, named in `domain`, not literals in the guide: a created repository gets decision 184's check and prune, and the plan gets the Recommended schedule, retention and automatic forget. #1395 records the values and their tests; the guide shows them in plain words and lets the person change them through the same form.

8. **Who may run it.** With sign-in on, the guide is behind sign-in like any page, and its saves take the same session-only routes as the pages. `/setup` shows every start-page notice, through the same component and in the same order as the start page: sign-in off, Full Disk Access steps, a copied data folder, untold failures, and a machine its hub refused or removed. So the Full Disk Access banner's link to the start page still shows its steps. The guide's own steps add no route, permission or unauthenticated exception, and no API token gains access to configuration; the rustic route's web import is #1399's to decide.

## Consequences and known limits

- **Emptying the configuration shows the guide again.** Removing every repository and plan returns to first launch, since no "seen" flag is kept.
- **A half-finished guide is reached from the start page.** After a step saves a repository but no plan, `/` shows the ordinary start page with its link to `/setup` (point 3), which resumes at the plan step.
- **Recovery details outlive the route.** A plan saved doesn't end Set and forget: `/setup` stays open at the recovery-details step until the repository's recovery details are acknowledged, and the repository's page offers the same step (#1403).
- **The casual values wait for #1395 and decision 254.** Until those are built, the guide cannot set them; the decision fixes the pointer, not a second copy.
- **The hub route waits.** With no hub route until #1406, a person pairing this machine uses Settings, as today.
