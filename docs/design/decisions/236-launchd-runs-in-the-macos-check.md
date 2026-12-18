# Decision 236: Where do the checks against the real launchd run?

**`scripts/service-contract.sh contract` and `install` run against the real launchd as the last steps of `Check (macos-latest)`, after `just test` and on its build, and the `Service managers (launchd)` job is gone. They run where that job ran: on pushes to `main`, on manual runs, and on a pull request whose `service` lane is on, which now also runs the macOS leg. The systemd job stays as it was, and the macOS job's limit rises by the two steps' limits, from 75 to 91 minutes** (recorded 2026-12-16, §13.8; the maintainer's decision, option B of the CI audit of that day). It amends [decision 180](180-pull-request-ci-until-1-0.md), item 3.

## Why

- **A second macOS runner per push.** Each push to `main` took two macOS runners, one for `Check (macos-latest)` and one for launchd. From 2026-12-02 to 16, GitHub never gave 88 macOS jobs a runner, and canceled each after a median of 15 minutes. 38 of them were launchd's: 31 on pushes, 7 on pull requests. They caused most of `main`'s failed first attempts, and the merge train waits on `main`'s run.
- **The same build twice.** The launchd job's `contract` step took a median of 8.1 minutes, nearly all of it compiling the workspace's tests that `just test` had already built on the other runner. On the macOS leg both steps reuse that build: `contract` runs one test from it, and `install` the debug binary the `@e2e` scenarios built.
- **The test steps' limits stay.** The build and the tests keep the limits #2383 measured for them (28 and 30 minutes); only the job's limit grows, so a hang in any step still fails that step before GitHub cancels the job and discards its log (#638).

## Decided

1. **Steps, not a job.** `Check (macos-latest)` runs `contract`, then `install`, after `just test`, with `LADDERBACK_TEST_REAL_SERVICE_MANAGER=1` (and `LADDERBACK_TEST_INSTALL_SERVICE=1` for `install`), the same two steps and variables the job ran. `install` runs after a failed `contract` too, as before.
2. **Only after passing tests.** A failed or hung test step already fails the check, so the launchd steps don't run after one; they report on the next run.
3. **When.** On pushes to `main` and manual runs always, as the job did; scheduled runs run neither. On a pull request when `Changed paths` doesn't say "false" in `service`. The macOS leg then runs even when `macos` says "false", so a change only launchd's checks see (`scripts/service-contract.sh`) still reaches a Mac.
4. **Limits.** `install` has 6 minutes, about twice its slowest run (1.1 to 2.9 minutes in 239 passing runs of the launchd job). `contract` has 10: it took 3.2 to 17.6 minutes there, nearly all of it compiling, and here runs one test from a finished build. The macOS job has 91 minutes (`job-minutes` in the matrix), the Linux one keeps 75. §13.8 gives the measurements.
5. **Required now.** A launchd failure fails `Check (macos-latest)`, a required check, where the launchd job was optional. The ruleset is unchanged: no required name was removed or renamed.

## Cost

- **A required check can fail on launchd.** launchd's job had no failure of its own in the window, only runners never given. A real launchd regression now blocks merging, which is the point of the check; a flaky one would too, and is fixed or retried like any flaky test.
- **A longer macOS leg.** About 1 to 3 more minutes per run **[inference: neither step compiles, and `install` took 1.1 to 2.9 minutes in the job]**, where the second runner took 12.
- **A service-only change runs the whole macOS leg.** A pull request that changes only `scripts/service-contract.sh` runs clippy and `just test` on macOS too.

## Considered and rejected

- **launchd on `main` only nightly, plus its path lane.** One macOS runner per push as well, but a launchd break on `main` would surface the next day, and the nightly run would compile the tests again.
- **Keeping the job and making it required.** Required or not, it takes the second macOS runner that GitHub fails to give.
