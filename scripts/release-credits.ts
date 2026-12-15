// Credits outside contributors in a release's notes (technical design §12.1,
// #2293). A line whose pull request an outside contributor wrote or co-wrote
// reads `- <message> (#N, thanks @user)`, and a Thanks section at the end of
// the entry lists every outside contributor whose pull request merged since
// the tag the entry's compare link starts at, `docs:`, `test:` and `ci:` ones
// included, which the changelog leaves out, with a first contribution marked.
// `Co-authored-by:` trailers count, through the GitHub account each names.
// The maintainer, bots and the AI assistant the maintainer's commits name as
// co-author are never credited, and their lines stay as they are.
//
// Two callers: release-plz runs it as a `[changelog]` postprocessor
// (release-plz.toml), the rendered entry on stdin and the credited one on
// stdout, so CHANGELOG.md, the release PR's body and the GitHub release carry
// the same text; and scripts/release-notes.ts imports `creditEntry` for the
// entry `just release-pr` writes after a release candidate or on a branch cut
// from a tag. It reads the commits from git in the current directory, or takes
// the ones release-notes.ts names, and asks GitHub through `gh`
// (signed in, or `GH_TOKEN`/`GITHUB_TOKEN` set) which pull request and
// accounts each belongs to. The pure parts are exported for
// scripts/release-credits.test.ts.

import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";

/** A GitHub account; `bot` when it isn't a person's: a bot, or a deleted account. */
export type Person = { login: string; bot?: boolean };

/** A merged pull request since the entry's tag: who opened it, and the accounts its commit names as co-authors. */
export type Pull = { number: number; author: Person; coauthors: Person[] };

/**
 * Never credited: the maintainer, the AI assistant the maintainer's commits
 * name in `Co-authored-by:`, and other AI agents whose GitHub accounts are
 * User accounts, not Bots, so `outside` can't tell them from people: Cursor's
 * agent (`cursoragent`), OpenHands (`openhands-agent`) and OpenAI's Codex
 * (`codex`). Agents that act as GitHub Apps (Copilot, Devin) are Bots already.
 */
const uncredited = ["nledford", "claude", "cursoragent", "openhands-agent", "codex"];

/** Whether a person is credited: anyone but the maintainer, a bot or the assistant. */
export function outside(person: Person): boolean {
  const login = person.login.toLowerCase();
  return !person.bot && !login.endsWith("[bot]") && !uncredited.includes(login);
}

/** A pull request's outside contributors, its author first, each once. */
function contributors(pull: Pull): string[] {
  return [...new Set([pull.author, ...pull.coauthors].filter(outside).map((p) => p.login))];
}

/**
 * The repository's address and the tag the entry's heading compares from, as
 * release-plz and scripts/release-notes.ts write it:
 * `## [0.9.0](https://github.com/o/r/compare/v0.8.0...v0.9.0) - …`; undefined
 * when the heading has no compare link (a first release).
 */
export function entryRange(entry: string): { repo: string; owner: string; name: string; from: string } | undefined {
  const m = /^## \[[^\]]+\]\((https:\/\/github\.com\/([^/\s]+)\/([^/\s]+))\/compare\/(\S+?)\.\.\.\S+?\)/m.exec(entry);
  if (!m) return undefined;
  const [, repo = "", owner = "", name = "", from = ""] = m;
  return { repo, owner, name, from };
}

/** A pull request's reference in a line: release-plz links it, `([#N](…/pull/N))`, when it knows the repository's address; `, thanks @…` before its `)` when credited already. */
const reference = /\((\[#(\d+)\]\([^)\s]*\)|#(\d+))(, thanks @[^)]*)?\)/g;

/**
 * The entry with its lines credited and the Thanks section added at its end:
 * a list line (`- …`, outside a fenced block) whose last reference to one of
 * `pulls` (its own pull request; earlier ones are pull requests its title
 * cites) has outside contributors gets `, thanks @user` inside that
 * reference's parentheses, unless they already thank someone (a candidate's
 * line folded into the release). The Thanks section lists each outside
 * contributor of `pulls` once, with their pull requests in number order, in
 * the order of their first one; `first` marks a first contribution. With no
 * outside contributor the entry comes back unchanged.
 */
export function credit(entry: string, input: { repo: string; pulls: Pull[]; first: Set<string> }): string {
  const { repo, pulls, first } = input;
  const byNumber = new Map(pulls.map((pull) => [pull.number, pull]));
  let fenced = false;
  const lines = entry.split("\n").map((line) => {
    if (line.trimStart().startsWith("```")) fenced = !fenced;
    if (fenced || !line.startsWith("- ")) return line;
    for (const m of [...line.matchAll(reference)].reverse()) {
      const pull = byNumber.get(Number(m[2] ?? m[3]));
      if (!pull) continue;
      // Credited already: the reference's own parentheses thank someone.
      if (m[4]) return line;
      const at = (m.index ?? 0) + m[0].length - 1;
      // `@a`, `@a and @b`, `@a, @b and @c`.
      const who = contributors(pull).map((login) => `@${login}`);
      if (who.length === 0) return line;
      const names = who.length < 2 ? who.join("") : `${who.slice(0, -1).join(", ")} and ${who.at(-1)}`;
      return `${line.slice(0, at)}, thanks ${names}${line.slice(at)}`;
    }
    return line;
  });
  const thanks = new Map<string, number[]>();
  for (const pull of [...pulls].sort((a, b) => a.number - b.number)) {
    for (const login of contributors(pull)) {
      const numbers = thanks.get(login) ?? [];
      if (!numbers.includes(pull.number)) numbers.push(pull.number);
      thanks.set(login, numbers);
    }
  }
  const text = lines.join("\n");
  if (thanks.size === 0) return text;
  const items = [...thanks].map(([login, numbers]) => {
    const links = numbers.map((n) => `[#${n}](${repo}/pull/${n})`).join(", ");
    return `- @${login} (${links})${first.has(login) ? ", their first contribution" : ""}`;
  });
  const [, body = "", tail = ""] = /^([\s\S]*?)(\s*)$/.exec(text) ?? [];
  return `${body}\n\n### Thanks\n\n${items.join("\n")}${tail || "\n"}`;
}

/**
 * The outside contributors of `pulls` making their first contribution: none
 * of their merged pull requests (`merged`, by login) lies outside `pulls`, and
 * no commit before the entry's tag names any of their e-mail addresses
 * (`emails`, by login) as author or co-author (`earlier`, lowercase), which
 * catches an earlier co-authorship.
 */
export function firstTimers(input: {
  pulls: Pull[];
  merged: Map<string, number[]>;
  emails: Map<string, string[]>;
  earlier: Set<string>;
}): Set<string> {
  const { pulls, merged, emails, earlier } = input;
  const these = new Set(pulls.map((pull) => pull.number));
  const out = new Set<string>();
  for (const login of new Set(pulls.flatMap(contributors))) {
    const before = (merged.get(login) ?? []).some((n) => !these.has(n));
    const known = (emails.get(login) ?? []).some((email) => earlier.has(email.toLowerCase()));
    if (!before && !known) out.add(login);
  }
  return out;
}

/** The e-mail addresses of a `git log` listing of author addresses and `Co-authored-by:` values, lowercase. */
export function addresses(log: string): Set<string> {
  const out = new Set<string>();
  for (const line of log.split("\n")) {
    const email = (/<([^>\s]+)>/.exec(line)?.[1] ?? line).trim().toLowerCase();
    if (email.includes("@")) out.add(email);
  }
  return out;
}

type Actor = { __typename?: string; login?: string } | null;
type CommitNode = {
  authors?: { nodes?: { email?: string | null; user?: { login?: string } | null }[] };
  associatedPullRequests?: { nodes?: { number: number; merged: boolean; author: Actor }[] };
} | null;
type SearchNode = { issueCount: number; nodes: ({ number?: number } | null)[] };

/** A GraphQL query's `data`, through `gh`, which takes its token from `gh auth` or the environment. */
function graphql<T>(query: string): T {
  const out = execFileSync("gh", ["api", "graphql", "-f", `query=${query}`], { encoding: "utf8", maxBuffer: 64 * 1024 * 1024 });
  // gh fails on a GraphQL error, so what it prints is the response's data.
  const response: { data: T } = JSON.parse(out);
  return response.data;
}

const git = (...args: string[]) => execFileSync("git", args, { encoding: "utf8", maxBuffer: 64 * 1024 * 1024 });

/** The merged pull requests of the commits `oids`, with the addresses each account committed under, from GitHub. */
function pullsOf(owner: string, name: string, oids: string[]): { pulls: Pull[]; emails: Map<string, string[]> } {
  const pulls = new Map<number, Pull>();
  const emails = new Map<string, string[]>();
  for (let i = 0; i < oids.length; i += 50) {
    const chunk = oids.slice(i, i + 50);
    const fields = chunk.map(
      (oid, j) =>
        `c${j}: object(oid: "${oid}") { ... on Commit { authors(first: 20) { nodes { email user { login } } } associatedPullRequests(first: 5) { nodes { number merged author { __typename login } } } } }`,
    );
    const data = graphql<{ repository: Record<string, CommitNode> }>(
      `query { repository(owner: "${owner}", name: "${name}") { ${fields.join(" ")} } }`,
    );
    chunk.forEach((_, j) => {
      const commit = data.repository[`c${j}`];
      const pr = commit?.associatedPullRequests?.nodes?.find((node) => node.merged);
      if (!commit || !pr) return;
      const authors: Person[] = [];
      for (const node of commit.authors?.nodes ?? []) {
        const login = node.user?.login;
        if (!login) continue;
        authors.push({ login });
        if (node.email) emails.set(login, [...(emails.get(login) ?? []), node.email]);
      }
      const author: Person = { login: pr.author?.login ?? "ghost", bot: pr.author?.__typename !== "User" };
      const pull = pulls.get(pr.number) ?? { number: pr.number, author, coauthors: [] };
      pull.coauthors.push(...authors.filter((a) => a.login !== author.login));
      pulls.set(pr.number, pull);
    });
  }
  return { pulls: [...pulls.values()], emails };
}

/** Each outside contributor's merged pull requests in the repository, by login. */
function mergedBy(owner: string, name: string, logins: string[]): Map<string, number[]> {
  const out = new Map<string, number[]>();
  // GitHub logins are letters, digits and hyphens, so each is safe in the query's text.
  const safe = logins.filter((login) => /^[A-Za-z0-9-]+$/.test(login));
  if (safe.length === 0) return out;
  const fields = safe.map(
    (login, i) =>
      `s${i}: search(query: "repo:${owner}/${name} is:pr is:merged author:${login}", type: ISSUE, first: 100) { issueCount nodes { ... on PullRequest { number } } }`,
  );
  const data = graphql<Record<string, SearchNode>>(`query { ${fields.join(" ")} }`);
  safe.forEach((login, i) => {
    const found = data[`s${i}`];
    const numbers = (found?.nodes ?? []).flatMap((node) => (node?.number === undefined ? [] : [node.number]));
    // More than one page: some lie outside this release, which holds far fewer.
    if (found && found.issueCount > numbers.length) numbers.push(-1);
    out.set(login, numbers);
  });
  return out;
}

/**
 * The entry credited from the repository's history and GitHub (see the top of
 * this file); unchanged with no compare link. `oids` are the commits whose
 * pull requests it credits, by default those since the entry's tag; a commit
 * picked from `main` onto a branch is known to GitHub by its commit on `main`.
 */
export function creditEntry(entry: string, oids?: string[]): string {
  const range = entryRange(entry);
  if (!range) return entry;
  const { repo, owner, name, from } = range;
  const commits =
    oids ??
    git("log", "--no-merges", "--format=%H", `${from}..HEAD`)
      .split("\n")
      .filter((oid) => /^[0-9a-f]{40}$/.test(oid));
  const { pulls, emails } = pullsOf(owner, name, commits);
  const logins = [...new Set(pulls.flatMap(contributors))];
  const merged = mergedBy(owner, name, logins);
  const earlier = addresses(git("log", "--format=%ae%n%(trailers:key=Co-authored-by,valueonly)", from));
  return credit(entry, { repo, pulls, first: firstTimers({ pulls, merged, emails, earlier }) });
}

if (import.meta.main) {
  try {
    process.stdout.write(creditEntry(readFileSync(0, "utf8")));
  } catch (error) {
    console.error(`error: ${(error as Error).message}`);
    process.exit(1);
  }
}
