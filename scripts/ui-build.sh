#!/usr/bin/env bash
# What CI's UI shards run, built once per run (#994, development.md §13.8):
# ci.yml's `ui-build` job builds the web UI with the gallery (`just web-test`)
# and the debug binary, and packs them here; every shard of every engine
# unpacks them instead of building its own.
#
#   scripts/ui-build.sh pack <archive> <binary>
#   scripts/ui-build.sh unpack <archive> <folder>
#
# A shard must never run a build of another commit: the version scenarios
# compare the binary's commit with the checkout's. So `pack` refuses a binary
# whose `--version` doesn't end in the checkout's commit (`ladderback
# 0.7.0+3f937cf`: a build of another commit or of a changed tree doesn't) and
# records the commit in the archive, and `unpack` refuses an archive of
# another commit, then checks the binary's `--version` again. It puts the web
# UI where the debug binary reads it, the checkout's crates/web/dist (the
# binary has that path built in, and every job checks out to the same
# folder), and the binary into <folder>, and prints the binary's path.
set -euo pipefail

die() {
    echo "ui-build: $*" >&2
    exit 1
}

usage="usage: scripts/ui-build.sh pack <archive> <binary> | unpack <archive> <folder>"
[ $# -eq 3 ] || die "$usage"

root=$(git rev-parse --show-toplevel)
head=$(git -C "$root" rev-parse HEAD)
dist="$root/crates/web/dist"

# The binary's `--version` ends in the checkout's commit, cut as the binary
# cuts it (`SHORT_COMMIT` in crates/api/src/status.rs), or, for a clean build
# at its release tag, names no commit (`ladderback 0.7.0`, BuildDto::display);
# that one passes only when the tag `v<version>` points at the checkout.
check_binary() {
    local version
    version=$("$1" --version) || die "$1 --version failed"
    case "$version" in
        *"+${head:0:7}") ;;
        *+*) die "$1 says '$version', not a build of $head with no change to the tree" ;;
        *)
            # A here-string, not a pipe: under pipefail, git's SIGPIPE when
            # `grep -q` stops early would read as no tag (SC2337).
            grep -qxF "v${version##* }" <<<"$(git -C "$root" tag --points-at HEAD)" ||
                die "$1 says '$version', not a build of $head with no change to the tree"
            ;;
    esac
}

case "$1" in
    pack)
        archive=$2
        binary=$3
        [ -f "$dist/index.html" ] || die "crates/web/dist holds no web UI; run \`just web-test\` first"
        check_binary "$binary"
        stage=$(mktemp -d)
        trap 'rm -rf "$stage"' EXIT
        printf '%s\n' "$head" > "$stage/commit"
        cp "$binary" "$stage/ladderback"
        cp -R "$dist" "$stage/dist"
        tar -C "$stage" -cf "$archive" commit ladderback dist
        echo "ui-build: packed the build of $head into $archive"
        ;;
    unpack)
        archive=$2
        folder=$3
        mkdir -p "$folder"
        tar -C "$folder" -xf "$archive"
        built=$(cat "$folder/commit")
        [ "$built" = "$head" ] || die "$archive is a build of $built, and the checkout is $head"
        check_binary "$folder/ladderback"
        rm -rf "$dist"
        mv "$folder/dist" "$dist"
        echo "$folder/ladderback"
        ;;
    *) die "$usage" ;;
esac
