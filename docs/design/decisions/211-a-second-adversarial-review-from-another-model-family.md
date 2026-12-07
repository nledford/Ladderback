# Decision 211: On a risky branch, a second adversarial review comes from another model family

**On a branch that touches an invariant of §0, security-sensitive code or concurrency and maintenance logic, the maintainer has a second independent adversarial review run beside the first, by a model from a different family than the one that wrote the change and reviewed it first, before merging. It reads only the diff and the rules, its findings are checked against the code like any reviewer's, and its verdict never decides a merge alone. Contributors are encouraged to run it, the first adversarial review AGENTS.md asks for and CodeRabbit's local review of [decision 190](190-a-local-coderabbit-review-beside-the-adversarial-review.md), but none is required of them: a pull request is never held back or turned away for lacking one, and the maintainer runs what's missing** (recorded 2026-12-06, §13.8; the maintainer's decision). It amends decision 190 and the independent-review section of AGENTS.md.

## Why

- **Reviewers of one family miss the same things.** A reviewer from the family that wrote the change shares its blind spots. On #2064 a second review found a hook timed out at the spawn gate still recording `priority-not-lowered`, which the first review and CodeRabbit had both passed. On #1468's slice 5c it found that the read-only store open skipped the newer-schema check, so a folder from a newer release could read as unused and lose its keys, and in a later round that the rejoin steps reopened an I1 window.
- **It is cheap enough to run on every risky branch.** In the trial of 2026-12-06 a review with a call budget cost between $0.29 and $0.66 and finished in under 3 minutes.
- **Its verdicts aren't reliable alone.** Across the benchmark of 2026-12-06 one model said merge on branches the first review rightly held, three times in five cases, so findings are evidence and the verdict is a vote.
- **Tools shouldn't stand between a contributor and a first pull request.** Both reviews need an account, and the second a paid model; asking that of someone sending a first fix would turn people away for the project's own convenience. The maintainer already runs both, so a contributor's run saves time but changes no outcome.

## Decided

1. **When.** On the branches decision 190 names, plus concurrency and maintenance logic: after the branch's checks pass, beside the first adversarial review and before the pull request is marked ready. Mechanical work is exempt, as for the first review.
2. **What it gets.** The diff, AGENTS.md and the design, read-only, in a throwaway copy; a short statement of what the change claims and which invariants it touches; a budget of tool calls after which it reports with unfinished leads marked unconfirmed. It builds and runs nothing.
3. **Which model.** Any model of a different family from the change's author and first reviewer, served under terms that keep the code out of training. The project names no vendor; a contributor's own choice is recorded in the pull request.
4. **Findings.** Each is checked at the head: fixed with a failing test first, filed as an issue, or rejected with its reason. The pull request's review section lists each review's findings and which review found each.
5. **Re-review.** Once per change, again only when the fixes change the design, as for the first review.
6. **Contributors.** This review, decision 190's local CodeRabbit review and the first adversarial review AGENTS.md asks for are welcome from a contributor and asked for politely, never required: a review can cost more tokens than the change. A pull request without them is reviewed and merged on the same terms; the maintainer runs them before merging. Decision 190's command, budget and handling of findings stay as it sets them.

## Rejected

- **Two reviews from the same family:** cheaper to set up, but they share blind spots, which is what the second review is for.
- **A CI check:** reviews take minutes, cost money per run and need judgment on each finding; a check would block merges on a third party's availability.
- **Every branch:** the cost and the checking time pay off where an invariant or security is at stake.
- **Naming a vendor in the project:** models and prices change monthly; the rule is the family difference, not the product.
- **Required of every contributor:** it would make an account, a paid model or a large token bill the price of contributing, while the maintainer's own run catches the same things.
