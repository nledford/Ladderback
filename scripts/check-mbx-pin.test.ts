import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";

const script = join(import.meta.dirname, "check-mbx-pin.ts");

function check(action: string) {
  const dir = mkdtempSync(join(tmpdir(), "mbx-pin-"));
  try {
    const path = join(dir, "action.yml");
    writeFileSync(path, action);
    return spawnSync(process.execPath, [script, path], { encoding: "utf8" });
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

const action = (version: string) => `runs:
  using: composite
  steps:
    - uses: jdx/mr-boxington-action@abc
      with:
${version}        github-cache-mode: target
`;

test("the mbx action requires an exact release version", () => {
  for (const version of ["", "        version: latest\n", '        version: ""\n', "        version: 2\n"]) {
    const result = check(action(version));
    assert.notEqual(result.status, 0);
    assert.match(result.stderr, /mbx.*version/i);
  }
  assert.equal(check(action('        version: "2.2.0"\n')).status, 0);
});

test("a version on another step does not pin mbx", () => {
  const result = check(`${action("")}    - uses: other/action@abc\n      with:\n        version: 2.2.0\n`);
  assert.notEqual(result.status, 0);
  assert.match(result.stderr, /mbx.*version/i);
});
