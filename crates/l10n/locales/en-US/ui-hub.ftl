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

# The button on a failed or warned run of a machine's page on the hub that shows the run's log, and the panel's name.
ui-machine-run-log = Log

# What the panel of a run's log on the hub says above the lines.
ui-machine-run-log-body = The lines this run wrote to the { -machine }'s log, newest first, read from the { -machine } while it's connected, with any secret masked. The { -hub } keeps none of them.

# The button under a run's log on the hub that reads it again, after the machine didn't answer in time or was busy.
ui-machine-run-log-again = Try again

# The heading of the section below a machine's operations that shows one run's log, which also names the table of its lines: when the run ended, as the machine's page shows its times.
# $when (string): when the run ended.
ui-machine-run-log-heading-ended = Log of the run that ended { $when }

# As ui-machine-run-log-heading-ended, for a run whose end the machine didn't report: when it started.
# $when (string): when the run started.
ui-machine-run-log-heading-started = Log of the run that started { $when }

# As ui-machine-run-log-heading-ended, for a run the machine reported no time of.
ui-machine-run-log-heading-unknown = Log of a run at an unknown time

# The button in the section of a run's log that closes it and takes focus back to the run's Log button in the table of operations.
ui-machine-run-log-back = Back to the run

# How many warnings of one kind an operation of a paired machine had, as the hub shows them on the machine's page (decision 187): one message for each warning code, which takes only the count.
# $count (number): how many warnings of that kind.
ui-machine-warnings-source-unreadable = { $count ->
    [one] { $count } item couldn't be read and was left out
   *[other] { $count } items couldn't be read and were left out
}
# $count (number): how many warnings of this kind.
ui-machine-warnings-location-skipped = { $count ->
    [one] { $count } location of the repository was skipped
   *[other] { $count } locations of the repository were skipped
}
# $count (number): how many warnings of this kind.
ui-machine-warnings-secret-file-readable = { $count ->
    [one] { $count } secret file other users can read
   *[other] { $count } secret files other users can read
}
# $count (number): how many warnings of this kind.
ui-machine-warnings-secret-file-writable = { $count ->
    [one] { $count } secret file other users can change
   *[other] { $count } secret files other users can change
}
# $count (number): how many warnings of this kind.
ui-machine-warnings-location-plain-http-credentials = { $count ->
    [one] { $count } location sends its credentials unprotected
   *[other] { $count } locations send their credentials unprotected
}
# $count (number): how many warnings of this kind.
ui-machine-warnings-location-every-ruled = { $count ->
    [one] { $count } warning that every location has a rule
   *[other] { $count } warnings that every location has a rule
}
# $count (number): how many warnings of this kind.
ui-machine-warnings-location-last-ruled-no-retry = { $count ->
    [one] { $count } warning that the last location has a rule and no retry
   *[other] { $count } warnings that the last location has a rule and no retry
}
# $count (number): how many warnings of this kind.
ui-machine-warnings-location-rule-name-unreadable = { $count ->
    [one] { $count } network name that couldn't be read for a location's rule
   *[other] { $count } network names that couldn't be read for a location's rule
}
# $count (number): how many warnings of this kind.
ui-machine-warnings-location-rule-mixed-link = { $count ->
    [one] { $count } warning that IPv4 and IPv6 leave by different interfaces
   *[other] { $count } warnings that IPv4 and IPv6 leave by different interfaces
}
# $count (number): how many warnings of this kind.
ui-machine-warnings-profile-locations-not-exported = { $count ->
    [one] { $count } location left out of an export
   *[other] { $count } locations left out of an export
}
# $count (number): how many warnings of this kind.
ui-machine-warnings-hook-warning = { $count ->
    [one] { $count } hook warning
   *[other] { $count } hook warnings
}
# $count (number): how many warnings of this kind.
ui-machine-warnings-maintenance-partial = { $count ->
    [one] { $count } part of maintenance that didn't finish
   *[other] { $count } parts of maintenance that didn't finish
}
# $count (number): how many warnings of this kind.
ui-machine-warnings-check-warning = { $count ->
    [one] { $count } thing to tidy found by the check
   *[other] { $count } things to tidy found by the check
}
# $count (number): how many warnings of this kind.
ui-machine-warnings-check-error = { $count ->
    [one] { $count } error found by the check
   *[other] { $count } errors found by the check
}
# $count (number): how many warnings of this kind.
ui-machine-warnings-maintenance-other-hosts = { $count ->
    [one] { $count } warning about other machines' snapshots
   *[other] { $count } warnings about other machines' snapshots
}
# $count (number): how many warnings of this kind.
ui-machine-warnings-profile-key-ignored = { $count ->
    [one] { $count } profile setting left out
   *[other] { $count } profile settings left out
}
# $count (number): how many warnings of this kind.
ui-machine-warnings-profile-prune = { $count ->
    [one] { $count } warning about where pruning runs
   *[other] { $count } warnings about where pruning runs
}
# $count (number): how many warnings of this kind.
ui-machine-warnings-profile-env-ignored = { $count ->
    [one] { $count } profile environment left out
   *[other] { $count } profile environments left out
}
# $count (number): how many warnings of this kind.
ui-machine-warnings-profile-hooks-per-plan = { $count ->
    [one] { $count } warning that hooks now run once per plan
   *[other] { $count } warnings that hooks now run once per plan
}
# $count (number): how many warnings of this kind.
ui-machine-warnings-profile-used-missing = { $count ->
    [one] { $count } used profile not found
   *[other] { $count } used profiles not found
}
# $count (number): how many warnings of this kind.
ui-machine-warnings-profile-used-not-read = { $count ->
    [one] { $count } used profile not read
   *[other] { $count } used profiles not read
}
# $count (number): how many warnings of this kind.
ui-machine-warnings-inline-secret = { $count ->
    [one] { $count } secret kept as text in the configuration
   *[other] { $count } secrets kept as text in the configuration
}
# $count (number): how many warnings of this kind.
ui-machine-warnings-config-inline-secret = { $count ->
    [one] { $count } secret written in the configuration
   *[other] { $count } secrets written in the configuration
}
# $count (number): how many warnings of this kind.
ui-machine-warnings-location-secret = { $count ->
    [one] { $count } secret written in a location
   *[other] { $count } secrets written in a location
}
# $count (number): how many warnings of this kind.
ui-machine-warnings-rclone-command-secret = { $count ->
    [one] { $count } secret written in an rclone command
   *[other] { $count } secrets written in an rclone command
}
# $count (number): how many warnings of this kind.
ui-machine-warnings-glob-never-matches = { $count ->
    [one] { $count } glob that matches nothing
   *[other] { $count } globs that match nothing
}
# $count (number): how many warnings of this kind.
ui-machine-warnings-profile-tag-dropped = { $count ->
    [one] { $count } profile tag dropped
   *[other] { $count } profile tags dropped
}
# $count (number): how many warnings of this kind.
ui-machine-warnings-profile-option-left-out = { $count ->
    [one] { $count } profile option left out
   *[other] { $count } profile options left out
}
# $count (number): how many warnings of this kind.
ui-machine-warnings-profile-retention-empty = { $count ->
    [one] { $count } plan that keeps every snapshot
   *[other] { $count } plans that keep every snapshot
}
# $count (number): how many warnings of this kind.
ui-machine-warnings-profile-setting-kept = { $count ->
    [one] { $count } repository setting kept
   *[other] { $count } repository settings kept
}
# $count (number): how many warnings of this kind.
ui-machine-warnings-profile-keyring-command-missing = { $count ->
    [one] { $count } missing keyring command
   *[other] { $count } missing keyring commands
}
# $count (number): how many warnings of this kind.
ui-machine-warnings-profile-command-left-out = { $count ->
    [one] { $count } profile command left out
   *[other] { $count } profile commands left out
}
# $count (number): how many warnings of this kind.
ui-machine-warnings-profile-command-imported = { $count ->
    [one] { $count } profile command imported
   *[other] { $count } profile commands imported
}
# $count (number): how many warnings of this kind.
ui-machine-warnings-profile-global-hooks-left-out = { $count ->
    [one] { $count } warning that global hooks were left out
   *[other] { $count } warnings that global hooks were left out
}
# $count (number): how many warnings of this kind.
ui-machine-warnings-profile-plan-unscheduled = { $count ->
    [one] { $count } plan without a schedule
   *[other] { $count } plans without a schedule
}
# $count (number): how many warnings of this kind.
ui-machine-warnings-notification-undelivered = { $count ->
    [one] { $count } notification not delivered
   *[other] { $count } notifications not delivered
}
# $count (number): how many warnings of this kind.
ui-machine-warnings-core-dumps-on = { $count ->
    [one] { $count } warning that core dumps stayed on
   *[other] { $count } warnings that core dumps stayed on
}
# $count (number): how many warnings of this kind.
ui-machine-warnings-debugger-attach-allowed = { $count ->
    [one] { $count } warning that a debugger could attach
   *[other] { $count } warnings that a debugger could attach
}
# $count (number): how many warnings of this kind.
ui-machine-warnings-full-disk-access-missing = { $count ->
    [one] { $count } item left out for want of { -full-disk-access }
   *[other] { $count } items left out for want of { -full-disk-access }
}
# $count (number): how many warnings of this kind.
ui-machine-warnings-database-copy-not-taken = { $count ->
    [one] { $count } database copy not taken
   *[other] { $count } database copies not taken
}
# $count (number): how many parts of the agent's priority the system didn't give: one warning each, for a worker and for each hook.
ui-machine-warnings-priority-not-lowered = { $count ->
    [one] { $count } part of the background priority not given
   *[other] { $count } parts of the background priority not given
}
# $count (number): how many warnings of this kind.
ui-machine-warnings-keyring-not-activatable = { $count ->
    [one] { $count } warning that the keyring can't be started on demand
   *[other] { $count } warnings that the keyring can't be started on demand
}
# $count (number): how many warnings of this kind.
ui-machine-warnings-unknown = { $count ->
    [one] { $count } problem this version can't describe
   *[other] { $count } problems this version can't describe
}

# How many warnings of other kinds an operation of a paired machine had, past the kinds its report names.
# $count (number): how many warnings.
ui-machine-warnings-more = { $count ->
    [one] { $count } more warning of another kind
   *[other] { $count } more warnings of other kinds
}

# A warning of a kind this hub doesn't know, which a machine of a newer release sent. The code is the machine's, as it sent it.
# $code (string): the warning's code.
# $count (number): how many warnings of that kind.
ui-machine-warnings-newer = { $count ->
    [one] { $count } warning { $code }, which the { -machine } names in a newer release of { -brand-name } than the { -hub }'s.
   *[other] { $count } warnings { $code }, which the { -machine } names in a newer release of { -brand-name } than the { -hub }'s.
}

# A failure of a kind this hub doesn't know, which a machine of a newer release sent. The code is the machine's, as it sent it.
# $code (string): the failure's code.
ui-machine-failure-newer = It failed with { $code }, which the { -machine } names in a newer release of { -brand-name } than the { -hub }'s, so the { -hub } can't say more. Update the { -hub } to read it.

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

# Said politely through the screen reader's announcer on the dashboard or a machine's page when a machine that needed no attention starts needing it (#1881), assertively when the reason is a failed run. The sentence after it, one of the ui-dashboard-attention-* messages, says why; it is left out before ui-dashboard-attention-unknown-reason, which says the machine needs attention itself.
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

# A link after ui-dashboard-summary to the page of a machine whose plan is overdue: its last good backup is a whole run of its schedule behind (decision 198). Also said on its own through the screen reader's announcer, after ui-dashboard-news-attention.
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

# A link after ui-dashboard-summary to the page of a machine of a release before decision 198 whose planned run is more than 5 minutes past while it is offline or nothing of it runs. Also said on its own through the screen reader's announcer, after ui-dashboard-news-attention.
# $hostname (string): the machine's name.
# $plan (string): the plan's ID.
# $due (string): when the run was planned for, as its age, which a ui-time-text-* message writes ("3 hours ago").
ui-dashboard-attention-due = { $plan } on { $hostname } was due { $due } and hasn't run.

# A link after ui-dashboard-summary to the page of a machine whose repository's scheduled runs of one kind were skipped three times or more in a row, as ui-machine-card-skipped says it. Also said on its own through the screen reader's announcer, after ui-dashboard-news-attention.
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
            [run-going] Scheduled prunes of { $repository } on { $hostname } were skipped at least three times in a row, the last time while another of its maintenance runs went on.
            [on-battery] Scheduled prunes of { $repository } on { $hostname } were skipped at least three times in a row, the last time while the { -machine } ran on battery.
            [restart] Scheduled prunes of { $repository } on { $hostname } were skipped at least three times in a row, the last time when { -brand-name } stopped or restarted while it waited.
            [unsaid] Scheduled prunes of { $repository } on { $hostname } were skipped at least three times in a row.
           *[held-by-backups] Scheduled prunes of { $repository } on { $hostname } were skipped at least three times in a row, the last time while backups to it ran.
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

# Why a card needs attention: a plan is overdue, its last good backup a whole run of its schedule behind (decision 198).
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

# Why a card needs attention: its machine runs a release before decision 198, and a planned run is more than 5 minutes past while it is offline or nothing of it runs.
# $plan (string): the plan's ID.
# $due (string): when the run was planned for, as its age, which a ui-time-text-* message writes ("3 hours ago").
ui-machine-card-due = { $plan } was due { $due } and hasn't run.

# Why a card needs attention: a repository's scheduled runs of one kind were skipped three times or more in a row, with no run of that kind between them (decision 184, point 6). Three is the count that makes a repository need attention.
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
            [run-going] Scheduled prunes of { $repository } were skipped at least three times in a row, the last time while another of its maintenance runs went on.
            [on-battery] Scheduled prunes of { $repository } were skipped at least three times in a row, the last time while the { -machine } ran on battery.
            [restart] Scheduled prunes of { $repository } were skipped at least three times in a row, the last time when { -brand-name } stopped or restarted while it waited.
            [unsaid] Scheduled prunes of { $repository } were skipped at least three times in a row.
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

## The Recovery Kit's pages (§16, decisions 120, "The recovery key", and 121,
## "The Recovery Kit"): the kit, a sheet meant to be printed that holds the
## hub's recovery seed, opened with the admin password; its confirmation, a
## page of its own where the person types back one group of the seed; and,
## until it is confirmed, a banner on the hub's pages and a section of
## Settings. The commands in quotes are typed as they are, in every language.

# The kit's page's title, as the browser's tab and history show it.
ui-recovery-kit-title = Recovery Kit – { -brand-name }

# The kit's confirmation's title, as the browser's tab and history show it.
ui-recovery-kit-confirm-title = Confirm the Recovery Kit – { -brand-name }

# The kit's page's heading, and the heading of its section in Settings.
ui-recovery-kit-heading = Recovery Kit

# Under the kit's page's heading, before the password that opens it. The notification rules are those of Settings, which a view of the kit reaches as hub.recovery_kit_viewed.
ui-recovery-kit-intro = The Recovery Kit holds this { -hub }'s recovery seed, which takes the { -hub } back if its key is lost or leaked. Type the admin password to open it, then print it. Each time it opens, the { -hub } tells your notification rules how, by whom and from where.

# The button that opens the kit once the admin password is typed.
ui-recovery-kit-open = Open the Recovery Kit

# The admin password's field's error when the password typed to open the kit was wrong.
ui-recovery-kit-step-up-failed = That isn't right, so the Recovery Kit wasn't shown. Try again.

# A heading of the kit's page, in place of the password, with sign-in off, since with it off anyone who reaches the page could open the kit. ui-recovery-kit-command and the command follow it.
ui-recovery-kit-sign-in-off = The Recovery Kit is shown in a browser only with sign-in on

# A heading of the kit's page, in place of the password, over a connection that may not carry the seed: the hub's built-in TLS without the hybrid key exchange, or plain HTTP from another computer. ui-recovery-kit-command and the command follow it.
ui-recovery-kit-connection = The Recovery Kit is shown in a browser only over a connection that keeps it from being recorded now and read later

# A heading of the kit's page, in place of the password, once the seed is 7 days old. ui-recovery-kit-command and the command follow it.
ui-recovery-kit-lapsed = The Recovery Kit is shown in a browser only for 7 days after the { -hub } made its recovery seed

# Under each of those headings, before the command `ladderback recovery-kit`, shown on a line of its own.
ui-recovery-kit-command = On the { -hub }'s own computer, this command shows it:

# First on the kit, and printed with it: where a copy of the kit can be kept without anyone meaning to.
ui-recovery-kit-warning = Print this kit and keep the paper somewhere safe, away from this computer: anyone who holds it can take this { -hub } over. A copy can stay where the kit passed, such as a printer's queue, a PDF saved on a disk, a screenshot or a photo.

# The heading of the seed on the kit, and the name of its list of 13 groups.
ui-recovery-kit-seed = Recovery seed

# The name a screen reader gives one group of four characters of the seed on the kit, and the label of the field of the confirmation that asks for one.
# $number (number): the group's place in the seed, from 1.
# $groups (number): how many groups the seed has, 13.
ui-recovery-kit-group = Group { $number } of { $groups }

# The text alternative of the QR code of the seed on the kit, which a phone's camera reads. It never holds the seed: the groups above it do.
ui-recovery-kit-qr = QR code of the recovery seed above, for a phone's camera

# The button under the kit that saves it as one HTML file, which prints as the kit. It isn't printed.
ui-recovery-kit-download = Download the Recovery Kit

# Said under the kit when the hub recorded its Download but the browser didn't save the file.
ui-recovery-kit-download-not-saved = The browser didn't save the Recovery Kit's file. Download it again.

# A line of the kit: the fingerprint of the recovery key, which `ladderback hub-recover` shows from the seed for the person to compare.
ui-recovery-kit-recovery-key = Recovery key fingerprint

# A line of the kit: the fingerprint of the hub's key when the kit was shown. A rotation of the hub key changes it and keeps the seed.
ui-recovery-kit-hub-key = Fingerprint of the { -hub }'s key when this kit was made

# A line of the kit: the address the page reached the hub at.
ui-recovery-kit-address = Address of the { -hub } when this kit was made

# A line of the kit: the day its seed was made, as 2026-11-18.
ui-recovery-kit-made-on = Made on

# A line of the kit: the number of the recovery that made its seed, which `ladderback hub-recover` asks for on an empty data folder; 0 on a hub's first kit.
ui-recovery-kit-number = Recovery number

# The heading of the kit's three steps, and their list's name.
ui-recovery-kit-steps = How to recover the { -hub }

# The kit's first step.
ui-recovery-kit-step-recover = On the computer that is to be the { -hub }, run { "ladderback hub-recover" } with an empty data folder, and type this seed when it asks.

# The kit's second step.
ui-recovery-kit-step-compare = Check that the recovery key's fingerprint it shows is the one on this kit, and type the recovery number when it asks.

# The kit's third step, and how machines reach a hub recovered at another address (decision 186). `ladderback pair` is typed as it is: keep it a string literal.
ui-recovery-kit-step-new-kit = Once the { -hub } runs, open its new Recovery Kit, print it and confirm it, then destroy this one: the recovery made a new seed. Point the { -hub }'s name at its new computer, and { -machine(form: "other") } reach it by themselves; if they reached it at an IP address that changed, run { "ladderback pair" } with the new address on each { -machine }.

# On the kit's page, not printed, before the link to its confirmation.
ui-recovery-kit-confirm-note = Once the kit is printed, confirm it by typing back one group of its seed.

# After that sentence.
ui-recovery-kit-confirm-password = Confirming asks for your password again.

# The link to the kit's confirmation, the confirmation's heading, and the button that confirms the kit.
ui-recovery-kit-confirm = Confirm the Recovery Kit

# Under the confirmation's heading: what confirming catches, and what it doesn't.
ui-recovery-kit-confirm-intro = Type the group of the seed this page asks for, from your printed copy of the Recovery Kit, and the admin password. Confirming catches a kit that is missing, cut short or mistyped; it doesn't check that the kit is kept away from this computer. Once the kit is confirmed, the { -hub } deletes its copy of the seed and can't show the kit again.

# The description of the group's field of the confirmation. The letters and digits in quotes are typed as they are, in every language.
# $number (number): the place of the group asked for in the seed, from 1.
ui-recovery-kit-group-hint = The four characters of group { $number }, from where you saved the kit. Paste works. Capital or small letters are fine, and { "O" }, { "I" } and { "L" } are read as { "0" }, { "1" } and { "1" }.

# The admin password's field's error when the password typed to confirm the kit was wrong.
ui-recovery-kit-confirm-step-up-failed = That isn't right, so the Recovery Kit wasn't confirmed. Try again.

# The confirmation's heading once the hub confirmed the kit and deleted its copy of the seed; ui-recovery-kit-confirmed-detail follows it.
ui-recovery-kit-confirmed = The Recovery Kit is confirmed

# Under that heading.
ui-recovery-kit-confirmed-detail = This { -hub } deleted its copy of the recovery seed. Keep your printed copy somewhere safe.

# The banner on the hub's pages, but the kit's own, until the kit is confirmed.
ui-recovery-kit-banner = The Recovery Kit is waiting to be printed and confirmed, so the { -hub } can be recovered if its key is lost or leaked.

# The link in that banner, to the kit's page.
ui-recovery-kit-banner-link = Open the Recovery Kit

# The banner on the hub's pages, once the 7 days in which a browser shows the kit are over and until it is confirmed. The command is typed as it is, in every language; the link that follows it is ui-recovery-kit-confirm.
ui-recovery-kit-banner-lapsed = The Recovery Kit is waiting to be confirmed. Only { "ladderback recovery-kit" } on the { -hub }'s own computer shows it now.

# The kit's section of Settings, until the kit is confirmed.
ui-recovery-kit-status-waiting = The Recovery Kit is waiting to be printed and confirmed. Open it from the banner at the top of this page.

# The kit's section of Settings, once the 7 days in which a browser shows the kit are over and until it is confirmed. The command is typed as it is, in every language.
ui-recovery-kit-status-lapsed = The Recovery Kit is waiting to be confirmed. Only { "ladderback recovery-kit" } on the { -hub }'s own computer shows it now; confirm it from the banner at the top of this page.

# The kit's section of Settings, once the kit is confirmed.
ui-recovery-kit-status-confirmed = The Recovery Kit is confirmed, so this { -hub } no longer holds its recovery seed.

# The kit's section of Settings, before the kit was first viewed.
ui-recovery-kit-never-viewed = Nobody has viewed the Recovery Kit yet.

# The kit's section of Settings, when the file that records the kit's views can't be read. The file's name is typed as it is, in every language.
ui-recovery-kit-views-damaged = The file { "hub-recovery-kit-views" } in the { -hub }'s data folder, where each view of the Recovery Kit is recorded, can't be read, so the kit isn't shown or confirmed in a browser. Move it aside, for instance by renaming it.

# The kit's section of Settings: its last view was on its page.
# $peer (text): the address the page was opened from.
# $when (text): how long ago, as "3 minutes ago".
ui-recovery-kit-viewed-page = Last viewed on its page by the admin, from { $peer }, { $when }.

# The kit's section of Settings: its last view was its download.
# $peer (text): the address the file was downloaded from.
# $when (text): how long ago, as "3 minutes ago".
ui-recovery-kit-viewed-download = Last downloaded by the admin, from { $peer }, { $when }.

# The kit's section of Settings: its last view was by the command on the hub's computer.
# $user (text): the operating-system user who ran the command.
# $when (text): how long ago, as "3 minutes ago".
ui-recovery-kit-viewed-command = Last viewed with { "ladderback recovery-kit" } by { $user }, { $when }.

# The button under a kit's page, or the kit's section of Settings, when the hub didn't say how the kit stands: it asks again.
ui-recovery-kit-read-again = Try again
