# Decision 247: Whose identity opens release pull requests and pushes release tags?

**A GitHub App of the project's own, installed on this repository only, with `contents` and `pull-requests` write and nothing else. It bypasses no ruleset, except one that lets only it create `v*` tags. The workflow's release PR and its tag are made with an installation token of the app, minted by a job of the `release` environment, which expires within the hour. `RELEASE_PLZ_TOKEN`, a token of the maintainer's own account, goes away** (recorded 2026-12-18, proposed for the maintainer's choice; question 3 of [#2497](https://github.com/nledford/Ladderback/issues/2497), built in [#2499](https://github.com/nledford/Ladderback/issues/2499)).

It changes operations.md §12.1: step 2 (the token), step 4 (who tags), the "Tags" paragraph ("creating one stays open to the release workflow's `GITHUB_TOKEN`"), and the settings the section lists. It changes what [decision 205](205-a-backup-mirror-on-tangled.md)'s tag trigger receives. Until #2499 lands, §12.1 describes what runs.

## Why

- **The token can do what the maintainer can.** `RELEASE_PLZ_TOKEN` is a fine-grained token of the maintainer's account. The maintainer's role can bypass the ruleset through a pull request, so a leaked token could merge a pull request past the required checks. It lasts for months, and when it expires the scheduled release PR fails with no report ([#2481](https://github.com/nledford/Ladderback/issues/2481)).
- **Tags start no workflow.** The `release` job pushes the tag with `GITHUB_TOKEN`, and events from that token start no workflow. So `mirror.yml`'s `v*` trigger has never fired: 0 of 193 mirror runs were for a tag, and a tag reaches Tangled only with the next push to `main` ([#2492](https://github.com/nledford/Ladderback/issues/2492)).
- **Only a second identity starts CI.** A release PR opened with `GITHUB_TOKEN` starts no CI either, which is why the separate token exists (§12.1, step 2). Some identity other than the workflow's own is needed; the question is which.

## Decided

1. **The app** (settings, maintainer): created under the maintainer's account and installed on `nledford/Ladderback` only, with repository permissions `contents: write` and `pull-requests: write`.
2. **Rulesets.** The app bypasses no rule of "Protect main", of the release branches or of "Protect release tags". A ruleset's bypass covers all its rules, so a second tag ruleset, "Create release tags", restricts creating `v*` tags alone, with the app as its only bypass actor: no other token can create a release tag, and the app can't move or delete one.
3. **Its key**: the app ID is a variable and the private key a secret, both in the `release` environment.
4. **Who holds it.** `release-pr` already runs in that environment. The `release` job, which runs on every push and names no environment today, is split:
   - a job without the environment decides whether the push merged a release PR, as `scripts/release-branch.ts` does now;
   - only then does a job in the `release` environment mint the token and run release-plz.

   So a push that releases nothing never touches the key, and is never a deployment. A release from a `release/*` or `hotfix/*` branch needs that branch in the environment's deployment branches first ([#2479](https://github.com/nledford/Ladderback/issues/2479)).
5. **Minting** uses `actions/create-github-app-token`, pinned by SHA (a new action, so the maintainer approves it, development.md §13.9), or a script that signs the app's JWT and calls `gh api`. The implementation picks one and says why.
6. **Uses.** release-plz opens the release PR and pushes the tag with that token. `mirror.yml`'s `v*` trigger then fires for each release tag, which settles #2492 with no change to the mirror. Everything else keeps `GITHUB_TOKEN`.
7. **By hand.** `just release-pr <version>`, for a candidate, a soak branch or a hotfix, still opens its pull request as the maintainer, who is running it.
8. **Removed.** The `RELEASE_PLZ_TOKEN` secret and its fallback to `GITHUB_TOKEN` in `release.yml`.

## Cost

- **What a leaked key still does.** The key doesn't expire; it is rotated by hand. With it, anyone can open a pull request on this repository, and since the ruleset requires no approving review and auto-merge is allowed, set it to merge once its checks pass, with no person involved. They can also create a release tag. That is less than a leaked `RELEASE_PLZ_TOKEN` does today, which adds the bypass, but it isn't nothing.
- **One more thing in the settings** that no file holds, set up once and listed in §12.1.
- **Tags reach the mirror before their release is published,** under [decision 246](246-a-release-is-published-last-and-then-cannot-change.md); a tag whose draft is abandoned stays there too.

## Considered and rejected

- **A fine-grained token of a machine account.** It needs a second GitHub account, it still expires unnoticed, and its scope is a user's, not a repository's.
- **Keeping the maintainer's token.** That is the risk above.
- **`GITHUB_TOKEN` alone, with the mirror called from `release.yml`.** It fixes the mirror, but the release PR then gets no CI.
- **Requiring an approving review.** It would stop an unattended merge, but the maintainer is the only reviewer and can't approve their own pull requests.
