#!/usr/bin/env node
// Counts a branch's changed production lines, the size signal of
// docs/design/development.md §13.8: lines added plus removed against the merge
// base with the base ref, not counting tests, scenarios, docs, catalogs and
// fixtures, nor the inline test modules (`#[cfg(test)] mod tests { … }`) of
// the production `.rs` files it changes. Over 600, the pull request's body says
// why the change can't be split. It informs; it doesn't gate.
//
// Usage: node scripts/pr-size.ts [base-ref]   (default origin/main)
// Exit status: 0 with the count, 2 when the base ref doesn't resolve.

import { execFileSync, spawnSync } from "node:child_process";

const SIZE_SIGNAL = 600;

const NOT_PRODUCTION =
  /(^|\/)(tests?|features|docs|fixtures|testdata|ui-tests|benches|examples|contract|fakes)\/|(^|\/)tests?\.rs$|_tests?\.rs$|\.(md|ftl|feature|snap|json|toml|lock|svg|png)$/;

const INLINE_TESTS = /^#\[cfg\(test\)\]\s*\n(?:#\[[^\n]*\]\s*\n)*(?:pub(?:\([^)]*\))? )?mod \w+ \{/m;
const HUNK = /^@@ -(\d+)(?:,(\d+))? \+(\d+)(?:,(\d+))? @@/gm;
const DIGITS = /^\d+$/;
const BRACED_RENAME = /\{([^{}]*) => ([^{}]*)\}/;

/** The new path of a `git diff --numstat` path: `pre/{a => b}/post` is
 * `pre/b/post` (an empty side leaves no doubled slash), `old => new` is `new`,
 * and a path that wasn't renamed is itself. */
export function renamedPath(path: string): string {
  const braced = BRACED_RENAME.exec(path);
  if (braced !== null) {
    const before = path.slice(0, braced.index);
    const after = path.slice(braced.index + braced[0].length);
    const middle = braced[2] ?? "";
    return middle === "" ? before + after.replace(/^\//, "") : before + middle + after;
  }
  const arrow = path.indexOf(" => ");
  return arrow === -1 ? path : path.slice(arrow + 4);
}

/** Each `git diff --numstat` line whose new path is outside tests, docs and the
 * like, with its counts and its path as numstat gives it. */
function productionEntries(numstat: string): { added: string; removed: string; path: string }[] {
  const entries = [];
  for (const line of numstat.split("\n")) {
    const parts = line.split("\t");
    const [added, removed, path] = parts;
    if (parts.length !== 3 || added === undefined || removed === undefined || path === undefined) continue;
    if (NOT_PRODUCTION.test(renamedPath(path))) continue;
    entries.push({ added, removed, path });
  }
  return entries;
}

/** Lines added plus removed outside tests, scenarios, docs, catalogs and
 * fixtures, from `git diff --numstat` (binary files count nothing). */
export function productionLines(numstat: string): number {
  let total = 0;
  for (const { added, removed } of productionEntries(numstat)) {
    if (DIGITS.test(added) && DIGITS.test(removed)) total += Number(added) + Number(removed);
  }
  return total;
}

/** The 1-based line of the `#[cfg(test)]` opening a file's inline test module,
 * which runs to the file's end by convention; undefined when the file has none
 * (an out-of-line `mod tests;` doesn't count). */
export function inlineTestsStart(text: string): number | undefined {
  const match = INLINE_TESTS.exec(text);
  if (match === null) return undefined;
  let line = 1;
  for (let i = text.indexOf("\n"); i !== -1 && i < match.index; i = text.indexOf("\n", i + 1)) line++;
  return line;
}

function inside(first: number, count: number, start: number | undefined): number {
  if (start === undefined || count === 0) return 0;
  return Math.max(0, first + count - Math.max(first, start));
}

/** Changed lines of one file's `git diff -U0` inside its inline test module:
 * removed lines at or after `oldStart` in the old file, added lines at or after
 * `newStart` in the new one. */
export function inlineTestLines(diff: string, oldStart: number | undefined, newStart: number | undefined): number {
  let total = 0;
  for (const m of diff.matchAll(HUNK)) {
    const oldFirst = Number(m[1]);
    const oldCount = m[2] === undefined ? 1 : Number(m[2]);
    const newFirst = Number(m[3]);
    const newCount = m[4] === undefined ? 1 : Number(m[4]);
    total += inside(oldFirst, oldCount, oldStart) + inside(newFirst, newCount, newStart);
  }
  return total;
}

function git(...args: string[]): string {
  return execFileSync("git", args, { encoding: "utf8", maxBuffer: 1 << 30 });
}

/** A file's text at a commit, or undefined when it doesn't exist there. */
function show(commit: string, path: string): string | undefined {
  const run = spawnSync("git", ["show", `${commit}:${path}`], { encoding: "utf8", maxBuffer: 1 << 30 });
  return run.status === 0 ? run.stdout : undefined;
}

function main(args: string[]): void {
  const base = args[0] ?? "origin/main";
  const resolved = spawnSync("git", ["merge-base", base, "HEAD"], { encoding: "utf8" });
  if (resolved.status !== 0) {
    process.stderr.write(`pr-size: no merge base between "${base}" and HEAD: ${resolved.stderr.trim()}\n`);
    process.exit(2);
  }
  const mergeBase = resolved.stdout.trim();
  const numstat = git("diff", "--numstat", `${base}...HEAD`);
  let count = productionLines(numstat);
  for (const { path } of productionEntries(numstat)) {
    // A rename has no one path to show at both commits; like the Python
    // original, its inline test lines aren't subtracted.
    if (!path.endsWith(".rs") || renamedPath(path) !== path) continue;
    const oldText = show(mergeBase, path);
    const newText = show("HEAD", path);
    const diff = git("diff", "-U0", mergeBase, "HEAD", "--", path);
    count -= inlineTestLines(
      diff,
      oldText === undefined ? undefined : inlineTestsStart(oldText),
      newText === undefined ? undefined : inlineTestsStart(newText),
    );
  }
  process.stdout.write(`pr-size: ${count} changed production lines against ${base} (merge base ${mergeBase})\n`);
  if (count > SIZE_SIGNAL) {
    process.stdout.write(
      `pr-size: over ${SIZE_SIGNAL}, so the pull request's body says why the change can't be split (development.md §13.8)\n`,
    );
  }
}

if (import.meta.main) main(process.argv.slice(2));
