# Decision 198: A machine needs attention when it isn't covered

**A machine needs attention when it isn't covered: a plan's last run failed, a plan that counts has no good backup past its grace, or one is overdue (§3.1). One rule in `domain` decides it with the caller's clock, and the hub and the machine run it, so the wire carries the verdict. Being offline alone is never a reason. A machine's last good backup is the oldest of its counted plans' last good backups. This amends [decision 175](175-a-card-per-machine-on-the-hubs-dashboard.md), points 1, 3 and 4 and its known limits** (decided by the maintainer 2026-12-01, #1880; built by #1881).

**Amended by [decision 231](231-repository-damage-is-its-own-answer-beside-coverage.md)** (2026-12-15, #2232): a machine needs attention, too, while one of its repositories does for what it holds, such as an incomplete index. That is its own answer beside coverage, never one of point 5's reasons, so neither hides the other.

**Amended by [decision 243](243-a-plan-is-overdue-once-it-missed-a-run.md)** (2026-12-18, #1456): a plan is overdue once it missed a run and no backup made up for it within an hour, no longer a whole run of its schedule behind (point 2), counted from when its last success ended rather than started (an interval plan's moments from when it was queued, as its scheduler counts them), or from when it was first scheduled if that is later; a scheduled plan never backed up gets its first run and that hour as its grace (point 3). A daily plan is flagged a day and an hour after its last good backup, not two days.

**Amended by [decision 135](135-keyring-unlock-wait.md)** (2026-12-21, #1398): a plan's run waiting on a keyring holds it off for one bound only (point 3); once a scheduled, catch-up or owed run was refused as locked, with no success since, the next one's wait holds nothing off.

## Why

Decision 175 flagged a machine for a failed run or a run a few minutes late, so the riskiest machines passed as fine: one whose plan never ran, one with nothing scheduled, one whose last good backup was months old. A machine switched off in the evening was flagged at its next planned run (#1750). And **Last good backup** told the newest of its plans' backups, so a plan that backed up yesterday hid a sibling that never had. The dashboard's question is whether each machine is covered, and attention now answers exactly that.

## Decided

1. **The rule lives in `domain`** (`domain::fleet::coverage`), with every time passed in. The hub's machines use case and the status use case call it with their `Clock`, and `HubMachineDto` and the status answer carry the reason, the machine's last good backup and `review-at`, the next instant the answer can change, at which the page reads again, counted from `read-at`, when the answer was read, so the browser's clock never enters. The browser only shows it, so the hub's own card, the start page (#1681), the health summary (#1282), MCP and later alerts read one answer.
2. **Too old is Overdue, as §3.1 defines it**: a whole run of the schedule behind. A machine sends the instant each plan becomes overdue (`overdue` in its plans snapshot, §7.2), worked out from its schedule by `Schedule::overdue_at`, so the hub needs no schedule and an offline machine still turns overdue on time. #1750's `overdue-after` later replaces it plan by plan.
3. **Grace.** A scheduled plan never backed up is given a whole run of its schedule from when it was first scheduled, which the machine keeps per plan; when that time can't be read, or the scheduler hasn't planned the plan yet, it has no grace and needs attention at once. A machine approved but not yet reporting its plans is given 15 minutes from its approval. A plan whose own run waits or runs is held off until that run ends, so a long first backup isn't flagged while it runs, but only while its machine is online: a machine that went away mid-run may never report the run's end, and its age must still catch it.
4. **The plans that count** are those with a schedule, or every plan when none has one. With nothing scheduled, each plan is held to 7 days from its last good backup, and one never backed up has no grace. A failed last run is attention for any plan, counted or not.
5. **The reasons, the first that holds:** the machine hasn't reported its plans 15 minutes after its approval; it reported no plans; a plan's last run failed; a counted plan has no good backup and is past its grace (the first in its order); a counted plan is overdue (the one with the oldest last good backup); a repository it maintains had its scheduled checks or prunes skipped three times in a row ([decision 184](184-maintenance-runs-on-its-own-schedule.md), point 6). Decision 175's "offline past a planned run" and "due while nothing runs" go; **Next run** still says "Was due …".
6. **A machine before this decision** sends no `overdue` instant. Its plans with a next run count as scheduled, and keep decision 175's rule: a plan more than 5 minutes past its next run, while the machine is offline or nothing of its runs.
7. **Last good backup** on a card is the oldest of the counted plans' last good backups, "None yet" while any counted plan has none, with the plan named when more than one counts. A later success that backed nothing up still doesn't count (decision 175, point 3). The machine's page keeps every plan's.
8. **The never-run badge stays** "Not run yet" in the Empty tone: the badge tells runs, the mark tells cover, and raising both would say one thing twice.
9. **The sentence** follows #1455's pattern at every count: "All 3 machines are backed up." or "1 of 3 machines needs attention:", then a link to each such machine; the card alone says why. #1882 owns the final words. Attention is never dismissed or collapsed: it stays true until the machine backs up.

## Considered and rejected

- **The browser runs the rule.** `web` would depend on `domain`, bringing its crates into the wasm bundle for one function, and the status summary, MCP and alerts would run it again on the server, on another clock.
- **A fixed age for every plan**, such as 2 days, or 3 intervals: too late for an hourly plan, too early for a weekly one, and a second meaning of overdue; a cron has no single interval.
- **No grace for a new plan**, overdue the minute it is saved; or grace until its first run is past, which a plan whose runs are all skipped (asleep, on battery) would keep forever.
- **Offline more than 7 days as a reason.** It duplicates the age rule, which already catches a machine gone missing.
- **The newest last good backup beside the new reasons**: "yesterday" beside "photos has no backup yet" reads as an all-clear.

## Known limits

- Decision 175's known limit on the viewer's clock goes once the hub decides: the answer is the hub's, on the hub's clock, and the page reads it again `review-at` minus `read-at` after it read it.
- A machine that never reported its plans no longer shows only "None yet" and "Not run yet": 15 minutes after its approval it needs attention for it.
- Telling `overdue` costs each plan up to 23 bytes, so one 4096-byte frame holds 14 of the longest plans instead of 16 (§7.2), the rest counted in `left_out`; 16 still fit with 40-character IDs.
- The hub decides from the plans a machine's report carries. A machine with more plans than its frame holds (14 to 16, the rest counted in `left_out`) can look covered on the hub while a plan left out needs attention; the machine's own status still tells it.
- A machine whose plans have nothing to count from can look uncovered until its scheduler plans them at start: failing closed, a scheduled plan never backed up with no known first-scheduled time needs attention at once.
- A plan scheduled before migration 0013 counts its grace from the migration, as no earlier time is known.
- A machine before this decision keeps decision 175's reasons and its 5 minutes, judged on the hub's clock against its planned time, until it is upgraded.
