### Ladderback's own command-line messages. The program prints each after its
### name and a colon (`ladderback: listening on …`). `clap`'s usage errors,
### and its own words in the help (headings, the usage line, its `--help` and
### `--version` options and `help` command), are not here and stay in English;
### the descriptions the help gives of the program, its commands and their
### options are (`cli-help-*`).

# The daemon is up. Scripts and the UI tests read the address after "listening on".
# $url (text): where the web UI answers, such as http://127.0.0.1:9898.
cli-listening = listening on { $url }

# The daemon is up but the operating system would not say where.
# $detail (text): the operating system's message. It is shown as it came.
cli-listening-unknown = listening (address unknown: { $detail })

# The daemon could not take its address.
# $address (text): the address it was asked to listen on, such as 127.0.0.1:9898.
# $detail (text): the operating system's message. It is shown as it came.
cli-cannot-listen = cannot listen on { $address }: { $detail }

# The daemon could not start its async runtime.
# $detail (text): the operating system's message. It is shown as it came.
cli-cannot-start-runtime = cannot start the async runtime: { $detail }

# The web server stopped with an error.
# $detail (text): the server's own message. It is shown as it came.
cli-server-error = server error: { $detail }

# Sign-in is off and the daemon listens on an address beyond loopback, so anyone who can reach that address can use it. Printed by the daemon itself, never as a log record, so no log setting hides it.
# $address (text): the address it listens on, such as 0.0.0.0:9898.
# `ladderback set-password` is typed as it is: keep it a string literal.
cli-warn-network-sign-in-off = warning: sign-in is off and { -brand-name } answers on the network at { $address }, so anyone who can reach that address can run and change backups. To turn sign-in on, run { "ladderback set-password" } and start { -brand-name } again.

# Sign-in is off and the daemon listens on loopback only, but a host name beyond loopback is allowed, so a reverse proxy can bring anyone who reaches that name to it. One line for each such name. Printed by the daemon itself, never as a log record, so no log setting hides it.
# $host (text): the allowed host name, such as backup.example. It is shown as it was given.
# `ladderback set-password` is typed as it is: keep it a string literal.
cli-warn-sign-in-off-behind-proxy = warning: sign-in is off and { $host } is an allowed host name, so anyone who can reach { $host } through the proxy can run and change backups. To turn sign-in on, run { "ladderback set-password" } and start { -brand-name } again.

# The daemon was asked to listen beyond loopback, with sign-in on or off, but no host name was configured, so no browser on the network could use the web UI.
# $address (text): the address it was asked to listen on, such as 0.0.0.0:9898.
# `--allowed-host`, `nas.example.com`, `allowed-hosts`, `[serve]` and `config.toml` are typed as they are: keep them string literals.
cli-refuse-no-allowed-host = refusing to listen on { $address }: beyond loopback, { -brand-name } needs the host name browsers reach it by. Give one with { "--allowed-host" }, such as { "--allowed-host nas.example.com" }, or in { "allowed-hosts" } in the { "[serve]" } table of { "config.toml" }.

# The admin password file is there but can't be read, or isn't a password hash, so the daemon does not start: it never runs with sign-in off by mistake.
# $path (text): the file. It is shown as it is.
# $detail (text): the platform's message. It is shown as it came.
cli-admin-password-unreadable = cannot read the admin password file { $path } ({ $detail }). Set the password again with { "ladderback set-password" }, or remove the file to turn sign-in off.

# `ladderback set-password` asks for the new admin password at a terminal; what is typed is not shown. Printed without the program's name, and the answer follows on the same line.
cli-set-password-prompt = New admin password:

# `ladderback set-password` asks for the new admin password a second time, to catch a typing mistake no one could see.
cli-set-password-prompt-again = Type the new admin password again:

# The two passwords typed at the terminal differ.
# `ladderback set-password` is typed as it is: keep it a string literal.
cli-set-password-mismatch = the two passwords differ, so the admin password was not changed. Run { "ladderback set-password" } again.

# The new admin password is too short.
# $min (count): the fewest characters an admin password has, such as 8.
cli-set-password-too-short = the admin password was not changed: it needs at least { $min } characters.

# The new admin password is longer than any admin password may be.
# $max (count): the most bytes an admin password has, such as 1024.
cli-set-password-too-long = the admin password was not changed: it may be at most { $max } bytes long.

# The password could not be read from the terminal or standard input: it was not UTF-8 text, was too long to be a password, or the terminal failed.
# $detail (text): the operating system's message. It is shown as it came.
cli-set-password-unreadable = cannot read the new admin password: { $detail }

# The admin password's hash could not be written to the data folder.
# $path (text): the file. It is shown as it is.
# $detail (text): the platform's message. It is shown as it came.
cli-set-password-unwritable = cannot keep the admin password in { $path }: { $detail }

# The admin password is set, and sign-in is on from now. A daemon already running with sign-in on uses the new password at once and signs everyone out; one running with sign-in off turns sign-in on only when it starts again.
cli-set-password-done = admin password set. Every session has ended: sign in again with the new password. A daemon running with sign-in off turns it on when it next starts.

# The admin password is set, but the sessions Ladderback keeps for after a restart could not be forgotten. They have ended all the same: none is let in again, and Ladderback forgets them when it next starts.
# $path (text): the database file. It is shown as it is.
# $detail (text): the database's message. It is shown as it came.
cli-set-password-sessions-left = the sessions kept in { $path } could not be forgotten: { $detail }. They have ended all the same, and Ladderback forgets them when it next starts.

# `--allowed-host` was given a name that no Host header could ever match, which would lock the web UI out.
# $name (text): the value as it was typed. It is shown as it is.
# `--allowed-host`, `nas.example.com`, `192.168.1.5` and `[fd00::1]` are typed as they are: keep them string literals.
cli-invalid-allowed-host = “{ $name }” is not a host name or an address without a port, so { "--allowed-host" } cannot take it. Give a name such as { "nas.example.com" }, or an address such as { "192.168.1.5" } or { "[fd00::1]" }.

# The `allowed-hosts` list in the `[serve]` table of config.toml holds a name that no Host header could ever match, which would lock the web UI out, so the daemon does not start.
# $name (text): the value as it was written. It is shown as it is.
# `allowed-hosts`, `[serve]`, `config.toml`, `nas.example.com`, `192.168.1.5` and `[fd00::1]` are typed as they are: keep them string literals.
cli-invalid-allowed-host-config = “{ $name }” in { "allowed-hosts" } in the { "[serve]" } table of { "config.toml" } is not a host name or an address without a port. Give a name such as { "nas.example.com" }, or an address such as { "192.168.1.5" } or { "[fd00::1]" }.

# `trusted-proxies` in `[serve.proxy-auth]` gives an address, more than one entry, or none, so the daemon does not start. A reverse proxy proves itself by the account its connection to the proxy socket comes from, never by its address.
# $file (text): the path of the configuration file.
# $where (text): the entry at fault and where in the file it is.
# `trusted-proxies` and `unix:<account>` are typed as they are: keep them string literals.
cli-config-trusted-proxy-invalid = the configuration { $file } is not valid at { $where }: a reverse proxy proves itself by its connection, not its address. Give { "trusted-proxies" } the one account it runs as, { "unix:<account>" }.

# `[serve.proxy-auth]` in config.toml turns reverse-proxy sign-in on, but no admin password is set, so the daemon does not start.
# `ladderback set-password`, `[serve.proxy-auth]` and `config.toml` are typed as they are: keep them string literals.
cli-proxy-auth-needs-password = reverse-proxy sign-in needs an admin password. Run { "ladderback set-password" } first, or remove { "[serve.proxy-auth]" } from { "config.toml" }.

# The `admin-user` of `[serve.proxy-auth]` in config.toml is not one exact account name, so the daemon does not start.
# `admin-user`, `[serve.proxy-auth]` and `config.toml` are typed as they are: keep them string literals.
cli-invalid-proxy-admin-user = give { "admin-user" } in { "[serve.proxy-auth]" } in { "config.toml" } an account name of 1 to 128 visible ASCII characters, with no spaces or commas.

# The `unix:` entry of `trusted-proxies` in config.toml names an account this machine does not have, so the daemon does not start.
# $account (text): the account's name as it was written. It is shown as it is.
# `trusted-proxies`, `[serve.proxy-auth]` and `config.toml` are typed as they are: keep them string literals.
cli-proxy-account-unknown = this machine has no account “{ $account }”, which { "trusted-proxies" } in { "[serve.proxy-auth]" } in { "config.toml" } names as the reverse proxy's. Give the account the reverse proxy runs as, by its name or its user ID.

# The proxy socket cannot be shared with the group `socket-group` names in config.toml, so the daemon does not start.
# $group (text): the group's name as it was written. It is shown as it is.
# `socket-group`, `[serve.proxy-auth]` and `config.toml` are typed as they are: keep them string literals.
cli-proxy-socket-group-refused = the proxy socket cannot be shared with the group “{ $group }” that { "socket-group" } in { "[serve.proxy-auth]" } in { "config.toml" } names: this machine has no such group, or the user { -brand-name } runs as is not in it. Add that user to the group, or name another.

# Another program is serving at the path of the proxy socket, so the daemon does not start.
# $path (text): the socket's path. It is shown as it is.
# `socket`, `[serve.proxy-auth]` and `config.toml` are typed as they are: keep them string literals.
cli-proxy-socket-in-use = the proxy socket { $path } is in use: another program serves at it. Stop that program, or give { "socket" } in { "[serve.proxy-auth]" } in { "config.toml" } another path.

# Something other than a socket is at the path of the proxy socket. It is left as it is, and the daemon does not start.
# $path (text): the socket's path. It is shown as it is.
# `socket`, `[serve.proxy-auth]` and `config.toml` are typed as they are: keep them string literals.
cli-proxy-socket-not-socket = { $path } is not a socket, so the proxy socket cannot be made there. It was left as it is. Move it away, or give { "socket" } in { "[serve.proxy-auth]" } in { "config.toml" } another path.

# The proxy socket or its folder could not be made, so the daemon does not start.
# $path (text): the socket's path. It is shown as it is.
# $detail (text): the operating system's message. It is shown as it came.
cli-proxy-socket-unusable = cannot make the proxy socket { $path }: { $detail }

# The folder the proxy socket is configured in, or a folder above it, belongs to another account, or another account may write to it, so that account could put its own socket at the path. The daemon does not start.
# $path (text): the socket's path. It is shown as it is.
# `socket`, `[serve.proxy-auth]`, `config.toml` and `/tmp` are typed as they are: keep them string literals.
cli-proxy-socket-folder-shared = the folder of the proxy socket { $path }, or a folder above it, belongs to another account, or another account may write to it, as anyone may to a folder such as { "/tmp" }. Give { "socket" } in { "[serve.proxy-auth]" } in { "config.toml" } a path in a folder that only the user { -brand-name } runs as owns and may write to, below folders that only that user or root may write to.

# Something else took the path of the proxy socket just after Ladderback made the socket there, so the daemon does not start.
# $path (text): the socket's path. It is shown as it is.
cli-proxy-socket-replaced = something else took the place of the proxy socket { $path } as it was being made. Start { -brand-name } again.

# Hub mode was turned off, by the `[serve]` table of config.toml or by `--hub=false`, but machines are paired with this hub. It stays the hub, so none of them loses its hub; the lines that follow name each machine (cli-warn-hub-mode-paired-machine). Printed by the daemon itself, before it serves.
# $count (count): how many machines are paired. "Settings" is the web UI's page of that name, and "Machines" its tab.
cli-warn-hub-mode-kept-on = { $count ->
    [one] warning: hub mode stays on: { $count } { -machine } is paired with this { -hub } and would lose its { -hub }. Remove it in the web UI's Settings, on the Machines tab, and hub mode turns off at the next start:
   *[other] warning: hub mode stays on: { $count } { -machine(form: "other") } are paired with this { -hub } and would lose their { -hub }. Remove them in the web UI's Settings, on the Machines tab, and hub mode turns off at the next start:
}

# Hub mode was turned off, but the machines paired with this hub couldn't be read. Its hub key shows it was a hub, so it stays one: no paired machine loses its hub to a failed read. Printed by the daemon itself, before it serves.
# $detail (text): the database's message. It is shown as it came.
cli-warn-hub-mode-unread-kept-on = warning: hub mode stays on: the { -machine(form: "other") } paired with this { -hub } couldn't be read ({ $detail }). Start { -brand-name } again, and hub mode turns off once they can be read and none is paired.

# Hub mode was turned off and the machines paired with this hub couldn't be read, but it holds no hub key, so it was never a hub and starts as a machine that isn't one. Printed by the daemon itself, before it serves.
# $detail (text): the database's message. It is shown as it came.
cli-warn-hub-mode-unread-off = warning: the { -machine(form: "other") } paired with this { -machine } couldn't be read ({ $detail }). It has never been a { -hub }, so hub mode is off.

# One machine paired with the hub that kept hub mode on, under cli-warn-hub-mode-kept-on.
# $hostname (text): the machine's hostname as the hub registered it. It is shown as it is.
cli-warn-hub-mode-paired-machine = { "  " }paired: { $hostname }

# The daemon could not say where its own program file is, so it cannot start
# workers.
# $detail (text): the operating system's message. It is shown as it came.
cli-cannot-find-own-path = cannot find this program's own path: { $detail }

# The platform gave the daemon no random bytes to name this start's live
# updates with, so it doesn't start (decision 179).
# $detail (text): the operating system's message. It is shown as it came.
cli-no-randomness = the operating system gave no random bytes: { $detail }

# The platform gives the daemon no configuration folder to read.
cli-no-config-dir = no configuration folder: set LADDERBACK_CONFIG_DIR, or run as a user with a home directory

# The platform gives the daemon no data folder for its operation log.
cli-no-data-dir = no data folder: set LADDERBACK_DATA_DIR, or run as a user with a home directory

# The daemon could not make its data folder, or open the operation log in it.
# $path (text): the folder or database file, as the user wrote it.
# $detail (text): the operating system's or the store's own message. It is shown as it came.
cli-cannot-open-store = cannot open the operation log at { $path }: { $detail }

# The operation log was written before the baseline schema replaced the earlier migrations (decision 165), and its migrations are not ones a release shipped: one was changed, skipped or never finished (decision 170). A log an earlier release left is copied into the new schema on start; this one can't be. The daemon did not start and left the file as it was.
# $path (text): the database file, as the user wrote it.
# $version (text): the last migration the file holds, a whole number such as 29.
cli-store-old-schema = the operation log at { $path } is from an earlier version of Ladderback (migration { $version }), but its migrations are not the ones a release shipped, so it can't be copied into this version's schema. It was left as it was.

# The operation log holds a migration this build doesn't ship: a newer release migrated it (§9). Before it did, the newer release kept a copy of the log as it was, which this build can open (#1474), so the message names it and the steps that put it back: the newer log and its journals out of the folder first, or SQLite would apply the newer journal to the copy. The daemon did not start, or the command did nothing, and the file was left as it was. The suffixes are typed as they are: keep them string literals.
# $path (text): the database file, as the user wrote it.
# $version (text): the newest migration the file holds that this build doesn't ship, a whole number such as 24.
# $copy (text): the copy the newer release kept before its update, beside the file.
cli-store-newer-schema = the operation log at { $path } was migrated by a newer version of { -brand-name } (migration { $version }), which this version can't read, so it was left as it was. To go back to this version with the history up to that update: stop { -brand-name } and its service; move { $path }, and the files beside it whose names end in { "-wal" } and { "-shm" }, out of the folder; rename { $copy }, the copy the newer version kept before its update, to { $path }; then start this version again. The history since the update stays only in the log you moved; to keep it instead, install the newer version again.

# As cli-store-newer-schema, when no copy from before the update that this build can open is beside the file: the newer release is one from before #1474, the copy was removed, or it holds a migration this build doesn't ship either.
# $path (text): the database file, as the user wrote it.
# $version (text): the newest migration the file holds that this build doesn't ship, a whole number such as 24.
cli-store-newer-schema-no-copy = the operation log at { $path } was migrated by a newer version of { -brand-name } (migration { $version }), which this version can't read, so it was left as it was. No copy of it from before that update that this version can read is beside it: install the newer version again, or put back a copy of the data folder you made before the update.

# Before it applies this version's migrations, Ladderback keeps a copy of the operation log as it was, so that the earlier release can start again from it (#1474). That copy couldn't be written, so no migration was applied: the daemon did not start, or the command did nothing, and the file was left as it was.
# $path (text): the database file, as the user wrote it.
# $copy (text): the copy that couldn't be written, beside the file.
# $detail (text): the database's or the operating system's own message. It is shown as it came.
cli-store-pre-update-copy-failed = the operation log at { $path } needs this version's migrations, but the copy of it { -brand-name } keeps first, { $copy }, couldn't be written: { $detail }. Nothing was migrated and the log was left as it was; the next start tries again.

# The cli-store-baseline-copy-* messages: the operation log an earlier release left could not be copied into the new schema on start (decision 170), each for the reason its name says. The daemon did not start and left the file as it was. A copy that failed on its files or the database (a full disk, a lock) is tried again at each start; one that failed on the log's own rows fails the same way at every start, so it asks for a report instead, at the project's issue tracker (the address is typed as it is: keep it a string literal). Every one takes:
# $path (text): the database file, as the user wrote it.
# $version (text): the last migration the file holds, a whole number such as 16.

# A file the copy works with beside the log couldn't be made, copied, synced, moved or removed.
# $detail (text): the operating system's own message. It is shown as it came.
cli-store-baseline-copy-files = the operation log at { $path } is from an earlier version of Ladderback (migration { $version }) and couldn't be copied into this version's schema: a file the copy works with, beside the log, couldn't be written or removed: { $detail }. It was left as it was, and the next start tries again.

# A database step of the copy failed, such as on a full disk or a lock.
# $detail (text): the database's own message. It is shown as it came.
cli-store-baseline-copy-database = the operation log at { $path } is from an earlier version of Ladderback (migration { $version }) and couldn't be copied into this version's schema: the database said: { $detail }. It was left as it was, and the next start tries again.

# One of the earlier version's migrations the log lacked, run on a copy of it, failed on its rows.
# $detail (text): the database's own message. It is shown as it came.
cli-store-baseline-copy-old-migration = the operation log at { $path } is from an earlier version of Ladderback (migration { $version }) and couldn't be copied into this version's schema: one of its earlier version's migrations failed on it: { $detail }. It was left as it was, and starting again fails the same way: keep it, and report this message at { "https://github.com/nledford/Ladderback/issues" }.

# The log's tables are not the ones the new schema copies.
# $old (text): the log's tables, by name, separated by commas.
# $baseline (text): the tables the new schema copies, by name, separated by commas.
cli-store-baseline-copy-tables = the operation log at { $path } is from an earlier version of Ladderback (migration { $version }) and couldn't be copied into this version's schema: its tables ({ $old }) are not the ones the copy takes ({ $baseline }). It was left as it was, and starting again fails the same way: keep it, and report this message at { "https://github.com/nledford/Ladderback/issues" }.

# A table's columns are not the ones an earlier release left.
# $table (text): the table's name, as it is in the database.
# $columns (text): the columns missing or extra, by name, separated by commas.
cli-store-baseline-copy-columns = the operation log at { $path } is from an earlier version of Ladderback (migration { $version }) and couldn't be copied into this version's schema: the columns { $columns } of its table { $table } are not the ones an earlier release left. It was left as it was, and starting again fails the same way: keep it, and report this message at { "https://github.com/nledford/Ladderback/issues" }.

# A row of the log breaks one of the new schema's rules.
# $table (text): the table's name, as it is in the database.
# $detail (text): the database's own message, naming the rule. It is shown as it came.
cli-store-baseline-copy-refused-row = the operation log at { $path } is from an earlier version of Ladderback (migration { $version }) and couldn't be copied into this version's schema: its table { $table } holds a row the new schema refuses: { $detail }. It was left as it was, and starting again fails the same way: keep it, and report this message at { "https://github.com/nledford/Ladderback/issues" }.

# The rows copied and dropped of a table don't add up to the rows it held.
# $table (text): the table's name, as it is in the database.
# $source (text): how many rows the log's table held, a whole number.
# $copied (text): how many were copied, a whole number.
# $dropped (text): how many were dropped as junk, a whole number.
cli-store-baseline-copy-counts = the operation log at { $path } is from an earlier version of Ladderback (migration { $version }) and couldn't be copied into this version's schema: its table { $table } doesn't add up after the copy (held: { $source }, copied: { $copied }, dropped: { $dropped }). It was left as it was, and starting again fails the same way: keep it, and report this message at { "https://github.com/nledford/Ladderback/issues" }.

# The copy breaks references between its tables (SQLite's foreign_key_check).
# $broken (text): how many references are broken, a whole number.
cli-store-baseline-copy-foreign-keys = the operation log at { $path } is from an earlier version of Ladderback (migration { $version }) and couldn't be copied into this version's schema: the copy breaks references between its tables (broken: { $broken }). It was left as it was, and starting again fails the same way: keep it, and report this message at { "https://github.com/nledford/Ladderback/issues" }.

# The copy fails SQLite's integrity check.
# $detail (text): the database's own report. It is shown as it came.
cli-store-baseline-copy-integrity = the operation log at { $path } is from an earlier version of Ladderback (migration { $version }) and couldn't be copied into this version's schema: the copy fails the database's integrity check: { $detail }. It was left as it was, and starting again fails the same way: keep it, and report this message at { "https://github.com/nledford/Ladderback/issues" }.

# A file the copy works with has a path that isn't UTF-8, which the database needs.
# $file (text): that file's path, as the system gives it.
cli-store-baseline-copy-not-utf8 = the operation log at { $path } is from an earlier version of Ladderback (migration { $version }) and couldn't be copied into this version's schema: the path { $file } is not UTF-8, which the database needs. It was left as it was, and starting again fails the same way: move the data folder to a path that is UTF-8, or report this message at { "https://github.com/nledford/Ladderback/issues" }.

# The operation log is one an earlier release left, and this command opened it before it was copied into the new schema (decision 170). Only a command that holds the data folder copies it, and every command that opens the log upgrades the folder first, so this says what to do if one ever doesn't. The file was left as it was.
# $path (text): the database file, as the user wrote it.
# $version (text): the last migration the file holds, a whole number such as 16.
cli-store-before-baseline = the operation log at { $path } is from an earlier version of Ladderback (migration { $version }) and hasn't been copied into this version's schema yet. Start Ladderback, which copies it, then run this command again. It was left as it was.

# A command that runs beside the daemon (pair, hub-status, export-profile) found a data folder an earlier release left (decision 170), and the data folder's lock is held: Ladderback, an earlier version or this one, is running on it. The folder is upgraded only by a process that holds its lock, so nothing changed.
# $path (text): the data folder, as the user wrote it.
cli-upgrade-ladderback-running = the data folder { $path } is from an earlier version of Ladderback, which this version upgrades only while no Ladderback is running on it, and one is running now. Stop it, then run this command again, or start this version, which upgrades the folder. Nothing changed.

# An earlier release's machine key (`agent-key`) sits beside a `machine-key` of this version's, while the machine ID is still under its earlier name (decision 170). Which key is this machine's is the person's to say, so the upgrade moved nothing and left both files as they were.
# $earlier (text): the earlier key file, `agent-key` in the data folder.
# $own (text): this version's key file, `machine-key` in the data folder.
cli-upgrade-two-keys = the data folder holds two machine keys, { $earlier } from an earlier version of Ladderback and { $own }, and the machine ID is still under its earlier name, so this version can't tell which key is this machine's. Move away the one that isn't, then try again. Nothing changed.

# The machine ID and key an earlier release left (`agent-id`, `agent-key`) couldn't be moved to this version's names (`machine-id`, `machine-key`) (decision 170). Each move links the new name before it removes the earlier one, so both files are whole under one name or the other, and the next try finishes the move.
# $path (text): the data folder, as the user wrote it.
# $detail (text): the operating system's own message. It is shown as it came.
cli-upgrade-key-move-failed = the machine ID and key in the data folder { $path }, from an earlier version of Ladderback, couldn't be moved to this version's names: { $detail }. Nothing was lost, and the next start, or this command run again, finishes the move.

# A command (pair, set-password, pairing-token, unpair) found the operation log an earlier release left and copied it into this version's schema (decision 170), as a start of Ladderback would have. Printed on stderr before the command goes on; cli-upgrade-rows-dropped and cli-upgrade-copy-unsynced may follow.
# $version (text): the last migration the old log held, a whole number such as 16.
# $kept (text): the file the old log is kept in, beside the new one.
cli-upgrade-log-copied = copied the operation log an earlier version of Ladderback left (migration { $version }) into this version's schema. The old log is kept at { $kept }; you can delete it once you no longer want it.

# One line for each table after cli-upgrade-log-copied: rows the copy dropped because the new schema proves them junk, the current state of a machine the hub had removed, or a second report of the same happening (decision 165).
# $table (text): the table's name, as it is in the database.
# $count (count): how many rows were dropped.
cli-upgrade-rows-dropped = { $count ->
    [one] dropped { $count } row of { $table } as junk: the state of a removed machine, or a report the hub already had.
   *[other] dropped { $count } rows of { $table } as junk: the state of removed machines, or reports the hub already had.
}

# After cli-upgrade-log-copied: the copy is done and the new log is in use, but the data folder couldn't be synced after it took the old one's place.
# $detail (text): the operating system's own message. It is shown as it came.
cli-upgrade-copy-unsynced = warning: the data folder couldn't be synced after the copied operation log took the old one's place ({ $detail }): a power loss now could bring the old log back, and the next start would copy it again.

# The operation log an earlier release left could not be copied into the new schema because another program was reading it (decision 170). It was left as it was.
# $path (text): the database file, as the user wrote it.
# $version (text): the last migration the file holds, a whole number such as 16.
cli-store-baseline-log-in-use = the operation log at { $path } is from an earlier version of Ladderback (migration { $version }), and another program has it open, so it couldn't be copied into this version's schema. Close the program that has it open, such as a database browser, then try again. It was left as it was.

# The operations an earlier run left queued or running could not be ended in the operation log. The daemon did not start, because serving over them would keep a repository held for good.
# $path (text): the database file, as the user wrote it.
# $detail (text): the store's own message. It is shown as it came.
cli-cannot-recover-operations = cannot end the operations an earlier run left unfinished in the operation log at { $path }: { $detail }

# Another process already holds the data folder, so the daemon did not start.
# $path (text): the data folder, as the user wrote it.
# $pid (text): the ID of the process that holds it.
cli-data-dir-in-use = the data folder { $path } is in use by process { $pid }: stop that process, or start this one with a configuration folder and a data folder of its own ({ "LADDERBACK_CONFIG_DIR" } and { "LADDERBACK_DATA_DIR" })

# As cli-data-dir-in-use, when the lock file names no process.
# $path (text): the data folder, as the user wrote it.
cli-data-dir-in-use-unnamed = the data folder { $path } is in use by another process: stop that process, or start this one with a configuration folder and a data folder of its own ({ "LADDERBACK_CONFIG_DIR" } and { "LADDERBACK_DATA_DIR" })

# As cli-data-dir-in-use, on Linux: the holder may be the installed service, which systemd starts again once its process is killed, so the message names how to stop it for good.
# $path (text): the data folder, as the user wrote it.
# $pid (text): the ID of the process that holds it.
cli-data-dir-in-use-systemd = the data folder { $path } is in use by process { $pid }: stop that process, or start this one with a configuration folder and a data folder of its own ({ "LADDERBACK_CONFIG_DIR" } and { "LADDERBACK_DATA_DIR" }). If that process is the installed service, its service manager starts it again once it is killed: stop it with { "systemctl --user stop ladderback" }, or remove it with { "ladderback remove-service" }

# As cli-data-dir-in-use-systemd, when the lock file names no process.
# $path (text): the data folder, as the user wrote it.
cli-data-dir-in-use-unnamed-systemd = the data folder { $path } is in use by another process: stop that process, or start this one with a configuration folder and a data folder of its own ({ "LADDERBACK_CONFIG_DIR" } and { "LADDERBACK_DATA_DIR" }). If that process is the installed service, its service manager starts it again once it is killed: stop it with { "systemctl --user stop ladderback" }, or remove it with { "ladderback remove-service" }

# As cli-data-dir-in-use, on macOS: the holder may be the installed service, which launchd starts again once its process is killed, so the message names how to stop it for good.
# $path (text): the data folder, as the user wrote it.
# $pid (text): the ID of the process that holds it.
cli-data-dir-in-use-launchd = the data folder { $path } is in use by process { $pid }: stop that process, or start this one with a configuration folder and a data folder of its own ({ "LADDERBACK_CONFIG_DIR" } and { "LADDERBACK_DATA_DIR" }). If that process is the installed service, its service manager starts it again once it is killed: stop it with { "launchctl bootout gui/$(id -u)/io.github.nledford.ladderback" }, or remove it with { "ladderback remove-service" }

# As cli-data-dir-in-use-launchd, when the lock file names no process.
# $path (text): the data folder, as the user wrote it.
cli-data-dir-in-use-unnamed-launchd = the data folder { $path } is in use by another process: stop that process, or start this one with a configuration folder and a data folder of its own ({ "LADDERBACK_CONFIG_DIR" } and { "LADDERBACK_DATA_DIR" }). If that process is the installed service, its service manager starts it again once it is killed: stop it with { "launchctl bootout gui/$(id -u)/io.github.nledford.ladderback" }, or remove it with { "ladderback remove-service" }

# The lock on the data folder could not be taken, so the daemon did not start. A file system that does not support locks gives this.
# $path (text): the lock file.
# $detail (text): the operating system's own message. It is shown as it came.
cli-cannot-lock-data-dir = cannot lock the data folder through { $path }: { $detail }

# The configuration file could not be read.
# $file (text): the path of the configuration file.
# $detail (text): the operating system's own message. It is shown as it came.
cli-config-unavailable = cannot read the configuration { $file }: { $detail }

# The configuration file is longer than any configuration needs.
# $file (text): the path of the configuration file.
# $limit (bytes): the most bytes the daemon reads.
cli-config-too-large = the configuration { $file } is larger than { $limit }, so it was not read

# The configuration file doesn't say which version of the format it is in.
# $file (text): the path of the configuration file.
cli-config-schema-missing = the configuration { $file } does not say which version of the format it is in, so the daemon did not start

# The configuration file is in a newer version of the format than this build reads.
# $file (text): the path of the configuration file.
# $found (text): the version the file says it is in, such as 999999.
# $supported (text): the newest version this build reads.
cli-config-schema-newer = the configuration { $file } is in schema version { $found }, newer than the newest this build reads ({ $supported }), so the daemon did not start

# The configuration file is not a valid configuration.
# $file (text): the path of the configuration file.
# $where (text): the setting at fault and where in the file it is, when the reader could tell; otherwise "an earlier rule".
# $detail (text): what is wrong, as the reader reported it.
cli-config-invalid = the configuration { $file } is not valid at { $where }: { $detail }

# The configuration gives a repository further locations, and the repository records no ID.
# $file (text): the path of the configuration file.
# $where (text): the setting that is missing and where in the file the first further location is.
cli-config-locations-need-id = the configuration { $file } gives a repository further locations but no { "repository-id" }, at { $where }, so the daemon did not start. Run a job on it once with its first location only, which records the ID, or write the ID the Repositories page shows as { "repository-id" }.

# An import saved the repository of a profile.
# $repository (text): the name the repository was saved under.
# $file (text): the profile's path, as it was given.
cli-profile-imported = imported the repository { $repository } from { $file }

# An import saved one plan of a profile.
# $plan (text): the plan's ID.
cli-profile-added-plan = added the plan { $plan }

# Before the commands a profile runs, each on a line of its own: the import would make them runnable.
# $count (count): how many commands follow.
cli-profile-commands = { $count ->
    [one] The profile runs { $count } command, which the import makes runnable:
   *[other] The profile runs { $count } commands, which the import makes runnable:
}

# One command a profile runs, in full.
# $key (text): where the configuration keeps it, such as hooks.run-before. Keep it as it is.
# $command (text): the program and its arguments, as they would run.
cli-profile-command = { $key } runs { $command }

# `import-profile` asks before it makes the commands above runnable. The answer follows on the same line.
# `[y/N]` is what the person types to answer, and only `y` or `Y` says yes: keep it a string literal.
cli-profile-import-confirm = Import them? { "[y/N]" }

# The person didn't answer y.
cli-profile-import-not-confirmed = Not imported: nothing was written.

# Standard input is not a terminal, so nobody can answer the question.
# `--yes` is typed as it is: keep it a string literal.
cli-profile-import-no-terminal = No terminal to ask on, so nothing was imported. Read the commands above, then run again with { "--yes" } to import them.

# The name given for the imported repository is not a name the configuration takes.
# $name (text): the name, as it was given.
cli-profile-bad-repository-name = { $name } is not a repository name: use lowercase letters, digits and dashes

# The profile's file name has nothing in it to make a repository name of.
# `--repo-name` is an option, typed as it is: keep it a string literal.
# $file (text): the profile's path, as it was given.
cli-profile-no-repository-name = cannot make a repository name of the file name of { $file }: give one with { "--repo-name" }

# An export needs this machine's ID, which is kept in the data folder, and could not read it.
# $path (text): the data folder.
# $detail (text): the operating system's own message. It is shown as it came.
cli-profile-no-agent-id = cannot read this { -machine }'s ID in { $path }: { $detail }

# A command could not write what it had to say, and ended with status 1: the disk is full, say. A reader that has gone is not this case: the command ends quietly with 141.
# $detail (text): the operating system's message. It is shown as it came.
cli-cannot-write-output = cannot write the result: { $detail }

## The service (operations §12): `ladderback install-service` and `ladderback remove-service`.

# What `install-service` does, in its `--help`: it installs Ladderback, not the machine. "launchd agent" is Apple's name for what it writes on macOS.
# `install-service` is the command, typed as it is: keep it a string literal.
cli-help-install-service = Install { -brand-name } as a service of your user: the service manager runs it in the background, now and from each login on. Replacing a running service lets its running operations finish, then restarts it; --now restarts it at once. On Linux that is a systemd user unit, on macOS a launchd agent.

# What `install-service --now` does.
# `install-service` is the command, typed as it is: keep it a string literal.
cli-help-install-service-now = Replace the service and restart it at once, stopping any running operation instead of waiting for it to finish.

# What `remove-service` does, in its `--help`.
# `install-service` is the command, typed as it is: keep it a string literal.
cli-help-remove-service = Stop the service that { "install-service" } installed, and remove its service file.

## `ladderback check-keyring` (#892): reads each keyring entry the configuration names, once, with this program.

# What `check-keyring` does, in its `--help`.
cli-help-check-keyring = Read, with this program, each keyring entry the configuration's repositories and notification channels take a secret from, once, and say whether it could be read, never what it holds. On macOS the keychain asks once for each new build before it lets the build read an entry: run this after an update, while you are there to answer.

# A repository's keyring entry was read. Nothing it holds is kept or shown.
# $repository (text): the repository's name in the configuration, such as nas. It is shown as it is.
# $entry (text): the keyring entry, as the configuration names it (service/name). It is shown as it is.
cli-check-keyring-read = { $repository }: read the keyring entry { $entry }

# A repository's keyring entry could not be read, so a backup of the repository would be refused too.
# $repository (text): the repository's name in the configuration, such as nas. It is shown as it is.
# $entry (text): the keyring entry, as the configuration names it (service/name). It is shown as it is.
# $code (text): the refusal's code, such as secret-keyring-unavailable. It is shown as it is.
# $reason (text): the refusal's own message, one or more whole sentences.
cli-check-keyring-refused = { $repository }: could not read the keyring entry { $entry } ({ $code }). { $reason }

# A notification channel's keyring entry (its address, token or password) was read. Nothing it holds is kept or shown.
# $channel (text): the channel's name in the configuration, such as alerts. It is shown as it is.
# $entry (text): the keyring entry, as the configuration names it (service/name). It is shown as it is.
cli-check-keyring-channel-read = notification channel { $channel }: read the keyring entry { $entry }

# A notification channel's keyring entry could not be read, so a notification through the channel would not be sent either.
# $channel (text): the channel's name in the configuration, such as alerts. It is shown as it is.
# $entry (text): the keyring entry, as the configuration names it (service/name). It is shown as it is.
# $code (text): the refusal's code, such as secret-keyring-unavailable. It is shown as it is.
cli-check-keyring-channel-refused = notification channel { $channel }: could not read the keyring entry { $entry } ({ $code })

# No repository or notification channel of the configuration takes a secret from the keyring, so there was nothing to read.
cli-check-keyring-none = no { -repository } or notification channel takes a secret from the keyring: there is nothing to read

# Said on macOS just before the command reads a keyring entry: the keychain may now ask whether this program may use the entry, in a window that can open behind the other windows. The read waits for the answer, then gives up.
# "Always Allow" is the label of the button in the macOS keychain prompt: use the label macOS shows in your language.
# $entry (text): the keyring entry, as the configuration names it (service/name). It is shown as it is.
# $minutes (count): how many minutes the read waits for the answer.
cli-check-keyring-notice = { $minutes ->
    [one] reading the keyring entry { $entry }: the keychain may ask now whether this program may use it, in a window that can be behind other windows. Choose Always Allow, so that later reads by this build are not asked again. The read waits { $minutes } minute for your answer.
   *[other] reading the keyring entry { $entry }: the keychain may ask now whether this program may use it, in a window that can be behind other windows. Choose Always Allow, so that later reads by this build are not asked again. The read waits { $minutes } minutes for your answer.
  }

# The service file was written and the service manager started the service.
# $file (text): the service file's path.
cli-service-installed = installed the service { $file }: it runs now, and from each login on

# A service was installed already: its file was written again, and the service manager started it again.
# $file (text): the service file's path.
cli-service-replaced = replaced the service { $file } and started it again

# A running service was replaced: its daemon will restart once the running operations finish.
# $file (text): the service file's path.
cli-service-replaced-waiting = replaced the service { $file }; it restarts once the running operations finish

# A running service was replaced while a backup is running.
# $file (text): the service file's path.
cli-service-replaced-backup-running = replaced the service { $file }; a backup is running, and the service restarts once the running operations finish

# A running service was replaced and its daemon is restarting now.
# $file (text): the service file's path.
cli-service-replaced-restarting = replaced the service { $file }; it is restarting now

# Linux only, after an install, when loginctl doesn't say the user lingers already: a user's services stop when the user logs out, unless the user lingers.
# `loginctl enable-linger` is a command, typed as it is: keep it a string literal.
cli-service-linger = to keep it running while you are logged out, run { "loginctl enable-linger" }

# macOS only, after an install: nothing can ask macOS for Full Disk Access, so the person grants it to the installed program in System Settings.
# $program (text): the path of the program the service runs.
cli-service-full-disk-access = to back up Mail, Messages, Safari and other apps' data, turn on { -full-disk-access } for { $program } in System Settings, under Privacy & Security; without it, backups read less. The start page says whether it is missing

# After an install, when another process holds the data folder the service uses, as a `ladderback serve` started by hand and still running does: the service stops at each start, and its manager starts it again, until that process stops.
# $path (text): the data folder.
# $pid (text): the ID of the process that holds it.
cli-service-data-dir-in-use = another { -brand-name }, process { $pid }, is using the data folder { $path }, so the service stops each time it starts: stop that process for the service to take over, as its service manager keeps starting it

# As cli-service-data-dir-in-use, when the lock file names no process.
# $path (text): the data folder.
cli-service-data-dir-in-use-unnamed = another { -brand-name } is using the data folder { $path }, so the service stops each time it starts: stop it for the service to take over, as its service manager keeps starting it

# Linux only, after an install, when repositories read their password from the keyring: a service that lingers starts at boot, before the login that starts the Secret Service, so it can't read the password until someone logs in.
# $count (number): how many repositories read their password from the keyring.
# `password-file` is a setting and `chmod 600` a command, typed as they are: keep them string literals.
cli-service-keyring-before-login = { $count ->
    [one] a repository reads its password from the keyring, which a service that runs while you are logged out can't read before you log in: to back it up while you are logged out, keep its password in a file only you can read ({ "chmod 600" }) and name it with { "password-file" }
   *[other] { $count } repositories read their passwords from the keyring, which a service that runs while you are logged out can't read before you log in: to back them up while you are logged out, keep their passwords in files only you can read ({ "chmod 600" }) and name them with { "password-file" }
}

# The service manager stopped the service, and its file was removed.
# $file (text): the service file's path.
cli-service-removed = removed the service { $file }: it no longer runs

# There was no service file, so nothing was asked of the service manager.
# $file (text): where the service file would be.
cli-service-not-installed = no service to remove: { $file } is not there

# The service file is kept under the home folder, and there is none.
cli-service-no-home = no home folder to keep the service file in: run as a user with a home directory

# The command was run as root, as under `sudo`. A user service is the user's: as root it would be root's service, with root's files.
cli-service-as-root = a user service is not installed or removed as root: run this command as the user the service is for, without sudo

# This system has no service manager Ladderback can install a service with.
cli-service-unsupported = this system has no service manager { -brand-name } knows: it installs a service with systemd on Linux and with launchd on macOS

# The service file would name this program's path, and that path cannot be
# written into one. One message for each reason, since a command-line message
# shows each argument as it is given.
# $path (text): the program's path, with any control character shown as an escape.
cli-service-program-relative = cannot install the service: its file cannot name this program's path, { $path }, which is relative. Run { -brand-name } from a path without one.

# `..` is typed as it is: keep it a string literal.
# $path (text): the program's path, with any control character shown as an escape.
cli-service-program-steps-up = cannot install the service: its file cannot name this program's path, { $path }, which steps up a folder with { ".." }. Run { -brand-name } from a path without one.

# $path (text): the program's path, with any control character shown as an escape.
cli-service-program-control = cannot install the service: its file cannot name this program's path, { $path }, which holds a control character. Run { -brand-name } from a path without one.

# $path (text): the program's path, with any control character shown as an escape.
cli-service-program-quote = cannot install the service: its file cannot name this program's path, { $path }, which holds a quote or a backslash. Run { -brand-name } from a path without one.

# $path (text): the program's path, with any control character shown as an escape.
cli-service-program-not-text = cannot install the service: its file cannot name this program's path, { $path }, which is not text. Run { -brand-name } from a path without one.

# The service file could not be written, read or removed.
# $file (text): the service file's path.
# $detail (text): the operating system's own message. It is shown as it came.
cli-service-file-error = cannot change the service file { $file }: { $detail }

# The service manager's program could not be started: it is not installed, or not on the PATH.
# $command (text): the command that was run, as a person would type it.
# $detail (text): the operating system's own message. It is shown as it came.
cli-service-manager-missing = cannot run { $command }: { $detail }

# The service manager's program ended with an error.
# $command (text): the command that was run, as a person would type it.
# $said (text): what it printed, in its own words. It is shown as it came.
cli-service-manager-refused = { $command } failed: { $said }

# The service manager's program did not end within the time it is given, and was stopped.
# $command (text): the command that was run, as a person would type it.
# $limit (duration): how long it was given.
cli-service-manager-silent = { $command } did not answer within { $limit }, so { -brand-name } stopped it

# The service manager was asked to stop the service, and still had it when Ladderback stopped waiting: nothing more was done, so an install started no new service, and the service file is as it was. The old service is no longer running once the manager has stopped it.
# $command (text): the command that asked the manager to stop the service, as a person would type it.
# $limit (duration): how long Ladderback waited.
cli-service-still-stopping = { $command } had not stopped the service after { $limit }, so { -brand-name } went no further and left the service file as it was. Once the service has stopped, run this command again.

# A file is at the service file's place that `install-service` did not write: a unit written by hand, or a link such as the one `systemctl mask` makes. Neither command replaces nor removes it.
# $file (text): the service file's path.
cli-service-not-ours = { $file } is not a service file { -brand-name } wrote, so { -brand-name } leaves it as it is

## The MCP server (components §4.6): `ladderback mcp`.

# What `mcp` does, in its `--help`.
# "Model Context Protocol" is the protocol's name: keep it in English.
cli-help-mcp = Serve the { "Model Context Protocol" } on standard input and output, for AI agents and scripts: their tools read and drive { -brand-name }.

# `ladderback mcp --connect` was given an address it can't use, and did not start. The address isn't repeated: it may hold a password.
cli-mcp-connect-invalid = the address after { "--connect" } isn't an http or https address of a host, such as { "http://127.0.0.1:9898" } or { "https://nas.example.com" }, with no user name, password, query or fragment

# The MCP server's client of the daemon's API could not start, so `ladderback mcp` did not start.
# $detail (text): the HTTP library's own message. It is shown as it came.
cli-mcp-cannot-start = cannot start the MCP server's client of the daemon: { $detail }

# `ladderback mcp --scratch` could not make or seed its scratch folder, so it did not start. Nothing of the folder is left.
# $path (text): the temporary folder the scratch folder was to be made in.
# $detail (text): the operating system's or the configuration's own message. It is shown as it came.
cli-mcp-scratch-unavailable = cannot make a scratch folder in { $path }: { $detail }

# `ladderback mcp --connect --token-file` named a file that isn't there, so it did not start. Without the flag, a missing default token file means no token is sent.
# $file (text): the token file's path, as it was given. It is shown as it is.
cli-mcp-token-file-missing = the token file { $file } that { "--token-file" } names isn't there

# `ladderback mcp --connect` could not use its token file, so it did not start. The token itself is never shown.
# $file (text): the token file's path. It is shown as it is.
# $detail (text): what is wrong, in the operating system's or the program's own words, such as that other users can read it. It is shown as it came.
cli-mcp-token-file-unreadable = cannot use the token file { $file }: { $detail }

# `ladderback mcp --connect` has an API token but its address is plain HTTP to another machine, where anyone on the way could read the token, so it did not start.
cli-mcp-token-over-plain-http = an { -api-token } is sent only to an { "https" } address or one on this computer, never over plain { "http" } to another machine: connect to the daemon through { "https" }, or without a token

## The pairing guide (components §4.6): the MCP resource `ladderback://pairing`, which an AI agent reads to walk a person through pairing a machine with its hub. Each step's refusals follow it in their codes' own words.

# The first step of pairing, taken on the hub: make a pairing token. "Machines" is the name of the hub's Settings tab that makes one. `ladderback pairing-token` needs the hub's daemon stopped, so the terminal way ends by starting it again.
cli-mcp-pairing-make-token = On the { -hub }, make a pairing token: in the web UI's Settings, on the Machines tab, or at the { -hub }'s terminal by stopping its daemon, running { "ladderback pairing-token" }, then starting it again with { "ladderback serve --hub" }. The token works once, and lapses if no { -machine } uses it in time. Note the { -hub } key's fingerprint it shows beside the token.

# The second step of pairing, taken on the machine: paste the token into `ladderback pair`. The token is a secret until it is used, so the AI agent must never be given it.
cli-mcp-pairing-pair = On the { -machine }, run { "ladderback pair" } and paste the token when it asks. Paste it only there, never into a chat with an AI agent: until it is used or lapses, whoever holds it can pair a { -machine } with the { -hub }. Compare the { -hub } key it shows with the fingerprint the { -hub } showed, then confirm.

# The third step of pairing: a person approves the machine on the hub, in the Machines tab of its Settings page while its daemon runs, or at its terminal with `ladderback pairing-token --approve`, which needs the hub's daemon stopped. Until then the machine waits; `ladderback hub-status` on the machine says whether it waits or is approved.
cli-mcp-pairing-approve = The { -hub } holds the { -machine } waiting until a person approves it there: in the Machines tab of the { -hub }'s Settings page, compare the key it shows with the { -machine }'s own, then approve it. With the { -hub }'s daemon stopped, { "ladderback pairing-token --approve" } with the { -machine }'s name does the same at its terminal. Until then the { -machine } goes on backing up on its own. Run { "ladderback hub-status" } on the { -machine } to see whether the { -hub } holds it waiting or has approved it.

## One-shot calls (components §4.6): `ladderback mcp call`.

# `ladderback mcp call` was given the name of a tool that doesn't exist, so it called nothing.
# $tool (text): the name given. It is shown as it is.
cli-mcp-call-no-tool = there is no tool named { $tool }: { "ladderback mcp" } lists its tools to a client, such as { "status" } and { "list_plans" }

# `ladderback mcp call` was given an argument after the tool's name that isn't written as NAME=VALUE, so it called nothing. The argument isn't repeated: it may hold a password.
# $position (count): which argument after the tool's name, counted from 1.
cli-mcp-call-not-a-pair = the argument at position { $position } after the tool's name isn't written as { "NAME=VALUE" }, so no tool was called

# `ladderback mcp call` was given the same argument twice, so it called nothing.
# $name (text): the argument's name, as it was given.
cli-mcp-call-repeated = the argument { $name } is given more than once, so no tool was called

# `ladderback mcp call --args` was given something other than one JSON object, so it called nothing. What was given isn't repeated: it may hold a password.
cli-mcp-call-not-an-object = the arguments after { "--args" } aren't one JSON object, such as { "{\"limit\": 10}" }, so no tool was called

# `ladderback mcp call run_plan` was given on its own with --headless or --scratch, so it called nothing: the session the command starts ends after the call, and its end stops the backup the call would start.
cli-mcp-call-run-alone = a run started on its own here would stop when this command's session ends, before it finished, so no tool was called: give { "run_plan" } and then { "wait_operation" } in a script with { "--script" }, or call a running Ladderback with { "--connect" }

# `ladderback mcp call --script` could not read its script of calls, so it called nothing more.
# $file (text): the script's path as it was given, or "-" for standard input. It is shown as it is.
# $detail (text): the operating system's own message. It is shown as it came.
cli-mcp-call-script-unreadable = cannot read the script of calls { $file }: { $detail }

# A line of the script of calls isn't a call, so it was not made and counts as a failed call. The line isn't repeated: it may hold a password.
# $line (count): the line's number in the script, counted from 1.
cli-mcp-call-line-not-a-call = line { $line } of the script isn't a call: one JSON object, with the tool's name under { "tool" } and its arguments, an object, under { "arguments" }

# A line of the script of calls names a tool that doesn't exist, so it was not made and counts as a failed call. The name isn't repeated: the line may hold a password.
# $line (count): the line's number in the script, counted from 1.
cli-mcp-call-line-no-tool = line { $line } of the script names no tool that exists: { "ladderback mcp" } lists its tools to a client, such as { "status" } and { "list_plans" }

# A line of the script of calls is longer than a call may be, so it was not read and counts as a failed call.
# $line (count): the line's number in the script, counted from 1.
# $limit (bytes): the longest line read.
cli-mcp-call-line-too-long = line { $line } of the script is longer than { $limit }, so it was not read

# `ladderback pairing-token` making a token while the daemon holds the data folder: the command writes the hub's store from its own process. "Machines" is the name of the hub's Settings tab that makes one while the daemon runs.
# $path (text): the data folder. It is shown as it is.
# `--hub` and `--listen` are typed as they are: keep them string literals.
cli-pairing-token-make-daemon-running = the daemon is running on the data folder { $path }, and this terminal makes a pairing token only while it is stopped. Make one in the web UI's Settings, on the Machines tab, or stop the daemon, run this command again, then start the daemon again as you started it before: through its service, or with { "--hub" } and the same options, such as { "--listen" }.

# `ladderback pairing-token --list` while the daemon holds the data folder. "Machines" is the name of the hub's Settings tab that lists them while the daemon runs.
# $path (text): the data folder. It is shown as it is.
# `--hub` and `--listen` are typed as they are: keep them string literals.
cli-pairing-token-list-daemon-running = the daemon is running on the data folder { $path }, and this terminal lists the unused pairing tokens only while it is stopped. See them in the web UI's Settings, on the Machines tab, or stop the daemon, run this command again, then start the daemon again as you started it before: through its service, or with { "--hub" } and the same options, such as { "--listen" }.

# `ladderback pairing-token --revoke` while the daemon holds the data folder: the token stays usable until it is revoked or lapses. "Machines" is the name of the hub's Settings tab that revokes one while the daemon runs.
# $path (text): the data folder. It is shown as it is.
# `--hub` and `--listen` are typed as they are: keep them string literals.
cli-pairing-token-revoke-daemon-running = the daemon is running on the data folder { $path }, and this terminal revokes a pairing token only while it is stopped, so the token can still pair a { -machine }. Revoke it in the web UI's Settings, on the Machines tab, or stop the daemon, run this command again, then start the daemon again as you started it before: through its service, or with { "--hub" } and the same options, such as { "--listen" }.

# `ladderback pairing-token --pending` while the daemon holds the data folder. "Machines" is the name of the hub's Settings tab that lists them while the daemon runs.
# $path (text): the data folder. It is shown as it is.
# `--hub` and `--listen` are typed as they are: keep them string literals.
cli-pairing-token-pending-daemon-running = the daemon is running on the data folder { $path }, and this terminal lists the { -machine(form: "other") } waiting for approval only while it is stopped. See them in the web UI's Settings, on the Machines tab, or stop the daemon, run this command again, then start the daemon again as you started it before: through its service, or with { "--hub" } and the same options, such as { "--listen" }.

# `ladderback pairing-token --approve` while the daemon holds the data folder. "Machines" is the name of the hub's Settings tab that approves while the daemon runs.
# $path (text): the data folder. It is shown as it is.
# `--hub` and `--listen` are typed as they are: keep them string literals.
cli-pairing-token-approve-daemon-running = the daemon is running on the data folder { $path }, and this terminal approves a { -machine } only while it is stopped. Approve it in the web UI's Settings, on the Machines tab, or stop the daemon, run this command again, then start the daemon again as you started it before: through its service, or with { "--hub" } and the same options, such as { "--listen" }.

# `ladderback pairing-token --forget-computer` while the daemon holds the data folder: the hub still takes only the computer it took under the machine's ID.
# $path (text): the data folder. It is shown as it is.
# `--hub` and `--listen` are typed as they are: keep them string literals.
cli-pairing-token-forget-daemon-running = the daemon is running on the data folder { $path }, and this terminal forgets the computer the { -hub } took for a { -machine } only while it is stopped. Stop it, run this command again, then start the daemon again as you started it before: through its service, or with { "--hub" } and the same options, such as { "--listen" }.

# The address given for the hub isn't an http:// or https:// address of at most 200 bytes.
# $address (text): the address as given. It is shown as it came.
# `https://name` and `https://name:port` are examples of what a person types, with `name` standing for the hub's name: keep them string literals.
cli-pairing-token-bad-address = { $address } isn't a { -hub } address: give it as { "https://name" } or { "https://name:port" }, as { -machine(form: "other") } reach the { -hub }.

# The token's address is loopback, which another machine can't reach.
# `--address` is typed as it is: keep it a string literal.
cli-pairing-token-loopback = The address is loopback: another { -machine } can't reach it. Use { "--address" } with the address { -machine(form: "other") } will use.

# The token's address is plain http:// on another machine, which `ladderback pair` refuses because it would show the token to the network.
# `http://`, `https://` and `--address` are typed as they are: keep them string literals.
cli-pairing-token-plain = The address starts with { "http://" } and isn't this { -machine }: no { -machine } pairs over it, as it would show the token to the network. Use { "--address" } with the { -hub }'s { "https://" } address.

# The hub key's fingerprint, printed before the token so the person has something to compare with the pairing machine's screen.
# $fingerprint (text): the fingerprint, in groups of four characters.
cli-pairing-token-hub-key = The { -hub } key: { $fingerprint }

# The token pins the certificate the hub's built-in TLS serves at its https:// address, so the machine checks it without a certificate authority.
# $fingerprint (text): the certificate's fingerprint, in groups of four characters.
cli-pairing-token-pinned = The token pins the { -hub }'s own certificate: { $fingerprint }

# The hub's TLS key file is missing, holds no key it can serve, or holds another key than the one this hub made, so no token can pin its certificate. The hub reads the key when it starts, and one that starts without it pairs no machine, whatever its token. This is said only while the hub's daemon is stopped.
# `hub-tls-key` is the key file's name and `--certificate-authority` is typed as it is: keep them string literals.
cli-pairing-token-no-tls-key = The { -hub }'s TLS key in { "hub-tls-key" } is missing, damaged or isn't the one this { -hub } made, so no token can pin its certificate, and the { -hub } pairs no machine until it starts with the key restored. Restore the file from your backup of the data folder, make the token again, then start the { -hub }. { "--certificate-authority" } only chooses a certificate authority's certificate in place of the { -hub }'s own: a token made with it pairs no machine either until the { -hub } starts with the key restored.

# Printed after the token: it is one-time, its token ID, and when it lapses.
# $id (text): the token ID, 8 hex digits.
# $expires (instant): when the token lapses, in the zone this computer is in.
# $offset (text): that zone's offset from UTC at that time, as -05:00.
# `ladderback pairing-token --revoke` is typed as it is: keep it a string literal.
cli-pairing-token-made = This token works once. Token ID { $id }, usable until { DATETIME($expires, dateStyle: "long", timeStyle: "short") } ({ $offset }). Revoke it with { "ladderback pairing-token --revoke" } { $id }.

# Printed after that, only when the token's address is an IP address: a name kept pointing at the hub lets machines reach a rebuilt hub by themselves (decision 186).
# `--address` is typed as it is: keep it a string literal.
cli-pairing-token-name-over-ip = The token's address is an IP address. Give { "--address" } a name you can point at the { -hub } wherever it runs instead: { -machine(form: "other") } then reach a rebuilt { -hub } there by themselves.

# `ladderback pairing-token --list` found no unused token.
cli-pairing-token-none = no unused pairing tokens

# `ladderback pairing-token --list` names an unused token and when it lapses. The two spaces between the token ID and the rest are part of the line.
# $id (text): the token ID, 8 hex digits.
# $expires (instant): when the token lapses, in the zone this computer is in.
# $offset (text): that zone's offset from UTC at that time, as -05:00.
cli-pairing-token-listed = { $id }  usable until { DATETIME($expires, dateStyle: "long", timeStyle: "short") } ({ $offset })

# `ladderback pairing-token --revoke` revoked the token.
# $id (text): the token ID.
cli-pairing-token-revoked = token { $id } is revoked: it can't pair any machine now.

# There is no unused token with this ID: it was used, lapsed, revoked or never made.
# $id (text): the token ID as given.
# `ladderback pairing-token --list` is typed as it is: keep it a string literal.
cli-pairing-token-no-such = there is no unused token { $id }. See the unused ones with { "ladderback pairing-token --list" }.

# The life asked for is outside 5 minutes to 24 hours.
# `--ttl` is typed as it is: keep it a string literal.
cli-pairing-token-bad-ttl = a token lives 5 to 1440 minutes: give { "--ttl" } in that range.

# The hub keeps at most a few unused tokens at once.
# `ladderback pairing-token --revoke` is typed as it is: keep it a string literal.
cli-pairing-token-too-many = there are too many unused tokens. Use one, wait for one to lapse, or revoke one with { "ladderback pairing-token --revoke" }.

# `ladderback pairing-token --pending` found no machine waiting for approval.
cli-pairing-token-none-waiting = no { -machine(form: "other") } waiting for approval

# `ladderback pairing-token --pending` names one machine waiting for approval, on a line of its own. The columns are separated by two spaces, and the hostname comes last because it alone may hold spaces.
# $agent_id (text): the machine's agent ID.
# $fingerprint (text): the machine's key fingerprint, in groups of four characters.
# $since (instant): when the machine paired, in the zone this computer is in.
# $offset (text): that zone's offset from UTC at that time, as -05:00.
# $hostname (text): the machine's hostname as it paired. It is shown as it came.
cli-pairing-token-waiting = { $agent_id }  { $fingerprint }  waiting since { DATETIME($since, dateStyle: "long", timeStyle: "short") } ({ $offset })  { $hostname }

# `ladderback pairing-token --approve` names the machine before it asks, so the person compares its key with that machine's own screen, where `ladderback pair` and `ladderback hub-status` show it.
# $hostname (text): the machine's hostname as it paired. It is shown as it came.
# $agent_id (text): the machine's ID, a UUID.
# $fingerprint (text): the machine's key fingerprint, in groups of four characters.
cli-pairing-token-approve-waiting = { $hostname } (machine ID { $agent_id }) is waiting with key { $fingerprint }. Compare it with that { -machine }'s own screen.

# Asked before the hub approves the machine. `[y/N]` is typed as it is: keep it a string literal.
cli-pairing-token-approve-confirm = Approve it? { "[y/N]" }

# The person answered anything but `y` to `cli-pairing-token-approve-confirm`.
cli-pairing-token-approve-declined = Not approved: nothing changed.

# Standard input isn't a terminal and `--yes` wasn't given, so nothing was approved.
# `--yes` is typed as it is: keep it a string literal.
cli-pairing-token-approve-no-terminal = No terminal to ask on, so nothing was approved. Compare the key above with that { -machine }'s own screen, then run again with { "--yes" }.

# The hub approved the machine: it is welcomed approved the next time it connects.
# $hostname (text): the machine's hostname as it paired. It is shown as it came.
cli-pairing-token-approved = { $hostname } is approved: the { -hub } welcomes it as approved the next time it connects.

# No machine with this hostname paired with the hub.
# $hostname (text): the hostname as given. It is shown as it came.
# `ladderback pairing-token --pending` is typed as it is: keep it a string literal.
cli-pairing-token-approve-unknown = no { -machine } named { $hostname } has paired with this { -hub }. See the { -machine(form: "other") } waiting with { "ladderback pairing-token --pending" }.

# The machine was approved before.
# $hostname (text): the machine's hostname as it paired. It is shown as it came.
cli-pairing-token-approve-already = { $hostname } is approved already: nothing changed.

# A machine waiting for approval after the hub was rebuilt from its Recovery Kit has the name of a machine the hub already holds, one paired since the rebuild, so the hub approved nothing; the waiting machine stays waiting. The two names compare equal on the hub though they may differ in case.
# $hostname (text): the hostname as given. It is shown as it came.
# $holder (text): the hostname of the machine the hub holds, as it paired. It is shown as it came.
cli-pairing-token-approve-hostname-taken = { $hostname } waits for approval after the { -hub }'s rebuild, but the { -hub } already has a { -machine } named { $holder }, so nothing was approved and { $hostname } stays waiting. If { $holder } is the same { -machine }, paired again with a token, reject the waiting one on the { -hub }'s page; otherwise remove { $holder } there first, then approve { $hostname }.

# Two or more machines named alike wait for approval, at least one of them since the hub was rebuilt from its Recovery Kit (the other may have paired with a token), so the terminal can't tell which one the person means: the hub's page shows each one's machine ID and key, which tell them apart.
# $hostname (text): the hostname as given. It is shown as it came.
cli-pairing-token-approve-shared = more than one { -machine } named { $hostname } waits for approval, at least one of them since the { -hub }'s rebuild, so nothing was approved. Start the { -hub }'s daemon again and approve the right one on the { -hub }'s page, in Settings on the Machines tab, where each shows its machine ID and key.

# What `ladderback pairing-token --approve` says next, before it asks, when the machine said what pairing changes on it (#2218): the lines below follow, one for each thing.
cli-pairing-token-approve-summary-said = When it last connected, the { -machine } said what pairing changes on it:
# The repositories the machine asks to maintain itself. A paired machine maintains one only while its hub grants it, and the hub grants nothing before the approval.
# $names (text): repository aliases joined by commas.
cli-pairing-token-approve-summary-pauses = Maintenance of { $names } from the { -machine } is paused until this { -hub } grants it. Once the { -machine } is approved, the { -hub } can grant it for each { -repository } its report names.
# The same when the machine maintains more repositories than are named.
# $names (text): repository aliases joined by commas.
# $more (count): how many more repositories.
cli-pairing-token-approve-summary-pauses-more = { $more ->
    [one] Maintenance of { $names } and { $more } more { -repository } from the { -machine } is paused until this { -hub } grants it. Once the { -machine } is approved, the { -hub } can grant it for each { -repository } its report names.
   *[other] Maintenance of { $names } and { $more } more repositories from the { -machine } is paused until this { -hub } grants it. Once the { -machine } is approved, the { -hub } can grant it for each { -repository } its report names.
  }
cli-pairing-token-approve-summary-pauses-none = The { -machine } maintains no { -repository } itself, so pairing pauses no maintenance on it.
# `allow-hub-commands = false`, `[agent]` and `config.toml` are typed as they are: keep them string literals.
cli-pairing-token-approve-summary-commands-on = Once approved, the { -machine } lets this { -hub } run and cancel its backups and read their run logs. To stop that, set { "allow-hub-commands = false" } in the { "[agent]" } table of the { -machine }'s { "config.toml" }.
cli-pairing-token-approve-summary-commands-off = The { -machine } refuses this { -hub }'s commands.
# Said instead of either when the machine's release asks its own person first, as it pairs (#2220), whatever the answer was.
cli-pairing-token-approve-summary-commands-ask = The { -machine } asks first whether this { -hub } may run and cancel backups on it and read their run logs.
# The repositories the machine's report to its hub leaves out: the hub knows of none of them, so it grants none.
# $names (text): repository aliases joined by commas.
cli-pairing-token-approve-summary-left-out = The { -machine } leaves { $names } out of its report to this { -hub }. The { -hub } grants no maintenance of a { -repository } while it is left out.
# The same when more repositories are left out than are named.
# $names (text): repository aliases joined by commas.
# $more (count): how many more repositories are left out.
cli-pairing-token-approve-summary-left-out-more = { $more ->
    [one] The { -machine } leaves { $names } and { $more } more { -repository } out of its report to this { -hub }. The { -hub } grants no maintenance of a { -repository } while it is left out.
   *[other] The { -machine } leaves { $names } and { $more } more repositories out of its report to this { -hub }. The { -hub } grants no maintenance of a { -repository } while it is left out.
  }
cli-pairing-token-approve-summary-left-out-none = The { -machine } leaves no { -repository } out of its report to this { -hub }.
# Said instead of those lines when the hub holds no word from the machine: it hasn't connected since it paired, its release is older, it couldn't read its settings, or this hub can't read what it said.
cli-pairing-token-approve-summary-unknown = The { -machine } hasn't said what pairing changes on it.

# `ladderback pairing-token --forget-computer` forgot the computer the hub took under the machine: the next computer to connect as it is the one the hub takes from then on (the way back for a machine refused as a second computer under one machine ID).
# $hostname (text): the machine's hostname as it paired. It is shown as it came.
cli-pairing-token-forgot-computer = The { -hub } forgot the computer it took as { $hostname }: the next computer to connect as that { -machine } is the one it takes from then on.

# No machine with this hostname paired with the hub, so `--forget-computer` changed nothing.
# $hostname (text): the hostname as given. It is shown as it came.
cli-pairing-token-forget-unknown = no { -machine } named { $hostname } has paired with this { -hub }: nothing changed.

# A hub command failed for a reason the system gave.
# $detail (text): the system's message. It is shown as it came.
cli-hub-command-failed = the command failed: { $detail }

# A key file in the data folder was refused because other users of this machine can read or change it. It was not used and was left as it is.
# $file (text): the file's name in the data folder, such as machine-key.
# $mode (text): the file's permissions in octal, such as 0644.
# The command is typed as it is: keep it a string literal.
cli-key-file-exposed = the key file { $file } in the data folder was not used, because other users of this machine can read or change it (permissions { $mode }). If you copied or restored it yourself, run { "chmod 600" } on it and try again; if you didn't, someone else may hold this key.

# `ladderback recovery-kit` shows the hub's Recovery Kit, whose seed is the hub's root key, only on a terminal. Its standard output was a pipe or a file, so it showed nothing and wrote nothing.
# `--out` is typed as it is: keep it a string literal.
cli-recovery-kit-no-terminal = the Recovery Kit is shown only on a terminal, since a pipe or a redirect could keep the { -hub }'s root key where others can read it. Run it in a terminal, or give { "--out" } and the path of a new file.

# `ladderback recovery-kit` couldn't tell which operating-system user runs it, whom each view of the kit names, so it showed nothing.
cli-recovery-kit-no-user = the Recovery Kit wasn't shown, because this computer didn't say which user runs the command, and each view of the kit names its user.

# `ladderback recovery-kit --out` was given a path where a file already is. It changed nothing.
# $path (text): the path given.
cli-recovery-kit-file-exists = { $path } already exists, and the Recovery Kit never replaces a file. Give the path of a new file.

# `ladderback recovery-kit` ran on a computer that isn't a hub: its data folder holds no hub key.
cli-recovery-kit-not-a-hub = this computer isn't a { -hub }, so it has no Recovery Kit. Run the command on the { -hub }'s own computer.

# The first line of the Recovery Kit as `ladderback recovery-kit` prints it. The recovery seed follows it, in 13 groups of four characters.
cli-recovery-kit-title = Recovery Kit of this { -hub }. Keep it somewhere other than this computer: it takes the { -hub } back if its key is lost or leaked.

# A line of the Recovery Kit: the fingerprint of the recovery key, which `ladderback hub-recover` shows from the seed for the person to compare.
# $fingerprint (text): the fingerprint, such as 7K3Q-M9XD-2RTV-8HFA-QW5N.
cli-recovery-kit-recovery-key = Recovery key: { $fingerprint }

# A line of the Recovery Kit: the fingerprint of the hub's key when the kit was made. A rotation of the hub key changes it and keeps the seed.
# $fingerprint (text): the fingerprint, such as 7K3Q-M9XD-2RTV-8HFA-QW5N.
cli-recovery-kit-hub-key = { -hub } key when the kit was made: { $fingerprint }

# A line of the Recovery Kit: when its seed was made, and the number of the recovery that made it, which `ladderback hub-recover` asks for on an empty data folder.
# $made (instant): when the seed was made, in the zone this computer is in.
# $offset (text): that zone's offset from UTC at that time, as -05:00.
# $number (number): the recovery number, 0 for a hub's first kit.
cli-recovery-kit-made = Made { DATETIME($made, dateStyle: "long", timeStyle: "short") } ({ $offset }), recovery number { $number }

# Said after `ladderback recovery-kit` printed the kit on the terminal.
cli-recovery-kit-scrollback = This terminal's scrollback, a tmux or screen log and a recording of the session keep what was printed. Once the kit is stored somewhere other than this computer, clear them.

# Said after `ladderback recovery-kit --out` wrote the kit to a new file that only its owner can read.
# $path (text): the file's path.
cli-recovery-kit-written = the Recovery Kit is in { $path }, which only you can read. Move it off this computer, then delete it here.

# `ladderback recovery-kit --confirm` reads one group of the recovery seed, the hub's root key, typed without being shown, so it reads it only from a terminal. Its standard input was a pipe or a file, so it read nothing and confirmed nothing.
cli-recovery-kit-confirm-no-terminal = the Recovery Kit is confirmed only from a terminal, where what is typed isn't shown. Run it in a terminal.

# `ladderback recovery-kit --confirm` asks the person to type one group of four characters of the recovery seed from their copy of the Recovery Kit; what they type isn't shown. A space follows the prompt.
# $number (number): which of the seed's 13 groups to type, from 1.
cli-recovery-kit-group-prompt = group { $number } of 13:

# `ladderback recovery-kit --confirm` checked the group typed, recorded the confirmation, and deleted the hub's copy of the recovery seed.
cli-recovery-kit-confirmed = the Recovery Kit is confirmed, and this { -hub } deleted its copy of the recovery seed. Only your copy of the kit can take the { -hub } back now.

# `ladderback hub-recover` was given something after the command. The recovery seed, the hub's root key, is never taken as an argument, where `ps` and the shell's history would keep it, so what was given was neither used nor shown, and nothing changed.
# The commands are typed as they are: keep them string literals.
cli-hub-recover-seed-given = the recovery seed is never taken on the command line, where the list of running programs and the shell's history keep it, so nothing given there was used and nothing was changed. Run { "ladderback hub-recover" } alone and type the seed at its prompt, or give it from a file: { "ladderback hub-recover < seed.txt" }. If you typed the seed on the command line, delete it from the shell's history.

# `ladderback hub-recover` couldn't tell which operating-system user runs it, whom the view of the new Recovery Kit names, so it read no seed and changed nothing.
cli-hub-recover-no-user = the { -hub } wasn't recovered, because this computer didn't say which user runs the command, and the view of the new Recovery Kit names its user.

# `ladderback hub-recover` was run by a user who doesn't own the data folder. It read no seed and changed nothing.
cli-hub-recover-not-owner = the { -hub } wasn't recovered: only the user who owns the { -hub }'s data folder, the user the { -hub } runs as, may recover it. Run the command as that user.

# `ladderback hub-recover` ran while the hub's daemon holds the data folder. The hub's key changes only while no connection is open, so it read no seed and changed nothing.
# $path (text): the data folder.
cli-hub-recover-daemon-running = the { -hub } is running on { $path }, so it wasn't recovered: its key changes only while the { -hub } is stopped. Stop the { -hub }, run the command again, then start the { -hub }.

# `ladderback hub-recover` asks for the recovery seed from the Recovery Kit at the terminal; what is typed isn't shown. A space follows the prompt.
cli-hub-recover-prompt = Recovery seed from the Recovery Kit (not shown as you type):

# What `ladderback hub-recover` read isn't a recovery seed: not 52 characters of the Recovery Kit's alphabet. Nothing changed.
cli-hub-recover-not-a-seed = that isn't a recovery seed, so nothing was changed. The seed is the 52 letters and digits in 13 groups of four on the Recovery Kit; small letters, spaces and hyphens are fine, and O reads as 0, I and L as 1.

# `ladderback hub-recover` shows the fingerprint of the recovery key the seed it read makes, before it compares it with the hub's own, so the person can compare it with the one on their Recovery Kit.
# $fingerprint (text): the fingerprint, such as 7K3Q-M9XD-2RTV-8HFA-QW5N.
cli-hub-recover-seed-key = The seed's recovery key: { $fingerprint }

# The seed `ladderback hub-recover` read makes a recovery key other than the hub's. Nothing changed.
# $seed (text): the fingerprint of the seed's recovery key.
# $kept (text): the fingerprint of the hub's recovery key.
cli-hub-recover-wrong-seed = that seed isn't this { -hub }'s, so nothing was changed: its recovery key is { $seed }, and this { -hub }'s is { $kept }. Check the seed against your Recovery Kit; a kit an earlier recovery replaced no longer recovers the { -hub }. If this data folder belongs to another { -hub } that has been used, the kit can't recover onto it: move it aside, then run the command again on an empty data folder.

# The hub was recovered as many times as a recovery number holds. Nothing changed.
cli-hub-recover-number-exhausted = this { -hub } can't be recovered again: its recovery number is at the most there is. Nothing was changed.

# This computer's clock reads before 1970, so the recovery's signed statements can't say when they were made. Nothing changed.
cli-hub-recover-clock = the { -hub } wasn't recovered, because this computer's clock reads before 1970. Set the clock, then run the command again.

# `ladderback hub-recover` kept the recovery, so the hub is recovered, but a key file failed as the new keys were put in place. The hub's next start, or `ladderback recovery-kit`, finishes it. The new Recovery Kit wasn't shown.
# $detail (text): the system's own words for the failure.
cli-hub-recover-kept-not-finished = the { -hub } is recovered, but its new keys couldn't all be put in place: { $detail }. The { -hub }'s next start finishes the recovery. Then run { "ladderback recovery-kit" }, which shows the new Recovery Kit; the old kit's seed no longer recovers the { -hub }.

# As cli-hub-recover-kept-not-finished, on another computer than the hub's data folder records: finishing the recovery doesn't record this computer, so the hub stays in recovery mode until `hub-recover` runs again with the new kit's seed.
# $detail (text): the system's own words for the failure.
# The commands are typed as they are: keep them string literals.
cli-hub-recover-kept-not-finished-elsewhere = the { -hub } is recovered, but its new keys couldn't all be put in place: { $detail }. This computer isn't recorded as the { -hub }'s own yet, so the { -hub } stays in recovery mode. Fix the cause, run { "ladderback recovery-kit" }, which finishes the recovery and shows the new Recovery Kit, then run { "ladderback hub-recover" } again with that kit's seed. The old kit's seed no longer recovers the { -hub }.

# `ladderback hub-recover` recovered the hub: it has a new hub key and a new recovery seed, shown just before as a new Recovery Kit.
# $fingerprint (text): the fingerprint of the hub's new key.
# $number (number): the recovery number, 1 on a hub's first recovery.
# The command is typed as it is: keep it a string literal.
cli-hub-recover-done = this { -hub } is recovered: its new key is { $fingerprint }, under recovery number { $number }. The new Recovery Kit replaces the old one, whose seed no longer recovers the { -hub }. Keep the new kit somewhere other than this computer, then confirm it with { "ladderback recovery-kit --confirm" }.

# Said after cli-hub-recover-done when the hub couldn't read the key it replaced: its key file was gone, damaged, or readable by others, so it wasn't kept. Leases the machines hold then prove nothing to the recovered hub, so each machine stops maintaining until its old lease runs out, at most 7 days and 1 hour later, and is then granted a new one.
cli-hub-recover-old-key-not-kept = the { -hub }'s old key couldn't be read, so it wasn't kept. The leases your machines hold were signed with it, so they no longer count: each machine stops maintaining its repositories, and is granted its lease again once the old one runs out, within 7 days and 1 hour.

# Said after cli-hub-recover-done when the hub's data folder recorded another computer's identifier: the recovery recorded this computer's, so the hub copied here isn't in recovery mode from its next start.
cli-hub-recover-machine-recorded = This computer is now recorded as the { -hub }'s own, so the { -hub } leaves recovery mode when it next starts.

# Said after cli-hub-recover-done when this computer's identifier couldn't be recorded: the hub is recovered, but it starts in recovery mode again, as on another computer. Only another recovery, with the new kit's seed, records it.
# $detail (text): the system's own words for the failure.
# The commands are typed as they are: keep them string literals.
cli-hub-recover-machine-not-recorded = the { -hub } is recovered, but this computer couldn't be recorded as its own: { $detail }. The { -hub } starts in recovery mode again, granting no leases. Fix the cause, then run { "ladderback hub-recover" } again with the seed of the new Recovery Kit shown above, which { "ladderback recovery-kit" } shows again too.

# `ladderback hub-recover` couldn't read the identifier the operating system gives this computer, which the recovery records as the hub's, or the identifier the hub's data folder records, which tells whether the old hub ran on another computer. It read no seed and changed nothing.
# $detail (text): the system's own words for the failure.
cli-hub-recover-machine-unread = the { -hub } wasn't recovered, because this computer's identifier, or the one the { -hub }'s data folder records, couldn't be read: { $detail }. Nothing was changed.

# `ladderback hub-recover` runs on another computer than the one the hub's data folder records, so the hub is in recovery mode. Only the recovery ends it, and only once the person says the old hub is stopped or gone: two hubs with one data folder would each grant leases. Asked before the seed is read. Ends with the answers, typed as they are.
cli-hub-recover-old-hub-gone-confirm = This { -hub }'s data folder was last used on another computer, so the { -hub } is in recovery mode and grants no leases. Recover it here only if the { -hub } on that computer is stopped or gone for good: two { -hub }s with one data folder would both grant leases. Is the old { -hub } stopped or gone? { "[y/N]" }

# The person answered anything but `y` to cli-hub-recover-old-hub-gone-confirm. No seed was read.
cli-hub-recover-old-hub-gone-declined = Not recovered: no seed was read, nothing changed, and the { -hub } stays in recovery mode. Stop the old { -hub } first, then run the command again.

# Standard input isn't a terminal and `--yes` wasn't given, so `ladderback hub-recover` couldn't ask whether the old hub is stopped or gone. No seed was read.
# The command is typed as it is: keep it a string literal.
cli-hub-recover-old-hub-gone-no-terminal = No terminal to ask on whether the old { -hub } is stopped or gone, so no seed was read, nothing changed, and the { -hub } stays in recovery mode. If it is, run { "ladderback hub-recover --yes" }.

# `ladderback hub-recover` from the Recovery Kit on a data folder holding a recovery cut short after it was kept: the command finished that recovery, so the folder has been used and the kit can't recover onto it. Unlike cli-hub-recover-folder-used, something changed: the earlier recovery is complete, and its new kit is the one to keep.
# $path (text): the data folder.
cli-hub-recover-earlier-recovery-finished = the { -hub } wasn't recovered from this Recovery Kit: the data folder { $path } held a recovery cut short earlier, which is now complete, so the folder has been used. Run { "ladderback recovery-kit" }, which shows the Recovery Kit that recovery made, and store it; the old kit's seed no longer recovers the { -hub }.

# `ladderback hub-recover` on a data folder that has been used: it holds machines, spent pairing tokens, a recovery, or a paired machine's pin, and no recovery key the seed matches. The Recovery Kit's path would lose all that, so nothing changed and no seed was compared.
# $path (text): the data folder.
cli-hub-recover-folder-used = the { -hub } wasn't recovered: the data folder { $path } has been used, so the Recovery Kit can't recover onto it, and nothing was changed. If the { -hub } you are recovering is gone, stop { -brand-name }, move the folder aside, then run the command again on an empty data folder.

# `ladderback hub-recover` on an empty data folder asks this before it reads the seed: a recovery from the Recovery Kit goes ahead only once the person says the old hub is stopped or gone. It names the data folder the recovery goes into, which the command made if it wasn't there, so a person who ran it as another user than the hub's sees the wrong folder before anything changes. Ends with the answers, typed as they are.
# $path (text): the data folder the recovery goes into.
# The variable's name is typed as it is: keep it a string literal.
cli-hub-recover-kit-old-hub-gone-confirm = This recovers the { -hub } from its Recovery Kit into the data folder { $path }, which must be the one the { -hub } runs with: run the command as the user the { -hub } runs as, with its { "LADDERBACK_DATA_DIR" } if it sets one. Go ahead only if the old { -hub } is stopped or gone for good: two { -hub }s would both grant leases. Is the old { -hub } stopped or gone? { "[y/N]" }

# The person answered anything but `y` to cli-hub-recover-kit-old-hub-gone-confirm. No seed was read.
cli-hub-recover-kit-old-hub-gone-declined = Not recovered: no seed was read and nothing changed. Stop the old { -hub } first, then run the command again.

# Standard input isn't a terminal and `--yes` wasn't given, so `ladderback hub-recover` couldn't ask whether the old hub is stopped or gone. No seed was read. It names the data folder the recovery would go into, as cli-hub-recover-kit-old-hub-gone-confirm does.
# $path (text): the data folder the recovery would go into.
# The command is typed as it is: keep it a string literal.
cli-hub-recover-kit-old-hub-gone-no-terminal = No terminal to ask on whether the old { -hub } is stopped or gone, so no seed was read and nothing changed. The recovery would go into the data folder { $path }: run the command as the user the { -hub } runs as, so it is the { -hub }'s. If the old { -hub } is stopped or gone, run { "ladderback hub-recover --yes" }.

# Said before `ladderback hub-recover` asks for the confirmation, when the data folder holds the keys of a hub that started on this disk but was never used: the recovery replaces them.
cli-hub-recover-unused-keys = This data folder holds the keys of a { -hub } that has never been used, as when { -brand-name } started as a { -hub } here first. The recovery replaces them with the keys the Recovery Kit hands over to.

# `ladderback hub-recover` on an empty data folder asks for the recovery number printed on the Recovery Kit. A space follows the prompt.
cli-hub-recover-number-prompt = Recovery number on the Recovery Kit:

# What the person typed for the recovery number isn't a whole number from 0 up. Nothing changed.
cli-hub-recover-not-a-number = that isn't a recovery number, so nothing was changed. The Recovery Kit shows it as a whole number, such as 2; type it as it is shown.

# Standard input isn't a terminal, so `ladderback hub-recover` couldn't ask for the Recovery Kit's recovery number, and `--number` wasn't given. No seed was read.
# The option is typed as it is: keep it a string literal.
cli-hub-recover-number-no-terminal = No terminal to ask on for the recovery number on the Recovery Kit, so no seed was read and nothing changed. Give it with { "--number" }, as the kit shows it.

# The recovery number typed from the Recovery Kit leaves too little room above it: later recoveries need numbers of their own, and once they run out every machine pairs again with a token. Nothing changed.
# $most (number): the highest recovery number the command takes.
cli-hub-recover-number-too-high = the { -hub } wasn't recovered: a recovery number above { $most } leaves too little room for the recoveries after this one, so nothing was changed. Check the number against your Recovery Kit.

# `ladderback hub-recover` on an empty data folder, at a terminal: it has shown the fingerprint of the recovery key the seed makes (cli-hub-recover-seed-key), and asks the person to check it and the recovery number against the Recovery Kit. Ends with the answers, typed as they are.
# $fingerprint (text): the fingerprint of the seed's recovery key.
# $number (number): the recovery number the person gave.
cli-hub-recover-kit-confirm = Check both against your Recovery Kit: the recovery key { $fingerprint } and the recovery number { $number }. Do both match the kit? { "[y/N]" }

# The person answered anything but `y` to cli-hub-recover-kit-confirm. Nothing changed.
cli-hub-recover-kit-declined = Not recovered: nothing changed. Check the seed and the recovery number against your Recovery Kit, then run the command again.

# Standard input isn't a terminal and `--fingerprint` wasn't given, so `ladderback hub-recover` couldn't ask the person to check the seed's fingerprint against the Recovery Kit. `--yes` answers only whether the old hub is gone. Nothing changed.
# The options are typed as they are: keep them string literals.
cli-hub-recover-fingerprint-no-terminal = No terminal to check the seed's recovery key against the Recovery Kit on, and { "--yes" } doesn't confirm it, so nothing changed. Give the recovery key's fingerprint printed on the kit with { "--fingerprint" }.

# What was given with `--fingerprint` isn't a fingerprint's 20 characters, so `ladderback hub-recover` refused it before it read the seed. The value isn't shown: a seed pasted there would be shown again. Nothing changed.
# The option and the example fingerprint are typed as they are: keep them string literals.
cli-hub-recover-not-a-fingerprint = that isn't a fingerprint, so no seed was read and nothing changed. Give { "--fingerprint" } the recovery key's fingerprint printed on the Recovery Kit: 20 letters and digits in groups of four, such as { "7K3Q-M9XD-2RTV-8HFA-QW5N" }. Never give the seed there: the shell's history would keep it.

# The fingerprint given with `--fingerprint` isn't the one of the recovery key the seed makes: a mistyped seed, or another kit's. Nothing changed.
# $seed (text): the fingerprint of the seed's recovery key.
cli-hub-recover-fingerprint-mismatch = that seed doesn't match the fingerprint given, so nothing was changed: the seed's recovery key is { $seed }. Check the seed and the fingerprint against your Recovery Kit.

# Said after cli-hub-recover-done when the hub was recovered onto an empty data folder from its Recovery Kit. It names the data folder the recovery went into, since the old kit is destroyed only once that is the hub's. The old kit recovered once and no longer does. While the hub's recovery hold runs, each machine that follows the recovery and that the hub doesn't know waits for approval under its own machine ID and key, with no pairing token, and a person approves each on the hub's page once its key fingerprint matches the one the machine's own page shows (decision 185). At most 20 wait at once, so rejecting strangers makes room. Only a machine that can't follow, as one that missed the old hub's last recovery, leaves the old hub instead (`ladderback unpair` with its daemon stopped, which holds its maintenance for 7 days and an hour, decision 213) and pairs again with a token. The hub grants no lease for 7 days and an hour, while it runs.
# $path (text): the data folder the recovery went into.
# The commands are typed as they are: keep them string literals.
cli-hub-recover-from-kit-done = The { -hub } was recovered into the data folder { $path }. One Recovery Kit recovers a { -hub } once: once you are sure that is the folder the { -hub } runs with, as the user it runs as, and the new kit is kept, destroy the old kit. Each { -machine } that followed the old { -hub } connects to this one by itself and waits for approval under its own machine ID and key, with no pairing token: on the { -hub }'s page, approve each one whose key fingerprint matches the one on its own page, and reject any other. At most 20 wait at once; rejecting the ones you don't know makes room for the rest. Only a { -machine } that can't follow, as one that missed the old { -hub }'s last recovery, leaves the old { -hub } instead: stop { -brand-name } on it, run { "ladderback unpair" }, and pair it again with a token made on this { -hub } ({ "ladderback pairing-token" }). The { -hub } grants no lease for 7 days and an hour of running, while the old { -hub }'s leases run out, and takes in waiting { -machine(form: "other") } only until then; backups go on meanwhile.

# The { -hub } didn't start because a key file in its data folder holds no key it can use. The file was left as it is, and no new key was made in its place.
# $file (text): the file's name in the data folder, such as hub-key.
cli-hub-key-file-damaged = the { -hub } didn't start: its key file { $file } in the data folder holds no key it can use. Restore the file from your backup of the data folder, then start the { -hub } again.

# The { -hub } didn't start because the system refused it a key file in its data folder.
# $file (text): the file's name in the data folder, such as hub-key.
# $detail (text): the system's message. It is shown as it came.
cli-hub-key-file-unavailable = the { -hub } didn't start: its key file { $file } in the data folder couldn't be read or written ({ $detail }). Fix what this says, then start the { -hub } again.

# The { -hub } didn't start because its keys couldn't be made or read, for a reason other than a key file the system refused, one that holds no key, or its records of machines (cli-hub-registry-failed).
# $detail (text): the reason, as the program names it. It is shown as it came.
cli-hub-keys-failed = the { -hub } didn't start: its keys couldn't be made or read ({ $detail }). Start it again, and report this if it is said again.

# The { -hub } didn't start because its database couldn't read or write its records of the machines paired with it, which it needs to know which machines to wait for before it gives any a new lease (technical design §16, decision 178).
# $detail (text): the database's message. It is shown as it came.
cli-hub-registry-failed = the { -hub } didn't start: its records of the { -machine(form: "other") } paired with it couldn't be read or written ({ $detail }). Start it again, and report this if it is said again.

# `ladderback pair` asks for the token at a terminal; what is pasted is not shown. Printed without the program's name, and the paste follows on the same line.
cli-pair-prompt = Paste the pairing token:

# What was pasted isn't a pairing token, or its checksum doesn't match, as when a chat app changed the case of its letters.
cli-pair-unreadable-token = this isn't a pairing token, or it was changed on the way (letters' case matters). Copy it again from the { -hub }.

# The hostname to pair under isn't one the hub takes.
# $name (text): the hostname. It is shown as it came.
# `--hostname` is typed as it is: keep it a string literal.
cli-pair-bad-hostname = { $name } can't name this machine to the { -hub }. Give another with { "--hostname" }.

# What `pair` read from a token whose https:// address is checked against this machine's trust store, before it asks; nothing is sent yet.
# $count (count): how many characters were read.
# $address (text): the hub's address.
# $fingerprint (text): the hub key's fingerprint.
cli-pair-read-ca = { $count ->
    [one] Read { $count } character.
   *[other] Read { $count } characters.
} The { -hub } is at { $address }, its key is { $fingerprint }, and its certificate is checked by this machine's trust store. Compare the fingerprint with the one the { -hub } shows.

# What `pair` read from a token that pins the hub's own certificate, before it asks; nothing is sent yet.
# $count (count): how many characters were read.
# $address (text): the hub's address.
# $fingerprint (text): the hub key's fingerprint.
cli-pair-read-pinned = { $count ->
    [one] Read { $count } character.
   *[other] Read { $count } characters.
} The { -hub } is at { $address }, its key is { $fingerprint }, and its certificate is pinned by the token. Compare the fingerprint with the one the { -hub } shows.

# What `pair` read from a token whose address is plain http://, which shows no certificate, before it asks; nothing is sent yet. Name no certificate: the hub key alone proves the hub.
# $count (count): how many characters were read.
# $address (text): the hub's address.
# $fingerprint (text): the hub key's fingerprint.
cli-pair-read-plain = { $count ->
    [one] Read { $count } character.
   *[other] Read { $count } characters.
} The { -hub } is at { $address } and its key is { $fingerprint }. The address isn't encrypted, but the { -hub } key still proves that what answers there is the { -hub }. Compare the fingerprint with the one the { -hub } shows.

# What `ladderback pair` says next, before it asks, of what pairing changes on this machine, from its own configuration (#2219): one line for each thing. "This machine" is the reader's, and the hub is another one.
# The repositories this machine is set to maintain itself, up to four by name. True of a first pairing, of pairing again with the same hub, which may grant it already, and of a new hub while the machine still maintains nothing after it left another.
# $names (text): repository aliases joined by commas.
cli-pair-summary-pauses = Once paired, this { -machine } maintains { $names } only while the { -hub } grants it, which the { -hub } does only for a { -machine } a person approved there and a { -repository } this { -machine }'s report names.
# The same when this machine maintains more repositories than are named.
# $names (text): repository aliases joined by commas.
# $more (count): how many more repositories.
cli-pair-summary-pauses-more = { $more ->
    [one] Once paired, this { -machine } maintains { $names } and { $more } more { -repository } only while the { -hub } grants it, which the { -hub } does only for a { -machine } a person approved there and a { -repository } this { -machine }'s report names.
   *[other] Once paired, this { -machine } maintains { $names } and { $more } more repositories only while the { -hub } grants it, which the { -hub } does only for a { -machine } a person approved there and a { -repository } this { -machine }'s report names.
  }
# Said when this machine is set to maintain no repository itself.
cli-pair-summary-pauses-none = This { -machine } maintains no { -repository } itself, so pairing pauses no maintenance on it.
# What the hub may do on this machine while it is approved there, when nobody is asked: `--hub-commands` or `--yes` settled it. The hub may have approved it already (#2220).
# `--hub-commands=false` is typed as it is: keep it a string literal.
cli-pair-summary-commands-on = While this { -machine } is approved on the { -hub }, the { -hub } can run and cancel its backups and read their run logs. To prevent that, pair with { "--hub-commands=false" }.
# Said when this machine will refuse its hub's commands, and nobody is asked.
cli-pair-summary-commands-off = This { -machine } refuses the { -hub }'s commands.
# Said instead of either when the person is asked after they confirm the pairing: cli-pair-commands-ask-on or cli-pair-commands-ask-off.
cli-pair-summary-commands-asked = Once you confirm the pairing, you choose whether the { -hub } can run and cancel this { -machine }'s backups and read their run logs while this { -machine } is approved there.
# The repositories this machine's report to the hub leaves out, up to four by name: the hub knows of none of them, so it grants none.
# $names (text): repository aliases joined by commas.
cli-pair-summary-left-out = This { -machine } leaves { $names } out of its report to the { -hub }. The { -hub } grants no maintenance of a { -repository } while it is left out.
# The same when more repositories are left out than are named.
# $names (text): repository aliases joined by commas.
# $more (count): how many more repositories are left out.
cli-pair-summary-left-out-more = { $more ->
    [one] This { -machine } leaves { $names } and { $more } more { -repository } out of its report to the { -hub }. The { -hub } grants no maintenance of a { -repository } while it is left out.
   *[other] This { -machine } leaves { $names } and { $more } more repositories out of its report to the { -hub }. The { -hub } grants no maintenance of a { -repository } while it is left out.
  }
# Said when the report to the hub leaves nothing out.
cli-pair-summary-left-out-none = This { -machine } leaves no { -repository } out of its report to the { -hub }.

# `pair` asks before it sends anything. Printed without the program's name, and the answer follows on the same line.
# `[y/N]` is what the person types to answer, and only `y` or `Y` says yes: keep it a string literal.
cli-pair-confirm = Pair? { "[y/N]" }

# Whether the hub may run commands on this machine (#2220), asked after the person confirmed the pairing. Printed without the program's name, and the answer follows on the same line.
# `[Y/n]` is what the person types to answer, and an empty answer is yes: keep it a string literal.
cli-pair-commands-ask-on = Let this { -hub } run and cancel backups on this { -machine } and read their run logs? { "[Y/n]" }
# The same when `allow-hub-commands` is off: an empty answer is no.
cli-pair-commands-ask-off = Let this { -hub } run and cancel backups on this { -machine } and read their run logs? { "[y/N]" }

# The person didn't answer y.
cli-pair-not-confirmed = Not paired: nothing was sent.

# Said after the pairing, when the hub was to run commands here but the key file that keeps that has no room left (#2220). The machine then refuses the hub's commands.
# `hub-pin` is the file's name: keep it a string literal.
cli-pair-consent-not-kept = This { -machine } paired, but its { "hub-pin" } file has no room to keep that the { -hub } can run and cancel its backups and read their run logs, so this { -machine } refuses the { -hub }'s commands.
# What `pair <address> --hub-commands` says once this machine keeps the answer.
cli-pair-commands-allowed = While this { -machine } is approved on the { -hub }, the { -hub } can now run and cancel its backups and read their run logs.
# What `pair <address> --hub-commands=false` says once this machine keeps the answer.
cli-pair-commands-refused = This { -machine } now refuses the { -hub }'s commands.
# Why `pair <address> --hub-commands` kept no answer, when the key file that keeps it has no room left.
# `hub-pin` is the file's name: keep it a string literal.
cli-pair-commands-no-room = This { -machine }'s { "hub-pin" } file has no room to keep that the { -hub } can run and cancel its backups and read their run logs.
# Said after why, when `pair <address> --hub-commands` or `--hub-commands=false` didn't keep the answer, the address kept or not.
cli-pair-commands-not-kept = What the { -hub } can do on this { -machine } is as it was.

# Standard input is the token, so nobody can answer the question.
# `--yes` is typed as it is: keep it a string literal.
cli-pair-no-terminal = No terminal to ask on. Compare the { -hub } key above with the { -hub }'s own screen, then run again with { "--yes" }.

# The hub took the pairing and holds the machine pending until a person approves it there.
# $fingerprint (text): this machine's own key's fingerprint, to compare on the hub.
cli-pair-pending = Paired. The { -hub } holds this machine pending until someone approves it there. This machine's key: { $fingerprint }. Compare it with the { -hub }'s screen.

# `ladderback pair` paired a machine the { -hub } already holds under another hostname than the one asked for this time. A pending machine can't rename itself, so the { -hub } keeps the first hostname.
# $held (text): the hostname the { -hub } holds this machine under. It came from the { -hub }, so it is shown escaped.
# $asked (text): the hostname this pairing asked for.
# $fingerprint (text): this machine's own key's fingerprint, to compare on the { -hub }.
cli-pair-pending-held = Paired. The { -hub } holds this { -machine } pending until someone approves it there, under the hostname { $held } and not { $asked }: the { -hub } keeps the hostname a { -machine } first paired under. This { -machine }'s key: { $fingerprint }. Compare it with the { -hub }'s screen.

# `ladderback pair` paired again a machine the { -hub } holds approved already, as when the machine lost its pin: it needs no approval.
# $fingerprint (text): this machine's own key's fingerprint.
cli-pair-approved = Paired. The { -hub } approved this { -machine } already, so it needs no approval there. This { -machine }'s key: { $fingerprint }.

# `ladderback pair` paired again a machine the { -hub } holds approved already, under another hostname than the one asked for this time. The { -hub } keeps the first hostname.
# $held (text): the hostname the { -hub } holds this machine under. It came from the { -hub }, so it is shown escaped.
# $asked (text): the hostname this pairing asked for.
# $fingerprint (text): this machine's own key's fingerprint.
cli-pair-approved-held = Paired. The { -hub } approved this { -machine } already, so it needs no approval there, and holds it under the hostname { $held } and not { $asked }: the { -hub } keeps the hostname a { -machine } first paired under. This { -machine }'s key: { $fingerprint }.

# `ladderback pair` sent nothing: the line before it says why this
# machine's config.toml can't be used, and without it the command can't
# tell whether the machine serves as a hub, which pairs with no other hub.
# The file name and the command are typed as they are: keep them string
# literals.
cli-pair-config-unusable = Nothing was sent to the { -hub }: { "ladderback pair" } can't tell whether this { -machine } serves as a { -hub }, which can't be paired with another { -hub }, while its { "config.toml" } can't be used. Mend { "config.toml" }, then pair again.

# `ladderback pair <address>` on a machine that paired: the hub proved the
# key the machine pinned at the address the person gave, so the machine
# keeps it. The hub's own answer follows on its own line.
# $address (text): the address the person gave.
cli-pair-address-kept = The { -hub } proved the key this { -machine } pinned at { $address }. This { -machine } reaches it there from now on, and still tries the address in its token when that one doesn't answer.

# `ladderback pair <address>` on a machine that paired: the connection at the
# address failed, said on the line before, and the machine kept nothing of it.
cli-pair-address-not-kept = This { -machine } kept the { -hub } addresses it had.

# `ladderback hub-status` on a machine with no hub pin or no machine key.
# `ladderback pair` is a command: keep it a string literal.
cli-hub-status-not-paired = This machine isn't paired with a { -hub }. Pair it with { "ladderback pair" } and a token made on the { -hub }.

# `ladderback hub-status --hostname`, said before it connects, on a machine
# whose hub pin keeps the name it paired under: that name goes in its place.
# $asked (text): the name given with --hostname, as it was typed.
# $paired (text): the name the machine paired under.
# `--hostname` is typed as it is: keep it a string literal.
cli-hub-status-hostname-set-aside = This { -machine } connects under { $paired }, the name it paired under, not { $asked }: { "--hostname" } names only a { -machine } paired before it kept that name.

# `ladderback hub-status`: the hub proved itself and holds this machine
# waiting until a person approves it there.
# $fingerprint (text): this machine's own key's fingerprint, to compare on the hub.
cli-hub-status-pending = Connected. The { -hub } holds this machine waiting for approval: someone has to approve it there. This machine's key: { $fingerprint }. Compare it with the { -hub }'s screen.

# `ladderback hub-status`: the hub proved itself and a person approved this
# machine there.
cli-hub-status-approved = Connected. The { -hub } approved this machine.

# `ladderback hub-status`: the hub didn't prove the key this machine pinned
# at pairing, so the machine sent it no proof. Pairing's own messages say to
# pair again, which `ladderback pair` refuses while the machine holds a pin.
# $address (text): the hub address this machine pinned.
# `ladderback unpair` is the command, typed as it is: keep it a string literal.
cli-hub-status-hub-unproved = The { -hub } at { $address } didn't prove the key this machine pinned when it paired, so this machine sent it nothing and keeps backing up on its own. Don't pair again yet. Check the address with whoever runs the { -hub }. If they reset or reinstalled it on purpose, stop this machine's daemon and run { "ladderback unpair" } to leave the old { -hub }, then pair with a token made on the new one; if they didn't, someone may be posing as the { -hub }.

# `ladderback unpair` on a machine with no hub pin: there is no hub to leave.
cli-unpair-not-paired = This { -machine } isn't paired with a { -hub }, so there is none to leave. It maintains its own repositories.

# `ladderback unpair` while the machine's daemon holds the data folder: the daemon holds the hub's leases, so it must stop first.
# $path (text): the data folder. It is shown as it is.
# `ladderback unpair` is the command, typed as it is: keep it a string literal.
cli-unpair-daemon-running = This { -machine }'s daemon is running on the data folder { $path }, and it holds the { -hub }'s leases. Stop the daemon, run { "ladderback unpair" } again, then start the daemon again as you started it before. Nothing changed.

# `ladderback unpair` names the hub it would leave before it asks.
# $address (text): the hub address this machine pinned.
# $fingerprint (text): the hub key's fingerprint.
cli-unpair-paired = This { -machine } is paired with the { -hub } at { $address }, whose key is { $fingerprint }.

# `ladderback unpair` on a machine whose hub pin is there but can't be read: it still leaves the hub, which it can't name.
cli-unpair-pin-unreadable = This { -machine } is paired with a { -hub }, but the file that names it can't be read.

# `ladderback unpair` kept the hold after leaving, then failed before it forgot the hub's pin: the machine is held, and still paired, until unpair runs again (#2078).
# $until (time): when the hold ends, in the person's zone.
# $offset (text): that zone's offset from UTC at that time, as -05:00.
# $detail (text): what failed, as the system said it.
# `ladderback unpair` is the command, typed as it is: keep it a string literal.
cli-unpair-held-still-paired = This { -machine } maintains nothing until { DATETIME($until, dateStyle: "long", timeStyle: "short") } ({ $offset }), but it couldn't finish leaving its { -hub }, so it is still paired with it: { $detail }. Run { "ladderback unpair" } again.

# `unpair` asks before it changes anything. Printed without the program's name, and the answer follows on the same line.
# `[y/N]` is what the person types to answer, and only `y` or `Y` says yes: keep it a string literal.
cli-unpair-confirm = Leave that { -hub }? This { -machine } drops the leases it holds from it and the reports that { -hub } hasn't acknowledged, and maintains nothing for 7 days and an hour, until every lease that { -hub } granted has run out. { "[y/N]" }

# The person answered anything but `y` to `cli-unpair-confirm`.
cli-unpair-declined = Not unpaired: this { -machine } is still paired with the { -hub }, and nothing changed.

# Standard input isn't a terminal and `--yes` wasn't given, so the machine didn't leave its hub.
# `ladderback unpair --yes` is the command, typed as it is: keep it a string literal.
cli-unpair-no-terminal = No terminal to ask on, so this { -machine } is still paired with the { -hub }, and nothing changed. To leave it, run { "ladderback unpair --yes" }.

# `ladderback unpair` dropped the hub's leases, kept the hold after leaving and forgot its pin. The machine maintains nothing, on any repository, until every lease that hub could have granted any machine has run out (decision 213).
# $fingerprint (text): the key fingerprint of the hub the machine left.
# $until (time): when the hold ends, 7 days and an hour after the machine left, in the person's zone.
# $offset (text): that zone's offset from UTC at that time, as -05:00.
# `ladderback old-hub-gone` is the command, typed as it is: keep it a string literal.
# `ladderback pair` is the command, typed as it is: keep it a string literal.
cli-unpair-done = This { -machine } left the { -hub } whose key is { $fingerprint } and maintains nothing until { DATETIME($until, dateStyle: "long", timeStyle: "short") } ({ $offset }), when its hold ends; then each repository is maintained as its setting asks again, under a lease from a { -hub } where it needs one. If that { -hub } still runs, remove this { -machine } in the Machines tab of its Settings page. If that { -hub } is gone for good and no other { -machine } still maintains under its leases, run { "ladderback old-hub-gone" } to maintain again now. To pair with a { -hub }, run { "ladderback pair" } with a token made on it.

# `ladderback unpair` dropped the hub's leases, kept the hold after leaving and forgot a pin it couldn't read (decision 213).
# $until (time): when the hold ends, 7 days and an hour after the machine left, in the person's zone.
# $offset (text): that zone's offset from UTC at that time, as -05:00.
# `ladderback old-hub-gone` is the command, typed as it is: keep it a string literal.
# `ladderback pair` is the command, typed as it is: keep it a string literal.
cli-unpair-done-unnamed = This { -machine } left its { -hub } and maintains nothing until { DATETIME($until, dateStyle: "long", timeStyle: "short") } ({ $offset }), when its hold ends; then each repository is maintained as its setting asks again, under a lease from a { -hub } where it needs one. If that { -hub } still runs, remove this { -machine } in the Machines tab of its Settings page. If that { -hub } is gone for good and no other { -machine } still maintains under its leases, run { "ladderback old-hub-gone" } to maintain again now. To pair with a { -hub }, run { "ladderback pair" } with a token made on it.

# `ladderback old-hub-gone` while the machine's daemon holds the data folder: the daemon holds the hold after leaving, so it must stop first (#2078).
# $path (text): the data folder.
# `ladderback old-hub-gone` is the command, typed as it is: keep it a string literal.
cli-old-hub-gone-daemon-running = This { -machine }'s daemon is running on the data folder { $path }. Stop the daemon, run { "ladderback old-hub-gone" } again, then start the daemon again as you started it before. Nothing changed.

# `ladderback old-hub-gone` on a machine that never left a hub, or whose hold after leaving was already gone: there is nothing to end, and nothing was kept.
cli-old-hub-gone-not-held = This { -machine } isn't held after leaving a { -hub }, so there is nothing to end. Nothing changed.

# `ladderback old-hub-gone` on a machine whose hold after leaving ran out already: it maintains again, and nothing was kept.
# $until (time): when the hold ran out, in the person's zone.
# $offset (text): that zone's offset from UTC at that time, as -05:00.
cli-old-hub-gone-ran-out = This { -machine }'s hold after leaving its { -hub } ran out on { DATETIME($until, dateStyle: "long", timeStyle: "short") } ({ $offset }), so it maintains again, and there is nothing to end. Nothing changed.

# `ladderback old-hub-gone` once its person already said the hub it left is gone: the first statement is kept, and nothing changed.
# $stated (time): when the person said so, in the person's zone.
# $offset (text): that zone's offset from UTC at that time, as -05:00.
cli-old-hub-gone-already = This { -machine }'s person already said, on { DATETIME($stated, dateStyle: "long", timeStyle: "short") } ({ $offset }), that the { -hub } it left is gone, which ended its hold. Nothing changed.

# `ladderback old-hub-gone` on a machine that still pins the hub its hold names: unpair kept the hold but didn't finish, so it runs again first.
# $fingerprint (text): the key fingerprint of that hub.
# `ladderback unpair` is the command, typed as it is: keep it a string literal.
cli-old-hub-gone-still-paired = This { -machine } is still paired with the { -hub } whose key is { $fingerprint }, one it left: it didn't finish leaving it. Run { "ladderback unpair" } again first. Nothing changed.

# `ladderback old-hub-gone` on a machine whose hold after leaving can't be read while it still pins a hub, which may be the one it left: unpair replaces the hold, naming no hub, and then the command can end it (#2078).
# $fingerprint (text): the key fingerprint of the hub the machine pins.
# `ladderback unpair` and `ladderback old-hub-gone` are commands, typed as they are: keep them string literals.
cli-old-hub-gone-hold-unreadable-paired = This { -machine } is held after leaving a { -hub }, but it can't read which, and it is still paired with the { -hub } whose key is { $fingerprint }, which may be the one it left. Run { "ladderback unpair" }, then { "ladderback old-hub-gone" } again. Nothing changed.

# `ladderback old-hub-gone` on a machine whose hub pin is there but can't be read, so it can't tell whether it still pins the hub its hold names.
# `ladderback unpair` is the command, typed as it is: keep it a string literal.
cli-old-hub-gone-pin-unreadable = This { -machine } keeps a file that names a { -hub }, but it can't be read, so it can't tell whether the { -machine } is still paired with the { -hub } it left. Run { "ladderback unpair" } again first. Nothing changed.

# `ladderback old-hub-gone` can't read whether its person already said the hub it left is gone.
cli-old-hub-gone-unreadable = This { -machine } can't read whether its person already said the { -hub } it left is gone. Check that its data folder can be read. Nothing changed.

# `ladderback old-hub-gone` names the hold it would end before it asks.
# $fingerprint (text): the key fingerprint of the hub the machine left.
# $until (time): when the hold would run out, in the person's zone.
# $offset (text): that zone's offset from UTC at that time, as -05:00.
cli-old-hub-gone-held = This { -machine } left the { -hub } whose key is { $fingerprint }, and maintains nothing until { DATETIME($until, dateStyle: "long", timeStyle: "short") } ({ $offset }), when every lease that { -hub } granted has run out.

# `ladderback old-hub-gone` names the hold it would end before it asks, when the hold names no hub: the machine couldn't read its pin as it left, or it left more than one hub since the hold began (#2078).
# $left (time): when the hold began, as the machine left the first of those hubs, in the person's zone.
# $left_offset (text): that zone's offset from UTC at that time, as -05:00.
# $until (time): when the hold would run out, in the person's zone.
# $offset (text): that zone's offset from UTC at that time, as -05:00.
cli-old-hub-gone-held-unnamed = This { -machine } left one or more { -hub }s it can't name since { DATETIME($left, dateStyle: "long", timeStyle: "short") } ({ $left_offset }), and maintains nothing until { DATETIME($until, dateStyle: "long", timeStyle: "short") } ({ $offset }), when every lease those { -hub }s granted has run out.

# `ladderback old-hub-gone` before it asks, when the hold after leaving can't be read.
cli-old-hub-gone-hold-unreadable = This { -machine } is held after leaving a { -hub }, but it can't read which, or until when.

# `old-hub-gone` asks before it changes anything: what the person vouches for (#2078). Printed without the program's name, and the answer follows on the same line.
cli-old-hub-gone-confirm = Is the { -hub } it left gone for good, and does no other { -machine } still maintain under its leases? That is so when it was lost 7 days and an hour ago or more, when every other { -machine } paired with it has left it too, or when this { -machine } shares no { -repository } with them. If so, this { -machine } maintains again now; it keeps that you said so, and tells the next { -hub } it pairs with. { "[y/N]" }

# `old-hub-gone` asks before it ends a hold that names no hub: the person vouches for every hub the machine left since the hold began, as `cli-old-hub-gone-held-unnamed` says (#2078). Printed without the program's name, and the answer follows on the same line.
cli-old-hub-gone-confirm-unnamed = Is every { -hub } it left since then gone for good, and does no other { -machine } still maintain under their leases? That is so for each { -hub } when it was lost 7 days and an hour ago or more, when every other { -machine } paired with it has left it too, or when this { -machine } shares no { -repository } with them. If so, this { -machine } maintains again now; it keeps that you said so, and tells the next { -hub } it pairs with. { "[y/N]" }

# `old-hub-gone` asks before it ends a hold it can't read: the hold may cover every hub the machine left, and when it began is unknown, so the person vouches for each of them (#2078). Printed without the program's name, and the answer follows on the same line.
cli-old-hub-gone-confirm-unreadable = Is every { -hub } it has left gone for good, and does no other { -machine } still maintain under their leases? That is so for each { -hub } when it was lost 7 days and an hour ago or more, when every other { -machine } paired with it has left it too, or when this { -machine } shares no { -repository } with them. If so, this { -machine } maintains again now; it keeps that you said so, and tells the next { -hub } it pairs with. { "[y/N]" }

# The person answered anything but `y` to `cli-old-hub-gone-confirm`, `cli-old-hub-gone-confirm-unnamed` or `cli-old-hub-gone-confirm-unreadable`.
cli-old-hub-gone-declined = Not ended: this { -machine } is still held, and nothing changed.

# `ladderback old-hub-gone` with no terminal to ask on and no --yes.
# `ladderback old-hub-gone --yes` is the command, typed as it is: keep it a string literal.
cli-old-hub-gone-no-terminal = No terminal to ask on, so this { -machine } is still held, and nothing changed. To end its hold, run { "ladderback old-hub-gone --yes" }.

# `ladderback old-hub-gone` ended the hold after leaving and kept the person's statement, naming the hub (decision 213, #2078).
# $fingerprint (text): the key fingerprint of the hub the machine left.
# $until (time): when the hold would have run out, in the person's zone.
# $offset (text): that zone's offset from UTC at that time, as -05:00.
# `ladderback pair` is the command, typed as it is: keep it a string literal.
cli-old-hub-gone-done = This { -machine } no longer waits on the { -hub } whose key is { $fingerprint }, whose hold would have run until { DATETIME($until, dateStyle: "long", timeStyle: "short") } ({ $offset }): each repository is maintained as its setting asks again. It keeps that you said that { -hub } is gone, and tells the next { -hub } it pairs with. If that { -hub } still runs after all, pair with it again with { "ladderback pair" }.

# `ladderback old-hub-gone` ended a hold that named no hub, as the machine couldn't read its pin when it left or left more than one hub since it began, and kept the person's statement.
# $until (time): when the hold would have run out, in the person's zone.
# $offset (text): that zone's offset from UTC at that time, as -05:00.
cli-old-hub-gone-done-unnamed = This { -machine } no longer waits on the { -hub }s it left, whose hold would have run until { DATETIME($until, dateStyle: "long", timeStyle: "short") } ({ $offset }): each repository is maintained as its setting asks again. It keeps that you said they are gone, and tells the next { -hub } it pairs with.

# `ladderback old-hub-gone` ended a hold it couldn't read, and kept the person's statement, naming no hub and no end.
cli-old-hub-gone-done-hold-unreadable = This { -machine } no longer waits on the { -hub } it left: each repository is maintained as its setting asks again. It keeps that you said that { -hub } is gone, and tells the next { -hub } it pairs with.

## The help (`--help`): what the program, each command and each option does.
## `clap` prints each description after the names a person types, and its
## placeholders for a value (`<MINUTES>`, `<NAME>`) stay English. A command's
## ID is `cli-help-` and its name (`cli-help-mcp-call` for `mcp call`), and an
## option's adds the option's name (`cli-help-serve-listen`). The
## descriptions of `install-service`, `remove-service`, `check-keyring` and
## `mcp` are with their commands' messages.

# What `ladderback` is, at the top of `ladderback --help`. "rustic" is the backup program's name, written in lowercase.
cli-help = Self-hosted backup manager for rustic

# What `--plain`, an option of every command, does.
cli-help-plain = Print plain text: no color, and nothing drawn over what is already printed

# What `serve` does.
cli-help-serve = Run { -brand-name } on this { -machine } and serve its web UI

# What `serve --listen` does. `--allowed-host`, `listen`, `[serve]`, `config.toml` and `127.0.0.1:9898` are typed as they are: keep them string literals.
cli-help-serve-listen = Address to listen on, in place of { "listen" } in the { "[serve]" } table of { "config.toml" }; without either, { "127.0.0.1:9898" }. Beyond loopback only with an { "--allowed-host" }; with sign-in off it then warns that anyone who can reach the address can use it. Port 0 picks a free port; the address in use is printed on startup

# What `serve --allowed-host` takes. "Host" is the name of the header a browser sends: keep it a string literal. `allowed-hosts`, `[serve]` and `config.toml` are typed as they are: keep them string literals.
cli-help-serve-allowed-host = A host name or address, without a port, that the web UI answers to besides loopback addresses, such as the name a reverse proxy forwards with the browser's { "Host" } (repeatable; in place of { "allowed-hosts" } in the { "[serve]" } table of { "config.toml" })

# What `serve --service-managed` is for. `install-service` is the command, typed as it is: keep it a string literal. "Settings" is the web UI's page of that name.
cli-help-serve-service-managed = Set by the service files { "install-service" } writes: a service manager runs { -brand-name } and starts it again when it exits with the restart status, so Settings offers a restart

# What `serve --hub` does. `/sync/`, `--hub=false`, `hub`, `[serve]` and `config.toml` are typed as they are: keep them string literals.
cli-help-serve-hub = Serve the { -hub }'s routes for paired { -machine(form: "other") } under { "/sync/" } as well, so that other { -machine(form: "other") } can pair with this one. This flag replaces { "hub" } in the { "[serve]" } table of { "config.toml" }; { "--hub=false" } turns hub mode off once no { -machine } is paired

# What `import-profile` does.
cli-help-import-profile = Add the { -repository } and the plans of a rustic profile to the configuration

# The file `import-profile` reads. "TOML" is the file format's name.
cli-help-import-profile-file = The rustic profile, a { "TOML" } file

# What `import-profile --repo-name` names.
cli-help-import-profile-repo-name = The name the { -repository } gets in the configuration; the profile's file name, as a slug, when it is left out

# What `import-profile --json` prints instead of sentences.
cli-help-import-profile-json = Print one { "JSON" } document on standard output, for a script to read, instead of sentences: the { -repository } and the plans that were added, or the code of the refusal

# What `import-profile --yes` does.
cli-help-import-profile-yes = Import the commands the profile runs (its hooks, the password's command, an option rustic runs as a command) without asking. Without it they are listed and confirmed at a terminal, and anywhere else nothing is imported

# What `export-profile` does.
cli-help-export-profile = Write a plan as a rustic profile on stdout

# What `export-profile --plan` takes.
cli-help-export-profile-plan = The ID of the plan to export

# What `set-password` does.
cli-help-set-password = Set the admin password, which turns sign-in on, and end every session. It is typed twice at a terminal, without being shown, or read as one line of standard input; never given as an argument

# What `pairing-token` does.
cli-help-pairing-token = Make a one-time pairing token for a { -machine }, list or revoke the unused ones, list and approve the { -machine(form: "other") } waiting for approval, or forget the computer the { -hub } took for a { -machine }. Run it while the daemon is stopped

# What `pairing-token --forget-computer` takes: the way back for a machine the hub refused because it took another computer under its machine ID first.
cli-help-pairing-token-forget-computer = Forget the computer the { -hub } took for the { -machine } with this hostname, so the next computer to connect as it is taken. Stop the other computer first, or give it a new machine ID

# What `pairing-token --address` takes. The address is an example, typed as it is: keep it a string literal.
cli-help-pairing-token-address = The { -hub }'s address as { -machine(form: "other") } reach it, such as { "https://hub.example" }

# What `pairing-token --certificate-authority` does. `https://` is typed as it is: keep it a string literal.
cli-help-pairing-token-certificate-authority = The { "https://" } address is a proxy's, whose certificate a certificate authority signed: the token pins no certificate

# What `pairing-token --ttl` takes.
cli-help-pairing-token-ttl = How long the token lives, in minutes: 5 to 1440, 15 by default

# What `pairing-token --list` does.
cli-help-pairing-token-list = List the unused tokens by token ID, with when each lapses

# What `pairing-token --pending` does.
cli-help-pairing-token-pending = List the { -machine(form: "other") } waiting for approval, with each one's ID and key fingerprint

# What `pairing-token --approve` takes.
cli-help-pairing-token-approve = Approve the { -machine } with this hostname, after showing its key fingerprint to compare with that { -machine }'s own screen

# What `pairing-token --yes` does.
cli-help-pairing-token-yes = Approve without asking. Without it the { -machine } is approved only once confirmed at a terminal, and anywhere else nothing is approved

# What `pairing-token --revoke` does.
cli-help-pairing-token-revoke = Revoke the unused token with this token ID

# What `pair` does.
cli-help-pair = Pair this { -machine } with a { -hub }. The token is pasted at the prompt, without being shown, or read as standard input; never given as an argument

# The address `pair` takes.
cli-help-pair-address = The { -hub }'s address, when this { -machine } reaches it another way than the token's. On a { -machine } that paired, the { -hub }'s new address, which needs no token

# What `pair --hostname` does. `[agent] hostname` is a config.toml setting, typed as it is: keep it a string literal.
cli-help-pair-hostname = Pair under this hostname instead of the configured { "[agent] hostname" } or the computer's name

# What `pair --yes` does.
cli-help-pair-yes = Pair without asking, when standard input is the token
# What `pair --hub-commands` does. `false`, `--yes` and `allow-hub-commands` are typed as they are: keep them string literals.
cli-help-pair-hub-commands = Let the { -hub } run and cancel backups on this { -machine } and read their run logs, or with { "false" } refuse its commands; without it, pairing with a token asks, or with { "--yes" } takes the answer of { "allow-hub-commands" }

# What `hub-status` does.
cli-help-hub-status = Check this { -machine }'s link to the { -hub } it paired with: connect, prove who it is, and say whether the { -hub } holds it waiting for approval or has approved it

# What `hub-status --hostname` does. `pair` is the command, typed as it is: keep it a string literal.
cli-help-hub-status-hostname = Connect under this hostname, as { "pair" } takes it, when this { -machine } keeps no name it paired under; one it keeps goes first

# What `unpair` does.
cli-help-unpair = Leave the { -hub } this { -machine } is paired with, while its daemon is stopped: drop the leases it holds from the { -hub } and forget the { -hub }'s key; it maintains nothing for 7 days and an hour, until every lease that { -hub } granted has run out

# What `unpair --yes` does.
cli-help-unpair-yes = Leave without asking, as when there is no terminal to ask on

# What `old-hub-gone` does.
cli-help-old-hub-gone = Say the { -hub } this { -machine } left is gone for good, while its daemon is stopped: end its hold after leaving, so it maintains again now, and keep that you said so

# What `old-hub-gone --yes` does.
cli-help-old-hub-gone-yes = End the hold without asking, as when there is no terminal to ask on

# What `recovery-kit` does. The Recovery Kit holds the hub's recovery seed, its root key.
cli-help-recovery-kit = Show this { -hub }'s Recovery Kit, the recovery seed that takes the { -hub } back if its key is lost or leaked, on this terminal or in a new file. Each time it is shown, the { -hub } tells your rules

# What `recovery-kit --out` does.
cli-help-recovery-kit-out = Write the kit to this new file, which only you can read, instead of the terminal

# What `recovery-kit --confirm` does: the person types back one group of the seed, chosen at random, from their copy of the kit, and the hub then deletes its own copy of the seed.
cli-help-recovery-kit-confirm = Confirm that you kept the kit, by typing back the group of its seed this asks for; the { -hub } then deletes its own copy of the seed

# `ladderback hub-recover --help`: what the command does.
# The commands are typed as they are: keep them string literals.
cli-help-hub-recover = Recover this { -hub } with the recovery seed from its Recovery Kit, after its key leaked or was lost: the { -hub } gets a new key and a new Recovery Kit. Run it while the { -hub } is stopped. Type the seed at its prompt, or give it from a file, as { "ladderback hub-recover < seed.txt" }; never on the command line, and not with { "echo" }, which leaves it in the shell's history

# `ladderback hub-recover --help`: what `--out` does.
cli-help-hub-recover-out = Write the new Recovery Kit to this new file, which only you can read, instead of the terminal

# `ladderback hub-recover --help`: what `--yes` does. Asked on another computer than the one the hub's data folder records, and always on an empty data folder. It never confirms the fingerprint.
cli-help-hub-recover-yes = Answer that the old { -hub } is stopped or gone without asking, as when there is no terminal to ask on

# `ladderback hub-recover --help`: what `--number` does. Used only on an empty data folder.
cli-help-hub-recover-number = On an empty data folder, the recovery number the Recovery Kit shows, as when there is no terminal to ask on

# `ladderback hub-recover --help`: what `--fingerprint` does. Used only on an empty data folder; `--yes` doesn't stand in for it.
cli-help-hub-recover-fingerprint = On an empty data folder, the recovery key's fingerprint the Recovery Kit shows, which the seed must match, as when there is no terminal to check it on

# What `mcp --connect` does. The address is the one used when none follows: keep it a string literal.
cli-help-mcp-connect = Drive the running daemon at this address through its API; { "http://127.0.0.1:9898" } when no address follows

# What `mcp --token-file` does. `mcp-token` is a file's name: keep it a string literal.
cli-help-mcp-token-file = Send the { -api-token } this file holds, which only its owner may read; { "mcp-token" } in the configuration folder, if it is there, when no file is named. Only to an { "https" } address or this computer

# What `mcp --headless` does.
cli-help-mcp-headless = Run a session of its own on { -brand-name }'s folders, without a daemon: refused while a daemon or another session uses them

# What `mcp --scratch` does.
cli-help-mcp-scratch = Run a session of its own in a new private folder, seeded with a plan over a few generated files, and delete the folder at the end

# What `mcp call` does.
cli-help-mcp-call = Call tools once, without a client, printing each call's result or refusal as one { "JSON" } line on standard output

# The tool `mcp call` calls. `status` and `list_plans` are tools' names: keep them string literals.
cli-help-mcp-call-tool = The tool to call, such as { "status" } or { "list_plans" }

# The arguments `mcp call` gives the tool. `NAME=VALUE`, `true` and `false` are typed as they are: keep them string literals.
cli-help-mcp-call-words = The tool's arguments, each { "NAME=VALUE" }: a value is a number or { "true" } or { "false" } where the tool's argument is one, and text otherwise

# What `mcp call --args` takes. `NAME=VALUE` is typed as it is: keep it a string literal.
cli-help-mcp-call-args = The tool's arguments as one { "JSON" } object, instead of { "NAME=VALUE" }

# What `mcp call --script` does. The JSON object and `-` are typed as they are: keep them string literals.
cli-help-mcp-call-script = Run the calls a file holds, one { "JSON" } object to a line, each { "{\"tool\": …, \"arguments\": {…}}" }, in one session; { "-" } reads them from standard input, each answered before the next is read

# What `mcp call --keep-going` does.
cli-help-mcp-call-keep-going = Run the rest of the script after a call fails

# What `mcp call --connect` does. The address is the one used without a mode: keep it a string literal.
cli-help-mcp-call-connect = Drive the running daemon at this address through its API; without a mode, the one at { "http://127.0.0.1:9898" }

# What `mcp call --token-file` does. `mcp-token` is a file's name: keep it a string literal.
cli-help-mcp-call-token-file = Send the { -api-token } this file holds, which only its owner may read; { "mcp-token" } in the configuration folder, if it is there, when no file is named. Only to an { "https" } address or this computer

# What `mcp call --headless` does.
cli-help-mcp-call-headless = Run a session of its own on { -brand-name }'s folders, without a daemon: refused while a daemon or another session uses them. The session ends with the last call, and a backup still running ends with it

# What `mcp call --scratch` does.
cli-help-mcp-call-scratch = Run a session of its own in a new private folder, seeded with a plan over a few generated files, and delete the folder at the end, when a backup still running ends too
