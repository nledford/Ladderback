# Decision 230: Where does a release candidate soak, so `main` can keep taking contract changes?

**A release candidate soaks on a short-lived `release/X.Y` branch cut at its tag, `X.Y.0` is tagged there, and `main` reopens to every change the moment the branch is cut** (recorded 2026-12-15, the maintainer's decision). It amends [decision 224](224-releases-follow-a-weekly-cadence.md), point 1 ("a release candidate first") and point 4, which turned release branches down before `1.0.0`; it uses the same branch-from-a-tag tooling as [decision 229](229-hotfixes-ship-the-same-day-from-the-last-tag-when-main-isnt-soaked.md).

**Amended by decision 241** (2026-12-17): only a fix touching I1 to I11, the wire contract, a store migration or the worker protocol makes a new candidate and restarts the soak, which ends on exit criteria rather than a date (point 2); 0.9.0-rc.3 on `release/0.9` is the first soak branch (point 5).

## The rule

1. **Cut.** When `X.Y.0-rc.1` is tagged, `just soak-branch <rc tag>` makes `release/X.Y` at that tag (#2367). From then on, `main` takes contract changes again, and its next release is the next minor.
2. **During the soak.** The maintainer's machines run the branch's build. A fix found during the soak merges to `main` first and is then picked onto the branch, the same way a hotfix is. A fix that changes the contract (the wire contract, a store migration or the configuration) makes a new candidate on the branch, `X.Y.0-rc.N`, and the soak starts again.
3. **Release.** `X.Y.0` is tagged on the branch once the candidate has run cleanly. A patch for `X.Y` before the next minor ships is a hotfix from that tag (decision 229).
4. **End.** The branch is deleted after the release and never merges back: everything on it merged to `main` first. Only one soak branch exists at a time.
5. **Not this time.** 0.9.0's candidate is already soaking from `main`, so the first soak branch is the next minor's.

## Why

Before `1.0.0` most work changes the contract, and a candidate soaks for days. With the soak on `main`, every contract change built during it waits: in the week of 0.9.0-rc.2, five finished pull requests (#2213 in two parts, #2231, #2232, #2299) waited, and would then have landed together, the bunching that staggered merges exist to prevent (§13.8). A branch cut at the candidate's tag keeps what's soaking fixed and lets the rest move.

Decision 224 turned release branches down because a standing branch needs every fix picked onto it and release tooling that runs from it every week. This branch exists for one soak, a few days per minor, and only fixes found in that soak are picked onto it.

## Alternatives rejected

- **Holding contract changes while a candidate soaks**, as before. A week's backlog each minor, then a batch.
- **Contract changes behind default-off switches.** A wire field can't be half on between a hub and its machines, and each switch needs a pull request to add it and another to remove it.
- **A standing `next` branch for contract changes.** Two branches to run CI on, merge between and look in, for the whole of development.

## Cost

- `just soak-branch`, and release workflows that build a tag on a `release/*` branch (#2367).
- `main`'s new contract changes don't run on real machines until the next candidate, which then soaks them.
- A fix found during a soak is picked onto the branch by hand, with the same checks as a hotfix.
