#!/usr/bin/env node
// Red-first check (technical design §13.1). For a pull request labeled
// `behaviour`, its first commit must be a `test:` commit. Every test and
// scenario that commit adds must fail *at run time* on that commit: a compile
// error doesn't count, and a test that already passes specifies nothing new.
// The commit may carry `todo!()` stubs in src so the tests compile; the check
// doesn't constrain which files it touches. Each red scenario prints its first
// failing step and message under its `red` line (scripts/failure-reason.ts).
//
// The two trees (the merge base and the test: commit) are checked out at fixed
// paths, target/red-first/trees/base and trees/first, each with its own target
// dir, target/red-first/base and first. Paths that stay the same from run to
// run let a target dir outlive its run. The base tree can start from a copy of
// another build (RED_FIRST_SEED, below; CI passes it main's), and the first
// tree starts from a copy of the base tree's. Run one at a time per checkout.
//
// Usage: node scripts/red-first.ts <base-ref>
//        node scripts/red-first.ts --plan <base-ref>
// Exit status: 0 when every new test fails at run time, 1 otherwise.
// Needs git, cargo, and, for @ui scenarios, trunk and npm.
//
// The log gives each phase's wall time on a `took` line of its own: the seed
// copies, the checkouts, the builds, the UI build and each scenario run.
//
// `--plan` builds and runs nothing. It prints `browsers=true` when the test:
// commit adds or changes an @ui scenario, and `browsers=false` when it doesn't,
// so red-first.yml installs the browsers only when the check can need them.
//
// Wasm tests (`#[wasm_bindgen_test]`, run under Node by wasm-bindgen-test-runner,
// as `just test-wasm` does) count too: when the commit adds one, both trees are
// built for wasm32-unknown-unknown, and each new wasm test must fail at run time.
// That needs the wasm32 target and wasm-bindgen-cli at Cargo.lock's version
// (`just setup`), and Node.
// @ui scenarios build the UI with the tree's `just web-test` when it has one.
// Each new @ui scenario runs in Chromium, Firefox and WebKit (Playwright's
// three engines; LADDERBACK_UI_BROWSER picks one, once the tree's
// ui-tests/support/world.ts reads it). It is red when it fails in Chromium, or
// fails in another engine and passes in that engine at HEAD, which then gets
// a run of its own: scripts/red-first-ui.ts says why.

import { execFileSync, spawnSync } from "node:child_process";
import { existsSync, mkdirSync, readdirSync, readFileSync, realpathSync, renameSync, rmSync } from "node:fs";
import { failureReason } from "./failure-reason.ts";
import { countedRed, type Engine, enginesFor, headChecks, type Outcome, outcome } from "./red-first-ui.ts";
import path from "node:path";
import { parseMetadata, wasmTestPackages } from "./wasm-test-packages.ts";

const WASM_TARGET = "wasm32-unknown-unknown";
const WASM_RUNNER = "wasm-bindgen-test-runner";
// Cargo's runner for the target, for the wasm calls only (as `just test-wasm`).
const WASM_ENV = { CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER: WASM_RUNNER };

// Generous limits: builds from cold caches are slow, but a hung command must
// fail the check instead of holding the runner until the job timeout.
const BUILD_TIMEOUT_MS = 30 * 60 * 1000;
const TEST_TIMEOUT_MS = 10 * 60 * 1000;

const repo = execFileSync("git", ["rev-parse", "--show-toplevel"], { encoding: "utf8" }).trim();
const redFirst = path.join(repo, "target", "red-first");
// The worktrees' parent directory, canonical; set once the arguments check out.
let treesRoot: string;
// One target dir per worktree: with a shared one, Cargo kept the base tree's
// test binaries as fresh for the test: commit, so its new tests went unseen.
function targetDir(tree: string): string {
  return path.join(redFirst, tree);
}

function git(...args: string[]): string {
  return execFileSync("git", args, { cwd: repo, encoding: "utf8" }).trim();
}

type Env = Record<string, string>;

/** A test a test binary lists, and how to run it alone. */
interface Test {
  exe: string;
  name: string;
  cwd: string;
  env: Env;
}

/** A tree's tests keyed by source file and name, or why they didn't build. */
type Tests = { ok: true; tests: Map<string, Test> } | { ok: false; output: string };

/** The part of a `cargo --message-format=json` line this reads. */
interface CargoMessage {
  reason: string;
  profile?: { test: boolean };
  executable?: string | null;
  target: { src_path: string };
  manifest_path: string;
  package_id: string;
}

/** A test binary built for a test target, from one line of cargo's JSON output. */
function testArtifact(line: string): (CargoMessage & { executable: string }) | null {
  if (!line.startsWith("{")) return null;
  // Cargo's own JSON, trusted to have the shape `CargoMessage` reads.
  const message = JSON.parse(line) as CargoMessage;
  if (message.reason !== "compiler-artifact" || !message.profile?.test || !message.executable) return null;
  return { ...message, executable: message.executable };
}

/** What a command printed (stdout then stderr) and how it ended. */
interface Run {
  status: number | null;
  output: string;
}

/**
 * Runs a command in one of the worktrees, with that worktree's target dir. A
 * timeout or a command that can't start is an error, never a red result.
 */
function run(
  command: string,
  args: string[],
  cwd: string,
  { env = {}, timeout = BUILD_TIMEOUT_MS }: { env?: Env; timeout?: number } = {},
): Run {
  const tree = path.relative(treesRoot, cwd).split(path.sep)[0] ?? "";
  const result = spawnSync(command, args, {
    cwd,
    encoding: "utf8",
    env: { ...process.env, CARGO_TARGET_DIR: targetDir(tree), ...env },
    maxBuffer: 256 * 1024 * 1024,
    timeout,
    killSignal: "SIGKILL",
  });
  if ((result.error as NodeJS.ErrnoException | undefined)?.code === "ETIMEDOUT") {
    throw new Error(`${command} ${args.join(" ")} timed out after ${timeout / 60000} minutes`);
  }
  if (result.error) {
    throw new Error(`${command} ${args.join(" ")} didn't run: ${result.error.message}`);
  }
  return { status: result.status, output: `${result.stdout ?? ""}${result.stderr ?? ""}` };
}

/** The package name in a cargo `package_id`, in either of cargo's id formats. */
function packageName(id: string): string {
  const [source = "", fragment] = id.split("#");
  if (fragment === undefined) return id.split(" ")[0] ?? id;
  return (fragment.includes("@") ? fragment.split("@")[0] : source.split("/").at(-1)) ?? id;
}

function fail(message: string): void {
  console.error(`red-first: ${message}`);
  process.exitCode = 1;
}

/** Runs one phase of the check and logs its wall time, whether it returned or threw. */
function timed<T>(label: string, phase: () => T): T {
  const start = performance.now();
  try {
    return phase();
  } finally {
    console.log(`red-first: ${label} took ${((performance.now() - start) / 1000).toFixed(1)} s`);
  }
}

// --- Worktrees -------------------------------------------------------------

/**
 * Removes the worktree at `dir`, and whatever a run that was killed left there:
 * the registration, the checkout, or both. The path is fixed, so a leftover
 * would make the next `git worktree add` fail.
 */
function removeTree(dir: string): void {
  const registered = git("worktree", "list", "--porcelain").split("\n").includes(`worktree ${dir}`);
  if (registered) git("worktree", "remove", "--force", dir);
  rmSync(dir, { recursive: true, force: true });
  git("worktree", "prune");
}

/**
 * Copies a target dir to `to` unless `to` exists, beside it first and then
 * renamed, so a copy that died half way never passes for a target dir. Entries
 * named in `skip` stay behind.
 *
 * Order matters: copy before the tree that builds into `to` is checked out.
 * Cargo treats a workspace crate as fresh when no source file is newer than its
 * outputs, so files checked out before the copy would look older than the
 * copied outputs and their changes would go unseen, the very failure that
 * separate target dirs exist to prevent. `cp -a` keeps the outputs' own times,
 * and the checkout that follows is newer than all of them.
 *
 * The copy is a clone where the filesystem can make one (APFS, Btrfs, XFS):
 * the two target dirs share their blocks until one rewrites a file, so a
 * target dir of many gigabytes costs next to no disk or time. Elsewhere (ext4
 * on CI) both cp flags fall back to an ordinary copy.
 */
function seedTarget(from: string, to: string, skip: string[] = []): void {
  if (existsSync(to) || !existsSync(from)) return;
  const partial = `${to}.partial`;
  rmSync(partial, { recursive: true, force: true });
  mkdirSync(partial, { recursive: true });
  for (const entry of readdirSync(from)) {
    if (!skip.includes(entry)) execFileSync("cp", [...CLONE_FLAGS, path.join(from, entry), partial]);
  }
  renameSync(partial, to);
  console.log(`red-first: ${path.relative(repo, to)} starts from a copy of ${path.relative(repo, from)}`);
}

/** cp's flags for a copy that keeps times and clones where it can: BSD cp's `-c`, GNU cp's `--reflink=auto`. */
const CLONE_FLAGS = process.platform === "darwin" ? ["-a", "-c"] : ["-a", "--reflink=auto"];

/**
 * Gives the base tree a copy of the build that RED_FIRST_SEED names to start
 * from, unless it already has a target dir. CI names the build of main it
 * restored, so only what changed since then builds again, the workspace crates
 * at least. Opt-in: a local target dir can be many gigabytes, and locally the
 * base tree's own target dir outlives the run anyway.
 */
function seedBaseTarget(): void {
  const seed = process.env.RED_FIRST_SEED;
  if (!seed) return;
  // The seed may hold target/red-first itself.
  seedTarget(path.resolve(repo, seed), targetDir("base"), ["red-first"]);
}

/**
 * Gives the first tree a copy of the base tree's build to start from, unless it
 * already has a target dir. Both trees compile the same dependencies, so after
 * the copy only the crates the test: commit touches build again. Call it after
 * the base tree is built and before the first tree is checked out.
 */
function seedFirstTarget(): void {
  seedTarget(targetDir("base"), targetDir("first"));
}

// --- Rust tests ------------------------------------------------------------

/** Builds every test target and lists its tests, keyed by source file and name. */
/**
 * The tests a test binary runs, from what it lists (`--list --format terse`)
 * and what it lists as ignored (the same with `--ignored`). An ignored test
 * never runs in `cargo test`, so it can't fail and specifies nothing: it is
 * left out, rather than reported GREEN.
 */
export function runTests(listed: string, ignored: string): string[] {
  const names = (output: string) => output.split("\n").flatMap((entry) => entry.match(/^(.+): test$/)?.[1] ?? []);
  const skipped = new Set(names(ignored));
  return names(listed).filter((name) => !skipped.has(name));
}

function rustTests(dir: string): Tests {
  if (!existsSync(path.join(dir, "Cargo.toml"))) {
    return { ok: true, tests: new Map() };
  }
  const build = run("cargo", ["test", "--workspace", "--no-run", "--message-format=json"], dir, {
    timeout: BUILD_TIMEOUT_MS,
  });
  if (build.status !== 0) {
    return { ok: false, output: build.output };
  }
  const tests = new Map<string, Test>();
  for (const line of build.output.split("\n")) {
    const message = testArtifact(line);
    if (message === null) continue;
    const source = path.relative(dir, message.target.src_path);
    // Run test binaries the way `cargo test` does: from the package's
    // directory, with the env vars it sets, so a test that reads fixtures or
    // CARGO_MANIFEST_DIR at run time doesn't fail for the wrong reason.
    const cwd = path.dirname(message.manifest_path);
    const env = { CARGO_MANIFEST_DIR: cwd, CARGO_PKG_NAME: packageName(message.package_id) };
    // Cucumber runners (harness = false) list nothing; their scenarios are
    // found from the feature files instead.
    const listed = run(message.executable, ["--list", "--format", "terse"], cwd, { env, timeout: TEST_TIMEOUT_MS });
    const ignored = run(message.executable, ["--list", "--ignored", "--format", "terse"], cwd, {
      env,
      timeout: TEST_TIMEOUT_MS,
    });
    for (const name of runTests(listed.output, ignored.output)) {
      tests.set(`${source}::${name}`, { exe: message.executable, name, cwd, env });
    }
  }
  return { ok: true, tests };
}

// --- Wasm tests ------------------------------------------------------------

/**
 * Whether the test: commit adds a wasm-bindgen test. The wasm lane costs two
 * builds, so it runs only for a commit that shows one in its added lines. A
 * test that this misses shows up in the host or scenario count, or not at all.
 */
function addsWasmTests(mergeBase: string, first: string): boolean {
  const diff = spawnSync("git", ["diff", "-U0", "--no-color", mergeBase, first, "--", "*.rs"], {
    cwd: repo,
    encoding: "utf8",
    maxBuffer: 256 * 1024 * 1024,
  });
  if (diff.status !== 0) throw new Error(`git diff failed:\n${diff.stderr}`);
  return diff.stdout.split("\n").some((line) => line.startsWith("+") && /#\[(\w+::)*wasm_bindgen_test\b/.test(line));
}

/**
 * Builds the wasm-bindgen test binaries of the packages that depend on
 * `wasm-bindgen-test` (`scripts/wasm-test-packages.ts`, which `just test-wasm`
 * asks too) and lists their tests, as `rustTests` does. A package
 * gets everything the Justfile's `test-wasm` gives it: all its features, and
 * the runner as Cargo's for the target (set per call, no `.cargo/config.toml`).
 */
function wasmTests(dir: string): Tests {
  if (!existsSync(path.join(dir, "Cargo.toml"))) {
    return { ok: true, tests: new Map() };
  }
  const metadata = run("cargo", ["metadata", "--no-deps", "--format-version", "1"], dir);
  if (metadata.status !== 0) {
    return { ok: false, output: metadata.output };
  }
  const packages = wasmTestPackages(parseMetadata(metadata.output)).flatMap((name) => ["--package", name]);
  if (packages.length === 0) {
    return { ok: true, tests: new Map() };
  }
  const build = run(
    "cargo",
    ["test", ...packages, "--lib", "--bins", "--tests", "--all-features"].concat([
      "--target",
      WASM_TARGET,
      "--no-run",
      "--message-format=json",
    ]),
    dir,
    { env: WASM_ENV },
  );
  if (build.status !== 0) {
    return { ok: false, output: build.output };
  }
  const tests = new Map<string, Test>();
  for (const line of build.output.split("\n")) {
    const message = testArtifact(line);
    if (message === null) continue;
    const source = path.relative(dir, message.target.src_path);
    const cwd = path.dirname(message.manifest_path);
    const env = { CARGO_MANIFEST_DIR: cwd, CARGO_PKG_NAME: packageName(message.package_id) };
    const listed = run(WASM_RUNNER, [message.executable, "--list", "--format", "terse"], cwd, {
      env,
      timeout: TEST_TIMEOUT_MS,
    });
    // A runner that can't list (its version must equal Cargo.lock's
    // wasm-bindgen: `just setup`) must stop the check, not read as no tests.
    if (listed.status !== 0) {
      throw new Error(`${WASM_RUNNER} --list ${message.executable} failed:\n${listed.output}`);
    }
    for (const entry of listed.output.split("\n")) {
      const name = entry.match(/^(.+): test$/)?.[1];
      if (name !== undefined) {
        tests.set(`${source}::${name}`, { exe: message.executable, name, cwd, env });
      }
    }
  }
  return { ok: true, tests };
}

// --- Scenarios -------------------------------------------------------------

function featureFiles(dir: string): string[] {
  const root = path.join(dir, "features");
  if (!existsSync(root)) return [];
  return readdirSync(root, { recursive: true, encoding: "utf8" })
    .filter((entry) => entry.endsWith(".feature"))
    .map((entry) => path.join(root, entry));
}

type Runner = "ui" | "e2e" | "acceptance";

export interface Scenario {
  name: string;
  runner: Runner;
  /** The scenario's lines and every tag it inherits, to tell a changed scenario from an unchanged one. */
  text: string;
}

/**
 * Scenarios keyed by file and name, with the runner their tags select, from
 * each feature file's path (relative to the tree's root) and content.
 */
export function parseScenarios(files: Iterable<[string, string]>): Map<string, Scenario> {
  const found = new Map<string, Scenario>();
  for (const [file, content] of files) {
    let pending: string[] = [];
    let featureTags: string[] = [];
    let ruleTags: string[] = [];
    let current: Scenario | undefined;
    for (const raw of content.split("\n")) {
      const line = raw.trim();
      if (line.startsWith("@")) {
        pending.push(...line.split(/\s+/).filter((t) => t.startsWith("@")));
      } else if (line.startsWith("Feature:")) {
        featureTags = pending;
        pending = [];
        current = undefined;
      } else if (line.startsWith("Rule:")) {
        ruleTags = pending;
        pending = [];
        current = undefined;
      } else {
        const name = line.match(/^(Scenario Outline|Scenario Template|Scenario|Example):\s*(.+)$/)?.[2];
        if (name !== undefined) {
          const tags = [...featureTags, ...ruleTags, ...pending];
          const runner = tags.includes("@ui") ? "ui" : tags.includes("@e2e") ? "e2e" : "acceptance";
          current = { name, runner, text: [...tags, line].join("\n") };
          found.set(`${file}::${name}`, current);
          pending = [];
        } else if (current !== undefined && line !== "") {
          current.text += `\n${line}`;
        }
      }
    }
  }
  return found;
}

/** The scenarios of a tree on disk. */
function scenarios(dir: string): Map<string, Scenario> {
  return parseScenarios(featureFiles(dir).map((file) => [path.relative(dir, file), readFileSync(file, "utf8")]));
}

/** The scenarios of a commit, read from git without checking it out. */
function commitScenarios(commit: string): Map<string, Scenario> {
  const files = git("ls-tree", "-r", "-z", "--name-only", commit, "--", "features")
    .split("\0")
    .filter((file) => file.endsWith(".feature"));
  return parseScenarios(files.map((file) => [file, git("show", `${commit}:${file}`)]));
}

/**
 * Whether the check can need a browser: the test: commit adds an @ui scenario,
 * or changes one (its steps, its name or its tags). The check runs only the
 * added ones, so this says yes to every commit that needs one, and to a few
 * more.
 */
export function needsBrowsers(before: Map<string, Scenario>, after: Map<string, Scenario>): boolean {
  return [...after].some(([key, scenario]) => scenario.runner === "ui" && before.get(key)?.text !== scenario.text);
}

/** An anchored regex for a scenario name; outline placeholders match anything. */
function nameRegex(name: string): string {
  return `^${name
    .split(/<[^>]+>/)
    .map((part) => part.replace(/[.*+?^${}()|[\]\\]/g, "\\$&"))
    .join(".*")}$`;
}

/** One scenario's runs, by engine. */
type Runs = Map<Engine, { outcome: Outcome; output: string }>;

function outcomes(runs: Runs): Map<Engine, Outcome> {
  return new Map([...runs].map(([engine, result]) => [engine, result.outcome]));
}

/**
 * Runs one scenario by name in `dir`; an `@ui` one in `engine`, after
 * `uiReady` has built what it needs. The outcome reads the runner's summary.
 */
function runScenario(
  dir: string,
  scenario: Scenario,
  uiReady: () => void,
  engine: Engine = "chromium",
): { outcome: Outcome; output: string } {
  const regex = nameRegex(scenario.name);
  const label = `${scenario.runner} scenario "${scenario.name}"${scenario.runner === "ui" ? ` in ${engine}` : ""}`;
  let result: Run;
  if (scenario.runner === "acceptance") {
    result = timed(label, () =>
      run("cargo", ["test", "-p", "app", "--test", "acceptance", "--", "--name", regex], dir, { timeout: TEST_TIMEOUT_MS }),
    );
  } else if (scenario.runner === "e2e") {
    result = timed(label, () => run("cargo", ["test", "--test", "e2e", "--", "--name", regex], dir, { timeout: TEST_TIMEOUT_MS }));
  } else {
    uiReady();
    // The local binary by path, never `npx`: see the Justfile's test-ui. A
    // tree whose cucumber config is TypeScript names it: cucumber-js finds
    // only a .js, .cjs, .mjs, .json or YAML config by itself.
    const ui = path.join(dir, "ui-tests");
    const config = existsSync(path.join(ui, "cucumber.ts")) ? ["--config", "cucumber.ts"] : [];
    result = timed(label, () =>
      run("node_modules/.bin/cucumber-js", [...config, "--name", regex], ui, {
        // One worker: the filter matches one scenario, or the few rows of an
        // outline, and each further worker would start its own browser and
        // daemon for them (§13.2).
        env: {
          LADDERBACK_BIN: path.join(targetDir("first"), "debug", "ladderback"),
          LADDERBACK_UI_BROWSER: engine,
          LADDERBACK_UI_WORKERS: "1",
        },
        timeout: TEST_TIMEOUT_MS,
      }),
    );
  }
  return { outcome: outcome(result.status, result.output), output: result.output };
}

/** Why a red scenario failed, for its `failed at:` line. */
function reason(runner: Runner, output: string): string {
  return failureReason(runner, output) ?? "no failing step in the runner's output";
}

// --- Main ------------------------------------------------------------------

function main(args: string[]): void {
  const started = performance.now();
  const plan = args[0] === "--plan";
  const base = plan ? args[1] : args[0];
  if (!base) {
    console.error("usage: node scripts/red-first.ts [--plan] <base-ref>");
    process.exit(2);
  }
  const first = git("rev-list", "--reverse", "--first-parent", `${base}..HEAD`).split("\n")[0];
  if (!first) {
    console.error(`red-first: no commits between ${base} and HEAD`);
    process.exit(1);
  }
  // The plan's one line goes to stdout alone, where the workflow reads it.
  if (plan) {
    const mergeBase = git("merge-base", base, first);
    console.log(`browsers=${needsBrowsers(commitScenarios(mergeBase), commitScenarios(first))}`);
    return;
  }
  const subject = git("log", "-1", "--format=%s", first);
  if (!/^test(\([^)]*\))?:/.test(subject)) {
    fail(`the first commit must be a test: commit, got "${subject}" (${first.slice(0, 12)})`);
    process.exit(1);
  }

  // Cargo reports canonical source paths (macOS: /private/var, not /var), so
  // the worktree roots must be canonical too for the paths to compare.
  mkdirSync(path.join(redFirst, "trees"), { recursive: true });
  treesRoot = realpathSync(path.join(redFirst, "trees"));
  const trees = { base: path.join(treesRoot, "base"), first: path.join(treesRoot, "first") };
  try {
    for (const dir of Object.values(trees)) removeTree(dir);
    const mergeBase = git("merge-base", base, first);
    timed("seed copy for the base tree", seedBaseTarget);
    timed("checkout of the base tree", () => git("worktree", "add", "--detach", trees.base, mergeBase));
    const before = timed("base build", () => rustTests(trees.base));
    if (!before.ok) {
      throw new Error(`the base doesn't build:\n${before.output}`);
    }
    // The wasm lane is built only for a test: commit that adds a wasm test, so
    // that other pull requests don't pay for two more builds. It goes before the
    // seed, which copies the base tree's target dir.
    const wasm = addsWasmTests(mergeBase, first);
    const beforeWasm: Tests = wasm ? timed("base wasm build", () => wasmTests(trees.base)) : { ok: true, tests: new Map() };
    if (!beforeWasm.ok) {
      throw new Error(`the base doesn't build for ${WASM_TARGET}:\n${beforeWasm.output}`);
    }
    timed("seed copy for the test: commit's tree", seedFirstTarget);
    timed("checkout of the test: commit", () => git("worktree", "add", "--detach", trees.first, first));
    const after = timed("test: commit build", () => rustTests(trees.first));
    if (!after.ok) {
      throw new Error(`the test: commit doesn't compile; a compile error doesn't count as red:\n${after.output}`);
    }
    const afterWasm: Tests = wasm ? timed("test: commit wasm build", () => wasmTests(trees.first)) : { ok: true, tests: new Map() };
    if (!afterWasm.ok) {
      throw new Error(
        `the test: commit doesn't compile for ${WASM_TARGET}; a compile error doesn't count as red:\n${afterWasm.output}`,
      );
    }
    const newTests = [...after.tests].filter(([key]) => !before.tests.has(key));
    const newWasmTests = [...afterWasm.tests].filter(([key]) => !beforeWasm.tests.has(key));
    const oldScenarios = scenarios(trees.base);
    const newScenarios = [...scenarios(trees.first)].filter(([key]) => !oldScenarios.has(key));

    if (newTests.length === 0 && newWasmTests.length === 0 && newScenarios.length === 0) {
      fail("the test: commit adds no tests or scenarios, so it specifies nothing new");
    }

    if (newTests.length > 0) {
      timed("the new tests' runs", () => {
        for (const [key, test] of newTests) {
          const result = run(test.exe, ["--exact", test.name], test.cwd, { env: test.env, timeout: TEST_TIMEOUT_MS });
          const failed = result.status !== 0 && /\b1 failed\b/.test(result.output);
          console.log(`${failed ? "red " : "GREEN"} ${key}`);
          if (!failed) fail(`${key} doesn't fail on the test: commit:\n${result.output}`);
        }
      });
    }
    if (newWasmTests.length > 0) {
      timed("the new wasm tests' runs", () => {
        for (const [key, test] of newWasmTests) {
          const result = run(WASM_RUNNER, [test.exe, "--exact", test.name], test.cwd, {
            env: test.env,
            timeout: TEST_TIMEOUT_MS,
          });
          const failed = result.status !== 0 && /\b1 failed\b/.test(result.output);
          console.log(`${failed ? "red " : "GREEN"} ${key} (wasm32)`);
          if (!failed) fail(`${key} doesn't fail on the test: commit (wasm32):\n${result.output}`);
        }
      });
    }

    let uiBuilt = false;
    const uiReady = () => {
      if (uiBuilt) return;
      // A tree that defines a `web-test` recipe builds its UI for the scenarios
      // with it, as `just test-ui` does (it may need features a release build
      // leaves out). A tree without one gets the plain release build.
      const webTest = existsSync(path.join(trees.first, "Justfile")) && run("just", ["--show", "web-test"], trees.first).status === 0;
      const steps: [string, string[], string][] = [
        webTest ? ["just", ["web-test"], trees.first] : ["trunk", ["build", "--release"], path.join(trees.first, "crates/web")],
        ["cargo", ["build"], trees.first],
        ["npm", ["ci"], path.join(trees.first, "ui-tests")],
      ];
      for (const [command, stepArgs, cwd] of steps) {
        const step = timed(`UI build: ${command} ${stepArgs.join(" ")}`, () => run(command, stepArgs, cwd));
        if (step.status !== 0) throw new Error(`${command} ${stepArgs.join(" ")} failed:\n${step.output}`);
      }
      uiBuilt = true;
    };
    // An @ui scenario runs in each engine the tree's UI tests can drive. Its
    // verdict waits for the head runs below (scripts/red-first-ui.ts).
    const world = path.join(trees.first, "ui-tests", "support", "world.ts");
    const engines = enginesFor(existsSync(world) ? readFileSync(world, "utf8") : undefined);
    if (engines.length === 1 && newScenarios.some(([, scenario]) => scenario.runner === "ui")) {
      console.log("red-first: the test: commit's UI tests predate LADDERBACK_UI_BROWSER; @ui scenarios run in Chromium alone");
    }
    const uiScenarios: { key: string; scenario: Scenario; atFirst: Runs; atHead: Runs }[] = [];
    for (const [key, scenario] of newScenarios) {
      if (scenario.runner === "ui") {
        const atFirst: Runs = new Map(engines.map((engine) => [engine, runScenario(trees.first, scenario, uiReady, engine)]));
        uiScenarios.push({ key, scenario, atFirst, atHead: new Map() });
        continue;
      }
      const result = runScenario(trees.first, scenario, uiReady);
      const failed = result.outcome === "failed";
      console.log(`${failed ? "red " : "GREEN"} ${key} (${scenario.runner})`);
      if (failed) {
        // Why it is red: a scenario whose page never loaded and one whose
        // assertion failed are both red, and the log should say which this is.
        console.log(`     failed at: ${reason(scenario.runner, result.output)}`);
      } else {
        fail(`${key} doesn't fail on the test: commit:\n${result.output}`);
      }
    }

    // A scenario red only outside Chromium runs at the head in the engines it
    // failed in. The first tree moves to the head, after every run at the test:
    // commit, and builds into its own target dir: a third target dir would cost
    // a third copy of the build on the runner's disk.
    const pending = uiScenarios.filter(({ atFirst }) => headChecks(outcomes(atFirst)).length > 0);
    if (pending.length > 0) {
      const head = git("rev-parse", "HEAD");
      console.log(`red-first: at the head (${head.slice(0, 12)}), the scenarios red only outside Chromium`);
      // --force: a build at the test: commit may have rewritten a tracked file
      // (a stale Cargo.lock), which a plain checkout refuses to overwrite.
      timed("checkout of the head", () => git("-C", trees.first, "checkout", "--quiet", "--force", "--detach", head));
      // A head whose UI tests no longer read the variable would run Chromium
      // under every engine's name, and its pass would prove nothing.
      if (enginesFor(existsSync(world) ? readFileSync(world, "utf8") : undefined).length === 1) {
        throw new Error("the head's UI tests don't read LADDERBACK_UI_BROWSER, so they can't run Firefox or WebKit");
      }
      uiBuilt = false;
      for (const { scenario, atFirst, atHead } of pending) {
        for (const engine of headChecks(outcomes(atFirst))) {
          atHead.set(engine, runScenario(trees.first, scenario, uiReady, engine));
        }
      }
    }

    for (const { key, atFirst, atHead } of uiScenarios) {
      const red = countedRed(outcomes(atFirst), outcomes(atHead));
      console.log(`${red.length > 0 ? "red " : "GREEN"} ${key} (ui)`);
      for (const [engine, result] of atFirst) {
        const label =
          result.outcome === "failed"
            ? `red, failed at: ${reason("ui", result.output)}`
            : result.outcome === "passed"
              ? "GREEN"
              : "GREEN (didn't run cleanly: no match, a split outline, an undefined step or no browser)";
        console.log(`     ${engine}: ${label}`);
      }
      for (const [engine, result] of atHead) {
        console.log(`     ${engine} at the head: ${result.outcome === "passed" ? "passes" : "doesn't pass"}`);
      }
      if (red.length > 0) continue;
      if (atHead.size > 0) {
        const where = [...atHead.keys()].join(" and ");
        fail(
          `${key} fails on the test: commit only in ${where}, and doesn't pass there at the head either; ` +
            `no required check runs ${where} at the head, so that red doesn't count:\n` +
            [...atHead.values()].map((result) => result.output).join("\n"),
        );
      } else {
        fail(`${key} doesn't fail on the test: commit in any engine it ran in:\n${atFirst.get("chromium")?.output ?? ""}`);
      }
    }
  } catch (error) {
    fail(error instanceof Error ? error.message : String(error));
  } finally {
    for (const dir of Object.values(trees)) removeTree(dir);
    console.log(`red-first: the whole check took ${((performance.now() - started) / 1000).toFixed(1)} s`);
  }
}

if (import.meta.main) main(process.argv.slice(2));
