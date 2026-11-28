// Runs only the @ui scenarios from the shared features/ folder. The Rust
// runners skip @ui, and this runner skips everything else (§13.2). cucumber-js
// finds only a .js, .cjs, .mjs, .json or YAML config by itself, not a .ts
// one, so every call names this file: `--config cucumber.ts` (the Justfile,
// package.json and scripts/red-first.ts).

import path from "node:path";

import type { IConfiguration } from "@cucumber/cucumber/api";

import { shardFiles } from "../scripts/ui-shards.ts";

// Each worker runs a browser and a debug daemon, so past a few they only take
// cores from one another (6 already lost a scenario to focus timing); the cap
// stops a typo such as 30 for 3 from starting dozens.
const MAX_WORKERS = 16;

/** How many scenarios run at once: `LADDERBACK_UI_WORKERS`, 3 when unset or
 *  empty, as `LADDERBACK_UI_BROWSER` is read. Each worker is a thread with its
 *  own browser and shared daemon (`support/world.ts`), and each scenario that
 *  starts a daemon of its own gives it its own scratch folder and port, so
 *  workers share nothing but the binary, the built UI and the fixture
 *  repository, which they only read. 1 runs the scenarios in cucumber-js's own
 *  thread, one at a time, as before workers. */
function workers(): number {
  const value = process.env.LADDERBACK_UI_WORKERS || "3";
  const count = /^[1-9][0-9]*$/.test(value) ? Number(value) : Number.NaN;
  if (!(count <= MAX_WORKERS)) {
    throw new Error(`LADDERBACK_UI_WORKERS is ${JSON.stringify(value)}; it must be a whole number from 1 to ${MAX_WORKERS}`);
  }
  // cucumber-js's `parallel` counts worker threads, and 0 runs none.
  return count === 1 ? 0 : count;
}

/** The feature files to read: every one, or, when `LADDERBACK_UI_SHARD` names
 *  a shard (`2/3`, as CI's UI jobs set it), that shard's, split by each file's
 *  measured time in the engine `LADDERBACK_UI_BROWSER` picks
 *  (`scripts/ui-shards.ts`). Not cucumber-js's own `--shard`, which deals the
 *  scenarios out by count. Paths on the command line can't narrow the run
 *  instead: cucumber-js adds them to these. */
function paths(): string[] {
  const shard = process.env.LADDERBACK_UI_SHARD;
  if (!shard) return ["../features/**/*.feature"];
  const root = path.resolve(import.meta.dirname, "..");
  return shardFiles(root, process.env.LADDERBACK_UI_BROWSER || "chromium", shard).map((file) => `../${file}`);
}

const config: Partial<IConfiguration> = {
  paths: paths(),
  // Not `*.test.ts`: those are `node --test` files, which would run their
  // tests in cucumber-js's process (`just test-ui` runs them first).
  import: ["support/**/!(*.test).ts", "steps/**/*.ts"],
  tags: "@ui",
  strict: true,
  // cucumber-js's own JUnit formatter, beside the failed scenarios' traces
  // and screenshots (`support/world.ts`), which CI uploads when a run fails.
  format: ["progress", "junit:reports/junit.xml"],
  parallel: workers(),
};

export default config;
