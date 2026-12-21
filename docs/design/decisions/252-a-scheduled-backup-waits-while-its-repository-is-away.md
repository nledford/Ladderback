# Decision 252: What does a scheduled backup do when its repository's disk is away?

**A scheduled, catch-up, retry or owed backup whose repository is away, certainly absent by its recorded ID, is skipped as `repository-away` with no operation, notification or retry. The plan keeps it as one pending run, which is no operation and holds off nothing, and runs it once when the repository is back. Anything less certain runs and fails as today. The plan turning overdue, and `backup.overdue` once per episode, bound the silence. A run a person starts is refused with `repository-away`. This amends I8's wording and decisions 183 and 184** (recorded 2026-12-19, §0, §5, §6.1, §9; #1398, #1750).

## Why

A person backs up to an external disk that is unplugged most of the day. Today a backup never creates a repository or its root folder, so an empty mount point is never written to: the run fails as `repository-config-not-found` (no folder), `repository-not-found` (an empty folder, decision 53) or `repository-replaced` (another repository there, decision 57). Nothing reaches the system disk. What is left is noise: every scheduled run is a failed backup, its `backup.failed` and the plan's retries, all day. Alert fatigue is how a real failure gets missed.

## The decision

1. **Away.** A repository is away only when its entry records a repository ID (decision 57) and every half of every location (decision 80) is a local folder (local or OpenDAL `fs`) that either:
   - the file system answers "not found" for, or
   - is there, can be read, and holds nothing of a repository.

   The path is resolved exactly as the worker resolves it, with no `~` expansion. Any other answer is uncertain, and so is a look that times out: a permission refused, an I/O error, a stale or disconnected mount, no recorded ID, or any remote location. An uncertain run goes ahead and fails as today. A unit case pins that a permission or I/O error is never away.
2. **When it's looked at.** A run is looked at when it comes due, before it takes a place in the queue and before any secret is resolved, so a password file on the away disk can't fail it as refused. A run already queued (an owed run, or one waiting its turn under `concurrency`) is looked at as it reaches its turn; if away, its queued row moves to the skipped runs in one transaction, as decision 184's skip does.
3. **Skipped, quietly.** The skip is a `skipped_runs` row of the plan with the reason `repository-away`: no operation, no `backup.failed`, no retry.
4. **The pending run.** While the repository is away the plan holds one pending run, the latest skipped, with its trigger. It is no operation and no waiting activity: the plan's activity stays idle, and nothing holds off its overdue instant (decision 243). It is kept in `away_runs` (§9), so it outlives a restart. A plan that doesn't catch up holds none: its next scheduled run looks again.
5. **An owed run that meets an away repository** becomes the plan's pending run and keeps the trigger `owed`; its outcome, once it runs, is the cut-off backup's one report (I8). While the repository is away the plan's next scheduled run doesn't drop it (decision 183, point 3); it is reported `backup.missed` only when its plan is removed, stops catching up or is no longer scheduled. I8's row in §0 says so with the pull request that builds it (#1398), which adds its enforcement and its test; until then §0 claims only what is built.
6. **Looked at again.** The daemon looks again every 60 s, off the scheduler's task, and at start and after wake handling. At most one look per repository is in flight, and none starts while one hangs. When the repository is back, the pending run is queued once, without jitter. A look that turns uncertain releases it too, and it fails loudly as today.
7. **Silence is bounded.** The plan turns overdue (decision 243), the machine needs attention, and `backup.overdue` is sent once per episode: from the plan turning overdue to its next successful backup, a backup that is another operation than the last success the episode was judged against, so a clock set wrong can't hold an episode open or end one early. A healthchecks channel pings its fail URL for it.
   - **Tell, then mark,** as decision 215 does for `hub.forked`: that it was sent is stored (`overdue_told`, §9) once every rule that sends it took it, or none does, so a restart doesn't send it again. A stop between sending and storing sends it once more, as decision 215 accepts.
   - **Retries.** A rule whose channel didn't take it (a secret unavailable, a delivery failed), or a configuration that couldn't be read, is sent it again on a later pass, 5 minutes on and twice as long each time up to 6 hours, held in memory; only the rules that didn't take it are. A backup that waits or runs meanwhile doesn't end the episode, so the rules that took it aren't sent it again.
   - **Judged after wake handling,** so a catch-up queued at wake, which holds off overdue, sends nothing. A run the schedule starts that waits for a locked keyring (#1221) is recorded queued as it waits, so it holds off overdue too, until a scheduled run's bound has passed (decision 135).
8. **By hand.** A backup a person, the hub (I9) or an AI agent through MCP asks for while the repository is away is refused, nothing recorded, with the error code `repository-away`, whose arguments are the alias and the folder: the page, the hub's command answer and the MCP tool's error each say it. The `api` error code is apart from the skip reason of the same name.
9. **Nothing written.** No backup or maintenance job makes a folder or a repository at a location (decisions 53 and 57), and Create is never offered for an entry with a recorded ID (decision 53, point 1); a scenario on an empty mount point asserts it.
10. **With #1750.** The two ship together in M13: #1750 adds the per-plan `overdue-after`, which lets a person stop an hourly plan whose disk is away all day from being flagged all day; its default keeps the flag.

The scenarios are in `features/execution/repository_away.feature`: away, back, an empty mount point, a permission refused (it runs and fails), and away past the grace (Overdue and `backup.overdue`).

## Rejected

- **Failing as today with a clearer code:** loud, but a person who unplugs the disk daily sees a failure and its retries every run and learns to ignore red.
- **An opt-in "removable" setting per repository:** the person who needs it seldom finds it, the default stays noisy, and a forgotten setting hides a dead disk until overdue anyway.
- **Binding the repository to its volume's identity:** platform code on each system, unstable identities on network mounts, and a disk replaced breaks it; the only case it adds is a copy of the same repository made by hand on the system disk.
- **Keeping the pending run as a queued operation:** it would hold the plan off overdue, and backups could stop with no word.

## Cost and known limits

- Migration 0029 adds `overdue_told` (§9); a later one rebuilds `skipped_runs` so its `reason` allows `repository-away`, and adds `away_runs`. A build from before each refuses the database, as after every migration.
- The first start after the upgrade that adds `overdue_told` sends `backup.overdue` once for every plan already overdue then, since nothing was stored of an earlier episode.
- The overdue look reads the plans' history only when a backup ended since the last look, the configuration changed, a plan's next overdue instant or a retry's due time has come, a plan is held off overdue by a backup that waits or runs past its instant (that backup can end unannounced, as a parked run the configuration no longer runs does), or the last look couldn't read something; otherwise a pass reads nothing.
- Which rules still owe `backup.overdue` is held in memory only. A restart while one channel keeps failing sends it again, once per start, to every rule, the ones that took it included; the message says so. A rule renamed while its retry waits matches no rule by its old name, so it never gets that episode.
- Scheduled check and prune on an away repository fail as today, loudly (#2546).
- The plan shows OK, then Overdue, with no reason given, and a plan's skipped runs appear nowhere in the UI yet.
- An internal disk that dies or fails to mount reads as away, so the person hears of it when the plan turns overdue rather than at once; a repository deleted from a present disk reads the same.
- A disk unplugged during a backup fails that backup, loudly.
