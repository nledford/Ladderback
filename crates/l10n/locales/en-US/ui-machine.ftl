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
ui-machine-warnings-check-packs-unindexed = { $count ->
    [one] { $count } note of packs no index lists, found by the check
   *[other] { $count } notes of packs no index lists, found by the check
}
# $count (number): how many warnings of this kind.
ui-machine-warnings-check-pack-time-unset = { $count ->
    [one] { $count } pack marked without a time, found by the check
   *[other] { $count } packs marked without a time, found by the check
}
# $count (number): how many warnings of this kind.
ui-machine-warnings-repository-index-incomplete = { $count ->
    [one] { $count } note of data no index lists
   *[other] { $count } notes of data no index lists
}
# $count (number): how many warnings of this kind.
ui-machine-warnings-repository-data-awaiting-recovery = { $count ->
    [one] { $count } note of data waiting for a prune to bring it back, found by the check
   *[other] { $count } notes of data waiting for a prune to bring it back, found by the check
}
# $count (number): how many warnings of this kind.
ui-machine-warnings-check-index-mismatch = { $count ->
    [one] { $count } pack the index and the repository disagree about, found by the check
   *[other] { $count } packs the index and the repository disagree about, found by the check
}
# $count (number): how many warnings of this kind.
ui-machine-warnings-maintenance-other-hosts = { $count ->
    [one] { $count } warning about other machines' snapshots
   *[other] { $count } warnings about other machines' snapshots
}
# $count (number): how many warnings of this kind.
ui-machine-warnings-maintenance-restic-locks-unchecked = { $count ->
    [one] { $count } prune that couldn't look for restic's locks
   *[other] { $count } prunes that couldn't look for restic's locks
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
# $count (number): how many backups read unchanged files again because the index doesn't list their data where a backup can use it.
ui-machine-warnings-parent-data-reread = { $count ->
    [one] { $count } backup that read unchanged files again for data missing from the index
   *[other] { $count } backups that read unchanged files again for data missing from the index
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

