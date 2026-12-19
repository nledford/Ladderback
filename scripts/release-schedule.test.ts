// Behavioral tests for the scheduled release gate (#2481).
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { chmodSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { delimiter, join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { releaseGate, type ReleaseGatePorts } from "./release-schedule.ts";

const GATE = fileURLToPath(new URL("./release-schedule.ts", import.meta.url));

function ports(overrides: Partial<ReleaseGatePorts> = {}): ReleaseGatePorts {
  return {
    head: async () => "head",
    releasePr: async () => undefined,
    ci: async () => ({ id: 42, conclusion: null }),
    watch: async () => true,
    ...overrides,
  };
}

test("given CI is running, when it passes, then the release uses that head", async () => {
  const watched: number[] = [];
  const result = await releaseGate(
    ports({
      watch: async (id) => {
        watched.push(id);
        return true;
      },
    }),
  );
  assert.deepEqual(watched, [42]);
  assert.deepEqual(result, { head: "head" });
});

test("given an existing release PR, the scheduled run leaves it alone", async () => {
  const result = await releaseGate(
    ports({
      releasePr: async () => 12,
      ci: async () => {
        throw new Error("must not run CI check");
      },
    }),
  );
  assert.match(result.reason ?? "", /#12/);
});

test("given failed, missing or timed-out CI, the release is skipped with a reason", async () => {
  for (const override of [
    { ci: async () => undefined },
    { ci: async () => ({ id: 42, conclusion: "failure" }) },
    { watch: async () => false },
  ]) {
    assert.ok((await releaseGate(ports(override))).reason);
  }
});

test("given main advances while CI runs, the new head must also pass", async () => {
  const heads = ["old", "new", "new"];
  const checked: string[] = [];
  const result = await releaseGate(
    ports({
      head: async () => heads.shift() ?? "new",
      ci: async (head) => {
        checked.push(head);
        return { id: 1, conclusion: "success" };
      },
    }),
  );
  assert.deepEqual(checked, ["old", "new"]);
  assert.deepEqual(result, { head: "new" });
});

test("given an old head fails or has no CI after main advances, the new head is checked", async () => {
  for (const oldRun of [undefined, { id: 1, conclusion: "failure" }, { id: 1, conclusion: null }]) {
    const heads = ["old", "new", "new"];
    const result = await releaseGate(
      ports({
        head: async () => heads.shift() ?? "new",
        ci: async (head) => (head === "old" ? oldRun : { id: 2, conclusion: "success" }),
        watch: async () => false,
      }),
    );
    assert.deepEqual(result, { head: "new" });
  }
});

test("given a release PR opens while CI runs, the scheduled run leaves it alone", async () => {
  let calls = 0;
  const result = await releaseGate(ports({ releasePr: async () => (++calls === 1 ? undefined : 17) }));
  assert.match(result.reason ?? "", /#17/);
});

test("given a fork's release-named PR, only a same-repository release PR blocks the scheduled run", () => {
  const dir = mkdtempSync(join(tmpdir(), "release-gate-"));
  try {
    const fake = join(dir, "gh");
    const output = join(dir, "output");
    writeFileSync(
      fake,
      `#!/bin/sh
case "$1 $2" in
  "pr list") printf '%s\\n' "$PULLS" ;;
  "api repos/example/repo/commits/main") echo abc123 ;;
  "run list") echo '[{"databaseId":42,"conclusion":"success"}]' ;;
  *) exit 1 ;;
esac
`,
    );
    chmodSync(fake, 0o755);
    const run = (pulls: object[]) => {
      writeFileSync(output, "");
      execFileSync(process.execPath, [GATE], {
        env: {
          ...process.env,
          PATH: `${dir}${delimiter}${process.env.PATH ?? ""}`,
          GITHUB_REPOSITORY: "example/repo",
          GITHUB_OUTPUT: output,
          PULLS: JSON.stringify(pulls),
        },
      });
      return readFileSync(output, "utf8");
    };
    const fork = { number: 1, headRefName: "release-plz-fork", isCrossRepository: true };
    assert.equal(run([fork]), "head=abc123\n");
    assert.match(run([fork, { number: 2, headRefName: "release-plz-manual", isCrossRepository: false }]), /^reason=.*#2/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

// The GitHub stand-in is the only program on PATH, as on a runner without
// coreutils (macOS before 27.2 has no `timeout`), and uses shell builtins only.
test("given running CI that passes, the gate needs no program but gh to wait for it", () => {
  const dir = mkdtempSync(join(tmpdir(), "release-gate-"));
  try {
    const fake = join(dir, "gh");
    const output = join(dir, "output");
    writeFileSync(
      fake,
      `#!/bin/sh
case "$1 $2" in
  "pr list") echo '[]' ;;
  "api repos/example/repo/commits/main") echo abc123 ;;
  "run list") echo '[{"databaseId":42,"conclusion":""}]' ;;
  "run watch") exit 0 ;;
  *) exit 1 ;;
esac
`,
    );
    chmodSync(fake, 0o755);
    writeFileSync(output, "");
    execFileSync(process.execPath, [GATE], {
      env: { ...process.env, PATH: dir, GITHUB_REPOSITORY: "example/repo", GITHUB_OUTPUT: output },
    });
    assert.equal(readFileSync(output, "utf8"), "head=abc123\n");
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});
