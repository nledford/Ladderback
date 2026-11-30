#!/bin/sh
# Cargo's target runner while scripts/with-test-home.sh runs a command: Cargo
# and nextest start every test binary through it, the cucumber runners and
# the doc tests too. It points the platform's folders into the scratch home
# that script made, drops the overrides that name Ladderback's own folders
# before the platform's, then runs the test binary as given.
#
# The toolchain managers keep their own folders where the caller has them:
# rustup's and Cargo's homes, and mise's data, state, cache and config
# folders, each set to the caller's value or, when unset, the default the
# tool would find under the caller's home. A test that runs `cargo`, `rustc`,
# `node` or `python` runs it through these managers' shims, which find their
# folders from `HOME`: with the scratch one, rustup would install a whole
# toolchain there and mise (2026.11.16 on) writes its command wrappers, state
# and caches there, which with-test-home.sh rightly reports. Only these
# tools' own variables are set, so a daemon still sees the scratch home; and
# where no mise runs (CI) its variables are read by nothing.
#
# Usage (by Cargo): scripts/test-home-runner.sh <test binary> [args…]
home=${LADDERBACK_TEST_HOME:?scripts/test-home-runner.sh runs under scripts/with-test-home.sh}
real=${HOME:?scripts/test-home-runner.sh needs a HOME to keep the toolchain folders in}
export RUSTUP_HOME="${RUSTUP_HOME:-$real/.rustup}"
export CARGO_HOME="${CARGO_HOME:-$real/.cargo}"
export MISE_DATA_DIR="${MISE_DATA_DIR:-${XDG_DATA_HOME:-$real/.local/share}/mise}"
export MISE_STATE_DIR="${MISE_STATE_DIR:-${XDG_STATE_HOME:-$real/.local/state}/mise}"
export MISE_CONFIG_DIR="${MISE_CONFIG_DIR:-${XDG_CONFIG_HOME:-$real/.config}/mise}"
# mise's cache follows the platform's cache folder: `~/Library/Caches` on macOS.
if [ -z "${MISE_CACHE_DIR:-}" ]; then
  cache=${XDG_CACHE_HOME:-}
  if [ -z "$cache" ]; then
    case $(uname -s) in
      Darwin) cache=$real/Library/Caches ;;
      *) cache=$real/.cache ;;
    esac
  fi
  export MISE_CACHE_DIR="$cache/mise"
fi
export HOME="$home"
export XDG_DATA_HOME="$home/.local/share"
export XDG_CONFIG_HOME="$home/.config"
export XDG_CACHE_HOME="$home/.cache"
export XDG_STATE_HOME="$home/.local/state"
# A caller that has these set would hide a daemon that ignores them.
unset LADDERBACK_CONFIG_DIR LADDERBACK_DATA_DIR LADDERBACK_CACHE_DIR
# Beside the home, never in it: the wrapper's proof that a test ran here.
: >"${home%/*}/ran"
exec "$@"
