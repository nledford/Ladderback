# Decision 221: A guard stops a child's group when its starter dies

**On Unix, each `rclone version` and `rclone serve` the daemon starts to evaluate retention starts in the process group of a lifeline guard, started first: `ladderback guard --v1 --starter <pid> --grace-ms <n>`, the daemon run again with an empty environment. The guard holds the read end of a pipe only the daemon writes to, and stops its group (SIGTERM, then SIGKILL once the grace has passed) when that pipe ends or carries anything but the release byte, or when its parent is no longer the daemon. The `rclone` is still the daemon's own child, started into the guard's group; the registry of [decision 206](206-rclone-stops-with-its-process-group.md) holds the guard's group** (recorded 2026-12-12, #2042).

## Why

- **A daemon that dies without its sweep left `rclone` running.** Decision 206's sweep runs only on an orderly stop. A daemon ended by `SIGKILL`, the out-of-memory killer, a crash, or a `SIGHUP` from a closed terminal left a wrapped `rclone`'s group serving the repository. Something has to outlive the daemon to stop it, and the only thing that can is another process.
- **One guard per child, not one per daemon.** A guard per child needs no protocol for adding and removing groups, and its group is its own: its process ID names the group, and while the daemon holds it unreaped no other process can take that ID, so a kill never reaches a stranger.
- **The pipe's end isn't enough on its own.** A start forked by another thread holds a copy of every descriptor until its `exec`, the lifeline's write end included ([decision 58](58-one-child-starts-at-a-time.md)), so the pipe can stay open a moment after the daemon died. The guard also checks every 250 ms that its parent is still the daemon: a dead parent's children are given to another.
- **The child stays the daemon's.** The daemon starts `rclone` into the guard's group with `process_group`, so its pipes, exit status and start errors are what they were. A guard that ran the child itself would have to pass all of that through.
- **The guard is this program.** The daemon starts its workers by running itself; a guard is started the same way, so nothing more is installed. A test binary runs the guard through `testkit::guard_entry!`, since a library's tests can't reach the `ladderback` binary.

## Consequences

- **A crate of its own, `lifeline`,** beside `spawn-gate`: shared infrastructure, not an adapter. `engine` and `hooks` depend on it; the composition builds the `Guard` and hands it to `RusticRetention::new` and `ProcessHookRunner::new`. It is mutation-gated on pull requests: no child the daemon guards outlives it, and the guard gets none of the daemon's environment (I4).
- **Started under the gate, waited for outside it.** The guard's start takes `spawn_gate::Held`, which only `spawn_gate::hold_with` makes, so its lifeline is close-on-exec before any other start can inherit it. Its ready line is waited for within the open's start deadline, outside the gate. A guard that doesn't start or isn't ready fails the open: `rclone` never starts unguarded.
- **What the guard refuses.** It exits 2 and signals nothing unless its arguments are exactly a guard's (`--v1`, a starter ID, a grace of at most 60 s) and it leads its own group, so a stray run can't reach its caller's group. It outlives SIGTERM, SIGINT, SIGHUP and SIGQUIT sent to its group, and dies with its group's SIGKILL.
- **No grace for `rclone`.** It holds nothing a SIGTERM would let it put right, so its guard kills at once: SIGKILL alone, with no SIGTERM first, as for any guard with no grace.
- **Only the ready line.** The guard writes its ready line on stderr and then holds the pipe no longer; the starter reads to that end and refuses anything more, so a program that only looks like a guard isn't taken for one.
- **Its own failure.** A guard that can't start, or isn't ready within the open's start deadline, fails the open with words of its own ("Could not start Ladderback's guard for rclone …"), not rclone's, since the person's rclone is not what failed: on Linux, an upgrade that replaced the program under a running daemon is the likely cause.
- **On Linux the guard is named `lb-lifeline`,** without "ladderback" in it, so `pkill ladderback` and `killall ladderback`, which match the daemon by its name, leave the guard to stop what the daemon started.
- **Stopping and reaping.** The daemon's stop kills the guard's group, waits for `rclone`, and then lets go of the guard: a reaper thread reaps it, so a drop never waits. Decision 206's fallback that killed the child alone only when its group couldn't be signaled is gone: the guard's group can always be signaled while the daemon holds the guard. In its place the stop always kills the child by its own ID too, after the group: the child is no longer a group leader, so it can leave the group (`setsid`), and its unreaped ID is still its own. The registry holds the child's ID with its guard's group, so shutdown's sweep kills both as well, even when shutdown abandons the evaluation that would have stopped the child.
- **A guard says it is ready only once nothing of it holds the starter's pipe:** it points its stderr at `/dev/null` first and writes the ready line through a copy it then lets go of. One that can't refuses at once, without a word, so its starter fails the open at once rather than at its deadline.
- **Hooks too (#2252).** Each hook starts the same way, in its own guard's group, with the hook timeout's 5 s grace: a daemon that dies sends the hook's group SIGTERM, and SIGKILL 5 s later, so a hook may let go of a lock or a mount as at its timeout. The composition hands the same `Guard` to `ProcessHookRunner::new`.
  - The guard's start and ready count against the hook's gate limit: a guard not ready within it times the hook out, as a start not made within it does, and one that can't start or ends first leaves the hook not started. A guard given up on is killed then, not once the gate comes free.
  - A hook lets its guard go as soon as it is reaped, before its output pipes are let go through the gate.
  - The hook isn't its group's leader any more: `kill 0` in a hook reaches its group, and `kill -- -$$` doesn't.
  - A hook that ends by itself, or on its timeout's SIGTERM within the grace, lets its guard go, which signals nothing, so what it left running runs on ([decision 34](34-a-hooks-output-after-the-hook.md)); one killed at the end of the grace takes its guard and group with it.
- **A daemon run under `nohup`** ignores a hangup, as the person meant it to: it keeps serving, and its `rclone` keeps running.

## Known limits

- **Off Unix, nothing changes:** there is no guard, and only the direct child is stopped.
- **Up to 250 ms** after the daemon dies, and longer if the system is starved, `rclone` still runs.
- **A guard killed alone** (`kill -9` by its ID) stops nothing if the daemon then dies too; while the daemon lives, its own stop still kills the group, which the guard's unreaped zombie keeps valid.
- **A descendant that leaves the group** (`setsid`) is not stopped by the guard, as under decision 206. The daemon's own stop still kills `rclone` itself by its ID, but a daemon that dies leaves one that left the group running.
- **`pkill -9 ladderback` on macOS** matches the guards as well as the daemon, since `pkill` matches any process whose name holds the word, and macOS takes a process's name from its executable, which can't change safely. The guards die with the daemon, and a wrapped `rclone` in their groups runs on: nothing is left to stop it. A plain `pkill ladderback` (SIGTERM) does no harm: the guards outlive SIGTERM, and the daemon's orderly stop kills the groups. Only an exact match, `pkill -9 -x ladderback` or `killall -9 ladderback`, spares the guards. On Linux the guard's own name keeps it out of both.
- **A member that runs as another user** (a wrapper that runs `rclone` through `sudo`) refuses the guard's signals, as it refuses the daemon's.
- **On macOS a process forked by a member while `killpg` runs may escape the signal** [INFERENCE: not shown, the kernel doesn't promise otherwise]; on Linux `kill` of a group reaches a child forked meanwhile.
- **Password commands** aren't guarded yet; they follow in #2042's next pull request.

## Considered

- **One guard for the whole daemon,** told of each group over a pipe: a protocol, and a guard that has to track groups whose IDs can be reused.
- **Linux's `PR_SET_PDEATHSIG` on the child:** it fires when the thread that forked the child exits, not the process; it is Linux-only, and setting it in the child needs `pre_exec`, which needs `unsafe`, which the workspace forbids.
- **The guard as the child's parent,** running `rclone` itself: the daemon would lose the child's pipes, status and start errors, and the guard would have to carry them.
