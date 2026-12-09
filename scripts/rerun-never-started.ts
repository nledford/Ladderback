// Reruns the failed jobs of a CI run in which GitHub canceled a job it never
// gave a runner (decision 216, #2114; development.md §13.8). Such a job waits
// in the queue, then ends `cancelled` 15 to 20 minutes later with no runner,
// no steps and GitHub's annotation "The job was not acquired by Runner of type
// hosted even after multiple attempts"; on 2026-12-09 it happened four times
// to the macOS jobs, and each turned `main` or a pull request red until a
// person reran it. rerun-never-started.yml runs this when a CI run fails.
//
// Usage: node scripts/rerun-never-started.ts <owner/repo> <run-id> <attempt>
// with `gh` signed in (GH_TOKEN, `actions: write` and `checks: read`).
//
// It reruns (`POST …/rerun-failed-jobs`, as `gh run rerun --failed`) only when
// all of these hold, and otherwise prints why not and does nothing:
//
// - the attempt is still the run's latest, so a person's rerun isn't
//   doubled;
// - the run ended `failure`: a run a newer push or a person canceled ends
//   `cancelled`, and its queued jobs then look like dropped ones;
// - the run is the newest of its branch and event: a rerun joins ci.yml's
//   concurrency group, so rerunning a superseded pull request run would
//   cancel the newer one, and a superseded run on `main` the pending one;
// - at least one job never started and carries GitHub's not-acquired
//   annotation;
// - no other job failed for real: any other job that didn't succeed or skip
//   leaves the run to a person, but for the two required aggregates, which
//   only report their shards and fail when one was canceled (the shards are
//   judged themselves);
// - the attempt is below MAX_ATTEMPTS.
//
// A `gh` that fails fails the command, so an outage is a failed run of the
// workflow, never a rerun on a guess.

/** The attempt from which no rerun follows: three automatic reruns at most. */
export const MAX_ATTEMPTS = 4;

/** A job as the jobs API lists it, with the fields read here. */
export type Job = {
  id: number;
  name: string;
  conclusion: string | null;
  runner_name: string | null;
  steps?: readonly unknown[];
};

/** A workflow run as the runs API gives it, with the fields read here. */
export type Run = {
  id: number;
  run_attempt: number;
  conclusion: string | null;
  event: string;
  head_branch: string;
  workflow_id: number;
};

/** What the decision reads: the attempt that completed, the run now, that attempt's jobs, the newest run of the branch and event, and the annotations of the jobs that never started. */
export type Facts = {
  attempt: number;
  run: Run;
  jobs: readonly Job[];
  newestRunId: number | undefined;
  annotations: ReadonlyMap<number, readonly string[]>;
};

export type Decision = { rerun: true; jobs: string[]; reason: string } | { rerun: false; reason: string };

/**
 * A job canceled before any runner took it: no runner name ("", where a
 * skipped job has null) and no step.
 */
export function neverStarted(_job: Job): boolean {
  throw new Error("not yet");
}

export function decide(_facts: Facts): Decision {
  throw new Error("not yet");
}
