// Reruns the failed jobs of a CI run in which GitHub canceled a job it never
// gave a runner (decision 216, #2114; development.md §13.8). Such a job waits
// in the queue, then ends `cancelled` 15 to 25 minutes later with no runner,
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
//   cancel the newer one; on `main`, where each commit has a group of its
//   own, a superseded run's jobs would save their caches after the newer
//   run's, and `cache-prune` keeps the newest save (checked again just
//   before the rerun);
// - at least one job never started and carries GitHub's not-acquired
//   annotation;
// - no other job failed for real: any other job that didn't succeed or skip
//   leaves the run to a person, but for the two required aggregates when one
//   of their own shards was dropped: they only report their shards and fail
//   when one was canceled (the shards are judged themselves);
// - the attempt is below MAX_ATTEMPTS.
//
// A `gh` that fails fails the command, so an outage is a failed run of the
// workflow, never a rerun on a guess.

import { spawnSync } from "node:child_process";
import { realpathSync } from "node:fs";
import { pathToFileURL } from "node:url";

/** The attempt from which no rerun follows: three automatic reruns at most. */
const MAX_ATTEMPTS = 4;

/** The start of the annotation GitHub puts on a job it dropped unstarted. */
const NOT_ACQUIRED = "The job was not acquired by Runner";

// The required checks in ci.yml that only report their shards' results
// (`ui` and `mutants`), each with the start of its shards' names: one fails
// whenever a shard was canceled, a dropped one too, so it is excused only when
// one of its own shards was dropped (for `mutants`, the shards' plan,
// `Mutation testing (plan)`, too). Their names are required by the ruleset,
// so they don't change (development.md §13.8).
const AGGREGATES: ReadonlyMap<string, string> = new Map([
  ["UI journeys (Chromium, axe-core, keyboard)", "UI journeys ("],
  ["Mutation testing (changed code)", "Mutation testing ("],
]);

const PASSED: ReadonlySet<string | null> = new Set(["success", "skipped"]);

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
export function neverStarted(job: Job): boolean {
  return job.conclusion === "cancelled" && !job.runner_name && (job.steps ?? []).length === 0;
}

export function decide({ attempt, run, jobs, newestRunId, annotations }: Facts): Decision {
  if (run.run_attempt !== attempt) {
    return { rerun: false, reason: `the run is at attempt ${run.run_attempt} already, so attempt ${attempt} was rerun` };
  }
  if (run.conclusion !== "failure") {
    return { rerun: false, reason: `the run ended ${run.conclusion}: a canceled run is never rerun` };
  }
  if (newestRunId !== run.id) {
    return { rerun: false, reason: superseded(run, newestRunId) };
  }
  const dropped = jobs.filter((job) => neverStarted(job) && (annotations.get(job.id) ?? []).some((m) => m.startsWith(NOT_ACQUIRED)));
  if (dropped.length === 0) {
    return { rerun: false, reason: "no job was dropped by GitHub before it started" };
  }
  const excused = (job: Job) => {
    const shards = AGGREGATES.get(job.name);
    return shards !== undefined && dropped.some((shard) => shard.name.replace(/^Mutation jobs \/ /, "").startsWith(shards));
  };
  const failed = jobs.filter((job) => !PASSED.has(job.conclusion) && !dropped.includes(job) && !excused(job));
  if (failed.length > 0) {
    const names = failed.map((job) => `${job.name} (${job.conclusion})`).join(", ");
    return { rerun: false, reason: `other jobs failed for real, so the run is left to a person: ${names}` };
  }
  const names = dropped.map((job) => job.name);
  if (attempt >= MAX_ATTEMPTS) {
    return {
      rerun: false,
      reason: `attempt ${attempt} is the last one rerun automatically; GitHub dropped ${names.join(", ")} again`,
    };
  }
  return { rerun: true, jobs: names, reason: `GitHub dropped ${names.join(", ")} before any runner took it` };
}

function superseded(run: Run, newestRunId: number | undefined): string {
  return `run ${newestRunId} is newer on ${run.head_branch} (${run.event}), so this one is superseded`;
}

function gh(args: string[]): string {
  const result = spawnSync("gh", args, { encoding: "utf8", maxBuffer: 64 * 1024 * 1024 });
  if (result.status !== 0) {
    throw new Error(`gh ${args.join(" ")} failed (${result.status ?? result.signal}): ${result.stderr.trim()}`);
  }
  return result.stdout;
}

// `--jq '… | tojson'` prints one value per line, across every page.
function lines<T>(output: string): T[] {
  return output
    .split("\n")
    .filter((line) => line !== "")
    .map((line) => JSON.parse(line) as T);
}

function main(args: string[]): void {
  // The workflow passes the repository and the event's run id and attempt.
  const [repository, runId, attemptText] = args;
  const repo = `repos/${repository}`;
  const attempt = Number(attemptText);
  const run = JSON.parse(gh(["api", `${repo}/actions/runs/${runId}`])) as Run;
  const jobs = lines<Job>(
    gh(["api", "--paginate", `${repo}/actions/runs/${runId}/attempts/${attempt}/jobs?per_page=100`, "--jq", ".jobs[] | tojson"]),
  );
  const newest = (): number | undefined =>
    lines<number>(
      gh([
        "api",
        "--method",
        "GET",
        `${repo}/actions/workflows/${run.workflow_id}/runs`,
        "-f",
        `branch=${run.head_branch}`,
        "-f",
        `event=${run.event}`,
        "-F",
        "per_page=1",
        "--jq",
        ".workflow_runs[].id",
      ]),
    )[0];
  const annotations = new Map(
    jobs
      .filter(neverStarted)
      .map(
        (job) =>
          [
            job.id,
            lines<string>(gh(["api", "--paginate", `${repo}/check-runs/${job.id}/annotations`, "--jq", ".[].message | tojson"])),
          ] as const,
      ),
  );
  const decision = decide({ attempt, run, jobs, newestRunId: newest(), annotations });
  if (!decision.rerun) {
    process.stdout.write(`Not rerun: ${decision.reason}.\n`);
    return;
  }
  // Asked again right before the rerun, so a push that would be canceled by it
  // has one API call's time to land, not that of every annotation read
  // (decision 216).
  const newestNow = newest();
  if (newestNow !== run.id) {
    process.stdout.write(`Not rerun: ${superseded(run, newestNow)}.\n`);
    return;
  }
  gh(["api", "--method", "POST", `${repo}/actions/runs/${runId}/rerun-failed-jobs`]);
  process.stdout.write(`::notice::Reran the failed jobs of run ${runId} (attempt ${attempt}): ${decision.reason}.\n`);
}

if (process.argv[1] && import.meta.url === pathToFileURL(realpathSync(process.argv[1])).href) {
  main(process.argv.slice(2));
}
