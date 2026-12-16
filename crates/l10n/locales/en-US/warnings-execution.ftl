## Warning codes

# A file or folder the backup could not read.
# $detail (text): rustic's message about why it could not be read. It is shown as it came.
warning-source-unreadable = { -brand-name } could not read this item, so it was left out of the snapshot. Check that the user { -brand-name } runs as can read it, or exclude it from the plan.
    .with-detail = { -brand-name } could not read this item, so it was left out of the snapshot ({ $detail }). Check that the user { -brand-name } runs as can read it, or exclude it from the plan.

# On macOS, a file or folder the backup could not read because Ladderback hasn't been granted Full Disk Access.
# $detail (text): rustic's message about why it could not be read. It is shown as it came.
warning-full-disk-access-missing = { -brand-name } could not read this item because macOS hasn't given it { -full-disk-access }, so it was left out of the snapshot. Turn on { -full-disk-access } for { -brand-name } in System Settings, under Privacy & Security; the start page shows how.
    .with-detail = { -brand-name } could not read this item because macOS hasn't given it { -full-disk-access } ({ $detail }), so it was left out of the snapshot. Turn on { -full-disk-access } for { -brand-name } in System Settings, under Privacy & Security; the start page shows how.

# A backup whose sources hold Ladderback's data folder could not copy the database at its start, because the database was busy or the copy could not be written, so the snapshot holds the last daily copy instead.
# `ladderback.db.daily` is the copy's file name, typed as it is: keep it a string literal.
# $detail (text): the database's or the operating system's message about why the copy failed. It is shown as it came.
warning-database-copy-not-taken = { -brand-name } could not copy its database at the start of this backup, so the snapshot holds the last daily copy of it, { "ladderback.db.daily" }, if there is one. The next backup copies the database again; if this warning comes back, check that the data folder has free space and that the user { -brand-name } runs as can write to it.
    .with-detail = { -brand-name } could not copy its database at the start of this backup ({ $detail }), so the snapshot holds the last daily copy of it, { "ladderback.db.daily" }, if there is one. The next backup copies the database again; if this warning comes back, check that the data folder has free space and that the user { -brand-name } runs as can write to it.

# A backup read files that hadn't changed since its last snapshot again, because the repository's index doesn't list the data that snapshot holds of them where a backup can use it. The new snapshot is whole. Either no index file lists that data, and older snapshots that use it may not restore whole, or a prune marked the packs that hold it, and a later prune brings it back; a check of the repository tells which. Said once per backup, with the number of files. The message must not name a command of another program to repair the index: the repository is maintained by this program.
# $count (count): how many files the backup read again.
warning-parent-data-reread = { $count ->
    [one] The backup read { $count } unchanged file again because the repository's { -index } doesn't list the data the last { -snapshot } holds of it where a backup can use it. This { -snapshot } is whole. Either no { -index } lists that data, and older { -snapshot(form: "other") } that use it may not restore whole, or a prune marked the { -pack } that holds it, and a later prune brings it back. Check the repository to find out which, and keep its files as they are until then.
   *[other] The backup read { $count } unchanged files again because the repository's { -index } doesn't list the data the last { -snapshot } holds of them where a backup can use it. This { -snapshot } is whole. Either no { -index } lists that data, and older { -snapshot(form: "other") } that use it may not restore whole, or a prune marked the { -pack(form: "other") } that hold it, and a later prune brings it back. Check the repository to find out which, and keep its files as they are until then.
  }

# A backup, a maintenance run or a hook went ahead at the priority it started with for one part of the agent's priority, because the system didn't lower that part. The run itself is not affected: it is slower to step aside for the rest of the machine, nothing more.
# $part (text): which part: cpu (the processor, lowered by the nice value) or disk.
# $reason (text): why: refused (the system said no), timed-out (the system's tool didn't answer within 2 seconds) or tool-missing (the system's tool isn't installed).
# `config.toml`, `[agent]` and `nice = 0` are names of programs, files and settings, typed as they are: keep them string literals.
warning-priority-not-lowered = { $part ->
    [cpu] The system didn't lower this run's processor priority as the agent's priority asks, so it ran at the processor priority it started with.
   *[disk] The system didn't lower this run's disk priority as the agent's priority asks, so it ran at the disk priority it started with.
} { $reason ->
    [timed-out] The system's tool for it didn't answer within 2 seconds, which happens when the machine is very busy. The next run asks again.
    [tool-missing] The system's tool for it isn't installed; the daemon's log names it. Install that tool and restart { -brand-name }, or set { "nice = 0" } in the { "[agent]" } section of { "config.toml" } to stop asking.
   *[refused] The system refused to lower it, as a container or a service's limits can. Allow the change where the service is set up, or set { "nice = 0" } in the { "[agent]" } section of { "config.toml" } to stop asking.
}

# On Linux, the Repositories page notes that the keyring service (the Secret Service) runs now, but that the session bus has no activation file for it, so nothing can start it when a program asks for it.
# `org.freedesktop.secrets.service` is the activation file's name, typed as it is: keep it a string literal.
warning-keyring-not-activatable = Your keyring service is running, but nothing can start it when a program asks for it, so a backup that starts as you log in, before the desktop starts the keyring, may wait for it and then fail. Repair the keyring's D-Bus activation file, { "org.freedesktop.secrets.service" }, or keep { -repository } passwords in a file or a systemd credential instead.

# A secret was read from a file other users of this machine can read.
# $path (text): the file's path.
# $mode (text): the file's permissions in octal, such as 0644.
# The command is typed as it is: keep it a string literal.
warning-secret-file-readable = Other users of this machine can read the secret file { $path } (permissions { $mode }). Run { "chmod 600" } on it so that only its owner can read it.

# A secret was read from a file other users of this machine can change, so they can choose the secret it holds.
# $path (text): the file's path.
# $mode (text): the file's permissions in octal, such as 0620.
# The command is typed as it is: keep it a string literal.
warning-secret-file-writable = Other users of this machine can change the secret file { $path } (permissions { $mode }), so they can choose the secret { -brand-name } reads from it. Run { "chmod 600" } on it so that only its owner can read or change it.

# A hook command around the operation failed where its `on-failure` said to go on.
# $phase (text): which hook list it ran from: before, after, failed or finally.
# $exit_code (text): the hook's exit status, or `none` when it timed out or could not be started.
warning-hook-warning = { $exit_code ->
    [none] A { $phase } hook command around the operation timed out or could not be started, so { -brand-name } went on without it. Check the hook's command, or set its `on-failure` to `error` to stop the operation when it fails.
   *[other] A { $phase } hook command around the operation failed with exit status { $exit_code }, so { -brand-name } went on without it. Check the hook's command, or set its `on-failure` to `error` to stop the operation when it fails.
  }
    .with-detail = { $exit_code ->
    [none] A { $phase } hook command around the operation timed out or could not be started, so { -brand-name } went on without it: { $detail }. Check the hook's command, or set its `on-failure` to `error` to stop the operation when it fails.
   *[other] A { $phase } hook command around the operation failed with exit status { $exit_code }, so { -brand-name } went on without it: { $detail }. Check the hook's command, or set its `on-failure` to `error` to stop the operation when it fails.
  }

# A forget or an adoption ran as several jobs and ended before the last. The jobs that finished stay done.
# $what (text): which one it was: forget or adopt.
# $done (count): how many snapshots the finished jobs handled.
# $total (count): how many snapshots the whole run was to handle.
warning-maintenance-partial = { $what ->
    [adopt] The adoption stopped after { $done } of { $total } snapshots. Those stay adopted. Adopt again to take in the rest.
   *[other] The forget stopped after { $done } of { $total } snapshots. Those stay forgotten. Run it again to forget the rest.
  }

# A check found something in the repository to tidy, such as a pack no index lists, which a backup killed before it saved its index leaves. Unless the check also found an error, no snapshot's data depends on it.
# $detail (text): rustic's own words, which name what it found. It is shown as it came, at the end of the message.
warning-check-warning = The check found something in the repository to tidy. Unless it also found an error, no snapshot's data depends on it, and the next prune tidies most of what a check finds like this.
    .with-detail = The check found something in the repository to tidy. Unless it also found an error, no snapshot's data depends on it, and the next prune tidies most of what a check finds like this. What it found: { $detail }

# A check found an error: damage in the repository, something in it that is not as its index or its snapshots say, or a part of the repository, or of this machine's copy of it, that could not be read or did not match.
# $detail (text): rustic's own words, which name what it found. It is shown as it came, at the end of the message.
warning-check-error = The check found an error in the repository or in reading it, so a snapshot that needs the part it concerns may not restore whole. Check the disk or the service the repository is on, then check the repository again.
    .with-detail = The check found an error in the repository or in reading it, so a snapshot that needs the part it concerns may not restore whole. Check the disk or the service the repository is on, then check the repository again. What it found: { $detail }

# A check found packs (files of the repository's data) that no index lists. A backup still running during the check adds them to the index when it ends; a prune tidies away those a backup that stopped left. Said once per check, with their number.
# $count (count): how many packs no index lists.
warning-check-packs-unindexed = { $count ->
    [one] The check found { $count } { -pack } that no { -index } lists. Unless the check also found an error, no { -snapshot }'s data is in it: a backup that is still running adds it to the { -index } when it ends, and a prune tidies it away if a backup that stopped left it.
   *[other] The check found { $count } { -pack(form: "other") } that no { -index } lists. Unless the check also found an error, no { -snapshot }'s data is in them: a backup that is still running adds them to the { -index } when it ends, and a prune tidies away those a backup that stopped left.
  }

# A check found a pack (a file of the repository's data) that the repository's index and its storage disagree about: the storage holds it at another size, or doesn't hold it. In a hot/cold repository, the hot half is the small part kept for fast reads. The message must not name a command of another program to repair the index: the repository is maintained by this program.
# $what (text): size, missing, hot-size or hot-missing: which of these it is, and whether in the hot half.
# $mark (text): delete when the index marks the pack for deletion (a prune decided no snapshot needs it), none or recover otherwise.
# $pack (text): the pack's ID, 8 hex digits. Keep it as it is.
# $listed (count): the exact number of bytes the index lists for the pack.
# $found (count): the exact number of bytes the storage holds; read only for size and hot-size.
warning-check-index-mismatch = { $what ->
    [size] The { -index } lists { -pack } { $pack } at { $listed } bytes, but the repository holds it at { $found } bytes.
    [hot-size] The { -index } lists { -pack } { $pack } at { $listed } bytes, but the repository's hot half holds it at { $found } bytes.
    [hot-missing] The { -index } lists { -pack } { $pack } of { $listed } bytes, but the repository's hot half doesn't hold it.
   *[missing] The { -index } lists { -pack } { $pack } of { $listed } bytes, but the repository doesn't hold it.
  } { $mark ->
    [delete] The { -index } marks it for deletion: unless the check also found data missing, no { -snapshot } needs it.
   *[other] A { -snapshot } whose data is in it may not restore whole. Check the disk or the service the repository is on, then check the repository again. Don't repair the { -index } with another program while { -brand-name } maintains the repository.
  }

# A check found a pack (a file of the repository's data) that the index marks, for deletion or to bring back, without the time it was marked. A prune waits a while after marking a pack before deleting it, and measures that wait from this time.
# $pack (text): the pack's ID, 8 hex digits. Keep it as it is.
warning-check-pack-time-unset = The { -index } marks { -pack } { $pack } without the time it was marked. Nothing is lost: the next prune of the repository sets the time, and the wait before the { -pack } can be deleted starts then.

# Data (folders' listings and files' contents) that snapshots use and that no index file lists, so the snapshots that use it may not restore whole. A check says it once, counting every piece it found; a backup says it once, counting the folders' listings of its last snapshot that it couldn't read. Either way the warning belongs to the operation that met it, so it must not say which kind of operation that was. The message must not name a command of another program to repair the index: the repository is maintained by this program.
# $count (count): how many pieces of data no index lists.
# $detail (text): the first of them, in the words of the program that read the repository. It is shown as it came.
warning-repository-index-incomplete = { $count ->
    [one] { $count } piece of data that a { -snapshot } uses is listed by no { -index }, so the { -snapshot(form: "other") } that use it may not restore whole. Restoring it needs the { -index } repaired; until then, keep the repository's files as they are.
   *[other] { $count } pieces of data that { -snapshot(form: "other") } use are listed by no { -index }, so the { -snapshot(form: "other") } that use them may not restore whole. Restoring them needs the { -index } repaired; until then, keep the repository's files as they are.
  }
    .with-detail = { $count ->
    [one] { $count } piece of data that a { -snapshot } uses is listed by no { -index }, so the { -snapshot(form: "other") } that use it may not restore whole. Restoring it needs the { -index } repaired; until then, keep the repository's files as they are. The piece: { $detail }
   *[other] { $count } pieces of data that { -snapshot(form: "other") } use are listed by no { -index }, so the { -snapshot(form: "other") } that use them may not restore whole. Restoring them needs the { -index } repaired; until then, keep the repository's files as they are. The first: { $detail }
  }

# A check found data that snapshots use and that the index lists only in packs a prune marked for deletion, because a backup ran while that prune did. Nothing is lost: a later prune brings the data back, after the wait a prune keeps before it deletes anything. Said once per check, with their number.
# $count (count): how many pieces of data wait to be brought back.
# $detail (text): the first of them, in the words of the program that checked the repository. It is shown as it came.
warning-repository-data-awaiting-recovery = { $count ->
    [one] The check found { $count } piece of data that a { -snapshot } uses and that only packs a prune marked hold, because a backup ran while a prune did. Nothing is lost: a later prune brings it back, once the wait before deleting has passed. Until then the { -snapshot(form: "other") } that use it can't be restored whole.
   *[other] The check found { $count } pieces of data that { -snapshot(form: "other") } use and that only packs a prune marked hold, because a backup ran while a prune did. Nothing is lost: a later prune brings them back, once the wait before deleting has passed. Until then the { -snapshot(form: "other") } that use them can't be restored whole.
  }
    .with-detail = { $count ->
    [one] The check found { $count } piece of data that a { -snapshot } uses and that only packs a prune marked hold, because a backup ran while a prune did. Nothing is lost: a later prune brings it back, once the wait before deleting has passed. Until then the { -snapshot(form: "other") } that use it can't be restored whole. What it found: { $detail }
   *[other] The check found { $count } pieces of data that { -snapshot(form: "other") } use and that only packs a prune marked hold, because a backup ran while a prune did. Nothing is lost: a later prune brings them back, once the wait before deleting has passed. Until then the { -snapshot(form: "other") } that use them can't be restored whole. The first it found: { $detail }
  }

# A repository this program maintains itself (forgets and prunes from this machine) holds snapshots that other machines made. Any of them may maintain it too, which the program cannot tell.
# $count (count): how many other hosts there are.
# $hosts (text): the names of the first five of them, separated by commas. Keep them as they are.
warning-maintenance-other-hosts = { $count ->
    [one] This repository holds snapshots from another host, { $hosts }. { -brand-name } forgets and prunes it from here, and cannot tell whether that host does too. Make sure only one machine maintains it.
   *[other] This repository holds snapshots from { $count } other hosts, including { $hosts }. { -brand-name } forgets and prunes it from here, and cannot tell whether any of them does too. Make sure only one machine maintains it.
  }

# A prune went ahead without knowing whether the separate backup program restic is writing to the repository: the repository is on a server the program can't look into, its folder of locks couldn't be read, or its snapshots couldn't be listed again when the prune started. Keep "restic" as it is.
warning-maintenance-restic-locks-unchecked = { -brand-name } couldn't check whether { "restic" } is writing to this { -repository } right now: its locks couldn't be looked at, or its snapshots couldn't be listed again when the prune started. Make sure { "restic" } isn't running against it while it's pruned.

# A warning this version of the program has no message for, such as one from a machine running a newer version.
# $detail (text): the sender's own message. It is shown as it came.
warning-unknown = The operation reported a problem that this version of { -brand-name } cannot describe, and went on.
    .with-detail = The operation reported a problem that this version of { -brand-name } cannot describe, and went on: { $detail }

# The daemon or a worker could not turn off its core dumps as it started, and went on without that protection.
# $detail (text): the operating system's own words, in English.
warning-core-dumps-on = { -brand-name } could not turn off core dumps for itself, so if it crashes, the passwords it holds may be written to disk. It went on without that protection. Check whether a security policy of this system refuses it.
    .with-detail = { -brand-name } could not turn off core dumps for itself ({ $detail }), so if it crashes, the passwords it holds may be written to disk. It went on without that protection. Check whether a security policy of this system refuses it.

# The daemon or a worker could not stop other programs of the same user from reading its memory as it started, and went on without that protection.
# $detail (text): the operating system's own words, in English.
warning-debugger-attach-allowed = { -brand-name } could not stop other programs run by the same user from attaching a debugger to it, so they could read the passwords it holds. It went on without that protection. Check whether a security policy of this system refuses it.
    .with-detail = { -brand-name } could not stop other programs run by the same user from attaching a debugger to it ({ $detail }), so they could read the passwords it holds. It went on without that protection. Check whether a security policy of this system refuses it.

