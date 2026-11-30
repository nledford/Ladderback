#!/usr/bin/env bash
# The setup script of CodeRabbit Verify's environment (#1825). Verify runs it
# once, when the environment is prepared, from the repository's checkout, and
# keeps the result as a snapshot. It installs what `just try --demo` needs on
# a Linux sandbox and builds once, so each run's startup script
# (.coderabbit/verify/startup.sh) only rebuilds what the pull request changed:
# the Rust toolchain of rust-toolchain.toml with its wasm32 target, just and
# trunk, Node.js at the major release ui-tests/.nvmrc pins, then the web UI,
# the binary and the demo history. Nothing here holds or reads a secret.
set -euo pipefail

cd "$(git rev-parse --show-toplevel)"

# rustup, then the toolchain rust-toolchain.toml names, with its components
# and the wasm32 target: `rustup toolchain install` with no name reads that
# file.
if ! command -v rustup >/dev/null 2>&1 && [ ! -x "$HOME/.cargo/bin/rustup" ]; then
    curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal --default-toolchain none
fi
export PATH="$HOME/.cargo/bin:$PATH"
rustup toolchain install

# just and trunk as prebuilt binaries, through cargo-binstall, which `just
# setup` needs too.
if ! command -v cargo-binstall >/dev/null 2>&1; then
    curl -L --proto '=https' --tlsv1.2 -sSf https://raw.githubusercontent.com/cargo-bins/cargo-binstall/main/install-from-binstall-release.sh | bash
fi
cargo binstall --no-confirm just trunk

# Node.js: the latest release of the pinned major, from nodejs.org, checked
# against its published SHA-256, into ~/.local/node. The environment's own
# Node.js choices stop below the major the repository pins.
want="$(tr -d '[:space:]' < ui-tests/.nvmrc)"
have="$(node --version 2>/dev/null || true)"
if [ "${have%%.*}" != "v$want" ]; then
    case "$(uname -m)" in
        x86_64) arch=x64 ;;
        aarch64 | arm64) arch=arm64 ;;
        *) echo "setup: no Node.js build for $(uname -m)" >&2; exit 1 ;;
    esac
    base="https://nodejs.org/dist/latest-v$want.x"
    sums="$(curl -fsSL "$base/SHASUMS256.txt")"
    line="$(grep -E " node-v$want\.[0-9]+\.[0-9]+-linux-$arch\.tar\.xz\$" <<< "$sums")"
    file="${line##* }"
    tmp="$(mktemp -d)"
    curl -fsSL "$base/$file" -o "$tmp/$file"
    (cd "$tmp" && sha256sum --check --status <<< "$line")
    rm -rf "$HOME/.local/node"
    mkdir -p "$HOME/.local/node"
    tar -xJf "$tmp/$file" -C "$HOME/.local/node" --strip-components=1
    rm -rf "$tmp"
fi
export PATH="$HOME/.local/node/bin:$PATH"
node --version

# The first build: the web UI, the binary and the demo history, which `just
# try --demo` makes once and keeps. Its arguments replace `serve`, so the
# daemon only prints its version and exits.
just try --demo --version
