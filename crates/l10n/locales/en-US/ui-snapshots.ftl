## The snapshots page: a repository's history grouped by owner, newest first,
## and the maintenance that changes it, each run reviewed before it starts (§4.4).

# The snapshots page's title, as the browser's tab and history show it.
ui-snapshots-title = Snapshots – { -brand-name }

# The snapshots page's heading: its one main heading.
ui-snapshots-heading = Snapshots

# The snapshots page's text, until a repository is chosen.
ui-snapshots-body = The snapshots of a repository, grouped by the plan that owns them, newest first.

# The snapshots table's column of snapshot IDs.
ui-column-snapshot = Snapshot

# The snapshots table's column of the instants snapshots were taken.
ui-column-time = Time

# The button that shows one repository's snapshots, named with the repository.
ui-snapshots-of = Snapshots of { $alias }

# What the snapshots page says when the repository holds no snapshots.
ui-no-snapshots = No snapshots yet.

# The heading of the section of a repository's maintenance, named with the repository.
ui-maintenance-heading = Maintenance of { $alias }

# What the maintenance section says before its buttons.
ui-maintenance-body = Each of these shows what it would do first. Nothing changes until you confirm.

# What the maintenance section says instead, with no buttons but the one that turns maintenance from this machine on, of a repository this machine does not maintain: its entry asks for maintenance by the hub or by nothing.
ui-maintenance-elsewhere = This { -machine } does not maintain this repository, so it cannot forget, prune or check it, or adopt history into its plans.

# A warning on a repository's page while its entry leaves its maintenance to Ladderback, from this machine or by the hub (invariant I5, technical design §7.3). forget, prune, rewrite and repair are the names of restic's and rustic's commands. rustic ignores restic's locks and Ladderback can't stop either program, so only one place, Ladderback, may maintain the repository. A Ladderback prune keeps the data it frees for a while, in case a backup still running needs it; a restic prune deletes it at once. A restic check changes nothing, but it reports that kept data and suggests a restic prune.
ui-maintenance-restic = Leave this { -repository }'s maintenance to { -brand-name }: don't run { "forget" }, { "prune" }, { "rewrite" } or { "repair" } on it with { "restic" } or the { "rustic" } command line. Only one place may maintain a { -repository }, and { -brand-name } can't stop them. A { "restic prune" } deletes at once data that { -brand-name } keeps for a while in case a backup still needs it, which can break { -snapshot(form: "other") }. A { "restic check" } is safe, but don't run the prune it suggests.

# Information on a repository's page while its entry asks nobody here to maintain it, so Ladderback may maintain it from another machine, or something outside Ladderback, such as a cron job, may: nothing here can tell which. It says what ui-maintenance-restic says, for the first case.
ui-maintenance-restic-elsewhere = If { -brand-name } maintains this { -repository } from another { -machine }, don't run { "forget" }, { "prune" }, { "rewrite" } or { "repair" } on it with { "restic" } or the { "rustic" } command line. Only one place may maintain a { -repository }, and a { "restic prune" } deletes at once data that { -brand-name } keeps for a while in case a backup still needs it, which can break { -snapshot(form: "other") }.

# A warning above the maintenance section's buttons when this paired machine holds no lease on the repository from its hub, so the hub has it maintain nothing (technical design §7.3). It goes once the hub grants a lease.
# $since (instant): since when maintenance is paused, read in the viewer's zone.
ui-maintenance-paused = Maintenance from this { -machine } has been paused since { DATETIME($since, dateStyle: "medium") }, because it holds no lease on this repository from its { -hub }. It starts again once the { -hub } grants one.

# The button that reviews a forget: the snapshots the plans' retention no longer keeps.
ui-maintenance-forget = Forget snapshots

# The button that reviews a prune: the data no snapshot uses.
ui-maintenance-prune = Prune unused data

# The button that reviews a check of the repository.
ui-maintenance-check = Check the repository

# The button after a repository's maintenance that asks this machine to maintain it, which first opens a dialog that says what that means.
ui-maintainer-on = Maintain from this { -machine }

# The button after a repository's maintenance that asks this machine to stop maintaining it, which first opens a dialog that says what stops.
ui-maintainer-off = Stop maintaining from this { -machine }

# The title of the dialog that asks before this machine maintains a repository.
# $alias (text): the repository's alias, such as demo.
ui-maintainer-on-title = Maintain { $alias } from this { -machine }

# What that dialog says: what maintaining means, and why to leave it off. Nothing can tell whether another machine maintains the repository, so the person is told that only one place may.
# $alias (text): the repository's alias, such as demo.
ui-maintainer-on-body = This { -machine } will forget, prune and check { $alias }, and adopt history into its plans. Only one place may maintain a repository, so leave this off when another { -machine } or the { -hub } already does.

# The button in that dialog that turns maintenance from this machine on.
ui-maintainer-on-confirm = Turn on maintenance

# The title of the dialog that asks before this machine stops maintaining a repository.
# $alias (text): the repository's alias, such as demo.
ui-maintainer-off-title = Stop maintaining { $alias } from this { -machine }

# What that dialog says: what stops, and that backups go on while nothing removes old snapshots.
# $alias (text): the repository's alias, such as demo.
ui-maintainer-off-body = This { -machine } will stop forgetting, pruning and checking { $alias }, and adopting history into its plans. Backups go on, but nothing removes old snapshots until another place maintains it.

# The button in that dialog that turns maintenance from this machine off.
ui-maintainer-off-confirm = Turn off maintenance

# Said in either dialog while the daemon saves the change.
ui-maintainer-saving = Saving the change…

# Announced once this machine maintains the repository.
# $alias (text): the repository's alias, such as demo.
ui-maintainer-on-done = This { -machine } now maintains { $alias }.

# Announced once this machine no longer maintains the repository.
# $alias (text): the repository's alias, such as demo.
ui-maintainer-off-done = This { -machine } no longer maintains { $alias }.

# What the maintenance section shows while a review is being prepared.
ui-maintenance-preparing = Preparing the review…

# What the maintenance section shows, and the review that confirmed it says, while the start of a run is on its way. $kind is the wire text of what starts: forget, prune, check or adopt.
ui-maintenance-starting =
    { $kind ->
        [forget] Starting the forget…
        [prune] Starting the prune…
        [check] Starting the check…
       *[adopt] Starting the adoption…
    }

# What the maintenance section says while a run goes on. $kind is the wire text of what runs: forget, prune, check or adopt.
ui-maintenance-running =
    { $kind ->
        [forget] A forget is running.
        [prune] A prune is running.
        [check] A check is running.
       *[adopt] An adoption is running.
    }

# What the maintenance section says, and what is said politely once, while a run waits for its turn: this machine runs only so many maintenance runs at once, as [agent] maintenance-concurrency says. $kind is the wire text of what waits: forget, prune, check or adopt.
ui-maintenance-waiting =
    { $kind ->
        [forget] A forget is waiting for its turn.
        [prune] A prune is waiting for its turn.
        [check] A check is waiting for its turn.
       *[adopt] An adoption is waiting for its turn.
    }

# The button that asks the run that goes on to stop.
ui-maintenance-cancel = Cancel the run

# Said politely, and shown, when a run finished. $kind is the wire text of what ran: forget, prune, check or adopt. A check that says this found nothing.
ui-maintenance-finished =
    { $kind ->
        [forget] Forget finished.
        [prune] Prune finished.
        [check] Check finished. It found nothing wrong.
       *[adopt] Adoption finished.
    }

# Said politely, and shown, when a check ran to its end and found only things to tidy, which it lists below this line; with no error found, no snapshot's data depends on them. $warnings (count): how many it found.
ui-maintenance-check-untidy =
    { $warnings ->
        [one] Check finished. It found one thing to tidy, listed below, and no errors.
       *[other] Check finished. It found { $warnings } things to tidy, listed below, and no errors.
    }

# Said assertively, and shown, when a check ran to its end and found errors, which it lists below this line with what else it found. An error is damage in the repository, or a part of the repository, or of this machine's copy of it, that could not be read or did not match. $errors (count): how many errors it found.
ui-maintenance-check-errors =
    { $errors ->
        [one] Check finished. It found an error, listed below.
       *[other] Check finished. It found { $errors } errors, listed below.
    }

# What follows the list of what a check found when the list leaves some out, a sentence of its own; $count is how many it leaves out.
ui-maintenance-check-more =
    { $count ->
        [one] The check found 1 more that is not listed.
       *[other] The check found { $count } more that are not listed.
    }

# Said politely, and shown, when a run was canceled. $kind is the wire text of what ran: forget, prune, check or adopt.
ui-maintenance-canceled =
    { $kind ->
        [forget] Forget canceled.
        [prune] Prune canceled.
        [check] Check canceled.
       *[adopt] Adoption canceled.
    }

# Said assertively, and shown, when a run failed. $kind is the wire text of what ran: forget, prune, check or adopt.
ui-maintenance-failed =
    { $kind ->
        [forget] Forget failed.
        [prune] Prune failed.
        [check] Check failed.
       *[adopt] Adoption failed.
    }

# Said politely, and shown, when this page stopped watching a run that goes on. $kind is the wire text of what runs: forget, prune, check or adopt.
ui-maintenance-unwatched =
    { $kind ->
        [forget] This page stopped watching the forget, which goes on. The Operations page shows how it ends.
        [prune] This page stopped watching the prune, which goes on. The Operations page shows how it ends.
        [check] This page stopped watching the check, which goes on. The Operations page shows how it ends.
       *[adopt] This page stopped watching the adoption, which goes on. The Operations page shows how it ends.
    }

# The heading of the section of one plan's snapshots.
ui-snapshots-plan = Plan { $plan }

# The caption of the table of one plan's snapshots.
ui-snapshots-of-plan = Snapshots of plan { $plan }

# What follows a list that shows only the newest of its snapshots, a sentence of its own; $count is how many it leaves out.
ui-snapshots-more =
    { $count ->
        [one] 1 more snapshot is not listed.
       *[other] { $count } more snapshots are not listed.
    }

## The Snapshots page: a repository's last check, and the attention its
## skipped scheduled runs need (decision 184, points 6 and 7; #974).

# In a repository's maintenance section, the repository's last check that ran to its end, and what it read: the structure only, all of the data, or a share of it. A share is the share the check was asked to read, which a small repository may not fill, so it is told as asked.
# $at (time): when the check finished.
# $read (text): structure, all or share.
# $share (text): the share asked for, as the configuration writes it, such as 5%; empty unless $read is share.
ui-last-check =
    { $read ->
        [structure] Last check: { DATETIME($at, dateStyle: "medium", timeStyle: "short") }. It read the structure of the { -repository } only.
        [all] Last check: { DATETIME($at, dateStyle: "medium", timeStyle: "short") }. It read the structure and all of the data.
       *[share] Last check: { DATETIME($at, dateStyle: "medium", timeStyle: "short") }. It was asked to read the structure and { $share } of the data.
    }

# What the repository's last check found, in a paragraph of its own after ui-last-check. An error is damage in the repository; a thing to tidy is something the next prune tidies.
# $errors (count): how many errors it found.
# $warnings (count): how many things to tidy it found.
ui-last-check-found =
    { $errors ->
        [0]
            { $warnings ->
                [0] It found nothing wrong.
                [one] It found one thing to tidy, and no errors.
               *[other] It found { $warnings } things to tidy, and no errors.
            }
        [one] It found an error.
       *[other] It found { $errors } errors.
    }

# In a repository's maintenance section, when no check of it has run to its end on this machine.
ui-last-check-none = No check of this { -repository } has run to its end on this { -machine } yet.

# A warning in a repository's maintenance section: its scheduled checks or prunes were skipped three times or more with no run of that kind between them. ui-skipped-in-a-row-reason, in a paragraph of its own after it in the same alert, says why the last was skipped.
# $kind (text): check or prune.
# $at (time): when the last of them was skipped.
ui-skipped-in-a-row =
    { $kind ->
        [check] Needs attention: this { -repository }'s scheduled check was skipped at least three times in a row, the last time on { DATETIME($at, dateStyle: "medium", timeStyle: "short") }.
       *[prune] Needs attention: this { -repository }'s scheduled prune was skipped at least three times in a row, the last time on { DATETIME($at, dateStyle: "medium", timeStyle: "short") }.
    }

# Why the last of those scheduled runs was skipped, in a paragraph of its own after ui-skipped-in-a-row, in the same alert.
# $reason (text): held-by-backups, run-going, on-battery or restart.
ui-skipped-in-a-row-reason =
    { $reason ->
        [held-by-backups] Backups to it were still running when the next one came due.
        [run-going] Another maintenance run of it was still going when the next one came due.
        [restart] { -brand-name } stopped or restarted while it waited to run.
       *[on-battery] This { -machine } ran on battery, and the schedule asks for AC power.
    }

## A repository's stats at the end of the snapshots page (§4.4, §16 decision
## 104): four figures as last read, and a button that reads them now.

# The heading of the section of a repository's stats, named with the repository; it also names the table of the figures.
ui-stats-heading = Stats of { $alias }

# What the stats section shows of a repository whose stats have never been read.
ui-stats-none = No stats have been read yet.

# The stats table's header of the column of row headers, each naming a figure.
ui-stats-column-figure = Figure

# The stats table's header of the column of the figures as read.
ui-stats-column-value = Value

# The stats table's row header of how many snapshots the repository holds.
ui-stats-snapshots = Snapshots

# The stats table's row header of the size of the sources the snapshots hold, added up: a file two snapshots hold counts twice.
ui-stats-total-size = Total size

# The stats table's row header of what the repository stores for the snapshots, after deduplication and compression.
ui-stats-stored-size = Stored size

# The stats table's row header of what compression saved.
ui-stats-compression = Compression

# The stats table's count of snapshots.
# $count (number): how many snapshots the repository holds.
ui-stats-count = { $count }

# A size in the stats table.
# $bytes (bytes): the size, as a size such as 1 MiB.
ui-stats-size = { $bytes }

# What compression saved, in the stats table.
# $percent (number): the share of the data's raw size compression saved, a whole percent.
ui-stats-saved = { NUMBER($percent) }% saved

# What the stats table shows for compression when the repository stores no data, so compression saved nothing it could tell.
ui-stats-saved-none = None: the repository stores no data yet.

# When the stats shown were read, below their table, in the viewer's own zone.
# $when (instant): when they were read.
ui-stats-taken = Read { DATETIME($when, dateStyle: "short", timeStyle: "medium") }.

# The button that reads the repository's stats now.
ui-stats-read = Read the stats now

# Shown, and announced politely, while the stats are being read.
ui-stats-reading = Reading the stats…

# Announced politely when the stats were read; the table then shows them.
ui-stats-done = Stats read.
