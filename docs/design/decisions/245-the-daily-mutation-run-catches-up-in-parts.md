# Decision 245: What does the daily mutation run do with more changed code than one day holds?

**It freezes the range and tests it over as many days as it needs. When the code changed since the base needs more shards than one day runs, the plan fixes the range's end at that day's head, splits it into all the shards it needs, and runs the first eight; each later daily run runs the next eight of the same split at the same commit, until the last is done and the base moves to that commit. The plan counts mutants exactly, as a pull request's does. No daily run refuses its range, and no person has to start a full run to unblock one** (recorded 2026-12-18, proposed for the maintainer's choice; question 1 of [#2497](https://github.com/nledford/Ladderback/issues/2497), built in [#2498](https://github.com/nledford/Ladderback/issues/2498)).

It amends [decision 208](208-when-mutation-testing-runs.md), items 3, 4 and 6, and [decision 235](235-pull-request-mutation-shards-sized-by-mutant-count.md), whose daily run kept its estimate from changed lines. development.md §13.1 changes with it: the daily run, and "Where the daily run's 590 lines come from". Until #2498 lands, decision 208 describes what runs.

## Why

- **A refusal waits for a person.** When 12-12's full run didn't complete (run 49008055481), the 12-13 daily plan refused its range, which needed 16 shards (49142284704). Every later daily run would have refused the same range, only longer, until Saturday's; a full run started by hand on 12-14 (49192121442, almost 17 hours) moved the base instead.
- **The backlog only grows.** A refused range is the next day's range plus that day's changes, so waiting never makes it fit. Testing a fixed part of it each day does.
- **Lines don't size shards.** Decision 235 found that a count of lines can't tell how many mutants a change holds: #2444 got one shard for 158 mutants, and it ran out of time.
- **A frozen range needs no search.** Shards of one split at one commit are disjoint and together cover the range, so "the next eight" is the whole cursor. Every mutant is tested against the tests and exclusions of that one commit.

## Decided

1. **An exact count.** `mutants-daily-plan` counts the range's mutants with `cargo mutants --list --in-diff`, which builds nothing, and sizes shards by count: a daily shard holds a fixed number of mutants, set beside the pull request's 25 in `scripts/plan-mutant-shards.sh` and scaled to the daily shard's 180 minutes, until [#2476](https://github.com/nledford/Ladderback/issues/2476) measures incremental builds. `scripts/estimate-mutant-shards.sh` goes.
2. **Freezing.** When the range needs more than eight shards, the plan fixes `(base, end, N)`: `end` is `main`'s head that day, `N` the shards the whole range needs. The shards check out `end` and run `just mutants-since <base> --shard k/N` for the day's eight values of `k`.
3. **The cursor.** Each shard's job records `base`, `end`, `N` and its `k` in the name of a step, as `Tested every mutant, some not caught` is recorded today: the jobs API returns step names for as long as it keeps the run, and nothing expires sooner. The next plan reads the newest run's record, checks that `end` is an ancestor of `main`'s head, and runs the next eight `k` of the split. The record names the pinned cargo-mutants version too: a new version can order mutants differently, so it starts the split again.
4. **Completion.** A split is complete when every `k` from 0 to `N − 1` ran in a run that counts as completed under decision 208, item 4. Then `end` is the next base. A shard of the split that didn't complete runs again in the next daily run, before any new `k`.
5. **The weekly full run.** A completed full run tests everything at its head, so it ends any split in progress: its head is the next base, as today.
6. **A lag is reported.** When the oldest commit after the base is more than three days older than the day's run, the run files or updates the scheduled failure report. On a quiet `main` nothing is untested, so nothing is reported.

## Cost

- **A later answer in a busy week.** A split of 24 shards takes three days. The pull request's gate tested its changed code first.
- **Old tests.** A split's later days test against `end`'s tests and exclusions, not `main`'s. A survivor `main` has fixed since is reported again; the report's link to `end` shows that it is older.
- **A heavier plan job.** It needs the toolchain and cargo-mutants to list mutants; it builds nothing.

## Considered and rejected

- **Testing up to the newest commit that fits**, found by bisection. A single commit too big for one day can't be split that way and would be passed over, the count need not grow with each commit (a revert, a new exclusion), and the cursor would need an artifact that expires.
- **Starting a full run automatically.** On 12-14 a full run took almost 17 hours, where the range needed 16 shards.
- **Raising the cap.** That only moves the edge where the plan refuses.
