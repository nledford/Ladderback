#!/usr/bin/env bash
# Installs shellcheck, which `just lint` runs on the scripts in scripts/ and
# actionlint runs on the shell in workflows when it finds it on the PATH. This
# takes the official release archive, checks it against the SHA-256 pinned
# here, and puts `shellcheck` in the given folder (default ~/.cargo/bin). If
# the PATH already holds this version, nothing is installed. (No comment line
# here may start with the tool's name: shellcheck reads that as a directive.)
#
# To move to another release, change `version` and the four hashes. The
# release publishes no checksums, so take each hash from its downloaded
# archive (`shasum -a 256`), and check that the archive's `shellcheck`
# reports the new version.
set -euo pipefail

version=0.12.0
dest=${1:-"$HOME/.cargo/bin"}

have=$(shellcheck --version 2>/dev/null | sed -n 's/^version: //p' || true)
if [[ $have == "$version" ]]; then
  echo "shellcheck $version is already installed"
  exit 0
fi

case "$(uname -s)-$(uname -m)" in
  Linux-x86_64) target=linux.x86_64 sha=28827970d4166f58329182a0593f506ea54b40e34f18414ff43392baff9dc754 ;;
  Linux-aarch64) target=linux.aarch64 sha=ce1d8583a588c1065afc6808ee2d80746d463228323281e625300b3c5df35491 ;;
  Darwin-x86_64) target=darwin.x86_64 sha=31b90f7479ff233e612e5a30b8120bd16194bc7453e9dfdbec40328ad791850a ;;
  Darwin-arm64) target=darwin.aarch64 sha=4ea9ce683eb2a3350fb87940161b0c2c15e5d98dff3f410860401c9c9664c11a ;;
  *)
    echo "error: no pinned shellcheck $version build for $(uname -s) $(uname -m)" >&2
    exit 1
    ;;
esac

archive="shellcheck-v$version.$target.tar.xz"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

curl --fail --silent --show-error --location --retry 3 \
  --output "$work/$archive" \
  "https://github.com/koalaman/shellcheck/releases/download/v$version/$archive"

if command -v sha256sum >/dev/null; then
  actual=$(sha256sum "$work/$archive" | cut -d' ' -f1)
else
  actual=$(shasum -a 256 "$work/$archive" | cut -d' ' -f1)
fi
if [[ $actual != "$sha" ]]; then
  echo "error: $archive has SHA-256 $actual, expected $sha" >&2
  exit 1
fi

tar -xJf "$work/$archive" -C "$work" "shellcheck-v$version/shellcheck"
mkdir -p "$dest"
install -m 0755 "$work/shellcheck-v$version/shellcheck" "$dest/shellcheck"
echo "installed shellcheck $version in $dest"
