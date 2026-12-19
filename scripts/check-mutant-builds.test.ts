// Tests for scripts/check-mutant-builds.sh, which mutants.yml's mutation shards run
// on cargo-mutants' `mutants.out` so that a mutant set aside for the runner's
// sake (a full disk, a killed or crashed compiler or linker) fails the shard
// rather than pass as unviable. `just lint` runs them with `node --test`.

import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";

const script = join(import.meta.dirname, "check-mutant-builds.sh");

type Mutant = { name: string; summary: string; diff?: string; output: string; noLog?: boolean };

// A log as cargo-mutants 27 writes one: the mutant's name, its diff, then each
// phase's command, output and result.
function log({ name, diff = "-        a\n+        b", output }: Mutant) {
  return [
    "",
    `*** ${name}`,
    "",
    "*** mutation diff:",
    "--- crates/app/src/tray.rs",
    `+++ ${name}`,
    diff,
    "",
    "*** /usr/bin/cargo test --no-run --profile=mutants --verbose --package=app",
    output,
    "*** result: Failure(101)",
    "",
  ].join("\n");
}

// outcomes.json as cargo-mutants 27 writes it, with the baseline first and
// `unviable` counted; `outcomes` replaces the whole file when given.
function check(mutants: Mutant[] | undefined, { unviable, outcomes }: { unviable?: number; outcomes?: string } = {}) {
  const out = mkdtempSync(join(tmpdir(), "mutants-out-"));
  try {
    if (mutants !== undefined) {
      mkdirSync(join(out, "log"));
      const rows = mutants.map((mutant, i) => {
        const logPath = `log/mutant_${i}.log`;
        if (!mutant.noLog) writeFileSync(join(out, logPath), log(mutant));
        return { scenario: { Mutant: { name: mutant.name } }, summary: mutant.summary, log_path: logPath };
      });
      const file = {
        outcomes: [{ scenario: "Baseline", summary: "Success", log_path: "log/baseline.log" }, ...rows],
        unviable: unviable ?? mutants.filter((mutant) => mutant.summary === "Unviable").length,
      };
      writeFileSync(join(out, "outcomes.json"), outcomes ?? JSON.stringify(file));
    }
    const result = spawnSync("bash", [script, out], { encoding: "utf8" });
    return { status: result.status, lines: result.stderr.trim().split("\n") };
  } finally {
    rmSync(out, { recursive: true, force: true });
  }
}

const NAME = "crates/app/src/tray.rs:127:9: replace FollowDaemon::start -> TrayState with Default::default()";
const OTHER = "crates/domain/src/plan.rs:4:5: replace > with >= in due";
const TYPE_ERROR = [
  "error[E0277]: the trait bound `TrayState: Default` is not satisfied",
  "   --> crates/app/src/tray.rs:127:9",
  "    |",
  "127 |         Default::default() /* ~ changed by cargo-mutants ~ */",
  "    |         ^^^^^^^^^^^^^^^^^^ the trait `Default` is not implemented for `TrayState`",
  "error: could not compile `app` (lib) due to 1 previous error",
].join("\n");
// An error with no code, as rustc gives a syntax it refuses.
const UNCODED_ERROR = [
  "error: `||` operators are not supported in let chain conditions",
  "  --> crates/app/src/tray.rs:203:30",
  "error: could not compile `app` (lib) due to 1 previous error",
].join("\n");
// What cargo prints on CI, where CARGO_TERM_COLOR is `always`.
const colored = (text: string) => text.replaceAll(/^(\s*\d*\s*)\|/gm, "\x1b[1m\x1b[94m$1|\x1b[0m");
const PASSED = "refused by the compiler for its own code";

test("mutants the compiler refused for their own code pass, and the count is said", () => {
  const result = check([
    { name: NAME, summary: "Unviable", output: TYPE_ERROR },
    { name: `${NAME} again`, summary: "Unviable", output: colored(UNCODED_ERROR) },
    { name: OTHER, summary: "CaughtMutant", output: "test result: FAILED" },
    { name: `${OTHER} again`, summary: "MissedMutant", output: "test result: ok" },
    { name: `${OTHER} once more`, summary: "Timeout", output: "" },
  ]);
  assert.equal(result.status, 0, result.lines.join("\n"));
  assert.deepEqual(result.lines, [`2 unviable mutant(s), each ${PASSED}`]);
});

test("a build the runner ended fails, naming the mutant and what was printed", () => {
  for (const [line, shown] of [
    [
      "error: failed to write `/tmp/cargo-mutants-x/target/mutants/deps/app.rlib`: No space left on device (os error 28)",
      " write `/tmp/cargo-mutants-x/target/mutants/deps/app.rlib`: No space left on device (os error 28)",
    ],
    [
      "error: could not write output to app.o: Disk quota exceeded (os error 122)",
      "error: could not write output to app.o: Disk quota exceeded (os error 122)",
    ],
    [
      "error: internal compiler error: encountered incremental compilation error with mir_built(app[1a2b]::tray)",
      "error: internal compiler error: encountered incremental compilation error with mir_built(ap",
    ],
    ["error: the compiler unexpectedly panicked. this is a bug.", "error: the compiler unexpectedly panicked. this is a bug."],
    [
      `  process didn't exit successfully: \`/home/runner/.rustup/toolchains/1.100.0/bin/rustc --crate-name app ${"--cfg x ".repeat(40)}\` (signal: 9, SIGKILL: kill)`,
      "x --cfg x --cfg x --cfg x --cfg x --cfg x --cfg x --cfg x ` (signal: 9, SIGKILL: kill)",
    ],
    ["  (signal: 11, SIGSEGV: invalid memory reference)", "  (signal: 11, SIGSEGV: invalid memory reference)"],
    ["collect2: fatal error: ld terminated with signal 9 [Killed]", "collect2: fatal error: ld terminated with signal 9 [Killed]"],
    ["LLVM ERROR: out of memory", "LLVM ERROR: out of memory"],
    ["memory allocation of 4294967296 bytes failed", "memory allocation of 4294967296 bytes failed"],
  ]) {
    const result = check([
      { name: OTHER, summary: "Unviable", output: TYPE_ERROR },
      { name: NAME, summary: "Unviable", output: `${TYPE_ERROR}\n${colored(line ?? "")}` },
    ]);
    assert.equal(result.status, 1, line);
    assert.deepEqual(
      result.lines,
      ["1 mutant(s) weren't tested for the runner's sake, not their own code:", NAME, `  ${shown}`],
      line,
    );
  }
});

test("a build that failed with no compiler error in the source fails", () => {
  const result = check([
    {
      name: NAME,
      summary: "Unviable",
      output: "error: could not compile `app` (lib)\nwarning: build failed, waiting for other jobs to finish...",
    },
  ]);
  assert.equal(result.status, 1);
  assert.deepEqual(result.lines.slice(1), [NAME, "  its build failed with no compiler error in the source"]);
});

test("the same words in the mutant's diff, in source the compiler quotes or suggests, or in a warning don't count", () => {
  const quoted = [
    "warning: unused import: `nix::sys::signal::Signal::SIGKILL`",
    "  --> crates/adapters/hooks/src/lib.rs:12:5",
    "error[E0308]: mismatched types",
    "   --> crates/adapters/hooks/src/lib.rs:938:9",
    "    |",
    "938 |         (self.stop.signal)(group, Signal::SIGKILL); // (signal: 9, SIGKILL: kill)",
    '326 |         let full = r#"Os { code: 28, kind: StorageFull, message: "No space left on device" }"#;',
    "help: try",
    "    |",
    "555 -   signal_group(group, &Signal::SIGKILL); // LLVM ERROR: out of memory",
    "555 +   signal_group(group, &Signal::SIGTERM);",
    "556 ~   // terminated with signal 9",
    "error: could not compile `hooks` (lib) due to 1 previous error",
  ].join("\n");
  for (const output of [quoted, colored(quoted)]) {
    const result = check([
      {
        name: NAME,
        summary: "Unviable",
        diff: '-        "No space left on device"\n+        "" /* ~ changed by cargo-mutants ~ */',
        output,
      },
    ]);
    assert.equal(result.status, 0, result.lines.join("\n"));
  }
});

test("a mutant that built and was tested isn't read, whatever its tests printed", () => {
  const result = check([
    { name: NAME, summary: "CaughtMutant", output: "thread 'restore' panicked: No space left on device (os error 28)" },
    { name: OTHER, summary: "MissedMutant", output: "(signal: 9, SIGKILL: kill)" },
  ]);
  assert.equal(result.status, 0, result.lines.join("\n"));
  assert.deepEqual(result.lines, [`0 unviable mutant(s), each ${PASSED}`]);
});

test("a mutant whose cargo was killed, which cargo-mutants only warns of, fails", () => {
  const result = check([{ name: NAME, summary: "Failure", output: "*** result: Signalled(9)" }]);
  assert.equal(result.status, 1);
  assert.deepEqual(result.lines.slice(1), [NAME, "  its outcome is Failure, which isn't caught, missed, timed out or unviable"]);
});

test("outcomes that can't be read fail rather than pass", () => {
  const mutants = [{ name: NAME, summary: "Unviable", output: TYPE_ERROR }];
  for (const [outcomes, why] of [
    ['{"outcomes": [{"scenario": "Baseline"', "cut short"],
    ["", "empty"],
    ['{"outcomes": []}', "no count of unviable mutants"],
  ]) {
    const result = check(mutants, { outcomes });
    assert.equal(result.status, 1, why);
    assert.match(result.lines.at(-1) ?? "", /^can't read the outcomes in .*outcomes\.json, so its mutants can't be checked$/, why);
  }
  const miscounted = check(mutants, { unviable: 2 });
  assert.equal(miscounted.status, 1);
  assert.match(
    miscounted.lines[0] ?? "",
    /outcomes\.json counts 2 unviable mutant\(s\), and 1 were read, so its mutants can't be checked$/,
  );
});

test("an unviable mutant whose log can't be read fails", () => {
  const result = check([{ name: NAME, summary: "Unviable", output: TYPE_ERROR, noLog: true }]);
  assert.equal(result.status, 1);
  assert.equal(result.lines[1], NAME);
  assert.match(result.lines[2] ?? "", /^ {2}its log, .*log\/mutant_0\.log, can't be read$/);
});

test("a run that left no outcomes has nothing to check, and says so", () => {
  const result = check(undefined);
  assert.equal(result.status, 0, result.lines.join("\n"));
  assert.match(result.lines[0] ?? "", /^no outcomes\.json in .*mutants-out-.*: cargo-mutants tested no mutant here$/);
});

test("more than one folder is a usage error", () => {
  const result = spawnSync("bash", [script, "a", "b"], { encoding: "utf8" });
  assert.equal(result.status, 2);
  assert.match(result.stderr, /^usage: /);
});
