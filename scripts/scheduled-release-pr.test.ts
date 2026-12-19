import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import { chmodSync, mkdtempSync, readFileSync, rmSync, writeFileSync, mkdirSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";

import { gitEnv } from "./git-env.ts";

const script = fileURLToPath(new URL("./scheduled-release-pr.ts", import.meta.url));
const realGit = execFileSync("which", ["git"], { encoding: "utf8" }).trim();

function scenario(
  options: {
    existing?: string;
    appear?: number;
    moved?: number;
    nothing?: boolean;
    badNotes?: boolean;
    failUpdate?: boolean;
    initialVersion?: string;
    untagged?: boolean;
  } = {},
) {
  const dir = mkdtempSync(join(tmpdir(), "scheduled-release-"));
  const repo = join(dir, "repo");
  const bin = join(dir, "bin");
  mkdirSync(repo);
  mkdirSync(bin);
  const git = (...args: string[]) => execFileSync(realGit, args, { cwd: repo, env: gitEnv(), stdio: "pipe" }).toString().trim();
  writeFileSync(join(repo, "Cargo.toml"), `[workspace.package]\nversion = "${options.initialVersion ?? "1.0.0"}"\n`);
  writeFileSync(join(repo, "CHANGELOG.md"), "# Changelog\n\n## [Unreleased]\n\n## [1.0.0] - 2026-01-01\n\nOld.\n");
  git("init", "-q");
  git("add", ".");
  git("-c", "user.name=Test", "-c", "user.email=test@example.com", "commit", "-qm", "initial");
  if (!options.untagged) git("-c", "tag.gpgSign=false", "tag", `v${options.initialVersion ?? "1.0.0"}`);
  const sha = git("rev-parse", "HEAD");
  const exe = (name: string, body: string) => {
    const path = join(bin, name);
    writeFileSync(path, `#!/usr/bin/env node\n${body}`);
    chmodSync(path, 0o755);
  };
  exe(
    "git",
    `const {spawnSync}=require('node:child_process'); const fs=require('node:fs'); const a=process.argv.slice(2); if(a.includes('push')) { fs.appendFileSync(process.env.LOG, JSON.stringify(['push',...a])+'\\n'); process.exit(0) } const r=spawnSync(${JSON.stringify(realGit)},a,{stdio:'inherit'}); process.exit(r.status ?? 1);`,
  );
  exe(
    "release-plz",
    `const fs=require('node:fs'); fs.appendFileSync(process.env.LOG,JSON.stringify(['update',...process.argv.slice(2)])+'\\n'); if (${!!options.failUpdate}) process.exit(1); if (!${!!options.nothing}) { fs.writeFileSync('Cargo.toml','[workspace.package]\\nversion = "1.1.0"\\n'); if (!${!!options.badNotes}) fs.writeFileSync('CHANGELOG.md','# Changelog\\n\\n## [Unreleased]\\n\\n## [1.1.0] - 2026-02-01\\n\\n### Added\\n\\n- Feature\\n\\n## [1.0.0] - 2026-01-01\\n\\nOld.\\n'); }`,
  );
  exe(
    "gh",
    `const fs=require('node:fs'); const a=process.argv.slice(2); fs.appendFileSync(process.env.LOG,JSON.stringify(a)+'\\n'); const count=(name)=>{const p=process.env.STATE+name; let n=fs.existsSync(p)?Number(fs.readFileSync(p)):0; fs.writeFileSync(p,String(++n)); return n;}; if(a[0]==='api' && a.at(-1).includes('/git/ref/')) { const n=count('main'); console.log(JSON.stringify({object:{sha:n===${options.moved ?? -1}?'f'.repeat(40):process.env.CHECKED_HEAD}})); } else if(a[0]==='api') { const n=count('pulls'); const mode=n>=${options.appear ?? 999}? 'same':${JSON.stringify(options.existing ?? "none")}; const pr=(repo,base,head)=>({base:{ref:base},head:{ref:head,repo:{full_name:repo}}}); const p=mode==='same'?[pr('owner/repo','main','release-plz-existing')]:mode==='other'?[pr('owner/fork','main','release-plz-existing'),pr('owner/repo','hotfix/1','release-plz-hotfix'),pr('owner/repo','main','feature')]:[]; const own=process.env.STATE+'head'; if(fs.existsSync(own)) p.push(pr('owner/repo','main',String(fs.readFileSync(own)))); console.log(JSON.stringify([p])); } else if(a[0]==='pr' && a[1]==='create') { fs.writeFileSync(process.env.STATE+'head', a[a.indexOf('--head')+1]); console.log('https://github.com/owner/repo/pull/123'); } else process.exit(2);`,
  );
  const log = join(dir, "log");
  const out = join(dir, "output");
  writeFileSync(log, "");
  writeFileSync(out, "");
  const result = spawnSync(process.execPath, [script], {
    cwd: repo,
    encoding: "utf8",
    env: {
      ...gitEnv(),
      PATH: `${bin}:${process.env.PATH}`,
      GH_TOKEN: "canary",
      GITHUB_REPOSITORY: "owner/repo",
      CHECKED_HEAD: sha,
      GITHUB_OUTPUT: out,
      LOG: log,
      STATE: join(dir, "state"),
    },
  });
  const calls: string[][] = readFileSync(log, "utf8")
    .trim()
    .split("\n")
    .filter(Boolean)
    .map((line) => JSON.parse(line));
  const output = readFileSync(out, "utf8");
  rmSync(dir, { recursive: true, force: true });
  return { result, calls, output };
}

test("creates only a new draft with the generated version and release notes", () => {
  const { result, calls, output } = scenario({ existing: "other" });
  assert.equal(result.status, 0, result.stderr);
  assert.match(output, /status=created/);
  assert.match(output, /pr_url=https:\/\/github.com\/owner\/repo\/pull\/123/);
  const push = calls.find((call) => call[0] === "push") ?? [];
  assert.ok(push.some((arg) => /^--force-with-lease=refs\/heads\/release-plz-scheduled-.*:$/.test(arg)));
  assert.ok(!push.join(" ").includes("canary"));
  const create = calls.find((call) => call[0] === "pr") ?? [];
  assert.ok(create.includes("--draft"));
  assert.ok(create.includes("chore: release v1.1.0"));
  const body = create[create.indexOf("--body") + 1] ?? "";
  assert.match(body, /Feature/);
  assert.doesNotMatch(body, /Old\./);
  assert.deepEqual(
    calls.filter((call) => call[0] === "update").map((call) => call.slice(1)),
    [["update"]],
  );
});

test("a beta workspace version can be considered for release", () => {
  const { result, output } = scenario({ initialVersion: "1.0.0-beta.1" });
  assert.equal(result.status, 0, result.stderr);
  assert.match(output, /status=created/);
});

test("preserves existing releases, including one appearing during update or after push", () => {
  for (const options of [{ existing: "same" }, { appear: 2 }, { appear: 3 }]) {
    const { result, calls, output } = scenario(options);
    assert.equal(result.status, 0, result.stderr);
    assert.match(output, /status=existing/);
    assert.match(output, /reason=/);
    assert.ok(!calls.some((call) => call[0] === "pr"));
    assert.ok(!calls.some((call) => call.includes("close") || call.includes("edit")));
  }
});

test("fails naming the draft when another release PR opened beside it", () => {
  const { result, output } = scenario({ appear: 4 });
  assert.notEqual(result.status, 0);
  assert.match(result.stderr, /https:\/\/github\.com\/owner\/repo\/pull\/123/);
  assert.match(output, /pr_url=https:\/\/github\.com\/owner\/repo\/pull\/123/);
  assert.doesNotMatch(output, /status=created/);
});

test("does not push or create when no version is releasable", () => {
  const { result, calls, output } = scenario({ nothing: true });
  assert.equal(result.status, 0, result.stderr);
  assert.match(output, /status=nothing/);
  assert.match(output, /reason=/);
  assert.ok(!calls.some((call) => call[0] === "push" || call[0] === "pr"));
});

test("skips a head whose own release is not tagged yet", () => {
  const { result, calls, output } = scenario({ untagged: true });
  assert.equal(result.status, 0, result.stderr);
  assert.match(output, /status=unpublished/);
  assert.match(output, /reason=.*v1\.0\.0/);
  assert.ok(!calls.some((call) => call[0] === "update" || call[0] === "push" || call[0] === "pr"));
});

test("fails safely when update fails or release notes are missing", () => {
  for (const options of [{ failUpdate: true }, { badNotes: true }]) {
    const { result, calls } = scenario(options);
    assert.notEqual(result.status, 0);
    assert.ok(!calls.some((call) => call[0] === "push" || call[0] === "pr"));
  }
});

test("checks main before and after creating the draft", () => {
  for (const moved of [1, 2, 3, 4]) {
    const { result, calls, output } = scenario({ moved });
    assert.notEqual(result.status, 0);
    assert.match(result.stderr, /main moved/);
    assert.equal(
      calls.some((call) => call[0] === "pr"),
      moved === 4,
    );
    if (moved === 4) {
      assert.match(output, /pr_url=/);
      assert.doesNotMatch(output, /status=created/);
    }
  }
});
