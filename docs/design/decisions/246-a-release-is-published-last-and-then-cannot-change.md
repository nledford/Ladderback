# Decision 246: When does a GitHub release become public, and can it change after that?

**The release workflow creates each GitHub release as a draft, attaches every file to it, checks them, and publishes it as one last step. Immutable releases are on, so a published release's tag and files can't change; every branch that releases runs this flow before its next release. What a run does comes from the tag and its release, never from how the run was started, so rerunning any job, or the whole run, is safe** (recorded 2026-12-18, the maintainer's decision; question 2 of [#2497](https://github.com/nledford/Ladderback/issues/2497), built in [#2491](https://github.com/nledford/Ladderback/issues/2491)).

It changes operations.md §12.1: the "Tags" paragraph's rule for a run that failed after tagging, the paragraph on the archives ("the release is created first and the archives follow"), "The install script", and the settings the section lists. "The Docker image" keeps its order. Until #2491 lands, §12.1 describes what runs.

## Why

- **A release with half its files is public today.** The release is created when its tag is, and the archives and `SHA256SUMS` follow 16 to 37 minutes later (the last eight releases), or never if a build fails. Meanwhile it is GitHub's latest release, which `install.sh`, the daemon's update check and `curl …/latest/download/…` follow; the install script falls back to building from source for that window.
- **A rerun can change a published release.** `publish` uploads with `--clobber`. Rerunning a build leg rebuilds and uploads again, so the files people downloaded and the files on the release can differ, with nothing to show it.
- **Some failures have no clean way back.** A run that fails after tagging, rerun, finds the tag made and publishes nothing ([#2480](https://github.com/nledford/Ladderback/issues/2480)). Which jobs to rerun depends on which one failed.
- **Immutable releases need this order.** GitHub's docs recommend creating the release as a draft, attaching every file, then publishing. A release published before its files are attached is locked without them, and a tag name once used by an immutable release can never be used again, even after the release is deleted.

## Decided

1. **A draft first.** release-plz creates the tag, then the release as a draft (`git_release_draft = true` in `release-plz.toml`). A candidate is a draft too: a pre-release that isn't a draft is published, and locked, as soon as it is created.
2. **Files attach to the draft:** the install script, the archives, the packages and `SHA256SUMS`, never with `--clobber`. The install script's early attachment and its build-from-source window go away, since a draft is never GitHub's latest.
3. **Publish last, once.** One step of `publish` checks that the draft holds exactly the expected files, each matching `SHA256SUMS`, then runs `gh release edit --draft=false`. Nothing uploads after it.
4. **The images follow publishing, as today.** They download the published archives, so a failed image never holds back a release. With immutable releases on, GitHub adds its own release attestation; signing `SHA256SUMS` stays with [#1079](https://github.com/nledford/Ladderback/issues/1079).
5. **State, not attempt.** The jobs act only when `v<version>` points at the pushed commit, and then by its state:
   - no tag: release-plz tags and creates the draft;
   - a tag with no release (a run that stopped between the two, or a deleted draft): the workflow creates the draft from the tag's `CHANGELOG.md` entry;
   - a tag with a draft: the builds and `publish` run;
   - a published release whose version has no image tag: the image jobs run;
   - a published release with its image: nothing runs.

   `scripts/release-branch.ts released-tag` reads `isDraft` for this, not only the files' names.
6. **One run per tag.** Every job from the builds to the image tags is in a concurrency group named for the tag, so two runs for one tag never mix their files.
7. **The setting.** Immutable releases are on, set by the maintainer, and §12.1 lists it with the other settings no file holds. It was turned on on 2026-12-18, before this flow existed, and kept on: the flow reaches `main` and the live `release/0.9` before that branch releases 0.9.0, and a branch cut from a tag later carries it from its tag ([#2503](https://github.com/nledford/Ladderback/issues/2503)).

## Cost

- **A mistake can't be fixed in place.** A wrong file in a published release stays; the fix is the next patch release, as for a wrong tag today.
- **The tag is public before its release.** Between the tag and the publish, the tag exists and, with [decision 247](247-the-release-workflow-acts-as-a-github-app.md), is mirrored to Tangled. A draft abandoned for good leaves its tag; the next patch releases instead.
- **The image tags stay mutable.** Registries can't lock a tag, so the workflow keeps the rule itself: it sets a version's tag once and never moves it, and only `latest` moves, to the newest release. Nothing in the release records the image's digest, since a published release takes no file.

## Considered and rejected

- **Keeping published releases mutable, with a check before each upload** that an existing file is identical. It closes `--clobber`, but nothing stops a person or a token from editing the release.
- **Pushing the images before publishing.** The image jobs read the archives from the release with a read-only token, which can't see a draft, and a fault in the tag's `Containerfile`, which no rerun mends, would then hold the release back.
- **Resuming by `github.run_attempt`.** Item 5 reads the same facts from GitHub, however the run was started.
