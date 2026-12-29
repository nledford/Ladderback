// Tests for the script that carries existing pairings over to per-hub
// consent (scripts/migrate-hub-consent.py, #2220). `just lint` runs them with
// `node --test`. The script needs Python 3.11 or newer: with an older one
// they are skipped, except on CI.

import assert from "node:assert/strict";
import { spawn, spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { once } from "node:events";
import { existsSync, mkdtempSync, readdirSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { type TestContext, test } from "node:test";

const script = path.join(import.meta.dirname, "migrate-hub-consent.py");
const hubKey = "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a";
const consent = `consent = ${createHash("sha256").update(Buffer.from(hubKey, "hex")).digest("hex")}\n`;
const pinned = `hub-key = ${hubKey}\n`;
// The most bytes of a pin Ladderback reads.
const maxPinBytes = 64 * 1024;

const tooOld = spawnSync("python3", ["-c", "import tomllib"]).status !== 0;
const skip = tooOld && !process.env.CI ? "python3 is older than 3.11" : false;

/** An empty folder of the test's own. */
function scratch(t: TestContext): string {
  const folder = mkdtempSync(path.join(tmpdir(), "ladderback-consent-"));
  t.after(() => rmSync(folder, { recursive: true, force: true }));
  return folder;
}

/** Runs the script on `folder`, as a machine's data and configuration
 *  folder in one. */
function run(folder: string, ...args: string[]) {
  const ran = spawnSync("python3", [script, "--data-dir", folder, "--config-dir", folder, ...args], { encoding: "utf8" });
  return { status: ran.status, said: ran.stdout + ran.stderr };
}

/** Runs the script on a machine whose hub-pin holds `pin` and whose
 *  config.toml holds `config`, and answers what it said and left. */
function migrated(t: TestContext, pin: string, config: string, ...args: string[]) {
  const folder = scratch(t);
  const file = path.join(folder, "hub-pin");
  writeFileSync(file, pin);
  writeFileSync(path.join(folder, "config.toml"), config);
  return { ...run(folder, ...args), pin: readFileSync(file, "utf8") };
}

/** Another process that holds the exclusive `flock` on `file`, which says
 *  `text`, until the test ends or `release` is called. */
async function holding(t: TestContext, file: string, text: string): Promise<{ release: () => Promise<void> }> {
  writeFileSync(file, text);
  const hold = "import fcntl, sys\nf = open(sys.argv[1])\nfcntl.flock(f, fcntl.LOCK_EX)\nprint('held', flush=True)\nsys.stdin.read()";
  const child = spawn("python3", ["-c", hold, file], { stdio: ["pipe", "pipe", "inherit"] });
  const release = async () => {
    if (child.exitCode !== null) return;
    const ended = once(child, "exit");
    child.stdin.end();
    await ended;
  };
  t.after(release);
  await once(child.stdout, "data");
  return { release };
}

/** `pinned`, filled with names no release knows to `bytes` bytes, some of
 *  them in characters of three bytes. */
function filledTo(bytes: number): string {
  const wide = "note = €€€€\n";
  const room = bytes - Buffer.byteLength(pinned + wide) - "x = \n".length;
  return `${pinned}${wide}x = ${"1".repeat(room)}\n`;
}

test("consent is granted to the pinned hub while the configuration allows its commands, once", { skip }, (t) => {
  const first = migrated(t, pinned, "schema = 1\n");
  assert.equal(first.status, 0, first.said);
  assert.equal(first.pin, pinned + consent);
  const again = migrated(t, first.pin, "schema = 1\n");
  assert.equal(again.status, 0, again.said);
  assert.equal(again.pin, first.pin);
});

test("consent is removed while the configuration refuses the hub's commands", { skip }, (t) => {
  const off = migrated(t, pinned + consent, "schema = 1\n\n[agent]\nallow-hub-commands = false\n");
  assert.equal(off.status, 0, off.said);
  assert.equal(off.pin, pinned);
});

test("a pin that would grow past what Ladderback reads is left as it is, and the script fails", { skip }, (t) => {
  const full = filledTo(maxPinBytes - Buffer.byteLength(consent) + 1);
  for (const args of [[], ["--dry-run"]]) {
    const refused = migrated(t, full, "schema = 1\n", ...args);
    assert.equal(refused.status, 1, refused.said);
    assert.match(refused.said, /hub-pin would take 65537 bytes, more than the 65536 Ladderback reads/);
    assert.equal(refused.pin, full);
  }
});

/// A pin whose lines are written compactly fits as it is on disk, but
/// Ladderback rewrites every line as `name = value`, so the script must
/// measure that form and leave the pin alone.
test("a pin that fits as written but not as Ladderback rewrites it is left as it is", { skip }, (t) => {
  const room = maxPinBytes - Buffer.byteLength(consent) - Buffer.byteLength(pinned) - "x=\n".length;
  const compact = `${pinned}x=${"1".repeat(room)}\n`;
  for (const args of [[], ["--dry-run"]]) {
    const refused = migrated(t, compact, "schema = 1\n", ...args);
    assert.equal(refused.status, 1, refused.said);
    assert.match(refused.said, /hub-pin would take 65538 bytes, more than the 65536 Ladderback reads/);
    assert.equal(refused.pin, compact);
  }
});

// Ladderback holds the first lock while it runs, and the second while it
// reads and writes the pin: a pin the script wrote meanwhile could be
// written back as it was, the consent a person withdrew with it.
for (const [lock, holds, says] of [
  [
    "ladderback.lock",
    "4242\n",
    /Ladderback is running \(process 4242\), so nothing was changed\. Stop it.*systemctl --user stop ladderback/,
  ],
  ["connection-counter.lock", "", /a ladderback command is connecting to the hub, so nothing was changed/],
] as const) {
  test(`the pin is left as it is while another process holds ${lock}`, { skip }, async (t) => {
    const folder = scratch(t);
    const file = path.join(folder, "hub-pin");
    writeFileSync(file, pinned + consent);
    writeFileSync(path.join(folder, "config.toml"), "[agent]\nallow-hub-commands = false\n");
    const { release } = await holding(t, path.join(folder, lock), holds);

    const dry = run(folder, "--dry-run");
    assert.equal(dry.status, 0, dry.said);
    assert.match(dry.said, /would remove stale consent/);
    const refused = run(folder);
    assert.equal(refused.status, 1, refused.said);
    assert.match(refused.said, says);
    assert.equal(readFileSync(file, "utf8"), pinned + consent);

    await release();
    const done = run(folder);
    assert.equal(done.status, 0, done.said);
    assert.equal(readFileSync(file, "utf8"), pinned);
    assert.equal(statSync(path.join(folder, lock)).mode & 0o777, 0o644 & ~process.umask());
  });
}

test("the locks the script makes are as private as Ladderback's", { skip }, (t) => {
  const folder = scratch(t);
  writeFileSync(path.join(folder, "hub-pin"), pinned);
  const ran = run(folder);
  assert.equal(ran.status, 0, ran.said);
  for (const lock of ["ladderback.lock", "connection-counter.lock"]) {
    assert.equal(statSync(path.join(folder, lock)).mode & 0o777, 0o600, lock);
  }
});

test("a folder with no hub-pin is named, with how to name another, and left as it is", { skip }, (t) => {
  const folder = scratch(t);
  const none = run(folder);
  assert.equal(none.status, 0, none.said);
  assert.ok(none.said.includes(path.join(folder, "hub-pin")), none.said);
  assert.match(none.said, /isn't paired, or its data folder is another one\. Name that with --data-dir/);
  assert.deepEqual(readdirSync(folder), []);
});

test("a config.toml that isn't there is named, with the default it stands for", { skip }, (t) => {
  const folder = scratch(t);
  writeFileSync(path.join(folder, "hub-pin"), pinned);
  const ran = run(folder, "--dry-run");
  assert.equal(ran.status, 0, ran.said);
  assert.ok(ran.said.includes(`${path.join(folder, "config.toml")}: not there, so allow-hub-commands is on`), ran.said);
  assert.ok(!existsSync(path.join(folder, "ladderback.lock")), "a dry run takes no lock");
});

test("a line no release knows is kept whole, whatever other line breaks it holds", { skip }, (t) => {
  const kept = `note = a\u2028b\u0085c\rd\r\n${pinned}`;
  const ran = migrated(t, kept, "schema = 1\n");
  assert.equal(ran.status, 0, ran.said);
  assert.equal(ran.pin, kept + consent);
});

test("a pin that grows to exactly what Ladderback reads is written", { skip }, (t) => {
  const full = filledTo(maxPinBytes - Buffer.byteLength(consent));
  const dry = migrated(t, full, "schema = 1\n", "--dry-run");
  assert.equal(dry.status, 0, dry.said);
  assert.equal(dry.pin, full);
  const kept = migrated(t, full, "schema = 1\n");
  assert.equal(kept.status, 0, kept.said);
  assert.equal(Buffer.byteLength(kept.pin), maxPinBytes);
});
