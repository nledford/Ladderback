<!-- Title: a Conventional Commit written for users (feat:, fix:, docs: …); it becomes the changelog entry. Check it with `just check-pr-title "<title>"`. A breaking change is `feat!:`/`fix!:` with a `BREAKING CHANGE:` paragraph below (development.md §13.8). -->

<!-- The release notes credit you: your pull request's line reads "(#N, thanks @you)", and the release's Thanks section lists you, docs and test pull requests included. A co-author is credited through a `Co-authored-by: Name <email>` trailer whose address belongs to their GitHub account (operations.md §12.1, "Credits"). -->

<!-- One of: "Closes #N" when this finishes the issue, "Part of #N" when it is one slice of it. -->
Closes #

## What changes and why

<!-- What a person sees or can do now, then why; the design sections and decisions it follows or amends. -->

## How it was tested

- [ ] An issue agreed on this change first.
- [ ] A change of behavior starts with a `test:` commit whose tests fail, with its scenario in `features/` (AGENTS.md, "How to work"), and `just red-first` reports no GREEN line.
- [ ] `just quick-ci` passes.

<!-- The other checks run and their results: the scenarios touched (`just test-e2e --name`, `just test-ui <engine> --name`, the whole `@ui` suite when a shared component or the page frame changed), `just mutants` (caught and missed), CodeRabbit. A test in the skip list didn't pass: say it was skipped and why. -->

<!-- Delete each optional section below that doesn't apply. -->

## Screenshots

<!-- A change to what the web UI shows: before and after at 1280 and 390 px, light and dark, from `just screenshot`, neutral demo data only (development.md §13.8, "Screenshots in pull requests"). -->

| | Before | After |
|---|---|---|
| | | |

## Review

<!-- Optional, welcome on product code, an invariant, security-sensitive or concurrency code: the findings of any review you ran (an independent adversarial review, CodeRabbit, a second model from another family), each fixed (with its test) or rejected with the reason, saying which review found each (AGENTS.md, "Independent adversarial review"). None ran? Leave this empty; the maintainer reviews before merging. -->

## Exclusions and golden files

<!-- A new `.cargo/mutants.toml` exclusion or `#[expect]`: which, and its reason. A re-recorded golden file or snapshot: why the output changed. -->

## Known limits

<!-- A rare case left out on purpose, and the issue that tracks it. -->
