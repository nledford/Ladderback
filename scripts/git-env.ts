// Runs git for the script tests in a folder of their own, whatever git
// variables the caller exported. Under `git rebase -x` or a git hook, git
// exports GIT_DIR and friends, and a test's `git init` in a temp folder
// would otherwise act on the real repository instead (#1851).

import { type SpawnSyncReturns, spawnSync } from "node:child_process";

/** `env`, less the variables that point git at a repository. */
export function gitEnv(env: NodeJS.ProcessEnv = process.env): NodeJS.ProcessEnv {
  return { ...env };
}

/** Runs git with `args` in `dir`, in `gitEnv(env)`. */
export function git(dir: string, args: string[], env: NodeJS.ProcessEnv = process.env): SpawnSyncReturns<string> {
  return spawnSync("git", args, { cwd: dir, env: gitEnv(env), encoding: "utf8" });
}
