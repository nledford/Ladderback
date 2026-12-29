# This machine doesn't maintain the repository: its entry doesn't ask this
# machine to maintain it, so a forget, a prune, a check or an adoption, or the
# preview of one, was refused and nothing in the repository was changed. The
# refusal can come after the repository was read, when maintenance from this
# machine was turned off meanwhile.
# $alias (text): the repository's alias, such as demo.
error-maintenance-not-owner = This { -machine } does not maintain the repository { $alias }, so nothing in it was changed. To maintain it from this { -machine }, turn its maintenance on from the Snapshots page.

# This machine is paired with a hub and holds no live lease on the repository
# from it, so a forget, a prune, a check or an adoption was refused and nothing
# in the repository was changed: it hasn't heard the hub's grant yet, the hub
# granted the repository to another machine or to none, or the lease ran out
# while the hub couldn't be reached.
# $alias (text): the repository's alias, such as demo.
error-maintenance-no-lease = This { -machine } is paired with a { -hub } and holds no lease on the repository { $alias } from it, so nothing in it was changed. Check that the { -hub } can be reached and lets this { -machine } maintain the repository, then try again.

# Maintenance was refused before it started: this machine runs a hub that
# was recovered onto an empty data folder, and the hub's recovery hold, which
# keeps it from maintaining anything for 7 days and an hour after the
# recovery, still runs. Settings shows how long it has left.
# $alias (text): the repository's alias, such as demo.
error-maintenance-recovery-hold = The { -hub } was recovered recently and waits before it maintains anything, so nothing in the { -repository } { $alias } was changed, and nothing was kept to run later. Ask for it again once the wait has run; Settings shows how long it has left.

# Maintenance was refused before it started: this machine runs a hub whose
# recovery hold file is there but can't be read, so the hub holds every grant
# and maintains nothing of its own. Waiting doesn't end it: a person has to
# mend the file and restart the hub. The file name is a literal, never
# translated.
# $alias (text): the repository's alias, such as demo.
error-maintenance-recovery-hold-unreadable = The { -hub } can't read how long its recovery wait has run, so it maintains nothing and nothing in the { -repository } { $alias } was changed, and nothing was kept to run later. A person has to mend the file { "hub-recovery-hold" } in the { -hub }'s data folder and restart the { -hub }, then ask for it again; its log says why the file can't be read.

# Maintenance was refused before it started: this machine runs a hub, and a
# machine paired with it holds the lease on the repository, so only that
# machine maintains it until the lease is released or runs out, up to 7 days
# and an hour after its last renewal. Nothing was stored or changed.
# $alias (text): the repository's alias, such as demo.
# $machine (text): the hostname of the machine that holds the lease, such as laptop.
error-maintenance-held-by-machine = The { -machine } { $machine } maintains the { -repository } { $alias }, so the { -hub } changed nothing in it, and nothing was kept to run later. To have the { -hub } maintain it, stop asking { $machine } to maintain it; the { -hub } can start once { $machine }'s lease is released or has run out.

# Maintenance was refused before it started: this machine runs a hub, and a
# machine removed from it still holds the lease on the repository. The
# removed machine may still be maintaining it, so the hub waits until the
# lease runs out, up to 7 days and an hour after its last renewal. Nothing
# was stored or changed.
# $alias (text): the repository's alias, such as demo.
error-maintenance-held-by-removed-machine = A { -machine } removed from the { -hub } still holds the lease on the { -repository } { $alias } and may still be maintaining it, so the { -hub } changed nothing in it, and nothing was kept to run later. The { -hub } can maintain it once that lease has run out, at most 7 days and an hour after the { -machine } last renewed it.

# This machine left its hub with ladderback unpair, and holds off all
# maintenance until every lease that hub could have granted has run out.
# Nothing was stored or changed.
# $alias (text): the repository's alias, such as demo.
# $until (time): when the hold ends, 7 days and an hour after the machine left.
# `ladderback old-hub-gone` is the command, typed as it is: keep it a string literal.
error-maintenance-held-after-leaving = This { -machine } left its { -hub } and maintains nothing until { $until }, when every lease that { -hub } could have granted has run out, so nothing in the { -repository } { $alias } was changed, and nothing was kept to run later. Ask for it again after that time, or, if that { -hub } is gone for good and no other { -machine } still maintains under its leases, stop this { -machine }'s daemon and run { "ladderback old-hub-gone" }.

# Maintenance was refused before it started: this machine runs a hub, and a
# machine paired with it left its previous hub, whose other machines may
# still maintain the repository under that hub's leases. The held machine
# reported the repository, or hasn't yet told this hub which repositories it
# uses, so the hub's own maintenance waits until the hold ends, or until the
# person at that machine runs ladderback old-hub-gone there and the machine
# connects to this hub again. Nothing was stored or changed.
# $alias (text): the repository's alias, such as demo.
# $until (time): when the hold ends, on the hub's clock.
# $machine (text): the held machine's hostname. The sender leaves it out when the hub knows none, and the program then supplies the text none.
# `ladderback old-hub-gone` is the command, typed as it is: keep it a string literal.
error-maintenance-held-for-machine-that-left = { $machine ->
    [none] A { -machine } that left its previous { -hub } is held until { $until }, and that { -hub }'s other { -machine(form: "other") } may still maintain the { -repository } { $alias } under its leases: the held { -machine } has used it, or hasn't yet told this { -hub } what it uses. So this { -hub } changed nothing in it, and nothing was kept to run later. Ask for it again after that time, or once the person at that { -machine } has run { "ladderback old-hub-gone" } there, to say the { -hub } it left is gone, and it has connected to this { -hub } since.
   *[other] The { -machine } { $machine } left its previous { -hub } and is held until { $until }, and that { -hub }'s other { -machine(form: "other") } may still maintain the { -repository } { $alias } under its leases: { $machine } has used it, or hasn't yet told this { -hub } what it uses. So this { -hub } changed nothing in it, and nothing was kept to run later. Ask for it again after that time, or once the person at { $machine } has run { "ladderback old-hub-gone" } there, to say the { -hub } it left is gone, and { $machine } has connected to this { -hub } since.
  }

# Maintenance was refused before it started: this machine runs a hub that
# has just started, and machines that used the repository haven't connected
# since, so the hub can't tell whether one of them still holds its lease. It
# waits until they have, or 7 days and an hour have passed. Removing a
# machine doesn't end the wait: a removed machine may still hold the lease
# until it runs out. Nothing was stored or changed.
# $alias (text): the repository's alias, such as demo.
# $count (count): how many machines the hub waits for; 0 when they connected just as it was refused.
# $machines (text): the hostnames of the first five of them, separated by commas. Keep them as they are.
error-maintenance-hub-starting = { $count ->
    [0] The { -hub } has just started and was waiting for its { -machine(form: "other") } to connect before it maintains the { -repository } { $alias }, so nothing in it was changed, and nothing was kept to run later. Try again now.
    [one] The { -hub } has just started and waits for the { -machine } { $machines } to connect before it maintains the { -repository } { $alias }, as { $machines } has used it and may still hold its lease. Nothing in it was changed, and nothing was kept to run later. Try again once { $machines } has connected to the { -hub }, or at the latest 7 days and an hour after the { -hub } started. Removing { $machines } doesn't end the wait, since it may still hold the lease until then.
   *[other] The { -hub } has just started and waits for { $count } { -machine(form: "other") }, including { $machines }, to connect before it maintains the { -repository } { $alias }, as they have used it and one may still hold its lease. Nothing in it was changed, and nothing was kept to run later. Try again once they have connected to the { -hub }, or at the latest 7 days and an hour after the { -hub } started. Removing them doesn't end the wait, since one may still hold the lease until then.
  }

# Maintenance was refused before it started: this machine runs a hub in
# recovery mode, which maintains nothing of its own until its recovery ends.
# Nothing was stored or changed.
# $alias (text): the repository's alias, such as demo.
error-maintenance-hub-recovering = The { -hub } is in recovery mode and maintains nothing until the recovery ends, so nothing in the { -repository } { $alias } was changed, and nothing was kept to run later. The { -hub }'s page says how to end it.

# A maintenance run was refused: this machine saw two hubs recovered from one
# Recovery Kit, so it runs nothing but checks until a token pairs it again
# (decision 212). Nothing was stored or changed.
# $alias (text): the repository's alias, such as demo.
error-maintenance-hub-forked = This { -machine } saw two { -hub(form: "other") } recovered from one Recovery Kit, so it runs nothing but checks, and nothing in the { -repository } { $alias } was changed. Stop the { -hub } you don't keep, then pair this { -machine } with a token from the { -hub } you keep.

# This machine can't read, from its database, whether it left a hub with
# ladderback unpair and still holds off maintenance, so it maintains nothing,
# paired or not, until it can. Nothing was stored or changed.
# `ladderback old-hub-gone` is the command, typed as it is: keep it a string literal.
# $alias (text): the repository's alias, such as demo.
error-maintenance-hold-after-leaving-unreadable = This { -machine } can't read whether it left a { -hub } whose leases may still run, so it maintains nothing: nothing in the { -repository } { $alias } was changed, and nothing was kept to run later. Check that its data folder can be read, then ask for it again; or, if the { -hub } it left is gone for good and no other { -machine } still maintains under its leases, stop this { -machine }'s daemon and run { "ladderback old-hub-gone" }.

# A prune was refused before it started: this machine is paired with a hub,
# and the hub holds the prune, as another machine may be backing up to the
# repository: one is, one of its backups doesn't know the repository yet, one
# didn't say what it runs, or this machine hasn't heard from its hub in the
# last 90 seconds. Nothing was stored or changed.
# $alias (text): the repository's alias, such as demo.
error-maintenance-prune-held = Another { -machine } may be backing up to the { -repository } { $alias }, so the { -hub } holds its prune, and nothing was changed. Prune again once that backup has finished. If no backup is running, check that this { -machine } can reach its { -hub }.
# A prune was refused because the separate backup program restic still
# writes to the repository: it holds a lock refreshed in the last 30 minutes,
# or it made a snapshot after this program's first one, in the last 7 days.
# Nothing was changed. Keep "restic" as it is.
# $alias (text): the repository's alias, such as demo.
error-maintenance-restic-active = { "restic" } is still writing to the { -repository } { $alias }, so { -brand-name } didn't prune it, and nothing was changed. Prune again once { "restic" } has stopped: 7 days after its last snapshot, and once its lock on the { -repository } is gone.

# A prune came to its first delete, asked whether this machine may still
# maintain the repository, and wasn't let go on: this machine is paired with a
# hub, and its lease on the repository ran out or was moved while the prune
# ran. Nothing was deleted.
error-maintenance-lease-lapsed = The prune stopped before deleting anything: this { -machine } is paired with a { -hub }, and its lease on the { -repository } lapsed while the prune ran. Nothing was deleted. Check that the { -hub } can be reached and still lets this { -machine } maintain the { -repository }, then prune again.

# A prune came to its first delete and couldn't write, in this machine's
# database, that it is deleting; that mark keeps a pairing from starting
# meanwhile. Nothing was deleted.
# A prune came to its first delete, and its worker couldn't take the file in
# the data folder it holds while it deletes, which keeps a pairing from
# starting meanwhile, even after the daemon is gone. Nothing was deleted.
error-maintenance-deletion-unheld = The prune stopped before deleting anything: it couldn't take its hold in the data folder's "deleting" folder, which keeps this { -machine } from pairing while it deletes. Nothing was deleted. Check that the folder exists and can be written, then prune again.

error-maintenance-deletion-unmarked = The prune stopped before deleting anything: this { -machine } couldn't note in its database that the prune was deleting. Nothing was deleted. Check that the data folder's drive has room and can be written, then prune again.

# A prune came to its first delete while this machine was pairing with a hub,
# which may grant the repository to another machine. Nothing was deleted; the
# prune runs again at its next scheduled run.
error-maintenance-pairing-underway = The prune stopped before deleting anything: this { -machine } was pairing with a { -hub }, which may let another { -machine } maintain the repository. Nothing was deleted. The prune runs again at its next scheduled run, or prune again once the pairing ends.

# A prune this machine, a hub, ran for itself came to its first delete, asked
# whether it may still maintain the repository, and wasn't let go on: the
# hub's own lease on the repository lapsed while the prune ran, or a machine
# paired with it was granted the repository since. Nothing was deleted.
error-maintenance-hub-lease-lapsed = The prune stopped before deleting anything: the { -hub }'s own lease on the { -repository } lapsed while the prune ran, so a { -machine } paired with it may maintain the { -repository } now. Nothing was deleted. Prune again; if a { -machine } maintains the { -repository } now, the { -hub } says which and waits for it.

# A prune came to its first delete and asked whether this machine may still
# maintain the repository, but Ladderback didn't answer within a minute, so the
# prune deleted nothing. Nothing says the lease lapsed.
error-maintenance-deletion-unanswered = The prune stopped before deleting anything: it asked { -brand-name } whether this { -machine } may still maintain the { -repository } and had no answer within a minute. Nothing was deleted. Prune again; if it stops the same way, restart { -brand-name }.

# The plan's retention policy would keep nothing, so the forget was refused
# before anything was removed.
# $plan (text): the plan's ID, such as home.
error-retention-keeps-nothing = The policy of plan { $plan } would keep none of its snapshots, so nothing was removed. Give the policy something to keep, or delete the snapshots you mean to delete.

# The group an adoption named matches no plan of this machine, so nothing
# was written.
error-adoption-no-match = No plan of this { -machine } matches that history, so nothing was written. Point the adoption at the plan whose host, label and sources it carries.

# More than one plan matches the group an adoption named, so nothing was
# written.
# $plans (text): the plans that match, such as home, mirror.
error-adoption-ambiguous = Plans { $plans } all match that history, and which one it belongs to is yours to say. Point the adoption at one plan, or change the others so only one matches.

# A forget or an adoption was started with the selection its preview named,
# and the snapshots it would act on have changed since, so nothing was done.
error-maintenance-selection-changed = The repository changed after you reviewed this, so nothing was done. Review it again to see what it would do now.

# The data folder was copied from another computer (the identifier the
# system gives this one isn't the one recorded with the machine ID), or a new
# machine ID was taken that is used from the next start, so this machine
# runs no forget, prune or adoption. Backups and checks still run.
error-maintenance-data-folder-copied = This computer's data folder came from another computer, so it doesn't forget, prune or adopt snapshots: it could remove the other computer's. Backups and checks still run. If this is a new computer, take a new machine ID from the start page and restart { -brand-name }.

# A new machine ID was asked for, and the data folder wasn't copied from
# another computer, nor did the hub refuse this computer as a second one or
# remove it, or a new ID was taken for it already, so nothing changed.
error-machine-not-copied = No new machine ID was taken: this computer's data folder wasn't copied from another computer and its { -hub } didn't refuse or remove it, or it took a new ID already. Nothing changed.

# A new machine ID was asked for on a hub whose data folder was copied from
# another computer. Only the recovery handover, `ladderback hub-recover`,
# records this computer as the hub's, so nothing changed. The command is
# typed as it is: keep it a string literal.
error-hub-takes-no-new-id = No new machine ID was taken: this computer is a { -hub }, whose data folder was last used on another computer. Stop the { -hub }, run { "ladderback hub-recover" } with the seed from your Recovery Kit, then start the { -hub } again. Nothing changed.

# A hub didn't start: this computer's machine identifier, or the one its data
# folder records, couldn't be read, so it couldn't tell whether it is a copy
# of the hub on another computer, which would grant leases beside the
# original. In a Linux container, mounting the host's own machine
# identifier file read-only gives it one. The path and the mount option are
# typed as they are: keep them string literals. $detail is the operating
# system's own words.
error-hub-machine-identifier-unreadable = The { -hub } didn't start: it couldn't read this computer's machine identifier, so it couldn't tell whether it was copied from another computer. In a container, mount the computer's own { "/etc/machine-id" } into it read-only ({ "/etc/machine-id:/etc/machine-id:ro" }), then start the { -hub } again.
    .with-detail = The { -hub } didn't start: it couldn't read this computer's machine identifier ({ $detail }), so it couldn't tell whether it was copied from another computer. In a container, mount the computer's own { "/etc/machine-id" } into it read-only ({ "/etc/machine-id:/etc/machine-id:ro" }), then start the { -hub } again.

# The repository did not answer a read in time, so there was nothing to show
# or to review.
error-repository-read-timed-out = The repository did not answer in time, so what was asked of it could not be read. Check that it can be reached, then try again.

# The request asks for a maintenance kind this version does not run.
# $kind (text): the kind as it was sent.
error-maintenance-kind-unknown = { -brand-name } does not run maintenance of kind { $kind }. Ask for forget, adopt, prune or check.

# A list's cursor (the history's, a snapshot list's, or an MCP tool's) cannot be decoded, belongs to another list, or was issued under other filters.
# $cursor (text): the cursor as it was sent.
error-invalid-cursor = { -brand-name } could not continue the list from { $cursor }: that cursor is not one this list can continue, or the list's filters changed. Ask for the list again from its start.

# A call of an MCP tool gave an argument the tool does not take, left out one it needs, or gave one a value it does not take, so the tool did not run.
# $field (text): the argument's name, as the tool's input schema or the call names it, such as plan or timeout.
# $problem (text): what is wrong with it, one of { "missing" }, { "unknown-key" } or { "invalid" }.
error-invalid-arguments = { $problem ->
    [missing] The tool needs the argument { $field }, so it did not run. Add it, then call the tool again.
    [unknown-key] The tool takes no argument { $field }, so it did not run. Leave it out, then call the tool again.
   *[invalid] The tool does not take the value given for its argument { $field }, so it did not run. Give a value that its description and input schema allow, then call the tool again.
  }

# A prune, or its preview, was refused before it wrote anything: a snapshot
# uses data that none of the repository's index files lists, and the
# repository held the same index files before and after the prune worked out
# its plan, so no backup that ended meanwhile explains it: the repository is
# damaged. Nothing was marked, rewritten or deleted. The guide's page on a
# check that finds damage says what to do; a guarded repair is planned.
# $detail (text): rustic's words naming the data. It is shown as it came, in English.
error-prune-refused-repository-damaged = The prune was refused. Nothing was marked or deleted in the { -repository }: a { -snapshot } uses data that no { -index } of the { -repository } lists, both before and after the prune worked out what to do, so the { -repository } is damaged and a prune could lose more of it. Check the { -repository }, then follow the guide's page on a check that finds damage. Don't repair, prune or forget it with another program; until it is repaired, keep its files as they are.
    .with-detail = The prune was refused. Nothing was marked or deleted in the { -repository }: a { -snapshot } uses data that no { -index } of the { -repository } lists, both before and after the prune worked out what to do, so the { -repository } is damaged and a prune could lose more of it. Check the { -repository }, then follow the guide's page on a check that finds damage. Don't repair, prune or forget it with another program; until it is repaired, keep its files as they are. The data: { $detail }

# A prune, or its preview, was refused before it wrote anything: a pack file
# the prune keeps or rewrites is gone from the repository's storage, or holds
# another size than the index says, and still was when the packs were listed
# again, so the data in it is lost or damaged and a prune could lose more. A
# missing pack the index only marks for deletion refuses nothing until a prune
# brings it back into the index, and that prune is refused. Nothing was
# marked, rewritten or deleted.
# $what (text): missing when the pack is gone from storage, size when it holds another size than the index says. Any other value reads as missing.
# $pack (text): the pack's short ID, 8 hex digits, as rustic names it.
# $detail (text): rustic's words naming the pack. It is shown as it came, in English.
error-prune-refused-pack-missing = { $what ->
    [size] The prune was refused. Nothing was marked or deleted in the { -repository }: the { -pack } { $pack } isn't the size the { -index } says, so a prune could lose more of the { -repository }. Look at the disk or the service the { -repository } is on, then check the { -repository }. Until then, keep its files as they are.
   *[missing] The prune was refused. Nothing was marked or deleted in the { -repository }: the { -pack } { $pack } is gone from where the { -repository } is stored, so a prune could lose more of the { -repository }. Look at the disk or the service the { -repository } is on, then check the { -repository }. Until then, keep its files as they are.
  }
    .with-detail = { $what ->
        [size] The prune was refused. Nothing was marked or deleted in the { -repository }: the { -pack } { $pack } isn't the size the { -index } says, so a prune could lose more of the { -repository }. Look at the disk or the service the { -repository } is on, then check the { -repository }. Until then, keep its files as they are. The engine's words: { $detail }
       *[missing] The prune was refused. Nothing was marked or deleted in the { -repository }: the { -pack } { $pack } is gone from where the { -repository } is stored, so a prune could lose more of the { -repository }. Look at the disk or the service the { -repository } is on, then check the { -repository }. Until then, keep its files as they are. The engine's words: { $detail }
    }
