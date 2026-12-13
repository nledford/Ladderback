// Tests for scripts/release-credits.ts, which credits outside contributors in
// a release's notes (technical design §12.1, #2293). `just lint` runs them with
// `node --test`.

import assert from "node:assert/strict";
import { test } from "node:test";

import { addresses, credit, entryRange, firstTimers, outside, type Pull } from "./release-credits.ts";

const repo = "https://github.com/nledford/Ladderback";

const entry = `## [0.9.0](${repo}/compare/v0.8.0...v0.9.0) - 2026-12-15

### Added

- A table for each hub ([#2100](${repo}/pull/2100))
- Pause the live updates ([#2101](${repo}/pull/2101))

### Fixed

- Keep the order ([#2102](${repo}/pull/2102))
- Upgrade croner ([#2103](${repo}/pull/2103))
`;

const maintainer = { login: "nledford" };
const assistant = { login: "claude" };

const pulls: Pull[] = [
  // The maintainer's, with the assistant as co-author.
  { number: 2100, author: maintainer, coauthors: [assistant] },
  // An outside contributor's feature.
  { number: 2101, author: { login: "ada" }, coauthors: [] },
  // The maintainer's fix, co-written by an outside contributor.
  { number: 2102, author: maintainer, coauthors: [{ login: "grace" }, assistant] },
  // A bot's.
  { number: 2103, author: { login: "dependabot", bot: true }, coauthors: [] },
  // A docs-only pull request, which the changelog leaves out.
  { number: 2095, author: { login: "fred-vu" }, coauthors: [] },
  // Ada's second, a test the changelog leaves out too.
  { number: 2110, author: { login: "ada" }, coauthors: [] },
];

test("the maintainer, bots and the assistant are never credited; anyone else is", () => {
  for (const person of [
    maintainer,
    { login: "NLedford" },
    assistant,
    { login: "dependabot", bot: true },
    { login: "renovate[bot]" },
  ]) {
    assert.equal(outside(person), false, person.login);
  }
  assert.equal(outside({ login: "fred-vu" }), true);
});

test("an outside contributor's line thanks them, a co-author's too; the maintainer's and a bot's stay as they are", () => {
  const out = credit(entry, { repo, pulls, first: new Set() });
  assert.match(out, new RegExp(`^- A table for each hub \\(\\[#2100\\]\\(${repo}/pull/2100\\)\\)$`, "m"));
  assert.match(out, new RegExp(`^- Pause the live updates \\(\\[#2101\\]\\(${repo}/pull/2101\\), thanks @ada\\)$`, "m"));
  assert.match(out, new RegExp(`^- Keep the order \\(\\[#2102\\]\\(${repo}/pull/2102\\), thanks @grace\\)$`, "m"));
  assert.match(out, new RegExp(`^- Upgrade croner \\(\\[#2103\\]\\(${repo}/pull/2103\\)\\)$`, "m"));
});

test("the Thanks section ends the entry and lists every outside contributor once, docs-only ones included, a first contribution marked", () => {
  const out = credit(entry, { repo, pulls, first: new Set(["fred-vu"]) });
  assert.equal(
    out.slice(out.indexOf("- Upgrade croner")),
    `- Upgrade croner ([#2103](${repo}/pull/2103))

### Thanks

- @fred-vu ([#2095](${repo}/pull/2095)), their first contribution
- @ada ([#2101](${repo}/pull/2101), [#2110](${repo}/pull/2110))
- @grace ([#2102](${repo}/pull/2102))
`,
  );
  assert.doesNotMatch(out, /@nledford|@claude|@dependabot/);
});

test("with no outside contributor the entry stays as it is", () => {
  assert.equal(credit(entry, { repo, pulls: pulls.filter((p) => [2100, 2103].includes(p.number)), first: new Set() }), entry);
});

test("a line already thanking someone isn't thanked again, and an unlinked reference is credited too", () => {
  const folded = `## [0.9.0](${repo}/compare/v0.8.0...v0.9.0) - 2026-12-15

### Added

- Pause the live updates ([#2101](${repo}/pull/2101), thanks @ada)
- A table for each hub (#2110)
`;
  const out = credit(folded, { repo, pulls, first: new Set() });
  assert.match(out, /^- Pause the live updates \(\[#2101\]\([^)]+\), thanks @ada\)$/m);
  assert.match(out, /^- A table for each hub \(#2110, thanks @ada\)$/m);
});

test("several outside contributors on one line are thanked together", () => {
  const out = credit(entry, {
    repo,
    pulls: [{ number: 2101, author: { login: "ada" }, coauthors: [{ login: "grace" }, { login: "linus" }] }],
    first: new Set(),
  });
  assert.match(out, /, thanks @ada, @grace and @linus\)$/m);
});

test("a first contribution is one with no earlier merged pull request and no earlier commit under the person's address", () => {
  const merged = new Map([
    ["ada", [2101, 2110, 1500]],
    ["fred-vu", [2095]],
    ["grace", []],
  ]);
  const emails = new Map([
    ["fred-vu", ["Fred@example.com"]],
    ["grace", ["grace@example.com"]],
  ]);
  // Grace co-wrote an earlier commit, so this isn't her first contribution.
  const earlier = addresses("nate@nateledford.com\nGrace Hopper <Grace@Example.com>\n\n");
  assert.deepEqual(firstTimers({ pulls, merged, emails, earlier }), new Set(["fred-vu"]));
});

test("the repository and the tag come from the entry's compare link; a first release has none", () => {
  assert.deepEqual(entryRange(entry), { repo, owner: "nledford", name: "Ladderback", from: "v0.8.0" });
  assert.equal(entryRange(`## [0.9.0-rc.2](${repo}/compare/v0.9.0-rc.1...v0.9.0-rc.2) - x`)?.from, "v0.9.0-rc.1");
  assert.equal(entryRange("## [0.1.0] - 2026-01-01\n"), undefined);
});

test("other AI agents' accounts are never credited", () => {
  for (const login of ["cursoragent", "openhands-agent", "codex"]) assert.equal(outside({ login }), false, login);
});

test("a line is credited from its last reference to a pull request since the tag, its own, not one its title cites", () => {
  const cited = `## [0.9.0](${repo}/compare/v0.8.0...v0.9.0) - 2026-12-15

### Added

- Translate X ([#2121](${repo}/pull/2121)) ([#2122](${repo}/pull/2122))
- Fix the table, as ([#2095](${repo}/pull/2095)) began ([#2200](${repo}/pull/2200))
`;
  const out = credit(cited, {
    repo,
    pulls: [
      { number: 2121, author: maintainer, coauthors: [] },
      { number: 2122, author: { login: "ada" }, coauthors: [] },
      { number: 2095, author: { login: "fred-vu" }, coauthors: [] },
      { number: 2200, author: maintainer, coauthors: [] },
    ],
    first: new Set(),
  });
  assert.match(out, /^- Translate X \(\[#2121\]\([^)]+\)\) \(\[#2122\]\([^)]+\), thanks @ada\)$/m);
  assert.match(out, /^- Fix the table, as \(\[#2095\]\([^)]+\)\) began \(\[#2200\]\([^)]+\)\)$/m);
});

test('a title saying ", thanks @…" is still credited', () => {
  const titled = `## [0.9.0](${repo}/compare/v0.8.0...v0.9.0) - 2026-12-15

### Fixed

- Crash, thanks @bob for the report (#2101)
`;
  assert.match(credit(titled, { repo, pulls, first: new Set() }), /^- Crash, thanks @bob for the report \(#2101, thanks @ada\)$/m);
});

test("a fenced block and a line outside the list stay as they are, though they cite a pull request since the tag", () => {
  const prose = `## [0.9.0](${repo}/compare/v0.8.0...v0.9.0) - 2026-12-15

### Upgrading from 0.8.0

Pausing the live updates (#2101) needs a reload.

\`\`\`toml
- paused = true (#2101)
\`\`\`
`;
  const out = credit(prose, { repo, pulls, first: new Set() });
  assert.equal(out.slice(0, out.indexOf("\n\n### Thanks")), prose.trimEnd());
});
