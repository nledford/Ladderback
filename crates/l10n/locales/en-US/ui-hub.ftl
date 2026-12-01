## The hub's dashboard (#569), which is the hub's start page (decision 173):
## a card for each machine, the hub's own first (decision 175), and a
## machine's page, which shows whether it is online now or when it last
## connected, the reports the hub let go of, and its latest operations, as
## its reports told them.

# The dashboard's heading, the hub's start page's.
ui-dashboard-heading = Dashboard

# The dashboard's title, as the browser's tab and history show it: the hub's start page's.
ui-dashboard-title = Dashboard – { -brand-name }

# What the dashboard shows, under its heading.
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

# Shown in an alert above the cards, where a refusal shows, when the hub didn't answer the Back up menu's request to start a backup.
ui-dashboard-backup-unanswered = The backup didn't start because the { -hub } couldn't be reached.

# When the machine last connected to the hub.
# $when (string): the time, as ui-instant or ui-dashboard-time-elsewhere writes it.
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

# The caption of a machine's table of operations.
# $hostname (string): the machine's name.
ui-dashboard-operations = Latest operations of { $hostname }

# Shown in place of a machine's operations when it reported none.
ui-dashboard-no-operations = No operation reported yet.

# The headers of a machine's operations' columns: when each started, when it ended, how it came out, and the error code it failed with.
ui-dashboard-started = Started
ui-dashboard-ended = Ended
ui-dashboard-outcome = Result
ui-dashboard-code = Error code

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

# The sentence above the machines' cards, under the dashboard's heading: how many machines the page shows, and how many of them need attention, which the links after it name (decision 175).
# $count (number): how many machines the page shows, this hub among them.
# $attention (number): how many of them need attention.
ui-dashboard-summary =
    { $attention ->
        [0]
            { $count ->
                [one] One { -machine }, which needs no attention.
               *[other] { $count } { -machine(form: "other") }, none of which needs attention.
            }
        [one]
            { $count ->
                [one] One { -machine }, which needs attention:
               *[other] { $count } { -machine(form: "other") }. One needs attention:
            }
       *[other] { $count } { -machine(form: "other") }. { $attention } need attention:
    }

# A link after ui-dashboard-summary to the page of a machine that is offline though a planned run of it fell due.
# $hostname (string): the machine's name.
# $when (string): when it last connected, as ui-instant or ui-dashboard-time-elsewhere writes it.
# $due (string): when the run was planned for, written the same way.
ui-dashboard-attention-offline = { $hostname } last connected { $when } and is offline, past a run planned for { $due }.

# A link after ui-dashboard-summary to the page of a machine whose plan's last run failed.
# $hostname (string): the machine's name.
# $plan (string): the plan's ID.
ui-dashboard-attention-failed = The last run of { $plan } on { $hostname } failed.

# A link after ui-dashboard-summary to the page of a machine whose planned run fell due while nothing ran.
# $hostname (string): the machine's name.
# $plan (string): the plan's ID.
# $due (string): when the run was planned for, as ui-instant or ui-dashboard-time-elsewhere writes it.
ui-dashboard-attention-due = { $plan } on { $hostname } was due { $due } and hasn't run.

# A link after ui-dashboard-summary to the page of a machine whose repository's scheduled runs of one kind were skipped three times or more in a row, as ui-machine-card-skipped says it.
# $hostname (string): the machine's name.
# $repository (string): the repository's alias on the machine.
# $kind (string): the kind of run: check or prune.
# $reason (string): why the last of them was skipped: held-by-backups, run-going, on-battery or restart, as for ui-machine-card-skipped.
ui-dashboard-attention-skipped = { $kind ->
        [check] { $reason ->
            [run-going] Scheduled checks of { $repository } on { $hostname } were skipped at least three times in a row, the last time while another of its maintenance runs went on.
            [on-battery] Scheduled checks of { $repository } on { $hostname } were skipped at least three times in a row, the last time while the { -machine } ran on battery.
            [restart] Scheduled checks of { $repository } on { $hostname } were skipped at least three times in a row, the last time when { -brand-name } stopped or restarted while it waited.
           *[held-by-backups] Scheduled checks of { $repository } on { $hostname } were skipped at least three times in a row, the last time while backups to it ran.
        }
       *[prune] { $reason ->
            [run-going] Scheduled prunes of { $repository } on { $hostname } were skipped at least three times in a row, the last time while another of its maintenance runs went on.
            [on-battery] Scheduled prunes of { $repository } on { $hostname } were skipped at least three times in a row, the last time while the { -machine } ran on battery.
            [restart] Scheduled prunes of { $repository } on { $hostname } were skipped at least three times in a row, the last time when { -brand-name } stopped or restarted while it waited.
           *[held-by-backups] Scheduled prunes of { $repository } on { $hostname } were skipped at least three times in a row, the last time while backups to it ran.
        }
    }

## A machine's card on the hub's dashboard (decisions 175 and 189): its name,
## why it needs attention, its connection, its status, its facts and its menu.

# Under the name on the hub's own card, and under the heading of its page.
ui-machine-card-this-hub = This { -hub }

# Why a card needs attention: its machine is offline though a planned run of it fell due.
# $when (string): when it last connected, as ui-instant or ui-dashboard-time-elsewhere writes it.
# $due (string): when the run was planned for, written the same way.
ui-machine-card-offline = It last connected { $when } and is offline, past a run planned for { $due }.

# Why a card needs attention: a plan's last run failed.
# $plan (string): the plan's ID.
ui-machine-card-failed = The last run of { $plan } failed.

# Why a card needs attention: a planned run fell due while nothing ran.
# $plan (string): the plan's ID.
# $due (string): when the run was planned for, as ui-instant or ui-dashboard-time-elsewhere writes it.
ui-machine-card-due = { $plan } was due { $due } and hasn't run.

# Why a card needs attention: a repository's scheduled runs of one kind were skipped three times or more in a row, with no run of that kind between them (decision 184, point 6). Three is the count that makes a repository need attention.
# $repository (string): the repository's alias on the machine.
# $kind (string): the kind of run: check or prune.
# $reason (string): why the last of them was skipped: held-by-backups (backups to the repository held it), run-going (another maintenance run of the repository went on), on-battery (its schedule asks for AC power, and the machine ran on battery) or restart (the daemon stopped or restarted while it waited).
ui-machine-card-skipped = { $kind ->
        [check] { $reason ->
            [run-going] Scheduled checks of { $repository } were skipped at least three times in a row, the last time while another of its maintenance runs went on.
            [on-battery] Scheduled checks of { $repository } were skipped at least three times in a row, the last time while the { -machine } ran on battery.
            [restart] Scheduled checks of { $repository } were skipped at least three times in a row, the last time when { -brand-name } stopped or restarted while it waited.
           *[held-by-backups] Scheduled checks of { $repository } were skipped at least three times in a row, the last time while backups to it ran.
        }
       *[prune] { $reason ->
            [run-going] Scheduled prunes of { $repository } were skipped at least three times in a row, the last time while another of its maintenance runs went on.
            [on-battery] Scheduled prunes of { $repository } were skipped at least three times in a row, the last time while the { -machine } ran on battery.
            [restart] Scheduled prunes of { $repository } were skipped at least three times in a row, the last time when { -brand-name } stopped or restarted while it waited.
           *[held-by-backups] Scheduled prunes of { $repository } were skipped at least three times in a row, the last time while backups to it ran.
        }
    }

# The terms of a card's facts: when its last good backup ended, when its last run ended where that run didn't succeed, when it runs next, and how many plans it has.
ui-machine-card-last-backup = Last good backup
ui-machine-card-last-run = Last run
ui-machine-card-next-run = Next run
ui-machine-card-plans = Plans

# A card's last good backup when none of its plans has backed up yet.
ui-machine-card-no-backup = None yet

# A card's next run when the earliest of its plans' fell due and hasn't run.
# $when (string): when it was due, as ui-instant or ui-dashboard-time-elsewhere writes it.
ui-machine-card-was-due = Was due { $when }

# How many plans a card's machine has, those it left out of its report among them.
# $count (number): how many.
ui-machine-card-plan-count = { $count }

# A card's plans before its machine reported them.
ui-machine-card-plans-unreported = Not reported yet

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

## A machine's page on the hub (decision 175).

# The heading of a machine's page before the page has read the machine's name.
ui-machine-page-heading = Machine

# A machine's page's title before the page has read the machine's name.
ui-machine-page-title = Machine – { -brand-name }

# A machine's page's title, as the browser's tab and history show it.
# $hostname (string): the machine's name.
ui-machine-page-named-title = { $hostname } – { -brand-name }

# Under the heading of the hub's own page.
ui-machine-page-this-hub = This is the { -hub } itself: its own plans and operations.
