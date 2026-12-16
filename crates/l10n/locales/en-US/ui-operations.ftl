## The operations page: the backup history, live (§4.4).

# The operations page's title, as the browser's tab and history show it.
ui-operations-title = Operations – { -brand-name }

# The operations page's heading: its one main heading.
ui-operations-heading = Operations

# The operations page's text, until its history loads.
ui-operations-body = The history of every operation, live.

# The operations table's column of what each row is: a backup's plan, or the
# maintenance run and its repository. Its cells are the rows' headers.
ui-column-operation = Operation

# The operations table's column of statuses.
ui-column-status = Status

# The operations table's column of the instants runs started.
ui-column-started = Started

# The operations table's column of what a run that succeeded produced.
ui-column-result = Result

# The operations table's column of what a row offers to do.
ui-column-actions = Actions

# The button that starts a plan's backup, named with its plan, so each of the
# page's start buttons says which plan it runs.
# $plan (text): the plan's ID, as config.toml names it. It is shown as it came.
ui-start-plan = Start backup of { $plan }

# A plan's start button while a backup of the plan runs and none waits: a
# press queues one more, which starts when the running one ends (decision 75,
# point 4). Its words are its name, so they say what a press does.
# $plan (text): the plan's ID, as config.toml names it. It is shown as it came.
ui-start-plan-queues = Queue backup of { $plan }

# A plan's start button while a backup of the plan waits for its turn: it
# starts nothing then, as the daemon would refuse another (decision 75,
# point 4).
# $plan (text): the plan's ID, as config.toml names it. It is shown as it came.
ui-start-plan-waiting = Backup of { $plan } waiting

# The button that cancels a plan's running or queued backup, named with its
# row's plan. It begins with the button's visible text, ui-cancel.
ui-cancel-plan = Cancel { $plan }

# The visible text of a row's Cancel button, one short word, so the button takes
# one line in the narrow Actions column. Its name (ui-cancel-plan,
# ui-cancel-operation-of or ui-cancel-operation) begins with it.
ui-cancel = Cancel

# The row header of a maintenance run, a restore or a download: what ran and
# the repository it ran on or read, by the alias this machine gave the repository
# when the run was first logged.
# $kind is the wire text of what ran: forget, prune, check, adopt, restore or
# download; any other kind is an operation.
# $repository (text): the repository's alias. It is shown as it came.
ui-operation-of =
    { $kind ->
        [forget] Forget in { $repository }
        [prune] Prune of { $repository }
        [check] Check of { $repository }
        [adopt] Adoption in { $repository }
        [restore] Restore from { $repository }
        [download] Download from { $repository }
       *[other] Operation on { $repository }
    }

# The row header of a run the log names no plan or repository for, such as a
# maintenance run or a restore an earlier version logged: what ran.
# $kind is the wire text of what ran: backup, forget, prune, check, adopt,
# restore or download; any other kind is an operation.
ui-operation =
    { $kind ->
        [backup] Backup
        [forget] Forget
        [prune] Prune
        [check] Check
        [adopt] Adoption
        [restore] Restore
        [download] Download
       *[other] Operation
    }

# The button that cancels a running or queued maintenance run, restore or
# download, named as its row is, so each Cancel says which run it stops. It
# begins with ui-cancel.
# $kind is the wire text of what runs: forget, prune, check, adopt, restore or
# download; any other kind is an operation.
# $repository (text): the repository's alias. It is shown as it came.
ui-cancel-operation-of =
    { $kind ->
        [forget] Cancel the forget in { $repository }
        [prune] Cancel the prune of { $repository }
        [check] Cancel the check of { $repository }
        [adopt] Cancel the adoption in { $repository }
        [restore] Cancel the restore from { $repository }
        [download] Cancel the download from { $repository }
       *[other] Cancel the operation on { $repository }
    }

# The button that cancels a running or queued run the log names no plan or
# repository for. It begins with ui-cancel.
# $kind is the wire text of what runs: backup, forget, prune, check, adopt,
# restore or download; any other kind is an operation.
ui-cancel-operation =
    { $kind ->
        [backup] Cancel the backup
        [forget] Cancel the forget
        [prune] Cancel the prune
        [check] Cancel the check
        [adopt] Cancel the adoption
        [restore] Cancel the restore
        [download] Cancel the download
       *[other] Cancel the operation
    }

# Announced politely on the Operations page when a run it watched ended well,
# warnings or not. $kind is the wire text of what ran: backup, forget, prune,
# check, adopt, restore or download; any other kind is an operation.
# unnamed-backup is a backup the log keeps no plan for.
# $plan (text): the backup plan's ID; used for backup only.
ui-operation-finished =
    { $kind ->
        [backup] Backup of { $plan } finished.
        [unnamed-backup] Backup finished.
        [forget] Forget finished.
        [prune] Prune finished.
        [check] Check finished.
        [adopt] Adoption finished.
        [restore] Restore finished.
        [download] Download finished.
       *[other] Operation finished.
    }

# Announced politely on the Operations page when a run it watched was
# canceled. $kind is the wire text of what ran: backup, forget, prune, check,
# adopt, restore or download; any other kind is an operation.
# unnamed-backup is a backup the log keeps no plan for.
# $plan (text): the backup plan's ID; used for backup only.
ui-operation-canceled =
    { $kind ->
        [backup] Backup of { $plan } canceled.
        [unnamed-backup] Backup canceled.
        [forget] Forget canceled.
        [prune] Prune canceled.
        [check] Check canceled.
        [adopt] Adoption canceled.
        [restore] Restore canceled.
        [download] Download canceled.
       *[other] Operation canceled.
    }

# Announced assertively on the Operations page when a run it watched ended
# badly. $kind is the wire text of what ran: backup, forget, prune, check,
# adopt, restore or download; any other kind is an operation.
# unnamed-backup is a backup the log keeps no plan for.
# $plan (text): the backup plan's ID; used for backup only.
ui-operation-failed =
    { $kind ->
        [backup] Backup of { $plan } failed.
        [unnamed-backup] Backup failed.
        [forget] Forget failed.
        [prune] Prune failed.
        [check] Check failed.
        [adopt] Adoption failed.
        [restore] Restore failed.
        [download] Download failed.
       *[other] Operation failed.
    }

# The row header of a restore the log kept the entry and the target of: the
# entry it restored, the repository it read and where it went (#813).
# $entry (text): the entry's path in the snapshot, such as /home/docs. It is shown as it came.
# $repository (text): the repository's alias. It is shown as it came.
# $to (text): in-place when the restore wrote over the entry's original path, or folder when it wrote into a new folder.
# $folder (text): the new folder's path, for folder only. It is shown as it came.
ui-operation-restore-of =
    { $to ->
        [in-place] In-place restore of { $entry } from { $repository }
       *[folder] Restore of { $entry } from { $repository } to { $folder }
    }

# The button that cancels a running or queued restore the log kept the entry
# and the target of, named as its row is (ui-operation-restore-of). It begins
# with ui-cancel.
# $entry (text): the entry's path in the snapshot. It is shown as it came.
# $repository (text): the repository's alias. It is shown as it came.
# $to (text): in-place or folder, as for ui-operation-restore-of.
# $folder (text): the new folder's path, for folder only. It is shown as it came.
ui-cancel-operation-restore-of =
    { $to ->
        [in-place] Cancel the in-place restore of { $entry } from { $repository }
       *[folder] Cancel the restore of { $entry } from { $repository } to { $folder }
    }

# Announced politely on the Operations page when a restore it watched, which
# the log kept the entry and the target of, ended well, warnings or not.
# $entry (text): the entry's path in the snapshot. It is shown as it came.
# $to (text): in-place or folder, as for ui-operation-restore-of.
# $folder (text): the new folder's path, for folder only. It is shown as it came.
ui-operation-restore-finished =
    { $to ->
        [in-place] In-place restore of { $entry } finished.
       *[folder] Restore of { $entry } to { $folder } finished.
    }

# Announced politely on the Operations page when a restore it watched, which
# the log kept the entry and the target of, was canceled.
# $entry (text): the entry's path in the snapshot. It is shown as it came.
# $to (text): in-place or folder, as for ui-operation-restore-of.
# $folder (text): the new folder's path, for folder only. It is shown as it came.
ui-operation-restore-canceled =
    { $to ->
        [in-place] In-place restore of { $entry } canceled.
       *[folder] Restore of { $entry } to { $folder } canceled.
    }

# Announced assertively on the Operations page when a restore it watched,
# which the log kept the entry and the target of, ended badly.
# $entry (text): the entry's path in the snapshot. It is shown as it came.
# $to (text): in-place or folder, as for ui-operation-restore-of.
# $folder (text): the new folder's path, for folder only. It is shown as it came.
ui-operation-restore-failed =
    { $to ->
        [in-place] In-place restore of { $entry } failed.
       *[folder] Restore of { $entry } to { $folder } failed.
    }

# One fact of a finished backup's result: the snapshot it wrote, by the first
# 8 hex digits of its ID, as rustic names a snapshot.
# $snapshot (text): those digits. They are shown as they came.
ui-result-snapshot = Snapshot { $snapshot }

# One fact of a finished backup's result: the files it went through, new,
# changed or unmodified.
# $files (count): how many.
ui-result-files =
    { $files ->
        [one] { $files } file
       *[other] { $files } files
    }

# One fact of a finished backup's result: the bytes of the source it went
# through, changed or not.
# $bytes (bytes): how much, as a size such as 1 MiB.
ui-result-processed = { $bytes } processed

# One fact of a finished backup's result: the new data it added to the
# repository, before compression.
# $bytes (bytes): how much, as a size such as 1 MiB.
ui-result-added = { $bytes } added

# One fact of a finished prune's result: the packs it deleted.
# $packs (count): how many.
ui-result-packs-deleted =
    { $packs ->
        [one] { $packs } pack deleted
       *[other] { $packs } packs deleted
    }

# One fact of a finished check's result, when it found no error and nothing
# to tidy.
ui-result-check-clean = The check found nothing wrong

# One fact of a finished check's result: the errors it found.
# $errors (count): how many.
ui-result-check-errors =
    { $errors ->
        [one] { $errors } error found
       *[other] { $errors } errors found
    }

# One fact of a finished check's result: the things to tidy it found.
# $warnings (count): how many.
ui-result-check-untidy =
    { $warnings ->
        [one] { $warnings } thing to tidy
       *[other] { $warnings } things to tidy
    }

# One fact of a finished forget's result: the snapshots it removed.
# $removed (count): how many.
ui-result-removed =
    { $removed ->
        [one] { $removed } snapshot removed
       *[other] { $removed } snapshots removed
    }

# One fact of a finished restore's result: the files it wrote, new or
# overwritten.
# $files (count): how many.
ui-result-restored =
    { $files ->
        [one] { $files } file restored
       *[other] { $files } files restored
    }

# One fact of a finished restore's result: the bytes it wrote.
# $bytes (bytes): how much, as a size such as 1 MiB.
ui-result-written = { $bytes } written

# One fact of a finished adoption's result: the snapshots it rewrote into
# the plan.
# $rewritten (count): how many.
ui-result-adopted =
    { $rewritten ->
        [one] { $rewritten } snapshot adopted
       *[other] { $rewritten } snapshots adopted
    }

# One fact of a finished run's result: how long it ran.
# $duration (duration): that length of time, such as 1 min 5 s.
ui-result-took = Took { $duration }

# One fact of a run on a repository reached at several locations: the location
# it used, and its address as the run recorded it.
# $position (count): the location's place in the repository's order, from 1.
# $count (count): how many locations the repository had then, at least 2.
# $address (text): the location's address, with any credentials in it masked. It is shown as it came.
ui-result-used-location = Used location { $position } of { $count }: { $address }

# One fact of a restore or a download: the entry of the snapshot it read, as
# its path from the snapshot's top.
# $entry (text): that path, such as /home/docs, with any secret in it masked; a long one keeps its end after "…". It is shown as it came.
ui-result-entry = Entry { $entry }

# The button in the operations header that re-sorts the rows.
ui-sort-by-started = Sort by started

# Announced politely when the rows are sorted newest first.
ui-sorted-newest = Sorted by started, newest first.

# Announced politely when the rows are sorted oldest first.
ui-sorted-oldest = Sorted by started, oldest first.

# What the operations page says when the daemon holds no operations.
ui-no-operations = No operations yet.

# Shown beside a progress bar in place of its percentage while the
# operation has no total to measure against: a backup before it has
# walked its whole source, or a step that counts without a total.
ui-progress-working = Working…

# Shown below the words of a progress bar that has no total to measure
# against, once its step counts, so a reader can tell a run that is still
# reporting from one that has gone quiet. It is an exact instant, never "a
# minute ago", so it changes only when a new report arrives.
# $when (instant): when the daemon last heard the run report, in the daemon's clock.
ui-progress-reported = Last report at { DATETIME($when, dateStyle: "short", timeStyle: "medium") }

# What a screen reader hears of a progress bar that has no total to measure
# against and knows when its run last reported. It changes at most every 30
# seconds.
# $step (text): the step's own message, such as "Backing up…", or "Working…" when the operation names no step.
# $when (instant): when the daemon last heard the run report, in the daemon's clock.
ui-progress-unknown-value = { $step } Last report at { DATETIME($when, dateStyle: "short", timeStyle: "medium") }

# Shown below the words of a progress bar whose step has counted nothing yet:
# such a step reports only as it begins and ends, so this says how long the
# run has been in it, not when it last reported. It is an exact instant,
# never "for 3 minutes", so it changes only when the step does.
# $when (instant): when the daemon heard the step begin, in the daemon's clock.
ui-progress-since = Since { DATETIME($when, dateStyle: "short", timeStyle: "medium") }

# What a screen reader hears of a progress bar whose step has counted nothing
# yet: the step, then since when the run has been in it.
# $step (text): the step's own message, such as "Listing the packs…", or "Working…" when the operation names no step.
# $when (instant): when the daemon heard the step begin, in the daemon's clock.
ui-progress-since-value = { $step } Since { DATETIME($when, dateStyle: "short", timeStyle: "medium") }

# The name of a running backup's progress bar, named as its row is, by its
# plan, so two running backups' bars are told apart and a check's bar is
# never announced as a backup's.
# $plan (text): the plan's ID, as config.toml names it. It is shown as it came.
ui-plan-progress = Backup progress of { $plan }

# The name of a running maintenance run's, restore's or download's progress
# bar: what it measures and the repository it runs on or reads, by the alias
# this machine gave the repository when the run was first logged, as its row is
# named.
# $kind is the wire text of what runs: forget, prune, check, adopt, restore or
# download; any other kind is an operation.
# $repository (text): the repository's alias. It is shown as it came.
ui-operation-progress-of =
    { $kind ->
        [forget] Forget progress in { $repository }
        [prune] Prune progress of { $repository }
        [check] Check progress of { $repository }
        [adopt] Adoption progress in { $repository }
        [restore] Restore progress from { $repository }
        [download] Download progress from { $repository }
       *[other] Operation progress on { $repository }
    }

# The name of the progress bar of a run the log names no plan or repository
# for, such as one an earlier version logged: what it measures.
# $kind is the wire text of what runs: backup, forget, prune, check, adopt,
# restore or download; any other kind is an operation.
ui-operation-progress =
    { $kind ->
        [backup] Backup progress
        [forget] Forget progress
        [prune] Prune progress
        [check] Check progress
        [adopt] Adoption progress
        [restore] Restore progress
        [download] Download progress
       *[other] Operation progress
    }

# The name of a running restore's progress bar when the log kept its entry
# and its target, as its row is named (ui-operation-restore-of).
# $entry (text): the entry's path in the snapshot. It is shown as it came.
# $repository (text): the repository's alias. It is shown as it came.
# $to (text): in-place or folder, as for ui-operation-restore-of.
# $folder (text): the new folder's path, for folder only. It is shown as it came.
ui-operation-progress-restore-of =
    { $to ->
        [in-place] In-place restore progress of { $entry } from { $repository }
       *[folder] Restore progress of { $entry } from { $repository } to { $folder }
    }

# What a screen reader reads as the value of a progress bar that shows a
# percentage (§4.5): the step, how far, how much of how much, and the time
# left once it can be told. It changes at most every 30 seconds.
# $step (text): the step's own message, such as "Backing up…", or none when the operation names no step.
# $percent (number): how far, as a whole percent.
# $done (number or size): how much is done; a size such as 3.1 GiB when the bar counts bytes, a plain number when it counts things.
# $total (number or size): the whole, in the same unit as $done.
# $left (text): how the time left is told: none (not known yet), soon (under a minute), minutes or hours.
# $minutes (number): the whole minutes left, for minutes.
# $hours (number): the whole hours left, for hours.
ui-progress-value =
    { $step ->
        [none] { NUMBER($percent) }%, { $done } of { $total }
       *[other] { $step } { NUMBER($percent) }%, { $done } of { $total }
    }{ $left ->
        [soon] , less than a minute left
        [minutes] , about { $minutes ->
            [one] { $minutes } minute
           *[other] { $minutes } minutes
        } left
        [hours] , about { $hours ->
            [one] { $hours } hour
           *[other] { $hours } hours
        } left
       *[none] {""}
    }

## The step a running operation is in (§4.4; decision 82), beside its
## progress bar in place of the percentage, or above a bar that shows one.
## Each says what the engine is doing now.

# Reading the index, which lists what each pack holds.
ui-step-reading-index = Reading the { -index }…

# Reading the snapshots of the repository.
ui-step-getting-snapshots = Reading the { -snapshot(form: "other") }…

# Reading the backup's source and writing what is new.
ui-step-backing-up = Backing up…

# Listing the packs the repository holds.
ui-step-listing-packs = Listing the { -pack(form: "other") }…

# Comparing the machine's cache of the repository with the repository.
ui-step-checking-cache = Checking the cache of the { -repository }…

# Comparing a repository's hot copy with the repository itself.
ui-step-checking-hot-repository = Checking the hot copy of the { -repository }…

# A check reading what each snapshot holds.
ui-step-checking-trees = Checking what each { -snapshot } holds…

# A check reading all the data to check it can be read.
ui-step-reading-pack-data = Reading the data in each { -pack }…

# A prune finding which data the snapshots still use.
ui-step-finding-used-data = Finding the data the { -snapshot(form: "other") } use…

# A prune marking packs no index lists, to delete them later.
ui-step-marking-unused-packs = Marking unused { -pack(form: "other") } for deletion…

# A prune moving the data still in use out of packs it will delete.
ui-step-repacking = Moving the data still in use into new { -pack(form: "other") }…

# A prune writing the index anew.
ui-step-rebuilding-index = Rebuilding the { -index }…

# A prune deleting packs and index files no longer needed.
ui-step-deleting-unused-data = Deleting data no longer needed…

# A forget or an adoption deleting snapshots.
ui-step-deleting-snapshots = Deleting { -snapshot(form: "other") }…

# An adoption writing the snapshots it made.
ui-step-saving-snapshots = Saving the new { -snapshot(form: "other") }…

# A status label: the operation waits for its turn.
ui-status-queued = Queued

# A status label: the operation runs.
ui-status-running = Running

# A status label: the operation ended well.
ui-status-succeeded = Succeeded

# A status label: the operation ended well, with warnings.
ui-status-succeeded-with-warnings = Succeeded with warnings

# A status label: the operation ended badly.
ui-status-failed = Failed

# A status label: the operation was canceled.
ui-status-canceled = Canceled

# Announced politely when a backup has been asked for, and shown beside the Back up button of the hub's own card once the hub answered (#1953).
# $plan (text): the plan's ID, as config.toml names it. It is shown as it came.
ui-backup-started = Backup of { $plan } started.

# Announced politely when a backup has been asked for while one of its plan
# runs: it waits for that one to end (decision 75, point 4).
# $plan (text): the plan's ID, as config.toml names it. It is shown as it came.
ui-backup-queued = Backup of { $plan } queued; it starts when the running one ends.

# An instant, as the page's locale writes it.
ui-instant = { DATETIME($when, dateStyle: "short", timeStyle: "medium") }

# When a listed snapshot was taken, as the clock that took it read it, with
# that clock's offset from UTC after it: shown where the viewer's clock was
# at another offset then (§16, decision 56). `when` is the reading, already
# written as the page's locale writes `ui-instant`; `offset` is the offset as
# RFC 3339 writes one ("-06:00"). "UTC" is a string literal: a locale may
# name the reference otherwise ("GMT"), and a pseudolocale leaves it as it is.
ui-snapshot-time-offset = { $when } { "UTC" }{ $offset }

# The heading a live page shows when the daemon cannot be reached at all.
ui-unreachable-heading = Cannot reach { -brand-name }

# What that page says about its state.
ui-unreachable-body = The daemon that serves this page is not answering. It comes back on its own.

# What a live page says while its first answer is still on its way.
ui-loading = Loading…

## An operation's page, `/operations/{id}` (§16, decision 204, point 3): what
## the operation is, how it stands, and the lines its run wrote to the
## daemon log.

# The heading of an operation's page before the page has read the operation.
ui-operation-page-heading = Operation

# An operation's page's title before the page has read the operation.
ui-operation-page-title = Operation – { -brand-name }

# An operation's page's title, as the browser's tab and history show it.
# $name (string): the operation's name, as its row on the operations page names it.
ui-operation-page-named-title = { $name } – { -brand-name }

# The link from an operation's page back to the operations page.
ui-operation-page-back = Back to the operations

# What an operation's page says of when the operation was queued.
# $when (string): the instant, as `ui-instant` writes it.
ui-operation-page-queued = Queued { $when }

# The heading of the section of an operation's page that lists its run's lines.
ui-operation-log-heading = Log

# What the Log section says above the lines.
ui-operation-log-body = The lines this run wrote to { -brand-name }'s log, newest first, with any secret masked as the log masks it. A run keeps its newest 5,000 lines, for 30 days after it ends.

# Shown in the Log section when the run wrote no line.
ui-operation-log-none = This run wrote no line to the log.

# Shown in the Log section when some of the run's oldest lines were let go.
# $count (number): how many lines were let go.
ui-operation-log-let-go =
    { $count ->
        [one] The run's oldest line was let go, to keep within the limit of 5,000 lines a run.
       *[other] The run's { $count } oldest lines were let go, to keep within the limit of 5,000 lines a run.
    }

# Shown in the Log section when the run wrote lines that were lost while the log was too busy to keep them. They are not the run's oldest: they came while the log was behind, and are not numbered.
# $count (number): how many lines were lost.
ui-operation-log-lost =
    { $count ->
        [one] One more line the run wrote was lost while the log was too busy to keep it.
       *[other] { $count } more lines the run wrote were lost while the log was too busy to keep them.
    }

# Shown in the Log section when every line of the run was let go: 30 days after the run ended, or to keep the logs of all runs within 50 MB, the oldest runs first.
ui-operation-log-gone = This run's lines are gone: a run's lines are kept for 30 days after it ends, and the oldest runs' lines go first when the logs of all runs pass 50 MB.

# The button under the lines that reads the next, older lines.
ui-operation-log-older = Show older lines

# Said politely once "Show older lines" has added the older lines under those shown.
# $count (number): how many lines it added.
ui-operation-log-older-shown =
    { $count ->
        [one] One older line shown.
       *[other] { $count } older lines shown.
    }
