# Decision 216: Rerun jobs GitHub never started

**When GitHub cancels a CI job it never gave a runner, the `Rerun jobs GitHub never started` workflow reruns the run's failed jobs, at most three times per run (once, if GitHub doesn't start it again for its own rerun), and only when nothing else in the run failed and no newer run of its branch exists** (recorded 2026-12-09, §13.8; the maintainer's decision on [#2114](https://github.com/nledford/Ladderback/issues/2114), option 2, for every job).

**Amended 2026-12-19 (#2489):** every push to `main` now has a concurrency group of its own, its commit, so a rerun of a superseded run on `main` cancels no other run, and the race the trade-off below describes cancels a newer run only on a pull request. A superseded run on `main` still isn't rerun (item 3): its jobs that save a cache would take their turn after the newer run's, and `cache-prune` keeps a family's newest save, so an older commit's build would replace the newer one's.

## Why

- **A dropped job turns a check red for nothing.** GitHub queues the job, finds no runner for its label, and cancels it 15 to 25 minutes later: no runner name, no steps, and the annotation "The job was not acquired by Runner of type hosted even after multiple attempts". It happened four times on 2026-12-09, all on macOS: `Check (macos-latest)` and `Service managers (launchd)` on `main` twice in run 48334151668, `Service managers (launchd)` in 48363116386, and `Check (macos-latest)` on #2136 in 48374611728. A red `main` holds every merge, and a red required check holds its pull request, until a person reruns it.
- **Moving the jobs doesn't help.** Option 1 of #2114, the launchd job on `macos-latest`, was ruled out the same day: `Check (macos-latest)` itself was dropped twice. GitHub's own notice on those jobs says macOS arm64 runners are short.

## Decided

1. **The trigger.** `.github/workflows/rerun-never-started.yml` runs on `workflow_run` when a `CI` run completes, and starts a job only for a run that ended `failure` from this repository: GitHub ends a run with a dropped job `failure`, so a green run takes no runner. A run from a fork's pull request is left to a person. The job has `actions: write` and `checks: read`, and checks out nothing but the script.
2. **The decision** is `scripts/rerun-never-started.ts`'s, tested over the jobs of the runs above. A dropped job is one that ended `cancelled` with an empty runner name, no steps and GitHub's not-acquired annotation. The run is rerun (`rerun-failed-jobs`, as `gh run rerun --failed`) only when the attempt is still the run's latest, the run ended `failure`, it is the newest run of its branch and event (asked again right before the rerun), at least one job was dropped, no other job failed, and the attempt is below 4.
3. **A cancel by a newer push is never rerun.** On a pull request a push cancels the whole run, which ends `cancelled`, not `failure` (run 48317963814), and a canceled run is never rerun. A job canceled unstarted without the not-acquired annotation counts as a real failure, so a job-level concurrency group's cancel, which carries GitHub's "higher priority waiting request" annotation instead, is never taken for a drop. A run that a newer one superseded isn't rerun either: a rerun joins ci.yml's concurrency group, so it would cancel the newer run of a pull request, or the pending one on `main`.
4. **A real failure leaves the run to a person.** Any other job that failed, timed out or was canceled after it got a runner holds the rerun back, since the run is red anyway and a person looks first. The two required aggregates, `UI journeys (Chromium, axe-core, keyboard)` and `Mutation testing (changed code)`, are the exception when one of their own shards (a job named `UI journeys (…` or `Mutation testing (…`) was dropped: they fail whenever a shard was canceled, and the shards are judged themselves. An aggregate that failed with none of its own shards dropped is a real failure.
5. **The cap.** Attempts 1 to 3 may be rerun, so a run gets at most three automatic reruns; at attempt 4 the script says GitHub dropped the jobs again and stops. A person's own rerun counts as an attempt.

## The trade-off

A `workflow_run` workflow runs from `main`'s copy of its file, so the pull request that adds it can't exercise it: its first run is on the first CI run that fails after it merges. Whether GitHub fires `workflow_run` again when a rerun this workflow asked for completes isn't documented; if it doesn't, a run gets one automatic rerun, not three, and the cap still bounds it. The newest run is asked for again right before the rerun, so only a push landing during that one API call is missed: the rerun then joins its concurrency group and cancels the newer run, which ends `cancelled`, is never rerun automatically, and needs a person's rerun or another push.

## Considered and rejected

- **Rerunning every failed run once,** as some projects do: it reruns real failures, spends runners on them, and hides a flaky test behind a second try.
- **Telling a drop by how long the job waited** (15 minutes or more): a newer push or a person can cancel a queued job at any time, and GitHub's wait isn't documented. The not-acquired annotation is GitHub's own word.
- **Rerunning only the dropped jobs** (`POST /actions/jobs/{id}/rerun`): it starts a new attempt per call, and a second call fails while the first runs, so a run with two dropped jobs, as 48334151668 had, needs the run's failed jobs rerun at once.
- **Inline shell in the workflow:** the decision has six conditions and real data to test against, which a script with tests holds and a `run:` block doesn't.
