// Tests for scripts/prune-cache.sh, which ci.yml's `cache-prune` job runs. A
// stand-in `gh` serves a list of cache entries (two pages, as the API pages
// them) and records the deletes, so the tests need `jq` and nothing from
// GitHub. `just lint` runs them with `node --test`.

import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { chmodSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";

const script = join(import.meta.dirname, "prune-cache.sh");

type Entry = { id: number; key: string; created_at: string };

const entry = (id: number, key: string, created_at: string): Entry => ({ id, key, created_at });

// The stand-in prints each page of `pages` for the list and, for a delete,
// appends the ID to the log, failing for the IDs in `failing`. It records the
// list's URL too, so a test can check the ref filter.
function prune(pages: Entry[][], families: string[], failing: number[] = []) {
  const dir = mkdtempSync(join(tmpdir(), "prune-cache-"));
  try {
    const gh = join(dir, "gh");
    const log = join(dir, "log");
    writeFileSync(
      gh,
      `#!/usr/bin/env bash
if [ "$2" = "--paginate" ]; then
  echo "list $3" >> "${log}"
  cat "${join(dir, "pages")}"
elif [ "$2" = "--method" ] && [ "$3" = "DELETE" ]; then
  id="\${4##*/}"
  case " ${failing.join(" ")} " in *" $id "*) exit 1 ;; esac
  echo "delete $id" >> "${log}"
else
  echo "unexpected gh call: $*" >&2
  exit 3
fi
`,
    );
    chmodSync(gh, 0o755);
    writeFileSync(join(dir, "pages"), pages.map((p) => JSON.stringify({ total_count: 0, actions_caches: p })).join("\n"));
    writeFileSync(log, "");
    const result = spawnSync("bash", [script, ...families], {
      encoding: "utf8",
      env: { ...process.env, PATH: `${dir}:${process.env.PATH}`, GITHUB_REPOSITORY: "owner/repo" },
    });
    const lines = readFileSync(log, "utf8").split("\n").filter(Boolean);
    return {
      status: result.status,
      stdout: result.stdout,
      listed: lines.filter((l) => l.startsWith("list ")).map((l) => l.slice(5)),
      deleted: lines.filter((l) => l.startsWith("delete ")).map((l) => Number(l.slice(7))),
    };
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

const linux = "^linux-x64-mbx-v[0-9]+-target-rust-";

test("it keeps the newest entry of a family and deletes the rest, whichever page they are on", () => {
  const result = prune(
    [
      [
        entry(1, "linux-x64-mbx-v1-target-rust-aaa-1", "2026-11-15T10:00:00Z"),
        entry(3, "linux-x64-mbx-v1-target-rust-aaa-3", "2026-11-15T12:00:00Z"),
      ],
      [entry(2, "linux-x64-mbx-v1-target-rust-aaa-2", "2026-11-15T11:00:00Z")],
    ],
    [linux],
  );
  assert.equal(result.status, 0);
  assert.deepEqual(result.deleted.sort(), [1, 2]);
});

test("it lists only the entries of the default branch", () => {
  const result = prune([[entry(1, "a", "2026-11-15T10:00:00Z")]], ["^a$"]);
  assert.deepEqual(result.listed, ["repos/owner/repo/actions/caches?ref=refs/heads/main&per_page=100"]);
});

test("a family of one entry is left alone, and so is an empty one", () => {
  const result = prune([[entry(1, "linux-x64-mbx-v1-target-rust-aaa-1", "2026-11-15T10:00:00Z")]], [linux, "^nothing-"]);
  assert.equal(result.status, 0);
  assert.deepEqual(result.deleted, []);
});

test("an entry outside every family is never deleted", () => {
  const result = prune(
    [
      [
        entry(1, "linux-x64-mbx-v1-target-rust-aaa-1", "2026-11-15T10:00:00Z"),
        entry(2, "linux-x64-mbx-v1-target-rust-aaa-2", "2026-11-15T11:00:00Z"),
        entry(3, "darwin-arm64-mbx-v1-target-rust-bbb-1", "2026-11-15T09:00:00Z"),
        entry(4, "linux-x64-mbx-v1-wasm-target-rust-aaa-1", "2026-11-15T09:00:00Z"),
        entry(5, "unrelated", "2026-11-14T09:00:00Z"),
      ],
    ],
    [linux],
  );
  assert.deepEqual(result.deleted, [1]);
});

test("each family keeps its own newest entry", () => {
  const result = prune(
    [
      [
        entry(1, "playwright-chromium-Linux-h1", "2026-11-14T10:00:00Z"),
        entry(2, "playwright-chromium-Linux-h2", "2026-11-15T10:00:00Z"),
        entry(3, "playwright-chromium-firefox-webkit-Linux-h1", "2026-11-14T10:00:00Z"),
        entry(4, "playwright-chromium-firefox-webkit-Linux-h2", "2026-11-13T10:00:00Z"),
      ],
    ],
    ["^playwright-chromium-Linux-", "^playwright-chromium-firefox-webkit-Linux-"],
  );
  assert.deepEqual(result.deleted.sort(), [1, 4]);
});

test("entries saved in the same second go by ID, the larger being newer", () => {
  const result = prune(
    [[entry(7, "k-a", "2026-11-15T10:00:00Z"), entry(9, "k-b", "2026-11-15T10:00:00Z"), entry(8, "k-c", "2026-11-15T10:00:00Z")]],
    ["^k-"],
  );
  assert.deepEqual(result.deleted.sort(), [7, 8]);
});

test("a delete that fails is reported, fails the run, and the others still go", () => {
  const result = prune(
    [[entry(1, "k-a", "2026-11-15T10:00:00Z"), entry(2, "k-b", "2026-11-15T11:00:00Z"), entry(3, "k-c", "2026-11-15T12:00:00Z")]],
    ["^k-"],
    [1],
  );
  assert.equal(result.status, 1);
  assert.deepEqual(result.deleted, [2]);
  assert.match(result.stdout, /could not delete the cache entry k-a/);
});

test("an entry no family claims fails the run, is reported, and kept", () => {
  const result = prune([[entry(1, "k-a", "2026-11-15T10:00:00Z"), entry(2, "mystery-1", "2026-11-15T10:00:00Z")]], ["^k-"]);
  assert.equal(result.status, 1);
  assert.deepEqual(result.deleted, []);
  assert.match(result.stdout, /belong to no family.*mystery-1/);
});

test("when every entry is claimed nothing is reported", () => {
  const result = prune([[entry(1, "k-a", "2026-11-15T10:00:00Z")]], ["^k-"]);
  assert.doesNotMatch(result.stdout, /no family/);
});

test("--keep N keeps the newest N entries of the families after it, until the next --keep", () => {
  const result = prune(
    [
      [
        entry(1, "a-1", "2026-11-11T10:00:00Z"),
        entry(2, "a-2", "2026-11-12T10:00:00Z"),
        entry(3, "a-3", "2026-11-13T10:00:00Z"),
        entry(4, "b-1", "2026-11-11T10:00:00Z"),
        entry(5, "b-2", "2026-11-12T10:00:00Z"),
        entry(6, "c-1", "2026-11-11T10:00:00Z"),
        entry(7, "c-2", "2026-11-12T10:00:00Z"),
      ],
    ],
    ["^a-", "--keep", "2", "^b-", "--keep", "1", "^c-"],
  );
  assert.deepEqual(result.deleted.sort(), [1, 2, 6]);
});

test("--keep takes a positive number", () => {
  for (const bad of [[], ["x"], ["0"]]) {
    const result = prune([[]], ["--keep", ...bad, "^a-"]);
    assert.equal(result.status, 2);
  }
});

test("an entry two families match fails the run before anything is deleted", () => {
  const result = prune(
    [[entry(1, "a-1", "2026-11-11T10:00:00Z"), entry(2, "a-2", "2026-11-12T10:00:00Z"), entry(3, "ab-1", "2026-11-12T10:00:00Z")]],
    ["^a-", "^a"],
  );
  assert.equal(result.status, 2);
  assert.deepEqual(result.deleted, []);
});

test("--keep with no family after it fails", () => {
  assert.equal(prune([[]], ["^a-", "--keep", "2"]).status, 0);
  assert.equal(prune([[]], ["--keep", "2"]).status, 2);
});

// The families ci.yml's `cache-prune` job passes, read from the workflow, each
// with the keys the repository has saved or will save under it, oldest first:
// the layouts of today, and the browsers' of before the engine sets (the Rust
// builds' layouts before mbx 1.9 keyed them on a dependency digest are gone
// from main). Run through the script, every family must keep its
// newest `keep` entries and delete the others, no key may match two families, and no
// key may be left unclaimed. A family added to ci.yml without its keys here
// fails, and so does a key that stops matching.
const sha = "ec58f954cd12bc72680a8052d009fc144a0201d3";
const lock = "ba36d31e3f5625414f85eb0bf8ce7c62f0b130a58ab02a6820f8513701ede9fb";
const linuxRust = [
  "linux-x64-mbx-v1-m3634e6c8544b-target-rust-897e5912e8f5-deps-ffe972c960bfcd5f",
  "linux-x64-mbx-v1-m535898daa589-target-rust-897e5912e8f5-deps-27f441b99b8645cd",
];
const wasmRust = linuxRust.map((key) => key.replace("-v1-", "-v1-wasm-"));
const darwinRust = linuxRust.map((key) => key.replace("linux-x64", "darwin-arm64").replace("897e5912e8f5", "4a6d2236aaf2"));
const real: Record<string, { keep: number; keys: string[] }> = {
  "^linux-x64-mbx-v1-m[0-9a-f]+-target-rust-[0-9a-f]+-deps-[0-9a-f]+$": { keep: 1, keys: linuxRust },
  "^linux-x64-mbx-v1-m[0-9a-f]+-target-rust-[0-9a-f]+-deps-[0-9a-f]+-source-times$": {
    keep: 1,
    keys: linuxRust.map((key) => `${key}-source-times`),
  },
  "^linux-x64-mbx-v1-wasm-m[0-9a-f]+-target-rust-[0-9a-f]+-deps-[0-9a-f]+$": { keep: 1, keys: wasmRust },
  "^linux-x64-mbx-v1-wasm-m[0-9a-f]+-target-rust-[0-9a-f]+-deps-[0-9a-f]+-source-times$": {
    keep: 1,
    keys: wasmRust.map((key) => `${key}-source-times`),
  },
  "^darwin-arm64-mbx-v1-m[0-9a-f]+-target-rust-[0-9a-f]+-deps-[0-9a-f]+$": { keep: 1, keys: darwinRust },
  "^darwin-arm64-mbx-v1-m[0-9a-f]+-target-rust-[0-9a-f]+-deps-[0-9a-f]+-source-times$": {
    keep: 1,
    keys: darwinRust.map((key) => `${key}-source-times`),
  },
  "^trunk-tools-Linux-": { keep: 1, keys: [`trunk-tools-Linux-${lock}`, `trunk-tools-Linux-${lock.replace("a", "b")}`] },
  "^web-build-Linux-": {
    keep: 1,
    keys: [`web-build-Linux-m3459b49abe91-${sha.slice(0, 12)}`, `web-build-Linux-m3459b49abe91-${sha.slice(1, 13)}`],
  },
  "^node-cache-Linux-x64-npm-": {
    keep: 1,
    keys: [`node-cache-Linux-x64-npm-${lock}`, `node-cache-Linux-x64-npm-${lock.replace("a", "b")}`],
  },
  "^playwright-(chromium-)?Linux-": {
    keep: 1,
    keys: [`playwright-Linux-${lock}`, `playwright-chromium-Linux-${lock}`, `playwright-chromium-Linux-${lock.replace("a", "b")}`],
  },
  "^playwright-chromium-firefox-webkit-Linux-": {
    keep: 1,
    keys: [`playwright-chromium-firefox-webkit-Linux-${lock}`, `playwright-chromium-firefox-webkit-Linux-${lock.replace("a", "b")}`],
  },
  "^playwright-firefox-Linux-": {
    keep: 1,
    keys: [`playwright-firefox-Linux-${lock}`, `playwright-firefox-Linux-${lock.replace("a", "b")}`],
  },
  "^playwright-webkit-Linux-": {
    keep: 1,
    keys: [`playwright-webkit-Linux-${lock}`, `playwright-webkit-Linux-${lock.replace("a", "b")}`],
  },
  "^playwright-debs-firefox-ubuntu[0-9]+-": {
    keep: 2,
    keys: [1, 2, 3].map((id) => `playwright-debs-firefox-ubuntu26-20261214.36.1-${lock}-${id}-1`),
  },
  "^playwright-debs-webkit-ubuntu[0-9]+-": {
    keep: 2,
    keys: [1, 2, 3].map((id) => `playwright-debs-webkit-ubuntu26-20261214.36.1-${lock}-${id}-1`),
  },
  "^playwright-debs-(chromium-)?ubuntu[0-9]+-": {
    keep: 2,
    keys: [
      `playwright-debs-ubuntu26-20261111.82.6-${lock}-43741`,
      `playwright-debs-chromium-ubuntu26-20261111.82.6-${lock}-43742`,
      `playwright-debs-chromium-ubuntu26-20261111.196.1-${lock}-43743-1`,
    ],
  },
  "^playwright-debs-chromium-firefox-webkit-ubuntu[0-9]+-": {
    keep: 2,
    keys: [
      `playwright-debs-chromium-firefox-webkit-ubuntu26-20261111.82.6-${lock}-43741-1`,
      `playwright-debs-chromium-firefox-webkit-ubuntu26-20261111.196.1-${lock}-43742-1`,
      `playwright-debs-chromium-firefox-webkit-ubuntu26-20261111.196.1-${lock}-43743-1`,
    ],
  },
};

// The arguments ci.yml's `cache-prune` job passes the script, in order.
function ciArgs(): string[] {
  const workflow = readFileSync(join(import.meta.dirname, "..", ".github", "workflows", "ci.yml"), "utf8");
  const call = workflow.slice(workflow.indexOf("scripts/prune-cache.sh \\\n"));
  const block = call.slice(0, call.indexOf("env:"));
  return [...block.matchAll(/--keep \d+|--companion \S+|'([^']+)'/g)].flatMap((m) => (m[1] === undefined ? m[0].split(" ") : [m[1]]));
}

const options = ["--keep", "--companion"];

test("the families ci.yml prunes by keep the newest entries of every key layout and claim every key", () => {
  const args = ciArgs();
  const families = args.filter((a, i) => !options.includes(a) && !options.includes(args[i - 1] ?? ""));
  assert.deepEqual([...families].sort(), Object.keys(real).sort(), "ci.yml's families and this test's keys differ");

  const entries: Entry[] = [];
  const doomed: number[] = [];
  let id = 1;
  for (const family of families) {
    const layout = real[family];
    assert.ok(layout, `ci.yml prunes the family ${family}, which this test has no keys for`);
    const { keep, keys } = layout;
    // A companion (`-source-times`) is saved after its build, as mbx saves it.
    keys.forEach((key, i) => {
      entries.push(entry(id, key, `2026-11-1${i + 1}T10:00:0${key.endsWith("-source-times") ? 1 : 0}Z`));
      if (i < keys.length - keep) doomed.push(id);
      id++;
    });
  }
  const result = prune([entries], args);
  assert.equal(result.status, 0, result.stdout);
  assert.doesNotMatch(result.stdout, /no family/);
  assert.deepEqual(
    result.deleted.sort((a, b) => a - b),
    doomed,
  );
});

// mbx (1.10) saves a Rust build with its source times beside it, under the
// build's key and `-source-times`, after the build. A later push restores the
// build exactly and saves nothing, or only the source times when they were
// lost, which are then newer than the build again. Keys from main, 2026-12-18
// (#2477): the build of one manifest hash and its source times supersede
// those of the hash before, and the build must survive its newer companion.
test("the families ci.yml prunes by keep each Rust build beside its newer source times", () => {
  const builds: [older: string, newer: string][] = [
    [
      "linux-x64-mbx-v1-m3634e6c8544b-target-rust-897e5912e8f5-deps-ffe972c960bfcd5f",
      "linux-x64-mbx-v1-m535898daa589-target-rust-897e5912e8f5-deps-27f441b99b8645cd",
    ],
    [
      "linux-x64-mbx-v1-wasm-m3634e6c8544b-target-rust-897e5912e8f5-deps-ffe972c960bfcd5f",
      "linux-x64-mbx-v1-wasm-m535898daa589-target-rust-897e5912e8f5-deps-27f441b99b8645cd",
    ],
    [
      "darwin-arm64-mbx-v1-m3634e6c8544b-target-rust-4a6d2236aaf2-deps-ffe972c960bfcd5f",
      "darwin-arm64-mbx-v1-m535898daa589-target-rust-4a6d2236aaf2-deps-27f441b99b8645cd",
    ],
  ];
  const entries: Entry[] = [];
  const superseded: number[] = [];
  let id = 1;
  for (const [older, newer] of builds) {
    superseded.push(id, id + 1);
    entries.push(entry(id++, older, "2026-12-17T10:00:00Z"), entry(id++, `${older}-source-times`, "2026-12-17T10:00:01Z"));
    entries.push(entry(id++, newer, "2026-12-18T10:00:00Z"), entry(id++, `${newer}-source-times`, "2026-12-18T12:00:00Z"));
  }
  const result = prune([entries], ciArgs());
  assert.equal(result.status, 0, result.stdout);
  assert.doesNotMatch(result.stdout, /::warning/);
  assert.deepEqual(
    result.deleted.sort((a, b) => a - b),
    superseded,
  );
});

// What main held on 2026-12-18 at 19:27Z, after #2477's prune: the Linux and
// macOS source times of manifest hash m3634e6c8544b without their builds, and
// the wasm build of m535898daa589 with its source times, saved 0.2 s after it.
const linuxTimes = entry(
  12377961643,
  "linux-x64-mbx-v1-m3634e6c8544b-target-rust-897e5912e8f5-deps-ffe972c960bfcd5f-source-times",
  "2026-12-18T18:55:44.946630Z",
);
const darwinTimes = entry(
  12378285378,
  "darwin-arm64-mbx-v1-m3634e6c8544b-target-rust-4a6d2236aaf2-deps-ffe972c960bfcd5f-source-times",
  "2026-12-18T19:03:16.835126Z",
);
const wasmBuild = entry(
  12378606962,
  "linux-x64-mbx-v1-wasm-m535898daa589-target-rust-897e5912e8f5-deps-27f441b99b8645cd",
  "2026-12-18T19:10:49.700082Z",
);
const wasmTimes = entry(12378608206, `${wasmBuild.key}-source-times`, "2026-12-18T19:10:49.935206Z");
const warnings = (stdout: string) => stdout.split("\n").filter((l) => l.startsWith("::warning"));

// The next push of that digest restores no build, builds from nothing and
// saves the build, but not its source times: GitHub keeps the entry already
// under that key, so the source times are an earlier save's, and their
// restore plan no longer matches the build. Every job that restores the build
// would warn and download it twice, until the source times go and the next
// push saves them anew.
test("source times saved before their build are deleted, with a warning", () => {
  const linuxBuild = entry(12379112345, linuxTimes.key.replace(/-source-times$/, ""), "2026-12-18T19:58:02.113408Z");
  const darwinBuild = entry(12379118888, darwinTimes.key.replace(/-source-times$/, ""), "2026-12-18T20:07:41.502210Z");
  const darwinFresh = entry(12379119999, darwinTimes.key, "2026-12-18T20:07:41.502210Z");
  const result = prune([[linuxTimes, linuxBuild, wasmBuild, wasmTimes, darwinBuild, darwinFresh]], ciArgs());
  assert.equal(result.status, 0, result.stdout);
  assert.deepEqual(result.deleted, [linuxTimes.id]);
  const lines = warnings(result.stdout);
  assert.equal(lines.length, 1, result.stdout);
  assert.ok(lines[0]?.includes(`${linuxTimes.key} was saved before ${linuxBuild.key}`), result.stdout);
});

test("a family of builds that holds only source times, or nothing, warns that its build is gone and deletes the source times", () => {
  const result = prune([[linuxTimes, darwinTimes, wasmBuild, wasmTimes]], ciArgs());
  assert.equal(result.status, 0, result.stdout);
  assert.deepEqual(
    result.deleted.sort((x, y) => x - y),
    [linuxTimes.id, darwinTimes.id],
  );
  const lines = warnings(result.stdout);
  assert.equal(lines.length, 2, result.stdout);
  assert.match(lines[0] ?? "", /\^linux-x64-mbx-v1-m.* holds no entry on refs\/heads\/main, so .* start cold/);
  assert.match(lines[1] ?? "", /\^darwin-arm64-mbx-v1-m.* holds no entry on refs\/heads\/main, so .* start cold/);
});

// Retention follows the builds: source times stay only while their build does,
// whatever the family of source times would keep by its own count. Left
// behind, the source times of a deleted build would block a fresh save of them
// when a later push builds that key again.
const linuxBuilds = "^linux-x64-mbx-v1-m[0-9a-f]+-target-rust-[0-9a-f]+-deps-[0-9a-f]+$";
const linuxSourceTimes = "^linux-x64-mbx-v1-m[0-9a-f]+-target-rust-[0-9a-f]+-deps-[0-9a-f]+-source-times$";
const [olderBuild, newerBuild] = linuxRust as [string, string];

test("source times are deleted with their build, though no newer source times exist", () => {
  const a = entry(1, olderBuild, "2026-12-17T10:00:00Z");
  const aTimes = entry(2, `${olderBuild}-source-times`, "2026-12-17T10:00:01Z");
  const b = entry(3, newerBuild, "2026-12-18T10:00:00Z");
  const result = prune([[a, aTimes, b]], ["--companion", "-source-times", linuxBuilds, linuxSourceTimes]);
  assert.equal(result.status, 0, result.stdout);
  assert.deepEqual(warnings(result.stdout), []);
  assert.deepEqual(
    result.deleted.sort((x, y) => x - y),
    [a.id, aTimes.id],
  );
});

test("a build that is kept keeps its source times, though newer ones belong to a build that is not", () => {
  const a = entry(1, olderBuild, "2026-12-17T10:00:00Z");
  const b = entry(2, newerBuild, "2026-12-18T10:00:00Z");
  const bTimes = entry(3, `${newerBuild}-source-times`, "2026-12-18T10:00:01Z");
  // Lost and saved again by a push that restored the older build.
  const aTimes = entry(4, `${olderBuild}-source-times`, "2026-12-18T12:00:00Z");
  const result = prune([[a, b, bTimes, aTimes]], ["--companion", "-source-times", linuxBuilds, linuxSourceTimes]);
  assert.equal(result.status, 0, result.stdout);
  assert.deepEqual(warnings(result.stdout), []);
  assert.deepEqual(
    result.deleted.sort((x, y) => x - y),
    [a.id, aTimes.id],
  );
});

// The families before #2477 matched a build and its source times both, and
// kept the newer, deleting the build. With `--companion`, such a family counts
// only its builds, and its source times follow them.
test("a family over builds and their source times counts only the builds", () => {
  const family = "^linux-x64-mbx-v1-((m[0-9a-f]+-)?target-|dir-)?rust-";
  const a = entry(1, olderBuild, "2026-12-17T10:00:00Z");
  const aTimes = entry(2, `${olderBuild}-source-times`, "2026-12-17T10:00:01Z");
  const b = entry(3, newerBuild, "2026-12-18T10:00:00Z");
  const bTimes = entry(4, `${newerBuild}-source-times`, "2026-12-18T12:00:00Z");
  const result = prune([[a, aTimes, b, bTimes]], ["--companion", "-source-times", family]);
  assert.equal(result.status, 0, result.stdout);
  assert.deepEqual(warnings(result.stdout), []);
  assert.deepEqual(
    result.deleted.sort((x, y) => x - y),
    [a.id, aTimes.id],
  );
});

test("--companion marks only the family after it, and needs a suffix and that family", () => {
  const result = prune([[entry(1, "b-1-s", "2026-12-18T10:00:00Z")]], ["--companion", "-s", "^a-", "^b-"]);
  assert.equal(result.status, 0, result.stdout);
  assert.equal(warnings(result.stdout).length, 1, result.stdout);
  assert.match(result.stdout, /\^a- holds no entry/);
  for (const bad of [["--companion"], ["--companion", ""], ["--companion", "-s"], ["^a-", "--companion", "-s"]]) {
    assert.equal(prune([[]], bad).status, 2, bad.join(" "));
  }
});

test("it needs a family", () => {
  const result = prune([[]], []);
  assert.equal(result.status, 2);
});
