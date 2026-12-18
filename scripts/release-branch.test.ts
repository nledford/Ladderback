// Tests for scripts/release-branch.ts, the branches cut from a release tag:
// `just hotfix` (decision 229) and the soak branch (decision 230), and the
// check that keeps release-plz from misreading `main` after a release from
// one (technical design §12.1, #2367). `just lint` runs them with `node --test`.

import assert from "node:assert/strict";
import { execFileSync, type SpawnSyncReturns, spawnSync } from "node:child_process";
import { chmodSync, mkdirSync, mkdtempSync, readFileSync, renameSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { basename, dirname, join } from "node:path";
import { test } from "node:test";

import { gitEnv } from "./git-env.ts";
import { contractChanges, nextPatch, notAFix, releasedTag, releasePlzMisreads, soakBranch, squashCommit } from "./release-branch.ts";

test("a hotfix is the patch after the last release, cut from that release's tag", () => {
  const tags = ["v0.7.0", "v0.8.0", "v0.9.0-rc.1", "v0.9.0-rc.2"];
  assert.equal(nextPatch("v0.8.0", tags), "0.8.1");
  assert.equal(nextPatch("v0.8.1", [...tags, "v0.8.1"]), "0.8.2");
  assert.throws(() => nextPatch("v0.7.0", tags), /v0\.8\.0 is newer/);
  assert.throws(() => nextPatch("v0.9.0-rc.2", tags), /no release tag/);
  assert.throws(() => nextPatch("0.8.0", tags), /no release tag/);
  assert.throws(() => nextPatch("v0.8.0", ["v0.7.0"]), /no tag v0\.8\.0/);
  assert.throws(() => nextPatch("v0.8.0", [...tags, "v0.8.1"]), /v0\.8\.1 is newer/);
});

test("a candidate of a minor soaks on release/X.Y", () => {
  assert.equal(soakBranch("v0.10.0-rc.1"), "release/0.10");
  assert.equal(soakBranch("v1.2.0-rc.3"), "release/1.2");
  assert.throws(() => soakBranch("v0.10.0"), /no candidate/);
  assert.throws(() => soakBranch("v0.10.1-rc.1"), /no candidate/);
  assert.throws(() => soakBranch("0.10.0-rc.1"), /no candidate/);
});

test("a pull request's squash commit is the one on main whose subject ends with its number", () => {
  const log = [
    { oid: "c", subject: "fix: a third thing (#123)" },
    { oid: "b", subject: "fix: what #12 broke (#13)" },
    { oid: "a", subject: "fix: a thing (#12)" },
  ];
  assert.equal(squashCommit("12", log).oid, "a");
  assert.equal(squashCommit("123", log).oid, "c");
  assert.throws(() => squashCommit("14", log), /#14 isn't merged to main/);
  assert.throws(() => squashCommit("#12", log), /no pull request number/);
});

test("a patch holds fix, perf and revert commits, none breaking", () => {
  for (const message of [
    "fix: a thing (#1)",
    "fix(ui): a thing (#1)",
    "perf: faster (#1)",
    'revert: "feat: a thing" (#1)',
    "fix: a thing (#1)\n\nNo breaking change: the wire stays.\n\nCloses #2",
  ]) {
    assert.equal(notAFix(message), undefined, message);
  }
  for (const message of [
    "feat: a thing (#1)",
    "fix!: a thing (#1)",
    "chore: tidy (#1)",
    "Fix a thing (#1)",
    "fix: a thing (#1)\n\nWhy.\n\nBREAKING CHANGE: the old key is gone.",
    "fix: a thing (#1)\n\nBREAKING-CHANGE: the old key is gone.\nCloses #2",
  ]) {
    assert.match(notAFix(message) ?? "", /isn't a fix/, message);
  }
});

test("a change to a path of a surface in the contract table breaks the patch contract; test code doesn't", () => {
  const surfaces: [string, RegExp][] = [
    ["crates/api/src/execution.rs", /the wire contract/],
    ["crates/api/src/sync/commands.rs", /the wire contract/],
    ["src/main.rs", /the CLI/],
    ["src/output.rs", /the CLI/],
    ["src/mcp_call.rs", /the CLI/],
    ["crates/adapters/mcp/src/arguments.rs", /the MCP tools/],
    ["crates/adapters/mcp/src/lib.rs", /the MCP tools/],
    ["crates/adapters/http/src/sync.rs", /the API's and the sync protocol's routes/],
    ["crates/adapters/http/src/sync/handshake.rs", /the API's and the sync protocol's routes/],
    ["crates/adapters/http/src/routes/snapshots.rs", /the API's and the sync protocol's routes/],
    ["crates/domain/src/execution/plan_tags.rs", /the snapshot tags/],
    ["crates/adapters/config/src/read.rs", /the configuration/],
    ["crates/adapters/config/src/tables.rs", /the configuration/],
    ["crates/adapters/interop/src/write.rs", /the exported rustic profiles/],
    ["crates/adapters/notify/src/lib.rs", /the webhook JSON/],
    ["migrations/0024_more.sql", /a store migration/],
    ["crates/adapters/store/migrations-before-baseline/0001_first.sql", /a store migration/],
  ];
  for (const [path, what] of surfaces) {
    const found = contractChanges([path]);
    assert.equal(found.length, 1, path);
    assert.match(found[0] ?? "", what, path);
    assert.match(found[0] ?? "", new RegExp(`: ${path.replaceAll(".", "\\.")}$`), path);
  }
  assert.deepEqual(contractChanges(["crates/api/src/execution.rs", "crates/api/src/sync/commands.rs"]), [
    "it changes the wire contract (crates/api): crates/api/src/execution.rs, crates/api/src/sync/commands.rs",
  ]);
  assert.deepEqual(
    contractChanges([
      "crates/api/src/tests.rs",
      "crates/api/src/codes/schema_tests.rs",
      "crates/api/src/test_support.rs",
      "crates/api/src/codes/tests/fixtures.rs",
      "crates/adapters/http/src/sync/tests.rs",
      "crates/adapters/notify/src/tests.rs",
      "tests/e2e.rs",
      "crates/api/Cargo.toml",
      "crates/adapters/config/src/write.rs",
      "crates/adapters/engine/src/backup.rs",
      "src/logging.rs",
      "docs/design/operations.md",
    ]),
    [],
  );
});

test("release-plz misreads main when a release outside its history is newer than its version, or a release PR into another branch is open", () => {
  // A soak branch's release, while main is still at that version's candidate.
  assert.match(
    releasePlzMisreads({ version: "0.9.0-rc.1", elsewhere: ["v0.9.0-rc.2", "v0.9.0"], pulls: [] }).join(),
    /v0\.9\.0 was released/,
  );
  // A hotfix of main's own version.
  assert.match(releasePlzMisreads({ version: "0.8.0", elsewhere: ["v0.8.1"], pulls: [] }).join(), /v0\.8\.1 was released/);
  // release-plz skips candidates, and an older release isn't the highest.
  assert.deepEqual(releasePlzMisreads({ version: "0.9.0-rc.1", elsewhere: ["v0.9.0-rc.2", "v0.8.1"], pulls: [] }), []);
  assert.deepEqual(releasePlzMisreads({ version: "0.10.0-rc.1", elsewhere: ["v0.9.0", "v0.9.1"], pulls: [] }), []);
  const pulls = [
    { number: 7, head: "release-plz-2026-12-15T14-00-00Z", base: "main", crossRepository: false },
    { number: 8, head: "release-plz-hotfix-v0.8.1", base: "hotfix/0.8.1", crossRepository: false },
    { number: 9, head: "soak/0.10-2400", base: "release/0.10", crossRepository: false },
    // From a fork, which anyone can open: it mustn't stop the run.
    { number: 10, head: "release-plz-mine", base: "release/0.10", crossRepository: true },
  ];
  assert.deepEqual(releasePlzMisreads({ version: "0.9.0", elsewhere: [], pulls }), [
    "release PR #8 into hotfix/0.8.1 is open, and release-plz would close or overwrite it as its own: merge or close it first",
  ]);
});

// The crates release-plz.toml never tags, which release-plz reports released
// on every push of a release commit (#2441).
const untagged = ["lifeline", "mcp", "releases-adapter", "signing-adapter", "tls-adapter"].map((name) => ({
  package_name: name,
  prs: [],
  tag: `unreleased-${name}-v0.9.0-rc.3`,
}));

/** The files release.yml's `release` and `publish` jobs attach to the release of `version`. */
const published = (version: string) => [
  "SHA256SUMS",
  "install.sh",
  "ladderback-aarch64-unknown-linux-gnu.tar.xz",
  "ladderback-x86_64-unknown-linux-gnu.tar.xz",
  `ladderback-${version}-1.aarch64.rpm`,
  `ladderback-${version}-1.x86_64.rpm`,
  `ladderback_${version}_amd64.deb`,
  `ladderback_${version}_arm64.deb`,
];

test("a push of a release commit whose ladderback release is published, as a soak branch's first, releases nothing and passes", () => {
  // Run 50160575216: release/0.9's first push, at v0.9.0-rc.3.
  const version = "0.9.0-rc.3";
  const at = (commit: string | undefined, assets: string[] | undefined) => ({
    releases: untagged,
    version,
    head: "abc123",
    tagCommit: () => commit,
    assets: () => assets,
  });
  assert.equal(releasedTag(at("abc123", [...published(version), "notes.txt"])), "");
  assert.throws(
    () => releasedTag(at(undefined, undefined)),
    /release-plz released no ladderback tag, and v0\.9\.0-rc\.3 doesn't exist: .*unreleased-lifeline-v0\.9\.0-rc\.3/,
  );
  // A version whose tag is on another commit is no release of this one.
  assert.throws(() => releasedTag(at("def456", published(version))), /v0\.9\.0-rc\.3 is at def456, not at this commit, abc123/);
});

test("a push of a release commit whose ladderback release run didn't finish fails, saying how to finish it", () => {
  const version = "0.9.0";
  const at = (assets: string[] | undefined) => ({
    releases: untagged,
    version,
    head: "abc123",
    tagCommit: () => "abc123",
    assets: () => assets,
  });
  // release-plz tagged it, and the run stopped before the GitHub release, the install script or the archives.
  assert.throws(
    () => releasedTag(at(undefined)),
    /v0\.9\.0 is at this commit, but its GitHub release doesn't exist: the release run that made it hasn't finished\. .*rerun its failed jobs.*§12\.1/,
  );
  assert.throws(
    () => releasedTag(at([])),
    /its GitHub release lacks SHA256SUMS, install\.sh, ladderback-aarch64-unknown-linux-gnu\.tar\.xz,/,
  );
  assert.throws(
    () => releasedTag(at(published(version).filter((name) => name !== "SHA256SUMS" && name !== "ladderback-0.9.0-1.x86_64.rpm"))),
    /its GitHub release lacks SHA256SUMS, ladderback-0\.9\.0-1\.x86_64\.rpm: the release run/,
  );
});

test("a push that released ladderback gives its tag without asking origin or GitHub", () => {
  const unasked = () => {
    throw new Error("asked");
  };
  const released = [...untagged, { package_name: "ladderback", prs: [], tag: "v0.9.0" }];
  assert.equal(releasedTag({ releases: released, version: "0.9.0", head: "abc123", tagCommit: unasked, assets: unasked }), "v0.9.0");
});

/** A `release-plz` that sets `[workspace.package] version`, and a `gh` that knows no pull request, for the credits. */
const fakeReleasePlz = `#!/usr/bin/env node
const { readFileSync, writeFileSync } = require("node:fs");
const [command, version] = process.argv.slice(2);
if (command !== "set-version") process.exit(2);
writeFileSync("Cargo.toml", readFileSync("Cargo.toml", "utf8").replace(/^version = ".*"$/m, \`version = "\${version}"\`));
`;
const fakeGh = `#!/usr/bin/env node
process.stdout.write(JSON.stringify({ data: { repository: {} } }));
`;

const changelog = `# Changelog

## [Unreleased]

## [0.2.0](https://github.com/nledford/Ladderback/compare/v0.1.0...v0.2.0) - 2026-12-01

### Added

- Same-day hotfixes
`;

/**
 * An `origin` whose main has the tags given, `scripts/release-branch.ts` and
 * the release notes' scripts from v0.2.0 on, and a clone of it to run the
 * script in, with stand-ins for `release-plz` and `gh` on its PATH.
 */
function repositories(): {
  origin: string;
  work: string;
  git: (dir: string, ...args: string[]) => string;
  run: (...args: string[]) => SpawnSyncReturns<string>;
} {
  const root = mkdtempSync(join(tmpdir(), "release-branch-"));
  const origin = join(root, "origin");
  const work = join(root, "work");
  const git = (dir: string, ...args: string[]) =>
    execFileSync(
      "git",
      ["-c", "user.name=nledford", "-c", "user.email=n@n", "-c", "commit.gpgsign=false", "-c", "tag.gpgsign=false", ...args],
      {
        cwd: dir,
        env: gitEnv(),
        encoding: "utf8",
      },
    );
  mkdirSync(origin);
  git(origin, "init", "--quiet", "--initial-branch=main");
  const write = (path: string, text: string) => {
    mkdirSync(join(origin, path, ".."), { recursive: true });
    writeFileSync(join(origin, path), text);
    git(origin, "add", path);
  };
  write("README.md", "one\n");
  git(origin, "commit", "--quiet", "-m", "chore: release v0.1.0 (#1)");
  git(origin, "tag", "v0.1.0");
  write("scripts/release-branch.ts", "// the script\n");
  for (const script of ["release-notes.ts", "release-credits.ts"]) {
    write(`scripts/${script}`, readFileSync(join(import.meta.dirname, script), "utf8"));
  }
  write("Cargo.toml", '[workspace.package]\nversion = "0.2.0"\n');
  write("CHANGELOG.md", changelog);
  git(origin, "commit", "--quiet", "-m", "ci: cut a same-day hotfix release from the last tag (#2)");
  git(origin, "tag", "v0.2.0");
  write("README.md", "two\n");
  git(origin, "commit", "--quiet", "-m", "feat: the readme says two (#3)");
  write("migrations/0002_more.sql", "create table more (id integer);\n");
  git(origin, "commit", "--quiet", "-m", "fix: keep more (#4)");
  write("README.md", "three\n");
  git(origin, "commit", "--quiet", "-m", "fix: the readme says three (#5)");
  git(root, "clone", "--quiet", origin, work);
  git(work, "config", "user.name", "nledford");
  git(work, "config", "user.email", "n@n");
  git(work, "config", "commit.gpgsign", "false");
  const bin = join(root, "bin");
  mkdirSync(bin);
  for (const [name, text] of [
    ["release-plz", fakeReleasePlz],
    ["gh", fakeGh],
  ] as const) {
    writeFileSync(join(bin, name), text);
    chmodSync(join(bin, name), 0o755);
  }
  const run = (...args: string[]) =>
    spawnSync(process.execPath, [join(import.meta.dirname, "release-branch.ts"), ...args], {
      cwd: work,
      env: { ...gitEnv(), PATH: `${bin}:${process.env.PATH ?? ""}` },
      encoding: "utf8",
    });
  return { origin, work, git, run };
}

/** Commits `path` with `text` on origin's main as the squash commit `message`, and returns its id. */
function merge(origin: string, git: (dir: string, ...args: string[]) => string, path: string, text: string, message: string): string {
  mkdirSync(join(origin, path, ".."), { recursive: true });
  writeFileSync(join(origin, path), text);
  git(origin, "add", path);
  git(origin, "commit", "--quiet", "-m", message);
  return git(origin, "rev-parse", "HEAD").trim();
}

test("just hotfix cuts the hotfix branch at the tag and puts the fix, picked from main, and the release on the release PR's branch", () => {
  const { origin, work, git, run } = repositories();
  let body = "";
  try {
    const fix = merge(origin, git, "notes.txt", "a note\n", "fix: keep a note (#6)");
    const result = run("hotfix", "v0.2.0", "6");
    assert.equal(result.status, 0, String(result.stderr));
    assert.equal(git(work, "rev-parse", "hotfix/0.2.1"), git(work, "rev-parse", "v0.2.0^{commit}"));
    const head = "release-plz-hotfix-v0.2.1";
    assert.equal(git(work, "log", "--format=%s", `v0.2.0..${head}`).trim(), "chore: release v0.2.1\nfix: keep a note (#6)");
    assert.equal(
      git(work, "log", "-1", "--format=%B", `${head}~1`).trim(),
      `fix: keep a note (#6)\n\n(cherry picked from commit ${fix})`,
    );
    assert.equal(git(work, "show", `${head}:Cargo.toml`), '[workspace.package]\nversion = "0.2.1"\n');
    const entry =
      /^## \[0\.2\.1\]\(https:\/\/github\.com\/nledford\/Ladderback\/compare\/v0\.2\.0\.\.\.v0\.2\.1\) - \d{4}-\d{2}-\d{2}\n\n### Fixed\n\n- Keep a note \(\[#6\]\(https:\/\/github\.com\/nledford\/Ladderback\/pull\/6\)\)\n/m;
    assert.match(git(work, "show", `${head}:CHANGELOG.md`), entry);
    const out = String(result.stdout);
    assert.match(out, /git push origin hotfix\/0\.2\.1 release-plz-hotfix-v0\.2\.1/);
    body = /--body-file (\S+)/.exec(out)?.[1] ?? "";
    // In a folder of its own, so another run's file can't be read or overwritten.
    assert.match(basename(dirname(body)), /^ladderback-hotfix-.{6}$/);
    assert.equal(dirname(dirname(body)), tmpdir());
    const text = readFileSync(body, "utf8");
    assert.match(text, entry);
    assert.match(text, /^- \[ \] Checked against 12\.1's contract table/m);
    // A second hotfix of the same release finds its branches made.
    const again = run("hotfix", "v0.2.0", "6");
    assert.equal(again.status, 1);
    assert.match(again.stderr, /a branch hotfix\/0\.2\.1 exists here already/);
  } finally {
    rmSync(join(work, ".."), { recursive: true, force: true });
    // Only the folder the script made for the body with mkdtemp, never a shared one such as the temp folder itself.
    if (body && dirname(dirname(body)) === tmpdir() && basename(dirname(body)).startsWith("ladderback-hotfix-")) {
      rmSync(dirname(body), { recursive: true, force: true });
    } else if (body) {
      rmSync(body, { force: true });
    }
  }
});

test("check-main tells release-plz's misreading, exit 3, from a failure to check, exit 1", () => {
  const { origin, work, git, run } = repositories();
  try {
    git(origin, "checkout", "--quiet", "-b", "hotfix/0.2.1", "v0.2.0");
    merge(origin, git, "notes.txt", "a note\n", "chore: release v0.2.1 (#7)");
    git(origin, "tag", "v0.2.1");
    git(work, "fetch", "--quiet", "--tags", "origin");
    const misread = run("check-main", "HEAD");
    assert.equal(misread.status, 3, String(misread.stderr));
    assert.match(misread.stderr, /v0\.2\.1 was released from another branch and is newer than main's 0\.2\.0/);
    const broken = run("check-main", "no-such-rev");
    assert.equal(broken.status, 1, String(broken.stderr));
  } finally {
    rmSync(join(work, ".."), { recursive: true, force: true });
  }
});

/** A `gh` that knows the GitHub release of a tag when `release-<tag>` beside it lists its assets. */
const fakeGhReleases = `#!/usr/bin/env node
const { existsSync, readFileSync } = require("node:fs");
const { join } = require("node:path");
const [command, verb, tag] = process.argv.slice(2);
if (command !== "release" || verb !== "view") process.exit(2);
const file = join(__dirname, \`release-\${tag}\`);
if (!existsSync(file)) {
  process.stderr.write("release not found\\n");
  process.exit(1);
}
process.stdout.write(readFileSync(file, "utf8"));
`;

test("released-tag prints the ladderback tag released, nothing when its release at this commit is published, and fails otherwise", () => {
  const { origin, work, git, run } = repositories();
  const root = join(work, "..");
  const bin = join(root, "bin");
  writeFileSync(join(bin, "gh"), fakeGhReleases);
  const release = join(bin, "release-v0.2.0");
  try {
    // At v0.2.0's commit, as a branch cut from it first is.
    git(work, "checkout", "--quiet", "v0.2.0");
    const unpublished = run("released-tag", JSON.stringify(untagged));
    assert.equal(unpublished.status, 1);
    assert.match(
      unpublished.stderr,
      /v0\.2\.0 is at this commit, but its GitHub release doesn't exist: the release run that made it hasn't finished/,
    );
    writeFileSync(release, `${published("0.2.0").join("\n")}\n`);
    const none = run("released-tag", JSON.stringify(untagged));
    assert.equal(none.status, 0, String(none.stderr));
    assert.equal(none.stdout, "");
    writeFileSync(release, `${published("0.2.0").slice(1).join("\n")}\n`);
    const partial = run("released-tag", JSON.stringify(untagged));
    assert.equal(partial.status, 1);
    assert.match(partial.stderr, /its GitHub release lacks SHA256SUMS: the release run/);
    // main's head has version 0.2.0 too, but v0.2.0 isn't its release.
    writeFileSync(release, `${published("0.2.0").join("\n")}\n`);
    git(work, "checkout", "--quiet", "main");
    const elsewhere = run("released-tag", JSON.stringify(untagged));
    assert.equal(elsewhere.status, 1);
    assert.match(elsewhere.stderr, /v0\.2\.0 is at [0-9a-f]{40}, not at this commit, [0-9a-f]{40}/);
    // A push that released ladderback doesn't ask origin, here unreachable.
    renameSync(origin, `${origin}.away`);
    const made = run("released-tag", JSON.stringify([...untagged, { package_name: "ladderback", prs: [], tag: "v0.2.0" }]));
    renameSync(`${origin}.away`, origin);
    assert.equal(made.status, 0, String(made.stderr));
    assert.equal(made.stdout, "v0.2.0\n");
    // Asked of origin, not of the clone's tags.
    git(origin, "tag", "--delete", "v0.2.0");
    const missing = run("released-tag", JSON.stringify(untagged));
    assert.equal(missing.status, 1);
    assert.match(missing.stderr, /v0\.2\.0 doesn't exist/);
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test("just hotfix refuses a pull request not merged to main, one that breaks the patch contract, an old tag and a pick that conflicts, leaving nothing behind", () => {
  const { origin, work, git, run } = repositories();
  try {
    // Breaking by its footer alone; it would pick cleanly.
    merge(origin, git, "notes.txt", "a note\n", "fix: keep a note (#7)\n\nBREAKING CHANGE: notes move.");
    const refusals: [string[], RegExp][] = [
      [["hotfix", "v0.2.0", "6"], /#6 isn't merged to main/],
      [["hotfix", "v0.2.0", "4"], /#4 can't ship as a patch[\s\S]*a store migration: migrations\/0002_more\.sql/],
      [["hotfix", "v0.2.0", "3"], /#3 can't ship as a patch[\s\S]*isn't a fix/],
      [["hotfix", "v0.2.0", "7"], /#7 can't ship as a patch[\s\S]*isn't a fix/],
      [["hotfix", "v0.1.0", "5"], /v0\.1\.0 isn't the last release, v0\.2\.0 is newer/],
      // README.md says "two" on main before #5 makes it "three", and "one" at the tag.
      [["hotfix", "v0.2.0", "5"], /conflicts with v0\.2\.0 in README\.md/],
    ];
    for (const [args, message] of refusals) {
      const result = run(...args);
      assert.equal(result.status, 1, `${args.join(" ")}: ${result.stderr}`);
      assert.match(String(result.stderr), message, args.join(" "));
    }
    assert.equal(git(work, "branch", "--list").trim(), "* main");
    assert.equal(git(work, "worktree", "list").trim().split("\n").length, 1);
  } finally {
    rmSync(join(work, ".."), { recursive: true, force: true });
  }
});

test("a tag cut before releases from a branch existed has workflows that would publish nothing, so neither branch is cut from it", () => {
  const { origin, work, git, run } = repositories();
  try {
    git(origin, "tag", "v0.3.0-rc.1", "v0.1.0");
    const old = run("soak-branch", "v0.3.0-rc.1");
    assert.equal(old.status, 1);
    assert.match(old.stderr, /v0\.3\.0-rc\.1 predates releases from a branch cut from a tag/);
    git(origin, "tag", "v0.4.0-rc.1", "main");
    const cut = run("soak-branch", "v0.4.0-rc.1");
    assert.equal(cut.status, 0, String(cut.stderr));
    assert.match(String(cut.stdout), /git push origin release\/0\.4/);
    assert.equal(git(work, "rev-parse", "release/0.4"), git(work, "rev-parse", "v0.4.0-rc.1^{commit}"));
    git(origin, "branch", "release/0.4", "v0.4.0-rc.1");
    const second = run("soak-branch", "v0.4.0-rc.1");
    assert.match(String(second.stderr), /release\/0\.4 is soaking on origin: one soak branch at a time/);
    const untagged = run("soak-branch", "v0.5.0-rc.1");
    assert.equal(untagged.status, 1);
    assert.match(String(untagged.stderr), /no tag v0\.5\.0-rc\.1/);
  } finally {
    rmSync(join(work, ".."), { recursive: true, force: true });
  }
});

test("just soak-fix picks a fix onto the soak branch with the commit it came from named, and refuses one that conflicts", () => {
  const { origin, work, git, run } = repositories();
  try {
    git(origin, "tag", "v0.3.0-rc.1", "v0.2.0");
    git(origin, "branch", "release/0.3", "v0.3.0-rc.1");
    const conflict = run("soak-fix", "5");
    assert.equal(conflict.status, 1);
    assert.match(String(conflict.stderr), /conflicts with refs\/remotes\/origin\/release\/0\.3 in README\.md/);
    const picked = run("soak-fix", "4");
    assert.equal(picked.status, 0, String(picked.stderr));
    assert.match(String(picked.stdout), /touches a contract path, so the branch's next release is a new candidate/);
    assert.match(String(picked.stdout), /gh pr create --base release\/0\.3 --head soak\/0\.3-4 --title 'fix: keep more'/);
    const fix = git(origin, "rev-parse", "main~1").trim();
    assert.match(
      git(work, "log", "-1", "--format=%B", "soak/0.3-4"),
      new RegExp(`^fix: keep more \\(#4\\)\\n\\n\\(cherry picked from commit ${fix}\\)`),
    );
    assert.equal(git(work, "rev-parse", "soak/0.3-4~1"), git(work, "rev-parse", "v0.3.0-rc.1^{commit}"));
  } finally {
    rmSync(join(work, ".."), { recursive: true, force: true });
  }
});

test("just soak-fix prints a title that pastes into a shell as it reads", () => {
  const { origin, work, git, run } = repositories();
  try {
    git(origin, "tag", "v0.3.0-rc.1", "v0.2.0");
    git(origin, "branch", "release/0.3", "v0.3.0-rc.1");
    const subject = "fix: don't run `$(touch x)` or $HOME";
    merge(origin, git, "notes.txt", "a note\n", `${subject} (#6)`);
    const picked = run("soak-fix", "6");
    assert.equal(picked.status, 0, String(picked.stderr));
    const command = /gh pr create .*/.exec(String(picked.stdout))?.[0] ?? "";
    const title = /--title ('(?:[^']|'\\'')*') --body/.exec(command)?.[1] ?? "";
    assert.equal(execFileSync("bash", ["-c", `printf %s ${title}`], { encoding: "utf8" }), subject);
  } finally {
    rmSync(join(work, ".."), { recursive: true, force: true });
  }
});

test("just soak-fix refuses without one soak branch on origin, what isn't a fix, and a branch made already", () => {
  const { origin, work, git, run } = repositories();
  try {
    const none = run("soak-fix", "5");
    assert.equal(none.status, 1);
    assert.match(none.stderr, /origin has no soak branch/);
    git(origin, "tag", "v0.3.0-rc.1", "v0.2.0");
    git(origin, "branch", "release/0.3", "v0.3.0-rc.1");
    git(origin, "branch", "release/0.4", "v0.3.0-rc.1");
    const two = run("soak-fix", "5");
    assert.equal(two.status, 1);
    assert.match(two.stderr, /origin has release\/0\.3 and release\/0\.4/);
    git(origin, "branch", "-D", "release/0.4");
    const feature = run("soak-fix", "3");
    assert.equal(feature.status, 1);
    assert.match(feature.stderr, /#3: 'feat: the readme says two \(#3\)' isn't a fix/);
    git(origin, "branch", "soak/0.3-4", "v0.3.0-rc.1");
    const made = run("soak-fix", "4");
    assert.equal(made.status, 1);
    assert.match(made.stderr, /a branch soak\/0\.3-4 exists on origin already/);
    assert.equal(git(work, "branch", "--list").trim(), "* main");
  } finally {
    rmSync(join(work, ".."), { recursive: true, force: true });
  }
});
