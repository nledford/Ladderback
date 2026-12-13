# The request names a repository the configuration does not have.
# $alias (text): the repository's alias, such as demo.
error-repository-unknown = There is no repository { $alias }. Add it to the configuration, or choose a repository that exists.

# The repository holds no snapshot by the ID the request named.
# $snapshot (text): the snapshot's ID, 64 hexadecimal digits.
error-snapshot-unknown = The { -repository } has no { -snapshot } { $snapshot }. It may have been forgotten; open a { -snapshot } the list still shows.

# The snapshot holds no folder at the path the request named.
# $path (text): the folder's path in the snapshot, its names joined by "/", such as source/docs.
error-folder-unknown = The { -snapshot } has no folder { $path }. Open a folder from the { -snapshot }'s tree.

# A request's body was not the JSON the route takes.
error-invalid-body = { -brand-name } could not read the request's body. Send the JSON the route takes.

# A request's body was larger than the most its route takes, so nothing ran.
# $limit (bytes): the most the route takes, as a size such as 128 KiB.
error-body-too-large = { -brand-name } did not read this request, because its body is larger than { $limit }. Shorten the body or leave it out, then try again.

# The request names an operation the log has none of.
# $operation (text): the operation's ID.
error-operation-unknown = There is no operation { $operation }. List the operations again to find the one you mean, or run a new one.

# The request asked to cancel an operation that has already ended.
# $operation (text): the operation's ID.
error-operation-not-running = Operation { $operation } has already ended, so there is nothing to cancel.

# The operation history could not be read from the database, so the list of
# operations is refused rather than shown empty.
error-operation-log-unavailable = { -brand-name } could not read the operation history. Its log says why; check the data folder and try again.


# A maintenance operation has not ended on this machine: it is running, or,
# for a maintenance run, waiting for its turn under maintenance-concurrency.
# So the request was refused and nothing was done. For a maintenance run it
# is this repository's; for turning maintenance off it may be another
# repository's, and only a running one refuses that.
# $operation (text): the going operation's ID.
error-maintenance-busy = Maintenance operation { $operation } hasn't ended on this { -machine }, so nothing was done. Wait for it to end, then ask again.

# The confirmation a restore asks for first was not right: the admin
# password with sign-in on, the snapshot's short ID with sign-in off.
# Nothing was restored. A wrong password counts as a failed sign-in.
error-step-up-failed = That confirmation is not right, so nothing was restored. Type the admin password, or, with sign-in off, the { -snapshot }'s short ID the dialog shows.

# A restore could not write where it was to write: the restore folder, or a
# path it restores in place, refused it. Whatever it wrote before stays.
error-restore-target-unwritable = The restore could not write where it was to write, so it stopped. Make the restore folder, or the original files' folder, writable for the user { -brand-name } runs as, then restore again.

# A restore or a download met data a snapshot uses that no index file of the
# repository lists, nor any pack a prune marked: the index is incomplete.
# Nothing more was read.
# $detail (text): rustic's words naming the data by the start of its ID. It is shown as it came, in English.
error-repository-index-incomplete = The { -snapshot } uses data that no { -index } of the repository lists, so it can't be restored whole. Restoring it needs the { -index } repaired; until then, keep the repository's files as they are.
    .with-detail = The { -snapshot } uses data that no { -index } of the repository lists, so it can't be restored whole. Restoring it needs the { -index } repaired; until then, keep the repository's files as they are. The data: { $detail }

# A restore or a download met data that only packs a prune marked hold,
# because a backup ran while the prune did. Only the data it met was judged:
# that data isn't lost, and a later prune brings it back once the wait before
# deleting has passed. Other data of the snapshot may still be missing.
# $detail (text): rustic's words naming the data by the start of its ID. It is shown as it came, in English.
error-repository-data-awaiting-recovery = Data of this { -snapshot } that this restore or download met is held only by packs a prune marked, because a backup ran while a prune did, so it can't be read yet. That data isn't lost: once the wait before deleting has passed, a later prune brings it back. Try again after that prune, and if it fails again, check the repository.
    .with-detail = Data of this { -snapshot } that this restore or download met is held only by packs a prune marked, because a backup ran while a prune did, so it can't be read yet. That data isn't lost: once the wait before deleting has passed, a later prune brings it back. Try again after that prune, and if it fails again, check the repository. The data: { $detail }

# Another restore already runs on this machine, which runs one at a time, so
# the request was refused and nothing ran.
# $operation (text): the running restore's operation ID.
error-restore-running = Restore { $operation } is already running, and this { -machine } runs one restore at a time. Wait for it to end, then restore again.

# A restore over the original files was asked for from elsewhere than this
# machine's own web UI, the only place it is offered, so nothing ran.
error-restore-in-place-not-here = A restore over the original files can only be started in this { -machine }'s own web UI, so nothing was restored. Restore into a new folder instead, or open the { -machine }'s web UI.

# A restore was asked for through the hub, and this machine doesn't allow
# restores from the hub, so nothing ran.
error-restore-hub-not-allowed = This { -machine } doesn't take restores from the { -hub }, so nothing was restored. Set { "allow-hub-restore = true" } in the { -machine }'s configuration file to allow them.

# A restore into a new folder was asked for, and this machine has no folder
# to make it in: it has no home folder, and its configuration file doesn't
# set restore-folder, so nothing ran.
error-restore-folder-unset = This { -machine } has no home folder, so there is no folder to restore into and nothing was restored. Set { "restore-folder" } in the { -machine }'s configuration file to a folder for restores, then try again.

# A browser asked the machine to open System Settings at the Full Disk Access pane, and the browser isn't on the machine's own Mac, so nothing opened.
error-full-disk-access-not-local = { -brand-name } opens System Settings only for a browser on the Mac it runs on, so nothing opened. On that Mac, open System Settings, choose Privacy & Security, then { -full-disk-access }, and turn it on for { -brand-name }.

# The machine was asked to open System Settings at the Full Disk Access pane, and couldn't: it isn't on macOS, or macOS refused.
error-full-disk-access-settings-unopened = { -brand-name } could not open System Settings. Open it yourself, choose Privacy & Security, then { -full-disk-access }, and turn it on for { -brand-name }.

# Two downloads are already under way on this machine, confirmed or being
# handed over, and a machine hands over two at a time, so nothing ran. The
# third is refused rather than queued.
error-downloads-busy = Two downloads are already under way on this { -machine }, and it hands over two at a time, so nothing was downloaded. Wait for one to finish, then download again.

# The machine's system gave no random bytes for a download's ticket, so the
# download wasn't confirmed and nothing ran. The daemon's log says why.
error-downloads-unavailable = { -brand-name } could not get the download ready, so nothing was downloaded. Its log says why; try again, and if it happens again, check the computer it runs on.

# The snapshot holds no file or folder at the path a download named.
# $path (text): the entry's path in the snapshot, its names joined by "/", such as source/docs/notes.txt.
error-entry-unknown = The { -snapshot } has no file or folder { $path }, so nothing was downloaded. Choose a file or folder from the { -snapshot }'s tree.

# No download waits under the ticket the browser asked for: it was fetched
# already, its minute ran out, or it never existed.
error-download-unknown = This download is no longer waiting: it was already fetched, or a minute passed before it was. Download it again.

# No route of the daemon's API serves the path a program asked for: a mistyped
# path, or a program newer or older than the daemon. Nothing was done.
error-route-unknown = This version of { -brand-name } has no such route, so nothing was done. Check the path the program asked for; if the program is newer or older than this { -brand-name }, update the older one.

# A fault of Ladderback's own stopped it while it answered: a handler of the
# daemon panicked. What was asked may be done in part; the daemon goes on.
error-internal-error = { -brand-name } stopped answering through a fault of its own, so what you asked may be done only in part. Look at the page again before you try once more, and report the fault if it comes back.

