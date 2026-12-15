// Tests for the pull request size count (scripts/pr-size.ts).
// `just lint` runs them with `node --test`.

import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { test } from "node:test";
import { gitEnv } from "./git-env.ts";
import { inlineTestLines, inlineTestsStart, productionLines } from "./pr-size.ts";

test("production lines add and remove outside every excluded kind", () => {
  const numstat = [
    "3\t2\tcrates/app/src/lib.rs",
    "10\t0\tcrates/app/tests/plan.rs",
    "10\t0\ttest/x.ts",
    "10\t0\tfeatures/run.feature",
    "10\t0\tdocs/design/development.md",
    "10\t0\tcrates/x/fixtures/a.rs",
    "10\t0\tcrates/x/testdata/a.rs",
    "10\t0\tui-tests/support/world.ts",
    "10\t0\tcrates/x/benches/b.rs",
    "10\t0\tcrates/x/examples/e.rs",
    "10\t0\tcrates/x/contract/c.rs",
    "10\t0\tcrates/x/fakes/f.rs",
    "10\t0\tcrates/x/src/tests.rs",
    "10\t0\tcrates/x/src/test.rs",
    "10\t0\tcrates/x/src/store_tests.rs",
    "10\t0\tcrates/x/src/store_test.rs",
    "10\t0\tREADME.md",
    "10\t0\tl10n/en/main.ftl",
    "10\t0\tsnapshots/a.snap",
    "10\t0\tpackage.json",
    "10\t0\tCargo.toml",
    "10\t0\tCargo.lock",
    "10\t0\ticon.svg",
    "10\t0\ticon.png",
    "5\t1\tscripts/pr-size.ts",
  ].join("\n");
  assert.equal(productionLines(numstat), 11);
});

test("a binary file counts nothing and a lookalike name still counts", () => {
  assert.equal(productionLines("-\t-\tcrates/web/assets/logo.webp\n4\t0\tcrates/x/src/contests.rs"), 4);
});

test("a rename is filtered on its new path", () => {
  assert.equal(productionLines("2\t1\tcrates/x/src/{a.rs => b.rs}"), 3);
  assert.equal(productionLines("2\t1\tcrates/x/tests/{a.rs => b.rs}"), 0);
  assert.equal(productionLines("2\t1\tsrc/old.rs => docs/new.md"), 0);
  assert.equal(productionLines("2\t1\tcrates/x/{src => tests}/a.rs"), 0);
  assert.equal(productionLines("2\t1\t{ => crates/x/tests}/a.rs"), 0);
  assert.equal(productionLines("2\t1\tcrates/x/{tests => }/src/a.rs"), 3);
  assert.equal(productionLines("2\t1\tdocs/a.md => src/a.rs"), 3);
});

test("the inline test module starts at its cfg(test) line", () => {
  assert.equal(inlineTestsStart("fn a() {}\n\n#[cfg(test)]\nmod tests {\n}\n"), 3);
  assert.equal(inlineTestsStart("#[cfg(test)]\n#[allow(clippy::unwrap_used)]\n#[expect(x)]\nmod tests {\n}\n"), 1);
  assert.equal(inlineTestsStart("a\n#[cfg(test)]\npub(crate) mod checks {\n}\n"), 2);
  assert.equal(inlineTestsStart("a\n#[cfg(test)]\npub mod checks {\n}\n"), 2);
});

test("an out-of-line test module, or none, has no start", () => {
  assert.equal(inlineTestsStart("#[cfg(test)]\nmod tests;\n"), undefined);
  assert.equal(inlineTestsStart("fn a() {}\n"), undefined);
  assert.equal(inlineTestsStart("    #[cfg(test)]\n    mod tests {\n"), undefined);
});

test("hunks count only the lines inside the module, old and new", () => {
  // Added lines 8..12 with the module from 10: 3 inside.
  assert.equal(inlineTestLines("@@ -7,0 +8,5 @@\n", undefined, 10), 3);
  // Removed lines 4..9 in the old file with the module from 6: 4 inside.
  assert.equal(inlineTestLines("@@ -4,6 +3,0 @@\n", 6, 20), 4);
  // A one-line hunk with no count, both sides inside.
  assert.equal(inlineTestLines("@@ -30 +31 @@\n", 10, 10), 2);
  // Before the module counts nothing.
  assert.equal(inlineTestLines("@@ -1,2 +1,2 @@\n@@ -5 +5,0 @@\n", 10, 10), 0);
});

test("a file gaining or losing its module counts only the side that has it", () => {
  assert.equal(inlineTestLines("@@ -20,0 +21,15 @@\n", undefined, 21), 15);
  assert.equal(inlineTestLines("@@ -21,15 +20,0 @@\n", 21, undefined), 15);
  assert.equal(inlineTestLines("@@ -21,15 +20,0 @@\n", undefined, undefined), 0);
});

test("a run in a git repository counts the branch's production lines", () => {
  const dir = mkdtempSync(path.join(tmpdir(), "pr-size-"));
  try {
    const git = (...args: string[]) =>
      execFileSync("git", ["-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgsign=false", ...args], {
        cwd: dir,
        env: gitEnv(),
        encoding: "utf8",
      });
    git("init", "-q", "-b", "main");
    mkdirSync(path.join(dir, "src"));
    writeFileSync(path.join(dir, "src", "lib.rs"), "fn a() {}\n\n#[cfg(test)]\nmod tests {\n    fn t() {}\n}\n");
    git("add", ".");
    git("commit", "-q", "-m", "base");
    git("switch", "-q", "-c", "work");
    writeFileSync(
      path.join(dir, "src", "lib.rs"),
      "fn a() {}\nfn b() {}\nfn c() {}\n\n#[cfg(test)]\nmod tests {\n    fn t() {}\n    fn u() {}\n}\n",
    );
    writeFileSync(path.join(dir, "README.md"), "words\n");
    git("add", ".");
    git("commit", "-q", "-m", "work");
    const script = path.join(import.meta.dirname, "pr-size.ts");
    const out = execFileSync(process.execPath, [script, "main"], { cwd: dir, env: gitEnv(), encoding: "utf8" });
    const base = git("rev-parse", "main").trim();
    assert.equal(out, `pr-size: 2 changed production lines against main (merge base ${base})\n`);
    assert.equal(spawnSync(process.execPath, [script, "no-such-ref"], { cwd: dir, env: gitEnv(), stdio: "pipe" }).status, 2);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});
