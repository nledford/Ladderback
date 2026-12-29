#!/usr/bin/env python3
"""Carry existing pairings over to per-hub consent to hub commands (#2220).

A build from #2220 reads `consent` from `hub-pin` and no longer falls back to
`allow-hub-commands` at run time. This one-time migration grants consent to
the hub key each existing pin names when `allow-hub-commands` is on (the
default), and removes a stale consent line when it is off. It writes the pin
atomically and is safe to run again.

Stop Ladderback on this machine first: the script changes nothing while it
runs, or while a `ladderback` command connects to the hub, since either could
write the pin back as it was.

Usage: python3 scripts/migrate-hub-consent.py [--data-dir PATH]
                                               [--config-dir PATH]
                                               [--dry-run]
"""

from __future__ import annotations

import argparse
import fcntl
import hashlib
import os
import sys
import tempfile
from pathlib import Path
try:
    import tomllib
except ModuleNotFoundError:
    print(
        "scripts/migrate-hub-consent.py needs Python 3.11 or newer (tomllib)",
        file=sys.stderr,
    )
    raise SystemExit(2)


# The most bytes of a pin Ladderback reads (`MAX_PIN_BYTES`,
# crates/domain/src/fleet/pin.rs): one past it can't be read at all.
MAX_PIN_BYTES = 64 * 1024


# The lock a running Ladderback holds on its data folder (`LOCK_FILE`,
# crates/adapters/platform/src/data_dir_lock.rs), and the one every write of
# the pin holds (`COUNTER_LOCK_FILE`, crates/domain/src/fleet/key_files.rs).
# Both are exclusive `flock`s, as `fcntl.flock` takes.
DATA_DIR_LOCK = "ladderback.lock"
COUNTER_LOCK = "connection-counter.lock"


class Busy(Exception):
    """Another process holds a lock the pin may only be written under."""


def default_dir(var: str, platform_relative: str, unix_relative: str) -> Path:
    from_env = os.environ.get(var, "")
    if from_env:
        return Path(from_env)
    home = Path.home()
    if sys.platform == "darwin":
        return home / platform_relative
    xdg_var = {
        "LADDERBACK_DATA_DIR": "XDG_DATA_HOME",
        "LADDERBACK_CONFIG_DIR": "XDG_CONFIG_HOME",
    }[var]
    xdg = os.environ.get(xdg_var, "")
    if xdg and Path(xdg).is_absolute():
        return Path(xdg) / "ladderback"
    return home / unix_relative / "ladderback"


def config_allows_commands(config_dir: Path) -> bool:
    path = config_dir / "config.toml"
    if not path.exists():
        print(f"{path}: not there, so allow-hub-commands is on, its default")
        return True
    with path.open("rb") as file:
        document = tomllib.load(file)
    agent = document.get("agent", {})
    if not isinstance(agent, dict):
        raise ValueError("the [agent] table in config.toml isn't a table")
    allowed = agent.get("allow-hub-commands", True)
    if not isinstance(allowed, bool):
        raise ValueError("[agent] allow-hub-commands in config.toml isn't true or false")
    return allowed


def hub_fingerprint(value: str) -> str:
    if len(value) != 64 or any(character not in "0123456789abcdef" for character in value):
        raise ValueError("hub-key in hub-pin isn't 64 lower-case hex digits")
    return hashlib.sha256(bytes.fromhex(value)).hexdigest()


def migrate_pin(text: str, allowed: bool) -> tuple[str, str]:
    # Ladderback ends a line at "\n" alone, and keeps a line it doesn't know
    # as it is: another break `splitlines` knows would cut that line in two.
    lines = text.split("\n")
    if not lines[-1]:
        lines.pop()
    hub_key = None
    consent_lines = []
    for index, line in enumerate(lines):
        if "=" not in line:
            continue
        name, value = (part.strip() for part in line.split("=", 1))
        if name == "hub-key":
            if hub_key is not None:
                raise ValueError("hub-pin has more than one hub-key line")
            hub_key = value
        elif name == "consent":
            consent_lines.append(index)
    if hub_key is None:
        raise ValueError("hub-pin has no hub-key line")
    fingerprint = hub_fingerprint(hub_key)
    desired = f"consent = {fingerprint}" if allowed else None

    if allowed and len(consent_lines) > 1:
        raise ValueError("hub-pin has more than one consent line")
    if desired is None:
        if not consent_lines:
            return text, "no consent to remove"
        kept = [line for index, line in enumerate(lines) if index not in consent_lines]
        return "".join(f"{line}\n" for line in kept), "remove stale consent"
    if not consent_lines:
        kept = [*lines, desired]
        return "".join(f"{line}\n" for line in kept), (
            f"grant consent to hub {fingerprint}"
        )
    index = consent_lines[0]
    if lines[index].strip() == desired:
        return text, f"already consented to hub {fingerprint}"
    lines[index] = desired
    return "".join(f"{line}\n" for line in lines), (
        f"grant consent to hub {fingerprint}"
    )


def canonical_size(text: str) -> int:
    """The bytes Ladderback's HubPin::to_text writes for `text`: every
    non-blank line as `name = value\n`, in UTF-8."""
    size = 0
    for line in text.split("\n"):
        line = line.removesuffix("\r")
        if not line.strip():
            continue
        if "=" in line:
            name, value = (part.strip() for part in line.split("=", 1))
            size += len(f"{name} = {value}\n".encode("utf-8"))
        else:
            size += len(line.encode("utf-8")) + 1
    return size


def check_fits(text: str) -> None:
    size = canonical_size(text)
    if size > MAX_PIN_BYTES:
        raise ValueError(
            f"hub-pin would take {size} bytes, more than the {MAX_PIN_BYTES} "
            "Ladderback reads, so nothing was changed"
        )


def lock(path: Path, busy: str) -> int:
    """Holds the lock on `path` until this process ends, making the file as
    Ladderback does; `busy` says what holds it when another process does."""
    fd = os.open(path, os.O_RDWR | os.O_CREAT, 0o600)
    try:
        fcntl.flock(fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
    except BlockingIOError:
        holder = os.read(fd, 32).decode("ascii", "replace").strip()
        os.close(fd)
        named = f" (process {holder})" if holder.isdigit() else ""
        raise Busy(busy.format(named=named)) from None
    return fd


def hold_the_pin(data_dir: Path) -> None:
    """Keeps Ladderback from starting, and any command of it from writing the
    pin, until this process ends."""
    fd = lock(
        data_dir / DATA_DIR_LOCK,
        "Ladderback is running{named}, so nothing was changed. Stop it, then "
        "run this again: `systemctl --user stop ladderback` on Linux, "
        "`launchctl bootout gui/$(id -u)/io.github.nledford.ladderback` on "
        "macOS, or Ctrl-C in its terminal",
    )
    # The file names its holder, for a Ladderback that is refused meanwhile.
    os.ftruncate(fd, 0)
    os.write(fd, f"{os.getpid()}\n".encode("ascii"))
    lock(
        data_dir / COUNTER_LOCK,
        "a ladderback command is connecting to the hub, so nothing was "
        "changed. Run this again once it ends",
    )


def write_atomic(path: Path, text: str) -> None:
    fd, temporary = tempfile.mkstemp(prefix=f"{path.name}.", dir=path.parent)
    try:
        os.fchmod(fd, 0o600)
        with os.fdopen(fd, "w", encoding="utf-8", newline="\n") as file:
            file.write(text)
            file.flush()
            os.fsync(file.fileno())
        os.replace(temporary, path)
        directory = os.open(path.parent, os.O_RDONLY)
        try:
            os.fsync(directory)
        finally:
            os.close(directory)
    except BaseException:
        try:
            os.unlink(temporary)
        except FileNotFoundError:
            pass
        raise


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--data-dir",
        type=Path,
        default=default_dir(
            "LADDERBACK_DATA_DIR",
            "Library/Application Support/ladderback",
            ".local/share",
        ),
        help="where hub-pin lives (LADDERBACK_DATA_DIR, or this platform's data folder)",
    )
    parser.add_argument(
        "--config-dir",
        type=Path,
        default=default_dir(
            "LADDERBACK_CONFIG_DIR",
            "Library/Application Support/ladderback",
            ".config",
        ),
        help="where config.toml lives (LADDERBACK_CONFIG_DIR, or this platform's config folder)",
    )
    parser.add_argument(
        "--dry-run", action="store_true", help="say what would change without writing"
    )
    args = parser.parse_args(argv)

    pin = args.data_dir / "hub-pin"
    if not pin.exists():
        print(
            f"{pin}: no hub-pin there, so nothing was changed: this machine isn't "
            "paired, or its data folder is another one. Name that with "
            "--data-dir, and the folder of its config.toml with --config-dir",
            file=sys.stderr,
        )
        return 0
    try:
        if not args.dry_run:
            hold_the_pin(args.data_dir)
        allowed = config_allows_commands(args.config_dir)
        original = pin.read_bytes().decode("utf-8")
        updated, action = migrate_pin(original, allowed)
        check_fits(updated)
        if updated != original and not args.dry_run:
            write_atomic(pin, updated)
    except (Busy, OSError, ValueError, tomllib.TOMLDecodeError) as error:
        print(f"{pin}: {error}", file=sys.stderr)
        return 1
    if updated != original and args.dry_run:
        print(f"{pin}: would {action}")
    else:
        print(f"{pin}: {action}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
