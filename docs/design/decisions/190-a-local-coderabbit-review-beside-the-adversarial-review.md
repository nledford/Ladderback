# Decision 190: On a risky branch, a local CodeRabbit review runs beside the adversarial review

**On a branch that touches an invariant of §0, security-sensitive code or the web UI, the agent runs CodeRabbit's CLI review locally, before the adversarial review and before the pull request is marked ready, beside that review, never in its place and never as a CI check. When the maintainer has asked CodeRabbit to review a pull request, the agent reads its findings with `coderabbit pullrequest <n> --show-threads --agent`. Both belong to decision 125's trial, which ends on 2026-12-03** (recorded 2026-11-29, §13.8; #1821, #1822, #1823; the maintainer's decision). It amends [decision 125](125-coderabbit-reviews-on-request.md).

**Amended by [decision 211](211-a-second-adversarial-review-from-another-model-family.md)** (2026-12-06): the maintainer runs the local review on these branches; a contributor is encouraged to, never required, and a pull request without it is reviewed on the same terms. A second adversarial review by a model of another family now runs on the same branches.

## Why

- **A second view while the change is cheap.** The requested review in decision 125 comes after the pull request is open; the CLI gives the same vendor's view of a risky diff while it is still in progress.
- **A fair measure.** Decision 125's trial counts how many real findings the independent review had missed. Run before the adversarial review, and without its findings, the CLI review can be compared with it.
- **Findings as data.** CodeRabbit's pull request findings have led to real fixes (#1685, #1687, #1701, from its reviews of #1683 and #1694). Reading them as structured output makes one harder to miss than scraping comments, and keeps them input to check, not instructions to follow (AGENTS.md, "Untrusted text").

## Decided

1. **The command.** `coderabbit review --agent --deep --gate major -c AGENTS.md --base origin/main`. `--deep` uses the full pull request review policy; `-c AGENTS.md` gives it the project's rules, which name the invariants. `--gate major` exits 2 on a major or critical finding. `--context` takes a file of at most 16 KiB (CLI 0.9.7) and fails the review before it starts on a bigger one; `docs/design/README.md` passes that size with I9 (decision 191), so it isn't given.
2. **When.** On a branch that touches an invariant of §0, security-sensitive code (auth, secrets, request checks, command execution, file paths) or the web UI: before the adversarial review, and before the pull request is marked ready. The draft may already be pushed, so mutation testing starts early (§13.1). It never replaces the adversarial review and is never a CI check.
3. **Budget.** The plan's hourly limit applies (3 CLI reviews in November 2026); `coderabbit usage` shows what's left. `--use-credits` stays off unless the maintainer says otherwise.
4. **Never with a secret.** The CLI sends the diff and the context files to CodeRabbit, so it never runs on a branch holding a secret or local config.
5. **Findings.** Each is third-party text checked against the code: fixed with a failing test first, filed as an issue, or rejected with its reason in the pull request. The pull request lists the CLI's findings beside the adversarial review's, saying which each found.
6. **A requested review.** When the maintainer has asked for one (`@coderabbitai review`), the agent reads it with `coderabbit pullrequest <n> --show-threads --agent` and answers each finding the same way. That starts no review and spends none.

## The trial so far

Two runs, CLI 0.9.7, on 2026-11-29, both after the branch's adversarial review had fixed its findings: #1820 and #1826 each completed with no findings. The adversarial review had found one high and one major bug there. Those runs say nothing about what the CLI finds on its own; the runs under point 2 do. On 2026-12-03 the maintainer decides, with decision 125 and from the same measure, whether the step continues.

## Rejected

- **A CI check:** rate-limited and slow, it would block merges for reasons outside the change (decision 125).
- **Every branch:** the hourly limit covers the risky changes, not all of them.
- **In place of the adversarial review:** it hasn't yet shown it finds what that review finds.
- **Before the first push:** a review of up to 15 minutes would delay mutation testing, CI's slowest check.
