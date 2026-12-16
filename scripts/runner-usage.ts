// Reports how full the repository's pool of GitHub-hosted runners was over the
// last DAYS days (decision 233): the most jobs running at once, all of them
// and the macOS ones; the hours the pool spent at GitHub Free's cap of CAP
// jobs; and how long Linux jobs queued for a runner, by how many jobs were
// running when each was queued. step-margins.yml runs it every week, beside
// scripts/step-margins.ts. It only reads: it prints the report, adds it to the
// run's summary, and opens and comments on nothing.
//
// Every completed run of every workflow is read, every attempt of each
// (`filter=all`). A rerun's attempt lists again the jobs it didn't rerun,
// with their first start and end and sometimes a new ID, so a job is counted
// once by its run, name, start and end (`distinct`). The CI audit of
// 2026-12-16 skipped that step and counted up to 57 jobs at once; deduplicated,
// the most was 20. A count over CAP or MAC_CAP can't happen on GitHub Free, so
// the report calls it a counting error and the command fails.
//
// A job that never got a runner (skipped, or canceled while queued) has no
// runner name and takes no place in the pool. A run created before the window
// isn't read, so the first hours of the window undercount.
//
// Usage: node scripts/runner-usage.ts <owner/repo>, with `gh` signed in
// (GH_TOKEN, `actions: read`). A `gh` that fails fails the command.

import { spawnSync } from "node:child_process";
import { appendFileSync, realpathSync } from "node:fs";
import { pathToFileURL } from "node:url";

/** How many days of runs are read: the week since the last report. */
export const DAYS = 7;

/** GitHub Free's limit of jobs at once on hosted runners, across the account. */
export const CAP = 20;

/** GitHub Free's limit of macOS jobs at once. */
export const MAC_CAP = 5;

/** The bands of jobs running at once that Linux queue times are grouped by: each band's lowest count. */
export const BANDS = [0, 5, 10, 15, 20] as const;

/** A job as the jobs API lists it, with the fields read here. */
export type Job = {
  run_id: number;
  name: string;
  labels: string[];
  runner_name: string | null;
  created_at: string;
  started_at: string | null;
  completed_at: string | null;
};

/** A job that held a runner, with its times in milliseconds. */
export type Held = { macos: boolean; queued: number; started: number; ended: number };

/** The jobs that held a runner, once each: an attempt lists again, unchanged, the jobs it didn't rerun. */
export function distinct(jobs: Job[]): Held[] {
  const seen = new Set<string>();
  const held: Held[] = [];
  for (const job of jobs) {
    if (!job.runner_name || !job.started_at || !job.completed_at) {
      continue;
    }
    const key = `${job.run_id}\n${job.name}\n${job.started_at}\n${job.completed_at}`;
    if (seen.has(key)) {
      continue;
    }
    seen.add(key);
    const started = Date.parse(job.started_at);
    held.push({
      macos: job.labels.some((label) => label.startsWith("macos")),
      // A job queued after it started is a clock's rounding: no wait.
      queued: Math.min(Date.parse(job.created_at), started),
      started,
      ended: Date.parse(job.completed_at),
    });
  }
  return held;
}

/** What the week's jobs say about the pool. */
export type Usage = {
  jobs: number;
  peak: number;
  macPeak: number;
  hoursAtCap: number;
  /** Per band in BANDS order: how many Linux jobs were queued in it, and their wait's median and 90th percentile, in minutes. */
  queue: { from: number; jobs: number; p50: number; p90: number }[];
};

/** The value at quantile `q` of sorted values, nearest rank; 0 for none. */
function quantile(sorted: number[], q: number): number {
  if (sorted.length === 0) {
    return 0;
  }
  return sorted[Math.min(sorted.length - 1, Math.ceil(q * sorted.length) - 1)] ?? 0;
}

/** Sweeps the jobs' starts and ends in time order. A job that ends at the moment another starts has left first. */
export function usage(held: Held[]): Usage {
  const events = held
    .flatMap((job) => [
      { at: job.started, step: 1, macos: job.macos },
      { at: job.ended, step: -1, macos: job.macos },
    ])
    .sort((a, b) => a.at - b.at || a.step - b.step);
  let running = 0;
  let mac = 0;
  let peak = 0;
  let macPeak = 0;
  let atCapSince: number | undefined;
  let msAtCap = 0;
  // The count of jobs running from each event's moment, to place a queued job in its band.
  const timeline: { at: number; running: number }[] = [];
  for (const event of events) {
    running += event.step;
    if (event.macos) {
      mac += event.step;
    }
    peak = Math.max(peak, running);
    macPeak = Math.max(macPeak, mac);
    if (running >= CAP && atCapSince === undefined) {
      atCapSince = event.at;
    } else if (running < CAP && atCapSince !== undefined) {
      msAtCap += event.at - atCapSince;
      atCapSince = undefined;
    }
    timeline.push({ at: event.at, running });
  }
  const runningAt = (at: number): number => {
    // The count after the last event before `at`: a job queued at the moment
    // others start (itself, when it waited not at all) doesn't count them.
    let low = 0;
    let high = timeline.length - 1;
    let found = 0;
    while (low <= high) {
      const middle = (low + high) >> 1;
      const point = timeline[middle];
      if (point && point.at < at) {
        found = point.running;
        low = middle + 1;
      } else {
        high = middle - 1;
      }
    }
    return found;
  };
  const waits = BANDS.map(() => [] as number[]);
  for (const job of held) {
    if (job.macos) {
      continue;
    }
    const count = runningAt(job.queued);
    const band = BANDS.findLastIndex((from) => count >= from);
    waits[band]?.push((job.started - job.queued) / 60_000);
  }
  return {
    jobs: held.length,
    peak,
    macPeak,
    hoursAtCap: msAtCap / 3_600_000,
    queue: BANDS.map((from, i) => {
      const sorted = (waits[i] ?? []).sort((a, b) => a - b);
      return { from, jobs: sorted.length, p50: quantile(sorted, 0.5), p90: quantile(sorted, 0.9) };
    }),
  };
}

/** Counts no GitHub Free account can reach, each a sentence naming it; none when the counting holds. */
export function countingErrors(found: Usage): string[] {
  const errors: string[] = [];
  if (found.peak > CAP) {
    errors.push(`${found.peak} jobs ran at once, over GitHub Free's cap of ${CAP}: a job was counted twice.`);
  }
  if (found.macPeak > MAC_CAP) {
    errors.push(`${found.macPeak} macOS jobs ran at once, over GitHub Free's cap of ${MAC_CAP}: a job was counted twice.`);
  }
  return errors;
}

const tenths = (value: number): string => value.toFixed(1);

/** The report, in Markdown. */
export function report(found: Usage, runs: number): string {
  const band = (from: number): string => (from === BANDS.at(-1) ? `${from} or more` : `${from} to ${from + 4}`);
  const errors = countingErrors(found);
  return [
    `The weekly report of the runner pool (runner-usage.ts, decision 233) read the ${runs} completed workflow runs of the last ${DAYS} days, every attempt: ${found.jobs} jobs held a runner, each counted once.`,
    "",
    "| Measure | Value |",
    "|---|---|",
    `| Most jobs at once | ${found.peak} of ${CAP} |`,
    `| Most macOS jobs at once | ${found.macPeak} of ${MAC_CAP} |`,
    `| Hours with ${CAP} jobs running | ${tenths(found.hoursAtCap)} |`,
    "",
    "Linux jobs' wait for a runner, by the jobs running when each was queued:",
    "",
    "| Jobs running | Linux jobs | Median wait | 90th percentile |",
    "|---|---|---|---|",
    ...found.queue.map((row) => `| ${band(row.from)} | ${row.jobs} | ${tenths(row.p50)} min | ${tenths(row.p90)} min |`),
    ...(errors.length === 0 ? [] : ["", "**Counting error.**", ...errors.map((error) => `- ${error}`)]),
  ].join("\n");
}

/** Runs `gh`; a read the API answers with a 5xx is tried again, up to 3 times in all. */
function gh(args: string[]): string {
  let result = spawnSync("gh", args, { encoding: "utf8", maxBuffer: 64 * 1024 * 1024 });
  for (let attempt = 1; attempt < 3 && result.status !== 0 && /HTTP 5\d\d/.test(result.stderr); attempt++) {
    Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, 2_000 * attempt);
    result = spawnSync("gh", args, { encoding: "utf8", maxBuffer: 64 * 1024 * 1024 });
  }
  if (result.status !== 0) {
    throw new Error(
      `gh ${args.join(" ")} failed (${result.status ?? result.signal}): ${result.error?.message ?? result.stderr.trim()}`,
    );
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
  const [repository] = args;
  if (!repository) {
    throw new Error("usage: node scripts/runner-usage.ts <owner/repo>");
  }
  const repo = `repos/${repository}`;
  const since = new Date(Date.now() - DAYS * 86_400_000).toISOString().slice(0, 10);
  // A skipped run started no job, so its jobs aren't read: about a third of a
  // week's runs, and of the jobs calls under the token's 1,000 an hour.
  const runIds = lines<number>(
    gh([
      "api",
      "--paginate",
      "--method",
      "GET",
      `${repo}/actions/runs`,
      "-f",
      "status=completed",
      "-f",
      `created=>=${since}`,
      "-F",
      "per_page=100",
      "--jq",
      '.workflow_runs[] | select(.conclusion != "skipped") | .id',
    ]),
  );
  const held = distinct(
    runIds.flatMap((id) =>
      lines<Job>(gh(["api", "--paginate", `${repo}/actions/runs/${id}/jobs?per_page=100&filter=all`, "--jq", ".jobs[] | tojson"])),
    ),
  );
  const found = usage(held);
  const body = report(found, runIds.length);
  process.stdout.write(`${body}\n`);
  if (process.env.GITHUB_STEP_SUMMARY) {
    appendFileSync(process.env.GITHUB_STEP_SUMMARY, `${body}\n`);
  }
  const errors = countingErrors(found);
  for (const error of errors) {
    process.stdout.write(`::error title=Runner usage::${error}\n`);
  }
  if (errors.length > 0) {
    process.exitCode = 1;
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(realpathSync(process.argv[1])).href) {
  main(process.argv.slice(2));
}
