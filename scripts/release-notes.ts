// The release notes `just release-pr` writes when release-plz can't make the
// release (technical design §12.1, #1669, #2367): after a release candidate,
// on a soak or hotfix branch, and on `main` after a release tagged on one. In
// git-only mode release-plz skips pre-release tags when it looks for the last
// release, so after `vX.Y.Z-rc.N` it finds nothing to release, and its
// `set-version` renames the newest CHANGELOG.md entry instead of adding one;
// and it takes the highest `vX.Y.Z` tag of the repository as the last release,
// whatever branch holds it. This adds the entry release-plz would write, from
// the commits since the last tag of any kind in the branch's history
// (`release-plz.toml`'s `commit_parsers` and `body`), above the others:
//
// - for the next candidate, X.Y.Z-rc.N+1, an entry of its own, compared with
//   vX.Y.Z-rc.N;
// - for the release, X.Y.Z, one entry compared with the last release before
//   the candidates, folding in every candidate's entry and the commits since
//   the last one. A section a candidate's notes share is merged, in release
//   order; a candidate's "Upgrading" notes are left out, except "Upgrading
//   from <the last release>", and of those only the newest candidate's, which
//   restates the others. The candidates' own entries stay below it;
// - for a new version after a release (a hotfix's patch, `main`'s next minor
//   after a hotfix), or after a candidate whose line went on on its soak
//   branch, `release/X.Y` (`main`'s next minor), an entry compared with the
//   last tag, or for a release with the newest release before it, which may
//   be tagged on another branch.
//
// A commit picked onto the branch from `main` (`git cherry-pick -x`, the
// `(cherry picked from commit …)` line kept by the squash merge) stands for
// the commit it was picked from: its line and its credits are that one's, not
// those of the pull request that picked it (scripts/release-branch.ts).
//
// The entry is then credited as release-plz's is (scripts/release-credits.ts):
// outside contributors thanked on their lines, and a Thanks section for every
// one since the tag the entry compares with, which for the release replaces
// the candidates' own.
//
// Run in a checkout after `release-plz set-version <version>` with
// CHANGELOG.md as it was: `node scripts/release-notes.ts <version>
// [--date YYYY-MM-DD]`. It reads the tags and `origin`'s soak branches
// (`release/*`) as fetched. The pure parts are exported for
// scripts/release-notes.test.ts.

import { execFileSync } from "node:child_process";
import { readFileSync, writeFileSync } from "node:fs";

import { creditEntry } from "./release-credits.ts";

/** A commit's message, and the commit GitHub knows it by when that isn't the one in the branch (`oid`). */
export type Commit = { message: string; oid?: string };

export type Version = { major: number; minor: number; patch: number; rc?: number };

const part = "(0|[1-9][0-9]*)";
const versionPattern = new RegExp(`^${part}\\.${part}\\.${part}(?:-rc\\.${part})?$`);

export function parseVersion(text: string): Version | undefined {
  const m = versionPattern.exec(text);
  if (!m) return undefined;
  return { major: Number(m[1]), minor: Number(m[2]), patch: Number(m[3]), rc: m[4] === undefined ? undefined : Number(m[4]) };
}

/** Semver order for X.Y.Z and X.Y.Z-rc.N: a candidate sorts before its release. */
export function compare(a: Version, b: Version): number {
  return (
    a.major - b.major ||
    a.minor - b.minor ||
    a.patch - b.patch ||
    (a.rc ?? Number.POSITIVE_INFINITY) - (b.rc ?? Number.POSITIVE_INFINITY) ||
    0
  );
}

const base = (v: Version) => `${v.major}.${v.minor}.${v.patch}`;

/** release-plz's groups, in its order (`<!-- N -->` in `commit_parsers`). */
const groups: [RegExp, string][] = [
  [/^feat$/, "Added"],
  [/^(perf|revert)$/, "Changed"],
  [/^fix$/, "Fixed"],
];

/** A footer's first line (`Token: value` or `Token #value`), which ends the footer before it. */
const footerToken = /^(BREAKING[ -]CHANGE|[A-Za-z][\w-]*)(: | #)/;

/**
 * The CHANGELOG.md line release-plz writes for a commit, and its section:
 * `Breaking` for a breaking change of any type (`!` or a `BREAKING CHANGE:`
 * footer, kept by `protect_breaking_commits`), else Added, Changed or Fixed;
 * `undefined` for a skipped type or a message that isn't a Conventional Commit.
 * A footer's description runs to the next footer, as in a squashed commit
 * whose `Closes #N` follows it.
 */
export function commitLine(commit: Commit, repo: string): { group: string; line: string } | undefined {
  // release-plz's default preprocessor links each `(#N)` to its pull request.
  const message = commit.message.replace(/\(#(\d+)\)/g, `([#$1](${repo}/pull/$1))`);
  const [subject = "", ...rest] = message.split("\n");
  const m = /^([a-z]+)(?:\([^)]*\))?(!)?: (.+)$/.exec(subject.trim());
  if (!m) return undefined;
  const [, type = "", bang, description = ""] = m;
  const start = rest.findIndex((line) => /^BREAKING[ -]CHANGE: /.test(line));
  const text = description.charAt(0).toUpperCase() + description.slice(1);
  if (bang || start >= 0) {
    let why = "";
    if (start >= 0) {
      const end = rest.findIndex((line, i) => i > start && footerToken.test(line));
      why = rest
        .slice(start, end < 0 ? undefined : end)
        .join("\n")
        .replace(/^BREAKING[ -]CHANGE: /, "")
        .trim();
    }
    return { group: "Breaking", line: `- ${text}${why && why !== description ? `: ${why}` : ""}` };
  }
  const group = groups.find(([pattern]) => pattern.test(type))?.[1];
  return group ? { group, line: `- ${text}` } : undefined;
}

/** The release tags among `tags` (`vX.Y.Z`, `vX.Y.Z-rc.N`), oldest first. */
function releaseTags(tags: string[]): { tag: string; v: Version }[] {
  return tags
    .map((tag) => ({ tag, v: tag.startsWith("v") ? parseVersion(tag.slice(1)) : undefined }))
    .filter((t): t is { tag: string; v: Version } => t.v !== undefined)
    .sort((a, b) => compare(a.v, b.v));
}

/**
 * What the release `version` follows, given the tags in the branch's history
 * (`tags`), the other tags of the repository (`elsewhere`) and the soak
 * branches on `origin` (`soaking`, as `release/X.Y`): `from`, the tag its
 * compare link starts at; `since`, the tag its commits start after; and for a
 * release after candidates, those `candidates`, oldest first.
 *
 * After a candidate, `version` is its next candidate or its release; or, once
 * that candidate's line goes on on its soak branch (the branch exists, or a
 * tag of that version lies outside this history), a new minor, X.Y.0 or its
 * first candidate, never a patch of the line that moved. After a release it
 * is any newer version, a candidate's first. Either way no tag anywhere may
 * hold it, and a version whose line has a tag elsewhere newer than this
 * branch's goes on on that branch, not here.
 *
 * A release (not a candidate) becomes GitHub's latest release, so it may not
 * be older than a release tagged elsewhere, nor newer than a line still
 * soaking on its branch, which would release later and become the latest
 * in its place. A release compares with the newest release before it,
 * or before its first candidate, wherever that release is tagged.
 */
export function nextRelease(
  version: string,
  tags: string[],
  { elsewhere = [], soaking = [] }: { elsewhere?: string[]; soaking?: string[] } = {},
): { from: string; since: string; candidates: string[] } {
  const wanted = parseVersion(version);
  if (!wanted) throw new Error(`version '${version}' is not X.Y.Z or X.Y.Z-rc.N (no leading zeros)`);
  const tagged = releaseTags(tags);
  const other = releaseTags(elsewhere);
  if ([...tagged, ...other].some((t) => compare(t.v, wanted) === 0)) throw new Error(`${version} is already tagged`);
  const last = tagged.at(-1);
  if (!last) throw new Error(`no release tag in this branch's history for ${version} to follow`);
  const ahead = other.find((t) => base(t.v) === base(wanted) && compare(t.v, last.v) > 0);
  if (ahead) throw new Error(`${base(wanted)}'s releases go on where ${ahead.tag} is, not on this branch`);
  if (wanted.rc === undefined) {
    const newer = other.find((t) => t.v.rc === undefined && compare(t.v, wanted) > 0);
    if (newer) throw new Error(`${newer.tag} is released already: ${version} would become the latest release in its place`);
    const older = soaking.find((branch) => {
      const [major, minor] = branch.slice("release/".length).split(".").map(Number);
      return ((major ?? 0) - wanted.major || (minor ?? 0) - wanted.minor) < 0;
    });
    if (older) {
      throw new Error(
        `${older} is soaking, and its release would become the latest in place of ${version}: release it and delete the branch first, or give ${base(wanted)}-rc.N`,
      );
    }
  }
  // The newest release before `v`, wherever it is tagged.
  const releasedBefore = (v: Version) =>
    [...tagged, ...other]
      .filter((t) => t.v.rc === undefined && compare(t.v, v) < 0)
      .sort((a, b) => compare(a.v, b.v))
      .at(-1);
  if (last.v.rc === undefined || base(wanted) !== base(last.v)) {
    const line = `release/${last.v.major}.${last.v.minor}`;
    if (last.v.rc !== undefined) {
      const moved = soaking.includes(line) || other.some((t) => base(t.v) === base(last.v));
      if (!moved) {
        throw new Error(
          `${version} doesn't follow ${last.tag.slice(1)}: give ${base(last.v)}-rc.${last.v.rc + 1} or ${base(last.v)}, or cut ${line} first (just soak-branch)`,
        );
      }
      if (wanted.patch !== 0 || (wanted.major - last.v.major || wanted.minor - last.v.minor) <= 0) {
        throw new Error(`${version} isn't a new minor, X.Y.0: ${last.v.major}.${last.v.minor}'s releases go on on ${line}`);
      }
    }
    if (compare(wanted, last.v) <= 0) throw new Error(`${version} doesn't follow ${last.tag.slice(1)}: give a newer version`);
    if (wanted.rc !== undefined && wanted.rc !== 1)
      throw new Error(`${version} is no first candidate: a new version's is ${base(wanted)}-rc.1`);
    const from = wanted.rc === undefined ? (releasedBefore(wanted)?.tag ?? last.tag) : last.tag;
    return { from, since: last.tag, candidates: [] };
  }
  if (wanted.rc !== undefined && wanted.rc <= last.v.rc) {
    throw new Error(`${version} doesn't follow ${last.tag.slice(1)}: give ${base(last.v)}-rc.${last.v.rc + 1} or ${base(last.v)}`);
  }
  if (wanted.rc !== undefined) return { from: last.tag, since: last.tag, candidates: [] };
  const candidates = tagged.filter((t) => base(t.v) === base(wanted) && t.v.rc !== undefined);
  const first = candidates[0] ?? last;
  const before = releasedBefore(first.v);
  if (!before) throw new Error(`no release before ${first.tag} to compare ${version} with`);
  return { from: before.tag, since: last.tag, candidates: candidates.map((t) => t.tag.slice(1)) };
}

type Section = { title: string; body: string[] };

/**
 * The `###` sections of an entry's text, a fenced code block's lines kept
 * whole; any text above the first, under the title `""`. Empty ones are left out.
 */
function sections(entry: string): Section[] {
  const out: Section[] = [{ title: "", body: [] }];
  let fenced = false;
  for (const line of entry.split("\n").slice(1)) {
    if (line.trimStart().startsWith("```")) fenced = !fenced;
    const heading = fenced ? undefined : /^### (.+)$/.exec(line);
    if (heading) out.push({ title: (heading[1] ?? "").trim(), body: [] });
    else out.at(-1)?.body.push(line);
  }
  for (const s of out) {
    while (s.body[0] === "") s.body.shift();
    while (s.body.at(-1) === "") s.body.pop();
  }
  return out.filter((s) => s.title !== "" || s.body.length > 0);
}

/** Each release entry's text by version, as `## [version]` starts it, up to the next entry. */
export function entries(changelog: string): Map<string, string> {
  const out = new Map<string, string>();
  const starts = [...changelog.matchAll(/^## \[([^\]]+)\]/gm)];
  starts.forEach((m, i) => {
    const end = starts[i + 1]?.index ?? changelog.length;
    out.set(m[1] ?? "", changelog.slice(m.index, end));
  });
  return out;
}

/** The sections of the commits' lines, oldest first, as release-plz groups them. */
function commitSections(commits: Commit[], repo: string): Section[] {
  const out: Section[] = [];
  for (const commit of commits) {
    const line = commitLine(commit, repo);
    if (!line) continue;
    let section = out.find((s) => s.title === line.group);
    if (!section) {
      section = { title: line.group, body: [] };
      out.push(section);
    }
    section.body.push(line.line);
  }
  return out;
}

/** Text above the sections, then Upgrading notes, Breaking, release-plz's groups and any other section. */
function rank(title: string): number {
  if (title === "") return -1;
  if (title.startsWith("Upgrading")) return 0;
  const order = ["Breaking", "Added", "Changed", "Fixed"].indexOf(title);
  return order < 0 ? 5 : order + 1;
}

/** Sections with the same title merged, the earlier's lines first, in `rank` order. */
function merge(lists: Section[][]): Section[] {
  const out: Section[] = [];
  for (const s of lists.flat()) {
    const same = out.find((o) => o.title === s.title);
    if (!same) out.push({ title: s.title, body: [...s.body] });
    else if (s.body.length > 0)
      same.body.push(...(same.body.length > 0 && !(s.body[0] ?? "").startsWith("- ") ? [""] : []), ...s.body);
  }
  return out.sort((a, b) => rank(a.title) - rank(b.title));
}

/**
 * CHANGELOG.md with the entry for `version` added above the newest one, from
 * the `commits` since the last tag, oldest first, and for a release after
 * candidates their entries folded in, their Thanks sections left out; then
 * passed through `credit` (see the top of this file).
 */
export function releaseNotes(input: {
  changelog: string;
  version: string;
  tags: string[];
  elsewhere?: string[];
  soaking?: string[];
  commits: Commit[];
  date: string;
  credit?: (entry: string) => string;
}): string {
  const { changelog, version, tags, elsewhere, soaking, commits, date, credit = (entry: string) => entry } = input;
  const repo = /\((https:\/\/github\.com\/[^/\s]+\/[^/\s]+)\/compare\//.exec(changelog)?.[1];
  if (!repo) throw new Error("CHANGELOG.md has no compare link to take the repository's address from");
  const known = entries(changelog);
  if (known.has(version)) throw new Error(`CHANGELOG.md already has an entry for ${version}`);
  const { from, candidates } = nextRelease(version, tags, { elsewhere, soaking });
  const last = from.slice(1);
  const upgrading = `Upgrading from ${last}`;
  const folded = candidates.map((candidate) => {
    const entry = known.get(candidate);
    if (entry === undefined) throw new Error(`CHANGELOG.md has no entry for ${candidate} to fold into ${version}`);
    return sections(entry).filter((s) => s.title !== "Thanks" && (!s.title.startsWith("Upgrading") || s.title === upgrading));
  });
  // A later candidate's "Upgrading from <the last release>" replaces an earlier one's: it restates them.
  const newest = folded.findLastIndex((list) => list.some((s) => s.title === upgrading));
  const kept = folded.map((list, i) => list.filter((s) => s.title !== upgrading || i === newest));
  const body = merge([...kept, commitSections(commits, repo)])
    .map((s) => (s.title === "" ? `\n${s.body.join("\n")}\n` : `\n### ${s.title}\n\n${s.body.join("\n")}\n`))
    .join("");
  const entry = credit(`## [${version}](${repo}/compare/${from}...v${version}) - ${date}\n${body}`);
  const unreleased = /^## \[Unreleased\]\n\n?/m.exec(changelog);
  if (!unreleased) throw new Error("CHANGELOG.md has no `## [Unreleased]` heading to add the entry under");
  const at = unreleased.index + unreleased[0].length;
  return `${changelog.slice(0, at).replace(/\n*$/, "\n\n")}${entry}\n${changelog.slice(at)}`;
}

/** The `(cherry picked from commit …)` lines `git cherry-pick -x` adds, as a squash merge keeps them: the commits picked. */
export function pickedFrom(message: string): string[] {
  return [...new Set([...message.matchAll(/^\s*\(cherry picked from commit ([0-9a-f]{40})\)\s*$/gm)].map((m) => m[1] ?? ""))];
}

function main(args: string[]): void {
  const [version, flag, date] = args;
  if (!version || (flag !== undefined && (flag !== "--date" || !/^\d{4}-\d{2}-\d{2}$/.test(date ?? "")))) {
    console.error("usage: node scripts/release-notes.ts <version> [--date YYYY-MM-DD]");
    process.exit(2);
  }
  const git = (...a: string[]) => execFileSync("git", a, { encoding: "utf8" });
  const list = (text: string) => text.split("\n").filter(Boolean);
  const tags = list(git("tag", "--list", "v*", "--merged", "HEAD"));
  const elsewhere = list(git("tag", "--list", "v*", "--no-merged", "HEAD"));
  // As the last fetch saw them (`just release-pr` fetches them with --prune).
  const soaking = list(git("for-each-ref", "--format=%(refname:lstrip=3)", "refs/remotes/origin/release/"));
  const { from, since } = nextRelease(version, tags, { elsewhere, soaking });
  /** The commits after `tag`, oldest first, each picked one as the commit it names. */
  const commitsAfter = (tag: string): Commit[] => {
    const fields = git("log", "--reverse", "--no-merges", "--format=%H%x00%B%x00", `${tag}..HEAD`).split("\0");
    const out: Commit[] = [];
    for (let i = 0; i + 1 < fields.length; i += 2) {
      const oid = (fields[i] ?? "").trim();
      const message = (fields[i + 1] ?? "").trim();
      const picked = pickedFrom(message);
      if (picked.length === 0) out.push({ message, oid });
      // The picked commit is `main`'s, which the checkout has fetched.
      for (const original of picked) out.push({ message: git("show", "-s", "--format=%B", original).trim(), oid: original });
    }
    return out;
  };
  // The lines come from the commits since the last tag; the credits, as
  // release-plz's, from all since the tag the entry compares with, so a
  // release after candidates thanks the candidates' contributors too.
  const commits = commitsAfter(since);
  const credited = from === since ? commits : commitsAfter(from);
  const oids = credited.flatMap((commit) => (commit.oid ? [commit.oid] : []));
  const today = new Date();
  const local = `${today.getFullYear()}-${String(today.getMonth() + 1).padStart(2, "0")}-${String(today.getDate()).padStart(2, "0")}`;
  const changelog = readFileSync("CHANGELOG.md", "utf8");
  writeFileSync(
    "CHANGELOG.md",
    releaseNotes({
      changelog,
      version,
      tags,
      elsewhere,
      soaking,
      commits,
      date: date ?? local,
      credit: (entry) => creditEntry(entry, oids),
    }),
  );
}

if (import.meta.main) {
  try {
    main(process.argv.slice(2));
  } catch (error) {
    console.error(`error: ${(error as Error).message}`);
    process.exit(1);
  }
}
