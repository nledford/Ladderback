# Decision 244: How does the tray's state model read the daemon, and what does it show?

**The tray's state model (#1352) settles what [decision 242](242-the-tray-is-a-second-binary-on-a-local-socket.md) leaves to it: two more reasons the tray can't read Ladderback, when it reads the data folder's lock, how it waits between tries and when that wait starts over, which operations it hides, how it reads a plan state it doesn't know and a prerelease, and why it needs attention. `FollowDaemon::next` is cancel-safe, `try_now` cuts a wait short, and the status is read again at least every five minutes** (recorded 2026-12-18, §3.1, §3.2; #1352). It adds to decision 242 and changes none of it.

## Why

Decision 242 gives the tray's shape: a second binary that reads the daemon's status and events over the local socket, and tells why it can't by the data folder's lock. The state model, in `domain::desktop` and `app::tray`, met questions it doesn't answer, and an adversarial review of #1352 found rules the code had made with no decision behind them. This records them, so the adapters (#2456, #2459) and the shell read one rule.

## The decision

1. **Two more reasons the tray can't read Ladderback.** *The data folder's lock unreadable* (`CantRead::LockUnreadable`): nothing answers, and the lock file can't be read, so who holds it can't be told. *An answer it can't read* (`CantRead::AnswerUnreadable`, `FeedError::Unreadable`): Ladderback answered, but the answer was an error of its own, was cut off after it connected, or doesn't parse, as two dirty builds at one commit can. Something serves the socket, so the lock isn't read for it.
2. **The lock, at most once a minute in the process,** whether Ladderback answered since or not: a daemon its service manager restarts every few seconds would otherwise have each start meet the tray's shared lock. Between reads, the last reading stands, judged at the time of each try. The service's process is asked for only when a process holds the lock.
3. **Starting.** The installed service's process took the lock under a minute ago, or at most 5 s ahead of this machine's clock (`LOCK_TIME_AHEAD`). A lock time further ahead reads as running but not answering on this machine, with that time, rather than as a start for as long as the clocks differ.
4. **The wait between tries** is 1 s, doubled after each to at most 30 s. It starts over only after a stream that held: one that told of an event, or lived a minute (`STREAM_HELD`). A status read alone doesn't count, so a daemon that ends each stream at once is tried every 30 s, not every second.
5. **A change on its own, on time.** While it can't read Ladderback, the tray wakes at the earlier of its next try and the time its state changes on its own, and works the reason out again from the lock as last read: a start turns to running but not answering a minute after the lock was taken, with no read. A time to read the status again at or before the read is taken as none.
6. **Cancel safety.** `FollowDaemon::next` may be dropped, as a `select!` against the menu's channel does, and called again: the events stream, a status read it began and the wait for the next try are kept, and a wait begun again neither starts over nor doubles. `try_now` cuts a wait short, as Start Ladderback (#2456) needs; while the daemon is followed there is no wait to cut.
7. **What the tray hides.** A download (its browser shows it), a repository's setup, a listing (`identify`, `ls`) and a test's scripted job. Forget, prune, check and adoption show as maintenance.
8. **A plan state the tray doesn't know**, which a later minor added (the wire's `Unknown` from 1.0, decision 242), counts as a plan, so the tray never says nothing is set up yet, and adds no outcome of its own.
9. **Needs attention, for the tray's attention reasons:** Full Disk Access missing; a repository that can't be read; one that needs attention (decision 231); an overdue plan; and a repository's scheduled maintenance skipped three times in a row, which makes the machine need attention in coverage too (decision 198). They are the tray's own rule over this machine's status, not the machine's **Needs attention**: a failed plan is the tray's Failed, no plans its Nothing set up yet, and a machine that hasn't reported is the hub's alone.
10. **Builds.** From 1.0, when either side is a prerelease, the two read each other only at one version. A clean release is read by its version alone, so its commit isn't compared, and a release stamped with no commit, which the build stamp never makes, still reads by its version.
11. **The service's process** is asked of `DataFolderHolder::service_process` until #2456 extends `ServiceManager` with the query decision 242 gives it; the method moves there then.
12. **A read at least every five minutes.** While it follows Ladderback, the tray reads its status again 5 minutes (`STATUS_READ_EVERY`) after it last did, with no event, or at the time the status says it changes on its own when that comes first. The daemon sends no event when an operation is queued, a plan is added, removed or edited, Full Disk Access is checked again or a scheduled maintenance run is skipped, so a state those change would otherwise stand until an unrelated event. The 5 minutes count from the last read in monotonic time, so a `next` dropped and called again doesn't put the read back; a read after an event puts the next one back.

## Rejected

- **Reading the lock anew after each answer.** A daemon that crash-loops answers, drops and restarts within seconds, and each cycle's read would meet its next start.
- **An unreadable answer as not answering,** the only error the adapter had: the tray would drop a working stream, read the lock with a socket served, and say Ladderback runs without one.
- **Starting the wait over on any status read:** a daemon that drops each stream at once would be tried, with three requests, every second.
- **A start for any lock time ahead of the clock:** a lock file an hour ahead would read as starting for an hour.
- **Trusting the events alone until the daemon sends one for each change** (filed as an issue for the missing events): until then, a person who adds their first plan would see **Nothing set up yet** until that plan's first backup starts.
- **Reading the status more often than every 5 minutes:** each read is a request the daemon answers in full, and the events already cover what changes most, operations starting and ending.
- **Reusing `fleet::Older` for a different build:** its sides are a machine and its hub, and its `BeforeTheCheck`, a machine that named no build, can't happen between a tray and the daemon it read. The tray's `Older` takes its name for the same idea instead: two builds of one version are `AnotherBuild`.

## Risk that remains

- Between reads, the reading can be up to a minute old: a daemon that stopped within the minute after the tray last read its lock reads as it did then until the next read.
- A status change the daemon sends no event for shows up to 5 minutes late: an operation queued (Waiting), a plan added, removed or edited (Nothing set up yet, Failed or Overdue for a plan that went away), Full Disk Access checked again, and a third skipped maintenance run. The issue for the missing events tracks it.
- The tray's attention reasons and coverage still differ where the plan state and coverage do ([decision 243](243-a-plan-is-overdue-once-it-missed-a-run.md)): a plan with no schedule never backed up is a reason in coverage, not here.
- Left to later work: on a paired machine, a hub unreachable past its threshold; times relative to now ("2 hours ago"); and waiting held back by a run condition.
