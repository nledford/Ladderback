# Decision 237: Which test suites does the macOS leg run?

**`Check (macos-latest)` stays one job, never split or sharded, and its `just test` step runs `just test-macos`: the unit and contract tests (nextest) and the `@e2e` scenarios, without the doc tests and the acceptance scenarios, which `Check (ubuntu-latest)` still runs on every pull request** (recorded 2026-12-16, amended by the maintainer 2026-12-19 on #2383, §13.8).

## Why

- **Those two suites give one answer on every OS.** The acceptance scenarios run the use cases on fakes and a fake clock, through no adapter, and the one doc test is a `compile_fail` example. A macOS run of them can't fail where Linux's passes, short of a bug in the compiler or in a dependency's code for ARM, which only the macOS runner has.
- **What it saves.** In six green runs of pushes to `main` (2026-12-22, UTC), macOS's `just test` took 12.1 to 15.5 minutes, and these two suites 43 to 65 seconds of it, 57 in the median. The build isn't shorter: `just test-build` still builds every test binary.
- **What it doesn't.** The slowness #2383 measured was gone before this decision was amended. Over 24 green pushes to `main` (2026-12-18 to 19), macOS's `just test` took 10.4 to 14.2 minutes and `just test-build` 1.9 to 13.4, and macOS finished last in 5 of the 24, each on a slow build. The build is #2384's to cut.

## Decided

1. **One macOS job.** A second macOS runner per push is what [decision 236](236-launchd-runs-in-the-macos-check.md) removed: in two weeks of December 2026, GitHub never gave 88 macOS jobs a runner.
2. **`just test-macos`.** A recipe beside `just test`, with the same skip log, scratch home and nextest arguments, that runs nextest and `@e2e` only. `just test` is unchanged and stays the recipe for every other use.
3. **CI.** The macOS leg's `just test` step runs it (the matrix's `tests`). The step keeps its name on both legs: the margin step and `scripts/step-margins.ts` find it by that name.
4. **The limits stay** (30 minutes for the tests, 28 for their build, 91 for the macOS job). The warning at 60% of a limit catches the next slowdown (§13.8).

## Considered and rejected

- **Leaving out the tests of `domain` and `app` too.** The maintainer allowed it on #2383 for a package that `just architecture` holds to asking nothing of the OS. It was built and dropped on 2026-12-22: it saved 51 seconds in the median, and the scan it needed couldn't see an OS call made through a dependency. Those tests are also the ones that run the schedules on macOS's own time zone files, and two in five of the tests that run on ARM. So no package leaves the leg.
- **Clippy beside the test build.** Both builds already use every core of the three-core runner, so running them at once mostly shares the same processors, and the step would need its own handling of two exit statuses and interleaved logs.
- **`@e2e` concurrency from the core count.** `max_concurrent_scenarios` is 4 because each backup's worker uses every core, and more scenarios at once held the runner's thread for up to 26 seconds (`tests/e2e.rs`). From the core count it would be 3 on the macOS runner, which can't make the run faster, and 10 or more on a developer's machine, which brings the stall back.
- **Dropping `@e2e` on macOS.** It runs the real binary on the real OS: its processes, signals and file system. That is what the leg exists for.
