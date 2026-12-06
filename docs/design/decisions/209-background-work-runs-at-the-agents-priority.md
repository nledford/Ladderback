# Decision 209: Background work runs at the agent's priority

**A backup, a forget, a rewrite, a prune and a check run in a worker that lowers itself to the agent's priority before it reads anything, and the hooks around a backup are started already lowered. An agent given no `nice` works in the background: nice 19 for all of them, with the idle I/O class on Linux and the background policy on macOS for a backup, and the lowest best-effort I/O level on Linux for maintenance and hooks. One given a `nice` runs at that value. The system's own tools do the lowering, so Ladderback stays free of `unsafe` code: `renice`, `ionice` and `taskpolicy` run on a worker's process ID, and `nice` and `ionice` run a hook** (recorded 2026-12-05; the maintainer chose the background default, and maintenance's disk for hooks, on 2026-12-05, in #2041).

**Amended 2026-12-06 (#2064):** a part of the priority the system didn't lower is also a `priority-not-lowered` warning on the operation, so the run ends as succeeded with warnings rather than looking as lowered as asked. A worker sends one for each part right after `Started`; the run attaches one for each part each hook didn't get. The warning carries the part, `cpu` or `disk` (the background policy on macOS is the disk), and a closed reason, `refused`, `timed-out` or `tool-missing`; the system's own words stay in the daemon's log alone (I4). A hook whose tools didn't answer within 2 seconds names each part its lowering asks for as `timed-out`.

Like any warning, it makes a backup tell `backup.warning`, with `priority-not-lowered` in `{code}`, rather than `backup.succeeded`, so a person who asked for background priority hears that it isn't working, once per run while the system keeps refusing. It doesn't raise a machine's attention: the hub's coverage counts a run that succeeded with warnings as covered.

## Why

`[agent] nice` was parsed and checked, and nothing applied it: workers, hooks and maintenance ran at the daemon's priority. On a desktop used for games, a backup's start (the scan of the source, the index load, chunking and compression on every core) took the processor and the disk from the game, which stuttered (#2041).

- **Background by default.** A backup has hours to run and a person at the machine has none to spare, so the work that runs on its own steps aside as far as the system allows. On Linux, the idle class gives the disk to a backup only when nobody else wants it, where the disk's I/O scheduler honors I/O classes (BFQ, and mq-deadline in part). Many NVMe drives use the `none` scheduler, where the class does nothing and nice 19 alone gives the relief. On macOS, the background policy throttles the processor, the disk and the network together.
- **Maintenance keeps its turn at the disk.** A prune, a check, a forget and a rewrite hold the repository's lock, which every other machine backing up to that repository waits for. An idle disk class could starve them on a busy disk and hold that lock for hours, so on Linux they take the lowest best-effort level: still last among the rest, but served in their turn. On macOS they are reniced alone, outside the background policy, which also throttles network I/O: work that holds a lock should finish. This refines the background default for the work that holds the lock; it doesn't reverse it.
- **A hook keeps its turn at the disk too.** A hook has a fixed 5-minute timeout the person can't raise, and a common one, a database dump before the backup, writes a lot. On a disk that is never idle, the idle class could run it past that timeout and fail a backup that ran before this decision. So a hook takes maintenance's lowering: nice 19, with the lowest best-effort level on Linux, and on macOS nice alone, outside the background policy, which would also throttle its disk and network.
- **`nice` opts out of the background.** An agent given a `nice` runs at that value, and on Linux its I/O takes the best-effort level the kernel derives from it. A disk that is never idle can hold an idle-class backup back past its deadline; a `nice` is the way out. `nice = 0` asks the system for nothing.
- **A check or a forget a person starts is lowered too.** It holds the repository's lock as a scheduled one does, and a person doesn't wait on its result the way they wait on a restore or a preview.
- **What a person waits for runs at the daemon's priority:** a test of a repository, its creation, a prune's preview, a listing, a browse, a find, a restore and a download. Lowering them would slow what someone is watching.
- **Read at each start.** The priority is read from `config.toml` as each worker and hook starts, so a change applies from the next job without a restart. A configuration that doesn't answer within 2 seconds, on a file system that stalls, leaves the default, the background, with a warning: the read comes before the start's own timeout, where nothing could stop the job.

## How, on each platform

| Part | Linux | macOS |
|---|---|---|
| Nice | `renice <n> -p <pid>` | `renice <n> -p <pid>` |
| A backup's disk | `ionice -c 3 -p <pid>`, else `ionice -c 2 -n 7 -p <pid>` | `taskpolicy -b -p <pid>` |
| Maintenance's and a hook's disk | `ionice -c 2 -n 7 -p <pid>` | nothing |

`renice` takes the bare value, which util-linux and the BSDs both read as absolute, where `-n` is a step in some versions. The idle class falls back to the lowest best-effort level where the kernel refuses it. `taskpolicy -b` sets `PRIO_DARWIN_BG`, which `ps -o pri=` shows as 4. A process whose current nice can be read and is already the nice asked for, or politer, as under a service started at `Nice=10`, isn't reniced: an unprivileged user can't raise it, and that is no refusal. Where the current nice can't be read, `renice` is tried, and a refusal is reported as one.

A process whose I/O class is idle already, as under a service started with `IOSchedulingClass=idle`, isn't raised to the lowest best-effort level either. A worker reads its class with `ionice -p <pid>` first, and the daemon reads its own as it tries the tools, which a hook inherits. Where the class can't be read, the level is asked for, as before.

Each tool is found at a fixed path, never on the `PATH`, which a worker's scrubbed environment may not hold: `/usr/bin`, `/bin`, then `/run/current-system/sw/bin` for NixOS, and `/usr/sbin/taskpolicy`. Its arguments are the process ID and a checked number, nothing secret (I4); it runs with an empty environment, through the spawn gate (decision 58), and is killed and reaped if it hasn't ended within 2 seconds. This lives in the platform adapter behind the `ProcessPriority` port; which lowering each kind of work gets is the domain's rule (`Priority::lowering`).

The worker learns its lowering from its command line, `ladderback worker --priority 19/idle`, `19/lowest-best-effort` or `7/as-started`, not from its job, because it lowers itself before it reads the job. The argument holds no secret, and `ps` shows it.

A hook is started behind tools that run a command after their own arguments, each ending its options with `--`: `nice -n <step> -- ionice -t -c 2 -n 7 -- <hook…>` on Linux, and `nice -n <step> -- <hook…>` on macOS. `-t` runs the hook even where the kernel refuses the class as `ionice` starts it, rather than failing the hook. `nice` adds its step to the daemon's own nice, so the step is the nice asked for less the daemon's, and there is none where the daemon is already as polite.

The hook runs at its priority from its first instruction: nothing it starts is left at the daemon's, no process ID is used once the hook could be reaped and its ID reused, and nothing comes between its start and the reading of its output, so its timeout covers the hook alone. The tools add fixed paths, constant options and a number to a command line that already holds the person's configured command, and nothing secret (I4).

The daemon tries each of these tools as it starts, on `true`, at most 2 seconds each, on the blocking pool, so no hook waits for them. It keeps what it found once every tool answered. A tool that didn't answer in time, under load at login or behind a start that stalled, is tried again at the next hook's start, which waits no more than 2 seconds for it, before its timeout starts.

`ionice` is tried as `ionice -c <class> -- ionice -t -c <class> -- true`, so a refused class shows, and an `ionice` without `-t` (BusyBox's) is left out. A tool that isn't there, or that the system refuses (`ionice` in a container that allows no change of I/O class), is left out of every hook's start, with one warning per hook, rather than making the hook fail where it would have run. Each tool's 2 seconds include its wait for the spawn gate, so a start elsewhere that stalls can't hold a worker's lowering or a probe past them.

The runner looks up the hook's program on the hook's `PATH` itself, or in `/bin:/usr/bin` as libc does where it has none, so a program that isn't there is still a hook that wasn't started, not a tool's failure. The lookup reads the file system, so it runs inside the start's bound on the blocking pool, as an `exec` does (decision 58): on a hung mount the hook times out rather than holding the runtime. Any execute bit counts, as this user's needs `access(2)`, which needs `unsafe` code or a new dependency.

## Routes not taken

- **A system call from Rust.** `nix` 0.31 has no `setpriority`. `rustix` 1.1.6, already in the tree through `xattr`, has a safe `setpriority_process`, but using it makes it a direct dependency, which needs the maintainer's approval. Neither crate has a safe `ioprio_set` or `PRIO_DARWIN_BG`, so the tools would be needed for the I/O anyway, and one mechanism for all three parts is simpler.
- **A `pre_exec` hook in the daemon.** It is `unsafe`, which Ladderback doesn't use while a safe route exists (§13.5, item 6).
- **Wrapping the worker** as a hook is wrapped. The worker is Ladderback's own program: it lowers itself before it reads anything, which needs no probe of the tools, and says what was refused in its own events.
- **Lowering a hook by its process ID once it has started,** which this decision first did. A lowering still pending when the hook's timeout gave up on it could reach a process that had taken the hook's reused ID; its wait stood between the start and the reading of the hook's output, so a hook that filled its pipe stalled; and a process the hook started first kept the daemon's priority.
- **Idle I/O for maintenance too.** Simpler, and the starving described above, with other machines waiting on the lock.
- **The idle class for hooks,** as for the backup they run around, which this decision first did. A hook's fixed timeout made it the riskier choice.

## Costs

- **A short window.** A worker runs at the daemon's priority from its start until the tools return, a few milliseconds, before it reads anything. A hook has no such window.
- **A missing tool means normal priority.** Where a tool isn't installed (a minimal container) or the system refuses a part, that part stays as it was, and one warning in the daemon's log names each part refused, once per worker and once per hook, as does one `priority-not-lowered` warning on the operation (amended above). The job runs on and its outcome doesn't change.
- **Up to three short processes per job:** `renice`, and on Linux `ionice` once or twice, or for maintenance once to read the worker's class and once to set it; `ps` once more on macOS to read the current nice. The daemon runs up to four more as it starts, to try the tools a hook starts behind, and again at a hook's start while one of them hasn't answered.
- **What the daemon found at its start stays,** once every tool answered. A tool installed later, or the daemon's own nice or I/O class changed while it runs, is seen at its next start.
- **A hook whose program can't be run by the system** (a script whose interpreter is missing, or a file only another user may run) ends with the status of the last tool before it, rather than as a hook that wasn't started: 127 or 126, from `ionice` on Linux and from `nice` on macOS, with the tool's message in the hook's stderr.
- **What a hook leaves running keeps its priority.** A process a hook starts and leaves running, a mount helper (`rclone mount --daemon`, `sshfs`) or a `nohup` job, runs at the hook's lowered priority for as long as it lives, after the backup too.

## Left out

- **A maintenance scenario of its own.** A forget, a prune and a check run in the same worker as a backup, started by the same engine with the same argument; only the job's kind, and so its disk, differs. A unit test pins which kinds get which lowering, and the platform's tests read a maintenance lowering back from the system. The `@e2e` scenarios read a backup's worker and a hook from the system, and one goes through the daemon and its `config.toml`.
- **The daemon itself,** which serves the web UI, and its tidy of the cache folder at start, which runs inside it.
- **The `[agent] nice` range.** It stays 0 to 19, absolute.
