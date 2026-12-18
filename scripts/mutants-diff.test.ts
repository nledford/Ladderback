// Tests for scripts/mutants-diff.sh, the diff `just mutants` hands
// cargo-mutants' `--in-diff`. Each test builds a small repository, changes it
// on a branch and reads the diff the script prints. `just lint` runs them with
// `node --test`.

import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";

import { git as gitIn, gitEnv } from "./git-env.ts";

const script = join(import.meta.dirname, "mutants-diff.sh");

function repo() {
  const dir = mkdtempSync(join(tmpdir(), "mutants-diff-"));
  const git = (...args: string[]) => {
    const result = gitIn(dir, ["-c", "user.name=t", "-c", "user.email=t@example.com", ...args]);
    assert.equal(result.status, 0, result.stderr);
  };
  mkdirSync(join(dir, "crates/other/src"), { recursive: true });
  mkdirSync(join(dir, "crates/domain/src"), { recursive: true });
  writeFileSync(join(dir, "crates/other/src/rule.rs"), "pub fn rule(a: u8) -> bool {\n    a > 3\n}\n");
  git("init", "-q", "-b", "main");
  git("add", "-A");
  git("commit", "-q", "-m", "base");
  git("checkout", "-q", "-b", "change");
  return { dir, git };
}

function diff(dir: string, base: string) {
  const result = spawnSync("bash", [script, base], { cwd: dir, encoding: "utf8", env: gitEnv() });
  assert.equal(result.status, 0, result.stderr);
  return result.stdout;
}

test("a file the branch moves shows every line as added, so cargo-mutants mutates it", (t) => {
  const { dir, git } = repo();
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  git("mv", "crates/other/src/rule.rs", "crates/domain/src/rule.rs");
  git("commit", "-q", "-m", "move");

  const out = diff(dir, "main");

  assert.match(out, /^\+\+\+ b\/crates\/domain\/src\/rule\.rs$/m);
  assert.match(out, /^\+pub fn rule\(a: u8\) -> bool \{$/m);
  assert.match(out, /^\+ {4}a > 3$/m);
});
