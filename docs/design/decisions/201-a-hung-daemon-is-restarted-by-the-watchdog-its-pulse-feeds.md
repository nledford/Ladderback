# Decision 201: Under systemd, a daemon whose scheduler stops passing is restarted by the watchdog its pulse feeds

**The unit `install-service` writes is `Type=notify`, with `NotifyAccess=main`, `TimeoutStartSec=15min`, `WatchdogSec=90` and `WatchdogSignal=SIGTERM`, `TimeoutAbortSec=75`. A daemon started with `--service-managed` tells systemd it is ready (`READY=1`) at its scheduler's first pass, and from then on feeds the watchdog (`WATCHDOG=1`) at once and every 15 seconds while the scheduler's pulse is fresh (decision 196). Once the pulse is stale the feeding stops, and 90 seconds after the last feed systemd stops the daemon in order and starts it again. `install-service` stops the old service and waits for it, then starts the new one without waiting. launchd has no watchdog, so on macOS nothing changes** (recorded 2026-12-01, decided by the maintainer 2026-12-01, #1919).

## Why

A daemon whose scheduler hung starts no backup while it still runs and answers, and systemd restarted it only when it exited (decision 196). The scheduler's pulse already says whether the loop passes, so it is what feeds the watchdog: a hang in any step of a pass stops the marks, and so the feeding.

The review of #1720's branch named what a watchdog must not break, and each finding is answered below: a first pass that waits for the keyring, an `install-service` that would wait for a start, the real-systemd contract test, long passes, the notification socket's variables and the margins between the limits.

## Decided

- **Ready at the first pass.** A first pass can wait 2 minutes for the keyring service (decision 116; a locked keyring parks only its run, decision 135), 2 for the network, a minute for each `command` secret of the first plan, and the store's migrations. A watchdog started before it would kill the daemon at every start, in a loop. So `READY=1` goes out at the scheduler's first pass, which starts the watchdog, and the first feed goes with it. `TimeoutStartSec=15min` (`platform::service::START_LIMIT`) outlasts all of those; a start past it hung, and systemd stops it, and `Restart=always` starts it again 10 seconds later. No `EXTEND_TIMEOUT_USEC` is sent: sent while waiting, it would make the start unbounded again. The use case looks at the pulse every second until then (`app::watchdog`).
- **Fed only while the pulse is fresh.** Every 15 seconds, or half the watchdog `WATCHDOG_USEC` gives when that is shorter, never more often than every 100 ms. `WATCHDOG_USEC` unset, zero or not a number keeps no watchdog: the daemon says it is ready and nothing more. `WATCHDOG_PID` naming another process keeps none for this one either.
- **Only under `--service-managed`.** A daemon started by hand from a terminal a service runs may inherit that service's `NOTIFY_SOCKET`; it tells it nothing. `NotifyAccess=main` keeps a child's notice from counting.
- **Told again until heard.** Each notice is one datagram on a socket of its own that never waits (`platform::service::SystemdNotices`, with std's `UnixDatagram`, no crate). A `READY=1` systemd didn't take is sent again a second later, until it is heard. A notice not heard is said once in the log, and its return once.
- **The socket.** `NOTIFY_SOCKET` names a path, or on Linux a name in the abstract namespace when it starts with `@`, which std reaches through `SocketAddrExt::from_abstract_name`. Any other address (`vsock:`, a relative path) is one the daemon doesn't tell.
- **An orderly stop.** `WatchdogSignal=SIGTERM` has the hung daemon make its usual stop: workers get their grace, the operation log closes. A daemon too hung to stop is killed after 75 seconds: a watchdog's stop is limited by `TimeoutAbortSec`, set as `TimeoutStopSec` is, so a user's `DefaultTimeoutAbortSec=` can't cut it short. The default, SIGABRT, would cut every worker off and ask for a core dump (decision 98).
- **The margins.** `WatchdogSec`, 90 seconds, holds at least two feeds, and outlasts a feed and the daemon's whole stop, 65 seconds, together: a stop the daemon makes of itself, a restart from Settings among them, feeds no more and is never cut short. `src/shutdown.rs` asserts both at compile time, as it does `KILL_AFTER`.
- **`install-service` waits for the stop, not the start.** A `Type=notify` start lasts until the first pass, and for a daemon refused the data folder another Ladderback holds it never ends, so a blocking `systemctl --user restart` would fail where #459 names the holder, and an upgrade's migrations could outlast its limit. It runs `systemctl --user stop`, waited for as #542 asks, then `start --no-block`.
- **Long passes need nothing more.** #1720 marks the pulse after each plan `start_due`, `start_due_maintenance` and `resume_queued` start, so a long healthy pass stays fresh, and the watchdog with it.
- **The real-systemd contract test** runs a program that says it is ready with `systemd-notify --exec`, from the service's main process. Without `--exec` (systemd before 254) the test is skipped.
- **macOS:** launchd has no process watchdog and sets no `NOTIFY_SOCKET`. Its agent is restarted only when it exits, and a paired machine's hub still shows a hung scheduler offline (decision 196).

## Residual

- **A scheduler that wedges again after each restart won't be alerted.** Decision 196 accepted this, and it stands. The pulse goes stale 5 minutes 30 seconds after the last pass, and the machine goes offline then. The last feed is at most then, so systemd stops the daemon about 7 minutes after that pass, the stop takes up to 65 seconds and the start comes 10 seconds later. The first pass after it connects again. So the machine is offline for under 3 minutes in each cycle of about 7 to 8½ minutes, well under the 15 minutes the hub waits before `machine.offline`, and nothing alerts it. What it leaves is a watchdog line in the journal at each restart and a climbing `NRestarts` in `systemctl --user show ladderback`. An alert of its own is left for when this is seen.
- **A daemon that hangs before its first pass is restarted every 15 minutes or so.** systemd stops a start not ready by then and starts it again 10 seconds later; a hang that comes back each time repeats it, with a `start operation timed out` line in the journal each time, and its hub never shows it online (decision 196).
- **One plan whose start alone outlasts the grace reads as a stall** (decision 196). Under the watchdog, that means a restart about every 8 minutes, and each restart's orderly stop cuts the other plans' running backups.
- **`systemctl --user restart ladderback` typed by hand now waits** for the first pass, seconds on most starts and up to 15 minutes on a slow one.
- **Going back to an older version** under this unit leaves a daemon that never says it is ready, so systemd restarts it every 15 minutes. After going back, run that version's `install-service`, which writes its own unit.
- **A unit written before this release stays `Type=exec`,** with no watchdog, until `install-service` runs again.

## Amends

- **Decision 64:** the unit is `Type=notify` with the settings above, and an install's last calls are `stop ladderback.service` and `start --no-block ladderback.service` in place of `restart ladderback.service`.
- **Decision 196:** "No process watchdog in this change" is done here, and its first residual is restated above.

## Rejected

- **`READY=1` at start, with a grace counted from it:** the waits before the first pass would count against the watchdog, and a watchdog long enough for them would be slow to catch a hang.
- **`TimeoutStartSec=infinity`:** a hang before the first pass would leave the daemon `activating` for good, with no restart, and a blocking `systemctl --user start` waiting forever.
- **A blocking start whose failure counts as success when the folder is held:** it still waits minutes for a start that waits for the keyring, and an upgrade's migrations still race its limit.
- **A crate for `sd_notify`:** two datagrams std can send, and no dependency to add.
