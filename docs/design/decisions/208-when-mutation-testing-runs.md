# Decision 208: When mutation testing runs

**A pull request's mutation gate comes first, then `main`'s CI, then the scheduled mutation runs, which are a safety net. The full run of every mutant runs weekly, on Saturdays at 03:17 UTC, at most 8 shards at once; on the other days a daily run at 03:17 UTC mutates the code changed on `main` since the last completed full or daily run, in one to eight shards, and passes at once when nothing changed. Scheduled runs never overlap: a late one waits for the one before it** (recorded 2026-12-05, §13.1; the maintainer's decision). It changes when the full run happens, which decisions 124, 171 and 180 call the nightly run.

**Amended 2026-12-06 (the maintainer):** the daily run's cap of shards is eight, not four. The four PRs merged on 12-05 changed 2,416 gated lines, which needs five shards. With a cap of four, that range failed its plan and would have held every daily run back until Saturday. Eight is the full run's limit of shards at once, so the cap uses no more runners than the full run already does. A pull request's shards still stop at four.

**Amended by [decision 235](235-pull-request-mutation-shards-sized-by-mutant-count.md)** (2026-12-18): a pull request's shards are sized by their mutant count, one per 25, one to eight, and no longer by a pull request's 590 lines or its cap of four. The daily run keeps the 590 lines and its cap of eight below. A pull request's shards run at most four at once, within the 12 runners item 1 leaves. A crate joining the gate is no longer mutated whole by `just mutants`, so `just mutants-since` no longer does so (item 3) and item 4's gap is gone: a manual run on `main` given its name mutates it whole, and never counts as a completed run.

## Why

- **The full run took the maintainer's day.** It needs about 70 runner-hours: 48 shards of about 88 minutes each, two mutants at a time. GitHub starts a scheduled run hours late, and about 12 shards ran at once, so for 6 to 9 hours of the day pull requests and `main` waited for runners. The scheduled runs of the week before this decision:

| Scheduled run | Started (UTC) | Lasted | Result |
|---|---|---|---|
| 12-05 | 12:03 | over 6 h 30 | running |
| 12-04 | 04:24 | 7 h 38 | failure |
| 12-03 | 02:26 | 7 h 25 | failure |
| 12-01 | 21:14 | 2 h 11 | canceled |
| 11-30 | 13:49 | 9 h 24 | failure |
| 11-29 | 12:01 | 6 h 13 | failure |
| 11-28 | 11:52 | 5 h 30 | failure |

- **GitHub Actions has no job priorities.** The only levers are how many jobs run at once, when they start and how much they test. A pull request's `Mutation testing (changed code)` is a merge gate ([decision 180](180-pull-request-ci-until-1-0.md)); `main`'s CI tells the next pull requests what they build on; the full run finds what neither reached.
- **Most of a day's mutants haven't changed.** A survivor in the code a day's merges touched is what the full run found a day later; the daily run finds it as soon, at a few shards' cost.

## Decided

1. **The cap.** The full run's 48 shards (`Mutation testing (full, shard k of 48)`) run at most 8 at once, down from 12: about nine hours for the run, leaving 12 of GitHub Free's 20 runners to pull requests and `main`. The shard count and the limits stay: a shard is sized by its time limit, not by the cap.
2. **The weekly full run** is on Saturdays at 03:17 UTC. A manual run (`workflow_dispatch`) on `main` still runs it, with everything else; a manual run of another branch doesn't.
3. **The daily run.** Sunday to Friday at 03:17 UTC, `Plan the daily mutation run` finds the commit of `main`'s last completed full or daily run (`scripts/last-completed-mutation-run.sh`), and `Mutation testing (daily, shard k of n)` runs `just mutants-since` on that commit: every gated crate's changed code, all of `mutants_packages`, not only `mutants_pr_packages`. `just mutants-since` builds its list through `just mutants`, so a crate that joined the gate since is mutated whole. `scripts/estimate-mutant-shards.sh` sizes the shards by a pull request's 590 lines each, one to eight rather than a pull request's four: eight is the full run's limit of shards at once, and four held a busy day (2,416 lines on 12-05) back to Saturday.
4. **A completed run** is one on `main`, from the schedule or by hand, whose every `Mutation testing (…` job that ran tested all its mutants: it succeeded, or failed only on what cargo-mutants found (exit code 2, a mutant missed, or 3, a mutant that hung the tests), which the step `Tested every mutant, some not caught` records for the jobs API. A run with such a failure counts only once `mutants-report` succeeded, so what it found is filed; the report runs for manual runs on `main` too, and a report that failed holds the run back, so the next run tests that code again. A shard that ran out of time, failed to set up or was canceled holds its run back, and the newest completed run before it gives the base. Skipped jobs, and a failed dependency check, don't count either way.
   - That step runs only once `scripts/check-mutant-builds.sh` found every mutant cargo-mutants didn't test refused by the compiler for its own code, not set aside for the runner's sake (development.md §13.1).

   The base moves on once a run has completed, not only once it is green: what it found is filed, so moving past that code loses nothing, while waiting for green would grow every later run's range until its shards ran out of time. One gap remains: a crate that joined the gate since the base is mutated whole first, and a missed mutant there ends `just mutants` before the other crates' changed code is tested, yet the shard counts as completed. Such a crate already passed the whole-crate gate on its own pull request, so this needs code that changed on `main` after it joined; Saturday's full run tests what it leaves out.
5. **With no completed run** among the newest 30 of each event, the daily run mutates the last commit alone (`HEAD~1`). The full run would be the other fallback, and it would spend about 70 runner-hours on every day without a completed run, the load this decision takes off the day; Saturday's full run tests what `HEAD~1` leaves out within a week. The plan warns of it on the run's summary, so a fallback day after day is seen. A `gh` that fails fails the run, never shrinks it.
6. **Too much changed.** `scripts/estimate-mutant-shards.sh` says how many shards of 590 changed lines the range needs before its cap of eight, counting the lines of a range that gets eight anyway for what it can change (an edit of `.cargo/mutants.toml`, which a range of many merges nearly always holds). When it needs more, the plan fails with an error that names the range and points to Saturday's full run, rather than start eight shards that would run out of time; a daily run never tests a part of its range. The report job files it, and the next daily run after a completed full run starts from that run's commit.
7. **Nothing changed.** When `main` is still at the last completed run's commit, the plan warns so on the run's summary, the shards skip and the run passes.
8. **No overlap.** Scheduled runs share one concurrency group that never cancels a run in progress, so a run that starts late waits for the one before it, then mutates since that run's commit if it completed. GitHub keeps one pending run per group: a third run would cancel a pending second, which only a run of over a day allows.
9. **Reports.** A failed shard or plan of either run opens an issue titled "Scheduled mutation run failed", or comments on the open one (`mutants-report`). No required check changes name.

## The trade-off

A survivor that only the full run finds now waits up to a week, not a day: a mutant whose line didn't change but whose test did, a moved line an exclusion names, or code a change reached without touching it. Until `1.0.0` the maintainer accepts that, since the pull request's gate and the daily run cover the changed code. From `1.0.0` every gated crate is mutated on its pull request ([#1744](https://github.com/nledford/Ladderback/issues/1744) restores full pull-request CI), and the full run is the safety net it is meant to be.

## Considered and rejected

- **A cap alone, still nightly.** At 8 at once the full run takes about nine hours every day, starting hours late: the queue moves, it doesn't shrink.
- **Fewer, longer shards.** A shard is sized by its 165-minute step limit; fewer shards outrun it, as 32 did.
- **A job-level concurrency group on the shards.** On a matrix job it applies to each shard, so the 48 would run one at a time, and GitHub would cancel all but one pending shard. The group is the scheduled run's own instead, whose only other job is the dependency check.
- **`queue: max` on the group,** which keeps up to 100 pending runs rather than one. GitHub refuses it beside `cancel-in-progress: true`, which ci.yml's group sets for pull requests; it would need the scheduled runs in a workflow of their own, and one pending run is enough for a daily schedule.
- **Moving the base only on a green run.** A survivor outside `mutants_pr_packages` would hold it until fixed, and each day's merges would grow the range past what the daily run's shards test in time: a run that can't finish never turns green.
- **Falling back to the full run** when no completed run is found: item 5.
