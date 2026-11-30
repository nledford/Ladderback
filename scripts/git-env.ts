// Runs git for the scripts and their tests in the folder named, whatever git
// variables the caller exported. Under `git rebase -x` or a git hook, git
// exports GIT_DIR and friends, and a test's `git init` in a temp folder
// would otherwise act on the real repository instead (#1851).

import { type SpawnSyncReturns, spawnSync } from "node:child_process";

// The repository-locating variables, and those `git rev-parse --local-env-vars`
// lists (git 2.56), which git itself clears when it moves to another repository.
const repositoryVariables = [
  "GIT_DIR",
  "GIT_WORK_TREE",
  "GIT_INDEX_FILE",
  "GIT_OBJECT_DIRECTORY",
  "GIT_ALTERNATE_OBJECT_DIRECTORIES",
  "GIT_COMMON_DIR",
  "GIT_PREFIX",
  "GIT_NAMESPACE",
  "GIT_CEILING_DIRECTORIES",
  "GIT_CONFIG",
  "GIT_CONFIG_PARAMETERS",
  "GIT_CONFIG_COUNT",
  "GIT_IMPLICIT_WORK_TREE",
  "GIT_GRAFT_FILE",
  "GIT_NO_REPLACE_OBJECTS",
  "GIT_REPLACE_REF_BASE",
  "GIT_SHALLOW_FILE",
];

/** `env`, less the variables that point git at a repository. */
export function gitEnv(env: NodeJS.ProcessEnv = process.env): NodeJS.ProcessEnv {
  const clean = { ...env };
  for (const name of repositoryVariables) delete clean[name];
  return clean;
}

/** Runs git with `args` in `dir`, in `gitEnv(env)`. */
export function git(dir: string, args: string[], env: NodeJS.ProcessEnv = process.env): SpawnSyncReturns<string> {
  return spawnSync("git", args, { cwd: dir, env: gitEnv(env), encoding: "utf8" });
}
