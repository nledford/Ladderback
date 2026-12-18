# Decision 242: The tray is a second binary that reads the daemon through a local socket

**The menu bar and tray icon is `ladderback-tray`, a second binary in a package of its own, which reads the daemon only through `/api/v1` and its events stream. It connects through the daemon's local socket, a Unix socket that only the daemon's own user can reach, where the operating system, not a credential, says who connected; what the local client may do is a permission table of its own, `[local-client]`, with decision 127's rows. The tray, `ladderback mcp` and the CLI's client commands share one client crate. The daemon computes each plan's state and sends it in the status; the tray only shows it** (recorded 2026-12-18, §3.2, §8.1, §10.1, §12.1; #1351, part of #385). It amends decisions [54](54-early-release-builds.md), [64](64-installing-the-agent-as-a-user-service.md), [71](71-signing-macos-builds-without-a-developer-id.md), [90](90-the-build-a-program-names.md), [95](95-the-mcp-server-build.md), [123](123-deb-and-rpm-packages.md), [127](127-per-token-permissions.md) and [214](214-a-trusted-proxy-proves-itself-by-its-connection.md), and §13.5 item 6, which gains a second place where unsafe code may be written.

The terms are in the glossary first (§3.1): the **tray**, the **local socket** and the **local client**.

## Why

- **The daemon stays headless.** Cargo has no dependencies per binary, so a `[[bin]]` or a subcommand in the `ladderback` package would compile the GUI crates into every daemon, the Docker image's and a server's included. A package of its own keeps them out with no `tray` feature and no feature matrix.
- **macOS needs a bundle, and the daemon must stay outside it.** `UNUserNotificationCenter` works only from an app bundle. The daemon is a launchd agent with its own identifier and Full Disk Access grant (decision 71), so the bundle holds the tray alone. Decision 71 is neutral on the split itself: a rebuild signed with the same certificate keeps its grant whatever it links.
- **AppKit needs the main thread,** which the daemon's runtime shouldn't give up, and a crash or hang in the tray can't reach a backup (§13.5).
- **No secret is the strongest secret rule.** On a Unix socket the system says which account connected (`SO_PEERCRED`, `getpeereid`), as decision 214 already relies on. The tray holds no token, so nothing can reach argv, an environment, a log or a file (I4), and nothing has to be provisioned at first launch, sign-in on or off. Decision 99 already trusts the daemon's own user with the data folder, which is exactly who the socket admits.
- **One local door.** The CLI's commands for scripts (#2060) and, later, a local mode of `ladderback mcp` need what the tray needs. One socket, one client and one permission table serve all three, rather than three credentials and three clients.
- **One rule for a plan's state.** Computed once in the daemon, from #1456's domain rule, the web UI, the tray and `ladderback status --json` can't disagree, and a script gets the state without reimplementing it.

## The decision

### Where the local socket is

- **In the data folder, always.** The socket is `local/ladderback.sock` in the data folder, joined by one function in `domain` that the daemon and every client call, from the data folder each finds the same way (`LADDERBACK_DATA_DIR`, else the platform's). There is no setting: a path a person configures is one the clients can't find. The defaults are well under macOS's 103-byte limit (`/Users/<name>/Library/Application Support/ladderback/local/ladderback.sock` is 68 bytes and the name); a data folder whose socket path is longer gets none (below). The `@e2e` runner's scratch folders fit; `just try`'s, under the target folder of a worktree, can pass the limit, so #2459 moves it to a short path.
- **Its folder.** The daemon makes the socket's folder, `local/`, 0700 before the socket, and the socket 0600, as the proxy socket's are. A `local/` folder that is another account's, or that another account may write to, is refused. The folders above it are not checked, unlike the proxy socket's `closed_to_others`, which refuses any ancestor with the group or others write bit: on a Linux desktop with a group per user and umask 002, `~/.local/share` is 0775, and that rule would refuse the default install. The rule protects nothing here. The peer checks at both ends (below) keep out a socket another account planted and a client of another account, and a group-writable ancestor endangers the data folder itself (`config.toml`, the store), not the socket.
- **At start.** A socket left by a previous run, which no process serves, is removed and replaced, as the proxy socket's `clear` does; a socket another process serves, or a path that isn't a socket, is refused (below).
- **While it runs.** Every 30 s, with the scheduler's wake check, the daemon checks that the file at the path is still the socket it bound (its device and inode). If the path is empty, it binds again. If another file is there, it removes nothing: it reports that file's refusal in `local-socket` (`local-socket-in-use` or `local-socket-not-a-socket`) until the path is empty again, and then binds.
- **At stop.** It removes the file only while it is still the one it bound, so it never deletes a socket or file it didn't make. The shared listener module (below) does this for both sockets: the proxy socket's `Drop`, which today removes the file at its path unconditionally, gains the same device and inode check, an amendment to decision 214.
- **The client checks who answers.** On its own connection, before it sends a byte, a client asks the system for the peer's user ID and refuses any but its own. A socket another account put in a shared data folder can then never answer it, with no folder check to keep in step with the daemon's.

### When the daemon can't serve it

- **It never stops a start.** Any refusal (a path past 103 bytes; a folder shared with others, as a NAS mount at 0775 is; a file system without sockets; a socket another process serves; a path that isn't a socket) leaves the daemon serving without a local socket. Backups don't stop for a socket a container or a server never uses.
- **It says so where a person looks.** The daemon logs it once, by code. The status carries `local-socket`: left out while the socket is served, otherwise the refusal's code (`local-socket-path-too-long`, `local-socket-folder-shared`, `local-socket-in-use`, `local-socket-not-a-socket`, `local-socket-unusable`). The web UI shows it in Settings, beside the local client's table, not on every page: a person whose data folder is on a mount without sockets needs no notice they can't act on.
- **A client tells the cases apart by the data folder's lock** (§9), which names its holder's process and, by the lock file's time, when it took it (`DataDirLock::check`). With no socket, or one that refuses the connection:
  - **the lock free:** Ladderback is stopped;
  - **held by the installed service's process** (the service manager names it, as `install-service` already asks, #459) **for under a minute:** Ladderback is starting, since the lock is taken before the store, recovery and the listeners. A start that takes longer, with a long migration or recovery, reads as the next case until its socket is served; a known limit (below);
  - **held by that process for longer:** Ladderback is running but doesn't answer on this machine, and Settings says why; an older daemon still running after an upgrade is one such case, and a restart is the remedy;
  - **held by another process:** another Ladderback program holds the data folder (a `serve` run by hand, `ladderback mcp --headless`, `set-password`, an upgrade), named by its process ID, with no pointer to Settings, which it may not have.
- **Start Ladderback** (#2456) is offered only when Ladderback is stopped, the tray's data folder is the service's (`service_data_dir`), and a service is installed: starting the service for a `just try` folder, or while another process holds the lock, would start the wrong daemon or one the lock refuses. **Installed** means the unit or plist file Ladderback wrote is present, not that the service manager has it loaded.
  - **macOS:** the plist is `KeepAlive` with `RunAtLoad`, so an installed agent that is stopped has been booted out, and `launchctl kickstart` can't find an unloaded label. Start Ladderback runs `launchctl bootstrap gui/<uid> <plist>`, as `install-service` does, when the label isn't loaded, and `launchctl kickstart gui/<uid>/<label>` only when it is.
  - **Linux:** `systemctl --user start` on the unit.
- **The client reads the lock only when there is no socket,** at most once a minute in each process: `check` holds a shared lock while it looks, and a daemon taking the lock in that moment is refused once, which its service manager answers by starting it again 10 s later. The limit is per process, so many short-lived clients (a status-bar script running the CLI's client commands every few seconds) can each refuse a starting daemon; a known limit (below).

### The local client

- **Who.** A connection is the **local client** only when the system says its peer's user ID is the daemon's own. Any other peer is refused at accept and logged once. A local client's connection is a peer of its own kind: `Remote-User` and proxy sign-in play no part on it, and its requests read as coming from `[::]:0`: not loopback, so no loopback rule applies.
- **Its sign-in waits are its own.** The waits after a bad password or token are keyed by `domain::access::Client`, which groups IPv6 by its /64, so `[::]` and the browser's `[::1]` would share one key, and a script's dead token on the socket would hold up a sign-in at `http://localhost`. The local client therefore gets a key of its own, `Client::Local`, set by the socket's middleware, apart from every address and from the proxy socket's `0.0.0.0:0`. This is planned work in #2459, with a test that waits on the socket hold up neither `[::1]` nor the proxy socket.
- **One listener implementation, two sockets.** `crates/adapters/http/src/proxy_socket.rs` becomes a general Unix-listener module, which already handles a socket in use, a path that isn't a socket and the folder's owner; the length check is the domain's path function. It serves the proxy socket (decision 214, opt-in, 0660 with `socket-group`) and the local socket (always, 0600), kept apart: merged, `socket-group` would open the local socket to the group.
- **What it may do.** The local client is a principal beside a token, a session and `[without-token]`, checked by the one table `required_permission` reads (decision 127). Its rows come from the `[local-client]` table in `config.toml`: the same seven rows and levels. The defaults are Backups (read) and Backup runs (start-and-cancel), what the tray and the CLI's commands need. A refused row is `403 local-client-permission`, naming the row, or `session` for a session's route. Setting every row to `none` turns the local client off.
- **Who changes it.** A person only, through `GET` and `PUT /api/v1/settings/local-client` and a section of Settings, as `[without-token]`'s: with sign-in on, the admin's session and the current admin password; with sign-in off, any request but an AI agent's. Never through the socket itself.
- **What it reads about itself.** `GET /api/v1/permissions` answers the local client's rows. `GET /api/v1/session` answers it the build (`version`, `commit`, `dirty`, `release`), as it answers a request with a token that holds Backups (decision 95, which gave it to a `read` token), so the tray can compare versions with sign-in on.
- **Where the web UI is.** The tray's Open Ladderback, a failure's menu item and a notification's click open the web UI at the daemon's own address, which the tray can't learn from the socket or from `config.toml`, which it never reads. The status answer therefore gains the UI's URL, the one a browser on this machine should use (scheme, host and port, from the listener and `allowed-host`), as an additive field. It is work in #2459, and M15 settles it before M11's tray reads it.

### Precedence on the socket

- **Sign-in on:** a request with an API token is the token's, as on TCP, with or without the AI-agent header (decision 127). A bad or revoked token is `401`, never a fall back to the local client. Without a token, it is the local client's.
- **Sign-in off:** a token on the socket is ignored, as on TCP, where none is checked; the local client's table applies, so a stray header can't step around it.
- **The AI-agent header without a token**, sign-in on or off, is held to the rows both `[local-client]` and `[without-token]` grant. `GET /api/v1/permissions` answers that intersection to such a request, so `ladderback mcp`'s `tools/list` offers only what works.
- **A cookie is ignored on the socket,** so a session never comes through it.
- **An open events stream** asks every 5 s, as a token's does, whether its rows (the intersection, for an AI agent's) still open Backups.
- **The `Host`, `Origin` and `Content-Type` checks are unchanged;** a client sends `Host: localhost`.
- **A local client without Backups** reads nothing; the tray shows that as a state of its own, saying that Ladderback's Settings give this machine's programs no access.
- **What the table is for.** Least privilege: it limits what a client's bug can do. By decision 99 it is not a boundary against the daemon's own user, who can edit `config.toml`.

### One client

- **`crates/client`** takes the HTTP client out of `adapters/mcp`'s connect mode. It sits outside the rings and depends on `api` and `domain` (for the socket's path) among workspace crates. It reaches a URL with an API token it is handed through `reqwest`, as today; reading a token file stays with its caller. It reaches the local socket through its own `tokio` `UnixStream`, whose peer it checks (above), carrying HTTP with `hyper`'s client and the events stream, a WebSocket, with `tokio-tungstenite`: crates the workspace already has. `reqwest`'s own `unix_socket` isn't used, since it gives no way to check the peer of the connection it makes.
- **Its users:** `adapters/mcp`, `adapters/desktop` and the daemon's composition root for the CLI's client commands (#2060). On the same machine those commands use the local socket by default; `--connect <url>` with a token file reaches another machine.

### The state

- **Each plan's state on the wire.** `PlanStatusDto` gains the plan's state, computed by the daemon with #1456's domain rule, as an additive change in M14 beside the rule, so that the web UI's overview (#1457), in the same milestone, reads it from the start.
- **The snapshot is the truth.** The tray's state is a function of `GET /api/v1/status`; the events stream only says when to read it again. A dropped event, a reconnect, a restart or a laptop waking can't leave the icon wrong past one read.
- **A daemon that doesn't answer is a state,** not an error, told apart as above.
- **Version skew is a state too, read first.** The tray reads the session answer's `build` alone, tolerantly, ignoring every other field, and compares builds before it parses the status, so a field renamed between pre-1.0 builds is the skew state, not a parse error. From 1.0 the plan-state enum carries `#[serde(other)] Unknown`, as `WarningDto` does, so an older tray still reads a status with a state a later minor added. The tray compares the daemon's build (the session answer's `version`, `commit`, `dirty` and `release` fields, `BuildDto`) with its own, which it gets from the same stamp: decision 90's build probe moves from the root package into a crate of its own, `build-info` (#2465), outside the rings, whose probe finds the work tree from its own folder up, and which both binaries depend on.
  - **Both releases, both clean:** before 1.0 the versions must be equal; from 1.0 the majors must be equal and the daemon's minor at least the tray's, since a tray may use what its minor added.
  - **Otherwise** the API changes in place between releases, so the two must be the same build: the same commit (compared over the shorter hash, at least 7 digits) and the same `dirty`. Two dirty builds at one commit match, so `just try` and the `@e2e` runner work on an uncommitted tree; they could differ in what the dirt changed, which only development meets. A build with no commit (a source archive built without `LADDERBACK_BUILD_COMMIT`) can't be matched, and is a mismatch.
  - **A mismatch** has its own icon and menu line, and offers nothing that writes. It says which side is older when the versions differ, and what to do: an older daemon is restarted, from Settings (decision 94) or, after a package upgrade, as decision 123 says; an older tray is updated and opened again. With equal versions at different commits it says the two are different builds of one version, with nothing to call older (as `OlderBuildDto`'s neither case does for machines).

### The menu and the notifications

- **The menu is data.** `domain` builds it from the state as typed values (`MenuItem::BackUpNow { plan }`), never message IDs or sentences; `adapters/desktop` maps them to `l10n` messages and draws them, and sends back the chosen item. Every rule (which items, when Back up now is unavailable, what Cancel names) is host-tested and gated by mutation testing with the rest of `domain`.
- **Notifications fire on transitions** of a plan's state, when it becomes failed and when a failed plan succeeds again, decided in `domain`, so a restart never announces a failure again. Their text comes from `l10n` by the plan's name and the failure's code, never outside text. The person turns them off in the tray's menu, or with `ladderback-tray notifications off` where no menu is shown (below). Notification channels (§11) are unchanged; the two don't deduplicate each other.
- **One tray per data folder.** The tray takes an exclusive lock on `tray/tray.lock` in the data folder, as the daemon does on its own (§9). A second tray exits 0 and says so on stderr. The last-announced state of each plan is kept in `tray/state.json`, written only while the lock is held, keyed by machine and plan, so the hub's tray (#1361) reads the same format.
- **Which daemon.** The tray finds the data folder as the daemon does: `LADDERBACK_DATA_DIR`, else the platform's. A daemon started with `just try` is reached by starting the tray with the same variable.

### Start at login

The tray's menu has a Start at login item, which the tray sets itself through a `LoginItem` port:
- **macOS:** `SMAppService.mainApp` for its bundle, shown under Login Items. If the spike shows it can't register a self-signed bundle, a LaunchAgent for the tray, written and removed by the same item (#1358).
- **Linux:** an XDG autostart file, `io.github.nledford.ladderback.tray.desktop` in `$XDG_CONFIG_HOME/autostart` (`~/.config/autostart` when that is unset, empty or relative), which KDE and GNOME read and a systemd session turns into a unit of its own. Its `Exec=` is the tray's absolute path and its `TryExec=` the same, so a removed or moved install leaves an entry that does nothing rather than one that fails.
- `install-service` writes neither: it sets up the daemon, which servers run without a desktop.

### The crates

Approved by the maintainer for the tray and its notifications. Each is added at its latest stable release when its slice lands.

| Crate | Release now | License | Where | For |
|---|---|---|---|---|
| `tray-icon` | 0.28.0 | MIT OR Apache-2.0 | macOS, Linux | The icon and its menu. On Linux `default-features = false, features = ["ksni"]`: no GTK and no libappindicator |
| `muda` | 0.22.3 | Apache-2.0 OR MIT | through `tray-icon` | The menu |
| `ksni` | 0.3.9 | Unlicense | Linux, through `tray-icon` | StatusNotifierItem and dbusmenu over `zbus` |
| `objc2`, `objc2-app-kit` | 0.6.5, 0.3.2 | MIT; Zlib OR Apache-2.0 OR MIT | macOS | `NSApplication` in accessory mode (no Dock icon), on the main thread |
| `objc2-user-notifications` | 0.3.2 | Zlib OR Apache-2.0 OR MIT | macOS | `UNUserNotificationCenter` |
| `objc2-service-management` | 0.3.2 | Zlib OR Apache-2.0 OR MIT | macOS | `SMAppService.mainApp`, start at login |
| `notify-rust` | 4.19.0 | MIT OR Apache-2.0 | Linux only | Desktop notifications over `zbus` |

Every license is on `deny.toml`'s list. `zbus` and `async-io` are pure Rust, so the Linux binary still links nothing beyond glibc and `libgcc_s` (decision 54).

### Threads

The main thread runs the platform's loop: AppKit on macOS, which needs a way for the worker to wake it (spike item 5); on Linux a small loop of the tray's own. `ksni` and `notify-rust` each run `zbus` on the `async-io` runtime of their own threads. One worker thread runs a tokio runtime for `crates/client` and the events stream. They talk over bounded channels: a chosen menu item's ID one way, the menu and icon to show the other. No code of ours depends on `async-io`.

### The spike, and unsafe code

Before the shells (#1354, #1355) start, a spike on a Mac and on Fedora checks, in a throwaway crate under `#![forbid(unsafe_code)]` first:

1. requesting notification permission, posting a notification and handling its click through `objc2-user-notifications`;
2. `SMAppService.mainApp` registering a bundle signed with the self-signed certificate (decision 71);
3. a self-signed bundle that isn't notarized getting notification permission on the current macOS;
4. `tray-icon` with `ksni` showing the icon and menu on Fedora KDE, and on GNOME with the AppIndicator extension; and, on stock GNOME, finding `org.kde.StatusNotifierWatcher` missing on the session bus, since `tray-icon`'s `ksni` backend assumes it is there and never says otherwise;
5. the worker thread waking AppKit's main loop to change the icon and menu: `winit`'s `EventLoopProxy` or `dispatch2`'s main queue, either of which needs the maintainer's approval first, or something the approved crates already offer.

The spike passes an item only with no `unsafe` token in its source, macro input included: the `unsafe_code` lint may not see inside an external macro, and the architecture check doesn't yet refuse the `#[unsafe(…)]` attribute form (#2462). Its results amend this decision, listing for each item what was tried and what happened.

**Unsafe code where nothing safe does the job** (the maintainer's rule of 2026-12-18). `objc2`'s generated bindings mark many methods `unsafe fn` (decision 80 found it for CoreWLAN), and handling a notification's click needs a delegate class, which `objc2` declares with `define_class!`: `unsafe impl`s of its protocols and `unsafe` method attributes. The maintainer allows them on three conditions:

1. **No safe alternative does the job:** no safe API of the binding, no crate the maintainer approves, no operating-system command. The spike's amendment names each alternative tried and why it fails the requirement. `osascript`'s `display notification`, for example, posts as Script Editor and can't open Ladderback when clicked; whether that fails the requirement is the maintainer's call in that amendment.
2. **Honest and transparent:** the amendment says when, where and why, and §13.5 item 6 lists the place.
3. **Documented and justified,** by §13.5 item 6's rules for each place:
   - one module of `crates/adapters/desktop`, macOS only, holding every `unsafe` call, `unsafe impl` and unsafe attribute the spike names, and nothing else;
   - that crate's lint tables written out with `unsafe_code = "deny"`, `clippy::undocumented_unsafe_blocks` and `clippy::multiple_unsafe_ops_per_block`, and `#![expect(unsafe_code, reason = "…")]` on that module alone;
   - a `// SAFETY:` comment on every block, every `unsafe impl` and every unsafe method attribute, stating the contract from Apple's header (the protocol's, the selector's and its types');
   - every `unsafe fn` it calls listed in its header with the upstream line stating its contract;
   - the smallest safe surface, each function listed in its header;
   - a review of every comment against Apple's documentation, which is the only check inside `define_class!`, where clippy may not see the blocks.

A safe alternative that does the job is used instead. If neither a safe route nor a module that meets the three conditions works, the feature waits: notifications on macOS until a Developer ID (#344), or start at login as a LaunchAgent.

### Building and releasing it

- **One release, two packages.** Both packages carry the workspace's version, and each release builds both at its tag. dist builds each its own archive, all in `SHA256SUMS`. Linux gets a `ladderback-tray` `.deb` and `.rpm` beside `ladderback`'s, holding the tray's binary, its `.desktop` file for the applications menu, its icons and the license texts, so a server never installs the tray.
- **At least its own daemon.** The tray's package depends on `ladderback` at its own version or later, in each format's own form of the version (a release candidate is `0.5.0~rc.1` inside a package, so `just package` passes that form, not the tag's). Exactly the same version would break decision 123's upgrade, `apt install ./new.deb` of the daemon alone, which a pinned tray refuses. A daemon upgraded alone leaves an older tray, which the version-skew state tells to update.
- **The running daemon lags an upgrade.** A package upgrade doesn't restart the running service (decision 123, point 5), so a tray from the new release can meet the old daemon until it restarts: the version-skew state again.
- **The smoke test** checks the tray's dynamic libraries and glibc floor, installs its package beside the daemon's (an rc-shaped version included), and checks that the tray, started on a machine with no desktop session bus, exits with a stated message rather than a crash. The publishing job's file count covers the tray's archive and packages, and each package's contents check holds it to its own files. The install script installs the daemon alone; #1362 decides whether it offers the tray.
- **Not in the Docker image.** It copies the daemon's binary alone; `just architecture` checks that the image has no tray.
- **macOS.** No macOS archive is published until #344 (decision 71), so `just install` builds `Ladderback.app`, holding `ladderback-tray` alone (`LSUIElement`), with the identifier `io.github.nledford.ladderback.tray`, signed with the daemon's identity. The bundle's `LSMinimumSystemVersion` is 13.0, and the tray builds with that deployment target, since `SMAppService` is macOS 13 or later; a class the system lacks is an error the tray reports, never a panic (§13.5), as `objc2` panics on a missing class unless its lookup is the fallible one.
- **Packagers.** A distribution building from a source archive sets `LADDERBACK_BUILD_COMMIT` for both packages, or the tray never writes (version skew, above); #1362's guide for packagers says so.

### Where the code goes

| Code | Crate |
|---|---|
| The socket's path, the state model, the menu model, the notification transitions | `domain` |
| The use case that reads the daemon, follows its events and calls the shell, the notifier and the store | `app`, with its ports: `DaemonFeed` (the status with the UI's URL, the session's build, the events, Back up now and Cancel), `TrayShell`, `DesktopNotifier`, `LoginItem`, `TrayStateStore` (the last-announced states and whether notifications are on), `DataFolderHolder` (the lock's holder and since when) and decision 64's `ServiceManager`, which gains whether the service is installed, its process and starting it (#2456); each with a contract suite |
| `DaemonFeed` over `crates/client`; `tray-icon`, `objc2-*`, `notify-rust`; `LoginItem`; `TrayStateStore` and the single-instance lock; the mapping to `l10n` | `crates/adapters/desktop`, a new adapter |
| `DataFolderHolder` over `DataDirLock`; `ServiceManager`'s new methods, asking launchd or systemd | `crates/adapters/platform` |
| The build stamp both binaries name (decision 90) | `crates/build-info`, outside the rings |
| The daemon's client, over the local socket or TCP | `crates/client`, outside the rings |
| The local socket, its peer check and the local client's principal | `crates/adapters/http` |
| Wiring | `crates/tray`: a library with its `composition` module, and a `main.rs` that only calls it |

- **The crate graph.** `crates/tray` depends on `app`, `domain`, `l10n`, `adapters/desktop`, `adapters/platform`, `build-info` and `spawn-gate`; the root package depends on `build-info` too. `adapters/desktop` depends on `app`, `domain`, `api`, `l10n` and `client`. `adapters/mcp` and `adapters/desktop` are the only adapters that may depend on `client`, which is no adapter itself.
- **Contract suites.** `DaemonFeed`'s real adapter runs its suite in the `@e2e` runner against the real daemon. `TrayStateStore`, `LoginItem`'s Linux file, `DataFolderHolder` and `ServiceManager` run theirs against scratch folders and stand-in programs, as `install-service`'s do. `TrayShell`, `DesktopNotifier` and `LoginItem` on macOS need a desktop session, a bundle and a permission that CI doesn't have: their real adapters' suites call `testkit::skip!` there, and the manual test (#1362) runs them.
- **Lints.** `crates/tray`, `crates/client` and `adapters/desktop` take `[lints] workspace = true`: the no-panic rules and `unsafe_code = "forbid"` hold there as everywhere (§13.5). The one exception is `adapters/desktop`'s lint tables, written out, if the spike shows a macOS call with no safe route (above). `scripts/check-architecture.sh` already refuses any other manifest's lints and `unsafe` blocks and items, and #2462 adds the `#[unsafe(…)]` attribute form; the change that adds the module adds its narrow exception there.
- **The daemon stays headless, enforced.** `just architecture` fails when the `ladderback` package's dependency tree (normal and build, any target, through any path) holds `tray`, `adapters/desktop`, `tray-icon`, `muda`, `ksni`, `objc2-app-kit`, `objc2-user-notifications`, `objc2-service-management` or `notify-rust`. A dev-dependency on `tray` is allowed, for the `@e2e` runner. Other `objc2` crates aren't listed: the daemon already reaches some on macOS, through `whoami`.
- **No test seam in a shipped binary.** The `@e2e` runner links the tray's library as a dev-dependency, plugs a recording `TrayShell` into the use case and runs it against the real daemon over the real local socket: the socket, the permission table, the events and the menu, with no cargo feature.
- **Accessibility.** The tray is held to A1, A2 and A4 (§0) as the web UI is:
  - **A2, by color alone never:** each icon's shape says the outcome (#1353), and the menu's first line says it in words. The menus are native, with a text label from `l10n` on every item, so VoiceOver and Orca read them.
  - **A2, the status item's name:** an accessible name from `l10n` with the state in words. On macOS that is the `NSStatusBarButton`'s accessibility label, not only its tooltip, which `tray-icon` alone sets (a spike item if it needs `objc2`); `set_title` would draw visible text in the menu bar there. On Linux it is the StatusNotifierItem's title.
  - **A4, contrast 3:1 on any panel:** macOS draws monochrome template images, which the system recolors. On Linux the icons are symbolic theme icons (`icon_name`, with `-symbolic` SVGs the package installs), which panels recolor; a fixed-color pixmap would vanish on a panel of its own tone.
  - **A1, by keyboard:** the item and its menu are reached and worked by keyboard alone: Control-F8 or VoiceOver on macOS, the panel's own focus keys on GNOME and KDE.
  - **Verified by** #1362's manual test, on each platform: walking the menu by keyboard alone, with VoiceOver on macOS and Orca on Linux, checking the status item's spoken name and state, and the icons on a light and a dark panel.

### The order of the work

- **In M14:** each plan's state in the status, with #1456's rule and #1457's overview (#2457).
- **In M15, before the tray:** `crates/client` taken out of `adapters/mcp` (#2458); the local socket, `[local-client]`, its Settings section, the local client's wait key and the UI's URL in the status (#2459); #2060 on the local socket.
- **In M11:** the build stamp's crate (#2465); the spike (#2460); the state model (#1352) and the menu model (#1356) with the `@e2e` above; the shells (#1354, #1355) and icons (#1353); notifications (#1359) and the bundle (#1360); start at login (#1358) and starting Ladderback from the tray (#2456); the docs, release builds and manual test (#1362).

## Rejected

- **A subcommand of the `ladderback` binary,** as #385 first proposed, or behind a `tray` cargo feature: every daemon build would carry the GUI crates, or every release would need a feature matrix that the Docker image and the packages must each get right.
- **An API token in a file for the tray.** It has to be minted at first launch, kept, rotated and scoped, and it is one more secret to keep out of argv, environments and logs, where the socket needs none.
- **Loopback TCP with no credential.** Every account on the machine can reach loopback; sign-in on is exactly what refuses that.
- **One socket for the proxy and the local client.** `socket-group` makes the proxy socket 0660, which would open the local client to the group.
- **A setting for the socket's path.** The clients would have to read the daemon's `config.toml` to find it; a path computed from the data folder needs nothing.
- **A local socket that stops the start when it can't be served.** A data folder on a shared mount runs today, and backups matter more than the tray.
- **The tray in `ladderback`'s package.** Servers and Raspberry Pis would install a desktop program and its menu entry.
- **The tray's package pinned to exactly its daemon's version.** It would refuse decision 123's upgrade of the daemon alone; the version-skew state covers what the looser dependency lets through.
- **A fallback socket path in `/tmp` for a long data folder.** It needs a hash both sides compute byte for byte from one form of the path, a folder another account can make first, and a `/tmp` that a timer with `PrivateTmp=` doesn't share; the default paths fit, and the rest is a known limit.
- **`reqwest`'s `unix_socket` for the local socket.** It can't check the peer of the connection it makes.
- **The service manager's own state as "is Ladderback running".** It says nothing of a daemon run by hand or on another data folder; the data folder's lock does.
- **The tray computing a plan's state from operations.** A second copy of the rule's inputs on every client, and scripts would have to reimplement it.
- **The daemon posting desktop notifications.** A systemd user service has no reliable session bus at boot, and on macOS the daemon would have to live in the bundle.
- **`user-notify`, as a fallback for macOS notifications.** It is LGPL-3.0-or-later, which `deny.toml` doesn't allow.
- **`tray-icon`'s default libappindicator backend, and GTK.** They link GTK and libappindicator, which the release binaries don't (decision 54).

## Risk that remains

- **A program running as the person can use what `[local-client]` opens,** with no credential. Decision 99 already trusts it with more: the data folder and `config.toml`.
- **A data folder whose socket path is past 103 bytes, or on a mount without sockets,** gets no local socket: the tray and the CLI's local commands don't work there, and Settings says why. Moving the data folder, or `--connect` with a token, is the way round.
- **Two dirty builds at one commit compare equal,** though the dirt may differ; only development meets it. **A build with no commit** (a source archive built without `LADDERBACK_BUILD_COMMIT`) always shows a mismatch; setting that variable at build time is the remedy.
- **A daemon starting while a client reads the lock** is refused once, and its service manager starts it again 10 s later. The once-a-minute limit holds per process, so many short-lived CLI runs can each refuse it.
- **A start longer than a minute** (a long migration or recovery) shows as running but not answering until its socket is served, while Settings may not be up yet.
- **Stock GNOME shows no StatusNotifierItem** without the AppIndicator extension. Ubuntu ships it; Fedora Workstation doesn't. KDE works as installed. With no `org.kde.StatusNotifierWatcher` on the session bus, the tray logs once that no icon can be shown and keeps posting notifications, which `ladderback-tray notifications off` turns off and `ladderback-tray start-at-login off` stops at the next login. The guide says so (#1362).
- **A daemon running as another user** (a future `--system` unit, a container with another user ID) keeps its data folder, and its socket, out of the tray's reach: the tray looks in its own user's data folder, and both ends refuse a peer of another user. A group setting would need both rules loosened, by a decision of its own.
- **Notifications on macOS depend on the spike.** Its outcome may be a documented unsafe module (above) or, if none of the conditions can be met, no notifications there until a Developer ID exists. An unsafe module is code no compiler checks; its soundness rests on the `// SAFETY:` comments and the review against Apple's documentation.
- **After a package upgrade, the tray and the daemon differ** until the service restarts, or until the other package is upgraded too, and the tray offers nothing that writes until then.
