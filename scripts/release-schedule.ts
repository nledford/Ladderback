// Scheduled release gate (#2481). A checked head is pinned for checkout: a
// newer commit must never ride along without its own successful push CI.
import { execFileSync, spawnSync } from "node:child_process";
import { appendFileSync } from "node:fs";
import { pathToFileURL } from "node:url";

/** How long the gate waits for main's running push CI. */
const WATCH_MINUTES = 150;

export interface ReleaseGatePorts {
  head(): Promise<string>;
  releasePr(): Promise<number | undefined>;
  ci(head: string): Promise<{ id: number; conclusion: string | null } | undefined>;
  watch(id: number): Promise<boolean>;
}

export async function releaseGate(ports: ReleaseGatePorts): Promise<{ head?: string; reason?: string }> {
  for (;;) {
    const pr = await ports.releasePr();
    if (pr !== undefined) return { reason: `Release PR #${pr} is already open; it was left unchanged.` };
    const head = await ports.head();
    const run = await ports.ci(head);
    let reason: string | undefined;
    if (!run) reason = `No push CI run was found for main at ${head}.`;
    else if (run.conclusion === null) {
      if (!(await ports.watch(run.id))) reason = `CI run ${run.id} failed or did not finish within ${WATCH_MINUTES} minutes.`;
    } else if (run.conclusion !== "success") {
      reason = `CI run ${run.id} concluded ${run.conclusion}.`;
    }
    if ((await ports.head()) !== head) continue;
    if (reason) return { reason };
    const opened = await ports.releasePr();
    if (opened !== undefined) return { reason: `Release PR #${opened} is already open; it was left unchanged.` };
    return { head };
  }
}

function gh(...args: string[]): string {
  return execFileSync("gh", args, { encoding: "utf8" }).trim();
}

async function main(): Promise<void> {
  const repo = process.env.GITHUB_REPOSITORY;
  const output = process.env.GITHUB_OUTPUT;
  if (!repo || !output) throw new Error("GITHUB_REPOSITORY and GITHUB_OUTPUT are required");
  const ports: ReleaseGatePorts = {
    head: async () => gh("api", `repos/${repo}/commits/main`, "--jq", ".sha"),
    releasePr: async () => {
      const prs: { number: number; headRefName: string; isCrossRepository: boolean }[] = JSON.parse(
        gh(
          "pr",
          "list",
          "--repo",
          repo,
          "--state",
          "open",
          "--base",
          "main",
          "--limit",
          "1000",
          "--json",
          "number,headRefName,isCrossRepository",
        ),
      );
      return prs.find((pr) => !pr.isCrossRepository && pr.headRefName.startsWith("release-plz-"))?.number;
    },
    ci: async (head) => {
      const runs: { databaseId: number; conclusion: string }[] = JSON.parse(
        gh(
          "run",
          "list",
          "--repo",
          repo,
          "--workflow",
          "CI",
          "--branch",
          "main",
          "--event",
          "push",
          "--commit",
          head,
          "--limit",
          "1",
          "--json",
          "databaseId,conclusion",
        ),
      );
      const run = runs[0];
      return run ? { id: run.databaseId, conclusion: run.conclusion || null } : undefined;
    },
    // Node's own limit, not coreutils' `timeout`, which macOS before 27.2 lacks.
    watch: async (id) =>
      spawnSync("gh", ["run", "watch", String(id), "--repo", repo, "--exit-status"], {
        stdio: "inherit",
        timeout: WATCH_MINUTES * 60_000,
      }).status === 0,
  };
  let result: { head?: string; reason?: string };
  if (process.argv[2] === "--recheck") {
    const pr = await ports.releasePr();
    if (pr !== undefined) result = { reason: `Release PR #${pr} is already open; it was left unchanged.` };
    else if ((await ports.head()) !== process.env.CHECKED_HEAD) result = { reason: "Main advanced after its CI was checked." };
    else result = { head: process.env.CHECKED_HEAD };
  } else {
    result = await releaseGate(ports);
  }
  if (result.reason) {
    console.log(`::notice::${result.reason}`);
    appendFileSync(output, `reason=${result.reason}\n`);
  } else {
    appendFileSync(output, `head=${result.head}\n`);
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  main().catch((error: unknown) => {
    console.error(error);
    process.exitCode = 1;
  });
}
