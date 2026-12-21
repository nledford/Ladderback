# Decision 258: What is the first-launch guide, and what does each of its routes leave saved?

**A first launch is a machine whose configuration has neither a repository nor a plan, derived from the configuration and never stored. On such a machine the start page shows the first-launch guide, whose routes are Set and forget, I already use rustic and, later, Back up through my hub. Each route ends with ordinary configuration saved through the same use cases and routes as the Repositories and Plans pages, under `ConfigWrites`; the guide keeps no draft, progress record or second write path, and never shows for a configuration with a plan. With sign-in on it is behind sign-in; with sign-in off on loopback it shows the start page's sign-in-off notice** (recorded 2026-12-21, §3.1, §4.4, §10.1; #1394, part of #1393).

## Why

A new machine's start page tells the person to connect a repository and then add a plan, leaving them to find the Repositories and Plans pages, a cron expression, retention and maintenance before any backup exists. The first-launch guide takes a casual person from an installed machine to a first backup with the Recommended plan ([decision 254](254-the-recommended-plan-and-its-automatic-forget.md)) and ordinary settings the pages show, while a route chooser keeps the advanced rustic import and the later hub pairing out of that path. #1393 sets the routes and rules; #1395 owns the casual values.

The term **first-launch guide** is added to §3.1 before any code or copy uses it.

## Decided

1. **First launch is derived, never stored.** A machine is at first launch when its configuration has neither a repository nor a plan (`repositories` and `plans` empty). The state is read from the configuration on every load; there is no flag in SQLite, `config.toml`, a cookie, browser storage or a server session. The guide lives at `/setup`. On a daemon that isn't a hub, `/` sends the page to `/setup` at first launch, where the route chooser is shown. A configuration that already has a plan never shows the guide, and `/setup` sends the page to `/`. A hub's `/` remains its dashboard ([decision 173](173-a-hubs-start-page-is-its-dashboard.md)) and `/setup` leads to it; the machine-or-hub choice is #1407's later work.

2. **Showing, closing and coming back.** The configuration is the guide's only progress at `/setup`. A step that saves a repository moves the guide past that step; a step that saves a plan ends the route at `/` with the plan. The guide re-reads the configuration when it opens and before each step, so a reload, a second tab at `/setup` or a daemon restart partway through resumes at the first unsaved step, with every saved step standing and unsaved form input lost.

   Leaving the guide saves nothing further: the configuration left is valid. With a repository and no plan, `/` is the ordinary start page and `/setup` remains openable at the plan step. Returning to `/` shows the guide again only while first launch still holds; there is no stored dismissal or seen flag.

3. **The routes.** The chooser offers:
   - **Set and forget** (#1405). It ends with a repository saved, a plan that equals the Recommended values, and the first backup started; recovery details follow (#1403), then `/` shows the plan and its next run. Decision 254 sets the hourly schedule, keep counts and automatic forget, and #1395 sets the home-folder source, per-OS exclusions and maintenance; the guide uses those named domain values and writes no copy of them.
   - **I already use rustic** (#1399). It ends with rustic profiles imported as ordinary repositories and plans, through the same preview, command confirmation and save as `ladderback import-profile`; until the web import is built (#1399), the route names the CLI and the plan format and saves nothing. An imported profile never turns automatic forget on (decision 254, point 3).
   - **Back up through my hub** (#1406), later. It ends with this machine paired to its hub by the existing pairing flow ([decision 121](121-pairing-a-machine-with-its-hub.md)), pending the hub's approval, then points to the hub's plans or to Set and forget for a plan here. It appears only when #1406 is built, after the hub gate opens (#1366).

4. **No second write path.** Every save is the Repositories or Plans use case the page uses ([decision 28](28-repositories-page-and-its-routes.md), [decision 96](96-plans-edited-in-the-ui.md)), under the same `ConfigWrites` lock: no guide-only API route, no second configuration writer and no hidden configuration mode. A step saves only on its own action, and a refusal leaves the configuration as it was. A saved configuration compares byte for byte with the one the Repositories and Plans pages write for the same choices. No secret reaches the URL or a log (I4); the recovery-details step follows #1403's secret rule.

5. **Defaults point to their owners.** The casual values are decision 254's and #1395's, named in `domain`, not literals in the guide: a created repository gets decision 184's check and prune, and the plan gets the Recommended schedule, retention and automatic forget. #1395 records the values and their tests; the guide shows them in plain words and lets the person change them through the same form.

6. **Who may run it.** With sign-in on, the guide is behind sign-in like any page, and its saves take the same session-only routes as the pages. With sign-in off on loopback, it shows the same sign-in-off notice as the start page; with sign-in off on the network, every page's notice applies. It adds no route, permission or unauthenticated exception, and no API token gains access to configuration.

## Consequences and known limits

- **Emptying the configuration shows the guide again.** Removing every repository and plan returns to first launch, since no "seen" flag is kept.
- **A half-finished guide is not resumed from `/`.** After a step saves a repository but no plan, `/` is no longer first launch and shows the ordinary start page; reopening `/setup` resumes at the plan step while no plan exists. A plan saved ends the route at `/`.
- **The casual values wait for #1395 and decision 254.** Until those are built, the guide cannot set them; the decision fixes the pointer, not a second copy.
- **The hub route waits.** With no hub route until #1406, a person pairing this machine uses Settings, as today.
