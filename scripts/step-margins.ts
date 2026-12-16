// Reports CI's test steps that come near their time limits (#2383;
// development.md §13.8, "The `Check` jobs' test steps"). step-margins.yml
// runs it every week. It reads the jobs, every attempt's, of the CI runs of
// pushes to `main` completed in the last DAYS days (a rerun copies the jobs it
// doesn't rerun, so a job is counted once by its name and start), and in each
// `Check` leg the time of the `just test-build` and `just test` steps that
// passed or failed (a step cut off at its limit fails); one canceled or
// skipped tells nothing of its time. When the slowest run of a step on a leg
// took more than SHARE of its limit, it comments on
// the open issue labeled LABEL, or opens one, with every leg's and step's
// numbers; otherwise it prints them and does nothing. A comment the same as
// the bot's last on the issue isn't posted again.
//
// The limits are the ones ci.yml gives the steps, read from its `Check` job's
// `env` (TEST_BUILD_LIMIT_MINUTES, TEST_LIMIT_MINUTES), so a retuned limit is
// the one checked against.
//
// Usage: node scripts/step-margins.ts <owner/repo>, with `gh` signed in
// (GH_TOKEN, `actions: read` and `issues: write`). A `gh` that fails fails
// the command.

import { spawnSync } from "node:child_process";
import { readFileSync, realpathSync } from "node:fs";
import { join } from "node:path";
import { pathToFileURL } from "node:url";

/** How many days of runs of `main` are read: the week since the last check. */
export const DAYS = 7;

/** The account that posts the report with the workflow's token. */
export const BOT = "github-actions[bot]";

/** The share of its limit a step's slowest run may take before it is reported. */
export const SHARE = 0.6;

/** The label of the issue the report goes to. */
export const LABEL = "slow-ci-step";

/** The `Check` legs, by their job names (required checks: they don't change). */
export const LEGS = ["Check (ubuntu-latest)", "Check (macos-latest)"] as const;

/** The steps, by their names in ci.yml, each with the `env` key of its limit. */
export const STEPS = [
  { name: "just test-build", limit: "TEST_BUILD_LIMIT_MINUTES" },
  { name: "just test", limit: "TEST_LIMIT_MINUTES" },
] as const;

/** A step as the jobs API lists it, with the fields read here. */
export type Step = { name: string; conclusion: string | null; started_at: string | null; completed_at: string | null };

/** A job as the jobs API lists it, with the fields read here. */
export type Job = { name: string; html_url: string; started_at?: string | null; steps?: Step[] };

/** The jobs once each: a rerun's attempt lists again, unchanged, the jobs it didn't rerun. */
export function distinct(jobs: Job[]): Job[] {
  const seen = new Set<string>();
  return jobs.filter((job) => {
    const key = `${job.name}\n${job.started_at ?? job.html_url}`;
    if (seen.has(key)) {
      return false;
    }
    seen.add(key);
    return true;
  });
}

/** One leg's step over the runs read. */
export type Margin = {
  leg: string;
  step: string;
  limitMinutes: number;
  runs: number;
  medianMinutes: number;
  slowest: { minutes: number; url: string };
};

/** The limit of each step, in minutes, from ci.yml's text. Fails naming a limit it can't find. */
export function limits(workflow: string): Map<string, number> {
  const found = new Map<string, number>();
  for (const step of STEPS) {
    const match = new RegExp(`^\\s+${step.limit}: (\\d+)$`, "m").exec(workflow);
    if (!match?.[1]) {
      throw new Error(`ci.yml sets no ${step.limit}, the limit of the \`${step.name}\` step`);
    }
    found.set(step.name, Number(match[1]));
  }
  return found;
}

/** A step's minutes, when it ran to an end that says how long it takes. */
function minutes(step: Step): number | undefined {
  if (step.conclusion !== "success" && step.conclusion !== "failure") {
    return undefined;
  }
  if (!step.started_at || !step.completed_at) {
    return undefined;
  }
  return (Date.parse(step.completed_at) - Date.parse(step.started_at)) / 60_000;
}

function median(sorted: number[]): number {
  const middle = Math.floor(sorted.length / 2);
  return sorted.length % 2 === 1 ? (sorted[middle] ?? 0) : ((sorted[middle - 1] ?? 0) + (sorted[middle] ?? 0)) / 2;
}

/** Every leg's step that ran in at least one of the runs' jobs, legs first, in LEGS and STEPS order. */
export function margins(jobs: Job[], limitMinutes: Map<string, number>): Margin[] {
  const found: Margin[] = [];
  for (const leg of LEGS) {
    for (const { name } of STEPS) {
      const times = jobs
        .filter((job) => job.name === leg)
        .flatMap((job) =>
          (job.steps ?? [])
            .filter((step) => step.name === name)
            .flatMap((step) => {
              const taken = minutes(step);
              return taken === undefined ? [] : [{ minutes: taken, url: job.html_url }];
            }),
        );
      const slowest = times.reduce<{ minutes: number; url: string } | undefined>(
        (most, time) => (most === undefined || time.minutes > most.minutes ? time : most),
        undefined,
      );
      if (slowest === undefined) {
        continue;
      }
      found.push({
        leg,
        step: name,
        limitMinutes: limitMinutes.get(name) ?? 0,
        runs: times.length,
        medianMinutes: median(times.map((time) => time.minutes).sort((a, b) => a - b)),
        slowest,
      });
    }
  }
  return found;
}

/** Whether a step's slowest run took more than SHARE of its limit. */
export function near(margin: Margin): boolean {
  return margin.slowest.minutes > SHARE * margin.limitMinutes;
}

const tenths = (value: number): string => value.toFixed(1);

/** The report: why it was written, then a row for each leg's step, the ones near their limits marked. */
export function report(found: Margin[], runs: number): string {
  const rows = found.map(
    (margin) =>
      `| ${margin.leg} | \`${margin.step}\` | ${margin.runs} | ${tenths(margin.medianMinutes)} min | [${tenths(margin.slowest.minutes)} min](${margin.slowest.url}) | ${margin.limitMinutes} min | ${Math.round((100 * margin.slowest.minutes) / margin.limitMinutes)}%${near(margin) ? " **over 60%**" : ""} |`,
  );
  return [
    `The weekly check of CI's test steps (step-margins.yml) read the ${runs} CI runs of \`main\` completed in the last ${DAYS} days, every attempt. A step whose slowest run took more than ${100 * SHARE}% of its limit is marked: a slow runner can cut it off and stop the merge train.`,
    "",
    "| Leg | Step | Runs | Median | Slowest | Limit | Slowest of limit |",
    "|---|---|---|---|---|---|---|",
    ...rows,
    "",
    "What to do, and where each limit comes from: [development.md §13.8](https://github.com/nledford/Ladderback/blob/main/docs/design/development.md#138-pull-requests-and-merging), \"The `Check` jobs' test steps\". Make the step's work shorter or split it; a limit is raised only from a new measurement by that rule, never to fit a slow run.",
  ].join("\n");
}

/** Runs `gh`; a read the API answers with a 5xx is tried again, up to 3 times in all (a week's job lists drew HTTP 502s). */
function gh(args: string[]): string {
  const read = !args.includes("POST");
  let result = spawnSync("gh", args, { encoding: "utf8", maxBuffer: 64 * 1024 * 1024 });
  for (let attempt = 1; attempt < 3 && read && result.status !== 0 && /HTTP 5\d\d/.test(result.stderr); attempt++) {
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

/** Creates LABEL unless the repository has it: a new issue's label must exist. */
function ensureLabel(repo: string): void {
  const found = spawnSync("gh", ["api", `${repo}/labels/${LABEL}`, "--jq", ".name"], { encoding: "utf8" });
  if (found.status === 0) {
    return;
  }
  if (!found.stderr.includes("HTTP 404")) {
    throw new Error(`gh api ${repo}/labels/${LABEL} failed (${found.status ?? found.signal}): ${found.stderr.trim()}`);
  }
  gh([
    "api",
    "--method",
    "POST",
    `${repo}/labels`,
    "-f",
    `name=${LABEL}`,
    "-f",
    "color=d93f0b",
    "-f",
    "description=A CI step's slowest recent run is near its time limit (step-margins.yml)",
  ]);
}

function main(args: string[]): void {
  const [repository] = args;
  if (!repository) {
    throw new Error("usage: node scripts/step-margins.ts <owner/repo>");
  }
  const repo = `repos/${repository}`;
  const limitMinutes = limits(readFileSync(join(import.meta.dirname, "..", ".github", "workflows", "ci.yml"), "utf8"));
  const since = new Date(Date.now() - DAYS * 86_400_000).toISOString().slice(0, 10);
  const runIds = lines<number>(
    gh([
      "api",
      "--paginate",
      "--method",
      "GET",
      `${repo}/actions/workflows/ci.yml/runs`,
      "-f",
      "branch=main",
      "-f",
      "event=push",
      "-f",
      "status=completed",
      "-f",
      `created=>=${since}`,
      "-F",
      "per_page=100",
      "--jq",
      ".workflow_runs[].id",
    ]),
  );
  // `filter=all`: the default, `latest`, drops an attempt once its run is rerun.
  const jobs = distinct(
    runIds.flatMap((id) =>
      lines<Job>(gh(["api", "--paginate", `${repo}/actions/runs/${id}/jobs?per_page=100&filter=all`, "--jq", ".jobs[] | tojson"])),
    ),
  );
  const found = margins(jobs, limitMinutes);
  const body = report(found, runIds.length);
  if (!found.some(near)) {
    process.stdout.write(`No test step's slowest run took more than ${100 * SHARE}% of its limit.\n\n${body}\n`);
    return;
  }
  const open = lines<number>(
    gh([
      "api",
      "--method",
      "GET",
      `${repo}/issues`,
      "-f",
      "state=open",
      "-f",
      `labels=${LABEL}`,
      "--jq",
      ".[] | select(.pull_request == null) | .number",
    ]),
  )[0];
  if (open !== undefined) {
    const last = lines<string>(
      gh([
        "api",
        "--paginate",
        `${repo}/issues/${open}/comments?per_page=100`,
        "--jq",
        `.[] | select(.user.login == "${BOT}") | .body | tojson`,
      ]),
    ).at(-1);
    if (last === body) {
      process.stdout.write(`::warning::A test step is near its limit; issue #${open}'s last comment already says so.\n\n${body}\n`);
      return;
    }
    const url = gh(["api", "--method", "POST", `${repo}/issues/${open}/comments`, "-f", `body=${body}`, "--jq", ".html_url"]);
    process.stdout.write(`::warning::A test step is near its limit; commented on ${url.trim()}\n`);
    return;
  }
  ensureLabel(repo);
  const url = gh([
    "api",
    "--method",
    "POST",
    `${repo}/issues`,
    "-f",
    "title=A CI test step is near its time limit",
    "-f",
    `body=${body}`,
    "-f",
    `labels[]=${LABEL}`,
    "--jq",
    ".html_url",
  ]);
  process.stdout.write(`::warning::A test step is near its limit; opened ${url.trim()}\n`);
}

if (process.argv[1] && import.meta.url === pathToFileURL(realpathSync(process.argv[1])).href) {
  main(process.argv.slice(2));
}
