# Decision 184: Scheduled prune and check run on the maintenance owner, and a held one waits, then is skipped, never forced

**The machine that maintains a repository runs its check and its prune on the schedules `[repositories.<alias>.check]` and `[repositories.<alias>.prune]` give, through the scheduler that runs plans and the maintenance queue that runs maintenance a person starts. A scheduled prune, or a check that reads data, that the prune guard or one of this machine's own backups holds waits for it. If its next occurrence comes first, it is skipped and recorded, not forced. Three skips in a row make the repository need attention. Each check records what it read. Recorded 2026-11-29 for #974; amends [decision 166](166-the-hub-holds-a-prune-while-another-machine-backs-up.md) for scheduled runs. The design point was decided with the maintainer on 2026-11-27 ([#974, comment 7224841428](https://github.com/nledford/Ladderback/issues/974#issuecomment-7224841428)).**

## Context

§7.3 and §6.1 designed both tables, but nothing read them: the configuration refused them as unknown keys, and forget, prune and check ran only when a person started them. A repository nobody checks can't answer "are my backups restorable" (#960), and one nobody prunes only grows. Decision 166 refuses a prune while another machine backs up to the repository (`maintenance-prune-held`). That is right for a prune a person starts, who can start it again later. A scheduled prune would lose its night whenever a long backup ran.

A hub and its machines agreeing on a "best time" was considered and rejected. It would have to predict how long backups take, which no machine knows before it scans, and compare clocks across machines, which decision 166 avoids. It would also make a time nobody can read in advance. When maintenance runs is a matter of efficiency, not safety: I2, I3's deadlines and the prune guard keep the data safe.

## Decided

1. **The tables.**
   - `[repositories.<alias>.check]` holds a `schedule`, the same table a plan's is (`cron` or `every`, `timezone`, `jitter`, `catch-up`, `on-ac-power`). It may also hold `read-data-subset`. Without it, the check reads the repository's structure only. `"all"` reads every pack. `"x%"` reads a random share of the data by size: more than 0, at most 100, with up to two decimals. A part, rustic's `"n/m"`, is refused here: rustic reads the same part on every run, so a schedule would never read the others. A part that turns from run to run is #1771.
   - `[repositories.<alias>.prune]` holds a `schedule` and `keep-delete`, which is at least 23 hours (I2). It belongs to slice 2.
   - Both are the repository's, not a location's (decision 80). A table with no `schedule` is `MissingKey`. The schema stays at version 1, as for decisions 72 and 80: a build older than this one refuses a file that uses them.
2. **Only where the repository is maintained.** A schedule is planned only on an entry with `maintenance = "local"`. On any other entry the table is kept, and the daemon's log says once that its schedule is passed over, not at each of the scheduler's reads of the configuration; it says so again only after the schedule was planned here, or gone, in between. A paired machine also needs a live lease when the run starts (decision 151). A run refused for want of one is a line in the daemon's log, and paused maintenance (decision 158) already tells the person. A machine whose data folder was copied runs a scheduled check but no prune (decision 144). The hub's own entries follow the same rules once hub ownership is built (#1445).
3. **One scheduler.** The scheduler that runs plans (§5) also plans each maintenance schedule, keyed by the repository's alias and the run's kind. The same `NextRun` rules apply: the next run, catch-up once after the agent was off or asleep, wake detection, jitter, the time zone and `on-ac-power`. A maintenance schedule has no overlap policy and no location rules: the run picks its location as a run a person starts does. Each planned run is kept in `maintenance_schedule_state` (§9), so a run missed while the agent was off is found when it is back. A renamed alias is a new schedule, planned from now.
4. **It starts as a run by hand does.** A due run takes its place in the maintenance queue under `maintenance-concurrency`, with the trigger `schedule` or `catch-up`. It is held to I7, the lease and the configuration's write lock as a run by hand is. A run refused before it takes its place stores nothing, and the log names the repository and the reason; one refused at its turn is stored as failed, as a run by hand refused there is.
5. **Wait, then skip, never force** (slice 2). This applies to a scheduled prune, and to a scheduled check with `read-data-subset`, which competes for the same bandwidth:
   - **Wait.** The run waits in the maintenance queue while the hub holds the prune (any reason decision 166 lists, "can't tell" included), or while one of this machine's own backups to the repository runs. It starts once neither holds it, and the guard is checked again at the start.
   - **Skip.** If the run's next occurrence comes first, the run is skipped, with the reason `held-by-backups`.
   - **Other runs.** A due run while another maintenance run of the repository is going waits for that run to end, within the same bound.
   - **What isn't held.** A structure-only check is never held. A run a person starts keeps decision 166's refusal and isn't held by this machine's own backups.
   - **Cut off.** A scheduled maintenance run a stop cuts off isn't owed (I8 counts backups only). The next occurrence runs, or the catch-up when the agent comes back.
   - **Slice 1.** Until slice 2 builds the wait, a due run that finds another run of the repository going is skipped, and the log says why.
6. **Skips are recorded, apart from operations** (slices 2 and 3). A skipped scheduled run is a row of `skipped_runs`: what was scheduled (a plan, or a repository and the run's kind), when it was due, when it was skipped, and a reason code. Operations stay what ran. A plan's skipped runs (#800) use the same record. Three skips of one repository's runs of one kind with no run of that kind between them make the repository need attention, with the reason in words. It shows where the repository's last check and prune are shown, and on the hub's dashboard as an attention reason (decision 175).
7. **A check records what it read.** The check's summary keeps what it read (structure only, all or a share) beside the errors and warnings it found, so "the last check" says what it proved. The last check of each repository is read from the operation log; no table of its own is needed. The Snapshots page and the MCP status show it in slice 3.
8. **Defaults** (slice 4). A repository created in Ladderback and maintained here gets a check on Sunday at 03:00 with `read-data-subset = "5%"`, and a prune an hour later with `keep-delete = "6d"`. The check comes first, so a damaged repository is found before a prune repacks it. A repository connected or imported gets neither, since another machine may already maintain it.
9. **A window** (`window = "01:00-06:00"`, local time on the owner) is filed as its own issue. Until it is built, the next occurrence alone bounds the wait.
10. **Forget isn't scheduled here.** It removes snapshot files only and doesn't compete with backups.

## Built in slices

1. A scheduled check: the `check` table, the scheduler's maintenance schedules, `maintenance_schedule_state`, the trigger, and the check's summary saying what it read.
2. A scheduled prune, with wait-and-skip, `skipped_runs`, and this machine's own backups holding it.
3. The last check and the attention after repeated skips, on the Snapshots page, in the MCP status and on the hub.
4. The defaults for a new repository.

## Consequences and known limits

- Frequent or overlapping backups can still keep a repository's prune held. They now show as skips, and as attention after three, rather than as silence.
- A scheduled run waits on the guard of the moment it is due. A backup that starts while the run waits extends the wait, bounded by the next occurrence.
- A schedule keyed by alias is planned again from now after a rename, so a run due during the rename may be missed once.
- A share is what was asked, not what was read. rustic keeps a random pack only while the share left to read is larger than the pack, so a small share of a small repository can read no data pack at all, and the record still says `5%`. Slice 3 shows it as the share asked for. A share of 100% is read as `all`, since the same rule can leave the last pack out.
