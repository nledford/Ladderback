// Tests for scripts/ui-build.sh, which packs CI's one build of the web UI and
// the binary for the UI shards and unpacks it in each. A scratch git
// repository stands in for the checkout and a shell script for the binary, so
// the tests need git and tar and nothing built. `just lint` runs them with
// `node --test`.

import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { chmodSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { test } from "node:test";

import { git as gitIn, gitEnv } from "./git-env.ts";

const script = path.join(import.meta.dirname, "ui-build.sh");

function git(dir: string, ...args: string[]): string {
  const config = ["user.name=t", "user.email=t@example.com", "commit.gpgsign=false", "tag.gpgsign=false"].flatMap((pair) => [
    "-c",
    pair,
  ]);
  const result = gitIn(dir, [...config, ...args]);
  assert.equal(result.status, 0, result.stderr);
  return result.stdout.trim();
}

/** A checkout with one commit, a built web UI and a stand-in binary whose `--version` is `version(head)`. */
function checkout(run: (dir: string, head: string, binary: (version: string) => string) => void): void {
  const dir = mkdtempSync(path.join(tmpdir(), "ui-build-"));
  try {
    git(dir, "init", "--quiet");
    writeFileSync(path.join(dir, ".gitignore"), "/crates/web/dist\n/out\n");
    git(dir, "add", ".");
    git(dir, "commit", "--quiet", "-m", "first");
    mkdirSync(path.join(dir, "crates/web/dist"), { recursive: true });
    writeFileSync(path.join(dir, "crates/web/dist/index.html"), "<p>built</p>");
    mkdirSync(path.join(dir, "out"));
    const binary = (version: string) => {
      const file = path.join(dir, "out", "ladderback");
      writeFileSync(file, `#!/bin/sh\n[ "$1" = --version ] && echo 'ladderback ${version}'\n`);
      chmodSync(file, 0o755);
      return file;
    };
    run(dir, git(dir, "rev-parse", "HEAD"), binary);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

const ui = (dir: string, ...args: string[]) => spawnSync("bash", [script, ...args], { cwd: dir, env: gitEnv(), encoding: "utf8" });

test("a build of the checkout's commit packs, and unpacks into the checkout and the folder named", () => {
  checkout((dir, head, binary) => {
    const archive = path.join(dir, "out", "ui-build.tar");
    const packed = ui(dir, "pack", archive, binary(`0.7.0+${head.slice(0, 7)}`));
    assert.equal(packed.status, 0, packed.stderr);
    rmSync(path.join(dir, "crates/web/dist"), { recursive: true });

    const folder = path.join(dir, "out", "unpacked");
    const unpacked = ui(dir, "unpack", archive, folder);
    assert.equal(unpacked.status, 0, unpacked.stderr);
    assert.equal(unpacked.stdout.trim(), path.join(folder, "ladderback"));
    assert.equal(readFileSync(path.join(dir, "crates/web/dist/index.html"), "utf8"), "<p>built</p>");
    const version = spawnSync(path.join(folder, "ladderback"), ["--version"], { encoding: "utf8" });
    assert.equal(version.stdout.trim(), `ladderback 0.7.0+${head.slice(0, 7)}`, "the binary keeps its mode");
  });
});

test("a binary of another commit, or of a changed tree, doesn't pack", () => {
  checkout((dir, head, binary) => {
    const archive = path.join(dir, "out", "ui-build.tar");
    for (const version of ["0.7.0+0000000", `0.7.0+${head.slice(0, 7)}.dirty`, "0.7.0"]) {
      const packed = ui(dir, "pack", archive, binary(version));
      assert.notEqual(packed.status, 0, version);
      assert.match(packed.stderr, /not a build of/);
      assert.ok(!existsSync(archive), version);
    }
  });
});

test("a clean build at its release tag, whose version names no commit, packs; one at another version's tag doesn't", () => {
  checkout((dir, _head, binary) => {
    const archive = path.join(dir, "out", "ui-build.tar");
    git(dir, "tag", "v0.6.0");
    const other = ui(dir, "pack", archive, binary("0.7.0"));
    assert.notEqual(other.status, 0);
    assert.match(other.stderr, /not a build of/);
    git(dir, "tag", "v0.7.0");
    const packed = ui(dir, "pack", archive, binary("0.7.0"));
    assert.equal(packed.status, 0, packed.stderr);
    const unpacked = ui(dir, "unpack", archive, path.join(dir, "out", "unpacked"));
    assert.equal(unpacked.status, 0, unpacked.stderr);
  });
});

test("a checkout with no web UI built doesn't pack", () => {
  checkout((dir, head, binary) => {
    rmSync(path.join(dir, "crates/web/dist"), { recursive: true });
    const packed = ui(dir, "pack", path.join(dir, "out", "ui-build.tar"), binary(`0.7.0+${head.slice(0, 7)}`));
    assert.notEqual(packed.status, 0);
    assert.match(packed.stderr, /holds no web UI/);
  });
});

test("a build of another commit doesn't unpack, and leaves the checkout's web UI alone", () => {
  checkout((dir, head, binary) => {
    const archive = path.join(dir, "out", "ui-build.tar");
    assert.equal(ui(dir, "pack", archive, binary(`0.7.0+${head.slice(0, 7)}`)).status, 0);
    writeFileSync(path.join(dir, "later"), "");
    git(dir, "add", "later");
    git(dir, "commit", "--quiet", "-m", "later");
    writeFileSync(path.join(dir, "crates/web/dist/index.html"), "<p>this checkout's</p>");

    const unpacked = ui(dir, "unpack", archive, path.join(dir, "out", "unpacked"));
    assert.notEqual(unpacked.status, 0);
    assert.match(unpacked.stderr, new RegExp(`is a build of ${head}, and the checkout is`));
    assert.equal(readFileSync(path.join(dir, "crates/web/dist/index.html"), "utf8"), "<p>this checkout's</p>");
  });
});

test("an archive whose binary isn't the commit it names doesn't unpack", () => {
  checkout((dir, head, binary) => {
    // A stand-in archive: the right commit, a binary of another.
    const stage = path.join(dir, "out", "stage");
    mkdirSync(path.join(stage, "dist"), { recursive: true });
    writeFileSync(path.join(stage, "commit"), `${head}\n`);
    writeFileSync(path.join(stage, "ladderback"), readFileSync(binary("0.7.0+0000000")));
    chmodSync(path.join(stage, "ladderback"), 0o755);
    const archive = path.join(dir, "out", "forged.tar");
    assert.equal(spawnSync("tar", ["-C", stage, "-cf", archive, "commit", "ladderback", "dist"]).status, 0);

    const unpacked = ui(dir, "unpack", archive, path.join(dir, "out", "unpacked"));
    assert.notEqual(unpacked.status, 0);
    assert.match(unpacked.stderr, /not a build of/);
  });
});

test("anything but pack or unpack with two paths is refused", () => {
  checkout((dir) => {
    for (const args of [[], ["pack", "a"], ["build", "a", "b"], ["unpack", "a", "b", "c"]]) {
      const result = ui(dir, ...args);
      assert.notEqual(result.status, 0, args.join(" "));
      assert.match(result.stderr, /usage/);
    }
  });
});
