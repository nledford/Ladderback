## The hub's dashboard (#569), which is the hub's start page (decision 173):
## a card for each machine, the hub's own first (decision 175), and a
## machine's page, which shows whether it is online now or when it last
## connected, the reports the hub let go of, and its latest operations, as
## its reports told them.

# The dashboard's heading, the hub's start page's.
ui-dashboard-heading = Dashboard

# The dashboard's title, as the browser's tab and history show it: the hub's start page's.
ui-dashboard-title = Dashboard – { -brand-name }

# What the dashboard shows, under the hub's own card while no machine is approved, before ui-dashboard-none.
ui-dashboard-intro = Each { -machine } at a glance: this { -hub } first, then each approved { -machine }, as it reported to this { -hub }. A { -machine } stays connected to the { -hub } while it runs, so its card shows that it is online now, or when it last connected.

# Shown while the dashboard's first read of the machines is on its way.
ui-dashboard-loading = Loading the { -machine(form: "other") }…

# Shown in place of the machines when none is approved.
ui-dashboard-none = No { -machine } is approved yet. Approve one on the Machines tab of Settings.

# The link under that sentence, to the Machines tab of Settings, where pairing a machine starts (decision 193).
ui-dashboard-add-machine = Add a { -machine }

# Shown in place of the machines when the hub didn't answer the page's request for them.
ui-dashboard-unreachable = The { -hub } didn't answer, so its { -machine(form: "other") } can't be shown. The page asks again in a few seconds.

# Shown above the approved machines, and on a machine's page, while the hub doesn't answer the page's request for which machine it is itself; the page keeps asking.
ui-dashboard-own-unanswered = The { -hub } didn't say which { -machine } it is, so this { -hub }'s own { -machine } can't be shown. The page asks again in a few seconds.

# Shown above the approved machines, and on a machine's page, while the hub, which said which machine it is itself, doesn't answer the page's request for that machine's status, which holds whether it is backed up; the page keeps asking, and counts it as needing attention.
ui-dashboard-own-status-unanswered = The { -hub } didn't answer for its own { -machine }'s status, so that { -machine } can't be shown, and it counts as needing attention. The page asks again in a few seconds.

# Shown beside the Back up button of the hub's own card while its request to start a plan's backup is on its way (#1953).
# $plan (text): the plan's ID, as config.toml names it. It is shown as it came.
ui-dashboard-backup-starting = Starting backup of { $plan }…

# Shown in a warning in the hub's own card, above its Back up button, and said assertively, when the hub didn't answer the Back up menu's request to start a backup within its patience: the hub may have queued it all the same, so it isn't said as not started (#1954).
# $plan (text): the plan's ID, as config.toml names it. It is shown as it came.
# $seconds (count): how many seconds the page waited for the hub's answer.
ui-dashboard-backup-unconfirmed = { $seconds ->
    [one] The { -hub } didn't confirm the backup of { $plan } within 1 second. It may still start: if this card doesn't show it running soon, start it again.
   *[other] The { -hub } didn't confirm the backup of { $plan } within { $seconds } seconds. It may still start: if this card doesn't show it running soon, start it again.
  }

# Shown in an error in the hub's own card, above its Back up button, and said assertively, before the refusal's own sentence, when the hub refused the Back up menu's request to start a backup (#1954).
# $plan (text): the plan's ID, as config.toml names it. It is shown as it came.
ui-dashboard-backup-refused = The backup of { $plan } didn't start.

# When the machine last connected to the hub.
# $when (string): the time: on the dashboard its age, as a ui-time-text-* message writes it ("2 days ago"); on a machine's page as ui-instant or ui-dashboard-time-elsewhere writes it.
ui-dashboard-last-connected = Last connected { $when }.

# Shown in place of ui-dashboard-last-connected while the hub holds the machine's connection.
# $when (string): when the machine last connected, which this message doesn't show.
ui-dashboard-online-now = Online now.

# An instant in the viewer's zone, then in the machine's own zone, which differs (#115), written as ui-instant writes one.
# $time (instant): the instant in the viewer's zone.
# $there (instant): the same instant in the machine's zone.
# $zone (string): the machine's IANA time-zone name, such as America/Chicago.
ui-dashboard-time-elsewhere = { DATETIME($time, dateStyle: "short", timeStyle: "medium") } ({ DATETIME($there, dateStyle: "short", timeStyle: "medium") } in { $zone })

# A warning on a machine whose oldest reports the hub let go of past its cap, so some of its operations may be missing.
# $count (number): how many reports it let go of.
ui-dashboard-dropped =
    { $count ->
        [one] The { -hub } let go of this { -machine }'s oldest report to keep within its limit, so an older operation may be missing.
       *[other] The { -hub } let go of { $count } of this { -machine }'s oldest reports to keep within its limit, so older operations may be missing.
    }

# A warning on a machine's page for a claim to maintain a repository the hub refused it, as another machine's lease holds the repository (decision 210), and the way out.
# $repository (string): the hub's name for the repository, or its short ID.
# $holder (string): the hostname of the machine that holds the repository's lease.
# $hostname (string): this machine's hostname.
ui-machine-claim-refused-held = The { -hub } refused this { -machine }'s claim to maintain { $repository }: { $holder } maintains it. Stop maintaining it from { $hostname }, or set its maintenance to { "hub" } there.

# A warning on a machine's page for a claim to maintain a repository the hub refused it, as the lease of a machine removed from the hub since still holds the repository (decision 210): the hub keeps that lease until it runs out, as the removed machine may still be maintaining the repository.
# $repository (string): the hub's name for the repository, or its short ID.
# $hostname (string): this machine's hostname.
# $until (instant): when the lease runs out.
ui-machine-claim-refused-held-removed = The { -hub } refused this { -machine }'s claim to maintain { $repository }: a { -machine } removed from the { -hub } still holds its lease, until { DATETIME($until, dateStyle: "medium", timeStyle: "short") }, as it may still be maintaining it. The claim can be granted once that lease runs out, or stop maintaining it from { $hostname }.

# The same warning when the hub gives no time the lease runs out, as it no longer binds or passed to another machine since this machine last reported (decision 210): so it says what held when the machine last reported.
# $repository (string): the hub's name for the repository, or its short ID.
# $hostname (string): this machine's hostname.
ui-machine-claim-refused-held-removed-undated = When this { -machine } last reported, the { -hub } refused its claim to maintain { $repository }: a { -machine } removed from the { -hub } held its lease, which the { -hub } keeps until it runs out, as that { -machine } may still be maintaining it. The claim can be granted once that lease runs out, or stop maintaining it from { $hostname }.

# A warning on a machine's page for a claim to maintain a repository the hub refused it, as other machines use the repository, so only the hub may maintain it (decision 210), and the way out.
# $repository (string): the hub's name for the repository, or its short ID.
# $hostname (string): this machine's hostname.
ui-machine-claim-refused-shared = The { -hub } refused this { -machine }'s claim to maintain { $repository }: another { -machine } uses it, so only the { -hub } may maintain it. Stop maintaining it from { $hostname }, or set its maintenance to { "hub" } there.

# The caption of a machine's table of operations.
# $hostname (string): the machine's name.
ui-dashboard-operations = Latest operations of { $hostname }

# Shown in place of a machine's operations when it reported none.
ui-dashboard-no-operations = No operation reported yet.

# The headers of a machine's operations' columns: when each started, when it ended, how it came out, and why it failed and the warnings it had.
ui-dashboard-started = Started
ui-dashboard-ended = Ended
ui-dashboard-outcome = Result
ui-dashboard-details = Details

# A start or end the hub has no report of: the machine let its start go when its outbox was full, or it hasn't ended.
ui-dashboard-unknown = Not reported

# The name of the progress bar of the operation a machine runs, as its latest report to the hub told it (decision 83).
# $hostname (string): the machine's name.
ui-dashboard-progress = Progress of the operation running on { $hostname }

# The caption of a machine's table of plans, as it last reported them.
# $hostname (string): the machine's name.
ui-dashboard-plans = Plans of { $hostname }

# Shown in place of a machine's plans before its first report of them.
ui-dashboard-no-plans = This { -machine } hasn't reported its plans yet.

# Shown in place of a machine's plans when its report listed none.
ui-dashboard-plans-none = This { -machine } reported no plans.

# The headers of a machine's plans' columns: the plan, how its last run went and when, and when it runs next.
ui-dashboard-plan = Plan
ui-dashboard-last-run = Last run
ui-dashboard-next-run = Next run

# A plan the machine has never run.
ui-dashboard-never-run = Not run yet

# A plan with no run planned, such as one without a schedule.
ui-dashboard-not-planned = None planned

# A warning on a machine that has more plans than it reports to the hub, so the table leaves some out.
# $count (number): how many plans it left out.
ui-dashboard-plans-left-out =
    { $count ->
        [one] This { -machine } has one more plan than it reports to the { -hub }, so that plan isn't shown.
       *[other] This { -machine } has { $count } more plans than it reports to the { -hub }, so those plans aren't shown.
    }

# Said politely when live updates on the dashboard are on again.
# $count (number): how many machines changed while the updates were paused, which the page now shows.
ui-dashboard-resumed =
    { $count ->
        [0] Live updates are on again. No { -machine } changed while they were paused.
        [one] Live updates are on again. One { -machine } changed while they were paused.
       *[other] Live updates are on again. { $count } { -machine(form: "other") } changed while they were paused.
    }

# Said through the screen reader's announcer on the dashboard or a machine's page when a backup of a machine's plan, which the page showed before, failed (#1729). Said assertively.
# $hostname (string): the machine's name.
# $plan (string): the plan's ID.
ui-dashboard-news-backup-failed = The backup of { $plan } on { $hostname } failed.

# Said politely through the screen reader's announcer on the dashboard or a machine's page when a backup of a machine's plan succeeded (#1729).
# $hostname (string): the machine's name.
# $plan (string): the plan's ID.
ui-dashboard-news-backup-succeeded = The backup of { $plan } on { $hostname } succeeded.

# Said politely through the screen reader's announcer on the dashboard or a machine's page when a backup of a machine's plan succeeded with warnings, which the machine's page lists (#1729).
# $hostname (string): the machine's name.
# $plan (string): the plan's ID.
ui-dashboard-news-backup-warned = The backup of { $plan } on { $hostname } succeeded with warnings.

# Said politely through the screen reader's announcer on the dashboard or a machine's page when a machine that needed no attention starts needing it (#1881), assertively when the reason is a failed run; said assertively, too, when one of its repositories starts needing attention for what it holds, whatever else it needs attention for (§16, decision 231). The sentence after it, one of the ui-dashboard-attention-* messages, says why; it is left out before ui-dashboard-attention-unknown-reason, which says the machine needs attention itself.
# $hostname (string): the machine's name.
ui-dashboard-news-attention = { $hostname } needs attention.

# Said politely through the screen reader's announcer on the dashboard or a machine's page when the hub let go of a machine's connection (#1729).
# $hostname (string): the machine's name.
ui-dashboard-news-offline = { $hostname } went offline.

# Said politely through the screen reader's announcer on the dashboard or a machine's page when the hub holds a machine's connection again (#1729).
# $hostname (string): the machine's name.
ui-dashboard-news-online = { $hostname } came online.

# Said through the screen reader's announcer on the dashboard before the sentences that tell what changed, when several machines changed at once (#1729). The ui-dashboard-news-* sentences follow it.
# $count (number): how many machines changed.
ui-dashboard-news-machines =
    { $count ->
        [one] One { -machine } changed.
       *[other] { $count } { -machine(form: "other") } changed.
    }

# Said through the screen reader's announcer after the first three changes told at once, counting the rest, which the page shows (#1729).
# $count (number): how many more changes there are.
ui-dashboard-news-more =
    { $count ->
        [one] One more change shows on the page.
       *[other] { $count } more changes show on the page.
    }

# The sentence above the machines' cards, under the dashboard's heading: how many of the machines the page shows need attention, which the links after it name (decision 175), in one pattern at every count but one machine, which it calls "this machine" (#1882). The form of the whole is chosen by the plural of $count.
# $count (number): how many machines the page shows, this hub among them.
# $attention (number): how many of them need attention.
ui-dashboard-summary =
    { $count ->
        [one]
            { $attention ->
                [0] This { -machine } needs no attention.
               *[other] This { -machine } needs attention:
            }
       *[other]
            { $attention ->
                [0] None of { $count } { -machine(form: "other") } needs attention.
                [one] { $attention } of { $count } { -machine(form: "other") } needs attention:
               *[other] { $attention } of { $count } { -machine(form: "other") } need attention:
            }
    }

# A link after ui-dashboard-summary to the page of a machine approved more than 15 minutes ago that hasn't reported its plans (decision 198). Also said on its own through the screen reader's announcer, after ui-dashboard-news-attention.
# $hostname (string): the machine's name.
ui-dashboard-attention-not-reported = { $hostname } hasn't reported its plans since it was approved.

# A link after ui-dashboard-summary to the page of a machine that reported no plans, so nothing on it is backed up (decision 198). Also said on its own through the screen reader's announcer, after ui-dashboard-news-attention.
# $hostname (string): the machine's name.
ui-dashboard-attention-no-plans = { $hostname } has no plans.

# A link after ui-dashboard-summary to the page of a machine whose plan, one that runs on a schedule, has never backed up, past the grace a new plan is given (decision 198). Also said on its own through the screen reader's announcer, after ui-dashboard-news-attention.
# $hostname (string): the machine's name.
# $plan (string): the plan's ID.
ui-dashboard-attention-no-backup-yet = { $plan } on { $hostname } has no backup yet.

# A link after ui-dashboard-summary to the page of a machine whose plan has never backed up, when none of the machine's plans runs on a schedule (decision 198). Also said on its own through the screen reader's announcer, after ui-dashboard-news-attention.
# $hostname (string): the machine's name.
# $plan (string): the plan's ID.
ui-dashboard-attention-no-backup-yet-unscheduled = { $plan } on { $hostname } has no backup yet, and no plan there runs on a schedule.

# A link after ui-dashboard-summary to the page of a machine whose plan is overdue: it missed a run and no backup made up for it within an hour (decision 243). Also said on its own through the screen reader's announcer, after ui-dashboard-news-attention.
# $hostname (string): the machine's name.
# $plan (string): the plan's ID.
# $when (string): when its last good backup was, as its age, which a ui-time-text-* message writes ("3 days ago").
ui-dashboard-attention-overdue = { $plan } on { $hostname } is overdue: its last good backup was { $when }.

# A link after ui-dashboard-summary to the page of a machine whose plan last backed up more than 7 days ago, when none of the machine's plans runs on a schedule (decision 198). Also said on its own through the screen reader's announcer, after ui-dashboard-news-attention.
# $hostname (string): the machine's name.
# $plan (string): the plan's ID.
# $when (string): when its last good backup was, as its age, which a ui-time-text-* message writes ("8 days ago").
ui-dashboard-attention-overdue-unscheduled = { $plan } on { $hostname } is overdue: its last good backup was { $when }, and no plan there runs on a schedule.

# A link after ui-dashboard-summary to the page of a machine that needs attention for a reason this page can't name: the hub serves the page, so the page is older than the hub, as a page kept open across the hub's update is. Reloading the page reads the reason. Also said on its own through the screen reader's announcer when the machine starts needing attention, without ui-dashboard-news-attention before it, so it must say by itself that the machine needs attention.
# $hostname (string): the machine's name.
ui-dashboard-attention-unknown-reason = { $hostname } needs attention for a reason this page, older than the { -hub }, can't name. Reload the page to read it.

# A link after ui-dashboard-summary to the page of a machine the hub gave no verdict on, as a hub before decision 198 doesn't, so it never reads as backed up. Also said on its own through the screen reader's announcer, after ui-dashboard-news-attention.
# $hostname (string): the machine's name.
ui-dashboard-attention-no-verdict = The { -hub } didn't say whether { $hostname } is backed up.

# A link after ui-dashboard-summary to the page of a machine whose plan's last run failed. Also said on its own through the screen reader's announcer, after ui-dashboard-news-attention.
# $hostname (string): the machine's name.
# $plan (string): the plan's ID.
ui-dashboard-attention-failed = The last run of { $plan } on { $hostname } failed.

# A link after ui-dashboard-summary to the page of a machine one of whose repositories' index lists nowhere data a snapshot uses, as ui-machine-card-index-incomplete says it, beside any other reason the machine needs attention (§16, decision 231). Also said on its own, assertively, through the screen reader's announcer, after ui-dashboard-news-attention.
# $hostname (string): the machine's name.
# $repository (string): the repository's alias on the machine.
# $clears (string): "here" when the machine's settings say it maintains the repository (maintenance "local"), so a check it runs ends this; "owner" otherwise (maintenance "hub" or "none"): no other machine's check ends this yet, only one this machine runs once its maintenance of the repository is "local".
ui-dashboard-attention-index-incomplete = { $clears ->
    [here] The { -index } of { $repository } on { $hostname } doesn't list data a { -snapshot } uses; that { -snapshot } may not restore whole until a check there finds the { -index } whole.
   *[owner] The { -index } of { $repository } on { $hostname } doesn't list data a { -snapshot } uses, so that { -snapshot } may not restore whole. For now, only a check on { $hostname } ends this: set the maintenance of { $repository } to { "local" } there, then run a check that finds the { -index } whole.
}

# A link after ui-dashboard-summary to the page of a machine some of whose repositories' pack files are gone from storage or aren't the size the index says, as ui-machine-card-packs-missing says it, beside any other reason the machine needs attention (§16, decision 231). Also said on its own, assertively, through the screen reader's announcer, after ui-dashboard-news-attention.
# $hostname (string): the machine's name.
# $repository (string): the repository's alias on the machine.
# $clears (string): "here" when the machine's settings say it maintains the repository (maintenance "local"), so a check it runs ends this; "owner" otherwise (maintenance "hub" or "none"): no other machine's check ends this yet, only one this machine runs once its maintenance of the repository is "local".
ui-dashboard-attention-packs-missing = { $clears ->
    [here] Some { -pack(form: "other") } of { $repository } on { $hostname } are gone from its storage or aren't the size its { -index } says; { -snapshot(form: "other") } that use them may not restore whole until a check there finds them all.
   *[owner] Some { -pack(form: "other") } of { $repository } on { $hostname } are gone from its storage or aren't the size its { -index } says, so { -snapshot(form: "other") } that use them may not restore whole. For now, only a check on { $hostname } ends this: set the maintenance of { $repository } to { "local" } there, then run a check that finds them all.
}

# A link after ui-dashboard-summary to the page of a machine that maintains a repository a scheduled prune found the separate backup program restic writing to, as ui-machine-card-restic-writing says it, beside any other reason the machine needs attention (§16, decision 255). Also said on its own, assertively, through the screen reader's announcer, after ui-dashboard-news-attention. Keep "restic" as it is.
# $hostname (string): the machine's name.
# $repository (string): the repository's alias on the machine.
# $locks (string): "unseen" when a later scheduled prune found no snapshot restic made in the last 7 days but couldn't see its locks, said of the hub's own machine alone; "seen" otherwise, and always of another machine, whose locks may be unseen too, so keep it true of both.
ui-dashboard-attention-restic-writing = { $locks ->
    [unseen] A scheduled prune of { $repository } on { $hostname } found { "restic" } writing to it, and { -brand-name } can't see { "restic" }'s locks there now, so it can't tell whether { "restic" } has stopped.
   *[seen] A scheduled prune of { $repository } on { $hostname } found { "restic" } writing to it and was refused. One that finds { "restic" } has stopped ends this.
}

# A link after ui-dashboard-summary to the page of a machine one of whose repositories needs attention for a reason this page, older than the hub, can't name (§16, decision 231). Also said on its own, assertively, through the screen reader's announcer, after ui-dashboard-news-attention.
# $hostname (string): the machine's name.
# $repository (string): the repository's alias on the machine.
ui-dashboard-attention-unknown-condition = { $repository } on { $hostname } needs attention for a reason this page, older than the { -hub }, can't name. Reload the page to read it.

# A link after ui-dashboard-summary to the page of a machine whose repositories have conditions the hub counts but can't name, being past the four a report names or of a kind only a later release knows, while the links beside this one name none of its conditions; as ui-machine-card-conditions-left-out says it, beside any other reason the machine needs attention (§16, decision 231; #2236). Also said on its own, assertively, through the screen reader's announcer each time the machine comes to have such conditions and none the hub can name. It opens the hub's page for the machine, not the Snapshots page, which is in Ladderback on that machine. "Snapshots" is the page's name.
# $hostname (string): the machine's name.
# $count (number): how many reasons the hub can't name.
ui-dashboard-attention-conditions-left-out = { $count ->
    [one] The repositories on { $hostname } need attention for { $count } reason that isn't named here. To see it, open the Snapshots page in { -brand-name } on { $hostname }.
   *[other] The repositories on { $hostname } need attention for { $count } reasons that aren't named here. To see them, open the Snapshots page in { -brand-name } on { $hostname }.
}

# A link after ui-dashboard-summary to the page of a machine whose repositories' conditions the links beside this one name on another machine, which has the same repositories; the machine's own card says each (§16, decision 231, point 2; #2236).
# $hostname (string): the machine's name.
# $count (number): how many reasons its repositories need attention for.
ui-dashboard-attention-conditions-on-card = { $count ->
    [one] The repositories on { $hostname } need attention for { $count } reason, which its card says.
   *[other] The repositories on { $hostname } need attention for { $count } reasons, which its card says.
}

# A link after ui-dashboard-summary to the page of a machine of a release before decision 198 whose planned run is more than 5 minutes past while it is offline or nothing of it runs. Also said on its own through the screen reader's announcer, after ui-dashboard-news-attention.
# $hostname (string): the machine's name.
# $plan (string): the plan's ID.
# $due (string): when the run was planned for, as its age, which a ui-time-text-* message writes ("3 hours ago").
ui-dashboard-attention-due = { $plan } on { $hostname } was due { $due } and hasn't run.

# A link after ui-dashboard-summary to the page of a machine whose repository's scheduled runs of one kind didn't run three times or more in a row, each skipped or, for a prune, refused before it ran, at least one skipped, as ui-machine-card-skipped says it. Also said on its own through the screen reader's announcer, after ui-dashboard-news-attention.
# $hostname (string): the machine's name.
# $repository (string): the repository's alias on the machine.
# $kind (string): the kind of run: check or prune.
# $reason (string): why the last of them was skipped: held-by-backups, run-going, on-battery or restart, as for ui-machine-card-skipped; unsaid when the machine's report doesn't say.
ui-dashboard-attention-skipped = { $kind ->
        [check] { $reason ->
            [run-going] Scheduled checks of { $repository } on { $hostname } were skipped at least three times in a row, the last time while another of its maintenance runs went on.
            [on-battery] Scheduled checks of { $repository } on { $hostname } were skipped at least three times in a row, the last time while the { -machine } ran on battery.
            [restart] Scheduled checks of { $repository } on { $hostname } were skipped at least three times in a row, the last time when { -brand-name } stopped or restarted while it waited.
            [unsaid] Scheduled checks of { $repository } on { $hostname } were skipped at least three times in a row.
           *[held-by-backups] Scheduled checks of { $repository } on { $hostname } were skipped at least three times in a row, the last time while backups to it ran.
        }
       *[prune] { $reason ->
            [run-going] Scheduled prunes of { $repository } on { $hostname } didn't run at least three times in a row, each time skipped or refused, the last skip while another of its maintenance runs went on.
            [on-battery] Scheduled prunes of { $repository } on { $hostname } didn't run at least three times in a row, each time skipped or refused, the last skip while the { -machine } ran on battery.
            [restart] Scheduled prunes of { $repository } on { $hostname } didn't run at least three times in a row, each time skipped or refused, the last skip when { -brand-name } stopped or restarted while it waited.
            [unsaid] Scheduled prunes of { $repository } on { $hostname } didn't run at least three times in a row, each time skipped or refused.
           *[held-by-backups] Scheduled prunes of { $repository } on { $hostname } didn't run at least three times in a row, each time skipped or refused, the last skip while backups to it ran.
        }
    }

## A machine's card on the hub's dashboard (decisions 175 and 189): its name,
## why it needs attention, its connection, its status, its facts and its menu.

# Under the name on the hub's own card, and under the heading of its page.
ui-machine-card-this-hub = This { -hub }

# Why a card needs attention: its machine was approved more than 15 minutes ago and hasn't reported its plans (decision 198).
ui-machine-card-not-reported = It hasn't reported its plans since it was approved.

# Why a card needs attention: its machine reported no plans, so nothing on it is backed up (decision 198).
ui-machine-card-no-plans = It has no plans.

# Why a card needs attention: a plan that runs on a schedule has never backed up, past the grace a new plan is given (decision 198).
# $plan (string): the plan's ID.
ui-machine-card-no-backup-yet = { $plan } has no backup yet.

# Why a card needs attention: a plan has never backed up, and none of the machine's plans runs on a schedule (decision 198).
# $plan (string): the plan's ID.
ui-machine-card-no-backup-yet-unscheduled = { $plan } has no backup yet, and no plan of this { -machine } runs on a schedule.

# Why a card needs attention: a plan is overdue: it missed a run and no backup made up for it within an hour (decision 243).
# $plan (string): the plan's ID.
# $when (string): when its last good backup was, as its age, which a ui-time-text-* message writes ("3 days ago").
ui-machine-card-overdue = { $plan } is overdue: its last good backup was { $when }.

# Why a card needs attention: a plan last backed up more than 7 days ago, and none of the machine's plans runs on a schedule (decision 198).
# $plan (string): the plan's ID.
# $when (string): when its last good backup was, as its age, which a ui-time-text-* message writes ("8 days ago").
ui-machine-card-overdue-unscheduled = { $plan } is overdue: its last good backup was { $when }, and no plan of this { -machine } runs on a schedule.

# Why a card needs attention when this page can't name why: the hub serves the page, so the page is older than the hub, as a page kept open across the hub's update is. Reloading the page reads the reason.
ui-machine-card-unknown-reason = It needs attention for a reason this page, older than the { -hub }, can't name. Reload the page to read it.

# Why a card needs attention when the hub gave no verdict on its machine, as a hub before decision 198 doesn't, so it never reads as backed up.
ui-machine-card-no-verdict = The { -hub } didn't say whether this { -machine } is backed up.

# Why a card needs attention: a plan's last run failed.
# $plan (string): the plan's ID.
ui-machine-card-failed = The last run of { $plan } failed.

# Why a card needs attention, beside any other reason (§16, decision 231): a repository's index lists nowhere data a snapshot uses, noticed by a backup, a check, a restore, a download or a refused prune, and no check since found it whole (decision 223). Only such a check ends it.
# $repository (string): the repository's alias on the machine.
# $clears (string): "here" when this machine's settings say it maintains the repository (maintenance "local"), so a check it runs ends this; "owner" otherwise (maintenance "hub" or "none"): no other machine's check ends this yet, only one this machine runs once its maintenance of the repository is "local".
ui-machine-card-index-incomplete = { $clears ->
    [here] The { -index } of { $repository } doesn't list data a { -snapshot } uses; that { -snapshot } may not restore whole until a check here finds the { -index } whole.
   *[owner] The { -index } of { $repository } doesn't list data a { -snapshot } uses, so that { -snapshot } may not restore whole. For now, only a check on this { -machine } ends this: set the maintenance of { $repository } to { "local" } here, then run a check that finds the { -index } whole.
}

# Why a card needs attention, beside any other reason (§16, decision 231): pack files the repository's index lists are gone from its storage or aren't the size the index says, counted by a check or met by a refused prune, and no check since found them all (#2234). Only such a check ends it.
# $repository (string): the repository's alias on the machine.
# $clears (string): "here" when this machine's settings say it maintains the repository (maintenance "local"), so a check it runs ends this; "owner" otherwise (maintenance "hub" or "none"): no other machine's check ends this yet, only one this machine runs once its maintenance of the repository is "local".
ui-machine-card-packs-missing = { $clears ->
    [here] Some { -pack(form: "other") } of { $repository } are gone from its storage or aren't the size its { -index } says, so { -snapshot(form: "other") } that use them may not restore whole until a check here finds them all.
   *[owner] Some { -pack(form: "other") } of { $repository } are gone from its storage or aren't the size its { -index } says, so { -snapshot(form: "other") } that use them may not restore whole. For now, only a check on this { -machine } ends this: set the maintenance of { $repository } to { "local" } here, then run a check that finds them all.
}

# Why a card needs attention, beside any other reason (§16, decision 255): a scheduled prune found the separate backup program restic writing to a repository this machine maintains, and was refused; one that finds restic quiet ends it. No check and no person does. Keep "restic" as it is.
# $repository (string): the repository's alias on the machine.
# $locks (string): "unseen" when a later scheduled prune found no snapshot restic made in the last 7 days but couldn't see its locks, said on the hub's own card alone; "seen" otherwise, and always on another machine's card, where its locks may be unseen too, so keep it true of both.
ui-machine-card-restic-writing = { $locks ->
    [unseen] A scheduled prune of { $repository } found { "restic" } writing to it, and { -brand-name } can't see { "restic" }'s locks there now, so it can't tell whether { "restic" } has stopped.
   *[seen] A scheduled prune of { $repository } found { "restic" } writing to it and was refused. One that finds { "restic" } has stopped ends this.
}

# Why a card needs attention, beside any other reason: one of its repositories needs it for a reason this page, older than the hub, can't name (§16, decision 231).
# $repository (string): the repository's alias on the machine.
ui-machine-card-unknown-condition = { $repository } needs attention for a reason this page, older than the { -hub }, can't name. Reload the page to read it.

# The last of the reasons a card needs attention, after the conditions of its machine's repositories that the hub names, four at most: how many more it counts (§16, decision 231; #2236). "Snapshots" is the page's name.
# $count (number): how many more reasons there are.
ui-machine-card-conditions-more = { $count ->
    [one] { $count } more reason in its repositories isn't named here. To see it, open the Snapshots page in { -brand-name } on this { -machine }.
   *[other] { $count } more reasons in its repositories aren't named here. To see them, open the Snapshots page in { -brand-name } on this { -machine }.
}

# Why a card needs attention, beside any other reason: the hub counts conditions of its machine's repositories and can name none of them, as when each is of a kind only a later release knows (§16, decision 231; #2236). "Snapshots" is the page's name.
# $count (number): how many reasons its repositories need attention for.
ui-machine-card-conditions-left-out = { $count ->
    [one] Its repositories need attention for { $count } reason that isn't named here. To see it, open the Snapshots page in { -brand-name } on this { -machine }.
   *[other] Its repositories need attention for { $count } reasons that aren't named here. To see them, open the Snapshots page in { -brand-name } on this { -machine }.
}

# Why a card needs attention: its machine runs a release before decision 198, and a planned run is more than 5 minutes past while it is offline or nothing of it runs.
# $plan (string): the plan's ID.
# $due (string): when the run was planned for, as its age, which a ui-time-text-* message writes ("3 hours ago").
ui-machine-card-due = { $plan } was due { $due } and hasn't run.

# Why a card needs attention: a repository's scheduled runs of one kind didn't run three times or more in a row, each skipped or, for a prune, refused before it ran, at least one skipped, with no run of that kind between them (decision 184, points 3 and 6). Three is the count that makes a repository need attention.
# $repository (string): the repository's alias on the machine.
# $kind (string): the kind of run: check or prune.
# $reason (string): why the last of them was skipped: held-by-backups (backups to the repository held it), run-going (another maintenance run of the repository went on), on-battery (its schedule asks for AC power, and the machine ran on battery), restart (the daemon stopped or restarted while it waited) or unsaid (the machine's report doesn't say).
ui-machine-card-skipped = { $kind ->
        [check] { $reason ->
            [run-going] Scheduled checks of { $repository } were skipped at least three times in a row, the last time while another of its maintenance runs went on.
            [on-battery] Scheduled checks of { $repository } were skipped at least three times in a row, the last time while the { -machine } ran on battery.
            [restart] Scheduled checks of { $repository } were skipped at least three times in a row, the last time when { -brand-name } stopped or restarted while it waited.
            [unsaid] Scheduled checks of { $repository } were skipped at least three times in a row.
           *[held-by-backups] Scheduled checks of { $repository } were skipped at least three times in a row, the last time while backups to it ran.
        }
       *[prune] { $reason ->
            [run-going] Scheduled prunes of { $repository } didn't run at least three times in a row, each time skipped or refused, the last skip while another of its maintenance runs went on.
            [on-battery] Scheduled prunes of { $repository } didn't run at least three times in a row, each time skipped or refused, the last skip while the { -machine } ran on battery.
            [restart] Scheduled prunes of { $repository } didn't run at least three times in a row, each time skipped or refused, the last skip when { -brand-name } stopped or restarted while it waited.
            [unsaid] Scheduled prunes of { $repository } didn't run at least three times in a row, each time skipped or refused.
           *[held-by-backups] Scheduled prunes of { $repository } didn't run at least three times in a row, each time skipped or refused, the last skip while backups to it ran.
        }
    }

# The terms of a card's facts: when its last good backup ended, when its last run ended where that run didn't succeed, when it runs next, and how many plans it has.
ui-machine-card-last-backup = Last good backup
ui-machine-card-last-run = Last run
ui-machine-card-next-run = Next run
ui-machine-card-plans = Plans

# A card's last good backup when none of its plans has backed up yet.
ui-machine-card-no-backup = None yet

# A card's last good backup when more than one of its plans counts (decision 198, point 7): the plan whose last good backup is the oldest, and when that was.
# $plan (string): the plan's ID.
# $when (string): when its last good backup was, as its age, which a ui-time-text-* message writes ("3 days ago").
ui-machine-card-last-backup-of = { $when } for { $plan }

# A card's last good backup when more than one of its plans counts and this plan has never backed up (decision 198, point 7).
# $plan (string): the plan's ID.
ui-machine-card-no-backup-of = None yet for { $plan }

# A card's next run when the earliest of its plans' fell due and hasn't run.
# $when (string): when it was due, as its age, which a ui-time-text-* message writes ("3 hours ago").
ui-machine-card-was-due = Was due { $when }

# How many plans a card's machine has, those it left out of its report among them, when every plan it reported runs on a schedule.
# $count (number): how many.
ui-machine-card-plan-count = { $count }

# How many plans a card's machine has, those it left out of its report among them, when none it reported runs on a schedule.
# $count (number): how many.
ui-machine-card-plan-count-none-scheduled = { $count }, none scheduled

# How many plans a card's machine has, those it left out of its report among them, and how many of those it reported run on a schedule, when some don't.
# $count (number): how many plans.
# $scheduled (number): how many of them run on a schedule, at least one and fewer than $count.
ui-machine-card-plan-count-some-scheduled = { $count }, { $scheduled } scheduled

# A card's plans before its machine reported them.
ui-machine-card-plans-unreported = Not reported yet

# The term of a card's fact of how many of its machine's claims to maintain a repository the hub refused (decision 210); shown only when it refused one.
ui-machine-card-maintenance = Maintenance

# How many of a card's machine's claims to maintain a repository the hub refused (decision 210).
# $count (number): how many, at least one.
ui-machine-card-claims-refused =
    { $count ->
        [one] 1 claim refused
       *[other] { $count } claims refused
    }

# The term of a card's version of Ladderback: the version its machine runs, as its latest Hello gave it (#1707).
ui-machine-card-version = Version

# A card's version when it is the hub's own release, or doesn't read as a release number.
# $version (string): the version as the machine wrote it, such as 0.6.0, or 0.6.0+3f937cf between releases.
ui-machine-card-version-shown = { $version }

# A card's version when it is older than the hub's own. The words after the version are a quiet note.
# $version (string): the version as the machine wrote it, such as 0.6.0.
ui-machine-card-version-older = { $version } Older than the { -hub }.

# A card's version when it is newer than the hub's own, so the hub is the one to upgrade. The words after the version are a quiet note.
# $version (string): the version as the machine wrote it, such as 0.8.0.
ui-machine-card-version-newer = { $version } Newer than the { -hub }.

# A card's version before its machine gave one.
ui-machine-card-version-unreported = Not reported yet

# The button of the menu on the hub's own card that starts a backup of one of its plans.
# $hostname (string): the hub's own machine's name.
ui-machine-card-back-up = Back up { $hostname }

# What a card's progress bar shows and is named by while its machine backs up a plan, in place of ui-step-backing-up, so the card says "Running" once, in its badge (#1791).
# $plan (string): the plan's ID.
ui-machine-card-backing-up = Backing up { $plan }


# The term of a card's fact that the hub refuses its machine's connections because their builds don't read each other's messages (#2031); shown only then.
ui-machine-card-connection = Connection

# The value of that fact.
ui-machine-card-connection-refused = Refused

# What the hub's pages say of a machine whose connections the hub refuses because their builds don't read each other's messages (#2031), when the machine runs the older release.
# $hostname (text): the machine's hostname.
# $machine (text): the machine's version of Ladderback, as written.
# $hub (text): the hub's version, as written.
ui-machine-refused-machine-older = The { -hub } refuses { $hostname }'s connections: it runs { -brand-name } { $machine }, older than the { -hub }'s { $hub }. Upgrade { $hostname } to { $hub }.

# The same, when the hub runs the older release.
# $hostname (text): the machine's hostname.
# $machine (text): the machine's version.
# $hub (text): the hub's version.
ui-machine-refused-hub-older = The { -hub } refuses { $hostname }'s connections: it runs { -brand-name } { $machine }, newer than the { -hub }'s { $hub }. Upgrade the { -hub } to { $machine }.

# The same, when both run one release in different builds, or a version that doesn't read as one.
# $hostname (text): the machine's hostname.
# $machine (text): the machine's version.
# $hub (text): the hub's version.
ui-machine-refused-another-build = The { -hub } refuses { $hostname }'s connections: it runs { -brand-name } { $machine } and the { -hub } runs { $hub }, builds that don't read each other's messages. Run one build on both.

# The same, when the machine named no version: it is older than the check that names one.
# $hostname (text): the machine's hostname.
# $hub (text): the hub's version.
ui-machine-refused-before-the-check = The { -hub } refuses { $hostname }'s connections: it runs a release of { -brand-name } older than the { -hub }'s { $hub }. Upgrade { $hostname } to { $hub }.
