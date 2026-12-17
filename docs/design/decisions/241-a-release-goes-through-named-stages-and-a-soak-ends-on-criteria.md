# Decision 241: A release goes through named stages, and a soak ends on criteria, not a date

**A release goes from `main` through an optional beta and one or more release candidates on `release/X.Y` to `X.Y.0`, each stage with its own rule for what may change; a candidate's soak ends when a fixed list of things has happened on the fleet, and only a risky fix restarts it** (recorded 2026-12-17, the maintainer's decision). It amends [decision 224](224-releases-follow-a-weekly-cadence.md), point 1 ("a release candidate first", "for a few days"), and [decision 230](230-a-release-candidate-soaks-on-a-short-lived-branch.md), points 2 and 5.

## The rule

1. **Stages.**

   | Stage | Built from | What may change | Who runs it |
   |---|---|---|---|
   | `main` | `main`, untagged | anything | the maintainer, with `just try` |
   | `X.Y.0-beta.N`, optional | `release/X.Y` | fixes, and contract fixes, the beta finds; no new features | the fleet |
   | `X.Y.0-rc.N` | `release/X.Y` | only soak fixes, picked from `main`; no contract change unless the fix needs one | the fleet |
   | `X.Y.0` | the last candidate's commit, tagged again | nothing | everyone |

2. **No alpha.** There are no outside testers, and `main` with `just try --demo` covers "might change entirely". A beta is only for a theme risky enough to want the fleet on it before its contract settles, such as M12's hub-managed maintenance or M17's guarded repair. Most minors go straight to a candidate.
3. **Entry to a candidate.** The branch cut freezes the scope; `main`'s CI is green on the tagged commit; the release notes and the contract table are written.
4. **The soak's exit criteria.** All of these, which take about 72 hours:
   - every machine upgraded in one sitting;
   - one scheduled backup on each machine;
   - one scheduled prune and one check, each by its repository's owner;
   - a hub restart;
   - going back to the previous release, by #2369's path.

   A prune marks unused packs and deletes them only on a later prune once the mark is `keep-delete` old, 6 days by default (background.md §2.2), so the soak sees a prune mark packs, not delete those it marked.
5. **What restarts the soak.** A fix touching an invariant from I1 to I11, the wire contract, a store migration or the worker protocol makes `rc.N+1`, and the criteria start again. A cosmetic, copy or other low-risk fix doesn't: it ships after the release as `X.Y.1`, or rides along without a restart.
6. **What ends a candidate.** A regression with no small fix is reverted on the branch, or that week's release is dropped. Features are never added to make up for it.
7. **Cadence.** Tuesday's release (decision 224) ships the candidate that has met its exit criteria. If none has, there is no minor that week, only patches from the branch. `main` never waits.
8. **First use.** 0.9.0-rc.3, on `release/0.9`, the first soak branch: this replaces 230's point 5. 0.9.0 is targeted for Tuesday 2026-12-22.

## Why

0.9.0's candidates kept taking contract changes: rc.1 on 2026-12-13, rc.2 on 2026-12-15, then rc.3. A candidate meant "`main` this week", and nothing said when a soak starts, what restarts it or when it ends. "A few days" was a date, not evidence: it said nothing of whether a prune, a hub restart or a downgrade had run on the build.

## Alternatives rejected

- **An alpha stage.** Nobody outside would run it, and `main` already is one.
- **A fixed soak length on the calendar.** A quiet week passes it with no prune or hub restart run; criteria name what must have happened.

## Cost

- A beta adds a branch cut and a fleet upgrade.
- Tracking the criteria is the maintainer's checklist, on each candidate's release PR (operations.md §12.1).
