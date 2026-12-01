# Decision 196: What tells that a daemon's scheduler stopped

**The scheduler marks each pass of its loop on the monotonic clock, its pulse. A paired machine holds a connection to its hub only while the pulse is fresh: it connects only after the scheduler's first pass, and lets go of its connection once the scheduler hasn't passed for 5 minutes and 30 seconds, so its hub shows it offline and alerts it as any machine offline (decision 168). On Linux the systemd unit is `Type=notify` with a watchdog the daemon feeds only while the pulse is fresh, so systemd restarts a daemon whose scheduler stopped. macOS has no process watchdog** (recorded 2026-12-01, decided by the maintainer 2026-11-30, #1720).

## Why

A heartbeat proves the daemon's sync task is alive, not its scheduler: the two are separate tasks. A daemon whose scheduler hung, on a store lock for one, kept beating, so its hub showed it "Online now.", kept its prune holds fresh and never alerted it offline; and the missed runs went unannounced, since the scheduler is what announces them. Nothing on the machine watched either: systemd restarted the daemon only when it exited, and launchd's `KeepAlive` is the same.

Letting go of the connection reuses what the hub already does for a machine that stops: offline on the dashboard, its prune holds and its commands forgotten, and `machine.offline` once 15 minutes later. No message changes, so an older hub alerts a stalled machine of this release too.

## Decided

- **The pulse.** `domain::execution::pulse::SchedulerPulse` keeps when the scheduler last passed, on the monotonic clock, none before its first pass. It is stale before the first pass, and once the last pass is more than `WAKE_CHECK_EVERY` (30 s, the longest the loop waits between passes) and `PULSE_GRACE` (5 minutes) old. The grace outlasts the 2 minutes a catch-up after a wake waits for the network within one pass. Monotonic time stands still while the machine sleeps, so a sleep never makes the pulse stale.
- **Each pass ends with a mark.** The scheduler marks its pulse after it has started what is due and before it waits, so a loop that hangs in any of its steps stops marking it.
- **The sync is gated.** `SyncWithHub` looks at the pulse before each connection and at each of its turns on a held one (every 2 seconds). While it is stale, the machine opens no connection and looks again every 2 seconds; a connection it holds ends with `SyncFailure::Stalled`, and the machine closes it, so the hub hears it end at once rather than 90 seconds later. A pulse going stale after it was fresh is said in the daemon's log once, and so is its return. A machine never connects before its scheduler's first pass, so a daemon that starts and hangs at once never shows online.
- **The pulse is a shared type, not a port.** `app::pulse::Pulse` holds a `SchedulerPulse` behind a mutex, read and marked on the `Clock` port, and the composition gives the one instance to the scheduler, the sync and the watchdog's feed, as it does `RunningBackups`. It reaches no system: nothing to fake or to adapt, so a port would only hide one in-memory value behind a trait whose single implementation is the fake, with a contract suite that tests the mutex. It is in memory only: a daemon that starts again starts with a pulse its scheduler hasn't marked yet.
- **systemd's watchdog (Linux).** The unit `install-service` writes is `Type=notify` with `NotifyAccess=main`, `WatchdogSec=120` and `TimeoutStartSec=infinity`. The daemon sends `READY=1` once it listens, however long its start took, and then `WATCHDOG=1` every 30 seconds while the pulse is fresh, over a `UnixDatagram` from std to the socket `NOTIFY_SOCKET` names, with no new crate. A daemon whose scheduler stops is restarted by systemd 2 minutes after its last feed, about 7 minutes and 30 seconds after the scheduler's last pass. Only the main process may notify, so a worker can't feed it. A daemon systemd didn't start, `serve` from a terminal or a container, has no `NOTIFY_SOCKET` and feeds nothing.
- **macOS has no process watchdog.** launchd restarts only a daemon that exits, so there the hub's offline alert is all that tells of a stopped scheduler.

## Residual

- **A daemon whose scheduler wedges after its first pass flaps under systemd's restarts.** Each restart passes once, connects and shows online, then stalls again, so the machine is offline for about 7 minutes and 30 seconds at a time, under the 15 minutes the offline alert waits, and no alert is sent. The flapping shows in systemd's journal and on the hub's dashboard; a later decision may count restarts.
- **The scheduler must pass within 2 minutes of the daemon listening,** since systemd's watchdog starts with `READY=1`, and the scheduler's first pass waits for the queue left from before the start to be handed on (decision 73, point 2). A queue that takes longer gets the daemon restarted.
- **A stalled machine is alerted about 20 minutes and 30 seconds after its scheduler's last pass**: 5 minutes 30 seconds for the pulse, then decision 168's 15 minutes.
- **The leases a stalled machine holds age out** rather than renew through its sync (I1), as they should for a machine that can't run maintenance.

## Amends

- **Decision 73, point 4:** the scheduler marks its pulse at each pass, before its wait.
- **Decision 159:** an approved machine holds its connection while it runs *and its scheduler passes*; it connects only after the scheduler's first pass, and lets go of the connection, closing it itself, once its pulse is stale.

## Rejected

- **The heartbeat carries the scheduler's age, and the hub alerts `machine.stalled`:** clearer words, but a meaning change to the sync protocol (§7.2) for what the offline alert already says.
- **The hub infers a stall from overdue plans,** which can't tell a stalled scheduler from a plan whose conditions held its runs.
- **A watchdog fed from the sync task or on a timer,** which proves the daemon alive and not its scheduler, the gap this closes.
- **A port for the pulse** (above).
