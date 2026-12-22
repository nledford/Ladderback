# Decision 183: A scheduled backup a stop or a crash cut off is owed one run, and one it can't make up is reported missed

**A backup the schedule started (on time, to catch up, or as a retry) that ends `daemon-shut-down` (an orderly stop) or `daemon-stopped` (a crash) is owed one run. The write that ends it queues the owed run, a backup of the same plan on the same repository with the trigger `owed`, and the persistent queue runs it once the agent serves again. Nothing is announced at the stop; the owed run's outcome is the backup's one report. An owed run the plan's next scheduled run comes before, or of a plan that doesn't make up for runs it missed, or no longer scheduled, is dropped as failed with `owed-run-missed` and reported `backup.missed`, as a planned run the agent finds passed on a plan that doesn't catch up is (#415). Invariant I8 states the whole rule** (recorded 2026-11-28, §0, §5, §11; #1724, #415). Amends decisions 92, 76 (point 3) and 40.

**Amended by [decision 252](252-a-scheduled-backup-waits-while-its-repository-is-away.md)** (2026-12-19, #1398): an owed run whose repository is away becomes its plan's pending run and keeps the trigger `owed`; while the repository is away the plan's next scheduled run doesn't drop it, and it is reported missed only when its plan is removed, stops catching up or is no longer scheduled.

## Why

An update, a service restart or a computer shutting down in the middle of the nightly backup ended it `daemon-shut-down`, announced nothing (decision 92), and retried nothing (decision 76, point 3): the night went without a backup and without a word until a person looked. A crash's `daemon-stopped` was announced (decision 91) but not run again either. The maintainer decided on #1724 that such a backup is owed once, and that every backup a plan's schedule owes ends in exactly one reported outcome.

## Decided

1. **The rule is the domain's.** `domain::execution::owed::OwedRun::owed` says whether a run is owed: a backup, started by `schedule`, `catch-up`, `retry` or `owed`, that ended for a reason `FailureReason::report` classifies as cut off (`daemon-shut-down`, `daemon-stopped`). An owed run an orderly stop cuts off is owed again; one a crash cuts off isn't, so a crash loop never runs a backup without end, and its `daemon-stopped` is announced as decision 91 says. A run a person, the hub, MCP or an API token asked for is theirs (decision 76, point 4).
2. **Queued in the same write.** The orderly stop's `close_ending_running` and the start's crash recovery (decision 40) insert the owed run, queued, in the transaction that ends the backup (`OwedRun::of`). No stop between the two can lose it. The `operations.trigger` column gains `owed` (migration `0006_owed_trigger.sql`, which rebuilds the table with its rows, columns and indexes unchanged).
3. **Bounded as a retry is.** When the queue reaches an owed run it asks `OwedRun::fate`, with the plan's schedule and the next run kept from before the stop. It runs unless the plan has no schedule, doesn't catch up, or its next scheduled run came due first (decision 76, point 2); otherwise the queue ends it failed with `owed-run-missed` and announces `backup.missed` at the time the owed run was queued: the orderly stop's time, or the start's after a crash.
4. **Announced by outcome.** An owed run that succeeds is told as any success. One that fails is told as `backup.failed`, and retried as a scheduled run is (`Retry::retried(Owed)`). A dropped one is told `backup.missed`, never `backup.failed` (`Event::ended` returns nothing for a `Missed` or `Withdrawn` report).
5. **`backup.missed` (#415).** A planned run the agent finds passed, when it starts or wakes, on a plan that doesn't catch up (`NextRun::missed`) is reported `backup.missed` with the plan, its repository and when it was to run, and no operation, since none ran. A retry series that ends at such a run reports it once. The event pings a healthchecks channel's fail URL. It no longer means "no success within N × interval": staleness is the plan state Overdue (#1456, with #1750's per-plan `overdue-after`).
6. **Exceptions.** A run a person canceled, here or from the hub, and a run superseded by a later run of its plan, report nothing of their own (#1245); a run whose plan was removed or moved while it waited neither (#1293). An owed run that a queued backup of its plan runs in place of ends `superseded`, and one whose plan was removed or moved while the agent was down ends `plan-removed` or `plan-moved`: each is withdrawn, told to no one, never `daemon-stopped`. An owed run whose keyring is locked waits for it to be unlocked as a scheduled run does (decision 135).

## Amends

- **Decision 92:** the stop still announces nothing, but it now queues the owed run of each scheduled backup it cuts off.
- **Decision 76, point 3:** a run that ended `daemon-stopped` or `daemon-shut-down` isn't retried; it is owed one run instead, and that run's failure starts a retry series.
- **Decision 40:** crash recovery queues the owed run of each scheduled backup it ends `daemon-stopped`, in the same statement's transaction, and doesn't announce that backup; the owed run's outcome is announced.
- **Decision 73:** the queue ends an owed run that doesn't run as withdrawn (`superseded`, `plan-removed`, `plan-moved`) or missed (`owed-run-missed`), never `daemon-stopped`.
- **Decision 91:** a scheduled backup a start ends `daemon-stopped` is announced only when it was itself an owed run; otherwise the run it is owed reports.
- **Decision 135:** an owed run waits for a locked keyring as a scheduled or catch-up run does.

## Consequences

- A backup an update cut off is still made that night, and a person learns of every night that went without one.
- The backstop while the daemon is down stays outside it: the hub's offline alert (decision 168), Overdue (#1456) and a healthchecks channel's missing ping.
- `install-service` replacing a running service writes the new unit and asks the daemon over a private local socket to take decision 94's restart-once-idle path (#1752); `--now` or a daemon without that path still restarts immediately, and the owed run covers it.
- Going back to an earlier release: migration 0006 makes the database one an earlier build refuses, as every migration does; a copy made before upgrading is the way back.
