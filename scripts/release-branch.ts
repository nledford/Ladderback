// Branches cut from a release tag (technical design §12.1): a hotfix cut from
// the last release when `main` isn't soaked (decision 229), and a release
// candidate's soak branch (decision 230). Both take a fix that merged to
// `main` the same way, `git cherry-pick -x` of its squash commit, refused when
// it conflicts; this script makes the local branches and commits and prints
// the commands that push them, which the maintainer runs.
//
//   node scripts/release-branch.ts hotfix <tag> <pr>
//     `hotfix/X.Y.Z` at <tag>, the last release `vX.Y.Z-1`, and on
//     `release-plz-hotfix-vX.Y.Z` the fix of pull request <pr> picked onto it
//     and `chore: release vX.Y.Z`: the version set as the release PR sets it
//     (`release-plz set-version`) and the CHANGELOG.md entry
//     (scripts/release-notes.ts). Refused unless the fix keeps the patch
//     contract (`notAFix`, `contractChanges`). The pull request of the second into the
//     first is a release PR, by its `release-plz-` branch, so merging it tags
//     and publishes `vX.Y.Z` as on `main` (release.yml).
//   node scripts/release-branch.ts soak-branch <rc tag>
//     `release/X.Y` at the candidate `vX.Y.0-rc.N`.
//   node scripts/release-branch.ts soak-fix <pr>
//     on `soak/X.Y-<pr>`, the fix of pull request <pr> picked onto `origin`'s
//     one `release/X.Y`. Only a fix; one that changes the contract makes the
//     branch's next release a candidate, so that is named, not refused.
//   node scripts/release-branch.ts released-tag <releases>
//     Prints the tag of the `ladderback` release in <releases>, release-plz's
//     `releases` output, or nothing when the push released no version of it
//     and its version's tag is at the pushed commit with its GitHub release
//     published in full (`releasedTag`). The Release workflow runs it after
//     `release`, with its token in GH_TOKEN.
//   node scripts/release-branch.ts check-main <rev> [--pulls]
//     Fails, saying why, when release-plz would make the wrong release PR
//     from `main` at <rev>: a release tag outside its history is newer than
//     its version (release-plz takes the highest `vX.Y.Z` tag of the
//     repository as the last release, whatever holds it), or, with `--pulls`,
//     a release PR into another branch is open (release-plz takes every open
//     `release-plz-` pull request for its own, closing or overwriting it).
//     The Release workflow runs it before release-plz, and `just release-pr`
//     to make such a release PR itself.
//
// A tag cut before this script existed has release workflows that release
// nothing from a branch other than `main`, so neither command cuts from one.
// The pure parts are exported for scripts/release-branch.test.ts.

import { execFileSync, spawnSync } from "node:child_process";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

import { manifestVersion } from "./build-identity.ts";
import { compare, parseVersion, type Version } from "./release-notes.ts";

/** The version after the last release `tag`, `vX.Y.Z`: its patch. Throws unless `tag` is the newest release among `tags`. */
export function nextPatch(tag: string, tags: string[]): string {
  const v = parseVersion(tag.replace(/^v/, ""));
  if (!tag.startsWith("v") || !v || v.rc !== undefined) throw new Error(`${tag} is no release tag, vX.Y.Z`);
  if (!tags.includes(tag)) throw new Error(`no tag ${tag}`);
  const newer = tags
    .map((t) => ({ t, v: t.startsWith("v") ? parseVersion(t.slice(1)) : undefined }))
    .find((n) => n.v && n.v.rc === undefined && compare(n.v, v) > 0);
  if (newer) throw new Error(`${tag} isn't the last release, ${newer.t} is newer: a hotfix is cut from the last one (decision 229)`);
  return `${v.major}.${v.minor}.${v.patch + 1}`;
}

/** The soak branch of the candidate `tag`, `vX.Y.0-rc.N`: `release/X.Y`. */
export function soakBranch(tag: string): string {
  const v = parseVersion(tag.replace(/^v/, ""));
  if (!tag.startsWith("v") || !v || v.rc === undefined || v.patch !== 0)
    throw new Error(`${tag} is no candidate of a minor, vX.Y.0-rc.N`);
  return `release/${v.major}.${v.minor}`;
}

/** The squash commit pull request `pr` merged to `main`, from `main`'s first-parent `log`: the one whose subject ends `(#pr)`. */
export function squashCommit(pr: string, log: { oid: string; subject: string }[]): { oid: string; subject: string } {
  if (!/^[1-9][0-9]*$/.test(pr)) throw new Error(`'${pr}' is no pull request number`);
  const found = log.find((c) => c.subject.endsWith(` (#${pr})`));
  if (!found) throw new Error(`#${pr} isn't merged to main: no commit on origin/main ends with (#${pr})`);
  return found;
}

/**
 * Why the commit with `message` isn't a fix a patch may hold (a `fix`, `perf`
 * or `revert` commit, not breaking by a `!` or a `BREAKING CHANGE:` footer),
 * or `undefined` when it is one.
 */
export function notAFix(message: string): string | undefined {
  const [subject = ""] = message.split("\n");
  const type = /^([a-z]+)(?:\([^)]*\))?(!)?: /.exec(subject);
  const footer = /^BREAKING[ -]CHANGE: /m.test(message.slice(subject.length));
  if (type && ["fix", "perf", "revert"].includes(type[1] ?? "") && !type[2] && !footer) return undefined;
  return `'${subject}' isn't a fix: a patch holds fix, perf and revert commits, none breaking`;
}

/** Test code, which no surface of the contract holds. */
const testCode = /(^|\/)(tests\/|tests\.rs$|test_support\.rs$|[a-z0-9_]+_tests\.rs$)/;

/**
 * What a commit changing `paths` changes of the patch contract (operations.md
 * §12.1, decision 224 point 5), one line each; none when it keeps it. Each
 * surface of the contract table maps to the paths that make it, test code
 * aside. A path can't say whether a change in it reaches the contract, so any
 * change there counts, and none elsewhere does: the maintainer still checks
 * the fix against the table.
 */
export function contractChanges(paths: string[]): string[] {
  const reasons: string[] = [];
  const rules: [RegExp, string][] = [
    [/^crates\/api\/src\//, "the wire contract (crates/api)"],
    [/^src\/(main|output|mcp_call|hub|dumps)\.rs$|^src\/hub\//, "the CLI: its commands, flags, exit codes or --json documents"],
    [/^crates\/adapters\/mcp\/src\//, "the MCP tools"],
    [/^crates\/adapters\/http\/src\//, "the API's and the sync protocol's routes"],
    [/^crates\/domain\/src\/execution\/plan_tags\.rs$/, "the snapshot tags"],
    [/^crates\/adapters\/config\/src\/(read|store|schema|tables|keys|plan)\.rs$/, "the configuration: what config.toml loads"],
    [/^crates\/adapters\/interop\/src\//, "the exported rustic profiles"],
    [/^crates\/adapters\/notify\/src\//, "the webhook JSON"],
    [/^(migrations|crates\/adapters\/store\/migrations-before-baseline)\//, "a store migration"],
  ];
  const product = paths.filter((path) => !testCode.test(path));
  for (const [pattern, what] of rules) {
    const hit = product.filter((path) => pattern.test(path));
    if (hit.length > 0) reasons.push(`it changes ${what}: ${hit.join(", ")}`);
  }
  return reasons;
}

/**
 * Why release-plz would make the wrong release PR from `main` at `version`,
 * given the tags outside its history (`elsewhere`) and the open pull
 * requests' branches (`pulls`); none when it wouldn't. A pull request from a
 * fork never counts: anyone can open one, so it would let anyone stop the
 * run, and a release PR into a branch comes from this repository's own.
 * release-plz may still close one whose branch starts `release-plz-`.
 */
export function releasePlzMisreads(input: {
  version: string;
  elsewhere: string[];
  pulls: { number: number; head: string; base: string; crossRepository: boolean }[];
}): string[] {
  const reasons: string[] = [];
  const current = parseVersion(input.version);
  if (!current) throw new Error(`main's version '${input.version}' is not X.Y.Z or X.Y.Z-rc.N`);
  const newer = input.elsewhere
    .map((tag) => ({ tag, v: tag.startsWith("v") ? parseVersion(tag.slice(1)) : undefined }))
    .filter((t): t is { tag: string; v: Version } => t.v !== undefined && t.v.rc === undefined && compare(t.v, current) > 0);
  for (const { tag } of newer) {
    reasons.push(
      `${tag} was released from another branch and is newer than main's ${input.version}; release-plz takes the highest vX.Y.Z tag as the last release, so its version and notes would be wrong: make main's next release with \`just release-pr <version>\``,
    );
  }
  for (const pull of input.pulls.filter((p) => !p.crossRepository && p.head.startsWith("release-plz-") && p.base !== "main")) {
    reasons.push(
      `release PR #${pull.number} into ${pull.base} is open, and release-plz would close or overwrite it as its own: merge or close it first`,
    );
  }
  return reasons;
}

/**
 * The tag of the `ladderback` release that release-plz's `release` just made,
 * from its `releases` output, or `""` when the push released none because
 * `v<version>`, the workspace version's tag, is at `head` already and its
 * GitHub release has every file the Release workflow attaches. Throws when it
 * released none otherwise, saying why.
 */
export function releasedTag(input: {
  releases: { package_name: string; tag: string }[];
  version: string;
  /** The pushed commit. */
  head: string;
  /** The commit `v<version>` is at on origin, if it exists; asked only when ladderback wasn't released. */
  tagCommit: () => string | undefined;
  /** The names of the files attached to the GitHub release of `v<version>`, if it exists. */
  assets: () => string[] | undefined;
}): string {
  const released = input.releases.find((release) => release.package_name === "ladderback");
  if (released) return released.tag;
  // A push of a release commit already tagged, as the first push of a branch
  // cut from a tag is: release-plz reports the crates release-plz.toml never
  // tags as released every time (#2441). It releases nothing only once the
  // run that made the tag published it; a run that stopped after release-plz
  // tagged would otherwise pass here on a rerun with nothing published.
  const { version } = input;
  const tag = `v${version}`;
  const commit = input.tagCommit();
  if (commit === undefined) {
    throw new Error(`release-plz released no ladderback tag, and ${tag} doesn't exist: ${JSON.stringify(input.releases)}`);
  }
  if (commit !== input.head) {
    throw new Error(
      `release-plz released no ladderback tag, and ${tag} is at ${commit}, not at this commit, ${input.head}: ${JSON.stringify(input.releases)}`,
    );
  }
  const assets = input.assets();
  // What the Release workflow attaches: the install script in `release`, then
  // the archives, the packages and SHA256SUMS in `publish` (release.yml).
  const missing = [
    "SHA256SUMS",
    "install.sh",
    ...["aarch64", "x86_64"].flatMap((arch) => [`ladderback-${arch}-unknown-linux-gnu.tar.xz`, `ladderback-${version}-1.${arch}.rpm`]),
    ...["amd64", "arm64"].map((arch) => `ladderback_${version}_${arch}.deb`),
  ].filter((name) => !assets?.includes(name));
  if (assets && missing.length === 0) return "";
  throw new Error(
    `${tag} is at this commit, but its GitHub release ${assets ? `lacks ${missing.join(", ")}` : "doesn't exist"}: the release run that made it hasn't finished. Wait for it, or rerun its failed jobs. If the job that failed is the one that tagged ${tag}, a rerun ends here again: as a tag is never moved or deleted, the next patch releases its changes (operations.md §12.1)`,
  );
}

const git = (...args: string[]) => execFileSync("git", args, { encoding: "utf8", maxBuffer: 64 * 1024 * 1024 }).trim();
const lines = (text: string) => text.split("\n").filter(Boolean);

/** `main`, the soak branches and the tags, as `origin` has them now. */
function fetch(): void {
  git(
    "fetch",
    "--quiet",
    "--prune",
    "--tags",
    "origin",
    "+refs/heads/main:refs/remotes/origin/main",
    "+refs/heads/release/*:refs/remotes/origin/release/*",
  );
}

/** Throws unless `tag`'s tree has this script, and with it workflows that release from its branch. */
function supported(tag: string): void {
  if (spawnSync("git", ["cat-file", "-e", `${tag}:scripts/release-branch.ts`]).status !== 0) {
    throw new Error(`${tag} predates releases from a branch cut from a tag (#2367): its release workflows would publish nothing`);
  }
}

/** Throws if any of `branches` exists here or on `origin`. */
function unused(...branches: string[]): void {
  for (const branch of branches) {
    const here = spawnSync("git", ["rev-parse", "--verify", "--quiet", `refs/heads/${branch}`]).status === 0;
    const there = git("ls-remote", "--heads", "origin", `refs/heads/${branch}`) !== "";
    if (here || there) throw new Error(`a branch ${branch} exists ${here ? "here" : "on origin"} already`);
  }
}

/** The squash commit of `pr` on `origin/main`, its whole message, and the paths it changes. */
function fix(pr: string): { oid: string; subject: string; message: string; paths: string[] } {
  const log = lines(git("log", "--first-parent", "--format=%H%x00%s", "refs/remotes/origin/main")).map((line) => {
    const [oid = "", subject = ""] = line.split("\0");
    return { oid, subject };
  });
  const commit = squashCommit(pr, log);
  return {
    ...commit,
    message: git("show", "-s", "--format=%B", commit.oid),
    paths: lines(git("diff-tree", "--no-commit-id", "--name-only", "-r", commit.oid)),
  };
}

/**
 * Runs `work` in a scratch worktree detached at `start` with `oid` picked onto
 * it (`-x`, so the commit names the one it came from), then makes `branch` at
 * its last commit. A conflicting pick is aborted and refused.
 */
function pickOnto(start: string, oid: string, branch: string, work: (dir: string) => void = () => {}): void {
  const dir = mkdtempSync(join(tmpdir(), "ladderback-pick-"));
  git("worktree", "add", "--quiet", "--detach", dir, start);
  try {
    const at = (...args: string[]) => git("-C", dir, ...args);
    const pick = spawnSync("git", ["-C", dir, "cherry-pick", "-x", oid], { encoding: "utf8" });
    if (pick.status !== 0) {
      const conflicts = lines(at("diff", "--name-only", "--diff-filter=U"));
      spawnSync("git", ["-C", dir, "cherry-pick", "--abort"]);
      throw new Error(
        conflicts.length > 0
          ? `${oid.slice(0, 9)} conflicts with ${start} in ${conflicts.join(", ")}: pick it by hand, or fix it for ${start} in a pull request of its own`
          : `git cherry-pick ${oid.slice(0, 9)} failed: ${pick.stderr.trim()}`,
      );
    }
    work(dir);
    git("branch", branch, at("rev-parse", "HEAD"));
  } finally {
    git("worktree", "remove", "--force", dir);
    rmSync(dir, { recursive: true, force: true });
  }
}

function hotfix(tag: string, pr: string): void {
  fetch();
  const version = nextPatch(tag, lines(git("tag", "--list", "v*")));
  supported(tag);
  const base = `hotfix/${version}`;
  const head = `release-plz-hotfix-v${version}`;
  unused(base, head);
  const { oid, message, paths } = fix(pr);
  const broken = [notAFix(message) ?? [], contractChanges(paths)].flat();
  if (broken.length > 0) {
    throw new Error(
      `#${pr} can't ship as a patch (operations.md §12.1):\n  - ${broken.join("\n  - ")}\nRelease it from main as a minor instead (decision 229).`,
    );
  }
  let notes = "";
  pickOnto(tag, oid, head, (dir) => {
    const at = (cmd: string, ...args: string[]) =>
      execFileSync(cmd, args, { cwd: dir, encoding: "utf8", stdio: ["ignore", "pipe", "inherit"] });
    // As the release PR does (`just release-pr`): the version in
    // `[workspace.package]` and Cargo.lock, then the entry from the commits
    // since the tag, which release-notes.ts reads as `main`'s fix.
    at("release-plz", "set-version", version);
    at("git", "checkout", "--quiet", "--", "CHANGELOG.md");
    at("node", "scripts/release-notes.ts", version);
    at("git", "add", "--update");
    at("git", "commit", "--quiet", "-m", `chore: release v${version}`, "-m", `A hotfix of ${tag} with #${pr} (decision 229).`);
    notes = at("git", "show", "HEAD:CHANGELOG.md");
  });
  git("branch", base, `${tag}^{commit}`);
  const start = notes.indexOf(`## [${version}]`);
  const end = notes.indexOf("\n## [", start + 1);
  const entry = notes.slice(start, end < 0 ? undefined : end + 1);
  // A folder of its own, which no other user or run can have made or read.
  const body = join(mkdtempSync(join(tmpdir(), "ladderback-hotfix-")), `v${version}.md`);
  writeFileSync(
    body,
    `Hotfix v${version}: ${tag} with #${pr}, made by \`just hotfix\` (decision 229).\n\n` +
      `- [ ] Checked against 12.1's contract table: \`just hotfix\` refuses a fix touching a contract path, and only the maintainer can judge the rest\n\n${entry}`,
  );
  console.log(`${base} is at ${tag}, and ${head} holds the fix and the release:\n`);
  console.log(`  ${git("log", "--format=%h %s", `${tag}..${head}`).replaceAll("\n", "\n  ")}`);
  console.log(
    `\nCheck them, and the fix against the contract table in operations.md §12.1, then push both and open the release PR into the hotfix branch:\n`,
  );
  console.log(`  git push origin ${base} ${head}`);
  console.log(
    `  gh pr create --draft --base ${base} --head ${head} --label release --title "chore: release v${version}" --body-file ${body}\n`,
  );
  console.log(
    `Merging it tags v${version} on ${base}, and the Release workflow publishes it as it does a release from main (technical design §12.1).`,
  );
}

function soak(tag: string): void {
  fetch();
  const branch = soakBranch(tag);
  if (!lines(git("tag", "--list", tag)).includes(tag)) throw new Error(`no tag ${tag}`);
  supported(tag);
  const open = lines(git("for-each-ref", "--format=%(refname:lstrip=3)", "refs/remotes/origin/release/"));
  if (open.length > 0) throw new Error(`${open.join(", ")} is soaking on origin: one soak branch at a time (decision 230)`);
  unused(branch);
  git("branch", branch, `${tag}^{commit}`);
  const v = parseVersion(tag.slice(1)) as Version;
  const release = `${v.major}.${v.minor}.0`;
  const next = `${v.major}.${v.minor + 1}.0`;
  console.log(`${branch} is at ${tag}. Push it:\n\n  git push origin ${branch}\n`);
  console.log(`From then on (decision 230):`);
  console.log(
    `  - main takes contract changes again. Its next release is the next minor's first candidate, made by hand while main's version is a candidate: just release-pr ${next}-rc.1. Its release waits until v${release} is out and ${branch} is deleted.`,
  );
  console.log(`  - A fix found during the soak merges to main first, then: just soak-fix <pr>`);
  console.log(
    `  - The next candidate or the release, on the branch: just release-pr ${release}-rc.${(v.rc ?? 0) + 1} ${branch}, or just release-pr ${release} ${branch}`,
  );
  console.log(`  - Once v${release} is out: git push origin --delete ${branch}`);
}

function soakFix(pr: string): void {
  fetch();
  const open = lines(git("for-each-ref", "--format=%(refname:lstrip=3)", "refs/remotes/origin/release/"));
  const [branch] = open;
  if (!branch || open.length > 1)
    throw new Error(
      `origin has ${open.length === 0 ? "no soak branch" : `${open.join(" and ")}`}: just soak-fix picks onto the one release/X.Y`,
    );
  const { oid, subject, message, paths } = fix(pr);
  const why = notAFix(message);
  if (why) throw new Error(`#${pr}: ${why}; only fixes are picked onto ${branch} (decision 230)`);
  const broken = contractChanges(paths);
  const head = `soak/${branch.slice("release/".length)}-${pr}`;
  unused(head);
  pickOnto(`refs/remotes/origin/${branch}`, oid, head);
  // Single-quoted, so a title pasted into a shell runs nothing.
  const title = `'${subject.replace(/ \(#\d+\)$/, "").replaceAll("'", "'\\''")}'`;
  console.log(`${head} holds #${pr} picked onto ${branch}:\n`);
  console.log(`  ${git("log", "--format=%h %s", `refs/remotes/origin/${branch}..${head}`)}`);
  if (broken.length > 0) {
    console.log(
      `\nIt touches a contract path, so the branch's next release is a new candidate (decision 230):\n  - ${broken.join("\n  - ")}`,
    );
  }
  console.log(`\nPush it and open its pull request into ${branch}:\n`);
  console.log(`  git push origin ${head}`);
  console.log(`  gh pr create --base ${branch} --head ${head} --title ${title} --body "Picks #${pr} onto ${branch} (decision 230)."`);
}

function checkMain(rev: string, withPulls: boolean): void {
  const pulls = withPulls
    ? (
        JSON.parse(
          execFileSync(
            "gh",
            ["pr", "list", "--state", "open", "--limit", "200", "--json", "number,headRefName,baseRefName,isCrossRepository"],
            { encoding: "utf8" },
          ),
        ) as {
          number: number;
          headRefName: string;
          baseRefName: string;
          isCrossRepository: boolean;
        }[]
      ).map((p) => ({ number: p.number, head: p.headRefName, base: p.baseRefName, crossRepository: p.isCrossRepository }))
    : [];
  const reasons = releasePlzMisreads({
    version: manifestVersion(git("show", `${rev}:Cargo.toml`)),
    elsewhere: lines(git("tag", "--list", "v*", "--no-merged", rev)),
    pulls,
  });
  if (reasons.length > 0) {
    // 3, not 1: the release goes by hand, where any other failure stops it.
    console.error(`error: ${reasons.join("\n")}`);
    process.exit(3);
  }
}

function releasedTagOf(releases: string): void {
  const version = manifestVersion(git("show", "HEAD:Cargo.toml"));
  const tag = `v${version}`;
  const released = releasedTag({
    releases: JSON.parse(releases) as { package_name: string; tag: string }[],
    version,
    head: git("rev-parse", "HEAD"),
    // Origin's tag, not the checkout's, which may predate the push; for an
    // annotated tag, the commit it peels to (`^{}`), not the tag object.
    tagCommit: () => {
      const refs = lines(git("ls-remote", "--tags", "origin", `refs/tags/${tag}`, `refs/tags/${tag}^{}`));
      return (refs.find((line) => line.endsWith("^{}")) ?? refs[0])?.split("\t")[0];
    },
    // With the workflow's token, GH_TOKEN; `gh` fails on a release that doesn't exist.
    assets: () => {
      const view = spawnSync("gh", ["release", "view", tag, "--json", "assets", "--jq", ".assets[].name"], { encoding: "utf8" });
      if (view.status === 0) return lines(view.stdout);
      if (/release not found/.test(view.stderr)) return undefined;
      throw new Error(`gh release view ${tag} failed: ${view.stderr.trim() || view.error?.message}`);
    },
  });
  if (released) console.log(released);
}

function main(args: string[]): void {
  const [command, first, second, ...rest] = args;
  if (command === "hotfix" && first && second && rest.length === 0) hotfix(first, second);
  else if (command === "soak-branch" && first && second === undefined) soak(first);
  else if (command === "soak-fix" && first && second === undefined) soakFix(first);
  else if (command === "check-main" && first && (second === undefined || second === "--pulls") && rest.length === 0) {
    checkMain(first, second === "--pulls");
  } else if (command === "released-tag" && first && second === undefined) {
    releasedTagOf(first);
  } else {
    console.error(
      "usage: node scripts/release-branch.ts hotfix <tag> <pr> | soak-branch <rc tag> | soak-fix <pr> | check-main <rev> [--pulls] | released-tag <releases>",
    );
    process.exit(2);
  }
}

if (import.meta.main) {
  try {
    main(process.argv.slice(2));
  } catch (error) {
    console.error(`error: ${(error as Error).message}`);
    process.exit(1);
  }
}
