# Decision 248: How are the workflows' own conventions kept?

**By checks, not by review. `scripts/check-workflow-conventions.ts` holds each convention a static reading of the workflows can see, as a rule with tests, and `just lint-workflows` runs it beside actionlint and zizmor. A convention only a run can see is checked by the job that runs it. `Workflow lint (actionlint, zizmor)` becomes a required check, and `just quick-ci` runs it. A fix for a broken convention adds its rule in the same pull request** (recorded 2026-12-18, proposed for the maintainer's choice; question 4 of [#2497](https://github.com/nledford/Ladderback/issues/2497), built in [#2500](https://github.com/nledford/Ladderback/issues/2500)). It adds a name to development.md §13.8's "Required check names". Until #2500 lands, §13.8 describes what runs.

## Why

- **Review missed the same mistakes again and again.** The 2026-12-18 review found:
  - three scheduled report jobs that fire on `failure()` and miss a canceled run ([#2486](https://github.com/nledford/Ladderback/issues/2486));
  - five `setup-node` steps without `package-manager-cache: false` and two tag checkouts without `refs/tags/` ([#2496](https://github.com/nledford/Ladderback/issues/2496));
  - three long jobs with no step limit ([#2494](https://github.com/nledford/Ladderback/issues/2494));
  - an unpinned binary behind a pinned action ([#2482](https://github.com/nledford/Ladderback/issues/2482));
  - cache keys no prune family claims ([#2488](https://github.com/nledford/Ladderback/issues/2488)).

  Several were written down, such as the prune families in `.github/actions/browser/action.yml` and the step limits in §13.8, and later places broke them anyway.
- **What the lint finds doesn't block a merge.** `Workflow lint` isn't required, so a pull request can merge past a red actionlint or zizmor.
- **A rule is cheaper than a review.** Each rule is a few lines over the workflow files, tested against a passing and a failing example, and runs in seconds.

## Decided

1. **The check.** `scripts/check-workflow-conventions.ts`, with its tests, reads `.github/workflows/*.yml` and `.github/actions/*/action.yml`. The tooling has no dependencies (decision 46), so it reads the files by their indentation, as the other scripts read theirs; a YAML parser would be a new dependency for the maintainer to approve (§13.9). A shape it can't read, such as a folded `if: >-` it has no form for, fails with a message that says so, never passes. Each failure names the rule, the file and the line, and says what the rule wants.
2. **The first static rules,** each landing with the fix that makes it pass:
   - a scheduled report job's `if:` reports every result but `success` (#2486), compared in one written form after folding lines and spaces;
   - every `actions/setup-node` step sets `package-manager-cache: false` (#2496);
   - a `ref:` built from a tag input starts with `refs/tags/` (#2496);
   - a job whose `timeout-minutes` is a number over 20 has at least one step with a lower limit (#2494). A job whose limit is an expression, or that calls a reusable workflow, is held to it by its comment, not this rule;
   - the mbx action has a `version:` (#2482).
3. **Rules only a run can see.** A cache key is built from runner variables and inputs at run time, so `cache-prune` fails when a saved key matches no family, or more than one (#2488). It isn't a required check, and its failure is reported on `main`'s run.
4. **Required.** `Workflow lint (actionlint, zizmor)` runs on every pull request except a docs-only one, where it is skipped and counts as passed. Its `if:` gets a rule of its own, since a mistyped condition would skip the gate as silently as a docs-only change does. The maintainer adds it to the "Protect main" ruleset, and §13.8 lists it.
5. **zizmor's online audits** (known-vulnerable actions, impostor commits) run on pull requests that change `.github/`, where a fork could pin a commit that no tag holds, and on `main`'s push run. Other pull requests run them offline, so an advisory published overnight can't block an unrelated change.
6. **The local lane.** `just quick-ci` runs `just lint-workflows` offline, so a required check isn't first seen failing on CI.

## Cost

- **One more required check.** It runs on nearly every pull request, though it builds nothing. A rule that is wrong blocks merges until it is fixed, as any required check does.
- **A second place for some conventions.** The rule and the comment that explains it can drift. The rule's message cites the comment's file, so a change to one points at the other.
- **actionlint and zizmor locally.** `just quick-ci` needs both installed, as CI's job does; `just setup` installs them.

## Considered and rejected

- **Required only when `.github/` changes.** GitHub has no required check by path: a workflow that doesn't run leaves its check pending and blocks the merge. A job that runs and skips is what item 4 decides.
- **More zizmor rules instead.** zizmor checks security patterns that hold in any repository. It can't know this one's conventions.
