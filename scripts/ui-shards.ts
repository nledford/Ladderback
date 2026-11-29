// Splits the @ui scenarios' feature files into CI's shards by how long each
// file took, not by count (#994). `ui-tests/cucumber.ts` reads
// `LADDERBACK_UI_SHARD` (`2/3`) and runs only the files this module gives that
// shard; every shard computes the same split from the same files, so each
// file runs in exactly one. The times are seconds per engine and file, the sum
// of its scenarios' times in a JUnit report, in `ui-tests/timings.json`, which
// `just ui-timings <run-id>` refreshes from a CI run (scripts/ui-timings.ts).
// A file the table doesn't name, as a new one, counts as the median file.

import { globSync, readFileSync } from "node:fs";
import path from "node:path";

/** Seconds per feature file, keyed by its path from the repository's root (`features/ui/header.feature`). */
export type Timings = Record<string, number>;

/** The checked-in table: one `Timings` per Playwright engine. */
export type TimingsFile = Record<string, Timings>;

/** Where the table lives, from the repository's root. */
export const TIMINGS_FILE = "ui-tests/timings.json";

/** What a file counts as when the table has no time at all. */
const FALLBACK_SECONDS = 60;

/** The shard a `LADDERBACK_UI_SHARD` value names: `2/3` is the second of three. */
export function parseShard(spec: string): { index: number; count: number } {
  const match = /^([1-9][0-9]*)\/([1-9][0-9]*)$/.exec(spec);
  const index = Number(match?.[1]);
  const count = Number(match?.[2]);
  if (!match || index > count) {
    throw new Error(`LADDERBACK_UI_SHARD is ${JSON.stringify(spec)}; it must be k/n, a shard k from 1 to n`);
  }
  return { index, count };
}

/** What a file without a time counts as: the median of the table's times. */
export function defaultSeconds(timings: Timings): number {
  const times = Object.values(timings).sort((a, b) => a - b);
  if (times.length === 0) return FALLBACK_SECONDS;
  const middle = Math.floor(times.length / 2);
  // Both are in range: `times` isn't empty.
  const upper = times[middle] ?? FALLBACK_SECONDS;
  return times.length % 2 === 1 ? upper : ((times[middle - 1] ?? upper) + upper) / 2;
}

/**
 * Splits `files` into `count` shards of about equal time: longest first, each
 * to the shard with the least time so far (the lower shard on a tie), so the
 * split depends on the files and the table alone, never on their order.
 */
export function assign(files: readonly string[], timings: Timings, count: number): string[][] {
  if (!Number.isInteger(count) || count < 1) throw new Error(`a split needs at least one shard, not ${count}`);
  const fallback = defaultSeconds(timings);
  const seconds = (file: string) => (Object.hasOwn(timings, file) ? (timings[file] ?? fallback) : fallback);
  const ordered = [...new Set(files)].sort((a, b) => seconds(b) - seconds(a) || (a < b ? -1 : a > b ? 1 : 0));
  const shards = Array.from({ length: count }, () => ({ files: [] as string[], total: 0 }));
  for (const file of ordered) {
    let least = 0;
    for (let shard = 1; shard < count; shard++) {
      if ((shards[shard]?.total ?? 0) < (shards[least]?.total ?? 0)) least = shard;
    }
    const target = shards[least];
    if (!target) continue; // `least` is below `count`
    target.files.push(file);
    target.total += seconds(file);
  }
  return shards.map((shard) => shard.files.sort());
}

/** Whether a feature file holds an @ui scenario: the tag on the feature, a rule, a scenario or an examples table. */
export function hasUiTag(text: string): boolean {
  return /^\s*(?:@\S+\s+)*@ui(?:\s|$)/m.test(text);
}

/** The feature files under `root/features` with an @ui scenario, as sorted paths from `root`. */
export function uiFeatures(root: string): string[] {
  return globSync("features/**/*.feature", { cwd: root })
    .map((file) => file.split(path.sep).join("/"))
    .filter((file) => hasUiTag(readFileSync(path.join(root, file), "utf8")))
    .sort();
}

/** The engine's table from the checked-in file; an engine it doesn't name gets an empty one. */
export function readTimings(root: string, engine: string): Timings {
  const parsed: unknown = JSON.parse(readFileSync(path.join(root, TIMINGS_FILE), "utf8"));
  if (typeof parsed !== "object" || parsed === null || Array.isArray(parsed))
    throw new Error(`${TIMINGS_FILE} isn't an object of engines`);
  const table: unknown = Object.hasOwn(parsed, engine) ? (parsed as Record<string, unknown>)[engine] : {};
  if (typeof table !== "object" || table === null || Array.isArray(table))
    throw new Error(`${TIMINGS_FILE}: ${engine} isn't an object of files`);
  const timings: Timings = {};
  for (const [file, value] of Object.entries(table)) {
    if (typeof value !== "number" || !Number.isFinite(value) || value < 0) {
      throw new Error(`${TIMINGS_FILE}: ${engine}'s ${file} is ${JSON.stringify(value)}, not a number of seconds`);
    }
    timings[file] = value;
  }
  return timings;
}

/** The feature files, from `root`, that shard `spec` of `engine`'s run holds. Fails on a shard that would hold none. */
export function shardFiles(root: string, engine: string, spec: string): string[] {
  const { index, count } = parseShard(spec);
  const files = uiFeatures(root);
  const shard = assign(files, readTimings(root, engine), count)[index - 1] ?? [];
  if (shard.length === 0) throw new Error(`shard ${spec} holds no feature file: there are ${files.length} with @ui scenarios`);
  return shard;
}
