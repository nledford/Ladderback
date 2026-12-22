# Running as a service

[Install](install.md#start-ladderback) starts Ladderback with `ladderback install-service`. This page says what that service is, how it restarts and stops, how to run Ladderback in a terminal instead, how to give the service a proxy, and what macOS's keychain and code signing ask of an update.

## Running it in a terminal

`ladderback serve` runs Ladderback until you stop it, and prints the address it listens on, `listening on http://127.0.0.1:9898`; `--listen` picks another address or port (beyond loopback only with `--allowed-host`; [Remote access](remote-access.md) has the details). Its configuration and data live in your platform's config and data folders, which [Install](install.md#where-ladderback-keeps-your-files) lists; `LADDERBACK_CONFIG_DIR`, `LADDERBACK_DATA_DIR` and `LADDERBACK_CACHE_DIR` move them, for a second `ladderback serve` beside the service ([technical design §4.2](https://github.com/nledford/Ladderback/blob/main/docs/design/components/daemon.md#42-daemon-agent), "Config").

## The service

To run it in the background instead, from each login on, run `ladderback install-service` as yourself, not under `sudo`. On Linux it writes a systemd user unit and has systemd start it; on macOS it writes a launchd agent, which logs to `~/Library/Logs/ladderback.log`. The service runs `ladderback serve --service-managed`, so it listens on `http://127.0.0.1:9898`, and Settings can restart it. On Linux a user's services stop when the user logs out, and unless you already linger the command says to run `loginctl enable-linger` to keep it running. A service that lingers starts before you log in, when it can't read a password in the keyring yet, so the command says so too when a repository keeps its password there, and suggests a [password file](secrets.md) instead.

**Restart Ladderback** in Settings restarts the service, now or once the running operations finish, and the page reloads once it is back (systemd waits 10 seconds before it starts the service again). A service installed by an earlier version can't be restarted from there: run `ladderback install-service` again first.

If the service stops without its service manager asking it to, after a crash or a `kill` from another program, the manager starts it again: systemd after 10 seconds, launchd within 10 seconds. So a `kill` doesn't stop it, nor free its data folder for another `ladderback serve`. To stop it until your next login, run `systemctl --user stop ladderback` on Linux or `launchctl bootout gui/$(id -u)/io.github.nledford.ladderback` on macOS. A service installed by an earlier version stays stopped after another program's `kill`: run `ladderback install-service` again.

On Linux, systemd also restarts a service whose scheduler stopped, so that it would start no backup while the service still runs. The service tells systemd it is ready once its scheduler first runs, and then that it is alive every 15 seconds while its scheduler runs. When the scheduler hasn't run for 5 and a half minutes, it stops telling, and 90 seconds later systemd stops it in order and starts it again. Until its scheduler first runs, which can wait a few minutes for the keyring service or the network, `systemctl --user status ladderback` shows it `activating`; one that hasn't run within 15 minutes hung, and systemd restarts it.

launchd on macOS has no such watchdog, so there it keeps running. A service installed by an earlier version has no watchdog: run `ladderback install-service` again. A machine paired with a hub shows offline there once its scheduler hasn't run for 5 and a half minutes ([The hub's dashboard](hub-dashboard.md#online-and-offline)).

If you go back to an older version, run that version's `ladderback install-service` at once: it can't tell this version's service it is ready, so until then systemd restarts it every 15 minutes.

Only one Ladderback at a time can use your data folder. If a `ladderback serve` you started in a terminal is still running when you install the service, `install-service` installs it all the same, and says which process holds the data folder: the service can't start until that process stops, and its manager tries again every 10 seconds. Stop the one in the terminal (Ctrl-C), and the service takes over.

## Behind a proxy

Ladderback reaches cloud repositories, notification services and the update check through the proxy the standard variables name, never your system's proxy settings: `HTTPS_PROXY`, `HTTP_PROXY` and `ALL_PROXY`, with `NO_PROXY` for the hosts it reaches directly, in upper or lower case. Set `HTTPS_PROXY` rather than `ALL_PROXY` alone: rclone, which reaches some repositories, reads only the other three. `ladderback serve` in a terminal takes them from your shell. The service doesn't: `install-service` writes nothing of your environment into the service file, so that no secret lands in it, and writes the file afresh each time it runs. On a machine that reaches the internet only through a proxy, give the variables to the service manager instead, in a place `install-service` leaves alone, as below.

### Linux

Run `systemctl --user edit ladderback`. It opens an editor on an override file for the service: type the variables between the two comment lines at the top and save, then restart the service without waiting for its scheduler's first run.

```ini
[Service]
Environment=HTTPS_PROXY=http://proxy.example.com:3128
Environment=HTTP_PROXY=http://proxy.example.com:3128
Environment=NO_PROXY=localhost,127.0.0.1,nas.example.com
```

```sh
systemctl --user restart --no-block ladderback
```

systemd keeps the override in `~/.config/systemd/user/ladderback.service.d/override.conf`, and `install-service` leaves it there, so it outlasts updates; `remove-service` leaves it too. `systemctl --user show -p Environment ladderback` lists the variables the service starts with; the running process itself keeps its environment from being read under `/proc`, even by you. `systemctl --user revert ladderback` removes the override; restart the service after that too.

### macOS

`install-service` writes the launchd agent's file afresh each time, so a variable written into it lasts only until the next `install-service`. Set the variables in launchd instead, which hands them to every program it starts for you from then on, Ladderback included, then restart the service so it takes them:

```sh
launchctl setenv HTTPS_PROXY 'http://proxy.example.com:3128'
launchctl setenv HTTP_PROXY 'http://proxy.example.com:3128'
launchctl setenv NO_PROXY 'localhost,127.0.0.1,nas.example.com'
launchctl kickstart -k gui/$(id -u)/io.github.nledford.ladderback
```

`kickstart -k` stops a running backup; **Restart Ladderback** in Settings can wait for it instead. The variables outlast `install-service`, a restart from Settings and launchd starting the service again after a crash, but not logging out or restarting the Mac. `launchctl getenv HTTPS_PROXY` prints what launchd holds, and `launchctl print gui/$(id -u)/io.github.nledford.ladderback` lists the variables under `inherited environment`. `launchctl unsetenv HTTPS_PROXY`, then a restart, takes one away.

To set them at each login, add a launch agent of your own that sets them and restarts Ladderback, under a label of yours, such as `~/Library/LaunchAgents/local.proxy-environment.plist`:

```xml
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>Label</key>
	<string>local.proxy-environment</string>
	<key>ProgramArguments</key>
	<array>
		<string>/bin/sh</string>
		<string>-c</string>
		<string>launchctl setenv HTTPS_PROXY 'http://proxy.example.com:3128'; launchctl setenv HTTP_PROXY 'http://proxy.example.com:3128'; launchctl setenv NO_PROXY 'localhost,127.0.0.1,nas.example.com'; launchctl kickstart -k gui/$(id -u)/io.github.nledford.ladderback</string>
	</array>
	<key>RunAtLoad</key>
	<true/>
</dict>
</plist>
```

`launchctl bootstrap gui/$(id -u) ~/Library/LaunchAgents/local.proxy-environment.plist` runs it now, and launchd runs it at each login after that; `install-service` and `remove-service` don't touch it. launchd starts it and Ladderback in no set order, so at a login Ladderback may start before the variables are set, and the restart then stops any backup it has begun. A `proxy` setting in Ladderback's own configuration ([#1420](https://github.com/nledford/Ladderback/issues/1420)) is planned to do without both. To undo it, run `launchctl bootout gui/$(id -u)/local.proxy-environment` and delete the file.

### A password in the proxy URL

A proxy that asks for a password takes it in the URL: `http://name:password@proxy.example.com:3128`. Percent-encode every character of the name and password but letters, digits and `-._~` (`@` as `%40`), and in the systemd override write each `%` as `%%`: systemd reads `%` as the start of a specifier, and otherwise drops the line, with only a line in its journal, or changes the password. Ladderback passes the URL as it is to its workers and the programs they start, such as rclone, and masks the password and the whole `name:password`, as written and decoded, wherever their output shows them, as it does a repository's password ([technical design §10.2](https://github.com/nledford/Ladderback/blob/main/docs/design/security.md#102-repository-secrets), "A proxy URL with credentials embedded"). Unlike a repository's password, it can't come from the keyring or a file: Ladderback reads the URL from the environment as it is.

The password then lives as plain text where you put it, readable by you and every program running as you. On Linux that is the override file, which `systemctl --user edit` saves with mode 0644, readable by anyone who can reach its folder: before you first save one, run `mkdir -p -m 700 ~/.config/systemd/user/ladderback.service.d`, and again after a `revert`, which deletes the folder. On macOS it is in the environment of every program launchd starts for you until you log out, your apps and terminals included, in your launch agent's file under `~/Library`, which only you can open, and in your shell's history. `systemctl --user show -p Environment` and `launchctl getenv` print it too: leave it out when you share their output.

### Checking that it works

Once the service has restarted with the variables, test a cloud repository through it: on the **Repositories** page, fill in **Test, connect or create a repository** with the repository's **Location** and password, and press **Test the repository**. The proxy's own log shows the connection to the repository's host; when the proxy refuses it, the test fails with a connection error. The update check isn't a quick test: after a restart it asks a day after its last check, and never sooner than 5 minutes after the start.

## When a backup slows the machine down

Backups, the forgets, prunes and checks that follow them, and their hooks run in the background, so a game or a film on the same machine keeps the processor first: the lowest processor priority. A backup also asks for the disk only when nothing else wants it (the idle I/O class on Linux, the background policy on macOS). On Linux that works where the disk's I/O scheduler honors I/O classes (BFQ, or mq-deadline); on an NVMe drive, whose scheduler is often `none`, it may do nothing, and the lowest processor priority gives the relief.

Forgets, prunes and checks hold the repository's lock, which other machines wait for, and a hook has a fixed 5-minute timeout, which a database dump on a busy disk could run past. So their disk keeps its turn: the lowest best-effort level on Linux, and on macOS no background policy, which would slow their disk and network too. A process a hook starts and leaves running, such as a mount helper (`rclone mount --daemon`, `sshfs`) or a `nohup` job, keeps the hook's lowered priority after the hook ends.

To run them at another priority, set `nice`, from 0 to 19, in the `[agent]` table of `config.toml`; 0 leaves them at the service's own priority, and a service already started politer than `nice`, or in the idle I/O class (`IOSchedulingClass=idle`), stays as it is. A change applies from the next backup ([decision 209](https://github.com/nledford/Ladderback/blob/main/docs/design/decisions/209-background-work-runs-at-the-agents-priority.md)).

To check while a backup runs, look for the process `ladderback worker --priority 19/idle` (or `--priority <nice>/as-started` with your `nice`):

- **Linux:** `ps -o pid,ni,cls,args -C ladderback` shows the worker's `NI`, and `ionice -p <pid>` with its ID shows its I/O class.
- **macOS:** `ps -A -o pid,ni,pri,args | grep 'ladderback worker'` shows its `NI`, and a `PRI` of 4 for the background policy.

Each part says on its own whether it was lowered:

- **The processor:** `NI` should be 19 without a `nice`, or your `nice`. An `NI` of 0 when you set no `nice`, or a `nice` above 0, means the system didn't lower it, as a container without `renice` won't.
- **The disk, for a backup with no `nice` set:** `idle`, or `best-effort: prio 7` where the kernel refuses the idle class, on Linux; `PRI` 4 on macOS. Anything else means it stays at normal I/O priority, as where `ionice` isn't installed, even when `NI` is 19.
- **The disk, with a `nice` set:** it isn't lowered, so there is nothing to check. The worker keeps the I/O priority the service started with: on Linux, `ionice` shows the class it inherited, usually `none` with a level the kernel derives from the nice, and on macOS `PRI` isn't 4.

Where a part wasn't lowered, the backup or hook runs on at the priority the service started with for that part, and an operation that otherwise succeeds ends as succeeded with warnings: one warning for each part, the processor or the disk, saying whether the system refused it, its tool didn't answer in time or isn't installed. A notification rule for `backup.warning` hears of it on each such run, with `priority-not-lowered` in its code. An operation that fails anyway, as when a hook whose failure stops the backup fails, ends as failed and sends `backup.failed` instead. The daemon's log has the system's own words.

## Updating without interrupting a backup

After an update, run `ladderback install-service` again: it replaces the service and waits for its running operations to finish before restarting it on the new binary, saying when a backup is running. `--now` restarts at once, interrupting a running backup; a scheduled backup it stops is owed again after the restart ([decision 183](https://github.com/nledford/Ladderback/blob/main/docs/design/decisions/183-a-backup-a-stop-cut-off-is-owed-once.md)). A daemon from a release before this can't take that path and restarts at once.

From a checkout, `just install-restart` does both without interrupting a backup: it builds with `just install` (its other arguments go there) into a staging folder beside the installed `ladderback`, waits until the service's operation log shows no operation running or queued (up to 2 hours; `--wait <minutes>` changes that, `--now` skips the wait), then moves the new binary into place, restarts the service at once, and checks that it runs a new process of that build. Until the restart the service's binary stays in place, so a backup that starts during the wait can still read a keyring password. It doesn't restart a service when it can't tell whether it is busy, as when the service isn't running, unless `--now`.

`INSTALL_RESTART_ADDRESS=<host:port>` names the address of a service whose file you edited to listen elsewhere than `127.0.0.1:9898`. A hidden `.ladderback-install-` folder beside `ladderback` is one a run that was killed left behind: delete it. `ladderback remove-service` stops the service and removes its file. [Decision 64](https://github.com/nledford/Ladderback/blob/main/docs/design/decisions/64-installing-the-agent-as-a-user-service.md) says what the service file holds.

## Going back to an earlier release

An update can change how Ladderback keeps its operation history, `ladderback.db` in the data folder ([Where Ladderback keeps your files](install.md#where-ladderback-keeps-your-files)). It then migrates that file on its first start, and the release before it can't read the file any more: it refuses to start, and no scheduled backup runs. So before it migrates the file, Ladderback keeps a copy of it as it was, `ladderback.db.pre-update-<N>` in the data folder, where `<N>` is the last migration the file held. Each copy is about the size of `ladderback.db`, and Ladderback keeps the last two. A copy holds what `ladderback.db` holds, which is no password, and is as private as it.

When the earlier release refuses the migrated file, its message names the copy it can start from, and these steps:

1. Stop Ladderback: `systemctl --user stop ladderback` on Linux, `launchctl bootout gui/$(id -u)/io.github.nledford.ladderback` on macOS, or Ctrl-C in its terminal. A service its manager keeps starting must stop first, or it may make a new, empty `ladderback.db` while you work.
2. Move `ladderback.db` out of the data folder, with `ladderback.db-wal` and `ladderback.db-shm` if they are there. Keep them if you may update again later: they hold the history since the update.
3. Rename the copy the message names to `ladderback.db`.
4. Start the earlier release, with its own `ladderback install-service` if it runs as a service.

The history since the update is lost, and your backups aren't: the snapshots taken since stay in their repositories. On a hub, approve again the machines it shows as waiting once it starts ([After the hub restarts](hub-maintenance.md#after-the-hub-restarts)). A release from before these copies were kept doesn't name one: take the copy with the highest `<N>`, if there is one, through the same steps; if it refuses that one too, try the next lower `<N>`.

When it refuses every copy, or there is none, go back to the newer release: stop Ladderback as in step 1, move the copy you put in place out of the data folder, put back the `ladderback.db`, `ladderback.db-wal` and `ladderback.db-shm` you moved aside in step 2, then install and start the newer release. Start it on the copy instead and it runs without the history since the update.

## macOS: signing and the keychain

[Signing your build](install-macos.md#signing-your-build) and [Full Disk Access](install-macos.md#full-disk-access-and-photos) say what to do on macOS; this section says why, and what can go wrong. A build from source carries the linker's ad-hoc signature, which changes with every build, so macOS sees each update as a new program, drops its Full Disk Access grant and asks again for Photos and the keychain ([decision 71](https://github.com/nledford/Ladderback/blob/main/docs/design/decisions/71-signing-macos-builds-without-a-developer-id.md)). [Technical design §12](https://github.com/nledford/Ladderback/blob/main/docs/design/operations.md#12-packaging-and-deployment) says what a prompt you decline or leave unanswered costs. Signed with your certificate under one fixed identifier, every build has the same signature to macOS, so its Full Disk Access and Photos grants carry over to the next update (tested on macOS 27.3, [#281](https://github.com/nledford/Ladderback/issues/281)).

The keychain still asks once for each new build, signed or not, before it lets the build read a keyring entry: a self-signed certificate has no Apple Team ID, so "Always Allow" lets in only the build that was answered ([#892](https://github.com/nledford/Ladderback/issues/892), [technical design §12](https://github.com/nledford/Ladderback/blob/main/docs/design/operations.md#12-packaging-and-deployment)). Left unanswered, the prompt fails the first scheduled backup, or notification, after an update. Any of these avoids that:

- `just install-restart` reads each keyring entry once with the new program, a repository's password and a notification channel's address, token or password, in your terminal, before it restarts the service, so the keychain asks while you are there. Before each read the terminal says which entry it reads: look for the keychain's question then, as it can open behind your other windows, and answer "Always Allow". A single "Allow" is for that one read, and the service is asked again. At a terminal each read waits 5 minutes for your answer.
- When an entry can't be read, `just install-restart` keeps the new build and, at a terminal, offers one more check: answer the question, or fix the entry, then press Enter. If that check fails too, or there is no terminal, it stops before the restart; run it again once the entry can be read, or with `--ignore-keyring-failure` to restart all the same. After any other update, run `ladderback check-keyring` yourself, which says and waits the same way.
- Read the entry with Apple's `security` program, which a new build of Ladderback doesn't change: `password-command = "security find-generic-password -s ladderback -a nas -w"` for the entry `ladderback/nas`. The keychain may ask once for `security` itself, so run that command once in a terminal and answer "Always Allow".
- Keep the password in a `password-file` only you can read (`chmod 600`).

`just install` and `just install-restart` use the self-signed certificate named `Ladderback Code Signing` by default. Override it with `LADDERBACK_SIGN_IDENTITY` when another certificate name or SHA-1 hash is needed:

```sh
LADDERBACK_SIGN_IDENTITY="Ladderback Code Signing" just install-restart
```

The install script passes the variable on to `just install`. It builds the newest release, and every release from 0.4.0 on signs its build; releases up to 0.3.1 sign nothing.

`just install` checks the name before it builds, and installs nothing when `security` lists no valid certificate of exactly that name, or lists more than one: then name one by the SHA-1 hash it shows, or, when it is one certificate kept in two keychains, delete a copy. After installing, it signs the binary with the certificate under the identifier `io.github.nledford.ladderback` and checks the signature. Only the name passes through; the key stays in your keychain.

Over SSH, or with the keychain locked, nobody can answer the first signing's question whether `codesign` may use the key, so the signing fails. After `just install`, the new binary is installed by then, still with its ad-hoc signature (or, when the signature fails its check, with that signature), and the command says which. To sign the installed binary without building again, run `node scripts/install-signing.ts sign` in the checkout with the variable and the arguments you gave `just install`. `just install-restart` signs in its staging folder, so there a failed signing installs nothing and the service keeps running as it was: run it again once the keychain can answer. The first signed build is still new to macOS, so grant it Full Disk Access once more.
