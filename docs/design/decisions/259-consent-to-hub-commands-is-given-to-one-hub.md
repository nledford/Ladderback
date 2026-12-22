# Decision 259: A machine's consent to hub commands is given to one hub

**A machine's consent to its hub's commands lives in its `hub-pin` as a `consent` line naming the SHA-256 fingerprint of the pinned hub key. Every guard reads that pin, not `allow-hub-commands`: no line, an unreadable pin, or a line naming another key is no consent. Pairing asks once whether the hub may run and cancel backups and read their run logs; `allow-hub-commands` is only the default answer offered. `ladderback pair --hub-commands` answers without asking, the machine's pairing page asks with the shared Checkbox, and recovery to another hub key drops the old consent. A machine that lists `consent` in its signed `Hello` `reads` list is shown by the hub as asking first; older machines keep showing the configuration's on/off answer. `scripts/migrate-hub-consent.py` carries existing pairings over** (recorded 2026-12-22, §7.1, §10.3, I9; #2220, part of #2046).

## Why

`allow-hub-commands` was one machine-wide setting, so a machine that left one hub for another carried its consent with it, and a hub recovered under a new key inherited it (#2045 G4). Consent belongs to the hub key the machine pinned, not to the machine or to the configuration file. Binding it to the key's fingerprint also makes every guard fail closed when the pin changes underneath it: a recovery or rotation that follows another hub key drops the old consent, and a stale line never authorizes the new key. The configuration stays useful as the answer the pairing question offers, with the old default of on.

## Decided

- **The pin line.** `consent = <64 lowercase hex>` is the SHA-256 fingerprint of the pinned hub key. It is optional and outside `KNOWN`, so a build before this keeps it when rewriting the pin. A malformed or repeated line refuses the pin like any other known line. A line naming another key is kept but authorizes nothing. `HubPin` grants and withdraws it bound to `hub_key`, and `follow` clears it when the pinned key changes.
- **The guards.** `AnswerHubCommands` reads the pin through `Identity` for `accepts`, every command and every read; it no longer reads configuration. The pin is read again for each decision, so a later Settings change (#2222) takes effect for commands and reads at once and for `accepts` at the next connection.
- **Pairing asks once.** `ladderback pair` asks whether the hub may run and cancel backups on this machine and read their run logs, with `allow-hub-commands` as the default offered (on when the configuration is missing). `--hub-commands` grants and `--hub-commands=false` refuses without prompting; `--yes` accepts the configured default. The pairing page asks with the shared Checkbox, offering `allow-hub-commands` as its default; pairing again with a token from the same hub updates the consent. An unreadable configuration offers no consent.
- **The hub shows "asks first".** `ShapesRead::OWN_SESSION` also lists `Shape::Consent`, whose wire name is `consent`. The hub records that capability with the machine's pairing summary from its signed `Hello`; the hub's approval review, the Machines tab and `pairing-token --approve` then say the machine asks first instead of showing the old configuration-based on/off line. Older machines that list no `consent` keep that line, and a machine that sends no summary is still unknown.
- **Existing pairings.** `scripts/migrate-hub-consent.py` reads each machine's `hub-pin` and `config.toml`, adds `consent` bound to the pin's `hub-key` when `allow-hub-commands` is on, and removes it when off. It writes the pin atomically and is idempotent. No automatic shim runs on start: before 1.0, upgrading is an explicit step. A pin with no consent takes no commands until the script runs or the machine pairs again.
- **Restore consent later.** M12's restore consent uses the same mechanism: a consent bound to the pinned hub key's fingerprint, read by its guard, cleared when the hub key changes.

## Consequences and known limits

- **Existing machines lose commands until migrated or paired again.** That is the intended fail-closed behavior; the guide gives the script's command.
- **The pairing page's answer stays until changed in Settings.** It asks at each pairing and writes the person's answer to the pin; Settings changes the answer behind a step-up in #2222.
- **A recovery changes the answer to no.** Following a recovery or rotation to another hub key drops consent; the person must pair again or, from #2222, change it in Settings.
- **`allow-hub-commands` is no longer an off switch at run time.** A configuration read failure while the daemon runs does not revoke an existing consent; the pin is the authority.

## Amends

- **Decision 176, its 187 and 204 amendments:** commands and reads are governed by the pin's consent for the pinned hub key, not `allow-hub-commands`.
- **Decision 191 and I9:** the off switch is the pin's consent; `allow-hub-commands` is only the default answer pairing offers.
