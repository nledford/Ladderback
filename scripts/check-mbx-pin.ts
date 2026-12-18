// Check the mbx step in the Rust setup action. Keep the version a literal
// release, so neither a missing input nor "latest" silently changes CI.
import { readFileSync } from "node:fs";

const path = process.argv[2] ?? ".github/actions/setup-rust/action.yml";
const action = readFileSync(path, "utf8");
const steps = action.split(/^    - /m).slice(1);
const mbx = steps.filter((step) => /^(?:      )?uses: jdx\/mr-boxington-action@[^\s#]+/m.test(step));
const versions = mbx.flatMap((step) => {
  const inputs = step.match(/^      with:\s*\n((?:^        .*\n|^\s*\n)*)/m)?.[1] ?? "";
  return [...inputs.matchAll(/^        version: *(?:"\d+\.\d+\.\d+"|'\d+\.\d+\.\d+'|\d+\.\d+\.\d+) *(?:#.*)?$/gm)];
});
if (mbx.length !== 1 || versions.length !== 1) {
  console.error(`${path}: the mbx action must have exactly one literal major.minor.patch version`);
  process.exitCode = 1;
}
