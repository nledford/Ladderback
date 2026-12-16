# Decision 233: A pull request's mutation shards hold 250 changed lines, up to eight

**A pull request's mutation run takes one shard per 250 changed lines of gated source, rounded up, at most eight, in place of one per 590 lines at most four** (recorded 2026-12-16, the maintainer's approval of the CI audit's option F). The daily run keeps 590 lines a shard and its cap of eight ([decision 208](208-when-mutation-testing-runs.md)). It amends the runner premise of [decision 180](180-pull-request-ci-until-1-0.md) and of decision 208, point 1.

## Why

- **The 20-job limit doesn't match what ran.** Decisions 180 and 208 rest on GitHub Free running at most 20 jobs at once. The CI audit of 2026-12-02 to 12-16 counted up to 57 Linux jobs and 7 macOS jobs running at once (2026-12-02 00:33Z), and 17.2 hours of the 14 days with 20 or more jobs running. Linux runners weren't the limit that kept the shards few; macOS capacity, which these shards don't use, is the scarce one.
- **The shards set a pull request's wall time.** In 35 pull request runs the mutation shards finished last, at a 90th percentile of about 34 minutes: a 590-line shard holds up to about 100 mutants at 14 to 22 seconds each, after one to two minutes of setup and baseline.
- **Smaller shards are nearly free.** A 250-line shard holds about 43 mutants at the 97th-percentile rate of 0.17 a line, about 10 to 15 minutes of testing. Each extra shard repeats the setup and baseline, about 2 to 3 minutes of runner time; the repository is public, so the minutes cost nothing.

## Decided

1. **Size.** `scripts/estimate-mutant-shards.sh` counts one shard per 250 changed lines and caps the count at eight by default; a change to the mutation setup (the gate's list, the mutants recipes, an edited or removed line of `.cargo/mutants.toml`) gets the cap, eight.
2. **The daily run** passes `MUTANT_LINES_PER_SHARD=590` and `MUTANT_SHARD_CAP=8`, so a day's range still fits 4,720 lines: its shards have three hours, and a 250-line size would make it refuse ranges it now tests.
3. **The fallback** when `Changed paths` gives no estimate is eight shards. No job the ruleset requires changes name: `Mutation testing (changed code)` still aggregates the shards.

## The trade-off

A large change uses up to eight runners for its mutation run instead of four, at the same moments its other jobs run. If GitHub's concurrency limit turns out to be the 20 jobs the earlier decisions assumed, a burst of large pull requests would queue for runners; the queue time of `Mutation testing (shard k of n)` shows it, and the cap goes back down if it does.

## How to check it

After merge, the 90th percentile of the pull request shards' duration (`Mutation testing (shard k of n)`, successful jobs) falls below 20 minutes, from about 34.
