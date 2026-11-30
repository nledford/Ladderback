// Tests for scripts/test-home-runner.sh, Cargo's target runner under
// scripts/with-test-home.sh. The runner starts a stand-in test binary that
// prints the folders it was given, so the tests need nothing but `sh`. `just
// lint` runs them with `node --test`.

import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";

const script = join(import.meta.dirname, "test-home-runner.sh");

const names = [
  "HOME",
  "XDG_DATA_HOME",
  "XDG_CONFIG_HOME",
  "XDG_CACHE_HOME",
  "XDG_STATE_HOME",
  "RUSTUP_HOME",
  "CARGO_HOME",
  "MISE_DATA_DIR",
  "MISE_STATE_DIR",
  "MISE_CACHE_DIR",
  "MISE_CONFIG_DIR",
] as const;

type Name = (typeof names)[number];

// Runs the runner with `real` as the caller's home and only `extra` beside
// it, and returns the folders the stand-in test binary saw, unset ones as "".
function run(extra: Partial<Record<Name, string>> = {}) {
  const dir = mkdtempSync(join(tmpdir(), "test-home-runner-"));
  try {
    const real = join(dir, "real");
    const home = join(dir, "scratch", "home");
    mkdirSync(home, { recursive: true });
    const result = spawnSync(script, ["sh", "-c", `printf '%s\\n' ${names.map((name) => `"\${${name}-}"`).join(" ")}`], {
      encoding: "utf8",
      env: { PATH: process.env.PATH, HOME: real, LADDERBACK_TEST_HOME: home, ...extra },
    });
    assert.equal(result.status, 0, result.stderr);
    assert.ok(existsSync(join(dir, "scratch", "ran")), "the runner marks its run beside the home");
    const values = result.stdout.split("\n");
    const seen = Object.fromEntries(names.map((name, i) => [name, values[i]])) as Record<Name, string>;
    return { real, home, seen };
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

test("the test binary gets the scratch home and its XDG folders", () => {
  const { home, seen } = run({ XDG_DATA_HOME: "/elsewhere/data", XDG_CACHE_HOME: "/elsewhere/cache" });
  assert.equal(seen.HOME, home);
  assert.equal(seen.XDG_DATA_HOME, join(home, ".local/share"));
  assert.equal(seen.XDG_CONFIG_HOME, join(home, ".config"));
  assert.equal(seen.XDG_CACHE_HOME, join(home, ".cache"));
  assert.equal(seen.XDG_STATE_HOME, join(home, ".local/state"));
});

test("the toolchain managers keep their own folders in the caller's home", () => {
  const { real, seen } = run();
  const cache = process.platform === "darwin" ? "Library/Caches" : ".cache";
  assert.equal(seen.RUSTUP_HOME, join(real, ".rustup"));
  assert.equal(seen.CARGO_HOME, join(real, ".cargo"));
  assert.equal(seen.MISE_DATA_DIR, join(real, ".local/share/mise"));
  assert.equal(seen.MISE_STATE_DIR, join(real, ".local/state/mise"));
  assert.equal(seen.MISE_CACHE_DIR, join(real, cache, "mise"));
  assert.equal(seen.MISE_CONFIG_DIR, join(real, ".config/mise"));
});

test("mise's folders follow the caller's XDG folders", () => {
  const { seen } = run({
    XDG_DATA_HOME: "/x/data",
    XDG_CONFIG_HOME: "/x/config",
    XDG_CACHE_HOME: "/x/cache",
    XDG_STATE_HOME: "/x/state",
  });
  assert.equal(seen.MISE_DATA_DIR, "/x/data/mise");
  assert.equal(seen.MISE_STATE_DIR, "/x/state/mise");
  assert.equal(seen.MISE_CACHE_DIR, "/x/cache/mise");
  assert.equal(seen.MISE_CONFIG_DIR, "/x/config/mise");
});

test("the caller's own toolchain folders are kept", () => {
  const given = {
    RUSTUP_HOME: "/t/rustup",
    CARGO_HOME: "/t/cargo",
    MISE_DATA_DIR: "/t/mise-data",
    MISE_STATE_DIR: "/t/mise-state",
    MISE_CACHE_DIR: "/t/mise-cache",
    MISE_CONFIG_DIR: "/t/mise-config",
  };
  const { seen } = run(given);
  for (const [name, value] of Object.entries(given)) {
    assert.equal(seen[name as Name], value, name);
  }
});
