# Decision 205: A backup mirror on Tangled

**On a push to `main` or a `v*` tag that starts the `Mirror` workflow, it pushes `main` and the release tags to a copy at `tangled.org/nateledford.com/ladderback`, fast-forward only, never forcing and never deleting. GitHub stays the primary repository: issues, pull requests, CI and releases live there, and the mirror only receives** (recorded 2026-12-03; decided by the maintainer).

## Why

- **A second copy of the code and its history.** An outage or a lost GitHub account would otherwise leave the repository in one place. The maintainer opened the copy on Tangled by hand, and a copy pushed by hand falls behind: twelve commits within hours of the first push.
- **Pushed from CI, not from a session.** A push on every merge keeps the copy as current as `main`, whoever merges and whether or not an agent session runs.
- **Release tags wait today.** release-plz pushes tags with `GITHUB_TOKEN`, whose push events start no workflow. A tag reaches Tangled on the next push to `main` or a manual mirror run, not when it is created (#2492). Decision 247 chooses an app token for releases; #2499 implements it, so tag pushes can start the mirror. The mirror runs independently of the release and its failure does not block publication.
- **Plain git, no third-party Action.** The job checks out the repository and runs `git push` over SSH. AGENTS.md asks the maintainer before adding an Action, and nothing here needs one.
- **Never forced, never deleted.** A `main` that moved on Tangled without coming from here, or a tag that points elsewhere there, fails the job and keeps what Tangled holds, so the mirror can't lose history to a push. One run pushes at a time, never canceled, so a later run always pushes a `main` that includes the earlier one.
- **tangled.org's host key is pinned** in the workflow, never learned on first use, and matches the key the maintainer's own pushes accepted. A rotated host key fails the job until the line is updated.

## The key

Tangled has no per-repository deploy keys: a push needs an SSH key on an account with push access. The maintainer chose a key on their own account over a separate bot account added only to this repository. The cost: the `TANGLED_MIRROR_KEY` secret can push to every Tangled repository that account owns, not this one alone. It is an ed25519 key made for this job alone, so revoking it on Tangled ends the mirror and nothing else.

The secret reaches only the `Mirror to Tangled` job, which runs on a push to `main` or a tag, by someone with write access. No pull request's code runs beside it, and the workflow has no `pull_request` trigger.

## The maintainer's one-time step

Add the public half of the key (`ladderback-ci-mirror@github-actions`) to the Tangled account's SSH keys. Until then the job fails at the push, and nothing else depends on it.

Left out: mirroring branches other than `main`, and moving issues or pull requests to Tangled.
