## A snapshot's page: its tree of folders and files, each folder read as it
## is opened (§4.4, §4.5).

# A snapshot's page's title, as the browser's tab and history show it.
ui-snapshot-title = Snapshot – { -brand-name }

# A snapshot's page's heading: its one main heading.
# $snapshot (text): the snapshot's short ID, its first 8 hexadecimal digits.
# $alias (text): the repository's alias, such as demo.
ui-snapshot-heading = Snapshot { $snapshot } of { $alias }

# A snapshot's page's text above its tree, saying how to use it.
ui-snapshot-body = The folders and files the { -snapshot } holds, in the order it records them. Tab moves into the tree, where the arrow keys move from row to row and open and close folders, Home and End go to the first and last rows, and typing the first letters of a name goes to it.

# The name of a snapshot's tree.
ui-snapshot-tree = Folders and files

# What a snapshot's page says in place of a tree when the snapshot holds nothing.
ui-snapshot-empty = The { -snapshot } holds no folders or files.

# The link from a snapshot's page back to the snapshots page.
ui-snapshot-back = Back to the snapshots

# What a row of a snapshot's tree says after its name, on screen and to a
# screen reader, when the snapshot recorded no modification time.
# $kind (text): what the entry is, and how far a folder is read: folder,
# loading (a folder whose entries are on their way), empty (a folder read,
# holding nothing), failed (a folder that could not be read), file, link or
# other (a device, a pipe or a socket).
# $size (bytes): a file's size, such as 2 KiB.
ui-tree-entry =
    { $kind ->
        [folder] Folder
        [loading] Folder, loading
        [empty] Folder, empty
        [failed] Folder that could not be read
        [file] File, { $size }
        [link] Link
       *[other] Device, pipe or socket
    }

# What a row of a snapshot's tree says after its name, with when the entry
# was last modified. $kind and $size are as in ui-tree-entry.
# $modified (text): when, as the page writes an instant.
ui-tree-entry-modified =
    { $kind ->
        [folder] Folder, modified { $modified }
        [loading] Folder, loading, modified { $modified }
        [empty] Folder, empty, modified { $modified }
        [failed] Folder that could not be read, modified { $modified }
        [file] File, { $size }, modified { $modified }
        [link] Link, modified { $modified }
       *[other] Device, pipe or socket, modified { $modified }
    }

# The last row of a folder in a snapshot's tree while more of it is to read:
# activating it reads the next entries.
# $shown (count): how many of the folder's entries are shown.
# $total (count): how many it holds.
ui-tree-more = Show more: { $shown } of { $total } shown

# The heading of the section of history that no plan of this machine owns.
ui-orphaned-heading = Orphaned history

# What the orphaned section says about its groups.
ui-orphaned-body = No plan of this { -machine } owns these snapshots now. A forget leaves them alone, and adopting a group rewrites it into a plan.

# The heading of an orphaned group. $owner is both when the group carries the tags of a machine and a plan, plan or agent when it carries one of them, and neither when it carries none; $plan and $agent are the tags, $agent the machine's.
ui-orphaned-group =
    { $owner ->
        [both] Plan { $plan } of { -machine } { $agent }
        [plan] Plan { $plan } of an unknown { -machine }
        [agent] An unknown plan of { -machine } { $agent }
       *[neither] History of an unknown { -machine } and plan
    }

# The caption of the table of an orphaned group's snapshots; $owner, $plan and $agent are as in the group's heading.
ui-orphaned-caption =
    { $owner ->
        [both] Snapshots of plan { $plan } of { -machine } { $agent }
        [plan] Snapshots of plan { $plan } of an unknown { -machine }
        [agent] Snapshots of an unknown plan of { -machine } { $agent }
       *[neither] Snapshots of an unknown { -machine } and plan
    }

# The button that adopts an orphaned group, named by its machine and plan, into a plan of this machine.
ui-adopt-orphaned = Adopt history of plan { $plan } from { -machine } { $agent } into plan { $into }

# What an orphaned group says when it lacks the tag of a machine or of a plan, which an adoption names.
ui-orphaned-untagged = This history lacks the tag of a { -machine } or a plan, so it cannot be adopted.

# What an orphaned group says when no plan of this machine could take it.
ui-orphaned-no-plan = No plan of this { -machine } could take this history, so it cannot be adopted.

# The heading of the section of history that no machine tagged.
ui-unmanaged-heading = Unmanaged history

# What the unmanaged section says about its groups.
ui-unmanaged-body = No { -machine } tagged these snapshots. A forget leaves them alone, and a plan that backs up the same host, label and paths can adopt them.

# The heading of an unmanaged group. $labeled is yes when the group has a label and no when it has none; $hostname is its host and $label its label.
ui-unmanaged-group =
    { $labeled ->
        [yes] Host { $hostname }, label { $label }
       *[no] Host { $hostname }, no label
    }

# What introduces the list of the paths an unmanaged group backed up.
ui-unmanaged-paths = Paths:

# The caption of the table of an unmanaged group's snapshots; $labeled, $hostname and $label are as in the group's heading.
ui-unmanaged-caption =
    { $labeled ->
        [yes] Snapshots of host { $hostname }, label { $label }
       *[no] Snapshots of host { $hostname }, no label
    }

# The button that adopts an unmanaged group into the plan that backs up the same things; $labeled, $hostname and $label are as in the group's heading, $into is the plan.
ui-adopt-unmanaged =
    { $labeled ->
        [yes] Adopt history of host { $hostname }, label { $label } into plan { $into }
       *[no] Adopt history of host { $hostname }, no label into plan { $into }
    }

# What an unmanaged group says when no plan of this machine could adopt it.
ui-unmanaged-no-plan = No plan of this { -machine } backs up this host, label and paths, so this history cannot be adopted.

# The title of the review of a forget, named with the repository.
ui-review-title-forget = Forget snapshots of { $alias }

# The title of the review of a prune, named with the repository.
ui-review-title-prune = Prune { $alias }

# The title of the review of a check, named with the repository.
ui-review-title-check = Check { $alias }

# The title of the review of an adoption, named with the plan that takes the history.
ui-review-title-adopt = Adopt history into { $plan }

# The button that confirms a forget; $count is how many snapshots it removes.
ui-review-confirm-forget =
    { $count ->
        [one] Forget 1 snapshot
       *[other] Forget { $count } snapshots
    }

# The button that confirms an adoption; $count is how many snapshots it rewrites.
ui-review-confirm-adopt =
    { $count ->
        [one] Adopt 1 snapshot
       *[other] Adopt { $count } snapshots
    }

# The button that confirms a prune.
ui-review-confirm-prune = Start prune

# The button that confirms a check.
ui-review-confirm-check = Start check

# What a forget does to the snapshots of one plan; $remove of its $total go.
ui-review-removes =
    { $remove ->
        [one]
            { $total ->
                [one] Plan { $plan }: its 1 snapshot is forgotten.
               *[other] Plan { $plan }: 1 of its { $total } snapshots is forgotten.
            }
       *[other] Plan { $plan }: { $remove } of its { $total } snapshots are forgotten.
    }

# What a forget does to a plan whose retention lets none of its $total snapshots go.
ui-review-removes-none =
    { $total ->
        [one] Plan { $plan }: nothing is forgotten among its 1 snapshot.
       *[other] Plan { $plan }: nothing is forgotten among its { $total } snapshots.
    }

# What a forget says when no plan of this machine backs up to the repository.
ui-review-no-plans = No plan of this { -machine } backs up to this repository, so a forget has nothing to keep or remove.

# What a forget leaves alone when it finds only orphaned history; $snapshots counts the snapshots.
ui-review-leaves-orphaned = Left alone: orphaned snapshots ({ $snapshots }), which no plan of this { -machine } owns.

# What a forget leaves alone when it finds only unmanaged history; $snapshots counts the snapshots.
ui-review-leaves-unmanaged = Left alone: unmanaged snapshots ({ $snapshots }), which no { -machine } tagged.

# What a forget leaves alone when it finds both kinds of history, counted by $orphaned and $unmanaged.
ui-review-leaves-both = Left alone: orphaned snapshots ({ $orphaned }), which no plan of this { -machine } owns, and unmanaged snapshots ({ $unmanaged }), which no { -machine } tagged.

# What an adoption does; $snapshots is how many snapshots become part of the plan $into.
ui-review-adopts =
    { $snapshots ->
        [one] 1 snapshot becomes part of plan { $into }. It gets a new ID and keeps its tree.
       *[other] { $snapshots } snapshots become part of plan { $into }. They get new IDs and keep their trees.
    }

# What an adoption says when no snapshot is left to adopt into the plan $into.
ui-review-adopts-none = No snapshots are left to adopt into plan { $into }.

# What a prune's dry run found. $marked counts the packs marked as unused now, $deleted the packs deleted now (marked earlier), $recovered the packs a snapshot uses again, which the prune marks for recovery or brings back once they have been marked for recovery long enough; $bytes is the size the deleted packs free.
ui-review-prunes =
    Marked as unused now: { $marked ->
        [one] 1 { -pack }
       *[other] { $marked } { -pack(form: "other") }
    }. Deleted now, marked earlier: { $deleted ->
        [one] 1 { -pack }
       *[other] { $deleted } { -pack(form: "other") }
    }, freeing { $bytes }. Used by a { -snapshot } again, marked for recovery now or brought back now: { $recovered ->
        [one] 1 { -pack }
       *[other] { $recovered } { -pack(form: "other") }
    }.

# How long the packs that are marked now wait for a later prune to delete them, in whole days; $days counts them.
ui-review-prune-wait-days =
    { $days ->
        [one] A later prune deletes the { -pack(form: "other") } marked now, after 1 day.
       *[other] A later prune deletes the { -pack(form: "other") } marked now, after { $days } days.
    }

# How long the packs that are marked now wait for a later prune to delete them, in hours; $hours counts them.
ui-review-prune-wait-hours =
    { $hours ->
        [one] A later prune deletes the { -pack(form: "other") } marked now, after 1 hour.
       *[other] A later prune deletes the { -pack(form: "other") } marked now, after { $hours } hours.
    }

# What a check reads when it looks at the repository's structure only.
ui-review-checks-structure = The check reads the structure of the repository and changes nothing. It holds the repository while it runs.

# What a check reads when it also reads all the data.
ui-review-checks-data = The check reads the structure and all the data of the repository, which takes longer, and changes nothing. It holds the repository while it runs.

# The caption of the table of the snapshots a forget removes from the plan $plan.
ui-review-forget-caption = Snapshots forgotten from plan { $plan }

# The caption of the table of the snapshots an adoption rewrites into the plan $plan.
ui-review-adopt-caption = Snapshots adopted into plan { $plan }

# Announced politely when the settle-poll after a start or a cancel ran out
# of its budget without the store ever saying how the run ended.
# $kind (text): "backup" for a backup with a plan, which the sentence names;
#   any other value says "the run": the wire text of what ran for anything
#   but a backup (check, prune, forget, adopt, restore, download), or "other"
#   for a backup the log keeps no plan for.
# $plan (text): the backup plan's ID; used for a backup only.
ui-still-waiting =
    { $kind ->
        [backup] Still waiting for Ladderback to say how the backup of { $plan } ended.
       *[other] Still waiting for Ladderback to say how the run ended.
    }

## Restoring an entry of a snapshot from its page (§10.4): the Restore
## button beside the tree, its dialog and what is said as it runs.

# The heading of the pane beside a snapshot's tree that acts on the entry the tree selects.
ui-restore-pane = Selected entry

# What that pane says while the tree selects nothing.
ui-restore-pane-empty = Select a folder or file in the tree to restore or download it.

# The button that opens the restore dialog for the entry the tree selects, and that dialog's title.
# $name (text): the entry's name, as the tree shows it.
ui-restore-button = Restore { $name }

# What the restore dialog says first, which a screen reader reads as the dialog opens.
# $name (text): the entry's name, as the tree shows it.
# $snapshot (text): the snapshot's short ID.
# $alias (text): the repository's alias.
ui-restore-summary = This restores { $name } as { -snapshot } { $snapshot } of { $alias } holds it. A restore never deletes a file.

# The name of the choice of where to restore.
ui-restore-where = Where to restore

# The choice to restore into a folder made for this restore.
ui-restore-new-folder = Into a new folder

# The choice to restore over the original files, which adds and overwrites and never deletes.
ui-restore-in-place = Over the original files

# What the choice of where to restore says under its name.
ui-restore-where-hint = A new folder is made for it in the { -machine }'s restore folder. Over the original files, it first reads what it would change.

# Said in the restore dialog while the dry run of a restore over the original files reads what it would change.
ui-restore-previewing = Reading what a restore over the original files would change…

# What the dry run of a restore over the original files found, said in the restore dialog before it can be confirmed.
# $added (count): files it would add, where nothing is.
# $overwritten (count): files it would overwrite, which differ from the snapshot's.
# $unchanged (count): files already as the snapshot holds them.
ui-restore-preview =
    { $added ->
        [one] { $added } file added
       *[other] { $added } files added
    }, { $overwritten } overwritten, { $unchanged ->
        [one] { $unchanged } left as it is
       *[other] { $unchanged } left as they are
    }. Files the { -snapshot } doesn't hold stay.

# Beside the restore dialog's confirm button, while restoring over the original files waits for its dry run; also said when that button is pressed then.
ui-restore-held-reading = Restoring over the original files waits until the dry run says what it would change.

# Beside the restore dialog's confirm button, after the dry run of a restore over the original files couldn't be read; also said when that button is pressed then.
ui-restore-held-unread = The dry run couldn't be read, so nothing is restored over the original files. Read it again, or restore into a new folder.

# The button in the restore dialog that asks for the dry run again, after it couldn't be read.
ui-restore-read-again = Read the dry run again

# The label of the step-up field with sign-in off: the snapshot's short ID.
ui-restore-snapshot-id = Snapshot ID

# What the step-up field says under its label with sign-in off, before the short ID it shows.
ui-restore-snapshot-id-hint = Type or paste this { -snapshot }'s short ID to confirm:

# The restore dialog's confirm button.
ui-restore-confirm = Restore

# Said in the restore dialog while the restore is being started.
ui-restore-starting = Starting the restore…

# The step-up field's error with sign-in off, when what was typed is not the snapshot's short ID. Nothing was restored.
# $length (count): how many characters the short ID has.
ui-restore-wrong-id = That is not this { -snapshot }'s ID. Type or paste { $length } characters shown above.

# The step-up field's error with sign-in on, when what was typed is not the admin password. Nothing was restored.
ui-restore-wrong-password = That is not the admin password, so nothing was restored. Type it again, or fill it in from your password manager.

# Said politely once a restore started, while it runs.
# $name (text): the entry restored, as the tree shows it.
ui-restore-running = Restore of { $name } started.

# Said politely when a restore finished.
# $name (text): the entry restored, as the tree shows it.
ui-restore-finished = Restore of { $name } finished.

# Said politely when a restore into a new folder finished, naming that folder.
# $name (text): the entry restored, as the tree shows it.
# $folder (text): the folder made for the restore, its full path on this machine.
ui-restore-finished-into = Restore of { $name } finished. Its files are in { $folder }.

# Said politely when a restore was canceled. What it wrote before stays.
# $name (text): the entry restored, as the tree shows it.
ui-restore-canceled = Restore of { $name } was canceled. What it wrote before stays.

# Said politely when a restore into a new folder was canceled, naming that
# folder. What it wrote before stays there.
# $name (text): the entry restored, as the tree shows it.
# $folder (text): the folder made for the restore, its full path on this machine.
ui-restore-canceled-into = Restore of { $name } was canceled. What it wrote before stays in { $folder }.

# Said urgently when a restore failed. The Operations page says why.
# $name (text): the entry restored, as the tree shows it.
ui-restore-failed = Restore of { $name } failed. The Operations page says why.

# Said when the page stopped waiting for a restore, which goes on.
# $name (text): the entry restored, as the tree shows it.
ui-restore-unwatched = The daemon stopped answering, so this page can't say how the restore of { $name } ends. The Operations page will show it.

## Downloading an entry of a snapshot from its page (§10.4): the Download
## button beside the tree, its dialog and what is said once the browser has it.

# The button that opens the download dialog for the entry the tree selects, and that dialog's title.
# $name (text): the entry's name, as the tree shows it.
ui-download-button = Download { $name }

# What the download dialog says first, which a screen reader reads as the dialog opens.
# $name (text): the entry's name, as the tree shows it.
# $snapshot (text): the snapshot's short ID.
# $alias (text): the repository's alias.
ui-download-summary = This downloads { $name } as { -snapshot } { $snapshot } of { $alias } holds it, to this browser's downloads.

# The name of the choice of archive a folder is downloaded as.
ui-download-format = Archive format

# What the choice of archive format says under its name: neither archive compresses what it holds.
ui-download-format-hint = Either archive holds the files as they are, not compressed.

# The choice to download a folder as a tar archive. The extension is a literal.
ui-download-tar = Tar ({ ".tar" })

# The choice to download a folder as a zip archive. The extension is a literal.
ui-download-zip = Zip ({ ".zip" })

# The download dialog's confirm button.
ui-download-confirm = Download

# Said in the download dialog while the download is being confirmed.
ui-download-starting = Starting the download…

# The step-up field's error with sign-in off, when what was typed is not the snapshot's short ID. Nothing was downloaded.
# $length (count): how many characters the short ID has.
ui-download-wrong-id = That is not this { -snapshot }'s ID. Type or paste { $length } characters shown above.

# The step-up field's error with sign-in on, when what was typed is not the admin password. Nothing was downloaded.
ui-download-wrong-password = That is not the admin password, so nothing was downloaded. Type it again, or fill it in from your password manager.

# Said politely once the download was handed to the browser, which saves it as it does any download.
# $name (text): the entry downloaded, as the tree shows it.
ui-download-handed = Download of { $name } started. The browser saves it with its other downloads.
