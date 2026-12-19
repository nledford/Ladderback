// Tests for scripts/release-branch.ts, the branches cut from a release tag:
// `just hotfix` (decision 229) and the soak branch (decision 230), and the
// check that keeps release-plz from misreading `main` after a release from
// one (technical design §12.1, #2367). `just lint` runs them with `node --test`.

import assert from "node:assert/strict";
import { execFileSync, type SpawnSyncReturns, spawnSync } from "node:child_process";
import { chmodSync, existsSync, mkdirSync, mkdtempSync, readFileSync, renameSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { basename, dirname, join } from "node:path";
import { test } from "node:test";

import { gitEnv } from "./git-env.ts";
import {
  contractChanges,
  draftRelease,
  draftsFirst,
  nextPatch,
  notAFix,
  releasedTag,
  releasePlzMisreads,
  soakBranch,
  squashCommit,
} from "./release-branch.ts";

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

// The crates release-plz.toml never tags, which release-plz 0.5.0 reports
// released on every push of a release commit while their entries last
// (#2441); a push may report none of them.
const untagged = ["lifeline", "mcp", "releases-adapter", "signing-adapter", "tls-adapter"].map((name) => ({
  package_name: name,
  prs: [],
  tag: `unreleased-${name}-v0.9.0-rc.3`,
}));

/** The files release.yml's `publish` job attaches to the release of `version`. */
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

type GitHubRelease = { draft: boolean; assets: string[] } | undefined;

/** releasedTag's input for a push of `head` with the tag of `version` at `commit`, its GitHub release `release`, and whether the version's image is tagged. */
const state = (input: {
  releases?: typeof untagged;
  commit?: string;
  release?: GitHubRelease;
  image?: boolean;
  version?: string;
}) => ({
  releases: input.releases ?? [],
  version: input.version ?? "0.9.0",
  head: "abc123",
  tagCommit: () => input.commit,
  release: () => input.release,
  imageTagged: () => input.image ?? false,
});

const unasked = () => {
  throw new Error("asked");
};

test("a push that released ladderback builds and publishes its draft, without asking origin, GitHub or the registries", () => {
  const releases = [...untagged, { package_name: "ladderback", prs: [], tag: "v0.9.0" }];
  assert.deepEqual(
    releasedTag({ releases, version: "0.9.0", head: "abc123", tagCommit: unasked, release: unasked, imageTagged: unasked }),
    { tag: "v0.9.0", next: "build" },
  );
});

test("a push whose version's tag isn't at the pushed commit releases nothing, whatever release-plz reports", () => {
  for (const releases of [[], untagged]) {
    // An ordinary push to main: the version's tag is on the release commit before it.
    assert.equal(releasedTag({ ...state({ releases, commit: "def456" }), release: unasked, imageTagged: unasked }), undefined);
    // A release commit whose tag release-plz didn't make: nothing to finish.
    assert.equal(releasedTag({ ...state({ releases }), release: unasked, imageTagged: unasked }), undefined);
  }
});

test("a release commit already tagged is finished from the state of its release, whether or not release-plz reports any crate (#2480)", () => {
  for (const releases of [[], untagged]) {
    // release-plz stopped after the tag, or the draft was deleted: the workflow drafts it from the tag's changelog entry.
    assert.deepEqual(releasedTag(state({ releases, commit: "abc123" })), { tag: "v0.9.0", next: "create" });
    // A draft, with none, some or all of its files: the builds and `publish` run.
    for (const assets of [[], ["install.sh"], published("0.9.0")]) {
      assert.deepEqual(releasedTag(state({ releases, commit: "abc123", release: { draft: true, assets } })), {
        tag: "v0.9.0",
        next: "build",
      });
    }
    // Published whole without its image: only the image jobs run.
    assert.deepEqual(releasedTag(state({ releases, commit: "abc123", release: { draft: false, assets: published("0.9.0") } })), {
      tag: "v0.9.0",
      next: "image",
    });
    // Published whole with its image, as a soak branch's first push finds its candidate (run 50160575216): nothing runs.
    const done = { draft: false, assets: [...published("0.9.0-rc.3"), "notes.txt"] };
    assert.equal(releasedTag(state({ releases, version: "0.9.0-rc.3", commit: "abc123", release: done, image: true })), undefined);
  }
});

test("a release published without its files fails the run: an immutable release can't take them", () => {
  const at = (assets: string[]) => state({ commit: "abc123", release: { draft: false, assets }, image: true });
  assert.throws(
    () => releasedTag(at([])),
    /v0\.9\.0 is at this commit, but its GitHub release was published without SHA256SUMS, install\.sh, ladderback-aarch64-unknown-linux-gnu\.tar\.xz,/,
  );
  assert.throws(
    () => releasedTag(at(published("0.9.0").filter((name) => name !== "SHA256SUMS" && name !== "ladderback-0.9.0-1.x86_64.rpm"))),
    /published without SHA256SUMS, ladderback-0\.9\.0-1\.x86_64\.rpm: .*immutable.*the next patch releases its changes/,
  );
});

test("a draft made from a tag is titled and flagged as release-plz makes it, with the tag's changelog entry as its notes", () => {
  const entries = `# Changelog

## [Unreleased]

## [0.9.0](https://github.com/nledford/Ladderback/compare/v0.8.0...v0.9.0) - 2026-12-22

### Fixed

- Keep the plan ([#5](https://github.com/nledford/Ladderback/pull/5))

## [0.9.0-rc.3](https://github.com/nledford/Ladderback/compare/v0.9.0-rc.2...v0.9.0-rc.3) - 2026-12-17

### Added

- Name the plan ([#4](https://github.com/nledford/Ladderback/pull/4))
`;
  assert.deepEqual(draftRelease("v0.9.0", entries), {
    args: ["release", "create", "v0.9.0", "--draft", "--verify-tag", "--title", "Ladderback v0.9.0", "--notes-file", "-"],
    notes: "### Fixed\n\n- Keep the plan ([#5](https://github.com/nledford/Ladderback/pull/5))\n",
  });
  assert.deepEqual(draftRelease("v0.9.0-rc.3", entries), {
    args: [
      "release",
      "create",
      "v0.9.0-rc.3",
      "--draft",
      "--verify-tag",
      "--title",
      "Ladderback v0.9.0-rc.3",
      "--notes-file",
      "-",
      "--prerelease",
    ],
    notes: "### Added\n\n- Name the plan ([#4](https://github.com/nledford/Ladderback/pull/4))\n",
  });
  assert.throws(() => draftRelease("v0.8.0", entries), /CHANGELOG\.md at v0\.8\.0 has no entry for 0\.8\.0/);
});

test("a tag drafts first only when its release-plz.toml makes ladderback's GitHub release a draft", () => {
  const ladderback = (line: string) =>
    `[workspace]\ngit_release_enable = false\n\n[[package]]\nname = "ladderback"\ngit_release_enable = true\n${line}\n\n[[package]]\nname = "mcp"\n`;
  assert.equal(draftsFirst(ladderback("git_release_draft = true")), true);
  assert.equal(draftsFirst(ladderback("git_release_draft=true   # decision 246")), true);
  assert.equal(draftsFirst(ladderback("git_release_draft = false")), false);
  assert.equal(draftsFirst(ladderback("# git_release_draft = true")), false);
  assert.equal(draftsFirst(ladderback("")), false);
  // Another table's line isn't ladderback's.
  assert.equal(draftsFirst(`[workspace]\ngit_release_draft = true\n\n[[package]]\nname = "ladderback"\n`), false);
  assert.equal(draftsFirst(`[[package]]\nname = "ladderback"\n\n[[package]]\nname = "mcp"\ngit_release_draft = true\n`), false);
  assert.equal(draftsFirst(`[[package]]\nname = "ladderback"\n\n[changelog]\ngit_release_draft = true\n`), false);
});

/** A `release-plz` that sets `[workspace.package] version`, and a `gh` that knows no pull request, for the credits. */
const fakeReleasePlz = `#!/usr/bin/env node
const { readFileSync, writeFileSync } = require("node:fs");
const [command, version] = process.argv.slice(2);
if (command !== "set-version") process.exit(2);
writeFileSync("Cargo.toml", readFileSync("Cargo.toml", "utf8").replace(/^version = ".*"$/m, \`version = "\${version}"\`));
`;
const fakeGh = `#!/usr/bin/env node
const { readFileSync } = require("node:fs");
const { join } = require("node:path");
const args = process.argv.slice(2);
if (args[0] === "api" && args[1] !== "graphql") {
  const settings = JSON.parse(readFileSync(join(__dirname, "settings.json"), "utf8"));
  const endpoint = args.find(a => a.startsWith("repos/")) || "";
  if (endpoint.includes("/environments/release/deployment-branch-policies")) {
    process.stdout.write(JSON.stringify([{ branch_policies: settings.policies }]));
  } else if (endpoint.includes("/environments/release")) {
    process.stdout.write(JSON.stringify({ deployment_branch_policy: { custom_branch_policies: true } }));
  } else if (endpoint.endsWith("/rulesets/1")) {
    process.stdout.write(JSON.stringify(settings.main));
  } else if (endpoint.endsWith("/rulesets/2")) {
    process.stdout.write(JSON.stringify(settings.branches));
  } else if (endpoint.includes("/rulesets")) {
    process.stdout.write(JSON.stringify([[settings.main, settings.branches]]));
  } else {
    process.exit(2);
  }
} else {
  process.stdout.write(JSON.stringify({ data: { repository: {} } }));
}
`;

const settings = {
  main: {
    id: 1,
    name: "Protect main",
    target: "branch",
    enforcement: "active",
    rules: [{ type: "required_status_checks", parameters: { required_status_checks: [{ context: "Check", integration_id: 15368 }] } }],
  },
  branches: {
    id: 2,
    name: "Protect release branches",
    target: "branch",
    enforcement: "active",
    conditions: { ref_name: { include: ["refs/heads/release/*", "refs/heads/hotfix/*"], exclude: [] } },
    rules: [
      { type: "non_fast_forward" },
      { type: "required_linear_history" },
      { type: "pull_request" },
      { type: "required_status_checks", parameters: { required_status_checks: [{ context: "Check", integration_id: 15368 }] } },
    ],
  },
  policies: [
    { name: "release/*", type: "branch" },
    { name: "hotfix/*", type: "branch" },
  ],
};

const changelog = `# Changelog

## [Unreleased]

## [0.2.0](https://github.com/nledford/Ladderback/compare/v0.1.0...v0.2.0) - 2026-12-01

### Added

- Same-day hotfixes
`;

/** release-plz.toml's `ladderback` package as it makes each GitHub release a draft (decision 246). */
const draftFirst = '[[package]]\nname = "ladderback"\ngit_release_enable = true\ngit_release_draft = true\n';

/**
 * An `origin` whose main has the tags given, `scripts/release-branch.ts`, a
 * draft-first release-plz.toml and the release notes' scripts from v0.2.0 on,
 * and a clone of it to run the script in, with stand-ins for `release-plz`
 * and `gh` on its PATH.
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
  write("release-plz.toml", draftFirst);
  write("CHANGELOG.md", changelog);
  git(origin, "commit", "--quiet", "-m", "ci: cut a same-day hotfix release from the last tag (#2)");
  // Annotated, as release-plz makes every tag: `ls-remote` lists the tag object, then its commit as `v0.2.0^{}`.
  git(origin, "tag", "--annotate", "--message", "chore: Release package ladderback version 0.2.0", "v0.2.0");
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
  writeFileSync(join(bin, "settings.json"), JSON.stringify(settings));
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

test("branch creation refuses missing protection or release environment policies before making branches", () => {
  for (const [args, missing] of [
    [["soak-branch", "v0.3.0-rc.1"], "release/*"],
    [["hotfix", "v0.2.0", "6"], "hotfix/*"],
  ] as const) {
    const { origin, work, git, run } = repositories();
    const root = join(work, "..");
    const config = join(root, "bin", "settings.json");
    try {
      if (missing === "release/*") git(origin, "tag", "v0.3.0-rc.1", "v0.2.0");
      merge(origin, git, "notes.txt", "a note\n", "fix: keep a note (#6)");
      writeFileSync(config, JSON.stringify({ ...settings, policies: settings.policies.filter((p) => p.name !== missing) }));
      const noPolicy = run(...args);
      assert.equal(noPolicy.status, 1);
      assert.match(noPolicy.stderr, /release environment.*deployment branch/i);
      writeFileSync(config, JSON.stringify({ ...settings, branches: { ...settings.branches, enforcement: "disabled" } }));
      const noRules = run(...args);
      assert.equal(noRules.status, 1);
      assert.match(noRules.stderr, /ruleset/i);
      writeFileSync(
        config,
        JSON.stringify({ ...settings, branches: { ...settings.branches, rules: settings.branches.rules.slice(0, 3) } }),
      );
      const noChecks = run(...args);
      assert.equal(noChecks.status, 1);
      assert.match(noChecks.stderr, /ruleset.*required checks/i);
      assert.equal(git(work, "branch", "--list").trim(), "* main");
    } finally {
      rmSync(root, { recursive: true, force: true });
    }
  }
});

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

/**
 * A `gh` that knows the GitHub release of a tag when `release-<tag>` beside
 * it holds its `--json isDraft,assets` view, and a `docker` that finds an
 * image when `image-<registry>` beside it exists.
 */
const fakeGhReleases = `#!/usr/bin/env node
const { existsSync, readFileSync } = require("node:fs");
const { join } = require("node:path");
const [command, verb, tag, ...rest] = process.argv.slice(2);
if (command !== "release" || verb !== "view" || rest.join(" ") !== "--json isDraft,assets") process.exit(2);
const failure = join(__dirname, "gh-fails");
if (existsSync(failure)) {
  process.stderr.write(readFileSync(failure, "utf8"));
  process.exit(1);
}
const file = join(__dirname, \`release-\${tag}\`);
if (!existsSync(file)) {
  process.stderr.write("release not found\\n");
  process.exit(1);
}
process.stdout.write(readFileSync(file, "utf8"));
`;
const fakeDocker = `#!/usr/bin/env node
const { existsSync, readFileSync } = require("node:fs");
const { join } = require("node:path");
const [buildx, imagetools, inspect, ref, ...rest] = process.argv.slice(2);
if (buildx !== "buildx" || imagetools !== "imagetools" || inspect !== "inspect" || rest.length > 0) process.exit(2);
const failure = join(__dirname, "docker-fails");
if (existsSync(failure)) {
  process.stderr.write(readFileSync(failure, "utf8"));
  process.exit(1);
}
if (existsSync(join(__dirname, \`image-\${ref.split("/")[0]}\`))) process.exit(0);
process.stderr.write(\`ERROR: \${ref}: not found\\n\`);
process.exit(1);
`;

test("released-tag prints the tag and the next step for GITHUB_OUTPUT, nothing when the release is whole, and fails otherwise", () => {
  const { origin, work, git, run } = repositories();
  const root = join(work, "..");
  const bin = join(root, "bin");
  writeFileSync(join(bin, "gh"), fakeGhReleases);
  writeFileSync(join(bin, "docker"), fakeDocker);
  chmodSync(join(bin, "docker"), 0o755);
  const release = join(bin, "release-v0.2.0");
  // As `gh release view --json isDraft,assets` prints it.
  const view = (draft: boolean, names: string[], state = (_name: string) => "uploaded") =>
    JSON.stringify({ assets: names.map((name) => ({ name, size: 1, state: state(name) })), isDraft: draft });
  try {
    // At v0.2.0's commit, as a rerun of its release run or a branch cut from it first is, with release-plz reporting nothing.
    git(work, "checkout", "--quiet", "v0.2.0");
    const missing = run("released-tag", "[]");
    assert.equal(missing.status, 0, String(missing.stderr));
    assert.equal(missing.stdout, "tag=v0.2.0\nnext=create\n");
    writeFileSync(release, view(true, ["install.sh"]));
    const draft = run("released-tag", "[]");
    assert.equal(draft.status, 0, String(draft.stderr));
    assert.equal(draft.stdout, "tag=v0.2.0\nnext=build\n");
    writeFileSync(release, view(false, published("0.2.0")));
    // Signed out, in both registries.
    writeFileSync(join(bin, "image-ghcr.io"), "");
    const image = run("released-tag", "[]");
    assert.equal(image.status, 0, String(image.stderr));
    assert.equal(image.stdout, "tag=v0.2.0\nnext=image\n");
    writeFileSync(join(bin, "image-docker.io"), "");
    const none = run("released-tag", "[]");
    assert.equal(none.status, 0, String(none.stderr));
    assert.equal(none.stdout, "tag=\nnext=\n");
    writeFileSync(release, view(false, published("0.2.0").slice(1)));
    const partial = run("released-tag", "[]");
    assert.equal(partial.status, 1);
    assert.match(partial.stderr, /its GitHub release was published without SHA256SUMS: /);
    // A file whose upload never finished is listed, but isn't there.
    writeFileSync(
      release,
      view(false, published("0.2.0"), (name) => (name === "SHA256SUMS" ? "starter" : "uploaded")),
    );
    const unfinished = run("released-tag", "[]");
    assert.equal(unfinished.status, 1);
    assert.match(unfinished.stderr, /its GitHub release was published without SHA256SUMS: /);
    // A registry that can't be asked fails the run rather than skip or repeat the images.
    writeFileSync(release, view(false, published("0.2.0")));
    writeFileSync(join(bin, "docker-fails"), "ERROR: toomanyrequests: You have reached your unauthenticated pull rate limit\n");
    const limited = run("released-tag", "[]");
    rmSync(join(bin, "docker-fails"));
    assert.equal(limited.status, 1);
    assert.match(
      limited.stderr,
      /docker buildx imagetools inspect ghcr\.io\/nledford\/ladderback:0\.2\.0 failed: ERROR: toomanyrequests/,
    );
    assert.equal(limited.stdout, "");
    // Nor does GitHub failing read as a release that isn't there, which would draft one.
    writeFileSync(join(bin, "gh-fails"), "HTTP 404: Not Found (https://api.github.com/graphql)\n");
    const down = run("released-tag", "[]");
    rmSync(join(bin, "gh-fails"));
    assert.equal(down.status, 1);
    assert.match(down.stderr, /gh release view v0\.2\.0 failed: HTTP 404: Not Found/);
    assert.equal(down.stdout, "");
    // main's head has version 0.2.0 too, but v0.2.0 isn't its release: an ordinary push.
    git(work, "checkout", "--quiet", "main");
    const elsewhere = run("released-tag", JSON.stringify(untagged));
    assert.equal(elsewhere.status, 0, String(elsewhere.stderr));
    assert.equal(elsewhere.stdout, "tag=\nnext=\n");
    // A push that released ladderback doesn't ask origin, here unreachable.
    renameSync(origin, `${origin}.away`);
    const made = run("released-tag", JSON.stringify([{ package_name: "ladderback", prs: [], tag: "v0.2.0" }]));
    renameSync(`${origin}.away`, origin);
    assert.equal(made.status, 0, String(made.stderr));
    assert.equal(made.stdout, "tag=v0.2.0\nnext=build\n");
    // One that didn't must ask it: an origin that can't be read is never a tag that isn't there.
    git(work, "checkout", "--quiet", "v0.2.0");
    renameSync(origin, `${origin}.away`);
    const unread = run("released-tag", "[]");
    renameSync(`${origin}.away`, origin);
    assert.equal(unread.status, 1);
    assert.match(unread.stderr, /git ls-remote --tags origin refs\/tags\/v0\.2\.0/);
    assert.equal(unread.stdout, "");
    // Asked of origin, not of the clone's tags: without the tag there, nothing to finish.
    git(work, "checkout", "--quiet", "v0.2.0");
    git(origin, "tag", "--delete", "v0.2.0");
    const untaggedVersion = run("released-tag", "[]");
    assert.equal(untaggedVersion.status, 0, String(untaggedVersion.stderr));
    assert.equal(untaggedVersion.stdout, "tag=\nnext=\n");
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

/**
 * A `gh` whose `api` lists the tags of the releases in `releases` beside it,
 * or fails as `api-fails` says, and whose `release create` writes its
 * arguments and standard input to `created`.
 */
const fakeGhDraft = `#!/usr/bin/env node
const { existsSync, readFileSync, writeFileSync } = require("node:fs");
const { join } = require("node:path");
const args = process.argv.slice(2);
if (args[0] === "api") {
  if (args.slice(1).join(" ") !== "--paginate repos/{owner}/{repo}/releases --jq .[].tag_name") process.exit(2);
  const failure = join(__dirname, "api-fails");
  if (existsSync(failure)) {
    process.stderr.write(readFileSync(failure, "utf8"));
    process.exit(1);
  }
  process.stdout.write(readFileSync(join(__dirname, "releases"), "utf8"));
} else if (args[0] === "release" && args[1] === "create") {
  writeFileSync(join(__dirname, "created"), JSON.stringify({ args: args.slice(1), notes: readFileSync(0, "utf8") }));
} else {
  process.exit(2);
}
`;

test("draft makes the GitHub release of a tag that has none, and never a second one for a tag gh couldn't read", () => {
  const { work, git, run } = repositories();
  const root = join(work, "..");
  const bin = join(root, "bin");
  writeFileSync(join(bin, "gh"), fakeGhDraft);
  const created = join(bin, "created");
  try {
    git(work, "checkout", "--quiet", "v0.2.0");
    // gh says "release not found" when its read of a published release fails and the tag has no draft.
    writeFileSync(join(bin, "releases"), "v0.2.0\nv0.1.0\n");
    const published = run("draft", "v0.2.0");
    assert.equal(published.status, 1);
    assert.match(published.stderr, /v0\.2\.0 has a GitHub release already, which gh couldn't read: rerun the failed jobs/);
    assert.equal(existsSync(created), false);
    writeFileSync(join(bin, "api-fails"), "HTTP 502: Bad Gateway (https://api.github.com/repos/nledford/Ladderback/releases)\n");
    const down = run("draft", "v0.2.0");
    rmSync(join(bin, "api-fails"));
    assert.equal(down.status, 1);
    assert.match(down.stderr, /HTTP 502: Bad Gateway/);
    assert.equal(existsSync(created), false);
    writeFileSync(join(bin, "releases"), "v0.2.0-rc.1\nv0.1.0\n");
    const made = run("draft", "v0.2.0");
    assert.equal(made.status, 0, String(made.stderr));
    assert.deepEqual(JSON.parse(readFileSync(created, "utf8")), {
      args: ["create", "v0.2.0", "--draft", "--verify-tag", "--title", "Ladderback v0.2.0", "--notes-file", "-"],
      notes: "### Added\n\n- Same-day hotfixes\n",
    });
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
    // A tag whose release-plz.toml publishes the GitHub release before the workflow attaches its files.
    git(origin, "checkout", "--quiet", "-b", "published-first", "v0.2.0");
    merge(origin, git, "release-plz.toml", draftFirst.replace("git_release_draft = true\n", ""), "chore: release v0.3.0-rc.2");
    git(origin, "tag", "v0.3.0-rc.2");
    git(origin, "checkout", "--quiet", "main");
    const publishedFirst = run("soak-branch", "v0.3.0-rc.2");
    assert.equal(publishedFirst.status, 1);
    assert.match(publishedFirst.stderr, /v0\.3\.0-rc\.2 predates draft-first releases \(decision 246\)/);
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
