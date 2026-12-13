# Decision 215: A machine tells its own notification rules once of a forked recovery, and keeps that it did in its pin

**A machine that keeps a forked recovery in its pin tells its own notification rules once as `hub.forked`, with its hostname, when it first saw the two hubs, and both hubs by key fingerprint and recovery number. It keeps that it told them in its pin, bound to that fork, so a restart tells nothing again, a fork a token settled is never told again, and a later fork from the kit is told. On a healthchecks channel `hub.forked` pings `fail`.** (Recorded 2026-12-09, #2023; follows [decision 212](212-a-machine-that-sees-two-hubs-from-one-kit-stops-maintaining.md) and [decision 199](199-a-machine-alerts-its-own-rules-when-its-hub-is-unreachable.md).)

## Why

A forked recovery pauses every deletion on the machine until a person stops one hub and pairs the machine with a token from the other (decision 212). The machine's page, the repository list, `ladderback pair` and `hub-status` say so, but only to a person who looks. The machine's own rules reach a person who doesn't, and they are the rules it can reach whichever hub it follows, as with `hub.unreachable`.

- **Once per fork.** A fork lasts until a person acts, which may be days. One alert is enough to start that; repeating it would teach the person to ignore the channel.
- **Bound to the fork.** The pin's `fork-told` line names the fork by the two recovery keys the kit handed over to, in ascending order, and when the machine first saw them. Settling which hub the machine follows keeps those two keys, so it tells nothing new. A line naming another fork counts as none, so a later fork from the kit is told; a token that ends the fork drops the line.
- **Marked under the pairing attempt.** The mark is written with the pin read again while the attempt is held, and only while the pin still keeps that fork: a token may have ended it while the rules were told, and another fork been kept at the same instant.
- **Sent means a rule took it,** as decision 199: once a rule sends `hub.forked` the fork is marked told, whether or not its channel answered (decision 74). While no rule sends it, or the configuration can't be read, it stays to tell, so a rule added later tells it.
- **A slow channel holds up nothing.** On a held connection the rules are told while the heartbeats go on and the hub's commands are answered, as `hub.reachable` is. The mark, which takes the pairing attempt, is written after the telling, so no heartbeat holds the attempt from a pairing on the page. After a session that ended, a `hub.unreachable` due then is told first, and the wait before the next connection runs while the fork is told.
- **Public facts only.** The event carries key fingerprints and recovery numbers, which the machine's page shows too. No secret reaches it (I4), and telling changes nothing the machine runs (I1).

## Consequences

- The machine looks for a fork to tell after each session that ends, at a held connection's first look and every 15 minutes while it holds. It tells it whether its hub approved it, holds it pending or refused it: unlike `hub.unreachable`, the fork is the machine's own finding, not its hub's answer.
- A pin that can't take the mark is logged once per fork and daemon start; the fork is kept in memory as told until the pin takes the mark, or a look sees the pin keep no untold fork of it, so it is told once more at each daemon start until then. A later fork of the same keys and instant is then told, its refused mark logged again.

## Known limits

- **One repeat per daemon start while the pin can't take the mark**: a pin with no room left, or one that can't be written.
- **One repeat after a crash** between telling the rules and writing the mark, or after a macOS power cut: the pin is written with `fsync`, not `F_FULLFSYNC` (#2135).
- **One repeat when the hub connection fails while a channel is slow**: the failure ends the telling on the held connection before a rule's answer is taken, and the look after the session tells the rules again.
- **A next connection late by one channel's telling, once a fork,** its secrets read and its delivery timeout, when a channel takes `hub.forked` longer than the wait after a session that ended: the channels are told together, and the telling isn't cut short, so the fork isn't told twice. A `hub.unreachable` that falls due meanwhile, or that no rule took, as when the configuration couldn't be read, is told only after that telling and the next connection.
- **`hub.refused` adds a telling of its own (#2031, 2026-12-13).** The same pause tells a streak of refused sessions after the fork, so the next connection can be late by one channel's telling of each, and a `hub.unreachable` that falls due during a slow `hub.refused` telling waits for it too.
- **Up to 15 minutes late for a fork kept while a connection holds**, as when the person gives the machine another hub's address: the held connection looks again only every 15 minutes.
- **A later fork of the same keys and instant marked untold** when the pin keeps it before the earlier fork's mark is taken, while that fork is being told or its mark is refused: the pin names a fork by its keys and instant only. It needs a fork kept again at the same second, which `fork-ended` refuses on the same pin.
