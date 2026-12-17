# Decision 224: Releases follow a weekly cadence, and milestones carry no version

**Every Tuesday a release PR opens from whatever is on `main`, the commits decide its version, and milestones order the work under a theme with no version in their titles** (recorded 2026-12-13, the maintainer's decision). It amends [decision 119](119-components-when-a-page-needs-them.md) as amended on 2026-12-06 and 2026-12-11: the release each milestone shipped in, `1.0.0` following M10, and each milestone's GitHub title naming its release are replaced. The order of the milestones, and 119's rule for components, stand.

**Amended by decision 229** (2026-12-15, #2367): a fix that can't wait goes to the front of the merge train and is released the same day, from `main` when everything on it since the last tag has soaked or changes no contract, and otherwise as a patch cut from the last tag (point 4).

**Amended by decision 230** (2026-12-15, #2367): a release candidate soaks on a short-lived `release/X.Y` branch cut at its tag, `X.Y.0` is tagged there, and `main` keeps taking contract changes meanwhile (points 1 and 4).

**Amended by decision 241** (2026-12-17): a release goes through named stages, an optional beta and then candidates on `release/X.Y`, and a candidate's soak ends when its exit criteria are met, not after "a few days"; Tuesday ships the candidate that has met them (point 1).

## The rule

1. **Cadence.** Every Tuesday a release PR opens from whatever is on `main`, and the maintainer approves and merges it. A scheduled workflow opens it; that workflow comes in a `ci:` pull request of its own, after this decision.
   - **Soak on the same day.** The release PR merges the day it opens, after the maintainer's machines have been upgraded to its head and run cleanly. release-plz tags the commit where the PR merges, so a PR left open for days would ship whatever merged in between, which no machine had run. Something that merges after the PR opens waits for the next Tuesday, and the PR is updated only when the fleet is upgraded again.
   - **A release candidate first for a contract change.** A minor whose changes touch the wire contract, add a store migration or change the configuration first ships as `X.Y.Z-rc.1`, made with `just release-pr` (operations.md §12.1). That candidate runs on the maintainer's machines for a few days before the release ships. A patch, or a minor that adds only features, needs no candidate.
2. **The commits propose the version**, as release-plz already does (operations.md §12.1): before `1.0.0` a `feat:` commit or a `!` bumps the minor, and a release with only `fix:` commits is a patch. The maintainer checks the proposal against the contract table on the release PR. A fix that changes the wire contract, adds a store migration or changes the configuration makes the release a minor, set with `release-plz set-version`, so a patch always means fixes that need no fleet-wide upgrade. Otherwise `set-version` is used only for the first release, release candidates and `1.0.0`.
3. **Skip rules.** There is no release when `main`'s CI is red on its head, or when nothing user-facing changed since the last tag. The release then waits for the next Tuesday, or for the fix.
4. **Safety releases.** A data-safety fix, anything touching invariants I1 to I11, is released the same day, from `main`, with no release branch. Release branches wait until after `1.0.0`, when `main` may hold breaking changes a fix mustn't carry; before then they aren't needed.
5. **What a version tells someone upgrading, before `1.0.0`.** A minor may change the wire contract in place, so its release notes say to upgrade the hub and every paired machine together. A patch never changes the wire contract, a store migration or the configuration, so machines can be upgraded one at a time.
6. **Milestones** order the work and name a theme, without a version: "Version 0.10.0: Repository integrity (M17)" becomes "Repository integrity (M17)", and so on. `1.0.0` ships when the 1.0 must-haves are done, with `set-version`, not after a count of releases. The milestone order is unchanged, and the tray (M11) stays before `1.0.0`. The milestones after it ("Version 1.1.0" and later) keep their titles for now, and each takes a theme title when it is planned.
7. **CI and code health (M18)** is an ongoing track before `1.0.0`, with no place in the release order. Its items are pulled when they cut CI cost or close a gap.

## Why

- **Fixes weren't reaching users.** Since `v0.8.0` on 2026-12-01, 152 commits have merged, 40 of them fixes, and nobody running a release has them: among them #2194 (no finding sends a person to a rustic command), #2258 (an exported profile says Ladderback maintains its repository), #2206 and #2269 (an rclone or a hook stops when the daemon dies) and #2227 (a backup over a damaged index ends with a warning, fixed by #2266). A release tied to a whole milestone holds every fix until the milestone's last issue closes.
- **The version mapping kept moving.** The release each milestone shipped in was renumbered three times this month (decision 119's amendments of 2026-12-01, 2026-12-06 and 2026-12-11), each time across the roadmap, the README and the GitHub titles. A theme without a version doesn't move when a milestone is inserted.
- **The commits already say what a release is.** release-plz reads the bump from Conventional Commits; letting it decide removes the `set-version` patch that held a feature, and makes "patch" mean one thing to a person upgrading a fleet.

## Alternatives rejected

- **A branch for the coming release, with `main` kept as the latest stable.** Every workflow, the tag ruleset, release-plz and the merge tooling read `main`. Every fix to the stable line would have to merge back into the coming one. And people install from release tags, not from `main`, so a stable `main` would give them nothing.
- **A release branch cut on Tuesday and tagged after a soak, before `1.0.0`.** Every fix would be cherry-picked, and the release tooling would have to run from a branch other than `main`. The same-day soak and the candidates above catch what a soak would, at no such cost. Release branches come after `1.0.0` (point 4).

## Cost

- **A release PR every week** for the maintainer to check against the contract table and merge, and its notes to edit.
- **CI time:** each release runs the release builds, the archives, the packages and the image.
- **Slices planned so each release is coherent.** Whatever is on `main` on a Tuesday ships, so a feature split over several pull requests lands behind a switch or in an order where each step stands alone.
