// Tests for scripts/git-env.ts, which runs the script tests' git in a folder
// of their own whatever the caller exported. `just lint` runs them with
// `node --test`.

import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { existsSync, mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { test } from "node:test";

import { git } from "./git-env.ts";

test("git init in a folder makes a repository there, though GIT_DIR names another", (t) => {
  const root = mkdtempSync(path.join(tmpdir(), "git-env-"));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  const a = path.join(root, "a");
  const b = path.join(root, "b");
  const clean = { PATH: process.env.PATH, HOME: root, GIT_CONFIG_NOSYSTEM: "1", GIT_CONFIG_GLOBAL: "/dev/null" };
  const inA = (...args: string[]) => spawnSync("git", ["-C", a, ...args], { env: clean, encoding: "utf8" });
  assert.equal(spawnSync("git", ["init", "--quiet", "-b", "main", a], { env: clean }).status, 0);
  const branches = inA("branch", "--list").stdout;

  const result = git(root, ["init", "--quiet", "-b", "other", b], {
    ...clean,
    GIT_DIR: path.join(a, ".git"),
  });

  assert.equal(result.status, 0, result.stderr);
  assert.notEqual(inA("config", "--get", "core.bare").stdout.trim(), "true");
  assert.equal(inA("branch", "--list").stdout, branches);
  assert.equal(inA("symbolic-ref", "HEAD").stdout.trim(), "refs/heads/main");
  assert.ok(existsSync(path.join(b, ".git", "HEAD")), "B holds its own repository");
});
