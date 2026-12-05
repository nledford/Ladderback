# Decision 206: Stop retention's rclone with its process group

**On Unix the daemon starts each `rclone version` and `rclone serve` for a retention evaluation as the leader of a new process group. When it stops that child, it sends SIGKILL to the group before reaping the leader and joining the output reader** (recorded 2026-12-05, §4.1, #345).

A wrapper can run rclone without replacing itself with `exec`. Killing only the wrapper leaves rclone serving and holding the write end of the pipe. In that case, even an evaluation whose start deadline has expired waits for the reader until rclone exits. Group signaling also works when the wrapper has already exited: keeping it unreaped until the signal prevents its identifier from being reused for a different process group.

The [spawn gate](58-one-child-starts-at-a-time.md) still covers each spawn alone. The group is set as part of the spawn, not afterward, so the wrapper and any child it starts inherit it from the beginning. The deadline, output caps and redaction do not change. This covers the daemon's own retention evaluation; a worker's subprocesses still belong to the worker's group.

In a foreground terminal, the new groups no longer receive Ctrl-C directly. Daemon and local MCP session shutdown seal the rclone registry and kill its active groups before abandoning blocking tasks. A spawn that races shutdown is stopped as soon as it returns while the process is still alive. The server uses null stdin and stdout and still pipes stderr for the address and masked logs, so terminal job control does not stop an ordinary wrapper that writes to stdout.

The daemon handles a terminal hangup as an orderly shutdown. An interrupted local MCP session kills its registered groups before ending with the original signal. Like the daemon's signal handlers, its watcher takes ownership of the watched signals, even when the launcher ignored one.

**Limits:** Shutdown cannot wait for a stalled `exec`, such as a wrapper on a hung mount. If the process exits before that spawn returns, the command can outlive shutdown, as it can if the daemon is killed abruptly. A descendant that deliberately leaves the group is not stopped by the group signal; if it keeps an output pipe open, the evaluation can still wait for it. Off Unix, only the direct child is stopped at evaluation cleanup.
