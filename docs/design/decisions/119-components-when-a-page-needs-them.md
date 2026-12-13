# Decision 119: Build each new shared component just before the first page that needs it

**A shared component that no page uses yet is built in the milestone of the first page that needs it, in its own pull request just before that page, rather than all in M3b ahead of every page; the hub starts now, beside the AI agents milestone and what remains of M3b** (recorded 2026-11-18, §14; decided by the maintainer).

**Amended 2026-11-22 (the maintainer):** the order of the work changed. The milestone "MVP: Ready for real-world testing", what real-world testers need, comes before every track; then M4, M5 and M8 to M10, before `1.0.0`. Notification channels and Japanese (M6, M7) move after `1.0.0`, with the menu bar and tray icon (M11). The rule for components stands, and so does the table below as a forecast: a component goes with its page into whichever milestone now holds that page (§14).

**Amended 2026-11-29 (the maintainer):** `0.8.0` is one release for three milestones: it waits until M5 (#974), M8 and M9 are all done, rather than M5 being released alone as it finishes. Milestones after them go back to one release each, in the order they finish (operations.md §12.1).

**Amended 2026-12-01 (the maintainer):** `0.8.0` takes M5 (#974) alone, released once it is done; `0.9.0` takes M8 and M9 together, once both are done. The amendment of 2026-11-29 is replaced. Milestones after them still take one release each, in the order they finish (operations.md §12.1).

**Amended 2026-12-01, later (the maintainer):** `0.9.0` takes M8 and M9, now "Hub, pairing and recovery" (#1665, #1664, #1466, #1467, #1468, #1471), and no longer M9's control half; this replaces the previous amendment's `0.9.0` sentence. Real-world testing goes better with short releases, and the hub's managed maintenance (#572), restore from the hub (#575) and owner choice (#1445) each need their own threat model first. Releases before `1.0.0` needn't match milestone numbers, and there are as many as needed: `0.10.0` takes M12, "Hub, managed maintenance and restore", and M13, "Safety and upgrades"; `0.11.0` takes M14, "Set and forget"; then M10, renamed "Polish and docs" on 2026-12-01, in one release or several; `1.0.0` follows M10.

**Amended 2026-12-06 (the maintainer):** this replaces the previous amendment's order after `0.9.0`, so that each release has one theme and `1.0.0` has a visible end. `0.10.0` takes M13, "Safety and upgrades", with moving machines between hubs (#2045) and the spike on a maintainer record in the repository (#2047): the safety work comes before the hub reaches further, and the spike's answer shapes M12. `0.11.0` takes M12, "Hub, managed maintenance and restore", two parts with a threat model each, with hub mode in Settings (#1664). `0.12.0` takes M14, "Set and forget".

M10 is split three ways, and M11 moves before `1.0.0` at users' request. `0.13.0` takes M15, "API and CI stability", the `1.0.0` gates (#2048, #1868, #1744, #1747), so the API settles before the tray reads it and the docs describe it; `0.14.0` takes M11, "Menu bar and tray icon", with desktop notifications (#1359) and without the hub's tray (#1361) or pausing (#1357), which wait for 1.4.0; `0.15.0` takes M16, "Documentation", the docs site and its generated references; `0.16.0` takes M10, now "Polish". `1.0.0` follows M10. M10's low-priority issues that are neither an accessibility gap nor a visible bug move to "Version 1.1.0".

**Amended 2026-12-11 (the maintainer):** a new milestone, M17 "Repository integrity", comes first after `0.9.0`, as `0.10.0`; each later release moves down one (M13 `0.11.0`, M12 `0.12.0`, M14 `0.13.0`, M15 `0.14.0`, M11 `0.15.0`, M16 `0.16.0`, M10 `0.17.0`). It takes #2165, #2167, #2168, #2172 and #2173 from M13, and the maintainer-record spike (#2047). The reason is the shared repository damaged on 2026-12-11 (#2168): a prune stopped partway hid live data from every read, and nothing in Ladderback showed it. M14's automatic forget and M12's hub-managed maintenance make prune run more often, so finding, refusing and repairing a damaged repository comes before both. #2172's decision amends I5 and the v1 command scope for its guarded repair.

The same day, milestones were made one theme each: M13's hub membership work (#2045, #2104, #2129, #1770, #1847, #1475) moved to M12, now "Hub: membership, managed maintenance and restore"; M15 kept the API ("API stability") and a new M18, "CI and code health", took its CI, mutation-testing and refactoring issues, both still in `0.14.0`; and each milestone's GitHub title names its release.

**Amended 2026-12-13 by [decision 224](224-releases-follow-a-weekly-cadence.md) (the maintainer):** releases go out every Tuesday from `main`, and the commits decide each version. No milestone is tied to a release any more: the release each one takes in the amendments above, `1.0.0` following M10, and the GitHub titles naming a release are replaced; each milestone's title names its theme, in release order. `1.0.0` ships when the 1.0 must-haves are done, and M18 is an ongoing track with no place in the order. The order of the milestones, and the rule for components, stand.

## The rule

- **M3b keeps the moves.** It finishes the components the pages already use, moves the pages onto them (#929, #930, #886, #840, #942, #989), the narrow or full-width page (#933), Settings as tabs (#935), the gallery and docs split (#975, #977) and the move to Tailwind (#931). Then it is released, as `0.5.0` (operations.md §12.1).
- **A new component waits for its page.** The eleven components no page used on 2026-11-18 move to the milestone of the first page planned to need them (the table below). Each issue's milestone says where it went.
- **The component comes first, to the same bar.** When a page needs a component that doesn't exist, the component gets its own pull request first, to the full checklist of development.md §13.7.5 (gallery entry, axe-core and ARIA snapshot rows, keyboard-only contract scenarios, a contract in §4.5), and the page's pull request stacks on it or follows it. A page never builds a widget of its own (AGENTS.md, Conventions); that rule doesn't change.
- **Three tracks at once.** The hub (M8, then M9), AI agents (M4) and the rest of M3b run in parallel, one agent editing code on each. Scheduled maintenance, notification channels and Japanese (M5 to M7) follow when a track frees up. Releases still follow whichever milestone finishes, in the order it finishes (operations.md §12.1; replaced by decision 224's weekly releases).

| Component | First page planned to need it | Milestone |
|---|---|---|
| Toggle switch (#841), select (#842) | the AI agents tab in Settings, its limits and their defaults (#962) | M4 |
| Indicator (#791), responsive navigation bar (#796), pagination (#795), search field (#843) | the hub's dashboard of every paired machine (#569) and the offline alert (#570) | M8 |
| Popover (#784), dropdown menu (#786), button group (#783) | run and cancel from the hub (#576), restore from the hub (#575) | M9 |
| Date and time picker (#797), file input (#844) | the charts' time range (#579); no page planned for a file input yet | M10 |

The table is a forecast: when a page is designed and needs a different component, that component moves to the page's milestone in the same way.

## Why

- **The hub is the product's key feature** (the maintainer), and most of its first milestone, pairing and the sync protocol, has no UI at all. Holding it behind eleven components no page uses would delay it by weeks for nothing.
- **A component is better designed beside its page.** Built ahead, a component's states and its contract are guesses; built for a page, they answer that page's real data and keyboard journey, and the next page reuses them.
- **The reason M3b was added still holds.** M3b was put before the hub so its pages are built on finished components (2026-11-17). Each hub page still is: on the components it needs, finished to the same bar before it, rather than on all of them.

## Cost

- **A page's pull request can wait on its component's.** The pair is at most two pull requests stacked (development.md §13.8), or the component lands first on its own.
- **Schedule pressure on a component.** One built just before its page is built under pressure. The checklist of §13.7.5 and the adversarial review are the protection, and neither bends for it.
- **M5 to M7 move later.** The hub jumps ahead of scheduled maintenance, notification channels and Japanese, which wait for a free track.
