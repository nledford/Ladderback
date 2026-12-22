# Decision 243: When is a plan overdue, and how does a plan stand?

**A plan with a schedule is overdue once it missed a run and no backup made up for it within an hour. A plan's state is the first that holds of Failed, Overdue, Backed up with warnings, Never run, No schedule and OK, and its activity, running, waiting or idle, stands beside it. Coverage, the hub, the status summary and the plan state read one overdue rule. This amends [decision 198](198-a-machine-needs-attention-when-it-isnt-covered.md), points 2 and 3** (recorded 2026-12-18, §3.1, §4.6; #1456).

## Why

Decision 198 made a plan overdue a whole run of its schedule behind: a daily plan was flagged only two days after its last good backup, and a weekly one after two weeks. A person reads "overdue" as "it missed its run", and a missed run is what they need to hear about the same day. Decision 183 left staleness to the plan state Overdue, and the overview (#1457), the tray (#1351) and an AI agent each need one answer to "how does this plan stand?" rather than each piecing it together from the last operation and the next run.

The maintainer chose the hour of grace on 2026-12-18, for every plan, new ones included; it replaces #1880's point 3, which had given a new plan a whole run of its schedule.

## The decision

1. **Overdue.** `Schedule::overdue_at(machine_zone, since)` takes the schedule's first moment after `since` ended as the run the plan may miss. Jitter may put that run back, by the jitter cut short of the moment after it, as before. The plan is overdue at that moment, plus that delay, plus `OVERDUE_GRACE`, one hour. A plan without a schedule is never overdue.
2. **Counted from.** `since` (`CountedFrom`) is the plan's last successful backup, from when it was queued to when it ended. The missed run comes after its end: a backup still going at the schedule's next moment stands in for that moment's run, which the overlap policy skips. A cron expression's moments are fixed on the wall clock. An interval's are counted from when the run was queued, the instant the scheduler fired it and counts the next run from: the first of `queued + k × interval` after the end, found by a division. Before a success, and when the plan was first scheduled after it, `since` counts from when the plan was first scheduled: no run was due before the plan had a schedule.
   - **After an edit** (amended 2026-12-22, #2472). An edit that moves the plan's runs, seen while the agent serves, restarts the count at the edit when the plan was on time: no run of the new schedule was due before it. While the plan is overdue, by point 1 under the schedule it had, an edit never moves the instant the count starts from: it stays overdue until a backup succeeds, however often it is edited, as long as the new schedule missed a run since that instant too. A backup of the plan that waits or runs at the edit doesn't make it on time (point 3 only holds the state off). An edit the store refuses is tried again at each pass, and judged at the instant it was read.
3. **Held off while its own backup runs.** A plan whose backup waits or runs isn't overdue meanwhile, as coverage already holds it off (decision 198, point 3): that run is the one making up for the missed one. A backup waiting on a keyring that stayed locked past a scheduled run's bound holds it off no longer, and the run refused at that bound stands as the plan's last run (amended 2026-12-21, #1398; [decision 135](135-keyring-unlock-wait.md)).
4. **What it changes.** An hourly plan's instant is unchanged for a backup that ends within its hour: two hours after the run that succeeded started, or, with `every = "1h"`, after it was queued, which is earlier by its wait in the queue. A backup still going at the next hour puts it back an hour for each moment it outlasted. A daily plan is overdue a day and an hour after a success, not about two days; a weekly one a week and an hour after, not two weeks. A scheduled plan never backed up gets its first run and an hour.
5. **One rule.** Coverage (decision 198), the instant a machine reports to its hub (`overdue`, §7.2), the status summary's `overdue` and the plan state all read it. #1750's per-plan `overdue-after` can later set the grace plan by plan.
6. **Plan state** (§3.1), in `domain::execution::plan_state` (`PlanState`, `BackupEnd`, `ScheduleStanding`), the first that holds: **Failed**, its last backup that ran to an end failed; **Overdue**; **Backed up with warnings**, its last backup that ran to an end succeeded with warnings; **Never run**, no backup has run to an end; **No schedule**, it has none and its last backup succeeded; **OK**, scheduled, on time, last backup succeeded.
7. **Ran to an end.** A backup ran to an end when it succeeded or failed, including a failure before the engine started, such as a repository that couldn't be opened, which the worker meets before it reports the start. A canceled one didn't, nor did one that gave way or was dropped (superseded by a newer run, its plan removed or moved, an owed run dropped), or that a stop of the daemon cut off: the plan's next run, or the run it is owed (decision 183), answers for those. Decided by the failure's reason, not by whether a start time was recorded.
8. **Plan activity** (`PlanActivity`): a backup of the plan running, one waiting its turn, or idle. An overview shows "Running" in the state's place while one runs; the tray shows both, such as "running, and the last run failed".
9. **Where it is read.** Each plan in the status summary (`PlanStanding`) carries its state and activity. The REST answer and the MCP `status` tool get them with #2457; the web overview reads them in #1457.

## Rejected

- **Keeping "a whole run behind".** A daily plan flagged only after two days and a weekly one after two weeks: a missed run went unsaid for a whole interval.
- **A grace relative to the interval**, such as a tenth of it: a cron has no single interval, and a weekly plan would wait most of a day for no reason a person can see.
- **A second overdue rule beside the first**, one for the plan state and one for coverage: the overview and the hub's card would disagree about the same plan.
- **Counting from the success's start alone**, as decision 198 did: with the hour of grace, a backup that ran past the schedule's next moment would leave its plan overdue for a whole period, a weekly one for a week.
- **Counting an interval from the success's end**: its scheduler counts from when the run fired, so a plan that runs every 6 hours would be flagged late by its backup's wait and length, hours for a first backup.
- **Running as a state.** It would hide that the last run failed while a retry runs; activity beside the state keeps both.
- **A "needs review" state** for a plan whose automatic forget waits for its policy to be confirmed (#1395): it comes with #1395, not here.

## Risk that remains

- A laptop asleep past its run shows Overdue from an hour after the run until its catch-up starts, and its machine needs attention on the hub meanwhile.
- A backup someone starts on a plan that runs on an interval moves the count to when it was queued, while the scheduler keeps the run it had planned, so the plan turns overdue that much later.
- After the upgrade, plans that run every hour or less often turn overdue sooner, so the hub flags machines it didn't flag before, with no change on the machine but the version. A machine before this decision reports the old instant, and the hub reads it as sent until the machine is upgraded; the user guide's known limits say so.
- **Plans that run more often than hourly turn overdue later.** The hour of grace is longer than a whole run behind was. For a backup shorter than the interval, counted from when the run that succeeded started:

  | Schedule | Before | After |
  |---|---|---|
  | `*/15 * * * *` | 30 min | 75 min |
  | `every = "10m"` | 20 min | 70 min, from when it was queued |
- **Editing a schedule while the agent is stopped.** The startup pass resumes the run kept in `schedule_state` without resetting `since`, so a weekly plan made daily while stopped counts from its old schedule and can be overdue at once, until a backup succeeds. A crash before the first pass after an edit has the same effect, and so does any stop, an orderly one included, while an edit the store refused still waits to be tried again: it is held in memory (#2472).
- **An edit to a rarer schedule can still clear a standing overdue, until that schedule's next missed run.** The count doesn't move, but the new schedule reads it: a daily plan overdue since Tuesday and made weekly on Wednesday is on time until its weekly run is missed. So can an edit that isn't rarer, when the count starts between two runs: a daily 02:00 plan first scheduled at 01:50, overdue at 03:00 and moved to 23:00 is on time until midnight (#2472).
- **An edit within the hour of grace restarts the count too.** The plan isn't overdue yet, so a run missed at 02:00 and an edit at 02:30 count from 02:30. A tool that moves a plan's runs more often than one run and an hour apart can keep it from ever turning overdue; saving the same schedule again is no edit (#2472).
- **A cron expression is compared as written.** `@daily` and `0 0 * * *` run at the same times, yet changing one into the other counts as an edit. It costs at most one count restarted while the plan is on time; an overdue plan stays so. A zone on an `every` schedule, the machine's own zone named, and a jitter of `0s` are no edits (#2472).
- **Where the plan state and coverage still differ.** With no plan scheduled, coverage holds each plan to 7 days (decision 198), while the plan state of a plan without a schedule is No schedule however old its backup. And coverage reads a plan's newest operation of any kind, as the wire's last run:
  - A failed backup followed by a canceled one is Failed in the plan state but not in coverage.
  - The reverse: a newest backup that didn't run to an end (point 7: `daemon-shut-down`, `daemon-stopped`, `owed-run-missed`, `superseded`, `plan-removed`, `plan-moved`) is a failure to coverage, which the plan state passes over. A laptop shut down mid-backup is Failed on the hub and OK in the plan state.
  - A failed Adopt of the plan makes coverage say Failed; the plan state reads backups only.
  - Coverage holds off the overdue instant while the newest operation waits or runs; the status summary while any backup of the plan on the log's newest page does.
