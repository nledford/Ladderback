// Tests for scripts/release-notes.ts, the release notes `just release-pr`
// writes after a release candidate, when release-plz opens no release PR
// (technical design §12.1, #1669). `just lint` runs them with `node --test`.

import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { chmodSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";

import { gitEnv } from "./git-env.ts";

import { credit } from "./release-credits.ts";
import { commitLine, nextRelease, releaseNotes } from "./release-notes.ts";

const repo = "https://github.com/nledford/Ladderback";

const header = `# Changelog

All notable changes to Ladderback are listed here.

## [Unreleased]
`;

const rc1 = `## [0.6.0-rc.1](${repo}/compare/v0.5.0...v0.6.0-rc.1) - 2026-11-20

### Upgrading from 0.5.0

Stop 0.5.0 first, then install 0.6.0.

\`\`\`sh
### not a heading: a comment in a shell block
rustic tag
\`\`\`

### Breaking

- The wire names say machine (#1631).

### Added

- A Docker image ([#1196](${repo}/pull/1196))

### Fixed

- A fix in rc.1 ([#1200](${repo}/pull/1200))
`;

const rc2 = `## [0.6.0-rc.2](${repo}/compare/v0.6.0-rc.1...v0.6.0-rc.2) - 2026-11-26

### Upgrading

From 0.6.0-rc.1: install this release and restart Ladderback.

### Added

- A hub's start page is its dashboard ([#1667](${repo}/pull/1667))
`;

const older = `## [0.5.0](${repo}/compare/v0.4.0...v0.5.0) - 2026-10-01

### Added

- Something from 0.5.0
`;

const changelog = `${header}\n${rc2}\n${rc1}\n${older}`;

const commits = [
  { message: "feat(web): show the hub's machines (#1670)" },
  { message: "docs: say so in the guide (#1671)" },
  { message: "fix: keep the dashboard's order (#1672)" },
  { message: "chore: release v0.6.0-rc.2 (#1668)" },
  { message: "perf: draw the table once (#1673)" },
  { message: "refactor!: rename the hub's table (#1674)" },
  { message: "feat: a key file per hub (#1675)\n\nBREAKING CHANGE: the old key file is read no more." },
  { message: "Merge something unconventional" },
];

test("a commit's line is release-plz's: the description capitalized, the PR linked; skipped types have none", () => {
  assert.deepEqual(commitLine({ message: "feat(web): show the hub's machines (#1670)" }, repo), {
    group: "Added",
    line: `- Show the hub's machines ([#1670](${repo}/pull/1670))`,
  });
  assert.deepEqual(commitLine({ message: "fix: keep the order" }, repo), { group: "Fixed", line: "- Keep the order" });
  assert.deepEqual(commitLine({ message: "perf: faster" }, repo), { group: "Changed", line: "- Faster" });
  assert.deepEqual(commitLine({ message: "revert: undo it" }, repo), { group: "Changed", line: "- Undo it" });
  for (const type of ["docs", "test", "chore", "ci", "build", "refactor", "style"]) {
    assert.equal(commitLine({ message: `${type}: nothing to say` }, repo), undefined, type);
  }
  assert.equal(commitLine({ message: "Merge branch 'x'" }, repo), undefined);
});

test("a breaking change of any type goes under Breaking, with its footer's description", () => {
  assert.deepEqual(commitLine({ message: "refactor!: rename the table" }, repo), { group: "Breaking", line: "- Rename the table" });
  assert.deepEqual(commitLine({ message: "feat: a key file\n\nBREAKING CHANGE: the old one is gone." }, repo), {
    group: "Breaking",
    line: "- A key file: the old one is gone.",
  });
});

test("the next candidate's entry goes above the last one's, from its tag, the older entries untouched", () => {
  const out = releaseNotes({
    changelog,
    version: "0.6.0-rc.3",
    tags: ["v0.5.0", "v0.6.0-rc.1", "v0.6.0-rc.2"],
    commits,
    date: "2026-11-27",
  });
  const entry = `## [0.6.0-rc.3](${repo}/compare/v0.6.0-rc.2...v0.6.0-rc.3) - 2026-11-27

### Breaking

- Rename the hub's table ([#1674](${repo}/pull/1674))
- A key file per hub ([#1675](${repo}/pull/1675)): the old key file is read no more.

### Added

- Show the hub's machines ([#1670](${repo}/pull/1670))

### Changed

- Draw the table once ([#1673](${repo}/pull/1673))

### Fixed

- Keep the dashboard's order ([#1672](${repo}/pull/1672))
`;
  assert.equal(out, `${header}\n${entry}\n${rc2}\n${rc1}\n${older}`);
});

test("the final release's entry folds in every candidate's since the last release, keeping theirs below", () => {
  const out = releaseNotes({
    changelog,
    version: "0.6.0",
    tags: ["v0.4.0", "v0.5.0", "v0.6.0-rc.1", "v0.6.0-rc.2"],
    commits: [{ message: "fix: the last fix (#1680)" }, { message: "feat: one more thing (#1681)" }],
    date: "2026-12-01",
  });
  const entry = `## [0.6.0](${repo}/compare/v0.5.0...v0.6.0) - 2026-12-01

### Upgrading from 0.5.0

Stop 0.5.0 first, then install 0.6.0.

\`\`\`sh
### not a heading: a comment in a shell block
rustic tag
\`\`\`

### Breaking

- The wire names say machine (#1631).

### Added

- A Docker image ([#1196](${repo}/pull/1196))
- A hub's start page is its dashboard ([#1667](${repo}/pull/1667))
- One more thing ([#1681](${repo}/pull/1681))

### Fixed

- A fix in rc.1 ([#1200](${repo}/pull/1200))
- The last fix ([#1680](${repo}/pull/1680))
`;
  assert.equal(out, `${header}\n${entry}\n${rc2}\n${rc1}\n${older}`);
});

test("the final release thanks every outside contributor since the last release once, in place of the candidates' Thanks", () => {
  const thanked = `## [0.6.0-rc.2](${repo}/compare/v0.6.0-rc.1...v0.6.0-rc.2) - 2026-11-26

### Added

- A hub's start page is its dashboard ([#1667](${repo}/pull/1667), thanks @ada)

### Thanks

- @ada ([#1667](${repo}/pull/1667)), their first contribution
`;
  const pulls = [
    { number: 1667, author: { login: "ada" }, coauthors: [] },
    { number: 1679, author: { login: "fred-vu" }, coauthors: [] },
    { number: 1680, author: { login: "nledford" }, coauthors: [{ login: "grace" }] },
    { number: 1681, author: { login: "nledford" }, coauthors: [] },
  ];
  const out = releaseNotes({
    changelog: `${header}\n${thanked}\n${rc1}\n${older}`,
    version: "0.6.0",
    tags: ["v0.5.0", "v0.6.0-rc.1", "v0.6.0-rc.2"],
    commits: [
      { message: "docs: a guide (#1679)" },
      { message: "fix: the last fix (#1680)" },
      { message: "feat: one more thing (#1681)" },
    ],
    date: "2026-12-01",
    credit: (entry) => credit(entry, { repo, pulls, first: new Set(["ada", "fred-vu"]) }),
  });
  const entry = out.slice(out.indexOf("## [0.6.0]("), out.indexOf("## [0.6.0-rc.2]("));
  assert.match(entry, /^- A hub's start page is its dashboard \(\[#1667\]\([^)]+\), thanks @ada\)$/m);
  assert.match(entry, /^- The last fix \(\[#1680\]\([^)]+\), thanks @grace\)$/m);
  assert.match(entry, /^- One more thing \(\[#1681\]\([^)]+\)\)$/m);
  assert.ok(
    entry.endsWith(`### Thanks

- @ada ([#1667](${repo}/pull/1667)), their first contribution
- @fred-vu ([#1679](${repo}/pull/1679)), their first contribution
- @grace ([#1680](${repo}/pull/1680))

`),
    entry,
  );
  assert.equal(entry.match(/### Thanks/g)?.length, 1);
  // The candidate's own entry stays as it was.
  assert.ok(out.includes(thanked));
});

test("the final release with no commits since the last candidate still gets its entry", () => {
  const out = releaseNotes({
    changelog,
    version: "0.6.0",
    tags: ["v0.5.0", "v0.6.0-rc.1", "v0.6.0-rc.2"],
    commits: [],
    date: "2026-12-01",
  });
  assert.match(
    out,
    /## \[0\.6\.0\]\(https:\/\/github\.com\/nledford\/Ladderback\/compare\/v0\.5\.0\.\.\.v0\.6\.0\) - 2026-12-01\n\n### Upgrading from 0\.5\.0\n/,
  );
  assert.ok(out.indexOf("## [0.6.0](") < out.indexOf("## [0.6.0-rc.2]("));
});

test("a later candidate's upgrade notes from the last release replace an earlier one's, and text above the sections stays", () => {
  const rc2Restating = `## [0.6.0-rc.2](${repo}/compare/v0.6.0-rc.1...v0.6.0-rc.2) - 2026-11-26

The hub's first candidate to try.

### Upgrading from 0.5.0

Stop 0.5.0, retag the snapshots, then install 0.6.0.
`;
  const out = releaseNotes({
    changelog: `${header}\n${rc2Restating}\n${rc1}\n${older}`,
    version: "0.6.0",
    tags: ["v0.5.0", "v0.6.0-rc.1", "v0.6.0-rc.2"],
    commits: [],
    date: "2026-12-01",
  });
  const entry = out.slice(out.indexOf("## [0.6.0]("), out.indexOf("## [0.6.0-rc.2]("));
  assert.match(
    entry,
    /^## \[0\.6\.0\]\(.*\) - 2026-12-01\n\nThe hub's first candidate to try\.\n\n### Upgrading from 0\.5\.0\n\nStop 0\.5\.0, retag the snapshots, then install 0\.6\.0\.\n\n### Breaking\n/,
  );
  assert.doesNotMatch(entry, /Stop 0\.5\.0 first/);
});

test("a breaking change's footer runs to the next footer, as in a squashed commit", () => {
  const message = `fix!: tools refuse a bad argument (#751)

* test: MCP tool arguments

Closes #725

BREAKING CHANGE: a bad argument is now a tool result
marked as an error.

* fix!: the tools take \`operation\`

Closes #724

BREAKING CHANGE: \`id\` is refused.`;
  assert.deepEqual(commitLine({ message }, repo), {
    group: "Breaking",
    line: `- Tools refuse a bad argument ([#751](${repo}/pull/751)): a bad argument is now a tool result\nmarked as an error.\n\n* fix!: the tools take \`operation\``,
  });
});

test("the version must follow the last candidate: its next candidate or its release", () => {
  const tags = ["v0.5.0", "v0.6.0-rc.1", "v0.6.0-rc.2"];
  assert.deepEqual(nextRelease("0.6.0-rc.3", tags), { from: "v0.6.0-rc.2", since: "v0.6.0-rc.2", candidates: [] });
  assert.deepEqual(nextRelease("0.6.0", tags), { from: "v0.5.0", since: "v0.6.0-rc.2", candidates: ["0.6.0-rc.1", "0.6.0-rc.2"] });
  assert.throws(() => nextRelease("0.6.0-rc.2", tags), /already tagged/);
  assert.throws(() => nextRelease("0.6.0-rc.1", tags), /already tagged/);
  assert.throws(() => nextRelease("0.7.0", tags), /0\.6\.0-rc\.2/);
  assert.throws(() => nextRelease("0.7.0-rc.1", tags), /0\.6\.0-rc\.2/);
  assert.throws(() => nextRelease("0.6.1", ["v0.5.0", "v0.6.0"]), /not a release candidate/);
});

// A stand-in for `gh api graphql`, run in the test's repository: each commit's
// author name is its GitHub login, as is each `Co-authored-by:` name; the
// `(#N)` in its subject is its merged pull request; no login has merged a pull
// request before. Plain CommonJS, as Node runs a file with no extension.
const fakeGh = `#!/usr/bin/env node
const { execFileSync } = require("node:child_process");
const query = process.argv.find((a) => a.startsWith("query=")) ?? "";
const data = {};
for (const [, alias, login] of query.matchAll(/(s\\d+): search\\(query: "[^"]* author:([^"]+)"/g))
  data[alias] = login === "linus" ? { issueCount: 101, nodes: [] } : { issueCount: 0, nodes: [] };
const repository = {};
for (const [, alias, oid] of query.matchAll(/(c\\d+): object\\(oid: "([0-9a-f]{40})"\\)/g)) {
  const [name, email, subject, trailers] = execFileSync("git", ["show", "-s", "--format=%an%x00%ae%x00%s%x00%(trailers:key=Co-authored-by,valueonly)", oid], { encoding: "utf8" }).split("\\0");
  const coauthors = trailers.split("\\n").map((t) => /^(.+) <(.+)>$/.exec(t.trim())).filter(Boolean);
  const number = /\\(#(\\d+)\\)$/.exec(subject)?.[1];
  repository[alias] = {
    authors: { nodes: [{ email, user: name === "deleted" ? null : { login: name } }, ...coauthors.map(([, login, mail]) => ({ email: mail, user: { login } }))] },
    associatedPullRequests: { nodes: number ? [{ number: Number(number), merged: true, author: name === "deleted" ? null : { __typename: name === "dependabot" ? "Bot" : "User", login: name } }] : [] },
  };
}
if (Object.keys(repository).length > 0) data.repository = repository;
process.stdout.write(JSON.stringify({ data }));
`;

test("run in a repository, it writes CHANGELOG.md from the commits since the last tag, crediting outside contributors", () => {
  const dir = mkdtempSync(join(tmpdir(), "release-notes-"));
  const bin = mkdtempSync(join(tmpdir(), "release-notes-gh-"));
  try {
    const git = (...args: string[]) =>
      execFileSync(
        "git",
        ["-c", "user.name=nledford", "-c", "user.email=n@n", "-c", "commit.gpgsign=false", "-c", "tag.gpgsign=false", ...args],
        { cwd: dir, env: gitEnv(), encoding: "utf8" },
      );
    writeFileSync(join(bin, "gh"), fakeGh);
    chmodSync(join(bin, "gh"), 0o755);
    git("init", "--quiet", "--initial-branch=main");
    writeFileSync(join(dir, "CHANGELOG.md"), `${header}\n${rc1}\n${older}`);
    git("add", ".");
    git("commit", "--quiet", "-m", "chore: release v0.5.0");
    git("tag", "v0.5.0");
    git("commit", "--quiet", "--allow-empty", "-m", "chore: release v0.6.0-rc.1");
    git("tag", "v0.6.0-rc.1");
    git("commit", "--quiet", "--allow-empty", "-m", "feat: a new thing (#1700)", "-m", "Co-authored-by: grace <grace@example.com>");
    git("commit", "--quiet", "--allow-empty", "--author=fred-vu <fred@example.com>", "-m", "docs: about it (#1701)");
    git("commit", "--quiet", "--allow-empty", "--author=dependabot <d@example.com>", "-m", "fix: bump a crate (#1702)");
    git("commit", "--quiet", "--allow-empty", "--author=deleted <x@example.com>", "-m", "fix: an old fix (#1703)");
    git("commit", "--quiet", "--allow-empty", "--author=linus <linus@example.com>", "-m", "fix: again (#1704)");
    // More than one query's worth (50) of commits after them, so theirs are asked about in a second one.
    for (let i = 0; i < 50; i++) git("commit", "--quiet", "--allow-empty", "-m", `chore: tidy ${i}`);
    execFileSync(process.execPath, [join(import.meta.dirname, "release-notes.ts"), "0.6.0-rc.2", "--date", "2026-11-28"], {
      cwd: dir,
      env: { ...gitEnv(), PATH: `${bin}:${process.env.PATH ?? ""}` },
    });
    const out = readFileSync(join(dir, "CHANGELOG.md"), "utf8");
    const entry = `## [0.6.0-rc.2](${repo}/compare/v0.6.0-rc.1...v0.6.0-rc.2) - 2026-11-28

### Added

- A new thing ([#1700](${repo}/pull/1700), thanks @grace)

### Fixed

- Bump a crate ([#1702](${repo}/pull/1702))
- An old fix ([#1703](${repo}/pull/1703))
- Again ([#1704](${repo}/pull/1704), thanks @linus)

### Thanks

- @grace ([#1700](${repo}/pull/1700)), their first contribution
- @fred-vu ([#1701](${repo}/pull/1701)), their first contribution
- @linus ([#1704](${repo}/pull/1704))
`;
    assert.equal(out, `${header}\n${entry}\n${rc1}\n${older}`);
  } finally {
    rmSync(dir, { recursive: true, force: true });
    rmSync(bin, { recursive: true, force: true });
  }
});
