// Tests for scripts/changed-paths.sh, which ci.yml's `changes` job runs to
// sort a pull request's paths and labels into CI's lanes. Each test builds a
// small repository, commits a change on a branch and reads the lanes the
// script answers. `just lint` runs them with `node --test`.

import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { copyFileSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, unlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { test } from "node:test";

import { git as gitIn, gitEnv } from "./git-env.ts";

const script = join(import.meta.dirname, "changed-paths.sh");

type Files = Record<string, string | null>;

// What the script printed, one entry per `name=value` line.
type Lanes = Record<string, string>;

// Commits `files` (null deletes one) on a branch off a base that holds
// `repo` and `setup`, and answers the script's exit status, lanes and message.
function lanes(files: Files, setup: Files = {}, ...args: string[]) {
  const dir = mkdtempSync(join(tmpdir(), "changed-paths-"));
  const git = (...gitArgs: string[]) => {
    const result = gitIn(dir, ["-c", "user.name=t", "-c", "user.email=t@example.com", ...gitArgs]);
    assert.equal(result.status, 0, result.stderr);
  };
  const write = (changes: Files) => {
    for (const [path, content] of Object.entries(changes)) {
      if (content === null) {
        unlinkSync(join(dir, path));
      } else {
        mkdirSync(dirname(join(dir, path)), { recursive: true });
        writeFileSync(join(dir, path), content);
      }
    }
  };
  try {
    mkdirSync(join(dir, "scripts"));
    copyFileSync(script, join(dir, "scripts", "changed-paths.sh"));
    git("init", "-q", "-b", "main");
    write({ "README.md": "base\n", ...repo, ...setup });
    git("add", "-A");
    git("commit", "-q", "-m", "base");
    git("checkout", "-q", "-b", "change");
    write(files);
    git("add", "-A");
    git("commit", "-q", "--allow-empty", "-m", "change");
    const result = spawnSync("bash", [join(dir, "scripts", "changed-paths.sh"), "main", "HEAD", ...args], {
      env: gitEnv(),
      encoding: "utf8",
    });
    const out: Lanes = {};
    for (const line of result.stdout.split("\n")) {
      const at = line.indexOf("=");
      if (at > 0) out[line.slice(0, at)] = line.slice(at + 1);
    }
    return { status: result.status, lanes: out, why: result.stderr.trim() };
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

// The red-first label, which keeps its British spelling (AGENTS.md).
const redFirst = `behaviour`;

const code = { "crates/domain/src/lib.rs": "fn f() {}\n" };

const manifest = (name: string) => `[package]\nname = "${name}"\nversion = "0.1.0"\n`;

// What every test's base holds: the Justfile's gated crates and the ones a
// pull request mutates (decision 180), and their manifests; `web` is gated
// but not mutated on a pull request.
const repo: Files = {
  Justfile:
    'mutants_packages := "--package domain --package app --package secrets --package web"\n' +
    'mutants_pr_packages := "--package domain --package app --package secrets"\n',
  "crates/domain/Cargo.toml": manifest("domain"),
  "crates/app/Cargo.toml": manifest("app"),
  "crates/adapters/secrets/Cargo.toml": manifest("secrets"),
  "crates/web/Cargo.toml": manifest("web"),
};

// The crates whose changed code a pull request's mutation shards test, unless
// it changes CI itself: `mutants_pr_packages`' folders, in git's order.
const invariantCrates = "crates/adapters/secrets crates/app crates/domain";

// What a change to CI itself, or one with no files, answers: every job.
const everything = {
  "docs-only": "false",
  guide: "false",
  service: "true",
  ui: "true",
  macos: "true",
  mutants: "true",
  "mutants-crates": "",
};

test("a change to docs and Markdown alone is docs-only and reaches neither the services, the engines nor macOS", () => {
  const result = lanes({
    "docs/design/x.md": "text\n",
    "README.md": "changed\n",
    "LICENSE-MIT": "text\n",
    ".github/ISSUE_TEMPLATE/bug.yml": "name: bug\n",
  });
  assert.equal(result.status, 0);
  assert.deepEqual(result.lanes, {
    "docs-only": "true",
    guide: "false",
    service: "false",
    ui: "false",
    macos: "false",
    mutants: "false",
    "mutants-crates": invariantCrates,
  });
});

test("a change to the guide alone, or with other docs, is docs-only and runs the guide's example tests", () => {
  const alone = lanes({ "docs/guide/first-plan.md": "text\n" });
  assert.deepEqual(alone.lanes, {
    "docs-only": "true",
    guide: "true",
    service: "false",
    ui: "false",
    macos: "false",
    mutants: "false",
    "mutants-crates": invariantCrates,
  });
  const withDocs = lanes({ "docs/guide/book.toml": "[book]\n", "docs/design/x.md": "text\n", "README.md": "changed\n" });
  assert.equal(withDocs.lanes["docs-only"], "true");
  assert.equal(withDocs.lanes.guide, "true");
});

test("a change to the guide and to code is no docs-only change", () => {
  const result = lanes({ "docs/guide/first-plan.md": "text\n", "crates/adapters/config/src/lib.rs": "fn f() {}\n" });
  assert.equal(result.lanes["docs-only"], "false");
});

test("a path that only starts like the guide's folder is no guide change", () => {
  assert.equal(lanes({ "docs/guide.md": "text\n", "docs/guides/x.md": "text\n" }).lanes.guide, "false");
});

test("Markdown under crates/ counts as code", () => {
  assert.equal(lanes({ "crates/domain/README.md": "text\n" }).lanes["docs-only"], "false");
});

test("a path the script doesn't know counts as code and reaches neither the services, the engines, macOS nor the mutants", () => {
  assert.deepEqual(lanes({ "tools/new.py": "print()\n" }).lanes, {
    "docs-only": "false",
    guide: "false",
    service: "false",
    ui: "false",
    macos: "false",
    mutants: "false",
    "mutants-crates": invariantCrates,
  });
});

test("the web UI turns on the engines alone", () => {
  assert.deepEqual(lanes({ "crates/web/src/lib.rs": "fn f() {}\n" }).lanes, {
    "docs-only": "false",
    guide: "false",
    service: "false",
    ui: "true",
    macos: "false",
    mutants: "false",
    "mutants-crates": invariantCrates,
  });
});

test("what the engines render differently, and what installs them, turns them on", () => {
  for (const path of [
    "crates/web/style.css",
    "crates/web/index.html",
    "crates/web/tailwind.css",
    "crates/web/src/components/button.rs",
    "ui-tests/steps/x.ts",
    "ui-tests/support/world.ts",
    "ui-tests/package.json",
    ".github/actions/browser/action.yml",
    ".github/actions/npm-ci/action.yml",
    "scripts/install-browser.sh",
    "scripts/web-packages.sh",
  ]) {
    assert.equal(lanes({ [path]: "x\n" }).lanes.ui, "true", path);
  }
});

test("the text, the server and the scenarios leave the engines to main", () => {
  for (const path of [
    "crates/l10n/src/lib.rs",
    "crates/l10n/locales/en-US/ui.ftl",
    "crates/adapters/http/src/lib.rs",
    "crates/adapters/http/src/response_headers.rs",
    "crates/adapters/http/src/sign_in.rs",
    "crates/adapters/http/src/downloads.rs",
    "crates/adapters/http/src/request_checks.rs",
    "features/ui/x.feature",
    "rust-toolchain.toml",
    "DESIGN.md",
  ]) {
    assert.equal(lanes({ [path]: "x\n" }).lanes.ui, "false", path);
  }
  assert.equal(lanes({ "features/a/x.feature": "@ui\nFeature: x\n" }).lanes.ui, "false", "an @ui scenario elsewhere");
});

test("the browsers label turns on the engines, whatever its case", () => {
  assert.equal(lanes(code, {}, "browsers").lanes.ui, "true");
  assert.equal(lanes(code, {}, "Browsers").lanes.ui, "true");
  assert.equal(lanes(code, {}, "browser", "no browsers").lanes.ui, "false", "a label that only resembles it");
  assert.equal(lanes(code).lanes.ui, "false");
});

test("the platform adapter reaches the services and macOS, not the engines", () => {
  const result = lanes({ "crates/adapters/platform/src/lib.rs": "fn f() {}\n" });
  assert.equal(result.lanes.service, "true");
  assert.equal(result.lanes.macos, "true");
  assert.equal(result.lanes.ui, "false");
});

test("the services run for their adapter, their script and the install-service code alone", () => {
  for (const path of ["crates/adapters/platform/src/launchd.rs", "scripts/service-contract.sh", "src/service.rs"]) {
    assert.equal(lanes({ [path]: "x\n" }).lanes.service, "true", path);
  }
  for (const path of [
    "src/main.rs",
    "src/composition.rs",
    "Cargo.lock",
    "Cargo.toml",
    "crates/domain/Cargo.toml",
    "crates/web/src/lib.rs",
  ]) {
    assert.equal(lanes({ [path]: "x\n" }).lanes.service, "false", path);
  }
});

test("guarded child starters and macOS test configuration run the macOS check", () => {
  for (const path of [
    "crates/adapters/hooks/src/lib.rs",
    "crates/adapters/hooks/tests/contract.rs",
    "crates/adapters/engine/src/rclone.rs",
    "crates/adapters/engine/src/retention.rs",
    "crates/adapters/engine/tests/retention.rs",
    "crates/adapters/engine/tests/retention_shutdown.rs",
    "tests/steps/rclone_stand_in.rs",
    "src/composition.rs",
    "src/composition/startup.rs",
    ".config/nextest.toml",
    "clippy.toml",
  ]) {
    assert.equal(lanes({ [path]: "x\n" }).lanes.macos, "true", path);
  }
});

test("what macOS builds differently turns on its Check", () => {
  for (const path of [
    "crates/adapters/platform/src/lib.rs",
    "crates/adapters/secrets/src/lib.rs",
    "crates/adapters/secrets/Cargo.toml",
    "crates/lifeline/src/guard.rs",
    "src/service.rs",
    "src/main.rs",
    "Cargo.toml",
    "crates/domain/Cargo.toml",
    "Cargo.lock",
    "rust-toolchain.toml",
    ".cargo/config.toml",
  ]) {
    assert.equal(lanes({ [path]: "x\n" }).lanes.macos, "true", path);
  }
  for (const path of [
    "crates/domain/src/lib.rs",
    "crates/web/style.css",
    "features/ui/x.feature",
    ".cargo/mutants.toml",
  ]) {
    assert.equal(lanes({ [path]: "fn f() {}\n" }).lanes.macos, "false", path);
  }
});

test("a Rust file that names an operating system turns on macOS's Check", () => {
  const file = "crates/domain/src/paths.rs";
  assert.equal(lanes({ [file]: '#[cfg(target_os = "linux")]\nfn f() {}\n' }).lanes.macos, "true", "target_os");
  assert.equal(lanes({ [file]: "// The keychain on macOS\nfn f() {}\n" }).lanes.macos, "true", "macOS, in any case");
  assert.equal(lanes({ [file]: "fn f() {}\n" }).lanes.macos, "false");
  assert.equal(lanes({ "ui-tests/steps/x.ts": "// macOS\n" }).lanes.macos, "false", "only a Rust file is read");
});

test("a Rust file counts by what it held as well as what it holds", () => {
  const file = "crates/domain/src/paths.rs";
  const linuxOnly = '#[cfg(target_os = "linux")]\nfn f() {}\n';
  assert.equal(lanes({ [file]: null }, { [file]: '#[cfg(target_os = "macos")]\nfn f() {}\n' }).lanes.macos, "true", "deleted");
  assert.equal(lanes({ [file]: null }, { [file]: "fn f() {}\n" }).lanes.macos, "false");
  assert.equal(lanes({ [file]: "fn f() {}\n" }, { [file]: linuxOnly }).lanes.macos, "true", "a cfg the change takes out");
  assert.equal(lanes({ [file]: "fn g() {}\n" }, { [file]: "fn f() {}\n" }).lanes.macos, "false");
});

test("a change to CI itself runs every job", () => {
  for (const path of [
    ".github/workflows/ci.yml",
    ".github/workflows/red-first.yml",
    ".github/actions/setup-rust/action.yml",
    "Justfile",
  ]) {
    assert.deepEqual(lanes({ [path]: "x\n" }).lanes, everything, path);
  }
  assert.deepEqual(lanes({ "scripts/changed-paths.sh": changedSelf }).lanes, everything, "this script");
});

// This script with a change that leaves it working, since the test runs the
// copy the change commits.
const changedSelf = `${readFileSync(script, "utf8")}# a change\n`;

// What a change answers that reaches none of the lanes a pull request can
// skip: code, but no service, engine, macOS or mutation run.
const noLane = {
  "docs-only": "false",
  guide: "false",
  service: "false",
  ui: "false",
  macos: "false",
  mutants: "false",
  "mutants-crates": invariantCrates,
};

test("a script no skippable job runs, or a script's test, is code that turns on no lane", () => {
  for (const path of [
    "scripts/check-crate-graph.ts",
    "scripts/decision-index.ts",
    "scripts/red-first.ts",
    "scripts/last-completed-mutation-run.sh",
    "scripts/estimate-mutant-shards.sh",
    "scripts/mutant-packages.sh",
    "scripts/changed-paths.test.ts",
  ]) {
    const result = lanes({ [path]: "x\n" });
    assert.deepEqual(result.lanes, noLane, path);
    assert.equal(result.why, "", path);
  }
});

test("a script that macOS's Check runs turns it on, and nothing else", () => {
  for (const path of [
    "scripts/install-rustic.sh",
    "scripts/with-test-home.sh",
    "scripts/with-skip-log.sh",
    "scripts/test-home-runner.sh",
    "scripts/install.sh",
    "scripts/install-restart.ts",
    "scripts/install-signing.ts",
    "scripts/translations.ts",
    "scripts/git-env.ts",
  ]) {
    assert.deepEqual(lanes({ [path]: "x\n" }).lanes, { ...noLane, macos: "true" }, path);
  }
});

test("a script both macOS's Check and the engines run turns on both", () => {
  for (const path of ["scripts/web-packages.sh", "scripts/build-identity.ts"]) {
    assert.deepEqual(lanes({ [path]: "x\n" }).lanes, { ...noLane, ui: "true", macos: "true" }, path);
  }
});

test("a script the engines' jobs or their build run turns on the engines alone", () => {
  for (const path of [
    "scripts/install-browser.sh",
    "scripts/ui-build.sh",
    "scripts/ui-shards.ts",
    "scripts/ui-artifact.ts",
    "scripts/precompress.ts",
  ]) {
    assert.deepEqual(lanes({ [path]: "x\n" }).lanes, { ...noLane, ui: "true" }, path);
  }
});

test("the services' script turns on the services alone", () => {
  assert.deepEqual(lanes({ "scripts/service-contract.sh": "x\n" }).lanes, { ...noLane, service: "true" });
});

test("the scripts that size the mutation shards or check their builds run them over every gated crate, unless no-behavior-change", () => {
  for (const path of ["scripts/plan-mutant-shards.sh", "scripts/check-mutant-builds.sh"]) {
    const script = { [path]: "x\n" };
    assert.deepEqual(lanes(script).lanes, { ...noLane, mutants: "true", "mutants-crates": "" }, path);
    assert.equal(lanes(script, {}, "no-behavior-change").lanes.mutants, "false", path);
  }
});

test("a script with no row in the table runs every job and says so", () => {
  for (const path of ["scripts/new.sh", "scripts/tools/check-crate-graph.ts"]) {
    const result = lanes({ [path]: "x\n" });
    assert.equal(result.status, 0);
    assert.deepEqual(result.lanes, everything, path);
    assert.match(result.why, new RegExp(`^${path} has no row`), path);
  }
  const withCode = lanes({ "scripts/new.sh": "x\n", "crates/web/src/lib.rs": "fn f() {}\n" });
  assert.deepEqual(withCode.lanes, everything);
  const withListed = lanes({ "scripts/new.sh": "x\n", "scripts/decision-index.ts": "x\n" });
  assert.deepEqual(withListed.lanes, everything);
});

// The table is enforced: a script added under scripts/ without a row would
// run every job on each pull request that touches it, so it fails here until
// it says which lanes it feeds.
test("every script in this folder has a row in the table", () => {
  // Recursive: a file in a folder below scripts/ needs a row too.
  const scripts = readdirSync(import.meta.dirname, { withFileTypes: true, recursive: true })
    .filter((entry) => !entry.isDirectory() && !entry.name.endsWith(".test.ts") && !entry.name.endsWith(".md"))
    .map((entry) => `scripts/${join(entry.parentPath, entry.name).slice(import.meta.dirname.length + 1)}`)
    .filter((path) => !path.includes("/node_modules/"));
  assert.ok(scripts.includes("scripts/changed-paths.sh"));
  const result = lanes(Object.fromEntries(scripts.map((path) => [path, path === "scripts/changed-paths.sh" ? changedSelf : "x\n"])));
  assert.equal(result.status, 0);
  assert.equal(result.why, "", "a script with no row in scripts/changed-paths.sh's table of scripts");
});

test("Markdown among the scripts is docs, not a change to CI", () => {
  const result = lanes({ "scripts/README.md": "text\n" });
  assert.equal(result.lanes["docs-only"], "true");
  assert.equal(result.lanes.mutants, "false");
  assert.equal(result.lanes.ui, "false");
});

test("a change with no files runs every job", () => {
  assert.deepEqual(lanes({}).lanes, everything);
});

test("a change to CI itself under no-behavior-change runs every job but the mutants", () => {
  assert.deepEqual(lanes({ Justfile: "x\n" }, {}, "no-behavior-change").lanes, { ...everything, mutants: "false" });
});

test("the Justfile's pull-request crates are gated crates of this repository", () => {
  const root = join(import.meta.dirname, "..");
  const justfile = readFileSync(join(root, "Justfile"), "utf8");
  const list = (name: string) =>
    (new RegExp(`^${name} := "(.*)"$`, "m").exec(justfile)?.[1] ?? "").split(" ").filter((word) => word !== "--package");
  const gated = list("mutants_packages");
  const names = gitIn(root, ["ls-files", "crates"])
    .stdout.split("\n")
    .filter((path) => path.endsWith("/Cargo.toml"))
    .map((path) => /^name = "(.*)"$/m.exec(readFileSync(join(root, path), "utf8"))?.[1]);
  const onPullRequests = list("mutants_pr_packages");
  assert.ok(onPullRequests.length > 0, "the Justfile has mutants_pr_packages");
  for (const name of onPullRequests) {
    assert.ok(gated.includes(name), `${name} is in mutants_packages`);
    assert.ok(names.includes(name), `${name} is a crate under crates/`);
  }
});

test("the pull request's crates are the ones the Justfile names", () => {
  const justfile = 'mutants_pr_packages := "--package web --package domain"\n';
  const result = lanes({ "crates/web/src/lib.rs": "fn f() {}\n" }, { Justfile: justfile });
  assert.equal(result.lanes.mutants, "true");
  assert.equal(result.lanes["mutants-crates"], "crates/domain crates/web");
  assert.equal(lanes({ "crates/app/src/lib.rs": "fn f() {}\n" }, { Justfile: justfile }).lanes.mutants, "false");
});

test("a list of crates that can't be read mutates every gated crate", () => {
  for (const justfile of [
    "default:\n",
    'mutants_pr_packages := ""\n',
    'mutants_pr_packages := "--package domain --package ghost"\n',
  ]) {
    const result = lanes({ "crates/web/src/lib.rs": "fn f() {}\n" }, { Justfile: justfile });
    assert.equal(result.lanes.mutants, "true", justfile);
    assert.equal(result.lanes["mutants-crates"], "", justfile);
  }
  const docs = lanes({ "docs/x.md": "text\n" }, { Justfile: "default:\n" });
  assert.equal(docs.lanes.mutants, "false", "docs still skip them");
});

test("the mutants run for the invariant crates' source alone", () => {
  for (const path of ["crates/domain/src/lib.rs", "crates/app/src/plans.rs", "crates/adapters/secrets/src/keyring.rs"]) {
    const result = lanes({ [path]: "fn f() {}\n" });
    assert.equal(result.lanes.mutants, "true", path);
    assert.equal(result.lanes["mutants-crates"], invariantCrates, path);
  }
  for (const path of [
    "crates/web/src/lib.rs",
    "crates/l10n/src/lib.rs",
    "crates/api/src/lib.rs",
    "crates/adapters/config/src/lib.rs",
    "crates/adapters/engine/src/lib.rs",
    "crates/adapters/store/src/lib.rs",
    "crates/domain/build.rs",
    "crates/domain/tests/x.rs",
    "crates/domainx/src/lib.rs",
    "crates/domain/src/table.txt",
    "src/main.rs",
  ]) {
    assert.equal(lanes({ [path]: "fn f() {}\n" }).lanes.mutants, "false", path);
  }
});

test("a change to code runs its mutation testing, with or without other labels", () => {
  assert.equal(lanes(code).lanes.mutants, "true");
  assert.equal(lanes(code, {}, redFirst, "documentation").lanes.mutants, "true");
});

test("the no-behavior-change label turns off the mutation testing and nothing else", () => {
  const result = lanes(code, {}, "documentation", "no-behavior-change");
  assert.equal(result.status, 0);
  assert.deepEqual(result.lanes, {
    "docs-only": "false",
    guide: "false",
    service: "false",
    ui: "false",
    macos: "false",
    mutants: "false",
    "mutants-crates": invariantCrates,
  });
});

test("a label that only resembles no-behavior-change leaves the mutation testing on", () => {
  assert.equal(lanes(code, {}, "no-behavior-changes", "no behavior change").lanes.mutants, "true");
});

test("the labels match whatever their case, as red-first.yml's do", () => {
  assert.equal(lanes(code, {}, "No-Behavior-Change").lanes.mutants, "false");
  assert.equal(lanes(code, {}, redFirst.toUpperCase(), "no-behavior-change").status, 1);
});

test("the guide's theme scripts count as code, for Biome in just lint", () => {
  assert.equal(lanes({ "docs/guide/theme/ladderback.js": "let x = 1;\n" }).lanes["docs-only"], "false");
});

test("a guide page the web UI or a UI scenario links to counts as code, for the journey that checks its heading", () => {
  const linked = { "docs/guide/remote-access.md": "# Remote\n\n## A hub behind a reverse proxy\n" };
  const fromWeb = { "crates/web/src/agents.rs": 'const GUIDE: &str = "/docs/guide/remote-access.md#a-hub";\n' };
  const fromScenario = { "features/ui/pairing.feature": 'Then it leads to the section "A" of "docs/guide/remote-access.md"\n' };
  const change = { "docs/guide/remote-access.md": "# Remote\n\n## A hub behind a proxy\n" };
  assert.equal(lanes(change, { ...linked, ...fromWeb }).lanes["docs-only"], "false");
  assert.equal(lanes(change, { ...linked, ...fromScenario }).lanes["docs-only"], "false");
  const other = lanes({ "docs/guide/install.md": "text\n" }, { ...linked, ...fromWeb });
  assert.equal(other.lanes["docs-only"], "true", "a page nothing links to stays docs");
});

test("no-behavior-change beside the red-first label fails, prints no lane and says why", () => {
  const result = lanes(code, {}, redFirst, "no-behavior-change");
  assert.equal(result.status, 1);
  assert.deepEqual(result.lanes, {});
  assert.match(result.why, /'no-behavior-change' and 'behaviour' contradict each other/);
});

test("a diff that fails prints no lane, so the jobs run as for code", () => {
  const result = spawnSync("bash", [script, "0000000000000000000000000000000000000000", "HEAD"], { env: gitEnv(), encoding: "utf8" });
  assert.notEqual(result.status, 0);
  assert.equal(result.stdout, "");
});

test("a wrong number of arguments is refused", () => {
  const result = spawnSync("bash", [script, "main"], { env: gitEnv(), encoding: "utf8" });
  assert.equal(result.status, 2);
});
