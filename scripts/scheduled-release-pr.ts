// Create a draft release PR without giving release-plz access to any PR.
// In a clean, full checkout detached at the CI-checked SHA, run:
//   node scripts/scheduled-release-pr.ts
// Requires a full checkout, git, gh, Node, Rust and release-plz on PATH.
// Install cargo-binstall as in release.yml's action, then run
// cargo binstall release-plz@0.5.0 --force --strategies=crate-meta-data,compile --no-confirm
// (the action's default version). Set CHECKED_HEAD, GITHUB_REPOSITORY,
// GH_TOKEN (contents and pull requests write), and GITHUB_OUTPUT. GH_TOKEN
// authenticates gh, the push credential helper, and release-credits.ts.
// A fine-grained token, not GITHUB_TOKEN, is needed to trigger PR CI.
// Outputs: status=created|existing|nothing|unpublished, reason for a skip,
// and pr_url and branch on creation.
// An error is a failing step. If main moves, or another release PR opens,
// around PR creation, the draft remains open and its URL is already in the
// output and the error. The main check and PR creation cannot be atomic: main
// can advance immediately after the final check. Never auto-merge it.

import { execFileSync } from "node:child_process";
import { appendFileSync, readFileSync } from "node:fs";
import { randomUUID } from "node:crypto";

const run = (command: string, args: string[]) => execFileSync(command, args, { encoding: "utf8", maxBuffer: 64 * 1024 * 1024 }).trim();
const git = (...args: string[]) => run("git", args);
const gh = (...args: string[]) => run("gh", args);
const output = (key: string, value: string) => {
  if (process.env.GITHUB_OUTPUT) appendFileSync(process.env.GITHUB_OUTPUT, `${key}=${value}\n`);
  console.log(`${key}=${value}`);
};

function workspaceVersion(): string {
  const cargo = readFileSync("Cargo.toml", "utf8");
  const section = cargo.split(/^\[workspace\.package\]\s*$/m)[1]?.split(/^\[/m)[0] ?? "";
  const version = /^version\s*=\s*"([0-9]+\.[0-9]+\.[0-9]+(?:-(?:beta|rc)\.[0-9]+)?)"\s*$/m.exec(section)?.[1];
  if (!version) throw new Error("Cannot read the workspace version from Cargo.toml");
  return version;
}

/** An open same-repository release PR into main, other than `except`'s. */
function existingRelease(repo: string, except?: string): boolean {
  const pages: { base: { ref: string }; head: { ref: string; repo: { full_name: string } | null } }[][] = JSON.parse(
    gh("api", "--paginate", "--slurp", `repos/${repo}/pulls?state=open&base=main&per_page=100`),
  );
  return pages.some((page) =>
    page.some(
      (pr) =>
        pr.base.ref === "main" &&
        pr.head.ref.startsWith("release-plz-") &&
        pr.head.ref !== except &&
        pr.head.repo?.full_name.toLowerCase() === repo.toLowerCase(),
    ),
  );
}

function main(): void {
  const sha = process.env.CHECKED_HEAD;
  const repo = process.env.GITHUB_REPOSITORY;
  if (!sha || !/^[0-9a-f]{40}$/.test(sha) || !repo || !/^[\w.-]+\/[\w.-]+$/.test(repo) || !process.env.GH_TOKEN)
    throw new Error("Set CHECKED_HEAD to the checked full SHA, GITHUB_REPOSITORY to owner/repository, and GH_TOKEN");
  process.env.GH_REPO = repo;
  if (git("rev-parse", "HEAD") !== sha || git("status", "--porcelain"))
    throw new Error("Checkout must be clean and at the checked SHA");
  const currentMain = () => {
    const ref: { object: { sha: string } } = JSON.parse(gh("api", `repos/${repo}/git/ref/heads/main`));
    if (ref.object.sha !== sha) throw new Error(`main moved from ${sha} to ${ref.object.sha}; do not merge the draft`);
  };
  currentMain();
  if (existingRelease(repo)) {
    output("reason", "A same-repository release PR into main is already open");
    output("status", "existing");
    return;
  }
  const previousVersion = workspaceVersion();
  // No concurrency group holds this job back while main's release is tagged
  // (release.yml), so the release of main's head may not be tagged yet;
  // release-plz would misread the last release without its tag.
  if (!git("tag", "--list", `v${previousVersion}`)) {
    output("reason", `main's version ${previousVersion} has no tag v${previousVersion} yet: its release isn't published`);
    output("status", "unpublished");
    return;
  }
  // update only changes local files; unlike release-pr it never touches PRs.
  run("release-plz", ["update"]);
  const version = workspaceVersion();
  if (version === previousVersion) {
    output("reason", "release-plz found nothing releasable");
    output("status", "nothing");
    return;
  }
  const changelog = readFileSync("CHANGELOG.md", "utf8");
  const escapedVersion = version.replaceAll(".", "\\.");
  const entry = new RegExp(`^## \\[${escapedVersion}\\][^\\n]*\\n[^]*?(?=^## \\[|$(?![^]*\\n))`, "m").exec(changelog)?.[0]?.trim();
  if (!entry) throw new Error(`release-plz changed the version to ${version} but did not produce its changelog entry`);
  currentMain();
  if (existingRelease(repo)) {
    output("reason", "A same-repository release PR into main is already open");
    output("status", "existing");
    return;
  }
  const branch = `release-plz-scheduled-${randomUUID()}`;
  git("add", "-A");
  git(
    "-c",
    "user.name=github-actions[bot]",
    "-c",
    "user.email=41898282+github-actions[bot]@users.noreply.github.com",
    "commit",
    "-m",
    `chore: release v${version}`,
  );
  // The empty lease refuses even an extraordinarily unlikely branch collision.
  process.env.GIT_TERMINAL_PROMPT = "0";
  git(
    "-c",
    "credential.helper=",
    "-c",
    "credential.helper=!gh auth git-credential",
    "push",
    `--force-with-lease=refs/heads/${branch}:`,
    `https://github.com/${repo}.git`,
    `HEAD:refs/heads/${branch}`,
  );
  output("branch", branch);
  currentMain();
  if (existingRelease(repo)) {
    output("reason", "A same-repository release PR into main appeared before creation");
    output("status", "existing");
    return;
  }
  const url = gh(
    "pr",
    "create",
    "--repo",
    repo,
    "--base",
    "main",
    "--head",
    branch,
    "--draft",
    "--title",
    `chore: release v${version}`,
    "--body",
    entry,
    "--label",
    "release",
  );
  output("pr_url", url);
  currentMain();
  // A release PR opened after the last check now sits beside the draft.
  if (existingRelease(repo, branch))
    throw new Error(`another release PR into main is open beside the draft ${url}; close one of them`);
  output("status", "created");
}

try {
  main();
} catch (error) {
  console.error(`::error::Scheduled release PR: ${error instanceof Error ? error.message : String(error)}`);
  process.exitCode = 1;
}
