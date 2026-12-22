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

# A warning above the maintenance section's buttons when this paired machine's maintenance of the repository is paused because its hub holds the machine pending: the hub grants nothing until a person approves the machine there (technical design §7.3, decision 210).
# $dated (text): "yes" when the page says since when maintenance is paused, "no" when the machine noted no time it can read.
# $since (instant): since when maintenance is paused, read in the viewer's zone; given only when $dated is "yes".
ui-maintenance-paused-awaiting-approval = { $dated ->
        [yes] Maintenance from this { -machine } has been paused since { DATETIME($since, dateStyle: "medium") }, because its { -hub } hasn't approved this { -machine } yet. It starts once someone approves it on the { -hub }.
       *[no] Maintenance from this { -machine } is paused, because its { -hub } hasn't approved this { -machine } yet. It starts once someone approves it on the { -hub }.
    }

# A warning above the maintenance section's buttons when this paired machine's maintenance of the repository is paused because its hub hasn't granted it a lease on the repository yet. It goes once the hub grants one (technical design §7.3, decision 210).
# $dated (text): "yes" when the page says since when maintenance is paused, "no" when the machine noted no time it can read.
# $since (instant): since when maintenance is paused, read in the viewer's zone; given only when $dated is "yes".
ui-maintenance-paused-awaiting-grant = { $dated ->
        [yes] Maintenance from this { -machine } has been paused since { DATETIME($since, dateStyle: "medium") }, because its { -hub } hasn't granted it a lease on this repository yet.
       *[no] Maintenance from this { -machine } is paused, because its { -hub } hasn't granted it a lease on this repository yet.
    }

# A warning above the maintenance section's buttons when this paired machine's hub refused its claim to maintain the repository, because another machine, named, holds its lease (technical design §7.3, decision 210). It says when the hub first refused the claim and, apart from that, since when maintenance is paused, which may be earlier: the pause can start when a lease runs out, before any refusal. It offers the way out: the dialog that stops maintenance here, or the entry's maintenance setting.
# $refused (text): "yes" when the page says when the hub first refused the claim, "no" when the machine kept no time it can read.
# $refused_at (instant): when the hub first refused the claim, read in the viewer's zone; given only when $refused is "yes".
# $dated (text): "yes" when the page says since when maintenance is paused, "no" when the machine noted no time it can read.
# $since (instant): since when maintenance is paused, read in the viewer's zone; given only when $dated is "yes".
# $holder (text): the hostname of the machine that holds the repository's lease, such as nas.
ui-maintenance-paused-refused = { $refused ->
        [yes] { $dated ->
            [yes] { $holder } maintains this repository, so the { -hub } refused this { -machine }'s claim on { DATETIME($refused_at, dateStyle: "medium") }. Maintenance from this { -machine } has been paused since { DATETIME($since, dateStyle: "medium") }. Stop maintaining it from this { -machine }, or set its maintenance to { "hub" }.
           *[no] { $holder } maintains this repository, so the { -hub } refused this { -machine }'s claim on { DATETIME($refused_at, dateStyle: "medium") }. Stop maintaining it from this { -machine }, or set its maintenance to { "hub" }.
        }
       *[no] { $dated ->
            [yes] { $holder } maintains this repository, so the { -hub } refused this { -machine }'s claim. Maintenance from this { -machine } has been paused since { DATETIME($since, dateStyle: "medium") }. Stop maintaining it from this { -machine }, or set its maintenance to { "hub" }.
           *[no] { $holder } maintains this repository, so the { -hub } refused this { -machine }'s claim. Stop maintaining it from this { -machine }, or set its maintenance to { "hub" }.
        }
    }

# A warning above the maintenance section's buttons when this paired machine's hub refused its claim to maintain the repository, because another machine maintains the repository or may still use it, so only the hub may maintain it (technical design §7.3, decision 210). It says when the hub first refused the claim and, apart from that, since when maintenance is paused, which may be earlier.
# $refused (text): "yes" when the page says when the hub first refused the claim, "no" when the machine kept no time it can read.
# $refused_at (instant): when the hub first refused the claim, read in the viewer's zone; given only when $refused is "yes".
# $dated (text): "yes" when the page says since when maintenance is paused, "no" when the machine noted no time it can read.
# $since (instant): since when maintenance is paused, read in the viewer's zone; given only when $dated is "yes".
ui-maintenance-paused-refused-shared = { $refused ->
        [yes] { $dated ->
            [yes] Another { -machine } maintains or may still use this repository, so only the { -hub } may maintain it, and the { -hub } refused this { -machine }'s claim on { DATETIME($refused_at, dateStyle: "medium") }. Maintenance from this { -machine } has been paused since { DATETIME($since, dateStyle: "medium") }. Stop maintaining it from this { -machine }, or set its maintenance to { "hub" }.
           *[no] Another { -machine } maintains or may still use this repository, so only the { -hub } may maintain it, and the { -hub } refused this { -machine }'s claim on { DATETIME($refused_at, dateStyle: "medium") }. Stop maintaining it from this { -machine }, or set its maintenance to { "hub" }.
        }
       *[no] { $dated ->
            [yes] Another { -machine } maintains or may still use this repository, so only the { -hub } may maintain it, and the { -hub } refused this { -machine }'s claim. Maintenance from this { -machine } has been paused since { DATETIME($since, dateStyle: "medium") }. Stop maintaining it from this { -machine }, or set its maintenance to { "hub" }.
           *[no] Another { -machine } maintains or may still use this repository, so only the { -hub } may maintain it, and the { -hub } refused this { -machine }'s claim. Stop maintaining it from this { -machine }, or set its maintenance to { "hub" }.
        }
    }

# A warning above the maintenance section's buttons when this paired machine's maintenance of the repository is paused because its hub put off its answer to the claim: the hub has just started and waits for other machines to report, waits for this machine to prove the lease it held, or is recovering, holding its leases or out of lease numbers (technical design §7.3, decision 210). The example names the usual causes only.
# $dated (text): "yes" when the page says since when maintenance is paused, "no" when the machine noted no time it can read.
# $since (instant): since when maintenance is paused, read in the viewer's zone; given only when $dated is "yes".
ui-maintenance-paused-deferred = { $dated ->
        [yes] Maintenance from this { -machine } has been paused since { DATETIME($since, dateStyle: "medium") }, because its { -hub } hasn't decided on its claim yet, for instance while the { -hub } waits for other { -machine(form: "other") } to report or for this { -machine } to prove its lease.
       *[no] Maintenance from this { -machine } is paused, because its { -hub } hasn't decided on its claim yet, for instance while the { -hub } waits for other { -machine(form: "other") } to report or for this { -machine } to prove its lease.
    }

# A warning above the maintenance section's buttons when this paired machine's maintenance of the repository is paused because the machine maintains more repositories itself than one report to its hub can carry, so the hub never heard its claim on this one; it says to set some of them to "hub" or "none" (technical design §7.3, decision 210).
# $dated (text): "yes" when the page says since when maintenance is paused, "no" when the machine noted no time it can read.
# $since (instant): since when maintenance is paused, read in the viewer's zone; given only when $dated is "yes".
ui-maintenance-paused-left-out-of-report = { $dated ->
        [yes] Maintenance from this { -machine } has been paused since { DATETIME($since, dateStyle: "medium") }, because this { -machine } maintains more repositories itself than one report to its { -hub } can carry, so the { -hub } never heard its claim on this one. Set the maintenance of some of them to { "hub" } or { "none" }.
       *[no] Maintenance from this { -machine } is paused, because this { -machine } maintains more repositories itself than one report to its { -hub } can carry, so the { -hub } never heard its claim on this one. Set the maintenance of some of them to { "hub" } or { "none" }.
    }

# A warning above the maintenance section's buttons when this paired machine's maintenance of the repository is paused because the repository's entry records no repository ID, so the machine can't ask its hub for a lease on it (technical design §7.3, decision 210).
# $dated (text): "yes" when the page says since when maintenance is paused, "no" when the machine noted no time it can read.
# $since (instant): since when maintenance is paused, read in the viewer's zone; given only when $dated is "yes".
ui-maintenance-paused-no-recorded-id = { $dated ->
        [yes] Maintenance from this { -machine } has been paused since { DATETIME($since, dateStyle: "medium") }, because this repository's entry records no ID, so its { -hub } can't be asked for a lease on it.
       *[no] Maintenance from this { -machine } is paused, because this repository's entry records no ID, so its { -hub } can't be asked for a lease on it.
    }

# A warning above the maintenance section's buttons when this paired machine's maintenance of the repository is paused because listing the repository's snapshots has failed since $since, so the machine can't show its hub that no other machine's snapshots are in it (technical design §7.3, decision 210).
# $dated (text): "yes" when the page says since when maintenance is paused, "no" when the machine noted no time it can read.
# $since (instant): since when maintenance is paused, read in the viewer's zone; given only when $dated is "yes".
ui-maintenance-paused-listing-failing = { $dated ->
        [yes] Maintenance from this { -machine } has been paused since { DATETIME($since, dateStyle: "medium") }, because listing its { -snapshot(form: "other") } fails, so this { -machine } can't show its { -hub } that no other { -machine }'s { -snapshot(form: "other") } are in it.
       *[no] Maintenance from this { -machine } is paused, because listing its { -snapshot(form: "other") } fails, so this { -machine } can't show its { -hub } that no other { -machine }'s { -snapshot(form: "other") } are in it.
    }

# A warning above the maintenance section's buttons when this paired machine's maintenance of the repository is paused because its lease on the repository ran out and its hub hasn't renewed it (technical design §7.3, decision 210).
# $dated (text): "yes" when the page says since when maintenance is paused, "no" when the machine noted no time it can read.
# $since (instant): since when maintenance is paused, read in the viewer's zone; given only when $dated is "yes".
ui-maintenance-paused-lease-expired = { $dated ->
        [yes] Maintenance from this { -machine } has been paused since { DATETIME($since, dateStyle: "medium") }, because its lease on this repository ran out, and its { -hub } hasn't renewed it.
       *[no] Maintenance from this { -machine } is paused, because its lease on this repository ran out, and its { -hub } hasn't renewed it.
    }

# A warning above the maintenance section's buttons when this machine left its hub with ladderback unpair, and holds off all maintenance until every lease that hub could have granted any machine has run out, 7 days and an hour after it left (technical design §7.3, decision 213).
# $ending (text): "yes" when the page says when the hold ends, "no" when the machine noted no time it can read.
# $until (instant): when the hold ends, read in the viewer's zone; given only when $ending is "yes".
# `ladderback old-hub-gone` is the command, typed as it is: keep it a string literal.
ui-maintenance-paused-held-after-leaving = { $ending ->
        [yes] Maintenance from this { -machine } is held until { DATETIME($until, dateStyle: "medium", timeStyle: "short") }, because it left its { -hub }, and a lease that { -hub } granted may still let another { -machine } maintain this repository until then. If that { -hub } is gone for good and no other { -machine } still maintains under its leases, stop this { -machine }'s daemon and run { "ladderback old-hub-gone" }.
       *[no] Maintenance from this { -machine } is held, because it left its { -hub }, and a lease that { -hub } granted may still let another { -machine } maintain this repository for up to 7 days and an hour after it left. If that { -hub } is gone for good and no other { -machine } still maintains under its leases, stop this { -machine }'s daemon and run { "ladderback old-hub-gone" }.
    }

# A warning above the maintenance section's buttons when this machine can't read whether it left a hub whose leases may still run, so it holds off all maintenance until it can (technical design §7.3, decision 213).
# `ladderback old-hub-gone` is the command, typed as it is: keep it a string literal.
ui-maintenance-paused-hold-after-leaving-unreadable = Maintenance from this { -machine } is held, because it can't read whether it left a { -hub } whose leases may still run. Check that its data folder can be read, or, if the { -hub } it left is gone for good and no other { -machine } still maintains under its leases, stop this { -machine }'s daemon and run { "ladderback old-hub-gone" }.

# A warning above the maintenance section's buttons when this paired machine's maintenance of the repository is paused because it saw two hubs recovered from one Recovery Kit; it runs nothing but checks until a token from the hub the person keeps pairs it (technical design §7.2, decision 212).
# $dated (text): "yes" when the page says since when maintenance is paused, "no" when the machine noted no time it can read.
# $since (instant): since when maintenance is paused, read in the viewer's zone; given only when $dated is "yes".
ui-maintenance-paused-hub-forked = { $dated ->
        [yes] Maintenance from this { -machine } has been paused since { DATETIME($since, dateStyle: "medium") }, because two { -hub(form: "other") } were recovered from one Recovery Kit. It runs nothing but checks until you stop the { -hub } you don't keep and pair it with a token from the { -hub } you keep.
       *[no] Maintenance from this { -machine } is paused, because two { -hub(form: "other") } were recovered from one Recovery Kit. It runs nothing but checks until you stop the { -hub } you don't keep and pair it with a token from the { -hub } you keep.
    }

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

# A warning in a repository's maintenance section: its scheduled checks or prunes didn't run three times or more with no run of that kind between them, each skipped or, for a prune, refused before it ran, at least one skipped (decision 184, point 3). ui-skipped-in-a-row-reason, in a paragraph of its own after it in the same alert, says why the last was skipped.
# $kind (text): check or prune.
# $at (time): when the last of them was skipped.
ui-skipped-in-a-row =
    { $kind ->
        [check] Needs attention: this { -repository }'s scheduled check was skipped at least three times in a row, the last time on { DATETIME($at, dateStyle: "medium", timeStyle: "short") }.
       *[prune] Needs attention: this { -repository }'s scheduled prune didn't run at least three times in a row, each time skipped or refused, the last skip on { DATETIME($at, dateStyle: "medium", timeStyle: "short") }.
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

## The Snapshots page: what a repository needs attention for, maintained
## here or not, and what to do about it (§16, decisions 223 and 231; I11).
## Nothing dismisses it: it goes only once the daemon no longer says it.

# A warning in a repository's maintenance section, also said assertively when the page first shows it: the repository's index lists nowhere data a snapshot uses, noticed by a backup, a check, a restore, a download or a refused prune, and no check since found it whole. ui-index-incomplete-check or ui-index-incomplete-maintain follows it in the same alert.
ui-index-incomplete = Needs attention: the { -index } of this { -repository } doesn't list data a { -snapshot } uses, so that { -snapshot } may not restore whole. Nothing dismisses this.

# What to do, after ui-index-incomplete, when this machine maintains the repository; the button ui-index-incomplete-check-button and the link ui-index-incomplete-guide follow it.
ui-index-incomplete-check = Check the { -repository } now: only a check that finds the { -index } whole ends this. If the check still finds data no { -index } lists, keep the { -repository }'s files as they are and keep its backups running, and don't repair it with another program.

# What to do, after ui-index-incomplete, when this machine doesn't maintain the repository: only a check this machine runs once it maintains the repository ends this (decision 231). The link ui-index-incomplete-guide follows it.
ui-index-incomplete-maintain = For now, only a check on this { -machine } ends this: maintain the { -repository } from this { -machine }, then check it. Until then, keep the { -repository }'s files as they are and keep its backups running, and don't repair it with another program.

# A warning in a repository's maintenance section, also said assertively when the page first shows it: packs the repository's index lists are gone from its storage or aren't the size the index says, counted by a check or met by a refused prune, and no check since found them all (#2234). ui-packs-missing-check or ui-packs-missing-maintain follows it in the same alert.
ui-packs-missing = Needs attention: some { -pack(form: "other") } the { -index } of this { -repository } lists are gone from its storage or aren't the size the { -index } says, so { -snapshot(form: "other") } that use them may not restore whole. Nothing dismisses this.

# What to do, after ui-packs-missing, when this machine maintains the repository; the button ui-index-incomplete-check-button and the link ui-index-incomplete-guide follow it.
ui-packs-missing-check = Check that the disk or the service the { -repository } is on still holds its files, then check the { -repository }: only a check that finds every { -pack } ends this. Until then, keep the { -repository }'s files as they are and keep its backups running, and don't repair it with another program.

# What to do, after ui-packs-missing, when this machine doesn't maintain the repository: only a check this machine runs once it maintains the repository ends this (decision 231). The link ui-index-incomplete-guide follows it.
ui-packs-missing-maintain = For now, only a check on this { -machine } ends this: maintain the { -repository } from this { -machine }, then check it. Until then, keep the { -repository }'s files as they are and keep its backups running, and don't repair it with another program.

# A warning in a repository's maintenance section, also said assertively when the page first shows it: a scheduled prune found the separate backup program restic writing to the repository and was refused, and none since found restic quiet (§16, decision 255). ui-restic-writing-next follows it in the same alert. Keep "restic" as it is.
ui-restic-writing = Needs attention: a scheduled prune found { "restic" } writing to this { -repository } and was refused. Nothing dismisses this.

# What ends it, after ui-restic-writing: restic counts as stopped 7 days after its last snapshot, once it holds no lock.
ui-restic-writing-next = A later scheduled prune ends this once { "restic" } has stopped: 7 days after its last snapshot, and once its lock on the { -repository } is gone.

# A warning in a repository's maintenance section, in place of ui-restic-writing: a later scheduled prune found no snapshot restic made in the last 7 days, but couldn't see restic's locks, which a storage such as a REST server never shows. ui-restic-locks-unseen-next follows it in the same alert. Keep "restic" as it is.
ui-restic-locks-unseen = Needs attention: a scheduled prune found { "restic" } writing to this { -repository }, and { -brand-name } can't see { "restic" }'s locks there now, so it can't tell whether { "restic" } has stopped.

# What to do, then what ends it, after ui-restic-locks-unseen: the prunes may go ahead while restic writes, and the warning goes once the repository has no prune schedule on this machine or is no longer maintained from it. Keep "REST" and "rclone" as they are.
ui-restic-locks-unseen-next = Make sure { "restic" } isn't running against the { -repository } while it's pruned. While its locks can't be seen, as on a REST server or through { "rclone" }, this ends only once this { -machine } no longer prunes the { -repository } on a schedule.

# The button in that alert that reviews a check of the repository, as ui-maintenance-check does.
# $alias (string): the repository's alias.
ui-index-incomplete-check-button = Check { $alias } now

# The link in that alert to the guide's section on what to do about damage, on GitHub.
ui-index-incomplete-guide = What to do about damage, in the guide on GitHub

# A warning in a repository's maintenance section, also said assertively when the page first shows it: the repository needs attention for a reason this page, older than the daemon that serves it, can't name. Reloading the page reads the reason.
ui-repository-unknown-condition = Needs attention, for a reason this page, older than the { -brand-name } that serves it, can't name. Reload the page to read it.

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
