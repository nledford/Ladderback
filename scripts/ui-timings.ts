// Refreshes one engine's table in ui-tests/timings.json, the times the UI
// shards are split by (scripts/ui-shards.ts), from the JUnit reports of a run
// of every shard: `node scripts/ui-timings.ts <engine> <junit.xml>...`. `just
// ui-timings <run-id>` downloads a CI run's reports and runs this once per
// engine. A file's time is the sum of its scenarios' times. cucumber-js's
// JUnit report names a scenario's feature by its title, not its path
// (`classname`), so the titles are read from features/ and must be unique; a
// title no file has (a feature renamed since the run) is dropped, and a file
// the reports don't time is listed, as the shards count it as the median.

import { readFileSync, realpathSync, writeFileSync } from "node:fs";
import path from "node:path";
import { pathToFileURL } from "node:url";

import { TIMINGS_FILE, type Timings, uiFeatures } from "./ui-shards.ts";

/** A scenario of a JUnit report: its feature's title and its time in seconds. */
export interface JUnitCase {
  feature: string;
  seconds: number;
}

const ENTITIES: Record<string, string> = { amp: "&", lt: "<", gt: ">", quot: '"', apos: "'" };

function unescapeXml(text: string): string {
  return text.replace(/&(?:#x([0-9a-fA-F]+)|#([0-9]+)|(amp|lt|gt|quot|apos));/g, (whole, hex, dec, name) => {
    if (hex) return String.fromCodePoint(Number.parseInt(hex, 16));
    if (dec) return String.fromCodePoint(Number.parseInt(dec, 10));
    return ENTITIES[name] ?? whole;
  });
}

/** The scenarios of a cucumber-js JUnit report: each `<testcase>` with a `classname` (a run hook's has none), outside the captured output. Its formatter (xmlbuilder) escapes `"` in an attribute but not `>`, so a quoted value may hold one. */
export function parseJUnit(xml: string): JUnitCase[] {
  const cases: JUnitCase[] = [];
  for (const [, attributes = ""] of xml.replace(/<!\[CDATA\[[\s\S]*?\]\]>/g, "").matchAll(/<testcase\b((?:[^>"]|"[^"]*")*)>/g)) {
    const attribute = (name: string) => new RegExp(`\\s${name}="([^"]*)"`).exec(attributes)?.[1];
    const classname = attribute("classname");
    const seconds = Number(attribute("time"));
    if (classname === undefined) continue;
    if (!Number.isFinite(seconds) || seconds < 0) throw new Error(`a testcase of ${unescapeXml(classname)} has no time`);
    cases.push({ feature: unescapeXml(classname), seconds });
  }
  return cases;
}

/** Each feature's title (its `Feature:` line), mapped to its file. Fails on a title two files share. */
export function featureTitles(root: string, files: readonly string[]): Map<string, string> {
  const titles = new Map<string, string>();
  for (const file of files) {
    const title = /^\s*Feature:\s*(.*?)\s*$/m.exec(readFileSync(path.join(root, file), "utf8"))?.[1];
    if (title === undefined) throw new Error(`${file} has no Feature: line`);
    const other = titles.get(title);
    if (other !== undefined) throw new Error(`${other} and ${file} share the title "${title}", which a JUnit report can't tell apart`);
    titles.set(title, file);
  }
  return titles;
}

/** Seconds per file, whole and at least one, from the reports' scenarios; the titles no file has, apart. */
export function measure(cases: readonly JUnitCase[], titles: ReadonlyMap<string, string>): { timings: Timings; unknown: string[] } {
  const sums = new Map<string, number>();
  const unknown = new Set<string>();
  for (const { feature, seconds } of cases) {
    const file = titles.get(feature);
    if (file === undefined) unknown.add(feature);
    else sums.set(file, (sums.get(file) ?? 0) + seconds);
  }
  const timings: Timings = {};
  for (const file of [...sums.keys()].sort()) timings[file] = Math.max(1, Math.round(sums.get(file) ?? 0));
  return { timings, unknown: [...unknown].sort() };
}

/** The table file with `engine`'s timings replaced, the engines in order, as written. */
export function updated(current: string, engine: string, timings: Timings): string {
  const parsed: unknown = JSON.parse(current);
  if (typeof parsed !== "object" || parsed === null || Array.isArray(parsed))
    throw new Error(`${TIMINGS_FILE} isn't an object of engines`);
  const table: Record<string, unknown> = { ...parsed, [engine]: timings };
  const sorted = Object.fromEntries(
    Object.keys(table)
      .sort()
      .map((key) => [key, table[key]]),
  );
  return `${JSON.stringify(sorted, null, 2)}\n`;
}

// Run as a script, not imported (the real path: `import.meta.url` is one).
if (process.argv[1] && import.meta.url === pathToFileURL(realpathSync(process.argv[1])).href) {
  const root = path.resolve(import.meta.dirname, "..");
  const [engine, ...reports] = process.argv.slice(2);
  if (!engine || !["chromium", "firefox", "webkit"].includes(engine) || reports.length === 0) {
    console.error("usage: node scripts/ui-timings.ts <chromium|firefox|webkit> <junit.xml>...");
    process.exit(2);
  }
  const files = uiFeatures(root);
  const cases = reports.flatMap((report) => parseJUnit(readFileSync(report, "utf8")));
  const { timings, unknown } = measure(cases, featureTitles(root, files));
  for (const title of unknown) console.error(`ui-timings: no feature file is titled "${title}"; its scenarios are left out`);
  const untimed = files.filter((file) => !Object.hasOwn(timings, file));
  for (const file of untimed) console.error(`ui-timings: ${engine} has no time for ${file}; the shards count it as the median`);
  const target = path.join(root, TIMINGS_FILE);
  writeFileSync(target, updated(readFileSync(target, "utf8"), engine, timings));
  const total = Object.values(timings).reduce((sum, seconds) => sum + seconds, 0);
  console.log(`ui-timings: ${engine}: ${Object.keys(timings).length} files, ${Math.round(total / 60)} min of scenarios`);
}
