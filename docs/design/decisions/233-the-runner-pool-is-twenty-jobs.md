# Decision 233: The runner pool is twenty jobs, measured weekly

**The repository's hosted runners hold at most 20 jobs at once, 5 of them macOS, GitHub Free's documented caps, and the pool reaches that cap for hours each week. That confirms the 20-job premise of [decision 180](180-pull-request-ci-until-1-0.md) and [decision 208](208-when-mutation-testing-runs.md), and a pull request's mutation shards stay at one per 590 changed lines, at most four. `scripts/runner-usage.ts` measures the pool every week in step-margins.yml** (recorded 2026-12-16, the maintainer's decision). It reverses option F of the CI audit of 2026-12-16, which proposed shards of 250 lines, up to eight.

## Why

- **The audit's count was wrong.** It counted up to 57 Linux jobs at once, and read that as a pool far larger than 20. The cause: it read each attempt of a rerun run (`/attempts/{n}/jobs`), and an attempt lists again, with their first times, the jobs it didn't rerun, so a run rerun three times counted its jobs four times.
- **Counted once, the pool is full.** Deduplicated across attempts, the 3,018 jobs that held a runner from 12-13 to 12-16 peaked at exactly 20 at once, and 5 macOS. The pool sat at 20 for 5.3 hours. `scripts/runner-usage.ts` over the 7 days to 12-16 (3,010 jobs) gave the same: peak 20 and 5, 5.3 hours at the cap.
- **Linux jobs queue once the pool is near full.** With 15 to 19 jobs running when a Linux job was queued, its wait had a median of 2.1 minutes and a 90th percentile of 10.3; with 20, 3.5 and 10.4. Below 15 the 90th percentile stayed under a minute.
- **One pull request fills most of it.** A full pull request run is 23 jobs. Eight mutation shards in place of four would take four more of the 20, queuing the other pull requests and `main`'s CI behind them, and save little of the wall time the shards cost.

## Decided

1. **The pull request's shards stay as they are**: one per 590 changed lines, at most four (development.md §13.1, "How many shards").
2. **How to count.** A job is counted once across a run's attempts: by its job ID, or, since a carried-over job can get a new ID, by its run, name, start and end. A job with no runner (skipped, or canceled while queued) takes no place in the pool.
3. **The weekly report.** `scripts/runner-usage.ts` reads every completed workflow run of the last 7 days (skipped runs left out), deduplicates the jobs, and writes to the run's summary the most jobs at once, all and macOS, the hours at 20, and Linux jobs' median and 90th-percentile wait by the jobs running when each was queued. It runs in step-margins.yml after the test step margins, with a read-only token, and opens nothing.
4. **A count over a cap is a counting error.** GitHub Free can't run more than 20 jobs, or 5 macOS, at once across the account, so the report names a count over either as an error in its counting and its step fails.

## Known limits

- A run created before the window isn't read, so the window's first hours undercount.
- A job's wait is from its creation to its start, so it includes time a job spends held by a concurrency group or an environment, which shows as long waits in the lowest band.
- The caps are the account's: another repository's jobs count toward them and aren't read here.

## How to check it

Each Monday's `Test step margins` run's summary. If the hours at 20 or the 90th-percentile wait at 15 or more running climb week over week, the pool is the bottleneck: fewer jobs per pull request (decision 180's lanes), not more shards.
