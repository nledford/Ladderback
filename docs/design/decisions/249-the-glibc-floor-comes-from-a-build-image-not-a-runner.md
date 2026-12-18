# Decision 249: What keeps the Linux release builds at glibc 2.35?

**The build's own system, not the runner's. Each Linux leg of `release-builds.yml` builds in a job container, `ubuntu:22.04` pinned by digest, on a current runner; packaging and the smoke test run in a job of their own on the runner, which has Docker. The glibc floor is a line of the workflow, changed only on purpose, with every place that states it, and never a side effect of the runner images GitHub offers. The smoke test's check of the floor stays as it is** (recorded 2026-12-18, proposed for the maintainer's choice; question 5 of [#2497](https://github.com/nledford/Ladderback/issues/2497), built in [#2501](https://github.com/nledford/Ladderback/issues/2501)).

It changes how the floor of [decision 54](54-early-release-builds.md) is kept, not the floor. development.md §13.8 ("Runner images") and the header of `release-builds.yml` change with it. Until #2501 lands, they describe what runs.

## Why

- **The floor depends on a runner image.** The Linux release builds run on `ubuntu-22.04` and `ubuntu-22.04-arm` only because their glibc is 2.35. GitHub retires an image on its own schedule. [INFERENCE] With 26.04 out, 22.04's retirement is likely in 2027; GitHub announces the date in its runner-images repository.
- **A retirement would land as a release blocker.** When the image goes, every release build fails at once, on GitHub's date. The choice then is a rushed move, or a higher floor that drops Debian 12 and Ubuntu 22.04, which §12 supports.
- **A job container keeps the build as it is.** The steps that install the toolchain, Node, just, trunk, cargo-auditable and dist are actions, which run inside a job's container as they run on a runner. A `docker run` around `just release-build` alone would have to install all of them again inside, by hand.

## Decided

1. **The build job.** The two Linux legs run on `ubuntu-26.04` and `ubuntu-26.04-arm`, with `container: ubuntu:22.04@sha256:…`. A first step installs the system packages the build needs from 22.04's archive (git, curl, a C toolchain); the other steps stay as they are, rustup and the aarch64 wasm-bindgen build included, and all of it links against 22.04's glibc. The job uploads the archive.
2. **The package and smoke job** downloads the archive and runs `just package` and `just smoke-release --container` on the runner, where Docker is, as today. Splitting them also keeps files the container wrote as root out of the host's checkout.
3. **The same result.** Before the switch, an archive built both ways is compared: the same dynamic libraries, and no glibc symbol newer than 2.35. The smoke test's floor check guards every build after.
4. **Keeping the digest current.** Dependabot's `docker` ecosystem reads container files, not a workflow's `container:` [INFERENCE]. The implementation either keeps a `FROM` line Dependabot bumps, with a rule of [decision 248](248-the-workflows-own-conventions-are-a-required-check.md) that holds the workflow's digest equal to it, or bumps the digest by hand with the other pins; it says which. Either way `ubuntu` gets an `ignore` for major versions, as `debian` has, so no bump raises the floor.
5. **Raising the floor** changes, in one pull request: the image's tag, `scripts/smoke-release.ts`'s limit, operations.md §12 and §12.1, development.md §13.8, and the systems the release notes say it drops. Decision 54 stays as history.

## Cost

- **The system packages float within 22.04.** They come from the archive, whose versions change only by its updates; the binary links nothing of theirs beyond glibc and `libgcc_s`, and the smoke test checks that. Ubuntu 22.04's standard support ends in 2027, after which the archive gets fewer fixes; the build's inputs that reach the binary are its toolchain and crates.
- **A slower build** by the image's pull and the packages' install, and one more job per leg. [INFERENCE] a few minutes; not measured.
- **Only CI's build is held to the floor.** A local `just release-build` on a newer system links that system's glibc, as today.

## Considered and rejected

- **A static musl binary.** The daemon and the tray link only glibc and `libgcc_s` ([decision 242](242-the-tray-is-a-second-binary-on-a-local-socket.md)), so musl could drop the floor altogether. But a static musl binary never reads `/etc/nsswitch.conf`, so names that glibc resolves through NSS stop resolving, such as a NAS's `nas.local` name through `nss-mdns`, on the home networks Ladderback is built for ([decision 182](182-the-default-deployment-is-a-home-network.md)). musl's allocator is also slower under many threads, which rustic's packing uses. [INFERENCE: not measured here.]
- **`cargo-zigbuild` with a glibc version in the target** (`x86_64-unknown-linux-gnu.2.35`). It needs no image and can go lower, but it puts Zig, a new dependency (§13.9), between the release and its C dependencies, which the native toolchain in a job container doesn't.
- **Waiting for GitHub's notice.** That makes the move a release blocker on GitHub's date.
