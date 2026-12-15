# Decision 229: How does a fix that can't wait for Tuesday reach people?

**A fix that can't wait is a pull request like any other, put at the front of the merge train, and released the same day: from `main` when everything on `main` since the last tag has soaked or changes no contract, otherwise as a patch cut from the last tag** (recorded 2026-12-15, the maintainer's decision). It amends [decision 224](224-releases-follow-a-weekly-cadence.md), point 4: a safety release came only from `main`.

## The rule

1. **What can't wait.** A same-day release is for:
   - an invariant, I1 to I11 (§0), at risk;
   - backups stopping after an upgrade: a crash loop, a refused migration, a daemon that won't start;
   - a security hole reachable from the home network ([decision 182](182-the-default-deployment-is-a-home-network.md)).

   Anything else waits for Tuesday's release.
2. **The fix.** When one merge caused the fault and reverting it is clean, a revert pull request comes first, and the proper fix follows. Otherwise the fix is a pull request with every required check, test first as always (§13.1), with the adversarial review and CodeRabbit. It carries the `hotfix` label: it goes to the front of the merge train, and every other train waits until it has merged.
3. **Where it's released from.**
   - **From `main`**, when every change on `main` since the last tag has soaked in a release candidate or changes no contract (the wire contract, a store migration, the configuration). The fleet runs `main`'s head through one scheduled backup on each machine, a few hours rather than days, and then the release PR merges.
   - **From the last tag**, otherwise. The fix merges to `main` first. `just hotfix <tag> <pr>` then makes `hotfix/X.Y.Z` at the tag, cherry-picks the fix, and releases `vX.Y.Z` with the usual builds (#2367). The branch lives only for that release and never merges back: the fix is already on `main`, and `main`'s next release carries it again. The fix must keep the patch contract (operations.md §12.1), or it can't be released this way.
4. **Telling people.**
   - The release notes start with what to do: upgrade now, and whether machines can be upgraded one at a time.
   - A security fix is also published as a GitHub security advisory.
   - Because the soak was short, nothing else merges until the fleet has run the release for a day.

## Why

On most days `main` holds contract changes waiting for their release candidate; between 0.9.0-rc.1 and rc.2 it held four. A same-day release from such a `main` would ship them without their soak, as a minor that makes every machine upgrade together. Cutting the fix from the tag ships only the fix.

The branch from the tag isn't the release branch decision 224 turned down before `1.0.0`. That one lived on, so every fix had to be picked onto it and the release tooling had to run from it every week. This one exists only during an emergency, and nothing merges back.

## Alternatives rejected

- **Keeping `main` releasable as a patch at all times**, by merging contract changes only just before a release candidate. Those merges would bunch into one day, and semantic conflicts between merges that share no file are what staggering merges exists to prevent (§13.8).
- **Releasing `main` as it is, unsoaked changes and all.** A hotfix would carry untested contract changes, and force every machine to upgrade together, on the day something has already gone wrong.

## Cost

- The `just hotfix` recipe, and release workflows that build a tag pushed from a `hotfix/*` branch (#2367). It's needed before the first emergency, so it's built before `0.9.0`.
- A fix released from the tag reaches people twice: in the patch, and again in `main`'s next release, whose notes say so.
