# Decision 235: How many mutation shards does a pull request get?

**A pull request's mutation shards are sized by the mutants they will test, counted by `cargo mutants --list` over the same base and files: one shard per 25 mutants, rounded up, one to eight. A change of more than 200 mutants fails the plan with an error that names its count and says to split the pull request; no shard runs, and `Mutation testing (changed code)` fails. The 60-minute limit of a shard is unchanged** (recorded 2026-12-18, §13.1; the maintainer's decision). It amends [decision 208](208-when-mutation-testing-runs.md), whose cap of four for a pull request it replaces, and the sizing [decision 180](180-pull-request-ci-until-1-0.md) item 4 names. The daily run keeps its estimate from changed lines.

## Why

- **A shard of 100 mutants doesn't fit in an hour.** `scripts/estimate-mutant-shards.sh` sized a shard at 590 changed lines, about 100 mutants at the 0.17 a line it assumed, each taking 14 to 22 seconds. #2444 got one shard, `Mutation testing (shard 0 of 1)`, for 158 mutants, and the 60-minute limit canceled it after about 54: `app`'s mutants took about 115 seconds each, two at a time. A count of lines can't tell how many mutants a change holds, nor whose.
- **The count is cheap and exact.** `cargo mutants --list` reads the source and builds nothing: for #2444's diff it took one to six seconds on a laptop and printed 158 mutants, with the exclusions, the test modules and a crate joining the gate already counted as the shards will see them. On a runner the job's cost is its toolchain and cargo-mutants' install, a minute or two.
- **25 a shard.** 25 `app` mutants, two at a time, take about 24 of the 60 minutes after the baseline build, which leaves room for a slower runner or slower mutants.
- **Eight at most.** Eight is the full run's limit of shards at once (decision 208). A change that needs more would hold runners other pull requests and `main` wait for, and a change of more than 200 mutants is a large one to review in one piece too.

## Decided

1. **The plan.** `Mutation testing (plan)` (`mutants-plan` in `ci.yml`) runs after `Changed paths`, when its `mutants` output is "true": it installs the toolchain (no build cache) and the pinned cargo-mutants, runs `just mutants "origin/<base>" --list` with the `--file`s of `mutants-crates`, as the shards do, and pipes the list to `scripts/plan-mutant-shards.sh`, which counts its mutant lines and gives `mutant-shards` and `mutant-shard-count`. Its name starts as the shards' do, so a run GitHub dropped it from is rerun as for a dropped shard (`scripts/rerun-never-started.ts`).
2. **The shards** are as before, round-robin over the plan's count, `--jobs 2`, 60 minutes each; they run only when the plan succeeded. A list of no mutant gets one shard, which finds nothing to test and passes.
3. **The required check**, `Mutation testing (changed code)`, passes only when `Changed paths`, the plan and every shard passed.
4. **Too many mutants.** Over 200, the plan fails with an error that names the count and says to split the pull request, rather than start shards that run out of time. The label `no-behavior-change` still skips the mutants of a change that can't change behavior.
5. **The lanes.** `scripts/plan-mutant-shards.sh` feeds the `mutants` lane (decision 232). `scripts/estimate-mutant-shards.sh` sizes the daily run alone, a scheduled job, and feeds none.

## Considered and rejected

- **250 changed lines a shard, up to eight** (#2404). Still an estimate from lines, which can't tell how many mutants a change holds, nor whose, so a shard of slow mutants can still outrun the limit.
- **Counting in `Changed paths`.** Listing needs the toolchain and cargo-mutants, a minute or two of a job that otherwise takes seconds and that every other lane waits for.
- **Filling eight shards past 25 each.** A change of 300 mutants would run out of time anyway, after an hour of eight runners.
- **Raising the 60-minute limit.** It would only hide the growth, as for the full run.
